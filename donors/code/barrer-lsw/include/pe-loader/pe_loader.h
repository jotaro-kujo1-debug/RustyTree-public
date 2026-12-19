/*
 * Copyright (c) 2025 BarrerSoftware
 * Licensed under BarrerSoftware License (BSL) v1.0
 * If it's free, it's free. Period.
 * 
 * PE Loader - Load and execute PE files
 */

#ifndef LSW_PE_LOADER_H
#define LSW_PE_LOADER_H

#include "pe_parser.h"
#include <stdbool.h>

// Loaded PE image
typedef struct {
    pe_file_t pe;
    void* image_base;
    size_t image_size;
    void* entry_point;
    bool loaded;
} pe_image_t;

// Load PE file into memory
bool pe_load_image(pe_image_t* image, const char* filepath);

// Map sections into memory
bool pe_map_sections(pe_image_t* image);

// Resolve imports
bool pe_resolve_imports(pe_image_t* image);

// Resolve delay-load imports (eager)
bool pe_resolve_delay_imports(pe_image_t* image);

// Rebase delay-load IAT entries still holding raw RVAs to thunk VAs (Leo)
bool pe_rebase_delay_iat(pe_image_t* image);

// Apply relocations
bool pe_apply_relocations(pe_image_t* image);

// Process TLS directory callbacks (must run before entry point)
bool pe_process_tls_callbacks(pe_image_t* image);

// Apply correct section protections (RWX) — call after imports are resolved
bool pe_apply_section_permissions(pe_image_t* image);

// Execute PE image
int pe_execute(pe_image_t* image, int argc, char** argv);

// Unload PE image
void pe_unload_image(pe_image_t* image);

// Free all real DLLs loaded by the DLL chain loader
void pe_dll_chain_cleanup(void);

// Set the directory of the main executable (used for DLL search paths).
// Must be called before pe_resolve_imports() so DLLs next to the EXE are found.
void pe_set_exe_dir(const char* dir);

// Invoke stored TLS callbacks with DLL_THREAD_ATTACH for the calling thread.
// Call from thread trampolines after win32_teb_init() and resume, before
// running user code — mirrors the Windows DLL_THREAD_ATTACH notification.
void pe_call_tls_thread_attach(void);
void pe_call_tls_thread_detach(void);

// Set up TLS slot for a DLL loaded at runtime via LoadLibraryA.
// Must be called BEFORE the DLL's DllMain to avoid TLS crashes.
// image_base: where the DLL was mapped in memory.
// tls_dir_rva: the RVA of the TLS directory (0 = DLL has no TLS, function is a no-op).
void pe_tls_setup_runtime_dll(void* image_base, uint32_t tls_dir_rva);

#endif // LSW_PE_LOADER_H
