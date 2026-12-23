//! SUD arming + NT syscall dispatcher for the orakernel.
//!
//! Architecture (decided): nanokrnl runs as a userspace process on CachyOS.
//! SUD (`prctl(PR_SET_SYSCALL_USER_DISPATCH)`) intercepts syscalls from the
//! Windows userspace range; the SIGSYS handler translates NT syscalls to
//! Linux syscalls in userspace. Trusted range = native code (main binary,
//! libc, ld). Blocked range = Windows/NT code (the stub page in tests,
//! genuine Windows DLLs in production).
//!
//! No external crates. Raw libc externs only, so the crate builds offline.
//!
//! NT syscall ABI (x86-64): the ntdll stub moves RCX -> R10, then `syscall`.
//! At the SIGSYS handler, RAX = syscall number, R10 = arg1, RDX = arg2,
//! R8 = arg3, R9 = arg4. The handler writes the NTSTATUS into RAX of the
//! ucontext; execution resumes after the `syscall` instruction.

use std::cell::Cell;
use std::os::raw::{c_int, c_long, c_ulong, c_void};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};

// ---------------------------------------------------------------- constants

pub const PR_SET_SYSCALL_USER_DISPATCH: c_int = 59;
pub const PR_SYS_DISPATCH_OFF: c_ulong = 0;
/// Newer name for PR_SYS_DISPATCH_ON (value 1). This machine's system header
/// only defines PR_SYS_DISPATCH_ON; EXCLUSIVE_ON is the same value 1.
pub const PR_SYS_DISPATCH_EXCLUSIVE_ON: c_ulong = 1;
/// INCLUSIVE_ON (value 2): only syscalls from within [offset, offset+length)
/// are dispatched (per selector); everything outside executes directly.
/// This is the production polarity: the blocked range is the Windows code
/// region (MBs), native code is trusted by default.
pub const PR_SYS_DISPATCH_INCLUSIVE_ON: c_ulong = 2;

pub const SYSCALL_DISPATCH_FILTER_ALLOW: u8 = 0;
pub const SYSCALL_DISPATCH_FILTER_BLOCK: u8 = 1;

pub const SIGSYS: c_int = 31;
pub const SA_SIGINFO: c_int = 0x0000_0004;

pub const CLOCK_REALTIME: c_int = 0;

// NTSTATUS values
pub const STATUS_SUCCESS: u64 = 0x0000_0000;
pub const STATUS_UNSUCCESSFUL: u64 = 0xC000_0001;
pub const STATUS_NOT_IMPLEMENTED: u64 = 0xC000_0002;
pub const STATUS_INVALID_INFO_CLASS: u64 = 0xC000_0003;
pub const STATUS_INVALID_PARAMETER: u64 = 0xC000_000D;
pub const STATUS_INVALID_ADDRESS: u64 = 0xC000_0141;
pub const STATUS_NO_MEMORY: u64 = 0xC000_0017;
pub const STATUS_CONFLICTING_ADDRESSES: u64 = 0xC000_0018;
pub const STATUS_INFO_LENGTH_MISMATCH: u64 = 0xC000_0004;
pub const STATUS_ACCESS_DENIED: u64 = 0xC000_0022;
pub const STATUS_OBJECT_NAME_NOT_FOUND: u64 = 0xC000_0034;
pub const STATUS_OBJECT_NAME_COLLISION: u64 = 0xC000_0035;
/// Warning-success: create named an existing object; handle is valid.
pub const STATUS_OBJECT_NAME_EXISTS: u64 = 0x4000_0000;
pub const STATUS_TIMER_RESUME_IGNORED: u64 = 0x4000_0025;
pub const STATUS_INVALID_HANDLE: u64 = 0xC000_0008;
pub const STATUS_NO_MORE_FILES: u64 = 0xC000_0018;
pub const STATUS_NO_MORE_ENTRIES: u64 = 0xC000_001A;
pub const STATUS_BUFFER_OVERFLOW: u64 = 0x8000_0005;
pub const STATUS_BUFFER_TOO_SMALL: u64 = 0xC000_0023;
pub const STATUS_PENDING: u64 = 0x0000_0103;
pub const STATUS_TIMEOUT: u64 = 0x0000_0102;
pub const STATUS_INVALID_DEVICE_REQUEST: u64 = 0xC000_0010;
pub const STATUS_NO_SUCH_DEVICE: u64 = 0xC000_000E;
pub const STATUS_INVALID_DEVICE_STATE: u64 = 0xC000_0184;
pub const STATUS_OBJECT_TYPE_MISMATCH: u64 = 0xC000_0024;
pub const STATUS_INSUFFICIENT_RESOURCES: u64 = 0xC000_009A;

// NT syscall numbers — Win10 22H2, build 19045 (473-entry table)
pub const NT_READ_FILE: u64 = 0x06;
pub const NT_WRITE_FILE: u64 = 0x08;
pub const NT_CLOSE: u64 = 0x0F;
pub const NT_ALLOCATE_VIRTUAL_MEMORY: u64 = 0x18;
pub const NT_FREE_VIRTUAL_MEMORY: u64 = 0x1e;
pub const NT_OPEN_PROCESS: u64 = 0x26;
pub const NT_TERMINATE_PROCESS: u64 = 0x2C;
pub const NT_DELAY_EXECUTION: u64 = 0x34;
pub const NT_CREATE_FILE: u64 = 0x55;
pub const NT_OPEN_FILE: u64 = 0x33;
pub const NT_QUERY_SYSTEM_TIME: u64 = 0x5A;
/// LiberNT (ReactOS SSDT) numbering differs from genuine Win10 19045:
/// its ntdll NtQuerySystemTime stub carries 0xb9, read from the real
/// stub bytes in the LiberNT sysroot. The two number spaces collide
/// in general (LiberNT NtClose 0x1e == genuine NtFreeVirtualMemory
/// 0x1e), so LiberNT numbers are only honored when the process
/// declares LiberNT numbering via set_libernt_numbering().
pub const LIBERNT_NT_QUERY_SYSTEM_TIME: u64 = 0xB9;
static LIBERNT_NUMBERING: AtomicU8 = AtomicU8::new(0);
/// Declare that trapped stubs in this process use LiberNT/ReactOS
/// SSDT numbering instead of genuine Win10 numbering.
pub fn set_libernt_numbering(on: bool) {
    LIBERNT_NUMBERING.store(on as u8, Ordering::Relaxed);
}
/// LiberNT/ReactOS SSDT number -> implemented service, generated
/// 2026-12-21 by reading stub bytes (mov r10,rcx; mov eax,nr;
/// syscall) from every named export of the LiberNT sysroot
/// ntdll.dll (1991 exports, 799 syscall stubs) and intersecting
/// by NAME with the services dispatch() actually implements.
/// 46 aliases. Excluded, fail-closed: NtCallbackReturn (internal
/// trampoline number space), NtQueryObject / NtCreateThread /
/// NtTerminateThread / NtQueryInformationThread (handlers are
/// STATUS_NOT_IMPLEMENTED shells). 12 LiberNT numbers collide
/// with a different genuine Win10 service (e.g. LiberNT NtClose
/// 0x1e == genuine NtFreeVirtualMemory 0x1e), which is why this
/// table is only consulted under set_libernt_numbering(true).
pub static LIBERNT_ALIASES: &[(u64, NtSyscall)] = &[
    (0x12, NtSyscall::NtAllocateVirtualMemory), // genuine 0x18
    (0x1c, NtSyscall::NtCancelTimer), // genuine 0x61
    (0x1e, NtSyscall::NtClose), // genuine 0xf
    (0x28, NtSyscall::NtCreateEvent), // genuine 0x48
    (0x2a, NtSyscall::NtCreateFile), // genuine 0x55
    (0x2e, NtSyscall::NtCreateKey), // genuine 0x1d
    (0x30, NtSyscall::NtCreateMutant), // genuine 0xb4
    (0x37, NtSyscall::NtCreateSection), // genuine 0x4a
    (0x38, NtSyscall::NtCreateSemaphore), // genuine 0xc0
    (0x3b, NtSyscall::NtCreateTimer), // genuine 0xc3
    (0x40, NtSyscall::NtDelayExecution), // genuine 0x34
    (0x47, NtSyscall::NtDeleteValueKey), // genuine 0xd7
    (0x48, NtSyscall::NtDeviceIoControlFile), // genuine 0x7
    (0x4a, NtSyscall::NtDuplicateObject), // genuine 0x3c
    (0x4e, NtSyscall::NtEnumerateKey), // genuine 0x32
    (0x50, NtSyscall::NtEnumerateValueKey), // genuine 0x13
    (0x5a, NtSyscall::NtFreeVirtualMemory), // genuine 0x1e
    (0x74, NtSyscall::NtMapViewOfSection), // genuine 0x28
    (0x7b, NtSyscall::NtOpenEvent), // genuine 0x40
    (0x7d, NtSyscall::NtOpenFile), // genuine 0x33
    (0x80, NtSyscall::NtOpenKey), // genuine 0x12
    (0x81, NtSyscall::NtOpenMutant), // genuine 0x125
    (0x86, NtSyscall::NtOpenSection), // genuine 0x37
    (0x87, NtSyscall::NtOpenSemaphore), // genuine 0x12c
    (0x9a, NtSyscall::NtQueryDirectoryFile), // genuine 0x35
    (0xa1, NtSyscall::NtQueryInformationFile), // genuine 0x11
    (0xa4, NtSyscall::NtQueryInformationProcess), // genuine 0x19
    (0xaa, NtSyscall::NtQueryKey), // genuine 0x16
    (0xb8, NtSyscall::NtQuerySystemInformation), // genuine 0x36
    (0xb9, NtSyscall::NtQuerySystemTime), // genuine 0x5a
    (0xbc, NtSyscall::NtQueryValueKey), // genuine 0x17
    (0xbd, NtSyscall::NtQueryVirtualMemory), // genuine 0x23
    (0xbe, NtSyscall::NtQueryVolumeInformationFile), // genuine 0x49
    (0xc0, NtSyscall::NtRaiseException), // genuine 0x168
    (0xc2, NtSyscall::NtReadFile), // genuine 0x6
    (0xc7, NtSyscall::NtReleaseMutant), // genuine 0x20
    (0xc8, NtSyscall::NtReleaseSemaphore), // genuine 0xa
    (0xd5, NtSyscall::NtResetEvent), // genuine 0x17a
    (0xe7, NtSyscall::NtSetEvent), // genuine 0xe
    (0x101, NtSyscall::NtSetTimer), // genuine 0x62
    (0x104, NtSyscall::NtSetValueKey), // genuine 0x60
    (0x10e, NtSyscall::NtTerminateProcess), // genuine 0x2c
    (0x119, NtSyscall::NtUnmapViewOfSection), // genuine 0x2a
    (0x11c, NtSyscall::NtWaitForMultipleObjects), // genuine 0x5b
    (0x11d, NtSyscall::NtWaitForSingleObject), // genuine 0x4
    (0x120, NtSyscall::NtWriteFile), // genuine 0x8
];
pub const NT_QUERY_SYSTEM_INFORMATION: u64 = 0x36;
pub const NT_QUERY_VIRTUAL_MEMORY: u64 = 0x23;
pub const NT_QUERY_INFORMATION_PROCESS: u64 = 0x19;
pub const NT_QUERY_INFORMATION_FILE: u64 = 0x11;
pub const NT_QUERY_VOLUME_INFORMATION_FILE: u64 = 0x49;
pub const NT_RAISE_EXCEPTION: u64 = 0x168;
pub const NT_OPEN_KEY: u64 = 0x12;
pub const NT_ENUMERATE_VALUE_KEY: u64 = 0x13;
pub const NT_QUERY_KEY: u64 = 0x16;
pub const NT_QUERY_VALUE_KEY: u64 = 0x17;
pub const NT_CREATE_KEY: u64 = 0x1D;
pub const NT_ENUMERATE_KEY: u64 = 0x32;
pub const NT_SET_VALUE_KEY: u64 = 0x60;
pub const NT_DELETE_VALUE_KEY: u64 = 0xD7;
pub const NT_DEVICE_IO_CONTROL_FILE: u64 = 0x07;
pub const NT_INITIALIZE_NLS_FILES: u64 = 0x100;
// NtUser* (win32k.sys) SSNs, read from the genuine win32u.dll stubs
// in the winroot System32, build 19045 — not guessed.
pub const NT_USER_PEEK_MESSAGE: u64 = 0x1001;
pub const NT_USER_GET_MESSAGE: u64 = 0x1006;
pub const NT_USER_POST_MESSAGE: u64 = 0x100F;
pub const NT_USER_CREATE_WINDOW_EX: u64 = 0x1074;
pub const NT_USER_SHOW_WINDOW: u64 = 0x1057;
// Win10 22H2 / build 19045 win32u: NtUserSetWindowPos.
pub const NT_USER_SET_WINDOW_POS: u64 = 0x1024;
pub const NT_USER_DESTROY_WINDOW: u64 = 0x109A;
pub const NT_USER_BEGIN_PAINT: u64 = 0x1017;
pub const NT_USER_GET_THREAD_STATE: u64 = 0x1000;
pub const NT_USER_REGISTER_WINDOW_MESSAGE: u64 = 0x1037;
pub const NT_USER_FIND_EXISTING_CURSOR_ICON: u64 = 0x103e;
pub const NT_USER_GET_DC: u64 = 0x100a;
pub const NT_USER_REGISTER_CLASS_EX_WOW: u64 = 0x10a8;
pub const NT_USER_END_PAINT: u64 = 0x1019;
pub const NT_USER_SYSTEM_PARAMETERS_INFO: u64 = 0x1042;
pub const NT_USER_DISPATCH_MESSAGE: u64 = 0x1036;
/// Internal callback-return syscall number. Not a real NT syscall —
/// the trampoline the WndProc returns through invokes it so the
/// dispatcher can restore the DispatchMessage caller's context with
/// the WndProc's LRESULT. Must not collide with any real NT number
/// (ntdll 0x00-0x1FF, win32u 0x1000-0x14FF).
pub const NT_CALLBACK_RETURN: u64 = 0xFFFF;

// NtGdi* (win32k.sys) SSNs, read from the genuine win32u.dll stubs
// in the winroot System32, build 19045 — not guessed. There is no
// generic NtGdiSelectObject / NtGdiDeleteDC / NtGdiDeleteObject in
// win32u.dll; selection and deletion are type-specific.
pub const NT_GDI_CREATE_COMPATIBLE_DC: u64 = 0x1054;
pub const NT_GDI_CREATE_COMPATIBLE_BITMAP: u64 = 0x104b;
pub const NT_GDI_SELECT_BITMAP: u64 = 0x100b;
pub const NT_GDI_BITBLT: u64 = 0x1008;
pub const NT_GDI_SET_PIXEL: u64 = 0x10a7;
pub const NT_GDI_GET_PIXEL: u64 = 0x10b7;
pub const NT_GDI_DELETE_OBJECT_APP: u64 = 0x1023;
pub const NT_GDI_CREATE_DIB_SECTION: u64 = 0x1097;
pub const NT_GDI_EXT_TEXT_OUT: u64 = 0x1038;
pub const NT_GDI_INIT: u64 = 0x12e3;
// Sync / section / directory SSNs, read from the genuine ntdll.dll stubs
// in the winroot System32, build 19045 - not guessed.
pub const NT_CREATE_EVENT: u64 = 0x48;
pub const NT_CREATE_MUTANT: u64 = 0xB4;
pub const NT_CREATE_SEMAPHORE: u64 = 0xC0;
pub const NT_OPEN_EVENT: u64 = 0x40;
pub const NT_OPEN_MUTANT: u64 = 0x125;
pub const NT_OPEN_SEMAPHORE: u64 = 0x12C;
pub const NT_SET_EVENT: u64 = 0x0E;
pub const NT_RESET_EVENT: u64 = 0x17A;
pub const NT_RELEASE_MUTANT: u64 = 0x20;
pub const NT_RELEASE_SEMAPHORE: u64 = 0x0A;
pub const NT_WAIT_FOR_SINGLE_OBJECT: u64 = 0x04;
pub const NT_WAIT_FOR_MULTIPLE_OBJECTS: u64 = 0x5B;
pub const NT_CREATE_SECTION: u64 = 0x4A;
pub const NT_OPEN_SECTION: u64 = 0x37;
pub const NT_MAP_VIEW_OF_SECTION: u64 = 0x28;
pub const NT_UNMAP_VIEW_OF_SECTION: u64 = 0x2A;
pub const NT_QUERY_DIRECTORY_FILE: u64 = 0x35;
pub const NT_QUERY_OBJECT: u64 = 0x10;
pub const NT_DUPLICATE_OBJECT: u64 = 0x3C;
pub const NT_CREATE_TIMER: u64 = 0xC3;
pub const NT_SET_TIMER: u64 = 0x62;
pub const NT_CANCEL_TIMER: u64 = 0x61;
pub const NT_CREATE_THREAD: u64 = 0x4E;
pub const NT_TERMINATE_THREAD: u64 = 0x53;
pub const NT_QUERY_INFORMATION_THREAD: u64 = 0x25;

// openat2 / mmap constants
pub const SYS_READ: c_long = 0;
pub const SYS_WRITE: c_long = 1;
pub const SYS_OPEN: c_long = 2;
pub const SYS_CLOSE: c_long = 3;
pub const SYS_FSTAT: c_long = 5;
pub const SYS_EXIT_GROUP: c_long = 231;
pub const SYS_OPENAT2: c_long = 437;
pub const SYS_GETDENTS64: c_long = 217;
pub const SYS_LSEEK: c_long = 8;
pub const SYS_NEWFSTATAT: c_long = 262;
pub const SYS_MUNMAP: c_long = 11;
pub const SYS_MPROTECT: c_long = 10;
pub const AT_FDCWD: c_int = -100;
pub const O_PATH: c_int = 0o10000000;
pub const O_DIRECTORY: c_int = 0o200000;
pub const O_RDONLY: c_int = 0o0;
pub const O_RDWR: c_int = 0o2;
pub const O_CREAT: c_int = 0o100;
pub const RESOLVE_IN_ROOT: u64 = 0x10;
pub const PROT_NONE: c_int = 0;
pub const PROT_READ: c_int = 1;
pub const PROT_WRITE: c_int = 2;
pub const PROT_EXEC: c_int = 4;
pub const MAP_PRIVATE: c_int = 2;
pub const MAP_ANONYMOUS: c_int = 0x20;
pub const MAP_FIXED: c_int = 0x10;
pub const MAP_FIXED_NOREPLACE: c_int = 0x100000;
pub const MAP_FAILED: *mut c_void = -1isize as *mut c_void;

// ucontext gregs indices (x86-64 glibc, sys/ucontext.h)
pub const REG_R8: usize = 0;
pub const REG_R9: usize = 1;
pub const REG_R10: usize = 2;
pub const REG_R11: usize = 3;
pub const REG_RDX: usize = 12;
pub const REG_RAX: usize = 13;
pub const REG_RCX: usize = 14;
pub const REG_RSP: usize = 15;
pub const REG_RIP: usize = 16;

/// Dispatch return value meaning "redirect the guest to a WndProc
/// callback": the handler filled in the pending redirect
/// (thread-local) and the signal handler must apply it to the
/// ucontext instead of writing a plain RAX return. Never a valid
/// NTSTATUS/HWND/BOOL.
pub const DISPATCH_REDIRECT: u64 = u64::MAX;
/// Dispatch return value meaning "resume the saved DispatchMessage
/// caller": the trampoline's callback-return syscall fired; the
/// signal handler must pop the saved context and restore RIP/RSP,
/// with the WndProc's LRESULT in RAX.
pub const DISPATCH_RESUME: u64 = u64::MAX - 1;

// ------------------------------------------------------------ NT syscall enum

/// Typed NT syscall numbers. Unknown numbers are carried, not dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NtSyscall {
    NtReadFile,
    NtWriteFile,
    NtClose,
    NtAllocateVirtualMemory,
    NtFreeVirtualMemory,
    NtOpenProcess,
    NtTerminateProcess,
    NtDelayExecution,
    NtCreateFile,
    NtOpenFile,
    NtQuerySystemTime,
    NtQuerySystemInformation,
    NtQueryVirtualMemory,
    NtQueryInformationProcess,
    NtQueryInformationFile,
    NtQueryVolumeInformationFile,
    NtRaiseException,
    NtOpenKey,
    NtEnumerateValueKey,
    NtQueryKey,
    NtQueryValueKey,
    NtCreateKey,
    NtEnumerateKey,
    NtSetValueKey,
    NtDeleteValueKey,
    NtDeviceIoControlFile,
    NtInitializeNlsFiles,
    NtUserPeekMessage,
    NtUserGetMessage,
    NtUserPostMessage,
    NtUserCreateWindowEx,
    NtUserShowWindow,
    NtUserSetWindowPos,
    NtUserDestroyWindow,
    NtUserBeginPaint,
    NtUserEndPaint,
    NtUserSystemParametersInfo,
    NtUserDispatchMessage,
    NtCallbackReturn,
    NtUserGetThreadState,
    NtUserRegisterWindowMessage,
    NtUserFindExistingCursorIcon,
    NtUserGetDc,
    NtUserRegisterClassExWow,
    NtGdiCreateCompatibleDc,
    NtGdiCreateCompatibleBitmap,
    NtGdiSelectBitmap,
    NtGdiBitBlt,
    NtGdiSetPixel,
    NtGdiGetPixel,
    NtGdiDeleteObjectApp,
    NtGdiCreateDibSection,
    NtGdiExtTextOut,
    NtGdiInit,
    NtCreateEvent,
    NtCreateMutant,
    NtCreateSemaphore,
    NtOpenEvent,
    NtOpenMutant,
    NtOpenSemaphore,
    NtSetEvent,
    NtResetEvent,
    NtReleaseMutant,
    NtReleaseSemaphore,
    NtWaitForSingleObject,
    NtWaitForMultipleObjects,
    NtCreateSection,
    NtOpenSection,
    NtMapViewOfSection,
    NtUnmapViewOfSection,
    NtQueryDirectoryFile,
    NtQueryObject,
    NtDuplicateObject,
    NtCreateTimer,
    NtSetTimer,
    NtCancelTimer,
    NtCreateThread,
    NtTerminateThread,
    NtQueryInformationThread,
    Unknown(u64),
}

impl NtSyscall {
    pub fn from_number(n: u64) -> NtSyscall {
        if LIBERNT_NUMBERING.load(Ordering::Relaxed) != 0 {
            if let Some((_, svc)) = LIBERNT_ALIASES.iter().find(|(nr, _)| *nr == n) {
                return *svc;
            }
        }
        match n {
            NT_READ_FILE => NtSyscall::NtReadFile,
            NT_WRITE_FILE => NtSyscall::NtWriteFile,
            NT_CLOSE => NtSyscall::NtClose,
            NT_ALLOCATE_VIRTUAL_MEMORY => NtSyscall::NtAllocateVirtualMemory,
            NT_FREE_VIRTUAL_MEMORY => NtSyscall::NtFreeVirtualMemory,
            NT_OPEN_PROCESS => NtSyscall::NtOpenProcess,
            NT_TERMINATE_PROCESS => NtSyscall::NtTerminateProcess,
            NT_DELAY_EXECUTION => NtSyscall::NtDelayExecution,
            NT_CREATE_FILE => NtSyscall::NtCreateFile,
            NT_OPEN_FILE => NtSyscall::NtOpenFile,
            NT_QUERY_SYSTEM_TIME => NtSyscall::NtQuerySystemTime,
            NT_QUERY_SYSTEM_INFORMATION => NtSyscall::NtQuerySystemInformation,
            NT_QUERY_VIRTUAL_MEMORY => NtSyscall::NtQueryVirtualMemory,
            NT_QUERY_INFORMATION_PROCESS => NtSyscall::NtQueryInformationProcess,
            NT_QUERY_INFORMATION_FILE => NtSyscall::NtQueryInformationFile,
            NT_QUERY_VOLUME_INFORMATION_FILE => NtSyscall::NtQueryVolumeInformationFile,
            NT_RAISE_EXCEPTION => NtSyscall::NtRaiseException,
            NT_OPEN_KEY => NtSyscall::NtOpenKey,
            NT_ENUMERATE_VALUE_KEY => NtSyscall::NtEnumerateValueKey,
            NT_QUERY_KEY => NtSyscall::NtQueryKey,
            NT_QUERY_VALUE_KEY => NtSyscall::NtQueryValueKey,
            NT_CREATE_KEY => NtSyscall::NtCreateKey,
            NT_ENUMERATE_KEY => NtSyscall::NtEnumerateKey,
            NT_SET_VALUE_KEY => NtSyscall::NtSetValueKey,
            NT_DELETE_VALUE_KEY => NtSyscall::NtDeleteValueKey,
            NT_DEVICE_IO_CONTROL_FILE => NtSyscall::NtDeviceIoControlFile,
            NT_INITIALIZE_NLS_FILES => NtSyscall::NtInitializeNlsFiles,
            NT_USER_PEEK_MESSAGE => NtSyscall::NtUserPeekMessage,
            NT_USER_GET_MESSAGE => NtSyscall::NtUserGetMessage,
            NT_USER_POST_MESSAGE => NtSyscall::NtUserPostMessage,
            NT_USER_CREATE_WINDOW_EX => NtSyscall::NtUserCreateWindowEx,
            NT_USER_SHOW_WINDOW => NtSyscall::NtUserShowWindow,
            NT_USER_SET_WINDOW_POS => NtSyscall::NtUserSetWindowPos,
            NT_USER_DESTROY_WINDOW => NtSyscall::NtUserDestroyWindow,
        NT_USER_BEGIN_PAINT => NtSyscall::NtUserBeginPaint,
            NT_USER_GET_THREAD_STATE => NtSyscall::NtUserGetThreadState,
            NT_USER_REGISTER_WINDOW_MESSAGE => NtSyscall::NtUserRegisterWindowMessage,
            NT_USER_FIND_EXISTING_CURSOR_ICON => NtSyscall::NtUserFindExistingCursorIcon,
            NT_USER_GET_DC => NtSyscall::NtUserGetDc,
            NT_USER_REGISTER_CLASS_EX_WOW => NtSyscall::NtUserRegisterClassExWow,
        NT_USER_END_PAINT => NtSyscall::NtUserEndPaint,
        NT_USER_SYSTEM_PARAMETERS_INFO => NtSyscall::NtUserSystemParametersInfo,
        NT_USER_DISPATCH_MESSAGE => NtSyscall::NtUserDispatchMessage,
        NT_CALLBACK_RETURN => NtSyscall::NtCallbackReturn,
        NT_GDI_CREATE_COMPATIBLE_DC => NtSyscall::NtGdiCreateCompatibleDc,
        NT_GDI_CREATE_COMPATIBLE_BITMAP => NtSyscall::NtGdiCreateCompatibleBitmap,
        NT_GDI_SELECT_BITMAP => NtSyscall::NtGdiSelectBitmap,
        NT_GDI_BITBLT => NtSyscall::NtGdiBitBlt,
        NT_GDI_SET_PIXEL => NtSyscall::NtGdiSetPixel,
        NT_GDI_GET_PIXEL => NtSyscall::NtGdiGetPixel,
        NT_GDI_DELETE_OBJECT_APP => NtSyscall::NtGdiDeleteObjectApp,
        NT_GDI_CREATE_DIB_SECTION => NtSyscall::NtGdiCreateDibSection,
        NT_GDI_EXT_TEXT_OUT => NtSyscall::NtGdiExtTextOut,
        NT_GDI_INIT => NtSyscall::NtGdiInit,
            NT_CREATE_EVENT => NtSyscall::NtCreateEvent,
            NT_CREATE_MUTANT => NtSyscall::NtCreateMutant,
            NT_CREATE_SEMAPHORE => NtSyscall::NtCreateSemaphore,
            NT_OPEN_EVENT => NtSyscall::NtOpenEvent,
            NT_OPEN_MUTANT => NtSyscall::NtOpenMutant,
            NT_OPEN_SEMAPHORE => NtSyscall::NtOpenSemaphore,
            NT_SET_EVENT => NtSyscall::NtSetEvent,
            NT_RESET_EVENT => NtSyscall::NtResetEvent,
            NT_RELEASE_MUTANT => NtSyscall::NtReleaseMutant,
            NT_RELEASE_SEMAPHORE => NtSyscall::NtReleaseSemaphore,
            NT_WAIT_FOR_SINGLE_OBJECT => NtSyscall::NtWaitForSingleObject,
            NT_WAIT_FOR_MULTIPLE_OBJECTS => NtSyscall::NtWaitForMultipleObjects,
            NT_CREATE_SECTION => NtSyscall::NtCreateSection,
            NT_OPEN_SECTION => NtSyscall::NtOpenSection,
            NT_MAP_VIEW_OF_SECTION => NtSyscall::NtMapViewOfSection,
            NT_UNMAP_VIEW_OF_SECTION => NtSyscall::NtUnmapViewOfSection,
            NT_QUERY_DIRECTORY_FILE => NtSyscall::NtQueryDirectoryFile,
            NT_QUERY_OBJECT => NtSyscall::NtQueryObject,
            NT_DUPLICATE_OBJECT => NtSyscall::NtDuplicateObject,
            NT_CREATE_TIMER => NtSyscall::NtCreateTimer,
            NT_SET_TIMER => NtSyscall::NtSetTimer,
            NT_CANCEL_TIMER => NtSyscall::NtCancelTimer,
            NT_CREATE_THREAD => NtSyscall::NtCreateThread,
            NT_TERMINATE_THREAD => NtSyscall::NtTerminateThread,
            NT_QUERY_INFORMATION_THREAD => NtSyscall::NtQueryInformationThread,
            other => NtSyscall::Unknown(other),
        }
    }
}

/// NT syscall arguments, in NT ABI order: R10, RDX, R8, R9, plus the
/// stack pointer at syscall time. Windows x64 stack args (arg5+) sit at
/// [RSP+40] (return address + 32-byte shadow space), 8 bytes each.
#[derive(Debug, Clone, Copy)]
pub struct NtArgs {
    pub arg1: u64,
    pub arg2: u64,
    pub arg3: u64,
    pub arg4: u64,
    pub rsp: u64,
}

impl NtArgs {
    /// Read stack argument `idx` (0 = arg5 at [RSP+40]). Returns 0 on a
    /// null stack pointer; callers must validate the value before use.
    pub fn stack_arg(&self, idx: usize) -> u64 {
        if self.rsp == 0 {
            return 0;
        }
        unsafe { *((self.rsp as *const u64).add(5 + idx)) }
    }
}

// ------------------------------------------------------------------- FFI types

#[repr(C)]
pub struct Timespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

#[repr(C)]
pub struct SigAction {
    pub sa_handler: usize,
    pub sa_mask: [c_ulong; 16],
    pub sa_flags: c_int,
    pub sa_restorer: usize,
}

#[repr(C)]
pub struct SigInfo {
    pub si_signo: c_int,
    pub si_errno: c_int,
    pub si_code: c_int,
    pub _pad: [u8; 116],
}

#[repr(C)]
pub struct StackT {
    pub ss_sp: *mut c_void,
    pub ss_flags: c_int,
    pub ss_size: usize,
}

#[repr(C)]
pub struct MContext {
    pub gregs: [i64; 23],
    pub fpregs: *mut c_void,
    pub reserved1: [u64; 8],
}

#[repr(C)]
pub struct UContext {
    pub uc_flags: c_ulong,
    pub uc_link: *mut UContext,
    pub uc_stack: StackT,
    pub uc_mcontext: MContext,
    pub uc_sigmask: [c_ulong; 16],
}

/// NT UNICODE_STRING (Length/MaximumLength are byte counts).
#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *mut u16,
}

/// NT OBJECT_ATTRIBUTES (48 bytes on x86-64).
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root_directory: u64,
    pub object_name: *mut UnicodeString,
    pub attributes: u32,
    pub security_descriptor: *mut c_void,
    pub security_qos: *mut c_void,
}

/// Linux open_how for openat2 (24 bytes).
#[repr(C)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

extern "C" {
    fn prctl(option: c_int, arg2: c_ulong, arg3: c_ulong, arg4: c_ulong, arg5: c_ulong) -> c_int;
    fn sigaction(signum: c_int, act: *const SigAction, oldact: *mut SigAction) -> c_int;
    fn mmap(addr: *mut c_void, length: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    fn munmap(addr: *mut c_void, length: usize) -> c_int;
    fn clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int;
    fn nanosleep(req: *const Timespec, rem: *mut Timespec) -> c_int;
    fn syscall(num: c_long, ...) -> c_long;
    fn __errno_location() -> *mut c_int;
}

fn errno() -> i32 {
    unsafe { *__errno_location() }
}

// ------------------------------------------------------- handler bookkeeping

/// Number of times the SIGSYS handler has run (signal-safe counter).
pub static HANDLER_CALLS: AtomicU64 = AtomicU64::new(0);
/// NT syscall number seen by the most recent handler invocation.
pub static LAST_SYSCALL: AtomicU64 = AtomicU64::new(0);
/// SUD selector byte. The kernel reads this plain memory byte on every
/// syscall from the blocked range. 0 = ALLOW, 1 = BLOCK.
pub static SELECTOR: AtomicU8 = AtomicU8::new(SYSCALL_DISPATCH_FILTER_ALLOW);
/// fd of the sandbox root (opened at arm time, "/"). -1 if unavailable.
static SANDBOX_ROOT_FD: AtomicI32 = AtomicI32::new(-1);

pub fn handler_calls() -> u64 {
    HANDLER_CALLS.load(Ordering::Relaxed)
}

pub fn last_syscall() -> u64 {
    LAST_SYSCALL.load(Ordering::Relaxed)
}

// ------------------------------------------------------------ SIGSYS handler

/// SIGSYS handler (SA_SIGINFO). Reads the NT syscall number from RAX and
/// the args from R10/RDX/R8/R9 in the ucontext, dispatches, and writes the
/// NTSTATUS back into RAX. Execution resumes after the `syscall` instruction
/// (the CPU already advanced RIP past it when the `syscall` executed).
///
/// Must not panic and must not allocate: it runs in signal context.
extern "C" fn sigsys_handler(_sig: c_int, _info: *mut SigInfo, uctx: *mut c_void) {
    HANDLER_CALLS.fetch_add(1, Ordering::Relaxed);
    let ctx = uctx as *mut UContext;
    unsafe {
        let gregs = &mut (*ctx).uc_mcontext.gregs;
        let nr = gregs[REG_RAX] as u64;
        let args = NtArgs {
            arg1: gregs[REG_R10] as u64,
            arg2: gregs[REG_RDX] as u64,
            arg3: gregs[REG_R8] as u64,
            arg4: gregs[REG_R9] as u64,
            rsp: gregs[REG_RSP] as u64,
        };
        let ret = dispatch(nr, args);
        crate::learning::record_syscall(nr, args, ret);
        if ret == DISPATCH_REDIRECT {
            // WndProc callback: the handler filled in the pending
            // redirect. Save the caller's resume point (RIP after
            // the syscall, RSP), then redirect the ucontext to the
            // WndProc. Do NOT write RAX: the guest is now running
            // the WndProc, not returning from DispatchMessage.
            let r = take_pending_redirect();
            if r.active {
                let saved = SavedCallbackContext {
                    rip: gregs[REG_RIP] as u64,
                    rsp: gregs[REG_RSP] as u64,
                };
                if callback_stack_push(saved) {
                    gregs[REG_RIP] = r.wnd_proc as i64;
                    gregs[REG_RCX] = r.hwnd as i64;
                    gregs[REG_RDX] = r.msg as i64;
                    gregs[REG_R8] = r.wparam as i64;
                    gregs[REG_R9] = r.lparam as i64;
                    gregs[REG_RSP] = r.new_rsp as i64;
                    return;
                }
                // Callback stack full: fall through and fail the call.
            }
            gregs[REG_RAX] = 0;
        } else if ret == DISPATCH_RESUME {
            // Callback return: the WndProc returned through the
            // trampoline. Restore the saved DispatchMessage caller,
            // with the WndProc's LRESULT (arg1) in RAX.
            if let Some(saved) = callback_stack_pop() {
                gregs[REG_RIP] = saved.rip as i64;
                gregs[REG_RSP] = saved.rsp as i64;
                gregs[REG_RAX] = args.arg1 as i64;
            } else {
                // No saved context (should not happen): fail.
                gregs[REG_RAX] = 0;
            }
        } else {
            gregs[REG_RAX] = ret as i64;
        }
    }
}

// ------------------------------------------------- WndProc callback mechanism
//
// NtUserDispatchMessage delivers a message to a guest WndProc via a
// user-mode callback (Wine-style ucontext redirection):
//   1. nt_user_dispatch_message (win32k.rs) reads the MSG, looks up
//      the window's class WndProc, computes the WndProc's stack
//      (return address = trampoline, 32-byte shadow space, RSP
//      16-byte aligned), writes the trampoline address at [new_rsp],
//      and records a pending redirect (thread-local).
//   2. sigsys_handler sees DISPATCH_REDIRECT, saves the caller's
//      resume point (RIP/RSP) on the thread's callback stack, and
//      redirects the ucontext: RIP=wnd_proc, RCX=hwnd, RDX=msg,
//      R8=wParam, R9=lParam, RSP=new_rsp.
//   3. The WndProc runs natively. On `ret` it lands on the
//      trampoline, which moves the LRESULT (RAX) to RCX and invokes
//      the internal NT_CALLBACK_RETURN syscall.
//   4. sigsys_handler sees DISPATCH_RESUME, pops the saved context,
//      and restores RIP/RSP with the LRESULT in RAX. The guest
//      resumes in the DispatchMessage caller.
// Only RIP/RSP need saving: the WndProc (Windows ABI) preserves the
// callee-saved registers, and the caller-saved registers are dead
// across the DispatchMessage call by definition.
// All state here is thread-local with const initializers (no
// allocation, no locking on the signal path) or pre-allocated at
// startup (the trampoline page). Nested callbacks work: the stack
// is LIFO per thread.

/// A pending WndProc callback redirect, written by
/// nt_user_dispatch_message and consumed by sigsys_handler in the
/// same signal-handler invocation. Thread-local: the write and the
/// read happen on the same thread, so two threads trapping at once
/// cannot race on a shared slot.
#[derive(Clone, Copy)]
pub struct CallbackRedirect {
    pub active: bool,
    pub wnd_proc: u64,
    pub hwnd: u64,
    pub msg: u64,
    pub wparam: u64,
    pub lparam: u64,
    pub new_rsp: u64,
}

impl CallbackRedirect {
    pub const EMPTY: CallbackRedirect = CallbackRedirect {
        active: false,
        wnd_proc: 0,
        hwnd: 0,
        msg: 0,
        wparam: 0,
        lparam: 0,
        new_rsp: 0,
    };
}

/// The DispatchMessage caller's resume point, saved when a callback
/// is entered and restored when the WndProc returns.
#[derive(Clone, Copy)]
pub struct SavedCallbackContext {
    pub rip: u64,
    pub rsp: u64,
}

/// Max nested WndProc callbacks per thread.
pub const MAX_CALLBACK_DEPTH: usize = 8;

#[derive(Clone, Copy)]
struct CallbackStack {
    len: usize,
    entries: [SavedCallbackContext; MAX_CALLBACK_DEPTH],
}

impl CallbackStack {
    const EMPTY: CallbackStack = CallbackStack {
        len: 0,
        entries: [SavedCallbackContext { rip: 0, rsp: 0 }; MAX_CALLBACK_DEPTH],
    };
}

thread_local! {
    static PENDING_REDIRECT: Cell<CallbackRedirect> =
        const { Cell::new(CallbackRedirect::EMPTY) };
    static CALLBACK_STACK: Cell<CallbackStack> =
        const { Cell::new(CallbackStack::EMPTY) };
}

/// Record a pending callback redirect for this thread (called by
/// nt_user_dispatch_message).
pub fn set_pending_redirect(r: CallbackRedirect) {
    PENDING_REDIRECT.with(|c| c.set(r));
}

/// Take the pending redirect (consumed by sigsys_handler). Returns
/// an inactive redirect if none was set.
fn take_pending_redirect() -> CallbackRedirect {
    PENDING_REDIRECT.with(|c| {
        let r = c.get();
        c.set(CallbackRedirect::EMPTY);
        r
    })
}

/// Push a saved callback context onto this thread's stack. False if
/// the stack is full (the caller must fail the callback).
fn callback_stack_push(ctx: SavedCallbackContext) -> bool {
    CALLBACK_STACK.with(|c| {
        let mut s = c.get();
        if s.len >= MAX_CALLBACK_DEPTH {
            return false;
        }
        s.entries[s.len] = ctx;
        s.len += 1;
        c.set(s);
        true
    })
}

/// Pop a saved callback context. None if the stack is empty.
fn callback_stack_pop() -> Option<SavedCallbackContext> {
    CALLBACK_STACK.with(|c| {
        let mut s = c.get();
        if s.len == 0 {
            return None;
        }
        s.len -= 1;
        let ctx = s.entries[s.len];
        c.set(s);
        Some(ctx)
    })
}

/// Callback-return syscall (invoked by the trampoline when a WndProc
/// returns). arg1 = the WndProc's LRESULT. Returns DISPATCH_RESUME so
/// the signal handler restores the saved DispatchMessage caller.
pub fn nt_callback_return(_args: NtArgs) -> u64 {
    DISPATCH_RESUME
}

/// Trampoline page address (0 = not allocated). Set once at startup
/// before SUD is armed; read by nt_user_dispatch_message.
static CALLBACK_TRAMPOLINE: AtomicU64 = AtomicU64::new(0);

/// The trampoline address, or 0 if it was never allocated.
pub fn callback_trampoline() -> u64 {
    CALLBACK_TRAMPOLINE.load(Ordering::Relaxed)
}

/// Allocate the callback trampoline page just past the loaded span
/// (at span_end, then span_end+0x10000, ...). The page must lie
/// inside the SUD-blocked span so its syscall traps; the caller
/// widens the span to cover the returned end. Returns (addr, end).
/// The trampoline is 10 bytes of guest code:
///   mov rcx, rax   ; LRESULT -> RCX (syscall copies RCX -> R10)
///   mov eax, NT_CALLBACK_RETURN
///   syscall
pub fn alloc_callback_trampoline(span_end: u64) -> Result<(u64, u64), i32> {
    let page = 4096usize;
    let mut bytes = [0u8; 10];
    bytes[0..3].copy_from_slice(&[0x48, 0x89, 0xC1]); // mov rcx, rax
    bytes[3] = 0xB8; // mov eax, imm32
    bytes[4..8].copy_from_slice(&(NT_CALLBACK_RETURN as u32).to_le_bytes());
    bytes[8..10].copy_from_slice(&[0x0F, 0x05]); // syscall
    let mut hint = span_end;
    for _ in 0..16 {
        let addr = unsafe {
            mmap(
                hint as *mut c_void,
                page,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        if addr != MAP_FAILED {
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
                if mprotect(addr, page, PROT_READ | PROT_EXEC) != 0 {
                    munmap(addr, page);
                    return Err(errno());
                }
            }
            let a = addr as u64;
            CALLBACK_TRAMPOLINE.store(a, Ordering::Relaxed);
            return Ok((a, a + page as u64));
        }
        hint = hint.wrapping_add(0x10000);
    }
    Err(-1)
}

// ----------------------------------------------------------------- dispatcher

/// Winroot System32 path for NtInitializeNlsFiles (set once by the
/// loader at startup, before SUD is armed; read from the SIGSYS handler
/// via OnceLock::get, which is lock-free once initialized).
static SYSTEM32_PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Cached locale.nls mapping base (0 = not mapped yet) and view size.
/// The mapping persists for the process lifetime — kernelbase globals
/// point into it.
static LOCALE_NLS_BASE: AtomicU64 = AtomicU64::new(0);
static LOCALE_NLS_SIZE: AtomicU64 = AtomicU64::new(0);

/// Record the winroot System32 path for the dispatcher. Called once by
/// the loader at startup, before SUD is armed.
pub fn set_system32_path(path: &str) {
    let _ = SYSTEM32_PATH.set(path.to_string());
}

/// The winroot (the Windows install mount), derived from SYSTEM32_PATH
/// by stripping a trailing "/Windows/System32". "C:\..." maps under it.
fn winroot() -> String {
    if let Some(s) = SYSTEM32_PATH.get() {
        let lower = s.to_ascii_lowercase();
        if let Some(idx) = lower.rfind("/windows/system32") {
            if idx + "/windows/system32".len() == s.len() {
                return s[..idx].to_string();
            }
        }
        return s.clone();
    }
    "/".to_string()
}

/// Convert a Win32/NT path to a host path under the winroot.
/// Strips a leading "\??\" / "\DosDevices\" / "\\?\" prefix and a
/// drive letter ("C:"), converts '\' to '/', and prepends the winroot.
/// Paths that are not Win32-shaped (no drive, no backslash, no NT
/// prefix) are returned unchanged.
fn win32_to_host_path(raw: &str) -> String {
    let mut p = raw;
    for prefix in ["\\??\\", "\\DosDevices\\", "\\\\?\\"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            p = rest;
            break;
        }
    }
    let lower = p.to_ascii_lowercase();
    if lower.starts_with("\\??\\") {
        p = &p[4..];
    }
    let bytes = p.as_bytes();
    let is_drive = bytes.len() >= 2
        && bytes[1] == b':'
        && (bytes[0] as char).is_ascii_alphabetic();
    let is_rooted = p.starts_with('\\');
    if !is_drive && !is_rooted && !p.contains('\\') {
        return raw.to_string();
    }
    let mut rel: &str = p;
    if is_drive {
        rel = &p[2..];
    }
    if let Some(stripped) = rel.strip_prefix('\\') {
        rel = stripped;
    }
    let rel_slash = rel.replace('\\', "/");
    let root = winroot();
    if rel_slash.is_empty() {
        return root;
    }
    if root.ends_with('/') {
        format!("{}{}", root, rel_slash)
    } else {
        format!("{}/{}", root, rel_slash)
    }
}

/// One parsed directory entry, cached per-fd so a getdents64 batch is
/// not lost when the guest buffer only fits part of it.
struct DirEnt {
    name: String,
    is_dir: bool,
    size: u64,
    mtime_secs: i64,
    mtime_nanos: i64,
}

static PENDING_DIR_ENTRIES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<u64, Vec<DirEnt>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Linux x86-64 `struct stat` (144 bytes). Only st_mode/st_size/st_mtime
/// are read here.
#[repr(C)]
struct LinuxStat {
    st_dev: u64,
    st_ino: u64,
    st_nlink: u64,
    st_mode: u32,
    st_uid: u32,
    st_gid: u32,
    _pad0: i32,
    st_rdev: u64,
    st_size: i64,
    st_blksize: i64,
    st_blocks: i64,
    st_atime: i64,
    st_atime_nsec: i64,
    st_mtime: i64,
    st_mtime_nsec: i64,
    st_ctime: i64,
    st_ctime_nsec: i64,
    _reserved: [i64; 3],
}

fn unix_to_filetime(secs: i64, nanos: i64) -> i64 {
    const EPOCH_DIFF: i64 = 11_644_473_600;
    (secs + EPOCH_DIFF) * 10_000_000 + nanos / 100
}

fn utf8_to_utf16_units(text: &str, out: &mut [u16]) -> usize {
    let mut n = 0;
    for c in text.chars() {
        let mut buf = [0u16; 2];
        let enc = c.encode_utf16(&mut buf);
        for &u in enc.iter() {
            if n >= out.len() {
                return n;
            }
            out[n] = u;
            n += 1;
        }
    }
    n
}

/// Dispatch an NT syscall number to its handler. Returns an NTSTATUS.
/// Unhandled syscalls return STATUS_NOT_IMPLEMENTED — never fake success.
pub fn dispatch(nr: u64, args: NtArgs) -> u64 {
    LAST_SYSCALL.store(nr, Ordering::Relaxed);
    // NornNT integration: build the event once; the owning Norn
    // observes it. A verified synthesis returns early (the real
    // handler is skipped); anything else falls through to the
    // ordinary handler below. The Norn never replaces the handler.
    let norn_event = crate::norn::event_for(nr, args);
    if let Some(ref ev) = norn_event {
        if let Some(status) = crate::norn::pre_dispatch(ev, nr, args) {
            crate::norn::post_dispatch(ev, nr, args, status);
            return status;
        }
    }
    let status = match NtSyscall::from_number(nr) {
        NtSyscall::NtQuerySystemTime => nt_query_system_time(args),
        NtSyscall::NtDelayExecution => nt_delay_execution(args),
        NtSyscall::NtCreateFile => nt_create_file(args),
        NtSyscall::NtOpenFile => nt_open_file(args),
        NtSyscall::NtAllocateVirtualMemory => nt_allocate_virtual_memory(args),
        NtSyscall::NtFreeVirtualMemory => nt_free_virtual_memory(args),
        NtSyscall::NtWriteFile => nt_write_file(args),
        NtSyscall::NtReadFile => nt_read_file(args),
        NtSyscall::NtClose => nt_close(args),
        NtSyscall::NtTerminateProcess => nt_terminate_process(args),
        NtSyscall::NtQuerySystemInformation => nt_query_system_information(args),
        NtSyscall::NtQueryVirtualMemory => nt_query_virtual_memory(args),
        NtSyscall::NtQueryInformationProcess => nt_query_information_process(args),
        NtSyscall::NtRaiseException => nt_raise_exception(args),
        NtSyscall::NtOpenKey => crate::reg::nt_open_key(args),
        NtSyscall::NtEnumerateValueKey => crate::reg::nt_enumerate_value_key(args),
        NtSyscall::NtQueryKey => crate::reg::nt_query_key(args),
        NtSyscall::NtQueryValueKey => crate::reg::nt_query_value_key(args),
        NtSyscall::NtCreateKey => crate::reg::nt_create_key(args),
        NtSyscall::NtEnumerateKey => crate::reg::nt_enumerate_key(args),
        NtSyscall::NtSetValueKey => crate::reg::nt_set_value_key(args),
        NtSyscall::NtDeleteValueKey => crate::reg::nt_delete_value_key(args),
        NtSyscall::NtDeviceIoControlFile => nt_device_io_control_file(args),
        NtSyscall::NtInitializeNlsFiles => nt_initialize_nls_files(args),
        NtSyscall::NtQueryInformationFile => nt_query_information_file(args),
        NtSyscall::NtQueryVolumeInformationFile => nt_query_volume_information_file(args),
        NtSyscall::NtUserPeekMessage => crate::win32k::nt_user_peek_message(args),
        NtSyscall::NtUserGetMessage => crate::win32k::nt_user_get_message(args),
        NtSyscall::NtUserPostMessage => crate::win32k::nt_user_post_message(args),
        NtSyscall::NtUserCreateWindowEx => crate::win32k::nt_user_create_window_ex(args),
        NtSyscall::NtUserShowWindow => crate::win32k::nt_user_show_window(args),
        NtSyscall::NtUserSetWindowPos => crate::win32k::nt_user_set_window_pos(args),
        NtSyscall::NtUserDestroyWindow => crate::win32k::nt_user_destroy_window(args),
        NtSyscall::NtUserBeginPaint => crate::win32k::nt_user_begin_paint(args),
        NtSyscall::NtUserGetThreadState => crate::win32k::nt_user_get_thread_state(args),
        NtSyscall::NtUserRegisterWindowMessage => crate::win32k::nt_user_register_window_message(args),
        NtSyscall::NtUserFindExistingCursorIcon => crate::win32k::nt_user_find_existing_cursor_icon(args),
        NtSyscall::NtUserGetDc => crate::win32k::nt_user_get_dc(args),
        NtSyscall::NtUserRegisterClassExWow => crate::win32k::nt_user_register_class_ex_wow(args),
        NtSyscall::NtUserEndPaint => crate::win32k::nt_user_end_paint(args),
        NtSyscall::NtUserSystemParametersInfo => crate::win32k::nt_user_system_parameters_info(args),
        NtSyscall::NtUserDispatchMessage => crate::win32k::nt_user_dispatch_message(args),
        NtSyscall::NtCallbackReturn => nt_callback_return(args),
        NtSyscall::NtGdiCreateCompatibleDc => crate::gdi::nt_gdi_create_compatible_dc(args),
        NtSyscall::NtGdiCreateCompatibleBitmap => crate::gdi::nt_gdi_create_compatible_bitmap(args),
        NtSyscall::NtGdiSelectBitmap => crate::gdi::nt_gdi_select_bitmap(args),
        NtSyscall::NtGdiBitBlt => crate::gdi::nt_gdi_bitblt(args),
        NtSyscall::NtGdiSetPixel => crate::gdi::nt_gdi_set_pixel(args),
        NtSyscall::NtGdiGetPixel => crate::gdi::nt_gdi_get_pixel(args),
        NtSyscall::NtGdiDeleteObjectApp => crate::gdi::nt_gdi_delete_object_app(args),
        NtSyscall::NtGdiCreateDibSection => crate::gdi::nt_gdi_create_dib_section(args),
        NtSyscall::NtGdiExtTextOut => crate::gdi::nt_gdi_ext_text_out(args),
        NtSyscall::NtGdiInit => crate::gdi::nt_gdi_init(args),
        NtSyscall::NtCreateEvent => nt_create_event(args),
        NtSyscall::NtCreateMutant => nt_create_mutant(args),
        NtSyscall::NtCreateSemaphore => nt_create_semaphore(args),
        NtSyscall::NtOpenEvent => nt_open_event(args),
        NtSyscall::NtOpenMutant => nt_open_mutant(args),
        NtSyscall::NtOpenSemaphore => nt_open_semaphore(args),
        NtSyscall::NtSetEvent => nt_set_event(args),
        NtSyscall::NtResetEvent => nt_reset_event(args),
        NtSyscall::NtReleaseMutant => nt_release_mutant(args),
        NtSyscall::NtReleaseSemaphore => nt_release_semaphore(args),
        NtSyscall::NtWaitForSingleObject => nt_wait_for_single_object(args),
        NtSyscall::NtWaitForMultipleObjects => nt_wait_for_multiple_objects(args),
        NtSyscall::NtCreateSection => nt_create_section(args),
        NtSyscall::NtOpenSection => nt_open_section(args),
        NtSyscall::NtMapViewOfSection => nt_map_view_of_section(args),
        NtSyscall::NtUnmapViewOfSection => nt_unmap_view_of_section(args),
        NtSyscall::NtQueryDirectoryFile => nt_query_directory_file(args),
        NtSyscall::NtQueryObject => nt_query_object(args),
        NtSyscall::NtDuplicateObject => nt_duplicate_object(args),
        NtSyscall::NtCreateTimer => nt_create_timer(args),
        NtSyscall::NtSetTimer => nt_set_timer(args),
        NtSyscall::NtCancelTimer => nt_cancel_timer(args),
        NtSyscall::NtCreateThread => nt_create_thread(args),
        NtSyscall::NtTerminateThread => nt_terminate_thread(args),
        NtSyscall::NtQueryInformationThread => nt_query_information_thread(args),
        // No Linux equivalent for a process-object handle in this module.
        NtSyscall::NtOpenProcess => STATUS_NOT_IMPLEMENTED,
        NtSyscall::Unknown(_) => STATUS_NOT_IMPLEMENTED,
    };
    // NornNT post-dispatch: feed the real outcome back for learning.
    // The ordinary handler already ran; the Norn only observes it.
    if let Some(ref ev) = norn_event {
        crate::norn::post_dispatch(ev, nr, args, status);
    }
    status
}

/// Map a host fd to the NT DEVICE_TYPE KernelBase!GetFileType expects.
/// Uses host fstat (x86-64 struct stat, 144 bytes; st_mode u32 at offset
/// 24; S_IFMT = 0o170000). Returns None if fstat fails (bad fd).
fn host_fd_device_type(fd: i32) -> Option<u32> {
    let mut st = [0u8; 144];
    let rc = unsafe { syscall(SYS_FSTAT, fd as c_long, st.as_mut_ptr() as c_long) };
    if rc != 0 {
        return None;
    }
    let mode = u32::from_ne_bytes(st[24..28].try_into().unwrap());
    Some(match mode & 0o170000 {
        0o100000 => 7,    // S_IFREG -> FILE_DEVICE_DISK
        0o020000 => 0x1c, // S_IFCHR -> FILE_DEVICE_SCREEN (console/tty)
        0o010000 => 0x11, // S_IFIFO -> FILE_DEVICE_NAMED_PIPE
        0o140000 => 0x11, // S_IFSOCK -> FILE_DEVICE_NAMED_PIPE (closest)
        0o040000 => 7,    // S_IFDIR -> FILE_DEVICE_DISK
        _ => 0x22,        // FILE_DEVICE_UNKNOWN
    })
}

/// NtQueryInformationFile: arg1 = FileHandle, arg2 = *IoStatusBlock,
/// arg3 = FileInformation (out), arg4 = Length, arg5 (stack) =
/// FileInformationClass. Implements FileTypeInformation (class 4) via
/// host fstat. The kernel FileType is the NT DEVICE_TYPE, which
/// KernelBase!GetFileType maps back to a Win32 FILE_TYPE_* (verified
/// against the winroot KernelBase.dll jump tables: 7 DISK -> 1,
/// 0x11 NAMED_PIPE -> 3, 0x1c SCREEN -> 2, 0x22 UNKNOWN -> error).
///
/// Why: ucrtbase's std-handle init calls GetStdHandle then
/// GetFileType(handle); if GetFileType returns 0 the CRT never stores
/// the handle in __pioinfo, so puts/fflush silently produce no output
/// and test_crt prints nothing. GetFileType issues this syscall.
fn nt_query_information_file(args: NtArgs) -> u64 {
    let iosb = args.arg2 as *mut u64;
    let info = args.arg3 as *mut u8;
    let len = args.arg4 as usize;
    let class = args.stack_arg(0) as u32;
    if iosb.is_null() || info.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // Only FileTypeInformation (4) is implemented; any other class is
    // an invalid info class for this handler.
    if class != 4 {
        return STATUS_INVALID_INFO_CLASS;
    }
    if len < 4 {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let fd = handle_to_fd(args.arg1);
    let devtype = match host_fd_device_type(fd) {
        Some(t) => t,
        None => return STATUS_INVALID_HANDLE,
    };
    unsafe {
        std::ptr::write_unaligned(info as *mut u32, devtype);
        if len >= 8 {
            std::ptr::write_unaligned(info.add(4) as *mut u32, 0);
        }
        *iosb = STATUS_SUCCESS;
        *iosb.add(1) = 4;
    }
    STATUS_SUCCESS
}

/// NtQueryVolumeInformationFile: arg1 = FileHandle, arg2 =
/// *IoStatusBlock, arg3 = FsInformation (out), arg4 = Length, arg5
/// (stack) = FsInformationClass. Implements FileFsDeviceInformation
/// (class 4): FILE_FS_DEVICE_INFORMATION { DeviceType, Characteristics }
/// (8 bytes). The DeviceType is the NT DEVICE_TYPE from host fstat.
///
/// Why: KernelBase!GetFileType does NOT call NtQueryInformationFile —
/// it calls NtQueryVolumeInformationFile(class 4) via ntdll. If that
/// syscall is unimplemented, GetFileType returns 0, ucrtbase's
/// std-handle init never stores the stdout handle in __pioinfo, and
/// puts/fflush silently produce no output.
fn nt_query_volume_information_file(args: NtArgs) -> u64 {
    let iosb = args.arg2 as *mut u64;
    let info = args.arg3 as *mut u8;
    let len = args.arg4 as usize;
    let class = args.stack_arg(0) as u32;
    if iosb.is_null() || info.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // Only FileFsDeviceInformation (4) is implemented.
    if class != 4 {
        return STATUS_INVALID_INFO_CLASS;
    }
    if len < 8 {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let fd = handle_to_fd(args.arg1);
    let devtype = match host_fd_device_type(fd) {
        Some(t) => t,
        None => return STATUS_INVALID_HANDLE,
    };
    unsafe {
        std::ptr::write_unaligned(info as *mut u32, devtype);
        std::ptr::write_unaligned(info.add(4) as *mut u32, 0);
        *iosb = STATUS_SUCCESS;
        *iosb.add(1) = 8;
    }
    STATUS_SUCCESS
}

/// NtInitializeNlsFiles: arg1 = *BaseAddress (out, PVOID), arg2 =
/// *DefaultLocaleId (out, LCID), arg3 = *DefaultCasingTableSize (out,
/// PLARGE_INTEGER, optional). Maps the winroot locale.nls into the
/// guest and returns its base + the default locale (0x409, en-US).
///
/// Why: kernelbase's case-table init (kernelbase+0x4adc4) calls
/// ntdll!RtlGetLocaleFileMappingAddress, which issues this syscall
/// (SSN 0x100) to map locale.nls; without it the init returns 2 and
/// the case tables stay NULL, so GetStringTypeW faults on
/// [kernelbase+0x2b9298] = NULL (live gdb trace,
/// /tmp/kb_newcrash_trace.log; SSN trace /tmp/ctype_diag.log showed
/// exactly one unimplemented SSN, 0x100, between the code-page priming
/// and the failure). The real kernel maps the NLS section; here the
/// loader-owned mapping plays that role — the file is read from the
/// winroot System32 and copied into a fresh anonymous mapping, the
/// same pattern init_nls_tables uses for the code-page files. The
/// mapping is cached: repeated calls return the same base, matching
/// the real RtlGetLocaleFileMappingAddress caching.
fn nt_initialize_nls_files(args: NtArgs) -> u64 {
    if args.arg1 == 0 || args.arg2 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let base = LOCALE_NLS_BASE.load(Ordering::SeqCst);
    let base = if base != 0 {
        base
    } else {
        let system32 = match SYSTEM32_PATH.get() {
            Some(p) => p,
            None => return STATUS_UNSUCCESSFUL,
        };
        let path = format!("{}/locale.nls", system32);
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(_) => return STATUS_OBJECT_NAME_NOT_FOUND,
        };
        let len = (data.len() + 0xfff) & !0xfff;
        let mem = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if mem == MAP_FAILED {
            return STATUS_NO_MEMORY;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), mem as *mut u8, data.len());
        }
        let base = mem as u64;
        LOCALE_NLS_BASE.store(base, Ordering::SeqCst);
        LOCALE_NLS_SIZE.store(len as u64, Ordering::SeqCst);
        base
    };
    // Publish the mapping base and the default locale (0x409 en-US,
    // verified from the winroot registry, InstallLanguage=0409). The
    // third out-param is the view size, written only if the caller
    // passed a pointer (the case-table init passes NULL).
    unsafe {
        std::ptr::write_unaligned(args.arg1 as *mut u64, base);
        std::ptr::write_unaligned(args.arg2 as *mut u32, 0x409);
        if args.arg3 != 0 {
            std::ptr::write_unaligned(
                args.arg3 as *mut u64,
                LOCALE_NLS_SIZE.load(Ordering::SeqCst),
            );
        }
    }
    STATUS_SUCCESS
}

/// NtQuerySystemInformation: arg1 = SystemInformationClass (ULONG),
/// arg2 = SystemInformation (PVOID out), arg3 = SystemInformationLength
/// (ULONG), arg4 = *ReturnLength (PULONG, optional). Only
/// SystemBasicInformation (class 0) is served; anything else returns
/// STATUS_NOT_IMPLEMENTED. Values match the host: i7-3770K, 8 logical
/// processors, 16 GiB RAM, 4 KiB pages, 64 KiB allocation granularity.
/// SYSTEM_BASIC_INFORMATION (x64, sizeof 0x40): Reserved@0x00,
/// TimerResolution@0x04, PageSize@0x08, NumberOfPhysicalPages@0x0C,
/// LowestPhysicalPageNumber@0x10, HighestPhysicalPageNumber@0x14,
/// AllocationGranularity@0x18, MinimumUserModeAddress@0x20,
/// MaximumUserModeAddress@0x28, ActiveProcessorsAffinityMask@0x30,
/// NumberOfProcessors@0x38.
fn nt_query_system_information(args: NtArgs) -> u64 {
    const SYSTEM_BASIC_INFORMATION: u64 = 0;
    const INFO_SIZE: u64 = 0x40;
    if args.arg1 != SYSTEM_BASIC_INFORMATION {
        return STATUS_NOT_IMPLEMENTED;
    }
    if args.arg2 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if args.arg3 < INFO_SIZE {
        if args.arg4 != 0 {
            unsafe { std::ptr::write_unaligned(args.arg4 as *mut u32, INFO_SIZE as u32) };
        }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    unsafe {
        let out = args.arg2 as *mut u8;
        std::ptr::write_unaligned(out.add(0x00) as *mut u32, 0);
        std::ptr::write_unaligned(out.add(0x04) as *mut u32, 156250);
        std::ptr::write_unaligned(out.add(0x08) as *mut u32, 4096);
        std::ptr::write_unaligned(out.add(0x0C) as *mut u32, 4194304);
        std::ptr::write_unaligned(out.add(0x10) as *mut u32, 0);
        std::ptr::write_unaligned(out.add(0x14) as *mut u32, 4194303);
        std::ptr::write_unaligned(out.add(0x18) as *mut u32, 65536);
        std::ptr::write_unaligned(out.add(0x20) as *mut u64, 0x10000);
        std::ptr::write_unaligned(out.add(0x28) as *mut u64, 0x00007FFFFFFFFFFF);
        std::ptr::write_unaligned(out.add(0x30) as *mut u64, 0xFF);
        std::ptr::write_unaligned(out.add(0x38) as *mut u8, 8);
        if args.arg4 != 0 {
            std::ptr::write_unaligned(args.arg4 as *mut u32, INFO_SIZE as u32);
        }
    }
    STATUS_SUCCESS
}

/// NT handles in this module are Linux fds (NtCreateFile returns the host
/// fd as the handle). Map a handle to an fd: 1/2 are stdout/stderr by
/// convention; anything else is used as-is.
fn handle_to_fd(handle: u64) -> i32 {
    handle as i32
}

/// NtWriteFile: arg1 = FileHandle, arg5 = *IoStatusBlock,
/// arg6 = Buffer, arg7 = Length (stack args). Translates to host write().
/// Fills IoStatusBlock = [Status, Information(bytes written)] if given.
fn nt_write_file(args: NtArgs) -> u64 {
    let fd = handle_to_fd(args.arg1);
    let buf = args.stack_arg(1) as *const u8;
    let len = (args.stack_arg(2) as u32) as usize;
    let iosb = args.stack_arg(0) as *mut u64;
    if buf.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let n = unsafe { syscall(SYS_WRITE, fd as c_long, buf as c_long, len as c_long) };
    if n < 0 {
        return errno_to_ntstatus(errno());
    }
    if !iosb.is_null() {
        unsafe {
            *iosb = STATUS_SUCCESS;
            *iosb.add(1) = n as u64;
        }
    }
    STATUS_SUCCESS
}

/// NtReadFile: arg1 = FileHandle, arg5 = *IoStatusBlock,
/// arg6 = Buffer, arg7 = Length (stack args). Translates to host read().
fn nt_read_file(args: NtArgs) -> u64 {
    let fd = handle_to_fd(args.arg1);
    let buf = args.stack_arg(1) as *mut u8;
    let len = (args.stack_arg(2) as u32) as usize;
    let iosb = args.stack_arg(0) as *mut u64;
    if buf.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let n = unsafe { syscall(SYS_READ, fd as c_long, buf as c_long, len as c_long) };
    if n < 0 {
        return errno_to_ntstatus(errno());
    }
    if !iosb.is_null() {
        unsafe {
            *iosb = STATUS_SUCCESS;
            *iosb.add(1) = n as u64;
        }
    }
    STATUS_SUCCESS
}

/// NtClose: arg1 = Handle. Translates to host close(). Handles 0/1/2
/// (host stdio) are never closed — closing them would kill the host's own
/// terminal, so return success without doing it.
fn nt_close(args: NtArgs) -> u64 {
    // Object-manager handles close through the object manager. The
    // ob check falls through for pseudo-handles (-1/-2) and any handle
    // the table does not hold, so guest code that never created an ob
    // object sees no behavior change.
    if crate::ob::is_ob_handle(args.arg1) {
        return crate::ob::close_handle_global(args.arg1);
    }
    let fd = handle_to_fd(args.arg1);
    if fd <= 2 {
        return STATUS_SUCCESS;
    }
    if let Ok(mut m) = PENDING_DIR_ENTRIES.lock() {
        m.remove(&(fd as u64));
    }
    let rc = unsafe { syscall(SYS_CLOSE, fd as c_long) };
    if rc != 0 {
        return errno_to_ntstatus(errno());
    }
    STATUS_SUCCESS
}

/// NtTerminateProcess: arg1 = ProcessHandle (-1 = current, ignored),
/// arg2 = ExitStatus. Exits the process via exit_group. Never returns.
fn nt_terminate_process(args: NtArgs) -> u64 {
    let status = args.arg2 as c_long;
    unsafe {
        syscall(SYS_EXIT_GROUP, status);
    }
    STATUS_SUCCESS // unreachable
}

/// NtQuerySystemTime: arg1 = *LARGE_INTEGER (out). Writes the current time
/// as a Windows FILETIME (100ns intervals since 1601-01-01).
fn nt_query_system_time(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    let rc = unsafe { clock_gettime(CLOCK_REALTIME, &mut ts) };
    if rc != 0 {
        return STATUS_UNSUCCESSFUL;
    }
    let ft: u64 = ((ts.tv_sec as u64).wrapping_add(11644473600)).wrapping_mul(10_000_000)
        .wrapping_add(ts.tv_nsec as u64 / 100);
    unsafe {
        *(args.arg1 as *mut u64) = ft;
    }
    STATUS_SUCCESS
}

/// NtDelayExecution: arg1 = Alertable (ignored), arg2 = *DelayInterval.
/// Interval is in 100ns units; negative = relative. Absolute intervals
/// are not implemented in this module.
fn nt_delay_execution(args: NtArgs) -> u64 {
    if args.arg2 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let interval = unsafe { *(args.arg2 as *const i64) };
    if interval >= 0 {
        return STATUS_NOT_IMPLEMENTED;
    }
    let ns: u64 = ((-(interval as i128)) as u64).wrapping_mul(100);
    let req = Timespec {
        tv_sec: (ns / 1_000_000_000) as i64,
        tv_nsec: (ns % 1_000_000_000) as i64,
    };
    let rc = unsafe { nanosleep(&req, std::ptr::null_mut()) };
    if rc != 0 {
        return STATUS_UNSUCCESSFUL;
    }
    STATUS_SUCCESS
}

// ------------------------------------------------------------------ Sync / section
//
// NtCreateEvent / NtCreateMutant / NtCreateSemaphore / NtOpen* /
// NtSetEvent / NtResetEvent / NtReleaseMutant / NtReleaseSemaphore /
// NtWaitForSingleObject / NtWaitForMultipleObjects / NtCreateSection /
// NtMapViewOfSection / NtUnmapViewOfSection.
//
// Handles are ob handles (object manager). Waits poll with nanosleep
// (1 ms) so a blocking wait does not spin. The dispatcher runs with the
// SUD selector allowing Linux syscalls (same as NtDelayExecution).

const WAIT_OBJECT_0: u64 = 0x0000_0000;
const STATUS_MUTANT_NOT_OWNED: u64 = 0xC000_0046;
const STATUS_SEMAPHORE_LIMIT_EXCEEDED: u64 = 0xC000_0047;

fn sleep_ms(ms: u64) {
    let req = Timespec {
        tv_sec: (ms / 1000) as i64,
        tv_nsec: ((ms % 1000) * 1_000_000) as i64,
    };
    unsafe {
        nanosleep(&req, std::ptr::null_mut());
    }
}

/// Current FILETIME (100ns since 1601), realtime clock: the same
/// clock NtQuerySystemTime reports, so absolute timer due times
/// compare against the time the guest itself can read.
fn now_filetime() -> i64 {
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    let _ = unsafe { clock_gettime(CLOCK_REALTIME, &mut ts) };
    unix_to_filetime(ts.tv_sec, ts.tv_nsec)
}

/// Fold an expired deadline into `signaled`. Periodic timers
/// advance the deadline past `now` (missed periods coalesce into
/// one signal, as NT does not queue expirations). Returns the
/// signaled state. Caller holds obj.data.
fn timer_refresh(signaled: &mut bool, deadline: &mut Option<i64>, period_ms: u32, now: i64) -> bool {
    if let Some(d) = *deadline {
        if now >= d {
            *signaled = true;
            if period_ms > 0 {
                let step = period_ms as i64 * 10_000;
                let missed = (now - d) / step + 1;
                *deadline = Some(d + missed * step);
            } else {
                *deadline = None;
            }
        }
    }
    *signaled
}

fn obj_signaled(obj: &std::sync::Arc<crate::ob::Object>, tid: u64) -> bool {
    let mut data = obj.data.lock().unwrap();
    match &mut *data {
        crate::ob::ObjectData::Event { signaled, .. } => *signaled,
        crate::ob::ObjectData::Mutant { owner, .. } => match *owner {
            None => true,
            Some(o) => o == tid,
        },
        crate::ob::ObjectData::Semaphore { count, .. } => *count > 0,
        crate::ob::ObjectData::Timer { signaled, deadline, period_ms, .. } =>
            timer_refresh(signaled, deadline, *period_ms, now_filetime()),
        crate::ob::ObjectData::IoCompletion { port } => port.is_signaled(),
        _ => true,
    }
}

fn obj_try_acquire(obj: &std::sync::Arc<crate::ob::Object>, tid: u64) -> bool {
    let mut data = obj.data.lock().unwrap();
    match &mut *data {
        crate::ob::ObjectData::Event {
            signaled,
            manual_reset,
        } => {
            if *signaled {
                if !*manual_reset {
                    *signaled = false;
                }
                true
            } else {
                false
            }
        }
        crate::ob::ObjectData::Mutant { owner, count } => match *owner {
            None => {
                *owner = Some(tid);
                *count = 1;
                true
            }
            Some(o) if o == tid => {
                *count += 1;
                true
            }
            Some(_) => false,
        },
        crate::ob::ObjectData::Semaphore { count, .. } => {
            if *count > 0 {
                *count -= 1;
                true
            } else {
                false
            }
        }
        crate::ob::ObjectData::Timer { signaled, manual, deadline, period_ms } => {
            // Synchronization timer auto-resets on acquire (like an
            // auto-reset event); notification timer stays signaled.
            if timer_refresh(signaled, deadline, *period_ms, now_filetime()) {
                if !*manual {
                    *signaled = false;
                }
                true
            } else {
                false
            }
        }
        // Waiting on a port handle observes signaled state; it
        // never dequeues a packet (NtRemoveIoCompletion does).
        crate::ob::ObjectData::IoCompletion { port } => port.is_signaled(),
        _ => true,
    }
}

fn wait_timeout(timeout_ptr: u64) -> (bool, Option<u64>) {
    if timeout_ptr == 0 {
        return (false, None);
    }
    let t = unsafe { *(timeout_ptr as *const i64) };
    if t == 0 {
        (true, Some(0))
    } else if t < 0 {
        let ms = ((-t as i128) / 10_000) as u64;
        (false, Some(ms))
    } else {
        (false, None)
    }
}

/// Parse OBJECT_ATTRIBUTES into (RootDirectory handle, name).
/// Null attrs / null-or-empty ObjectName = unnamed (Ok(None)), which
/// is legal for NtCreate*. The name is copied out of guest memory.
pub(crate) fn object_attrs_name(ptr: u64) -> Result<Option<(u64, String)>, u64> {
    if ptr == 0 {
        return Ok(None);
    }
    let attrs = unsafe { &*(ptr as *const ObjectAttributes) };
    if attrs.object_name.is_null() {
        return Ok(None);
    }
    match read_unicode_string(attrs.object_name) {
        Some(name) if !name.is_empty() => Ok(Some((attrs.root_directory, name))),
        Some(_) => Ok(None),
        None => Err(STATUS_INVALID_PARAMETER),
    }
}

fn linux_tid() -> u32 {
    // SYS_gettid (x86_64). ntsync mutant ownership is keyed by the
    // Linux TID; the table mirror keeps the win32k thread id.
    unsafe { syscall(186) as u32 }
}

/// Create-or-open one sync object through the Object Manager: the
/// single identity authority. Named-existing returns a new handle
/// to the same object + STATUS_OBJECT_NAME_EXISTS and creates NO
/// backend fd; fresh objects get their backend fd attached to the
/// Object itself (closed on last reference). Backend failure rolls
/// the creation back (handle closed, name removed) so no nameless
/// half-object survives. All under the manager lock: two racing
/// creates of one name cannot mint two objects or two fds.
fn create_sync_object(
    ty: crate::ob::ObjectType,
    desired: u32,
    attrs_ptr: u64,
    data: crate::ob::ObjectData,
    backend: impl FnOnce() -> (u32, i32),
    keep_fd_only_on_ntsync: bool,
) -> (u64, u64) {
    let named = match object_attrs_name(attrs_ptr) {
        Ok(v) => v,
        Err(s) => return (s, 0),
    };
    let mut mgr = crate::ob::manager().lock().unwrap();
    let root_obj;
    let (root, name) = match &named {
        Some((root_handle, name)) => {
            if *root_handle != 0 {
                match mgr.reference_by_handle(*root_handle) {
                    Some(o) if o.ty == crate::ob::ObjectType::Directory => {
                        root_obj = o;
                        (Some(&root_obj), Some(name.as_str()))
                    }
                    Some(_) => return (STATUS_OBJECT_TYPE_MISMATCH, 0),
                    None => return (STATUS_INVALID_HANDLE, 0),
                }
            } else {
                (None, Some(name.as_str()))
            }
        }
        None => (None, None),
    };
    let (handle, obj, existed) =
        match mgr.create_or_open_object(root, ty, name, data, desired) {
            Ok(v) => v,
            Err(s) => return (s, 0),
        };
    if existed {
        return (STATUS_OBJECT_NAME_EXISTS, handle);
    }
    let (status, fd) = backend();
    if status != STATUS_SUCCESS as u32 {
        let _ = mgr.close_handle(handle);
        return (status as u64, 0);
    }
    if fd >= 0 {
        let ntsync_live = crate::ntsync_backend::selection().backend
            == crate::ntsync_backend::SyncBackend::Ntsync;
        if keep_fd_only_on_ntsync && !ntsync_live {
            // Eventfd fallback: table state is authoritative, so the
            // fd is not kept as a second, divergent state store.
            unsafe { syscall(SYS_CLOSE, fd as c_long) };
        } else if let Err(fd) = obj.attach_backend_fd(fd) {
            unsafe { syscall(SYS_CLOSE, fd as c_long) };
        }
    }
    (STATUS_SUCCESS, handle)
}

fn write_handle_out(ptr: u64, status: u64, handle: u64) -> u64 {
    unsafe {
        *(ptr as *mut u64) = handle;
    }
    status
}

fn nt_create_event(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let event_type = args.arg4 as u32;
    if event_type > 1 {
        return STATUS_INVALID_PARAMETER;
    }
    let initial_state = args.stack_arg(0) != 0;
    let manual_reset = event_type == 0;
    let (status, handle) = create_sync_object(
        crate::ob::ObjectType::Event,
        args.arg2 as u32,
        args.arg3,
        crate::ob::ObjectData::Event {
            signaled: initial_state,
            manual_reset,
        },
        || crate::ntsync_backend::create_event(manual_reset, initial_state),
        true,
    );
    write_handle_out(args.arg1, status, handle)
}

fn nt_create_mutant(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let initial_owner = args.arg4 != 0;
    let tid = crate::win32k::current_thread_id();
    let (owner, count) = if initial_owner {
        (Some(tid), 1u32)
    } else {
        (None, 0u32)
    };
    let (status, handle) = create_sync_object(
        crate::ob::ObjectType::Mutant,
        args.arg2 as u32,
        args.arg3,
        crate::ob::ObjectData::Mutant { owner, count },
        || crate::ntsync_backend::create_mutant(initial_owner, linux_tid()),
        false,
    );
    write_handle_out(args.arg1, status, handle)
}

fn nt_create_semaphore(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let initial = args.arg4 as i32;
    let maximum = args.stack_arg(0) as i32;
    if maximum <= 0 || initial < 0 || initial > maximum {
        return STATUS_INVALID_PARAMETER;
    }
    let (status, handle) = create_sync_object(
        crate::ob::ObjectType::Semaphore,
        args.arg2 as u32,
        args.arg3,
        crate::ob::ObjectData::Semaphore {
            count: initial,
            maximum,
        },
        || crate::ntsync_backend::create_semaphore(initial, maximum),
        false,
    );
    write_handle_out(args.arg1, status, handle)
}

/// NtOpenEvent/Mutant/Semaphore (Handle*, DesiredAccess,
/// ObjectAttributes*): typed, access-checked open of the existing
/// named object -- a new handle to the same identity, or
/// STATUS_OBJECT_NAME_NOT_FOUND / TYPE_MISMATCH / ACCESS_DENIED
/// with no handle allocated.
fn nt_open_sync(args: NtArgs, ty: crate::ob::ObjectType) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let named = match object_attrs_name(args.arg3) {
        Ok(Some(v)) => v,
        Ok(None) => return STATUS_INVALID_PARAMETER,
        Err(s) => return s,
    };
    let mut mgr = crate::ob::manager().lock().unwrap();
    let root_obj;
    let root = if named.0 != 0 {
        match mgr.reference_by_handle(named.0) {
            Some(o) if o.ty == crate::ob::ObjectType::Directory => {
                root_obj = o;
                Some(&root_obj)
            }
            Some(_) => return STATUS_OBJECT_TYPE_MISMATCH,
            None => return STATUS_INVALID_HANDLE,
        }
    } else {
        None
    };
    match mgr.open_relative(root, &named.1, Some(ty), args.arg2 as u32, true) {
        Ok((handle, _obj)) => write_handle_out(args.arg1, STATUS_SUCCESS, handle),
        Err(s) => s,
    }
}

fn nt_open_event(args: NtArgs) -> u64 {
    nt_open_sync(args, crate::ob::ObjectType::Event)
}

fn nt_open_mutant(args: NtArgs) -> u64 {
    nt_open_sync(args, crate::ob::ObjectType::Mutant)
}

fn nt_open_semaphore(args: NtArgs) -> u64 {
    nt_open_sync(args, crate::ob::ObjectType::Semaphore)
}

/// Mirror ntsync kernel state back into the table after a backend
/// operation, so table readers (waits on mixed handle sets, query
/// shapes) see the same object state the kernel holds.
fn mirror_sync_state(obj: &std::sync::Arc<crate::ob::Object>) {
    let fd = obj.backend_fd();
    if fd < 0 {
        return;
    }
    let mut data = obj.data.lock().unwrap();
    match &mut *data {
        crate::ob::ObjectData::Event { signaled, manual_reset } => {
            if let Some((manual, sig)) = crate::ntsync_backend::read_event(fd) {
                *manual_reset = manual;
                *signaled = sig;
            }
        }
        crate::ob::ObjectData::Semaphore { count, maximum } => {
            if let Some((c, max)) = crate::ntsync_backend::read_semaphore(fd) {
                *count = c as i32;
                *maximum = max as i32;
            }
        }
        crate::ob::ObjectData::Mutant { count, .. } => {
            if let Some((_s, _owner, c)) = crate::ntsync_backend::read_mutant(fd) {
                *count = c;
            }
        }
        _ => {}
    }
}

fn nt_set_event(args: NtArgs) -> u64 {
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Event {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    if obj.backend_fd() >= 0 {
        let prev = match &*obj.data.lock().unwrap() {
            crate::ob::ObjectData::Event { signaled, .. } => *signaled as i32,
            _ => 0,
        };
        let s = crate::ntsync_backend::set_event(obj.backend_fd());
        if s != STATUS_SUCCESS as u32 {
            return s as u64;
        }
        mirror_sync_state(&obj);
        if args.arg2 != 0 {
            unsafe { *(args.arg2 as *mut i32) = prev; }
        }
        return STATUS_SUCCESS;
    }
    let mut data = obj.data.lock().unwrap();
    if let crate::ob::ObjectData::Event { signaled, .. } = &mut *data {
        let prev = *signaled as i32;
        *signaled = true;
        if args.arg2 != 0 {
            unsafe {
                *(args.arg2 as *mut i32) = prev;
            }
        }
        STATUS_SUCCESS
    } else {
        STATUS_OBJECT_TYPE_MISMATCH
    }
}

fn nt_reset_event(args: NtArgs) -> u64 {
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Event {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    if obj.backend_fd() >= 0 {
        let prev = match &*obj.data.lock().unwrap() {
            crate::ob::ObjectData::Event { signaled, .. } => *signaled as i32,
            _ => 0,
        };
        let s = crate::ntsync_backend::clear_event(obj.backend_fd());
        if s != STATUS_SUCCESS as u32 {
            return s as u64;
        }
        mirror_sync_state(&obj);
        if args.arg2 != 0 {
            unsafe { *(args.arg2 as *mut i32) = prev; }
        }
        return STATUS_SUCCESS;
    }
    let mut data = obj.data.lock().unwrap();
    if let crate::ob::ObjectData::Event { signaled, .. } = &mut *data {
        let prev = *signaled as i32;
        *signaled = false;
        if args.arg2 != 0 {
            unsafe {
                *(args.arg2 as *mut i32) = prev;
            }
        }
        STATUS_SUCCESS
    } else {
        STATUS_OBJECT_TYPE_MISMATCH
    }
}

fn nt_release_mutant(args: NtArgs) -> u64 {
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Mutant {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    let tid = crate::win32k::current_thread_id();
    if obj.backend_fd() >= 0 {
        if let Some((s, prev)) =
            crate::ntsync_backend::unlock_mutant(obj.backend_fd(), linux_tid())
        {
            if s != STATUS_SUCCESS as u32 {
                return s as u64;
            }
            {
                let mut data = obj.data.lock().unwrap();
                if let crate::ob::ObjectData::Mutant { owner, count } = &mut *data {
                    *count = prev.saturating_sub(1);
                    if *count == 0 {
                        *owner = None;
                    }
                }
            }
            if args.arg2 != 0 {
                unsafe { *(args.arg2 as *mut u32) = prev; }
            }
            return STATUS_SUCCESS;
        }
    }
    let mut data = obj.data.lock().unwrap();
    if let crate::ob::ObjectData::Mutant { owner, count } = &mut *data {
        match *owner {
            Some(o) if o == tid => {
                let prev = *count;
                if *count > 0 {
                    *count -= 1;
                }
                if *count == 0 {
                    *owner = None;
                }
                if args.arg2 != 0 {
                    unsafe {
                        *(args.arg2 as *mut u32) = prev;
                    }
                }
                STATUS_SUCCESS
            }
            _ => STATUS_MUTANT_NOT_OWNED,
        }
    } else {
        STATUS_OBJECT_TYPE_MISMATCH
    }
}

fn nt_release_semaphore(args: NtArgs) -> u64 {
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Semaphore {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    let release = args.arg2 as i32;
    if release <= 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if obj.backend_fd() >= 0 {
        if let Some((s, prev)) =
            crate::ntsync_backend::release_semaphore(obj.backend_fd(), release)
        {
            if s != STATUS_SUCCESS as u32 {
                return s as u64;
            }
            mirror_sync_state(&obj);
            if args.arg3 != 0 {
                unsafe { *(args.arg3 as *mut i32) = prev as i32; }
            }
            return STATUS_SUCCESS;
        }
    }
    let mut data = obj.data.lock().unwrap();
    if let crate::ob::ObjectData::Semaphore { count, maximum } = &mut *data {
        let prev = *count;
        let new = *count as i64 + release as i64;
        if new > *maximum as i64 {
            return STATUS_SEMAPHORE_LIMIT_EXCEEDED;
        }
        *count = new as i32;
        if args.arg3 != 0 {
            unsafe {
                *(args.arg3 as *mut i32) = prev;
            }
        }
        STATUS_SUCCESS
    } else {
        STATUS_OBJECT_TYPE_MISMATCH
    }
}

// --- NSPA priority-inheritance wiring for the wait paths ---
//
// The ob.rs PI registry (pi_wait_begin / pi_aggregate_wait_begin /
// pi_wait_end) only computes effective priority; registering the
// waiter here is what makes a blocked wait actually boost the mutant
// owner. Registration is per-object, not per-owner, and
// pi_effective_priority reads the owner out of obj.data at query
// time, so if ownership changes hands while this thread stays
// blocked the new owner inherits automatically -- no re-registration
// in the poll loop.
//
// Lock order: manager lock -> obj.data, everywhere. pi_wait_begin /
// pi_effective_priority take obj.data under the manager lock, and
// create_sync_object already holds the manager lock across
// create_or_open_object (which locks directory obj.data). The wait
// paths never invert it: obj_try_acquire / obj_signaled take obj.data
// alone and never touch the manager, and this guard takes the manager
// lock only for the brief register/unregister, never across the
// sleep or the ntsync kernel wait -- holding it across a block would
// deadlock every other thread's handle resolution.
//
// Waiter priority is thread_base_priority(tid): win32k has no NT
// thread-priority source (current_thread_id is identity only), so
// nothing is invented here. Consequence: a waiter that is itself
// boosted/inheriting does not propagate transitively yet.
//
// Boost decay is deliberately NOT wired to wait completion: the
// boost channel is explicit (NtSetEventBoostPriority shape) and NT
// decays it as the boosted thread runs, not when some wait ends.
// Decaying the waiter (or the owner) here would eat an unrelated
// explicit boost. decay_boost stays an explicit call for whoever
// owns that policy.
//
// One blocked wait per thread, so pi_wait_end(tid) on guard drop
// removes exactly this wait's registrations on every exit path:
// acquired, timeout, no_wait, and invalid handle (including a handle
// closed mid-wait, which the poll loop sees on re-resolve).
struct PiWaitGuard {
    tid: u64,
}

impl PiWaitGuard {
    fn new(tid: u64) -> PiWaitGuard {
        PiWaitGuard { tid }
    }

    /// Register this thread waiting on one object, before blocking.
    fn begin_single(&self, obj: &std::sync::Arc<crate::ob::Object>) {
        let mut mgr = crate::ob::manager().lock().unwrap();
        let prio = mgr.thread_base_priority(self.tid);
        mgr.pi_wait_begin(obj, self.tid, prio);
    }

    /// Register this thread waiting on many objects, before blocking.
    /// WAIT_ALL uses the aggregate registration: every owner must
    /// release before the wait can complete, so every owner inherits.
    /// WAIT_ANY registers on all objects too, which over-boosts: only
    /// one object needs to signal, but which one is unknowable in
    /// advance, so all owners inherit until the wait ends. That is
    /// the conservative direction (temporary over-boost, never a
    /// priority inversion left unboosted).
    fn begin_multiple(
        &self,
        objs: &[std::sync::Arc<crate::ob::Object>],
        wait_all: bool,
    ) {
        let mut mgr = crate::ob::manager().lock().unwrap();
        let prio = mgr.thread_base_priority(self.tid);
        if wait_all {
            mgr.pi_aggregate_wait_begin(objs, self.tid, prio);
        } else {
            for obj in objs {
                mgr.pi_wait_begin(obj, self.tid, prio);
            }
        }
    }
}

impl Drop for PiWaitGuard {
    fn drop(&mut self) {
        crate::ob::manager().lock().unwrap().pi_wait_end(self.tid);
    }
}

fn nt_wait_for_single_object(args: NtArgs) -> u64 {
    let handle = args.arg1;
    let tid = crate::win32k::current_thread_id();
    // Dropped on every return below: pi_wait_end(tid).
    let pi = PiWaitGuard::new(tid);
    // ntsync-backed object: kernel wait (atomic acquire), then
    // mirror. Table-only objects keep the poll loop below.
    if let Some(obj) = crate::ob::resolve_handle_global(handle) {
        pi.begin_single(&obj);
        if obj.backend_fd() >= 0
            && crate::ntsync_backend::selection().backend
                == crate::ntsync_backend::SyncBackend::Ntsync
        {
            let timeout_ptr = if args.arg3 == 0 {
                std::ptr::null()
            } else {
                args.arg3 as *const i64
            };
            let s = crate::ntsync_backend::wait_object(obj.backend_fd(), timeout_ptr);
            if s == STATUS_SUCCESS as u32
                || s == crate::ntsync_backend::STATUS_ABANDONED_WAIT_0
            {
                mirror_sync_state(&obj);
                if obj.ty == crate::ob::ObjectType::Mutant {
                    let mut data = obj.data.lock().unwrap();
                    if let crate::ob::ObjectData::Mutant { owner, count } = &mut *data {
                        *owner = Some(tid);
                        if *count == 0 {
                            *count = 1;
                        }
                    }
                }
            }
            return s as u64;
        }
    }
    let (no_wait, deadline) = wait_timeout(args.arg3);
    let start = std::time::Instant::now();
    loop {
        let obj = match crate::ob::resolve_handle_global(handle) {
            Some(o) => o,
            None => return STATUS_INVALID_HANDLE,
        };
        if obj_try_acquire(&obj, tid) {
            return WAIT_OBJECT_0;
        }
        if no_wait {
            return STATUS_TIMEOUT;
        }
        if let Some(d) = deadline {
            if start.elapsed().as_millis() as u64 >= d {
                return STATUS_TIMEOUT;
            }
        }
        sleep_ms(1);
    }
}

fn nt_wait_for_multiple_objects(args: NtArgs) -> u64 {
    let count = args.arg1 as usize;
    let handles_ptr = args.arg2;
    let wait_type = args.arg3 as u32;
    let (no_wait, deadline) = wait_timeout(args.stack_arg(0));
    let tid = crate::win32k::current_thread_id();
    // Dropped on every return below: pi_wait_end(tid).
    let pi = PiWaitGuard::new(tid);
    if count == 0 || count > 64 || handles_ptr == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let mut handles = [0u64; 64];
    for i in 0..count {
        handles[i] = unsafe { *((handles_ptr as *const u64).add(i)) };
    }
    // Resolve the whole set before blocking: PI registration needs
    // every object up front, and NT validates all handles before the
    // wait starts (an invalid handle later in the array fails the
    // call even if an earlier object is already signaled). The poll
    // loop below still re-resolves per iteration, so a handle closed
    // mid-wait exits STATUS_INVALID_HANDLE and the guard unregisters.
    let mut objs = Vec::with_capacity(count);
    for i in 0..count {
        match crate::ob::resolve_handle_global(handles[i]) {
            Some(obj) => objs.push(obj),
            None => return STATUS_INVALID_HANDLE,
        }
    }
    pi.begin_multiple(&objs, wait_type != 1);
    drop(objs);
    let start = std::time::Instant::now();
    loop {
        if wait_type == 1 {
            for i in 0..count {
                if let Some(obj) = crate::ob::resolve_handle_global(handles[i]) {
                    if obj_try_acquire(&obj, tid) {
                        return WAIT_OBJECT_0 + i as u64;
                    }
                } else {
                    return STATUS_INVALID_HANDLE;
                }
            }
        } else {
            let mut all = true;
            for i in 0..count {
                match crate::ob::resolve_handle_global(handles[i]) {
                    Some(obj) => {
                        if !obj_signaled(&obj, tid) {
                            all = false;
                            break;
                        }
                    }
                    None => return STATUS_INVALID_HANDLE,
                }
            }
            if all {
                for i in 0..count {
                    if let Some(obj) = crate::ob::resolve_handle_global(handles[i]) {
                        let _ = obj_try_acquire(&obj, tid);
                    }
                }
                return WAIT_OBJECT_0;
            }
        }
        if no_wait {
            return STATUS_TIMEOUT;
        }
        if let Some(d) = deadline {
            if start.elapsed().as_millis() as u64 >= d {
                return STATUS_TIMEOUT;
            }
        }
        sleep_ms(1);
    }
}

fn nt_create_section(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let max_size_ptr = args.arg4;
    let size = if max_size_ptr == 0 {
        0u64
    } else {
        (unsafe { *(max_size_ptr as *const i64) }) as u64
    };
    let file = args.stack_arg(2);
    let (handle, _obj) = {
        let mut mgr = crate::ob::manager().lock().unwrap();
        match mgr.create_object(
            crate::ob::ObjectType::Section,
            None,
            crate::ob::ObjectData::Section { size, file },
        ) {
            Ok((h, o)) => (h, o),
            Err(s) => return s,
        }
    };
    unsafe {
        *(args.arg1 as *mut u64) = handle;
    }
    STATUS_SUCCESS
}

fn nt_open_section(_args: NtArgs) -> u64 {
    STATUS_OBJECT_NAME_NOT_FOUND
}

fn nt_map_view_of_section(args: NtArgs) -> u64 {
    let section_handle = args.arg1;
    let base_ptr = args.arg3;
    let view_size_ptr = args.stack_arg(2);
    let win_protect = args.stack_arg(5) as u32;
    if base_ptr == 0 || view_size_ptr == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let obj = match crate::ob::resolve_handle_global(section_handle) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Section {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    let (sec_size, sec_file) = {
        let data = obj.data.lock().unwrap();
        match &*data {
            crate::ob::ObjectData::Section { size, file } => (*size, *file),
            _ => return STATUS_OBJECT_TYPE_MISMATCH,
        }
    };
    let mut view_size = unsafe { *(view_size_ptr as *const u64) };
    if view_size == 0 {
        view_size = sec_size;
    }
    if view_size == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let size = (view_size + 0xFFF) & !0xFFF;
    let prot = match win_protect {
        0x02 => PROT_READ,
        0x04 => PROT_READ | PROT_WRITE,
        0x10 => PROT_EXEC,
        0x20 => PROT_READ | PROT_EXEC,
        0x40 => PROT_READ | PROT_WRITE | PROT_EXEC,
        _ => PROT_READ | PROT_WRITE,
    };
    let base_in = unsafe { *(base_ptr as *const u64) };
    let win_base = GUEST_WINDOW_BASE.load(Ordering::Relaxed);
    let win_size = GUEST_WINDOW_SIZE.load(Ordering::Relaxed);
    if win_base == 0 || win_size == 0 {
        return STATUS_UNSUCCESSFUL;
    }
    let win_end = win_base + win_size;
    let addr: u64 = if base_in == 0 {
        let mut a = (GUEST_BUMP.load(Ordering::Relaxed) + 0xFFF) & !0xFFF;
        loop {
            if a + size > win_end {
                return STATUS_NO_MEMORY;
            }
            match region_overlapping(a, size) {
                Some(end) => {
                    a = (end + 0xFFF) & !0xFFF;
                }
                None => break,
            }
        }
        a
    } else {
        if base_in < win_base || base_in + size > win_end {
            return STATUS_INVALID_ADDRESS;
        }
        if region_overlapping(base_in, size).is_some() {
            return STATUS_CONFLICTING_ADDRESSES;
        }
        base_in
    };
    let fd = if sec_file == 0 || sec_file == u64::MAX {
        -1
    } else {
        sec_file as i32
    };
    let flags = if fd >= 0 { MAP_PRIVATE } else { MAP_PRIVATE | MAP_ANONYMOUS };
    let mapped = unsafe { mmap(addr as *mut c_void, size as usize, prot, flags | MAP_FIXED, fd, 0) };
    if mapped == MAP_FAILED {
        return STATUS_NO_MEMORY;
    }
    region_insert(addr, size);
    let bump = GUEST_BUMP.load(Ordering::Relaxed);
    if addr + size > bump {
        GUEST_BUMP.store(addr + size, Ordering::Relaxed);
    }
    unsafe {
        *(base_ptr as *mut u64) = addr;
        *(view_size_ptr as *mut u64) = size;
    }
    STATUS_SUCCESS
}

fn nt_unmap_view_of_section(args: NtArgs) -> u64 {
    let base = args.arg2;
    if base == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let size = match region_lookup(base) {
        Some(s) => s,
        None => 0x1000,
    };
    let rc = unsafe { syscall(SYS_MUNMAP, base as c_long, size as c_long) };
    if rc != 0 {
        return STATUS_UNSUCCESSFUL;
    }
    region_remove(base);
    STATUS_SUCCESS
}

/// NtQueryDirectoryFile: arg1 = FileHandle (a host fd from NtOpenFile),
/// arg5 (stack 0) = *IoStatusBlock, arg6 (stack 1) = *FileInformation (out),
/// arg7 (stack 2) = Length, arg8 (stack 3) = FileInformationClass,
/// arg9 (stack 4) = ReturnSingleEntry (BOOLEAN), arg10 (stack 5) = FileName
/// filter (ignored — the caller filters), arg11 (stack 6) = RestartScan.
/// Only FileDirectoryInformation (class 1) is implemented. Entries are
/// read via getdents64 and cached per-fd so a batch is not lost when the
/// guest buffer only fits part of it. Returns STATUS_SUCCESS when >= 1
/// entry was written, STATUS_NO_MORE_FILES at end of directory.
fn nt_query_directory_file(args: NtArgs) -> u64 {
    const FILE_DIRECTORY_INFORMATION: u64 = 1;
    let fd = args.arg1;
    let iosb = args.stack_arg(0) as *mut u64;
    let out_buf = args.stack_arg(1) as *mut u8;
    // Stack ULONG/BOOLEAN args arrive with only the low 32 bits / low byte
    // valid (the caller leaves the high bits as stack garbage); truncate.
    let out_len = (args.stack_arg(2) as u32) as usize;
    let info_class = args.stack_arg(3) as u32;
    let single = (args.stack_arg(4) as u8) != 0;
    let restart = (args.stack_arg(6) as u8) != 0;
    if fd == 0 || out_buf.is_null() || out_len == 0 || iosb.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    if info_class as u64 != FILE_DIRECTORY_INFORMATION {
        return STATUS_INVALID_INFO_CLASS;
    }
    if restart {
        unsafe {
            syscall(SYS_LSEEK, fd as c_long, 0, 0);
        }
        if let Ok(mut m) = PENDING_DIR_ENTRIES.lock() {
            m.remove(&fd);
        }
    }
    // Refill the per-fd pending cache from getdents64 when empty.
    let need_refill = match PENDING_DIR_ENTRIES.lock() {
        Ok(m) => !m.contains_key(&fd) || m.get(&fd).map(|v| v.is_empty()).unwrap_or(true),
        Err(_) => true,
    };
    if need_refill {
        let mut raw = [0u8; 8192];
        let n = unsafe {
            syscall(
                SYS_GETDENTS64,
                fd as c_long,
                raw.as_mut_ptr() as c_long,
                raw.len() as c_long,
            )
        };
        if n < 0 {
            let e = errno();
            if e == 9 {
                return STATUS_INVALID_HANDLE; // EBADF
            }
            return errno_to_ntstatus(e);
        }
        if n == 0 {
            unsafe {
                *iosb = STATUS_NO_MORE_FILES;
                *iosb.add(1) = 0;
            }
            return STATUS_NO_MORE_FILES;
        }
        let mut entries: Vec<DirEnt> = Vec::new();
        let mut off = 0usize;
        let total = n as usize;
        while off + 19 <= total {
            let reclen = u16::from_ne_bytes([raw[off + 16], raw[off + 17]]) as usize;
            if reclen == 0 || off + reclen > total {
                break;
            }
            let d_type = raw[off + 18];
            let name_start = off + 19;
            let mut name_end = name_start;
            while name_end < off + reclen && raw[name_end] != 0 {
                name_end += 1;
            }
            let name_bytes = &raw[name_start..name_end];
            let name = String::from_utf8_lossy(name_bytes).into_owned();
            let mut st = LinuxStat {
                st_dev: 0,
                st_ino: 0,
                st_nlink: 0,
                st_mode: 0,
                st_uid: 0,
                st_gid: 0,
                _pad0: 0,
                st_rdev: 0,
                st_size: 0,
                st_blksize: 0,
                st_blocks: 0,
                st_atime: 0,
                st_atime_nsec: 0,
                st_mtime: 0,
                st_mtime_nsec: 0,
                st_ctime: 0,
                st_ctime_nsec: 0,
                _reserved: [0; 3],
            };
            let mut cname = [0u8; 512];
            let nb = name_bytes.len().min(511);
            cname[..nb].copy_from_slice(&name_bytes[..nb]);
            cname[nb] = 0;
            let rc = unsafe {
                syscall(
                    SYS_NEWFSTATAT,
                    fd as c_long,
                    cname.as_ptr() as c_long,
                    &mut st as *mut LinuxStat as c_long,
                    0,
                )
            };
            let (is_dir, size, mtime_s, mtime_ns) = if rc == 0 {
                (
                    (st.st_mode & 0o170000) == 0o040000,
                    if st.st_size < 0 { 0 } else { st.st_size as u64 },
                    st.st_mtime,
                    st.st_mtime_nsec,
                )
            } else {
                (d_type == 4, 0, 0, 0)
            };
            entries.push(DirEnt {
                name,
                is_dir,
                size,
                mtime_secs: mtime_s,
                mtime_nanos: mtime_ns,
            });
            off += reclen;
        }
        if let Ok(mut m) = PENDING_DIR_ENTRIES.lock() {
            m.insert(fd, entries);
        }
    }
    // Fill the guest buffer from the pending cache.
    let mut written = 0usize;
    let mut out_off = 0usize;
    let mut last_entry_off: Option<usize> = None;
    loop {
        let next: Option<DirEnt> = match PENDING_DIR_ENTRIES.lock() {
            Ok(mut m) => m.get_mut(&fd).and_then(|v| {
                if v.is_empty() {
                    None
                } else {
                    Some(v.remove(0))
                }
            }),
            Err(_) => None,
        };
        let ent = match next {
            Some(e) => e,
            None => break,
        };
        let mut name_utf16 = [0u16; 512];
        let name_units = utf8_to_utf16_units(&ent.name, &mut name_utf16);
        let name_bytes = name_units * 2;
        let rec_size = 64 + name_bytes;
        let rec_size_aligned = (rec_size + 7) & !7;
        if out_off + rec_size_aligned > out_len {
            if let Ok(mut m) = PENDING_DIR_ENTRIES.lock() {
                if let Some(v) = m.get_mut(&fd) {
                    v.insert(0, ent);
                }
            }
            break;
        }
        let base = unsafe { out_buf.add(out_off) };
        unsafe {
            std::ptr::write_unaligned(base.add(0) as *mut u32, 0);
            std::ptr::write_unaligned(base.add(4) as *mut u32, 0);
            let ft = unix_to_filetime(ent.mtime_secs, ent.mtime_nanos);
            std::ptr::write_unaligned(base.add(8) as *mut i64, ft);
            std::ptr::write_unaligned(base.add(16) as *mut i64, ft);
            std::ptr::write_unaligned(base.add(24) as *mut i64, ft);
            std::ptr::write_unaligned(base.add(32) as *mut i64, ft);
            std::ptr::write_unaligned(base.add(40) as *mut i64, ent.size as i64);
            std::ptr::write_unaligned(
                base.add(48) as *mut i64,
                ((ent.size + 4095) / 4096 * 4096) as i64,
            );
            let attrs: u32 = if ent.is_dir {
                0x10
            } else {
                0x20 | 0x80
            };
            std::ptr::write_unaligned(base.add(56) as *mut u32, attrs);
            std::ptr::write_unaligned(base.add(60) as *mut u32, name_bytes as u32);
            let name_dst = base.add(64) as *mut u16;
            for i in 0..name_units {
                std::ptr::write_unaligned(name_dst.add(i), name_utf16[i]);
            }
        }
        if let Some(prev) = last_entry_off {
            unsafe {
                let prev_base = out_buf.add(prev);
                std::ptr::write_unaligned(
                    prev_base as *mut u32,
                    (out_off - prev) as u32,
                );
            }
        }
        last_entry_off = Some(out_off);
        out_off += rec_size_aligned;
        written += 1;
        if single {
            break;
        }
    }
    if written == 0 {
        let pending_empty = match PENDING_DIR_ENTRIES.lock() {
            Ok(m) => m.get(&fd).map(|v| v.is_empty()).unwrap_or(true),
            Err(_) => true,
        };
        unsafe {
            if pending_empty {
                *iosb = STATUS_NO_MORE_FILES;
                *iosb.add(1) = 0;
                return STATUS_NO_MORE_FILES;
            }
            *iosb = STATUS_BUFFER_OVERFLOW;
            *iosb.add(1) = 0;
        }
        return STATUS_BUFFER_OVERFLOW;
    }
    unsafe {
        *iosb = STATUS_SUCCESS;
        *iosb.add(1) = out_off as u64;
    }
    STATUS_SUCCESS
}

fn nt_query_object(_args: NtArgs) -> u64 {
    STATUS_NOT_IMPLEMENTED
}

/// NtDuplicateObject(SourceProcess, SourceHandle, TargetProcess,
/// TargetHandle*, DesiredAccess, HandleAttributes, Options).
/// Same-process only (both process handles must be the -1 pseudo
/// handle): a new handle to the same object identity, granted
/// access = source's (DUPLICATE_SAME_ACCESS=2) or the validated
/// DesiredAccess; DUPLICATE_CLOSE_SOURCE=1 closes the source after
/// a successful duplicate. Cross-process is STATUS_NOT_IMPLEMENTED,
/// never a fake handle into another process's table.
fn nt_duplicate_object(args: NtArgs) -> u64 {
    if args.arg4 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if args.arg1 != u64::MAX || args.arg3 != u64::MAX {
        return STATUS_NOT_IMPLEMENTED;
    }
    let desired = args.stack_arg(0) as u32;
    let options = args.stack_arg(2) as u32;
    let mut mgr = crate::ob::manager().lock().unwrap();
    let access = if options & 2 != 0 { None } else { Some(desired) };
    match mgr.duplicate_handle_with_access(args.arg2, access) {
        Ok(handle) => {
            if options & 1 != 0 {
                let _ = mgr.close_handle(args.arg2);
            }
            write_handle_out(args.arg4, STATUS_SUCCESS, handle)
        }
        Err(s) => s,
    }
}

/// NtCreateTimer(Handle*, Access, ObjectAttributes*, TimerType):
/// 0 = NotificationTimer (manual), 1 = SynchronizationTimer
/// (auto-reset). Table-owned: mainline ntsync exposes only
/// event/mutant/semaphore, so no backend fd is attached and the
/// nanokrnl table is the sole authority (labelled, not faked).
fn nt_create_timer(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let timer_type = args.arg4 as u32;
    if timer_type > 1 {
        return STATUS_INVALID_PARAMETER;
    }
    let (status, handle) = create_sync_object(
        crate::ob::ObjectType::Timer,
        args.arg2 as u32,
        args.arg3,
        crate::ob::ObjectData::Timer {
            signaled: false,
            manual: timer_type == 0,
            deadline: None,
            period_ms: 0,
        },
        || (STATUS_SUCCESS as u32, -1),
        false,
    );
    write_handle_out(args.arg1, status, handle)
}

/// NtSetTimer(Handle, DueTime*, ApcRoutine, ApcContext, Resume,
/// PeriodMs, PreviousState*). DueTime: negative = relative 100ns,
/// positive = absolute FILETIME, 0 = immediate. No APC queue
/// exists in the membrane yet, so a non-null ApcRoutine is
/// STATUS_NOT_IMPLEMENTED rather than silently dropped.
fn nt_set_timer(args: NtArgs) -> u64 {
    if args.arg2 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if args.arg3 != 0 {
        return STATUS_NOT_IMPLEMENTED;
    }
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Timer {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    let due = unsafe { *(args.arg2 as *const i64) };
    let now = now_filetime();
    let deadline = if due < 0 {
        now.saturating_add(due.saturating_neg())
    } else {
        due
    };
    let period_ms = args.stack_arg(1) as u32;
    let prev_ptr = args.stack_arg(2);
    let prev = {
        let mut data = obj.data.lock().unwrap();
        match &mut *data {
            crate::ob::ObjectData::Timer { signaled, manual, deadline: dl, period_ms: pm } => {
                let prev = timer_refresh(signaled, dl, *pm, now);
                if *manual {
                    // Period is meaningless for a notification
                    // timer; setting it clears the signaled state.
                    *signaled = false;
                    *pm = 0;
                } else {
                    *pm = period_ms;
                }
                *dl = Some(deadline);
                prev
            }
            _ => return STATUS_OBJECT_TYPE_MISMATCH,
        }
    };
    if prev_ptr != 0 {
        unsafe { *(prev_ptr as *mut u8) = prev as u8; }
    }
    if args.stack_arg(0) != 0 {
        // Resume requested: no power-state resume exists here.
        return STATUS_TIMER_RESUME_IGNORED;
    }
    STATUS_SUCCESS
}

/// NtCancelTimer(Handle, PreviousState*): disarms; the signaled
/// state itself is left as-is and reported as previous state.
fn nt_cancel_timer(args: NtArgs) -> u64 {
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Timer {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    let prev = {
        let mut data = obj.data.lock().unwrap();
        match &mut *data {
            crate::ob::ObjectData::Timer { signaled, deadline, period_ms, .. } => {
                let prev = timer_refresh(signaled, deadline, *period_ms, now_filetime());
                *deadline = None;
                *period_ms = 0;
                prev
            }
            _ => return STATUS_OBJECT_TYPE_MISMATCH,
        }
    };
    if args.arg2 != 0 {
        unsafe { *(args.arg2 as *mut u8) = prev as u8; }
    }
    STATUS_SUCCESS
}


// ------------------------------------------------------------------ IOCP
// NtCreateIoCompletion / NtOpenIoCompletion / NtSetIoCompletion /
// NtRemoveIoCompletion(Ex) / NtQueryIoCompletion. Mainline ntsync
// has no completion-port object, so the nanokrnl queue
// (crate::iocp) is sole authority, labelled there; the eventfd
// doorbell is wakeup-only fallback, never packet storage.
// SSN wiring is deliberately absent: numbers must be read from
// genuine ntdll stubs (build 19045 convention above) and no
// winroot is present in this container -- guessing an SSN would
// dispatch some other syscall's traffic into these handlers.
// Handlers are complete and unit-tested; dispatch() gains the
// five arms when the stub numbers are verified.

fn iocp_port(handle: u64) -> Result<std::sync::Arc<crate::iocp::CompletionPort>, u64> {
    let obj = crate::ob::resolve_handle_global(handle).ok_or(STATUS_INVALID_HANDLE)?;
    if obj.ty != crate::ob::ObjectType::IoCompletion {
        return Err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    let data = obj.data.lock().unwrap();
    match &*data {
        crate::ob::ObjectData::IoCompletion { port } => Ok(port.clone()),
        _ => Err(STATUS_OBJECT_TYPE_MISMATCH),
    }
}

/// NT timeout pointer -> Duration: null = infinite, 0 = poll,
/// negative = relative 100ns, positive = absolute FILETIME.
fn iocp_timeout(ptr: u64) -> Option<std::time::Duration> {
    if ptr == 0 {
        return None;
    }
    let t = unsafe { *(ptr as *const i64) };
    let rel_100ns: i128 = if t < 0 {
        -(t as i128)
    } else {
        (t as i128 - now_filetime() as i128).max(0)
    };
    Some(std::time::Duration::from_nanos((rel_100ns * 100) as u64))
}

/// NtCreateIoCompletion(Handle*, DesiredAccess, ObjectAttributes*,
/// NumberOfConcurrentThreads). Concurrency recorded, not enforced
/// as a gate (crate::iocp documents why).
fn nt_create_io_completion(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let (status, handle) = create_sync_object(
        crate::ob::ObjectType::IoCompletion,
        args.arg2 as u32,
        args.arg3,
        crate::ob::ObjectData::IoCompletion {
            port: crate::iocp::CompletionPort::new(args.arg4 as u32),
        },
        || (STATUS_SUCCESS as u32, -1),
        false,
    );
    write_handle_out(args.arg1, status, handle)
}

/// NtOpenIoCompletion(Handle*, DesiredAccess, ObjectAttributes*):
/// typed open of the existing named port, same identity.
fn nt_open_io_completion(args: NtArgs) -> u64 {
    nt_open_sync(args, crate::ob::ObjectType::IoCompletion)
}

/// NtSetIoCompletion(Handle, KeyContext, ApcContext, IoStatus,
/// IoStatusInformation[stack]).
fn nt_set_io_completion(args: NtArgs) -> u64 {
    let port = match iocp_port(args.arg1) {
        Ok(p) => p,
        Err(s) => return s,
    };
    match port.post(crate::iocp::Completion {
        key_context: args.arg2,
        apc_context: args.arg3,
        status: args.arg4,
        information: args.stack_arg(0),
    }) {
        Ok(()) => STATUS_SUCCESS,
        Err(()) => STATUS_INSUFFICIENT_RESOURCES,
    }
}

/// NtRemoveIoCompletion(Handle, KeyContext*, ApcContext*,
/// IoStatusBlock*, Timeout*). Empty queue at timeout is
/// STATUS_TIMEOUT and writes nothing.
fn nt_remove_io_completion(args: NtArgs) -> u64 {
    if args.arg2 == 0 || args.arg3 == 0 || args.arg4 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let port = match iocp_port(args.arg1) {
        Ok(p) => p,
        Err(s) => return s,
    };
    match port.remove(iocp_timeout(args.stack_arg(0))) {
        Some(pkt) => {
            unsafe {
                *(args.arg2 as *mut u64) = pkt.key_context;
                *(args.arg3 as *mut u64) = pkt.apc_context;
                *(args.arg4 as *mut u64) = pkt.status;
                *((args.arg4 as *mut u64).add(1)) = pkt.information;
            }
            STATUS_SUCCESS
        }
        None => STATUS_TIMEOUT,
    }
}

/// NtRemoveIoCompletionEx(Handle, Entries*, Count, NumRemoved*,
/// Timeout*[stack], Alertable[stack]). Entry is
/// FILE_IO_COMPLETION_INFORMATION {Key, Apc, IoStatusBlock} = 32B.
/// Alertable is refused, not faked (no APC queue; timer precedent).
fn nt_remove_io_completion_ex(args: NtArgs) -> u64 {
    if args.arg2 == 0 || args.arg4 == 0 || args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if args.stack_arg(1) != 0 {
        return STATUS_NOT_IMPLEMENTED;
    }
    let port = match iocp_port(args.arg1) {
        Ok(p) => p,
        Err(s) => return s,
    };
    let batch = port.remove_ex(args.arg3 as usize, iocp_timeout(args.stack_arg(0)));
    unsafe {
        *(args.arg4 as *mut u32) = batch.len() as u32;
        for (i, pkt) in batch.iter().enumerate() {
            let e = (args.arg2 as *mut u64).add(i * 4);
            *e = pkt.key_context;
            *e.add(1) = pkt.apc_context;
            *e.add(2) = pkt.status;
            *e.add(3) = pkt.information;
        }
    }
    if batch.is_empty() {
        STATUS_TIMEOUT
    } else {
        STATUS_SUCCESS
    }
}

/// NtQueryIoCompletion(Handle, InfoClass, Buffer, Length,
/// ReturnLength*). Class 0 (IoCompletionBasicInformation) is
/// {Depth: u32}; other classes are STATUS_INVALID_INFO_CLASS.
fn nt_query_io_completion(args: NtArgs) -> u64 {
    let port = match iocp_port(args.arg1) {
        Ok(p) => p,
        Err(s) => return s,
    };
    if args.arg2 != 0 {
        return STATUS_INVALID_INFO_CLASS;
    }
    if args.stack_arg(0) != 0 {
        unsafe { *(args.stack_arg(0) as *mut u32) = 4; }
    }
    if args.arg3 == 0 || args.arg4 < 4 {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    unsafe { *(args.arg3 as *mut u32) = port.depth() as u32; }
    STATUS_SUCCESS
}

fn nt_create_thread(_args: NtArgs) -> u64 {
    STATUS_NOT_IMPLEMENTED
}

fn nt_terminate_thread(_args: NtArgs) -> u64 {
    STATUS_NOT_IMPLEMENTED
}

fn nt_query_information_thread(_args: NtArgs) -> u64 {
    STATUS_NOT_IMPLEMENTED
}

// ------------------------------------------------------------------ NtCreateFile


/// Encode a Unicode scalar value as UTF-8 into `out`. Returns bytes written.
fn encode_utf8(c: u32, out: &mut [u8]) -> usize {
    if c < 0x80 {
        out[0] = c as u8;
        1
    } else if c < 0x800 {
        out[0] = 0xC0 | (c >> 6) as u8;
        out[1] = 0x80 | (c & 0x3F) as u8;
        2
    } else if c < 0x10000 {
        out[0] = 0xE0 | (c >> 12) as u8;
        out[1] = 0x80 | ((c >> 6) & 0x3F) as u8;
        out[2] = 0x80 | (c & 0x3F) as u8;
        3
    } else {
        out[0] = 0xF0 | (c >> 18) as u8;
        out[1] = 0x80 | ((c >> 12) & 0x3F) as u8;
        out[2] = 0x80 | ((c >> 6) & 0x3F) as u8;
        out[3] = 0x80 | (c & 0x3F) as u8;
        4
    }
}

/// UTF-16 units -> NUL-terminated UTF-8 in a caller-provided stack buffer.
/// No allocation (the handler runs in signal context). Returns byte length
/// excluding the NUL, or usize::MAX if the path does not fit.
fn utf16_to_utf8_stack(units: &[u16], out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut i = 0usize;
    while i < units.len() {
        if n + 4 >= out.len() {
            return usize::MAX;
        }
        let u = units[i];
        if (0xD800..0xDC00).contains(&u) && i + 1 < units.len() {
            let u2 = units[i + 1];
            if (0xDC00..0xE000).contains(&u2) {
                let c = 0x10000 + (((u as u32 - 0xD800) << 10) | (u2 as u32 - 0xDC00));
                n += encode_utf8(c, &mut out[n..]);
                i += 2;
                continue;
            }
        }
        n += encode_utf8(u as u32, &mut out[n..]);
        i += 1;
    }
    out[n] = 0;
    n
}

/// Read a guest UNICODE_STRING into an owned Rust String. Returns None
/// on a null pointer. An empty string (length 0) reads as "". Guest
/// memory is directly readable (shared address space), same as
/// nt_create_file's path read.
pub fn read_unicode_string(ptr: *mut UnicodeString) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe {
        let us = &*ptr;
        if us.buffer.is_null() || us.length == 0 {
            return Some(String::new());
        }
        let nchars = (us.length / 2) as usize;
        let units = std::slice::from_raw_parts(us.buffer, nchars);
        Some(String::from_utf16_lossy(units))
    }
}

fn errno_to_ntstatus(e: i32) -> u64 {
    match e {
        2 => STATUS_OBJECT_NAME_NOT_FOUND, // ENOENT
        17 => STATUS_OBJECT_NAME_COLLISION, // EEXIST
        13 => STATUS_ACCESS_DENIED,        // EACCES
        20 => STATUS_OBJECT_NAME_NOT_FOUND, // ENOTDIR
        _ => STATUS_UNSUCCESSFUL,
    }
}

/// Open a `\Device\...` path through the object manager: resolve the
/// device, send IRP_MJ_CREATE down its stack, return the ob handle.
/// This is the lsass tripwire path — ZwOpenFile on `\Device\KsecDD`
/// must succeed or lsass crashes at boot. A missing device returns
/// STATUS_OBJECT_NAME_NOT_FOUND; a non-device object returns
/// STATUS_OBJECT_TYPE_MISMATCH; a failed CREATE IRP returns its status
/// and the handle is closed.
pub fn open_device_file(path: &str) -> Result<crate::ob::Handle, u64> {
    let path = crate::ntshim::resolve_symlink(path).unwrap_or_else(|| path.to_string());
    let (h, obj) = {
        let mut mgr = crate::ob::manager().lock().unwrap();
        match mgr.open_by_name(&path) {
            Ok(v) => v,
            Err(s) => return Err(s),
        }
    };
    if obj.ty != crate::ob::ObjectType::Device {
        let _ = crate::ob::close_handle_global(h);
        return Err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    let mut io = crate::io::IoManager::new();
    let depth = io.stack_depth(&obj);
    let mut irp = crate::io::Irp::allocate(depth, crate::io::IRP_MJ_CREATE, 0);
    irp.handle = h;
    // Guest dispatch (genuine driver): bridge directly, WITHOUT the
    // object-manager lock held — the bridge calls shim Io* functions
    // that lock the manager themselves. Rust devices go through
    // call_driver with the lock held, as before.
    let s = if crate::io::guest_addrs(&obj).0 != 0 {
        crate::ntshim_impl::call_guest_dispatch(&obj, &mut irp)
    } else {
        let mut mgr = crate::ob::manager().lock().unwrap();
        io.call_driver(&mut mgr, &obj, &mut irp)
    };
    if s != STATUS_SUCCESS {
        let _ = crate::ob::close_handle_global(h);
        return Err(s);
    }
    Ok(h)
}

/// NtDeviceIoControlFile: arg1 = FileHandle, arg2 = Event, arg3 =
/// ApcRoutine, arg4 = ApcContext, arg5 (stack) = *IoStatusBlock,
/// arg6 = IoControlCode, arg7 = InputBuffer, arg8 = InputBufferLength,
/// arg9 = OutputBuffer, arg10 = OutputBufferLength. Routes to the
/// device's dispatch (Rust table or the genuine guest dispatch bridge).
/// The caller's IoStatusBlock is filled from the IRP; the Event handle
/// (if any) is signaled on completion.
fn nt_device_io_control_file(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let iosb = args.stack_arg(0);
    let code = args.stack_arg(1) as u32;
    let in_buf = args.stack_arg(2);
    let in_len = args.stack_arg(3);
    let out_buf = args.stack_arg(4);
    let out_len = args.stack_arg(5);
    let obj = match crate::ob::resolve_handle_global(args.arg1) {
        Some(o) => o,
        None => return STATUS_INVALID_HANDLE,
    };
    if obj.ty != crate::ob::ObjectType::Device {
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    let mut io = crate::io::IoManager::new();
    let depth = io.stack_depth(&obj);
    let mut irp = crate::io::Irp::allocate(depth, crate::io::IRP_MJ_DEVICE_CONTROL, 0);
    irp.handle = args.arg1;
    irp.parameters = crate::io::IrpParameters::DeviceControl { code };
    irp.input_buffer = in_buf;
    irp.input_len = in_len;
    irp.output_buffer = out_buf;
    irp.output_len = out_len;
    irp.user_iosb = iosb;
    // A guest KEVENT for the synchronous wait (the bridge waits on it
    // if the dispatch pends the IRP).
    let event = crate::ntshim::guest_alloc(crate::ntshim::KEVENT_SIZE);
    crate::ntshim::init_dispatcher_header(
        event,
        crate::ntshim::OBJ_TYPE_SYNCHRONIZATION_EVENT,
        crate::ntshim::KEVENT_SIZE as u8,
        0,
    );
    irp.user_event = event;
    let status = if crate::io::guest_addrs(&obj).0 != 0 {
        crate::ntshim_impl::call_guest_dispatch(&obj, &mut irp)
    } else {
        let mut mgr = crate::ob::manager().lock().unwrap();
        io.call_driver(&mut mgr, &obj, &mut irp)
    };
    if iosb != 0 {
        unsafe {
            *(iosb as *mut u64) = irp.status;
            *((iosb + 8) as *mut u64) = irp.information;
        }
    }
    if args.arg2 != 0 {
        if let Some(ev) = crate::ob::resolve_handle_global(args.arg2) {
            if ev.ty == crate::ob::ObjectType::Event {
                let mut data = ev.data.lock().unwrap();
                if let crate::ob::ObjectData::Event { signaled, .. } = &mut *data {
                    *signaled = true;
                }
            }
        }
    }
    status
}

/// NtCreateFile: arg1 = *FileHandle (out), arg2 = DesiredAccess (ignored —
/// always O_RDWR in this module), arg3 = *ObjectAttributes,
/// arg4 = *IoStatusBlock (ignored). Args 5..11 (AllocationSize,
/// FileAttributes, ShareAccess, CreateDisposition, CreateOptions, EaBuffer,
/// EaLength) are not passed by the 4-arg test stub; defaults apply
/// (FILE_OPEN_IF behaviour via O_CREAT). Translates to host openat2 with
/// RESOLVE_IN_ROOT under the sandbox root fd.
fn nt_create_file(args: NtArgs) -> u64 {
    if args.arg1 == 0 || args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    unsafe {
        let obj = args.arg3 as *const ObjectAttributes;
        let name_ptr = (*obj).object_name;
        if name_ptr.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let us = &*name_ptr;
        if us.buffer.is_null() || us.length == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        let nchars = (us.length / 2) as usize;
        let units = std::slice::from_raw_parts(us.buffer, nchars);
        let mut pathbuf = [0u8; 4096];
        let n = utf16_to_utf8_stack(units, &mut pathbuf);
        if n == usize::MAX {
            return STATUS_INVALID_PARAMETER;
        }
        // `\Device\...` paths are NT device opens, not host files: route
        // them to the object manager (the lsass \Device\KsecDD tripwire).
        // The prefix check is case-insensitive — NT names are. Anything
        // else (including `\??\` DOS paths) falls through to the host
        // openat2 path unchanged.
        let raw = match std::str::from_utf8(&pathbuf[..n]) {
            Ok(s) => s.to_string(),
            Err(_) => return STATUS_INVALID_PARAMETER,
        };
        // DOS paths (\DosDevices\..., \??\...) resolve through the
        // symbolic link table first; \Device\... paths are NT device
        // opens, not host files (the lsass \Device\KsecDD tripwire).
        let resolved = crate::ntshim::resolve_symlink(&raw).unwrap_or(raw);
        if resolved.to_ascii_lowercase().starts_with("\\device\\") {
            return match open_device_file(&resolved) {
                Ok(h) => {
                    *(args.arg1 as *mut u64) = h;
                    STATUS_SUCCESS
                }
                Err(st) => st,
            };
        }
        // Win32/NT paths (C-drive, NT prefix) map under the winroot.
        let host_path = win32_to_host_path(&resolved);
        let mut host_buf = [0u8; 4096];
        let host_bytes = host_path.as_bytes();
        let hlen = host_bytes.len().min(4095);
        host_buf[..hlen].copy_from_slice(&host_bytes[..hlen]);
        host_buf[hlen] = 0;
        let root_fd = SANDBOX_ROOT_FD.load(Ordering::Relaxed);
        let (dirfd, resolve) = if root_fd >= 0 {
            (root_fd, RESOLVE_IN_ROOT)
        } else {
            (AT_FDCWD, 0)
        };
        let how = OpenHow {
            flags: (O_RDWR | O_CREAT) as u64,
            mode: 0o644,
            resolve,
        };
        let fd = syscall(
            SYS_OPENAT2,
            dirfd as c_long,
            host_buf.as_ptr() as c_long,
            &how as *const OpenHow as c_long,
            std::mem::size_of::<OpenHow>() as c_long,
        );
        if fd < 0 {
            return errno_to_ntstatus(errno());
        }
        *(args.arg1 as *mut u64) = fd as u64;
        STATUS_SUCCESS
    }
}

/// NtOpenFile: arg1 = *FileHandle (out), arg2 = DesiredAccess (ignored),
/// arg3 = *ObjectAttributes, arg4 = *IoStatusBlock (ignored).
/// ShareAccess (arg5) and OpenOptions (arg6) come from the stack.
/// Unlike NtCreateFile this opens an EXISTING file only — no O_CREAT;
/// a missing file returns STATUS_OBJECT_NAME_NOT_FOUND.
fn nt_open_file(args: NtArgs) -> u64 {
    if args.arg1 == 0 || args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    unsafe {
        let obj = args.arg3 as *const ObjectAttributes;
        let name_ptr = (*obj).object_name;
        if name_ptr.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let us = &*name_ptr;
        if us.buffer.is_null() || us.length == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        let nchars = (us.length / 2) as usize;
        let units = std::slice::from_raw_parts(us.buffer, nchars);
        let mut pathbuf = [0u8; 4096];
        let n = utf16_to_utf8_stack(units, &mut pathbuf);
        if n == usize::MAX {
            return STATUS_INVALID_PARAMETER;
        }
        let raw = match std::str::from_utf8(&pathbuf[..n]) {
            Ok(s) => s.to_string(),
            Err(_) => return STATUS_INVALID_PARAMETER,
        };
        let resolved = crate::ntshim::resolve_symlink(&raw).unwrap_or(raw);
        if resolved.to_ascii_lowercase().starts_with("\\device\\") {
            return match open_device_file(&resolved) {
                Ok(h) => {
                    *(args.arg1 as *mut u64) = h;
                    STATUS_SUCCESS
                }
                Err(st) => st,
            };
        }
        // Win32/NT paths (C-drive, NT prefix) map under the winroot.
        let host_path = win32_to_host_path(&resolved);
        let mut host_buf = [0u8; 4096];
        let host_bytes = host_path.as_bytes();
        let hlen = host_bytes.len().min(4095);
        host_buf[..hlen].copy_from_slice(&host_bytes[..hlen]);
        host_buf[hlen] = 0;
        let root_fd = SANDBOX_ROOT_FD.load(Ordering::Relaxed);
        let (dirfd, resolve) = if root_fd >= 0 {
            (root_fd, RESOLVE_IN_ROOT)
        } else {
            (AT_FDCWD, 0)
        };
        let how = OpenHow {
            flags: O_RDWR as u64,
            mode: 0,
            resolve,
        };
        let mut fd = syscall(
            SYS_OPENAT2,
            dirfd as c_long,
            host_buf.as_ptr() as c_long,
            &how as *const OpenHow as c_long,
            std::mem::size_of::<OpenHow>() as c_long,
        );
        if fd < 0 && errno() == 21 {
            // EISDIR: a directory cannot be opened O_RDWR; retry read-only.
            // This is the FindFirstFileW path (open a dir to enumerate it).
            let how_ro = OpenHow {
                flags: O_RDONLY as u64,
                mode: 0,
                resolve,
            };
            fd = syscall(
                SYS_OPENAT2,
                dirfd as c_long,
                host_buf.as_ptr() as c_long,
                &how_ro as *const OpenHow as c_long,
                std::mem::size_of::<OpenHow>() as c_long,
            );
        }
        if fd < 0 {
            let e = errno();
            if e == 2 {
                return STATUS_OBJECT_NAME_NOT_FOUND;
            }
            return errno_to_ntstatus(e);
        }
        *(args.arg1 as *mut u64) = fd as u64;
        STATUS_SUCCESS
    }
}

// --------------------------------------------------- Guest address window

/// Guest address-space window: the guest and the host share one address
/// space, so the guest's heap addresses must be real host addresses that
/// the host has not already used. At boot we reserve a window (PROT_NONE,
/// MAP_FIXED_NOREPLACE) in a free part of the host layout; every
/// NtAllocateVirtualMemory then lands inside it via MAP_FIXED.
///
/// Why co-location, not translation: the guest code accesses the address
/// it asked for directly (it ignores the *BaseAddress write-back for
/// non-NULL requests — proven by the 0x7ffff7c00000 SIGSEGV, where the
/// handler returned 0x7ffff7f48000 and the guest still wrote to
/// 0x7ffff7c00008). There is no page-table/EPT layer in this userspace
/// design to translate a guest address into a different host address, so
/// the memory must be mapped AT the address the guest uses. The window
/// makes that possible: the first (NULL) allocation is placed at the
/// window bump pointer, and the heap's later contiguous-extension requests
/// are anchored on that address, so they all fall inside the window.
///
/// The window lives below 0x7f00_0000_0000 (the PE preferred base), so it
/// never collides with the image/DLL mappings or the host's mmap area.
pub const GUEST_WINDOW_PREFERRED_BASE: u64 = 0x1000_0000_0000; // 1 TiB
pub const GUEST_WINDOW_LEN: u64 = 0x4000_0000; // 1 GiB
pub const GUEST_WINDOW_MAX: u64 = 0x7f00_0000_0000; // PE preferred base

pub static GUEST_WINDOW_BASE: AtomicU64 = AtomicU64::new(0);
pub static GUEST_WINDOW_SIZE: AtomicU64 = AtomicU64::new(0);
pub static GUEST_BUMP: AtomicU64 = AtomicU64::new(0);

/// Reserve the guest window at boot. Reads /proc/self/maps, picks a free
/// gap, and reserves it PROT_NONE with MAP_FIXED_NOREPLACE (the safety
/// net: the reservation itself must not clobber an existing mapping).
/// Preferred base is 1 TiB; falls back to the first free 1 GiB gap below
/// the PE preferred base. Normal code (not the signal handler), so std
/// allocation is fine here.
pub fn reserve_guest_window() -> Result<(u64, u64), String> {
    let maps = std::fs::read_to_string("/proc/self/maps")
        .map_err(|e| format!("cannot read /proc/self/maps: {}", e))?;
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        if let Some(range) = it.next() {
            if let Some((s, e)) = range.split_once('-') {
                if let (Ok(start), Ok(end)) =
                    (u64::from_str_radix(s, 16), u64::from_str_radix(e, 16))
                {
                    ranges.push((start, end));
                }
            }
        }
    }
    ranges.sort();
    let overlaps = |base: u64, len: u64| -> bool {
        let end = base + len;
        ranges.iter().any(|&(s, e)| base < e && end > s)
    };
    let mut base = GUEST_WINDOW_PREFERRED_BASE;
    if overlaps(base, GUEST_WINDOW_LEN) || base + GUEST_WINDOW_LEN > GUEST_WINDOW_MAX {
        // Fall back: first free gap of GUEST_WINDOW_LEN below the max.
        base = 0;
        let mut cursor: u64 = 0x1000000; // 16 MiB, above mmap_min_addr
        for &(s, e) in &ranges {
            if s >= GUEST_WINDOW_MAX {
                break;
            }
            if s > cursor && s - cursor >= GUEST_WINDOW_LEN {
                base = cursor;
                break;
            }
            if e > cursor {
                cursor = e;
            }
        }
        if base == 0 {
            if GUEST_WINDOW_MAX > cursor && GUEST_WINDOW_MAX - cursor >= GUEST_WINDOW_LEN {
                base = cursor;
            } else {
                return Err(format!(
                    "no free {:#x}-byte gap below {:#x} for the guest window",
                    GUEST_WINDOW_LEN, GUEST_WINDOW_MAX
                ));
            }
        }
    }
    let addr = unsafe {
        mmap(
            base as *mut c_void,
            GUEST_WINDOW_LEN as usize,
            PROT_NONE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if addr == MAP_FAILED {
        return Err(format!(
            "mmap MAP_FIXED_NOREPLACE failed for guest window at {:#x}: errno {}",
            base,
            errno()
        ));
    }
    GUEST_WINDOW_BASE.store(base, Ordering::Relaxed);
    GUEST_WINDOW_SIZE.store(GUEST_WINDOW_LEN, Ordering::Relaxed);
    GUEST_BUMP.store(base, Ordering::Relaxed);
    Ok((base, GUEST_WINDOW_LEN))
}

// --------------------------------------------------- NtAllocateVirtualMemory

/// NtAllocateVirtualMemory, real NT ABI: arg1 = ProcessHandle (ignored,
/// -1 = current), arg2 = *BaseAddress (in/out), arg3 = ZeroBits
/// (ignored), arg4 = *RegionSize (in/out), arg5 = AllocationType
/// (stack, ignored), arg6 = Protect (stack, ignored). The mapping is
/// always PROT_READ|PROT_WRITE in this module.
///
/// Window rules (see reserve_guest_window): every allocation lands inside
/// the reserved guest window via MAP_FIXED. NULL BaseAddress takes the
/// bump pointer (skipping past any live region). A non-NULL BaseAddress
/// must be inside the window and must not overlap a live region, else
/// STATUS_INVALID_ADDRESS / STATUS_CONFLICTING_ADDRESSES. MAP_FIXED is
/// safe here because the window is owned and overlap-checked; the guest
/// gets exactly the address it asked for, so the heap's contiguous
/// extension never lands in host libc. After a successful alloc the bump
/// pointer is advanced past the new region.
fn nt_allocate_virtual_memory(args: NtArgs) -> u64 {
    if args.arg2 == 0 || args.arg4 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    unsafe {
        let base_in = *(args.arg2 as *const u64);
        let size_in = *(args.arg4 as *const u64);
        if size_in == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        let size = (size_in + 0xFFF) & !0xFFF;
        let win_base = GUEST_WINDOW_BASE.load(Ordering::Relaxed);
        let win_size = GUEST_WINDOW_SIZE.load(Ordering::Relaxed);
        if win_base == 0 || win_size == 0 {
            // Window was never reserved (boot must call reserve_guest_window).
            return STATUS_UNSUCCESSFUL;
        }
        let win_end = win_base + win_size;
        let addr: u64 = if base_in == 0 {
            // Bump pointer: first free spot at or after the bump, skipping
            // past any live region.
            let mut a = (GUEST_BUMP.load(Ordering::Relaxed) + 0xFFF) & !0xFFF;
            loop {
                if a + size > win_end {
                    return STATUS_NO_MEMORY;
                }
                match region_overlapping(a, size) {
                    Some(end) => {
                        a = (end + 0xFFF) & !0xFFF;
                    }
                    None => break,
                }
            }
            a
        } else {
            if base_in < win_base || base_in + size > win_end {
                return STATUS_INVALID_ADDRESS;
            }
            if region_overlapping(base_in, size).is_some() {
                return STATUS_CONFLICTING_ADDRESSES;
            }
            base_in
        };
        let mapped = mmap(
            addr as *mut c_void,
            size as usize,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED,
            -1,
            0,
        );
        if mapped == MAP_FAILED {
            return STATUS_NO_MEMORY;
        }
        region_insert(addr, size);
        // Keep the bump ahead of the highest live allocation.
        let bump = GUEST_BUMP.load(Ordering::Relaxed);
        if addr + size > bump {
            GUEST_BUMP.store(addr + size, Ordering::Relaxed);
        }
        *(args.arg2 as *mut u64) = addr;
        *(args.arg4 as *mut u64) = size;
        STATUS_SUCCESS
    }
}

// ------------------------------------------------------ Region table

/// Allocated-region table for NtFreeVirtualMemory: every region handed out
/// by nt_allocate_virtual_memory is recorded here (base, page-rounded
/// size). The free path never consults /proc/self/maps — the table is
/// correct by construction, and a base never allocated through this
/// dispatcher is rejected instead of being unmapped. Same pattern as the
/// MODULE_* table below (atomic arrays, no allocation, signal-safe).
pub static REGION_BASES: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
pub static REGION_SIZES: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
pub static REGION_COUNT: AtomicUsize = AtomicUsize::new(0);

fn region_insert(base: u64, size: u64) {
    let n = REGION_COUNT.load(Ordering::Relaxed);
    if n >= 256 {
        return; // table full: allocation still succeeds, just untracked
    }
    REGION_BASES[n].store(base, Ordering::Relaxed);
    REGION_SIZES[n].store(size, Ordering::Relaxed);
    REGION_COUNT.store(n + 1, Ordering::Relaxed);
}

fn region_lookup(base: u64) -> Option<u64> {
    let n = REGION_COUNT.load(Ordering::Relaxed);
    let mut i = 0;
    while i < n {
        if REGION_BASES[i].load(Ordering::Relaxed) == base {
            return Some(REGION_SIZES[i].load(Ordering::Relaxed));
        }
        i += 1;
    }
    None
}

/// First live region overlapping [base, base+size), if any. Returns the
/// end address of the overlapping region (so a bump-pointer scan can skip
/// past it). Used by NtAllocateVirtualMemory for the window overlap check
/// and the NULL bump-pointer scan.
fn region_overlapping(base: u64, size: u64) -> Option<u64> {
    let n = REGION_COUNT.load(Ordering::Relaxed);
    let end = base + size;
    let mut i = 0;
    while i < n {
        let rb = REGION_BASES[i].load(Ordering::Relaxed);
        let rs = REGION_SIZES[i].load(Ordering::Relaxed);
        if rb != 0 && base < rb + rs && end > rb {
            return Some(rb + rs);
        }
        i += 1;
    }
    None
}

fn region_remove(base: u64) {
    let n = REGION_COUNT.load(Ordering::Relaxed);
    let mut i = 0;
    while i < n {
        if REGION_BASES[i].load(Ordering::Relaxed) == base {
            // Swap the last live entry into this slot.
            let last = n - 1;
            if i != last {
                REGION_BASES[i].store(REGION_BASES[last].load(Ordering::Relaxed), Ordering::Relaxed);
                REGION_SIZES[i].store(REGION_SIZES[last].load(Ordering::Relaxed), Ordering::Relaxed);
            }
            REGION_BASES[last].store(0, Ordering::Relaxed);
            REGION_SIZES[last].store(0, Ordering::Relaxed);
            REGION_COUNT.store(last, Ordering::Relaxed);
            return;
        }
        i += 1;
    }
}

// ------------------------------------------------------ NtFreeVirtualMemory

/// NtFreeVirtualMemory, real NT ABI: arg1 = ProcessHandle (ignored,
/// -1 = current), arg2 = *BaseAddress (in/out), arg3 = *RegionSize
/// (in/out), arg4 = FreeType (MEM_RELEASE 0x8000 / MEM_DECOMMIT 0x4000).
/// The size comes from the region table (recorded at allocation time),
/// never from /proc/self/maps: MEM_RELEASE unmaps exactly the recorded
/// region; MEM_DECOMMIT with RegionSize == 0 decommits the whole recorded
/// region. Both *BaseAddress and *RegionSize are written back (base of
/// the freed region, actual bytes freed, page-rounded) — the CRT heap
/// allocator reads them on the next alloc. A base never allocated through
/// this dispatcher (PE image base, loader mappings) is rejected with
/// STATUS_INVALID_ADDRESS; munmap must never run on an address we did
/// not hand out. Raw syscalls only; this runs in the SIGSYS handler.
fn nt_free_virtual_memory(args: NtArgs) -> u64 {
    if args.arg2 == 0 || args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    unsafe {
        let base = *(args.arg2 as *const u64);
        let size_in = *(args.arg3 as *const u64);
        if base == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        match args.arg4 {
            MEM_RELEASE => {
                let size = match region_lookup(base) {
                    Some(s) => s,
                    None => return STATUS_INVALID_ADDRESS,
                };
                let rc = syscall(SYS_MUNMAP, base as c_long, size as c_long);
                if rc != 0 {
                    return errno_to_ntstatus(errno());
                }
                region_remove(base);
                *(args.arg2 as *mut u64) = base;
                *(args.arg3 as *mut u64) = size;
                STATUS_SUCCESS
            }
            MEM_DECOMMIT => {
                let len = if size_in == 0 {
                    match region_lookup(base) {
                        Some(s) => s,
                        None => return STATUS_INVALID_ADDRESS,
                    }
                } else {
                    // Guard: never mprotect memory we did not hand out.
                    if region_lookup(base).is_none() {
                        return STATUS_INVALID_ADDRESS;
                    }
                    (size_in + 0xFFF) & !0xFFF
                };
                let rc = syscall(
                    SYS_MPROTECT,
                    base as c_long,
                    len as c_long,
                    PROT_NONE as c_long,
                );
                if rc != 0 {
                    return errno_to_ntstatus(errno());
                }
                *(args.arg2 as *mut u64) = base;
                *(args.arg3 as *mut u64) = len;
                STATUS_SUCCESS
            }
            _ => STATUS_INVALID_PARAMETER,
        }
    }
}

// ---------------------------------------------------------------- SUD arming

/// Install the SIGSYS handler (SA_SIGINFO). Must be called before arming.
pub fn install_sigsys_handler() -> Result<(), i32> {
    let mut act: SigAction = unsafe { std::mem::zeroed() };
    act.sa_handler = sigsys_handler as *const () as usize;
    act.sa_flags = SA_SIGINFO;
    // sa_mask empty, sa_restorer null — glibc fills in its restorer.
    let rc = unsafe { sigaction(SIGSYS, &act, std::ptr::null_mut()) };
    if rc != 0 {
        return Err(errno());
    }
    Ok(())
}

/// Trusted range for the current process: [lowest, highest) over all
/// readable-executable mappings, excluding [vdso]/[vsyscall]/[vvar]
/// (vDSO syscalls are never intercepted). Covers the main binary, libc,
/// ld, and every other native library that may issue syscalls.
pub fn trusted_range() -> (u64, u64) {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let mut lo = u64::MAX;
    let mut hi = 0u64;
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        let range = match it.next() {
            Some(r) => r,
            None => continue,
        };
        let perms = match it.next() {
            Some(p) => p,
            None => continue,
        };
        if !perms.starts_with("r-x") {
            continue;
        }
        let path = it.nth(3).unwrap_or("");
        if path == "[vdso]" || path == "[vsyscall]" || path == "[vvar]" {
            continue;
        }
        if let Some((s, e)) = range.split_once('-') {
            if let (Ok(sv), Ok(ev)) = (u64::from_str_radix(s, 16), u64::from_str_radix(e, 16)) {
                lo = lo.min(sv);
                hi = hi.max(ev);
            }
        }
    }
    (lo, hi)
}

/// Arm SUD with PR_SYS_DISPATCH_EXCLUSIVE_ON over the trusted range.
/// Installs the SIGSYS handler, opens the sandbox root ("/"), sets the
/// selector to BLOCK. Returns the trusted range on success.
/// Gap (one sentence): a single contiguous trusted range cannot cover
/// native code split across non-adjacent mappings without also covering
/// whatever lies between them, so the blocked stub must be placed outside
/// the whole span — see `alloc_blocked_stub`.
pub fn arm_sud() -> Result<(u64, u64), i32> {
    crate::norn::initialize();
    install_sigsys_handler()?;
    let root = unsafe {
        syscall(
            SYS_OPEN,
            b"/\0".as_ptr() as c_long,
            (O_PATH | O_DIRECTORY) as c_long,
        ) as c_int
    };
    SANDBOX_ROOT_FD.store(root, Ordering::Relaxed);
    let (lo, hi) = trusted_range();
    if lo == u64::MAX || hi <= lo {
        return Err(-1);
    }
    SELECTOR.store(SYSCALL_DISPATCH_FILTER_BLOCK, Ordering::Relaxed);
    let rc = unsafe {
        prctl(
            PR_SET_SYSCALL_USER_DISPATCH,
            PR_SYS_DISPATCH_EXCLUSIVE_ON,
            lo,
            hi - lo,
            SELECTOR.as_ptr() as c_ulong,
        )
    };
    if rc != 0 {
        return Err(errno());
    }
    Ok((lo, hi))
}

/// Arm SUD with PR_SYS_DISPATCH_INCLUSIVE_ON over [start, start+len):
/// only syscalls from the Windows code region are dispatched (per the
/// selector); all native code outside the range executes directly. This is
/// the production polarity — the blocked span is the PE image + DLLs
/// (MBs), and no contiguous trusted range is needed. Installs the SIGSYS
/// handler and opens the sandbox root first. Returns the armed span.
pub fn arm_sud_inclusive(start: u64, len: u64) -> Result<(u64, u64), i32> {
    crate::norn::initialize();
    install_sigsys_handler()?;
    let root = unsafe {
        syscall(
            SYS_OPEN,
            b"/\0".as_ptr() as c_long,
            (O_PATH | O_DIRECTORY) as c_long,
        ) as c_int
    };
    SANDBOX_ROOT_FD.store(root, Ordering::Relaxed);
    if len == 0 {
        return Err(-1);
    }
    SELECTOR.store(SYSCALL_DISPATCH_FILTER_BLOCK, Ordering::Relaxed);
    let rc = unsafe {
        prctl(
            PR_SET_SYSCALL_USER_DISPATCH,
            PR_SYS_DISPATCH_INCLUSIVE_ON,
            start,
            len,
            SELECTOR.as_ptr() as c_ulong,
        )
    };
    if rc != 0 {
        return Err(errno());
    }
    Ok((start, start + len))
}

/// Disarm SUD (selector ALLOW, then prctl OFF).
pub fn disarm_sud() -> Result<(), i32> {
    SELECTOR.store(SYSCALL_DISPATCH_FILTER_ALLOW, Ordering::Relaxed);
    let rc = unsafe { prctl(PR_SET_SYSCALL_USER_DISPATCH, PR_SYS_DISPATCH_OFF, 0, 0, 0) };
    if rc != 0 {
        return Err(errno());
    }
    Ok(())
}

// -------------------------------------------------------------- blocked stub

/// 15-byte NT syscall stub (System V args -> NT ABI, then `syscall`):
///   mov r9, r8        ; arg4 (was r8) -> r9
///   mov r8, rcx       ; arg3 (was rcx) -> r8
///   mov r10, rsi      ; arg1 (was rsi) -> r10
///   mov rax, rdi      ; syscall number -> rax
///   syscall           ; RDX already holds arg2
///   ret
pub const STUB_BYTES: &[u8] = &[
    0x4D, 0x89, 0xC1, // mov r9, r8
    0x49, 0x89, 0xC8, // mov r8, rcx
    0x49, 0x89, 0xF2, // mov r10, rsi
    0x48, 0x89, 0xF8, // mov rax, rdi
    0x0F, 0x05, // syscall
    0xC3, // ret
];

/// mmap one page outside the trusted range, copy the stub in, mprotect RX.
/// Returns the stub address. Retries with different hints if the kernel
/// places the mapping inside the trusted range.
pub fn alloc_blocked_stub(trusted: (u64, u64)) -> Result<*mut u8, i32> {
    let page = 4096usize;
    let hints: [u64; 4] = [
        0x10000000,
        0x20000000,
        trusted.1.wrapping_add(0x1000000),
        trusted.1.wrapping_add(0x10000000),
    ];
    for hint in hints {
        let addr = unsafe {
            mmap(
                hint as *mut c_void,
                page,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if addr == MAP_FAILED {
            continue;
        }
        let a = addr as u64;
        if a >= trusted.0 && a < trusted.1 {
            unsafe {
                munmap(addr, page);
            }
            continue;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(STUB_BYTES.as_ptr(), addr as *mut u8, STUB_BYTES.len());
            if mprotect(addr, page, PROT_READ | PROT_EXEC) != 0 {
                munmap(addr, page);
                continue;
            }
        }
        return Ok(addr as *mut u8);
    }
    Err(-1)
}

// ------------------------------------------- NtQueryVirtualMemory / NtQueryInformationProcess / NtRaiseException

/// PEB address of the loaded image (set by nanokrnl after setup_teb_peb,
/// before SUD is armed). 0 if not set. Read by NtQueryInformationProcess.
pub static PEB_ADDRESS: AtomicU64 = AtomicU64::new(0);

/// Record the PEB address for the dispatcher. Called once at load time.
pub fn set_peb_address(peb: u64) {
    PEB_ADDRESS.store(peb, Ordering::Relaxed);
}

/// TEB address of the loaded image (set by nanokrnl after setup_teb_peb).
/// 0 if not set. Read by win32k to prime the DispatchMessageW TEB cache.
pub static TEB_ADDRESS: AtomicU64 = AtomicU64::new(0);

/// Record the TEB address. Called once at load time.
pub fn set_teb_address(teb: u64) {
    TEB_ADDRESS.store(teb, Ordering::Relaxed);
}

/// Current TEB address (0 if not set).
pub fn teb_address() -> u64 {
    TEB_ADDRESS.load(Ordering::Relaxed)
}

// NT memory constants
pub const MEM_COMMIT: u64 = 0x1000;
pub const MEM_RESERVE: u64 = 0x2000;
pub const MEM_FREE: u64 = 0x10000;
pub const MEM_PRIVATE: u64 = 0x20000;
pub const MEM_IMAGE: u64 = 0x1000000;
pub const MEM_DECOMMIT: u64 = 0x4000;
pub const MEM_RELEASE: u64 = 0x8000;
pub const PAGE_NOACCESS: u64 = 0x01;
pub const PAGE_READONLY: u64 = 0x02;
pub const PAGE_READWRITE: u64 = 0x04;
pub const PAGE_EXECUTE: u64 = 0x10;
pub const PAGE_EXECUTE_READ: u64 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u64 = 0x40;

// Linux syscall numbers used by the process-info handler
pub const SYS_GETPID: c_long = 39;
pub const SYS_GETPPID: c_long = 110;

/// Map Linux /proc/self/maps perms (first 3 chars, e.g. "r-x") to an NT
/// page protection.
fn protect_from_perms(p: &[u8; 3]) -> u64 {
    match (p[0], p[1], p[2]) {
        (b'-', b'-', b'-') => PAGE_NOACCESS,
        (b'r', b'-', b'-') => PAGE_READONLY,
        (b'r', b'w', b'-') => PAGE_READWRITE,
        (b'r', b'-', b'x') => PAGE_EXECUTE_READ,
        (b'r', b'w', b'x') => PAGE_EXECUTE_READWRITE,
        (b'-', b'-', b'x') => PAGE_EXECUTE,
        (b'-', b'w', b'-') => PAGE_READWRITE,
        (b'-', b'w', b'x') => PAGE_EXECUTE_READWRITE,
        _ => PAGE_READONLY,
    }
}

/// One /proc/self/maps region.
struct MapsRegion {
    start: u64,
    end: u64,
    perms: [u8; 3],
    has_path: bool,
}

/// Parse a hex u64 from `line` starting at `i`. Returns (value, next index).
fn parse_hex(line: &[u8], mut i: usize) -> Option<(u64, usize)> {
    let mut v: u64 = 0;
    let mut n = 0;
    while i < line.len() {
        let b = line[i];
        let d = match b {
            b'0'..=b'9' => (b - b'0') as u64,
            b'a'..=b'f' => (b - b'a' + 10) as u64,
            b'A'..=b'F' => (b - b'A' + 10) as u64,
            _ => break,
        };
        v = v.checked_mul(16)?.checked_add(d)?;
        i += 1;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    Some((v, i))
}

/// Parse one /proc/self/maps line: "start-end perms offset dev inode [path]".
/// Returns the region, or None if the line is malformed.
fn parse_maps_line(line: &[u8]) -> Option<MapsRegion> {
    let mut i = 0usize;
    let (start, ni) = parse_hex(line, i)?;
    i = ni;
    if i >= line.len() || line[i] != b'-' {
        return None;
    }
    i += 1;
    let (end, ni) = parse_hex(line, i)?;
    i = ni;
    if i >= line.len() || line[i] != b' ' {
        return None;
    }
    i += 1;
    if i + 4 > line.len() {
        return None;
    }
    let perms = [line[i], line[i + 1], line[i + 2]];
    i += 4;
    // Skip the offset, dev, and inode fields; whatever remains is the
    // pathname (field 6). A bracketed pseudo-mapping ([stack], [vdso],
    // [heap]) is not a file path.
    while i < line.len() && line[i] == b' ' {
        i += 1;
    }
    for _ in 0..3 {
        while i < line.len() && line[i] != b' ' {
            i += 1;
        }
        while i < line.len() && line[i] == b' ' {
            i += 1;
        }
    }
    let has_path = i < line.len() && line[i] != b'[';
    Some(MapsRegion {
        start,
        end,
        perms,
        has_path,
    })
}

/// Find the /proc/self/maps region containing `addr`.
/// Signal-safe: raw syscalls only, stack buffers only, no allocation.
/// Returns None if `addr` is in a gap (unmapped) or the maps file
/// could not be read. The host address space IS the guest address
/// space (the PE runs in this process), and the image is at its
/// natural base, so no guest/host translation is needed.
fn find_maps_region(addr: u64) -> Option<MapsRegion> {
    let fd = unsafe { syscall(SYS_OPEN, b"/proc/self/maps\0".as_ptr() as c_long, 0 as c_long) };
    if fd < 0 {
        return None;
    }
    let mut chunk = [0u8; 4096];
    let mut line = [0u8; 1024];
    let mut line_len = 0usize;
    let mut result: Option<MapsRegion> = None;
    'outer: loop {
        let n = unsafe {
            syscall(
                SYS_READ,
                fd,
                chunk.as_mut_ptr() as c_long,
                chunk.len() as c_long,
            )
        };
        if n <= 0 {
            break;
        }
        let n = n as usize;
        let mut i = 0usize;
        while i < n {
            let b = chunk[i];
            i += 1;
            if b == b'\n' {
                if let Some(r) = parse_maps_line(&line[..line_len]) {
                    if addr >= r.start && addr < r.end {
                        result = Some(r);
                        break 'outer;
                    }
                    // Maps are sorted ascending; a region starting past
                    // addr means addr is in a gap.
                    if r.start > addr {
                        break 'outer;
                    }
                }
                line_len = 0;
            } else if line_len < line.len() {
                line[line_len] = b;
                line_len += 1;
            }
            // else: line too long; drop the byte (only a very long
            // pathname is affected, and range/perms are already read).
        }
    }
    unsafe {
        syscall(SYS_CLOSE, fd);
    }
    result
}

/// NtQueryVirtualMemory: arg1 = ProcessHandle (ignored, -1 = current),
/// arg2 = BaseAddress, arg3 = MemoryInformationClass (0 =
/// MemoryBasicInformation), arg4 = MemoryInformation (out),
/// arg5 = MemoryInformationLength (stack), arg6 = *ReturnLength
/// (stack, optional). Only class 0 is served.
/// MEMORY_BASIC_INFORMATION (x64, sizeof 0x30): BaseAddress@0x00,
/// AllocationBase@0x08, AllocationProtect@0x10, RegionSize@0x18,
/// State@0x20, Protect@0x24, Type@0x28.
fn nt_query_virtual_memory(args: NtArgs) -> u64 {
    const MEMORY_IMAGE_INFORMATION: u64 = 6;
    if args.arg3 == MEMORY_IMAGE_INFORMATION {
        return nt_query_virtual_memory_image(args);
    }
    const MEMORY_BASIC_INFORMATION: u64 = 0;
    const INFO_SIZE: u64 = 0x30;
    if args.arg3 != MEMORY_BASIC_INFORMATION {
        return STATUS_NOT_IMPLEMENTED;
    }
    let len = args.stack_arg(0);
    if len < INFO_SIZE {
        let retlen = args.stack_arg(1);
        if retlen != 0 {
            unsafe {
                std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
            }
        }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    if args.arg4 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let base = args.arg2;
    let (region_base, alloc_base, alloc_protect, region_size, state, protect, mem_type) =
        match find_maps_region(base) {
            Some(r) => {
                let prot = protect_from_perms(&r.perms);
                let state = if r.perms == [b'-', b'-', b'-'] {
                    MEM_RESERVE
                } else {
                    MEM_COMMIT
                };
                let ty = if r.has_path { MEM_IMAGE } else { MEM_PRIVATE };
                (r.start, r.start, prot, r.end - r.start, state, prot, ty)
            }
            None => (base, base, 0, 0x1000, MEM_FREE, 0, 0),
        };
    unsafe {
        let out = args.arg4 as *mut u8;
        std::ptr::write_unaligned(out.add(0x00) as *mut u64, region_base);
        std::ptr::write_unaligned(out.add(0x08) as *mut u64, alloc_base);
        std::ptr::write_unaligned(out.add(0x10) as *mut u32, alloc_protect as u32);
        std::ptr::write_unaligned(out.add(0x18) as *mut u64, region_size);
        std::ptr::write_unaligned(out.add(0x20) as *mut u32, state as u32);
        std::ptr::write_unaligned(out.add(0x24) as *mut u32, protect as u32);
        std::ptr::write_unaligned(out.add(0x28) as *mut u32, mem_type as u32);
        let retlen = args.stack_arg(1);
        if retlen != 0 {
            std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
        }
    }
    STATUS_SUCCESS
}

/// NtQueryInformationProcess: arg1 = ProcessHandle (ignored, -1 =
/// current), arg2 = ProcessInformationClass, arg3 = ProcessInformation,
/// arg4 = ProcessInformationLength, arg5 = *ReturnLength (stack,
/// optional). Classes 0, 36, and 52 are served.
/// PROCESS_BASIC_INFORMATION (x64, sizeof 0x30 = 48, with alignment
/// padding): ExitStatus@0x00, PebBaseAddress@0x08, AffinityMask@0x10,
/// BasePriority@0x18, UniqueProcessId@0x20,
/// InheritedFromUniqueProcessId@0x28.
fn nt_query_information_process(args: NtArgs) -> u64 {
    const PROCESS_COOKIE: u64 = 36;
    if args.arg2 == PROCESS_COOKIE {
        return nt_query_information_process_cookie(args);
    }
    const PROCESS_MITIGATION_POLICY: u64 = 52;
    if args.arg2 == PROCESS_MITIGATION_POLICY {
        return nt_query_information_process_mitigation_policy(args);
    }
    const PROCESS_BASIC_INFORMATION: u64 = 0;
    const INFO_SIZE: u64 = 0x30;
    if args.arg2 != PROCESS_BASIC_INFORMATION {
        return STATUS_NOT_IMPLEMENTED;
    }
    let len = args.arg4;
    if len < INFO_SIZE {
        let retlen = args.stack_arg(0);
        if retlen != 0 {
            unsafe {
                std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
            }
        }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    if args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let pid = unsafe { syscall(SYS_GETPID) };
    let ppid = unsafe { syscall(SYS_GETPPID) };
    let peb = PEB_ADDRESS.load(Ordering::Relaxed);
    unsafe {
        let out = args.arg3 as *mut u8;
        std::ptr::write_unaligned(out.add(0x00) as *mut u32, 0);
        std::ptr::write_unaligned(out.add(0x08) as *mut u64, peb);
        std::ptr::write_unaligned(out.add(0x10) as *mut u64, 1);
        std::ptr::write_unaligned(out.add(0x18) as *mut u32, 0);
        std::ptr::write_unaligned(out.add(0x20) as *mut u64, pid as u64);
        std::ptr::write_unaligned(out.add(0x28) as *mut u64, ppid as u64);
        let retlen = args.stack_arg(0);
        if retlen != 0 {
            std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
        }
    }
    STATUS_SUCCESS
}

/// ProcessMitigationPolicy (class 52) takes an 8-byte policy/flags pair.
/// The hosted runtime does not enforce guest process mitigations, so known
/// policies report a zero flags word.
fn nt_query_information_process_mitigation_policy(args: NtArgs) -> u64 {
    const INFO_SIZE: u64 = 8;
    const MAX_PROCESS_MITIGATION_POLICY: u32 = 20;
    if args.arg4 < INFO_SIZE {
        let retlen = args.stack_arg(0);
        if retlen != 0 {
            unsafe {
                std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
            }
        }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    if args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    unsafe {
        let info = args.arg3 as *mut u32;
        let policy = std::ptr::read_unaligned(info);
        if policy >= MAX_PROCESS_MITIGATION_POLICY {
            return STATUS_INVALID_PARAMETER;
        }
        std::ptr::write_unaligned(info.add(1), 0);
        let retlen = args.stack_arg(0);
        if retlen != 0 {
            std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
        }
    }
    STATUS_SUCCESS
}

#[cfg(test)]
mod process_mitigation_policy_tests {
    use super::{
        nt_query_information_process, NtArgs, STATUS_INFO_LENGTH_MISMATCH, STATUS_INVALID_PARAMETER,
        STATUS_SUCCESS,
    };

    fn query_args(info: &mut [u32; 2], length: u64) -> NtArgs {
        NtArgs {
            arg1: u64::MAX,
            arg2: 52,
            arg3: info.as_mut_ptr() as u64,
            arg4: length,
            rsp: 0,
        }
    }

    #[test]
    fn reports_disabled_mitigation_flags_for_known_policy() {
        let mut info = [6, u32::MAX];
        let args = query_args(&mut info, 8);
        assert_eq!(nt_query_information_process(args), STATUS_SUCCESS);
        assert_eq!(info, [6, 0]);
    }

    #[test]
    fn rejects_unknown_policy_and_short_buffer() {
        let mut unknown_policy = [20, 0x1234_5678];
        let args = query_args(&mut unknown_policy, 8);
        assert_eq!(
            nt_query_information_process(args),
            STATUS_INVALID_PARAMETER
        );
        assert_eq!(unknown_policy, [20, 0x1234_5678]);

        let mut short_buffer = [6, 0x1234_5678];
        let args = query_args(&mut short_buffer, 4);
        assert_eq!(
            nt_query_information_process(args),
            STATUS_INFO_LENGTH_MISMATCH
        );
        assert_eq!(short_buffer, [6, 0x1234_5678]);
    }
}

/// NtRaiseException (0x168): stub, returns STATUS_SUCCESS. 360 is
/// NtRaiseException in the 19045 build, NOT NtFlushKey (the 22000 table
/// was wrong for this build); gdb args prove it (ExceptionRecord +
/// ContextRecord pointers, FirstChance=0). No exception dispatch is
/// implemented yet, so a raise is a no-op success.
fn nt_raise_exception(_args: NtArgs) -> u64 {
    STATUS_SUCCESS
}

// ------------------------------------------- MemoryImageInformation / ProcessCookie

/// Loaded module table for NtQueryVirtualMemory(MemoryImageInformation).
/// Populated once at load time by nanokrnl (main image + DLLs).
/// Each entry is (image_base, size_of_image). Unused entries are (0, 0).
/// Read by the SIGSYS handler (atomic loads only); written only before
/// SUD is armed, so there is no race with the handler.
pub static MODULE_BASES: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
pub static MODULE_SIZES: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
pub static MODULE_COUNT: AtomicU64 = AtomicU64::new(0);

/// Record the loaded modules (main image first, then DLLs).
/// Called once at load time, before SUD is armed.
pub fn set_modules(mods: &[(u64, u64)]) {
    let n = mods.len().min(16);
    for (i, &(base, size)) in mods.iter().take(n).enumerate() {
        MODULE_BASES[i].store(base, Ordering::Relaxed);
        MODULE_SIZES[i].store(size, Ordering::Relaxed);
    }
    MODULE_COUNT.store(n as u64, Ordering::Relaxed);
}

/// Process cookie (ProcessCookie, class 36): a per-process random ULONG.
/// Lazily initialized from the PID and the current time.
static PROCESS_COOKIE: AtomicU32 = AtomicU32::new(0);

/// NtQueryVirtualMemory, MemoryImageInformation (class 6).
/// MEMORY_IMAGE_INFORMATION (x64, sizeof 0x18 = 24): ImageBase@0x00,
/// SizeOfImage@0x08, ImageFlags@0x10.
/// Returns the module containing BaseAddress, or
/// STATUS_INVALID_PARAMETER if it is not in any loaded image.
fn nt_query_virtual_memory_image(args: NtArgs) -> u64 {
    const IMAGE_INFO_SIZE: u64 = 0x18;
    let len = args.stack_arg(0);
    if len < IMAGE_INFO_SIZE {
        let retlen = args.stack_arg(1);
        if retlen != 0 {
            unsafe {
                std::ptr::write_unaligned(retlen as *mut u32, IMAGE_INFO_SIZE as u32);
            }
        }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    if args.arg4 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let base = args.arg2;
    let count = MODULE_COUNT.load(Ordering::Relaxed) as usize;
    for i in 0..count {
        let mbase = MODULE_BASES[i].load(Ordering::Relaxed);
        let msize = MODULE_SIZES[i].load(Ordering::Relaxed);
        if mbase != 0 && msize != 0 && base >= mbase && base < mbase + msize {
            unsafe {
                let out = args.arg4 as *mut u8;
                std::ptr::write_unaligned(out.add(0x00) as *mut u64, mbase);
                std::ptr::write_unaligned(out.add(0x08) as *mut u64, msize);
                std::ptr::write_unaligned(out.add(0x10) as *mut u32, 0);
                let retlen = args.stack_arg(1);
                if retlen != 0 {
                    std::ptr::write_unaligned(retlen as *mut u32, IMAGE_INFO_SIZE as u32);
                }
            }
            return STATUS_SUCCESS;
        }
    }
    STATUS_INVALID_PARAMETER
}

/// NtQueryInformationProcess, ProcessCookie (class 36).
/// Returns a per-process random ULONG (4 bytes). The heap/CRT queries
/// it at startup; a stable per-process value is returned.
fn nt_query_information_process_cookie(args: NtArgs) -> u64 {
    const INFO_SIZE: u64 = 4;
    let len = args.arg4;
    if len < INFO_SIZE {
        let retlen = args.stack_arg(0);
        if retlen != 0 {
            unsafe {
                std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
            }
        }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    if args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let mut cookie = PROCESS_COOKIE.load(Ordering::Relaxed);
    if cookie == 0 {
        let pid = unsafe { syscall(SYS_GETPID) } as u32;
        let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
        let _ = unsafe { clock_gettime(CLOCK_REALTIME, &mut ts) };
        let c = pid
            .wrapping_mul(2654435761)
            .wrapping_add(ts.tv_nsec as u32)
            .wrapping_add(0x9E3779B9);
        let c = if c == 0 { 0x12345678 } else { c };
        PROCESS_COOKIE.store(c, Ordering::Relaxed);
        cookie = c;
    }
    unsafe {
        std::ptr::write_unaligned(args.arg3 as *mut u32, cookie);
        let retlen = args.stack_arg(0);
        if retlen != 0 {
            std::ptr::write_unaligned(retlen as *mut u32, INFO_SIZE as u32);
        }
    }
    STATUS_SUCCESS
}

#[cfg(test)]
mod object_identity_tests {
    use super::*;

    struct GuestName {
        units: Vec<u16>,
        us: UnicodeString,
        attrs: ObjectAttributes,
    }
    impl GuestName {
        fn new(name: &str) -> Box<GuestName> {
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut g = Box::new(GuestName {
                units,
                us: UnicodeString { length: 0, maximum_length: 0, buffer: std::ptr::null_mut() },
                attrs: ObjectAttributes {
                    length: 48, root_directory: 0,
                    object_name: std::ptr::null_mut(), attributes: 0,
                    security_descriptor: std::ptr::null_mut(),
                    security_qos: std::ptr::null_mut(),
                },
            });
            g.us.length = (g.units.len() * 2) as u16;
            g.us.maximum_length = g.us.length;
            g.us.buffer = g.units.as_mut_ptr();
            g.attrs.object_name = &mut g.us;
            g
        }
        fn ptr(&mut self) -> u64 {
            // Rebind after Box move: buffer/us pointers must be current.
            self.us.buffer = self.units.as_mut_ptr();
            self.attrs.object_name = &mut self.us;
            &mut self.attrs as *mut ObjectAttributes as u64
        }
    }

    fn args(arg1: u64, arg2: u64, arg3: u64, arg4: u64, stack: &mut [u64; 16]) -> NtArgs {
        NtArgs { arg1, arg2, arg3, arg4, rsp: stack.as_mut_ptr() as u64 }
    }

    #[test]
    fn named_event_create_open_duplicate_one_identity() {
        let name = "\\BaseNamedObjects\\Issue14IdentityEvent";
        let mut stack = [0u64; 16];
        let mut out: u64 = 0;
        // Create named, manual-reset, initially unsignaled.
        stack[5] = 0;
        let mut g = GuestName::new(name);
        let s = nt_create_event(args(&mut out as *mut u64 as u64,
            0x0010_0002, g.ptr(), 0, &mut stack));
        assert_eq!(s, STATUS_SUCCESS);
        let h1 = out;
        assert_ne!(h1, 0);
        // Create again: NAME_EXISTS, new handle, same object.
        let mut g = GuestName::new("\\basenamedobjects\\issue14identityevent");
        let s = nt_create_event(args(&mut out as *mut u64 as u64,
            0x0010_0000, g.ptr(), 1, &mut stack));
        assert_eq!(s, STATUS_OBJECT_NAME_EXISTS);
        let h2 = out;
        assert_ne!(h1, h2);
        let o1 = crate::ob::resolve_handle_global(h1).unwrap();
        let o2 = crate::ob::resolve_handle_global(h2).unwrap();
        assert!(std::sync::Arc::ptr_eq(&o1, &o2));
        // Open by name: third handle, same object.
        let mut g = GuestName::new(name);
        let s = nt_open_event(args(&mut out as *mut u64 as u64,
            0x0010_0001, g.ptr(), 0, &mut stack));
        assert_eq!(s, STATUS_SUCCESS);
        let h3 = out;
        assert!(std::sync::Arc::ptr_eq(&o1,
            &crate::ob::resolve_handle_global(h3).unwrap()));
        // Wrong type and bad access: denied, no handle written over.
        let mut g = GuestName::new(name);
        assert_eq!(nt_open_mutant(args(&mut out as *mut u64 as u64,
            0x0010_0000, g.ptr(), 0, &mut stack)), STATUS_OBJECT_TYPE_MISMATCH);
        let mut g = GuestName::new(name);
        assert_eq!(nt_open_event(args(&mut out as *mut u64 as u64,
            0x4, g.ptr(), 0, &mut stack)), STATUS_ACCESS_DENIED);
        // Set through h2, zero-timeout wait through h3 sees it.
        let mut prev: i32 = -1;
        assert_eq!(nt_set_event(args(h2, &mut prev as *mut i32 as u64, 0, 0, &mut stack)),
                   STATUS_SUCCESS);
        assert_eq!(prev, 0);
        let timeout: i64 = 0;
        assert_eq!(nt_wait_for_single_object(args(h3, 0,
            &timeout as *const i64 as u64, 0, &mut stack)), STATUS_SUCCESS);
        // Duplicate h1 same-access + close source.
        stack[5] = 0; stack[6] = 0; stack[7] = 2 | 1;
        let s = nt_duplicate_object(args(u64::MAX, h1, u64::MAX,
            &mut out as *mut u64 as u64, &mut stack));
        assert_eq!(s, STATUS_SUCCESS);
        let h4 = out;
        assert_ne!(h4, h1);
        assert!(crate::ob::resolve_handle_global(h1).is_none(), "source closed");
        assert!(std::sync::Arc::ptr_eq(&o1,
            &crate::ob::resolve_handle_global(h4).unwrap()));
        // Cross-process duplicate is not faked.
        assert_eq!(nt_duplicate_object(args(1234, h4, u64::MAX,
            &mut out as *mut u64 as u64, &mut stack)), STATUS_NOT_IMPLEMENTED);
        // Close every handle: name stops resolving.
        for h in [h2, h3, h4] {
            assert_eq!(nt_close(args(h, 0, 0, 0, &mut stack)), STATUS_SUCCESS);
        }
        drop(o1); drop(o2);
        let mut g = GuestName::new(name);
        assert_eq!(nt_open_event(args(&mut out as *mut u64 as u64,
            0x0010_0000, g.ptr(), 0, &mut stack)), STATUS_OBJECT_NAME_NOT_FOUND);
    }

    #[test]
    fn named_semaphore_and_mutant_identity() {
        let mut stack = [0u64; 16];
        let mut out: u64 = 0;
        stack[5] = 3; // maximum
        let mut g = GuestName::new("Issue14IdentitySem");
        assert_eq!(nt_create_semaphore(args(&mut out as *mut u64 as u64,
            0x0010_0002, g.ptr(), 1, &mut stack)), STATUS_SUCCESS);
        let h1 = out;
        let mut g = GuestName::new("Global\\Issue14IdentitySem");
        assert_eq!(nt_create_semaphore(args(&mut out as *mut u64 as u64,
            0x0010_0002, g.ptr(), 0, &mut stack)), STATUS_OBJECT_NAME_EXISTS);
        let h2 = out;
        assert_ne!(h1, h2);
        assert!(std::sync::Arc::ptr_eq(
            &crate::ob::resolve_handle_global(h1).unwrap(),
            &crate::ob::resolve_handle_global(h2).unwrap()));
        // Release through h2 raises the one shared count 1 -> 2.
        let mut prev: i32 = -1;
        assert_eq!(nt_release_semaphore(args(h2, 1,
            &mut prev as *mut i32 as u64, 0, &mut stack)), STATUS_SUCCESS);
        assert_eq!(prev, 1);
        for h in [h1, h2] {
            assert_eq!(nt_close(args(h, 0, 0, 0, &mut stack)), STATUS_SUCCESS);
        }
        // Unnamed mutants are distinct objects.
        assert_eq!(nt_create_mutant(args(&mut out as *mut u64 as u64,
            0x0010_0000, 0, 0, &mut stack)), STATUS_SUCCESS);
        let m1 = out;
        assert_eq!(nt_create_mutant(args(&mut out as *mut u64 as u64,
            0x0010_0000, 0, 0, &mut stack)), STATUS_SUCCESS);
        assert_ne!(m1, out);
        assert!(!std::sync::Arc::ptr_eq(
            &crate::ob::resolve_handle_global(m1).unwrap(),
            &crate::ob::resolve_handle_global(out).unwrap()));
        for h in [m1, out] {
            assert_eq!(nt_close(args(h, 0, 0, 0, &mut stack)), STATUS_SUCCESS);
        }
    }
}

#[cfg(test)]
mod pi_wait_wiring_tests {
    use super::*;

    fn args(arg1: u64, arg2: u64, arg3: u64, arg4: u64, stack: &mut [u64; 16]) -> NtArgs {
        NtArgs { arg1, arg2, arg3, arg4, rsp: stack.as_mut_ptr() as u64 }
    }

    fn effective(tid: u64) -> i32 {
        crate::ob::manager().lock().unwrap().pi_effective_priority(tid)
    }

    /// Unnamed mutant owned by a fake tid (never a real thread id:
    /// current_thread_id counts up from 1), so parallel tests sharing
    /// the global manager cannot cross-talk through the owner.
    fn owned_mutant(owner_tid: u64, owner_base: i32) -> u64 {
        let mut stack = [0u64; 16];
        let mut out: u64 = 0;
        assert_eq!(
            nt_create_mutant(args(&mut out as *mut u64 as u64, 0x0010_0000, 0, 0, &mut stack)),
            STATUS_SUCCESS
        );
        let obj = crate::ob::resolve_handle_global(out).unwrap();
        let mut data = obj.data.lock().unwrap();
        if let crate::ob::ObjectData::Mutant { owner, count } = &mut *data {
            *owner = Some(owner_tid);
            *count = 1;
        } else {
            panic!("not a mutant");
        }
        drop(data);
        crate::ob::manager()
            .lock()
            .unwrap()
            .set_thread_base_priority(owner_tid, owner_base);
        out
    }

    /// Simulate the owner releasing: the test thread is not the
    /// owner, so nt_release_mutant would (correctly) refuse.
    fn release_mutant(handle: u64) {
        let obj = crate::ob::resolve_handle_global(handle).unwrap();
        let mut data = obj.data.lock().unwrap();
        if let crate::ob::ObjectData::Mutant { owner, count } = &mut *data {
            *owner = None;
            *count = 0;
        }
    }

    fn close(handle: u64) {
        let mut stack = [0u64; 16];
        assert_eq!(nt_close(args(handle, 0, 0, 0, &mut stack)), STATUS_SUCCESS);
    }

    /// Poll until the owner's effective priority reaches `want`.
    /// Registration happens before the waiter blocks, so this is
    /// synchronization, not a timing assumption; the deadline only
    /// bounds failure.
    fn wait_until_effective(tid: u64, want: i32) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(1500) {
            if effective(tid) == want {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        effective(tid) == want
    }

    /// Spawn a waiter thread that records its base priority, reports
    /// its tid, then blocks in nt_wait_for_single_object.
    fn spawn_single_waiter(
        handle: u64,
        waiter_base: i32,
        timeout_100ns: i64,
    ) -> (u64, std::thread::JoinHandle<u64>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::spawn(move || {
            let tid = crate::win32k::current_thread_id();
            crate::ob::manager()
                .lock()
                .unwrap()
                .set_thread_base_priority(tid, waiter_base);
            tx.send(tid).unwrap();
            let mut stack = [0u64; 16];
            nt_wait_for_single_object(args(
                handle,
                0,
                &timeout_100ns as *const i64 as u64,
                0,
                &mut stack,
            ))
        });
        (rx.recv().unwrap(), join)
    }

    #[test]
    fn pi_single_wait_boosts_owner_while_blocked_and_clears_on_acquire() {
        let owner = 9_100_001;
        let handle = owned_mutant(owner, 6);
        assert_eq!(effective(owner), 6);

        // no_wait and invalid-handle exits must not leak a
        // registration: this thread's base is 18, so a leak would
        // show up as the owner inheriting 18.
        let me = crate::win32k::current_thread_id();
        crate::ob::manager()
            .lock()
            .unwrap()
            .set_thread_base_priority(me, 18);
        let mut stack = [0u64; 16];
        let zero: i64 = 0;
        assert_eq!(
            nt_wait_for_single_object(args(
                handle,
                0,
                &zero as *const i64 as u64,
                0,
                &mut stack
            )),
            STATUS_TIMEOUT
        );
        assert_eq!(effective(owner), 6, "no_wait leaked a PI registration");
        assert_eq!(
            nt_wait_for_single_object(args(
                u64::MAX - 3,
                0,
                &zero as *const i64 as u64,
                0,
                &mut stack
            )),
            STATUS_INVALID_HANDLE
        );
        assert_eq!(effective(owner), 6, "invalid handle leaked a PI registration");

        // Blocked waiter at base 24: owner inherits 24 while blocked.
        let (_waiter, join) = spawn_single_waiter(handle, 24, -50_000_000);
        let boosted = wait_until_effective(owner, 24);
        release_mutant(handle);
        assert_eq!(join.join().unwrap(), WAIT_OBJECT_0);
        assert!(boosted, "owner never inherited waiter priority 24");
        assert_eq!(effective(owner), 6, "registration not cleared on acquire");
        close(handle);
    }

    #[test]
    fn pi_single_wait_clears_registration_on_timeout() {
        let owner = 9_100_002;
        let handle = owned_mutant(owner, 5);
        // 800 ms relative timeout; owner never releases.
        let (_waiter, join) = spawn_single_waiter(handle, 22, -8_000_000);
        let boosted = wait_until_effective(owner, 22);
        assert_eq!(join.join().unwrap(), STATUS_TIMEOUT);
        assert!(boosted, "owner never inherited waiter priority 22");
        assert_eq!(effective(owner), 5, "registration not cleared on timeout");
        close(handle);
    }

    #[test]
    fn pi_multiple_wait_all_and_any_boost_every_owner_and_clear() {
        // WAIT_ALL: aggregate registration boosts both owners; the
        // wait completes only after both release.
        let (owner_a, owner_b) = (9_100_003, 9_100_004);
        let (ha, hb) = (owned_mutant(owner_a, 6), owned_mutant(owner_b, 10));
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::spawn(move || {
            let tid = crate::win32k::current_thread_id();
            crate::ob::manager()
                .lock()
                .unwrap()
                .set_thread_base_priority(tid, 20);
            tx.send(tid).unwrap();
            let handles = [ha, hb];
            let timeout: i64 = -50_000_000;
            let mut stack = [0u64; 16];
            stack[5] = &timeout as *const i64 as u64;
            nt_wait_for_multiple_objects(args(
                2,
                handles.as_ptr() as u64,
                0, // WaitAll
                0,
                &mut stack,
            ))
        });
        let _waiter = rx.recv().unwrap();
        let boosted = wait_until_effective(owner_a, 20) && wait_until_effective(owner_b, 20);
        release_mutant(ha);
        // Still blocked on hb: hb's owner keeps inheriting, ha's
        // former owner no longer owns anything.
        let still = effective(owner_b) == 20 && effective(owner_a) == 6;
        release_mutant(hb);
        assert_eq!(join.join().unwrap(), WAIT_OBJECT_0);
        assert!(boosted, "WAIT_ALL did not boost every owner to 20");
        assert!(still, "WAIT_ALL registration dropped before wait completed");
        assert_eq!(effective(owner_a), 6);
        assert_eq!(effective(owner_b), 10);
        close(ha);
        close(hb);

        // WAIT_ANY: registers on all objects (documented over-boost),
        // completes on the one that releases, clears everywhere.
        let (owner_c, owner_d) = (9_100_005, 9_100_006);
        let (hc, hd) = (owned_mutant(owner_c, 6), owned_mutant(owner_d, 7));
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::spawn(move || {
            let tid = crate::win32k::current_thread_id();
            crate::ob::manager()
                .lock()
                .unwrap()
                .set_thread_base_priority(tid, 21);
            tx.send(tid).unwrap();
            let handles = [hc, hd];
            let timeout: i64 = -50_000_000;
            let mut stack = [0u64; 16];
            stack[5] = &timeout as *const i64 as u64;
            nt_wait_for_multiple_objects(args(
                2,
                handles.as_ptr() as u64,
                1, // WaitAny
                0,
                &mut stack,
            ))
        });
        let _waiter = rx.recv().unwrap();
        let boosted = wait_until_effective(owner_c, 21) && wait_until_effective(owner_d, 21);
        release_mutant(hd);
        assert_eq!(join.join().unwrap(), WAIT_OBJECT_0 + 1);
        assert!(boosted, "WAIT_ANY did not register on all objects");
        assert_eq!(effective(owner_c), 6, "WAIT_ANY registration not cleared");
        assert_eq!(effective(owner_d), 7);
        close(hc);
        close(hd);
    }
}

#[cfg(test)]
mod timer_tests {
    use super::*;

    fn args(arg1: u64, arg2: u64, arg3: u64, arg4: u64, stack: &mut [u64; 16]) -> NtArgs {
        NtArgs { arg1, arg2, arg3, arg4, rsp: stack.as_mut_ptr() as u64 }
    }
    fn create(ty: u64, stack: &mut [u64; 16]) -> u64 {
        let mut out: u64 = 0;
        assert_eq!(nt_create_timer(args(&mut out as *mut u64 as u64,
            0x0010_0003, 0, ty, stack)), STATUS_SUCCESS);
        assert_ne!(out, 0);
        out
    }
    fn set(h: u64, due: i64, period_ms: u64, stack: &mut [u64; 16]) -> (u64, u8) {
        let mut prev: u8 = 0xff;
        stack[5] = 0; // Resume
        stack[6] = period_ms;
        stack[7] = &mut prev as *mut u8 as u64;
        (nt_set_timer(args(h, &due as *const i64 as u64, 0, 0, stack)), prev)
    }
    fn wait0(h: u64, stack: &mut [u64; 16]) -> u64 {
        let timeout: i64 = 0;
        nt_wait_for_single_object(args(h, 0, &timeout as *const i64 as u64, 0, stack))
    }

    #[test]
    fn timer_due_time_is_honored_not_instant() {
        let mut stack = [0u64; 16];
        // Bad type rejected; APC routine honestly not implemented.
        let mut out: u64 = 0;
        assert_eq!(nt_create_timer(args(&mut out as *mut u64 as u64, 0x10_0003, 0, 2, &mut stack)),
                   STATUS_INVALID_PARAMETER);
        let h = create(1, &mut stack); // synchronization
        let due: i64 = -10_000_000; // 1s relative
        assert_eq!(nt_set_timer(args(h, &due as *const i64 as u64, 0xdead, 0, &mut stack)),
                   STATUS_NOT_IMPLEMENTED);
        // Future due: not signaled (the old code signaled instantly).
        assert_eq!(set(h, -3_000_000, 0, &mut stack), (STATUS_SUCCESS, 0)); // 300ms
        assert_eq!(wait0(h, &mut stack), STATUS_TIMEOUT);
        // Blocking wait returns after expiry, then auto-resets.
        let timeout: i64 = -20_000_000; // 2s
        let t0 = std::time::Instant::now();
        assert_eq!(nt_wait_for_single_object(args(h, 0,
            &timeout as *const i64 as u64, 0, &mut stack)), STATUS_SUCCESS);
        assert!(t0.elapsed().as_millis() >= 200, "wait returned before due time");
        assert_eq!(wait0(h, &mut stack), STATUS_TIMEOUT, "sync timer must auto-reset");
        // Immediate due signals; prev-state reports the expiry.
        assert_eq!(set(h, 0, 0, &mut stack), (STATUS_SUCCESS, 0));
        assert_eq!(wait0(h, &mut stack), STATUS_SUCCESS);
        // Cancel disarms a future timer and reports prev state.
        assert_eq!(set(h, -10_000_000, 0, &mut stack).0, STATUS_SUCCESS);
        let mut prev: u8 = 0xff;
        assert_eq!(nt_cancel_timer(args(h, &mut prev as *mut u8 as u64, 0, 0, &mut stack)),
                   STATUS_SUCCESS);
        assert_eq!(prev, 0);
        assert_eq!(wait0(h, &mut stack), STATUS_TIMEOUT);
    }

    #[test]
    fn notification_timer_stays_signaled_and_periodic_sync_rearms() {
        let mut stack = [0u64; 16];
        let h = create(0, &mut stack); // notification/manual
        assert_eq!(set(h, 0, 50, &mut stack).0, STATUS_SUCCESS);
        assert_eq!(wait0(h, &mut stack), STATUS_SUCCESS);
        assert_eq!(wait0(h, &mut stack), STATUS_SUCCESS, "manual timer stays signaled");
        // Re-set clears a manual timer and reports prev=1.
        assert_eq!(set(h, -10_000_000, 0, &mut stack), (STATUS_SUCCESS, 1));
        assert_eq!(wait0(h, &mut stack), STATUS_TIMEOUT);

        let p = create(1, &mut stack);
        assert_eq!(set(p, -500_000, 50, &mut stack).0, STATUS_SUCCESS); // 50ms, period 50ms
        let timeout: i64 = -20_000_000;
        assert_eq!(nt_wait_for_single_object(args(p, 0,
            &timeout as *const i64 as u64, 0, &mut stack)), STATUS_SUCCESS);
        assert_eq!(wait0(p, &mut stack), STATUS_TIMEOUT);
        // Next period re-signals without another NtSetTimer.
        assert_eq!(nt_wait_for_single_object(args(p, 0,
            &timeout as *const i64 as u64, 0, &mut stack)), STATUS_SUCCESS);
        let mut prev: u8 = 0;
        assert_eq!(nt_cancel_timer(args(p, &mut prev as *mut u8 as u64, 0, 0, &mut stack)),
                   STATUS_SUCCESS);
    }
}

#[cfg(test)]
mod iocp_tests {
    use super::*;

    fn args(arg1: u64, arg2: u64, arg3: u64, arg4: u64, stack: &mut [u64; 16]) -> NtArgs {
        NtArgs { arg1, arg2, arg3, arg4, rsp: stack.as_mut_ptr() as u64 }
    }

    #[test]
    fn iocp_create_post_remove_query_wait() {
        let mut stack = [0u64; 16];
        let mut h: u64 = 0;
        assert_eq!(nt_create_io_completion(args(
            &mut h as *mut u64 as u64, 0x0010_0003, 0, 2, &mut stack)), STATUS_SUCCESS);
        assert_ne!(h, 0);
        // Empty port: poll-remove times out, wait poll times out,
        // query depth 0.
        let (mut key, mut apc, mut iosb) = (0u64, 0u64, [0u64; 2]);
        let zero: i64 = 0;
        stack[5] = &zero as *const i64 as u64;
        assert_eq!(nt_remove_io_completion(args(h, &mut key as *mut u64 as u64,
            &mut apc as *mut u64 as u64, iosb.as_mut_ptr() as u64, &mut stack)),
            STATUS_TIMEOUT);
        assert_eq!(nt_wait_for_single_object(args(h, 0,
            &zero as *const i64 as u64, 0, &mut stack)), STATUS_TIMEOUT);
        let (mut depth, mut retlen) = (0u32, 0u32);
        stack[5] = &mut retlen as *mut u32 as u64;
        assert_eq!(nt_query_io_completion(args(h, 0,
            &mut depth as *mut u32 as u64, 4, &mut stack)), STATUS_SUCCESS);
        assert_eq!((depth, retlen), (0, 4));
        assert_eq!(nt_query_io_completion(args(h, 7,
            &mut depth as *mut u32 as u64, 4, &mut stack)), STATUS_INVALID_INFO_CLASS);
        // Post two packets; port becomes signaled; wait observes
        // without dequeuing.
        stack[5] = 111;
        assert_eq!(nt_set_io_completion(args(h, 10, 20, 0, &mut stack)), STATUS_SUCCESS);
        stack[5] = 222;
        assert_eq!(nt_set_io_completion(args(h, 11, 21, 0xC000_0008, &mut stack)),
                   STATUS_SUCCESS);
        assert_eq!(nt_wait_for_single_object(args(h, 0,
            &zero as *const i64 as u64, 0, &mut stack)), STATUS_SUCCESS);
        stack[5] = &mut retlen as *mut u32 as u64;
        assert_eq!(nt_query_io_completion(args(h, 0,
            &mut depth as *mut u32 as u64, 4, &mut stack)), STATUS_SUCCESS);
        assert_eq!(depth, 2, "wait must not dequeue");
        // FIFO remove with exact packet fields.
        stack[5] = &zero as *const i64 as u64;
        assert_eq!(nt_remove_io_completion(args(h, &mut key as *mut u64 as u64,
            &mut apc as *mut u64 as u64, iosb.as_mut_ptr() as u64, &mut stack)),
            STATUS_SUCCESS);
        assert_eq!((key, apc, iosb), (10, 20, [0, 111]));
        // RemoveEx takes the rest; alertable refused, not faked.
        let mut entries = [0u64; 8];
        let mut removed: u32 = 0;
        stack[5] = &zero as *const i64 as u64;
        stack[6] = 1; // Alertable
        assert_eq!(nt_remove_io_completion_ex(args(h, entries.as_mut_ptr() as u64,
            2, &mut removed as *mut u32 as u64, &mut stack)), STATUS_NOT_IMPLEMENTED);
        stack[6] = 0;
        assert_eq!(nt_remove_io_completion_ex(args(h, entries.as_mut_ptr() as u64,
            2, &mut removed as *mut u32 as u64, &mut stack)), STATUS_SUCCESS);
        assert_eq!(removed, 1);
        assert_eq!(&entries[..4], &[11, 21, 0xC000_0008, 222]);
        // Drained: timeout again; bad handle / wrong type honest.
        assert_eq!(nt_remove_io_completion_ex(args(h, entries.as_mut_ptr() as u64,
            2, &mut removed as *mut u32 as u64, &mut stack)), STATUS_TIMEOUT);
        assert_eq!(removed, 0);
        stack[5] = 0;
        assert_eq!(nt_set_io_completion(args(0xdead, 1, 2, 0, &mut stack)),
                   STATUS_INVALID_HANDLE);
        let mut ev: u64 = 0;
        stack[5] = 0;
        assert_eq!(nt_create_event(args(&mut ev as *mut u64 as u64,
            0x0010_0003, 0, 0, &mut stack)), STATUS_SUCCESS);
        assert_eq!(nt_set_io_completion(args(ev, 1, 2, 0, &mut stack)),
                   STATUS_OBJECT_TYPE_MISMATCH);
    }
}
