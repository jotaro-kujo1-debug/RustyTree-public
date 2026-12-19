/*
 * Copyright (c) 2025 BarrerSoftware
 * Licensed under BarrerSoftware License (BSL) v1.0
 * If it's free, it's free. Period.
 * 
 * PE Loader Implementation
 */

#define _GNU_SOURCE
#include "pe-loader/pe_loader.h"
#include "pe-loader/pe_parser.h"
#include "pe-loader/pe_format.h"
#include "win32-api/win32_api.h"
#include "win32-api/win32_teb.h"
#include "shared/lsw_kernel_client.h"
#include "lsw_log.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <unistd.h>
#include <errno.h>
#include <signal.h>
#include <execinfo.h>
#include <ucontext.h>
#include <setjmp.h>
#include <ctype.h>
#include <pthread.h>
#include <time.h>

/* Main thread ID — crashes in other threads don't kill the process */
static pthread_t g_main_thread_id = 0;

/* TLS callbacks stored globally so new threads can receive DLL_THREAD_ATTACH.
 * Filled by pe_process_tls_callbacks(); consumed by pe_call_tls_thread_attach(). */
#define LSW_MAX_TLS_CALLBACKS 32
static pe_tls_callback_t g_tls_callbacks[LSW_MAX_TLS_CALLBACKS];
static int               g_tls_callback_count = 0;
static void*             g_tls_cb_image_base  = NULL;

/* Next free TLS slot index for chain-loaded DLLs.
 * Slot 0 is reserved for the main executable; DLLs are assigned 1, 2, ... */
static int g_next_dll_tls_slot = 1;

/* Forward declaration — defined after pe_process_tls_callbacks */
static void pe_process_chain_dll_tls(void);

/* DllMain crash recovery for chain-loaded DLLs.
 * DllMain may crash if it accesses OS objects unavailable on Linux.
 * We wrap each DllMain call with sigsetjmp so a crash is survivable. */
static __thread volatile int g_in_chain_dllmain = 0;
static __thread sigjmp_buf   g_chain_dllmain_recovery;

/* TEMP DIAG (catch-the-writer lane, 2026-11-29): address of the tracked
 * bcryptPrimitives IAT slot, set by diag_bcrypt_slot. The crash handler
 * reads it at fault time. REMOVE after the writer is found. */
static volatile void* g_diag_slot_addr = NULL;

static void chain_dllmain_sighandler(int sig, siginfo_t *si, void *ctx)
{
    if (g_in_chain_dllmain) {
#ifdef __x86_64__
        ucontext_t *uc = (ucontext_t *)ctx;
        if (uc) {
            /* TEMP DIAG (catch-the-writer lane, 2026-11-29): log RSP and the
             * return address on the stack. For a faulting indirect call the
             * CPU has already pushed the return address, so [RSP] names the
             * exact call site that jumped to the bad RIP. REMOVE after the
             * writer is found. */
            uint64_t rsp = (uint64_t)(unsigned long long)uc->uc_mcontext.gregs[REG_RSP];
            uint64_t retaddr = 0;
            if (rsp && (rsp & 0x7) == 0)
                retaddr = *(uint64_t*)(uintptr_t)rsp;
            /* TEMP DIAG: slot value AT FAULT TIME, from the tracked slot
             * address (set by diag_bcrypt_slot). This is the decisive read:
             * it tells us whether the slot actually holds the bad value
             * when the call jumps, or whether the call read something else. */
            uint64_t slot_at_fault = 0;
            if (g_diag_slot_addr)
                slot_at_fault = *(uint64_t*)g_diag_slot_addr;
            LSW_LOG_WARN("DLL chain: DllMain crash — sig=%d addr=%p RIP=0x%llx RBX=0x%llx RCX=0x%llx RDI=0x%llx RSI=0x%llx RSP=0x%llx ret=[RSP]=0x%llx slot@fault=0x%llx (slot_addr=%p)",
                sig, si ? si->si_addr : NULL,
                (unsigned long long)uc->uc_mcontext.gregs[REG_RIP],
                (unsigned long long)uc->uc_mcontext.gregs[REG_RBX],
                (unsigned long long)uc->uc_mcontext.gregs[REG_RCX],
                (unsigned long long)uc->uc_mcontext.gregs[REG_RDI],
                (unsigned long long)uc->uc_mcontext.gregs[REG_RSI],
                (unsigned long long)rsp,
                (unsigned long long)retaddr,
                (unsigned long long)slot_at_fault,
                g_diag_slot_addr);
        }
#endif
        siglongjmp(g_chain_dllmain_recovery, 1);
    }
    /* Not in a chain DllMain — restore default and re-raise so the main
     * signal handler can process the fault normally. */
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = SIG_DFL;
    sigaction(sig, &sa, NULL);
    raise(sig);
}

// ============================================================================
// DLL chain loader — real DLL search & export resolution
// ============================================================================

/* Forward declaration — implementation after pe_resolve_imports */
static const char* apiset_resolve(const char* dll_name);

/*
 * Search paths for real Windows DLL files, in priority order.
 * Users can place DLL files (from a Windows installation, Wine, or the
 * official Windows Compatibility Toolkit) in any of these locations.
 * Set LSW_SYSTEM32 env var to override the default search paths.
 */
#define LSW_MAX_DLL_SEARCH_PATHS 8
#define LSW_MAX_LOADED_DLLS      64

typedef struct {
    char   dll_name[64];    /* lower-cased DLL name, e.g. "msvcrt.dll" */
    void*  image_base;
    size_t image_size;
    pe_file_t pe;
} lsw_loaded_dll_t;

static lsw_loaded_dll_t g_loaded_dlls[LSW_MAX_LOADED_DLLS];
static int g_loaded_dll_count = 0;

/* Directory of the main EXE being run (set via pe_set_exe_dir) */
char g_exe_dir[1024] = {0};

void pe_set_exe_dir(const char* dir)
{
    if (dir && dir[0])
        snprintf(g_exe_dir, sizeof(g_exe_dir), "%s", dir);
}

/* Case-insensitive DLL name match */
static int dll_name_eq(const char* a, const char* b) {
    while (*a && *b) {
        if (tolower((unsigned char)*a) != tolower((unsigned char)*b))
            return 0;
        a++; b++;
    }
    return *a == '\0' && *b == '\0';
}

/* Build search paths from environment or defaults */
static int build_dll_search_paths(char paths[][512], int max_paths)
{
    int n = 0;
    const char* env_path = getenv("LSW_SYSTEM32");

    /* User-specified path takes priority */
    if (env_path && env_path[0] && n < max_paths) {
        snprintf(paths[n++], 512, "%s", env_path);
    }

    /* LSW_DLL_PATH — colon-separated list of extra search dirs (like LD_LIBRARY_PATH) */
    const char* dll_path_env = getenv("LSW_DLL_PATH");
    if (dll_path_env && dll_path_env[0]) {
        char tmp[4096];
        snprintf(tmp, sizeof(tmp), "%s", dll_path_env);
        char* tok = strtok(tmp, ":");
        while (tok && n < max_paths) {
            snprintf(paths[n++], 512, "%s", tok);
            tok = strtok(NULL, ":");
        }
    }

    /* Exe directory — DLLs that ship alongside the game/app */
    if (g_exe_dir[0] && n < max_paths) {
        snprintf(paths[n++], 512, "%s", g_exe_dir);
    }

    const char* home = getenv("HOME");
    if (!home) home = "/root";

    /* ~/.lsw/system32/ — LSW-specific Windows files */
    if (n < max_paths) snprintf(paths[n++], 512, "%s/.lsw/system32", home);
    /* ~/.wine/drive_c/windows/system32/ — Wine installation */
    if (n < max_paths) snprintf(paths[n++], 512, "%s/.wine/drive_c/windows/system32", home);
    /* /opt/lsw/system32/ — system-wide installation */
    if (n < max_paths) snprintf(paths[n++], 512, "/opt/lsw/system32");
    /* /usr/share/lsw/system32/ — package manager installation */
    if (n < max_paths) snprintf(paths[n++], 512, "/usr/share/lsw/system32");

    return n;
}

/* Look up an already-loaded DLL by name */
static lsw_loaded_dll_t* find_loaded_dll(const char* dll_name)
{
    for (int i = 0; i < g_loaded_dll_count; i++) {
        if (dll_name_eq(g_loaded_dlls[i].dll_name, dll_name))
            return &g_loaded_dlls[i];
    }
    return NULL;
}

/* Resolve a named export from a loaded DLL image */
static void* resolve_export_from_dll(lsw_loaded_dll_t* dll, const char* func_name)
{
    pe_data_directory_t* exp_dir = pe_get_data_directory(&dll->pe, PE_DIR_EXPORT);
    if (!exp_dir || !exp_dir->VirtualAddress) return NULL;

    pe_export_directory_t* exp = (pe_export_directory_t*)(
        (uint8_t*)dll->image_base + exp_dir->VirtualAddress);

    uint32_t* name_ptrs = (uint32_t*)((uint8_t*)dll->image_base + exp->AddressOfNames);
    uint16_t* ordinals  = (uint16_t*)((uint8_t*)dll->image_base + exp->AddressOfNameOrdinals);
    uint32_t* functions = (uint32_t*)((uint8_t*)dll->image_base + exp->AddressOfFunctions);

    for (uint32_t i = 0; i < exp->NumberOfNames; i++) {
        const char* name = (const char*)((uint8_t*)dll->image_base + name_ptrs[i]);
        if (func_name && strcmp(name, func_name) == 0) {
            uint32_t rva = functions[ordinals[i]];
            return (void*)((uint8_t*)dll->image_base + rva);
        }
    }
    return NULL;
}

/* TEMP DIAG (catch-the-writer lane, 2026-11-29): track the bcryptPrimitives
 * DisableThreadLibraryCalls IAT slot (RVA 0x67340). The slot is resolved
 * correctly to KERNEL32+0x20640 during import resolution, yet at DllMain
 * call time it holds 0xaed14. This prints its value at each loader stage
 * so the flip window is identified. REMOVE after the writer is found. */
static void diag_bcrypt_slot(const char* stage, void* image_base, size_t image_size)
{
    if (0x67340 + 8 <= image_size) {
        g_diag_slot_addr = (uint8_t*)image_base + 0x67340;
        uint64_t v = *(uint64_t*)((uint8_t*)image_base + 0x67340);
        /* TEMP DIAG: also read kernel32's own IAT slot 0x82550 (the target
         * of the DisableThreadLibraryCalls jump thunk at kernel32 RVA
         * 0x20640). The bcrypt slot points at the thunk; the thunk jumps
         * through the k32 slot. If the k32 slot holds 0xaed14 here, the
         * thunk is what jumps to 0xaed14. */
        uint64_t kv = 0;
        lsw_loaded_dll_t* k32 = find_loaded_dll("kernel32.dll");
        if (k32 && k32->image_base && 0x82550 + 8 <= k32->image_size)
            kv = *(uint64_t*)((uint8_t*)k32->image_base + 0x82550);
        LSW_LOG_WARN("DIAG bcrypt slot[0x67340] %s = 0x%llx k32slot[0x82550]=0x%llx", stage,
                     (unsigned long long)v, (unsigned long long)kv);
    }
}

/* Load a real DLL file from disk, map it, and register it in g_loaded_dlls */
static lsw_loaded_dll_t* load_real_dll(const char* dll_name)
{
    char search_paths[LSW_MAX_DLL_SEARCH_PATHS][512];
    int  n_paths;
    char filepath[640];

    /* Already at capacity? */
    if (g_loaded_dll_count >= LSW_MAX_LOADED_DLLS) {
        LSW_LOG_WARN("DLL chain: table full (%d), cannot load %s",
                     LSW_MAX_LOADED_DLLS, dll_name);
        return NULL;
    }

    n_paths = build_dll_search_paths(search_paths, LSW_MAX_DLL_SEARCH_PATHS);

    for (int p = 0; p < n_paths; p++) {
        snprintf(filepath, sizeof(filepath), "%s/%s", search_paths[p], dll_name);
        /* Try exact case first, then lower-cased */
        struct stat st;
        if (stat(filepath, &st) != 0) {
            /* Try lower-cased filename */
            char lower_name[64];
            size_t j;
            for (j = 0; dll_name[j] && j < sizeof(lower_name) - 1; j++)
                lower_name[j] = (char)tolower((unsigned char)dll_name[j]);
            lower_name[j] = '\0';
            snprintf(filepath, sizeof(filepath), "%s/%s", search_paths[p], lower_name);
            if (stat(filepath, &st) != 0)
                continue;
        }

        /* Found the file — load it */
        int fd = open(filepath, O_RDONLY);
        if (fd < 0) continue;

        off_t file_size = lseek(fd, 0, SEEK_END);
        lseek(fd, 0, SEEK_SET);
        if (file_size <= 0) { close(fd); continue; }

        void* file_data = mmap(NULL, (size_t)file_size, PROT_READ,
                               MAP_PRIVATE, fd, 0);
        close(fd);
        if (file_data == MAP_FAILED) continue;

        /* Parse the DLL PE headers */
        lsw_loaded_dll_t* slot = &g_loaded_dlls[g_loaded_dll_count];
        memset(slot, 0, sizeof(*slot));

        if (!pe_parse_file(&slot->pe, file_data, (size_t)file_size)) {
            LSW_LOG_WARN("DLL chain: pe_parse_file failed for %s", filepath);
            munmap(file_data, (size_t)file_size);
            continue;
        }

        /* Allocate memory for the DLL image */
        size_t image_size = slot->pe.is_64bit
            ? slot->pe.nt_headers64->OptionalHeader.SizeOfImage
            : slot->pe.nt_headers32->OptionalHeader.SizeOfImage;

        /* PE headers are NOT sections — copy them explicitly first */
        size_t hdr_size = slot->pe.is_64bit
            ? slot->pe.nt_headers64->OptionalHeader.SizeOfHeaders
            : slot->pe.nt_headers32->OptionalHeader.SizeOfHeaders;

        void* image_base = mmap(NULL, image_size,
                                PROT_READ | PROT_WRITE | PROT_EXEC,
                                MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (image_base == MAP_FAILED) {
            munmap(file_data, (size_t)file_size);
            continue;
        }

        /* Copy PE header to image base */
        if (hdr_size > (size_t)file_size) hdr_size = (size_t)file_size;
        memcpy(image_base, file_data, hdr_size);

        /* Copy sections */
        for (uint16_t s = 0; s < slot->pe.num_sections; s++) {
            pe_section_header_t* sec = &slot->pe.sections[s];
            if (sec->SizeOfRawData == 0) continue;
            void* dst = (uint8_t*)image_base + sec->VirtualAddress;
            void* src = (uint8_t*)file_data  + sec->PointerToRawData;
            size_t copy_sz = sec->SizeOfRawData < sec->VirtualSize
                           ? sec->SizeOfRawData : sec->VirtualSize;
            memcpy(dst, src, copy_sz);
        }

        munmap(file_data, (size_t)file_size);

        slot->image_base = image_base;
        slot->image_size = image_size;

        /* Re-parse PE from image_base now that file_data is freed — this updates
         * all internal pointers (nt_headers64, sections[], data directories, etc.)
         * to point into image_base instead of the freed file_data mapping. */
        if (!pe_parse_file(&slot->pe, image_base, image_size)) {
            LSW_LOG_WARN("DLL chain: re-parse of %s from image failed", dll_name);
            munmap(image_base, image_size);
            continue;
        }

        slot->image_base = image_base;
        slot->image_size = image_size;

        /* Apply base relocations so absolute addresses are correct.
         * pe_resolve_imports also needs a pe_image_t; build a transient one. */
        pe_image_t tmp_img;
        memset(&tmp_img, 0, sizeof(tmp_img));
        tmp_img.pe         = slot->pe;
        tmp_img.image_base = image_base;
        tmp_img.image_size = image_size;
        pe_apply_relocations(&tmp_img);
        if (dll_name_eq(dll_name, "bcryptprimitives.dll"))
            diag_bcrypt_slot("after-relocs", image_base, image_size);

        /* Register BEFORE resolving imports: a DLL's own import
         * table can name itself (or a DLL that names it back).
         * If it is not in g_loaded_dlls yet, find_loaded_dll
         * misses and load_real_dll recurses on the same file
         * until the stack blows out (cmd.exe: 842 loads of
         * api-ms-win-core-rtlsupport -> KERNEL32). The image
         * is mapped and its export table is readable already,
         * so resolving an export from the in-progress slot is
         * safe. */
        size_t k;
        for (k = 0; dll_name[k] && k < sizeof(slot->dll_name) - 1; k++)
            slot->dll_name[k] = (char)tolower((unsigned char)dll_name[k]);
        slot->dll_name[k] = '\0';
        g_loaded_dll_count++;
        LSW_LOG_INFO("DLL chain: loaded real %s from %s (base=%p, size=0x%zx)",
                     dll_name, filepath, image_base, image_size);

        /* Resolve this DLL's own import table (e.g. UnityPlayer needs d3d11, dxgi, etc.) */
        LSW_LOG_DEBUG("DLL chain: resolving imports of %s", dll_name);
        pe_resolve_imports(&tmp_img);
        pe_resolve_delay_imports(&tmp_img);
        pe_rebase_delay_iat(&tmp_img);
        /* TEMP DIAG: confirm this point is reached and what dll_name/size are. */
        LSW_LOG_WARN("DIAG post-imports dll=%s size=0x%zx", dll_name, image_size);
        if (dll_name_eq(dll_name, "bcryptprimitives.dll"))
            diag_bcrypt_slot("after-imports", image_base, image_size);
        if (dll_name_eq(dll_name, "kernel32.dll") && 0x82550 + 8 <= image_size) {
            uint64_t kv = *(uint64_t*)((uint8_t*)image_base + 0x82550);
            LSW_LOG_WARN("DIAG kernel32 slot[0x82550] after-imports = 0x%llx (0xaed14=UNRESOLVED on-disk value)",
                         (unsigned long long)kv);
        }

        /* Ensure TEB/GS is set up before calling DllMain.
         * DllMain runs during DLL chain-loading, before the main loader calls
         * win32_teb_init().  The C runtime inside the DLL immediately reads
         * TLS via gs:0x58 (TEB.ThreadLocalStoragePointer); if GS base = 0,
         * this faults at addr=0x58 (the literal offset into a NULL TEB).
         * win32_teb_init() is idempotent — safe to call multiple times. */
        {
            win32_teb_t* teb = win32_teb_get();
            if (!teb) {
                win32_teb_init();
                teb = win32_teb_get();
            }
            /* ThreadLocalStoragePointer (gs:0x58) must be non-NULL.
             * DllMain C-runtime init reads TLS[slot] via:
             *   mov %gs:0x58,%rax     ; returns ThreadLocalStoragePointer
             *   mov (%rax,%rbx,8),%rax ; returns TLS[rbx]
             * If the pointer is NULL the second instruction faults at addr=0.
             * pe_process_tls_callbacks() (called later) will replace this
             * temporary array with the real one after TLS sections are parsed. */
            if (teb && !teb->ThreadLocalStoragePointer) {
                void** tls_array = calloc(256, sizeof(void*));
                if (tls_array) {
                    /* Slot 0 = C-runtime TLS data block; 4KB covers all
                     * observed accesses (highest seen: offset 0x1c). */
                    tls_array[0] = calloc(1, 4096);
                    teb->ThreadLocalStoragePointer = tls_array;
                    LSW_LOG_DEBUG("DLL chain: installed minimal TLS array for DllMain "
                                  "(tls=%p, slot0=%p)", (void*)tls_array, tls_array[0]);
                }
            }
        }

        /* Call DllMain(hinstDLL, DLL_PROCESS_ATTACH, NULL) to let the DLL
         * initialize its global state.  Without this, C++ static objects and
         * global registries stay at their zero-initialized defaults, which
         * causes null-pointer crashes inside the DLL at runtime.
         *
         * Wrapped with sigsetjmp so a crashing DllMain (e.g. accessing kernel
         * objects or COM infrastructure that doesn't exist on Linux) doesn't
         * kill the process — we log the fault and continue with partial init. */
        uint32_t ep_rva = pe_get_entry_point(&slot->pe);
        if (ep_rva) {
            typedef int (__attribute__((ms_abi)) *dll_entry_fn)(void* hinstDLL,
                                                                 uint32_t fdwReason,
                                                                 void* lpvReserved);
            dll_entry_fn dll_entry = (dll_entry_fn)((uint8_t*)image_base + ep_rva);
            LSW_LOG_INFO("DLL chain: calling DllMain for %s at %p (rva 0x%x) DLL_PROCESS_ATTACH",
                         dll_name, (void*)dll_entry, ep_rva);

            struct sigaction sa_rec, sa_old_segv, sa_old_bus;
            memset(&sa_rec, 0, sizeof(sa_rec));
            sa_rec.sa_sigaction = chain_dllmain_sighandler;
            sa_rec.sa_flags = SA_SIGINFO;
            sigemptyset(&sa_rec.sa_mask);
            sigaction(SIGSEGV, &sa_rec, &sa_old_segv);
            sigaction(SIGBUS,  &sa_rec, &sa_old_bus);

            g_in_chain_dllmain = 1;
            if (sigsetjmp(g_chain_dllmain_recovery, 1) == 0) {
                if (dll_name_eq(dll_name, "bcryptprimitives.dll"))
                    diag_bcrypt_slot("before-DllMain", image_base, image_size);
                int r = dll_entry(image_base, 1 /* DLL_PROCESS_ATTACH */, NULL);
                if (dll_name_eq(dll_name, "bcryptprimitives.dll"))
                    diag_bcrypt_slot("after-DllMain-return", image_base, image_size);
                LSW_LOG_INFO("DLL chain: DllMain %s returned %d", dll_name, r);
            } else {
                if (dll_name_eq(dll_name, "bcryptprimitives.dll"))
                    diag_bcrypt_slot("after-DllMain-crash", image_base, image_size);
                LSW_LOG_WARN("DLL chain: DllMain %s crashed (SIGSEGV/SIGBUS) — "
                             "DLL partially initialized, continuing", dll_name);
            }
            g_in_chain_dllmain = 0;

            sigaction(SIGSEGV, &sa_old_segv, NULL);
            sigaction(SIGBUS,  &sa_old_bus,  NULL);
        }

        /* Post-load hook for mono-2.0-bdwgc.dll:
         * Unity's Mono does not call mono_install_image_loader() from its
         * own DllMain.  The PE-format image loader vtable therefore never gets
         * registered, so every subsequent mono_image_open() call fails with
         * "invalid CIL image" (init_image returns status=3 when the loader
         * list is empty).
         *
         * Workaround: resolve mono_install_image_loader from the loaded DLL
         * and call it ourselves with the address of mono's built-in PE vtable.
         *
         * The PE vtable lives in .rdata at RVA 0x60ba28 (VA 0x18060ba28 with
         * ImageBase 0x180000000).  After mapping, its runtime address is simply
         * image_base + RVA.  The match function (vtable[0]) checks that the
         * image's first two bytes are 'M','Z' — i.e. it's a PE/MZ file. */
        if (dll_name_eq(dll_name, "mono-2.0-bdwgc.dll")) {
            /* RVA of the PE-format MonoImageLoader vtable inside .rdata */
            static const uint32_t PE_VTABLE_RVA = 0x60ba28;
            void* pe_vtable = (void*)((uint8_t*)image_base + PE_VTABLE_RVA);

            void* install_fn = resolve_export_from_dll(slot, "mono_install_image_loader");
            if (install_fn) {
                typedef void (__attribute__((ms_abi)) *install_fn_t)(void* loader);
                LSW_LOG_INFO("Mono hook: calling mono_install_image_loader(%p) with PE vtable at RVA 0x%x",
                             pe_vtable, PE_VTABLE_RVA);
                ((install_fn_t)install_fn)(pe_vtable);
                LSW_LOG_INFO("Mono hook: mono_install_image_loader returned — PE loader registered");
            } else {
                LSW_LOG_WARN("Mono hook: could not resolve mono_install_image_loader — mscorlib will fail");
            }
        }

        return slot;
    }

    LSW_LOG_DEBUG("DLL chain: %s not found in any search path — using stubs", dll_name);
    return NULL;
}

/*
 * Resolve a Win32 import first from our stub table, then from any real
 * DLL files found on disk.  Returns NULL only if completely unresolved
 * (caller will install a generic stub so execution can continue).
 */
static void* resolve_import_with_dll_chain(const char* dll_name,
                                            const char* func_name)
{
    /* 1. Try our built-in Win32 API stubs (fast path, covers most apps) */
    void* addr = win32_api_resolve(dll_name, func_name);
    if (addr) return addr;

    /* 2. Check already-loaded real DLLs */
    lsw_loaded_dll_t* dll = find_loaded_dll(dll_name);
    if (!dll) {
        /* 3. Try loading the DLL from disk */
        dll = load_real_dll(dll_name);
    }

    if (dll) {
        addr = resolve_export_from_dll(dll, func_name);
        if (addr) {
            LSW_LOG_DEBUG("DLL chain: resolved %s!%s from real DLL → %p",
                          dll_name, func_name, addr);
            return addr;
        }
    }

    return NULL;
}

void pe_dll_chain_cleanup(void)
{
    for (int i = 0; i < g_loaded_dll_count; i++) {
        if (g_loaded_dlls[i].image_base)
            munmap(g_loaded_dlls[i].image_base, g_loaded_dlls[i].image_size);
    }
    g_loaded_dll_count = 0;
}


// SEH / Signal-based exception handling
// ============================================================================

// Windows exception codes mapped from Linux signals
#define WIN_EXCEPTION_ACCESS_VIOLATION   0xC0000005
#define WIN_EXCEPTION_ILLEGAL_INSTRUCTION 0xC000001D
#define WIN_EXCEPTION_INT_DIVIDE_BY_ZERO  0xC0000094
#define WIN_EXCEPTION_STACK_OVERFLOW      0xC00000FD
#define WIN_EXCEPTION_GUARD_PAGE          0x80000001

// Simple vectored exception handler type (mirrors Windows VEH signature)
typedef int (*lsw_veh_handler_t)(uint32_t exception_code, void* context);

#define LSW_MAX_VEH_HANDLERS 16
static lsw_veh_handler_t g_veh_handlers[LSW_MAX_VEH_HANDLERS];
static int g_veh_count = 0;

void lsw_add_veh_handler(lsw_veh_handler_t h) {
    if (g_veh_count < LSW_MAX_VEH_HANDLERS)
        g_veh_handlers[g_veh_count++] = h;
}

// Dispatch an exception through VEH handlers and the SEH chain in the TEB.
// Returns 1 if handled (execution continues), 0 if unhandled (terminate).
static int lsw_dispatch_exception(uint32_t code, siginfo_t* si, ucontext_t* uc) {
    LSW_LOG_ERROR("Win32 Exception: code=0x%08x addr=%p", code, si->si_addr);
#ifdef __x86_64__
    if (uc) {
        LSW_LOG_ERROR("  RIP=0x%llx R14=0x%llx RAX=0x%llx RBX=0x%llx RCX=0x%llx",
            (unsigned long long)uc->uc_mcontext.gregs[REG_RIP],
            (unsigned long long)uc->uc_mcontext.gregs[REG_R14],
            (unsigned long long)uc->uc_mcontext.gregs[REG_RAX],
            (unsigned long long)uc->uc_mcontext.gregs[REG_RBX],
            (unsigned long long)uc->uc_mcontext.gregs[REG_RCX]);
        LSW_LOG_ERROR("  RDI=0x%llx RSI=0x%llx RDX=0x%llx R8=0x%llx R9=0x%llx R10=0x%llx R11=0x%llx",
            (unsigned long long)uc->uc_mcontext.gregs[REG_RDI],
            (unsigned long long)uc->uc_mcontext.gregs[REG_RSI],
            (unsigned long long)uc->uc_mcontext.gregs[REG_RDX],
            (unsigned long long)uc->uc_mcontext.gregs[REG_R8],
            (unsigned long long)uc->uc_mcontext.gregs[REG_R9],
            (unsigned long long)uc->uc_mcontext.gregs[REG_R10],
            (unsigned long long)uc->uc_mcontext.gregs[REG_R11]);
    }
#endif

    /* --- .NET 8 NativeAOT GC exception interceptors ---
     *
     * The NativeAOT GC write-barrier formula computes a card-table address:
     *   card_offset = (slot_low16 - 0x1000) >> 7  (logical shift, unsigned)
     *
     * When a managed slot lives below region+0x1000 (heap_segment header on
     * Linux is ~0x3e8 bytes, so first object lands at region+0x3e8), the
     * subtraction wraps to a large positive value.  After shr by 7 the result
     * is non-canonical (> 0x7fffffffffff on Linux), producing a #GP that the
     * kernel reports as SIGSEGV.  Non-canonical addresses cannot be mapped, so
     * we must SKIP the instruction rather than fix the fault address.
     *
     * Interceptor 1 — write-barrier card overflow:
     *   movzbl (%rdi,%rbx,1), %eax  [0F B6 04 1F, 4 bytes]
     *   RDI is the overflowed card offset (non-canonical).
     *   Fix: RAX=0 ("card already dirty" → write-barrier fast return), RIP+=4.
     *
     * Interceptor 2 — GC card-scan secondary null-deref:
     *   movzbl 0x690(%r10), %eax  [41 0F B6 82 90 06 00 00, 8 bytes]
     *   Occurs during GC scan when the card-table base (R10) is near-null
     *   because prior card marks were skipped.
     *   Fix: RAX=0 ("no dirty cards in this range"), RIP+=8.
     * --------------------------------------------------------------- */
#ifdef __x86_64__
    if (code == WIN_EXCEPTION_ACCESS_VIOLATION && uc) {
        uint64_t rdi = (uint64_t)(unsigned long long)uc->uc_mcontext.gregs[REG_RDI];
        uint64_t rip = (uint64_t)(unsigned long long)uc->uc_mcontext.gregs[REG_RIP];
        const uint8_t *ip = (const uint8_t *)(uintptr_t)rip;

        /* Interceptor 1: write-barrier overflow — non-canonical RDI */
        if (rdi > 0x00007fffffffffffULL &&
            ip[0] == 0x0f && ip[1] == 0xb6 && ip[2] == 0x04 && ip[3] == 0x1f) {
            /* Set RAX=0 (AL=0) — the write barrier checks "if AL==0, skip via 'je' to epilogue".
             * Card byte = 0 means "clean/no-action-needed"; the je skips the card write
             * at the non-canonical address, jumps directly to the function epilogue. */
            uc->uc_mcontext.gregs[REG_RAX] = 0;
            uc->uc_mcontext.gregs[REG_RIP] = (greg_t)(rip + 4);
            LSW_LOG_WARN("write-barrier overflow at 0x%llx (rdi=0x%llx) — skipping card mark",
                         (unsigned long long)rip, (unsigned long long)rdi);
            return 1;
        }

        /* Interceptor 2: GC card-scan fault — movzbl 0x690(%r10), %eax
         * [41 0F B6 82 90 06 00 00, 8 bytes]
         * Fires when GC card scanning reaches unmapped card-table memory.
         * R10 may be non-null but points past the allocated card-table region.
         *
         * The surrounding function (decoded at RVA 0x22c4b1):
         *   movzbl 0x690(%r10), %eax   ← crash here
         *   cmp $0xff, %al             ; is card byte 0xff?
         *   je  step2                  ; if yes → jump (skip heavy path)
         *   lea 0x8(%rax), %rcx        ; else: compute scan pos from card value
         *   shl $0x9, %rcx
         *   add %r9, %rcx              ; rcx = heap_base + computed_offset
         *   step2: test %rcx, %rcx     ; rcx=0 → nothing to scan
         *   je   done                  ; → return 0
         *   movzbl 0x618(%r10), %eax   ← second crash if we reach here
         *   ...
         *   done: mov %rcx, %rax ; ret
         *
         * Fix: set AL=0xFF → je step2 taken; with RCX forced to 0 the
         * "test %rcx,%rcx → je done" path fires immediately → function
         * returns 0 ("no segments to scan"), bypassing both crash sites. */
        uint64_t r10 = (uint64_t)(unsigned long long)uc->uc_mcontext.gregs[REG_R10];
        if (ip[0] == 0x41 && ip[1] == 0x0f && ip[2] == 0xb6 &&
            ip[3] == 0x82 && ip[4] == 0x90 && ip[5] == 0x06 &&
            ip[6] == 0x00 && ip[7] == 0x00) {
            uc->uc_mcontext.gregs[REG_RAX] = 0xFF; /* card byte = end-of-list marker */
            uc->uc_mcontext.gregs[REG_RCX] = 0;    /* no current scan position */
            uc->uc_mcontext.gregs[REG_RIP] = (greg_t)(rip + 8);
            LSW_LOG_WARN("GC scan fault at 0x%llx (r10=0x%llx) — returning end-of-list",
                         (unsigned long long)rip, (unsigned long long)r10);
            return 1;
        }
    }
#endif

    // Walk VEH handlers first
    for (int i = 0; i < g_veh_count; i++) {
        if (g_veh_handlers[i](code, uc) != 0) {
            LSW_LOG_INFO("Exception handled by VEH handler %d", i);
            return 1;
        }
    }

    // Walk SEH chain from TEB.ExceptionList (gs:0x00)
    win32_teb_t* teb = win32_teb_get();
    if (teb) {
        // SEH frame: { EXCEPTION_REGISTRATION_RECORD* Next; void* Handler; }
        typedef struct _seh_frame {
            struct _seh_frame* next;
            void* handler;
        } seh_frame_t;

        seh_frame_t* frame = (seh_frame_t*)teb->ExceptionList;
        int depth = 0;
        while (frame && (uintptr_t)frame != 0xFFFFFFFFFFFFFFFFULL && depth < 64) {
            typedef int (*seh_handler_t)(uint32_t, seh_frame_t*, void*, void*);
            seh_handler_t h = (seh_handler_t)frame->handler;
            if (h) {
                LSW_LOG_INFO("  SEH frame[%d] handler=%p", depth, (void*)h);
                // EXCEPTION_EXECUTE_HANDLER = 1, EXCEPTION_CONTINUE_EXECUTION = -1
                // We pass minimal args; real SEH needs full EXCEPTION_RECORD + CONTEXT
                // but this at least gives handlers a chance to run
                int r = h(code, frame, uc, NULL);
                if (r == -1) { // EXCEPTION_CONTINUE_EXECUTION
                    LSW_LOG_INFO("  SEH: continue execution");
                    return 1;
                }
                if (r == 1) { // EXCEPTION_EXECUTE_HANDLER
                    LSW_LOG_INFO("  SEH: execute handler (unwind)");
                    // In a full implementation, we'd unwind the stack here.
                    // For now, log and terminate gracefully.
                    break;
                }
            }
            frame = frame->next;
            depth++;
        }
    }

    // Print backtrace before giving up
    void* bt[16];
    int n = backtrace(bt, 16);
    LSW_LOG_ERROR("Unhandled exception — backtrace:");
    backtrace_symbols_fd(bt, n, STDERR_FILENO);
    return 0;
}

static void lsw_signal_handler(int sig, siginfo_t* si, void* ctx) {
    ucontext_t* uc = (ucontext_t*)ctx;
    uint32_t code;
    switch (sig) {
        case SIGSEGV: code = WIN_EXCEPTION_ACCESS_VIOLATION;    break;
        case SIGILL:  code = WIN_EXCEPTION_ILLEGAL_INSTRUCTION; break;
        case SIGFPE:  code = WIN_EXCEPTION_INT_DIVIDE_BY_ZERO;  break;
        case SIGBUS:  code = WIN_EXCEPTION_ACCESS_VIOLATION;    break;
        case SIGTRAP: code = 0x80000003; /* EXCEPTION_BREAKPOINT */ break;
        default:      code = 0xC0000000 | (uint32_t)sig;       break;
    }

    if (!lsw_dispatch_exception(code, si, uc)) {
        if (g_main_thread_id != 0 && !pthread_equal(pthread_self(), g_main_thread_id)) {
            /* Background thread crash — log and exit just this thread */
            LSW_LOG_WARN("Background thread crash: signal %d at %p — exiting thread only",
                         sig, si->si_addr);
            pthread_exit(NULL);
        }
        LSW_LOG_ERROR("Fatal: unhandled signal %d at %p — terminating", sig, si->si_addr);
        _exit(139);
    }
}

static void lsw_install_signal_handlers(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_sigaction = lsw_signal_handler;
    sa.sa_flags = SA_SIGINFO | SA_RESTART;
    sigemptyset(&sa.sa_mask);

    sigaction(SIGSEGV, &sa, NULL);
    sigaction(SIGILL,  &sa, NULL);
    sigaction(SIGFPE,  &sa, NULL);
    sigaction(SIGBUS,  &sa, NULL);
    sigaction(SIGTRAP, &sa, NULL);
    LSW_LOG_INFO("SEH signal handlers installed (SIGSEGV/SIGILL/SIGFPE/SIGBUS/SIGTRAP)");
}

/*
 * KUSER_SHARED_DATA — the one page every genuine ntdll syscall stub reads
 * before it can issue a syscall.
 *
 * On Windows this read-only page lives at 0x7FFE0000. Genuine ntdll's
 * syscall stubs start with:
 *     testb $0x1, 0x7ffe0308   ; KUSER_SHARED_DATA.SystemCall (offset 0x308)
 *     jne   ...                ; if set, take the legacy int 2e path
 *     syscall
 * If the page is not mapped, the FIRST real ntdll call faults with
 * SIGSEGV at 0x7ffe0308 — before the `syscall` instruction is ever
 * reached, so SUD can never fire. That is exactly what killed 51 of 62
 * DllMains in the real-notepad run (msvcrt fault addr 0x7ffe0308,
 * KERNEL32 fault addr 0x7ffe0320, same page).
 *
 * This maps one 4 KiB page at the fixed Windows address and fills it
 * with sane values: SystemCall = 0 (stubs take the `syscall` path),
 * TickCount / InterruptTime / SystemTime from the host clocks, and
 * NtSystemRoot = L"C:\Windows". No kernel module, no VM.
 *
 * Must be called BEFORE any genuine Windows code runs — i.e. before
 * pe_resolve_imports() chain-loads DLLs and calls their DllMains.
 * Idempotent: safe to call again from pe_execute().
 */
#define LSW_KUSER_SHARED_DATA_ADDR ((void*)0x7FFE0000UL)
#define LSW_KUSER_SHARED_DATA_SIZE 4096

static int g_kuser_mapped = 0;

static void kuser_write_u32(uint8_t* p, size_t off, uint32_t v) { memcpy(p + off, &v, 4); }
static void kuser_write_u64(uint8_t* p, size_t off, uint64_t v) { memcpy(p + off, &v, 8); }

/* KSYSTEM_TIME: LowPart (ULONG), High1Time (LONG), High2Time (LONG) */
static void kuser_write_system_time(uint8_t* p, size_t off, uint64_t t100ns)
{
    kuser_write_u32(p, off + 0, (uint32_t)(t100ns & 0xFFFFFFFFu));
    kuser_write_u32(p, off + 4, (uint32_t)((int32_t)(t100ns >> 32)));
    kuser_write_u32(p, off + 8, (uint32_t)((int32_t)(t100ns >> 32)));
}

static bool pe_map_kuser_shared_data(void)
{
    if (g_kuser_mapped)
        return true;

    void* page = mmap(LSW_KUSER_SHARED_DATA_ADDR, LSW_KUSER_SHARED_DATA_SIZE,
                      PROT_READ | PROT_WRITE,
                      MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    if (page == MAP_FAILED) {
        LSW_LOG_ERROR("KUSER: mmap 0x7FFE0000 failed: %s (address already in use?)",
                      strerror(errno));
        return false;
    }

    uint8_t* k = (uint8_t*)page;
    memset(k, 0, LSW_KUSER_SHARED_DATA_SIZE);

    /* Host clocks, in Windows units (100 ns). */
    struct timespec mono, real;
    clock_gettime(CLOCK_MONOTONIC, &mono);
    clock_gettime(CLOCK_REALTIME, &real);
    uint64_t mono_100ns = (uint64_t)mono.tv_sec * 10000000ull + (uint64_t)mono.tv_nsec / 100;
    uint64_t mono_ms    = (uint64_t)mono.tv_sec * 1000ull + (uint64_t)mono.tv_nsec / 1000000;
    /* FILETIME: 100 ns intervals since 1601-01-01. Unix epoch offset = 11644473600 s. */
    uint64_t filetime   = ((uint64_t)real.tv_sec + 11644473600ull) * 10000000ull
                        + (uint64_t)real.tv_nsec / 100;

    /* 0x000 TickCountLowDeprecated, 0x004 TickCountMultiplier.
     * TickCountLow = (InterruptTime.LowPart * TickCountMultiplier) >> 24,
     * InterruptTime ticks at 10 MHz, so multiplier 2^24/10000 ~= 1678
     * makes TickCountLow advance at ~real-time milliseconds. */
    kuser_write_u32(k, 0x000, (uint32_t)(mono_ms & 0xFFFFFFFFu));
    kuser_write_u32(k, 0x004, 1678);

    /* 0x008 InterruptTime, 0x014 SystemTime, 0x020 TimeZoneBias (0 = UTC). */
    kuser_write_system_time(k, 0x008, mono_100ns);
    kuser_write_system_time(k, 0x014, filetime);

    /* 0x030 NtSystemRoot */
    {
        static const uint16_t root[] = { 'C', ':', '\\', 'W', 'i', 'n', 'd', 'o', 'w', 's', 0 };
        memcpy(k + 0x030, root, sizeof(root));
    }

    /* 0x308 SystemCall = 0 — the critical byte. Stubs take the `syscall`
     * path (instead of the legacy int 2e path) so SUD can trap it. */
    kuser_write_u32(k, 0x308, 0);

    /* 0x320 TickCount (64-bit, ms since boot), 0x328 Cookie. */
    kuser_write_u64(k, 0x320, mono_ms);
    kuser_write_u32(k, 0x328, (uint32_t)(0xA5A55A5Au ^ (uint32_t)getpid() ^ (uint32_t)mono.tv_nsec));

    g_kuser_mapped = 1;
    LSW_LOG_INFO("KUSER: mapped KUSER_SHARED_DATA at 0x7FFE0000 (SystemCall=0, TickCount=%llu ms)",
                 (unsigned long long)mono_ms);
    return true;
}

bool pe_load_image(pe_image_t* image, const char* filepath) {
    if (!image || !filepath) {
        LSW_LOG_ERROR("Invalid arguments to pe_load_image");
        return false;
    }

    /* Map KUSER_SHARED_DATA BEFORE any genuine Windows code runs.
     * DllMains execute during pe_resolve_imports() below; their first
     * ntdll call reads 0x7FFE0308. Without this page, 51/62 DllMains
     * faulted with SIGSEGV at that address (see notepad-real-run). */
    if (!pe_map_kuser_shared_data()) {
        LSW_LOG_WARN("KUSER: continuing without KUSER_SHARED_DATA — DllMains will fault on 0x7FFE0308");
    }

    memset(image, 0, sizeof(*image));
    
    // Open file
    int fd = open(filepath, O_RDONLY);
    if (fd < 0) {
        LSW_LOG_ERROR("Failed to open file: %s (%s)", filepath, strerror(errno));
        return false;
    }
    
    // Get file size
    off_t file_size = lseek(fd, 0, SEEK_END);
    if (file_size < 0) {
        LSW_LOG_ERROR("Failed to get file size: %s", strerror(errno));
        close(fd);
        return false;
    }
    lseek(fd, 0, SEEK_SET);
    
    // Map file into memory
    void* file_data = mmap(NULL, file_size, PROT_READ, MAP_PRIVATE, fd, 0);
    close(fd);
    
    if (file_data == MAP_FAILED) {
        LSW_LOG_ERROR("Failed to map file: %s", strerror(errno));
        return false;
    }
    
    LSW_LOG_INFO("File mapped: %s (%ld bytes)", filepath, file_size);
    
    // Parse PE file
    if (!pe_parse_file(&image->pe, file_data, file_size)) {
        LSW_LOG_ERROR("Failed to parse PE file");
        munmap(file_data, file_size);
        return false;
    }
    
    // Get image size
    if (image->pe.is_64bit) {
        image->image_size = image->pe.nt_headers64->OptionalHeader.SizeOfImage;
    } else {
        image->image_size = image->pe.nt_headers32->OptionalHeader.SizeOfImage;
    }
    
    LSW_LOG_INFO("Image size: 0x%lx bytes", image->image_size);
    
    // Try to allocate memory at preferred base address
    uint64_t preferred_base = pe_get_image_base(&image->pe);
    void* hint_addr = (void*)preferred_base;
    
    image->image_base = mmap(hint_addr, image->image_size, 
                            PROT_READ | PROT_WRITE | PROT_EXEC,
                            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    
    if (image->image_base == MAP_FAILED) {
        // Preferred address not available, try anywhere
        LSW_LOG_WARN("Could not load at preferred base 0x%llx, loading elsewhere", 
                    (unsigned long long)preferred_base);
        image->image_base = mmap(NULL, image->image_size, 
                                PROT_READ | PROT_WRITE | PROT_EXEC,
                                MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    }
    
    if (image->image_base == MAP_FAILED) {
        LSW_LOG_ERROR("Failed to allocate image memory: %s", strerror(errno));
        munmap(file_data, file_size);
        return false;
    }
    
    LSW_LOG_INFO("Image base allocated at: %p (preferred: 0x%llx)", 
                image->image_base, (unsigned long long)preferred_base);
    
    // Map sections
    if (!pe_map_sections(image)) {
        LSW_LOG_ERROR("Failed to map sections");
        munmap(image->image_base, image->image_size);
        munmap(file_data, file_size);
        return false;
    }
    
    // Calculate entry point
    uint32_t entry_rva = pe_get_entry_point(&image->pe);
    image->entry_point = (uint8_t*)image->image_base + entry_rva;
    
    LSW_LOG_INFO("Entry point: %p (RVA: 0x%08x)", image->entry_point, entry_rva);
    
    // Initialize Win32 API
    lsw_set_exe_path(filepath);
    win32_api_init();
    
    // Resolve imports
    if (!pe_resolve_imports(image)) {
        LSW_LOG_ERROR("Failed to resolve imports");
        munmap(image->image_base, image->image_size);
        munmap(file_data, file_size);
        return false;
    }

    // Resolve delay-load imports (eager resolution)
    if (!pe_resolve_delay_imports(image)) {
        LSW_LOG_WARN("Delay-load import resolution had errors (non-fatal)");
    }

    // Rebase any delay-load IAT slots the eager resolver left holding raw
    // RVAs to their in-image thunk stubs (Leo's patch). Slots already
    // holding VAs are left alone.
    pe_rebase_delay_iat(image);

    // Apply relocations if needed
    if (!pe_apply_relocations(image)) {
        LSW_LOG_ERROR("Failed to apply relocations");
        munmap(image->image_base, image->image_size);
        munmap(file_data, file_size);
        return false;
    }

    // Apply correct R/W/X protections now that IAT is written
    pe_apply_section_permissions(image);

    // Run TLS callbacks (MSVC CRT static constructors, etc.)
    if (!pe_process_tls_callbacks(image)) {
        LSW_LOG_ERROR("Failed to process TLS callbacks");
        munmap(image->image_base, image->image_size);
        munmap(file_data, file_size);
        return false;
    }

    // Set up TLS slots for all chain-loaded real DLLs.
    // pe_process_tls_callbacks() gives the main exe slot 0; each real DLL
    // gets the next free slot so gs:0x58→TLS_array[__tlsindex] is non-NULL
    // when any DLL code runs (otherwise the C runtime crashes immediately).
    pe_process_chain_dll_tls();

    image->loaded = true;
    
    // Keep file_data mapped - we'll need it for relocs/imports
    // TODO: Should probably copy what we need and unmap
    
    return true;
}

bool pe_map_sections(pe_image_t* image) {
    if (!image || !image->pe.sections) {
        LSW_LOG_ERROR("Invalid image or no sections");
        return false;
    }
    
    LSW_LOG_INFO("Mapping %u sections...", image->pe.num_sections);
    
    for (uint16_t i = 0; i < image->pe.num_sections; i++) {
        pe_section_header_t* section = &image->pe.sections[i];
        
        char name[9] = {0};
        memcpy(name, section->Name, 8);
        
        // Skip empty sections
        if (section->SizeOfRawData == 0) {
            LSW_LOG_DEBUG("Skipping empty section: %s", name);
            continue;
        }
        
        // Calculate destination
        void* dest = (uint8_t*)image->image_base + section->VirtualAddress;
        
        // Calculate source
        void* src = (uint8_t*)image->pe.file_data + section->PointerToRawData;
        
        // Copy section data
        size_t copy_size = section->SizeOfRawData < section->VirtualSize ? 
                          section->SizeOfRawData : section->VirtualSize;
        
        memcpy(dest, src, copy_size);
        
        LSW_LOG_DEBUG("Mapped section %s: %p (0x%x bytes)", name, dest, copy_size);
        
        // Set memory protections
        // For now, make everything RWX to avoid protection issues during CRT init
        // TODO: Apply proper protections after CRT initialization completes
        int prot = PROT_READ | PROT_WRITE | PROT_EXEC;
        
        // Original protection logic (disabled for now):
        // if (section->Characteristics & PE_SCN_MEM_READ) prot |= PROT_READ;
        // if (section->Characteristics & PE_SCN_MEM_WRITE) prot |= PROT_WRITE;
        // if (section->Characteristics & PE_SCN_MEM_EXECUTE) prot |= PROT_EXEC;
        
        // Apply protections (aligned to page boundary)
        size_t page_size = sysconf(_SC_PAGESIZE);
        void* aligned_addr = (void*)((uintptr_t)dest & ~(page_size - 1));
        size_t aligned_size = ((copy_size + page_size - 1) / page_size) * page_size;
        
        if (mprotect(aligned_addr, aligned_size, prot) != 0) {
            LSW_LOG_WARN("Failed to set protection for %s: %s", name, strerror(errno));
        }
    }
    
    LSW_LOG_INFO("All sections mapped successfully");
    return true;
}

bool pe_apply_section_permissions(pe_image_t* image) {
    if (!image || !image->pe.sections) return true;

    size_t page_size = (size_t)sysconf(_SC_PAGESIZE);
    LSW_LOG_INFO("Applying section permissions (%u sections)...", image->pe.num_sections);

    for (uint16_t i = 0; i < image->pe.num_sections; i++) {
        pe_section_header_t* sec = &image->pe.sections[i];
        if (sec->VirtualSize == 0 && sec->SizeOfRawData == 0) continue;

        uint32_t ch = sec->Characteristics;
        int prot = 0;
        if (ch & PE_SCN_MEM_READ)    prot |= PROT_READ;
        if (ch & PE_SCN_MEM_WRITE)   prot |= PROT_WRITE;
        if (ch & PE_SCN_MEM_EXECUTE) prot |= PROT_READ | PROT_EXEC;
        if (prot == 0) prot = PROT_READ; // at least readable

        /* Windows maps "READONLY" data sections (e.g. .rdata) as PAGE_WRITECOPY,
         * which grants write-on-first-touch per process.  The .NET runtime (and MSVC
         * CRT) write into .rdata during startup for lazy-init slots and thread-local
         * storage.  On Linux we simulate that by keeping the WRITE bit set for any
         * section flagged as DATA, even when it lacks the explicit WRITE characteristic. */
        if ((ch & PE_SCN_CNT_INITIALIZED_DATA) || (ch & PE_SCN_CNT_UNINITIALIZED_DATA))
            prot |= PROT_WRITE;

        void* va   = (uint8_t*)image->image_base + sec->VirtualAddress;
        size_t sz  = sec->VirtualSize ? sec->VirtualSize : sec->SizeOfRawData;

        // Align to page boundaries
        uintptr_t base_aligned = (uintptr_t)va & ~(page_size - 1);
        size_t    size_aligned = ((sz + page_size - 1) / page_size) * page_size;

        char name[9] = {0};
        memcpy(name, sec->Name, 8);
        if (mprotect((void*)base_aligned, size_aligned, prot) != 0) {
            LSW_LOG_WARN("mprotect failed for section %s: %s", name, strerror(errno));
        } else {
            LSW_LOG_DEBUG("  %s: %c%c%c", name,
                (prot & PROT_READ)  ? 'R' : '-',
                (prot & PROT_WRITE) ? 'W' : '-',
                (prot & PROT_EXEC)  ? 'X' : '-');
        }
    }
    LSW_LOG_INFO("Section permissions applied");
    return true;
}

bool pe_resolve_imports(pe_image_t* image) {
    pe_data_directory_t* import_dir = pe_get_data_directory(&image->pe, PE_DIR_IMPORT);
    if (!import_dir || !import_dir->VirtualAddress) {
        LSW_LOG_INFO("No import directory - skipping import resolution");
        return true;
    }
    
    LSW_LOG_INFO("Resolving imports... image=%p", image->image_base);
    
    // Get import descriptor table
    uint32_t import_rva = import_dir->VirtualAddress;
    pe_import_descriptor_t* import_desc = (pe_import_descriptor_t*)((uint8_t*)image->image_base + import_rva);
    
    int dll_count = 0;
    int func_count = 0;
    
    // Iterate through each DLL
    while (import_desc->NameRVA != 0) {
        /* TEMP DIAG (catch-the-writer lane): log descriptor index + NameRVA
         * for kernel32 only, to distinguish "loop ended because NameRVA
         * became 0 (table clobbered)" from "loop exited via longjmp"
         * (no log line for the next descriptor). REMOVE after fix. */
        {
            lsw_loaded_dll_t* k32d = find_loaded_dll("kernel32.dll");
            if (k32d && image->image_base == k32d->image_base)
                LSW_LOG_WARN("DIAG k32 desc[%d] NameRVA=0x%x", dll_count,
                             import_desc->NameRVA);
        }
        const char* raw_dll  = (const char*)((uint8_t*)image->image_base + import_desc->NameRVA);
        const char* dll_name = apiset_resolve(raw_dll);
        if (strcmp(raw_dll, dll_name) != 0)
            LSW_LOG_INFO("  DLL: %s → %s [image=%p]", raw_dll, dll_name, image->image_base);
        else
            LSW_LOG_INFO("  DLL: %s [image=%p]", dll_name, image->image_base);
        dll_count++;
        
        // Get the Import Address Table (IAT) — entry width depends on PE32 vs PE64
        uint32_t ilt_rva = import_desc->ImportLookupTableRVA
                           ? import_desc->ImportLookupTableRVA
                           : import_desc->ImportAddressTableRVA;
        void* ilt_base = (uint8_t*)image->image_base + ilt_rva;
        void* iat_base = (uint8_t*)image->image_base + import_desc->ImportAddressTableRVA;

        // Resolve each function — handle PE32 (4-byte) and PE64 (8-byte) entries
        for (int i = 0; ; i++) {
            uint64_t entry, ordinal_flag;
            if (image->pe.is_64bit) {
                entry        = ((uint64_t*)ilt_base)[i];
                ordinal_flag = PE_ORDINAL_FLAG64;
            } else {
                uint32_t e32 = ((uint32_t*)ilt_base)[i];
                if (e32 == 0) break;
                entry        = (uint64_t)e32;
                ordinal_flag = PE_ORDINAL_FLAG32;
            }
            if (entry == 0) break;

            const char* func_name = NULL;

            // Check if import by name or ordinal
            if (!(entry & ordinal_flag)) {
                // Import by name (RVA points to pe_import_by_name_t)
                pe_import_by_name_t* import_name = (pe_import_by_name_t*)((uint8_t*)image->image_base + (uint32_t)entry);
                func_name = (const char*)import_name->Name;
            } else {
                // Import by ordinal — low 16 bits are the ordinal
                uint16_t ordinal = (uint16_t)(entry & 0xFFFF);
                void* func_addr = win32_api_resolve_ordinal(dll_name, ordinal);
                if (func_addr) {
                    LSW_LOG_DEBUG("    ✓ %s!#%u -> %p", dll_name, ordinal, func_addr);
                } else {
                    LSW_LOG_WARN("    ✗ %s!#%u (ordinal) - using generic stub", dll_name, ordinal);
                    func_addr = win32_api_get_generic_stub();
                }
                // Write resolved address into the IAT — width matches PE bitness
                if (image->pe.is_64bit) {
                    ((uint64_t*)iat_base)[i] = (uint64_t)func_addr;
                } else {
                    ((uint32_t*)iat_base)[i] = (uint32_t)(uintptr_t)func_addr;
                }
                func_count++;
                continue;
            }

            // Resolve the function — data symbols first, then stubs, then DLL chain
            void* func_addr = win32_api_resolve_data(dll_name, func_name);
            if (!func_addr)
                func_addr = resolve_import_with_dll_chain(dll_name, func_name);
            if (func_addr) {
                void* iat_slot = (void*)&((uint64_t*)iat_base)[i];
                LSW_LOG_DEBUG("    ✓ %s -> %p (iat=%p)", func_name, func_addr, iat_slot);
            } else {
                LSW_LOG_WARN("    ✗ %s!%s - unresolved, using stub", dll_name, func_name);
                func_addr = win32_api_get_generic_stub();
            }
            if (image->pe.is_64bit) {
                ((uint64_t*)iat_base)[i] = (uint64_t)func_addr;
            } else {
                ((uint32_t*)iat_base)[i] = (uint32_t)(uintptr_t)func_addr;
            }
            func_count++;
        }
        
        import_desc++;
    }
    
    LSW_LOG_INFO("Import resolution complete: image=%p %d DLLs, %d functions",
                 image->image_base, dll_count, func_count);
    return true;
}

// ============================================================================
// API-set (api-ms-win-*) → host DLL name mapping
// ============================================================================

/*
 * Windows API sets are virtual DLL names (api-ms-win-crt-runtime-l1-1-0.dll)
 * that map to real host DLLs (ucrtbase.dll, ntdll.dll, etc.).
 * Our Win32 stub tables are registered under the real DLL names, so we need to
 * map api-ms-win-* names before attempting resolution.
 *
 * Table covers the most common API sets used by MSVC-linked binaries.
 */
typedef struct { const char* prefix; const char* host; } apiset_entry_t;

static const apiset_entry_t g_apiset_map[] = {
    /* CRT */
    { "api-ms-win-crt-runtime",    "ucrtbase.dll"  },
    { "api-ms-win-crt-string",     "ucrtbase.dll"  },
    { "api-ms-win-crt-stdio",      "ucrtbase.dll"  },
    { "api-ms-win-crt-math",       "ucrtbase.dll"  },
    { "api-ms-win-crt-convert",    "ucrtbase.dll"  },
    { "api-ms-win-crt-locale",     "ucrtbase.dll"  },
    { "api-ms-win-crt-heap",       "ucrtbase.dll"  },
    { "api-ms-win-crt-environment","ucrtbase.dll"  },
    { "api-ms-win-crt-filesystem", "ucrtbase.dll"  },
    { "api-ms-win-crt-time",       "ucrtbase.dll"  },
    { "api-ms-win-crt-multibyte",  "ucrtbase.dll"  },
    { "api-ms-win-crt-private",    "ucrtbase.dll"  },
    /* Core */
    { "api-ms-win-core-processthreads", "KERNEL32.dll" },
    { "api-ms-win-core-synch",          "KERNEL32.dll" },
    { "api-ms-win-core-file",           "KERNEL32.dll" },
    { "api-ms-win-core-heap",           "KERNEL32.dll" },
    { "api-ms-win-core-memory",         "KERNEL32.dll" },
    { "api-ms-win-core-string",         "KERNEL32.dll" },
    { "api-ms-win-core-sysinfo",        "KERNEL32.dll" },
    { "api-ms-win-core-localization",   "KERNEL32.dll" },
    { "api-ms-win-core-errorhandling",  "KERNEL32.dll" },
    { "api-ms-win-core-console",        "KERNEL32.dll" },
    { "api-ms-win-core-debug",          "KERNEL32.dll" },
    { "api-ms-win-core-handle",         "KERNEL32.dll" },
    { "api-ms-win-core-libraryloader",  "KERNEL32.dll" },
    { "api-ms-win-core-namedpipe",      "KERNEL32.dll" },
    { "api-ms-win-core-io",             "KERNEL32.dll" },
    { "api-ms-win-core-com",            "ole32.dll"    },
    { "api-ms-win-core-registry",       "ADVAPI32.dll" },
    { "api-ms-win-security",            "ADVAPI32.dll" },
    { "api-ms-win-eventing",            "ADVAPI32.dll" },
    { "api-ms-win-ntuser",              "USER32.dll"   },
    { "api-ms-win-dx",                  "GDI32.dll"    },
    { NULL, NULL }
};

static const char* apiset_resolve(const char* dll_name) {
    char lower[128];
    size_t len = strlen(dll_name);
    if (len >= sizeof(lower)) len = sizeof(lower) - 1;
    for (size_t i = 0; i < len; i++) lower[i] = (char)tolower((unsigned char)dll_name[i]);
    lower[len] = '\0';
    if (strncmp(lower, "api-ms-win-", 11) != 0 &&
        strncmp(lower, "ext-ms-win-", 11) != 0) return dll_name;
    for (const apiset_entry_t* e = g_apiset_map; e->prefix; e++) {
        if (strncmp(lower, e->prefix, strlen(e->prefix)) == 0) return e->host;
    }
    /* Unknown api-ms-win- → fall back to KERNEL32 as best-effort */
    return "KERNEL32.dll";
}

// ============================================================================
// Delay-load import resolution
// ============================================================================

/*
 * Delay-load imports (IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT) are normally resolved
 * on first call via a small thunk generated by the linker.  Since we don't run
 * those thunks, we resolve them eagerly at load time using the same
 * resolve_import_with_dll_chain() logic as regular imports.
 *
 * Each entry in the delay-load IAT is patched to the real address.  If the
 * function can't be resolved, the IAT slot is left pointing at the generic stub
 * so the program doesn't hard-crash on a NULL call.
 */
bool pe_resolve_delay_imports(pe_image_t* image) {
    pe_data_directory_t* delay_dir = pe_get_data_directory(&image->pe, PE_DIR_DELAY_IMPORT);
    if (!delay_dir || !delay_dir->VirtualAddress) {
        LSW_LOG_INFO("No delay-load import directory");
        return true;
    }

    LSW_LOG_INFO("Resolving delay-load imports...");
    uint8_t* base = (uint8_t*)image->image_base;
    pe_delay_load_descriptor_t* desc =
        (pe_delay_load_descriptor_t*)(base + delay_dir->VirtualAddress);

    int total_funcs = 0, resolved = 0;
    while (desc->DllNameRVA) {
        const char* raw_name = (const char*)(base + desc->DllNameRVA);
        const char* dll_name = apiset_resolve(raw_name);
        if (strcmp(raw_name, dll_name) != 0)
            LSW_LOG_INFO("  Delay-load DLL: %s → %s", raw_name, dll_name);
        else
            LSW_LOG_INFO("  Delay-load DLL: %s", raw_name);

        if (!desc->ImportAddressTableRVA || !desc->ImportNameTableRVA) {
            desc++;
            continue;
        }

        uint64_t delay_ordinal_flag = image->pe.is_64bit ? PE_ORDINAL_FLAG64 : PE_ORDINAL_FLAG32;
        uint32_t int_rva = desc->ImportNameTableRVA;
        uint32_t iat_rva = desc->ImportAddressTableRVA;
        void* int_base = base + int_rva;
        void* iat_base_dl = base + iat_rva;

        for (int i = 0; ; i++) {
            uint64_t entry;
            if (image->pe.is_64bit) {
                entry = ((uint64_t*)int_base)[i];
            } else {
                uint32_t e32 = ((uint32_t*)int_base)[i];
                if (e32 == 0) break;
                entry = (uint64_t)e32;
            }
            if (entry == 0) break;

            total_funcs++;
            void* addr = NULL;
            if (entry & delay_ordinal_flag) {
                uint16_t ord = (uint16_t)(entry & 0xFFFF);
                addr = win32_api_resolve_ordinal(dll_name, ord);
                /* Don't call resolve_import_with_dll_chain(dll_name, NULL) —
                 * func_name=NULL crashes strcmp in resolve_export_from_dll */
                if (addr) {
                    resolved++;
                    LSW_LOG_DEBUG("    ✓ %s!#%u (delay) -> %p", dll_name, ord, addr);
                } else {
                    addr = win32_api_get_generic_stub();
                    LSW_LOG_WARN("    ✗ %s!#%u (delay-ord) - stub", dll_name, ord);
                }
            } else {
                pe_import_by_name_t* ibn = (pe_import_by_name_t*)(base + (uint32_t)entry);
                const char* fn = (const char*)ibn->Name;
                addr = resolve_import_with_dll_chain(dll_name, fn);
                if (addr) {
                    resolved++;
                    LSW_LOG_DEBUG("    ✓ %s!%s (delay) -> %p", dll_name, fn, addr);
                } else {
                    addr = win32_api_get_generic_stub();
                    LSW_LOG_WARN("    ✗ %s!%s (delay) - stub", dll_name, fn);
                }
            }
            if (image->pe.is_64bit) {
                ((uint64_t*)iat_base_dl)[i] = (uint64_t)addr;
            } else {
                ((uint32_t*)iat_base_dl)[i] = (uint32_t)(uintptr_t)addr;
            }
        }
        desc++;
    }
    LSW_LOG_INFO("Delay-load resolution: %d/%d resolved", resolved, total_funcs);
    return true;
}

// ============================================================================
// Delay-load IAT rebase (Leo's patch)
// ============================================================================
/*
 * The delay-load IAT on disk holds RVAs pointing at the in-image thunk stubs
 * (__imp_ thunks that call __delayLoadHelper2).  The eager resolver above
 * overwrites slots it can resolve, but any slot it skips (descriptor without
 * an INT, unresolvable entry) is left holding a raw RVA — the first call
 * through it jumps to a small RVA-sized address and faults (msvcrt:
 * RIP=0xaed14, RCX=0x869b8).
 *
 * This pass rebases every remaining RVA entry in the delay-load IAT to
 * image_base + rva, i.e. a pointer at the thunk stub.  __delayLoadHelper2
 * then resolves the real function on first call and patches the slot.
 *
 * Rules (Leo):
 *  1. Patch the mapped region for the section containing the IAT (via
 *     pe_get_section_by_rva); mprotect it writable first if needed.
 *  2. If an entry is already a VA it must be skipped — a naive rebase
 *     would double-offset and crash.  The discriminator is NOT
 *     "entry >= image_base": resolved addresses point into OTHER modules
 *     (loader stubs at 0x5ed0..., other DLLs at 0x71c3...) and are BELOW
 *     this image's base.  An RVA is by definition < SizeOfImage; any
 *     value >= image_size is already a VA.  (Also covers already-bound
 *     images, rvaGlt != 0.)
 *  3. Only the IAT slot is patched.  The thunk stubs' internals (DLL name
 *     RVA + function name RVA read by __delayLoadHelper2) are left alone.
 *  4. IAT is null-terminated — stop at a zero entry.
 * Ordinal-flagged entries are skipped (they are not RVAs).
 */
bool pe_rebase_delay_iat(pe_image_t* image) {
    pe_data_directory_t* delay_dir = pe_get_data_directory(&image->pe, PE_DIR_DELAY_IMPORT);
    if (!delay_dir || !delay_dir->VirtualAddress) {
        return true;
    }

    uint8_t* base = (uint8_t*)image->image_base;
    uint64_t base_addr = (uint64_t)(uintptr_t)base;
    pe_delay_load_descriptor_t* desc =
        (pe_delay_load_descriptor_t*)(base + delay_dir->VirtualAddress);
    uint64_t ordinal_flag = image->pe.is_64bit ? PE_ORDINAL_FLAG64 : PE_ORDINAL_FLAG32;

    int rebased = 0, skipped_va = 0, skipped_ord = 0, descriptors = 0;
    while (desc->DllNameRVA) {
        descriptors++;
        if (!desc->ImportAddressTableRVA) {
            desc++;
            continue;
        }

        /* Edge 1: make the section holding the IAT writable. */
        pe_section_header_t* sec = pe_get_section_by_rva(&image->pe, desc->ImportAddressTableRVA);
        if (sec) {
            uint8_t* sec_start = base + sec->VirtualAddress;
            size_t   sec_size  = sec->VirtualSize ? sec->VirtualSize : sec->SizeOfRawData;
            uintptr_t p_start = (uintptr_t)sec_start & ~(uintptr_t)0xFFF;
            uintptr_t p_end   = ((uintptr_t)sec_start + sec_size + 0xFFF) & ~(uintptr_t)0xFFF;
            if (mprotect((void*)p_start, p_end - p_start,
                         PROT_READ | PROT_WRITE | PROT_EXEC) != 0) {
                LSW_LOG_WARN("Delay IAT rebase: mprotect failed (%s)", strerror(errno));
            }
        }

        void* iat = base + desc->ImportAddressTableRVA;
        for (int i = 0; ; i++) {
            uint64_t entry;
            if (image->pe.is_64bit) {
                entry = ((uint64_t*)iat)[i];
            } else {
                entry = ((uint32_t*)iat)[i];
            }
            if (entry == 0) break;                              /* Edge 4: terminator */
            if (entry & ordinal_flag) { skipped_ord++; continue; }
            /* Edge 2: already a VA.  RVA < SizeOfImage; any larger value is
             * a real address (stub / other DLL), even if below image_base. */
            if (entry >= image->image_size) { skipped_va++; continue; }

            /* Raw RVA -> rebase to the thunk stub VA. */
            uint64_t thunk_va = base_addr + entry;
            if (image->pe.is_64bit) {
                ((uint64_t*)iat)[i] = thunk_va;
            } else {
                ((uint32_t*)iat)[i] = (uint32_t)thunk_va;
            }
            rebased++;
        }
        desc++;
    }

    if (descriptors > 0) {
        LSW_LOG_INFO("Delay-load IAT rebase: %d descriptors, %d rebased to thunks, "
                     "%d already VA, %d ordinal",
                     descriptors, rebased, skipped_va, skipped_ord);
    }

    /* Verification (Leo): every non-zero, non-ordinal delay-IAT entry must
     * now be a real VA (>= image_size; raw RVAs are < image_size).
     * Re-scan and report anything still an RVA. */
    int still_rva = 0;
    desc = (pe_delay_load_descriptor_t*)(base + delay_dir->VirtualAddress);
    while (desc->DllNameRVA) {
        if (desc->ImportAddressTableRVA) {
            void* iat = base + desc->ImportAddressTableRVA;
            for (int i = 0; ; i++) {
                uint64_t entry;
                if (image->pe.is_64bit) {
                    entry = ((uint64_t*)iat)[i];
                } else {
                    entry = ((uint32_t*)iat)[i];
                }
                if (entry == 0) break;
                if (!(entry & ordinal_flag) && entry < image->image_size) still_rva++;
            }
        }
        desc++;
    }
    if (still_rva > 0) {
        LSW_LOG_ERROR("Delay-load IAT rebase: %d entries STILL raw RVAs", still_rva);
    } else if (descriptors > 0) {
        LSW_LOG_INFO("Delay-load IAT verify: all non-zero entries are real VAs");
    }
    return true;
}

bool pe_apply_relocations(pe_image_t* image) {
    uint64_t preferred_base = pe_get_image_base(&image->pe);
    uint64_t actual_base    = (uint64_t)(uintptr_t)image->image_base;
    int64_t  delta          = (int64_t)(actual_base - preferred_base);

    if (delta == 0) {
        LSW_LOG_INFO("Relocations: loaded at preferred base 0x%llx — no fixup needed",
                     (unsigned long long)preferred_base);
        return true;
    }

    LSW_LOG_INFO("Relocations: base delta = 0x%llx (preferred=0x%llx actual=0x%llx)",
                 (unsigned long long)(uint64_t)delta,
                 (unsigned long long)preferred_base,
                 (unsigned long long)actual_base);

    pe_data_directory_t* reloc_dir = pe_get_data_directory(&image->pe, PE_DIR_BASERELOC);
    if (!reloc_dir || reloc_dir->VirtualAddress == 0 || reloc_dir->Size == 0) {
        LSW_LOG_WARN("Relocations: no .reloc section present — ASLR may cause crashes");
        return true;
    }

    // Relocation block header layout (8 bytes per block):
    //   uint32_t VirtualAddress   -- RVA of the 4 KB page
    //   uint32_t SizeOfBlock      -- total bytes including this header
    //   uint16_t Entries[]        -- (SizeOfBlock-8)/2 entries follow
    // Each entry: upper 4 bits = type, lower 12 bits = offset within page.
    //   0  = IMAGE_REL_BASED_ABSOLUTE  (padding, skip)
    //   3  = IMAGE_REL_BASED_HIGHLOW   (32-bit fixup)
    //   10 = IMAGE_REL_BASED_DIR64     (64-bit fixup)

    uint8_t* reloc_base = (uint8_t*)image->image_base + reloc_dir->VirtualAddress;
    uint32_t remaining  = reloc_dir->Size;
    int total_fixups    = 0;

    while (remaining >= 8) {
        uint32_t page_rva      = *(uint32_t*)(reloc_base);
        uint32_t block_size    = *(uint32_t*)(reloc_base + 4);

        if (block_size < 8 || block_size > remaining) {
            LSW_LOG_ERROR("Relocations: malformed block at RVA 0x%x (size=%u)", page_rva, block_size);
            break;
        }

        uint16_t* entries    = (uint16_t*)(reloc_base + 8);
        int       num_entries = (int)((block_size - 8) / 2);

        for (int i = 0; i < num_entries; i++) {
            int      type   = entries[i] >> 12;
            uint32_t offset = entries[i] & 0x0FFF;
            uint8_t* target = (uint8_t*)image->image_base + page_rva + offset;

            if (type == 0) {
                // IMAGE_REL_BASED_ABSOLUTE — padding, skip
            } else if (type == 3) {
                // IMAGE_REL_BASED_HIGHLOW — add 32-bit delta
                uint32_t val;
                memcpy(&val, target, 4);
                val = (uint32_t)(val + (int32_t)delta);
                memcpy(target, &val, 4);
                total_fixups++;
            } else if (type == 10) {
                // IMAGE_REL_BASED_DIR64 — add 64-bit delta
                uint64_t val;
                memcpy(&val, target, 8);
                val = (uint64_t)((int64_t)val + delta);
                memcpy(target, &val, 8);
                total_fixups++;
            } else {
                LSW_LOG_WARN("Relocations: unsupported type %d at RVA 0x%x+0x%x", type, page_rva, offset);
            }
        }

        reloc_base += block_size;
        remaining  -= block_size;
    }

    LSW_LOG_INFO("Relocations: applied %d fixups", total_fixups);
    return true;
}

/*
 * pe_process_tls_callbacks - Set up TLS storage and execute TLS callbacks.
 *
 * Windows PE files may have a TLS (Thread-Local Storage) directory that
 * describes per-thread data and a NULL-terminated list of callback functions.
 * These callbacks must be invoked with reason DLL_PROCESS_ATTACH (1) before
 * the executable entry point runs.
 *
 * Critically, this function also sets up TEB.ThreadLocalStoragePointer
 * (gs:0x58).  The .NET CLR and many other runtimes read this field to access
 * their thread-local state.  If it is NULL the CLR will immediately crash with
 * a null-pointer dereference inside the runtime initialisation code.
 *
 * What we do:
 *   1. Parse the TLS directory to find the raw data template and index slot.
 *   2. Allocate a TLS data block and copy the template into it.
 *   3. Allocate a TLS slot array (256 void* pointers — enough for .NET + DLLs).
 *   4. Write TLS index 0 into *AddressOfIndex.
 *   5. Set tls_array[0] = tls_data_block.
 *   6. Set TEB.ThreadLocalStoragePointer = tls_array.
 *   7. Run TLS callbacks.
 *
 * Both 32-bit and 64-bit TLS directory layouts are handled.
 * If there is no TLS directory the function still allocates a minimal
 * TLS array so that gs:0x58 is never NULL.
 */
bool pe_process_tls_callbacks(pe_image_t* image) {
    /* Always allocate a TLS slot array so gs:0x58 is never NULL.
     * 256 slots covers all practical scenarios (.NET, DLLs, etc.) */
    void** tls_array = (void**)calloc(256, sizeof(void*));
    if (!tls_array) {
        LSW_LOG_ERROR("Failed to allocate TLS slot array");
        return false;
    }

    /* TEB must be initialized before we can set ThreadLocalStoragePointer.
     * win32_teb_init() is idempotent — safe to call if already initialized. */
    win32_teb_t* teb = win32_teb_get();
    if (!teb) {
        if (win32_teb_init() == 0)
            teb = win32_teb_get();
    }
    if (teb) {
        teb->ThreadLocalStoragePointer = tls_array;
        LSW_LOG_INFO("TLS: slot array at %p set into TEB.ThreadLocalStoragePointer", tls_array);
    } else {
        LSW_LOG_WARN("TLS: TEB not available — ThreadLocalStoragePointer not set (CLR will crash)");
    }

    pe_data_directory_t* tls_dir = pe_get_data_directory(&image->pe, PE_DIR_TLS);
    if (!tls_dir || tls_dir->VirtualAddress == 0 || tls_dir->Size == 0) {
        /* No TLS directory — minimal setup is done; register empty template
         * so secondary threads still allocate a valid (zeroed) TLS block. */
        win32_tls_register_template(NULL, 0, 0);
        return true;  /* No TLS directory — minimal setup done */
    }

    LSW_LOG_INFO("TLS directory found at RVA 0x%x — setting up TLS data + callbacks", tls_dir->VirtualAddress);

    if (image->pe.is_64bit) {
        pe_tls_directory64_t* tls = (pe_tls_directory64_t*)(
            (uint8_t*)image->image_base + tls_dir->VirtualAddress);

        /* Allocate TLS data block and populate slot 0 */
        size_t raw_size = 0;
        if (tls->EndAddressOfRawData > tls->StartAddressOfRawData)
            raw_size = (size_t)(tls->EndAddressOfRawData - tls->StartAddressOfRawData);
        size_t total_size = raw_size + tls->SizeOfZeroFill;

        if (total_size > 0) {
            void* tls_data = calloc(1, total_size + 16);
            if (tls_data && raw_size > 0)
                memcpy(tls_data, (void*)(uintptr_t)tls->StartAddressOfRawData, raw_size);
            tls_array[0] = tls_data;
            LSW_LOG_INFO("TLS: data block %p (%zu raw + %u zero bytes) → slot[0]",
                         tls_data, raw_size, tls->SizeOfZeroFill);
        }

        /* Register template BEFORE running callbacks: the DLL_PROCESS_ATTACH
         * callbacks may create background threads immediately, and those threads
         * call win32_teb_init() which needs the template to build their TLS blocks. */
        win32_tls_register_template(
            raw_size > 0 ? (void*)(uintptr_t)tls->StartAddressOfRawData : NULL,
            raw_size, tls->SizeOfZeroFill);

        /* Write TLS index (0) into the module's index variable */
        if (tls->AddressOfIndex)
            *(uint32_t*)(uintptr_t)tls->AddressOfIndex = 0;

        /* Run TLS callbacks */
        if (tls->AddressOfCallBacks) {
            pe_tls_callback_t* cb = (pe_tls_callback_t*)(uintptr_t)tls->AddressOfCallBacks;
            int n = 0;
            while (*cb) {
                LSW_LOG_INFO("  TLS callback[%d]: %p", n, (void*)(uintptr_t)*cb);
                (*cb)(image->image_base, 1 /* DLL_PROCESS_ATTACH */, NULL);
                cb++;
                n++;
            }
            LSW_LOG_INFO("  Executed %d TLS callback(s)", n);
            /* Store callbacks for DLL_THREAD_ATTACH calls on future threads */
            g_tls_cb_image_base = image->image_base;
            cb = (pe_tls_callback_t*)(uintptr_t)tls->AddressOfCallBacks;
            g_tls_callback_count = 0;
            while (*cb && g_tls_callback_count < LSW_MAX_TLS_CALLBACKS)
                g_tls_callbacks[g_tls_callback_count++] = *cb++;
        } else {
            g_tls_cb_image_base = image->image_base;
        }
    } else {
        pe_tls_directory32_t* tls = (pe_tls_directory32_t*)(
            (uint8_t*)image->image_base + tls_dir->VirtualAddress);

        /* Allocate TLS data block and populate slot 0 */
        size_t raw_size = 0;
        if (tls->EndAddressOfRawData > tls->StartAddressOfRawData)
            raw_size = (size_t)(tls->EndAddressOfRawData - tls->StartAddressOfRawData);
        size_t total_size = raw_size + tls->SizeOfZeroFill;

        if (total_size > 0) {
            void* tls_data = calloc(1, total_size + 16);
            if (tls_data && raw_size > 0)
                memcpy(tls_data, (void*)(uintptr_t)tls->StartAddressOfRawData, raw_size);
            tls_array[0] = tls_data;
        }

        /* Register template BEFORE callbacks (same reasoning as 64-bit path above) */
        win32_tls_register_template(
            raw_size > 0 ? (void*)(uintptr_t)tls->StartAddressOfRawData : NULL,
            raw_size, tls->SizeOfZeroFill);

        /* Write TLS index (0) into the module's index variable */
        if (tls->AddressOfIndex)
            *(uint32_t*)(uintptr_t)tls->AddressOfIndex = 0;

        /* Run TLS callbacks */
        if (tls->AddressOfCallBacks) {
            pe_tls_callback_t* cb = (pe_tls_callback_t*)(uintptr_t)tls->AddressOfCallBacks;
            int n = 0;
            while (*cb) {
                LSW_LOG_INFO("  TLS callback[%d]: %p", n, (void*)(uintptr_t)*cb);
                (*cb)(image->image_base, 1 /* DLL_PROCESS_ATTACH */, NULL);
                cb++;
                n++;
            }
            LSW_LOG_INFO("  Executed %d TLS callback(s)", n);
            /* Store callbacks for DLL_THREAD_ATTACH calls on future threads */
            g_tls_cb_image_base = image->image_base;
            cb = (pe_tls_callback_t*)(uintptr_t)tls->AddressOfCallBacks;
            g_tls_callback_count = 0;
            while (*cb && g_tls_callback_count < LSW_MAX_TLS_CALLBACKS)
                g_tls_callbacks[g_tls_callback_count++] = *cb++;
        } else {
            g_tls_cb_image_base = image->image_base;
        }
    }

    return true;
}

/*
 * Process TLS directories for all chain-loaded real DLLs.
 * pe_process_tls_callbacks() sets up the main exe at slot 0; this function
 * iterates every DLL loaded by load_real_dll() and assigns each one a
 * consecutive slot in the existing TLS array.
 *
 * Must be called AFTER pe_process_tls_callbacks() (which allocates the array
 * and sets TEB.ThreadLocalStoragePointer) and BEFORE the process entry point
 * executes (which may immediately read gs:0x58→TLS_array[__tlsindex]).
 */
static void pe_process_chain_dll_tls(void)
{
    win32_teb_t* teb = win32_teb_get();
    if (!teb || !teb->ThreadLocalStoragePointer) {
        LSW_LOG_WARN("TLS: chain DLL TLS skipped — TLS array not ready");
        return;
    }
    void** tls_array = (void**)teb->ThreadLocalStoragePointer;

    for (int i = 0; i < g_loaded_dll_count; i++) {
        lsw_loaded_dll_t* dll = &g_loaded_dlls[i];
        pe_data_directory_t* tls_dir = pe_get_data_directory(&dll->pe, PE_DIR_TLS);
        if (!tls_dir || tls_dir->VirtualAddress == 0 || tls_dir->Size == 0)
            continue;

        int slot = g_next_dll_tls_slot++;
        if (slot >= 256) {
            LSW_LOG_WARN("TLS: slot pool exhausted — %s TLS skipped", dll->dll_name);
            continue;
        }

        if (dll->pe.is_64bit) {
            pe_tls_directory64_t* tls = (pe_tls_directory64_t*)(
                (uint8_t*)dll->image_base + tls_dir->VirtualAddress);

            size_t raw_size = 0;
            if (tls->EndAddressOfRawData > tls->StartAddressOfRawData)
                raw_size = (size_t)(tls->EndAddressOfRawData - tls->StartAddressOfRawData);
            size_t total_size = raw_size + tls->SizeOfZeroFill;
            if (total_size < 4096) total_size = 4096;   /* safe minimum */

            void* tls_data = calloc(1, total_size + 16);
            if (tls_data && raw_size > 0)
                memcpy(tls_data, (void*)(uintptr_t)tls->StartAddressOfRawData, raw_size);
            tls_array[slot] = tls_data;

            /* Patch __tlsindex in the DLL's .data section */
            if (tls->AddressOfIndex)
                *(uint32_t*)(uintptr_t)tls->AddressOfIndex = (uint32_t)slot;

            LSW_LOG_INFO("TLS: %s → slot %d, data %p (%zu raw + %u zero bytes)",
                         dll->dll_name, slot, tls_data, raw_size, tls->SizeOfZeroFill);
        } else {
            pe_tls_directory32_t* tls = (pe_tls_directory32_t*)(
                (uint8_t*)dll->image_base + tls_dir->VirtualAddress);

            size_t raw_size = 0;
            if (tls->EndAddressOfRawData > tls->StartAddressOfRawData)
                raw_size = (size_t)(tls->EndAddressOfRawData - tls->StartAddressOfRawData);
            size_t total_size = raw_size + tls->SizeOfZeroFill;
            if (total_size < 4096) total_size = 4096;

            void* tls_data = calloc(1, total_size + 16);
            if (tls_data && raw_size > 0)
                memcpy(tls_data, (void*)(uintptr_t)tls->StartAddressOfRawData, raw_size);
            tls_array[slot] = tls_data;

            if (tls->AddressOfIndex)
                *(uint32_t*)(uintptr_t)tls->AddressOfIndex = (uint32_t)slot;

            LSW_LOG_INFO("TLS: %s (32-bit) → slot %d, data %p (%zu raw + %u zero bytes)",
                         dll->dll_name, slot, tls_data, raw_size, tls->SizeOfZeroFill);
        }
    }
}

/*
 * Call stored TLS callbacks with DLL_THREAD_ATTACH for the calling thread.
 * Mirrors what Windows does when a new thread starts: every loaded module's
 * DllMain (or, for a NativeAOT exe, its TLS callbacks) is invoked so the
 * runtime can set up per-thread state — GC thread-local segments, CRT data, etc.
 */
void pe_call_tls_thread_attach(void) {
    if (g_tls_callback_count == 0)
        return;
    for (int i = 0; i < g_tls_callback_count; i++) {
        if (g_tls_callbacks[i])
            g_tls_callbacks[i](g_tls_cb_image_base, 2 /* DLL_THREAD_ATTACH */, NULL);
    }
}

/* Called from lsw_thread_trampoline on thread exit — notifies TLS callbacks of detach */
void pe_call_tls_thread_detach(void) {
    if (g_tls_callback_count == 0)
        return;
    /* Reverse order on detach (mirror of attach) */
    for (int i = g_tls_callback_count - 1; i >= 0; i--) {
        if (g_tls_callbacks[i])
            g_tls_callbacks[i](g_tls_cb_image_base, 3 /* DLL_THREAD_DETACH */, NULL);
    }
}

/*
 * Set up TLS slot for a DLL loaded at runtime via LoadLibraryA.
 * Must be called BEFORE the DLL's DllMain.
 * image_base: mapped load address of the DLL.
 * tls_dir_rva: RVA of the TLS directory (0 = no TLS, function is a no-op).
 */
void pe_tls_setup_runtime_dll(void* image_base, uint32_t tls_dir_rva)
{
    if (!image_base || !tls_dir_rva) return;

    win32_teb_t* teb = win32_teb_get();
    if (!teb) {
        win32_teb_init();
        teb = win32_teb_get();
    }
    if (!teb) return;

    /* Ensure TLS array exists */
    if (!teb->ThreadLocalStoragePointer) {
        void** tls_array = (void**)calloc(256, sizeof(void*));
        if (!tls_array) return;
        tls_array[0] = calloc(4096, 1);
        teb->ThreadLocalStoragePointer = tls_array;
    }

    void** tls_array = (void**)teb->ThreadLocalStoragePointer;
    uint8_t* b = (uint8_t*)image_base;

    /* Read TLS directory (assume PE64 — 64-bit only runtime path) */
    pe_tls_directory64_t* tls = (pe_tls_directory64_t*)(b + tls_dir_rva);
    if (!tls->AddressOfIndex) return; /* no __tlsindex to patch */

    int slot = g_next_dll_tls_slot++;
    if (slot >= 256) {
        LSW_LOG_WARN("TLS: slot pool exhausted — runtime DLL TLS skipped");
        return;
    }

    size_t raw_size = 0;
    if (tls->EndAddressOfRawData > tls->StartAddressOfRawData)
        raw_size = (size_t)(tls->EndAddressOfRawData - tls->StartAddressOfRawData);
    size_t total_size = raw_size + tls->SizeOfZeroFill;
    if (total_size < 4096) total_size = 4096;

    void* tls_data = calloc(1, total_size + 16);
    if (tls_data && raw_size > 0)
        memcpy(tls_data, (void*)(uintptr_t)tls->StartAddressOfRawData, raw_size);
    tls_array[slot] = tls_data;

    *(uint32_t*)(uintptr_t)tls->AddressOfIndex = (uint32_t)slot;

    LSW_LOG_INFO("TLS: runtime DLL → slot %d, data %p (%zu raw + %u zero bytes), AddressOfIndex=0x%lx",
                 slot, tls_data, raw_size, tls->SizeOfZeroFill,
                 (unsigned long)tls->AddressOfIndex);
}


int pe_execute(pe_image_t* image, int argc, char** argv)
{
    if (!image || !image->loaded || !image->entry_point) {
        LSW_LOG_ERROR("Image not loaded or no entry point");
        return -1;
    }
    
    LSW_LOG_INFO("🚀 Executing PE image...");
    LSW_LOG_INFO("Entry point: %p", image->entry_point);
    
    // Open kernel device — fall back to userspace-only mode if unavailable
    int kernel_fd = lsw_kernel_open();
    int kernel_available = (kernel_fd >= 0);
    
    if (!kernel_available) {
        LSW_LOG_WARN("Kernel device /dev/lsw not available — running in userspace-only mode");
        LSW_LOG_WARN("(Load the kernel module for full ring-0 integration: sudo insmod kernel-module/lsw.ko)");
    } else {
        // Prepare PE info for kernel
        struct lsw_pe_info pe_info;
        memset(&pe_info, 0, sizeof(pe_info));
        pe_info.pid = getpid();
        pe_info.base_address = (uint64_t)image->image_base;
        pe_info.entry_point = (uint64_t)image->entry_point;
        pe_info.image_size = image->image_size;
        pe_info.is_64bit = image->pe.is_64bit ? 1 : 0;
        
        const char* exe_path = (argc > 0 && argv && argv[0]) ? argv[0] : "unknown.exe";
        strncpy(pe_info.executable_path, exe_path, sizeof(pe_info.executable_path) - 1);
        
        LSW_LOG_INFO("Registering PE with kernel (PID=%u base=0x%lx entry=0x%lx)",
                     pe_info.pid, pe_info.base_address, pe_info.entry_point);
        
        int ret = lsw_kernel_register_pe(kernel_fd, &pe_info);
        if (ret < 0) {
            LSW_LOG_WARN("Failed to register PE with kernel — continuing in userspace-only mode");
            lsw_kernel_close(kernel_fd);
            kernel_fd = -1;
            kernel_available = 0;
        } else {
            LSW_LOG_INFO("✅ PE registered with kernel successfully");
            ret = lsw_kernel_execute_pe(kernel_fd, pe_info.pid);
            if (ret < 0) {
                LSW_LOG_WARN("Kernel execute_pe failed — continuing in userspace-only mode");
            } else {
                LSW_LOG_INFO("✅ Kernel acknowledged execution request");
            }
        }
    }
    
    // NOW: Actually jump to the PE entry point in userspace!
    LSW_LOG_INFO("🚀 Jumping to PE entry point: 0x%lx", (unsigned long)image->entry_point);
    
    // Set up entry point function pointer
    // PE entry points are typically: int WINAPI WinMain(HINSTANCE, HINSTANCE, LPSTR, int)
    // For console apps: int main(void)
    typedef int (*pe_entry_func_t)(void);
    pe_entry_func_t entry_func = (pe_entry_func_t)image->entry_point;
    
    // Install SEH-emulating signal handlers
    lsw_install_signal_handlers();
    
    /* Record main thread ID so background thread crashes don't kill the process */
    g_main_thread_id = pthread_self();
    
    LSW_LOG_INFO("Entry point type: %s", 
                 image->pe.nt_headers64 && image->pe.nt_headers64->OptionalHeader.Subsystem == 3 ? 
                 "Console" : "GUI");
    
    /* Defensive re-check: KUSER_SHARED_DATA must be present before the
     * entry point runs (pe_load_image normally maps it already). */
    pe_map_kuser_shared_data();

    // Set up Win32 environment (TEB, PEB, etc)
    LSW_LOG_INFO("Setting up Windows environment (TEB/PEB)...");
    if (win32_teb_init() != 0) {
        LSW_LOG_ERROR("Failed to initialize TEB/PEB");
        if (kernel_available) lsw_kernel_close(kernel_fd);
        return -1;
    }
    
    // Set command line from argc/argv
    win32_set_command_line(argc, argv);
    LSW_LOG_INFO("Command line arguments: %d args", argc);
    
    // Set PEB image base
    win32_teb_t* teb = win32_teb_get();
    if (teb && teb->ProcessEnvironmentBlock) {
        win32_peb_t* peb = (win32_peb_t*)teb->ProcessEnvironmentBlock;
        peb->ImageBaseAddress = image->image_base;
        LSW_LOG_INFO("PEB ImageBaseAddress set to: %p", image->image_base);
    }
    
    int exit_code = 0;
    LSW_LOG_INFO("Calling PE entry point at 0x%lx...", (unsigned long)entry_func);
    LSW_LOG_INFO("Image base: 0x%lx, Size: 0x%x", 
                 (unsigned long)image->image_base, image->image_size);
    
    // Give Win32 APIs access to kernel fd for syscalls (or -1 in userspace mode)
    win32_api_set_kernel_fd(kernel_fd);
    
    // Register .pdata section so _CxxThrowException can dispatch C++ exceptions
    {
        pe_section_header_t* pdata_sec = pe_get_section(&image->pe, ".pdata");
        if (pdata_sec) {
            void* pdata_va = (uint8_t*)image->image_base + pdata_sec->VirtualAddress;
            win32_api_set_pe_image_info((uint64_t)image->image_base,
                                        pdata_va,
                                        pdata_sec->VirtualSize,
                                        (uint32_t)image->image_size);
        } else {
            LSW_LOG_WARN("[pe_loader] .pdata section not found; C++ exceptions disabled");
        }
    }
    
    // This is where we actually execute Windows code on Linux!
    if (kernel_available) {
        LSW_LOG_INFO("🚀 Executing PE with kernel syscall routing enabled!");
    } else {
        LSW_LOG_INFO("🚀 Executing PE in userspace-only mode!");
    }
    exit_code = entry_func();
    
    LSW_LOG_INFO("✅ PE execution returned: exit_code=%d", exit_code);
    
    // Cleanup
    if (kernel_available) {
        lsw_kernel_close(kernel_fd);
    }
    
    return exit_code;
}

void pe_unload_image(pe_image_t* image) {
    if (!image) {
        return;
    }
    
    if (image->image_base && image->image_size > 0) {
        munmap(image->image_base, image->image_size);
    }
    
    if (image->pe.file_data && image->pe.file_size > 0) {
        munmap(image->pe.file_data, image->pe.file_size);
    }
    
    pe_free(&image->pe);
    memset(image, 0, sizeof(*image));
    
    LSW_LOG_INFO("PE image unloaded");
}
