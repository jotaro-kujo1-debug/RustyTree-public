RustyTree Guest Package v2
==========================

Drop-in pieces for a Windows VM you already have installed.
Plain version: this makes the Windows guest able to ask the Linux
host questions (registry, events, files, windows, create-process)
over a shared-memory ring, with the Linux host acting as its
LXCore. Nothing in here opens a network port. Nothing binds
0.0.0.0.

TWO DRIVERS - PICK ONE
----------------------
This zip has two drivers that do the same job two ways. Install
only ONE of them at a time. They share the same device name, so
installing both collides. The install scripts check and refuse.

1. RustyTreeLX.sys + install.cmd   (start here)
   The simple one. A legacy service driver. Loads anywhere,
   even with no ring device present (for example WinBoat).
   If there is no ring it honestly reports "no ring" instead
   of faking answers. This is the first-load test.

2. RustyTreeLXPnP.sys + RustyTreeLX.inf + install-pnp.cmd
   The proper one. A real Plug and Play driver for the pod's
   ivshmem device (PCI VEN_1AF4 DEV_1110). Shows in Device
   Manager under System devices. Asks Windows for MSI
   interrupts (2 vectors) so the host can ring the guest
   instead of the guest polling. Needs the pod device present
   to do anything; with no device it sits idle, which is
   expected, not a failure. Uninstall the legacy driver first.

FIRST-TEST WARNING
------------------
Neither driver has EVER been loaded in a Windows guest yet. Both
were built and their logic tested on Linux against the real host
seat. Loading one in your VM is the first real test. Take a
snapshot or backup of the VM disk first if you can. If Windows
blue-screens, boot Safe Mode and run uninstall.cmd (legacy) or
uninstall the device in Device Manager (PnP), or delete the .sys
from C:\Windows\System32\drivers\.

WHAT EACH FILE DOES
-------------------
RustyTreeLX.sys     Legacy wrapper driver. Creates
                    \Device\RustyTreeLX, scans PCI itself for the
                    ivshmem ring (1af4:1110), forwards dispatch
                    questions over the ring to the Linux seat.
RustyTreeLXPnP.sys  PnP wrapper driver. Same ring, same
                    questions, but Windows hands it the device
                    through Plug and Play and can give it MSI
                    interrupts for the doorbell.
RustyTreeLX.inf     PnP install file. Matches
                    PCI\VEN_1AF4&DEV_1110, System class, asks for
                    MSI with a 2-vector limit. No catalog file
                    ships (no signing cert), so test-signing mode
                    is the install path. That is honest, not
                    hidden.
lxstub.exe          User-mode test tool. Talks the same ring
                    protocol from a normal program. Needs a ring
                    file path as its first argument, so it is
                    mainly useful once the pod/seat side is up.
                    Run it with no arguments to see usage.
junctions.cmd       Points Documents/Desktop/Pictures/Music/
                    Videos/Downloads/Saved Games at the ONE real
                    profile on the Linux side, shared by the pod
                    as \\10.0.2.4\qemu. Nothing is deleted; real
                    folders in the way are renamed
                    *.pre-junction-<date>. Only works when the
                    pod share is up; refuses cleanly if not.
junctions-undo.cmd  Removes the junctions and puts the renamed
                    real folders back. Linux files untouched.
install.cmd         Legacy install, as Administrator: copies the
                    .sys into System32\drivers, creates the
                    RustyTreeLX kernel service (demand start, so
                    it does not auto-load at boot until you say
                    so), starts it, prints the service state.
                    Every failure is printed, nothing silent.
install-pnp.cmd     PnP install, as Administrator: refuses if the
                    legacy service still exists, then runs
                    pnputil /add-driver RustyTreeLX.inf /install
                    and prints the result and service state.
uninstall.cmd       Legacy removal, as Administrator: stops and
                    deletes the service, deletes the driver file.
                    For the PnP driver instead: Device Manager,
                    uninstall device, check "delete the driver".
SHA256SUMS          Checksums of every file above.

UNSIGNED DRIVERS: TEST-SIGNING / SECURE BOOT
--------------------------------------------
Both drivers are unsigned. Stock Windows will refuse to load
them unless test-signing mode is on in the VM. The reliable
route inside a VM you own:
  1. Open Command Prompt as Administrator in the guest.
  2. Run:  bcdedit /set testsigning on
  3. REBOOT the guest. Required; it does nothing until then.
  4. After reboot you will see a "Test Mode" watermark on the
     desktop. Expected and harmless in a VM.
  5. Then run install.cmd (or install-pnp.cmd) as Administrator.
To undo later:  bcdedit /set testsigning off   then reboot.
Secure Boot in the VM firmware can block test-signing; if the
bcdedit command errors, turn Secure Boot off in the VM settings
first. This is your VM on your machine; nothing here touches
activation or licensing.

INSTALL STEPS (LEGACY, FIRST TEST)
----------------------------------
1. Copy RustyTree-Guest.zip into the VM and extract it. Keep all
   files in one folder.
2. Test-signing on + reboot (above), if not done already.
3. Right-click install.cmd, "Run as administrator".
4. Read the output. Success looks like:
       STATE              : 4  RUNNING
   in the sc query output at the end.

INSTALL STEPS (PNP, POD DEVICE PRESENT)
---------------------------------------
1. Uninstall the legacy driver first (uninstall.cmd as admin),
   or install-pnp.cmd will refuse. That refusal is on purpose.
2. Test-signing on + reboot, if not done already.
3. Right-click install-pnp.cmd, "Run as administrator".
4. Success: Device Manager, System devices, "RustyTreeLX
   ivshmem LXCore wrapper", no yellow warning triangle.
   sc query RustyTreeLXPnP shows RUNNING when the pod device
   is present.

HOW TO CHECK IT YOURSELF
------------------------
  sc query RustyTreeLX       (legacy)
  sc query RustyTreeLXPnP    (PnP)
      STATE RUNNING = driver loaded. STOPPED or error 1060 =
      not loaded / not installed.
  Legacy driver will NOT show in Device Manager as a device;
  that is expected. PnP driver WILL, under System devices.
  Event Viewer, Windows Logs, System: look for Service Control
  Manager errors naming RustyTreeLX if a start fails.

WHAT SUCCESS DOES AND DOES NOT MEAN
-----------------------------------
RUNNING means a wrapper loaded in your guest for the first
time. It does not yet mean answers flow: that needs the ivshmem
ring device from the RustyTree pod plus the host seat running
on Linux. In WinBoat there is no ring device, so the legacy
install there proves load/unload only. The full path is proven
when the pod is up, the seat is running, and a guest question
comes back answered. Create-process over the ring is built on
the seat side (allowlist, real pid, default deny); guest-side
proof waits for this load test. Anything not implemented fails
closed with an honest error, never a faked success.

UNINSTALL
---------
Legacy: uninstall.cmd as Administrator, then sc query
RustyTreeLX should say the service does not exist.
PnP: Device Manager uninstall device (delete driver checked),
or pnputil /delete-driver <oemXX.inf> /uninstall.
Then bcdedit /set testsigning off and reboot if you want test
mode gone. Junctions undo separately with junctions-undo.cmd
(normal user, no admin needed).
