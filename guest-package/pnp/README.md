# RustyTreeLXPnP — PnP conversion of RustyTreeLX

Membrane honest: compile-checked with mingw, **never loaded in a
guest**, no MSI delivered, INF install not proven. Existing legacy
driver (`lx-direct/guest-stub/driver/lxdrv.c`) untouched.

## Why PnP

Legacy RustyTreeLX scans PCI by hand and cannot connect an MSI
interrupt: `IoConnectInterruptEx` message-based needs the PnP
PhysicalDeviceObject and PnP-assigned message resources. This
conversion is a WDM function driver:

- `DriverEntry` registers `AddDevice`; FDO attaches over the PDO.
- `IRP_MN_START_DEVICE`: forwards down, parses translated
  resources, maps BAR0 regs (256B) and BAR2 ring (>=69,632B, 1M
  in pod) by size, leaves MSI-X BAR to PnP, connects MSI-X ISR
  (2 vectors: 0 dispatch, 1 reverse) when message resources
  exist. Plain ivshmem assigns none: START still succeeds,
  polling runs, query reports `msi_connected=0`.
- `STOP` / `SURPRISE_REMOVAL` / `REMOVE`: disconnect MSI, unmap,
  delete `\\.\RustyTreeLX` symlink, detach/delete FDO on remove.
- IOCTLs identical to legacy (create/query/dispatch, lxdrv.h
  copy) plus `IOCTL_RT_LX_QUERY_PNP` 0x903: started,
  msi_connected, self/host peer id, BAR lengths, ISR counts.
- ISR counts + queues DPC + sets wake event. Interrupt is a
  hint, ring head/tail is truth, bounded polling fallback stays.
- Guest rings host via BAR0 doorbell `(peer<<16)|0`. Host peer
  id is the 2-peer heuristic (seat first = 0, guest = 1; flipped
  if IVPosition says guest is 0) until ring-header peer publish.

`lxdrv.h` / `lxring.h` here are byte copies of the legacy
driver headers so the package stands alone; test.sh verifies
they stay in sync.

## Install (guest, first test — snapshot first)

Unsigned driver. No catalog ships; test mode is the path.

1. Uninstall legacy RustyTreeLX first (`guest-package`
   uninstall.cmd) or the `\\.\RustyTreeLX` name collides.
   install-pnp.cmd checks and refuses if it still exists.
2. Admin prompt in guest: `bcdedit /set testsigning on`
   Reboot. Test Mode watermark expected. Secure Boot must be
   off in the pod firmware for test-signing to take effect.
3. Build host side: `bash build.sh` produces
   `RustyTreeLXPnP.sys` beside the INF.
4. Copy this folder into the guest, right-click
   `install-pnp.cmd`, Run as administrator. It runs
   `pnputil /add-driver RustyTreeLX.inf /install`.
5. Success shape: Device Manager → System devices →
   "RustyTreeLX ivshmem LXCore wrapper", no yellow bang;
   `sc query RustyTreeLXPnP` shows RUNNING when the pod
   ivshmem device is present. No device in pod = driver idle,
   that is expected, not failure.
6. Rollback: Device Manager uninstall device (check delete
   driver), or `pnputil /delete-driver <oemXX.inf> /uninstall`,
   then `bcdedit /set testsigning off` + reboot. Safe Mode if
   boot breaks.

## INF

Matches `PCI\VEN_1AF4&DEV_1110` (+REV_01), Class=System,
demand-start service `RustyTreeLXPnP`, MSI registry under
Interrupt Management: `MSISupported=1`, `MessageNumberLimit=2`.

## Blockers, named

- Never loaded; START resource order/size identification,
  MSI connect, and INF install are all first-test on PC.
- Host seat is not an ivshmem-doorbell client yet, so even a
  loaded PnP driver gets no MSI until seat + server land
  (pod/lx-doorbell README). Polling path works regardless.
- Peer-id heuristic above; ring-header publish is the fix.
- Wake event not yet wired into dispatch wait (lxring polls
  1ms bounded); ISR counts prove delivery first.
- No device interface GUID; legacy symlink name only.
