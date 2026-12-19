/* hello.exe — freestanding Win32 console app, no imports.
 * Entry point makes raw NT syscalls (ntdll stub convention):
 *   NtWriteFile(1, 0, 0, 0, &iosb, msg, msglen, 0, 0)   ; fd 1 = stdout
 *   NtTerminateProcess(-1, 0)
 * Assembled + linked with MinGW. ImageBase 0x7f00_0000_0000.
 */
    .text
    .globl _start
_start:
    subq $80, %rsp
    /* NtWriteFile: RCX=arg1, RDX=arg2, R8=arg3, R9=arg4, stack args at [RSP+32] */
    leaq msg(%rip), %rax
    leaq iosb(%rip), %rcx
    movq %rcx, 40(%rsp)    /* arg5 IoStatusBlock */
    movq %rax, 48(%rsp)    /* arg6 Buffer */
    movq $msglen, 56(%rsp) /* arg7 Length */
    movq $0, 72(%rsp)      /* arg8 ByteOffset */
    movq $0, 64(%rsp)      /* arg9 Key */
    movq $1, %rcx          /* arg1 FileHandle (fd 1) */
    xorq %rdx, %rdx        /* arg2 Event */
    xorq %r8, %r8          /* arg3 ApcRoutine */
    xorq %r9, %r9          /* arg4 ApcContext */
    movq %rcx, %r10        /* NT ABI: arg1 -> R10 */
    movl $8, %eax          /* NtWriteFile = 0x08 */
    syscall
    addq $80, %rsp
    /* NtTerminateProcess(-1, 0) */
    movq $-1, %rcx
    xorq %rdx, %rdx
    movq %rcx, %r10
    movl $0x2c, %eax       /* NtTerminateProcess = 0x2C */
    syscall
    int3

    .section .rdata
msg:
    .ascii "Hello from nanokrnl!\n"
    .equ msglen, . - msg

    .section .data
    .balign 8
iosb:
    .quad 0
    .quad 0
