//! Our kernel32.dll — Microsoft-compatible, better.
//! Thin wrappers over our KernelBase.dll, resolved at runtime (DllMain +
//! lazy fallback) by walking the PEB LDR list + parsing KernelBase's
//! export directory. No raw-dylib imports: kernel32 exports the same
//! names it imports from KernelBase, and a raw-dylib import thunk would
//! collide with the export of the same name at link time.

#![cfg(target_os = "windows")]
#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use ourdlls_common::*;

#[panic_handler]
#[cfg(not(test))]
fn panic_handler(_info: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

type FnGetStdHandle = unsafe extern "C" fn(DWORD) -> HANDLE;
type FnWriteFile = unsafe extern "C" fn(HANDLE, *const c_void, DWORD, *mut DWORD, PVOID) -> BOOL;
type FnReadFile = unsafe extern "C" fn(HANDLE, *mut c_void, DWORD, *mut DWORD, PVOID) -> BOOL;
type FnCloseHandle = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnGetLastError = unsafe extern "C" fn() -> DWORD;
type FnSetLastError = unsafe extern "C" fn(DWORD);
type FnGetCurrentProcessId = unsafe extern "C" fn() -> DWORD;
type FnGetCurrentThreadId = unsafe extern "C" fn() -> DWORD;
type FnGetCurrentProcess = unsafe extern "C" fn() -> HANDLE;
type FnGetCurrentThread = unsafe extern "C" fn() -> HANDLE;
type FnExitProcess = unsafe extern "C" fn(DWORD) -> !;
type FnTerminateProcess = unsafe extern "C" fn(HANDLE, DWORD) -> BOOL;
type FnGetModuleHandleA = unsafe extern "C" fn(PCSTR) -> HANDLE;
type FnGetModuleHandleW = unsafe extern "C" fn(PCWSTR) -> HANDLE;
type FnGetProcAddress = unsafe extern "C" fn(HANDLE, PCSTR) -> PVOID;
type FnLoadLibraryA = unsafe extern "C" fn(PCSTR) -> HANDLE;
type FnLoadLibraryW = unsafe extern "C" fn(PCWSTR) -> HANDLE;
type FnFreeLibrary = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnGetModuleFileNameA = unsafe extern "C" fn(HANDLE, PSTR, DWORD) -> DWORD;
type FnGetModuleFileNameW = unsafe extern "C" fn(HANDLE, PWSTR, DWORD) -> DWORD;
type FnInitializeCriticalSection = unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION);
type FnEnterCriticalSection = unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION);
type FnLeaveCriticalSection = unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION);
type FnDeleteCriticalSection = unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION);
type FnTryEnterCriticalSection = unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION) -> BOOL;
type FnSleep = unsafe extern "C" fn(DWORD);
type FnTlsAlloc = unsafe extern "C" fn() -> DWORD;
type FnTlsGetValue = unsafe extern "C" fn(DWORD) -> LPVOID;
type FnTlsSetValue = unsafe extern "C" fn(DWORD, LPVOID) -> BOOL;
type FnTlsFree = unsafe extern "C" fn(DWORD) -> BOOL;
type FnVirtualAlloc =
    unsafe extern "C" fn(LPVOID, SIZE_T, DWORD, DWORD) -> LPVOID;
type FnVirtualFree = unsafe extern "C" fn(LPVOID, SIZE_T, DWORD) -> BOOL;
type FnVirtualProtect =
    unsafe extern "C" fn(LPVOID, SIZE_T, DWORD, *mut DWORD) -> BOOL;
type FnVirtualQuery = unsafe extern "C" fn(LPCVOID, PVOID, SIZE_T) -> SIZE_T;
type FnHeapAlloc = unsafe extern "C" fn(HANDLE, DWORD, SIZE_T) -> LPVOID;
type FnHeapFree = unsafe extern "C" fn(HANDLE, DWORD, LPVOID) -> BOOL;
type FnHeapReAlloc = unsafe extern "C" fn(HANDLE, DWORD, LPVOID, SIZE_T) -> LPVOID;
type FnHeapSize = unsafe extern "C" fn(HANDLE, DWORD, LPVOID) -> SIZE_T;
type FnGetProcessHeap = unsafe extern "C" fn() -> HANDLE;
type FnHeapCreate = unsafe extern "C" fn(DWORD, SIZE_T, SIZE_T) -> HANDLE;
type FnSetUnhandledExceptionFilter = unsafe extern "C" fn(PVOID) -> PVOID;
type FnGetCommandLineW = unsafe extern "C" fn() -> PCWSTR;
type FnGetCommandLineA = unsafe extern "C" fn() -> PCSTR;
type FnGetTickCount = unsafe extern "C" fn() -> DWORD;
type FnGetTickCount64 = unsafe extern "C" fn() -> ULONGLONG;
type FnGetSystemTimeAsFileTime = unsafe extern "C" fn(*mut i64);
type FnGetACP = unsafe extern "C" fn() -> DWORD;
type FnGetOEMCP = unsafe extern "C" fn() -> DWORD;
type FnMultiByteToWideChar =
    unsafe extern "C" fn(DWORD, DWORD, PCSTR, i32, PWSTR, i32) -> i32;
type FnWideCharToMultiByte =
    unsafe extern "C" fn(DWORD, DWORD, PCWSTR, i32, PSTR, i32, PCSTR, *mut BOOL) -> i32;
type FnIsDebuggerPresent = unsafe extern "C" fn() -> BOOL;
type FnCreateFileW = unsafe extern "C" fn(
    PCWSTR,
    DWORD,
    DWORD,
    PVOID,
    DWORD,
    DWORD,
    HANDLE,
) -> HANDLE;
type FnCreateFileA = unsafe extern "C" fn(
    PCSTR,
    DWORD,
    DWORD,
    PVOID,
    DWORD,
    DWORD,
    HANDLE,
) -> HANDLE;

type FnWaitForSingleObject = unsafe extern "C" fn(HANDLE, DWORD) -> DWORD;
type FnWaitForSingleObjectEx = unsafe extern "C" fn(HANDLE, DWORD, BOOL) -> DWORD;
type FnWaitForMultipleObjects =
    unsafe extern "C" fn(DWORD, *const HANDLE, BOOL, DWORD) -> DWORD;
type FnSetEvent = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnResetEvent = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnCreateEventExW = unsafe extern "C" fn(PVOID, PCWSTR, DWORD, BOOL) -> HANDLE;
type FnCreateEventW = unsafe extern "C" fn(PVOID, BOOL, BOOL, PCWSTR) -> HANDLE;
type FnCreateMutexExW = unsafe extern "C" fn(PVOID, PCWSTR, DWORD, DWORD) -> HANDLE;
type FnCreateMutexW = unsafe extern "C" fn(PVOID, BOOL, PCWSTR) -> HANDLE;
type FnReleaseMutex = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnCreateSemaphoreExW =
    unsafe extern "C" fn(PVOID, LONG, LONG, PCWSTR, DWORD, DWORD) -> HANDLE;
type FnOpenSemaphoreW = unsafe extern "C" fn(DWORD, BOOL, PCWSTR) -> HANDLE;
type FnReleaseSemaphore = unsafe extern "C" fn(HANDLE, LONG, *mut LONG) -> BOOL;
type FnInitializeCriticalSectionEx =
    unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION, DWORD, DWORD) -> BOOL;
type FnInitializeSListHead = unsafe extern "C" fn(PVOID);
type FnAcquireSRWLockExclusive = unsafe extern "C" fn(PVOID);
type FnReleaseSRWLockExclusive = unsafe extern "C" fn(PVOID);
type FnAcquireSRWLockShared = unsafe extern "C" fn(PVOID);
type FnReleaseSRWLockShared = unsafe extern "C" fn(PVOID);
type FnGlobalAlloc = unsafe extern "C" fn(DWORD, SIZE_T) -> HANDLE;
type FnGlobalFree = unsafe extern "C" fn(HANDLE) -> HANDLE;
type FnGlobalLock = unsafe extern "C" fn(HANDLE) -> LPVOID;
type FnGlobalUnlock = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnGlobalSize = unsafe extern "C" fn(HANDLE) -> SIZE_T;
type FnGlobalFlags = unsafe extern "C" fn(HANDLE) -> DWORD;
type FnGlobalHandle = unsafe extern "C" fn(LPCVOID) -> HANDLE;
type FnGlobalReAlloc = unsafe extern "C" fn(HANDLE, SIZE_T, DWORD) -> HANDLE;
type FnLocalAlloc = unsafe extern "C" fn(DWORD, SIZE_T) -> HANDLE;
type FnLocalFree = unsafe extern "C" fn(HANDLE) -> HANDLE;
type FnLocalLock = unsafe extern "C" fn(HANDLE) -> LPVOID;
type FnLocalUnlock = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnLocalReAlloc = unsafe extern "C" fn(HANDLE, SIZE_T, DWORD) -> HANDLE;
type FnLocalSize = unsafe extern "C" fn(HANDLE) -> SIZE_T;
type FnHeapSetInformation = unsafe extern "C" fn(HANDLE, ULONG, PVOID, SIZE_T) -> BOOL;
type FnCreateFileMappingW =
    unsafe extern "C" fn(HANDLE, PVOID, DWORD, DWORD, DWORD, PCWSTR) -> HANDLE;
type FnMapViewOfFile = unsafe extern "C" fn(HANDLE, DWORD, DWORD, DWORD, SIZE_T) -> LPVOID;
type FnUnmapViewOfSection = unsafe extern "C" fn(PVOID) -> BOOL;
type FnUnmapViewOfFile = unsafe extern "C" fn(LPVOID) -> BOOL;
type FnGetFileType = unsafe extern "C" fn(HANDLE) -> DWORD;
type FnHeapDestroy = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnInitializeCriticalSectionAndSpinCount =
    unsafe extern "C" fn(*mut RTL_CRITICAL_SECTION, DWORD) -> BOOL;
type FnGetSystemTime = unsafe extern "C" fn(PVOID);
type FnGetLocalTime = unsafe extern "C" fn(PVOID);
type FnGetModuleHandleExW = unsafe extern "C" fn(DWORD, PCWSTR, *mut HANDLE) -> BOOL;
type FnGetModuleHandleExA = unsafe extern "C" fn(DWORD, PCSTR, *mut HANDLE) -> BOOL;
type FnGetVersionExW = unsafe extern "C" fn(PVOID) -> BOOL;
type FnFlsAlloc = unsafe extern "C" fn(PVOID) -> DWORD;
type FnFlsFree = unsafe extern "C" fn(DWORD) -> BOOL;
type FnFlsGetValue = unsafe extern "C" fn(DWORD) -> PVOID;
type FnFlsSetValue = unsafe extern "C" fn(DWORD, PVOID) -> BOOL;
type FnLoadLibraryExW = unsafe extern "C" fn(PCWSTR, HANDLE, DWORD) -> HANDLE;
type FnLoadLibraryExA = unsafe extern "C" fn(PCSTR, HANDLE, DWORD) -> HANDLE;
type FnGetStartupInfoW = unsafe extern "C" fn(PVOID);
type FnGetStartupInfoA = unsafe extern "C" fn(PVOID);
type FnGetEnvironmentStringsW = unsafe extern "C" fn() -> PWSTR;
type FnFreeEnvironmentStringsW = unsafe extern "C" fn(PWSTR) -> BOOL;
type FnGetEnvironmentVariableW = unsafe extern "C" fn(PCWSTR, PWSTR, DWORD) -> DWORD;
type FnFormatMessageW =
    unsafe extern "C" fn(DWORD, PVOID, DWORD, DWORD, PWSTR, DWORD, PVOID) -> DWORD;
type FnFindFirstFileW = unsafe extern "C" fn(PCWSTR, PVOID) -> HANDLE;
type FnFindNextFileW = unsafe extern "C" fn(HANDLE, PVOID) -> BOOL;
type FnFindClose = unsafe extern "C" fn(HANDLE) -> BOOL;
type FnGetFullPathNameW = unsafe extern "C" fn(PCWSTR, DWORD, PWSTR, *mut PWSTR) -> DWORD;
type FnGetFileAttributesW = unsafe extern "C" fn(PCWSTR) -> DWORD;
type FnGetDiskFreeSpaceExW = unsafe extern "C" fn(
    PCWSTR,
    *mut ULONGLONG,
    *mut ULONGLONG,
    *mut ULONGLONG,
) -> BOOL;
type FnCompareStringOrdinal =
    unsafe extern "C" fn(PCWSTR, i32, PCWSTR, i32, BOOL) -> i32;
type FnFindNLSString =
    unsafe extern "C" fn(DWORD, DWORD, PCWSTR, i32, PCWSTR, i32, *mut i32) -> i32;
type FnFoldStringW = unsafe extern "C" fn(DWORD, PCWSTR, i32, PWSTR, i32) -> i32;
type FnlstrcmpiW = unsafe extern "C" fn(PCWSTR, PCWSTR) -> i32;
type FnGetProfileIntW = unsafe extern "C" fn(PCWSTR, PCWSTR, i32) -> DWORD;
type FnGetProfileIntA = unsafe extern "C" fn(PCSTR, PCSTR, i32) -> DWORD;
type FnGetProfileStringW = unsafe extern "C" fn(PCWSTR, PCWSTR, PCWSTR, PWSTR, DWORD) -> DWORD;
type FnGetProfileStringA = unsafe extern "C" fn(PCSTR, PCSTR, PCSTR, PSTR, DWORD) -> DWORD;
type FnWriteProfileStringW = unsafe extern "C" fn(PCWSTR, PCWSTR, PCWSTR) -> BOOL;
type FnWriteProfileStringA = unsafe extern "C" fn(PCSTR, PCSTR, PCSTR) -> BOOL;
type FnFindResourceExW = unsafe extern "C" fn(HANDLE, PCWSTR, PCWSTR, WORD) -> HANDLE;
type FnFindResourceExA = unsafe extern "C" fn(HANDLE, PCSTR, PCSTR, WORD) -> HANDLE;
type FnLoadResource = unsafe extern "C" fn(HANDLE, HANDLE) -> HANDLE;
type FnLockResource = unsafe extern "C" fn(HANDLE) -> PVOID;
type FnSizeofResource = unsafe extern "C" fn(HANDLE, HANDLE) -> DWORD;
type FnEnumResourceNamesExW = unsafe extern "C" fn(HANDLE, PCWSTR, PVOID, isize, DWORD, WORD) -> BOOL;
type FnRegisterWaitForInputIdle = unsafe extern "C" fn(HANDLE) -> HANDLE;
type FnLoadStringBaseExW = unsafe extern "C" fn(HANDLE, DWORD, PWSTR, i32, WORD) -> i32;
type FnWTSGetServiceSessionId = unsafe extern "C" fn(*mut DWORD) -> BOOL;
type FnVerifyVersionInfoW = unsafe extern "C" fn(PVOID, DWORD, ULONGLONG) -> BOOL;
type FnLoadAppInitDlls = unsafe extern "C" fn();
type FnAddAtomA = unsafe extern "C" fn(PCSTR) -> WORD;
type FnAddAtomW = unsafe extern "C" fn(PCWSTR) -> WORD;
type FnDeleteAtom = unsafe extern "C" fn(WORD) -> WORD;
type FnGetAtomNameA = unsafe extern "C" fn(WORD, PSTR, i32) -> DWORD;
type FnGetAtomNameW = unsafe extern "C" fn(WORD, PWSTR, i32) -> DWORD;
type FnGlobalAddAtomA = unsafe extern "C" fn(PCSTR) -> WORD;
type FnGlobalAddAtomW = unsafe extern "C" fn(PCWSTR) -> WORD;
type FnGlobalDeleteAtom = unsafe extern "C" fn(WORD) -> WORD;
type FnGlobalFindAtomA = unsafe extern "C" fn(PCSTR) -> WORD;
type FnGlobalFindAtomW = unsafe extern "C" fn(PCWSTR) -> WORD;
type FnGlobalGetAtomNameA = unsafe extern "C" fn(WORD, PSTR, i32) -> DWORD;
type FnGlobalGetAtomNameW = unsafe extern "C" fn(WORD, PWSTR, i32) -> DWORD;
type FnGetPrivateProfileStringW = unsafe extern "C" fn(PCWSTR, PCWSTR, PCWSTR, PWSTR, DWORD, PCWSTR) -> DWORD;
type FnWritePrivateProfileStringW = unsafe extern "C" fn(PCWSTR, PCWSTR, PCWSTR, PCWSTR) -> BOOL;
type FnGetPrivateProfileStringA = unsafe extern "C" fn(PCSTR, PCSTR, PCSTR, PSTR, DWORD, PCSTR) -> DWORD;
type FnWritePrivateProfileStringA = unsafe extern "C" fn(PCSTR, PCSTR, PCSTR, PCSTR) -> BOOL;
type FnGetPrivateProfileIntW = unsafe extern "C" fn(PCWSTR, PCWSTR, i32, PCWSTR) -> DWORD;
type FnGetPrivateProfileIntA = unsafe extern "C" fn(PCSTR, PCSTR, i32, PCSTR) -> DWORD;
type FnGetPrivateProfileSectionW = unsafe extern "C" fn(PCWSTR, PWSTR, DWORD, PCWSTR) -> DWORD;
type FnGetPrivateProfileSectionA = unsafe extern "C" fn(PCSTR, PSTR, DWORD, PCSTR) -> DWORD;
type FnlstrlenA = unsafe extern "C" fn(PCSTR) -> i32;
type FnlstrlenW = unsafe extern "C" fn(PCWSTR) -> i32;
type FnCharLowerW = unsafe extern "C" fn(PWSTR) -> PWSTR;
type FnCharUpperW = unsafe extern "C" fn(PWSTR) -> PWSTR;
type FnCharLowerBuffW = unsafe extern "C" fn(PWSTR, DWORD) -> DWORD;
type FnCharUpperBuffW = unsafe extern "C" fn(PWSTR, DWORD) -> DWORD;
type FnCharNextW = unsafe extern "C" fn(PCWSTR) -> PCWSTR;
type FnCharPrevW = unsafe extern "C" fn(PCWSTR, PCWSTR) -> PCWSTR;
type FnIsCharAlphaW = unsafe extern "C" fn(u16) -> BOOL;
type FnIsCharAlphaNumericW = unsafe extern "C" fn(u16) -> BOOL;
type FnIsCharLowerW = unsafe extern "C" fn(u16) -> BOOL;
type FnIsCharUpperW = unsafe extern "C" fn(u16) -> BOOL;
type FnCharLowerA = unsafe extern "C" fn(PSTR) -> PSTR;
type FnCharUpperA = unsafe extern "C" fn(PSTR) -> PSTR;
type FnCharLowerBuffA = unsafe extern "C" fn(PSTR, DWORD) -> DWORD;
type FnCharUpperBuffA = unsafe extern "C" fn(PSTR, DWORD) -> DWORD;
type FnCharNextA = unsafe extern "C" fn(PCSTR) -> PCSTR;
type FnCharNextExA = unsafe extern "C" fn(WORD, PCSTR, DWORD) -> PCSTR;
type FnCharPrevA = unsafe extern "C" fn(PCSTR, PCSTR) -> PCSTR;
type FnCharPrevExA = unsafe extern "C" fn(WORD, PCSTR, PCSTR, DWORD) -> PCSTR;
type FnIsCharAlphaA = unsafe extern "C" fn(CHAR) -> BOOL;
type FnIsCharAlphaNumericA = unsafe extern "C" fn(CHAR) -> BOOL;
type FnIsCharLowerA = unsafe extern "C" fn(CHAR) -> BOOL;
type FnIsCharUpperA = unsafe extern "C" fn(CHAR) -> BOOL;
type FnMulDiv = unsafe extern "C" fn(i32, i32, i32) -> i32;
type FnGetUserDefaultUILanguage = unsafe extern "C" fn() -> WORD;
type FnCreateThreadpoolTimer = unsafe extern "C" fn(PVOID, PVOID, PVOID) -> HANDLE;
type FnCloseThreadpoolTimer = unsafe extern "C" fn(HANDLE);
type FnSetThreadpoolTimer = unsafe extern "C" fn(HANDLE, PVOID, DWORD, DWORD) -> BOOL;
type FnWaitForThreadpoolTimerCallbacks = unsafe extern "C" fn(HANDLE, BOOL);
type FnCSpecificHandler = unsafe extern "C" fn() -> u64;
type FnCxxFrameHandler3 = unsafe extern "C" fn() -> u64;
type FnCxxThrowException = unsafe extern "C" fn() -> u64;
type FnDebugBreak = unsafe extern "C" fn() -> u64;
type FnDelayLoadFailureHook = unsafe extern "C" fn() -> u64;
type FnResolveDelayLoadedAPI = unsafe extern "C" fn() -> u64;
type FnGetProcessMitigationPolicy = unsafe extern "C" fn() -> u64;
type FnRegisterApplicationRestart = unsafe extern "C" fn() -> u64;

struct Kb {
    GetStdHandle: Option<FnGetStdHandle>,
    WriteFile: Option<FnWriteFile>,
    ReadFile: Option<FnReadFile>,
    CloseHandle: Option<FnCloseHandle>,
    GetLastError: Option<FnGetLastError>,
    SetLastError: Option<FnSetLastError>,
    GetCurrentProcessId: Option<FnGetCurrentProcessId>,
    GetCurrentThreadId: Option<FnGetCurrentThreadId>,
    GetCurrentProcess: Option<FnGetCurrentProcess>,
    GetCurrentThread: Option<FnGetCurrentThread>,
    ExitProcess: Option<FnExitProcess>,
    TerminateProcess: Option<FnTerminateProcess>,
    GetModuleHandleA: Option<FnGetModuleHandleA>,
    GetModuleHandleW: Option<FnGetModuleHandleW>,
    GetProcAddress: Option<FnGetProcAddress>,
    LoadLibraryA: Option<FnLoadLibraryA>,
    LoadLibraryW: Option<FnLoadLibraryW>,
    FreeLibrary: Option<FnFreeLibrary>,
    GetModuleFileNameA: Option<FnGetModuleFileNameA>,
    GetModuleFileNameW: Option<FnGetModuleFileNameW>,
    InitializeCriticalSection: Option<FnInitializeCriticalSection>,
    EnterCriticalSection: Option<FnEnterCriticalSection>,
    LeaveCriticalSection: Option<FnLeaveCriticalSection>,
    DeleteCriticalSection: Option<FnDeleteCriticalSection>,
    TryEnterCriticalSection: Option<FnTryEnterCriticalSection>,
    Sleep: Option<FnSleep>,
    TlsAlloc: Option<FnTlsAlloc>,
    TlsGetValue: Option<FnTlsGetValue>,
    TlsSetValue: Option<FnTlsSetValue>,
    TlsFree: Option<FnTlsFree>,
    VirtualAlloc: Option<FnVirtualAlloc>,
    VirtualFree: Option<FnVirtualFree>,
    VirtualProtect: Option<FnVirtualProtect>,
    VirtualQuery: Option<FnVirtualQuery>,
    HeapAlloc: Option<FnHeapAlloc>,
    HeapFree: Option<FnHeapFree>,
    HeapReAlloc: Option<FnHeapReAlloc>,
    HeapSize: Option<FnHeapSize>,
    GetProcessHeap: Option<FnGetProcessHeap>,
    HeapCreate: Option<FnHeapCreate>,
    SetUnhandledExceptionFilter: Option<FnSetUnhandledExceptionFilter>,
    GetCommandLineW: Option<FnGetCommandLineW>,
    GetCommandLineA: Option<FnGetCommandLineA>,
    GetTickCount: Option<FnGetTickCount>,
    GetTickCount64: Option<FnGetTickCount64>,
    GetSystemTimeAsFileTime: Option<FnGetSystemTimeAsFileTime>,
    GetACP: Option<FnGetACP>,
    GetOEMCP: Option<FnGetOEMCP>,
    MultiByteToWideChar: Option<FnMultiByteToWideChar>,
    WideCharToMultiByte: Option<FnWideCharToMultiByte>,
    IsDebuggerPresent: Option<FnIsDebuggerPresent>,
    CreateFileW: Option<FnCreateFileW>,
    CreateFileA: Option<FnCreateFileA>,
    WaitForSingleObject: Option<FnWaitForSingleObject>,
    WaitForSingleObjectEx: Option<FnWaitForSingleObjectEx>,
    WaitForMultipleObjects: Option<FnWaitForMultipleObjects>,
    SetEvent: Option<FnSetEvent>,
    ResetEvent: Option<FnResetEvent>,
    CreateEventExW: Option<FnCreateEventExW>,
    CreateEventW: Option<FnCreateEventW>,
    CreateMutexExW: Option<FnCreateMutexExW>,
    CreateMutexW: Option<FnCreateMutexW>,
    ReleaseMutex: Option<FnReleaseMutex>,
    CreateSemaphoreExW: Option<FnCreateSemaphoreExW>,
    OpenSemaphoreW: Option<FnOpenSemaphoreW>,
    ReleaseSemaphore: Option<FnReleaseSemaphore>,
    InitializeCriticalSectionEx: Option<FnInitializeCriticalSectionEx>,
    InitializeSListHead: Option<FnInitializeSListHead>,
    AcquireSRWLockExclusive: Option<FnAcquireSRWLockExclusive>,
    ReleaseSRWLockExclusive: Option<FnReleaseSRWLockExclusive>,
    AcquireSRWLockShared: Option<FnAcquireSRWLockShared>,
    ReleaseSRWLockShared: Option<FnReleaseSRWLockShared>,
    GlobalAlloc: Option<FnGlobalAlloc>,
    GlobalFree: Option<FnGlobalFree>,
    GlobalLock: Option<FnGlobalLock>,
    GlobalUnlock: Option<FnGlobalUnlock>,
    GlobalSize: Option<FnGlobalSize>,
    GlobalFlags: Option<FnGlobalFlags>,
    GlobalHandle: Option<FnGlobalHandle>,
    GlobalReAlloc: Option<FnGlobalReAlloc>,
    LocalAlloc: Option<FnLocalAlloc>,
    LocalFree: Option<FnLocalFree>,
    LocalLock: Option<FnLocalLock>,
    LocalUnlock: Option<FnLocalUnlock>,
    LocalReAlloc: Option<FnLocalReAlloc>,
    LocalSize: Option<FnLocalSize>,
    HeapSetInformation: Option<FnHeapSetInformation>,
    CreateFileMappingW: Option<FnCreateFileMappingW>,
    MapViewOfFile: Option<FnMapViewOfFile>,
    UnmapViewOfSection: Option<FnUnmapViewOfSection>,
    UnmapViewOfFile: Option<FnUnmapViewOfFile>,
    GetFileType: Option<FnGetFileType>,
    HeapDestroy: Option<FnHeapDestroy>,
    InitializeCriticalSectionAndSpinCount: Option<FnInitializeCriticalSectionAndSpinCount>,
    GetSystemTime: Option<FnGetSystemTime>,
    GetLocalTime: Option<FnGetLocalTime>,
    GetModuleHandleExW: Option<FnGetModuleHandleExW>,
    GetModuleHandleExA: Option<FnGetModuleHandleExA>,
    GetVersionExW: Option<FnGetVersionExW>,
    FlsAlloc: Option<FnFlsAlloc>,
    FlsFree: Option<FnFlsFree>,
    FlsGetValue: Option<FnFlsGetValue>,
    FlsSetValue: Option<FnFlsSetValue>,
    LoadLibraryExW: Option<FnLoadLibraryExW>,
    LoadLibraryExA: Option<FnLoadLibraryExA>,
    GetStartupInfoW: Option<FnGetStartupInfoW>,
    GetStartupInfoA: Option<FnGetStartupInfoA>,
    GetEnvironmentStringsW: Option<FnGetEnvironmentStringsW>,
    FreeEnvironmentStringsW: Option<FnFreeEnvironmentStringsW>,
    GetEnvironmentVariableW: Option<FnGetEnvironmentVariableW>,
    FormatMessageW: Option<FnFormatMessageW>,
    FindFirstFileW: Option<FnFindFirstFileW>,
    FindNextFileW: Option<FnFindNextFileW>,
    FindClose: Option<FnFindClose>,
    GetFullPathNameW: Option<FnGetFullPathNameW>,
    GetFileAttributesW: Option<FnGetFileAttributesW>,
    GetDiskFreeSpaceExW: Option<FnGetDiskFreeSpaceExW>,
    CompareStringOrdinal: Option<FnCompareStringOrdinal>,
    FindNLSString: Option<FnFindNLSString>,
    FoldStringW: Option<FnFoldStringW>,
    lstrcmpiW: Option<FnlstrcmpiW>,
    GetProfileIntW: Option<FnGetProfileIntW>,
    GetProfileIntA: Option<FnGetProfileIntA>,
    GetProfileStringW: Option<FnGetProfileStringW>,
    GetProfileStringA: Option<FnGetProfileStringA>,
    WriteProfileStringW: Option<FnWriteProfileStringW>,
    WriteProfileStringA: Option<FnWriteProfileStringA>,
    FindResourceExW: Option<FnFindResourceExW>,
    FindResourceExA: Option<FnFindResourceExA>,
    LoadResource: Option<FnLoadResource>,
    LockResource: Option<FnLockResource>,
    SizeofResource: Option<FnSizeofResource>,
    EnumResourceNamesExW: Option<FnEnumResourceNamesExW>,
    RegisterWaitForInputIdle: Option<FnRegisterWaitForInputIdle>,
    LoadStringBaseExW: Option<FnLoadStringBaseExW>,
    WTSGetServiceSessionId: Option<FnWTSGetServiceSessionId>,
    VerifyVersionInfoW: Option<FnVerifyVersionInfoW>,
    LoadAppInitDlls: Option<FnLoadAppInitDlls>,
    AddAtomA: Option<FnAddAtomA>,
    AddAtomW: Option<FnAddAtomW>,
    DeleteAtom: Option<FnDeleteAtom>,
    GetAtomNameA: Option<FnGetAtomNameA>,
    GetAtomNameW: Option<FnGetAtomNameW>,
    GlobalAddAtomA: Option<FnGlobalAddAtomA>,
    GlobalAddAtomW: Option<FnGlobalAddAtomW>,
    GlobalDeleteAtom: Option<FnGlobalDeleteAtom>,
    GlobalFindAtomA: Option<FnGlobalFindAtomA>,
    GlobalFindAtomW: Option<FnGlobalFindAtomW>,
    GlobalGetAtomNameA: Option<FnGlobalGetAtomNameA>,
    GlobalGetAtomNameW: Option<FnGlobalGetAtomNameW>,
    GetPrivateProfileStringW: Option<FnGetPrivateProfileStringW>,
    WritePrivateProfileStringW: Option<FnWritePrivateProfileStringW>,
    GetPrivateProfileStringA: Option<FnGetPrivateProfileStringA>,
    WritePrivateProfileStringA: Option<FnWritePrivateProfileStringA>,
    GetPrivateProfileIntW: Option<FnGetPrivateProfileIntW>,
    GetPrivateProfileIntA: Option<FnGetPrivateProfileIntA>,
    GetPrivateProfileSectionW: Option<FnGetPrivateProfileSectionW>,
    GetPrivateProfileSectionA: Option<FnGetPrivateProfileSectionA>,
    lstrlenA: Option<FnlstrlenA>,
    lstrlenW: Option<FnlstrlenW>,
    CharLowerW: Option<FnCharLowerW>,
    CharUpperW: Option<FnCharUpperW>,
    CharLowerBuffW: Option<FnCharLowerBuffW>,
    CharUpperBuffW: Option<FnCharUpperBuffW>,
    CharNextW: Option<FnCharNextW>,
    CharPrevW: Option<FnCharPrevW>,
    IsCharAlphaW: Option<FnIsCharAlphaW>,
    IsCharAlphaNumericW: Option<FnIsCharAlphaNumericW>,
    IsCharLowerW: Option<FnIsCharLowerW>,
    IsCharUpperW: Option<FnIsCharUpperW>,
    CharLowerA: Option<FnCharLowerA>,
    CharUpperA: Option<FnCharUpperA>,
    CharLowerBuffA: Option<FnCharLowerBuffA>,
    CharUpperBuffA: Option<FnCharUpperBuffA>,
    CharNextA: Option<FnCharNextA>,
    CharNextExA: Option<FnCharNextExA>,
    CharPrevA: Option<FnCharPrevA>,
    CharPrevExA: Option<FnCharPrevExA>,
    IsCharAlphaA: Option<FnIsCharAlphaA>,
    IsCharAlphaNumericA: Option<FnIsCharAlphaNumericA>,
    IsCharLowerA: Option<FnIsCharLowerA>,
    IsCharUpperA: Option<FnIsCharUpperA>,
    MulDiv: Option<FnMulDiv>,
    GetUserDefaultUILanguage: Option<FnGetUserDefaultUILanguage>,
    CreateThreadpoolTimer: Option<FnCreateThreadpoolTimer>,
    CloseThreadpoolTimer: Option<FnCloseThreadpoolTimer>,
    SetThreadpoolTimer: Option<FnSetThreadpoolTimer>,
    WaitForThreadpoolTimerCallbacks: Option<FnWaitForThreadpoolTimerCallbacks>,
    CSpecificHandler: Option<FnCSpecificHandler>,
    CxxFrameHandler3: Option<FnCxxFrameHandler3>,
    CxxThrowException: Option<FnCxxThrowException>,
    DebugBreak: Option<FnDebugBreak>,
    DelayLoadFailureHook: Option<FnDelayLoadFailureHook>,
    ResolveDelayLoadedAPI: Option<FnResolveDelayLoadedAPI>,
    GetProcessMitigationPolicy: Option<FnGetProcessMitigationPolicy>,
    RegisterApplicationRestart: Option<FnRegisterApplicationRestart>,
}

static mut KB: Kb = Kb {
    GetStdHandle: None,
    WriteFile: None,
    ReadFile: None,
    CloseHandle: None,
    GetLastError: None,
    SetLastError: None,
    GetCurrentProcessId: None,
    GetCurrentThreadId: None,
    GetCurrentProcess: None,
    GetCurrentThread: None,
    ExitProcess: None,
    TerminateProcess: None,
    GetModuleHandleA: None,
    GetModuleHandleW: None,
    GetProcAddress: None,
    LoadLibraryA: None,
    LoadLibraryW: None,
    FreeLibrary: None,
    GetModuleFileNameA: None,
    GetModuleFileNameW: None,
    InitializeCriticalSection: None,
    EnterCriticalSection: None,
    LeaveCriticalSection: None,
    DeleteCriticalSection: None,
    TryEnterCriticalSection: None,
    Sleep: None,
    TlsAlloc: None,
    TlsGetValue: None,
    TlsSetValue: None,
    TlsFree: None,
    VirtualAlloc: None,
    VirtualFree: None,
    VirtualProtect: None,
    VirtualQuery: None,
    HeapAlloc: None,
    HeapFree: None,
    HeapReAlloc: None,
    HeapSize: None,
    GetProcessHeap: None,
    HeapCreate: None,
    SetUnhandledExceptionFilter: None,
    GetCommandLineW: None,
    GetCommandLineA: None,
    GetTickCount: None,
    GetTickCount64: None,
    GetSystemTimeAsFileTime: None,
    GetACP: None,
    GetOEMCP: None,
    MultiByteToWideChar: None,
    WideCharToMultiByte: None,
    IsDebuggerPresent: None,
    CreateFileW: None,
    CreateFileA: None,
    WaitForSingleObject: None,
    WaitForSingleObjectEx: None,
    WaitForMultipleObjects: None,
    SetEvent: None,
    ResetEvent: None,
    CreateEventExW: None,
    CreateEventW: None,
    CreateMutexExW: None,
    CreateMutexW: None,
    ReleaseMutex: None,
    CreateSemaphoreExW: None,
    OpenSemaphoreW: None,
    ReleaseSemaphore: None,
    InitializeCriticalSectionEx: None,
    InitializeSListHead: None,
    AcquireSRWLockExclusive: None,
    ReleaseSRWLockExclusive: None,
    AcquireSRWLockShared: None,
    ReleaseSRWLockShared: None,
    GlobalAlloc: None,
    GlobalFree: None,
    GlobalLock: None,
    GlobalUnlock: None,
    GlobalSize: None,
    GlobalFlags: None,
    GlobalHandle: None,
    GlobalReAlloc: None,
    LocalAlloc: None,
    LocalFree: None,
    LocalLock: None,
    LocalUnlock: None,
    LocalReAlloc: None,
    LocalSize: None,
    HeapSetInformation: None,
    CreateFileMappingW: None,
    MapViewOfFile: None,
    UnmapViewOfSection: None,
    UnmapViewOfFile: None,
    GetFileType: None,
    HeapDestroy: None,
    InitializeCriticalSectionAndSpinCount: None,
    GetSystemTime: None,
    GetLocalTime: None,
    GetModuleHandleExW: None,
    GetModuleHandleExA: None,
    GetVersionExW: None,
    FlsAlloc: None,
    FlsFree: None,
    FlsGetValue: None,
    FlsSetValue: None,
    LoadLibraryExW: None,
    LoadLibraryExA: None,
    GetStartupInfoW: None,
    GetStartupInfoA: None,
    GetEnvironmentStringsW: None,
    FreeEnvironmentStringsW: None,
    GetEnvironmentVariableW: None,
    FormatMessageW: None,
    FindFirstFileW: None,
    FindNextFileW: None,
    FindClose: None,
    GetFullPathNameW: None,
    GetFileAttributesW: None,
    GetDiskFreeSpaceExW: None,
    CompareStringOrdinal: None,
    FindNLSString: None,
    FoldStringW: None,
    lstrcmpiW: None,
    GetProfileIntW: None,
    GetProfileIntA: None,
    GetProfileStringW: None,
    GetProfileStringA: None,
    WriteProfileStringW: None,
    WriteProfileStringA: None,
    FindResourceExW: None,
    FindResourceExA: None,
    LoadResource: None,
    LockResource: None,
    SizeofResource: None,
    EnumResourceNamesExW: None,
    RegisterWaitForInputIdle: None,
    LoadStringBaseExW: None,
    WTSGetServiceSessionId: None,
    VerifyVersionInfoW: None,
    LoadAppInitDlls: None,
    AddAtomA: None,
    AddAtomW: None,
    DeleteAtom: None,
    GetAtomNameA: None,
    GetAtomNameW: None,
    GlobalAddAtomA: None,
    GlobalAddAtomW: None,
    GlobalDeleteAtom: None,
    GlobalFindAtomA: None,
    GlobalFindAtomW: None,
    GlobalGetAtomNameA: None,
    GlobalGetAtomNameW: None,
    GetPrivateProfileStringW: None,
    WritePrivateProfileStringW: None,
    GetPrivateProfileStringA: None,
    WritePrivateProfileStringA: None,
    GetPrivateProfileIntW: None,
    GetPrivateProfileIntA: None,
    GetPrivateProfileSectionW: None,
    GetPrivateProfileSectionA: None,
    lstrlenA: None,
    lstrlenW: None,
    CharLowerW: None,
    CharUpperW: None,
    CharLowerBuffW: None,
    CharUpperBuffW: None,
    CharNextW: None,
    CharPrevW: None,
    IsCharAlphaW: None,
    IsCharAlphaNumericW: None,
    IsCharLowerW: None,
    IsCharUpperW: None,
    CharLowerA: None,
    CharUpperA: None,
    CharLowerBuffA: None,
    CharUpperBuffA: None,
    CharNextA: None,
    CharNextExA: None,
    CharPrevA: None,
    CharPrevExA: None,
    IsCharAlphaA: None,
    IsCharAlphaNumericA: None,
    IsCharLowerA: None,
    IsCharUpperA: None,
    MulDiv: None,
    GetUserDefaultUILanguage: None,
    CreateThreadpoolTimer: None,
    CloseThreadpoolTimer: None,
    SetThreadpoolTimer: None,
    WaitForThreadpoolTimerCallbacks: None,
    CSpecificHandler: None,
    CxxFrameHandler3: None,
    CxxThrowException: None,
    DebugBreak: None,
    DelayLoadFailureHook: None,
    ResolveDelayLoadedAPI: None,
    GetProcessMitigationPolicy: None,
    RegisterApplicationRestart: None,
};

static KB_INIT: AtomicBool = AtomicBool::new(false);

fn kb_init() {
    if KB_INIT.load(Ordering::Acquire) {
        return;
    }
    let base = find_module_base(b"kernelbase.dll");
    if base.is_null() {
        return;
    }
    unsafe {
        macro_rules! res {
            ($field:ident, $name:expr) => {
                KB.$field = core::mem::transmute::<PVOID, Option<_>>(find_export(
                    base,
                    $name,
                ));
            };
        }
        res!(GetStdHandle, b"GetStdHandle");
        res!(WriteFile, b"WriteFile");
        res!(ReadFile, b"ReadFile");
        res!(CloseHandle, b"CloseHandle");
        res!(GetLastError, b"GetLastError");
        res!(SetLastError, b"SetLastError");
        res!(GetCurrentProcessId, b"GetCurrentProcessId");
        res!(GetCurrentThreadId, b"GetCurrentThreadId");
        res!(GetCurrentProcess, b"GetCurrentProcess");
        res!(GetCurrentThread, b"GetCurrentThread");
        res!(ExitProcess, b"ExitProcess");
        res!(TerminateProcess, b"TerminateProcess");
        res!(GetModuleHandleA, b"GetModuleHandleA");
        res!(GetModuleHandleW, b"GetModuleHandleW");
        res!(GetProcAddress, b"GetProcAddress");
        res!(LoadLibraryA, b"LoadLibraryA");
        res!(LoadLibraryW, b"LoadLibraryW");
        res!(FreeLibrary, b"FreeLibrary");
        res!(GetModuleFileNameA, b"GetModuleFileNameA");
        res!(GetModuleFileNameW, b"GetModuleFileNameW");
        res!(InitializeCriticalSection, b"InitializeCriticalSection");
        res!(EnterCriticalSection, b"EnterCriticalSection");
        res!(LeaveCriticalSection, b"LeaveCriticalSection");
        res!(DeleteCriticalSection, b"DeleteCriticalSection");
        res!(TryEnterCriticalSection, b"TryEnterCriticalSection");
        res!(Sleep, b"Sleep");
        res!(TlsAlloc, b"TlsAlloc");
        res!(TlsGetValue, b"TlsGetValue");
        res!(TlsSetValue, b"TlsSetValue");
        res!(TlsFree, b"TlsFree");
        res!(VirtualAlloc, b"VirtualAlloc");
        res!(VirtualFree, b"VirtualFree");
        res!(VirtualProtect, b"VirtualProtect");
        res!(VirtualQuery, b"VirtualQuery");
        res!(HeapAlloc, b"HeapAlloc");
        res!(HeapFree, b"HeapFree");
        res!(HeapReAlloc, b"HeapReAlloc");
        res!(HeapSize, b"HeapSize");
        res!(GetProcessHeap, b"GetProcessHeap");
        res!(HeapCreate, b"HeapCreate");
        res!(SetUnhandledExceptionFilter, b"SetUnhandledExceptionFilter");
        res!(GetCommandLineW, b"GetCommandLineW");
        res!(GetCommandLineA, b"GetCommandLineA");
        res!(GetTickCount, b"GetTickCount");
        res!(GetTickCount64, b"GetTickCount64");
        res!(GetSystemTimeAsFileTime, b"GetSystemTimeAsFileTime");
        res!(GetACP, b"GetACP");
        res!(GetOEMCP, b"GetOEMCP");
        res!(MultiByteToWideChar, b"MultiByteToWideChar");
        res!(WideCharToMultiByte, b"WideCharToMultiByte");
        res!(IsDebuggerPresent, b"IsDebuggerPresent");
        res!(CreateFileW, b"CreateFileW");
        res!(CreateFileA, b"CreateFileA");
        res!(WaitForSingleObject, b"WaitForSingleObject");
        res!(WaitForSingleObjectEx, b"WaitForSingleObjectEx");
        res!(WaitForMultipleObjects, b"WaitForMultipleObjects");
        res!(SetEvent, b"SetEvent");
        res!(ResetEvent, b"ResetEvent");
        res!(CreateEventExW, b"CreateEventExW");
        res!(CreateEventW, b"CreateEventW");
        res!(CreateMutexExW, b"CreateMutexExW");
        res!(CreateMutexW, b"CreateMutexW");
        res!(ReleaseMutex, b"ReleaseMutex");
        res!(CreateSemaphoreExW, b"CreateSemaphoreExW");
        res!(OpenSemaphoreW, b"OpenSemaphoreW");
        res!(ReleaseSemaphore, b"ReleaseSemaphore");
        res!(InitializeCriticalSectionEx, b"InitializeCriticalSectionEx");
        res!(InitializeSListHead, b"InitializeSListHead");
        res!(AcquireSRWLockExclusive, b"AcquireSRWLockExclusive");
        res!(ReleaseSRWLockExclusive, b"ReleaseSRWLockExclusive");
        res!(AcquireSRWLockShared, b"AcquireSRWLockShared");
        res!(ReleaseSRWLockShared, b"ReleaseSRWLockShared");
        res!(GlobalAlloc, b"GlobalAlloc");
        res!(GlobalFree, b"GlobalFree");
        res!(GlobalLock, b"GlobalLock");
        res!(GlobalUnlock, b"GlobalUnlock");
        res!(GlobalSize, b"GlobalSize");
        res!(GlobalFlags, b"GlobalFlags");
        res!(GlobalHandle, b"GlobalHandle");
        res!(GlobalReAlloc, b"GlobalReAlloc");
        res!(LocalAlloc, b"LocalAlloc");
        res!(LocalFree, b"LocalFree");
        res!(LocalLock, b"LocalLock");
        res!(LocalUnlock, b"LocalUnlock");
        res!(LocalReAlloc, b"LocalReAlloc");
        res!(LocalSize, b"LocalSize");
        res!(HeapSetInformation, b"HeapSetInformation");
        res!(CreateFileMappingW, b"CreateFileMappingW");
        res!(MapViewOfFile, b"MapViewOfFile");
        res!(UnmapViewOfSection, b"UnmapViewOfSection");
        res!(UnmapViewOfFile, b"UnmapViewOfFile");
        res!(GetFileType, b"GetFileType");
        res!(HeapDestroy, b"HeapDestroy");
        res!(InitializeCriticalSectionAndSpinCount, b"InitializeCriticalSectionAndSpinCount");
        res!(GetSystemTime, b"GetSystemTime");
        res!(GetLocalTime, b"GetLocalTime");
        res!(GetModuleHandleExW, b"GetModuleHandleExW");
        res!(GetModuleHandleExA, b"GetModuleHandleExA");
        res!(GetVersionExW, b"GetVersionExW");
        res!(FlsAlloc, b"FlsAlloc");
        res!(FlsFree, b"FlsFree");
        res!(FlsGetValue, b"FlsGetValue");
        res!(FlsSetValue, b"FlsSetValue");
        res!(LoadLibraryExW, b"LoadLibraryExW");
        res!(LoadLibraryExA, b"LoadLibraryExA");
        res!(GetStartupInfoW, b"GetStartupInfoW");
        res!(GetStartupInfoA, b"GetStartupInfoA");
        res!(GetEnvironmentStringsW, b"GetEnvironmentStringsW");
        res!(FreeEnvironmentStringsW, b"FreeEnvironmentStringsW");
        res!(GetEnvironmentVariableW, b"GetEnvironmentVariableW");
        res!(FormatMessageW, b"FormatMessageW");
        res!(FindFirstFileW, b"FindFirstFileW");
        res!(FindNextFileW, b"FindNextFileW");
        res!(FindClose, b"FindClose");
        res!(GetFullPathNameW, b"GetFullPathNameW");
        res!(GetFileAttributesW, b"GetFileAttributesW");
        res!(GetDiskFreeSpaceExW, b"GetDiskFreeSpaceExW");
        res!(CompareStringOrdinal, b"CompareStringOrdinal");
        res!(FindNLSString, b"FindNLSString");
        res!(FoldStringW, b"FoldStringW");
        res!(lstrcmpiW, b"lstrcmpiW");
        res!(GetProfileIntW, b"GetProfileIntW");
        res!(GetProfileIntA, b"GetProfileIntA");
        res!(GetProfileStringW, b"GetProfileStringW");
        res!(GetProfileStringA, b"GetProfileStringA");
        res!(WriteProfileStringW, b"WriteProfileStringW");
        res!(WriteProfileStringA, b"WriteProfileStringA");
        res!(FindResourceExW, b"FindResourceExW");
        res!(FindResourceExA, b"FindResourceExA");
        res!(LoadResource, b"LoadResource");
        res!(LockResource, b"LockResource");
        res!(SizeofResource, b"SizeofResource");
        res!(EnumResourceNamesExW, b"EnumResourceNamesExW");
        res!(RegisterWaitForInputIdle, b"RegisterWaitForInputIdle");
        res!(LoadStringBaseExW, b"LoadStringBaseExW");
        res!(WTSGetServiceSessionId, b"WTSGetServiceSessionId");
        res!(VerifyVersionInfoW, b"VerifyVersionInfoW");
        res!(LoadAppInitDlls, b"LoadAppInitDlls");
        res!(AddAtomA, b"AddAtomA");
        res!(AddAtomW, b"AddAtomW");
        res!(DeleteAtom, b"DeleteAtom");
        res!(GetAtomNameA, b"GetAtomNameA");
        res!(GetAtomNameW, b"GetAtomNameW");
        res!(GlobalAddAtomA, b"GlobalAddAtomA");
        res!(GlobalAddAtomW, b"GlobalAddAtomW");
        res!(GlobalDeleteAtom, b"GlobalDeleteAtom");
        res!(GlobalFindAtomA, b"GlobalFindAtomA");
        res!(GlobalFindAtomW, b"GlobalFindAtomW");
        res!(GlobalGetAtomNameA, b"GlobalGetAtomNameA");
        res!(GlobalGetAtomNameW, b"GlobalGetAtomNameW");
        res!(GetPrivateProfileStringW, b"GetPrivateProfileStringW");
        res!(WritePrivateProfileStringW, b"WritePrivateProfileStringW");
        res!(GetPrivateProfileStringA, b"GetPrivateProfileStringA");
        res!(WritePrivateProfileStringA, b"WritePrivateProfileStringA");
        res!(GetPrivateProfileIntW, b"GetPrivateProfileIntW");
        res!(GetPrivateProfileIntA, b"GetPrivateProfileIntA");
        res!(GetPrivateProfileSectionW, b"GetPrivateProfileSectionW");
        res!(GetPrivateProfileSectionA, b"GetPrivateProfileSectionA");
        res!(lstrlenA, b"lstrlenA");
        res!(lstrlenW, b"lstrlenW");
        res!(CharLowerW, b"CharLowerW");
        res!(CharUpperW, b"CharUpperW");
        res!(CharLowerBuffW, b"CharLowerBuffW");
        res!(CharUpperBuffW, b"CharUpperBuffW");
        res!(CharNextW, b"CharNextW");
        res!(CharPrevW, b"CharPrevW");
        res!(IsCharAlphaW, b"IsCharAlphaW");
        res!(IsCharAlphaNumericW, b"IsCharAlphaNumericW");
        res!(IsCharLowerW, b"IsCharLowerW");
        res!(IsCharUpperW, b"IsCharUpperW");
        res!(CharLowerA, b"CharLowerA");
        res!(CharUpperA, b"CharUpperA");
        res!(CharLowerBuffA, b"CharLowerBuffA");
        res!(CharUpperBuffA, b"CharUpperBuffA");
        res!(CharNextA, b"CharNextA");
        res!(CharNextExA, b"CharNextExA");
        res!(CharPrevA, b"CharPrevA");
        res!(CharPrevExA, b"CharPrevExA");
        res!(IsCharAlphaA, b"IsCharAlphaA");
        res!(IsCharAlphaNumericA, b"IsCharAlphaNumericA");
        res!(IsCharLowerA, b"IsCharLowerA");
        res!(IsCharUpperA, b"IsCharUpperA");
        res!(MulDiv, b"MulDiv");
        res!(GetUserDefaultUILanguage, b"GetUserDefaultUILanguage");
        res!(CreateThreadpoolTimer, b"CreateThreadpoolTimer");
        res!(CloseThreadpoolTimer, b"CloseThreadpoolTimer");
        res!(SetThreadpoolTimer, b"SetThreadpoolTimer");
        res!(WaitForThreadpoolTimerCallbacks, b"WaitForThreadpoolTimerCallbacks");
        res!(CSpecificHandler, b"__C_specific_handler");
        res!(CxxFrameHandler3, b"__CxxFrameHandler3");
        res!(CxxThrowException, b"_CxxThrowException");
        res!(DebugBreak, b"DebugBreak");
        res!(DelayLoadFailureHook, b"DelayLoadFailureHook");
        res!(ResolveDelayLoadedAPI, b"ResolveDelayLoadedAPI");
        res!(GetProcessMitigationPolicy, b"GetProcessMitigationPolicy");
        res!(RegisterApplicationRestart, b"RegisterApplicationRestart");
    }
    KB_INIT.store(true, Ordering::Release);
}

#[inline(always)]
fn kb() -> &'static Kb {
    kb_init();
    unsafe { &*(&raw const KB) }
}

// --- Exports: each forwards to KernelBase through the resolved table. ---

#[no_mangle]
pub extern "C" fn GetStdHandle(nStdHandle: DWORD) -> HANDLE {
    match kb().GetStdHandle {
        Some(f) => unsafe { f(nStdHandle) },
        None => INVALID_HANDLE_VALUE,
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
    match kb().WriteFile {
        Some(f) => unsafe {
            f(
                hFile,
                lpBuffer,
                nNumberOfBytesToWrite,
                lpNumberOfBytesWritten,
                lpOverlapped,
            )
        },
        None => FALSE,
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
    match kb().ReadFile {
        Some(f) => unsafe {
            f(
                hFile,
                lpBuffer,
                nNumberOfBytesToRead,
                lpNumberOfBytesRead,
                lpOverlapped,
            )
        },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn CloseHandle(hObject: HANDLE) -> BOOL {
    match kb().CloseHandle {
        Some(f) => unsafe { f(hObject) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn GetLastError() -> DWORD {
    match kb().GetLastError {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn SetLastError(dwErrCode: DWORD) {
    if let Some(f) = kb().SetLastError {
        unsafe { f(dwErrCode) }
    }
}

#[no_mangle]
pub extern "C" fn GetCurrentProcessId() -> DWORD {
    match kb().GetCurrentProcessId {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetCurrentThreadId() -> DWORD {
    match kb().GetCurrentThreadId {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetCurrentProcess() -> HANDLE {
    match kb().GetCurrentProcess {
        Some(f) => unsafe { f() },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GetCurrentThread() -> HANDLE {
    match kb().GetCurrentThread {
        Some(f) => unsafe { f() },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn ExitProcess(uExitCode: DWORD) -> ! {
    match kb().ExitProcess {
        Some(f) => unsafe { f(uExitCode) },
        None => loop {
            core::hint::spin_loop();
        },
    }
}

#[no_mangle]
pub extern "C" fn TerminateProcess(hProcess: HANDLE, uExitCode: DWORD) -> BOOL {
    match kb().TerminateProcess {
        Some(f) => unsafe { f(hProcess, uExitCode) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleA(lpModuleName: PCSTR) -> HANDLE {
    match kb().GetModuleHandleA {
        Some(f) => unsafe { f(lpModuleName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleW(lpModuleName: PCWSTR) -> HANDLE {
    match kb().GetModuleHandleW {
        Some(f) => unsafe { f(lpModuleName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GetProcAddress(hModule: HANDLE, lpProcName: PCSTR) -> PVOID {
    match kb().GetProcAddress {
        Some(f) => unsafe { f(hModule, lpProcName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LoadLibraryA(lpLibFileName: PCSTR) -> HANDLE {
    match kb().LoadLibraryA {
        Some(f) => unsafe { f(lpLibFileName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LoadLibraryW(lpLibFileName: PCWSTR) -> HANDLE {
    match kb().LoadLibraryW {
        Some(f) => unsafe { f(lpLibFileName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn FreeLibrary(hLibModule: HANDLE) -> BOOL {
    match kb().FreeLibrary {
        Some(f) => unsafe { f(hLibModule) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn GetModuleFileNameA(hModule: HANDLE, lpFilename: PSTR, nSize: DWORD) -> DWORD {
    match kb().GetModuleFileNameA {
        Some(f) => unsafe { f(hModule, lpFilename, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetModuleFileNameW(hModule: HANDLE, lpFilename: PWSTR, nSize: DWORD) -> DWORD {
    match kb().GetModuleFileNameW {
        Some(f) => unsafe { f(hModule, lpFilename, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetFullPathNameW(
    lpFileName: PCWSTR,
    nBufferLength: DWORD,
    lpBuffer: PWSTR,
    lpFilePart: *mut PWSTR,
) -> DWORD {
    match kb().GetFullPathNameW {
        Some(f) => unsafe { f(lpFileName, nBufferLength, lpBuffer, lpFilePart) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn InitializeCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    if let Some(f) = kb().InitializeCriticalSection {
        unsafe { f(lpCriticalSection) }
    }
}

#[no_mangle]
pub extern "C" fn EnterCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    if let Some(f) = kb().EnterCriticalSection {
        unsafe { f(lpCriticalSection) }
    }
}

#[no_mangle]
pub extern "C" fn LeaveCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    if let Some(f) = kb().LeaveCriticalSection {
        unsafe { f(lpCriticalSection) }
    }
}

#[no_mangle]
pub extern "C" fn DeleteCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) {
    if let Some(f) = kb().DeleteCriticalSection {
        unsafe { f(lpCriticalSection) }
    }
}

#[no_mangle]
pub extern "C" fn TryEnterCriticalSection(lpCriticalSection: *mut RTL_CRITICAL_SECTION) -> BOOL {
    match kb().TryEnterCriticalSection {
        Some(f) => unsafe { f(lpCriticalSection) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn Sleep(dwMilliseconds: DWORD) {
    if let Some(f) = kb().Sleep {
        unsafe { f(dwMilliseconds) }
    }
}

#[no_mangle]
pub extern "C" fn TlsAlloc() -> DWORD {
    match kb().TlsAlloc {
        Some(f) => unsafe { f() },
        None => 0xFFFFFFFF,
    }
}

#[no_mangle]
pub extern "C" fn TlsGetValue(dwTlsIndex: DWORD) -> LPVOID {
    match kb().TlsGetValue {
        Some(f) => unsafe { f(dwTlsIndex) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn TlsSetValue(dwTlsIndex: DWORD, lpTlsValue: LPVOID) -> BOOL {
    match kb().TlsSetValue {
        Some(f) => unsafe { f(dwTlsIndex, lpTlsValue) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn TlsFree(dwTlsIndex: DWORD) -> BOOL {
    match kb().TlsFree {
        Some(f) => unsafe { f(dwTlsIndex) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn VirtualAlloc(
    lpAddress: LPVOID,
    dwSize: SIZE_T,
    flAllocationType: DWORD,
    flProtect: DWORD,
) -> LPVOID {
    match kb().VirtualAlloc {
        Some(f) => unsafe { f(lpAddress, dwSize, flAllocationType, flProtect) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn VirtualFree(lpAddress: LPVOID, dwSize: SIZE_T, dwFreeType: DWORD) -> BOOL {
    match kb().VirtualFree {
        Some(f) => unsafe { f(lpAddress, dwSize, dwFreeType) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn VirtualProtect(
    lpAddress: LPVOID,
    dwSize: SIZE_T,
    flNewProtect: DWORD,
    lpflOldProtect: *mut DWORD,
) -> BOOL {
    match kb().VirtualProtect {
        Some(f) => unsafe { f(lpAddress, dwSize, flNewProtect, lpflOldProtect) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn VirtualQuery(lpAddress: LPCVOID, lpBuffer: PVOID, dwLength: SIZE_T) -> SIZE_T {
    match kb().VirtualQuery {
        Some(f) => unsafe { f(lpAddress, lpBuffer, dwLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn HeapAlloc(hHeap: HANDLE, dwFlags: DWORD, dwBytes: SIZE_T) -> LPVOID {
    match kb().HeapAlloc {
        Some(f) => unsafe { f(hHeap, dwFlags, dwBytes) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn HeapFree(hHeap: HANDLE, dwFlags: DWORD, lpMem: LPVOID) -> BOOL {
    match kb().HeapFree {
        Some(f) => unsafe { f(hHeap, dwFlags, lpMem) },
        None => FALSE,
    }
}

#[no_mangle]
pub extern "C" fn HeapReAlloc(hHeap: HANDLE, dwFlags: DWORD, lpMem: LPVOID, dwBytes: SIZE_T) -> LPVOID {
    match kb().HeapReAlloc {
        Some(f) => unsafe { f(hHeap, dwFlags, lpMem, dwBytes) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn HeapSize(hHeap: HANDLE, dwFlags: DWORD, lpMem: LPVOID) -> SIZE_T {
    match kb().HeapSize {
        Some(f) => unsafe { f(hHeap, dwFlags, lpMem) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetProcessHeap() -> HANDLE {
    match kb().GetProcessHeap {
        Some(f) => unsafe { f() },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn HeapCreate(flOptions: DWORD, dwInitialSize: SIZE_T, dwMaximumSize: SIZE_T) -> HANDLE {
    match kb().HeapCreate {
        Some(f) => unsafe { f(flOptions, dwInitialSize, dwMaximumSize) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn SetUnhandledExceptionFilter(lpTopLevelExceptionFilter: PVOID) -> PVOID {
    match kb().SetUnhandledExceptionFilter {
        Some(f) => unsafe { f(lpTopLevelExceptionFilter) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GetCommandLineW() -> PCWSTR {
    match kb().GetCommandLineW {
        Some(f) => unsafe { f() },
        None => [0u16].as_ptr(),
    }
}

#[no_mangle]
pub extern "C" fn GetCommandLineA() -> PCSTR {
    match kb().GetCommandLineA {
        Some(f) => unsafe { f() },
        None => b"\0".as_ptr() as PCSTR,
    }
}

#[no_mangle]
pub extern "C" fn GetTickCount() -> DWORD {
    match kb().GetTickCount {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetTickCount64() -> ULONGLONG {
    match kb().GetTickCount64 {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetSystemTimeAsFileTime(lpSystemTimeAsFileTime: *mut i64) {
    if let Some(f) = kb().GetSystemTimeAsFileTime {
        unsafe { f(lpSystemTimeAsFileTime) }
    }
}

#[no_mangle]
pub extern "C" fn GetACP() -> DWORD {
    match kb().GetACP {
        Some(f) => unsafe { f() },
        None => 1252,
    }
}

#[no_mangle]
pub extern "C" fn GetOEMCP() -> DWORD {
    match kb().GetOEMCP {
        Some(f) => unsafe { f() },
        None => 437,
    }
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
    match kb().MultiByteToWideChar {
        Some(f) => unsafe {
            f(CodePage, dwFlags, lpMultiByteStr, cbMultiByte, lpWideCharStr, cchWideChar)
        },
        None => 0,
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
    match kb().WideCharToMultiByte {
        Some(f) => unsafe {
            f(
                CodePage,
                dwFlags,
                lpWideCharStr,
                cchWideChar,
                lpMultiByteStr,
                cbMultiByte,
                lpDefaultChar,
                lpUsedDefaultChar,
            )
        },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsDebuggerPresent() -> BOOL {
    match kb().IsDebuggerPresent {
        Some(f) => unsafe { f() },
        None => FALSE,
    }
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
    match kb().CreateFileW {
        Some(f) => unsafe {
            f(
                lpFileName,
                dwDesiredAccess,
                dwShareMode,
                lpSecurityAttributes,
                dwCreationDisposition,
                dwFlagsAndAttributes,
                hTemplateFile,
            )
        },
        None => INVALID_HANDLE_VALUE,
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
    match kb().CreateFileA {
        Some(f) => unsafe {
            f(
                lpFileName,
                dwDesiredAccess,
                dwShareMode,
                lpSecurityAttributes,
                dwCreationDisposition,
                dwFlagsAndAttributes,
                hTemplateFile,
            )
        },
        None => INVALID_HANDLE_VALUE,
    }
}

// Raw-dylib import of the one KernelBase symbol kernel32 does NOT
// re-export. Importing it forces the Barrer loader to load KernelBase
// when it loads kernel32 (otherwise nothing would load KernelBase, and
// the runtime-resolved Kb table would stay empty).
#[link(name = "kernelbase", kind = "raw-dylib")]
extern "C" {
    fn KernelBaseEnsureLoaded() -> BOOL;
}

// DllMain: resolve the KernelBase table (DLL_PROCESS_ATTACH), return TRUE.
#[no_mangle]
pub extern "C" fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: DWORD) -> DWORD {
    match kb().WaitForSingleObject {
        Some(f) => unsafe { f(hHandle, dwMilliseconds) },
        None => 0xFFFF_FFFF,
    }
}

#[no_mangle]
pub extern "C" fn WaitForSingleObjectEx(
    hHandle: HANDLE,
    dwMilliseconds: DWORD,
    bAlertable: BOOL,
) -> DWORD {
    match kb().WaitForSingleObjectEx {
        Some(f) => unsafe { f(hHandle, dwMilliseconds, bAlertable) },
        None => 0xFFFF_FFFF,
    }
}

#[no_mangle]
pub extern "C" fn WaitForMultipleObjects(
    nCount: DWORD,
    lpHandles: *const HANDLE,
    bWaitAll: BOOL,
    dwMilliseconds: DWORD,
) -> DWORD {
    match kb().WaitForMultipleObjects {
        Some(f) => unsafe { f(nCount, lpHandles, bWaitAll, dwMilliseconds) },
        None => 0xFFFF_FFFF,
    }
}

#[no_mangle]
pub extern "C" fn SetEvent(hEvent: HANDLE) -> BOOL {
    match kb().SetEvent {
        Some(f) => unsafe { f(hEvent) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn ResetEvent(hEvent: HANDLE) -> BOOL {
    match kb().ResetEvent {
        Some(f) => unsafe { f(hEvent) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CreateEventExW(
    lpEventAttributes: PVOID,
    lpName: PCWSTR,
    dwFlags: DWORD,
    bInitialState: BOOL,
) -> HANDLE {
    match kb().CreateEventExW {
        Some(f) => unsafe { f(lpEventAttributes, lpName, dwFlags, bInitialState) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn CreateEventW(
    lpEventAttributes: PVOID,
    bManualReset: BOOL,
    bInitialState: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    match kb().CreateEventW {
        Some(f) => unsafe { f(lpEventAttributes, bManualReset, bInitialState, lpName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn CreateMutexExW(
    lpMutexAttributes: PVOID,
    lpName: PCWSTR,
    dwFlags: DWORD,
    dwDesiredAccess: DWORD,
) -> HANDLE {
    match kb().CreateMutexExW {
        Some(f) => unsafe { f(lpMutexAttributes, lpName, dwFlags, dwDesiredAccess) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn CreateMutexW(
    lpMutexAttributes: PVOID,
    bInitialOwner: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    match kb().CreateMutexW {
        Some(f) => unsafe { f(lpMutexAttributes, bInitialOwner, lpName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn ReleaseMutex(hMutex: HANDLE) -> BOOL {
    match kb().ReleaseMutex {
        Some(f) => unsafe { f(hMutex) },
        None => 0,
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
    match kb().CreateSemaphoreExW {
        Some(f) => unsafe {
            f(lpSemaphoreAttributes, lInitialCount, lMaximumCount, lpName, dwFlags, dwDesiredAccess)
        },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn OpenSemaphoreW(
    dwDesiredAccess: DWORD,
    bInheritHandle: BOOL,
    lpName: PCWSTR,
) -> HANDLE {
    match kb().OpenSemaphoreW {
        Some(f) => unsafe { f(dwDesiredAccess, bInheritHandle, lpName) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn ReleaseSemaphore(
    hSemaphore: HANDLE,
    lReleaseCount: LONG,
    lpPreviousCount: *mut LONG,
) -> BOOL {
    match kb().ReleaseSemaphore {
        Some(f) => unsafe { f(hSemaphore, lReleaseCount, lpPreviousCount) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn InitializeCriticalSectionEx(
    lpCriticalSection: *mut RTL_CRITICAL_SECTION,
    dwSpinCount: DWORD,
    Flags: DWORD,
) -> BOOL {
    match kb().InitializeCriticalSectionEx {
        Some(f) => unsafe { f(lpCriticalSection, dwSpinCount, Flags) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn InitializeSListHead(ListHead: PVOID) {
    if let Some(f) = kb().InitializeSListHead {
        unsafe { f(ListHead) }
    }
}

#[no_mangle]
pub extern "C" fn AcquireSRWLockExclusive(SRWLock: PVOID) {
    if let Some(f) = kb().AcquireSRWLockExclusive {
        unsafe { f(SRWLock) }
    }
}

#[no_mangle]
pub extern "C" fn ReleaseSRWLockExclusive(SRWLock: PVOID) {
    if let Some(f) = kb().ReleaseSRWLockExclusive {
        unsafe { f(SRWLock) }
    }
}

#[no_mangle]
pub extern "C" fn AcquireSRWLockShared(SRWLock: PVOID) {
    if let Some(f) = kb().AcquireSRWLockShared {
        unsafe { f(SRWLock) }
    }
}

#[no_mangle]
pub extern "C" fn ReleaseSRWLockShared(SRWLock: PVOID) {
    if let Some(f) = kb().ReleaseSRWLockShared {
        unsafe { f(SRWLock) }
    }
}

#[no_mangle]
pub extern "C" fn GlobalAlloc(uFlags: DWORD, dwBytes: SIZE_T) -> HANDLE {
    match kb().GlobalAlloc {
        Some(f) => unsafe { f(uFlags, dwBytes) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GlobalFree(hMem: HANDLE) -> HANDLE {
    match kb().GlobalFree {
        Some(f) => unsafe { f(hMem) },
        None => hMem,
    }
}

#[no_mangle]
pub extern "C" fn GlobalLock(hMem: HANDLE) -> LPVOID {
    match kb().GlobalLock {
        Some(f) => unsafe { f(hMem) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GlobalUnlock(hMem: HANDLE) -> BOOL {
    match kb().GlobalUnlock {
        Some(f) => unsafe { f(hMem) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalSize(hMem: HANDLE) -> SIZE_T {
    match kb().GlobalSize {
        Some(f) => unsafe { f(hMem) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalFlags(hMem: HANDLE) -> DWORD {
    match kb().GlobalFlags {
        Some(f) => unsafe { f(hMem) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalHandle(pMem: LPCVOID) -> HANDLE {
    match kb().GlobalHandle {
        Some(f) => unsafe { f(pMem) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GlobalReAlloc(hMem: HANDLE, dwBytes: SIZE_T, uFlags: DWORD) -> HANDLE {
    match kb().GlobalReAlloc {
        Some(f) => unsafe { f(hMem, dwBytes, uFlags) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LocalAlloc(uFlags: DWORD, uBytes: SIZE_T) -> HANDLE {
    match kb().LocalAlloc {
        Some(f) => unsafe { f(uFlags, uBytes) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LocalFree(hMem: HANDLE) -> HANDLE {
    match kb().LocalFree {
        Some(f) => unsafe { f(hMem) },
        None => hMem,
    }
}

#[no_mangle]
pub extern "C" fn LocalLock(hMem: HANDLE) -> LPVOID {
    match kb().LocalLock {
        Some(f) => unsafe { f(hMem) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LocalUnlock(hMem: HANDLE) -> BOOL {
    match kb().LocalUnlock {
        Some(f) => unsafe { f(hMem) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn LocalReAlloc(hMem: HANDLE, uBytes: SIZE_T, uFlags: DWORD) -> HANDLE {
    match kb().LocalReAlloc {
        Some(f) => unsafe { f(hMem, uBytes, uFlags) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LocalSize(hMem: HANDLE) -> SIZE_T {
    match kb().LocalSize {
        Some(f) => unsafe { f(hMem) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn HeapSetInformation(
    HeapHandle: HANDLE,
    HeapInformationClass: ULONG,
    HeapInformation: PVOID,
    HeapInformationLength: SIZE_T,
) -> BOOL {
    match kb().HeapSetInformation {
        Some(f) => unsafe { f(HeapHandle, HeapInformationClass, HeapInformation, HeapInformationLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CreateFileMappingW(
    hFile: HANDLE,
    lpFileMappingAttributes: PVOID,
    flProtect: DWORD,
    dwMaximumSizeHigh: DWORD,
    dwMaximumSizeLow: DWORD,
    lpName: PCWSTR,
) -> HANDLE {
    match kb().CreateFileMappingW {
        Some(f) => unsafe {
            f(hFile, lpFileMappingAttributes, flProtect, dwMaximumSizeHigh, dwMaximumSizeLow, lpName)
        },
        None => core::ptr::null_mut(),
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
    match kb().MapViewOfFile {
        Some(f) => unsafe {
            f(hFileMappingObject, dwDesiredAccess, dwFileOffsetHigh, dwFileOffsetLow, dwNumberOfBytesToMap)
        },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn UnmapViewOfFile(lpBaseAddress: LPVOID) -> BOOL {
    match kb().UnmapViewOfFile {
        Some(f) => unsafe { f(lpBaseAddress) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn UnmapViewOfSection(BaseAddress: PVOID) -> BOOL {
    match kb().UnmapViewOfSection {
        Some(f) => unsafe { f(BaseAddress) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn FindFirstFileW(lpFileName: PCWSTR, lpFindFileData: PVOID) -> HANDLE {
    match kb().FindFirstFileW {
        Some(f) => unsafe { f(lpFileName, lpFindFileData) },
        None => INVALID_HANDLE_VALUE,
    }
}

#[no_mangle]
pub extern "C" fn FindNextFileW(hFindFile: HANDLE, lpFindFileData: PVOID) -> BOOL {
    match kb().FindNextFileW {
        Some(f) => unsafe { f(hFindFile, lpFindFileData) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn FindClose(hFindFile: HANDLE) -> BOOL {
    match kb().FindClose {
        Some(f) => unsafe { f(hFindFile) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetFileAttributesW(lpFileName: PCWSTR) -> DWORD {
    match kb().GetFileAttributesW {
        Some(f) => unsafe { f(lpFileName) },
        None => 0xFFFF_FFFF,
    }
}

#[no_mangle]
pub extern "C" fn GetDiskFreeSpaceExW(
    lpDirectoryName: PCWSTR,
    lpFreeBytesAvailable: *mut ULONGLONG,
    lpTotalNumberOfBytes: *mut ULONGLONG,
    lpTotalNumberOfFreeBytes: *mut ULONGLONG,
) -> BOOL {
    match kb().GetDiskFreeSpaceExW {
        Some(f) => unsafe {
            f(lpDirectoryName, lpFreeBytesAvailable, lpTotalNumberOfBytes, lpTotalNumberOfFreeBytes)
        },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CompareStringOrdinal(
    lpString1: PCWSTR,
    cchCount1: i32,
    lpString2: PCWSTR,
    cchCount2: i32,
    bIgnoreCase: BOOL,
) -> i32 {
    match kb().CompareStringOrdinal {
        Some(f) => unsafe { f(lpString1, cchCount1, lpString2, cchCount2, bIgnoreCase) },
        None => 0,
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
    match kb().FindNLSString {
        Some(f) => unsafe {
            f(Locale, dwFindNLSStringFlags, lpStringSource, cchSource, lpStringValue, cchValue, pcchFound)
        },
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn FoldStringW(
    dwMapFlags: DWORD,
    lpSrcStr: PCWSTR,
    cchSrc: i32,
    lpDestStr: PWSTR,
    cchDest: i32,
) -> i32 {
    match kb().FoldStringW {
        Some(f) => unsafe { f(dwMapFlags, lpSrcStr, cchSrc, lpDestStr, cchDest) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn lstrcmpiW(lpString1: PCWSTR, lpString2: PCWSTR) -> i32 {
    match kb().lstrcmpiW {
        Some(f) => unsafe { f(lpString1, lpString2) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn lstrlenA(lpString: PCSTR) -> i32 {
    match kb().lstrlenA {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn lstrlenW(lpString: PCWSTR) -> i32 {
    match kb().lstrlenW {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CharLowerW(lpsz: PWSTR) -> PWSTR {
    match kb().CharLowerW {
        Some(f) => unsafe { f(lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharUpperW(lpsz: PWSTR) -> PWSTR {
    match kb().CharUpperW {
        Some(f) => unsafe { f(lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharLowerBuffW(lpsz: PWSTR, cchLength: DWORD) -> DWORD {
    match kb().CharLowerBuffW {
        Some(f) => unsafe { f(lpsz, cchLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CharUpperBuffW(lpsz: PWSTR, cchLength: DWORD) -> DWORD {
    match kb().CharUpperBuffW {
        Some(f) => unsafe { f(lpsz, cchLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CharNextW(lpsz: PCWSTR) -> PCWSTR {
    match kb().CharNextW {
        Some(f) => unsafe { f(lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharPrevW(lpszStart: PCWSTR, lpsz: PCWSTR) -> PCWSTR {
    match kb().CharPrevW {
        Some(f) => unsafe { f(lpszStart, lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaW(ch: u16) -> BOOL {
    match kb().IsCharAlphaW {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaNumericW(ch: u16) -> BOOL {
    match kb().IsCharAlphaNumericW {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsCharLowerW(ch: u16) -> BOOL {
    match kb().IsCharLowerW {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsCharUpperW(ch: u16) -> BOOL {
    match kb().IsCharUpperW {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CharLowerA(lpsz: PSTR) -> PSTR {
    match kb().CharLowerA {
        Some(f) => unsafe { f(lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharUpperA(lpsz: PSTR) -> PSTR {
    match kb().CharUpperA {
        Some(f) => unsafe { f(lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharLowerBuffA(lpsz: PSTR, cchLength: DWORD) -> DWORD {
    match kb().CharLowerBuffA {
        Some(f) => unsafe { f(lpsz, cchLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CharUpperBuffA(lpsz: PSTR, cchLength: DWORD) -> DWORD {
    match kb().CharUpperBuffA {
        Some(f) => unsafe { f(lpsz, cchLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn CharNextA(lpsz: PCSTR) -> PCSTR {
    match kb().CharNextA {
        Some(f) => unsafe { f(lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharNextExA(CodePage: WORD, lpCurrentChar: PCSTR, dwFlags: DWORD) -> PCSTR {
    match kb().CharNextExA {
        Some(f) => unsafe { f(CodePage, lpCurrentChar, dwFlags) },
        None => lpCurrentChar,
    }
}

#[no_mangle]
pub extern "C" fn CharPrevA(lpszStart: PCSTR, lpsz: PCSTR) -> PCSTR {
    match kb().CharPrevA {
        Some(f) => unsafe { f(lpszStart, lpsz) },
        None => lpsz,
    }
}

#[no_mangle]
pub extern "C" fn CharPrevExA(CodePage: WORD, lpStart: PCSTR, lpCurrentChar: PCSTR, dwFlags: DWORD) -> PCSTR {
    match kb().CharPrevExA {
        Some(f) => unsafe { f(CodePage, lpStart, lpCurrentChar, dwFlags) },
        None => lpCurrentChar,
    }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaA(ch: CHAR) -> BOOL {
    match kb().IsCharAlphaA {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsCharAlphaNumericA(ch: CHAR) -> BOOL {
    match kb().IsCharAlphaNumericA {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsCharLowerA(ch: CHAR) -> BOOL {
    match kb().IsCharLowerA {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn IsCharUpperA(ch: CHAR) -> BOOL {
    match kb().IsCharUpperA {
        Some(f) => unsafe { f(ch) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetProfileIntW(lpAppName: PCWSTR, lpKeyName: PCWSTR, nDefault: i32) -> DWORD {
    match kb().GetProfileIntW {
        Some(f) => unsafe { f(lpAppName, lpKeyName, nDefault) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetProfileIntA(lpAppName: PCSTR, lpKeyName: PCSTR, nDefault: i32) -> DWORD {
    match kb().GetProfileIntA {
        Some(f) => unsafe { f(lpAppName, lpKeyName, nDefault) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetProfileStringW(lpAppName: PCWSTR, lpKeyName: PCWSTR, lpDefault: PCWSTR, lpReturnedString: PWSTR, nSize: DWORD) -> DWORD {
    match kb().GetProfileStringW {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpDefault, lpReturnedString, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetProfileStringA(lpAppName: PCSTR, lpKeyName: PCSTR, lpDefault: PCSTR, lpReturnedString: PSTR, nSize: DWORD) -> DWORD {
    match kb().GetProfileStringA {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpDefault, lpReturnedString, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn WriteProfileStringW(lpAppName: PCWSTR, lpKeyName: PCWSTR, lpString: PCWSTR) -> BOOL {
    match kb().WriteProfileStringW {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn WriteProfileStringA(lpAppName: PCSTR, lpKeyName: PCSTR, lpString: PCSTR) -> BOOL {
    match kb().WriteProfileStringA {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn FindResourceExW(hModule: HANDLE, lpType: PCWSTR, lpName: PCWSTR, wLanguage: WORD) -> HANDLE {
    match kb().FindResourceExW {
        Some(f) => unsafe { f(hModule, lpType, lpName, wLanguage) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn FindResourceExA(hModule: HANDLE, lpType: PCSTR, lpName: PCSTR, wLanguage: WORD) -> HANDLE {
    match kb().FindResourceExA {
        Some(f) => unsafe { f(hModule, lpType, lpName, wLanguage) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LoadResource(hModule: HANDLE, hResInfo: HANDLE) -> HANDLE {
    match kb().LoadResource {
        Some(f) => unsafe { f(hModule, hResInfo) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LockResource(hResData: HANDLE) -> PVOID {
    match kb().LockResource {
        Some(f) => unsafe { f(hResData) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn SizeofResource(hModule: HANDLE, hResInfo: HANDLE) -> DWORD {
    match kb().SizeofResource {
        Some(f) => unsafe { f(hModule, hResInfo) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn EnumResourceNamesExW(hModule: HANDLE, lpType: PCWSTR, lpEnumFunc: PVOID, lParam: isize, dwFlags: DWORD, LangId: WORD) -> BOOL {
    match kb().EnumResourceNamesExW {
        Some(f) => unsafe { f(hModule, lpType, lpEnumFunc, lParam, dwFlags, LangId) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn RegisterWaitForInputIdle(hProcess: HANDLE) -> HANDLE {
    match kb().RegisterWaitForInputIdle {
        Some(f) => unsafe { f(hProcess) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LoadStringBaseExW(hInstance: HANDLE, uID: DWORD, lpBuffer: PWSTR, nBufferMax: i32, wLanguage: WORD) -> i32 {
    match kb().LoadStringBaseExW {
        Some(f) => unsafe { f(hInstance, uID, lpBuffer, nBufferMax, wLanguage) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn WTSGetServiceSessionId(pSessionId: *mut DWORD) -> BOOL {
    match kb().WTSGetServiceSessionId {
        Some(f) => unsafe { f(pSessionId) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn VerifyVersionInfoW(lpVersionInformation: PVOID, dwTypeMask: DWORD, dwlConditionMask: ULONGLONG) -> BOOL {
    match kb().VerifyVersionInfoW {
        Some(f) => unsafe { f(lpVersionInformation, dwTypeMask, dwlConditionMask) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn LoadAppInitDlls() {
    if let Some(f) = kb().LoadAppInitDlls {
        unsafe { f() }
    }
}

#[no_mangle]
pub extern "C" fn AddAtomA(lpString: PCSTR) -> WORD {
    match kb().AddAtomA {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn AddAtomW(lpString: PCWSTR) -> WORD {
    match kb().AddAtomW {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DeleteAtom(nAtom: WORD) -> WORD {
    match kb().DeleteAtom {
        Some(f) => unsafe { f(nAtom) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetAtomNameA(nAtom: WORD, lpBuffer: PSTR, nSize: i32) -> DWORD {
    match kb().GetAtomNameA {
        Some(f) => unsafe { f(nAtom, lpBuffer, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetAtomNameW(nAtom: WORD, lpBuffer: PWSTR, nSize: i32) -> DWORD {
    match kb().GetAtomNameW {
        Some(f) => unsafe { f(nAtom, lpBuffer, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalAddAtomA(lpString: PCSTR) -> WORD {
    match kb().GlobalAddAtomA {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalAddAtomW(lpString: PCWSTR) -> WORD {
    match kb().GlobalAddAtomW {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalDeleteAtom(nAtom: WORD) -> WORD {
    match kb().GlobalDeleteAtom {
        Some(f) => unsafe { f(nAtom) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalFindAtomA(lpString: PCSTR) -> WORD {
    match kb().GlobalFindAtomA {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalFindAtomW(lpString: PCWSTR) -> WORD {
    match kb().GlobalFindAtomW {
        Some(f) => unsafe { f(lpString) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalGetAtomNameA(nAtom: WORD, lpBuffer: PSTR, nSize: i32) -> DWORD {
    match kb().GlobalGetAtomNameA {
        Some(f) => unsafe { f(nAtom, lpBuffer, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GlobalGetAtomNameW(nAtom: WORD, lpBuffer: PWSTR, nSize: i32) -> DWORD {
    match kb().GlobalGetAtomNameW {
        Some(f) => unsafe { f(nAtom, lpBuffer, nSize) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileStringW(lpAppName: PCWSTR, lpKeyName: PCWSTR, lpDefault: PCWSTR, lpReturnedString: PWSTR, nSize: DWORD, lpFileName: PCWSTR) -> DWORD {
    match kb().GetPrivateProfileStringW {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpDefault, lpReturnedString, nSize, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn WritePrivateProfileStringW(lpAppName: PCWSTR, lpKeyName: PCWSTR, lpString: PCWSTR, lpFileName: PCWSTR) -> BOOL {
    match kb().WritePrivateProfileStringW {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpString, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileStringA(lpAppName: PCSTR, lpKeyName: PCSTR, lpDefault: PCSTR, lpReturnedString: PSTR, nSize: DWORD, lpFileName: PCSTR) -> DWORD {
    match kb().GetPrivateProfileStringA {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpDefault, lpReturnedString, nSize, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn WritePrivateProfileStringA(lpAppName: PCSTR, lpKeyName: PCSTR, lpString: PCSTR, lpFileName: PCSTR) -> BOOL {
    match kb().WritePrivateProfileStringA {
        Some(f) => unsafe { f(lpAppName, lpKeyName, lpString, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileIntW(lpAppName: PCWSTR, lpKeyName: PCWSTR, nDefault: i32, lpFileName: PCWSTR) -> DWORD {
    match kb().GetPrivateProfileIntW {
        Some(f) => unsafe { f(lpAppName, lpKeyName, nDefault, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileIntA(lpAppName: PCSTR, lpKeyName: PCSTR, nDefault: i32, lpFileName: PCSTR) -> DWORD {
    match kb().GetPrivateProfileIntA {
        Some(f) => unsafe { f(lpAppName, lpKeyName, nDefault, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileSectionW(lpAppName: PCWSTR, lpReturnedString: PWSTR, nSize: DWORD, lpFileName: PCWSTR) -> DWORD {
    match kb().GetPrivateProfileSectionW {
        Some(f) => unsafe { f(lpAppName, lpReturnedString, nSize, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetPrivateProfileSectionA(lpAppName: PCSTR, lpReturnedString: PSTR, nSize: DWORD, lpFileName: PCSTR) -> DWORD {
    match kb().GetPrivateProfileSectionA {
        Some(f) => unsafe { f(lpAppName, lpReturnedString, nSize, lpFileName) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn MulDiv(nNumber: i32, nNumerator: i32, nDenominator: i32) -> i32 {
    match kb().MulDiv {
        Some(f) => unsafe { f(nNumber, nNumerator, nDenominator) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetUserDefaultUILanguage() -> WORD {
    match kb().GetUserDefaultUILanguage {
        Some(f) => unsafe { f() },
        None => 0x0409,
    }
}

#[no_mangle]
pub extern "C" fn CreateThreadpoolTimer(pfnti: PVOID, pv: PVOID, pcbe: PVOID) -> HANDLE {
    match kb().CreateThreadpoolTimer {
        Some(f) => unsafe { f(pfnti, pv, pcbe) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn CloseThreadpoolTimer(pti: HANDLE) {
    if let Some(f) = kb().CloseThreadpoolTimer {
        unsafe { f(pti) }
    }
}

#[no_mangle]
pub extern "C" fn SetThreadpoolTimer(
    pti: HANDLE,
    pftDueTime: PVOID,
    msPeriod: DWORD,
    msWindowLength: DWORD,
) -> BOOL {
    match kb().SetThreadpoolTimer {
        Some(f) => unsafe { f(pti, pftDueTime, msPeriod, msWindowLength) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn WaitForThreadpoolTimerCallbacks(pti: HANDLE, fCancelPendingCallbacks: BOOL) {
    if let Some(f) = kb().WaitForThreadpoolTimerCallbacks {
        unsafe { f(pti, fCancelPendingCallbacks) }
    }
}

#[no_mangle]
pub extern "C" fn __C_specific_handler() -> u64 {
    match kb().CSpecificHandler {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn __CxxFrameHandler3() -> u64 {
    match kb().CxxFrameHandler3 {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn _CxxThrowException() -> u64 {
    match kb().CxxThrowException {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DebugBreak() -> u64 {
    match kb().DebugBreak {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DelayLoadFailureHook() -> u64 {
    match kb().DelayLoadFailureHook {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn ResolveDelayLoadedAPI() -> u64 {
    match kb().ResolveDelayLoadedAPI {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetProcessMitigationPolicy() -> u64 {
    match kb().GetProcessMitigationPolicy {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn RegisterApplicationRestart() -> u64 {
    match kb().RegisterApplicationRestart {
        Some(f) => unsafe { f() },
        None => 0,
    }
}

#[no_mangle]
macro_rules! stub0 {
    ($($name:ident),* $(,)?) => {
        $(
            #[no_mangle]
            pub extern "C" fn $name() -> u64 { 0 }
        )*
    };
}

stub0!(
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW,
    CreateFileMappingA, GetSystemPowerStatus, GlobalAddAtomExW, LZClose,
    LZCloseFile, LZCopy, LZCreateFileW, LZInit,
    PrivCopyFileExW, PulseEvent, _lcreat, _lopen,
    ActivateActCtx, AreFileApisANSI, CancelIoEx, CancelThreadpoolIo,
    CheckForReadOnlyResource, CloseThreadpoolIo, CompareFileTime, CopyFileExW,
    CreateThreadpoolIo, DeactivateActCtx, DecodePointer, DeviceIoControl,
    DisableThreadLibraryCalls, EnumCalendarInfoW, EnumResourceLanguagesW, EnumUILanguagesW,
    ExpandEnvironmentStringsA, ExpandEnvironmentStringsW, FindResourceW,
    FreeLibraryWhenCallbackReturns,
    FreeResource, GetComputerNameW, GetFileMUIPath, GetFileSize,
    GetFileTime, GetFullPathNameA, GetLongPathNameW, GetNumberFormatW,
    GetStringTypeExW, GetSystemDefaultLCID, GetThreadLocale, GetThreadUILanguage,
    GetUserDefaultLangID, GetVolumePathNameW, InitOnceBeginInitialize,
    InitOnceComplete, MoveFileW, OutputDebugStringA, QueryActCtxW,
    ReadProcessMemory, RegOpenUserClassesRoot, SearchPathA, SearchPathW,
    SetFileInformationByHandle, SetFilePointer, SetThreadStackGuarantee, SleepEx,
    StartThreadpoolIo, TermsrvDeleteKey, TermsrvOpenUserClasses, TryAcquireSRWLockExclusive,
    Wow64DisableWow64FsRedirection, Wow64RevertWow64FsRedirection, lstrcmpA, lstrcmpW,
    lstrcmpiA,
    CheckElevationEnabled, DosDateTimeToFileTime, FileTimeToDosDateTime, _lclose,
    _llseek, _lread, _lwrite,
    Beep, CompareStringW, CreateDirectoryW, CreatePipe, CreateProcessW,
    CreateThread, DeleteFileW, DuplicateHandle, EncodePointer,
    EnumSystemLocalesW, ExitThread, FileTimeToSystemTime,
    FindFirstFileExW, FlushFileBuffers,
    FreeLibraryAndExitThread, GetConsoleCP, GetConsoleMode,
    GetConsoleOutputCP, GetCPInfo, GetCurrentDirectoryW, GetDateFormatW,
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
    ReadConsoleW, RemoveDirectoryW, ResumeThread, SetConsoleCtrlHandler,
    SetConsoleMode, SetCurrentDirectoryW, SetEndOfFile,
    SetEnvironmentVariableW, SetErrorMode, SetFileAttributesW,
    SetFilePointerEx, SetFileTime, SetLocalTime, SetStdHandle,
    SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TzSpecificLocalTimeToSystemTime, UnhandledExceptionFilter,
    UnlockFileEx, WriteConsoleW,
);

#[no_mangle]
pub extern "C" fn GetFileType(hFile: HANDLE) -> DWORD {
    match kb().GetFileType {
        Some(f) => unsafe { f(hFile) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn HeapDestroy(hHeap: HANDLE) -> BOOL {
    match kb().HeapDestroy {
        Some(f) => unsafe { f(hHeap) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn InitializeCriticalSectionAndSpinCount(
    lpCriticalSection: *mut RTL_CRITICAL_SECTION,
    dwSpinCount: DWORD,
) -> BOOL {
    match kb().InitializeCriticalSectionAndSpinCount {
        Some(f) => unsafe { f(lpCriticalSection, dwSpinCount) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetSystemTime(lpSystemTime: PVOID) {
    if let Some(f) = kb().GetSystemTime {
        unsafe { f(lpSystemTime) }
    }
}

#[no_mangle]
pub extern "C" fn GetLocalTime(lpSystemTime: PVOID) {
    if let Some(f) = kb().GetLocalTime {
        unsafe { f(lpSystemTime) }
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleExW(
    dwFlags: DWORD,
    lpModuleName: PCWSTR,
    phModule: *mut HANDLE,
) -> BOOL {
    match kb().GetModuleHandleExW {
        Some(f) => unsafe { f(dwFlags, lpModuleName, phModule) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetModuleHandleExA(
    dwFlags: DWORD,
    lpModuleName: PCSTR,
    phModule: *mut HANDLE,
) -> BOOL {
    match kb().GetModuleHandleExA {
        Some(f) => unsafe { f(dwFlags, lpModuleName, phModule) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetVersionExW(lpVersionInformation: PVOID) -> BOOL {
    match kb().GetVersionExW {
        Some(f) => unsafe { f(lpVersionInformation) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn FlsAlloc(lpCallback: PVOID) -> DWORD {
    match kb().FlsAlloc {
        Some(f) => unsafe { f(lpCallback) },
        None => 0xFFFFFFFF,
    }
}

#[no_mangle]
pub extern "C" fn FlsFree(dwFlsIndex: DWORD) -> BOOL {
    match kb().FlsFree {
        Some(f) => unsafe { f(dwFlsIndex) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn FlsGetValue(dwFlsIndex: DWORD) -> PVOID {
    match kb().FlsGetValue {
        Some(f) => unsafe { f(dwFlsIndex) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn FlsSetValue(dwFlsIndex: DWORD, lpFlsData: PVOID) -> BOOL {
    match kb().FlsSetValue {
        Some(f) => unsafe { f(dwFlsIndex, lpFlsData) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn LoadLibraryExW(
    lpLibFileName: PCWSTR,
    hFile: HANDLE,
    dwFlags: DWORD,
) -> HANDLE {
    match kb().LoadLibraryExW {
        Some(f) => unsafe { f(lpLibFileName, hFile, dwFlags) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn LoadLibraryExA(
    lpLibFileName: PCSTR,
    hFile: HANDLE,
    dwFlags: DWORD,
) -> HANDLE {
    match kb().LoadLibraryExA {
        Some(f) => unsafe { f(lpLibFileName, hFile, dwFlags) },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn GetStartupInfoW(lpStartupInfo: PVOID) {
    if let Some(f) = kb().GetStartupInfoW {
        unsafe { f(lpStartupInfo) }
    }
}

#[no_mangle]
pub extern "C" fn GetStartupInfoA(lpStartupInfo: PVOID) {
    if let Some(f) = kb().GetStartupInfoA {
        unsafe { f(lpStartupInfo) }
    }
}

#[no_mangle]
pub extern "C" fn GetEnvironmentStringsW() -> PWSTR {
    match kb().GetEnvironmentStringsW {
        Some(f) => unsafe { f() },
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn FreeEnvironmentStringsW(penv: PWSTR) -> BOOL {
    match kb().FreeEnvironmentStringsW {
        Some(f) => unsafe { f(penv) },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn GetEnvironmentVariableW(
    lpName: PCWSTR,
    lpBuffer: PWSTR,
    nSize: DWORD,
) -> DWORD {
    match kb().GetEnvironmentVariableW {
        Some(f) => unsafe { f(lpName, lpBuffer, nSize) },
        None => 0,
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
    match kb().FormatMessageW {
        Some(f) => unsafe {
            f(dwFlags, lpSource, dwMessageId, dwLanguageId, lpBuffer, nSize, Arguments)
        },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DllMain(
    _hinst: HANDLE,
    reason: ULONG,
    _reserved: PVOID,
) -> BOOL {
    if reason == 1 {
        // DLL_PROCESS_ATTACH — KernelBase is loaded (the import above
        // forced it); resolve the table.
        unsafe {
            let _ = KernelBaseEnsureLoaded();
        }
        kb_init();
    }
    TRUE
}
