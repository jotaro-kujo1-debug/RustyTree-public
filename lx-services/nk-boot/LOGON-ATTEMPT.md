# NK interactive logon attempt (1500 s, screendump + sendkey)

Date: 2026-12-22/23 PST. Branch `lane-nk-logon` off `ebc9a90`.
Donor NK as-is, glue only (`run-nk-logon.py` this dir). **Membrane proof
only**: QEMU 8.2.2 TCG in container, no /dev/kvm, headless + monitor unix
socket. Not PC-proven; Mikal is the bare-metal tester. No Microsoft
binaries committed; evidence (serial/PPM/PNG/overlay) stays outside repo
in `~/workspace/nk-boot-work/logon-attempt/`.

## Result in one line

NK carried Tiny10 to a **real rendered logon frame** (blue `#005a9e`
background, "Please wait" spinner, then an error dialog
"Invalid access to memory location." with OK button), but **no interactive
logon**: dismissing the dialog ended the session (LogonUI/dwm/winlogon
exit), screen black for the remaining ~900 s, no userinit/explorer/cmd.
62 ps-spawn total (vs 47 at prior 600 s), no bugcheck.

## Setup deltas vs PHASE1 run

- Fresh qcow2 overlay over `tiny10.qcow2` (original never written),
  same bundle ESP, OVMF, q35, `-cpu max,-smap`, 2048M, smp 2, `-nic none`.
- Added: `-monitor unix:.../monitor.sock,server,nowait`, usb-tablet,
  periodic `screendump` PPM (1280x800) + pixel check (dims/nonzero/
  distinct colors), sendkey plan keyed off LogonUI in serial, plus
  manual monitor inputs. Timeout 1500 s (prior: 600 s).

## Timeline (driver events.log, seconds from QEMU start)

```
  61-346  screen static: black + grey (2 colors, nonzero 123780/3072000)
          = GOP/boot logo frame, display not yet driven by dwm
 314      "LogonUI" string first in serial (spawn line 17948; dwm 18158,
          winlogon spawn line 4812, fontdrvhost x2)
 361      sendkey ret
 393      screen ALL BLACK (nonzero 0)
 408      sendkey ctrl-alt-delete
 436      screen blue #005a9e (nonzero 2048997, 147 distinct colors):
          "Please wait" + spinner  [screen-after-cad.png, visually read]
 452      sendkey ret
 484      screen darker blue #003157 (17 colors)
 499      sendkey spc
 526/543  screen blue #005a9e (19 colors): dialog
          "Invalid access to memory location." + [ OK ]
          [screen-after-space.png / screen-t541.png, visually read]
 558      sendkey ret  (dismisses OK)
 620-1502 screen ALL BLACK every dump; manual ctrl-alt-delete (x2),
          ret, spc, mouse click 640,400: no change, no new logon spawn
1502      timeout; final dump black; qemu quit rc=0
```

Serial confirms the session ended at the dialog: `ps-exit LogonUI.exe
status=0x0` (line 82960), `dwm.exe status=0x42b`, `fontdrvhost 0x102`,
`winlogon.exe status=0x0` (line 83729) of 94,579. Services kept spawning
afterwards (svchost groups incl. WerSvcGroup, SearchIndexer x6 total,
sppsvc, SgrmBroker, qemu-ga, WMIADAP, mpcmdrun) — kernel/session-0 alive,
interactive session gone. No explorer/userinit/cmd ps-spawn anywhere.

## Furthest stage, exact

`nkload -> nkkrnl -> boot drivers -> autochk -> smss -> csrss x2 ->
wininit -> services/lsass -> svchost groups -> winlogon -> fontdrvhost +
LogonUI + dwm -> rendered logon frame ("Please wait") -> winlogon error
dialog "Invalid access to memory location." (ERROR_NOACCESS-class) ->
OK -> LogonUI/dwm/winlogon exit -> black, session-0 services only.`

That is one real step past PHASE1 (frame + input reaching winlogon:
Enter/CAD visibly changed the frame), and the blocker is now precise:
something in the logon/credential path returns NOACCESS and winlogon
aborts the session instead of presenting a user tile/password prompt.

## Blockers / next steps

1. Find the NOACCESS source: trace=miss serial around LogonUI lifetime
   (lines 17948-82960 in evidence serial.log) for the failing call
   winlogon/LogonUI makes before the dialog; likely a missing NK
   syscall/object (credential provider, SAM/LSA, or win32k station/
   desktop call). Donor README lists full desktop shell not yet done.
2. Autologon registry in the overlay (Winlogon AutoAdminLogon) could
   skip the credential UI entirely — test on a fresh overlay, glue only.
3. KVM/bare metal (Mikal) would cut the ~5 min TCG ramp and make input
   iteration practical; container TCG + 463 MB free RAM is the ceiling.
4. WinPE cmd.exe route still needs boot.wim/boot.sdi (absent, no download
   without Mikal's say-so).

## Evidence (outside repo, not committed)

`~/workspace/nk-boot-work/logon-attempt/`: `events.log` (timeline +
pixel checks), `serial.log` (7.2 MB, 94,579 lines), `screen-*.ppm`
(1280x800) + PNG renders of the key frames (`screen-after-cad.png`
"Please wait", `screen-after-space.png` error dialog, black finals),
`overlay.qcow2` (35 MB guest writes), `vars.fd`, `driver.log`.
