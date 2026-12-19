//! Default process heap, via the genuine ntdll RtlCreateHeap.
//!
//! The loader skips the ntdll entry point (loader init), so the default
//! heap is never created and PEB.ProcessHeap stays NULL. The first
//! DllMain that allocates (kernel32, 384 bytes) then faults in the ntdll
//! heap validation on a null heap handle. Fix: call the genuine
//! RtlCreateHeap (all defaults) after SUD is armed, and store the
//! handle in PEB.ProcessHeap (PEB+0x30) before any DllMain runs.
//! RtlCreateHeap NtAllocateVirtualMemory traps to the dispatcher.

use crate::dllmain::call_win64_6;
use crate::pe::resolve_export_direct;

/// Create the default process heap with RtlCreateHeap(0, NULL, 0, 0,
/// NULL, NULL). Returns the heap handle (PVOID).
pub fn create_process_heap(ntdll_base: u64) -> Result<u64, String> {
    let rtl_create_heap = resolve_export_direct(ntdll_base, "RtlCreateHeap")?;
    let heap = unsafe { call_win64_6(rtl_create_heap, 0, 0, 0, 0, 0, 0) };
    if heap == 0 {
        return Err("RtlCreateHeap returned NULL".to_string());
    }
    Ok(heap)
}
