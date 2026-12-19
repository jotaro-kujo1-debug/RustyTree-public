//! Our ntdll.dll — Microsoft-compatible, better.
//! Nt* syscall stubs (fresh, correct Win10 19045 SSNs from nanokrnl's
//! sud.rs table) + Rtl heap / string / memory / critical-section / Ldr.
//! no_std, cdylib. DllMain returns TRUE (nanokrnl skips ntdll's DllMain
//! by name, so it is never called; it is here for completeness).

#![cfg(target_os = "windows")]
#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use ourdlls_common::*;

#[panic_handler]
#[cfg(not(test))]
fn panic_handler(_info: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

// Nt* / Zw* syscall stubs. Genuine ntdll shape (both Nt and Zw are
// naked leaf stubs — no prologue, no stack adjustment, so the kernel
// reads stack args 5+ at the exact offsets the caller set up):
//   mov r10, rcx ; mov eax, SSN ; syscall ; ret
// The caller sets up RCX/RDX/R8/R9 + stack args (win64 ABI); the stub
// moves arg1 to r10 (syscall clobbers rcx) and issues the syscall.
// SSNs are Win10 22H2 (19045), matching nanokrnl's sud.rs NT_* constants.
// Only SSNs verified from sud.rs are stubbed here.
// #[naked] + naked_asm! (stable since Rust 1.82) guarantees no prologue.
macro_rules! nt_syscall {
    ($nt:ident, $zw:ident, $ssn:expr, ($($arg:ident : $ty:ty),*)) => {
        #[no_mangle]
        #[unsafe(naked)]
        #[allow(unused_variables)]
        pub extern "C" fn $nt($($arg: $ty),*) -> NTSTATUS {
            core::arch::naked_asm!(
                "mov r10, rcx",
                "mov eax, {ssn}",
                "syscall",
                "ret",
                ssn = const $ssn,
            );
        }
        #[no_mangle]
        #[unsafe(naked)]
        #[allow(unused_variables)]
        pub extern "C" fn $zw($($arg: $ty),*) -> NTSTATUS {
            core::arch::naked_asm!(
                "mov r10, rcx",
                "mov eax, {ssn}",
                "syscall",
                "ret",
                ssn = const $ssn,
            );
        }
    };
}

nt_syscall!(NtReadFile, ZwReadFile, 0x06, (FileHandle: HANDLE, Event: HANDLE, ApcRoutine: PVOID, ApcContext: PVOID, IoStatusBlock: PVOID, Buffer: PVOID, Length: ULONG, ByteOffset: *mut i64, Key: *mut ULONG));
nt_syscall!(NtWriteFile, ZwWriteFile, 0x08, (FileHandle: HANDLE, Event: HANDLE, ApcRoutine: PVOID, ApcContext: PVOID, IoStatusBlock: PVOID, Buffer: PVOID, Length: ULONG, ByteOffset: *mut i64, Key: *mut ULONG));
nt_syscall!(NtClose, ZwClose, 0x0F, (Handle: HANDLE));
nt_syscall!(NtAllocateVirtualMemory, ZwAllocateVirtualMemory, 0x18, (ProcessHandle: HANDLE, BaseAddress: *mut PVOID, ZeroBits: ULONG_PTR, RegionSize: *mut SIZE_T, AllocationType: ULONG, Protect: ULONG));
nt_syscall!(NtFreeVirtualMemory, ZwFreeVirtualMemory, 0x1E, (ProcessHandle: HANDLE, BaseAddress: *mut PVOID, RegionSize: *mut SIZE_T, FreeType: ULONG));
nt_syscall!(NtOpenProcess, ZwOpenProcess, 0x26, (ProcessHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, ClientId: PVOID));
nt_syscall!(NtTerminateProcess, ZwTerminateProcess, 0x2C, (ProcessHandle: HANDLE, ExitStatus: NTSTATUS));
nt_syscall!(NtDelayExecution, ZwDelayExecution, 0x34, (Alertable: BOOLEAN, DelayInterval: *mut i64));
nt_syscall!(NtCreateFile, ZwCreateFile, 0x55, (FileHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, IoStatusBlock: PVOID, AllocationSize: *mut i64, FileAttributes: ULONG, ShareAccess: ULONG, CreateDisposition: ULONG, CreateOptions: ULONG, EaBuffer: PVOID, EaLength: ULONG));
nt_syscall!(NtOpenFile, ZwOpenFile, 0x33, (FileHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, IoStatusBlock: PVOID, ShareAccess: ULONG, OpenOptions: ULONG));
nt_syscall!(NtQueryAttributesFile, ZwQueryAttributesFile, 0x3D, (ObjectAttributes: PVOID, FileAttributes: PVOID));
nt_syscall!(NtQueryFullAttributesFile, ZwQueryFullAttributesFile, 0x147, (ObjectAttributes: PVOID, FileAttributes: PVOID));
nt_syscall!(NtSetInformationFile, ZwSetInformationFile, 0x27, (FileHandle: HANDLE, IoStatusBlock: PVOID, FileInformation: PVOID, Length: ULONG, FileInformationClass: ULONG));
nt_syscall!(NtQuerySystemTime, ZwQuerySystemTime, 0x5A, (SystemTime: *mut i64));
nt_syscall!(NtQuerySystemInformation, ZwQuerySystemInformation, 0x36, (SystemInformationClass: ULONG, SystemInformation: PVOID, SystemInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtQueryVirtualMemory, ZwQueryVirtualMemory, 0x23, (ProcessHandle: HANDLE, BaseAddress: PVOID, MemoryInformationClass: ULONG, MemoryInformation: PVOID, MemoryInformationLength: SIZE_T, ReturnLength: *mut SIZE_T));
nt_syscall!(NtQueryInformationProcess, ZwQueryInformationProcess, 0x19, (ProcessHandle: HANDLE, ProcessInformationClass: ULONG, ProcessInformation: PVOID, ProcessInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtQueryInformationFile, ZwQueryInformationFile, 0x11, (FileHandle: HANDLE, IoStatusBlock: PVOID, FileInformation: PVOID, Length: ULONG, FileInformationClass: ULONG));
nt_syscall!(NtQueryVolumeInformationFile, ZwQueryVolumeInformationFile, 0x49, (FileHandle: HANDLE, IoStatusBlock: PVOID, FsInformation: PVOID, Length: ULONG, FsInformationClass: ULONG));
nt_syscall!(NtRaiseException, ZwRaiseException, 0x168, (ExceptionRecord: PVOID, ContextRecord: PVOID, FirstChance: BOOLEAN));
nt_syscall!(NtOpenKey, ZwOpenKey, 0x12, (KeyHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtEnumerateValueKey, ZwEnumerateValueKey, 0x13, (KeyHandle: HANDLE, Index: ULONG, KeyValueInformationClass: ULONG, KeyValueInformation: PVOID, Length: ULONG, ResultLength: *mut ULONG));
nt_syscall!(NtQueryKey, ZwQueryKey, 0x16, (KeyHandle: HANDLE, KeyInformationClass: ULONG, KeyInformation: PVOID, Length: ULONG, ResultLength: *mut ULONG));
nt_syscall!(NtQueryValueKey, ZwQueryValueKey, 0x17, (KeyHandle: HANDLE, ValueName: PVOID, KeyValueInformationClass: ULONG, KeyValueInformation: PVOID, Length: ULONG, ResultLength: *mut ULONG));
nt_syscall!(NtCreateKey, ZwCreateKey, 0x1D, (KeyHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, TitleIndex: ULONG, Class: PVOID, CreateOptions: ULONG, Disposition: *mut ULONG));
nt_syscall!(NtEnumerateKey, ZwEnumerateKey, 0x32, (KeyHandle: HANDLE, Index: ULONG, KeyInformationClass: ULONG, KeyInformation: PVOID, Length: ULONG, ResultLength: *mut ULONG));
nt_syscall!(NtSetValueKey, ZwSetValueKey, 0x60, (KeyHandle: HANDLE, ValueName: PVOID, TitleIndex: ULONG, Type: ULONG, Data: PVOID, DataSize: ULONG));
nt_syscall!(NtDeleteValueKey, ZwDeleteValueKey, 0xD7, (KeyHandle: HANDLE, ValueName: PVOID));
nt_syscall!(NtDeviceIoControlFile, ZwDeviceIoControlFile, 0x07, (FileHandle: HANDLE, Event: HANDLE, ApcRoutine: PVOID, ApcContext: PVOID, IoStatusBlock: PVOID, IoControlCode: ULONG, InputBuffer: PVOID, InputBufferLength: ULONG, OutputBuffer: PVOID, OutputBufferLength: ULONG));
nt_syscall!(NtCreateEvent, ZwCreateEvent, 0x48, (EventHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, EventType: ULONG, InitialState: BOOLEAN));
nt_syscall!(NtCreateMutant, ZwCreateMutant, 0xB4, (MutantHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, InitialOwner: BOOLEAN));
nt_syscall!(NtCreateSemaphore, ZwCreateSemaphore, 0xC0, (SemaphoreHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, InitialCount: i32, MaximumCount: i32));
nt_syscall!(NtOpenEvent, ZwOpenEvent, 0x40, (EventHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtOpenMutant, ZwOpenMutant, 0x125, (MutantHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtOpenSemaphore, ZwOpenSemaphore, 0x12C, (SemaphoreHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtSetEvent, ZwSetEvent, 0x0E, (EventHandle: HANDLE, PreviousState: *mut i32));
nt_syscall!(NtResetEvent, ZwResetEvent, 0x17A, (EventHandle: HANDLE, PreviousState: *mut i32));
nt_syscall!(NtReleaseMutant, ZwReleaseMutant, 0x20, (MutantHandle: HANDLE, PreviousCount: *mut u32));
nt_syscall!(NtReleaseSemaphore, ZwReleaseSemaphore, 0x0A, (SemaphoreHandle: HANDLE, ReleaseCount: i32, PreviousCount: *mut i32));
nt_syscall!(NtWaitForSingleObject, ZwWaitForSingleObject, 0x04, (Handle: HANDLE, Alertable: BOOLEAN, Timeout: *mut i64));
nt_syscall!(NtWaitForMultipleObjects, ZwWaitForMultipleObjects, 0x5B, (Count: ULONG, Handles: *const HANDLE, WaitType: ULONG, Alertable: BOOLEAN, Timeout: *mut i64));
nt_syscall!(NtCreateSection, ZwCreateSection, 0x4A, (SectionHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, MaximumSize: *mut i64, SectionPageProtection: ULONG, AllocationAttributes: ULONG, FileHandle: HANDLE));
nt_syscall!(NtUserBeginPaint, ZwUserBeginPaint, 0x1017, (Hwnd: HANDLE, lpPaint: PVOID));
nt_syscall!(NtUserEndPaint, ZwUserEndPaint, 0x1019, (Hwnd: HANDLE, lpPaint: PVOID));
nt_syscall!(NtUserDestroyWindow, ZwUserDestroyWindow, 0x109A, (Hwnd: HANDLE));
nt_syscall!(NtUserPostMessage, ZwUserPostMessage, 0x100F, (Hwnd: HANDLE, Msg: ULONG, wParam: ULONG_PTR, lParam: ULONG_PTR));
nt_syscall!(NtUserShowWindow, ZwUserShowWindow, 0x1057, (Hwnd: HANDLE, nCmdShow: i32));
nt_syscall!(NtRequestWaitReplyPort, ZwRequestWaitReplyPort, 0x22, (PortHandle: HANDLE, RequestMessage: PVOID, ReplyMessage: PVOID));
nt_syscall!(NtSecureConnectPort, ZwSecureConnectPort, 0x187, (PortHandle: *mut HANDLE, PortName: PVOID, SecurityQos: PVOID, ClientView: PVOID, ServerView: PVOID, MaxMessageLength: *mut ULONG, ConnectionInformation: PVOID, ConnectionInformationLength: *mut ULONG));
nt_syscall!(NtFsControlFile, ZwFsControlFile, 0x39, (FileHandle: HANDLE, Event: HANDLE, ApcRoutine: PVOID, ApcContext: PVOID, IoStatusBlock: PVOID, FsControlCode: ULONG, InputBuffer: PVOID, InputBufferLength: ULONG, OutputBuffer: PVOID, OutputBufferLength: ULONG));
nt_syscall!(NtDeleteFile, ZwDeleteFile, 0xD3, (ObjectAttributes: PVOID));
nt_syscall!(NtFlushBuffersFile, ZwFlushBuffersFile, 0x4B, (FileHandle: HANDLE, IoStatusBlock: PVOID));
nt_syscall!(NtFlushBuffersFileEx, ZwFlushBuffersFileEx, 0xE7, (FileHandle: HANDLE, Flags: ULONG, Parameters: PVOID, ParametersSize: ULONG, IoStatusBlock: PVOID));
nt_syscall!(NtLockFile, ZwLockFile, 0x10B, (FileHandle: HANDLE, Event: HANDLE, ApcRoutine: PVOID, ApcContext: PVOID, IoStatusBlock: PVOID, ByteOffset: *mut i64, Length: *mut i64, Key: ULONG, FailImmediately: BOOLEAN, ExclusiveLock: BOOLEAN));
nt_syscall!(NtUnlockFile, ZwUnlockFile, 0x1CC, (FileHandle: HANDLE, IoStatusBlock: PVOID, ByteOffset: *mut i64, Length: *mut i64, Key: ULONG));
nt_syscall!(NtQueryEaFile, ZwQueryEaFile, 0x146, (FileHandle: HANDLE, IoStatusBlock: PVOID, Buffer: PVOID, Length: ULONG, ReturnSingleEntry: BOOLEAN, EaList: PVOID, EaListLength: ULONG, EaIndex: *mut ULONG, RestartScan: BOOLEAN));
nt_syscall!(NtSetEaFile, ZwSetEaFile, 0x193, (FileHandle: HANDLE, IoStatusBlock: PVOID, Buffer: PVOID, Length: ULONG));
nt_syscall!(NtQueryQuotaInformationFile, ZwQueryQuotaInformationFile, 0x15A, (FileHandle: HANDLE, IoStatusBlock: PVOID, Buffer: PVOID, Length: ULONG, ReturnSingleEntry: BOOLEAN, SidList: PVOID, SidListLength: ULONG, StartSid: *mut ULONG, RestartScan: BOOLEAN));
nt_syscall!(NtSetQuotaInformationFile, ZwSetQuotaInformationFile, 0x1A8, (FileHandle: HANDLE, IoStatusBlock: PVOID, Buffer: PVOID, Length: ULONG));
nt_syscall!(NtSetVolumeInformationFile, ZwSetVolumeInformationFile, 0x1B4, (FileHandle: HANDLE, IoStatusBlock: PVOID, FsInformation: PVOID, Length: ULONG, FsInformationClass: ULONG));
nt_syscall!(NtCreateNamedPipeFile, ZwCreateNamedPipeFile, 0xB5, (FileHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, IoStatusBlock: PVOID, ShareAccess: ULONG, CreateDisposition: ULONG, CreateOptions: ULONG, NamedPipeType: ULONG, ReadMode: ULONG, CompletionMode: ULONG, MaximumInstances: ULONG, InboundQuota: ULONG, OutboundQuota: ULONG, DefaultTimeout: *mut i64));
nt_syscall!(NtCreateMailslotFile, ZwCreateMailslotFile, 0xB3, (FileHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, IoStatusBlock: PVOID, CreateOptions: ULONG, MailslotQuota: ULONG, MaximumMessageSize: ULONG, ReadTimeout: *mut i64));
nt_syscall!(NtQueryInformationToken, ZwQueryInformationToken, 0x21, (TokenHandle: HANDLE, TokenInformationClass: ULONG, TokenInformation: PVOID, TokenInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtSetInformationToken, ZwSetInformationToken, 0x19D, (TokenHandle: HANDLE, TokenInformationClass: ULONG, TokenInformation: PVOID, TokenInformationLength: ULONG));
nt_syscall!(NtQuerySecurityObject, ZwQuerySecurityObject, 0x15C, (Handle: HANDLE, SecurityInformation: ULONG, SecurityDescriptor: PVOID, Length: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtSetSecurityObject, ZwSetSecurityObject, 0x1A9, (Handle: HANDLE, SecurityInformation: ULONG, SecurityDescriptor: PVOID));
nt_syscall!(NtQuerySecurityAttributesToken, ZwQuerySecurityAttributesToken, 0x15B, (TokenHandle: HANDLE, Attributes: PVOID, NumberOfAttributes: *mut ULONG, Buffer: PVOID, Length: *mut ULONG));
nt_syscall!(NtRegisterThreadTerminatePort, ZwRegisterThreadTerminatePort, 0x16F, (PortHandle: HANDLE, PortMessage: PVOID, Flags: ULONG));
nt_syscall!(NtQueryInformationPort, ZwQueryInformationPort, 0x14C, (PortHandle: HANDLE, PortInformationClass: ULONG, PortInformation: PVOID, Length: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtCreateThreadEx, ZwCreateThreadEx, 0xC2, (ThreadHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, ProcessHandle: HANDLE, StartRoutine: PVOID, Argument: PVOID, CreateFlags: ULONG, ZeroBits: ULONG_PTR, StackSize: SIZE_T, MaximumStackSize: SIZE_T, AttributeList: PVOID));
nt_syscall!(NtSuspendThread, ZwSuspendThread, 0x1BE, (ThreadHandle: HANDLE, PreviousSuspendCount: *mut ULONG));
nt_syscall!(NtResumeThread, ZwResumeThread, 0x52, (ThreadHandle: HANDLE, PreviousSuspendCount: *mut ULONG));
nt_syscall!(NtGetContextThread, ZwGetContextThread, 0xF3, (ThreadHandle: HANDLE, ThreadContext: PVOID));
nt_syscall!(NtSetContextThread, ZwSetContextThread, 0x18D, (ThreadHandle: HANDLE, ThreadContext: PVOID));
nt_syscall!(NtAlertThread, ZwAlertThread, 0x6F, (ThreadHandle: HANDLE));
nt_syscall!(NtAlertResumeThread, ZwAlertResumeThread, 0x6E, (ThreadHandle: HANDLE, PreviousSuspendCount: *mut ULONG));
nt_syscall!(NtTestAlert, ZwTestAlert, 0x1C2, ());
nt_syscall!(NtQueueApcThread, ZwQueueApcThread, 0x45, (ThreadHandle: HANDLE, ApcRoutine: PVOID, ApcArgument1: PVOID, ApcArgument2: PVOID, ApcArgument3: PVOID));
nt_syscall!(NtQueueApcThreadEx, ZwQueueApcThreadEx, 0x166, (ThreadHandle: HANDLE, ReserveHandle: HANDLE, ApcRoutine: PVOID, ApcArgument1: PVOID, ApcArgument2: PVOID, ApcArgument3: PVOID));
nt_syscall!(NtGetNextThread, ZwGetNextThread, 0xF9, (ProcessHandle: HANDLE, ThreadHandle: HANDLE, DesiredAccess: ULONG, HandleAttributes: ULONG, Flags: ULONG, NewThreadHandle: *mut HANDLE));
nt_syscall!(NtOpenThread, ZwOpenThread, 0x12F, (ThreadHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, ClientId: PVOID));
nt_syscall!(NtOpenThreadToken, ZwOpenThreadToken, 0x24, (ThreadHandle: HANDLE, DesiredAccess: ULONG, OpenAsSelf: BOOLEAN, TokenHandle: *mut HANDLE));
nt_syscall!(NtOpenThreadTokenEx, ZwOpenThreadTokenEx, 0x2F, (ThreadHandle: HANDLE, DesiredAccess: ULONG, OpenAsSelf: BOOLEAN, HandleAttributes: ULONG, TokenHandle: *mut HANDLE));
nt_syscall!(NtSetInformationThread, ZwSetInformationThread, 0x0D, (ThreadHandle: HANDLE, ThreadInformationClass: ULONG, ThreadInformation: PVOID, ThreadInformationLength: ULONG));
nt_syscall!(NtYieldExecution, ZwYieldExecution, 0x46, ());
nt_syscall!(NtFlushInstructionCache, ZwFlushInstructionCache, 0xE9, (ProcessHandle: HANDLE, BaseAddress: PVOID, Length: SIZE_T));
nt_syscall!(NtFlushWriteBuffer, ZwFlushWriteBuffer, 0xED, ());
nt_syscall!(NtLockVirtualMemory, ZwLockVirtualMemory, 0x10E, (ProcessHandle: HANDLE, BaseAddress: *mut PVOID, RegionSize: *mut SIZE_T, MapType: ULONG));
nt_syscall!(NtUnlockVirtualMemory, ZwUnlockVirtualMemory, 0x1CD, (ProcessHandle: HANDLE, BaseAddress: *mut PVOID, RegionSize: *mut SIZE_T, MapType: ULONG));
nt_syscall!(NtConnectPort, ZwConnectPort, 0xA0, (PortHandle: *mut HANDLE, PortName: PVOID, SecurityQos: PVOID, ClientView: PVOID, ServerView: PVOID, MaxMessageLength: *mut ULONG, ConnectionInformation: PVOID, ConnectionInformationLength: *mut ULONG));
nt_syscall!(NtCreatePort, ZwCreatePort, 0xB8, (PortHandle: *mut HANDLE, ObjectAttributes: PVOID, MaxConnectionInfoLength: ULONG, MaxMessageLength: ULONG, MaxPoolUsage: ULONG));
nt_syscall!(NtListenPort, ZwListenPort, 0x105, (PortHandle: HANDLE, ConnectionMessage: PVOID));
nt_syscall!(NtAcceptConnectPort, ZwAcceptConnectPort, 0x02, (PortHandle: *mut HANDLE, PortContext: PVOID, ConnectionRequest: PVOID, AcceptConnection: BOOLEAN, ServerView: PVOID, ClientView: PVOID));
nt_syscall!(NtCompleteConnectPort, ZwCompleteConnectPort, 0x9E, (PortHandle: HANDLE));
nt_syscall!(NtReplyPort, ZwReplyPort, 0x0C, (PortHandle: HANDLE, ReplyMessage: PVOID));
nt_syscall!(NtRequestPort, ZwRequestPort, 0x179, (PortHandle: HANDLE, RequestMessage: PVOID));
nt_syscall!(NtWriteRequestData, ZwWriteRequestData, 0x57, (PortHandle: HANDLE, RequestMessage: PVOID, DataIndex: ULONG, Buffer: PVOID, BufferLength: ULONG, ActualBufferLength: *mut ULONG));
nt_syscall!(NtReadRequestData, ZwReadRequestData, 0x54, (PortHandle: HANDLE, RequestMessage: PVOID, DataIndex: ULONG, Buffer: PVOID, BufferLength: ULONG, ActualBufferLength: *mut ULONG));
nt_syscall!(NtImpersonateClientOfPort, ZwImpersonateClientOfPort, 0x1F, (PortHandle: HANDLE, Message: PVOID));
nt_syscall!(NtCreateIoCompletion, ZwCreateIoCompletion, 0xAD, (IoCompletionHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, NumberOfConcurrentThreads: ULONG));
nt_syscall!(NtRemoveIoCompletion, ZwRemoveIoCompletion, 0x09, (IoCompletionHandle: HANDLE, KeyContext: *mut ULONG_PTR, ApcContext: *mut PVOID, IoStatusBlock: PVOID, Timeout: *mut i64));
nt_syscall!(NtRemoveIoCompletionEx, ZwRemoveIoCompletionEx, 0x172, (IoCompletionHandle: HANDLE, IoStatusBlock: PVOID, Count: ULONG, NumEntriesRemoved: *mut ULONG, Timeout: *mut i64, Alertable: BOOLEAN));
nt_syscall!(NtSetIoCompletion, ZwSetIoCompletion, 0x1A3, (IoCompletionHandle: HANDLE, KeyContext: ULONG_PTR, ApcContext: PVOID, IoStatus: NTSTATUS, IoStatusInformation: ULONG_PTR));
nt_syscall!(NtSetIoCompletionEx, ZwSetIoCompletionEx, 0x1A4, (IoCompletionHandle: HANDLE, IoCompletionPacketHandle: HANDLE, KeyContext: ULONG_PTR, ApcContext: PVOID, IoStatus: NTSTATUS, IoStatusInformation: ULONG_PTR));
nt_syscall!(NtQueryIoCompletion, ZwQueryIoCompletion, 0x153, (IoCompletionHandle: HANDLE, IoCompletionInformationClass: ULONG, IoCompletionInformation: PVOID, IoCompletionInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtReplyWaitReceivePort, ZwReplyWaitReceivePort, 0x0B, (PortHandle: HANDLE, PortContext: *mut PVOID, ReplyMessage: PVOID, ReceiveMessage: PVOID));
nt_syscall!(NtReplyWaitReplyPort, ZwReplyWaitReplyPort, 0x178, (PortHandle: HANDLE, ReplyMessage: PVOID));
nt_syscall!(NtAlpcSendWaitReceivePort, ZwAlpcSendWaitReceivePort, 0x8C, (PortHandle: HANDLE, Flags: ULONG, SendMessage: PVOID, SendMessageAttributes: PVOID, ReceiveMessage: PVOID, BufferLength: *mut SIZE_T, ReceiveMessageAttributes: PVOID, Timeout: *mut i64));
nt_syscall!(NtAlpcConnectPort, ZwAlpcConnectPort, 0x79, (PortHandle: *mut HANDLE, PortName: PVOID, ObjectAttributes: PVOID, PortAttributes: PVOID, Flags: ULONG, RequiredServerSid: PVOID, ConnectionMessage: PVOID, BufferLength: *mut SIZE_T, OutMessageAttributes: PVOID, InMessageAttributes: PVOID, Timeout: *mut i64));
nt_syscall!(NtAlpcConnectPortEx, ZwAlpcConnectPortEx, 0x7a, (PortHandle: *mut HANDLE, ConnectionPortObjectAttributes: PVOID, ClientPortObjectAttributes: PVOID, PortAttributes: PVOID, Flags: ULONG, RequiredServerSid: PVOID, ConnectionMessage: PVOID, BufferLength: *mut ULONG, OutMessageAttributes: PVOID, InMessageAttributes: PVOID, Timeout: PVOID));
nt_syscall!(NtAlpcCreatePort, ZwAlpcCreatePort, 0x7B, (PortHandle: *mut HANDLE, ObjectAttributes: PVOID, MaxConnectionInfoLength: ULONG, MaxMessageLength: ULONG, MaxPoolUsage: ULONG));
nt_syscall!(NtAlpcAcceptConnectPort, ZwAlpcAcceptConnectPort, 0x77, (PortHandle: *mut HANDLE, ConnectionPortHandle: HANDLE, Flags: ULONG, ObjectAttributes: PVOID, PortAttributes: PVOID, PortContext: PVOID, ConnectionRequest: PVOID, ConnectionMessageAttributes: PVOID, AcceptConnection: BOOLEAN));
nt_syscall!(NtAlpcDisconnectPort, ZwAlpcDisconnectPort, 0x84, (PortHandle: HANDLE, Flags: ULONG));
nt_syscall!(NtAlpcQueryInformation, ZwAlpcQueryInformation, 0x89, (PortHandle: HANDLE, PortInformationClass: ULONG, PortInformation: PVOID, Length: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtAlpcSetInformation, ZwAlpcSetInformation, 0x8D, (PortHandle: HANDLE, PortInformationClass: ULONG, PortInformation: PVOID, Length: ULONG));
nt_syscall!(NtAlpcOpenSenderProcess, ZwAlpcOpenSenderProcess, 0x87, (ProcessHandle: *mut HANDLE, PortHandle: HANDLE, PortMessage: PVOID, Flags: ULONG, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtAlpcOpenSenderThread, ZwAlpcOpenSenderThread, 0x88, (ThreadHandle: *mut HANDLE, PortHandle: HANDLE, PortMessage: PVOID, Flags: ULONG, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtAlpcCreatePortSection, ZwAlpcCreatePortSection, 0x7C, (PortHandle: HANDLE, Flags: ULONG, SectionHandle: HANDLE, SectionSize: SIZE_T, AlpcSectionHandle: *mut HANDLE, ActualSectionSize: *mut SIZE_T));
nt_syscall!(NtAlpcCreateResourceReserve, ZwAlpcCreateResourceReserve, 0x7D, (PortHandle: HANDLE, Flags: ULONG, MessageSize: SIZE_T, ResourceId: *mut PVOID));
nt_syscall!(NtAlpcCreateSectionView, ZwAlpcCreateSectionView, 0x7E, (PortHandle: HANDLE, Flags: ULONG, ViewAttributes: PVOID));
nt_syscall!(NtAlpcCreateSecurityContext, ZwAlpcCreateSecurityContext, 0x7F, (PortHandle: HANDLE, Flags: ULONG, SecurityContext: *mut PVOID));
nt_syscall!(NtAlpcDeletePortSection, ZwAlpcDeletePortSection, 0x80, (PortHandle: HANDLE, Flags: ULONG, SectionHandle: HANDLE));
nt_syscall!(NtAlpcDeleteResourceReserve, ZwAlpcDeleteResourceReserve, 0x81, (PortHandle: HANDLE, Flags: ULONG, ResourceId: PVOID));
nt_syscall!(NtAlpcDeleteSectionView, ZwAlpcDeleteSectionView, 0x82, (PortHandle: HANDLE, Flags: ULONG, ViewBase: PVOID));
nt_syscall!(NtAlpcDeleteSecurityContext, ZwAlpcDeleteSecurityContext, 0x83, (PortHandle: HANDLE, Flags: ULONG, SecurityContext: PVOID));
nt_syscall!(NtAlpcImpersonateClientOfPort, ZwAlpcImpersonateClientOfPort, 0x86, (PortHandle: HANDLE, PortMessage: PVOID, Flags: ULONG));
nt_syscall!(NtAlpcImpersonateClientContainerOfPort, ZwAlpcImpersonateClientContainerOfPort, 0x85, (PortHandle: HANDLE, PortMessage: PVOID, Flags: ULONG));
nt_syscall!(NtWaitForAlertByThreadId, ZwWaitForAlertByThreadId, 0x1D2, (Address: PVOID, Timeout: PVOID));
nt_syscall!(NtAllocateUuids, ZwAllocateUuids, 0x75, (Time: *mut u64, Range: *mut ULONG, Sequence: *mut ULONG, Seed: *mut u8));
nt_syscall!(NtAllocateLocallyUniqueId, ZwAllocateLocallyUniqueId, 0x71, (Luid: *mut u64));
nt_syscall!(NtSetUuidSeed, ZwSetUuidSeed, 0x1B3, (Seed: *mut u8));
nt_syscall!(NtAlertThreadByThreadId, ZwAlertThreadByThreadId, 0x70, (ThreadId: HANDLE));
nt_syscall!(NtCreateWorkerFactory, ZwCreateWorkerFactory, 0xCD, (WorkerFactoryHandleReturn: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, CompletionPortHandle: HANDLE, WorkerProcessHandle: HANDLE, StartRoutine: PVOID, StartParameter: PVOID, MaxThreadCount: ULONG, StackReserve: SIZE_T, StackCommit: SIZE_T));
nt_syscall!(NtWaitForWorkViaWorkerFactory, ZwWaitForWorkViaWorkerFactory, 0x1D5, (WorkerFactoryHandle: HANDLE, MiniPacket: *mut PVOID));
nt_syscall!(NtWorkerFactoryWorkerReady, ZwWorkerFactoryWorkerReady, 0x01, (WorkerFactoryHandle: HANDLE));
nt_syscall!(NtReleaseWorkerFactoryWorker, ZwReleaseWorkerFactoryWorker, 0x171, (WorkerFactoryHandle: HANDLE));
nt_syscall!(NtShutdownWorkerFactory, ZwShutdownWorkerFactory, 0x1B7, (WorkerFactoryHandle: HANDLE, PendingWorkerCount: *mut LONG));
nt_syscall!(NtAlpcCancelMessage, ZwAlpcCancelMessage, 0x78, (PortHandle: HANDLE, Flags: ULONG, PortContext: PVOID));
nt_syscall!(NtAlpcQueryInformationMessage, ZwAlpcQueryInformationMessage, 0x8A, (PortHandle: HANDLE, PortMessage: PVOID, MessageInformationClass: ULONG, MessageInformation: PVOID, Length: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtAlpcRevokeSecurityContext, ZwAlpcRevokeSecurityContext, 0x8B, (PortHandle: HANDLE, Flags: ULONG, SecurityContext: PVOID));
nt_syscall!(NtOpenSection, ZwOpenSection, 0x37, (SectionHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtMapViewOfSection, ZwMapViewOfSection, 0x28, (SectionHandle: HANDLE, ProcessHandle: HANDLE, BaseAddress: *mut PVOID, ZeroBits: ULONG_PTR, CommitSize: SIZE_T, SectionOffset: *mut i64, ViewSize: *mut SIZE_T, InheritDisposition: ULONG, AllocationType: ULONG, Win32Protect: ULONG));
nt_syscall!(NtUnmapViewOfSection, ZwUnmapViewOfSection, 0x2A, (ProcessHandle: HANDLE, BaseAddress: PVOID));
nt_syscall!(NtQueryDirectoryFile, ZwQueryDirectoryFile, 0x35, (FileHandle: HANDLE, Event: HANDLE, ApcRoutine: PVOID, ApcContext: PVOID, IoStatusBlock: PVOID, FileInformation: PVOID, Length: ULONG, FileInformationClass: ULONG, ReturnSingleEntry: BOOLEAN, FileName: PVOID, RestartScan: BOOLEAN));
nt_syscall!(NtQueryObject, ZwQueryObject, 0x10, (Handle: HANDLE, ObjectInformationClass: ULONG, ObjectInformation: PVOID, ObjectInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtDuplicateObject, ZwDuplicateObject, 0x3C, (SourceProcessHandle: HANDLE, SourceHandle: HANDLE, TargetProcessHandle: HANDLE, TargetHandle: *mut HANDLE, DesiredAccess: ULONG, HandleAttributes: ULONG, Options: ULONG));
nt_syscall!(NtCreateTimer, ZwCreateTimer, 0xC3, (TimerHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, TimerType: ULONG));
nt_syscall!(NtSetTimer, ZwSetTimer, 0x62, (TimerHandle: HANDLE, DueTime: *mut i64, TimerApcRoutine: PVOID, TimerContext: PVOID, ResumeTimer: BOOLEAN, Period: i32, PreviousState: *mut BOOLEAN));
nt_syscall!(NtCancelTimer, ZwCancelTimer, 0x61, (TimerHandle: HANDLE, CurrentState: *mut BOOLEAN));
nt_syscall!(NtCreateThread, ZwCreateThread, 0x4E, (ThreadHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, ProcessHandle: HANDLE, ClientId: PVOID, ThreadContext: PVOID, InitialTeb: PVOID, CreateSuspended: BOOLEAN));
nt_syscall!(NtTerminateThread, ZwTerminateThread, 0x53, (ThreadHandle: HANDLE, ExitStatus: NTSTATUS));
nt_syscall!(NtQueryInformationThread, ZwQueryInformationThread, 0x25, (ThreadHandle: HANDLE, ThreadInformationClass: ULONG, ThreadInformation: PVOID, ThreadInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtAdjustPrivilegesToken, ZwAdjustPrivilegesToken, 0x41, (TokenHandle: HANDLE, DisableAllPrivileges: BOOLEAN, NewState: PVOID, BufferLength: ULONG, PreviousState: PVOID, ReturnLength: *mut ULONG));
nt_syscall!(NtAdjustGroupsToken, ZwAdjustGroupsToken, 0x6C, (TokenHandle: HANDLE, ResetToDefault: BOOLEAN, NewState: PVOID, BufferLength: ULONG, PreviousState: PVOID, ReturnLength: *mut ULONG));
nt_syscall!(NtCreateToken, ZwCreateToken, 0xC5, (TokenHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, TokenType: ULONG, AuthenticationId: PVOID, ExpirationTime: PVOID, User: PVOID, Groups: PVOID, Privileges: PVOID, Owner: PVOID, PrimaryGroup: PVOID, DefaultDacl: PVOID, TokenSource: PVOID));
nt_syscall!(NtDuplicateToken, ZwDuplicateToken, 0x42, (ExistingTokenHandle: HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, EffectiveOnly: BOOLEAN, TokenType: ULONG, NewTokenHandle: *mut HANDLE));
nt_syscall!(NtFilterToken, ZwFilterToken, 0xE5, (ExistingTokenHandle: HANDLE, Flags: ULONG, SidsToDisable: PVOID, PrivilegesToDelete: PVOID, RestrictedSids: PVOID, NewTokenHandle: *mut HANDLE));
nt_syscall!(NtImpersonateAnonymousToken, ZwImpersonateAnonymousToken, 0xFD, (ThreadHandle: HANDLE));
nt_syscall!(NtImpersonateThread, ZwImpersonateThread, 0xFE, (ServerThreadHandle: HANDLE, ClientThreadHandle: HANDLE, SecurityQos: PVOID));
nt_syscall!(NtOpenProcessToken, ZwOpenProcessToken, 0x129, (ProcessHandle: HANDLE, DesiredAccess: ULONG, TokenHandle: *mut HANDLE));
nt_syscall!(NtOpenProcessTokenEx, ZwOpenProcessTokenEx, 0x30, (ProcessHandle: HANDLE, DesiredAccess: ULONG, HandleAttributes: ULONG, TokenHandle: *mut HANDLE));
nt_syscall!(NtPrivilegeCheck, ZwPrivilegeCheck, 0x138, (ClientHandle: HANDLE, RequiredPrivileges: PVOID, pfResult: *mut BOOLEAN));
nt_syscall!(NtLoadDriver, ZwLoadDriver, 0x106, (DriverServiceName: PVOID));
nt_syscall!(NtQueryEvent, ZwQueryEvent, 0x56, (EventHandle: HANDLE, EventInformationClass: ULONG, EventInformation: PVOID, EventInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtQueryLicenseValue, ZwQueryLicenseValue, 0x154, (ValueName: PVOID, Type: *mut ULONG, Data: PVOID, DataSize: ULONG, ResultDataSize: *mut ULONG));
nt_syscall!(NtReadVirtualMemory, ZwReadVirtualMemory, 0x3F, (ProcessHandle: HANDLE, BaseAddress: PVOID, Buffer: PVOID, BufferSize: usize, NumberOfBytesRead: *mut usize));
nt_syscall!(NtQueryWnfStateNameInformation, ZwQueryWnfStateNameInformation, 0x165, (StateName: PVOID, NameInfoClass: ULONG, NameInfo: PVOID, NameInfoLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtCancelIoFile, ZwCancelIoFile, 0x5D, (FileHandle: HANDLE, IoStatusBlock: PVOID));
nt_syscall!(NtCompareTokens, ZwCompareTokens, 0x9D, (FirstTokenHandle: HANDLE, SecondTokenHandle: HANDLE, Equal: *mut BOOLEAN));
nt_syscall!(NtCreatePrivateNamespace, ZwCreatePrivateNamespace, 0xB9, (PrivateNamespace: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, BoundaryDescriptor: PVOID));
nt_syscall!(NtOpenKeyEx, ZwOpenKeyEx, 0x121, (KeyHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, OpenOptions: ULONG));
nt_syscall!(NtOpenPrivateNamespace, ZwOpenPrivateNamespace, 0x128, (PrivateNamespace: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID, BoundaryDescriptor: PVOID));
nt_syscall!(NtOpenSymbolicLinkObject, ZwOpenSymbolicLinkObject, 0x12E, (LinkHandle: *mut HANDLE, DesiredAccess: ULONG, ObjectAttributes: PVOID));
nt_syscall!(NtQueryIntervalProfile, ZwQueryIntervalProfile, 0x152, (Interval: ULONG, IntervalProfile: *mut ULONG));
nt_syscall!(NtQueryMutant, ZwQueryMutant, 0x156, (MutantHandle: HANDLE, MutantInformationClass: ULONG, MutantInformation: PVOID, MutantInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtQueryPerformanceCounter, ZwQueryPerformanceCounter, 0x31, (PerformanceCounter: *mut i64, PerformanceFrequency: *mut i64));
nt_syscall!(NtQuerySymbolicLinkObject, ZwQuerySymbolicLinkObject, 0x15F, (LinkHandle: HANDLE, LinkTarget: PVOID, ReturnedLength: *mut ULONG));
nt_syscall!(NtRenameKey, ZwRenameKey, 0x174, (KeyHandle: HANDLE, NewName: PVOID));
nt_syscall!(NtReplaceKey, ZwReplaceKey, 0x176, (ExistingKeyHandle: HANDLE, NewFile: PVOID, NewHiveFile: PVOID));
nt_syscall!(NtSaveKey, ZwSaveKey, 0x184, (KeyHandle: HANDLE, FileHandle: HANDLE));
nt_syscall!(NtSaveMergedKeys, ZwSaveMergedKeys, 0x186, (HighPrecedenceKeyHandle: HANDLE, LowPrecedenceKeyHandle: HANDLE, FileHandle: HANDLE));
nt_syscall!(NtSetInformationKey, ZwSetInformationKey, 0x19A, (KeyHandle: HANDLE, KeySetInformationClass: ULONG, KeySetInformation: PVOID, KeySetInformationLength: ULONG));
nt_syscall!(NtSetIntervalProfile, ZwSetIntervalProfile, 0x1A2, (Interval: ULONG, Source: ULONG));
nt_syscall!(NtSetSystemInformation, ZwSetSystemInformation, 0x1AC, (SystemInformationClass: ULONG, SystemInformation: PVOID, SystemInformationLength: ULONG));
nt_syscall!(NtTraceControl, ZwTraceControl, 0x1C5, (FunctionCode: ULONG, InBuffer: PVOID, InBufferLength: ULONG, OutBuffer: PVOID, OutBufferLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtAllocateReserveObject, ZwAllocateReserveObject, 0x72, (ReserveHandle: *mut HANDLE, ObjectAttributes: PVOID, ObjectType: ULONG));
nt_syscall!(NtCreateWnfStateName, ZwCreateWnfStateName, 0xCC, (StateName: *mut i64, NameLifetime: ULONG, DataScope: ULONG, PersistData: BOOLEAN, TypeId: PVOID, MaximumStateSize: ULONG, SecurityDescriptor: PVOID));
nt_syscall!(NtDeleteWnfStateName, ZwDeleteWnfStateName, 0xD9, (StateName: i64));
nt_syscall!(NtApphelpCacheControl, ZwApphelpCacheControl, 0x4C, (ServiceClass: ULONG, ServiceData: PVOID));
nt_syscall!(NtDeleteKey, ZwDeleteKey, 0xD4, (KeyHandle: HANDLE));
nt_syscall!(NtLoadKeyEx, ZwLoadKeyEx, 0x10A, (TargetKey: PVOID, SourceFile: PVOID, Flags: ULONG, TrustClassKey: HANDLE, Event: HANDLE, DesiredAccess: ULONG, RootHandle: *mut HANDLE, Reserved: PVOID));
nt_syscall!(NtQuerySystemInformationEx, ZwQuerySystemInformationEx, 0x162, (SystemInformationClass: ULONG, QueryInformation: PVOID, QueryInformationLength: ULONG, SystemInformation: PVOID, SystemInformationLength: ULONG, ReturnLength: *mut ULONG));
nt_syscall!(NtQueryTimerResolution, ZwQueryTimerResolution, 0x163, (MaximumTime: *mut ULONG, MinimumTime: *mut ULONG, CurrentTime: *mut ULONG));
nt_syscall!(NtQueryWnfStateData, ZwQueryWnfStateData, 0x164, (StateName: *mut i64, TypeId: PVOID, ExplicitScope: PVOID, ChangeStamp: *mut ULONG, Buffer: PVOID, BufferSize: *mut ULONG));
nt_syscall!(NtSetInformationObject, ZwSetInformationObject, 0x5C, (Handle: HANDLE, ObjectInformationClass: ULONG, ObjectInformation: PVOID, ObjectInformationLength: ULONG));
nt_syscall!(NtUnloadKey2, ZwUnloadKey2, 0x1CA, (TargetKey: PVOID, Flags: ULONG));
nt_syscall!(NtUpdateWnfStateData, ZwUpdateWnfStateData, 0x1D0, (StateName: *mut i64, Buffer: PVOID, Length: ULONG, TypeId: PVOID, ExplicitScope: PVOID, MatchingChangeStamp: ULONG, CheckStamp: BOOLEAN));

// ---------------------------------------------------------------------------
// Rtl heap. Free-list heap over NtAllocateVirtualMemory regions (default
// 64MB committed per region). Block header 32 bytes, 16-aligned, blocks
// contiguous in address order. Free blocks linked in a singly-linked free
// list. Coalescing: next block via size, previous block via a scan from
// the region start (O(n), correct, simple). Spinlock per heap.
// This replaces the genuine NT heap (which had the RtlCreateHeap NULL
// flake) with a simple, correct heap.
// ---------------------------------------------------------------------------

/// ProcessHeaps array (16 entries). nanokrnl points PEB.ProcessHeaps here
/// for our ntdll and registers the process heap at [0].
#[no_mangle]
pub static mut RTL_PROCESS_HEAPS: [PVOID; 16] = [core::ptr::null_mut(); 16];

const BLOCK_HDR: usize = 32;
const MIN_SPLIT: usize = 48; // header + min payload
const DEFAULT_REGION: usize = 64 * 1024 * 1024;

#[repr(C)]
struct BlockHdr {
    size: usize, // total block size incl header, 16-aligned
    free: u8,
    _pad: [u8; 7],
    next_free: *mut BlockHdr,
    _pad2: [u8; 8],
}

#[repr(C)]
struct Region {
    base: *mut u8,
    size: usize,
    top: *mut u8, // bump pointer (end of carved space)
    free_list: *mut BlockHdr,
    next: *mut Region,
}

#[repr(C)]
struct Heap {
    lock: AtomicBool,
    regions: *mut Region,
    flags: ULONG,
}

fn align16(x: usize) -> usize {
    (x + 15) & !15
}

fn heap_lock(h: *mut Heap) {
    unsafe {
        while (*h)
            .lock
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
    }
}

fn heap_unlock(h: *mut Heap) {
    unsafe {
        (*h).lock.store(false, Ordering::Release);
    }
}

fn region_new(size: usize) -> *mut Region {
    let total = align16(size_of::<Region>()) + align16(size);
    let mut base: PVOID = core::ptr::null_mut();
    let mut rsize: usize = total;
    let st = NtAllocateVirtualMemory(
        -1isize as HANDLE,
        &mut base as *mut PVOID,
        0,
        &mut rsize as *mut usize,
        0x3000, // MEM_COMMIT | MEM_RESERVE
        0x04,   // PAGE_READWRITE
    );
    if st != STATUS_SUCCESS || base.is_null() {
        return core::ptr::null_mut();
    }
    let reg = base as *mut Region;
    unsafe {
        (*reg).base = base as *mut u8;
        (*reg).size = total;
        (*reg).top = (base as *mut u8).add(align16(size_of::<Region>()));
        (*reg).free_list = core::ptr::null_mut();
        (*reg).next = core::ptr::null_mut();
    }
    reg
}

fn block_of(ptr: *mut u8) -> *mut BlockHdr {
    unsafe { ptr.sub(BLOCK_HDR) as *mut BlockHdr }
}

fn region_of(h: *mut Heap, ptr: *mut u8) -> *mut Region {
    unsafe {
        let mut r = (*h).regions;
        while !r.is_null() {
            if ptr >= (*r).base && ptr < (*r).base.add((*r).size) {
                return r;
            }
            r = (*r).next;
        }
        core::ptr::null_mut()
    }
}

fn free_list_remove(reg: *mut Region, b: *mut BlockHdr) {
    unsafe {
        let mut cur = (*reg).free_list;
        let mut prev: *mut BlockHdr = core::ptr::null_mut();
        while !cur.is_null() {
            if cur == b {
                if prev.is_null() {
                    (*reg).free_list = (*cur).next_free;
                } else {
                    (*prev).next_free = (*cur).next_free;
                }
                (*cur).next_free = core::ptr::null_mut();
                return;
            }
            prev = cur;
            cur = (*cur).next_free;
        }
    }
}

fn free_list_insert(reg: *mut Region, b: *mut BlockHdr) {
    unsafe {
        (*b).next_free = (*reg).free_list;
        (*reg).free_list = b;
    }
}

/// First block in a region (right after the Region struct).
fn first_block(reg: *mut Region) -> *mut BlockHdr {
    unsafe { (*reg).base.add(align16(size_of::<Region>())) as *mut BlockHdr }
}

fn alloc_from_region(reg: *mut Region, need: usize) -> *mut u8 {
    unsafe {
        // First-fit over the free list.
        let mut cur = (*reg).free_list;
        while !cur.is_null() {
            if (*cur).size >= need {
                free_list_remove(reg, cur);
                let rem = (*cur).size - need;
                if rem >= MIN_SPLIT {
                    let nb = (cur as *mut u8).add(need) as *mut BlockHdr;
                    (*nb).size = rem;
                    (*nb).free = 1;
                    (*nb).next_free = core::ptr::null_mut();
                    (*cur).size = need;
                    free_list_insert(reg, nb);
                }
                (*cur).free = 0;
                return (cur as *mut u8).add(BLOCK_HDR);
            }
            cur = (*cur).next_free;
        }
        // Bump from the top.
        let top = (*reg).top;
        let end = (*reg).base.add((*reg).size);
        if top.add(need) <= end {
            let b = top as *mut BlockHdr;
            (*b).size = need;
            (*b).free = 0;
            (*b).next_free = core::ptr::null_mut();
            (*reg).top = top.add(need);
            return top.add(BLOCK_HDR);
        }
        core::ptr::null_mut()
    }
}

#[no_mangle]
pub extern "C" fn RtlCreateHeap(
    Flags: ULONG,
    HeapBase: PVOID,
    ReserveSize: SIZE_T,
    CommitSize: SIZE_T,
    Lock: PVOID,
    Parameters: PVOID,
) -> HANDLE {
    let _ = (HeapBase, Lock, Parameters);
    let _ = CommitSize;
    let reserve = if ReserveSize == 0 {
        DEFAULT_REGION
    } else {
        ReserveSize
    };
    let mut hbase: PVOID = core::ptr::null_mut();
    let mut hsize: usize = 4096;
    let st = NtAllocateVirtualMemory(
        -1isize as HANDLE,
        &mut hbase as *mut PVOID,
        0,
        &mut hsize as *mut usize,
        0x3000,
        0x04,
    );
    if st != STATUS_SUCCESS || hbase.is_null() {
        return core::ptr::null_mut();
    }
    let heap = hbase as *mut Heap;
    unsafe {
        (*heap).lock = AtomicBool::new(false);
        (*heap).regions = core::ptr::null_mut();
        (*heap).flags = Flags;
    }
    let reg = region_new(reserve);
    if reg.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        (*heap).regions = reg;
    }
    heap as HANDLE
}

#[no_mangle]
/// Convert a DOS path to an NT path: C: drive path gets a \??\ prefix.
/// Allocates the NT path buffer from the process heap; caller frees it via
/// RtlFreeHeap(RtlProcessHeap(), 0, NtPathName->Buffer). FilePart (if given)
/// points into the NT path at the file-name component.
#[no_mangle]
/// Ensure *Buffer holds at least Size bytes, growing via the process heap.
/// Flags: 0 = plain; RTL_ENSURE_BUFFER_SIZE_NO_FILL (1) skips zero-fill.
#[no_mangle]
pub extern "C" fn RtlpEnsureBufferSize(
    Flags: ULONG,
    Size: ULONG,
    Buffer: *mut PVOID,
    BufferSize: *mut SIZE_T,
) -> NTSTATUS {
    if Buffer.is_null() || BufferSize.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let cur_size = *BufferSize;
        if !(*Buffer).is_null() && cur_size >= Size as usize {
            return 0;
        }
        let peb = NtCurrentPeb();
        let heap = if peb.is_null() {
            core::ptr::null_mut()
        } else {
            (*peb).ProcessHeap
        };
        let new_buf = if (*Buffer).is_null() {
            RtlAllocateHeap(heap, 0, Size as usize)
        } else {
            RtlReAllocateHeap(heap, 0, *Buffer, Size as usize)
        };
        if new_buf.is_null() {
            return 0xC0000017u32;
        }
        if Flags & 1 == 0 {
            // Zero the newly added region.
            let base = new_buf as *mut u8;
            for i in cur_size..(Size as usize) {
                *base.add(i) = 0;
            }
        }
        *Buffer = new_buf;
        *BufferSize = Size as usize;
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlDosPathNameToNtPathName_U(
    DosPathName: PCWSTR,
    NtPathName: *mut UNICODE_STRING,
    FilePart: *mut PWSTR,
    RelativeName: PVOID,
) -> BOOLEAN {
    let _ = RelativeName;
    if DosPathName.is_null() || NtPathName.is_null() {
        return 0;
    }
    unsafe {
        let mut len = 0usize;
        while *DosPathName.add(len) != 0 {
            len += 1;
        }
        let is_unc = len >= 2
            && *DosPathName == 0x5C
            && *DosPathName.add(1) == 0x5C;
        let prefix: &[u16] = if is_unc {
            &[0x5C, 0x3F, 0x3F, 0x5C, 0x55, 0x4E, 0x43, 0x5C]
        } else {
            &[0x5C, 0x3F, 0x3F, 0x5C]
        };
        let skip = if is_unc { 2 } else { 0 };
        let total = prefix.len() + (len - skip);
        let bytes = (total + 1) * 2;
        let peb = NtCurrentPeb();
        let heap = if peb.is_null() {
            core::ptr::null_mut()
        } else {
            (*peb).ProcessHeap
        };
        let buf = RtlAllocateHeap(heap, 0, bytes as usize) as *mut u16;
        if buf.is_null() {
            return 0;
        }
        let mut i = 0usize;
        for u in prefix {
            *buf.add(i) = *u;
            i += 1;
        }
        for j in skip..len {
            *buf.add(i) = *DosPathName.add(j);
            i += 1;
        }
        *buf.add(i) = 0;
        (*NtPathName).Buffer = buf;
        (*NtPathName).Length = (total * 2) as u16;
        (*NtPathName).MaximumLength = (bytes) as u16;
        if !FilePart.is_null() {
            let mut last = total;
            for k in 0..total {
                if *buf.add(k) == 0x5C {
                    last = k + 1;
                }
            }
            *FilePart = buf.add(last);
        }
        1
    }
}

/// Convert an NT path back to a DOS path: \??\C:\Windows\x -> C:\Windows\x.
/// Allocates the DOS path buffer from the process heap.
/// Activation-context queries (no SxS store in this slice; report not found).
#[no_mangle]
pub extern "C" fn RtlQueryActivationContextApplicationSettings(
    dwFlags: DWORD,
    hActCtx: HANDLE,
    settingsNamespace: PCWSTR,
    settingName: PCWSTR,
    pvBuffer: PWSTR,
    dwBuffer: SIZE_T,
    pdwBytesReturned: *mut SIZE_T,
) -> NTSTATUS {
    let _ = (dwFlags, hActCtx, settingsNamespace, settingName, pvBuffer, dwBuffer, pdwBytesReturned);
    0xC0000034u32
}

#[no_mangle]
pub extern "C" fn RtlQueryInformationActivationContext(
    dwFlags: DWORD,
    hActCtx: HANDLE,
    pSubKey: PVOID,
    ulClass: ULONG,
    pvBuffer: PVOID,
    dwBuffer: SIZE_T,
    pdwBytesReturned: *mut SIZE_T,
) -> NTSTATUS {
    let _ = (dwFlags, hActCtx, pSubKey, ulClass, pvBuffer, dwBuffer, pdwBytesReturned);
    0xC0000034u32
}

#[no_mangle]
pub extern "C" fn RtlQueryInformationActiveActivationContext(
    ulClass: ULONG,
    pvBuffer: PVOID,
    dwBuffer: SIZE_T,
    pdwBytesReturned: *mut SIZE_T,
) -> NTSTATUS {
    let _ = (ulClass, pvBuffer, dwBuffer, pdwBytesReturned);
    0xC0000034u32
}

/// SID length: 8 (header) + 4 bytes per sub-authority (count at offset 1).
#[no_mangle]
pub extern "C" fn RtlLengthSid(Sid: PVOID) -> ULONG {
    if Sid.is_null() {
        return 0;
    }
    unsafe {
        let count = *(Sid as *const u8).add(1) as usize;
        (8 + count * 4) as ULONG
    }
}

#[no_mangle]
pub extern "C" fn RtlValidSid(Sid: PVOID) -> BOOLEAN {
    if Sid.is_null() {
        return 0;
    }
    unsafe {
        let rev = *(Sid as *const u8);
        if rev != 1 {
            return 0;
        }
        1
    }
}

#[no_mangle]
pub extern "C" fn RtlEqualSid(Sid1: PVOID, Sid2: PVOID) -> BOOLEAN {
    if Sid1 == Sid2 {
        return 1;
    }
    if Sid1.is_null() || Sid2.is_null() {
        return 0;
    }
    let l1 = RtlLengthSid(Sid1);
    let l2 = RtlLengthSid(Sid2);
    if l1 != l2 {
        return 0;
    }
    unsafe {
        let a = Sid1 as *const u8;
        let b = Sid2 as *const u8;
        for i in 0..(l1 as usize) {
            if *a.add(i) != *b.add(i) {
                return 0;
            }
        }
        1
    }
}

#[no_mangle]
pub extern "C" fn RtlCopySid(
    DestinationSidLength: ULONG,
    DestinationSid: PVOID,
    SourceSid: PVOID,
) -> NTSTATUS {
    if DestinationSid.is_null() || SourceSid.is_null() {
        return 0xC000000Du32;
    }
    let need = RtlLengthSid(SourceSid);
    if DestinationSidLength < need {
        return 0xC0000023u32;
    }
    unsafe {
        let src = SourceSid as *const u8;
        let dst = DestinationSid as *mut u8;
        for i in 0..(need as usize) {
            *dst.add(i) = *src.add(i);
        }
        0
    }
}

/// Resource lookup (no .rsrc parsing in this slice; report not found).
#[no_mangle]
pub extern "C" fn LdrFindResourceEx_U(
    Flags: ULONG,
    ModuleHandle: PVOID,
    ResourceId: PVOID,
    Level: ULONG,
    ResourceDataEntry: *mut PVOID,
) -> NTSTATUS {
    let _ = (Flags, ModuleHandle, ResourceId, Level, ResourceDataEntry);
    0xC0000089u32
}

#[no_mangle]
pub extern "C" fn LdrFindResource_U(
    ModuleHandle: PVOID,
    ResourceId: PVOID,
    Level: ULONG,
    ResourceDataEntry: *mut PVOID,
) -> NTSTATUS {
    LdrFindResourceEx_U(0, ModuleHandle, ResourceId, Level, ResourceDataEntry)
}

#[no_mangle]
pub extern "C" fn LdrFindResourceDirectory_U(
    ModuleHandle: PVOID,
    ResourceId: PVOID,
    Level: ULONG,
    ResourceDirectory: *mut PVOID,
) -> NTSTATUS {
    let _ = (ModuleHandle, ResourceId, Level, ResourceDirectory);
    0xC0000089u32
}

#[no_mangle]
pub extern "C" fn LdrAccessResource(
    ModuleHandle: PVOID,
    ResourceDataEntry: PVOID,
    ResourceBuffer: *mut PVOID,
    ResourceLength: *mut ULONG,
) -> NTSTATUS {
    let _ = (ModuleHandle, ResourceDataEntry, ResourceBuffer, ResourceLength);
    0xC0000089u32
}

/// Pointer encode/decode (identity: no process cookie in this slice).
#[no_mangle]
pub extern "C" fn RtlEncodePointer(Pointer: PVOID) -> PVOID {
    Pointer
}

#[no_mangle]
pub extern "C" fn RtlDecodePointer(Pointer: PVOID) -> PVOID {
    Pointer
}

#[no_mangle]
pub extern "C" fn RtlEncodeSystemPointer(Pointer: PVOID) -> PVOID {
    Pointer
}

#[no_mangle]
pub extern "C" fn RtlDecodeSystemPointer(Pointer: PVOID) -> PVOID {
    Pointer
}

/// ApiSet queries (all ApiSets we know are present in this slice).
#[no_mangle]
pub extern "C" fn ApiSetQueryApiSetPresence(
    Namespace: PCWSTR,
    Present: *mut BOOLEAN,
) -> NTSTATUS {
    let _ = Namespace;
    if !Present.is_null() {
        unsafe {
            *Present = 1;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn ApiSetQueryApiSetPresenceByNamespace(
    Namespace: PCWSTR,
    Present: *mut BOOLEAN,
) -> NTSTATUS {
    ApiSetQueryApiSetPresence(Namespace, Present)
}

#[no_mangle]
pub extern "C" fn IsApiSetImplemented(Namespace: PCWSTR) -> BOOLEAN {
    let _ = Namespace;
    1
}

/// Default window procedure (user32 forwards DefWindowProcW/A here).
/// Handles WM_PAINT (BeginPaint/EndPaint to validate) and WM_CLOSE
/// (DestroyWindow); everything else returns 0.
#[no_mangle]
pub extern "C" fn NtdllDefWindowProc_W(
    hwnd: HANDLE,
    msg: ULONG,
    wParam: ULONG_PTR,
    lParam: ULONG_PTR,
) -> ULONG_PTR {
    match msg {
        0x000F => {
            // WM_PAINT: validate the update region via BeginPaint/EndPaint.
            let mut ps: [u8; 72] = [0; 72];
            let hdc = NtUserBeginPaint(hwnd, ps.as_mut_ptr() as PVOID);
            if hdc != 0 {
                NtUserEndPaint(hwnd, ps.as_ptr() as PVOID);
            }
            0
        }
        0x0010 => {
            // WM_CLOSE: destroy the window.
            NtUserDestroyWindow(hwnd);
            0
        }
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn NtdllDefWindowProc_A(
    hwnd: HANDLE,
    msg: ULONG,
    wParam: ULONG_PTR,
    lParam: ULONG_PTR,
) -> ULONG_PTR {
    NtdllDefWindowProc_W(hwnd, msg, wParam, lParam)
}

/// Default dialog procedure (user32 forwards DefDlgProcW/A here).
/// Forwards everything to DefWindowProc except WM_INITDIALOG (returns TRUE).
#[no_mangle]
pub extern "C" fn NtdllDialogWndProc_W(
    hwnd: HANDLE,
    msg: ULONG,
    wParam: ULONG_PTR,
    lParam: ULONG_PTR,
) -> ULONG_PTR {
    if msg == 0x0110 {
        // WM_INITDIALOG: return TRUE (focus set).
        return 1;
    }
    NtdllDefWindowProc_W(hwnd, msg, wParam, lParam)
}

#[no_mangle]
pub extern "C" fn NtdllDialogWndProc_A(
    hwnd: HANDLE,
    msg: ULONG,
    wParam: ULONG_PTR,
    lParam: ULONG_PTR,
) -> ULONG_PTR {
    NtdllDialogWndProc_W(hwnd, msg, wParam, lParam)
}

/// SQM / CEIP telemetry (opted out in this slice).
#[no_mangle]
pub extern "C" fn WinSqmIsOptedIn() -> BOOLEAN {
    0
}

#[no_mangle]
pub extern "C" fn WinSqmSetDWORD(
    SessionId: ULONG,
    DataId: ULONG,
    Value: ULONG,
) -> NTSTATUS {
    let _ = (SessionId, DataId, Value);
    0
}

#[no_mangle]
pub extern "C" fn WinSqmSetString(
    SessionId: ULONG,
    DataId: ULONG,
    Value: PCWSTR,
) -> NTSTATUS {
    let _ = (SessionId, DataId, Value);
    0
}

#[no_mangle]
pub extern "C" fn WinSqmStartSession(
    SessionId: ULONG,
    SessionName: PCWSTR,
    Flags: ULONG,
) -> NTSTATUS {
    let _ = (SessionId, SessionName, Flags);
    0
}

#[no_mangle]
pub extern "C" fn WinSqmEndSession(SessionId: ULONG) -> NTSTATUS {
    let _ = SessionId;
    0
}

#[no_mangle]
pub extern "C" fn WinSqmAddToStream(
    SessionId: ULONG,
    StreamId: ULONG,
    Value: PVOID,
    ValueLength: ULONG,
) -> NTSTATUS {
    let _ = (SessionId, StreamId, Value, ValueLength);
    0
}

/// CRT integer-to-string (secure variants). Returns 0 on success, ERANGE (34) if buffer too small.
fn itoa_inner(value: i64, buf: *mut u8, size: usize, radix: u32, upper: bool) -> i32 {
    if buf.is_null() || size == 0 || !(2..=36).contains(&radix) {
        return 22;
    }
    let digits: &[u8] = if upper { b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ" } else { b"0123456789abcdefghijklmnopqrstuvwxyz" };
    let neg = value < 0 && radix == 10;
    let mut v: u64 = if neg { (-value) as u64 } else { value as u64 };
    let mut tmp: [u8; 65] = [0; 65];
    let mut n = 0usize;
    if v == 0 {
        tmp[n] = b'0';
        n += 1;
    } else {
        while v > 0 {
            tmp[n] = digits[(v % radix as u64) as usize];
            n += 1;
            v /= radix as u64;
        }
    }
    let total = n + if neg { 1 } else { 0 };
    if total + 1 > size {
        return 34;
    }
    unsafe {
        let mut i = 0usize;
        if neg {
            *buf.add(i) = b'-';
            i += 1;
        }
        for k in (0..n).rev() {
            *buf.add(i) = tmp[k];
            i += 1;
        }
        *buf.add(i) = 0;
    }
    0
}

fn itow_inner(value: i64, buf: *mut u16, size: usize, radix: u32, upper: bool) -> i32 {
    if buf.is_null() || size == 0 || !(2..=36).contains(&radix) {
        return 22;
    }
    let digits: &[u16] = if upper {
        &[
            0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x41, 0x42, 0x43, 0x44,
            0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52,
            0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
        ]
    } else {
        &[
            0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x61, 0x62, 0x63, 0x64,
            0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x72,
            0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A,
        ]
    };
    let neg = value < 0 && radix == 10;
    let mut v: u64 = if neg { (-value) as u64 } else { value as u64 };
    let mut tmp: [u16; 65] = [0; 65];
    let mut n = 0usize;
    if v == 0 {
        tmp[n] = 0x30;
        n += 1;
    } else {
        while v > 0 {
            tmp[n] = digits[(v % radix as u64) as usize];
            n += 1;
            v /= radix as u64;
        }
    }
    let total = n + if neg { 1 } else { 0 };
    if total + 1 > size {
        return 34;
    }
    unsafe {
        let mut i = 0usize;
        if neg {
            *buf.add(i) = 0x2D;
            i += 1;
        }
        for k in (0..n).rev() {
            *buf.add(i) = tmp[k];
            i += 1;
        }
        *buf.add(i) = 0;
    }
    0
}

#[no_mangle]
pub extern "C" fn _itoa_s(value: i32, buffer: *mut CHAR, size: SIZE_T, radix: i32) -> i32 {
    itoa_inner(value as i64, buffer as *mut u8, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _itow_s(value: i32, buffer: *mut WCHAR, size: SIZE_T, radix: i32) -> i32 {
    itow_inner(value as i64, buffer, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _ltoa_s(value: i32, buffer: *mut CHAR, size: SIZE_T, radix: i32) -> i32 {
    itoa_inner(value as i64, buffer as *mut u8, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _ltow_s(value: i32, buffer: *mut WCHAR, size: SIZE_T, radix: i32) -> i32 {
    itow_inner(value as i64, buffer, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _ultoa_s(value: u32, buffer: *mut CHAR, size: SIZE_T, radix: i32) -> i32 {
    itoa_inner(value as i64, buffer as *mut u8, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _ultow_s(value: u32, buffer: *mut WCHAR, size: SIZE_T, radix: i32) -> i32 {
    itow_inner(value as i64, buffer, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _i64toa_s(value: i64, buffer: *mut CHAR, size: SIZE_T, radix: i32) -> i32 {
    itoa_inner(value, buffer as *mut u8, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _i64tow_s(value: i64, buffer: *mut WCHAR, size: SIZE_T, radix: i32) -> i32 {
    itow_inner(value, buffer, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _ui64toa_s(value: u64, buffer: *mut CHAR, size: SIZE_T, radix: i32) -> i32 {
    itoa_inner(value as i64, buffer as *mut u8, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _ui64tow_s(value: u64, buffer: *mut WCHAR, size: SIZE_T, radix: i32) -> i32 {
    itow_inner(value as i64, buffer, size, radix as u32, false)
}

#[no_mangle]
pub extern "C" fn _itoa(value: i32, buffer: *mut CHAR, radix: i32) -> *mut CHAR {
    itoa_inner(value as i64, buffer as *mut u8, usize::MAX, radix as u32, false);
    buffer
}

#[no_mangle]
pub extern "C" fn _itow(value: i32, buffer: *mut WCHAR, radix: i32) -> *mut WCHAR {
    itow_inner(value as i64, buffer, usize::MAX, radix as u32, false);
    buffer
}

/// IPv4 dotted-decimal parse: "a.b.c.d" -> 4 bytes (network order).
fn parse_ipv4_w(s: *const u16) -> Option<[u8; 4]> {
    if s.is_null() {
        return None;
    }
    let mut out = [0u8; 4];
    let mut part = 0usize;
    let mut val: u32 = 0;
    let mut digits = 0usize;
    let mut i = 0usize;
    unsafe {
        loop {
            let c = *s.add(i);
            if c >= 0x30 && c <= 0x39 {
                val = val * 10 + (c - 0x30) as u32;
                if val > 255 {
                    return None;
                }
                digits += 1;
                i += 1;
            } else if c == 0x2E || c == 0 {
                if digits == 0 || part >= 4 {
                    return None;
                }
                out[part] = val as u8;
                part += 1;
                val = 0;
                digits = 0;
                i += 1;
                if c == 0 {
                    break;
                }
            } else {
                return None;
            }
        }
    }
    if part != 4 {
        return None;
    }
    Some(out)
}

fn parse_ipv4_a(s: *const u8) -> Option<[u8; 4]> {
    if s.is_null() {
        return None;
    }
    let mut out = [0u8; 4];
    let mut part = 0usize;
    let mut val: u32 = 0;
    let mut digits = 0usize;
    let mut i = 0usize;
    unsafe {
        loop {
            let c = *s.add(i);
            if c >= b'0' && c <= b'9' {
                val = val * 10 + (c - b'0') as u32;
                if val > 255 {
                    return None;
                }
                digits += 1;
                i += 1;
            } else if c == b'.' || c == 0 {
                if digits == 0 || part >= 4 {
                    return None;
                }
                out[part] = val as u8;
                part += 1;
                val = 0;
                digits = 0;
                i += 1;
                if c == 0 {
                    break;
                }
            } else {
                return None;
            }
        }
    }
    if part != 4 {
        return None;
    }
    Some(out)
}

#[no_mangle]
pub extern "C" fn RtlIpv4StringToAddressW(
    S: PCWSTR,
    Strict: BOOLEAN,
    Terminator: *mut PCWSTR,
    Addr: PVOID,
) -> NTSTATUS {
    let _ = Strict;
    let bytes = match parse_ipv4_w(S) {
        Some(b) => b,
        None => return 0xC000000Du32,
    };
    if !Addr.is_null() {
        unsafe {
            let dst = Addr as *mut u8;
            for i in 0..4 {
                *dst.add(i) = bytes[i];
            }
        }
    }
    if !Terminator.is_null() {
        unsafe {
            let mut i = 0usize;
            while *S.add(i) != 0 {
                i += 1;
            }
            *Terminator = S.add(i);
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlIpv4StringToAddressA(
    S: PCSTR,
    Strict: BOOLEAN,
    Terminator: *mut PCSTR,
    Addr: PVOID,
) -> NTSTATUS {
    let _ = Strict;
    let bytes = match parse_ipv4_a(S as *const u8) {
        Some(b) => b,
        None => return 0xC000000Du32,
    };
    if !Addr.is_null() {
        unsafe {
            let dst = Addr as *mut u8;
            for i in 0..4 {
                *dst.add(i) = bytes[i];
            }
        }
    }
    if !Terminator.is_null() {
        unsafe {
            let mut i = 0usize;
            while *S.add(i) != 0 {
                i += 1;
            }
            *Terminator = S.add(i);
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlIpv6StringToAddressW(
    S: PCWSTR,
    Terminator: *mut PCWSTR,
    Addr: PVOID,
) -> NTSTATUS {
    let _ = (S, Terminator, Addr);
    0xC000000Du32
}

#[no_mangle]
pub extern "C" fn RtlIpv6StringToAddressA(
    S: PCSTR,
    Terminator: *mut PCSTR,
    Addr: PVOID,
) -> NTSTATUS {
    let _ = (S, Terminator, Addr);
    0xC000000Du32
}

#[no_mangle]
pub extern "C" fn RtlIpv4AddressToStringW(
    Addr: PVOID,
    S: PWSTR,
    Size: *mut ULONG,
) -> NTSTATUS {
    if Addr.is_null() || S.is_null() || Size.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let a = Addr as *const u8;
        let b = [*a, *a.add(1), *a.add(2), *a.add(3)];
        let mut n = 0usize;
        for (idx, octet) in b.iter().enumerate() {
            if idx > 0 {
                *S.add(n) = 0x2E;
                n += 1;
            }
            let mut tmp = [0u16; 3];
            let mut t = 0usize;
            let mut v = *octet;
            if v == 0 {
                tmp[t] = 0x30;
                t += 1;
            } else {
                let mut rev = [0u16; 3];
                let mut r = 0usize;
                while v > 0 {
                    rev[r] = 0x30 + (v % 10) as u16;
                    r += 1;
                    v /= 10;
                }
                while r > 0 {
                    r -= 1;
                    tmp[t] = rev[r];
                    t += 1;
                }
            }
            for k in 0..t {
                *S.add(n) = tmp[k];
                n += 1;
            }
        }
        *S.add(n) = 0;
        *Size = (n + 1) as ULONG;
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlIpv4AddressToStringA(
    Addr: PVOID,
    S: PSTR,
    Size: *mut ULONG,
) -> NTSTATUS {
    if Addr.is_null() || S.is_null() || Size.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let a = Addr as *const u8;
        let b = [*a, *a.add(1), *a.add(2), *a.add(3)];
        let mut n = 0usize;
        for (idx, octet) in b.iter().enumerate() {
            if idx > 0 {
                *S.add(n) = b'.' as i8;
                n += 1;
            }
            let mut tmp = [0u8; 3];
            let mut t = 0usize;
            let mut v = *octet;
            if v == 0 {
                tmp[t] = b'0';
                t += 1;
            } else {
                let mut rev = [0u8; 3];
                let mut r = 0usize;
                while v > 0 {
                    rev[r] = b'0' + (v % 10);
                    r += 1;
                    v /= 10;
                }
                while r > 0 {
                    r -= 1;
                    tmp[t] = rev[r];
                    t += 1;
                }
            }
            for k in 0..t {
                *S.add(n) = tmp[k] as i8;
                n += 1;
            }
        }
        *S.add(n) = 0;
        *Size = (n + 1) as ULONG;
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlIpv6AddressToStringW(
    Addr: PVOID,
    S: PWSTR,
    Size: *mut ULONG,
) -> NTSTATUS {
    let _ = (Addr, S, Size);
    0xC000000Du32
}

#[no_mangle]
pub extern "C" fn RtlIpv6AddressToStringA(
    Addr: PVOID,
    S: PSTR,
    Size: *mut ULONG,
) -> NTSTATUS {
    let _ = (Addr, S, Size);
    0xC000000Du32
}

/// Integer <-> string conversions.
#[no_mangle]
pub extern "C" fn RtlIntegerToUnicodeString(
    Value: ULONG,
    Base: ULONG,
    String: *mut UNICODE_STRING,
) -> NTSTATUS {
    if String.is_null() || Base < 2 || Base > 36 {
        return 0xC000000Du32;
    }
    let digits: &[u16] = &[
        0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x41, 0x42, 0x43, 0x44,
        0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52,
        0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
    ];
    let mut tmp: [u16; 33] = [0; 33];
    let mut n = 0usize;
    let mut v = Value;
    if v == 0 {
        tmp[n] = 0x30;
        n += 1;
    } else {
        while v > 0 {
            tmp[n] = digits[(v % Base) as usize];
            n += 1;
            v /= Base;
        }
    }
    unsafe {
        let s = &*String;
        if s.Buffer.is_null() || (s.MaximumLength as usize) < (n * 2 + 2) {
            return 0xC0000023u32;
        }
        for k in 0..n {
            *s.Buffer.add(k) = tmp[n - 1 - k];
        }
        *s.Buffer.add(n) = 0;
        (*String).Length = (n * 2) as u16;
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlIntegerToChar(
    Value: ULONG,
    Base: ULONG,
    Length: ULONG,
    String: *mut CHAR,
) -> NTSTATUS {
    if String.is_null() || Base < 2 || Base > 36 {
        return 0xC000000Du32;
    }
    let digits: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut tmp: [u8; 33] = [0; 33];
    let mut n = 0usize;
    let mut v = Value;
    if v == 0 {
        tmp[n] = b'0';
        n += 1;
    } else {
        while v > 0 {
            tmp[n] = digits[(v % Base) as usize];
            n += 1;
            v /= Base;
        }
    }
    if (Length as usize) < n + 1 {
        return 0xC0000023u32;
    }
    unsafe {
        for k in 0..n {
            *String.add(k) = tmp[n - 1 - k] as i8;
        }
        *String.add(n) = 0;
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlLargeIntegerToChar(
    Value: *const i64,
    Base: ULONG,
    Length: ULONG,
    String: *mut CHAR,
) -> NTSTATUS {
    if Value.is_null() || String.is_null() || Base < 2 || Base > 36 {
        return 0xC000000Du32;
    }
    let v = unsafe { *Value };
    if v < 0 && Base == 10 {
        // Negative: emit '-' then the magnitude.
        let st = RtlIntegerToChar((-v) as ULONG, Base, Length, String);
        if st != 0 {
            return st;
        }
        unsafe {
            // Shift right by one and prepend '-'.
            let mut len = 0usize;
            while *String.add(len) != 0 {
                len += 1;
            }
            if (Length as usize) < len + 2 {
                return 0xC0000023u32;
            }
            for k in (0..len).rev() {
                *String.add(k + 1) = *String.add(k);
            }
            *String = b'-' as i8;
        }
        return 0;
    }
    RtlIntegerToChar(v as ULONG, Base, Length, String)
}

#[no_mangle]
pub extern "C" fn RtlCharToInteger(
    String: PCSTR,
    Base: ULONG,
    Value: *mut ULONG,
) -> NTSTATUS {
    if String.is_null() || Value.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let mut i = 0usize;
        let mut neg = false;
        if *String == b'-' as i8 {
            neg = true;
            i += 1;
        } else if *String == b'+' as i8 {
            i += 1;
        }
        let base = if Base == 0 { 10 } else { Base };
        if base < 2 || base > 36 {
            return 0xC000000Du32;
        }
        let mut v: u64 = 0;
        let mut any = false;
        loop {
            let c = *String.add(i);
            let d: u64 = if c >= b'0' as i8 && c <= b'9' as i8 {
                (c - b'0' as i8) as u64
            } else if c >= b'a' as i8 && c <= b'z' as i8 {
                (c - b'a' as i8 + 10) as u64
            } else if c >= b'A' as i8 && c <= b'Z' as i8 {
                (c - b'A' as i8 + 10) as u64
            } else {
                break;
            };
            if d >= base as u64 {
                break;
            }
            v = v * base as u64 + d;
            any = true;
            i += 1;
        }
        if !any {
            return 0xC000000Du32;
        }
        *Value = if neg { (-(v as i64)) as u32 } else { v as u32 };
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlUnicodeStringToInteger(
    String: *const UNICODE_STRING,
    Base: ULONG,
    Value: *mut ULONG,
) -> NTSTATUS {
    if String.is_null() || Value.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let s = &*String;
        if s.Buffer.is_null() || s.Length == 0 {
            return 0xC000000Du32;
        }
        let base = if Base == 0 { 10 } else { Base };
        if base < 2 || base > 36 {
            return 0xC000000Du32;
        }
        let nchars = (s.Length / 2) as usize;
        let mut i = 0usize;
        let mut neg = false;
        if nchars > 0 && *s.Buffer == 0x2D {
            neg = true;
            i += 1;
        } else if nchars > 0 && *s.Buffer == 0x2B {
            i += 1;
        }
        let mut v: u64 = 0;
        let mut any = false;
        while i < nchars {
            let c = *s.Buffer.add(i);
            let d: u64 = if c >= 0x30 && c <= 0x39 {
                (c - 0x30) as u64
            } else if c >= 0x61 && c <= 0x7A {
                (c - 0x61 + 10) as u64
            } else if c >= 0x41 && c <= 0x5A {
                (c - 0x41 + 10) as u64
            } else {
                break;
            };
            if d >= base as u64 {
                break;
            }
            v = v * base as u64 + d;
            any = true;
            i += 1;
        }
        if !any {
            return 0xC000000Du32;
        }
        *Value = if neg { (-(v as i64)) as u32 } else { v as u32 };
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlDllShutdownInProgress() -> BOOLEAN {
    0
}

#[no_mangle]
pub extern "C" fn RtlProcessShutdownInProgress() -> BOOLEAN {
    0
}

#[no_mangle]
pub extern "C" fn RtlGetCurrentThreadId() -> ULONG {
    1
}

#[no_mangle]
pub extern "C" fn RtlGetCurrentProcessId() -> ULONG {
    1
}

/// Security descriptors (minimal validation; no real ACLs in this slice).
#[no_mangle]
pub extern "C" fn RtlValidSecurityDescriptor(SecurityDescriptor: PVOID) -> BOOLEAN {
    if SecurityDescriptor.is_null() {
        return 0;
    }
    unsafe {
        // Revision must be 1.
        let rev = *(SecurityDescriptor as *const u8);
        if rev != 1 {
            return 0;
        }
        1
    }
}

#[no_mangle]
pub extern "C" fn RtlLengthSecurityDescriptor(SecurityDescriptor: PVOID) -> ULONG {
    if SecurityDescriptor.is_null() {
        return 0;
    }
    20
}

#[no_mangle]
pub extern "C" fn RtlGetSecurityDescriptorRMControl(
    SecurityDescriptor: PVOID,
    RMControl: *mut u8,
) -> NTSTATUS {
    let _ = SecurityDescriptor;
    if !RMControl.is_null() {
        unsafe {
            *RMControl = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlSetSecurityDescriptorRMControl(
    SecurityDescriptor: PVOID,
    RMControl: *mut u8,
) -> NTSTATUS {
    let _ = (SecurityDescriptor, RMControl);
    0
}

#[no_mangle]
pub extern "C" fn RtlGetDaclSecurityDescriptor(
    SecurityDescriptor: PVOID,
    DaclPresent: *mut BOOLEAN,
    Dacl: *mut PVOID,
    DaclDefaulted: *mut BOOLEAN,
) -> NTSTATUS {
    let _ = SecurityDescriptor;
    if !DaclPresent.is_null() {
        unsafe {
            *DaclPresent = 0;
        }
    }
    if !Dacl.is_null() {
        unsafe {
            *Dacl = core::ptr::null_mut();
        }
    }
    if !DaclDefaulted.is_null() {
        unsafe {
            *DaclDefaulted = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlSetDaclSecurityDescriptor(
    SecurityDescriptor: PVOID,
    DaclPresent: BOOLEAN,
    Dacl: PVOID,
    DaclDefaulted: BOOLEAN,
) -> NTSTATUS {
    let _ = (SecurityDescriptor, DaclPresent, Dacl, DaclDefaulted);
    0
}

#[no_mangle]
pub extern "C" fn RtlGetSaclSecurityDescriptor(
    SecurityDescriptor: PVOID,
    SaclPresent: *mut BOOLEAN,
    Sacl: *mut PVOID,
    SaclDefaulted: *mut BOOLEAN,
) -> NTSTATUS {
    let _ = SecurityDescriptor;
    if !SaclPresent.is_null() {
        unsafe {
            *SaclPresent = 0;
        }
    }
    if !Sacl.is_null() {
        unsafe {
            *Sacl = core::ptr::null_mut();
        }
    }
    if !SaclDefaulted.is_null() {
        unsafe {
            *SaclDefaulted = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlSetSaclSecurityDescriptor(
    SecurityDescriptor: PVOID,
    SaclPresent: BOOLEAN,
    Sacl: PVOID,
    SaclDefaulted: BOOLEAN,
) -> NTSTATUS {
    let _ = (SecurityDescriptor, SaclPresent, Sacl, SaclDefaulted);
    0
}

#[no_mangle]
pub extern "C" fn RtlGetOwnerSecurityDescriptor(
    SecurityDescriptor: PVOID,
    Owner: *mut PVOID,
    OwnerDefaulted: *mut BOOLEAN,
) -> NTSTATUS {
    let _ = SecurityDescriptor;
    if !Owner.is_null() {
        unsafe {
            *Owner = core::ptr::null_mut();
        }
    }
    if !OwnerDefaulted.is_null() {
        unsafe {
            *OwnerDefaulted = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlSetOwnerSecurityDescriptor(
    SecurityDescriptor: PVOID,
    Owner: PVOID,
    OwnerDefaulted: BOOLEAN,
) -> NTSTATUS {
    let _ = (SecurityDescriptor, Owner, OwnerDefaulted);
    0
}

#[no_mangle]
pub extern "C" fn RtlGetGroupSecurityDescriptor(
    SecurityDescriptor: PVOID,
    Group: *mut PVOID,
    GroupDefaulted: *mut BOOLEAN,
) -> NTSTATUS {
    let _ = SecurityDescriptor;
    if !Group.is_null() {
        unsafe {
            *Group = core::ptr::null_mut();
        }
    }
    if !GroupDefaulted.is_null() {
        unsafe {
            *GroupDefaulted = 0;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlSetGroupSecurityDescriptor(
    SecurityDescriptor: PVOID,
    Group: PVOID,
    GroupDefaulted: BOOLEAN,
) -> NTSTATUS {
    let _ = (SecurityDescriptor, Group, GroupDefaulted);
    0
}

#[no_mangle]
pub extern "C" fn RtlCreateSecurityDescriptor(
    SecurityDescriptor: PVOID,
    Revision: ULONG,
) -> NTSTATUS {
    if SecurityDescriptor.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let p = SecurityDescriptor as *mut u8;
        for i in 0..20 {
            *p.add(i) = 0;
        }
        *p = Revision as u8;
        0
    }
}

/// AppContainer (not an AppContainer process in this slice).
#[no_mangle]
pub extern "C" fn RtlGetAppContainerNamedObjectPath(
    Token: HANDLE,
    AppContainerSid: PVOID,
    ObjectPathLength: *mut ULONG,
    ObjectPath: PWSTR,
    ReturnLength: *mut ULONG,
) -> NTSTATUS {
    let _ = (Token, AppContainerSid, ObjectPathLength, ObjectPath, ReturnLength);
    0xC0000225u32
}

#[no_mangle]
pub extern "C" fn RtlGetAppContainerSidType(
    AppContainerSid: PVOID,
    AppContainerSidType: *mut ULONG,
) -> NTSTATUS {
    let _ = (AppContainerSid, AppContainerSidType);
    0xC0000225u32
}

#[no_mangle]
pub extern "C" fn RtlDeriveCapabilitySidsFromName(
    CapabilityName: *mut UNICODE_STRING,
    CapabilityGroupSid: *mut PVOID,
    CapabilitySid: *mut PVOID,
) -> NTSTATUS {
    let _ = (CapabilityName, CapabilityGroupSid, CapabilitySid);
    0xC0000225u32
}

/// Debug print (no debugger in this slice; swallow).
#[no_mangle]
pub unsafe extern "C" fn DbgPrint(Format: PCSTR, _: ...) -> NTSTATUS {
    let _ = Format;
    0
}

#[no_mangle]
pub unsafe extern "C" fn DbgPrintEx(
    ComponentId: ULONG,
    Level: ULONG,
    Format: PCSTR,
    _: ...
) -> NTSTATUS {
    let _ = (ComponentId, Level, Format);
    0
}

#[no_mangle]
pub extern "C" fn vDbgPrintEx(
    ComponentId: ULONG,
    Level: ULONG,
    Format: PCSTR,
    ap: PVOID,
) -> NTSTATUS {
    let _ = (ComponentId, Level, Format, ap);
    0
}

#[no_mangle]
pub extern "C" fn vDbgPrintExWithPrefix(
    Prefix: PCSTR,
    ComponentId: ULONG,
    Level: ULONG,
    Format: PCSTR,
    ap: PVOID,
) -> NTSTATUS {
    let _ = (Prefix, ComponentId, Level, Format, ap);
    0
}

#[no_mangle]
pub extern "C" fn DbgPrintReturnControlC() -> BOOLEAN {
    0
}

#[no_mangle]
pub extern "C" fn DbgPrompt(
    Prompt: PCSTR,
    Response: PSTR,
    MaximumResponseLength: ULONG,
) -> ULONG {
    let _ = (Prompt, Response, MaximumResponseLength);
    0
}

/// WNF (Windows Notification Facility) — no subscriptions in this slice.
#[no_mangle]
pub extern "C" fn RtlQueryWnfStateData(
    StateName: PVOID,
    TypeId: PVOID,
    ExplicitScope: PVOID,
    ChangeStamp: PVOID,
    Buffer: PVOID,
    BufferSize: *mut ULONG,
) -> NTSTATUS {
    let _ = (StateName, TypeId, ExplicitScope, ChangeStamp, Buffer, BufferSize);
    0xC0000225u32
}

#[no_mangle]
pub extern "C" fn RtlUpdateWnfStateData(
    StateName: PVOID,
    Buffer: PVOID,
    Length: ULONG,
    TypeId: PVOID,
    ExplicitScope: PVOID,
    MatchingChangeStamp: ULONG,
    CheckStamp: ULONG,
) -> NTSTATUS {
    let _ = (StateName, Buffer, Length, TypeId, ExplicitScope, MatchingChangeStamp, CheckStamp);
    0xC0000225u32
}

#[no_mangle]
pub extern "C" fn RtlPublishWnfStateData(
    StateName: PVOID,
    TypeId: PVOID,
    Buffer: PVOID,
    Length: ULONG,
) -> NTSTATUS {
    let _ = (StateName, TypeId, Buffer, Length);
    0xC0000225u32
}

/// Generic AVL table (empty-table semantics; no elements stored).
#[no_mangle]
pub extern "C" fn RtlInitializeGenericTableAvl(
    Table: PVOID,
    CompareRoutine: PVOID,
    AllocateRoutine: PVOID,
    FreeRoutine: PVOID,
    TableContext: PVOID,
) {
    if Table.is_null() {
        return;
    }
    unsafe {
        let p = Table as *mut u8;
        for i in 0..128 {
            *p.add(i) = 0;
        }
        // Store routines at the standard RTL_AVL_TABLE offsets.
        *(p.add(0x40) as *mut PVOID) = CompareRoutine;
        *(p.add(0x48) as *mut PVOID) = AllocateRoutine;
        *(p.add(0x50) as *mut PVOID) = FreeRoutine;
        *(p.add(0x58) as *mut PVOID) = TableContext;
    }
}

#[no_mangle]
pub extern "C" fn RtlInsertElementGenericTableAvl(
    Table: PVOID,
    Buffer: PVOID,
    BufferSize: ULONG,
    NewElement: *mut BOOLEAN,
) -> PVOID {
    let _ = (Table, Buffer, BufferSize);
    if !NewElement.is_null() {
        unsafe {
            *NewElement = 0;
        }
    }
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn RtlDeleteElementGenericTableAvl(
    Table: PVOID,
    Buffer: PVOID,
) -> BOOLEAN {
    let _ = (Table, Buffer);
    0
}

#[no_mangle]
pub extern "C" fn RtlLookupElementGenericTableAvl(
    Table: PVOID,
    Buffer: PVOID,
) -> PVOID {
    let _ = (Table, Buffer);
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn RtlEnumerateGenericTableAvl(
    Table: PVOID,
    Restart: BOOLEAN,
) -> PVOID {
    let _ = (Table, Restart);
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn RtlNumberGenericTableElementsAvl(Table: PVOID) -> ULONG {
    let _ = Table;
    0
}

#[no_mangle]
pub extern "C" fn RtlIsGenericTableEmptyAvl(Table: PVOID) -> BOOLEAN {
    let _ = Table;
    1
}

#[no_mangle]
pub extern "C" fn RtlGetElementGenericTableAvl(
    Table: PVOID,
    I: ULONG,
) -> PVOID {
    let _ = (Table, I);
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn RtlInitializeGenericTable(
    Table: PVOID,
    CompareRoutine: PVOID,
    AllocateRoutine: PVOID,
    FreeRoutine: PVOID,
    TableContext: PVOID,
) {
    RtlInitializeGenericTableAvl(Table, CompareRoutine, AllocateRoutine, FreeRoutine, TableContext)
}

#[no_mangle]
pub extern "C" fn RtlInsertElementGenericTable(
    Table: PVOID,
    Buffer: PVOID,
    BufferSize: ULONG,
    NewElement: *mut BOOLEAN,
) -> PVOID {
    RtlInsertElementGenericTableAvl(Table, Buffer, BufferSize, NewElement)
}

#[no_mangle]
pub extern "C" fn RtlDeleteElementGenericTable(
    Table: PVOID,
    Buffer: PVOID,
) -> BOOLEAN {
    RtlDeleteElementGenericTableAvl(Table, Buffer)
}

#[no_mangle]
pub extern "C" fn RtlLookupElementGenericTable(
    Table: PVOID,
    Buffer: PVOID,
) -> PVOID {
    RtlLookupElementGenericTableAvl(Table, Buffer)
}

#[no_mangle]
pub extern "C" fn RtlEnumerateGenericTable(
    Table: PVOID,
    Restart: BOOLEAN,
) -> PVOID {
    RtlEnumerateGenericTableAvl(Table, Restart)
}

#[no_mangle]
pub extern "C" fn RtlNumberGenericTableElements(Table: PVOID) -> ULONG {
    RtlNumberGenericTableElementsAvl(Table)
}

#[no_mangle]
pub extern "C" fn RtlIsGenericTableEmpty(Table: PVOID) -> BOOLEAN {
    RtlIsGenericTableEmptyAvl(Table)
}

#[no_mangle]
pub extern "C" fn RtlGetElementGenericTable(Table: PVOID, I: ULONG) -> PVOID {
    RtlGetElementGenericTableAvl(Table, I)
}

/// ALPC rundown (no ALPC ports in this slice; no-op).
#[no_mangle]
pub extern "C" fn AlpcRegisterCompletionList(
    Port: HANDLE,
    CompletionList: PVOID,
    CompletionListSize: ULONG,
    ConcurrencyCount: ULONG,
    CompletionPort: HANDLE,
    CompletionKey: ULONG_PTR,
) -> NTSTATUS {
    let _ = (Port, CompletionList, CompletionListSize, ConcurrencyCount, CompletionPort, CompletionKey);
    0
}

#[no_mangle]
pub extern "C" fn AlpcUnregisterCompletionList(
    Port: HANDLE,
    CompletionList: PVOID,
) -> NTSTATUS {
    let _ = (Port, CompletionList);
    0
}

#[no_mangle]
pub extern "C" fn AlpcGetOutstandingCompletionListMessageCount(
    Port: HANDLE,
    CompletionList: PVOID,
    MessageCount: *mut ULONG,
) -> NTSTATUS {
    if !MessageCount.is_null() {
        unsafe {
            *MessageCount = 0;
        }
    }
    let _ = (Port, CompletionList);
    0
}

#[no_mangle]
pub extern "C" fn AlpcGetMessageAttribute(
    PortMessage: PVOID,
    AttributeFlag: ULONG,
    Attribute: *mut PVOID,
    AttributeSize: *mut ULONG,
) -> NTSTATUS {
    let _ = (PortMessage, AttributeFlag, Attribute, AttributeSize);
    0xC0000225u32
}

#[no_mangle]
pub extern "C" fn AlpcRegisterCompletionListWorkerThread(
    Port: HANDLE,
    CompletionList: PVOID,
    CompletionListSize: ULONG,
    ConcurrencyCount: ULONG,
    CompletionPort: HANDLE,
    CompletionKey: ULONG_PTR,
    ThreadHandle: *mut HANDLE,
) -> NTSTATUS {
    let _ = (Port, CompletionList, CompletionListSize, ConcurrencyCount, CompletionPort, CompletionKey);
    if !ThreadHandle.is_null() {
        unsafe {
            *ThreadHandle = core::ptr::null_mut();
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn AlpcUnregisterCompletionListWorkerThread(
    Port: HANDLE,
    CompletionList: PVOID,
) -> NTSTATUS {
    let _ = (Port, CompletionList);
    0
}

#[no_mangle]
pub extern "C" fn AlpcGetMessageFromCompletionList(
    Port: HANDLE,
    CompletionList: PVOID,
    PortMessage: *mut PVOID,
) -> NTSTATUS {
    if !PortMessage.is_null() {
        unsafe {
            *PortMessage = core::ptr::null_mut();
        }
    }
    let _ = (Port, CompletionList);
    0xC0000225u32
}

#[no_mangle]
pub extern "C" fn AlpcGetCompletionListMessageCount(
    Port: HANDLE,
    CompletionList: PVOID,
    MessageCount: *mut ULONG,
) -> NTSTATUS {
    if !MessageCount.is_null() {
        unsafe {
            *MessageCount = 0;
        }
    }
    let _ = (Port, CompletionList);
    0
}

#[no_mangle]
pub extern "C" fn AlpcRundownCompletionList(Port: HANDLE) -> NTSTATUS {
    let _ = Port;
    0
}

#[no_mangle]
pub extern "C" fn AlpcInitializeCompletionList(
    Port: HANDLE,
    Size: ULONG,
    ConcurrencyCount: ULONG,
    CompletionList: PVOID,
) -> NTSTATUS {
    let _ = (Port, Size, ConcurrencyCount, CompletionList);
    0
}

#[no_mangle]
pub extern "C" fn AlpcFreeCompletionList(
    Port: HANDLE,
    CompletionList: PVOID,
) -> NTSTATUS {
    let _ = (Port, CompletionList);
    0
}

#[no_mangle]
pub extern "C" fn AlpcGetCompletionList(
    Port: HANDLE,
    CompletionList: *mut PVOID,
) -> NTSTATUS {
    if !CompletionList.is_null() {
        unsafe {
            *CompletionList = core::ptr::null_mut();
        }
    }
    0xC0000225u32
}

/// ERESOURCE (executive resource): word 0 is an exclusive spinlock
/// (0 free, 1 held). Shared acquires take the same lock (conservative).
#[no_mangle]
pub extern "C" fn RtlInitializeResource(Resource: PVOID) -> NTSTATUS {
    if Resource.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let p = Resource as *mut u8;
        for i in 0..0x68 {
            *p.add(i) = 0;
        }
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlDeleteResource(Resource: PVOID) -> NTSTATUS {
    if Resource.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let p = Resource as *mut u8;
        for i in 0..0x68 {
            *p.add(i) = 0;
        }
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlAcquireResourceShared(
    Resource: PVOID,
    Wait: BOOLEAN,
) -> BOOLEAN {
    let _ = Wait;
    if Resource.is_null() {
        return 0;
    }
    unsafe {
        let lock = Resource as *mut core::sync::atomic::AtomicU64;
        loop {
            if (*lock).compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                return 1;
            }
            core::hint::spin_loop();
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlAcquireResourceExclusive(
    Resource: PVOID,
    Wait: BOOLEAN,
) -> BOOLEAN {
    RtlAcquireResourceShared(Resource, Wait)
}

#[no_mangle]
pub extern "C" fn RtlReleaseResource(Resource: PVOID) {
    if Resource.is_null() {
        return;
    }
    unsafe {
        let lock = Resource as *mut core::sync::atomic::AtomicU64;
        (*lock).store(0, Ordering::Release);
    }
}

#[no_mangle]
pub extern "C" fn RtlConvertSharedToExclusive(Resource: PVOID) -> BOOLEAN {
    if Resource.is_null() {
        return 0;
    }
    1
}

#[no_mangle]
pub extern "C" fn RtlConvertExclusiveToShared(Resource: PVOID) {
    let _ = Resource;
}

#[no_mangle]
pub extern "C" fn RtlGetOwnerResource(Resource: PVOID) -> ULONG {
    let _ = Resource;
    0
}

/// Work-on-behalf ticket (activity tracking; no-op in this slice).
#[no_mangle]
pub extern "C" fn RtlClearThreadWorkOnBehalfTicket() {
}

#[no_mangle]
pub extern "C" fn RtlSetThreadWorkOnBehalfTicket(
    WorkOnBehalfTicket: PVOID,
) -> NTSTATUS {
    let _ = WorkOnBehalfTicket;
    0
}

#[no_mangle]
pub extern "C" fn RtlGetThreadWorkOnBehalfTicket(
    WorkOnBehalfTicket: *mut PVOID,
) -> NTSTATUS {
    if !WorkOnBehalfTicket.is_null() {
        unsafe {
            *WorkOnBehalfTicket = core::ptr::null_mut();
        }
    }
    0
}

/// SRWLOCK (0 free, 1 exclusive, even >=2 readers; same as kernelbase).
#[no_mangle]
pub extern "C" fn RtlInitializeSRWLock(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    unsafe {
        *(SRWLock as *mut u64) = 0;
    }
}

#[no_mangle]
pub extern "C" fn RtlAcquireSRWLockExclusive(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    unsafe {
        let lock = SRWLock as *mut core::sync::atomic::AtomicU64;
        loop {
            if (*lock).compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                return;
            }
            core::hint::spin_loop();
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlAcquireSRWLockShared(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    unsafe {
        let lock = SRWLock as *mut core::sync::atomic::AtomicU64;
        loop {
            let cur = (*lock).load(Ordering::Acquire);
            if cur != 1 && cur % 2 == 0 {
                if (*lock).compare_exchange(cur, cur + 2, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                    return;
                }
            }
            core::hint::spin_loop();
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlReleaseSRWLockExclusive(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    unsafe {
        let lock = SRWLock as *mut core::sync::atomic::AtomicU64;
        (*lock).store(0, Ordering::Release);
    }
}

#[no_mangle]
pub extern "C" fn RtlReleaseSRWLockShared(SRWLock: PVOID) {
    if SRWLock.is_null() {
        return;
    }
    unsafe {
        let lock = SRWLock as *mut core::sync::atomic::AtomicU64;
        (*lock).fetch_sub(2, Ordering::Release);
    }
}

#[no_mangle]
pub extern "C" fn RtlTryAcquireSRWLockExclusive(SRWLock: PVOID) -> BOOLEAN {
    if SRWLock.is_null() {
        return 0;
    }
    unsafe {
        let lock = SRWLock as *mut core::sync::atomic::AtomicU64;
        if (*lock).compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            1
        } else {
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlTryAcquireSRWLockShared(SRWLock: PVOID) -> BOOLEAN {
    if SRWLock.is_null() {
        return 0;
    }
    unsafe {
        let lock = SRWLock as *mut core::sync::atomic::AtomicU64;
        let cur = (*lock).load(Ordering::Acquire);
        if cur != 1 && cur % 2 == 0 {
            if (*lock).compare_exchange(cur, cur + 2, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                return 1;
            }
        }
        0
    }
}

/// RTL_BITMAP (SizeOfBitMap ULONG at +0, Buffer PVOID at +8).
#[no_mangle]
pub extern "C" fn RtlInitializeBitMap(
    BitMapHeader: PVOID,
    BitMapBuffer: *mut ULONG,
    SizeOfBitMap: ULONG,
) {
    if BitMapHeader.is_null() {
        return;
    }
    unsafe {
        *(BitMapHeader as *mut ULONG) = SizeOfBitMap;
        *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG) = BitMapBuffer;
    }
}

#[no_mangle]
pub extern "C" fn RtlClearBits(
    BitMapHeader: PVOID,
    StartingIndex: ULONG,
    NumberToClear: ULONG,
) {
    if BitMapHeader.is_null() {
        return;
    }
    unsafe {
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return;
        }
        for i in 0..NumberToClear {
            let bit = StartingIndex + i;
            let word = buf.add((bit / 32) as usize);
            *word &= !(1u32 << (bit % 32));
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlSetBits(
    BitMapHeader: PVOID,
    StartingIndex: ULONG,
    NumberToSet: ULONG,
) {
    if BitMapHeader.is_null() {
        return;
    }
    unsafe {
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return;
        }
        for i in 0..NumberToSet {
            let bit = StartingIndex + i;
            let word = buf.add((bit / 32) as usize);
            *word |= 1u32 << (bit % 32);
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlFindClearBits(
    BitMapHeader: PVOID,
    NumberToFind: ULONG,
    HintIndex: ULONG,
) -> ULONG {
    if BitMapHeader.is_null() {
        return 0xFFFFFFFF;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0xFFFFFFFF;
        }
        let mut run = 0u32;
        let mut start = 0u32;
        for i in HintIndex..size {
            let word = *buf.add((i / 32) as usize);
            let bit = (word >> (i % 32)) & 1;
            if bit == 0 {
                if run == 0 {
                    start = i;
                }
                run += 1;
                if run >= NumberToFind {
                    return start;
                }
            } else {
                run = 0;
            }
        }
        0xFFFFFFFF
    }
}

#[no_mangle]
pub extern "C" fn RtlFindSetBits(
    BitMapHeader: PVOID,
    NumberToFind: ULONG,
    HintIndex: ULONG,
) -> ULONG {
    if BitMapHeader.is_null() {
        return 0xFFFFFFFF;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0xFFFFFFFF;
        }
        let mut run = 0u32;
        let mut start = 0u32;
        for i in HintIndex..size {
            let word = *buf.add((i / 32) as usize);
            let bit = (word >> (i % 32)) & 1;
            if bit == 1 {
                if run == 0 {
                    start = i;
                }
                run += 1;
                if run >= NumberToFind {
                    return start;
                }
            } else {
                run = 0;
            }
        }
        0xFFFFFFFF
    }
}

#[no_mangle]
pub extern "C" fn RtlNumberOfClearBits(BitMapHeader: PVOID) -> ULONG {
    if BitMapHeader.is_null() {
        return 0;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0;
        }
        let mut count = 0u32;
        for i in 0..size {
            let word = *buf.add((i / 32) as usize);
            if (word >> (i % 32)) & 1 == 0 {
                count += 1;
            }
        }
        count
    }
}

#[no_mangle]
pub extern "C" fn RtlNumberOfSetBits(BitMapHeader: PVOID) -> ULONG {
    if BitMapHeader.is_null() {
        return 0;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0;
        }
        let mut count = 0u32;
        for i in 0..size {
            let word = *buf.add((i / 32) as usize);
            if (word >> (i % 32)) & 1 == 1 {
                count += 1;
            }
        }
        count
    }
}

#[no_mangle]
pub extern "C" fn RtlAreBitsClear(
    BitMapHeader: PVOID,
    StartingIndex: ULONG,
    Length: ULONG,
) -> BOOLEAN {
    if BitMapHeader.is_null() {
        return 1;
    }
    unsafe {
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 1;
        }
        for i in 0..Length {
            let bit = StartingIndex + i;
            let word = *buf.add((bit / 32) as usize);
            if (word >> (bit % 32)) & 1 == 1 {
                return 0;
            }
        }
        1
    }
}

#[no_mangle]
pub extern "C" fn RtlClearAllBits(BitMapHeader: PVOID) {
    if BitMapHeader.is_null() {
        return;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return;
        }
        let words = (size + 31) / 32;
        for i in 0..words {
            *buf.add(i as usize) = 0;
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlSetAllBits(BitMapHeader: PVOID) {
    if BitMapHeader.is_null() {
        return;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return;
        }
        let words = (size + 31) / 32;
        for i in 0..words {
            *buf.add(i as usize) = 0xFFFFFFFF;
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlFindClearBitsAndSet(
    BitMapHeader: PVOID,
    NumberToFind: ULONG,
    HintIndex: ULONG,
) -> ULONG {
    let idx = RtlFindClearBits(BitMapHeader, NumberToFind, HintIndex);
    if idx != 0xFFFFFFFF {
        RtlSetBits(BitMapHeader, idx, NumberToFind);
    }
    idx
}

#[no_mangle]
pub extern "C" fn RtlFindSetBitsAndClear(
    BitMapHeader: PVOID,
    NumberToFind: ULONG,
    HintIndex: ULONG,
) -> ULONG {
    let idx = RtlFindSetBits(BitMapHeader, NumberToFind, HintIndex);
    if idx != 0xFFFFFFFF {
        RtlClearBits(BitMapHeader, idx, NumberToFind);
    }
    idx
}

#[no_mangle]
pub extern "C" fn RtlFindLongestRunClear(
    BitMapHeader: PVOID,
    StartingIndex: *mut ULONG,
) -> ULONG {
    if BitMapHeader.is_null() {
        return 0;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0;
        }
        let mut best = 0u32;
        let mut best_start = 0u32;
        let mut run = 0u32;
        let mut start = 0u32;
        for i in 0..size {
            let word = *buf.add((i / 32) as usize);
            if (word >> (i % 32)) & 1 == 0 {
                if run == 0 {
                    start = i;
                }
                run += 1;
                if run > best {
                    best = run;
                    best_start = start;
                }
            } else {
                run = 0;
            }
        }
        if !StartingIndex.is_null() {
            *StartingIndex = best_start;
        }
        best
    }
}

#[no_mangle]
pub extern "C" fn RtlFindLongestRunSet(
    BitMapHeader: PVOID,
    StartingIndex: *mut ULONG,
) -> ULONG {
    if BitMapHeader.is_null() {
        return 0;
    }
    unsafe {
        let size = *(BitMapHeader as *const ULONG);
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0;
        }
        let mut best = 0u32;
        let mut best_start = 0u32;
        let mut run = 0u32;
        let mut start = 0u32;
        for i in 0..size {
            let word = *buf.add((i / 32) as usize);
            if (word >> (i % 32)) & 1 == 1 {
                if run == 0 {
                    start = i;
                }
                run += 1;
                if run > best {
                    best = run;
                    best_start = start;
                }
            } else {
                run = 0;
            }
        }
        if !StartingIndex.is_null() {
            *StartingIndex = best_start;
        }
        best
    }
}

#[no_mangle]
pub extern "C" fn RtlAreBitsSet(
    BitMapHeader: PVOID,
    StartingIndex: ULONG,
    Length: ULONG,
) -> BOOLEAN {
    if BitMapHeader.is_null() {
        return 0;
    }
    unsafe {
        let buf = *((BitMapHeader as *mut u8).add(8) as *mut *mut ULONG);
        if buf.is_null() {
            return 0;
        }
        for i in 0..Length {
            let bit = StartingIndex + i;
            let word = *buf.add((bit / 32) as usize);
            if (word >> (bit % 32)) & 1 == 0 {
                return 0;
            }
        }
        1
    }
}

/// INIT_ONCE (RTL_RUN_ONCE): state in the low 2 bits of a ULONG_PTR.
/// 0 = not started, 1 = in progress, 2 = initialized. Simple single-thread
/// semantics: first caller runs the callback, others see initialized.
#[no_mangle]
pub extern "C" fn RtlRunOnceBeginInitialize(
    RunOnce: *mut ULONG_PTR,
    Flags: ULONG,
    Context: *mut PVOID,
) -> NTSTATUS {
    if RunOnce.is_null() {
        return 0xC000000Du32;
    }
    let _ = (Flags, Context);
    unsafe {
        let state = RunOnce as *mut core::sync::atomic::AtomicU64;
        let cur = (*state).load(Ordering::Acquire);
        if cur & 3 == 2 {
            // Already initialized.
            return 0xC000000Du32; // STATUS_PENDING? no: return STATUS_SUCCESS with Pending=FALSE
        }
        // Try to claim: set in-progress.
        match (*state).compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed) {
            Ok(_) => 0,
            Err(_) => 0xC000000Du32,
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlRunOnceComplete(
    RunOnce: *mut ULONG_PTR,
    Flags: ULONG,
    Context: PVOID,
) -> NTSTATUS {
    if RunOnce.is_null() {
        return 0xC000000Du32;
    }
    let _ = (Flags, Context);
    unsafe {
        let state = RunOnce as *mut core::sync::atomic::AtomicU64;
        (*state).store(2, Ordering::Release);
        0
    }
}

#[no_mangle]
pub extern "C" fn RtlRunOnceExecuteOnce(
    RunOnce: *mut ULONG_PTR,
    InitFn: PVOID,
    Parameter: PVOID,
    Context: *mut PVOID,
) -> NTSTATUS {
    if RunOnce.is_null() {
        return 0xC000000Du32;
    }
    unsafe {
        let state = RunOnce as *mut core::sync::atomic::AtomicU64;
        let cur = (*state).load(Ordering::Acquire);
        if cur & 3 == 2 {
            if !Context.is_null() {
                *Context = (cur & !3) as *mut core::ffi::c_void;
            }
            return 0;
        }
        // Claim and run.
        if (*state).compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            return 0xC000000Du32;
        }
        let mut result_ctx: PVOID = core::ptr::null_mut();
        let mut ok: BOOLEAN = 1;
        if !InitFn.is_null() {
            type InitFnTy = unsafe extern "C" fn(*mut ULONG_PTR, PVOID, *mut PVOID) -> BOOLEAN;
            let f: InitFnTy = core::mem::transmute(InitFn);
            ok = f(RunOnce, Parameter, &mut result_ctx);
        }
        if ok != 0 {
            let val = (result_ctx as u64) | 2;
            (*state).store(val, Ordering::Release);
            if !Context.is_null() {
                *Context = result_ctx;
            }
            0
        } else {
            (*state).store(0, Ordering::Release);
            0xC000000Du32
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlNtPathNameToDosPathName(
    Flags: ULONG,
    NtPathName: *const UNICODE_STRING,
    Disposition: *mut ULONG,
    DosPathName: *mut UNICODE_STRING,
    FilePart: *mut PWSTR,
) -> BOOLEAN {
    let _ = Flags;
    if NtPathName.is_null() || DosPathName.is_null() {
        return 0;
    }
    unsafe {
        let nt = &*NtPathName;
        if nt.Buffer.is_null() || nt.Length == 0 {
            return 0;
        }
        let nchars = (nt.Length / 2) as usize;
        let units = core::slice::from_raw_parts(nt.Buffer, nchars);
        // Strip the \??\ prefix (4 units) or \??\UNC\ (8 units -> \\).
        let (skip, unc): (usize, bool) = if nchars >= 8
            && units[0] == 0x5C && units[1] == 0x3F && units[2] == 0x3F && units[3] == 0x5C
            && units[4] == 0x55 && units[5] == 0x4E && units[6] == 0x43 && units[7] == 0x5C
        {
            (8, true)
        } else if nchars >= 4
            && units[0] == 0x5C && units[1] == 0x3F && units[2] == 0x3F && units[3] == 0x5C
        {
            (4, false)
        } else {
            (0, false)
        };
        let out_len = if unc { (nchars - skip) + 2 } else { nchars - skip };
        let bytes = (out_len + 1) * 2;
        let peb = NtCurrentPeb();
        let heap = if peb.is_null() {
            core::ptr::null_mut()
        } else {
            (*peb).ProcessHeap
        };
        let buf = RtlAllocateHeap(heap, 0, bytes) as *mut u16;
        if buf.is_null() {
            return 0;
        }
        let mut i = 0usize;
        if unc {
            *buf.add(0) = 0x5C;
            *buf.add(1) = 0x5C;
            i = 2;
        }
        for j in skip..nchars {
            *buf.add(i) = units[j];
            i += 1;
        }
        *buf.add(i) = 0;
        (*DosPathName).Buffer = buf;
        (*DosPathName).Length = (out_len * 2) as u16;
        (*DosPathName).MaximumLength = bytes as u16;
        if !Disposition.is_null() {
            *Disposition = 0;
        }
        if !FilePart.is_null() {
            let mut last = out_len;
            for k in 0..out_len {
                if *buf.add(k) == 0x5C {
                    last = k + 1;
                }
            }
            *FilePart = buf.add(last);
        }
        1
    }
}

#[no_mangle]
pub extern "C" fn RtlDosPathNameToNtPathName_U_WithStatus(
    DosPathName: PCWSTR,
    NtPathName: *mut UNICODE_STRING,
    FilePart: *mut PWSTR,
    RelativeName: PVOID,
) -> NTSTATUS {
    let ok = RtlDosPathNameToNtPathName_U(DosPathName, NtPathName, FilePart, RelativeName);
    if ok != 0 {
        0
    } else {
        0xC0000001u32
    }
}

#[no_mangle]
pub extern "C" fn RtlAllocateHeap(
    HeapHandle: HANDLE,
    Flags: ULONG,
    Size: SIZE_T,
) -> PVOID {
    if HeapHandle.is_null() {
        return core::ptr::null_mut();
    }
    let heap = HeapHandle as *mut Heap;
    heap_lock(heap);
    let need = align16(Size) + BLOCK_HDR;
    let mut result: *mut u8 = core::ptr::null_mut();
    unsafe {
        let mut r = (*heap).regions;
        while !r.is_null() && result.is_null() {
            result = alloc_from_region(r, need);
            r = (*r).next;
        }
        if result.is_null() {
            let grow = need.max(1024 * 1024);
            let nr = region_new(grow);
            if !nr.is_null() {
                (*nr).next = (*heap).regions;
                (*heap).regions = nr;
                result = alloc_from_region(nr, need);
            }
        }
    }
    heap_unlock(heap);
    if result.is_null() {
        return core::ptr::null_mut();
    }
    if (Flags & 0x8) != 0 {
        // HEAP_ZERO_MEMORY
        unsafe {
            core::ptr::write_bytes(result, 0, Size);
        }
    }
    result as PVOID
}

#[no_mangle]
pub extern "C" fn RtlFreeHeap(
    HeapHandle: HANDLE,
    Flags: ULONG,
    BaseAddress: PVOID,
) -> BOOLEAN {
    let _ = Flags;
    if HeapHandle.is_null() {
        return 0;
    }
    if BaseAddress.is_null() {
        return 1; // freeing NULL is success
    }
    let heap = HeapHandle as *mut Heap;
    let ptr = BaseAddress as *mut u8;
    heap_lock(heap);
    let mut ok = false;
    unsafe {
        let reg = region_of(heap, ptr);
        if !reg.is_null() {
            let reg_end = (*reg).base.add((*reg).size);
            let b = block_of(ptr);
            if (b as *mut u8) >= first_block(reg) as *mut u8
                && (b as *mut u8) < reg_end
                && (*b).free == 0
            {
                (*b).free = 1;
                // Coalesce with the next block (by address).
                // Guard: if b.size is 0 (corrupt header, e.g. zeroed by an
                // overflow) then next == b; do not merge a block with itself.
                if (*b).size != 0 {
                    let next = (b as *mut u8).add((*b).size) as *mut BlockHdr;
                    if (next as *mut u8) < reg_end && (*next).free == 1 {
                        free_list_remove(reg, next);
                        (*b).size += (*next).size;
                    }
                }
                // Coalesce with the previous block (scan from the start).
                // Guard: a corrupt zero-size block would make this scan loop
                // forever (cur never advances). Stop at the first such block
                // and coalesce with the last valid predecessor (or none).
                let mut cur = first_block(reg);
                let mut prev: *mut BlockHdr = core::ptr::null_mut();
                while (cur as *mut u8) < (b as *mut u8) {
                    if (*cur).size == 0 {
                        break;
                    }
                    prev = cur;
                    cur = (cur as *mut u8).add((*cur).size) as *mut BlockHdr;
                }
                if !prev.is_null() && (*prev).free == 1 {
                    free_list_remove(reg, prev);
                    (*prev).size += (*b).size;
                    free_list_insert(reg, prev);
                } else {
                    free_list_insert(reg, b);
                }
                ok = true;
            }
        }
    }
    heap_unlock(heap);
    ok as BOOLEAN
}

#[no_mangle]
pub extern "C" fn RtlReAllocateHeap(
    HeapHandle: HANDLE,
    Flags: ULONG,
    BaseAddress: PVOID,
    Size: SIZE_T,
) -> PVOID {
    if BaseAddress.is_null() {
        return RtlAllocateHeap(HeapHandle, Flags, Size);
    }
    if Size == 0 {
        RtlFreeHeap(HeapHandle, Flags, BaseAddress);
        return core::ptr::null_mut();
    }
    let old_size = RtlSizeHeap(HeapHandle, Flags, BaseAddress);
    let newp = RtlAllocateHeap(HeapHandle, Flags, Size);
    if newp.is_null() {
        return core::ptr::null_mut();
    }
    let copy = if old_size == usize::MAX { 0 } else { old_size.min(Size) };
    unsafe {
        core::ptr::copy_nonoverlapping(BaseAddress as *const u8, newp as *mut u8, copy);
    }
    RtlFreeHeap(HeapHandle, Flags, BaseAddress);
    newp
}

#[no_mangle]
pub extern "C" fn RtlSizeHeap(
    HeapHandle: HANDLE,
    Flags: ULONG,
    BaseAddress: PVOID,
) -> SIZE_T {
    let _ = Flags;
    if HeapHandle.is_null() || BaseAddress.is_null() {
        return usize::MAX;
    }
    let heap = HeapHandle as *mut Heap;
    let ptr = BaseAddress as *mut u8;
    heap_lock(heap);
    let mut sz = usize::MAX;
    unsafe {
        let reg = region_of(heap, ptr);
        if !reg.is_null() {
            let b = block_of(ptr);
            if (*b).free == 0 {
                sz = (*b).size - BLOCK_HDR;
            }
        }
    }
    heap_unlock(heap);
    sz
}

#[no_mangle]
pub extern "C" fn RtlDestroyHeap(HeapHandle: HANDLE) -> NTSTATUS {
    if HeapHandle.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let heap = HeapHandle as *mut Heap;
    unsafe {
        let mut r = (*heap).regions;
        while !r.is_null() {
            let next = (*r).next;
            let mut fsize: usize = 0;
            let mut base = (*r).base as PVOID;
            let _ = NtFreeVirtualMemory(
                -1isize as HANDLE,
                &mut base as *mut PVOID,
                &mut fsize as *mut usize,
                0x8000, // MEM_RELEASE
            );
            r = next;
        }
        let mut fsize: usize = 0;
        let mut base = heap as PVOID;
        let _ = NtFreeVirtualMemory(
            -1isize as HANDLE,
            &mut base as *mut PVOID,
            &mut fsize as *mut usize,
            0x8000,
        );
    }
    STATUS_SUCCESS
}

#[no_mangle]
pub extern "C" fn RtlValidateHeap(
    HeapHandle: HANDLE,
    Flags: ULONG,
    BaseAddress: PVOID,
) -> BOOLEAN {
    let _ = (HeapHandle, Flags, BaseAddress);
    1
}

// ---------------------------------------------------------------------------
// Rtl memory / string.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn RtlMoveMemory(
    Destination: PVOID,
    Source: *const c_void,
    Length: SIZE_T,
) {
    unsafe {
        core::ptr::copy(Source as *const u8, Destination as *mut u8, Length);
    }
}

#[no_mangle]
pub extern "C" fn RtlFillMemory(Destination: PVOID, Length: SIZE_T, Fill: u8) {
    unsafe {
        core::ptr::write_bytes(Destination as *mut u8, Fill, Length);
    }
}

#[no_mangle]
pub extern "C" fn RtlZeroMemory(Destination: PVOID, Length: SIZE_T) {
    unsafe {
        core::ptr::write_bytes(Destination as *mut u8, 0, Length);
    }
}

#[no_mangle]
pub extern "C" fn RtlCompareMemory(
    Source1: *const c_void,
    Source2: *const c_void,
    Length: SIZE_T,
) -> SIZE_T {
    unsafe {
        let a = Source1 as *const u8;
        let b = Source2 as *const u8;
        for i in 0..Length {
            if *a.add(i) != *b.add(i) {
                return i;
            }
        }
    }
    Length
}

#[no_mangle]
pub extern "C" fn RtlInitUnicodeString(
    DestinationString: *mut UNICODE_STRING,
    SourceString: PCWSTR,
) {
    unsafe {
        if DestinationString.is_null() {
            return;
        }
        if SourceString.is_null() {
            (*DestinationString).Length = 0;
            (*DestinationString).MaximumLength = 0;
            (*DestinationString).Buffer = core::ptr::null_mut();
            return;
        }
        let len = wide_len(SourceString);
        (*DestinationString).Length = (len * 2) as USHORT;
        (*DestinationString).MaximumLength = ((len + 1) * 2) as USHORT;
        (*DestinationString).Buffer = SourceString as PWSTR;
    }
}

#[no_mangle]
pub extern "C" fn RtlInitAnsiString(
    DestinationString: *mut ANSI_STRING,
    SourceString: PCSTR,
) {
    unsafe {
        if DestinationString.is_null() {
            return;
        }
        if SourceString.is_null() {
            (*DestinationString).Length = 0;
            (*DestinationString).MaximumLength = 0;
            (*DestinationString).Buffer = core::ptr::null_mut();
            return;
        }
        let mut len = 0usize;
        while *SourceString.add(len) != 0 {
            len += 1;
        }
        (*DestinationString).Length = len as USHORT;
        (*DestinationString).MaximumLength = (len + 1) as USHORT;
        (*DestinationString).Buffer = SourceString as PSTR;
    }
}

#[no_mangle]
pub extern "C" fn RtlCompareUnicodeString(
    String1: *const UNICODE_STRING,
    String2: *const UNICODE_STRING,
    CaseInSensitive: BOOLEAN,
) -> LONG {
    unsafe {
        let a_len = ((*String1).Length / 2) as usize;
        let b_len = ((*String2).Length / 2) as usize;
        let n = a_len.min(b_len);
        for i in 0..n {
            let mut x = *(*String1).Buffer.add(i);
            let mut y = *(*String2).Buffer.add(i);
            if CaseInSensitive != 0 {
                if (0x41..=0x5A).contains(&x) {
                    x += 32;
                }
                if (0x41..=0x5A).contains(&y) {
                    y += 32;
                }
            }
            if x != y {
                return x as LONG - y as LONG;
            }
        }
        a_len as LONG - b_len as LONG
    }
}

#[no_mangle]
pub extern "C" fn RtlEqualUnicodeString(
    String1: *const UNICODE_STRING,
    String2: *const UNICODE_STRING,
    CaseInSensitive: BOOLEAN,
) -> BOOLEAN {
    (RtlCompareUnicodeString(String1, String2, CaseInSensitive) == 0) as BOOLEAN
}

#[no_mangle]
pub extern "C" fn RtlCopyUnicodeString(
    DestinationString: *mut UNICODE_STRING,
    SourceString: *const UNICODE_STRING,
) -> NTSTATUS {
    unsafe {
        if DestinationString.is_null() || SourceString.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let copy =
            ((*SourceString).Length as usize).min((*DestinationString).MaximumLength as usize);
        core::ptr::copy_nonoverlapping(
            (*SourceString).Buffer,
            (*DestinationString).Buffer,
            copy / 2,
        );
        (*DestinationString).Length = copy as USHORT;
        STATUS_SUCCESS
    }
}

#[no_mangle]
pub extern "C" fn RtlFreeUnicodeString(UnicodeString: *mut UNICODE_STRING) {
    unsafe {
        if UnicodeString.is_null() {
            return;
        }
        if !(*UnicodeString).Buffer.is_null() {
            let peb = NtCurrentPeb();
            let heap = if peb.is_null() {
                core::ptr::null_mut()
            } else {
                (*peb).ProcessHeap
            };
            RtlFreeHeap(heap, 0, (*UnicodeString).Buffer as PVOID);
            (*UnicodeString).Buffer = core::ptr::null_mut();
            (*UnicodeString).Length = 0;
            (*UnicodeString).MaximumLength = 0;
        }
    }
}

// NLS: nanokrnl publishes the code-page tables into the PEB already
// (init_nls_tables); our stubs just report success. Full NLS table
// handling is a later slice.
#[no_mangle]
pub extern "C" fn RtlInitNlsTables(
    AnsiTable: PVOID,
    OemTable: PVOID,
    CaseTable: PVOID,
    TableInfo: PVOID,
) -> NTSTATUS {
    let _ = (AnsiTable, OemTable, CaseTable, TableInfo);
    STATUS_SUCCESS
}

#[no_mangle]
pub extern "C" fn RtlResetRtlTranslations(TableInfo: PVOID) -> NTSTATUS {
    let _ = TableInfo;
    STATUS_SUCCESS
}

#[no_mangle]
pub extern "C" fn RtlGetCurrentPeb() -> *mut PEB {
    NtCurrentPeb()
}

// ---------------------------------------------------------------------------
// Rtl critical sections. Single-threaded in slice 1: re-entry by the same
// thread is detected via RecursionCount (no owner-thread check yet).
// LockCount is manipulated as an AtomicI32 (it is the i32 at offset 8).
// ---------------------------------------------------------------------------

fn cs_lock_count(cs: *mut RTL_CRITICAL_SECTION) -> *const AtomicI32 {
    unsafe { (cs as *const u8).add(8) as *const AtomicI32 }
}

#[no_mangle]
pub extern "C" fn RtlInitializeCriticalSection(
    CriticalSection: *mut RTL_CRITICAL_SECTION,
) -> NTSTATUS {
    unsafe {
        if CriticalSection.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        (*CriticalSection).DebugInfo = core::ptr::null_mut();
        (*CriticalSection).LockCount = -1;
        (*CriticalSection).RecursionCount = 0;
        (*CriticalSection).OwningThread = core::ptr::null_mut();
        (*CriticalSection).LockSemaphore = core::ptr::null_mut();
        (*CriticalSection).SpinCount = 0;
    }
    STATUS_SUCCESS
}

#[no_mangle]
pub extern "C" fn RtlInitializeCriticalSectionAndSpinCount(
    CriticalSection: *mut RTL_CRITICAL_SECTION,
    SpinCount: ULONG,
) -> NTSTATUS {
    let st = RtlInitializeCriticalSection(CriticalSection);
    if st == STATUS_SUCCESS {
        unsafe {
            (*CriticalSection).SpinCount = SpinCount as ULONG_PTR;
        }
    }
    st
}

#[no_mangle]
pub extern "C" fn RtlEnterCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION) {
    unsafe {
        if CriticalSection.is_null() {
            return;
        }
        if (*CriticalSection).RecursionCount > 0 {
            // Already held (single-threaded slice 1) — re-enter.
            (*CriticalSection).RecursionCount += 1;
            return;
        }
        let lc = cs_lock_count(CriticalSection);
        loop {
            match (*lc).compare_exchange(-1, 0, Ordering::Acquire, Ordering::Relaxed) {
                Ok(_) => break,
                Err(_) => core::hint::spin_loop(),
            }
        }
        (*CriticalSection).RecursionCount = 1;
        (*CriticalSection).OwningThread = -1isize as HANDLE;
    }
}

#[no_mangle]
pub extern "C" fn RtlLeaveCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION) {
    unsafe {
        if CriticalSection.is_null() {
            return;
        }
        if (*CriticalSection).RecursionCount > 1 {
            (*CriticalSection).RecursionCount -= 1;
            return;
        }
        (*CriticalSection).RecursionCount = 0;
        (*CriticalSection).OwningThread = core::ptr::null_mut();
        let lc = cs_lock_count(CriticalSection);
        (*lc).store(-1, Ordering::Release);
    }
}

#[no_mangle]
pub extern "C" fn RtlTryEnterCriticalSection(
    CriticalSection: *mut RTL_CRITICAL_SECTION,
) -> BOOLEAN {
    unsafe {
        if CriticalSection.is_null() {
            return 0;
        }
        if (*CriticalSection).RecursionCount > 0 {
            (*CriticalSection).RecursionCount += 1;
            return 1;
        }
        let lc = cs_lock_count(CriticalSection);
        match (*lc).compare_exchange(-1, 0, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => {
                (*CriticalSection).RecursionCount = 1;
                (*CriticalSection).OwningThread = -1isize as HANDLE;
                1
            }
            Err(_) => 0,
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlDeleteCriticalSection(CriticalSection: *mut RTL_CRITICAL_SECTION) {
    let _ = CriticalSection;
}

#[no_mangle]
pub extern "C" fn RtlAcquirePebLock() {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return;
    }
    unsafe {
        let lock = (*peb).FastPebLock as *mut RTL_CRITICAL_SECTION;
        if !lock.is_null() {
            RtlEnterCriticalSection(lock);
        }
    }
}

#[no_mangle]
pub extern "C" fn RtlReleasePebLock() {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return;
    }
    unsafe {
        let lock = (*peb).FastPebLock as *mut RTL_CRITICAL_SECTION;
        if !lock.is_null() {
            RtlLeaveCriticalSection(lock);
        }
    }
}

// ---------------------------------------------------------------------------
// Ldr: GetProcedureAddress walks the PEB LDR list + parses the target
// module's export directory (same layout the Barrer loader reads).
// LoadDll returns an already-loaded module's base, or NULL (no new loads
// in slice 1 — the loader loads every DLL the app needs at startup).
// ---------------------------------------------------------------------------

/// Returns (export_dir_ptr, export_dir_rva, export_dir_size).
fn pe_export_dir(base: *mut u8) -> Option<(*mut u8, usize, usize)> {
    unsafe {
        if base.is_null() || *(base as *const u16) != 0x5A4D {
            return None;
        }
        let pe = *(base.add(0x3C) as *const u32) as usize;
        if *(base.add(pe) as *const u32) != 0x00004550 {
            return None;
        }
        let opt = base.add(pe + 24);
        if *(opt as *const u16) != 0x20B {
            return None; // not PE32+
        }
        let exp_rva = *(opt.add(112) as *const u32) as usize; // DataDirectory[0].RVA
        let exp_size = *(opt.add(116) as *const u32) as usize; // DataDirectory[0].Size
        if exp_rva == 0 {
            return None;
        }
        Some((base.add(exp_rva), exp_rva, exp_size))
    }
}

fn export_lookup(base: *mut u8, name: &[u8]) -> Option<u64> {
    unsafe {
        let (exp, exp_rva, exp_size) = pe_export_dir(base)?;
        let num_names = *(exp.add(24) as *const u32) as usize;
        let addr_names = *(exp.add(32) as *const u32) as usize;
        let addr_ord = *(exp.add(36) as *const u32) as usize;
        let addr_funcs = *(exp.add(28) as *const u32) as usize;
        for i in 0..num_names {
            let name_rva = *(base.add(addr_names + i * 4) as *const u32) as usize;
            let ename = base.add(name_rva);
            let mut j = 0usize;
            while j < name.len() && *ename.add(j) == name[j] {
                j += 1;
            }
            if j == name.len() && *ename.add(j) == 0 {
                let ord = *(base.add(addr_ord + i * 2) as *const u16) as usize;
                let func_rva = *(base.add(addr_funcs + ord * 4) as *const u32) as usize;
                // Forwarder: RVA inside the export directory itself.
                if func_rva >= exp_rva && func_rva < exp_rva + exp_size {
                    return None;
                }
                return Some(base as u64 + func_rva as u64);
            }
        }
        None
    }
}

#[no_mangle]
pub extern "C" fn LdrGetProcedureAddress(
    ModuleHandle: HANDLE,
    FunctionName: *const ANSI_STRING,
    Ordinal: WORD,
    FunctionAddress: *mut PVOID,
) -> NTSTATUS {
    unsafe {
        if FunctionAddress.is_null() || ModuleHandle.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let base = ModuleHandle as *mut u8;
        if Ordinal != 0 {
            let (exp, _, _) = match pe_export_dir(base) {
                Some(e) => e,
                None => return STATUS_PROCEDURE_NOT_FOUND,
            };
            let num_funcs = *(exp.add(20) as *const u32) as usize;
            let base_ord = *(exp.add(16) as *const u32) as usize;
            let addr_funcs = *(exp.add(28) as *const u32) as usize;
            let idx = Ordinal as usize - base_ord;
            if idx >= num_funcs {
                return STATUS_PROCEDURE_NOT_FOUND;
            }
            let func_rva = *(base.add(addr_funcs + idx * 4) as *const u32) as usize;
            *FunctionAddress = (base as u64 + func_rva as u64) as PVOID;
            return STATUS_SUCCESS;
        }
        if FunctionName.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let len = (*FunctionName).Length as usize;
        let name = core::slice::from_raw_parts((*FunctionName).Buffer as *const u8, len);
        match export_lookup(base, name) {
            Some(addr) => {
                *FunctionAddress = addr as PVOID;
                STATUS_SUCCESS
            }
            None => STATUS_PROCEDURE_NOT_FOUND,
        }
    }
}

#[no_mangle]
pub extern "C" fn LdrLoadDll(
    PathToFile: PWSTR,
    Flags: ULONG,
    ModuleFileName: *const UNICODE_STRING,
    ModuleHandle: *mut HANDLE,
) -> NTSTATUS {
    let _ = (PathToFile, Flags);
    unsafe {
        if ModuleFileName.is_null() || ModuleHandle.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let peb = NtCurrentPeb();
        if peb.is_null() || (*peb).Ldr.is_null() {
            return STATUS_DLL_NOT_FOUND;
        }
        let ldr = (*peb).Ldr;
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        let mlen = (*ModuleFileName).Length as usize / 2;
        let want = (*ModuleFileName).Buffer;
        while cur != head && !cur.is_null() {
            // InLoadOrderLinks is the first field of LDR_DATA_TABLE_ENTRY.
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            let name_len = (*entry).BaseDllName.Length as usize / 2;
            if name_len == mlen {
                let mut eq = true;
                for i in 0..mlen {
                    let mut a = *(*entry).BaseDllName.Buffer.add(i);
                    let mut b = *want.add(i);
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
                    *ModuleHandle = (*entry).DllBase;
                    return STATUS_SUCCESS;
                }
            }
            cur = (*cur).Flink;
        }
        STATUS_DLL_NOT_FOUND
    }
}

// ---------------------------------------------------------------------------
// Misc Rtl exports the CRT / kernelbase may call.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn RtlGetVersion(VersionInformation: PVOID) -> NTSTATUS {
    // RTL_OSVERSIONINFOEXW: dwOSVersionInfoSize(0), Major(4), Minor(8),
    // BuildNumber(12), PlatformId(16), CSDVersion(20, 128 WCHARs).
    unsafe {
        if VersionInformation.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        let p = VersionInformation as *mut u8;
        let size = *(p as *const u32);
        if size < 20 {
            return STATUS_INVALID_PARAMETER;
        }
        *(p.add(4) as *mut u32) = 10; // Major
        *(p.add(8) as *mut u32) = 0; // Minor
        *(p.add(12) as *mut u32) = 19045; // BuildNumber
        *(p.add(16) as *mut u32) = 2; // VER_PLATFORM_WIN32_NT
        if size >= 20 + 256 {
            core::ptr::write_bytes(p.add(20), 0, 256);
        }
    }
    STATUS_SUCCESS
}

#[no_mangle]
pub extern "C" fn RtlNtStatusToDosError(Status: NTSTATUS) -> ULONG {
    match Status {
        STATUS_SUCCESS => 0,
        STATUS_NO_MEMORY => 8,            // ERROR_NOT_ENOUGH_MEMORY
        STATUS_INVALID_PARAMETER => 87,   // ERROR_INVALID_PARAMETER
        STATUS_OBJECT_NAME_NOT_FOUND => 2, // ERROR_FILE_NOT_FOUND
        STATUS_ACCESS_DENIED => 5,        // ERROR_ACCESS_DENIED
        STATUS_DLL_NOT_FOUND => 126,      // ERROR_MOD_NOT_FOUND
        STATUS_PROCEDURE_NOT_FOUND => 127, // ERROR_PROC_NOT_FOUND
        STATUS_BUFFER_TOO_SMALL => 122,   // ERROR_INSUFFICIENT_BUFFER
        STATUS_INVALID_HANDLE => 6,       // ERROR_INVALID_HANDLE
        _ => 1,                           // ERROR_INVALID_FUNCTION
    }
}

#[no_mangle]
pub extern "C" fn RtlAddVectoredExceptionHandler(
    First: ULONG,
    Handler: PVOID,
) -> PVOID {
    let _ = (First, Handler);
    core::ptr::null_mut()
}

#[no_mangle]
pub extern "C" fn RtlRemoveVectoredExceptionHandler(Handler: PVOID) -> ULONG {
    let _ = Handler;
    0
}

// DllMain: returns TRUE. (nanokrnl skips ntdll's DllMain by name.)
#[no_mangle]
pub extern "C" fn DllMain(
    _hinst: HANDLE,
    _reason: ULONG,
    _reserved: PVOID,
) -> BOOL {
    TRUE
}
// ---- CRT string/memory exports (genuine user32/gdi32 import these) ----
// Real implementations; user32/gdi32 call these on string paths.

#[no_mangle]
pub extern "C" fn memcpy(dst: PVOID, src: *const c_void, n: SIZE_T) -> PVOID {
    // Volatile byte loop: core::ptr::copy_nonoverlapping lowers to a call
    // to memcpy itself (self-recursion -> jmp-self infinite loop).
    unsafe {
        let d = dst as *mut u8;
        let s = src as *const u8;
        for i in 0..n {
            core::ptr::write_volatile(d.add(i), core::ptr::read_volatile(s.add(i)));
        }
    }
    dst
}

#[no_mangle]
pub extern "C" fn memmove(dst: PVOID, src: *const c_void, n: SIZE_T) -> PVOID {
    // Volatile byte loop (overlap-safe): core::ptr::copy lowers to a call
    // to memmove itself (self-recursion -> jmp-self infinite loop).
    unsafe {
        let d = dst as *mut u8;
        let s = src as *const u8;
        if (d as usize) <= (s as usize) {
            for i in 0..n {
                core::ptr::write_volatile(d.add(i), core::ptr::read_volatile(s.add(i)));
            }
        } else {
            for i in (0..n).rev() {
                core::ptr::write_volatile(d.add(i), core::ptr::read_volatile(s.add(i)));
            }
        }
    }
    dst
}

#[no_mangle]
pub extern "C" fn memset(dst: PVOID, val: i32, n: SIZE_T) -> PVOID {
    // Volatile byte loop: core::ptr::write_bytes lowers to a call to
    // memset itself (self-recursion -> jmp-self infinite loop).
    unsafe {
        let d = dst as *mut u8;
        let v = val as u8;
        for i in 0..n {
            core::ptr::write_volatile(d.add(i), v);
        }
    }
    dst
}

#[no_mangle]
pub extern "C" fn memcmp(s1: *const c_void, s2: *const c_void, n: SIZE_T) -> i32 {
    unsafe {
        let a = s1 as *const u8;
        let b = s2 as *const u8;
        for i in 0..n {
            let x = *a.add(i);
            let y = *b.add(i);
            if x != y {
                return x as i32 - y as i32;
            }
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn memcpy_s(dst: PVOID, dst_size: SIZE_T, src: *const c_void, n: SIZE_T) -> i32 {
    if n > dst_size {
        return 22;
    }
    memcpy(dst, src, n);
    0
}

#[no_mangle]
pub extern "C" fn memmove_s(dst: PVOID, dst_size: SIZE_T, src: *const c_void, n: SIZE_T) -> i32 {
    if n > dst_size {
        return 22;
    }
    memmove(dst, src, n);
    0
}

#[no_mangle]
pub extern "C" fn toupper(c: i32) -> i32 {
    if (b'a' as i32) <= c && c <= (b'z' as i32) {
        c - 32
    } else {
        c
    }
}

#[no_mangle]
pub extern "C" fn isspace(c: i32) -> i32 {
    if c == 32 || (9 <= c && c <= 13) {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn iswspace(c: u16) -> i32 {
    if c == 32 || (9 <= c && c <= 13) {
        1
    } else {
        0
    }
}

fn wcs_len(s: PCWSTR) -> usize {
    if s.is_null() {
        return 0;
    }
    let mut n = 0usize;
    unsafe {
        while *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

fn towlower_w(c: u16) -> u16 {
    if (b'A' as u16) <= c && c <= (b'Z' as u16) {
        c + 32
    } else {
        c
    }
}

#[no_mangle]
pub extern "C" fn wcscmp(s1: PCWSTR, s2: PCWSTR) -> i32 {
    if s1.is_null() || s2.is_null() {
        return 0;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let a = *s1.add(i);
            let b = *s2.add(i);
            if a != b {
                return a as i32 - b as i32;
            }
            if a == 0 {
                return 0;
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn wcsncmp(s1: PCWSTR, s2: PCWSTR, n: SIZE_T) -> i32 {
    if s1.is_null() || s2.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..n {
            let a = *s1.add(i);
            let b = *s2.add(i);
            if a != b {
                return a as i32 - b as i32;
            }
            if a == 0 {
                return 0;
            }
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn _wcsicmp(s1: PCWSTR, s2: PCWSTR) -> i32 {
    if s1.is_null() || s2.is_null() {
        return 0;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let a = towlower_w(*s1.add(i));
            let b = towlower_w(*s2.add(i));
            if a != b {
                return a as i32 - b as i32;
            }
            if a == 0 {
                return 0;
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn _wcsnicmp(s1: PCWSTR, s2: PCWSTR, n: SIZE_T) -> i32 {
    if s1.is_null() || s2.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..n {
            let a = towlower_w(*s1.add(i));
            let b = towlower_w(*s2.add(i));
            if a != b {
                return a as i32 - b as i32;
            }
            if a == 0 {
                return 0;
            }
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn _stricmp(s1: PCSTR, s2: PCSTR) -> i32 {
    if s1.is_null() || s2.is_null() {
        return 0;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let a = (*s1.add(i) as u8).to_ascii_lowercase();
            let b = (*s2.add(i) as u8).to_ascii_lowercase();
            if a != b {
                return a as i32 - b as i32;
            }
            if a == 0 {
                return 0;
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn _wtoi(s: PCWSTR) -> i32 {
    if s.is_null() {
        return 0;
    }
    let mut v: i32 = 0;
    let mut neg = false;
    let mut i = 0usize;
    unsafe {
        let mut c = *s.add(i);
        if c == b'-' as u16 {
            neg = true;
            i += 1;
            c = *s.add(i);
        } else if c == b'+' as u16 {
            i += 1;
            c = *s.add(i);
        }
        while (b'0' as u16) <= c && c <= (b'9' as u16) {
            v = v.saturating_mul(10).saturating_add((c - b'0' as u16) as i32);
            i += 1;
            c = *s.add(i);
        }
    }
    if neg {
        -v
    } else {
        v
    }
}

#[no_mangle]
pub extern "C" fn wcsncpy_s(dst: PWSTR, dst_size: SIZE_T, src: PCWSTR, n: SIZE_T) -> i32 {
    if dst.is_null() || src.is_null() || dst_size == 0 {
        return 22;
    }
    let slen = wcs_len(src);
    let copy = core::cmp::min(slen, core::cmp::min(n, dst_size - 1));
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst, copy);
        *dst.add(copy) = 0;
    }
    0
}

#[no_mangle]
pub extern "C" fn wcscpy_s(dst: PWSTR, dst_size: SIZE_T, src: PCWSTR) -> i32 {
    if dst.is_null() || src.is_null() || dst_size == 0 {
        return 22;
    }
    let slen = wcs_len(src);
    if slen + 1 > dst_size {
        return 34;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst, slen + 1);
    }
    0
}

#[no_mangle]
pub extern "C" fn wcsncat_s(dst: PWSTR, dst_size: SIZE_T, src: PCWSTR, n: SIZE_T) -> i32 {
    if dst.is_null() || src.is_null() || dst_size == 0 {
        return 22;
    }
    let dlen = wcs_len(dst);
    if dlen >= dst_size {
        return 22;
    }
    let slen = wcs_len(src);
    let copy = core::cmp::min(slen, core::cmp::min(n, dst_size - 1 - dlen));
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst.add(dlen), copy);
        *dst.add(dlen + copy) = 0;
    }
    0
}

#[no_mangle]
pub extern "C" fn wcscat_s(dst: PWSTR, dst_size: SIZE_T, src: PCWSTR) -> i32 {
    if dst.is_null() || src.is_null() {
        return 22;
    }
    let dlen = wcs_len(dst);
    let slen = wcs_len(src);
    if dlen + slen + 1 > dst_size {
        return 34;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst.add(dlen), slen + 1);
    }
    0
}

#[no_mangle]
pub extern "C" fn wcsnlen(s: PCWSTR, max: SIZE_T) -> SIZE_T {
    if s.is_null() {
        return 0;
    }
    let mut n = 0usize;
    unsafe {
        while n < max && *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

#[no_mangle]
#[no_mangle]
pub extern "C" fn wcschr(s: PCWSTR, c: u16) -> PCWSTR {
    if s.is_null() {
        return core::ptr::null();
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let ch = *s.add(i);
            if ch == c {
                return s.add(i);
            }
            if ch == 0 {
                return core::ptr::null();
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn wcslen(s: PCWSTR) -> SIZE_T {
    if s.is_null() {
        return 0;
    }
    let mut n = 0usize;
    unsafe {
        while *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

#[no_mangle]
pub extern "C" fn wcscpy(dst: PWSTR, src: PCWSTR) -> PWSTR {
    if dst.is_null() || src.is_null() {
        return dst;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *src.add(i);
            *dst.add(i) = c;
            if c == 0 {
                break;
            }
            i += 1;
        }
    }
    dst
}

#[no_mangle]
pub extern "C" fn wcsncpy(dst: PWSTR, src: PCWSTR, n: SIZE_T) -> PWSTR {
    if dst.is_null() || src.is_null() {
        return dst;
    }
    unsafe {
        let mut i = 0usize;
        while i < n {
            let c = *src.add(i);
            *dst.add(i) = c;
            if c == 0 {
                break;
            }
            i += 1;
        }
        while i < n {
            *dst.add(i) = 0;
            i += 1;
        }
    }
    dst
}

#[no_mangle]
pub extern "C" fn wcscat(dst: PWSTR, src: PCWSTR) -> PWSTR {
    if dst.is_null() || src.is_null() {
        return dst;
    }
    unsafe {
        let mut d = 0usize;
        while *dst.add(d) != 0 {
            d += 1;
        }
        let mut i = 0usize;
        loop {
            let c = *src.add(i);
            *dst.add(d + i) = c;
            if c == 0 {
                break;
            }
            i += 1;
        }
    }
    dst
}

#[no_mangle]
pub extern "C" fn wcsncat(dst: PWSTR, src: PCWSTR, n: SIZE_T) -> PWSTR {
    if dst.is_null() || src.is_null() {
        return dst;
    }
    unsafe {
        let mut d = 0usize;
        while *dst.add(d) != 0 {
            d += 1;
        }
        let mut i = 0usize;
        while i < n {
            let c = *src.add(i);
            *dst.add(d + i) = c;
            if c == 0 {
                return dst;
            }
            i += 1;
        }
        *dst.add(d + i) = 0;
    }
    dst
}

#[no_mangle]
pub extern "C" fn wcsstr(haystack: PCWSTR, needle: PCWSTR) -> PCWSTR {
    if haystack.is_null() || needle.is_null() {
        return core::ptr::null();
    }
    unsafe {
        let nlen = wcslen(needle);
        if nlen == 0 {
            return haystack;
        }
        let mut i = 0usize;
        loop {
            if *haystack.add(i) == 0 {
                return core::ptr::null();
            }
            let mut j = 0usize;
            while j < nlen && *haystack.add(i + j) == *needle.add(j) {
                j += 1;
            }
            if j == nlen {
                return haystack.add(i);
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn wcspbrk(s: PCWSTR, accept: PCWSTR) -> PCWSTR {
    if s.is_null() || accept.is_null() {
        return core::ptr::null();
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 {
                return core::ptr::null();
            }
            if !wcschr(accept, c).is_null() {
                return s.add(i);
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn wcsspn(s: PCWSTR, accept: PCWSTR) -> SIZE_T {
    if s.is_null() || accept.is_null() {
        return 0;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 || wcschr(accept, c).is_null() {
                return i;
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn wcscspn(s: PCWSTR, reject: PCWSTR) -> SIZE_T {
    if s.is_null() || reject.is_null() {
        return 0;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 || !wcschr(reject, c).is_null() {
                return i;
            }
            i += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn _wcslwr(s: PWSTR) -> PWSTR {
    if s.is_null() {
        return s;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 {
                break;
            }
            if c >= 0x41 && c <= 0x5A {
                *s.add(i) = c + 0x20;
            }
            i += 1;
        }
    }
    s
}

#[no_mangle]
pub extern "C" fn _wcsupr(s: PWSTR) -> PWSTR {
    if s.is_null() {
        return s;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 {
                break;
            }
            if c >= 0x61 && c <= 0x7A {
                *s.add(i) = c - 0x20;
            }
            i += 1;
        }
    }
    s
}

#[no_mangle]
pub extern "C" fn _strlwr(s: PSTR) -> PSTR {
    if s.is_null() {
        return s;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 {
                break;
            }
            if c >= 0x41 && c <= 0x5A {
                *s.add(i) = c + 0x20;
            }
            i += 1;
        }
    }
    s
}

#[no_mangle]
pub extern "C" fn _strupr(s: PSTR) -> PSTR {
    if s.is_null() {
        return s;
    }
    unsafe {
        let mut i = 0usize;
        loop {
            let c = *s.add(i);
            if c == 0 {
                break;
            }
            if c >= 0x61 && c <= 0x7A {
                *s.add(i) = c - 0x20;
            }
            i += 1;
        }
    }
    s
}

#[no_mangle]
pub extern "C" fn _wcslwr_s(s: PWSTR, size: SIZE_T) -> i32 {
    let _ = size;
    if s.is_null() {
        return 22;
    }
    _wcslwr(s);
    0
}

#[no_mangle]
pub extern "C" fn _wcsupr_s(s: PWSTR, size: SIZE_T) -> i32 {
    let _ = size;
    if s.is_null() {
        return 22;
    }
    _wcsupr(s);
    0
}

#[no_mangle]
pub extern "C" fn wcsrchr(s: PCWSTR, c: u16) -> PCWSTR {
    if s.is_null() {
        return core::ptr::null();
    }
    let len = wcs_len(s);
    unsafe {
        let mut i = len;
        loop {
            if *s.add(i) == c {
                return s.add(i);
            }
            if i == 0 {
                break;
            }
            i -= 1;
        }
    }
    core::ptr::null()
}

#[no_mangle]
pub extern "C" fn wcstol(s: PCWSTR, end: *mut PWSTR, base: i32) -> i32 {
    if s.is_null() {
        return 0;
    }
    let mut v: i64 = 0;
    let mut neg = false;
    let mut i = 0usize;
    unsafe {
        let mut c = *s.add(i);
        if c == b'-' as u16 {
            neg = true;
            i += 1;
        } else if c == b'+' as u16 {
            i += 1;
        }
        let b = if base == 0 { 10 } else { base } as i64;
        loop {
            c = *s.add(i);
            let d = if (b'0' as u16) <= c && c <= (b'9' as u16) {
                (c - b'0' as u16) as i64
            } else if (b'a' as u16) <= c && c <= (b'z' as u16) {
                (c - b'a' as u16 + 10) as i64
            } else if (b'A' as u16) <= c && c <= (b'Z' as u16) {
                (c - b'A' as u16 + 10) as i64
            } else {
                break;
            };
            if d >= b {
                break;
            }
            v = v * b + d;
            i += 1;
        }
        if !end.is_null() {
            *end = s.add(i) as PWSTR;
        }
    }
    if neg {
        (-v) as i32
    } else {
        v as i32
    }
}

#[no_mangle]
pub extern "C" fn wcstoul(s: PCWSTR, end: *mut PWSTR, base: i32) -> u32 {
    wcstol(s, end, base) as u32
}

#[no_mangle]
pub extern "C" fn strcpy_s(dst: PSTR, dst_size: SIZE_T, src: PCSTR) -> i32 {
    if dst.is_null() || src.is_null() || dst_size == 0 {
        return 22;
    }
    unsafe {
        let mut n = 0usize;
        while *src.add(n) != 0 {
            n += 1;
        }
        if n + 1 > dst_size {
            return 34;
        }
        core::ptr::copy_nonoverlapping(src, dst, n + 1);
    }
    0
}

#[no_mangle]
pub extern "C" fn strncmp(s1: PCSTR, s2: PCSTR, n: SIZE_T) -> i32 {
    if s1.is_null() || s2.is_null() {
        return 0;
    }
    unsafe {
        for i in 0..n {
            let a = *s1.add(i) as u8;
            let b = *s2.add(i) as u8;
            if a != b {
                return a as i32 - b as i32;
            }
            if a == 0 {
                return 0;
            }
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn strnlen(s: PCSTR, max: SIZE_T) -> SIZE_T {
    if s.is_null() {
        return 0;
    }
    let mut n = 0usize;
    unsafe {
        while n < max && *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

#[no_mangle]
pub extern "C" fn strrchr(s: PCSTR, c: i32) -> PCSTR {
    if s.is_null() {
        return core::ptr::null();
    }
    let target = c as u8;
    unsafe {
        let mut n = 0usize;
        while *s.add(n) != 0 {
            n += 1;
        }
        let mut i = n;
        loop {
            if *s.add(i) as u8 == target {
                return s.add(i);
            }
            if i == 0 {
                break;
            }
            i -= 1;
        }
    }
    core::ptr::null()
}

// ANSI code page (data export, not a function). user32 reads it.
#[no_mangle]
pub static NlsAnsiCodePage: u16 = 1252;

// ---- Slice-1 completion: Rtl stubs so genuine ucrtbase.dll can load ----
// api-ms-win-core-rtlsupport-l1-1-0 maps to ntdll. ucrtbase needs these;
// they only need to RESOLVE (never called on our DLLs' code paths).
macro_rules! stub0 {
    ($($name:ident),* $(,)?) => {
        $(
            #[no_mangle]
            pub extern "C" fn $name() -> u64 { 0 }
        )*
    };
}


// ---- NtUser PFN table (win32u function pointers) ----
// Genuine ntdll keeps three tables of win32u NtUser* function pointers
// (M1: 24 ptrs, M2: 24 ptrs, M3: 11 ptrs) filled by RtlInitializeNtUserPfn
// from user32's tables, and returns three "retrieved" tables (T1/T2/T3)
// via RtlRetrieveNtUserPfn. The retrieved tables are the copied tables
// with a permutation: T1[1] and T1[5] both alias M1[4]; T2[1] and T2[5]
// both alias M2[4]; T3 is identity. user32 calls NtUser* through these.
// (Reversed from genuine Win10 19045 ntdll: RtlInitializeNtUserPfn
// 0x8c670, RtlRetrieveNtUserPfn 0x8c810, tables in .rdata/.mrdata.)
static mut NTUSER_M1: [usize; 24] = [0; 24];
static mut NTUSER_M2: [usize; 24] = [0; 24];
static mut NTUSER_M3: [usize; 11] = [0; 11];
static mut NTUSER_T1: [usize; 24] = [0; 24];
static mut NTUSER_T2: [usize; 24] = [0; 24];
static mut NTUSER_T3: [usize; 11] = [0; 11];
static mut NTUSER_PFN_INIT: u8 = 0;

#[no_mangle]
pub extern "C" fn RtlInitializeNtUserPfn(
    src1: *const c_void, len1: usize,
    src2: *const c_void, len2: usize,
    src3: *const c_void, len3: usize,
) -> i32 {
    const STATUS_INVALID_PARAMETER: i32 = 0xC000000Du32 as i32;
    unsafe {
        if NTUSER_PFN_INIT != 0 {
            return STATUS_INVALID_PARAMETER;
        }
        // Lengths must be 8-aligned and within table capacities.
        if (len1 & 7) != 0 || len1 > 0xC0 || (len2 & 7) != 0 || len2 > 0xC0
            || (len3 & 7) != 0 || len3 > 0x58
        {
            return STATUS_INVALID_PARAMETER;
        }
        let n1 = len1 / 8;
        let n2 = len2 / 8;
        let n3 = len3 / 8;
        let s1 = src1 as *const usize;
        let s2 = src2 as *const usize;
        let s3 = src3 as *const usize;
        for i in 0..n1 {
            NTUSER_M1[i] = core::ptr::read_volatile(s1.add(i));
        }
        for i in 0..n2 {
            NTUSER_M2[i] = core::ptr::read_volatile(s2.add(i));
        }
        for i in 0..n3 {
            NTUSER_M3[i] = core::ptr::read_volatile(s3.add(i));
        }
        // Build retrieved tables with the genuine permutation:
        // T1[1] and T1[5] alias M1[4]; T2[1] and T2[5] alias M2[4].
        for i in 0..24 {
            NTUSER_T1[i] = NTUSER_M1[i];
            NTUSER_T2[i] = NTUSER_M2[i];
        }
        NTUSER_T1[1] = NTUSER_M1[4];
        NTUSER_T1[5] = NTUSER_M1[4];
        NTUSER_T2[1] = NTUSER_M2[4];
        NTUSER_T2[5] = NTUSER_M2[4];
        for i in 0..11 {
            NTUSER_T3[i] = NTUSER_M3[i];
        }
        NTUSER_PFN_INIT = 1;
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlRetrieveNtUserPfn(
    out1: *mut *const c_void,
    out2: *mut *const c_void,
    out3: *mut *const c_void,
) -> i32 {
    const STATUS_INVALID_PARAMETER: i32 = 0xC000000Du32 as i32;
    unsafe {
        if NTUSER_PFN_INIT == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        if !out1.is_null() {
            *out1 = NTUSER_T1.as_ptr() as *const c_void;
        }
        if !out2.is_null() {
            *out2 = NTUSER_T2.as_ptr() as *const c_void;
        }
        if !out3.is_null() {
            *out3 = NTUSER_T3.as_ptr() as *const c_void;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn RtlResetNtUserPfn() -> i32 {
    const STATUS_INVALID_PARAMETER: i32 = 0xC000000Du32 as i32;
    unsafe {
        if NTUSER_PFN_INIT == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        for i in 0..24 {
            NTUSER_M1[i] = 0;
            NTUSER_M2[i] = 0;
            NTUSER_T1[i] = 0;
            NTUSER_T2[i] = 0;
        }
        for i in 0..11 {
            NTUSER_M3[i] = 0;
            NTUSER_T3[i] = 0;
        }
        NTUSER_PFN_INIT = 0;
    }
    0
}


// ---- CSRSS client connect (minimal) ----
// user32's DllMain calls CsrClientConnectToServer, which in genuine
// ntdll connects to CSRSS and fills a ConnectionInfo structure.
// user32 then copies 0x200 bytes from ConnectionInfo+8 into its
// global struct (user32 .data 0xb4070) and dereferences the first
// field as a pointer (test bit 2 of the byte there). Our stub0
// returned 0 without filling anything, so the copy was all zeros
// and user32 crashed on the NULL deref. There is no CSRSS here, so
// provide a minimal ConnectionInfo: ConnectionInfo+8 points at a
// readable zeroed buffer, so user32's flag test reads 0 and takes
// the skip path. Returns STATUS_SUCCESS (0).
static mut CSR_DUMMY_INFO: [u8; 0x100] = [0; 0x100];

#[no_mangle]
pub extern "C" fn CsrClientConnectToServer(
    _object_directory: *const u16,
    _server_id: u32,
    connection_info: *mut c_void,
    _connection_info_size: *mut u32,
    _server_to_server_call: *mut u8,
) -> i32 {
    unsafe {
        if !connection_info.is_null() {
            let base = connection_info as *mut usize;
            // ConnectionInfo+8 is the field user32 copies to its
            // global and dereferences; point it at readable memory.
            core::ptr::write_volatile(base.add(1), CSR_DUMMY_INFO.as_ptr() as usize);
            // ConnectionInfo+0: leave 0.
            core::ptr::write_volatile(base, 0usize);
        }
    }
    0
}


// ---- PE image helpers (real implementations) ----
// rpcrt4's DllMain calls RtlImageNtHeader(ImageBase) and dereferences
// [result+0x68]; the stub0 version returned NULL -> SIGSEGV.
// RtlImageNtHeader returns Base + e_lfanew (pointer to IMAGE_NT_HEADERS).
#[no_mangle]
pub extern "C" fn RtlImageNtHeader(base: *const c_void) -> *const c_void {
    if base.is_null() {
        return core::ptr::null();
    }
    unsafe {
        let b = base as *const u8;
        // DOS signature "MZ"
        if core::ptr::read_unaligned(b as *const u16) != 0x5A4D {
            return core::ptr::null();
        }
        let e_lfanew = core::ptr::read_unaligned(b.add(0x3C) as *const i32);
        if e_lfanew < 0 || e_lfanew as usize > 0x1000000 {
            return core::ptr::null();
        }
        let nt = b.add(e_lfanew as usize);
        // NT signature "PE\0\0"
        if core::ptr::read_unaligned(nt as *const u32) != 0x00004550 {
            return core::ptr::null();
        }
        nt as *const c_void
    }
}

// ---- OnInitializationOfSingleThreadedApartment (real implementation) ----
// combase delay-imports this from ext-ms-win-com-apartmentrestriction-
// l1-1-0 (same descriptor as IsProcessRestrictedToSingleApartment).
// Called when a single-threaded COM apartment initializes. Returns
// S_OK (0); there is no STA setup to do in RustyTree.
#[no_mangle]
pub extern "C" fn OnInitializationOfSingleThreadedApartment() -> i32 {
    0
}

// ---- COM apartment shims (real implementations) ----
// Notepad's WinMain calls CoInitializeEx(NULL, COINIT_APARTMENTTHREADED)
// and exits if it returns a negative HRESULT. The genuine combase
// CoInitializeEx fails here (no COM apartment/registry in our env), so
// our ntdll provides minimal COM entry points; src/pe.rs maps the
// api-ms-win-core-com-l1-1-0 ApiSet to these.
#[no_mangle]
pub extern "C" fn CoInitializeEx(_pv_reserved: *mut core::ffi::c_void, _dw_co_init: u32) -> i32 {
    // S_OK. No apartment threading to set up; COM calls in our env are
    // satisfied by these shims, not by a real COM runtime.
    0
}

#[no_mangle]
pub extern "C" fn CoUninitialize() {}

#[no_mangle]
pub extern "C" fn CoCreateGuid(pguid: *mut u8) -> i32 {
    // Version-4 GUID from the same RDTSC/splitmix64 source as ProcessPrng.
    if pguid.is_null() {
        return -2147467261; // E_INVALIDARG
    }
    let mut buf = [0u8; 16];
    if ProcessPrng(buf.as_mut_ptr(), 16) == 0 {
        return -2147467259; // E_FAIL
    }
    // version 4 + RFC 4122 variant
    buf[6] = (buf[6] & 0x0f) | 0x40;
    buf[8] = (buf[8] & 0x3f) | 0x80;
    unsafe {
        core::ptr::copy_nonoverlapping(buf.as_ptr(), pguid, 16);
    }
    0
}

// ---- IsProcessRestrictedToSingleApartment (real implementation) ----
// combase delay-imports this from ext-ms-win-com-apartmentrestriction-
// l1-1-0. It reports whether the process is restricted to a single COM
// apartment (STA-only). RustyTree has no such restriction, so FALSE (0).
// Our ntdll provides it; src/pe.rs maps the ApiSet delay import here.
#[no_mangle]
pub extern "C" fn IsProcessRestrictedToSingleApartment() -> u8 {
    0
}

// ---- ProcessPrng (real implementation) ----
// rpcrt4 delay-imports ProcessPrng from bcryptPrimitives.dll, which is
// not loaded (its DllMain returns FALSE). ProcessPrng fills a buffer
// with random bytes -- same contract as RtlGenRandom. Our ntdll provides
// it; src/pe.rs maps bcryptPrimitives.dll!ProcessPrng here. Returns
// TRUE (1) on success.
// NOTE: no_std, and a raw Linux getrandom syscall would be trapped by
// SUD (blocked range) and rejected as an unknown SSN, so this is
// RDTSC-seeded splitmix64. Not a CSPRNG, but rpcrt4's callers here just
// need varied non-zero bytes (nonces/UUIDs during startup).
static PRNG_STATE: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0x2545F4914F6CDD1D);
#[no_mangle]
pub extern "C" fn ProcessPrng(pb_data: *mut u8, cb_data: usize) -> u8 {
    if pb_data.is_null() {
        return 0;
    }
    if cb_data == 0 {
        return 1;
    }
    let mut lo: u32;
    let mut hi: u32;
    unsafe {
        core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi,
            options(nomem, nostack, preserves_flags));
    }
    let t = ((hi as u64) << 32) | lo as u64;
    let ctr = PRNG_STATE.fetch_add(0x9E3779B97F4A7C15, core::sync::atomic::Ordering::Relaxed);
    let mut x = t ^ ctr ^ 0x2545F4914F6CDD1D;
    if x == 0 {
        x = 0x2545F4914F6CDD1D;
    }
    let buf = unsafe { core::slice::from_raw_parts_mut(pb_data, cb_data) };
    for chunk in buf.chunks_mut(8) {
        // splitmix64
        x = x.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        let bytes = z.to_le_bytes();
        let n = chunk.len();
        chunk.copy_from_slice(&bytes[..n]);
    }
    1
}

// ---- RtlPcToFileHeader (real implementation) ----
// _CxxThrowException calls RtlPcToFileHeader(pThrowInfo) to get the image
// base for a C++ exception's ExceptionInformation[3]. The stub0 version
// returned 0, so the exception_ptr copy in msvcrt resolved the ThrowInfo's
// 32-bit CatchableTypeArray RVA against a NULL base and faulted at
// msvcrt 0x14630 (std::bad_alloc thrown during msvcrt DllMain).
// Real behavior: if PcValue lies inside a loaded image, return its base
// and store it in *BaseOfImage; otherwise return NULL.
#[no_mangle]
pub extern "C" fn RtlPcToFileHeader(pc: PVOID, base_of_image: *mut PVOID) -> PVOID {
    unsafe {
        if pc.is_null() {
            return core::ptr::null_mut();
        }
        let peb = NtCurrentPeb();
        if peb.is_null() {
            return core::ptr::null_mut();
        }
        let ldr = (*peb).Ldr;
        if ldr.is_null() {
            return core::ptr::null_mut();
        }
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        let addr = pc as usize;
        while cur != head && !cur.is_null() {
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            let base = (*entry).DllBase as usize;
            let size = (*entry).SizeOfImage as usize;
            if base != 0 && size != 0 && addr >= base && addr < base + size {
                if !base_of_image.is_null() {
                    *base_of_image = base as PVOID;
                }
                return base as PVOID;
            }
            cur = (*cur).Flink;
        }
        core::ptr::null_mut()
    }
}

stub0!(
    RtlCaptureContext, RtlLookupFunctionEntry,
    RtlUnwind, RtlUnwindEx, RtlVirtualUnwind, RtlCaptureStackBackTrace,
    RtlSubscribeWnfStateChangeNotification,
    RtlUnsubscribeWnfStateChangeNotification,
    RtlActivateActivationContextUnsafeFast,
    RtlAllocateAndInitializeSid, RtlAnsiStringToUnicodeString,
    RtlCreateHashTable, RtlCreateUnicodeStringFromAsciiz,
    RtlDeactivateActivationContextUnsafeFast, RtlDeleteHashTable,
    RtlEndEnumerationHashTable, RtlEndStrongEnumerationHashTable,
    RtlEnumerateEntryHashTable, RtlFindActivationContextSectionString,
    RtlFreeSid, RtlGetActiveConsoleId, RtlGetIntegerAtom,
    RtlGetThreadLangIdByIndex, 
    RtlInitEnumerationHashTable, RtlInitStrongEnumerationHashTable,
    RtlInsertEntryHashTable,
    RtlIsThreadWithinLoaderCallout, RtlLookupEntryHashTable,
    RtlMultiByteToUnicodeN, RtlMultiByteToUnicodeSize,
    RtlOpenCurrentUser, RtlQueryElevationFlags,
    RtlQueryPackageClaims,
    TpAllocPool, TpReleasePool, TpAllocCleanupGroup,
    TpReleaseCleanupGroup, TpAllocWork, TpReleaseWork, TpPostWork,
    TpAllocTimer, TpReleaseTimer, TpSetTimer, TpAllocWait, TpReleaseWait,
    TpSetWait, TpAllocIoCompletion, TpReleaseIoCompletion, TpPostIoCompletion,
    TpSimpleTryPost, TpCallbackMayRunLong, TpCallbackSetEventOnCompletion,
    TpCallbackReleaseSemaphoreOnCompletion, TpCallbackReleaseMutexOnCompletion,
    TpCallbackLeaveCriticalSectionOnCompletion,
    TpCallbackUnloadDllOnCompletion, TpCallbackSendAlpcMessageOnCompletion,
    TpCallbackSendPendingAlpcMessage,
    TpCallbackFreeLibraryOnCompletion,
    TpAllocAlpcCompletion, TpReleaseAlpcCompletion, TpWaitForAlpcCompletion,
    TpDisassociateCallback, TpSetPoolMaxThreads, TpQueryPoolStackInformation,
    RtlRaiseException, RtlReleaseActivationContext,
    RtlRemoveEntryHashTable, 
    RtlRunDecodeUnicodeString, RtlRunEncodeUnicodeString,
    RtlSetLastWin32Error, RtlStronglyEnumerateEntryHashTable,
    RtlUnicodeToMultiByteN,
    RtlUnicodeToMultiByteSize,
    NtCallbackReturn, NtOpenDirectoryObject,
    NtPowerInformation,
    NtRaiseHardError,
    NtVdmControl,
    CsrAllocateCaptureBuffer, CsrAllocateMessagePointer,
    CsrClientCallServer, CsrFreeCaptureBuffer,
    LdrFlushAlternateResourceModules, LdrQueryImageFileExecutionOptions,
    VerSetConditionMask,
    __C_specific_handler, __chkstk, _vsnwprintf, sscanf_s, swprintf_s,
    qsort,
    EtwEventEnabled, EtwEventWrite, EtwEventWriteString, EtwEventRegister,
    EtwEventUnregister, EtwRegister, EtwUnregister, EtwEventWriteEx,
    EtwEventWriteFull, EtwEventWriteTransfer, EtwGetTraceEnableFlags,
    EtwGetTraceEnableLevel, EtwNotificationRegister, EtwNotificationUnregister,
    EtwCheckCoverage, EtwCreateTraceInstanceId, EtwDeliverDataBlock,
    EtwEnumerateProcessRegGuids, EtwEventActivityIdControl, EtwEventProviderEnabled,
    EtwEventSetInformation, EtwEventWriteEndScenario, EtwEventWriteNoRegistration,
    EtwEventWriteStartScenario, EtwGetTraceLoggerHandle, EtwLogTraceEvent,
    EtwProcessPrivateLoggerRequest, EtwRegisterSecurityProvider, EtwRegisterTraceGuidsA,
    EtwRegisterTraceGuidsW, EtwReplyNotification, EtwSendNotification, EtwSetMark,
    EtwTraceEventInstance, EtwTraceMessage, EtwTraceMessageVa, EtwUnregisterTraceGuids,
    EtwWriteUMSecurityEvent, EtwpCreateEtwThread, EtwpGetCpuSpeed,
    AlpcFreeCompletionListMessage, RtlAddAccessAllowedAce, RtlCheckForOrphanedCriticalSections,
    RtlCreateAcl, RtlDeleteSecurityObject, RtlDosPathNameToRelativeNtPathName_U_WithStatus,
    RtlFreeAnsiString, RtlGUIDFromString, RtlGetCurrentProcessorNumber, RtlGetLastNtStatus,
    RtlGetNtProductType, RtlNewSecurityObjectEx, RtlReleaseRelativeName, RtlReportException,
    RtlSetThreadSubProcessTag, RtlUnicodeStringToAnsiString, SbSelectProcedure,
    TpAllocAlpcCompletionEx, TpAlpcRegisterCompletionList, TpAlpcUnregisterCompletionList,
    TpCallbackIndependent, TpDisablePoolCallbackChecks, TpSetDefaultPoolStackInformation,
    TpSetPoolStackInformation, WinSqmIncrementDWORD, atoi, atol, strchr, wcstok_s,
    EvtIntReportEventAndSourceAsync, LdrDisableThreadCalloutsForDll, LdrGetDllHandle,
    LdrQueryModuleServiceTags, LdrResSearchResource, LdrStandardizeSystemPath, LdrUnloadDll,
    RtlAbsoluteToSelfRelativeSD, RtlAddAccessAllowedAceEx, RtlAddAccessAllowedObjectAce,
    RtlAddAccessDeniedAceEx, RtlAddAccessDeniedObjectAce, RtlAddAce, RtlAddAuditAccessAceEx,
    RtlAddAuditAccessObjectAce, RtlAddMandatoryAce, RtlAddSIDToBoundaryDescriptor,
    RtlAdjustPrivilege, RtlAllocateHandle, RtlAnsiCharToUnicodeChar, RtlAppendUnicodeStringToString,
    RtlAppendUnicodeToString, RtlApplicationVerifierStop, RtlCapabilityCheck,
    RtlCapabilityCheckForSingleSessionSku, RtlCheckTokenCapability, RtlCheckTokenMembership,
    RtlCheckTokenMembershipEx, RtlConvertSidToUnicodeString, RtlCopySecurityDescriptor,
    RtlCopyString, RtlCreateBoundaryDescriptor, RtlCreateQueryDebugBuffer, RtlCreateServiceSid,
    RtlCreateUnicodeString, RtlDecompressBufferEx, RtlDelete, RtlDeleteBoundaryDescriptor,
    RtlDeleteNoSplay, RtlDestroyHandleTable, RtlDestroyQueryDebugBuffer,
    RtlDetermineDosPathNameType_U, RtlDosPathNameToRelativeNtPathName_U, RtlDuplicateUnicodeString,
    RtlEnumerateGenericTableWithoutSplaying, RtlEqualPrefixSid, RtlExpandEnvironmentStrings_U,
    RtlFirstFreeAce, RtlFormatCurrentUserKeyPath, RtlFreeHandle, RtlGetAce,
    RtlGetCompressionWorkSpaceSize, RtlGetControlSecurityDescriptor, RtlGetCurrentServiceSessionId,
    RtlGetCurrentTransaction, RtlGetDeviceFamilyInfoEnum, RtlGetFullPathName_U,
    RtlGetNativeSystemInformation, RtlGetPersistedStateLocation, RtlGetThreadPreferredUILanguages,
    RtlImageDirectoryEntryToData, RtlImpersonateSelf, RtlInitAnsiStringEx, RtlInitString,
    RtlInitUnicodeStringEx, RtlInitializeConditionVariable, RtlInitializeCriticalSectionEx,
    RtlInitializeHandleTable, RtlInitializeSid, RtlInitializeSidEx, RtlInterlockedClearBitRun,
    RtlIsCriticalSectionLockedByThread, RtlIsMultiSessionSku, RtlIsStateSeparationEnabled,
    RtlIsTextUnicode, RtlIsValidIndexHandle, RtlLengthRequiredSid, RtlLoadString,
    RtlMakeSelfRelativeSD, RtlNtStatusToDosErrorNoTeb, RtlOemStringToUnicodeString,
    RtlPrefixUnicodeString, RtlQueryPackageIdentity, RtlQueryPerformanceCounter,
    RtlQueryPerformanceFrequency, RtlQueryProcessDebugInformation, RtlQueryRegistryValueWithFallback,
    RtlQueryRegistryValuesEx, RtlQueryTimeZoneInformation, RtlRealPredecessor, RtlRealSuccessor,
    RtlRunOnceInitialize, RtlSidDominates, RtlSleepConditionVariableCS, RtlSplay,
    RtlStringFromGUID, RtlSubAuthorityCountSid, RtlSubAuthoritySid, RtlTimeToSecondsSince1970,
    RtlUnhandledExceptionFilter, RtlUnsubscribeWnfNotificationWaitForCompletion, RtlUpcaseUnicodeChar,
    RtlValidAcl, RtlValidRelativeSecurityDescriptor, RtlWaitOnAddress, RtlWakeAddressAll,
    RtlWakeAddressSingle, RtlWakeAllConditionVariable, RtlWow64GetEquivalentMachineCHPE,
    RtlWow64IsWowGuestMachineSupported, RtlxAnsiStringToUnicodeSize, RtlxUnicodeStringToAnsiSize,
    CopyContext, GetEnabledXStateFeatures, GetXStateFeaturesMask, InitializeContext,
    InitializeContext2, LocateXStateFeature, SetXStateFeaturesMask, __dllonexit3,
    _initterm, _initterm_e, _onexit, _purecall,
    _ultow, _vsnwprintf_s, _wcstoi64, iswctype,
    NlsMbCodePageTag, RtlAcquirePrivilege, RtlAreLongPathsEnabled, RtlCmDecodeMemIoResource,
    RtlUpcaseUnicodeString, ShipAssert, TpWaitForWork,
    A_SHAFinal, A_SHAInit, A_SHAUpdate, AlpcInitializeMessageAttribute,
    LdrGetDllPath, MD5Final, MD5Init, MD5Update,
    RtlCmEncodeMemIoResource, RtlCompressBuffer, RtlComputeCrc32, RtlDisableThreadProfiling,
    RtlEnableThreadProfiling, RtlGetCurrentProcessorNumberEx, RtlGetSuiteMask, RtlHashUnicodeString,
    RtlIoDecodeMemIoResource, RtlIoEncodeMemIoResource, RtlIpv4AddressToStringExA, RtlIpv4AddressToStringExW,
    RtlIpv4StringToAddressExW, RtlIpv6AddressToStringExA, RtlIpv6AddressToStringExW, RtlIpv6StringToAddressExW,
    RtlLcidToLocaleName, RtlLookupElementGenericTableFullAvl, RtlQueryHeapInformation, RtlQueryPackageIdentityEx,
    RtlQueryTokenHostIdAsUlong64, RtlRbInsertNodeEx, RtlRbRemoveNode, RtlReadThreadProfilingData,
    RtlReleasePath, RtlReleasePrivilege, RtlSecondsSince1970ToTime, RtlSleepConditionVariableSRW,
    _errno, _local_unwind, _snwprintf_s, _snwscanf_s,
    _strnicmp, _vscwprintf, _vsnprintf, _vsnprintf_s,
    _wcstoui64, _wtoi64, qsort_s, strpbrk,
    strstr, swscanf_s, towlower,
    RtlGetNtSystemRoot, RtlWriteRegistryValue,
    RtlAddFunctionTable, RtlDeleteFunctionTable, RtlInstallFunctionTableCallback, RtlRestoreContext,
);
