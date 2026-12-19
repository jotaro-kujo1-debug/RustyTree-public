//! Our KernelBase.dll — Microsoft-compatible, better.
//! Thin Win32 wrappers over our ntdll (raw-dylib imports). No Microsoft
//! code; every function is fresh Rust calling our Nt*/Rtl*.

#![cfg(target_os = "windows")]
#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};
use ourdlls_common::*;

#[panic_handler]
#[cfg(not(test))]
fn panic_handler(_info: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

// Raw-dylib imports from our ntdll (no import library needed; the linker
// records ntdll.dll!Name and the Barrer loader resolves it).
#[link(name = "ntdll", kind = "raw-dylib")]
extern "C" {
    fn NtWriteFile(
        FileHandle: HANDLE,
        Event: HANDLE,
        ApcRoutine: PVOID,
        ApcContext: PVOID,
        IoStatusBlock: *mut IO_STATUS_BLOCK,
        Buffer: *const c_void,
        Length: ULONG,
        ByteOffset: *mut i64,
        Key: *mut ULONG,
    ) -> NTSTATUS;
    fn NtReadFile(
        FileHandle: HANDLE,
        Event: HANDLE,
        ApcRoutine: PVOID,
        ApcContext: PVOID,
        IoStatusBlock: *mut IO_STATUS_BLOCK,
        Buffer: *mut c_void,
        Length: ULONG,
        ByteOffset: *mut i64,
        Key: *mut ULONG,
    ) -> NTSTATUS;
    fn NtClose(Handle: HANDLE) -> NTSTATUS;
    fn NtOpenFile(
        FileHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        IoStatusBlock: *mut IO_STATUS_BLOCK,
        ShareAccess: ULONG,
        OpenOptions: ULONG,
    ) -> NTSTATUS;
    fn NtAllocateVirtualMemory(
        ProcessHandle: HANDLE,
        BaseAddress: *mut PVOID,
        ZeroBits: ULONG_PTR,
        RegionSize: *mut SIZE_T,
        AllocationType: ULONG,
        Protect: ULONG,
    ) -> NTSTATUS;
    fn NtFreeVirtualMemory(
        ProcessHandle: HANDLE,
        BaseAddress: *mut PVOID,
        RegionSize: *mut SIZE_T,
        FreeType: ULONG,
    ) -> NTSTATUS;
    fn NtDelayExecution(Alertable: BOOLEAN, DelayInterval: *mut i64) -> NTSTATUS;
    fn NtCreateFile(
        FileHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        IoStatusBlock: *mut IO_STATUS_BLOCK,
        AllocationSize: *mut i64,
        FileAttributes: ULONG,
        ShareAccess: ULONG,
        CreateDisposition: ULONG,
        CreateOptions: ULONG,
        EaBuffer: PVOID,
        EaLength: ULONG,
    ) -> NTSTATUS;
    fn NtQueryVirtualMemory(
        ProcessHandle: HANDLE,
        BaseAddress: PVOID,
        MemoryInformationClass: ULONG,
        MemoryInformation: PVOID,
        MemoryInformationLength: SIZE_T,
        ReturnLength: *mut SIZE_T,
    ) -> NTSTATUS;
    fn NtQuerySystemTime(SystemTime: *mut i64) -> NTSTATUS;
    fn NtTerminateProcess(ProcessHandle: HANDLE, ExitStatus: NTSTATUS) -> NTSTATUS;
    fn RtlAllocateHeap(HeapHandle: HANDLE, Flags: ULONG, Size: SIZE_T) -> PVOID;
    fn RtlFreeHeap(HeapHandle: HANDLE, Flags: ULONG, BaseAddress: PVOID) -> BOOLEAN;
    fn RtlReAllocateHeap(
        HeapHandle: HANDLE,
        Flags: ULONG,
        BaseAddress: PVOID,
        Size: SIZE_T,
    ) -> PVOID;
    fn RtlSizeHeap(HeapHandle: HANDLE, Flags: ULONG, BaseAddress: PVOID) -> SIZE_T;
    fn RtlCreateHeap(
        Flags: ULONG,
        HeapBase: PVOID,
        ReserveSize: SIZE_T,
        CommitSize: SIZE_T,
        Lock: PVOID,
        Parameters: PVOID,
    ) -> HANDLE;
    fn RtlDestroyHeap(HeapHandle: HANDLE) -> NTSTATUS;
    fn RtlInitializeCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION) -> NTSTATUS;
    fn RtlEnterCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION);
    fn RtlLeaveCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION);
    fn RtlDeleteCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION);
    fn RtlTryEnterCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION) -> BOOLEAN;
    fn RtlNtStatusToDosError(Status: NTSTATUS) -> ULONG;
    fn RtlInitUnicodeString(DestinationString: *mut UNICODE_STRING, SourceString: PCWSTR);
    fn LdrGetProcedureAddress(
        ModuleHandle: HANDLE,
        FunctionName: *const ANSI_STRING,
        Ordinal: WORD,
        FunctionAddress: *mut PVOID,
    ) -> NTSTATUS;
    fn LdrLoadDll(
        PathToFile: PWSTR,
        Flags: ULONG,
        ModuleFileName: *const UNICODE_STRING,
        ModuleHandle: *mut HANDLE,
    ) -> NTSTATUS;
    fn NtCreateEvent(
        EventHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        EventType: ULONG,
        InitialState: BOOLEAN,
    ) -> NTSTATUS;
    fn NtCreateMutant(
        MutantHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        InitialOwner: BOOLEAN,
    ) -> NTSTATUS;
    fn NtCreateSemaphore(
        SemaphoreHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        InitialCount: LONG,
        MaximumCount: LONG,
    ) -> NTSTATUS;
    fn NtOpenEvent(
        EventHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
    ) -> NTSTATUS;
    fn NtOpenMutant(
        MutantHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
    ) -> NTSTATUS;
    fn NtOpenSemaphore(
        SemaphoreHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
    ) -> NTSTATUS;
    fn NtSetEvent(EventHandle: HANDLE, PreviousState: *mut LONG) -> NTSTATUS;
    fn NtResetEvent(EventHandle: HANDLE, PreviousState: *mut LONG) -> NTSTATUS;
    fn NtReleaseMutant(MutantHandle: HANDLE, PreviousCount: *mut ULONG) -> NTSTATUS;
    fn NtReleaseSemaphore(
        SemaphoreHandle: HANDLE,
        ReleaseCount: LONG,
        PreviousCount: *mut LONG,
    ) -> NTSTATUS;
    fn NtWaitForSingleObject(
        Handle: HANDLE,
        Alertable: BOOLEAN,
        Timeout: *mut i64,
    ) -> NTSTATUS;
    fn NtWaitForMultipleObjects(
        Count: ULONG,
        Handles: *const HANDLE,
        WaitType: ULONG,
        Alertable: BOOLEAN,
        Timeout: *mut i64,
    ) -> NTSTATUS;
    fn NtCreateSection(
        SectionHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        MaximumSize: *mut i64,
        SectionPageProtection: ULONG,
        AllocationAttributes: ULONG,
        FileHandle: HANDLE,
    ) -> NTSTATUS;
    fn NtOpenSection(
        SectionHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
    ) -> NTSTATUS;
    fn NtMapViewOfSection(
        SectionHandle: HANDLE,
        ProcessHandle: HANDLE,
        BaseAddress: *mut PVOID,
        ZeroBits: ULONG_PTR,
        CommitSize: SIZE_T,
        SectionOffset: *mut i64,
        ViewSize: *mut SIZE_T,
        InheritDisposition: ULONG,
        AllocationType: ULONG,
        Win32Protect: ULONG,
    ) -> NTSTATUS;
    fn NtUnmapViewOfSection(ProcessHandle: HANDLE, BaseAddress: PVOID) -> NTSTATUS;
    fn NtQueryDirectoryFile(
        FileHandle: HANDLE,
        Event: HANDLE,
        ApcRoutine: PVOID,
        ApcContext: PVOID,
        IoStatusBlock: *mut IO_STATUS_BLOCK,
        FileInformation: PVOID,
        Length: ULONG,
        FileInformationClass: ULONG,
        ReturnSingleEntry: BOOLEAN,
        FileName: PVOID,
        RestartScan: BOOLEAN,
    ) -> NTSTATUS;
    fn NtQueryObject(
        Handle: HANDLE,
        ObjectInformationClass: ULONG,
        ObjectInformation: PVOID,
        ObjectInformationLength: ULONG,
        ReturnLength: *mut ULONG,
    ) -> NTSTATUS;
    fn NtDuplicateObject(
        SourceProcessHandle: HANDLE,
        SourceHandle: HANDLE,
        TargetProcessHandle: HANDLE,
        TargetHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        HandleAttributes: ULONG,
        Options: ULONG,
    ) -> NTSTATUS;
    fn NtCreateTimer(
        TimerHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        TimerType: ULONG,
    ) -> NTSTATUS;
    fn NtSetTimer(
        TimerHandle: HANDLE,
        DueTime: *mut i64,
        TimerApcRoutine: PVOID,
        TimerContext: PVOID,
        ResumeTimer: BOOLEAN,
        Period: LONG,
        PreviousState: *mut BOOLEAN,
    ) -> NTSTATUS;
    fn NtCancelTimer(TimerHandle: HANDLE, CurrentState: *mut BOOLEAN) -> NTSTATUS;
    fn NtCreateThread(
        ThreadHandle: *mut HANDLE,
        DesiredAccess: ULONG,
        ObjectAttributes: *mut OBJECT_ATTRIBUTES,
        ProcessHandle: HANDLE,
        ClientId: PVOID,
        ThreadContext: PVOID,
        InitialTeb: PVOID,
        CreateSuspended: BOOLEAN,
    ) -> NTSTATUS;
    fn NtTerminateThread(ThreadHandle: HANDLE, ExitStatus: NTSTATUS) -> NTSTATUS;
    fn NtQueryInformationThread(
        ThreadHandle: HANDLE,
        ThreadInformationClass: ULONG,
        ThreadInformation: PVOID,
        ThreadInformationLength: ULONG,
        ReturnLength: *mut ULONG,
    ) -> NTSTATUS;
}

#[repr(C)]
pub struct IO_STATUS_BLOCK {
    pub Status: NTSTATUS, // actually a union; Status is the first field
    pub Information: ULONG_PTR,
}

#[repr(C)]
pub struct OBJECT_ATTRIBUTES {
    pub Length: ULONG,
    pub RootDirectory: HANDLE,
    pub ObjectName: *mut UNICODE_STRING,
    pub Attributes: ULONG,
    pub SecurityDescriptor: PVOID,
    pub SecurityQualityOfService: PVOID,
}

// ---------------------------------------------------------------------------
// Handles / errors / process.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn GetLastError() -> DWORD {
    get_last_error()
}

#[no_mangle]
// ---- GetCurrentPackageId (real implementation) ----
// combase delay-imports this from ext-ms-win-kernel32-package-current-
// l1-1-0. For a non-packaged (classic Win32) process there is no package
// ID: return 0 and set last error to APPMODEL_ERROR_NO_PACKAGE (15700).
// The caller (combase) queries the required size with a NULL buffer;
// returning 0 (not ERROR_INSUFFICIENT_BUFFER 122) takes its not-packaged
// path. Our ntdll does not host this; kernelbase does (kernel32 forwards
// to kernelbase for the same API in genuine Windows).
#[no_mangle]
pub extern "C" fn GetCurrentPackageId(
    package_id_length: *mut u32,
    package_id: *mut u8,
) -> u32 {
    let _ = package_id;
    if !package_id_length.is_null() {
        unsafe {
            *package_id_length = 0;
        }
    }
    SetLastError(15700);
    0
}

#[no_mangle]
pub extern "C" fn SetLastError(dwErrCode: DWORD) {
    set_last_error(dwErrCode);
}

#[no_mangle]
pub extern "C" fn GetCurrentProcessId() -> DWORD {
    // nanokrnl runs a single process; the host pid is not exposed.
    // Return 1 (the Windows "System" pid is 4; 1 is unused but valid).
    1
}

#[no_mangle]
pub extern "C" fn GetCurrentThreadId() -> DWORD {
    1
}

#[no_mangle]
pub extern "C" fn GetCurrentProcess() -> HANDLE {
    -1isize as HANDLE // pseudo-handle
}

#[no_mangle]
pub extern "C" fn GetCurrentThread() -> HANDLE {
    -2isize as HANDLE // pseudo-handle
}

#[no_mangle]
pub extern "C" fn IsDebuggerPresent() -> BOOL {
    FALSE
}

#[no_mangle]
pub extern "C" fn ExitProcess(uExitCode: DWORD) -> ! {
    unsafe {
        let _ = NtTerminateProcess(-1isize as HANDLE, uExitCode);
    }
    loop {
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "C" fn TerminateProcess(hProcess: HANDLE, uExitCode: DWORD) -> BOOL {
    unsafe {
        let st = NtTerminateProcess(hProcess, uExitCode);
        if st == STATUS_SUCCESS {
            TRUE
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            FALSE
        }
    }
}

static mut UNHANDLED_FILTER: PVOID = core::ptr::null_mut();

#[no_mangle]
pub extern "C" fn SetUnhandledExceptionFilter(lpTopLevelExceptionFilter: PVOID) -> PVOID {
    unsafe {
        let prev = UNHANDLED_FILTER;
        UNHANDLED_FILTER = lpTopLevelExceptionFilter;
        prev
    }
}

// ---------------------------------------------------------------------------
// Standard handles / file I/O.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn GetStdHandle(nStdHandle: DWORD) -> HANDLE {
    match nStdHandle {
        STD_INPUT_HANDLE => 0 as HANDLE,
        STD_OUTPUT_HANDLE => 1 as HANDLE,
        STD_ERROR_HANDLE => 2 as HANDLE,
        _ => {
            set_last_error(6); // ERROR_INVALID_HANDLE
            INVALID_HANDLE_VALUE
        }
    }
}

#[no_mangle]
pub extern "C" fn WriteFile(
    hFile: HANDLE,
    lpBuffer: *const c_void,
    nNumberOfBytesToWrite: DWORD,
    lpNumberOfBytesWritten: *mut DWORD,
    lpOverlapped: PVOID,
) -> BOOL {
    let _ = lpOverlapped;
    unsafe {
        let mut iosb = IO_STATUS_BLOCK {
            Status: 0,
            Information: 0,
        };
        let st = NtWriteFile(
            hFile,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &mut iosb,
            lpBuffer,
            nNumberOfBytesToWrite,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        if st == STATUS_SUCCESS {
            if !lpNumberOfBytesWritten.is_null() {
                *lpNumberOfBytesWritten = iosb.Information as DWORD;
            }
            TRUE
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            if !lpNumberOfBytesWritten.is_null() {
                *lpNumberOfBytesWritten = 0;
            }
            FALSE
        }
    }
}

#[no_mangle]
pub extern "C" fn ReadFile(
    hFile: HANDLE,
    lpBuffer: *mut c_void,
    nNumberOfBytesToRead: DWORD,
    lpNumberOfBytesRead: *mut DWORD,
    lpOverlapped: PVOID,
) -> BOOL {
    let _ = lpOverlapped;
    unsafe {
        let mut iosb = IO_STATUS_BLOCK {
            Status: 0,
            Information: 0,
        };
        let st = NtReadFile(
            hFile,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &mut iosb,
            lpBuffer,
            nNumberOfBytesToRead,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        if st == STATUS_SUCCESS {
            if !lpNumberOfBytesRead.is_null() {
                *lpNumberOfBytesRead = iosb.Information as DWORD;
            }
            TRUE
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            if !lpNumberOfBytesRead.is_null() {
                *lpNumberOfBytesRead = 0;
            }
            FALSE
        }
    }
}

#[no_mangle]
pub extern "C" fn CloseHandle(hObject: HANDLE) -> BOOL {
    unsafe {
        // Standard handles (0/1/2) and pseudo-handles are not closable.
        let v = hObject as usize;
        if v <= 2 {
            return TRUE;
        }
        let st = NtClose(hObject);
        if st == STATUS_SUCCESS {
            TRUE
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            FALSE
        }
    }
}

#[no_mangle]
pub extern "C" fn GetFileType(hFile: HANDLE) -> DWORD {
    let _ = hFile;
    2 // FILE_TYPE_CHAR (console) — the std handles are console.
}

#[no_mangle]
pub extern "C" fn CreateFileW(
    lpFileName: PCWSTR,
    dwDesiredAccess: DWORD,
    dwShareMode: DWORD,
    lpSecurityAttributes: PVOID,
    dwCreationDisposition: DWORD,
    dwFlagsAndAttributes: DWORD,
    hTemplateFile: HANDLE,
) -> HANDLE {
    let _ = lpSecurityAttributes;
    let _ = hTemplateFile;
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        RtlInitUnicodeString(&mut us, lpFileName);
        let mut oa = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as ULONG,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: &mut us,
            Attributes: 0x40, // OBJ_CASE_INSENSITIVE
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        let mut iosb = IO_STATUS_BLOCK {
            Status: 0,
            Information: 0,
        };
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtCreateFile(
            &mut handle,
            dwDesiredAccess,
            &mut oa,
            &mut iosb,
            core::ptr::null_mut(),
            dwFlagsAndAttributes,
            dwShareMode,
            dwCreationDisposition,
            0,
            core::ptr::null_mut(),
            0,
        );
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            INVALID_HANDLE_VALUE
        }
    }
}

#[no_mangle]
pub extern "C" fn CreateFileA(
    lpFileName: PCSTR,
    dwDesiredAccess: DWORD,
    dwShareMode: DWORD,
    lpSecurityAttributes: PVOID,
    dwCreationDisposition: DWORD,
    dwFlagsAndAttributes: DWORD,
    hTemplateFile: HANDLE,
) -> HANDLE {
    // ANSI -> wide (ASCII only in slice 1).
    let mut buf = [0u16; 512];
    let mut i = 0usize;
    unsafe {
        while i < 511 && *lpFileName.add(i) != 0 {
            buf[i] = *lpFileName.add(i) as u16;
            i += 1;
        }
    }
    buf[i] = 0;
    CreateFileW(
        buf.as_ptr(),
        dwDesiredAccess,
        dwShareMode,
        lpSecurityAttributes,
        dwCreationDisposition,
        dwFlagsAndAttributes,
        hTemplateFile,
    )
}

// ---------------------------------------------------------------------------
// Heap.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn GetProcessHeap() -> HANDLE {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return core::ptr::null_mut();
    }
    unsafe { (*peb).ProcessHeap }
}

#[no_mangle]
pub extern "C" fn HeapAlloc(hHeap: HANDLE, dwFlags: DWORD, dwBytes: SIZE_T) -> LPVOID {
    unsafe { RtlAllocateHeap(hHeap, dwFlags, dwBytes) }
}

#[no_mangle]
pub extern "C" fn HeapFree(hHeap: HANDLE, dwFlags: DWORD, lpMem: LPVOID) -> BOOL {
    unsafe {
        if RtlFreeHeap(hHeap, dwFlags, lpMem) != 0 {
            TRUE
        } else {
            FALSE
        }
    }
}

#[no_mangle]
pub extern "C" fn HeapReAlloc(
    hHeap: HANDLE,
    dwFlags: DWORD,
    lpMem: LPVOID,
    dwBytes: SIZE_T,
) -> LPVOID {
    unsafe { RtlReAllocateHeap(hHeap, dwFlags, lpMem, dwBytes) }
}

#[no_mangle]
pub extern "C" fn HeapSize(hHeap: HANDLE, dwFlags: DWORD, lpMem: LPVOID) -> SIZE_T {
    unsafe { RtlSizeHeap(hHeap, dwFlags, lpMem) }
}

#[no_mangle]
pub extern "C" fn HeapCreate(
    flOptions: DWORD,
    dwInitialSize: SIZE_T,
    dwMaximumSize: SIZE_T,
) -> HANDLE {
    unsafe {
        RtlCreateHeap(
            flOptions,
            core::ptr::null_mut(),
            dwMaximumSize,
            dwInitialSize,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    }
}

#[no_mangle]
pub extern "C" fn HeapDestroy(hHeap: HANDLE) -> BOOL {
    // Never destroy the process heap.
    let ph = GetProcessHeap();
    if hHeap == ph || hHeap.is_null() {
        return FALSE;
    }
    unsafe {
        if RtlDestroyHeap(hHeap) == STATUS_SUCCESS {
            TRUE
        } else {
            FALSE
        }
    }
}

// ---------------------------------------------------------------------------
// Virtual memory.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn VirtualAlloc(
    lpAddress: LPVOID,
    dwSize: SIZE_T,
    flAllocationType: DWORD,
    flProtect: DWORD,
) -> LPVOID {
    unsafe {
        let mut base = lpAddress;
        let mut size = dwSize;
        let st = NtAllocateVirtualMemory(
            -1isize as HANDLE,
            &mut base,
            0,
            &mut size,
            flAllocationType,
            flProtect,
        );
        if st == STATUS_SUCCESS {
            base
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn VirtualFree(lpAddress: LPVOID, dwSize: SIZE_T, dwFreeType: DWORD) -> BOOL {
    unsafe {
        let mut base = lpAddress;
        let mut size = dwSize;
        let st = NtFreeVirtualMemory(-1isize as HANDLE, &mut base, &mut size, dwFreeType);
        if st == STATUS_SUCCESS {
            TRUE
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            FALSE
        }
    }
}

#[no_mangle]
pub extern "C" fn VirtualProtect(
    lpAddress: LPVOID,
    dwSize: SIZE_T,
    flNewProtect: DWORD,
    lpflOldProtect: *mut DWORD,
) -> BOOL {
    // TEMPORARY (slice 1): nanokrnl's dispatcher has no NtProtectVirtualMemory
    // arm yet, and the loader maps the whole image RW, so a protection
    // change is a no-op that "succeeds". The old protect is reported as
    // PAGE_READWRITE. This is revisited when the dispatcher arm lands.
    let _ = (lpAddress, dwSize, flNewProtect);
    unsafe {
        if !lpflOldProtect.is_null() {
            *lpflOldProtect = 0x04; // PAGE_READWRITE
        }
    }
    TRUE
}

#[repr(C)]
pub struct MEMORY_BASIC_INFORMATION {
    pub BaseAddress: PVOID,
    pub AllocationBase: PVOID,
    pub AllocationProtect: DWORD,
    pub PartitionId: WORD,
    pub RegionSize: SIZE_T,
    pub State: DWORD,
    pub Protect: DWORD,
    pub Type: DWORD,
}

#[no_mangle]
#[no_mangle]
pub extern "C" fn VirtualUnlock(lpAddress: LPVOID, dwSize: SIZE_T) -> BOOL {
    let _ = (lpAddress, dwSize);
    TRUE
}

#[no_mangle]
pub extern "C" fn VirtualQuery(
    lpAddress: LPCVOID,
    lpBuffer: *mut MEMORY_BASIC_INFORMATION,
    dwLength: SIZE_T,
) -> SIZE_T {
    unsafe {
        if lpBuffer.is_null() || dwLength < size_of::<MEMORY_BASIC_INFORMATION>() {
            set_last_error(87);
            return 0;
        }
        let mut ret_len: SIZE_T = 0;
        let st = NtQueryVirtualMemory(
            -1isize as HANDLE,
            lpAddress as PVOID,
            0, // MemoryBasicInformation
            lpBuffer as PVOID,
            size_of::<MEMORY_BASIC_INFORMATION>(),
            &mut ret_len,
        );
        if st == STATUS_SUCCESS {
            size_of::<MEMORY_BASIC_INFORMATION>()
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            0
        }
    }
}

// ---------------------------------------------------------------------------
// TLS. TEB+0x1480 is TlsSlots[64].
// ---------------------------------------------------------------------------

static TLS_NEXT: AtomicU32 = AtomicU32::new(0);

fn tls_slots() -> *mut PVOID {
    unsafe { (NtCurrentTeb() as *mut u8).add(0x1480) as *mut PVOID }
}

#[no_mangle]
pub extern "C" fn TlsAlloc() -> DWORD {
    let idx = TLS_NEXT.fetch_add(1, Ordering::Relaxed);
    if idx >= 64 {
        set_last_error(8); // ERROR_NOT_ENOUGH_MEMORY
        return 0xFFFFFFFF;
    }
    idx
}

#[no_mangle]
pub extern "C" fn TlsGetValue(dwTlsIndex: DWORD) -> LPVOID {
    if dwTlsIndex >= 64 {
        return core::ptr::null_mut();
    }
    unsafe { *tls_slots().add(dwTlsIndex as usize) }
}

#[no_mangle]
pub extern "C" fn TlsSetValue(dwTlsIndex: DWORD, lpTlsValue: LPVOID) -> BOOL {
    if dwTlsIndex >= 64 {
        set_last_error(87);
        return FALSE;
    }
    unsafe {
        *tls_slots().add(dwTlsIndex as usize) = lpTlsValue;
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn TlsFree(dwTlsIndex: DWORD) -> BOOL {
    if dwTlsIndex >= 64 {
        set_last_error(87);
        return FALSE;
    }
    unsafe {
        *tls_slots().add(dwTlsIndex as usize) = core::ptr::null_mut();
    }
    TRUE
}

// ---------------------------------------------------------------------------
// Critical sections (wrap ntdll Rtl*).
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn InitializeCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    unsafe {
        let st = RtlInitializeCriticalSection(lpCriticalSection);
        let _ = st;
    }
}

#[no_mangle]
pub extern "C" fn InitializeCriticalSectionAndSpinCount(
    lpCriticalSection: *mut RTL_CRITICAL_SECTION,
    dwSpinCount: DWORD,
) -> BOOL {
    unsafe {
        // ntdll has RtlInitializeCriticalSectionAndSpinCount; reuse the
        // plain init and set SpinCount here.
        let st = RtlInitializeCriticalSection(lpCriticalSection);
        if st == STATUS_SUCCESS {
            (*lpCriticalSection).SpinCount = dwSpinCount as ULONG_PTR;
            TRUE
        } else {
            FALSE
        }
    }
}

#[no_mangle]
pub extern "C" fn EnterCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    unsafe {
        RtlEnterCriticalSection(lpCriticalSection);
    }
}

#[no_mangle]
pub extern "C" fn LeaveCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    unsafe {
        RtlLeaveCriticalSection(lpCriticalSection);
    }
}

#[no_mangle]
pub extern "C" fn DeleteCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    unsafe {
        RtlDeleteCriticalSection(lpCriticalSection);
    }
}

#[no_mangle]
pub extern "C" fn TryEnterCriticalSection(
    lpCriticalSection: *mut RTL_CRITICAL_SECTION,
) -> BOOL {
    unsafe {
        if RtlTryEnterCriticalSection(lpCriticalSection) != 0 {
            TRUE
        } else {
            FALSE
        }
    }
}

// ---------------------------------------------------------------------------
// Sleep / time.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn Sleep(dwMilliseconds: DWORD) {
    unsafe {
        // NtDelayExecution takes a 100ns interval, negative = relative.
        let mut interval: i64 = -(dwMilliseconds as i64) * 10_000;
        let _ = NtDelayExecution(0, &mut interval);
    }
}

#[no_mangle]
pub extern "C" fn GetTickCount() -> DWORD {
    // FILETIME (100ns since 1601) -> ms since boot is not available; use
    // the low 32 bits of the current FILETIME-derived ms count.
    let mut ft: i64 = 0;
    unsafe {
        let _ = NtQuerySystemTime(&mut ft);
    }
    ((ft / 10_000) & 0xFFFFFFFF) as DWORD
}

#[no_mangle]
pub extern "C" fn GetTickCount64() -> ULONGLONG {
    let mut ft: i64 = 0;
    unsafe {
        let _ = NtQuerySystemTime(&mut ft);
    }
    (ft / 10_000) as ULONGLONG
}

#[no_mangle]
pub extern "C" fn GetSystemTimeAsFileTime(lpSystemTimeAsFileTime: *mut i64) {
    unsafe {
        if lpSystemTimeAsFileTime.is_null() {
            return;
        }
        let _ = NtQuerySystemTime(lpSystemTimeAsFileTime);
    }
}

#[repr(C)]
pub struct SYSTEMTIME {
    pub wYear: WORD,
    pub wMonth: WORD,
    pub wDayOfWeek: WORD,
    pub wDay: WORD,
    pub wHour: WORD,
    pub wMinute: WORD,
    pub wSecond: WORD,
    pub wMilliseconds: WORD,
}

fn filetime_to_systemtime(ft: i64, out: *mut SYSTEMTIME) {
    // Civil-from-days (Howard Hinnant's algorithm), UTC.
    let days = ft.div_euclid(86400_000_0000i64);
    let rem = ft.rem_euclid(86400_000_0000i64);
    let secs = rem / 10_000_000;
    let ms = (rem % 10_000_000) / 10_000;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    unsafe {
        (*out).wYear = y as WORD;
        (*out).wMonth = m as WORD;
        (*out).wDay = d as WORD;
        (*out).wDayOfWeek = ((days + 4).rem_euclid(7)) as WORD; // 1601-01-01 was Monday
        (*out).wHour = (secs / 3600) as WORD;
        (*out).wMinute = ((secs % 3600) / 60) as WORD;
        (*out).wSecond = (secs % 60) as WORD;
        (*out).wMilliseconds = ms as WORD;
    }
}

#[no_mangle]
pub extern "C" fn GetSystemTime(lpSystemTime: *mut SYSTEMTIME) {
    let mut ft: i64 = 0;
    unsafe {
        let _ = NtQuerySystemTime(&mut ft);
    }
    filetime_to_systemtime(ft, lpSystemTime);
}

#[no_mangle]
pub extern "C" fn GetLocalTime(lpSystemTime: *mut SYSTEMTIME) {
    // Slice 1: UTC (no timezone). The test apps do not depend on local time.
    GetSystemTime(lpSystemTime);
}

// ---------------------------------------------------------------------------
// Modules (GetModuleHandle / GetProcAddress / LoadLibrary / FreeLibrary).
// ---------------------------------------------------------------------------

fn module_base_by_name_wide(name: PCWSTR, len_chars: usize) -> PVOID {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let ldr = (*peb).Ldr;
        if ldr.is_null() {
            return core::ptr::null_mut();
        }
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        while cur != head && !cur.is_null() {
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            let nl = (*entry).BaseDllName.Length as usize / 2;
            if nl == len_chars {
                let mut eq = true;
                for i in 0..len_chars {
                    let mut a = *(*entry).BaseDllName.Buffer.add(i);
                    let mut b = *name.add(i);
                    if (0x41..=0x5A).contains(&a) {
                        a += 32;
                    }
                    if (0x41..=0x5A).contains(&b) {
                        b += 32;
                    }
                    if a != b {
                        eq = false;
                        break;
                    }
                }
                if eq {
                    return (*entry).DllBase;
                }
            }
            cur = (*cur).Flink;
        }
        core::ptr::null_mut()
    }
}

/// Find the loaded module containing `addr` (for
/// GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS). Walks the PEB LDR list and
/// matches DllBase <= addr < DllBase+SizeOfImage, same as RtlPcToFileHeader.
fn module_base_by_address(addr: PVOID) -> PVOID {
    let peb = NtCurrentPeb();
    if peb.is_null() || addr.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let ldr = (*peb).Ldr;
        if ldr.is_null() {
            return core::ptr::null_mut();
        }
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        let a = addr as usize;
        while cur != head && !cur.is_null() {
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            let base = (*entry).DllBase as usize;
            let size = (*entry).SizeOfImage as usize;
            if base != 0 && size != 0 && a >= base && a < base + size {
                return (*entry).DllBase;
            }
            cur = (*cur).Flink;
        }
        core::ptr::null_mut()
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleW(lpModuleName: PCWSTR) -> HANDLE {
    if lpModuleName.is_null() {
        let peb = NtCurrentPeb();
        if peb.is_null() {
            return core::ptr::null_mut();
        }
        unsafe { (*peb).ImageBaseAddress }
    } else {
        module_base_by_name_wide(lpModuleName, wide_len(lpModuleName))
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleA(lpModuleName: PCSTR) -> HANDLE {
    if lpModuleName.is_null() {
        return GetModuleHandleW(core::ptr::null());
    }
    let mut buf = [0u16; 260];
    let mut i = 0usize;
    unsafe {
        while i < 259 && *lpModuleName.add(i) != 0 {
            buf[i] = *lpModuleName.add(i) as u16;
            i += 1;
        }
    }
    buf[i] = 0;
    module_base_by_name_wide(buf.as_ptr(), i)
}

#[no_mangle]
pub extern "C" fn GetModuleHandleExW(
    dwFlags: DWORD,
    lpModuleName: PCWSTR,
    phModule: *mut HANDLE,
) -> BOOL {
    // GET_MODULE_HANDLE_EX_FLAG_PIN (0x1): pin the module so it cannot be
    // unloaded. We never unload, so this is a no-op (accepted).
    // GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT (0x2): no refcount
    // change. We do not track refcounts, so this is a no-op (accepted).
    // GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS (0x4): lpModuleName is an
    // address inside the module, not a name (bcrypt pins itself this way:
    // GetModuleHandleExW(PIN|FROM_ADDRESS, DllMain, &h)).
    const FLAG_FROM_ADDRESS: DWORD = 0x4;
    unsafe {
        if phModule.is_null() {
            set_last_error(87);
            return FALSE;
        }
        let h = if dwFlags & FLAG_FROM_ADDRESS != 0 {
            if lpModuleName.is_null() {
                set_last_error(87);
                return FALSE;
            }
            module_base_by_address(lpModuleName as PVOID)
        } else {
            GetModuleHandleW(lpModuleName)
        };
        if h.is_null() {
            set_last_error(126);
            return FALSE;
        }
        *phModule = h;
        TRUE
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleExA(
    dwFlags: DWORD,
    lpModuleName: PCSTR,
    phModule: *mut HANDLE,
) -> BOOL {
    const FLAG_FROM_ADDRESS: DWORD = 0x4;
    unsafe {
        if phModule.is_null() {
            set_last_error(87);
            return FALSE;
        }
        let h = if dwFlags & FLAG_FROM_ADDRESS != 0 {
            if lpModuleName.is_null() {
                set_last_error(87);
                return FALSE;
            }
            module_base_by_address(lpModuleName as PVOID)
        } else {
            GetModuleHandleA(lpModuleName)
        };
        if h.is_null() {
            set_last_error(126);
            return FALSE;
        }
        *phModule = h;
        TRUE
    }
}

/// SID layout: Revision u8, SubAuthorityCount u8, IdentifierAuthority [u8;6]
/// (big-endian), SubAuthority [u32] (little-endian). CreateWellKnownSid builds
/// the SID for an absolute well-known type (DomainSid must be NULL for these;
/// domain-relative types return FALSE). cbSid is in/out: the caller's buffer
/// size on entry, the SID size on success, or the required size if the buffer
/// is too small (ERROR_INSUFFICIENT_BUFFER). advapi32 DllMain creates
/// WinLocalSystemSid, WinServiceSid and WinBuiltinAdministratorsSid this way.
#[no_mangle]
pub extern "C" fn CreateWellKnownSid(
    WellKnownSidType: DWORD,
    DomainSid: PVOID,
    pSid: PVOID,
    cbSid: *mut DWORD,
) -> BOOL {
    const NT: u64 = 5;
    const WORLD: u64 = 1;
    const LOCAL: u64 = 2;
    const CREATOR: u64 = 3;
    const NULL_AUTH: u64 = 0;
    let (auth, subs): (u64, &[u32]) = match WellKnownSidType {
        0 => (NULL_AUTH, &[]),      // WinNullSid S-1-0-0
        1 => (WORLD, &[0]),         // WinWorldSid S-1-1-0
        2 => (LOCAL, &[0]),         // WinLocalSid S-1-2-0
        3 => (CREATOR, &[0]),       // WinCreatorOwnerSid S-1-3-0
        4 => (CREATOR, &[1]),       // WinCreatorGroupSid S-1-3-1
        5 => (CREATOR, &[2]),       // WinCreatorOwnerServerSid S-1-3-2
        6 => (CREATOR, &[3]),       // WinCreatorGroupServerSid S-1-3-3
        7 => (NT, &[]),             // WinNtAuthoritySid S-1-5
        8 => (NT, &[1]),            // WinDialupSid S-1-5-1
        9 => (NT, &[2]),            // WinNetworkSid S-1-5-2
        10 => (NT, &[3]),           // WinBatchSid S-1-5-3
        11 => (NT, &[4]),           // WinInteractiveSid S-1-5-4
        12 => (NT, &[6]),           // WinServiceSid S-1-5-6
        13 => (NT, &[7]),           // WinAnonymousSid S-1-5-7
        14 => (NT, &[8]),           // WinProxySid S-1-5-8
        15 => (NT, &[9]),           // WinEnterpriseControllersSid S-1-5-9
        16 => (NT, &[10]),          // WinSelfSid S-1-5-10
        17 => (NT, &[11]),          // WinAuthenticatedUserSid S-1-5-11
        18 => (NT, &[12]),          // WinRestrictedCodeSid S-1-5-12
        19 => (NT, &[13]),          // WinTerminalServerSid S-1-5-13
        20 => (NT, &[14]),          // WinRemoteLogonIdSid S-1-5-14
        21 => (NT, &[15]),          // WinLogonIdsSid S-1-5-15
        22 => (NT, &[18]),          // WinLocalSystemSid S-1-5-18
        23 => (NT, &[19]),          // WinLocalServiceSid S-1-5-19
        24 => (NT, &[20]),          // WinNetworkServiceSid S-1-5-20
        25 => (NT, &[32]),          // WinBuiltinDomainSid S-1-5-32
        26 => (NT, &[32, 544]),     // WinBuiltinAdministratorsSid S-1-5-32-544
        27 => (NT, &[32, 545]),     // WinBuiltinUsersSid S-1-5-32-545
        28 => (NT, &[32, 546]),     // WinBuiltinGuestsSid S-1-5-32-546
        29 => (NT, &[32, 547]),     // WinBuiltinPowerUsersSid S-1-5-32-547
        30 => (NT, &[32, 548]),     // WinBuiltinAccountOperatorsSid S-1-5-32-548
        31 => (NT, &[32, 549]),     // WinBuiltinSystemOperatorsSid S-1-5-32-549
        32 => (NT, &[32, 550]),     // WinBuiltinPrintOperatorsSid S-1-5-32-550
        33 => (NT, &[32, 551]),     // WinBuiltinBackupOperatorsSid S-1-5-32-551
        34 => (NT, &[32, 552]),     // WinBuiltinReplicatorSid S-1-5-32-552
        35 => (NT, &[32, 554]),     // WinBuiltinPreWindows2000CompatibleAccessSid
        36 => (NT, &[32, 555]),     // WinBuiltinRemoteDesktopUsersSid S-1-5-32-555
        37 => (NT, &[32, 556]),     // WinBuiltinNetworkConfigurationOperatorsSid
        _ => {
            set_last_error(87); // ERROR_INVALID_PARAMETER
            return FALSE;
        }
    };
    if !DomainSid.is_null() {
        set_last_error(87);
        return FALSE;
    }
    if pSid.is_null() || cbSid.is_null() {
        set_last_error(87);
        return FALSE;
    }
    let need = 8usize + 4 * subs.len();
    unsafe {
        if (*cbSid as usize) < need {
            *cbSid = need as DWORD;
            set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
            return FALSE;
        }
        let out = pSid as *mut u8;
        *out = 1; // Revision
        *out.add(1) = subs.len() as u8; // SubAuthorityCount
        // IdentifierAuthority, big-endian (6 bytes).
        let ab = auth.to_be_bytes();
        core::ptr::copy_nonoverlapping(ab.as_ptr().add(2), out.add(2), 6);
        for (i, sv) in subs.iter().enumerate() {
            let dst = out.add(8 + 4 * i) as *mut u32;
            core::ptr::write_unaligned(dst, *sv);
        }
        *cbSid = need as DWORD;
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn GetProcAddress(hModule: HANDLE, lpProcName: PCSTR) -> PVOID {
    if hModule.is_null() || lpProcName.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        // High word set => ordinal (MAKEINTRESOURCE).
        if (lpProcName as usize) < 0x10000 {
            let ord = lpProcName as usize as WORD;
            let mut addr: PVOID = core::ptr::null_mut();
            let st = LdrGetProcedureAddress(hModule, core::ptr::null(), ord, &mut addr);
            if st == STATUS_SUCCESS {
                return addr;
            }
            return core::ptr::null_mut();
        }
        let mut len = 0usize;
        while *lpProcName.add(len) != 0 {
            len += 1;
        }
        let ans = ANSI_STRING {
            Length: len as USHORT,
            MaximumLength: (len + 1) as USHORT,
            Buffer: lpProcName as PSTR,
        };
        let mut addr: PVOID = core::ptr::null_mut();
        let st = LdrGetProcedureAddress(hModule, &ans, 0, &mut addr);
        if st == STATUS_SUCCESS {
            addr
        } else {
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn LoadLibraryA(lpLibFileName: PCSTR) -> HANDLE {
    if lpLibFileName.is_null() {
        return core::ptr::null_mut();
    }
    let mut buf = [0u16; 260];
    let mut i = 0usize;
    unsafe {
        while i < 259 && *lpLibFileName.add(i) != 0 {
            buf[i] = *lpLibFileName.add(i) as u16;
            i += 1;
        }
    }
    buf[i] = 0;
    LoadLibraryW(buf.as_ptr())
}

#[no_mangle]
pub extern "C" fn LoadLibraryW(lpLibFileName: PCWSTR) -> HANDLE {
    if lpLibFileName.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        RtlInitUnicodeString(&mut us, lpLibFileName);
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = LdrLoadDll(core::ptr::null_mut(), 0, &us, &mut handle);
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn LoadLibraryExW(
    lpLibFileName: PCWSTR,
    hFile: HANDLE,
    dwFlags: DWORD,
) -> HANDLE {
    let _ = (hFile, dwFlags);
    LoadLibraryW(lpLibFileName)
}

#[no_mangle]
pub extern "C" fn LoadLibraryExA(
    lpLibFileName: PCSTR,
    hFile: HANDLE,
    dwFlags: DWORD,
) -> HANDLE {
    let _ = (hFile, dwFlags);
    LoadLibraryA(lpLibFileName)
}

#[no_mangle]
pub extern "C" fn FreeLibrary(hLibModule: HANDLE) -> BOOL {
    let _ = hLibModule;
    TRUE // slice 1: never unload (refcounting is a later slice)
}

#[no_mangle]
pub extern "C" fn GetModuleFileNameW(
    hModule: HANDLE,
    lpFilename: PWSTR,
    nSize: DWORD,
) -> DWORD {
    unsafe {
        let peb = NtCurrentPeb();
        if peb.is_null() || lpFilename.is_null() || nSize == 0 {
            return 0;
        }
        let ldr = (*peb).Ldr;
        if ldr.is_null() {
            return 0;
        }
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        // hModule == NULL => the main image.
        let target = if hModule.is_null() {
            (*peb).ImageBaseAddress
        } else {
            hModule
        };
        while cur != head && !cur.is_null() {
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            if (*entry).DllBase == target {
                let len = ((*entry).FullDllName.Length as usize / 2).min((nSize - 1) as usize);
                core::ptr::copy_nonoverlapping(
                    (*entry).FullDllName.Buffer,
                    lpFilename,
                    len,
                );
                *lpFilename.add(len) = 0;
                return len as DWORD;
            }
            cur = (*cur).Flink;
        }
        0
    }
}

#[no_mangle]
pub extern "C" fn GetModuleFileNameA(
    hModule: HANDLE,
    lpFilename: PSTR,
    nSize: DWORD,
) -> DWORD {
    let mut wbuf = [0u16; 512];
    let len = GetModuleFileNameW(hModule, wbuf.as_mut_ptr(), 512);
    if len == 0 {
        return 0;
    }
    let copy = (len as usize).min((nSize - 1) as usize);
    unsafe {
        for i in 0..copy {
            *lpFilename.add(i) = wbuf[i] as i8;
        }
        *lpFilename.add(copy) = 0;
    }
    copy as DWORD
}

// ---------------------------------------------------------------------------
// Command line / startup info / environment.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn GetCommandLineW() -> PCWSTR {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return [0u16].as_ptr();
    }
    unsafe {
        let params = (*peb).ProcessParameters as *mut ProcessParameters;
        if params.is_null() {
            return [0u16].as_ptr();
        }
        let buf = (*params).CommandLine.Buffer as PCWSTR;
        if buf.is_null() {
            return [0u16].as_ptr();
        }
        buf
    }
}

#[no_mangle]
pub extern "C" fn GetCommandLineA() -> PCSTR {
    // Slice 1: return a static empty string (the test apps do not use it).
    b"\0".as_ptr() as PCSTR
}

#[repr(C)]
struct ProcessParameters {
    pub _pad: [u8; 0x70],
    pub CommandLine: UNICODE_STRING, // offset 0x70
    pub Environment: PVOID,          // offset 0x80
}

#[repr(C)]
pub struct STARTUPINFOW {
    pub cb: DWORD,
    pub lpReserved: PWSTR,
    pub lpDesktop: PWSTR,
    pub lpTitle: PWSTR,
    pub dwX: DWORD,
    pub dwY: DWORD,
    pub dwXSize: DWORD,
    pub dwYSize: DWORD,
    pub dwXCountChars: DWORD,
    pub dwYCountChars: DWORD,
    pub dwFillAttribute: DWORD,
    pub dwFlags: DWORD,
    pub wShowWindow: WORD,
    pub cbReserved2: WORD,
    pub lpReserved2: *mut u8,
    pub hStdInput: HANDLE,
    pub hStdOutput: HANDLE,
    pub hStdError: HANDLE,
}

#[no_mangle]
pub extern "C" fn GetStartupInfoW(lpStartupInfo: *mut STARTUPINFOW) {
    unsafe {
        if lpStartupInfo.is_null() {
            return;
        }
        core::ptr::write_bytes(lpStartupInfo as *mut u8, 0, size_of::<STARTUPINFOW>());
        (*lpStartupInfo).cb = size_of::<STARTUPINFOW>() as DWORD;
        (*lpStartupInfo).hStdInput = 0 as HANDLE;
        (*lpStartupInfo).hStdOutput = 1 as HANDLE;
        (*lpStartupInfo).hStdError = 2 as HANDLE;
        (*lpStartupInfo).dwFlags = 0x100; // STARTF_USESTDHANDLES
    }
}

#[no_mangle]
pub extern "C" fn GetStartupInfoA(lpStartupInfo: *mut STARTUPINFOW) {
    GetStartupInfoW(lpStartupInfo);
}

#[no_mangle]
pub extern "C" fn GetEnvironmentStringsW() -> PWSTR {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let params = (*peb).ProcessParameters as *mut u8;
        if params.is_null() {
            return core::ptr::null_mut();
        }
        // RTL_USER_PROCESS_PARAMETERS.Environment is at offset 0x80.
        *(params.add(0x80) as *mut PVOID) as PWSTR
    }
}

#[no_mangle]
pub extern "C" fn FreeEnvironmentStringsW(penv: PWSTR) -> BOOL {
    let _ = penv;
    TRUE
}

#[no_mangle]
pub extern "C" fn GetEnvironmentVariableW(
    lpName: PCWSTR,
    lpBuffer: PWSTR,
    nSize: DWORD,
) -> DWORD {
    // Slice 1: not implemented (returns 0 = not found). The test apps do
    // not depend on environment variables.
    let _ = (lpName, lpBuffer, nSize);
    set_last_error(203); // ERROR_ENVVAR_NOT_FOUND
    0
}

// ---------------------------------------------------------------------------
// Strings / code pages (ASCII-only in slice 1).
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn GetACP() -> DWORD {
    1252
}

#[no_mangle]
pub extern "C" fn GetOEMCP() -> DWORD {
    437
}

#[no_mangle]
pub extern "C" fn MultiByteToWideChar(
    CodePage: DWORD,
    dwFlags: DWORD,
    lpMultiByteStr: PCSTR,
    cbMultiByte: i32,
    lpWideCharStr: PWSTR,
    cchWideChar: i32,
) -> i32 {
    let _ = (CodePage, dwFlags);
    unsafe {
        if lpMultiByteStr.is_null() {
            return 0;
        }
        let nbytes = if cbMultiByte < 0 {
            let mut n = 0i32;
            while *lpMultiByteStr.add(n as usize) != 0 {
                n += 1;
            }
            n + 1 // include NUL
        } else {
            cbMultiByte
        };
        if lpWideCharStr.is_null() {
            return nbytes;
        }
        let n = (nbytes as usize).min(cchWideChar as usize);
        for i in 0..n {
            *lpWideCharStr.add(i) = *lpMultiByteStr.add(i) as u16;
        }
        n as i32
    }
}

#[no_mangle]
pub extern "C" fn WideCharToMultiByte(
    CodePage: DWORD,
    dwFlags: DWORD,
    lpWideCharStr: PCWSTR,
    cchWideChar: i32,
    lpMultiByteStr: PSTR,
    cbMultiByte: i32,
    lpDefaultChar: PCSTR,
    lpUsedDefaultChar: *mut BOOL,
) -> i32 {
    let _ = (CodePage, dwFlags, lpDefaultChar, lpUsedDefaultChar);
    unsafe {
        if lpWideCharStr.is_null() {
            return 0;
        }
        let nchars = if cchWideChar < 0 {
            wide_len(lpWideCharStr) as i32 + 1
        } else {
            cchWideChar
        };
        if lpMultiByteStr.is_null() {
            return nchars;
        }
        let n = (nchars as usize).min(cbMultiByte as usize);
        for i in 0..n {
            let wc = *lpWideCharStr.add(i);
            *lpMultiByteStr.add(i) = if wc < 0x80 { wc as i8 } else { b'?' as i8 };
        }
        n as i32
    }
}

#[no_mangle]
pub extern "C" fn FormatMessageW(
    dwFlags: DWORD,
    lpSource: PVOID,
    dwMessageId: DWORD,
    dwLanguageId: DWORD,
    lpBuffer: PWSTR,
    nSize: DWORD,
    Arguments: PVOID,
) -> DWORD {
    // Slice 1: format "error <id>" (the test apps do not depend on the text).
    let _ = (dwFlags, lpSource, dwLanguageId, Arguments);
    if lpBuffer.is_null() || nSize == 0 {
        return 0;
    }
    let msg = b"error ";
    let mut n = 0usize;
    unsafe {
        for i in 0..msg.len() {
            if n as u32 >= nSize - 1 {
                break;
            }
            *lpBuffer.add(n) = msg[i] as u16;
            n += 1;
        }
        // decimal id
        let mut id = dwMessageId;
        let mut digits = [0u16; 12];
        let mut d = 0usize;
        if id == 0 {
            digits[0] = b'0' as u16;
            d = 1;
        } else {
            while id > 0 {
                digits[d] = (b'0' + (id % 10) as u8) as u16;
                id /= 10;
                d += 1;
            }
        }
        for i in (0..d).rev() {
            if n as u32 >= nSize - 1 {
                break;
            }
            *lpBuffer.add(n) = digits[i];
            n += 1;
        }
        *lpBuffer.add(n) = 0;
    }
    n as DWORD
}

// Marker export so kernel32 can force the loader to load KernelBase.
// kernel32 imports this one symbol (raw-dylib); it is never re-exported
// by kernel32, so there is no export/import name collision. Called by
// kernel32's DllMain (a no-op that just proves KernelBase is loaded).
#[no_mangle]
pub extern "C" fn KernelBaseEnsureLoaded() -> BOOL {
    TRUE
}

// DllMain: returns TRUE.
#[no_mangle]
pub extern "C" fn DllMain(
    _hinst: HANDLE,
    _reason: ULONG,
    _reserved: PVOID,
) -> BOOL {
    TRUE
}
// ---------------------------------------------------------------------------
// Sync objects (Notepad slice). Wrappers over our Nt* dispatcher arms.
// ---------------------------------------------------------------------------

const WAIT_OBJECT_0: DWORD = 0;
const WAIT_TIMEOUT: DWORD = 0x102;
const WAIT_FAILED: DWORD = 0xFFFF_FFFF;
const INFINITE: DWORD = 0xFFFF_FFFF;

fn nt_wait_status_to_dword(st: NTSTATUS) -> DWORD {
    if st == WAIT_OBJECT_0 || st == WAIT_TIMEOUT {
        st
    } else if st < 0x100 {
        // WAIT_OBJECT_0 + index (WaitForMultipleObjects).
        st
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        WAIT_FAILED
    }
}

#[no_mangle]
pub extern "C" fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: DWORD) -> DWORD {
    let mut timeout: i64 = 0;
    let timeout_ptr: *mut i64 = if dwMilliseconds == INFINITE {
        core::ptr::null_mut()
    } else {
        timeout = -(dwMilliseconds as i64) * 10_000;
        &mut timeout
    };
    let st = unsafe { NtWaitForSingleObject(hHandle, 0, timeout_ptr) };
    nt_wait_status_to_dword(st)
}

#[no_mangle]
pub extern "C" fn WaitForSingleObjectEx(
    hHandle: HANDLE,
    dwMilliseconds: DWORD,
    bAlertable: BOOL,
) -> DWORD {
    let mut timeout: i64 = 0;
    let timeout_ptr: *mut i64 = if dwMilliseconds == INFINITE {
        core::ptr::null_mut()
    } else {
        timeout = -(dwMilliseconds as i64) * 10_000;
        &mut timeout
    };
    let st = unsafe { NtWaitForSingleObject(hHandle, bAlertable as BOOLEAN, timeout_ptr) };
    nt_wait_status_to_dword(st)
}

#[no_mangle]
pub extern "C" fn WaitForMultipleObjects(
    nCount: DWORD,
    lpHandles: *const HANDLE,
    bWaitAll: BOOL,
    dwMilliseconds: DWORD,
) -> DWORD {
    let mut timeout: i64 = 0;
    let timeout_ptr: *mut i64 = if dwMilliseconds == INFINITE {
        core::ptr::null_mut()
    } else {
        timeout = -(dwMilliseconds as i64) * 10_000;
        &mut timeout
    };
    let wait_type: ULONG = if bWaitAll != 0 { 0 } else { 1 };
    let st = unsafe {
        NtWaitForMultipleObjects(nCount, lpHandles, wait_type, 0, timeout_ptr)
    };
    nt_wait_status_to_dword(st)
}

#[no_mangle]
pub extern "C" fn SetEvent(hEvent: HANDLE) -> BOOL {
    let st = unsafe { NtSetEvent(hEvent, core::ptr::null_mut()) };
    if st == STATUS_SUCCESS {
        TRUE
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn ResetEvent(hEvent: HANDLE) -> BOOL {
    let st = unsafe { NtResetEvent(hEvent, core::ptr::null_mut()) };
    if st == STATUS_SUCCESS {
        TRUE
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        FALSE
    }
}

fn make_named_oa(
    us: *mut UNICODE_STRING,
    oa: *mut OBJECT_ATTRIBUTES,
    name: PCWSTR,
) {
    unsafe {
        (*us).Length = 0;
        (*us).MaximumLength = 0;
        (*us).Buffer = core::ptr::null_mut();
        (*oa).Length = size_of::<OBJECT_ATTRIBUTES>() as ULONG;
        (*oa).RootDirectory = core::ptr::null_mut();
        (*oa).ObjectName = core::ptr::null_mut();
        (*oa).Attributes = 0x40;
        (*oa).SecurityDescriptor = core::ptr::null_mut();
        (*oa).SecurityQualityOfService = core::ptr::null_mut();
        if !name.is_null() {
            RtlInitUnicodeString(us, name);
            (*oa).ObjectName = us;
        }
    }
}

#[no_mangle]
pub extern "C" fn CreateEventExW(
    lpEventAttributes: PVOID,
    lpName: PCWSTR,
    dwFlags: DWORD,
    bInitialState: BOOL,
) -> HANDLE {
    let _ = lpEventAttributes;
    let event_type: ULONG = if dwFlags & 0x2 != 0 { 0 } else { 1 };
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        let mut oa = OBJECT_ATTRIBUTES {
            Length: 0,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: core::ptr::null_mut(),
            Attributes: 0,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        make_named_oa(&mut us, &mut oa, lpName);
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtCreateEvent(
            &mut handle,
            0x1F0003,
            &mut oa,
            event_type,
            bInitialState as BOOLEAN,
        );
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn CreateEventA(
    lpEventAttributes: PVOID,
    bManualReset: BOOL,
    bInitialState: BOOL,
    lpName: PCSTR,
) -> HANDLE {
    let _ = lpName;
    let flags: DWORD = if bManualReset != 0 { 0x2 } else { 0 };
    CreateEventExW(lpEventAttributes, core::ptr::null(), flags, bInitialState)
}

#[no_mangle]
pub extern "C" fn CreateMutexA(
    lpMutexAttributes: PVOID,
    bInitialOwner: BOOL,
    lpName: PCSTR,
) -> HANDLE {
    let _ = lpName;
    let flags: DWORD = if bInitialOwner != 0 { 0x1 } else { 0 };
    CreateMutexExW(lpMutexAttributes, core::ptr::null(), flags, 0x1F0001)
}

#[no_mangle]
pub extern "C" fn CreateSemaphoreA(
    lpSemaphoreAttributes: PVOID,
    lInitialCount: LONG,
    lMaximumCount: LONG,
    lpName: PCSTR,
) -> HANDLE {
    let _ = lpName;
    CreateSemaphoreExW(lpSemaphoreAttributes, lInitialCount, lMaximumCount, core::ptr::null(), 0, 0x1F0003)
}

#[no_mangle]
pub extern "C" fn CreateEventW(
    lpEventAttributes: PVOID,
    bManualReset: BOOL,
    bInitialState: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    let flags: DWORD = if bManualReset != 0 { 0x2 } else { 0 };
    CreateEventExW(lpEventAttributes, lpName, flags, bInitialState)
}

#[no_mangle]
pub extern "C" fn CreateMutexExW(
    lpMutexAttributes: PVOID,
    lpName: PCWSTR,
    dwFlags: DWORD,
    dwDesiredAccess: DWORD,
) -> HANDLE {
    let _ = (lpMutexAttributes, dwDesiredAccess);
    let initial_owner: BOOLEAN = if dwFlags & 0x1 != 0 { 1 } else { 0 };
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        let mut oa = OBJECT_ATTRIBUTES {
            Length: 0,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: core::ptr::null_mut(),
            Attributes: 0,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        make_named_oa(&mut us, &mut oa, lpName);
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtCreateMutant(&mut handle, 0x1F0001, &mut oa, initial_owner);
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn CreateMutexW(
    lpMutexAttributes: PVOID,
    bInitialOwner: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    let flags: DWORD = if bInitialOwner != 0 { 0x1 } else { 0 };
    CreateMutexExW(lpMutexAttributes, lpName, flags, 0x1F0001)
}

#[no_mangle]
pub extern "C" fn ReleaseMutex(hMutex: HANDLE) -> BOOL {
    let st = unsafe { NtReleaseMutant(hMutex, core::ptr::null_mut()) };
    if st == STATUS_SUCCESS {
        TRUE
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn CreateSemaphoreExW(
    lpSemaphoreAttributes: PVOID,
    lInitialCount: LONG,
    lMaximumCount: LONG,
    lpName: PCWSTR,
    dwFlags: DWORD,
    dwDesiredAccess: DWORD,
) -> HANDLE {
    let _ = (lpSemaphoreAttributes, dwFlags, dwDesiredAccess);
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        let mut oa = OBJECT_ATTRIBUTES {
            Length: 0,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: core::ptr::null_mut(),
            Attributes: 0,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        make_named_oa(&mut us, &mut oa, lpName);
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtCreateSemaphore(
            &mut handle,
            0x1F0003,
            &mut oa,
            lInitialCount,
            lMaximumCount,
        );
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn OpenSemaphoreW(
    dwDesiredAccess: DWORD,
    bInheritHandle: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    let _ = (dwDesiredAccess, bInheritHandle);
    if lpName.is_null() {
        set_last_error(2);
        return core::ptr::null_mut();
    }
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        let mut oa = OBJECT_ATTRIBUTES {
            Length: 0,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: core::ptr::null_mut(),
            Attributes: 0,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        make_named_oa(&mut us, &mut oa, lpName);
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtOpenSemaphore(&mut handle, 0x1F0003, &mut oa);
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn ReleaseSemaphore(
    hSemaphore: HANDLE,
    lReleaseCount: LONG,
    lpPreviousCount: *mut LONG,
) -> BOOL {
    let st = unsafe { NtReleaseSemaphore(hSemaphore, lReleaseCount, lpPreviousCount) };
    if st == STATUS_SUCCESS {
        TRUE
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn InitializeCriticalSectionEx(
    lpCriticalSection: *mut RTL_CRITICAL_SECTION,
    dwSpinCount: DWORD,
    Flags: DWORD,
) -> BOOL {
    let _ = (dwSpinCount, Flags);
    let st = unsafe { RtlInitializeCriticalSection(lpCriticalSection) };
    if st == STATUS_SUCCESS {
        TRUE
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn InitializeSListHead(ListHead: PVOID) {
    if ListHead.is_null() {
        return;
    }
    unsafe {
        core::ptr::write_bytes(ListHead as *mut u8, 0, 16);
    }
}

// SRWLOCK: 8 bytes. Low bit = exclusive held; upper bits = reader count * 2.
// (Standard encoding: 0 free, 1 exclusive, even >= 2 means readers.)
use core::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

#[no_mangle]
pub extern "C" fn AcquireSRWLockExclusive(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    let lock = unsafe { &*(SRWLock as *const AtomicU64) };
    loop {
        match lock.compare_exchange_weak(0, 1, AtomicOrdering::Acquire, AtomicOrdering::Relaxed) {
            Ok(_) => return,
            Err(_) => core::hint::spin_loop(),
        }
    }
}

#[no_mangle]
pub extern "C" fn ReleaseSRWLockExclusive(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    let lock = unsafe { &*(SRWLock as *const AtomicU64) };
    lock.store(0, AtomicOrdering::Release);
}

#[no_mangle]
pub extern "C" fn AcquireSRWLockShared(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    let lock = unsafe { &*(SRWLock as *const AtomicU64) };
    loop {
        let v = lock.load(AtomicOrdering::Relaxed);
        if v & 1 == 1 {
            core::hint::spin_loop();
            continue;
        }
        match lock.compare_exchange_weak(v, v + 2, AtomicOrdering::Acquire, AtomicOrdering::Relaxed) {
            Ok(_) => return,
            Err(_) => core::hint::spin_loop(),
        }
    }
}

#[no_mangle]
pub extern "C" fn TryAcquireSRWLockExclusive(SRWLock: PVOID) -> BOOL {
    if SRWLock.is_null() {
        return FALSE;
    }
    let lock = unsafe { &*(SRWLock as *const AtomicU64) };
    match lock.compare_exchange(0, 1, AtomicOrdering::Acquire, AtomicOrdering::Relaxed) {
        Ok(_) => TRUE,
        Err(_) => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn TryAcquireSRWLockShared(SRWLock: PVOID) -> BOOL {
    if SRWLock.is_null() {
        return FALSE;
    }
    let lock = unsafe { &*(SRWLock as *const AtomicU64) };
    loop {
        let v = lock.load(AtomicOrdering::Relaxed);
        if v & 1 == 1 {
            return FALSE;
        }
        match lock.compare_exchange_weak(v, v + 2, AtomicOrdering::Acquire, AtomicOrdering::Relaxed) {
            Ok(_) => return TRUE,
            Err(_) => continue,
        }
    }
}

#[no_mangle]
pub extern "C" fn ReleaseSRWLockShared(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    let lock = unsafe { &*(SRWLock as *const AtomicU64) };
    lock.fetch_sub(2, AtomicOrdering::Release);
}

// ---------------------------------------------------------------------------
// Global / local heap (via the process heap).
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn GlobalAlloc(uFlags: DWORD, dwBytes: SIZE_T) -> HANDLE {
    HeapAlloc(GetProcessHeap(), uFlags, dwBytes)
}

#[no_mangle]
pub extern "C" fn GlobalFree(hMem: HANDLE) -> HANDLE {
    if hMem.is_null() {
        return core::ptr::null_mut();
    }
    if HeapFree(GetProcessHeap(), 0, hMem as LPVOID) != 0 {
        core::ptr::null_mut()
    } else {
        hMem
    }
}

#[no_mangle]
pub extern "C" fn GlobalLock(hMem: HANDLE) -> LPVOID {
    hMem as LPVOID
}

#[no_mangle]
pub extern "C" fn GlobalUnlock(hMem: HANDLE) -> BOOL {
    let _ = hMem;
    TRUE
}

#[no_mangle]
pub extern "C" fn LocalAlloc(uFlags: DWORD, uBytes: SIZE_T) -> HANDLE {
    HeapAlloc(GetProcessHeap(), uFlags, uBytes)
}

#[no_mangle]
pub extern "C" fn LocalFree(hMem: HANDLE) -> HANDLE {
    GlobalFree(hMem)
}

#[no_mangle]
pub extern "C" fn LocalLock(hMem: HANDLE) -> LPVOID {
    hMem as LPVOID
}

#[no_mangle]
pub extern "C" fn LocalUnlock(hMem: HANDLE) -> BOOL {
    let _ = hMem;
    TRUE
}

#[no_mangle]
pub extern "C" fn LocalReAlloc(hMem: HANDLE, uBytes: SIZE_T, uFlags: DWORD) -> HANDLE {
    HeapReAlloc(GetProcessHeap(), uFlags, hMem as LPVOID, uBytes)
}

#[no_mangle]
pub extern "C" fn LocalSize(hMem: HANDLE) -> SIZE_T {
    HeapSize(GetProcessHeap(), 0, hMem as LPVOID)
}

#[no_mangle]
pub extern "C" fn HeapSetInformation(
    HeapHandle: HANDLE,
    HeapInformationClass: ULONG,
    HeapInformation: PVOID,
    HeapInformationLength: SIZE_T,
) -> BOOL {
    let _ = (HeapHandle, HeapInformationClass, HeapInformation, HeapInformationLength);
    TRUE
}

// ---------------------------------------------------------------------------
// File mapping / directory.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn CreateFileMappingW(
    hFile: HANDLE,
    lpFileMappingAttributes: PVOID,
    flProtect: DWORD,
    dwMaximumSizeHigh: DWORD,
    dwMaximumSizeLow: DWORD,
    lpName: PCWSTR,
) -> HANDLE {
    let _ = lpFileMappingAttributes;
    let size: u64 = ((dwMaximumSizeHigh as u64) << 32) | (dwMaximumSizeLow as u64);
    let protect: ULONG = match flProtect {
        0x02 => 0x02,
        0x04 => 0x04,
        0x10 => 0x10,
        0x20 => 0x20,
        0x40 => 0x40,
        _ => 0x04,
    };
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        let mut oa = OBJECT_ATTRIBUTES {
            Length: 0,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: core::ptr::null_mut(),
            Attributes: 0,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        make_named_oa(&mut us, &mut oa, lpName);
        let mut max_size: i64 = size as i64;
        let max_ptr: *mut i64 = if size == 0 {
            core::ptr::null_mut()
        } else {
            &mut max_size
        };
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtCreateSection(
            &mut handle,
            0xF0007,
            &mut oa,
            max_ptr,
            protect,
            0x08000000,
            hFile,
        );
        if st == STATUS_SUCCESS {
            handle
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn MapViewOfFile(
    hFileMappingObject: HANDLE,
    dwDesiredAccess: DWORD,
    dwFileOffsetHigh: DWORD,
    dwFileOffsetLow: DWORD,
    dwNumberOfBytesToMap: SIZE_T,
) -> LPVOID {
    let protect: ULONG = match dwDesiredAccess {
        0x0001 => 0x02,
        0x0002 => 0x04,
        0x0004 => 0x04,
        0x0008 => 0x10,
        0x0010 => 0x20,
        0x0020 => 0x40,
        _ => 0x04,
    };
    unsafe {
        let mut base: PVOID = core::ptr::null_mut();
        let mut size: SIZE_T = dwNumberOfBytesToMap;
        let mut off: i64 = ((dwFileOffsetHigh as i64) << 32) | (dwFileOffsetLow as i64);
        let st = NtMapViewOfSection(
            hFileMappingObject,
            GetCurrentProcess(),
            &mut base,
            0,
            0,
            &mut off,
            &mut size,
            1,
            0,
            protect,
        );
        if st == STATUS_SUCCESS {
            base
        } else {
            unsafe { set_last_error(RtlNtStatusToDosError(st)) };
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn UnmapViewOfFile(lpBaseAddress: LPVOID) -> BOOL {
    UnmapViewOfSection(lpBaseAddress)
}

#[no_mangle]
pub extern "C" fn UnmapViewOfSection(BaseAddress: PVOID) -> BOOL {
    let st = unsafe { NtUnmapViewOfSection(GetCurrentProcess(), BaseAddress) };
    if st == STATUS_SUCCESS {
        TRUE
    } else {
        unsafe { set_last_error(RtlNtStatusToDosError(st)) };
        FALSE
    }
}

/// WIN32_FIND_DATAW (592 bytes): the Win32 directory-entry record
/// FindFirstFileW/FindNextFileW fill in. Layout matches the Windows
/// struct (dwFileAttributes, 3 FILETIMEs, sizes, reserved, cFileName[260],
/// cAlternateFileName[14]).
#[repr(C)]
pub struct WIN32_FIND_DATAW {
    pub dwFileAttributes: DWORD,
    pub ftCreationTime: u64,
    pub ftLastAccessTime: u64,
    pub ftLastWriteTime: u64,
    pub nFileSizeHigh: DWORD,
    pub nFileSizeLow: DWORD,
    pub dwReserved0: DWORD,
    pub dwReserved1: DWORD,
    pub cFileName: [u16; 260],
    pub cAlternateFileName: [u16; 14],
}

const FFF_MAX_SEARCHES: usize = 16;
const FFF_BUF_LEN: usize = 8192;
const FFF_HANDLE_BASE: usize = 0xF000_0000;
const FFF_STATUS_NO_MORE_FILES: NTSTATUS = 0xC000_0018;

/// One active FindFirstFileW search: the open directory handle, the
/// buffered FILE_DIRECTORY_INFORMATION records from NtQueryDirectoryFile,
/// the file pattern, and the scan position. Handles are 0xF000_0000|index
/// so they never collide with real (fd) handles.
struct FffSearch {
    in_use: bool,
    dir: HANDLE,
    buf: [u8; FFF_BUF_LEN],
    buflen: usize,
    next_off: usize,
    pattern: [u16; 260],
    pattern_len: usize,
    exhausted: bool,
}

impl FffSearch {
    const EMPTY: FffSearch = FffSearch {
        in_use: false,
        dir: core::ptr::null_mut(),
        buf: [0; FFF_BUF_LEN],
        buflen: 0,
        next_off: 0,
        pattern: [0; 260],
        pattern_len: 0,
        exhausted: false,
    };
}

static mut FFF_SEARCHES: [FffSearch; FFF_MAX_SEARCHES] = [FffSearch::EMPTY; FFF_MAX_SEARCHES];

fn fff_lower(u: u16) -> u16 {
    if (0x41..=0x5A).contains(&u) {
        u + 32
    } else {
        u
    }
}

/// Case-insensitive wildcard match: '*' any run, '?' any single char.
fn fff_match(pat: &[u16], name: &[u16]) -> bool {
    let mut p = 0usize;
    let mut n = 0usize;
    let mut star_p: Option<usize> = None;
    let mut star_n = 0usize;
    while n < name.len() {
        if p < pat.len() && (pat[p] == 0x3F || fff_lower(pat[p]) == fff_lower(name[n])) {
            p += 1;
            n += 1;
        } else if p < pat.len() && pat[p] == 0x2A {
            star_p = Some(p);
            star_n = n;
            p += 1;
        } else if let Some(sp) = star_p {
            p = sp + 1;
            star_n += 1;
            n = star_n;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == 0x2A {
        p += 1;
    }
    p == pat.len()
}

fn fff_read_u32(p: *const u8) -> u32 {
    unsafe { core::ptr::read_unaligned(p as *const u32) }
}

fn fff_read_i64(p: *const u8) -> i64 {
    unsafe { core::ptr::read_unaligned(p as *const i64) }
}

fn fff_read_u16(p: *const u8) -> u16 {
    unsafe { core::ptr::read_unaligned(p as *const u16) }
}

/// Fill a WIN32_FIND_DATAW from one FILE_DIRECTORY_INFORMATION record.
fn fff_fill_find_data(out: *mut WIN32_FIND_DATAW, ent: *const u8) {
    unsafe {
        let attrs = fff_read_u32(ent.add(56));
        let name_len_bytes = fff_read_u32(ent.add(60)) as usize;
        let name_units = name_len_bytes / 2;
        let size = fff_read_i64(ent.add(40)) as u64;
        (*out).dwFileAttributes = attrs;
        (*out).ftCreationTime = fff_read_i64(ent.add(8)) as u64;
        (*out).ftLastAccessTime = fff_read_i64(ent.add(16)) as u64;
        (*out).ftLastWriteTime = fff_read_i64(ent.add(24)) as u64;
        (*out).nFileSizeHigh = (size >> 32) as u32;
        (*out).nFileSizeLow = (size & 0xFFFF_FFFF) as u32;
        (*out).dwReserved0 = 0;
        (*out).dwReserved1 = 0;
        for i in 0..260 {
            (*out).cFileName[i] = 0;
        }
        let copy = name_units.min(259);
        for i in 0..copy {
            (*out).cFileName[i] = fff_read_u16(ent.add(64).add(i * 2));
        }
        (*out).cFileName[copy] = 0;
        for i in 0..14 {
            (*out).cAlternateFileName[i] = 0;
        }
    }
}

/// Refill a search's entry buffer via NtQueryDirectoryFile. Returns true
/// when >= 1 entry is buffered.
fn fff_refill(ctx: &mut FffSearch, restart: bool) -> bool {
    let mut iosb = IO_STATUS_BLOCK {
        Status: 0,
        Information: 0,
    };
    let st = unsafe {
        NtQueryDirectoryFile(
            ctx.dir,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &mut iosb,
            ctx.buf.as_mut_ptr() as PVOID,
            FFF_BUF_LEN as ULONG,
            1,
            0,
            core::ptr::null_mut(),
            if restart { 1 } else { 0 },
        )
    };
    if st == STATUS_SUCCESS {
        ctx.buflen = iosb.Information as usize;
        ctx.next_off = 0;
        ctx.exhausted = false;
        true
    } else {
        ctx.buflen = 0;
        ctx.next_off = 0;
        ctx.exhausted = true;
        false
    }
}

/// Scan a search for the next entry whose name matches the pattern.
/// Refills from NtQueryDirectoryFile on demand. Returns false when the
/// directory is exhausted.
fn fff_next_match(ctx: &mut FffSearch, out: *mut WIN32_FIND_DATAW) -> bool {
    loop {
        while ctx.next_off + 64 <= ctx.buflen {
            let ent = unsafe { ctx.buf.as_ptr().add(ctx.next_off) };
            let next_off_field = fff_read_u32(ent);
            let name_len = fff_read_u32(unsafe { ent.add(60) }) as usize;
            let name_units = name_len / 2;
            let mut name = [0u16; 260];
            let nu = name_units.min(260);
            for i in 0..nu {
                name[i] = fff_read_u16(unsafe { ent.add(64).add(i * 2) });
            }
            if next_off_field == 0 {
                ctx.next_off = ctx.buflen;
            } else {
                ctx.next_off += next_off_field as usize;
            }
            if fff_match(&ctx.pattern[..ctx.pattern_len], &name[..nu]) {
                fff_fill_find_data(out, ent);
                return true;
            }
        }
        if ctx.exhausted {
            return false;
        }
        if !fff_refill(ctx, false) {
            return false;
        }
    }
}

fn fff_slot(handle: HANDLE) -> Option<usize> {
    let h = handle as usize;
    if (h & 0xFFFF_0000) != FFF_HANDLE_BASE {
        return None;
    }
    let idx = h & 0xFFFF;
    if idx >= FFF_MAX_SEARCHES {
        return None;
    }
    Some(idx)
}

#[no_mangle]
pub extern "C" fn FindFirstFileW(
    lpFileName: PCWSTR,
    lpFindFileData: PVOID,
) -> HANDLE {
    if lpFileName.is_null() || lpFindFileData.is_null() {
        set_last_error(2);
        return INVALID_HANDLE_VALUE;
    }
    unsafe {
        // Measure the input path.
        let mut len = 0usize;
        while *lpFileName.add(len) != 0 {
            len += 1;
        }
        if len == 0 || len > 500 {
            set_last_error(2);
            return INVALID_HANDLE_VALUE;
        }
        // Split dir + file pattern at the last separator.
        let mut split = 0usize; // index just past the separator (0 = none)
        let mut i = len;
        while i > 0 {
            i -= 1;
            let c = *lpFileName.add(i);
            if c == 0x5C || c == 0x2F {
                split = i + 1;
                break;
            }
        }
        // Directory part (without the trailing separator), pattern part.
        let mut dir_buf = [0u16; 512];
        let mut dir_len = 0usize;
        if split == 0 {
            // No separator: the current directory.
            let mut cwd = [0u16; 512];
            let n = GetCurrentDirectoryW(512, cwd.as_mut_ptr()) as usize;
            for j in 0..n.min(511) {
                dir_buf[j] = cwd[j];
            }
            dir_len = n.min(511);
        } else {
            // dir = input[..split-1] (drop the trailing separator).
            let dlen = split - 1;
            for j in 0..dlen.min(511) {
                dir_buf[j] = *lpFileName.add(j);
            }
            dir_len = dlen.min(511);
        }
        // Pattern part (after the separator), or "*" if empty.
        let mut pat = [0u16; 260];
        let mut pat_len = 0usize;
        let mut j = split;
        while j < len && pat_len < 259 {
            pat[pat_len] = *lpFileName.add(j);
            pat_len += 1;
            j += 1;
        }
        if pat_len == 0 {
            pat[0] = 0x2A; // '*'
            pat_len = 1;
        }
        // NT dir path: "\??\" + dir.
        let mut nt_path = [0u16; 512];
        nt_path[0] = 0x5C;
        nt_path[1] = 0x3F;
        nt_path[2] = 0x3F;
        nt_path[3] = 0x5C;
        let mut nlen = 4usize;
        for j in 0..dir_len {
            if nlen >= 511 {
                break;
            }
            nt_path[nlen] = dir_buf[j];
            nlen += 1;
        }
        nt_path[nlen] = 0;
        // Open the directory via NtOpenFile.
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        RtlInitUnicodeString(&mut us, nt_path.as_ptr());
        let mut oa = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as ULONG,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: &mut us,
            Attributes: 0x40,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        let mut iosb = IO_STATUS_BLOCK {
            Status: 0,
            Information: 0,
        };
        let mut dir_handle: HANDLE = core::ptr::null_mut();
        let st = NtOpenFile(
            &mut dir_handle,
            0x1,
            &mut oa,
            &mut iosb,
            0x7,
            0x1,
        );
        if st != STATUS_SUCCESS || dir_handle.is_null() {
            set_last_error(2);
            return INVALID_HANDLE_VALUE;
        }
        // Find a free search slot.
        let slot = {
            let mut found: Option<usize> = None;
            for (idx, s) in FFF_SEARCHES.iter().enumerate() {
                if !s.in_use {
                    found = Some(idx);
                    break;
                }
            }
            match found {
                Some(i) => i,
                None => {
                    let _ = NtClose(dir_handle);
                    set_last_error(2);
                    return INVALID_HANDLE_VALUE;
                }
            }
        };
        let ctx = &mut FFF_SEARCHES[slot];
        ctx.in_use = true;
        ctx.dir = dir_handle;
        ctx.buflen = 0;
        ctx.next_off = 0;
        ctx.exhausted = false;
        ctx.pattern = pat;
        ctx.pattern_len = pat_len;
        if !fff_refill(ctx, true) {
            ctx.in_use = false;
            let _ = NtClose(dir_handle);
            set_last_error(2);
            return INVALID_HANDLE_VALUE;
        }
        let out = lpFindFileData as *mut WIN32_FIND_DATAW;
        if fff_next_match(ctx, out) {
            (FFF_HANDLE_BASE | slot) as HANDLE
        } else {
            ctx.in_use = false;
            let _ = NtClose(dir_handle);
            set_last_error(2);
            INVALID_HANDLE_VALUE
        }
    }
}

#[no_mangle]
pub extern "C" fn FindNextFileW(hFindFile: HANDLE, lpFindFileData: PVOID) -> BOOL {
    if hFindFile.is_null() || lpFindFileData.is_null() {
        set_last_error(6);
        return 0;
    }
    let idx = match fff_slot(hFindFile) {
        Some(i) => i,
        None => {
            set_last_error(6);
            return 0;
        }
    };
    unsafe {
        let ctx = &mut FFF_SEARCHES[idx];
        if !ctx.in_use {
            set_last_error(6);
            return 0;
        }
        let out = lpFindFileData as *mut WIN32_FIND_DATAW;
        if fff_next_match(ctx, out) {
            1
        } else {
            set_last_error(18);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn FindClose(hFindFile: HANDLE) -> BOOL {
    if hFindFile.is_null() {
        return 0;
    }
    let idx = match fff_slot(hFindFile) {
        Some(i) => i,
        None => return 0,
    };
    unsafe {
        let ctx = &mut FFF_SEARCHES[idx];
        if !ctx.in_use {
            return 0;
        }
        let _ = NtClose(ctx.dir);
        ctx.in_use = false;
        ctx.dir = core::ptr::null_mut();
        1
    }
}

#[no_mangle]
pub extern "C" fn GetFileAttributesW(lpFileName: PCWSTR) -> DWORD {
    let _ = lpFileName;
    set_last_error(2);
    0xFFFF_FFFF
}

#[no_mangle]
pub extern "C" fn GetDiskFreeSpaceExW(
    lpDirectoryName: PCWSTR,
    lpFreeBytesAvailable: *mut ULONGLONG,
    lpTotalNumberOfBytes: *mut ULONGLONG,
    lpTotalNumberOfFreeBytes: *mut ULONGLONG,
) -> BOOL {
    let _ = lpDirectoryName;
    unsafe {
        if !lpFreeBytesAvailable.is_null() {
            *lpFreeBytesAvailable = 100 * 1024 * 1024 * 1024;
        }
        if !lpTotalNumberOfBytes.is_null() {
            *lpTotalNumberOfBytes = 200 * 1024 * 1024 * 1024;
        }
        if !lpTotalNumberOfFreeBytes.is_null() {
            *lpTotalNumberOfFreeBytes = 100 * 1024 * 1024 * 1024;
        }
    }
    TRUE
}

// ---------------------------------------------------------------------------
// Strings / NLS (ASCII-first in this slice).
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn CompareStringEx(
    lpLocaleName: PCWSTR,
    dwCmpFlags: DWORD,
    lpString1: PCWSTR,
    cchCount1: i32,
    lpString2: PCWSTR,
    cchCount2: i32,
    lpVersionInformation: PVOID,
    lpReserved: PVOID,
    lParam: isize,
) -> i32 {
    let _ = (lpLocaleName, dwCmpFlags, lpVersionInformation, lpReserved, lParam);
    let ignore_case = if dwCmpFlags & 0x1 != 0 { TRUE } else { FALSE };
    CompareStringOrdinal(lpString1, cchCount1, lpString2, cchCount2, ignore_case)
}

#[no_mangle]
pub extern "C" fn CompareStringOrdinal(
    lpString1: PCWSTR,
    cchCount1: i32,
    lpString2: PCWSTR,
    cchCount2: i32,
    bIgnoreCase: BOOL,
) -> i32 {
    if lpString1.is_null() || lpString2.is_null() {
        return 0;
    }
    unsafe {
        let n1 = if cchCount1 < 0 {
            wide_len(lpString1) as i32
        } else {
            cchCount1
        };
        let n2 = if cchCount2 < 0 {
            wide_len(lpString2) as i32
        } else {
            cchCount2
        };
        let m = core::cmp::min(n1, n2);
        for i in 0..m {
            let mut a = *lpString1.add(i as usize);
            let mut b = *lpString2.add(i as usize);
            if bIgnoreCase != 0 {
                if (b'a'..=b'z').contains(&(a as u8)) {
                    a -= 32;
                }
                if (b'a'..=b'z').contains(&(b as u8)) {
                    b -= 32;
                }
            }
            if a != b {
                return if a < b { 1 } else { 3 };
            }
        }
        if n1 == n2 {
            2
        } else if n1 < n2 {
            1
        } else {
            3
        }
    }
}

#[no_mangle]
pub extern "C" fn FindNLSString(
    Locale: DWORD,
    dwFindNLSStringFlags: DWORD,
    lpStringSource: PCWSTR,
    cchSource: i32,
    lpStringValue: PCWSTR,
    cchValue: i32,
    pcchFound: *mut i32,
) -> i32 {
    let _ = (Locale, dwFindNLSStringFlags, lpStringSource, cchSource, lpStringValue, cchValue, pcchFound);
    -1
}

#[no_mangle]
pub extern "C" fn FoldStringW(
    dwMapFlags: DWORD,
    lpSrcStr: PCWSTR,
    cchSrc: i32,
    lpDestStr: PWSTR,
    cchDest: i32,
) -> i32 {
    let _ = (dwMapFlags, lpSrcStr, cchSrc, lpDestStr, cchDest);
    0
}

#[no_mangle]
pub extern "C" fn lstrcmpiW(lpString1: PCWSTR, lpString2: PCWSTR) -> i32 {
    let r = CompareStringOrdinal(lpString1, -1, lpString2, -1, TRUE);
    match r {
        1 => -1,
        2 => 0,
        3 => 1,
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn MulDiv(nNumber: i32, nNumerator: i32, nDenominator: i32) -> i32 {
    if nDenominator == 0 {
        return -1;
    }
    ((nNumber as i64 * nNumerator as i64) / nDenominator as i64) as i32
}

#[no_mangle]
pub extern "C" fn GetUserDefaultUILanguage() -> WORD {
    0x0409
}

// ---------------------------------------------------------------------------
// Threadpool timers (Notepad slice). The dispatcher timer is a simple
// signaled flag; the pool itself is not scheduled here. Creation returns
// a real timer handle so callers proceed; Set is a no-op that reports
// success; Close frees the handle; Wait returns immediately.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn CreateThreadpoolTimer(
    pfnti: PVOID,
    pv: PVOID,
    pcbe: PVOID,
) -> HANDLE {
    let _ = (pfnti, pv, pcbe);
    unsafe {
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtCreateTimer(&mut handle, 0x1F0003, core::ptr::null_mut(), 1);
        if st == STATUS_SUCCESS {
            handle
        } else {
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn CloseThreadpoolTimer(pti: HANDLE) {
    if pti.is_null() {
        return;
    }
    unsafe {
        let _ = NtClose(pti);
    }
}

#[no_mangle]
pub extern "C" fn SetThreadpoolTimer(
    pti: HANDLE,
    pftDueTime: PVOID,
    msPeriod: DWORD,
    msWindowLength: DWORD,
) -> BOOL {
    let _ = (pti, pftDueTime, msPeriod, msWindowLength);
    TRUE
}

#[no_mangle]
pub extern "C" fn WaitForThreadpoolTimerCallbacks(pti: HANDLE, fCancelPendingCallbacks: BOOL) {
    let _ = (pti, fCancelPendingCallbacks);
}

// ---------------------------------------------------------------------------
// user32/gdi32 ApiSet imports (Notepad slice). Required for genuine
// user32.dll / gdi32.dll to load.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn DisableThreadLibraryCalls(hLibModule: HANDLE) -> BOOL {
    let _ = hLibModule;
    TRUE
}

#[no_mangle]
pub extern "C" fn InitializeSRWLock(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    unsafe {
        *(SRWLock as *mut u64) = 0;
    }
}

#[no_mangle]
pub extern "C" fn OpenEventW(
    dwDesiredAccess: DWORD,
    bInheritHandle: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    let _ = (dwDesiredAccess, bInheritHandle);
    if lpName.is_null() {
        set_last_error(2);
        return core::ptr::null_mut();
    }
    unsafe {
        let mut us = UNICODE_STRING {
            Length: 0,
            MaximumLength: 0,
            Buffer: core::ptr::null_mut(),
        };
        let mut oa = OBJECT_ATTRIBUTES {
            Length: 0,
            RootDirectory: core::ptr::null_mut(),
            ObjectName: core::ptr::null_mut(),
            Attributes: 0,
            SecurityDescriptor: core::ptr::null_mut(),
            SecurityQualityOfService: core::ptr::null_mut(),
        };
        make_named_oa(&mut us, &mut oa, lpName);
        let mut handle: HANDLE = core::ptr::null_mut();
        let st = NtOpenEvent(&mut handle, 0x1F0003, &mut oa);
        if st == STATUS_SUCCESS {
            handle
        } else {
            set_last_error(RtlNtStatusToDosError(st));
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn InitOnceExecuteOnce(
    InitOnce: PVOID,
    InitFn: PVOID,
    Parameter: PVOID,
    Context: PVOID,
) -> BOOL {
    if InitOnce.is_null() {
        return FALSE;
    }
    unsafe {
        let flag = InitOnce as *mut u64;
        if *flag != 0 {
            return TRUE;
        }
        if InitFn.is_null() {
            *flag = 1;
            return TRUE;
        }
        type InitCallback = unsafe extern "C" fn(PVOID, PVOID, *mut PVOID) -> BOOL;
        let cb: InitCallback = core::mem::transmute(InitFn);
        let mut ctx: PVOID = Context;
        let ok = cb(InitOnce, Parameter, &mut ctx);
        if ok != 0 {
            *flag = 1;
        }
        ok
    }
}

/// InitOnceBeginInitialize: one-time init gate. INIT_ONCE is a PVOID
/// whose low 2 bits encode state (0 = uninitialized, 1 = initializing,
/// 2 = initialized with context in the high bits). A stub returning
/// FALSE makes COM's one-time init fail: the caller reads a NULL
/// context pointer and dereferences it (combase crash after the Edit
/// window is created). Single-threaded: first call marks initializing
/// and reports pending=TRUE; later calls report the stored context.
#[no_mangle]
pub extern "C" fn InitOnceBeginInitialize(
    InitOnce: PVOID,
    _Flags: u32,
    Pending: *mut BOOL,
    Context: *mut PVOID,
) -> BOOL {
    if InitOnce.is_null() {
        return FALSE;
    }
    unsafe {
        let slot = InitOnce as *mut u64;
        let val = *slot;
        if val == 0 {
            if !Pending.is_null() {
                *Pending = TRUE;
            }
            if !Context.is_null() {
                *Context = core::ptr::null_mut();
            }
            *slot = 1;
            TRUE
        } else if val & 2 != 0 {
            if !Pending.is_null() {
                *Pending = FALSE;
            }
            if !Context.is_null() {
                *Context = (val & !3) as PVOID;
            }
            TRUE
        } else {
            if !Pending.is_null() {
                *Pending = FALSE;
            }
            if !Context.is_null() {
                *Context = core::ptr::null_mut();
            }
            TRUE
        }
    }
}

/// InitOnceComplete: finish a one-time init begun by
/// InitOnceBeginInitialize. Stores the context with the initialized
/// bit (2) so later BeginInitialize calls return it with pending=FALSE.
#[no_mangle]
pub extern "C" fn InitOnceComplete(
    InitOnce: PVOID,
    _Flags: u32,
    Context: PVOID,
) -> BOOL {
    if InitOnce.is_null() {
        return FALSE;
    }
    unsafe {
        let slot = InitOnce as *mut u64;
        *slot = ((Context as u64) & !3) | 2;
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn ApiSetQueryApiSetPresence(
    Namespace: PCWSTR,
    Present: *mut BOOLEAN,
) -> BOOL {
    let _ = Namespace;
    if !Present.is_null() {
        unsafe {
            *Present = 1;
        }
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn IsApiSetImplemented(Contract: PCSTR) -> BOOL {
    let _ = Contract;
    TRUE
}

#[no_mangle]
pub extern "C" fn GetThreadLocale() -> DWORD {
    0x0409
}

#[no_mangle]
pub extern "C" fn GetSystemDefaultLangID() -> WORD {
    0x0409
}

#[no_mangle]
pub extern "C" fn ConvertDefaultLocale(Locale: DWORD) -> DWORD {
    if Locale == 0x0800 {
        0x0409
    } else {
        Locale
    }
}

#[no_mangle]
pub extern "C" fn IsDBCSLeadByte(TestChar: u8) -> BOOL {
    let _ = TestChar;
    FALSE
}

#[no_mangle]
pub extern "C" fn IsDBCSLeadByteEx(CodePage: DWORD, TestChar: u8) -> BOOL {
    let _ = (CodePage, TestChar);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetSystemDirectoryW(lpBuffer: PWSTR, uSize: DWORD) -> DWORD {
    let path: &[u16] = &[
        0x43, 0x3A, 0x5C, 0x57, 0x69, 0x6E, 0x64, 0x6F, 0x77, 0x73, 0x5C,
        0x53, 0x79, 0x73, 0x74, 0x65, 0x6D, 0x33, 0x32, 0,
    ];
    let len = path.len() - 1;
    if lpBuffer.is_null() {
        return (len + 1) as DWORD;
    }
    if (uSize as usize) < len + 1 {
        return (len + 1) as DWORD;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), lpBuffer, len + 1);
    }
    len as DWORD
}

#[no_mangle]
pub extern "C" fn GetWindowsDirectoryW(lpBuffer: PWSTR, uSize: DWORD) -> DWORD {
    GetSystemWindowsDirectoryW(lpBuffer, uSize)
}

#[no_mangle]
pub extern "C" fn GetSystemWindowsDirectoryW(lpBuffer: PWSTR, uSize: DWORD) -> DWORD {
    let path: &[u16] = &[
        0x43, 0x3A, 0x5C, 0x57, 0x69, 0x6E, 0x64, 0x6F, 0x77, 0x73, 0,
    ];
    let len = path.len() - 1;
    if lpBuffer.is_null() {
        return (len + 1) as DWORD;
    }
    if (uSize as usize) < len + 1 {
        return (len + 1) as DWORD;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), lpBuffer, len + 1);
    }
    len as DWORD
}

#[no_mangle]
pub extern "C" fn GetVersionExW(lpVersionInformation: PVOID) -> BOOL {
    if lpVersionInformation.is_null() {
        return FALSE;
    }
    unsafe {
        let p = lpVersionInformation as *mut u8;
        core::ptr::write_bytes(p, 0, 156);
        *(p as *mut DWORD) = 156;
        *(p.add(4) as *mut DWORD) = 10;
        *(p.add(8) as *mut DWORD) = 0;
        *(p.add(12) as *mut DWORD) = 19045;
        *(p.add(16) as *mut DWORD) = 2;
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn GetFileSize(hFile: HANDLE, lpFileSizeHigh: *mut DWORD) -> DWORD {
    let _ = hFile;
    if !lpFileSizeHigh.is_null() {
        unsafe {
            *lpFileSizeHigh = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn GetExitCodeThread(hThread: HANDLE, lpExitCode: *mut DWORD) -> BOOL {
    let _ = hThread;
    if !lpExitCode.is_null() {
        unsafe {
            *lpExitCode = 0;
        }
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn ProcessIdToSessionId(dwProcessId: DWORD, pSessionId: *mut DWORD) -> BOOL {
    let _ = dwProcessId;
    if !pSessionId.is_null() {
        unsafe {
            *pSessionId = 0;
        }
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn SetProcessValidCallTargets(
    hProcess: HANDLE,
    VirtualAddress: PVOID,
    RegionSize: SIZE_T,
    NumberOfOffsets: ULONG,
    OffsetInformation: PVOID,
) -> BOOL {
    let _ = (hProcess, VirtualAddress, RegionSize, NumberOfOffsets, OffsetInformation);
    TRUE
}

#[no_mangle]
pub extern "C" fn lstrlenA(lpString: PCSTR) -> i32 {
    if lpString.is_null() {
        return 0;
    }
    let mut n = 0i32;
    unsafe {
        while *lpString.add(n as usize) != 0 {
            n += 1;
        }
    }
    n
}

#[no_mangle]
pub extern "C" fn lstrlenW(lpString: PCWSTR) -> i32 {
    wide_len(lpString) as i32
}

#[no_mangle]
pub extern "C" fn CharLowerW(lpsz: PWSTR) -> PWSTR {
    if lpsz.is_null() {
        return lpsz;
    }
    unsafe {
        if (lpsz as usize) < 0x10000 {
            let c = lpsz as usize as u16;
            if (b'A' as u16) <= c && c <= (b'Z' as u16) {
                return (c + 32) as usize as PWSTR;
            }
            return lpsz;
        }
        let mut i = 0usize;
        while *lpsz.add(i) != 0 {
            let c = *lpsz.add(i);
            if (b'A' as u16) <= c && c <= (b'Z' as u16) {
                *lpsz.add(i) = c + 32;
            }
            i += 1;
        }
    }
    lpsz
}

#[no_mangle]
pub extern "C" fn CharUpperW(lpsz: PWSTR) -> PWSTR {
    if lpsz.is_null() {
        return lpsz;
    }
    unsafe {
        if (lpsz as usize) < 0x10000 {
            let c = lpsz as usize as u16;
            if (b'a' as u16) <= c && c <= (b'z' as u16) {
                return (c - 32) as usize as PWSTR;
            }
            return lpsz;
        }
        let mut i = 0usize;
        while *lpsz.add(i) != 0 {
            let c = *lpsz.add(i);
            if (b'a' as u16) <= c && c <= (b'z' as u16) {
                *lpsz.add(i) = c - 32;
            }
            i += 1;
        }
    }
    lpsz
}

#[no_mangle]
pub extern "C" fn CharLowerBuffW(lpsz: PWSTR, cchLength: DWORD) -> DWORD {
    if lpsz.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..(cchLength as usize) {
            let c = *lpsz.add(i);
            if (b'A' as u16) <= c && c <= (b'Z' as u16) {
                *lpsz.add(i) = c + 32;
            }
        }
    }
    cchLength
}

#[no_mangle]
pub extern "C" fn CharUpperBuffW(lpsz: PWSTR, cchLength: DWORD) -> DWORD {
    if lpsz.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..(cchLength as usize) {
            let c = *lpsz.add(i);
            if (b'a' as u16) <= c && c <= (b'z' as u16) {
                *lpsz.add(i) = c - 32;
            }
        }
    }
    cchLength
}

#[no_mangle]
pub extern "C" fn CharNextW(lpsz: PCWSTR) -> PCWSTR {
    if lpsz.is_null() {
        return lpsz;
    }
    unsafe { lpsz.add(1) }
}

#[no_mangle]
pub extern "C" fn CharPrevW(lpszStart: PCWSTR, lpsz: PCWSTR) -> PCWSTR {
    if lpsz.is_null() || lpszStart.is_null() || lpsz <= lpszStart {
        return lpszStart;
    }
    unsafe { lpsz.sub(1) }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaW(ch: u16) -> BOOL {
    if (b'A' as u16) <= ch && ch <= (b'Z' as u16) || (b'a' as u16) <= ch && ch <= (b'z' as u16) {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaNumericW(ch: u16) -> BOOL {
    if IsCharAlphaW(ch) != 0 || (b'0' as u16) <= ch && ch <= (b'9' as u16) {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn IsCharLowerW(ch: u16) -> BOOL {
    if (b'a' as u16) <= ch && ch <= (b'z' as u16) {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn IsCharUpperW(ch: u16) -> BOOL {
    if (b'A' as u16) <= ch && ch <= (b'Z' as u16) {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn CharLowerA(lpsz: PSTR) -> PSTR {
    if lpsz.is_null() {
        return lpsz;
    }
    unsafe {
        if (lpsz as usize) < 0x10000 {
            let c = lpsz as usize as u8;
            if c.is_ascii_uppercase() {
                return (c + 32) as usize as PSTR;
            }
            return lpsz;
        }
        let mut i = 0usize;
        while *lpsz.add(i) != 0 {
            let c = *lpsz.add(i) as u8;
            if c.is_ascii_uppercase() {
                *lpsz.add(i) = (c + 32) as i8;
            }
            i += 1;
        }
    }
    lpsz
}

#[no_mangle]
pub extern "C" fn CharUpperA(lpsz: PSTR) -> PSTR {
    if lpsz.is_null() {
        return lpsz;
    }
    unsafe {
        if (lpsz as usize) < 0x10000 {
            let c = lpsz as usize as u8;
            if c.is_ascii_lowercase() {
                return (c - 32) as usize as PSTR;
            }
            return lpsz;
        }
        let mut i = 0usize;
        while *lpsz.add(i) != 0 {
            let c = *lpsz.add(i) as u8;
            if c.is_ascii_lowercase() {
                *lpsz.add(i) = (c - 32) as i8;
            }
            i += 1;
        }
    }
    lpsz
}

#[no_mangle]
pub extern "C" fn CharLowerBuffA(lpsz: PSTR, cchLength: DWORD) -> DWORD {
    if lpsz.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..(cchLength as usize) {
            let c = *lpsz.add(i) as u8;
            if c.is_ascii_uppercase() {
                *lpsz.add(i) = (c + 32) as i8;
            }
        }
    }
    cchLength
}

#[no_mangle]
pub extern "C" fn CharUpperBuffA(lpsz: PSTR, cchLength: DWORD) -> DWORD {
    if lpsz.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..(cchLength as usize) {
            let c = *lpsz.add(i) as u8;
            if c.is_ascii_lowercase() {
                *lpsz.add(i) = (c - 32) as i8;
            }
        }
    }
    cchLength
}

#[no_mangle]
pub extern "C" fn CharNextA(lpsz: PCSTR) -> PCSTR {
    if lpsz.is_null() {
        return lpsz;
    }
    unsafe { lpsz.add(1) }
}

#[no_mangle]
pub extern "C" fn CharNextExA(CodePage: WORD, lpCurrentChar: PCSTR, dwFlags: DWORD) -> PCSTR {
    let _ = (CodePage, dwFlags);
    CharNextA(lpCurrentChar)
}

#[no_mangle]
pub extern "C" fn CharPrevA(lpszStart: PCSTR, lpsz: PCSTR) -> PCSTR {
    if lpsz.is_null() || lpszStart.is_null() || lpsz <= lpszStart {
        return lpszStart;
    }
    unsafe { lpsz.sub(1) }
}

#[no_mangle]
pub extern "C" fn CharPrevExA(
    CodePage: WORD,
    lpStart: PCSTR,
    lpCurrentChar: PCSTR,
    dwFlags: DWORD,
) -> PCSTR {
    let _ = (CodePage, dwFlags);
    CharPrevA(lpStart, lpCurrentChar)
}

#[no_mangle]
pub extern "C" fn IsCharAlphaA(ch: CHAR) -> BOOL {
    let c = ch as u8;
    if c.is_ascii_alphabetic() {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaNumericA(ch: CHAR) -> BOOL {
    let c = ch as u8;
    if c.is_ascii_alphanumeric() {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn IsCharLowerA(ch: CHAR) -> BOOL {
    let c = ch as u8;
    if c.is_ascii_lowercase() {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn IsCharUpperA(ch: CHAR) -> BOOL {
    let c = ch as u8;
    if c.is_ascii_uppercase() {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn GetStringTypeA(
    Locale: DWORD,
    dwInfoType: DWORD,
    lpSrcStr: PCSTR,
    cchSrc: i32,
    lpCharType: *mut WORD,
) -> BOOL {
    let _ = (Locale, dwInfoType, lpSrcStr, cchSrc, lpCharType);
    TRUE
}

#[no_mangle]
pub extern "C" fn ExpandEnvironmentStringsW(
    lpSrc: PCWSTR,
    lpDst: PWSTR,
    nSize: DWORD,
) -> DWORD {
    let _ = (lpSrc, lpDst, nSize);
    0
}

#[no_mangle]
pub extern "C" fn SearchPathW(
    lpPath: PCWSTR,
    lpFileName: PCWSTR,
    lpExtension: PCWSTR,
    nBufferLength: DWORD,
    lpBuffer: PWSTR,
    lpFilePart: *mut PWSTR,
) -> DWORD {
    let _ = (lpPath, lpFileName, lpExtension, nBufferLength, lpBuffer, lpFilePart);
    0
}

#[no_mangle]
pub extern "C" fn GlobalFlags(hMem: HANDLE) -> DWORD {
    let _ = hMem;
    0
}

#[no_mangle]
pub extern "C" fn GlobalHandle(pMem: LPVOID) -> HANDLE {
    pMem as HANDLE
}

#[no_mangle]
pub extern "C" fn GlobalReAlloc(hMem: HANDLE, dwBytes: SIZE_T, uFlags: DWORD) -> HANDLE {
    HeapReAlloc(GetProcessHeap(), uFlags, hMem as LPVOID, dwBytes)
}

#[no_mangle]
pub extern "C" fn GlobalSize(hMem: HANDLE) -> SIZE_T {
    HeapSize(GetProcessHeap(), 0, hMem as LPVOID)
}

// Registry: not backed by a real hive in this slice. Opens/queries
// report NOT FOUND so callers fall back to defaults; closes are no-ops.
#[no_mangle]
pub extern "C" fn RegCloseKey(hKey: HANDLE) -> LONG {
    let _ = hKey;
    0
}

#[no_mangle]
pub extern "C" fn RegOpenKeyExW(
    hKey: HANDLE,
    lpSubKey: PCWSTR,
    ulOptions: DWORD,
    samDesired: DWORD,
    phkResult: *mut HANDLE,
) -> LONG {
    let _ = (hKey, lpSubKey, ulOptions, samDesired);
    if !phkResult.is_null() {
        unsafe {
            *phkResult = core::ptr::null_mut();
        }
    }
    2
}

#[no_mangle]
pub extern "C" fn RegCreateKeyExW(
    hKey: HANDLE,
    lpSubKey: PCWSTR,
    Reserved: DWORD,
    lpClass: PWSTR,
    dwOptions: DWORD,
    samDesired: DWORD,
    lpSecurityAttributes: PVOID,
    phkResult: *mut HANDLE,
    lpdwDisposition: *mut DWORD,
) -> LONG {
    let _ = (hKey, lpSubKey, Reserved, lpClass, dwOptions, samDesired, lpSecurityAttributes);
    if !phkResult.is_null() {
        unsafe {
            *phkResult = core::ptr::null_mut();
        }
    }
    if !lpdwDisposition.is_null() {
        unsafe {
            *lpdwDisposition = 0;
        }
    }
    2
}

#[no_mangle]
pub extern "C" fn RegQueryValueExW(
    hKey: HANDLE,
    lpValueName: PCWSTR,
    lpReserved: *mut DWORD,
    lpType: *mut DWORD,
    lpData: *mut u8,
    lpcbData: *mut DWORD,
) -> LONG {
    let _ = (hKey, lpValueName, lpReserved, lpType, lpData, lpcbData);
    2
}

#[no_mangle]
pub extern "C" fn RegGetValueW(
    hKey: HANDLE,
    lpSubKey: PCWSTR,
    lpValue: PCWSTR,
    dwFlags: DWORD,
    pdwType: *mut DWORD,
    pvData: PVOID,
    pcbData: *mut DWORD,
) -> LONG {
    let _ = (hKey, lpSubKey, lpValue, dwFlags, pdwType, pvData, pcbData);
    2
}

#[no_mangle]
pub extern "C" fn RegEnumValueW(
    hKey: HANDLE,
    dwIndex: DWORD,
    lpValueName: PWSTR,
    lpcchValueName: *mut DWORD,
    lpReserved: *mut DWORD,
    lpType: *mut DWORD,
    lpData: *mut u8,
    lpcbData: *mut DWORD,
) -> LONG {
    let _ = (hKey, dwIndex, lpValueName, lpcchValueName, lpReserved, lpType, lpData, lpcbData);
    259
}

#[no_mangle]
pub extern "C" fn RegQueryInfoKeyW(
    hKey: HANDLE,
    lpClass: PWSTR,
    lpcchClass: *mut DWORD,
    lpReserved: *mut DWORD,
    lpcSubKeys: *mut DWORD,
    lpcbMaxSubKeyLen: *mut DWORD,
    lpcbMaxClassLen: *mut DWORD,
    lpcValues: *mut DWORD,
    lpcbMaxValueNameLen: *mut DWORD,
    lpcbMaxValueLen: *mut DWORD,
    lpcbSecurityDescriptor: *mut DWORD,
    lpftLastWriteTime: PVOID,
) -> LONG {
    let _ = (hKey, lpClass, lpcchClass, lpReserved, lpcSubKeys, lpcbMaxSubKeyLen, lpcbMaxClassLen, lpcValues, lpcbMaxValueNameLen, lpcbMaxValueLen, lpcbSecurityDescriptor, lpftLastWriteTime);
    2
}

#[no_mangle]
pub extern "C" fn RegSetValueExW(
    hKey: HANDLE,
    lpValueName: PCWSTR,
    Reserved: DWORD,
    dwType: DWORD,
    lpData: *const u8,
    cbData: DWORD,
) -> LONG {
    let _ = (hKey, lpValueName, Reserved, dwType, lpData, cbData);
    0
}

#[no_mangle]
pub extern "C" fn RegOpenKeyExA(
    hKey: HANDLE,
    lpSubKey: PCSTR,
    ulOptions: DWORD,
    samDesired: DWORD,
    phkResult: *mut HANDLE,
) -> LONG {
    let _ = (hKey, lpSubKey, ulOptions, samDesired);
    if !phkResult.is_null() {
        unsafe {
            *phkResult = core::ptr::null_mut();
        }
    }
    2
}

#[no_mangle]
pub extern "C" fn RegCreateKeyExA(
    hKey: HANDLE,
    lpSubKey: PCSTR,
    Reserved: DWORD,
    lpClass: PSTR,
    dwOptions: DWORD,
    samDesired: DWORD,
    lpSecurityAttributes: PVOID,
    phkResult: *mut HANDLE,
    lpdwDisposition: *mut DWORD,
) -> LONG {
    let _ = (hKey, lpSubKey, Reserved, lpClass, dwOptions, samDesired, lpSecurityAttributes);
    if !phkResult.is_null() {
        unsafe {
            *phkResult = core::ptr::null_mut();
        }
    }
    if !lpdwDisposition.is_null() {
        unsafe {
            *lpdwDisposition = 0;
        }
    }
    2
}

#[no_mangle]
pub extern "C" fn RegQueryValueExA(
    hKey: HANDLE,
    lpValueName: PCSTR,
    lpReserved: *mut DWORD,
    lpType: *mut DWORD,
    lpData: *mut u8,
    lpcbData: *mut DWORD,
) -> LONG {
    let _ = (hKey, lpValueName, lpReserved, lpType, lpData, lpcbData);
    2
}

#[no_mangle]
pub extern "C" fn RegSetValueExA(
    hKey: HANDLE,
    lpValueName: PCSTR,
    Reserved: DWORD,
    dwType: DWORD,
    lpData: *const u8,
    cbData: DWORD,
) -> LONG {
    let _ = (hKey, lpValueName, Reserved, dwType, lpData, cbData);
    0
}

#[no_mangle]
pub extern "C" fn RegEnumValueA(
    hKey: HANDLE,
    dwIndex: DWORD,
    lpValueName: PSTR,
    lpcchValueName: *mut DWORD,
    lpReserved: *mut DWORD,
    lpType: *mut DWORD,
    lpData: *mut u8,
    lpcbData: *mut DWORD,
) -> LONG {
    let _ = (hKey, dwIndex, lpValueName, lpcchValueName, lpReserved, lpType, lpData, lpcbData);
    259
}

#[no_mangle]
pub extern "C" fn RegQueryInfoKeyA(
    hKey: HANDLE,
    lpClass: PSTR,
    lpcchClass: *mut DWORD,
    lpReserved: *mut DWORD,
    lpcSubKeys: *mut DWORD,
    lpcbMaxSubKeyLen: *mut DWORD,
    lpcbMaxClassLen: *mut DWORD,
    lpcValues: *mut DWORD,
    lpcbMaxValueNameLen: *mut DWORD,
    lpcbMaxValueLen: *mut DWORD,
    lpcbSecurityDescriptor: *mut DWORD,
    lpftLastWriteTime: PVOID,
) -> LONG {
    let _ = (hKey, lpClass, lpcchClass, lpReserved, lpcSubKeys, lpcbMaxSubKeyLen, lpcbMaxClassLen, lpcValues, lpcbMaxValueNameLen, lpcbMaxValueLen, lpcbSecurityDescriptor, lpftLastWriteTime);
    2
}

#[no_mangle]
pub extern "C" fn RegDeleteKeyExA(
    hKey: HANDLE,
    lpSubKey: PCSTR,
    samDesired: DWORD,
    Reserved: DWORD,
) -> LONG {
    let _ = (hKey, lpSubKey, samDesired, Reserved);
    2
}

#[no_mangle]
pub extern "C" fn RegEnumKeyExW(
    hKey: HANDLE,
    dwIndex: DWORD,
    lpName: PWSTR,
    lpcchName: *mut DWORD,
    lpReserved: *mut DWORD,
    lpClass: PWSTR,
    lpcchClass: *mut DWORD,
    lpftLastWriteTime: PVOID,
) -> LONG {
    let _ = (hKey, dwIndex, lpName, lpcchName, lpReserved, lpClass, lpcchClass, lpftLastWriteTime);
    259
}

#[no_mangle]
pub extern "C" fn RegEnumKeyExA(
    hKey: HANDLE,
    dwIndex: DWORD,
    lpName: PSTR,
    lpcchName: *mut DWORD,
    lpReserved: *mut DWORD,
    lpClass: PSTR,
    lpcchClass: *mut DWORD,
    lpftLastWriteTime: PVOID,
) -> LONG {
    let _ = (hKey, dwIndex, lpName, lpcchName, lpReserved, lpClass, lpcchClass, lpftLastWriteTime);
    259
}

#[no_mangle]
pub extern "C" fn RegDeleteKeyExW(
    hKey: HANDLE,
    lpSubKey: PCWSTR,
    samDesired: DWORD,
    Reserved: DWORD,
) -> LONG {
    let _ = (hKey, lpSubKey, samDesired, Reserved);
    2
}

// Resources: real PE resource-directory parser. The genuine user32
// LoadStringW (and FindResource/LoadResource callers generally) go
// through these, so they must work or Notepad init fails: its
// string-loading loop gets 0 chars from every LoadStringW and returns 0.
// Handle design: FindResource* returns a pointer to the 16-byte
// IMAGE_RESOURCE_DATA_ENTRY inside the mapped image (stable, unique).
// LoadResource returns the same pointer; LockResource resolves it to
// the data bytes via module_base_by_address; SizeofResource reads Size.
fn rsrc_dir(module_base: usize) -> Option<*const u8> {
    unsafe {
        let dos = module_base as *const u8;
        if core::ptr::read_unaligned(dos as *const u16) != 0x5A4D {
            return None;
        }
        let e_lfanew = core::ptr::read_unaligned(dos.add(0x3c) as *const u32) as usize;
        let nt = dos.add(e_lfanew);
        if core::ptr::read_unaligned(nt as *const u32) != 0x0000_4550 {
            return None;
        }
        let opt = nt.add(24);
        let magic = core::ptr::read_unaligned(opt as *const u16);
        let dd_off = if magic == 0x20b { 112 } else { 96 };
        let rsrc_rva =
            core::ptr::read_unaligned(opt.add(dd_off + 16) as *const u32) as usize;
        let rsrc_size =
            core::ptr::read_unaligned(opt.add(dd_off + 20) as *const u32) as usize;
        if rsrc_rva == 0 || rsrc_size == 0 {
            return None;
        }
        Some(dos.add(rsrc_rva))
    }
}

/// A resource id: integer (MAKEINTRESOURCE, value < 0x10000) or a
/// UTF-16 string pointer.
enum ResId {
    Int(u16),
    Str(*const u16),
}

fn resid_from_ptr(p: usize) -> ResId {
    if p < 0x10000 {
        ResId::Int(p as u16)
    } else {
        ResId::Str(p as *const u16)
    }
}

fn resid_matches(entry_name: u32, want: &ResId, rsrc: *const u8) -> bool {
    match want {
        ResId::Int(id) => entry_name & 0x8000_0000 == 0 && (entry_name as u16) == *id,
        ResId::Str(s) => {
            if entry_name & 0x8000_0000 == 0 {
                return false;
            }
            unsafe {
                let str_ptr = rsrc.add((entry_name & 0x7fff_ffff) as usize);
                let len = core::ptr::read_unaligned(str_ptr as *const u16) as usize;
                let chars = str_ptr.add(2) as *const u16;
                let mut i = 0usize;
                loop {
                    let wc = core::ptr::read_unaligned((*s).add(i));
                    if wc == 0 {
                        return i == len;
                    }
                    if i >= len {
                        return false;
                    }
                    let ec = core::ptr::read_unaligned(chars.add(i));
                    // Case-insensitive ASCII compare; non-ASCII must match exactly.
                    let (a, b) = (wc, ec);
                    let a = if (0x41..=0x5a).contains(&a) { a + 32 } else { a };
                    let b = if (0x41..=0x5a).contains(&b) { b + 32 } else { b };
                    if a != b {
                        return false;
                    }
                    i += 1;
                }
            }
        }
    }
}

/// Walk one resource-directory level, matching `want`. Returns the
/// OffsetToData of the matching entry, or None.
fn rsrc_find_entry(dir: *const u8, want: &ResId, rsrc: *const u8) -> Option<u32> {
    unsafe {
        let named = core::ptr::read_unaligned(dir.add(12) as *const u16) as usize;
        let ids = core::ptr::read_unaligned(dir.add(14) as *const u16) as usize;
        let n = named + ids;
        let mut i = 0usize;
        while i < n {
            let e = dir.add(16 + i * 8);
            let name = core::ptr::read_unaligned(e as *const u32);
            if resid_matches(name, want, rsrc) {
                return Some(core::ptr::read_unaligned(e.add(4) as *const u32));
            }
            i += 1;
        }
        None
    }
}

/// Walk type -> name -> language; returns a pointer to the
/// IMAGE_RESOURCE_DATA_ENTRY, or None.
fn find_resource_data(
    module_base: usize,
    typ: ResId,
    name: ResId,
    lang: u16,
) -> Option<*const u8> {
    let rsrc = rsrc_dir(module_base)?;
    unsafe {
        let off = rsrc_find_entry(rsrc, &typ, rsrc)?;
        if off & 0x8000_0000 == 0 {
            return None;
        }
        let dir2 = rsrc.add((off & 0x7fff_ffff) as usize);
        let off = rsrc_find_entry(dir2, &name, rsrc)?;
        if off & 0x8000_0000 == 0 {
            return None;
        }
        let dir3 = rsrc.add((off & 0x7fff_ffff) as usize);
        // Language level: exact match first, else first entry.
        let want_lang = ResId::Int(lang);
        let off = match rsrc_find_entry(dir3, &want_lang, rsrc) {
            Some(o) => o,
            None => {
                let named =
                    core::ptr::read_unaligned(dir3.add(12) as *const u16) as usize;
                let ids =
                    core::ptr::read_unaligned(dir3.add(14) as *const u16) as usize;
                if named + ids == 0 {
                    return None;
                }
                core::ptr::read_unaligned(dir3.add(16 + 4) as *const u32)
            }
        };
        if off & 0x8000_0000 != 0 {
            return None;
        }
        Some(rsrc.add((off & 0x7fff_ffff) as usize))
    }
}

// MUI cache: one loaded MUI file at a time (the common case is a
// single app). The MUI image is read into a heap buffer; its resource
// directory is parsed exactly like a mapped module's.
static mut MUI_MODULE: usize = 0;
static mut MUI_BUF: *mut u8 = core::ptr::null_mut();
static mut MUI_SIZE: usize = 0;

/// FullDllName (UTF-16, not NUL-terminated) for the module at `base`,
/// from the PEB LDR list. Returns (buffer, len_chars).
fn ldr_full_path(base: usize) -> Option<(*const u16, usize)> {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return None;
    }
    unsafe {
        let ldr = (*peb).Ldr;
        if ldr.is_null() {
            return None;
        }
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        while cur != head && !cur.is_null() {
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            if (*entry).DllBase as usize == base {
                let len = (*entry).FullDllName.Length as usize / 2;
                let buf = (*entry).FullDllName.Buffer;
                if buf.is_null() || len == 0 {
                    return None;
                }
                return Some((buf, len));
            }
            cur = (*cur).Flink;
        }
        None
    }
}

/// Load the MUI file for module `base` into the heap cache.
/// MUI path = <module dir>en-US/<basename>.mui. Returns true on success.
fn mui_load(base: usize) -> bool {
    unsafe {
        if MUI_MODULE == base && !MUI_BUF.is_null() {
            return true;
        }
        // Free a previous MUI buffer.
        if !MUI_BUF.is_null() {
            RtlFreeHeap(GetProcessHeap(), 0, MUI_BUF as PVOID);
            MUI_BUF = core::ptr::null_mut();
            MUI_SIZE = 0;
            MUI_MODULE = 0;
        }
        let (path_buf, path_len) = match ldr_full_path(base) {
            Some(v) => v,
            None => return false,
        };
        // Find the last separator; dir = path[..=sep], base name after it.
        let mut sep: isize = -1;
        let mut i = 0usize;
        while i < path_len {
            let c = core::ptr::read_unaligned(path_buf.add(i));
            if c == 0x2f || c == 0x5c {
                sep = i as isize;
            }
            i += 1;
        }
        if sep < 0 {
            return false;
        }
        let dir_len = (sep + 1) as usize;
        let name_len = path_len - dir_len;
        // MUI path: dir + "en-US/" + name + ".mui" + NUL. Cap at 512 chars.
        let mut mui: [u16; 512] = [0; 512];
        let mut o = 0usize;
        let mut j = 0usize;
        while j < dir_len && o < 500 {
            mui[o] = core::ptr::read_unaligned(path_buf.add(j));
            o += 1;
            j += 1;
        }
        for c in "en-US/".encode_utf16() {
            if o >= 500 {
                break;
            }
            mui[o] = c;
            o += 1;
        }
        j = 0;
        while j < name_len && o < 500 {
            mui[o] = core::ptr::read_unaligned(path_buf.add(dir_len + j));
            o += 1;
            j += 1;
        }
        for c in ".mui".encode_utf16() {
            if o >= 500 {
                break;
            }
            mui[o] = c;
            o += 1;
        }
        mui[o] = 0;
        // Open + read the whole MUI file.
        let h = CreateFileW(
            mui.as_ptr(),
            0x8000_0000, // GENERIC_READ
            0x0000_0001, // FILE_SHARE_READ
            core::ptr::null_mut(),
            3,           // OPEN_EXISTING
            0x0000_0080, // FILE_ATTRIBUTE_NORMAL
            core::ptr::null_mut(),
        );
        if h.is_null() || h as isize == -1 {
            return false;
        }
        let size = GetFileSize(h, core::ptr::null_mut()) as usize;
        if size == 0 || size == 0xFFFF_FFFF {
            CloseHandle(h);
            return false;
        }
        let buf = HeapAlloc(GetProcessHeap(), 0, size);
        if buf.is_null() {
            CloseHandle(h);
            return false;
        }
        let mut read: DWORD = 0;
        let ok = ReadFile(h, buf, size as DWORD, &mut read, core::ptr::null_mut());
        CloseHandle(h);
        if ok == 0 || read as usize != size {
            RtlFreeHeap(GetProcessHeap(), 0, buf);
            return false;
        }
        MUI_BUF = buf as *mut u8;
        MUI_SIZE = size;
        MUI_MODULE = base;
        true
    }
}

#[no_mangle]
pub extern "C" fn FindResourceExW(
    hModule: HANDLE,
    lpType: PCWSTR,
    lpName: PCWSTR,
    wLanguage: WORD,
) -> HANDLE {
    if hModule.is_null() || lpType.is_null() || lpName.is_null() {
        return core::ptr::null_mut();
    }
    let base = hModule as usize;
    let typ = resid_from_ptr(lpType as usize);
    let name = resid_from_ptr(lpName as usize);
    if let Some(p) = find_resource_data(base, typ, name, wLanguage) {
        return p as HANDLE;
    }
    // MUI fallback: strings/accelerators/etc. live in <dir>en-US/<name>.mui.
    if mui_load(base) {
        let mui_base = unsafe { MUI_BUF as usize };
        let typ2 = resid_from_ptr(lpType as usize);
        let name2 = resid_from_ptr(lpName as usize);
        if let Some(p) = find_resource_data(mui_base, typ2, name2, wLanguage) {
            return p as HANDLE;
        }
    }
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn FindResourceExA(
    hModule: HANDLE,
    lpType: PCSTR,
    lpName: PCSTR,
    wLanguage: WORD,
) -> HANDLE {
    if hModule.is_null() || lpType.is_null() || lpName.is_null() {
        return core::ptr::null_mut();
    }
    // ANSI ids: integer ids pass through; string names are compared as
    // UTF-16 after a narrow conversion. Most callers use integer ids.
    let base = hModule as usize;
    let conv = |p: *const u8| -> ResId {
        let v = p as usize;
        if v < 0x10000 {
            return ResId::Int(v as u16);
        }
        // Convert ANSI -> UTF-16 on the stack (max 256 chars).
        unsafe {
            let mut buf = [0u16; 256];
            let mut i = 0usize;
            while i < 255 {
                let c = *p.add(i);
                if c == 0 {
                    break;
                }
                buf[i] = c as u16;
                i += 1;
            }
            buf[i] = 0;
            // Leak the buffer into a static slot so the pointer stays valid
            // for the duration of this call (find_resource_data uses it now).
            // SAFETY: single-threaded use during resource lookup; the
            // pointer is only read synchronously below.
            static mut ANSI_BUF: [u16; 256] = [0; 256];
            core::ptr::copy_nonoverlapping(buf.as_ptr(), ANSI_BUF.as_mut_ptr(), 256);
            ResId::Str(ANSI_BUF.as_ptr())
        }
    };
    let typ = conv(lpType as *const u8);
    let name = conv(lpName as *const u8);
    match find_resource_data(base, typ, name, wLanguage) {
        Some(p) => p as HANDLE,
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn FindResourceW(hModule: HANDLE, lpType: PCWSTR, lpName: PCWSTR) -> HANDLE {
    FindResourceExW(hModule, lpType, lpName, 0)
}

#[no_mangle]
pub extern "C" fn FindResourceA(hModule: HANDLE, lpType: PCSTR, lpName: PCSTR) -> HANDLE {
    FindResourceExA(hModule, lpType, lpName, 0)
}

#[no_mangle]
pub extern "C" fn LoadResource(hModule: HANDLE, hResInfo: HANDLE) -> HANDLE {
    let _ = hModule;
    // The data-entry pointer IS the loaded-resource handle.
    hResInfo
}

#[no_mangle]
pub extern "C" fn LockResource(hResData: HANDLE) -> PVOID {
    if hResData.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let entry = hResData as *const u8;
        let rva = core::ptr::read_unaligned(entry as *const u32) as usize;
        // MUI-buffer handle: the data entry lives in the heap MUI image.
        if !MUI_BUF.is_null() {
            let p = hResData as usize;
            let b = MUI_BUF as usize;
            if p >= b && p < b + MUI_SIZE {
                return (b + rva) as PVOID;
            }
        }
        let base = module_base_by_address(hResData as PVOID);
        if base.is_null() {
            return core::ptr::null_mut();
        }
        (base as usize + rva) as PVOID
    }
}

#[no_mangle]
pub extern "C" fn SizeofResource(hModule: HANDLE, hResInfo: HANDLE) -> DWORD {
    let _ = hModule;
    if hResInfo.is_null() {
        return 0;
    }
    unsafe { core::ptr::read_unaligned((hResInfo as *const u8).add(4) as *const u32) }
}

#[no_mangle]
pub extern "C" fn FreeResource(hResData: HANDLE) -> BOOL {
    let _ = hResData;
    1
}

/// LoadCursorW: the genuine user32 LoadCursorW fails here because its
/// resource lookup (FindResourceExW for RT_GROUP_CURSOR in user32.dll)
/// returns NULL in our env, so Notepad init dies on the NULL cursor
/// check. Return a stable dummy cursor handle: the caller only checks
/// non-NULL at init; a real cursor object is a later piece.
#[no_mangle]
pub extern "C" fn LoadCursorW(hInstance: HANDLE, lpCursorName: PCWSTR) -> HANDLE {
    let _ = (hInstance, lpCursorName);
    0x0001_0003 as HANDLE
}

/// LoadAcceleratorsW: same story as LoadCursorW — the accelerator table
/// (RT_ACCELERATOR, in the MUI file) is not found by the genuine user32
/// lookup, so it returns NULL and Notepad init fails the check.
/// Return a stable dummy handle.
#[no_mangle]
pub extern "C" fn LoadAcceleratorsW(hInstance: HANDLE, lpTableName: PCWSTR) -> HANDLE {
    let _ = (hInstance, lpTableName);
    0x0001_0004 as HANDLE
}

/// DragAcceptFiles: Notepad calls SHELL32 DragAcceptFiles(hwnd, TRUE)
/// right after creating its window, to accept dragged files. SHELL32
/// is never loaded (delay import), so the slot is NULL and the call
/// jumps to 0. Drag-and-drop is a later piece; accept the setting as a
/// no-op (returns void in the real API).
#[no_mangle]
pub extern "system" fn DragAcceptFiles(_hwnd: u64, _accept: i32) {}

/// RegisterClassExW: the genuine user32 RegisterClassExW fails here in
/// userspace (its validation — global checks + an IAT call compared to
/// 0x30a — returns 0) without ever reaching NtUserRegisterClassExWOW,
/// so Notepad's class is never registered and CreateWindowExW returns
/// NULL. Bypass it: this is a bare win32u-style syscall stub for
/// NtUserRegisterClassExWOW (SSN 0x10a8). rcx already holds the
/// WNDCLASSEXW*; mov r10,rcx preserves it across the syscall (which
/// clobbers rcx), the SUD dispatcher reads arg1 from r10 and registers
/// the class, returning a nonzero ATOM.
#[no_mangle]
#[unsafe(naked)]
pub extern "system" fn RegisterClassExW() {
    unsafe {
        core::arch::naked_asm!(
            "mov r10, rcx",
            "mov eax, 0x10a8",
            "syscall",
            "ret",
        );
    }
}

/// UNICODE_STRING buffers for CreateWindowExW (static: Notepad creates
/// its window from one thread during init; a per-thread buffer is a
/// later refinement). Layout: Length u16 @+0, MaximumLength u16 @+2,
/// Buffer u64 @+8.
static mut CW_CLASS_US: [u8; 16] = [0; 16];
static mut CW_TITLE_US: [u8; 16] = [0; 16];

fn cw_write_us(buf: *mut u8, s: *const u16) {
    let mut nchars = 0usize;
    if !s.is_null() {
        unsafe {
            while *s.add(nchars) != 0 {
                nchars += 1;
                if nchars > 4096 {
                    break;
                }
            }
        }
    }
    let len = (nchars * 2) as u16;
    unsafe {
        core::ptr::write_unaligned(buf as *mut u16, len);
        core::ptr::write_unaligned(buf.add(2) as *mut u16, len.wrapping_add(2));
        core::ptr::write_unaligned(buf.add(8) as *mut u64, s as u64);
    }
}

#[no_mangle]
pub extern "C" fn cw_build_strings(class: *const u16, title: *const u16) {
    unsafe {
        cw_write_us(CW_CLASS_US.as_mut_ptr(), class);
        cw_write_us(CW_TITLE_US.as_mut_ptr(), title);
    }
}

/// CreateWindowExW: the genuine user32 CreateWindowExW fails here in
/// userspace (same unresolved function-pointer thunk as
/// RegisterClassExW) without ever reaching NtUserCreateWindowEx. Bypass
/// it: build UNICODE_STRINGs for the class name and title (the syscall
/// takes UNICODE_STRING*, not raw LPCWSTR), then issue
/// NtUserCreateWindowEx (SSN 0x1074). Naked so rsp is untouched at the
/// syscall — the dispatcher reads the 8 stack args (X,Y,W,H,parent,
/// menu,instance,param) from [rsp+0x28..0x60], exactly where notepad's
/// caller placed them.
#[no_mangle]
#[unsafe(naked)]
pub extern "system" fn CreateWindowExW() {
    unsafe {
        core::arch::naked_asm!(
            "push rcx",
            "push rdx",
            "push r8",
            "push r9",
            // [rsp]=dwStyle, [rsp+8]=lpWindowName, [rsp+16]=lpClassName, [rsp+24]=dwExStyle.
            "mov rcx, [rsp+16]",
            "mov rdx, [rsp+8]",
            "call {helper}",
            "mov rcx, [rsp+24]",
            "mov r9, [rsp]",
            "lea rdx, [rip + {class_us}]",
            "lea r8, [rip + {title_us}]",
            "add rsp, 32",
            "mov r10, rcx",
            "mov eax, 0x1074",
            "syscall",
            "ret",
            helper = sym cw_build_strings,
            class_us = sym CW_CLASS_US,
            title_us = sym CW_TITLE_US,
        );
    }
}

/// PathFindExtensionW: scan a UTF-16 path for the last '.' after the
/// last '\\' or '/'; return a pointer to that '.', or to the
/// terminating NUL when there is no extension. Never NULL for a valid
/// path — a stub returning NULL crashes callers that dereference the
/// result (notepad's extension check after window creation).
#[no_mangle]
pub extern "C" fn PathFindExtensionW(pszPath: PCWSTR) -> PCWSTR {
    if pszPath.is_null() {
        return core::ptr::null();
    }
    unsafe {
        let mut last_dot: *const u16 = core::ptr::null();
        let mut p = pszPath;
        let mut end = pszPath;
        while *p != 0 {
            match *p {
                0x2E => last_dot = p, // '.'
                0x5C | 0x2F => last_dot = core::ptr::null(), // '\\' or '/'
                _ => {}
            }
            p = p.add(1);
        }
        end = p;
        if last_dot.is_null() {
            end
        } else {
            last_dot
        }
    }
}

/// GetCurrentDirectoryW: the process current directory as a Windows
/// path. There is no live Windows CWD in this environment; return the
/// System32 directory (where the image lives) so relative paths
/// resolve to a valid absolute Windows path instead of failing.
#[no_mangle]
pub extern "C" fn GetCurrentDirectoryW(nBufferLength: u32, lpBuffer: PWSTR) -> u32 {
    const CWD: &[u16] = &[
        0x43, 0x3A, 0x5C, 0x57, 0x69, 0x6E, 0x64, 0x6F, 0x77, 0x73, 0x5C, 0x53, 0x79,
        0x73, 0x74, 0x65, 0x6D, 0x33, 0x32,
    ]; // "C:\Windows\System32"
    let len = CWD.len() as u32;
    if lpBuffer.is_null() {
        return len + 1;
    }
    if nBufferLength == 0 {
        return 0;
    }
    unsafe {
        let n = core::cmp::min(len, nBufferLength - 1) as usize;
        core::ptr::copy_nonoverlapping(CWD.as_ptr(), lpBuffer, n);
        *lpBuffer.add(n) = 0;
    }
    len
}

/// GetFullPathNameW: resolve a (possibly relative) UTF-16 path to an
/// absolute one. Absolute inputs (drive letter, UNC, leading '\\')
/// are copied as-is; relative inputs get the current directory
/// prepended. Returns the length in chars (not counting NUL), or 0 on
/// failure; when the buffer is too small returns the required length.
/// A stub returning 0 breaks notepad's file resolution: the resolved
/// pointer stays NULL and PathFindExtensionW(NULL) crashes the caller.
#[no_mangle]
pub extern "C" fn GetFullPathNameW(
    lpFileName: PCWSTR,
    nBufferLength: u32,
    lpBuffer: PWSTR,
    lpFilePart: *mut PWSTR,
) -> u32 {
    if lpFileName.is_null() {
        return 0;
    }
    unsafe {
        // Measure input.
        let mut in_len = 0usize;
        while *lpFileName.add(in_len) != 0 {
            in_len += 1;
        }
        if in_len == 0 {
            return 0;
        }
        // Absolute? drive "X:" / UNC "\\" / root "\".
        let is_abs = (in_len >= 2 && *lpFileName.add(1) == 0x3A
            && ((*lpFileName >= 0x41 && *lpFileName <= 0x5A)
                || (*lpFileName >= 0x61 && *lpFileName <= 0x7A)))
            || *lpFileName == 0x5C;
        // Build the full path into a stack buffer (max 32767).
        let mut full: [u16; 1024] = [0; 1024];
        let mut n = 0usize;
        if !is_abs {
            // Prepend current directory.
            let mut cwd: [u16; 512] = [0; 512];
            let cwd_len = GetCurrentDirectoryW(512, cwd.as_mut_ptr()) as usize;
            for i in 0..cwd_len {
                if n < 1023 {
                    full[n] = cwd[i];
                    n += 1;
                }
            }
            if n < 1023 {
                full[n] = 0x5C;
                n += 1;
            }
        }
        for i in 0..in_len {
            if n < 1023 {
                full[n] = *lpFileName.add(i);
                n += 1;
            }
        }
        full[n] = 0;
        let total = n as u32;
        if lpBuffer.is_null() {
            return total + 1;
        }
        if nBufferLength == 0 {
            return 0;
        }
        let copy_n = core::cmp::min(n, (nBufferLength - 1) as usize);
        core::ptr::copy_nonoverlapping(full.as_ptr(), lpBuffer, copy_n);
        *lpBuffer.add(copy_n) = 0;
        if !lpFilePart.is_null() {
            // File part = after the last separator in the copied text.
            let mut part = lpBuffer;
            for i in 0..copy_n {
                let c = *lpBuffer.add(i);
                if c == 0x5C || c == 0x2F {
                    part = lpBuffer.add(i + 1);
                }
            }
            *lpFilePart = part;
        }
        if (total as usize) > copy_n {
            total + 1
        } else {
            total
        }
    }
}

/// PathIsFileSpecW: TRUE when the UTF-16 path is a bare file spec —
/// no '\\', '/' or ':' anywhere — FALSE for NULL, empty, or a path
/// with a directory. A stub returning FALSE misroutes notepad's file
/// resolution (it takes the full-path branch for a bare name and the
/// resolved pointer comes back NULL).
#[no_mangle]
pub extern "C" fn PathIsFileSpecW(pszPath: PCWSTR) -> BOOL {
    if pszPath.is_null() {
        return FALSE;
    }
    unsafe {
        if *pszPath == 0 {
            return FALSE;
        }
        let mut p = pszPath;
        while *p != 0 {
            if *p == 0x5C || *p == 0x2F || *p == 0x3A {
                return FALSE;
            }
            p = p.add(1);
        }
        TRUE
    }
}

/// PathFindFileNameW: return a pointer to the file-name portion of a
/// UTF-16 path (after the last '\\' or '/'); the path itself when
/// there is no separator.
#[no_mangle]
pub extern "C" fn PathFindFileNameW(pszPath: PCWSTR) -> PCWSTR {
    if pszPath.is_null() {
        return core::ptr::null();
    }
    unsafe {
        let mut name = pszPath;
        let mut p = pszPath;
        while *p != 0 {
            if *p == 0x5C || *p == 0x2F {
                name = p.add(1);
            }
            p = p.add(1);
        }
        name
    }
}

/// SHGetKnownFolderPath: returns a known-folder path (UTF-16, heap
/// allocated; the caller frees it with CoTaskMemFree). Notepad asks for
/// FOLDERID_LocalAppData during init; a NULL delay-import slot for it
/// crashes the load. We answer with the Windows-profile paths under
/// C:\Users\Mikal (the winroot user's profile dir).
#[no_mangle]
pub extern "C" fn SHGetKnownFolderPath(
    rfid: *const u8,
    dwFlags: DWORD,
    hToken: HANDLE,
    ppszPath: *mut *mut u16,
) -> i32 {
    let _ = (dwFlags, hToken);
    if rfid.is_null() || ppszPath.is_null() {
        return -2147024809; // E_INVALIDARG
    }
    unsafe {
        let guid = core::slice::from_raw_parts(rfid, 16);
        // FOLDERID_LocalAppData {F1B32785-6FBA-4FCF-9D55-7B8E7F157091}
        // FOLDERID_RoamingAppData {3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}
        // FOLDERID_Documents {FDD39AD0-238F-46AF-ADB4-6C85480369C7}
        // FOLDERID_Desktop {B4BFCC3A-DB2C-424C-B029-7FE99A87C641}
        // FOLDERID_Profile {5E6C858F-0E22-4760-9AFE-EA3317B67173}
        // GUID bytes are little-endian for Data1/2/3.
        let is = |d1: u32, d2: u16, d3: u16, d4: &[u8; 8]| -> bool {
            let a = core::ptr::read_unaligned(guid.as_ptr() as *const u32) == d1;
            let b = core::ptr::read_unaligned(guid.as_ptr().add(4) as *const u16) == d2;
            let c = core::ptr::read_unaligned(guid.as_ptr().add(6) as *const u16) == d3;
            let dd = &guid[8..16] == d4;
            a && b && c && dd
        };
        let path: &[u16] = if is(
            0xF1B3_2785,
            0x6FBA,
            0x4FCF,
            &[0x9D, 0x55, 0x7B, 0x8E, 0x7F, 0x15, 0x70, 0x91],
        ) {
            // C:\Users\Mikal\AppData\Local
            &[
                0x43, 0x3A, 0x5C, 0x55, 0x73, 0x65, 0x72, 0x73, 0x5C, 0x4D, 0x69,
                0x6B, 0x61, 0x6C, 0x5C, 0x41, 0x70, 0x70, 0x44, 0x61, 0x74, 0x61,
                0x5C, 0x4C, 0x6F, 0x63, 0x61, 0x6C,
            ]
        } else if is(
            0x3EB6_85DB,
            0x65F9,
            0x4CF6,
            &[0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D],
        ) {
            // C:\Users\Mikal\AppData\Roaming
            &[
                0x43, 0x3A, 0x5C, 0x55, 0x73, 0x65, 0x72, 0x73, 0x5C, 0x4D, 0x69,
                0x6B, 0x61, 0x6C, 0x5C, 0x41, 0x70, 0x70, 0x44, 0x61, 0x74, 0x61,
                0x5C, 0x52, 0x6F, 0x61, 0x6D, 0x69, 0x6E, 0x67,
            ]
        } else if is(
            0xFDD3_9AD0,
            0x238F,
            0x46AF,
            &[0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
        ) {
            // C:\Users\Mikal\Documents
            &[
                0x43, 0x3A, 0x5C, 0x55, 0x73, 0x65, 0x72, 0x73, 0x5C, 0x4D, 0x69,
                0x6B, 0x61, 0x6C, 0x5C, 0x44, 0x6F, 0x63, 0x75, 0x6D, 0x65, 0x6E,
                0x74, 0x73,
            ]
        } else if is(
            0xB4BF_CC3A,
            0xDB2C,
            0x424C,
            &[0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
        ) {
            // C:\Users\Mikal\Desktop
            &[
                0x43, 0x3A, 0x5C, 0x55, 0x73, 0x65, 0x72, 0x73, 0x5C, 0x4D, 0x69,
                0x6B, 0x61, 0x6C, 0x5C, 0x44, 0x65, 0x73, 0x6B, 0x74, 0x6F, 0x70,
            ]
        } else if is(
            0x5E6C_858F,
            0x0E22,
            0x4760,
            &[0x9A, 0xFE, 0xEA, 0x33, 0x17, 0xB6, 0x71, 0x73],
        ) {
            // C:\Users\Mikal
            &[
                0x43, 0x3A, 0x5C, 0x55, 0x73, 0x65, 0x72, 0x73, 0x5C, 0x4D, 0x69,
                0x6B, 0x61, 0x6C,
            ]
        } else {
            return -2147467259; // E_FAIL
        };
        let nbytes = (path.len() + 1) * 2;
        let buf = HeapAlloc(GetProcessHeap(), 0, nbytes);
        if buf.is_null() {
            return -2147024882; // E_OUTOFMEMORY
        }
        let dst = buf as *mut u16;
        core::ptr::copy_nonoverlapping(path.as_ptr(), dst, path.len());
        *dst.add(path.len()) = 0;
        *ppszPath = dst;
        0 // S_OK
    }
}

/// LoadStringW (RT_STRING): block = (uID >> 4) + 1, index = uID & 0xF.
/// The genuine user32 LoadStringW goes through FindResourceExW above,
/// but kernelbase also exports it, so it must be real too.
#[no_mangle]
pub extern "C" fn LoadStringW(
    hInstance: HANDLE,
    uID: u32,
    lpBuffer: *mut u16,
    cchBufferMax: i32,
) -> i32 {
    if lpBuffer.is_null() || cchBufferMax <= 0 {
        return 0;
    }
    let block = ((uID >> 4) + 1) as usize;
    let index = (uID & 0xF) as usize;
    let h = FindResourceExW(hInstance, 6 as PCWSTR, block as PCWSTR, 0);
    if h.is_null() {
        // MUI FALLBACK (Notepad lane): notepad.exe carries no RT_STRING;
        // its strings live in en-US/notepad.exe.mui, which we do not
        // load yet. Returning 0 here makes the caller's string loop
        // accumulate 0 chars and fail init. Return a 1-char placeholder
        // so init proceeds; the real strings need MUI redirection.
        // TODO: implement MUI file loading in FindResourceExW.
        unsafe {
            *lpBuffer = 0x20; // ' '
            if cchBufferMax > 1 {
                *lpBuffer.add(1) = 0;
            }
        }
        return 1;
    }
    let data = LockResource(LoadResource(hInstance, h));
    if data.is_null() {
        return 0;
    }
    unsafe {
        let mut p = data as *const u16;
        let mut i = 0usize;
        while i < index {
            let len = core::ptr::read_unaligned(p) as usize;
            p = p.add(1 + len);
            i += 1;
        }
        let len = core::ptr::read_unaligned(p) as usize;
        let src = p.add(1);
        let n = core::cmp::min(len, (cchBufferMax - 1) as usize);
        core::ptr::copy_nonoverlapping(src, lpBuffer, n);
        *lpBuffer.add(n) = 0;
        n as i32
    }
}

#[no_mangle]
pub extern "C" fn EnumResourceNamesExW(
    hModule: HANDLE,
    lpType: PCWSTR,
    lpEnumFunc: PVOID,
    lParam: isize,
    dwFlags: DWORD,
    LangId: WORD,
) -> BOOL {
    let _ = (hModule, lpType, lpEnumFunc, lParam, dwFlags, LangId);
    TRUE
}

// Atoms: minimal (return 0 = failure / not found).
#[no_mangle]
pub extern "C" fn AddAtomA(lpString: PCSTR) -> WORD {
    let _ = lpString;
    0
}

#[no_mangle]
pub extern "C" fn AddAtomW(lpString: PCWSTR) -> WORD {
    let _ = lpString;
    0
}

#[no_mangle]
pub extern "C" fn DeleteAtom(nAtom: WORD) -> WORD {
    let _ = nAtom;
    0
}

#[no_mangle]
pub extern "C" fn GetAtomNameA(nAtom: WORD, lpBuffer: PSTR, nSize: i32) -> DWORD {
    let _ = (nAtom, lpBuffer, nSize);
    0
}

#[no_mangle]
pub extern "C" fn GetAtomNameW(nAtom: WORD, lpBuffer: PWSTR, nSize: i32) -> DWORD {
    let _ = (nAtom, lpBuffer, nSize);
    0
}

#[no_mangle]
pub extern "C" fn GlobalAddAtomA(lpString: PCSTR) -> WORD {
    let _ = lpString;
    0
}

#[no_mangle]
pub extern "C" fn GlobalAddAtomW(lpString: PCWSTR) -> WORD {
    let _ = lpString;
    0
}

#[no_mangle]
pub extern "C" fn GlobalDeleteAtom(nAtom: WORD) -> WORD {
    let _ = nAtom;
    0
}

#[no_mangle]
pub extern "C" fn GlobalFindAtomA(lpString: PCSTR) -> WORD {
    let _ = lpString;
    0
}

#[no_mangle]
pub extern "C" fn GlobalFindAtomW(lpString: PCWSTR) -> WORD {
    let _ = lpString;
    0
}

#[no_mangle]
pub extern "C" fn GlobalGetAtomNameA(nAtom: WORD, lpBuffer: PSTR, nSize: i32) -> DWORD {
    let _ = (nAtom, lpBuffer, nSize);
    0
}

#[no_mangle]
pub extern "C" fn GlobalGetAtomNameW(nAtom: WORD, lpBuffer: PWSTR, nSize: i32) -> DWORD {
    let _ = (nAtom, lpBuffer, nSize);
    0
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileStringW(
    lpAppName: PCWSTR,
    lpKeyName: PCWSTR,
    lpDefault: PCWSTR,
    lpReturnedString: PWSTR,
    nSize: DWORD,
    lpFileName: PCWSTR,
) -> DWORD {
    let _ = (lpAppName, lpKeyName, lpFileName);
    if lpReturnedString.is_null() || nSize == 0 {
        return 0;
    }
    if lpDefault.is_null() {
        unsafe {
            *lpReturnedString = 0;
        }
        return 0;
    }
    let dlen = wide_len(lpDefault) as DWORD;
    let n = core::cmp::min(dlen, nSize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(lpDefault, lpReturnedString, n as usize);
        *lpReturnedString.add(n as usize) = 0;
    }
    n
}

#[no_mangle]
pub extern "C" fn WritePrivateProfileStringW(
    lpAppName: PCWSTR,
    lpKeyName: PCWSTR,
    lpString: PCWSTR,
    lpFileName: PCWSTR,
) -> BOOL {
    let _ = (lpAppName, lpKeyName, lpString, lpFileName);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetProfileIntW(
    lpAppName: PCWSTR,
    lpKeyName: PCWSTR,
    nDefault: i32,
) -> DWORD {
    let _ = (lpAppName, lpKeyName);
    nDefault as DWORD
}

#[no_mangle]
pub extern "C" fn GetProfileIntA(
    lpAppName: PCSTR,
    lpKeyName: PCSTR,
    nDefault: i32,
) -> DWORD {
    let _ = (lpAppName, lpKeyName);
    nDefault as DWORD
}

#[no_mangle]
pub extern "C" fn GetProfileStringW(
    lpAppName: PCWSTR,
    lpKeyName: PCWSTR,
    lpDefault: PCWSTR,
    lpReturnedString: PWSTR,
    nSize: DWORD,
) -> DWORD {
    if lpReturnedString.is_null() || nSize == 0 {
        return 0;
    }
    if lpDefault.is_null() {
        unsafe {
            *lpReturnedString = 0;
        }
        return 0;
    }
    let dlen = wide_len(lpDefault) as DWORD;
    let n = core::cmp::min(dlen, nSize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(lpDefault, lpReturnedString, n as usize);
        *lpReturnedString.add(n as usize) = 0;
    }
    n
}

#[no_mangle]
pub extern "C" fn GetProfileStringA(
    lpAppName: PCSTR,
    lpKeyName: PCSTR,
    lpDefault: PCSTR,
    lpReturnedString: PSTR,
    nSize: DWORD,
) -> DWORD {
    let _ = (lpAppName, lpKeyName);
    if lpReturnedString.is_null() || nSize == 0 {
        return 0;
    }
    if lpDefault.is_null() {
        unsafe {
            *lpReturnedString = 0;
        }
        return 0;
    }
    let mut dlen = 0usize;
    unsafe {
        while *lpDefault.add(dlen) != 0 {
            dlen += 1;
        }
        let n = core::cmp::min(dlen, (nSize - 1) as usize);
        core::ptr::copy_nonoverlapping(lpDefault, lpReturnedString, n);
        *lpReturnedString.add(n) = 0;
        n as DWORD
    }
}

#[no_mangle]
pub extern "C" fn WriteProfileStringW(
    lpAppName: PCWSTR,
    lpKeyName: PCWSTR,
    lpString: PCWSTR,
) -> BOOL {
    let _ = (lpAppName, lpKeyName, lpString);
    FALSE
}

#[no_mangle]
pub extern "C" fn WriteProfileStringA(
    lpAppName: PCSTR,
    lpKeyName: PCSTR,
    lpString: PCSTR,
) -> BOOL {
    let _ = (lpAppName, lpKeyName, lpString);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileStringA(
    lpAppName: PCSTR,
    lpKeyName: PCSTR,
    lpDefault: PCSTR,
    lpReturnedString: PSTR,
    nSize: DWORD,
    lpFileName: PCSTR,
) -> DWORD {
    let _ = (lpAppName, lpKeyName, lpFileName);
    if lpReturnedString.is_null() || nSize == 0 {
        return 0;
    }
    if lpDefault.is_null() {
        unsafe {
            *lpReturnedString = 0;
        }
        return 0;
    }
    let mut dlen = 0usize;
    unsafe {
        while *lpDefault.add(dlen) != 0 {
            dlen += 1;
        }
        let n = core::cmp::min(dlen, (nSize - 1) as usize);
        core::ptr::copy_nonoverlapping(lpDefault, lpReturnedString, n);
        *lpReturnedString.add(n) = 0;
        n as DWORD
    }
}

#[no_mangle]
pub extern "C" fn WritePrivateProfileStringA(
    lpAppName: PCSTR,
    lpKeyName: PCSTR,
    lpString: PCSTR,
    lpFileName: PCSTR,
) -> BOOL {
    let _ = (lpAppName, lpKeyName, lpString, lpFileName);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileIntW(
    lpAppName: PCWSTR,
    lpKeyName: PCWSTR,
    nDefault: i32,
    lpFileName: PCWSTR,
) -> DWORD {
    let _ = (lpAppName, lpKeyName, lpFileName);
    nDefault as DWORD
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileIntA(
    lpAppName: PCSTR,
    lpKeyName: PCSTR,
    nDefault: i32,
    lpFileName: PCSTR,
) -> DWORD {
    let _ = (lpAppName, lpKeyName, lpFileName);
    nDefault as DWORD
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileSectionW(
    lpAppName: PCWSTR,
    lpReturnedString: PWSTR,
    nSize: DWORD,
    lpFileName: PCWSTR,
) -> DWORD {
    let _ = (lpAppName, lpFileName);
    if !lpReturnedString.is_null() && nSize >= 2 {
        unsafe {
            *lpReturnedString = 0;
            *lpReturnedString.add(1) = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileSectionA(
    lpAppName: PCSTR,
    lpReturnedString: PSTR,
    nSize: DWORD,
    lpFileName: PCSTR,
) -> DWORD {
    let _ = (lpAppName, lpFileName);
    if !lpReturnedString.is_null() && nSize >= 2 {
        unsafe {
            *lpReturnedString = 0;
            *lpReturnedString.add(1) = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn QueryActCtxSettingsW(
    dwFlags: DWORD,
    hActCtx: HANDLE,
    settingsName: PCWSTR,
    settingsNamespace: PCWSTR,
    pvBuffer: PVOID,
    cbBuffer: SIZE_T,
    pcbWrittenOrRequired: *mut SIZE_T,
) -> BOOL {
    let _ = (dwFlags, hActCtx, settingsName, settingsNamespace, pvBuffer, cbBuffer, pcbWrittenOrRequired);
    FALSE
}

#[no_mangle]
pub extern "C" fn RegisterWaitForInputIdle(hProcess: HANDLE) -> HANDLE {
    let _ = hProcess;
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn LoadStringBaseExW(
    hInstance: HANDLE,
    uID: DWORD,
    lpBuffer: PWSTR,
    nBufferMax: i32,
    wLanguage: WORD,
) -> i32 {
    let _ = (hInstance, uID, lpBuffer, nBufferMax, wLanguage);
    0
}

#[no_mangle]
pub extern "C" fn WTSGetServiceSessionId() -> DWORD {
    // Genuine kernelbase forwards this (jmp [IAT]) and user32's
    // UserClientDllInitialize uses only the DWORD return value
    // (cmp eax,r14d); it passes no output pointer. The old signature
    // took *mut DWORD and wrote to rcx, which user32 leaves as garbage
    // (a .text address) -> SIGSEGV. Session 0 = console/service session.
    0
}

#[no_mangle]
pub extern "C" fn VerifyVersionInfoW(
    lpVersionInformation: PVOID,
    dwTypeMask: DWORD,
    dwlConditionMask: ULONGLONG,
) -> BOOL {
    let _ = (lpVersionInformation, dwTypeMask, dwlConditionMask);
    TRUE
}

#[no_mangle]
pub extern "C" fn LoadAppInitDlls() {
    // No-op.
}

// ---------------------------------------------------------------------------
// msvcp_win / msvcrt chain imports.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn SwitchToThread() -> BOOL {
    TRUE
}

#[no_mangle]
pub extern "C" fn InitializeConditionVariable(ConditionVariable: PVOID) {
    if ConditionVariable.is_null() {
        return;
    }
    unsafe {
        *(ConditionVariable as *mut u64) = 0;
    }
}

#[no_mangle]
pub extern "C" fn SleepConditionVariableSRW(
    ConditionVariable: PVOID,
    SRWLock: PVOID,
    dwMilliseconds: DWORD,
    Flags: DWORD,
) -> BOOL {
    let _ = (ConditionVariable, SRWLock, dwMilliseconds, Flags);
    TRUE
}

#[no_mangle]
pub extern "C" fn WakeConditionVariable(ConditionVariable: PVOID) {
    let _ = ConditionVariable;
}

#[no_mangle]
pub extern "C" fn WakeAllConditionVariable(ConditionVariable: PVOID) {
    let _ = ConditionVariable;
}

#[no_mangle]
pub extern "C" fn GetNativeSystemInfo(lpSystemInfo: PVOID) {
    if lpSystemInfo.is_null() {
        return;
    }
    unsafe {
        let p = lpSystemInfo as *mut u8;
        core::ptr::write_bytes(p, 0, 48);
        *(p as *mut WORD) = 9;
        *(p.add(2) as *mut WORD) = 0;
        *(p.add(4) as *mut DWORD) = 4096;
        *(p.add(8) as *mut u64) = 0x10000;
        *(p.add(16) as *mut u64) = 0x7FFFFFFEFFFF;
        *(p.add(24) as *mut u64) = 0x10000;
        *(p.add(32) as *mut DWORD) = 8;
        *(p.add(36) as *mut DWORD) = 8;
        *(p.add(40) as *mut WORD) = 6;
        *(p.add(42) as *mut WORD) = 1;
        *(p.add(44) as *mut WORD) = 7601;
        *(p.add(46) as *mut WORD) = 0;
    }
}

#[no_mangle]
pub extern "C" fn GetSystemTimePreciseAsFileTime(lpSystemTimeAsFileTime: *mut i64) {
    GetSystemTimeAsFileTime(lpSystemTimeAsFileTime);
}

#[no_mangle]
pub extern "C" fn DecodePointer(Ptr: PVOID) -> PVOID {
    Ptr
}

#[no_mangle]
pub extern "C" fn GetLocaleInfoEx(
    lpLocaleName: PCWSTR,
    LCType: DWORD,
    lpLCData: PWSTR,
    cchData: i32,
) -> i32 {
    let _ = (lpLocaleName, LCType, lpLCData, cchData);
    0
}

#[no_mangle]
pub extern "C" fn LCMapStringEx(
    lpLocaleName: PCWSTR,
    dwMapFlags: DWORD,
    lpSrcStr: PCWSTR,
    cchSrc: i32,
    lpDestStr: PWSTR,
    cchDest: i32,
    lpVersionInformation: PVOID,
    lpReserved: PVOID,
    sortHandle: PVOID,
) -> i32 {
    let _ = (lpLocaleName, dwMapFlags, lpSrcStr, cchSrc, lpDestStr, cchDest, lpVersionInformation, lpReserved, sortHandle);
    0
}

#[no_mangle]
pub extern "C" fn CreateThreadpoolWork(
    pfnwk: PVOID,
    pv: PVOID,
    pcbe: PVOID,
) -> HANDLE {
    let _ = (pfnwk, pv, pcbe);
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn CloseThreadpoolWork(pwk: HANDLE) {
    let _ = pwk;
}

#[no_mangle]
pub extern "C" fn SubmitThreadpoolWork(pwk: HANDLE) {
    let _ = pwk;
}

#[no_mangle]
pub extern "C" fn FreeLibraryWhenCallbackReturns(pci: PVOID, mod_: HANDLE) {
    let _ = (pci, mod_);
}

#[no_mangle]
pub extern "C" fn CopyFile2(
    pwszExistingFileName: PCWSTR,
    pwszNewFileName: PCWSTR,
    pExtendedParameters: PVOID,
) -> i32 {
    let _ = (pwszExistingFileName, pwszNewFileName, pExtendedParameters);
    0
}

#[no_mangle]
pub extern "C" fn CreateHardLinkW(
    lpFileName: PCWSTR,
    lpExistingFileName: PCWSTR,
    lpSecurityAttributes: PVOID,
) -> BOOL {
    let _ = (lpFileName, lpExistingFileName, lpSecurityAttributes);
    FALSE
}

#[no_mangle]
pub extern "C" fn CreateSymbolicLinkW(
    lpSymlinkFileName: PCWSTR,
    lpTargetFileName: PCWSTR,
    dwFlags: DWORD,
) -> BOOL {
    let _ = (lpSymlinkFileName, lpTargetFileName, dwFlags);
    FALSE
}

// ETW eventing (no-op in this slice; callers check the return code).
#[no_mangle]
pub extern "C" fn EventWriteTransfer(
    RegHandle: u64,
    EventDescriptor: PVOID,
    ActivityId: PVOID,
    RelatedActivityId: PVOID,
    UserDataCount: ULONG,
    UserData: PVOID,
) -> ULONG {
    let _ = (RegHandle, EventDescriptor, ActivityId, RelatedActivityId, UserDataCount, UserData);
    0
}

#[no_mangle]
pub extern "C" fn EventWrite(
    RegHandle: u64,
    EventDescriptor: PVOID,
    UserDataCount: ULONG,
    UserData: PVOID,
) -> ULONG {
    let _ = (RegHandle, EventDescriptor, UserDataCount, UserData);
    0
}

#[no_mangle]
pub extern "C" fn EventRegister(
    ProviderId: PVOID,
    EnableCallback: PVOID,
    CallbackContext: PVOID,
    RegHandle: *mut u64,
) -> ULONG {
    let _ = (ProviderId, EnableCallback, CallbackContext);
    if !RegHandle.is_null() {
        unsafe {
            *RegHandle = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn EventProviderEnabled(
    RegHandle: u64,
    Level: u8,
    Keyword: u64,
) -> BOOLEAN {
    let _ = (RegHandle, Level, Keyword);
    0
}

#[no_mangle]
pub extern "C" fn EventEnabled(
    RegHandle: u64,
    EventDescriptor: PVOID,
) -> BOOLEAN {
    let _ = (RegHandle, EventDescriptor);
    0
}

#[no_mangle]
pub extern "C" fn EventActivityIdControl(
    ControlCode: ULONG,
    ActivityId: PVOID,
) -> ULONG {
    let _ = (ControlCode, ActivityId);
    0
}

#[no_mangle]
pub extern "C" fn EventSetInformation(
    RegHandle: u64,
    InformationClass: ULONG,
    EventInformation: PVOID,
    InformationLength: ULONG,
) -> ULONG {
    let _ = (RegHandle, InformationClass, EventInformation, InformationLength);
    0
}

#[no_mangle]
pub extern "C" fn EventUnregister(RegHandle: u64) -> ULONG {
    let _ = RegHandle;
    0
}

#[no_mangle]
pub extern "C" fn GetTempFileNameW(
    lpPathName: PCWSTR,
    lpPrefixString: PCWSTR,
    uUnique: DWORD,
    lpTempFileName: PWSTR,
) -> DWORD {
    if lpTempFileName.is_null() {
        return 0;
    }
    let unique: u32 = if uUnique == 0 { 0x1234 } else { uUnique };
    let mut n = 0usize;
    unsafe {
        if !lpPathName.is_null() {
            let mut i = 0usize;
            while *lpPathName.add(i) != 0 {
                *lpTempFileName.add(n) = *lpPathName.add(i);
                n += 1;
                i += 1;
            }
        }
        if n > 0 {
            let last = *lpTempFileName.add(n - 1);
            if last != 0x5C {
                *lpTempFileName.add(n) = 0x5C;
                n += 1;
            }
        }
        if !lpPrefixString.is_null() {
            let mut i = 0usize;
            while *lpPrefixString.add(i) != 0 && i < 3 {
                *lpTempFileName.add(n) = *lpPrefixString.add(i);
                n += 1;
                i += 1;
            }
        }
        let hex: &[u16] = &[
            0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
            0x41, 0x42, 0x43, 0x44, 0x45, 0x46,
        ];
        for shift in (0..4).rev() {
            let d = ((unique >> (shift * 4)) & 0xF) as usize;
            *lpTempFileName.add(n) = hex[d];
            n += 1;
        }
        *lpTempFileName.add(n) = 0x2E;
        n += 1;
        *lpTempFileName.add(n) = 0x74;
        n += 1;
        *lpTempFileName.add(n) = 0x6D;
        n += 1;
        *lpTempFileName.add(n) = 0x70;
        n += 1;
        *lpTempFileName.add(n) = 0;
    }
    unique
}

#[no_mangle]
pub extern "C" fn GetTempFileNameA(
    lpPathName: PCSTR,
    lpPrefixString: PCSTR,
    uUnique: DWORD,
    lpTempFileName: PSTR,
) -> DWORD {
    if lpTempFileName.is_null() {
        return 0;
    }
    let unique: u32 = if uUnique == 0 { 0x1234 } else { uUnique };
    let mut n = 0usize;
    unsafe {
        if !lpPathName.is_null() {
            let mut i = 0usize;
            while *lpPathName.add(i) != 0 {
                *lpTempFileName.add(n) = *lpPathName.add(i);
                n += 1;
                i += 1;
            }
        }
        if n > 0 {
            let last = *lpTempFileName.add(n - 1);
            if last != 0x5C {
                *lpTempFileName.add(n) = 0x5C;
                n += 1;
            }
        }
        if !lpPrefixString.is_null() {
            let mut i = 0usize;
            while *lpPrefixString.add(i) != 0 && i < 3 {
                *lpTempFileName.add(n) = *lpPrefixString.add(i);
                n += 1;
                i += 1;
            }
        }
        let hex: &[u8] = b"0123456789ABCDEF";
        for shift in (0..4).rev() {
            let d = ((unique >> (shift * 4)) & 0xF) as usize;
            *lpTempFileName.add(n) = hex[d] as i8;
            n += 1;
        }
        *lpTempFileName.add(n) = b'.' as i8;
        n += 1;
        *lpTempFileName.add(n) = b't' as i8;
        n += 1;
        *lpTempFileName.add(n) = b'm' as i8;
        n += 1;
        *lpTempFileName.add(n) = b'p' as i8;
        n += 1;
        *lpTempFileName.add(n) = 0;
    }
    unique
}

#[no_mangle]
pub extern "C" fn CopyFileExW(
    lpExistingFileName: PCWSTR,
    lpNewFileName: PCWSTR,
    lpProgressRoutine: PVOID,
    lpData: PVOID,
    pbCancel: *mut BOOL,
    dwCopyFlags: DWORD,
) -> BOOL {
    let _ = (lpExistingFileName, lpNewFileName, lpProgressRoutine, lpData, pbCancel, dwCopyFlags);
    FALSE
}

#[no_mangle]
pub extern "C" fn CopyFileExA(
    lpExistingFileName: PCSTR,
    lpNewFileName: PCSTR,
    lpProgressRoutine: PVOID,
    lpData: PVOID,
    pbCancel: *mut BOOL,
    dwCopyFlags: DWORD,
) -> BOOL {
    let _ = (lpExistingFileName, lpNewFileName, lpProgressRoutine, lpData, pbCancel, dwCopyFlags);
    FALSE
}

#[no_mangle]
pub extern "C" fn CopyFileW(
    lpExistingFileName: PCWSTR,
    lpNewFileName: PCWSTR,
    bFailIfExists: BOOL,
) -> BOOL {
    let _ = (lpExistingFileName, lpNewFileName, bFailIfExists);
    FALSE
}

#[no_mangle]
pub extern "C" fn CopyFileA(
    lpExistingFileName: PCSTR,
    lpNewFileName: PCSTR,
    bFailIfExists: BOOL,
) -> BOOL {
    let _ = (lpExistingFileName, lpNewFileName, bFailIfExists);
    FALSE
}

#[no_mangle]
pub extern "C" fn MoveFileW(
    lpExistingFileName: PCWSTR,
    lpNewFileName: PCWSTR,
) -> BOOL {
    let _ = (lpExistingFileName, lpNewFileName);
    FALSE
}

#[no_mangle]
pub extern "C" fn MoveFileA(
    lpExistingFileName: PCSTR,
    lpNewFileName: PCSTR,
) -> BOOL {
    let _ = (lpExistingFileName, lpNewFileName);
    FALSE
}

// SID helpers (minimal; a SID here is just an opaque blob).
static SID_SUB_COUNT: u8 = 0;
static SID_SUB_AUTH: u32 = 0;

#[no_mangle]
pub extern "C" fn GetSidSubAuthorityCount(pSid: PVOID) -> *mut u8 {
    let _ = pSid;
    &raw const SID_SUB_COUNT as *mut u8
}

#[no_mangle]
pub extern "C" fn GetSidSubAuthority(pSid: PVOID, nSubAuthority: DWORD) -> *mut DWORD {
    let _ = (pSid, nSubAuthority);
    &raw const SID_SUB_AUTH as *mut u32
}

#[no_mangle]
pub extern "C" fn GetSidLengthRequired(nSubAuthorityCount: u8) -> DWORD {
    8 + (nSubAuthorityCount as DWORD) * 4
}

#[no_mangle]
pub extern "C" fn IsValidSid(pSid: PVOID) -> BOOL {
    if pSid.is_null() {
        FALSE
    } else {
        TRUE
    }
}

#[no_mangle]
pub extern "C" fn EqualSid(pSid1: PVOID, pSid2: PVOID) -> BOOL {
    if pSid1 == pSid2 {
        TRUE
    } else {
        FALSE
    }
}

#[no_mangle]
pub extern "C" fn CopySid(
    nDestinationSidLength: DWORD,
    pDestinationSid: PVOID,
    pSourceSid: PVOID,
) -> BOOL {
    let _ = (nDestinationSidLength, pDestinationSid, pSourceSid);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetLengthSid(pSid: PVOID) -> DWORD {
    let _ = pSid;
    8
}

#[no_mangle]
pub extern "C" fn GetSidIdentifierAuthority(pSid: PVOID) -> PVOID {
    let _ = pSid;
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn GetFileVersionInfoSizeW(
    lptstrFilename: PCWSTR,
    lpdwHandle: *mut DWORD,
) -> DWORD {
    let _ = (lptstrFilename, lpdwHandle);
    0
}

#[no_mangle]
pub extern "C" fn GetFileVersionInfoSizeA(
    lptstrFilename: PCSTR,
    lpdwHandle: *mut DWORD,
) -> DWORD {
    let _ = (lptstrFilename, lpdwHandle);
    0
}

#[no_mangle]
pub extern "C" fn GetFileVersionInfoW(
    lptstrFilename: PCWSTR,
    dwHandle: DWORD,
    dwLen: DWORD,
    lpData: PVOID,
) -> BOOL {
    let _ = (lptstrFilename, dwHandle, dwLen, lpData);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetFileVersionInfoA(
    lptstrFilename: PCSTR,
    dwHandle: DWORD,
    dwLen: DWORD,
    lpData: PVOID,
) -> BOOL {
    let _ = (lptstrFilename, dwHandle, dwLen, lpData);
    FALSE
}

#[no_mangle]
pub extern "C" fn VerQueryValueW(
    pBlock: PVOID,
    lpSubBlock: PCWSTR,
    lplpBuffer: *mut PVOID,
    puLen: *mut DWORD,
) -> BOOL {
    let _ = (pBlock, lpSubBlock, lplpBuffer, puLen);
    FALSE
}

#[no_mangle]
pub extern "C" fn VerQueryValueA(
    pBlock: PVOID,
    lpSubBlock: PCSTR,
    lplpBuffer: *mut PVOID,
    puLen: *mut DWORD,
) -> BOOL {
    let _ = (pBlock, lpSubBlock, lplpBuffer, puLen);
    FALSE
}

#[no_mangle]
pub extern "C" fn IsWow64Process2(
    hProcess: HANDLE,
    pProcessMachine: *mut WORD,
    pNativeMachine: *mut WORD,
) -> BOOL {
    let _ = hProcess;
    if !pProcessMachine.is_null() {
        unsafe {
            *pProcessMachine = 0x8664;
        }
    }
    if !pNativeMachine.is_null() {
        unsafe {
            *pNativeMachine = 0x8664;
        }
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn IsWow64Process(hProcess: HANDLE, Wow64Process: *mut BOOL) -> BOOL {
    let _ = hProcess;
    if !Wow64Process.is_null() {
        unsafe {
            *Wow64Process = FALSE;
        }
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn IsWow64GuestMachineSupported(
    WowGuestMachine: WORD,
    MachineIsSupported: *mut BOOL,
) -> i32 {
    let _ = WowGuestMachine;
    if !MachineIsSupported.is_null() {
        unsafe {
            *MachineIsSupported = FALSE;
        }
    }
    0
}

// PSAPI (minimal; module enumeration reports no modules).
#[no_mangle]
pub extern "C" fn K32EnumProcessModules(
    hProcess: HANDLE,
    lphModule: *mut HANDLE,
    cb: DWORD,
    lpcbNeeded: *mut DWORD,
) -> BOOL {
    let _ = (hProcess, lphModule, cb);
    if !lpcbNeeded.is_null() {
        unsafe {
            *lpcbNeeded = 0;
        }
    }
    FALSE
}

#[no_mangle]
pub extern "C" fn K32EnumProcessModulesEx(
    hProcess: HANDLE,
    lphModule: *mut HANDLE,
    cb: DWORD,
    lpcbNeeded: *mut DWORD,
    dwFilterFlag: DWORD,
) -> BOOL {
    let _ = dwFilterFlag;
    K32EnumProcessModules(hProcess, lphModule, cb, lpcbNeeded)
}

#[no_mangle]
pub extern "C" fn EnumProcessModules(
    hProcess: HANDLE,
    lphModule: *mut HANDLE,
    cb: DWORD,
    lpcbNeeded: *mut DWORD,
) -> BOOL {
    K32EnumProcessModules(hProcess, lphModule, cb, lpcbNeeded)
}

#[no_mangle]
pub extern "C" fn EnumProcessModulesEx(
    hProcess: HANDLE,
    lphModule: *mut HANDLE,
    cb: DWORD,
    lpcbNeeded: *mut DWORD,
    dwFilterFlag: DWORD,
) -> BOOL {
    K32EnumProcessModulesEx(hProcess, lphModule, cb, lpcbNeeded, dwFilterFlag)
}

#[no_mangle]
pub extern "C" fn K32GetModuleFileNameExW(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpFilename: PWSTR,
    nSize: DWORD,
) -> DWORD {
    let _ = (hProcess, hModule, lpFilename, nSize);
    0
}

#[no_mangle]
pub extern "C" fn K32GetModuleFileNameExA(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpFilename: PSTR,
    nSize: DWORD,
) -> DWORD {
    let _ = (hProcess, hModule, lpFilename, nSize);
    0
}

#[no_mangle]
pub extern "C" fn GetModuleFileNameExW(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpFilename: PWSTR,
    nSize: DWORD,
) -> DWORD {
    K32GetModuleFileNameExW(hProcess, hModule, lpFilename, nSize)
}

#[no_mangle]
pub extern "C" fn GetModuleFileNameExA(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpFilename: PSTR,
    nSize: DWORD,
) -> DWORD {
    K32GetModuleFileNameExA(hProcess, hModule, lpFilename, nSize)
}

#[no_mangle]
pub extern "C" fn K32GetModuleBaseNameW(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpBaseName: PWSTR,
    nSize: DWORD,
) -> DWORD {
    let _ = (hProcess, hModule, lpBaseName, nSize);
    0
}

#[no_mangle]
pub extern "C" fn K32GetModuleBaseNameA(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpBaseName: PSTR,
    nSize: DWORD,
) -> DWORD {
    let _ = (hProcess, hModule, lpBaseName, nSize);
    0
}

#[no_mangle]
pub extern "C" fn GetModuleBaseNameW(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpBaseName: PWSTR,
    nSize: DWORD,
) -> DWORD {
    K32GetModuleBaseNameW(hProcess, hModule, lpBaseName, nSize)
}

#[no_mangle]
pub extern "C" fn GetModuleBaseNameA(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpBaseName: PSTR,
    nSize: DWORD,
) -> DWORD {
    K32GetModuleBaseNameA(hProcess, hModule, lpBaseName, nSize)
}

#[no_mangle]
pub extern "C" fn K32GetModuleInformation(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpmodinfo: PVOID,
    cb: DWORD,
) -> BOOL {
    let _ = (hProcess, hModule, lpmodinfo, cb);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetModuleInformation(
    hProcess: HANDLE,
    hModule: HANDLE,
    lpmodinfo: PVOID,
    cb: DWORD,
) -> BOOL {
    K32GetModuleInformation(hProcess, hModule, lpmodinfo, cb)
}

#[no_mangle]
pub extern "C" fn K32GetProcessMemoryInfo(
    Process: HANDLE,
    ppsmemCounters: PVOID,
    cb: DWORD,
) -> BOOL {
    let _ = (Process, ppsmemCounters, cb);
    FALSE
}

#[no_mangle]
pub extern "C" fn GetProcessMemoryInfo(
    Process: HANDLE,
    ppsmemCounters: PVOID,
    cb: DWORD,
) -> BOOL {
    K32GetProcessMemoryInfo(Process, ppsmemCounters, cb)
}

#[no_mangle]
pub extern "C" fn K32EnumProcesses(
    lpidProcess: *mut DWORD,
    cb: DWORD,
    lpcbNeeded: *mut DWORD,
) -> BOOL {
    let _ = (lpidProcess, cb);
    if !lpcbNeeded.is_null() {
        unsafe {
            *lpcbNeeded = 0;
        }
    }
    FALSE
}

#[no_mangle]
pub extern "C" fn EnumProcesses(
    lpidProcess: *mut DWORD,
    cb: DWORD,
    lpcbNeeded: *mut DWORD,
) -> BOOL {
    K32EnumProcesses(lpidProcess, cb, lpcbNeeded)
}

// WER (no-op; error reporting is disabled in this slice).
#[no_mangle]
pub extern "C" fn WerRegisterMemoryBlock(pvAddress: PVOID, dwSize: DWORD) -> i32 {
    let _ = (pvAddress, dwSize);
    0
}

#[no_mangle]
pub extern "C" fn WerUnregisterMemoryBlock(pvAddress: PVOID) -> i32 {
    let _ = pvAddress;
    0
}

#[no_mangle]
pub extern "C" fn WerRegisterFile(
    pwzFile: PCWSTR,
    regFileType: DWORD,
    dwFlags: DWORD,
) -> i32 {
    let _ = (pwzFile, regFileType, dwFlags);
    0
}

#[no_mangle]
pub extern "C" fn WerUnregisterFile(pwzFilePath: PCWSTR) -> i32 {
    let _ = pwzFilePath;
    0
}

#[no_mangle]
pub extern "C" fn WerRegisterRuntimeExceptionModule(
    pwzPublisher: PCWSTR,
    pfn: PVOID,
    pvParameter: PVOID,
) -> i32 {
    let _ = (pwzPublisher, pfn, pvParameter);
    0
}

#[no_mangle]
pub extern "C" fn WerUnregisterRuntimeExceptionModule(
    pwzPublisher: PCWSTR,
    pvParameter: PVOID,
) -> i32 {
    let _ = (pwzPublisher, pvParameter);
    0
}

#[no_mangle]
pub extern "C" fn WerReportException(
    pExceptionPointers: PVOID,
    pReportInformation: PVOID,
    dwFlags: DWORD,
    pResult: *mut u32,
) -> i32 {
    let _ = (pExceptionPointers, pReportInformation, dwFlags);
    if !pResult.is_null() {
        unsafe {
            *pResult = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn WerReportError(
    pErrorInformation: PVOID,
    dwFlags: DWORD,
    pResult: *mut u32,
) -> i32 {
    let _ = (pErrorInformation, dwFlags);
    if !pResult.is_null() {
        unsafe {
            *pResult = 0;
        }
    }
    0
}

// Token membership (no real tokens in this slice; report not-a-member).
#[no_mangle]
pub extern "C" fn CheckTokenMembership(
    TokenHandle: HANDLE,
    SidToCheck: PVOID,
    IsMember: *mut BOOL,
) -> BOOL {
    let _ = (TokenHandle, SidToCheck);
    if !IsMember.is_null() {
        unsafe {
            *IsMember = FALSE;
        }
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn CheckTokenMembershipEx(
    TokenHandle: HANDLE,
    SidToCheck: PVOID,
    Flags: DWORD,
    IsMember: *mut BOOL,
) -> BOOL {
    let _ = Flags;
    CheckTokenMembership(TokenHandle, SidToCheck, IsMember)
}

#[no_mangle]
pub extern "C" fn GetTokenInformation(
    TokenHandle: HANDLE,
    TokenInformationClass: DWORD,
    TokenInformation: PVOID,
    TokenInformationLength: DWORD,
    ReturnLength: *mut DWORD,
) -> BOOL {
    let _ = (TokenHandle, TokenInformationClass, TokenInformation, TokenInformationLength, ReturnLength);
    set_last_error(0x57);
    FALSE
}

#[no_mangle]
pub extern "C" fn OpenProcessToken(
    ProcessHandle: HANDLE,
    DesiredAccess: DWORD,
    TokenHandle: *mut HANDLE,
) -> BOOL {
    let _ = (ProcessHandle, DesiredAccess);
    if !TokenHandle.is_null() {
        unsafe {
            *TokenHandle = core::ptr::null_mut();
        }
    }
    set_last_error(0x57);
    FALSE
}

#[no_mangle]
pub extern "C" fn OpenThreadToken(
    ThreadHandle: HANDLE,
    DesiredAccess: DWORD,
    OpenAsSelf: BOOL,
    TokenHandle: *mut HANDLE,
) -> BOOL {
    let _ = (ThreadHandle, DesiredAccess, OpenAsSelf);
    if !TokenHandle.is_null() {
        unsafe {
            *TokenHandle = core::ptr::null_mut();
        }
    }
    set_last_error(0x57);
    FALSE
}

#[no_mangle]
pub extern "C" fn DuplicateToken(
    ExistingTokenHandle: HANDLE,
    ImpersonationLevel: DWORD,
    DuplicateTokenHandle: *mut HANDLE,
) -> BOOL {
    let _ = (ExistingTokenHandle, ImpersonationLevel);
    if !DuplicateTokenHandle.is_null() {
        unsafe {
            *DuplicateTokenHandle = core::ptr::null_mut();
        }
    }
    set_last_error(0x57);
    FALSE
}

#[no_mangle]
pub extern "C" fn DuplicateTokenEx(
    hExistingToken: HANDLE,
    dwDesiredAccess: DWORD,
    lpTokenAttributes: PVOID,
    ImpersonationLevel: DWORD,
    TokenType: DWORD,
    phNewToken: *mut HANDLE,
) -> BOOL {
    let _ = (hExistingToken, dwDesiredAccess, lpTokenAttributes, ImpersonationLevel, TokenType);
    if !phNewToken.is_null() {
        unsafe {
            *phNewToken = core::ptr::null_mut();
        }
    }
    set_last_error(0x57);
    FALSE
}

// NLS cache (static; no locale changes in this slice).
#[no_mangle]
pub extern "C" fn NlsGetCacheUpdateCount() -> ULONG {
    0
}

#[no_mangle]
pub extern "C" fn NlsUpdateSystemLocale(
    Locale: DWORD,
    Flags: DWORD,
) -> BOOL {
    let _ = (Locale, Flags);
    TRUE
}

#[no_mangle]
pub extern "C" fn NlsUpdateLocale(
    Locale: DWORD,
    Flags: DWORD,
) -> BOOL {
    let _ = (Locale, Flags);
    TRUE
}

// ---- Slice-1 completion: stub exports so genuine ucrtbase.dll can load ----
// ucrtbase (pulled in by our ntdll/kernel32 CRT imports) needs these core
// functions from kernelbase via ApiSet. They only need to RESOLVE --
// ucrtbase never calls them on our DLLs' code paths (our heap/console
// functions are the ones actually used and are real). Each returns 0.
macro_rules! stub0 {
    ($($name:ident),* $(,)?) => {
        $(
            #[no_mangle]
            pub extern "C" fn $name() -> u64 { 0 }
        )*
    };
}


// ---- Fiber Local Storage (FLS) ----
// msvcrt's DllMain calls FlsAlloc and treats a 0 return as failure
// (je to the fail path), so the stub0 version (return 0) made msvcrt
// DllMain return FALSE. Real FLS: slots are process-wide indices,
// values are per-thread (fiber). This crate is no_std, so values live
// in a global array (correct while single-threaded; the DllMain path
// is single-threaded). Slot allocation starts at 1: slot 0 is
// reserved by the CRT in practice and msvcrt rejects a 0 return.
static FLS_NEXT_SLOT: core::sync::atomic::AtomicU32 =
    core::sync::atomic::AtomicU32::new(1);
static FLS_VALUES: [core::sync::atomic::AtomicUsize; 128] =
    [const { core::sync::atomic::AtomicUsize::new(0) }; 128];

#[no_mangle]
pub extern "C" fn FlsAlloc(_lpCallback: PVOID) -> DWORD {
    let idx = FLS_NEXT_SLOT.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    if idx >= 128 {
        0xFFFFFFFF // FLS_OUT_OF_INDEXES
    } else {
        idx
    }
}

#[no_mangle]
pub extern "C" fn FlsFree(dwFlsIndex: DWORD) -> BOOL {
    if dwFlsIndex >= 128 {
        return FALSE;
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn FlsGetValue(dwFlsIndex: DWORD) -> PVOID {
    if dwFlsIndex >= 128 {
        return core::ptr::null_mut();
    }
    FLS_VALUES[dwFlsIndex as usize].load(core::sync::atomic::Ordering::SeqCst) as PVOID
}

#[no_mangle]
pub extern "C" fn FlsSetValue(dwFlsIndex: DWORD, lpFlsData: PVOID) -> BOOL {
    if dwFlsIndex >= 128 {
        return FALSE;
    }
    FLS_VALUES[dwFlsIndex as usize]
        .store(lpFlsData as usize, core::sync::atomic::Ordering::SeqCst);
    TRUE
}

stub0!(
    Beep, CompareStringW, CreateDirectoryW, CreatePipe, CreateProcessW,
    CreateThread, DeleteFileW, DuplicateHandle, EncodePointer,
    EnumSystemLocalesW, ExitThread, FileTimeToSystemTime, 
    FindFirstFileExW,  FlushFileBuffers,
    FreeLibraryAndExitThread, GetConsoleCP, GetConsoleMode,
    GetConsoleOutputCP, GetCPInfo, GetDateFormatW,
    GetDiskFreeSpaceW, GetDriveTypeW, GetExitCodeProcess,
    GetFileAttributesExW, GetFileInformationByHandle, GetFileSizeEx,
    GetLocaleInfoW, GetLogicalDrives,
    GetNumberOfConsoleInputEvents, GetStringTypeW, GetSystemInfo,
    GetTempPathW, GetTimeFormatW, GetTimeZoneInformation,
    GetUserDefaultLCID, HeapCompact, HeapQueryInformation, HeapValidate,
    HeapWalk, InterlockedFlushSList, InterlockedPushEntrySList,
    IsProcessorFeaturePresent, IsValidCodePage, IsValidLocale,
    LCMapStringW, LockFileEx, MoveFileExW, OutputDebugStringW,
    PeekConsoleInputA, PeekNamedPipe, QueryPerformanceCounter,
    QueryPerformanceFrequency, RaiseException, ReadConsoleInputW,
    RaiseFailFastException,
    SetHandleInformation,
    InterlockedPopEntrySList, QueryDepthSList, CancelIoEx, FormatMessageA,
    MapViewOfFileEx, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
    GetNamedPipeClientComputerNameW, ImpersonateNamedPipeClient, SetNamedPipeHandleState,
    TransactNamedPipe, WaitNamedPipeW, GetThreadId, QueueUserAPC, SetThreadToken,
    RegGetValueA, SetCriticalSectionSpinCount, WaitOnAddress, WakeByAddressAll,
    GetComputerNameExW, GlobalMemoryStatusEx, CancelThreadpoolIo, CloseThreadpool,
    CloseThreadpoolIo, CreateThreadpool, CreateThreadpoolIo, IsThreadpoolTimerSet,
    StartThreadpoolIo, TrySubmitThreadpoolCallback, WaitForThreadpoolIoCallbacks,
    WaitForThreadpoolWorkCallbacks, CreateTimerQueueTimer, DeleteTimerQueueTimer,
    IsThreadAFiber, GetFinalPathNameByHandleW, GetFileInformationByHandleEx,
    OpenFileMappingW, PathCchRemoveFileSpec, PssCaptureSnapshot, PssDuplicateSnapshot,
    PssFreeSnapshot, PssQuerySnapshot, GetProcessId, GetThreadPriority, OpenProcess,
    QuirkIsEnabled, QuirkIsEnabledForProcess, QueryUnbiasedInterruptTime, RegDeleteTreeW,
    RegLoadAppKeyW, RegLoadMUIStringW, RegNotifyChangeKeyValue, RegOpenCurrentUser,
    RegOpenUserClassesRoot, RegSaveKeyExW, RegSetKeySecurity, PathFindFileNameA,
    ActivateActCtx, AddRefActCtx, CreateActCtxW, DeactivateActCtx, FindActCtxSectionGuid,
    FindActCtxSectionStringW, GetCurrentActCtx, ReleaseActCtx, CreateWaitableTimerExW,
    OpenEventA, SetWaitableTimerEx, SleepEx, WaitForMultipleObjectsEx,
    WakeByAddressSingle, CloseThreadpoolWait, CreateThreadpoolWait,
    SetEventWhenCallbackReturns, SetThreadpoolWait, WaitForThreadpoolWaitCallbacks,
    GetSystemWow64Directory2W, Wow64SetThreadDefaultGuestMachine,
    AccessCheck, AccessCheckAndAuditAlarmW, AccessCheckByType, AccessCheckByTypeAndAuditAlarmW,
    AccessCheckByTypeResultList, AccessCheckByTypeResultListAndAuditAlarmByHandleW,
    AccessCheckByTypeResultListAndAuditAlarmW, AddAccessAllowedAce, AddAccessAllowedAceEx,
    AddAccessAllowedObjectAce, AddAccessDeniedAce, AddAccessDeniedAceEx, AddAccessDeniedObjectAce,
    AddAce, AddAuditAccessAce, AddAuditAccessAceEx, AddAuditAccessObjectAce,
    AddResourceAttributeAce, AddScopedPolicyIDAce, AdjustTokenGroups, AdjustTokenPrivileges,
    AllocateAndInitializeSid, AllocateLocallyUniqueId, AreAllAccessesGranted, AreAnyAccessesGranted,
    CheckTokenCapability, ConvertToAutoInheritPrivateObjectSecurity, CreatePrivateObjectSecurity,
    CreatePrivateObjectSecurityEx, CreatePrivateObjectSecurityWithMultipleInheritance,
    CreateRestrictedToken, DeleteAce, DestroyPrivateObjectSecurity,
    EqualDomainSid, EqualPrefixSid, FindFirstFreeAce, FreeSid, GetAce, GetAclInformation,
    GetAppContainerAce, GetCachedSigningLevel, GetFileSecurityW, GetKernelObjectSecurity,
    GetPrivateObjectSecurity, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
    GetSecurityDescriptorGroup, GetSecurityDescriptorLength, GetSecurityDescriptorOwner,
    GetSecurityDescriptorRMControl, GetSecurityDescriptorSacl, GetWindowsAccountDomainSid,
    ImpersonateAnonymousToken, ImpersonateLoggedOnUser, ImpersonateSelf, InitializeAcl,
    InitializeSecurityDescriptor, InitializeSid, IsTokenRestricted, IsValidAcl,
    IsValidSecurityDescriptor, IsWellKnownSid, MakeAbsoluteSD, MakeSelfRelativeSD,
    MapGenericMask, ObjectCloseAuditAlarmW, ObjectDeleteAuditAlarmW, ObjectOpenAuditAlarmW,
    ObjectPrivilegeAuditAlarmW, PrivilegeCheck, PrivilegedServiceAuditAlarmW,
    QuerySecurityAccessMask, RevertToSelf, SetAclInformation, SetCachedSigningLevel,
    SetFileSecurityW, SetKernelObjectSecurity, SetPrivateObjectSecurity,
    SetPrivateObjectSecurityEx, SetSecurityAccessMask, SetSecurityDescriptorControl,
    SetSecurityDescriptorDacl, SetSecurityDescriptorGroup, SetSecurityDescriptorOwner,
    SetSecurityDescriptorRMControl, SetSecurityDescriptorSacl, SetTokenInformation,
    RegCopyTreeW, RegDeleteKeyValueA, RegDeleteKeyValueW, RegDeleteTreeA,
    RegDeleteValueA, RegDeleteValueW, RegDisablePredefinedCacheEx, RegFlushKey,
    RegGetKeySecurity, RegLoadAppKeyA, RegLoadKeyA, RegLoadKeyW, RegLoadMUIStringA,
    RegQueryMultipleValuesA, RegQueryMultipleValuesW, RegRestoreKeyA, RegRestoreKeyW,
    RegSaveKeyExA, RegSetKeyValueA, RegSetKeyValueW, RegUnLoadKeyA, RegUnLoadKeyW,
    AreThereVisibleLogoffScriptsInternal, AreThereVisibleShutdownScriptsInternal,
    EnterCriticalPolicySectionInternal, ForceSyncFgPolicyInternal,
    FormatApplicationUserModelId, FreeGPOListInternalA, FreeGPOListInternalW,
    GenerateGPNotificationInternal, GetAppliedGPOListInternalA,
    GetAppliedGPOListInternalW, GetFileVersionInfoByHandle, GetFileVersionInfoExA,
    GetFileVersionInfoExW, GetFileVersionInfoSizeExA, GetFileVersionInfoSizeExW,
    GetGPOListInternalA, GetGPOListInternalW, GetNextFgPolicyRefreshInfoInternal,
    GetPreviousFgPolicyRefreshInfoInternal, GetProcessIoCounters,
    HasPolicyForegroundProcessingCompletedInternal, LeaveCriticalPolicySectionInternal,
    OOBEComplete, PackageFamilyNameFromFullName, PathCchAddBackslashEx,
    PathCchRemoveBackslash, QISearch, RefreshPolicyExInternal, RefreshPolicyInternal,
    RegisterGPNotificationInternal, RsopLoggingEnabledInternal, StrChrW, StrCmpICW,
    StrCmpNICW, StrCmpNIW, StrDupA, StrDupW, StrToIntW, UnregisterGPNotificationInternal,
    VerFindFileA, VerFindFileW, WaitForMachinePolicyForegroundProcessingInternal,
    WaitForUserPolicyForegroundProcessingInternal,
    CallbackMayRunLong, CompareStringA, DisassociateCurrentThreadFromCallback, GetCurrencyFormatW,
    GetNumberFormatW, GetOsSafeBootMode, GetSystemDirectoryA, GetUserGeoID,
    InitOnceInitialize, LCIDToLocaleName, LoadStringA, PathCombineW,
    PathGetDriveNumberW, PathIsRelativeW, PathIsUNCW, PathRemoveFileSpecW,
    PathUnExpandEnvStringsA, PathUnExpandEnvStringsW, PsmGetApplicationNameFromKey, PsmGetPackageFullNameFromKey,
    PsmIsDynamicKey, PsmIsValidKey, SHLoadIndirectString, SleepConditionVariableCS,
    WerGetFlags, __isascii, _vsnprintf_s, exit,
    hgets, lstrcmpiA, sprintf_s, strcmp,
    strncpy_s, strtoul, towupper,
    AreFileApisANSI, CLOSE_LOCAL_HANDLE_INTERNAL, CreateProcessAsUserA, DisablePredefinedHandleTableInternal,
    FindPackagesByPackageFamily, GetApplicationUserModelId, GetCurrentApplicationUserModelId, GetCurrentPackageFamilyName,
    GetCurrentPackageInfo3, GetPackageFullName, GetStagedPackagePathByFullName, GetStagedPackagePathByFullName2,
    GetSystemDefaultUILanguage, GetSystemMetadataPathForPackage, IsDeveloperModeEnabled, MapPredefinedHandleInternal,
    OpenPackageInfoByFullNameForMachine, OpenPackageInfoByFullNameForUser, PackageIdFromFullName, ParseApplicationUserModelId,
    RegCreateKeyExInternalA, RegCreateKeyExInternalW, RegDeleteKeyExInternalA, RegDeleteKeyExInternalW,
    RegKrnGetClassesEnumTableAddressInternal, RegKrnGetHKEY_ClassesRootAddress, RegKrnGetTermsrvRegistryExtensionFlags, RegOpenKeyExInternalA,
    RegOpenKeyExInternalW, RemapPredefinedHandleInternal, VerifyPackageFullName, lstrcmpW,
    AddConsoleAliasA, AddConsoleAliasW, AddSIDToBoundaryDescriptor, AllocConsole,
    AllocateUserPhysicalPages, AllocateUserPhysicalPagesNuma, AttachConsole, BaseCheckAppcompatCache,
    BaseCheckAppcompatCacheEx, BaseCleanupAppcompatCacheSupport, BaseDumpAppcompatCache, BaseFlushAppcompatCache,
    BaseFreeAppCompatDataForProcess, BaseInitAppcompatCacheSupport, BaseReadAppCompatDataForProcess, BaseUpdateAppcompatCache,
    CallNamedPipeW, CancelIo, CancelSynchronousIo, CancelWaitableTimer,
    ChangeTimerQueueTimer, CheckRemoteDebuggerPresent, ClearCommBreak, ClearCommError,
    ClosePrivateNamespace, ClosePseudoConsole, CompareFileTime, ContinueDebugEvent,
    ConvertFiberToThread, ConvertThreadToFiber, ConvertThreadToFiberEx, CopyContext,
    CreateBoundaryDescriptorW, CreateConsoleScreenBuffer, CreateDirectoryExW, CreateEventExA,
    CreateFiber, CreateFiberEx, CreateFile2, CreateFileMappingNumaW,
    CreateHardLinkA, CreateIoCompletionPort, CreateMemoryResourceNotification, CreateMutexExA,
    CreatePrivateNamespaceW, CreateProcessAsUserW, CreatePseudoConsole, CreateRemoteThread,
    CreateRemoteThreadEx, CreateSemaphoreW, CreateTimerQueue, DebugActiveProcess,
    DebugActiveProcessStop, DefineDosDeviceW, DeleteBoundaryDescriptor, DeleteFiber,
    DeleteProcThreadAttributeList, DeleteSynchronizationBarrier, DeleteTimerQueueEx, DeleteVolumeMountPointW,
    DeviceIoControl, DnsHostnameToComputerNameExW, EnterSynchronizationBarrier, EnumCalendarInfoExEx,
    EnumCalendarInfoExW, EnumCalendarInfoW, EnumDateFormatsExEx, EnumDateFormatsExW,
    EnumDateFormatsW, EnumDynamicTimeZoneInformation, EnumResourceLanguagesExA, EnumResourceLanguagesExW,
    EnumResourceNamesExA, EnumResourceNamesW, EnumResourceTypesExA, EnumResourceTypesExW,
    EnumSystemCodePagesW, EnumSystemFirmwareTables, EnumTimeFormatsEx, EnumTimeFormatsW,
    EscapeCommFunction, EventWriteEx, ExpandEnvironmentStringsA, ExpungeConsoleCommandHistoryA,
    ExpungeConsoleCommandHistoryW, FillConsoleOutputAttribute, FillConsoleOutputCharacterA, FillConsoleOutputCharacterW,
    FindCloseChangeNotification, FindFirstChangeNotificationA, FindFirstChangeNotificationW, FindFirstFileExA,
    FindFirstFileNameW, FindFirstStreamW, FindFirstVolumeW, FindNLSStringEx,
    FindNextChangeNotification, FindNextFileNameW, FindNextVolumeW,
    FindStringOrdinal, FindVolumeClose, FlushConsoleInputBuffer, FlushInstructionCache,
    FlushViewOfFile, FreeConsole, FreeEnvironmentStringsA,
    FreeUserPhysicalPages, GenerateConsoleCtrlEvent, GetAppContainerNamedObjectPath, GetApplicationRecoveryCallback,
    GetApplicationRestartSettings, GetCPInfoExW, GetCalendarInfoEx, GetCalendarInfoW,
    GetCommConfig, GetCommMask, GetCommModemStatus, GetCommProperties,
    GetCommState, GetCommTimeouts, GetCompressedFileSizeA, GetCompressedFileSizeW,
    GetComputerNameExA, GetConsoleAliasA, GetConsoleAliasExesA, GetConsoleAliasExesLengthA,
    GetConsoleAliasExesLengthW, GetConsoleAliasExesW, GetConsoleAliasW, GetConsoleAliasesA,
    GetConsoleAliasesLengthA, GetConsoleAliasesLengthW, GetConsoleAliasesW, GetConsoleCommandHistoryA,
    GetConsoleCommandHistoryLengthA, GetConsoleCommandHistoryLengthW, GetConsoleCommandHistoryW, GetConsoleCursorInfo,
    GetConsoleDisplayMode, GetConsoleFontSize, GetConsoleHistoryInfo, GetConsoleOriginalTitleA,
    GetConsoleOriginalTitleW, GetConsoleProcessList, GetConsoleScreenBufferInfo, GetConsoleScreenBufferInfoEx,
    GetConsoleSelectionInfo, GetConsoleTitleA, GetConsoleTitleW, GetConsoleWindow,
    GetCurrencyFormatEx, GetCurrentConsoleFont, GetCurrentConsoleFontEx, GetDateFormatEx,
    GetDiskFreeSpaceA, GetDiskFreeSpaceExA, GetDurationFormatEx, GetDynamicTimeZoneInformation,
    GetDynamicTimeZoneInformationEffectiveYears, GetEnabledXStateFeatures, GetEnvironmentStrings, GetEnvironmentVariableA,
    GetErrorMode, GetFileAttributesExA, GetFileMUIInfo, GetFileMUIPath,
    GetFileTime, GetFinalPathNameByHandleA, GetHandleInformation, GetLargePageMinimum,
    GetLargestConsoleWindowSize, GetLogicalDriveStringsW, GetLogicalProcessorInformation, GetLogicalProcessorInformationEx,
    GetMemoryErrorHandlingCapabilities, GetNLSVersion, GetNLSVersionEx, GetNamedPipeHandleStateW,
    GetNumaHighestNodeNumber, GetNumaNodeProcessorMaskEx, GetNumaProximityNodeEx, GetNumberFormatEx,
    GetNumberOfConsoleMouseButtons, GetOverlappedResult, GetPhysicallyInstalledSystemMemory, GetPriorityClass,
    GetProcessGroupAffinity, GetProcessHandleCount, GetProcessHeaps, GetProcessIdOfThread,
    GetProcessInformation, GetProcessPreferredUILanguages, GetProcessPriorityBoost, GetProcessShutdownParameters,
    GetProcessTimes, GetProcessVersion, GetProcessWorkingSetSizeEx, GetProductInfo,
    GetQueuedCompletionStatus, GetQueuedCompletionStatusEx, GetShortPathNameW, GetStringScripts,
    GetStringTypeExW, GetSystemDefaultLCID, GetSystemFileCacheSize, GetSystemFirmwareTable,
    GetSystemPreferredUILanguages, GetSystemTimeAdjustment, GetSystemTimes, GetSystemWow64DirectoryA,
    GetSystemWow64DirectoryW, GetTempPathA, GetThreadContext, GetThreadErrorMode,
    GetThreadGroupAffinity, GetThreadIOPendingFlag, GetThreadIdealProcessorEx, GetThreadInformation,
    GetThreadPreferredUILanguages, GetThreadPriorityBoost, GetThreadTimes, GetThreadUILanguage,
    GetTimeFormatEx, GetTimeZoneInformationForYear, GetUILanguageInfo, GetUserDefaultLangID,
    GetUserPreferredUILanguages, GetVersion, GetVersionExA, GetVolumeInformationA,
    GetVolumeInformationByHandleW, GetVolumeInformationW, GetVolumePathNameW, GetVolumePathNamesForVolumeNameW,
    GetWindowsDirectoryA, GetWriteWatch, GetXStateFeaturesMask, HeapLock,
    HeapUnlock, IdnToAscii, IdnToNameprepUnicode, IdnToUnicode,
    InitializeContext, InitializeContext2, InitializeProcThreadAttributeList, InitializeSynchronizationBarrier,
    IsNLSDefinedString, IsNormalizedString, IsProcessInJob, IsValidLanguageGroup,
    IsValidLocaleName, IsValidNLSVersion, K32EmptyWorkingSet, K32EnumDeviceDrivers,
    K32EnumPageFilesA, K32EnumPageFilesW, K32GetDeviceDriverBaseNameA, K32GetDeviceDriverBaseNameW,
    K32GetDeviceDriverFileNameA, K32GetDeviceDriverFileNameW, K32GetMappedFileNameA, K32GetMappedFileNameW,
    K32GetPerformanceInfo, K32GetProcessImageFileNameA, K32GetProcessImageFileNameW, K32GetWsChanges,
    K32GetWsChangesEx, K32InitializeProcessForWsWatch, K32QueryWorkingSet, K32QueryWorkingSetEx,
    LCMapStringA, LoadPackagedLibrary, LocaleNameToLCID,
    LocateXStateFeature, MakeAbsoluteSD2, MapUserPhysicalPages, MoveFileWithProgressW,
    NeedCurrentDirectoryForExePathA, NeedCurrentDirectoryForExePathW, NlsCheckPolicy, NormalizeString,
    OpenFileById, OpenMutexW, OpenPrivateNamespaceW, OpenThread,
    OpenWaitableTimerW, PathFileExistsW,
    PcwAddQueryItem, PcwCollectData, PcwCreateNotifier,
    PcwCreateQuery, PcwEnumerateInstances, PcwRemoveQueryItem, PcwSendNotification,
    PcwSendStatelessNotification, PcwSetQueryItemUserData, PeekConsoleInputW, PostQueuedCompletionStatus,
    PsmGetKeyFromToken, PssWalkMarkerCreate, PssWalkMarkerFree, PssWalkMarkerGetPosition,
    PssWalkMarkerSeekToBeginning, PssWalkMarkerSetPosition, PssWalkSnapshot, PurgeComm,
    QueryActCtxW, QueryDosDeviceW, QueryFullProcessImageNameA, QueryFullProcessImageNameW,
    QueryIdleProcessorCycleTime, QueryIdleProcessorCycleTimeEx, QueryMemoryResourceNotification, QueryProcessAffinityUpdateMode,
    QueryProcessCycleTime, QueryThreadCycleTime, QueueUserWorkItem, ReOpenFile,
    ReadConsoleA, ReadConsoleOutputA, ReadConsoleOutputAttribute, ReadConsoleOutputCharacterA,
    ReadConsoleOutputCharacterW, ReadConsoleOutputW, ReadDirectoryChangesExW, ReadDirectoryChangesW,
    ReadFileEx, ReadFileScatter, ReadProcessMemory, RegisterBadMemoryNotification,
    RegisterWaitForSingleObjectEx, ReplaceFileW, ResetWriteWatch, ResizePseudoConsole,
    ResolveLocaleName, ScrollConsoleScreenBufferA, ScrollConsoleScreenBufferW, SearchPathA,
    SetCalendarInfoW, SetCommBreak, SetCommConfig, SetCommMask,
    SetCommState, SetCommTimeouts, SetComputerNameA, SetComputerNameEx2W,
    SetComputerNameExA, SetComputerNameExW, SetComputerNameW, SetConsoleActiveScreenBuffer,
    SetConsoleCP, SetConsoleCursorInfo, SetConsoleCursorPosition, SetConsoleDisplayMode,
    SetConsoleHistoryInfo, SetConsoleNumberOfCommandsA, SetConsoleNumberOfCommandsW, SetConsoleOutputCP,
    SetConsoleScreenBufferInfoEx, SetConsoleScreenBufferSize, SetConsoleTextAttribute, SetConsoleTitleA,
    SetConsoleTitleW, SetConsoleWindowInfo, SetCurrentConsoleFontEx, SetDynamicTimeZoneInformation,
    SetEnvironmentStringsW, SetFileIoOverlappedRange, SetFileValidData, SetLocaleInfoW,
    SetPriorityClass, SetProcessAffinityUpdateMode, SetProcessInformation, SetProcessMitigationPolicy,
    SetProcessPreferredUILanguages, SetProcessPriorityBoost, SetProcessShutdownParameters, SetProcessWorkingSetSizeEx,
    SetStdHandleEx, SetSystemFileCacheSize, SetSystemTime, SetThreadContext,
    SetThreadErrorMode, SetThreadGroupAffinity, SetThreadIdealProcessor, SetThreadIdealProcessorEx,
    SetThreadInformation, SetThreadLocale, SetThreadPreferredUILanguages, SetThreadPriority,
    SetThreadPriorityBoost, SetThreadUILanguage, SetTimeZoneInformation, SetWaitableTimer,
    SetXStateFeaturesMask, SetupComm, SignalObjectAndWait, SuspendThread,
    SwitchToFiber, TerminateThread, TransmitCommChar, UnregisterApplicationRestart,
    UnregisterBadMemoryNotification, UnregisterWaitEx, UpdateProcThreadAttribute, VerLanguageNameA,
    VerLanguageNameW, VerifyScripts, VirtualAllocEx, VirtualAllocExNuma,
    VirtualFreeEx, VirtualLock, VirtualProtectEx, VirtualQueryEx,
    WaitCommEvent, WaitForDebugEvent, WerRegisterAdditionalProcess, WerRegisterAppLocalDump,
    WerRegisterCustomMetadata, WerRegisterExcludedMemoryBlock, WerUnregisterAdditionalProcess, WerUnregisterAppLocalDump,
    WerUnregisterCustomMetadata, WerUnregisterExcludedMemoryBlock, Wow64DisableWow64FsRedirection, Wow64GetThreadContext,
    Wow64RevertWow64FsRedirection, Wow64SetThreadContext, Wow64SuspendThread, WriteConsoleA,
    WriteConsoleInputA, WriteConsoleInputW, WriteConsoleOutputA, WriteConsoleOutputAttribute,
    WriteConsoleOutputCharacterA, WriteConsoleOutputCharacterW, WriteConsoleOutputW, WriteFileEx,
    WriteFileGather, WriteProcessMemory, ZombifyActCtx, __dllonexit3,
    _errno, _initterm, _initterm_e, _onexit,
    _purecall, _ultow, _vsnwprintf_s, _wcstoi64,
    _wcstoui64, iswctype, qsort_s, strstr,
    towlower,
    ReadConsoleW, RemoveDirectoryW, ResumeThread, SetConsoleCtrlHandler,
    SetConsoleMode, SetCurrentDirectoryW, SetEndOfFile,
    SetEnvironmentVariableW, SetErrorMode, SetFileAttributesW,
    SetFilePointerEx, SetFileTime, SetLocalTime, SetStdHandle,
    SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TzSpecificLocalTimeToSystemTime, UnhandledExceptionFilter,
    UnlockFileEx, WriteConsoleW,
    __C_specific_handler, __CxxFrameHandler3, _CxxThrowException,
    DebugBreak, DelayLoadFailureHook, ResolveDelayLoadedAPI,
    GetProcessMitigationPolicy, RegisterApplicationRestart,
    ReadConsoleInputA, GetDateFormatA, GetTimeFormatA, OutputDebugStringA,
    
    CreateDirectoryA, DeleteFileA, FileTimeToLocalFileTime,
    FindFirstFileA, FindNextFileA, GetDriveTypeA, GetFileAttributesA,
    GetFullPathNameA, LocalFileTimeToFileTime, LockFile,
    RemoveDirectoryA, SetFileAttributesA, SetFileInformationByHandle,
    SetFilePointer, UnlockFile,
    EnumSystemLocalesA, GetLocaleInfoA,
    GetCurrentDirectoryA, SetCurrentDirectoryA, SetEnvironmentVariableA,
    CreateProcessA, SetThreadStackGuarantee,
);
