//! nanokrnl - userspace NT kernel (nt-seam). Loads a PE32+ image, maps
//! KUSER_SHARED_DATA and a minimal TEB/PEB (with PEB.Ldr built from the
//! loaded modules), resolves imports against the genuine winroot
//! System32 (including delay-load imports), arms SUD INCLUSIVE_ON over
//! the mapped span, installs the SIGSYS handler, calls each DLL DllMain
//! in dependency-first order, and calls the entry point.
//!
//! The real import path: the test exe calls the imported KERNEL32 stub
//! (resolved into the IAT), the stub executes the NT syscall, SUD traps
//! it to the SIGSYS handler, the handler translates it to a Linux syscall.
//!
//! Known gaps: ntdll entry (loader init) is not called as a DllMain;
//! the NT syscall set is small (~8 calls).

use std::process::{exit, Command};
use std::time::Instant;

use orakernel::dllmain::call_dllmains;
use orakernel::heap::create_process_heap;
use orakernel::kuser::map_kuser_shared_data;
use orakernel::ldr::build_ldr_data;
use orakernel::pe::{dllmain_order, load_pe_full_with_override};
use orakernel::sud::{
    alloc_callback_trampoline, arm_sud_inclusive, install_sigsys_handler, reserve_guest_window,
    set_modules, set_peb_address, set_system32_path, set_teb_address,
};
use orakernel::teb::{
    init_apiset_map, init_kernelbase_case_tables, init_kernelbase_codepage_cache,
    init_loader_hash_table, init_loader_lists, init_loader_module_range_list, init_nls_tables,
    init_nls_translations, init_ntdll_heap_handle, init_process_heaps, init_process_heaps_our,
    init_process_parameters, init_user32_client_state, register_process_heap, set_process_heap,
    setup_teb_peb,
};

const DEFAULT_SYSTEM32: &str = "/run/media/mikal/Mikals Windows Boot/Windows/System32";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    Native,
    Wine,
}

fn main() {
    let mut image: Option<String> = None;
    let mut system32 = DEFAULT_SYSTEM32.to_string();
    let mut backend = Backend::Native;
    let mut app_args = Vec::new();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--backend" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("nanokrnl: --backend needs `native` or `wine`");
                    exit(2);
                }
                backend = match args[i].as_str() {
                    "native" => Backend::Native,
                    "wine" => Backend::Wine,
                    other => {
                        eprintln!("nanokrnl: unsupported backend `{}`", other);
                        exit(2);
                    }
                };
            }
            "--image" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("nanokrnl: --image needs a path");
                    exit(2);
                }
                image = Some(args[i].clone());
            }
            "--system32" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("nanokrnl: --system32 needs a path");
                    exit(2);
                }
                system32 = args[i].clone();
            }
            "--" => {
                app_args.extend(args[i + 1..].iter().cloned());
                break;
            }
            other => {
                eprintln!("nanokrnl: unknown argument {}", other);
                exit(2);
            }
        }
        i += 1;
    }
    let path = match image {
        Some(p) => p,
        None => {
            eprintln!(
                "usage: nanokrnl [--backend native|wine] --image <pe.exe> \
                 [--system32 <path>] [-- <application args...>]"
            );
            exit(2);
        }
    };
    match backend {
        Backend::Native if !app_args.is_empty() => {
            eprintln!("nanokrnl: application arguments currently require --backend wine");
            exit(2);
        }
        Backend::Wine => run_with_wine(&path, &app_args),
        Backend::Native => {}
    }
    let t0 = Instant::now();
    run(&path, &system32, t0);
}

fn run_with_wine(path: &str, app_args: &[String]) -> ! {
    eprintln!("nanokrnl: launching with Wine; Wine manages its wineserver");
    match Command::new("wine").arg(path).args(app_args).status() {
        Ok(status) => match status.code() {
            Some(code) => exit(code),
            None => {
                eprintln!("nanokrnl: Wine terminated without an exit code");
                exit(128);
            }
        },
        Err(error) => {
            eprintln!("nanokrnl: failed to start Wine: {}", error);
            exit(127);
        }
    }
}

/// Load, wire, arm, and enter the image. The entry point runs on this
/// thread; NtTerminateProcess (or returning from the entry) ends the
/// process with the image exit code.
fn run(path: &str, system32: &str, t0: Instant) -> ! {
    if let Err(error) = orakernel::learning::initialize(std::path::Path::new(path)) {
        eprintln!("nanokrnl: executable learning unavailable: {}", error);
    }
    // Dispatcher needs the winroot System32 for NtInitializeNlsFiles
    // (locale.nls mapping for kernelbase's case-table init). Must be
    // set before SUD is armed.
    set_system32_path(system32);
    // WM_CLOSE test hook (headless verification only): after this
    // many ms of message-loop time, post WM_CLOSE once to the main
    // window. Unset/0 = disabled.
    if let Ok(v) = std::env::var("NANOKRNL_POST_CLOSE_MS") {
        if let Ok(ms) = v.parse::<u64>() {
            orakernel::win32k::set_post_close_ms(ms);
        }
    }
    // Reserve the guest address-space window BEFORE any guest code runs.
    // Without it, NtAllocateVirtualMemory hands the guest host-mmap
    // addresses (near libc) and the heap writes into host mappings.
    match reserve_guest_window() {
        Ok((base, size)) => {
            eprintln!(
                "nanokrnl: guest window {:#x}..{:#x} ({} bytes)",
                base,
                base + size,
                size
            );
        }
        Err(e) => {
            eprintln!("nanokrnl: guest window reservation failed: {}", e);
            exit(1);
        }
    }
    // Registry roots: the hosted core's predefined keys (\Registry\Machine,
    // \Registry\User) must exist before any guest code runs.
    orakernel::reg::init_registry();
    if let Some(transport) = orakernel::oracle::OracleTransport::from_environment() {
        eprintln!("nanokrnl: registry oracle enabled ({:?})", transport);
    }
    // Registry hive read-through (env-gated, off by default): mount the
    // genuine Windows hives read-only from a System32\config dir, then
    // replay the copy-on-write overlay journal so installer writes from
    // a previous run come back. The hives are never written.
    if let Ok(dir) = std::env::var("NANOKRNL_HIVE_DIR") {
        if !dir.is_empty() {
            let n = orakernel::reg_hive::load_hives_from_dir(std::path::Path::new(&dir));
            eprintln!("nanokrnl: mounted {} registry hive(s) from {}", n, dir);
        }
    }
    if let Some(odir) = orakernel::reg_hive::default_overlay_dir() {
        orakernel::reg_hive::set_overlay_dir(odir.clone());
        match orakernel::reg_hive::replay_overlay() {
            Ok(n) => {
                if n > 0 {
                    eprintln!("nanokrnl: replayed {} registry overlay entr(ies)", n);
                }
            }
            Err(e) => eprintln!("nanokrnl: overlay replay failed: {}", e),
        }
    }
    // ksecdd device: lsass calls ZwOpenFile on \Device\KsecDD early in
    // boot and crashes if the open fails — register it before any guest
    // code runs.
    if let Err(s) = orakernel::ksecdd::init_ksecdd_global() {
        eprintln!("nanokrnl: ksecdd registration failed: {:#x}", s);
        exit(1);
    }
    // GPU adapter (dxgkrnl.elf bouncer, env-gated, off by default):
    // registers the own-WDDM adapter through the full PnP path and
    // puts the .elf behind the D3DKMT surface, so a D3D app's calls
    // reach the Linux graphics backend (Vulkan when a device exists,
    // software otherwise). Userspace only — no system files, no
    // kernel changes; safe on an immutable host (Kinoite).
    if std::env::var_os("NANOKRNL_GPU_ADAPTER").is_some() {
        match orakernel::elf_adapter::elf_adapter_boot() {
            Ok(kind) => eprintln!("nanokrnl: GPU adapter registered (backend: {:?})", kind),
            Err(s) => eprintln!("nanokrnl: GPU adapter registration failed: {:#x}", s),
        }
    }
    // Our-DLL override dir (env NANOKRNL_OURDLLS). When set, DLLs
    // found there (our ntdll/kernelbase/kernel32) load instead of the
    // System32 copies.
    let ourdlls = std::env::var("NANOKRNL_OURDLLS").ok();
    if let Some(od) = &ourdlls {
        eprintln!("nanokrnl: our-DLL override dir: {}", od);
    }
    let loaded = match load_pe_full_with_override(path, system32, ourdlls.as_deref()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nanokrnl: load failed: {}", e);
            orakernel::learning::finish("load_failed", &e);
            exit(1);
        }
    };
    eprintln!(
        "nanokrnl: loaded {} at {:#x} ({} bytes), entry {:#x}, {} dll(s), span {:#x}..{:#x}",
        path,
        loaded.main.base,
        loaded.main.size,
        loaded.main.entry,
        loaded.modules.len(),
        loaded.main.base,
        loaded.span_end
    );
    for m in &loaded.modules {
        eprintln!(
            "nanokrnl:   dll {} at {:#x} ({} bytes)",
            m.name, m.base, m.size
        );
    }
    let ldr = match build_ldr_data(&loaded.main, &loaded.modules) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nanokrnl: LDR build failed: {}", e);
            exit(1);
        }
    };
    eprintln!("nanokrnl: PEB_LDR_DATA at {:#x}", ldr);
    if let Err(e) = map_kuser_shared_data() {
        eprintln!("nanokrnl: KUSER failed: {}", e);
        exit(1);
    }
    let (teb, peb) = match setup_teb_peb(loaded.main.base, ldr) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("nanokrnl: TEB failed: {}", e);
            exit(1);
        }
    };
    // PEB ProcessParameters strings: the CRT measures ImagePathName /
    // CommandLine during DllMain (ucrtbase+0x74f5 -> kernelbase+0x5ea50
    // wcslen); our minimal params left every Buffer NULL. Fill them
    // with NT-form paths before any guest code runs.
    if let Err(e) = init_process_parameters(peb, path) {
        eprintln!("nanokrnl: ProcessParameters init failed: {}", e);
        exit(1);
    }
    set_peb_address(peb);
    set_teb_address(teb);
    // PEB->ApiSetMap (PEB+0x68) + FastPebLock (PEB+0x38): ntdll's
    // ApiSet query faults on a NULL ApiSetMap (ntdll+0x1d71b, RCX=0)
    // when ucrtbase's DllMain resolves an ApiSet name at runtime.
    // Non-fatal: images with no DLLs (hello.exe) don't need it.
    if let Err(e) = init_apiset_map(peb, system32) {
        eprintln!("nanokrnl: ApiSetMap init failed (continuing): {}", e);
    }
    // PEB NLS tables (PEB+0x0A0/+0x0A8/+0x0B0): ucrtbase's DllMain
    // converts the environment block with WideCharToMultiByte(CP_ACP),
    // which resolves CP_ACP through the ANSI code-page table. With the
    // three PEB fields NULL the conversion fails with
    // ERROR_INVALID_PARAMETER and the CRT init returns FALSE.
    // Non-fatal: images with no DLLs (hello.exe) don't need it.
    if let Err(e) = init_nls_tables(peb, system32) {
        eprintln!("nanokrnl: NLS init failed (continuing): {}", e);
    }
    {
        let mut mods: Vec<(u64, u64)> = vec![(loaded.main.base, loaded.main.size)];
        for m in &loaded.modules {
            mods.push((m.base, m.size));
        }
        set_modules(&mods);
    }
    if let Err(e) = install_sigsys_handler() {
        eprintln!("nanokrnl: SIGSYS handler failed: {}", e);
        exit(1);
    }
    // Callback trampoline: allocate one page just past the loaded
    // span and widen the SUD span to cover it, so the WndProc's
    // return syscall traps to the dispatcher. Non-fatal: if it
    // fails, DispatchMessage degrades to returning 0 (no callback).
    let span_len = match alloc_callback_trampoline(loaded.span_end) {
        Ok((tramp, tramp_end)) => {
            eprintln!("nanokrnl: callback trampoline at {:#x}", tramp);
            tramp_end - loaded.main.base
        }
        Err(e) => {
            eprintln!(
                "nanokrnl: callback trampoline failed ({}), DispatchMessage will not call WndProc",
                e
            );
            loaded.span_end - loaded.main.base
        }
    };
    if let Err(e) = arm_sud_inclusive(loaded.main.base, span_len) {
        eprintln!("nanokrnl: SUD arming failed: {}", e);
        exit(1);
    }
    // Default process heap: the loader skips the ntdll entry point, so
    // PEB.ProcessHeap is NULL until we build it. RtlCreateHeap runs
    // under SUD (its NtAllocateVirtualMemory traps to the dispatcher).
    // Only build a process heap when ntdll is loaded. Images with no
    // DLLs (hello.exe: direct syscalls, no DllMains) need no heap.
    if let Some(ntdll) = loaded.modules.iter().find(|m| m.name == "ntdll.dll") {
        // PEB ProcessHeaps array: ntdll's init (skipped) sets NumberOfHeaps=0,
        // MaximumNumberOfHeaps=16, ProcessHeaps=ntdll's static array. Without
        // this, RtlCreateHeap faults registering the heap (see teb.rs).
        // Our ntdll vs genuine ntdll: the genuine-specific inits
        // (loader hash table / lists / heap-handle global / NLS
        // translations) write to hardcoded 19045 RVAs that do not
        // exist in our DLL. Our ntdll needs only the ProcessHeaps
        // array pointer (its exported RTL_PROCESS_HEAPS).
        let our_ntdll = ourdlls
            .as_ref()
            .map_or(false, |od| ntdll.path.starts_with(od.as_str()));
        let mut our_heaps_arr: u64 = 0;
        if our_ntdll {
            eprintln!("nanokrnl: using OUR ntdll (override dir)");
            match init_process_heaps_our(peb, ntdll.base) {
                Ok(arr) => our_heaps_arr = arr,
                Err(e) => {
                    eprintln!("nanokrnl: our-ntdll heaps init failed: {}", e);
                    exit(1);
                }
            }
        } else {
            init_process_heaps(peb, ntdll.base);
            // ntdll's loader init (skipped) populates this hash table
            // from the PEB load-order list; GetModuleHandle relies on it.
            init_loader_hash_table(ntdll.base, ldr);
            init_loader_lists(ntdll.base);
            if let Err(e) = init_loader_module_range_list(ntdll.base, ldr) {
                eprintln!("nanokrnl: loader module range init failed: {}", e);
                exit(1);
            }
        }
        let heap = match create_process_heap(ntdll.base) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("nanokrnl: heap failed: {}", e);
                exit(1);
            }
        };
        eprintln!("nanokrnl: process heap at {:#x}", heap);
        set_process_heap(peb, heap);
        if our_ntdll {
            // Our ntdll has no 0x16c520 heap-handle global and no NLS
            // globals; its Rtl functions take the heap handle as an
            // argument. Just register the process heap in the array.
            register_process_heap(peb, our_heaps_arr, heap);
        } else {
            // ntdll's internal process-heap-handle global (ntdll+0x16c520):
            // ntdll's process init (skipped) sets it to the RtlCreateHeap
            // return value; without it, heap functions called during DllMain
            // take the NULL path and fault at ntdll+0x2a9c0 (RBX=0).
            init_ntdll_heap_handle(ntdll.base, heap);
            // NLS translations: the PEB code-page pointers alone are not
            // enough - ntdll's loader init normally feeds them to
            // RtlInitNlsTables + RtlResetRtlTranslations, which publish the
            // tables and the ACP (1252) into ntdll globals. Without that,
            // CP_ACP resolves to code page 0 and WideCharToMultiByte fails
            // with ERROR_INVALID_PARAMETER (see teb.rs).
            if let Err(e) = init_nls_translations(ntdll.base, peb) {
                eprintln!("nanokrnl: NLS translations failed: {}", e);
                exit(1);
            }
        }
        // kernelbase's private code-page cache: call kernelbase's own
        // init (kernelbase+0x4ac08), which allocates the 80-byte
        // per-code-page structs on the process heap and stores them into
        // [kernelbase+0x2b98a0]/[+0x2b98c0] (see teb.rs - do NOT write
        // the NLSTABLEINFO CPTABLEINFO address there; the converter
        // calls [struct+0x08] as a function pointer and the CPTABLEINFO
        // +8 qword is 0x3f003f). Non-fatal if kernelbase is not loaded
        // (images with no DLLs don't need it); the NLSTABLEINFO page
        // stays alive for the process lifetime (loader-owned mmap,
        // never freed).
        if let Some(kb) = loaded
            .modules
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case("kernelbase.dll"))
        {
            let our_kb = ourdlls
                .as_ref()
                .map_or(false, |od| kb.path.starts_with(od.as_str()));
            if our_kb {
                // Our kernelbase has no hardcoded code-page/case-table
                // init functions; its string functions read the PEB
                // tables directly. Skip the genuine inits.
                eprintln!("nanokrnl: using OUR kernelbase (override dir) - skipping genuine code-page/case-table init");
            } else {
                if let Err(e) = init_kernelbase_codepage_cache(kb.base) {
                    eprintln!("nanokrnl: kernelbase code-page cache failed: {}", e);
                    exit(1);
                }
                eprintln!(
                    "nanokrnl: kernelbase code-page cache primed (base {:#x})",
                    kb.base
                );
                if let Err(e) = init_kernelbase_case_tables(kb.base) {
                    eprintln!("nanokrnl: kernelbase case tables failed: {}", e);
                    exit(1);
                }
                eprintln!(
                    "nanokrnl: kernelbase case tables primed (base {:#x})",
                    kb.base
                );
            }
        }
    } else {
        eprintln!("nanokrnl: heap: ntdll.dll not loaded, no process heap (no DllMains need it)");
    }
    // user32's win32k client state: point its .data pointer
    // (RVA 0xb4088) at a minimal stub so user32 helpers that
    // dereference it don't segfault (see teb.rs). Non-fatal if
    // user32 is not loaded.
    if let Some(u32m) = loaded
        .modules
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case("user32.dll"))
    {
        if let Err(e) = init_user32_client_state(u32m.base) {
            eprintln!("nanokrnl: user32 client state failed: {}", e);
            exit(1);
        }
        eprintln!(
            "nanokrnl: user32 client state primed (base {:#x})",
            u32m.base
        );
    }
    let order = dllmain_order(&loaded);
    eprintln!(
        "nanokrnl: DllMain order: {}",
        order
            .iter()
            .map(|m| m.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if let Err(e) = call_dllmains(&order) {
        eprintln!("nanokrnl: DllMain failed: {}", e);
        orakernel::learning::finish("dllmain_failed", &e);
        exit(1);
    }
    // Brain kernel (PR5): one tick through Kernel::advance now that
    // the subsystem is loaded. The tick is scheduled by the kernel
    // (min_interval + event-mask wake), not a flat tick-everything loop.
    orakernel::norn::tick();
    {
        // NornNT: report what the Norns observed during load, so a
        // run shows real API events reaching the correct Norn.
        let ns = orakernel::norn::stats();
        eprintln!(
            "nanokrnl: norn stats after DllMain: events={} sync={} mem={} proposed={} applied={} rejected_validation={} fallbacks={} social={}",
            ns.events_seen, ns.sync_events, ns.mem_events, ns.synth_proposed,
            ns.synth_applied, ns.synth_rejected_validation, ns.fallbacks, ns.social_signals
        );
    }
    eprintln!(
        "nanokrnl: entering image at {:#x} (load+setup {:.3}s)",
        loaded.main.entry,
        t0.elapsed().as_secs_f64()
    );
    let entry: extern "C" fn() -> u32 = unsafe { std::mem::transmute(loaded.main.entry) };
    let code = entry();
    orakernel::norn::tick();
    {
        let ns = orakernel::norn::stats();
        eprintln!(
            "nanokrnl: norn stats at exit: events={} sync={} mem={} proposed={} applied={} rejected_validation={} fallbacks={} social={}",
            ns.events_seen, ns.sync_events, ns.mem_events, ns.synth_proposed,
            ns.synth_applied, ns.synth_rejected_validation, ns.fallbacks, ns.social_signals
        );
    }
    eprintln!("nanokrnl: image entry returned {}", code);
    orakernel::learning::finish("entry_returned", &format!("exit_code={}", code));
    exit(code as i32);
}
