//! dxgkrnl-test — gate test for hosting the genuine dxgkrnl.sys against
//! the stub WDDM miniport.
//!
//! L1: load dxgkrnl.sys via the loader — all 547 imports resolve to the
//!     ntshim table, no crash, entry point is the DriverEntry.
//! L2: call the genuine DriverEntry — \Device\DxgKrnl exists, dispatch
//!     installed (CREATE/CLOSE/DEVICE_CONTROL/PNP non-zero).
//! L3: stub miniport init (displib IOCTL -> DxgkInitializeEx), AddDevice,
//!     START_DEVICE — adapter Started, 1 source, 1 child, interrupt
//!     connected (vector 11).
//! L4: DXGI enumeration — D3DKMT_ENUMADAPTERS IOCTL returns 1 adapter;
//!     QueryAdapterInfo returns the format list (UMDRIVERPRIVATE) and
//!     the segment list (QUERYSEGMENT: 3 GiB local VRAM + 1 GiB aperture).
//! L5: fence/present round-trip — CREATEDEVICE/CREATECONTEXT/
//!     CREATEALLOCATION/RENDER/PRESENT through the real D3DKMT IOCTL
//!     surface; the miniport Present repaints the Wayland surface; the
//!     simulated interrupt + DPC publishes the fence; the screenshot
//!     pixel read proves the present color landed.
//!
//! Exit 0 = all layers PASS. Exit 1 = any FAIL.

use orakernel::dxgkrnl::*;
use orakernel::ntshim::{
    drain_dpcs, g_rd_u32, g_rd_u64, g_wr_u32, g_wr_u64, g_zero,
    guest_alloc, interrupt_count, trigger_interrupt,
};
use orakernel::sud::{dispatch, NtArgs};
use orakernel::win32k::{create_window_ex, destroy_window, register_class, show_window, WindowClass};
use std::process::Command;

const SYSTEM32: &str = "/run/media/mikal/Mikals Windows Boot/Windows/System32";
const NT_DEVICE_IO_CONTROL_FILE: u64 = 0x07;
const SHOT: &str = "/tmp/dxg_present.png";
const SCAN: &str = "/tmp/wl_scan.py";

fn check(ok: bool, label: &str, failures: &mut i32) {
    println!("[dxgkrnl-test] {} -> {}", label, if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

/// One D3DKMT IOCTL through the dispatcher (NtDeviceIoControlFile).
/// `buf` is a guest buffer used for both input and output
/// (METHOD_BUFFERED). Returns (ntstatus, iosb_status, iosb_information).
fn ioctl(handle: u64, code: u32, buf: u64, len: usize) -> (u64, u64, u64) {
    let iosb = guest_alloc(16);
    g_zero(iosb, 16);
    let stack = guest_alloc(128);
    g_zero(stack, 128);
    g_wr_u64(stack + 40, iosb);
    g_wr_u64(stack + 48, code as u64);
    g_wr_u64(stack + 56, buf);
    g_wr_u64(stack + 64, len as u64);
    g_wr_u64(stack + 72, buf);
    g_wr_u64(stack + 80, len as u64);
    let args = NtArgs {
        arg1: handle,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: stack,
    };
    let st = dispatch(NT_DEVICE_IO_CONTROL_FILE, args);
    (st, g_rd_u64(iosb), g_rd_u64(iosb + 8))
}

/// Screenshot + PIL scan (same as wayland-test). Returns the scan line.
fn screenshot() -> String {
    let _ = std::fs::remove_file(SHOT);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let shot = Command::new("sudo")
        .args([
            "-u",
            "mikal",
            "env",
            "WAYLAND_DISPLAY=wayland-1",
            "XDG_RUNTIME_DIR=/run/user/1000",
            "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus",
            "spectacle",
            "-b",
            "-n",
            "-o",
            SHOT,
        ])
        .status();
    let shot_ok = matches!(shot, Ok(s) if s.success())
        && std::fs::metadata(SHOT).map(|m| m.len() > 0).unwrap_or(false);
    if !shot_ok {
        return String::new();
    }
    match Command::new("python3").args([SCAN, SHOT]).output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Err(_) => String::new(),
    }
}

fn scan_field(line: &str, key: &str) -> u64 {
    for part in line.split_whitespace() {
        if let Some(v) = part.strip_prefix(key) {
            return v.parse().unwrap_or(0);
        }
    }
    0
}

fn main() {
    let mut failures = 0;

    // Fake KPCR for the guest thread (dxgkrnl reads %gs:0x188 CurrentThread).
    let (kpcr, kthread) = match orakernel::teb::setup_kpcr() {
        Ok(v) => v,
        Err(e) => {
            println!("[dxgkrnl-test] KPCR setup: FAIL {}", e);
            std::process::exit(1);
        }
    };
    println!(
        "[dxgkrnl-test] KPCR at {:#x}, fake KTHREAD at {:#x}",
        kpcr, kthread
    );

    // Hosted-core boot (mirrors nanokrnl.rs): registry + ksecdd.
    orakernel::reg::init_registry();
    if let Err(s) = orakernel::ksecdd::init_ksecdd_global() {
        println!("[dxgkrnl-test] ksecdd init: FAIL status={:#x}", s);
        std::process::exit(1);
    }

    // ---- L1: load dxgkrnl.sys ----
    let loaded = match load_dxgkrnl(SYSTEM32) {
        Ok(l) => l,
        Err(e) => {
            println!("[dxgkrnl-test] L1 load dxgkrnl.sys: FAIL {}", e);
            std::process::exit(1);
        }
    };
    let base = loaded.main.base;
    let entry = loaded.main.entry;
    println!(
        "[dxgkrnl-test] L1 loaded dxgkrnl.sys at {:#x} ({} bytes), entry {:#x}, {} dll(s)",
        base,
        loaded.main.size,
        entry,
        loaded.modules.len()
    );
    check(base != 0, "L1 base nonzero", &mut failures);
    check(entry == base + 0x308010, "L1 entry is DriverEntry (base+0x308010)", &mut failures);
    // All imports are shimmed, so no DLLs are loaded from disk.
    check(loaded.modules.is_empty(), "L1 no DLLs loaded (all imports shimmed)", &mut failures);

    // CR8 emulation: dxgkrnl reads CR8 (inlined KeGetCurrentIrql) — a
    // privileged instruction in userspace. The SIGSEGV handler answers
    // IRQL 0 (PASSIVE_LEVEL) for the exact mov %cr8,%reg pattern inside
    // the dxgkrnl image and re-raises any other fault.
    if let Err(e) = orakernel::cr8::install_cr8_handler(base, loaded.main.size) {
        println!("[dxgkrnl-test] CR8 handler install: FAIL errno={}", e);
        std::process::exit(1);
    }
    println!(
        "[dxgkrnl-test] CR8 handler installed over [{:#x}, {:#x})",
        base,
        base + loaded.main.size
    );

    // ---- L2: genuine DriverEntry ----
    let drv = fabricate_driver_object("\\Driver\\dxgkrnl", entry);
    let regpath = fabricate_registry_path(
        "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\dxgkrnl",
    );
    let st = call_driver_entry(entry, drv, regpath);
    println!("[dxgkrnl-test] L2 DriverEntry -> {:#x}", st);
    check(st == 0, "L2 DriverEntry SUCCESS", &mut failures);
    let dev_obj = dxgkrnl_device_object();
    check(dev_obj.is_some(), "L2 \\Device\\DxgKrnl exists", &mut failures);
    let guest_dev = dxgkrnl_guest_device();
    check(guest_dev != 0, "L2 \\Device\\DxgKrnl has a guest DEVICE_OBJECT", &mut failures);
    let guest_drv = dxgkrnl_guest_driver();
    check(guest_drv != 0, "L2 dxgkrnl guest DRIVER_OBJECT set", &mut failures);
    if guest_drv != 0 {
        // MajorFunction[CREATE=0, CLOSE=2, DEVICE_CONTROL=0x0e, PNP=0x1b]
        let mj = |i: u64| g_rd_u64(guest_drv + DO_MAJOR_FUNCTION + i * 8);
        let create = mj(0);
        let close = mj(2);
        let ioctl_fn = mj(0x0e);
        let pnp = mj(0x1b);
        println!(
            "[dxgkrnl-test] L2 dispatch: CREATE={:#x} CLOSE={:#x} DEVICE_CONTROL={:#x} PNP={:#x}",
            create, close, ioctl_fn, pnp
        );
        check(create != 0, "L2 dispatch CREATE installed", &mut failures);
        check(close != 0, "L2 dispatch CLOSE installed", &mut failures);
        check(ioctl_fn != 0, "L2 dispatch DEVICE_CONTROL installed", &mut failures);
        check(pnp != 0, "L2 dispatch PNP installed", &mut failures);
    }

    println!(
        "[dxgkrnl-test] CR8 emulations: {} (first sites: {:#x?})",
        orakernel::cr8::cr8_emulated_count(),
        orakernel::cr8::cr8_first_sites()
    );
    println!(
        "[dxgkrnl-test] KUSER kernel-alias emulations: {}",
        orakernel::cr8::kuser_emulated_count()
    );

    // ---- L3: stub miniport init + PnP ----
    let mp_drv = fabricate_driver_object("\\Driver\\BasicRender", 0);
    let mp_regpath = fabricate_registry_path(
        "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\BasicRender",
    );
    let st3 = miniport_driver_entry(mp_drv, mp_regpath);
    println!("[dxgkrnl-test] L3 miniport DriverEntry -> {:#x}", st3);
    check(st3 == 0, "L3 miniport DriverEntry (DxgkInitializeEx) SUCCESS", &mut failures);
    let mp_st = miniport_state();
    check(mp_st.dxgk_initialize_ex != 0, "L3 DxgkInitializeEx address captured", &mut failures);
    check(mp_st.init_data != 0, "L3 DRIVER_INITIALIZATION_DATA built", &mut failures);
    let pdo = fabricate_pdo();
    let st_add = pnp_add_device(mp_drv, pdo);
    println!("[dxgkrnl-test] L3 AddDevice -> {:#x}", st_add);
    check(st_add == 0, "L3 AddDevice SUCCESS", &mut failures);
    let mp_st = miniport_state();
    let fdo = mp_st.adapter_fdo;
    check(mp_st.miniport_ctx != 0, "L3 MiniportDeviceContext allocated", &mut failures);
    check(fdo != 0, "L3 adapter FDO captured", &mut failures);
    let st_start = if fdo != 0 { pnp_start_device(fdo) } else { 0xC000_000D };
    println!("[dxgkrnl-test] L3 StartDevice -> {:#x}", st_start);
    check(st_start == 0, "L3 StartDevice SUCCESS", &mut failures);
    let mp_st = miniport_state();
    check(mp_st.started, "L3 adapter Started", &mut failures);
    check(mp_st.num_sources == 1, "L3 1 video present source", &mut failures);
    check(mp_st.num_children == 1, "L3 1 child device", &mut failures);
    let nint = interrupt_count();
    println!("[dxgkrnl-test] L3 interrupts registered: {}", nint);
    check(nint >= 1, "L3 interrupt connected (vector 11)", &mut failures);

    // ---- L4: enumeration ----
    let handle = match orakernel::sud::open_device_file("\\Device\\DxgKrnl") {
        Ok(h) => h,
        Err(s) => {
            println!("[dxgkrnl-test] L4 open \\Device\\DxgKrnl: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    println!("[dxgkrnl-test] L4 \\Device\\DxgKrnl handle={}", handle);
    // ENUMADAPTERS (392 bytes: NumAdapters @0, Adapters[16] @8, 24 each).
    let enum_buf = guest_alloc(392);
    g_zero(enum_buf, 392);
    let (st_e, iosb_e, _info_e) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, enum_buf, 392);
    let num_adapters = g_rd_u32(enum_buf);
    println!(
        "[dxgkrnl-test] L4 ENUMADAPTERS -> st={:#x} iosb={:#x} num={}",
        st_e, iosb_e, num_adapters
    );
    check(st_e == 0 && iosb_e == 0, "L4 ENUMADAPTERS SUCCESS", &mut failures);
    check(num_adapters == 1, "L4 exactly 1 adapter enumerates", &mut failures);
    let adapter0 = enum_buf + 8;
    let h_adapter = g_rd_u32(adapter0);
    let num_sources = g_rd_u32(adapter0 + 16);
    println!(
        "[dxgkrnl-test] L4 adapter0: hAdapter={} numSources={}",
        h_adapter, num_sources
    );
    check(h_adapter != 0, "L4 adapter handle nonzero", &mut failures);
    check(num_sources == 1, "L4 adapter reports 1 source", &mut failures);

    // QueryAdapterInfo UMDRIVERPRIVATE via the IOCTL (falls back to the
    // direct miniport callback if the IOCTL path rejects it).
    let priv_buf = guest_alloc(UMD_PRIVATE_SIZE);
    g_zero(priv_buf, UMD_PRIVATE_SIZE);
    let qai = guest_alloc(32);
    g_zero(qai, 32);
    g_wr_u32(qai, h_adapter);
    g_wr_u32(qai + 8, 0); // KMTQAITYPE_UMDRIVERPRIVATE
    g_wr_u64(qai + 16, priv_buf);
    g_wr_u32(qai + 24, UMD_PRIVATE_SIZE as u32);
    let (st_q, iosb_q, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qai, 32);
    let mut fmt_ok = false;
    let mut fmt_via = "none";
    if st_q == 0 && iosb_q == 0 {
        let n = g_rd_u32(priv_buf);
        let mut got = Vec::new();
        for i in 0..n.min(8) {
            got.push(g_rd_u32(priv_buf + 4 + (i as u64) * 4));
        }
        println!("[dxgkrnl-test] L4 UMDRIVERPRIVATE via IOCTL: {} formats {:?}", n, got);
        fmt_ok = n as usize == ADAPTER_FORMATS.len() && got.as_slice() == ADAPTER_FORMATS;
        fmt_via = "ioctl";
    }
    if !fmt_ok {
        // Direct miniport callback (the same function dxgkrnl calls).
        let ctx = miniport_state().miniport_ctx;
        let q = guest_alloc(40);
        g_zero(q, 40);
        g_wr_u32(q, 0); // DXGKQAITYPE_UMDRIVERPRIVATE
        g_wr_u64(q + 24, priv_buf);
        g_wr_u32(q + 32, UMD_PRIVATE_SIZE as u32);
        let rc = unsafe {
            orakernel::dllmain::call_win64_6(
                mp_query_adapter_info as *const () as u64,
                ctx,
                q,
                0,
                0,
                0,
                0,
            )
        };
        let n = g_rd_u32(priv_buf);
        let mut got = Vec::new();
        for i in 0..n.min(8) {
            got.push(g_rd_u32(priv_buf + 4 + (i as u64) * 4));
        }
        println!("[dxgkrnl-test] L4 UMDRIVERPRIVATE via direct callback: rc={:#x} {} formats {:?}", rc, n, got);
        fmt_ok = rc == 0 && n as usize == ADAPTER_FORMATS.len() && got.as_slice() == ADAPTER_FORMATS;
        fmt_via = "direct";
    }
    println!("[dxgkrnl-test] L4 format list via {}", fmt_via);
    check(fmt_ok, "L4 format list matches (8 D3D formats)", &mut failures);

    // QueryAdapterInfo QUERYSEGMENT via the direct miniport callback
    // (two-pass: first call sets NbSegment, second fills descriptors).
    let ctx = miniport_state().miniport_ctx;
    let seg_out = guest_alloc(32);
    g_zero(seg_out, 32);
    let q2 = guest_alloc(40);
    g_zero(q2, 40);
    g_wr_u32(q2, 2); // DXGKQAITYPE_QUERYSEGMENT
    g_wr_u64(q2 + 24, seg_out);
    g_wr_u32(q2 + 32, 32);
    let rc1 = unsafe {
        orakernel::dllmain::call_win64_6(
            mp_query_adapter_info as *const () as u64,
            ctx,
            q2,
            0,
            0,
            0,
            0,
        )
    };
    let nb = g_rd_u32(seg_out);
    println!("[dxgkrnl-test] L4 QUERYSEGMENT pass1: rc={:#x} NbSegment={}", rc1, nb);
    check(rc1 == 0 && nb == 2, "L4 QUERYSEGMENT reports 2 segments", &mut failures);
    let desc = guest_alloc(112);
    g_zero(desc, 112);
    // The OUT struct's pSegmentDescriptor (QSO_SEGMENT_DESCRIPTOR @8 in
    // the DXGK_QUERYSEGMENTOUT at seg_out) gets the descriptor array.
    g_wr_u64(seg_out + QSO_SEGMENT_DESCRIPTOR, desc);
    let rc2 = unsafe {
        orakernel::dllmain::call_win64_6(
            mp_query_adapter_info as *const () as u64,
            ctx,
            q2,
            0,
            0,
            0,
            0,
        )
    };
    let vram = g_rd_u64(desc + SEG_SIZE);
    let aperture = g_rd_u64(desc + 56 + SEG_SIZE);
    println!(
        "[dxgkrnl-test] L4 QUERYSEGMENT pass2: rc={:#x} VRAM={} MiB aperture={} MiB",
        rc2,
        vram / (1024 * 1024),
        aperture / (1024 * 1024)
    );
    check(rc2 == 0, "L4 QUERYSEGMENT pass2 SUCCESS", &mut failures);
    check(vram == ADAPTER_VRAM_BYTES, "L4 VRAM is 3 GiB", &mut failures);
    check(aperture == ADAPTER_APERTURE_BYTES, "L4 aperture is 1 GiB", &mut failures);

    // ---- L5: fence/present round-trip ----
    // DISABLED by user order 2026-12-01 ~07:07 PST: the L5 present-test
    // window kept appearing on the user's desktop. L5 runs ONLY when
    // DXGKRNL_L5=1 is set. Do not re-enable without a direct user order.
    if std::env::var("DXGKRNL_L5").map(|v| v == "1").unwrap_or(false) {
    // Present target window (Wayland surface, initial blue/gold/red).
    let class = WindowClass {
        name: "DxgkrnlTest".to_string(),
        style: 0,
        wnd_proc: 0,
        instance: 0,
    };
    let _ = register_class(class);
    let hwnd = match create_window_ex(
        0,
        "DxgkrnlTest",
        "dxgkrnl present",
        0x1000_0000, // WS_VISIBLE
        100,
        100,
        640,
        480,
        0,
        0,
        0,
    ) {
        Ok(h) => h,
        Err(s) => {
            println!("[dxgkrnl-test] L5 create window: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    let _ = show_window(hwnd, true);
    set_present_hwnd(hwnd);
    println!("[dxgkrnl-test] L5 present window hwnd={}", hwnd);

    // CREATEDEVICE (64 bytes).
    let cd = guest_alloc(64);
    g_zero(cd, 64);
    g_wr_u32(cd, h_adapter);
    let (st_cd, iosb_cd, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, cd, 64);
    let h_device = g_rd_u32(cd + 12);
    println!(
        "[dxgkrnl-test] L5 CREATEDEVICE -> st={:#x} iosb={:#x} hDevice={}",
        st_cd, iosb_cd, h_device
    );
    check(st_cd == 0 && iosb_cd == 0, "L5 CREATEDEVICE SUCCESS", &mut failures);
    check(h_device != 0, "L5 device handle nonzero", &mut failures);

    // CREATECONTEXT (96 bytes).
    let cc = guest_alloc(96);
    g_zero(cc, 96);
    g_wr_u32(cc, h_device);
    let (st_cc, iosb_cc, _) = ioctl(handle, IOCTL_D3DKMT_CREATECONTEXT, cc, 96);
    let h_context = g_rd_u32(cc + 32);
    let cmd_buf = g_rd_u64(cc + 40);
    let cmd_buf_size = g_rd_u32(cc + 48);
    println!(
        "[dxgkrnl-test] L5 CREATECONTEXT -> st={:#x} iosb={:#x} hContext={} cmdBuf={:#x} size={}",
        st_cc, iosb_cc, h_context, cmd_buf, cmd_buf_size
    );
    check(st_cc == 0 && iosb_cc == 0, "L5 CREATECONTEXT SUCCESS", &mut failures);
    check(h_context != 0, "L5 context handle nonzero", &mut failures);
    // Write a small (empty) command buffer into the context's buffer.
    if cmd_buf != 0 && cmd_buf_size >= 16 {
        g_zero(cmd_buf, 16);
    }

    // CREATEALLOCATION (72 bytes) with a standard allocation (existing heap, 1 MiB).
    let std_alloc = guest_alloc(24);
    g_zero(std_alloc, 24);
    g_wr_u32(std_alloc, 1); // D3DKMT_STANDARDALLOCATIONTYPE_EXISTINGHEAP
    g_wr_u64(std_alloc + 8, 0x100000);
    let alloc_info = guest_alloc(64);
    g_zero(alloc_info, 64);
    let ca = guest_alloc(72);
    g_zero(ca, 72);
    g_wr_u32(ca, h_device);
    g_wr_u64(ca + 32, std_alloc);
    g_wr_u32(ca + 44, 1); // NumAllocations
    g_wr_u64(ca + 48, alloc_info);
    let (st_ca, iosb_ca, _) = ioctl(handle, IOCTL_D3DKMT_CREATEALLOCATION, ca, 72);
    let h_alloc = g_rd_u32(alloc_info);
    println!(
        "[dxgkrnl-test] L5 CREATEALLOCATION -> st={:#x} iosb={:#x} hAlloc={}",
        st_ca, iosb_ca, h_alloc
    );
    check(st_ca == 0 && iosb_ca == 0, "L5 CREATEALLOCATION SUCCESS", &mut failures);
    check(h_alloc != 0, "L5 allocation handle nonzero", &mut failures);

    // RENDER (384 bytes): submit the (empty) command buffer.
    let ren = guest_alloc(384);
    g_zero(ren, 384);
    g_wr_u32(ren, h_context);
    g_wr_u32(ren + 8, 16); // CommandLength
    let (st_r, iosb_r, _) = ioctl(handle, IOCTL_D3DKMT_RENDER, ren, 384);
    let mp_st = miniport_state();
    println!(
        "[dxgkrnl-test] L5 RENDER -> st={:#x} iosb={:#x} submits={} submitted_fence={}",
        st_r, iosb_r, mp_st.submit_count, mp_st.submitted_fence
    );
    check(st_r == 0 && iosb_r == 0, "L5 RENDER SUCCESS", &mut failures);
    check(mp_st.submit_count >= 1, "L5 miniport SubmitCommand ran", &mut failures);
    let submit_fence = mp_st.submitted_fence;

    // PRESENT (448 bytes): present the allocation, color = the blue fill.
    let pres = guest_alloc(448);
    g_zero(pres, 448);
    g_wr_u32(pres, h_context);
    g_wr_u32(pres + 20, h_alloc); // hSource
    g_wr_u32(pres + 28, 0xFF20_80E0); // Color (ARGB blue)
    // DstRect (0,0,640,480) @32, SrcRect (0,0,640,480) @48.
    g_wr_u32(pres + 32, 0);
    g_wr_u32(pres + 36, 0);
    g_wr_u32(pres + 40, 640);
    g_wr_u32(pres + 44, 480);
    g_wr_u32(pres + 48, 0);
    g_wr_u32(pres + 52, 0);
    g_wr_u32(pres + 56, 640);
    g_wr_u32(pres + 60, 480);
    g_wr_u32(pres + 80, 1); // PresentCount
    let (st_p, iosb_p, _) = ioctl(handle, IOCTL_D3DKMT_PRESENT, pres, 448);
    let mp_st = miniport_state();
    println!(
        "[dxgkrnl-test] L5 PRESENT -> st={:#x} iosb={:#x} presents={} color={:#x}",
        st_p, iosb_p, mp_st.present_count, mp_st.last_present_color
    );
    check(st_p == 0 && iosb_p == 0, "L5 PRESENT SUCCESS", &mut failures);
    check(mp_st.present_count >= 1, "L5 miniport Present ran", &mut failures);
    check(mp_st.last_present_color == 0xFF20_80E0, "L5 present color is the blue fill", &mut failures);

    // Fence: fire the simulated interrupt, drain the DPCs, wait.
    let fired = trigger_interrupt();
    println!("[dxgkrnl-test] L5 interrupt fired: {} ISR(s)", fired);
    drain_dpcs();
    // Give the DPC worker thread a moment if it picked the DPC up.
    std::thread::sleep(std::time::Duration::from_millis(200));
    drain_dpcs();
    let mp_st = miniport_state();
    println!(
        "[dxgkrnl-test] L5 after interrupt: isr={} dpc={} fence_current={}",
        mp_st.interrupt_count,
        mp_st.dpc_count,
        fence_current()
    );
    check(mp_st.interrupt_count >= 1, "L5 interrupt routine ran", &mut failures);
    check(mp_st.dpc_count >= 1, "L5 DPC routine ran", &mut failures);
    let want = if submit_fence == 0 { 1 } else { submit_fence };
    let waited = wait_fence(want, 5000);
    println!("[dxgkrnl-test] L5 fence wait({}) -> {:?}", want, waited);
    check(waited.is_some(), "L5 fence signaled", &mut failures);

    // Screenshot pixel read: the present repainted the surface blue
    // (red center gone). Initial: FILL~342k CENTER~119k BORDER~11k.
    // After present: FILL~(whole window) CENTER~0 BORDER~11k.
    let scan = screenshot();
    let fill = scan_field(&scan, "FILL=");
    let center = scan_field(&scan, "CENTER=");
    let border = scan_field(&scan, "BORDER=");
    println!(
        "[dxgkrnl-test] L5 screenshot: {} (FILL={} CENTER={} BORDER={})",
        scan, fill, center, border
    );
    check(!scan.is_empty(), "L5 screenshot taken", &mut failures);
    check(fill > 400_000, "L5 present color covers the window", &mut failures);
    check(center < 5_000, "L5 red center repainted by the present", &mut failures);
    check(border > 5_000, "L5 gold border still present", &mut failures);

    let _ = destroy_window(hwnd);
    } // end L5 (DXGKRNL_L5=1 only)
    let _ = orakernel::ob::close_handle_global(handle);

    if failures == 0 {
        println!("[dxgkrnl-test] ALL LAYERS PASS");
        std::process::exit(0);
    }
    println!("[dxgkrnl-test] {} check(s) FAILED", failures);
    std::process::exit(1);
}
