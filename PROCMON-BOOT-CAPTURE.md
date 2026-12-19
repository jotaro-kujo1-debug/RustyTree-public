# ProcMon Boot Capture — for the Norns (bare metal only, never a VM)

## Why bare metal
VM traces lie about hardware: the guest sees virtual devices and a virtual
CPU view (CPUID leaves get masked under Hyper-V, drivers are virtio, not the
real GPU/disk). Same syscall shape, wrong hardware-dependent values. The
Norns learn NT syscalls, so the traces must come from the real Win10 install.

## Capture (on bare-metal Win10)
1. Run ProcMon.exe as Administrator.
2. Options > Enable Boot Logging (leave thread profiling unchecked).
3. Restart the PC. ProcMon logs from early boot to C:\Windows\Procmon.pmb.
4. After logon, launch ProcMon again — it will prompt to save the boot log.
   Save as .PML (All events).
5. Copy the .PML to the ST500 drive: MikalsStorageHDD\norn-traces\
   (the Norns live on st500ml; their learning material lives there too).

## What it captures
File system, Registry, and process/thread activity from early boot —
boot-start drivers, autostart services, logon sequence, shell init.
Markers: Logonui.exe (logon dialog), Userinit.exe, Explorer.exe (shell).

## Norn side
src/norn_trace.rs holds the trace format, comparator, and Grendel record.
A status gap IS a Grendel; an invalid value IS a Grendel; a different-but-
valid value is NOT. Paired traces (same op on Win10 and RustyTree) are
compared; the diff is what the Norn learns from.

## RPC note
Some Win32 APIs go over RPC/ALPC (CSRSS, LSA, SCM). The client-side trace
shows the ALPC message; the server process makes the real syscall. ProcMon
captures all processes, so both sides are in the trace. At the NT syscall
level — where the Norns live — a call is a call.

## Gap (2026-12-01)
The ProcMon importer is NOT built yet. norn_trace.rs has the format,
comparator, and Grendel record, but nothing reads a .PML file. The importer
is the next piece before a captured trace can feed a Norn.
