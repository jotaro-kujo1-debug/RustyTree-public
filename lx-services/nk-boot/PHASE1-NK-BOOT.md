# Phase 1 — NK boot attempt (UE-V+NK+Wine Mono stack)

Date: 2026-12-22/23 PST. Repo `integration/issue14` @ `431db2b`. Donor
`donors/code/jgarzik-nk` used as-is, unmodified. **Membrane proof only**:
QEMU TCG in this container, headless, serial log. Not PC-proven; Mikal is
the bare-metal tester. No interactive logon, no cmd.exe claim (installed
Windows payload, not WinPE).

## Result in one line

NK booted the on-disk Tiny10 install through the full chain
`nkload -> nkkrnl -> boot drivers -> autochk -> smss -> csrss (x2) ->
wininit -> services/lsass -> svchost groups -> winlogon -> fontdrvhost +
LogonUI + dwm`, still running (services still spawning: SearchIndexer,
sppsvc, SgrmBroker, qemu-ga) when the 600 s timeout killed QEMU.
No bugcheck, no NK-TEST FAIL, no explorer/userinit (no logon attempted,
`-display none`).

## Payload inventory (already on disk, nothing downloaded)

- `~/workspace/tiny10-vm/tiny10.qcow2` — 16 GiB virtual / 9.36 GiB disk,
  MBR, single NTFS partition at LBA 2048, **no ESP**. Used read-only via a
  qcow2 overlay; the image itself was never written.
- No `boot.wim`/`boot.sdi` WinPE payload found in workspace (maxdepth 4).
  WinPE flat/WIM scenarios therefore not attempted; exact missing files:
  `sources/boot.wim` + `boot/boot.sdi`.
- Other images (virtio-win.iso, procmon/windbg disks) not used.

## Build (all succeeded)

Toolchain: cargo/rustc 1.100.1 (`~/.cargo/bin`, not on default PATH),
`x86_64-unknown-uefi` target installed. Artifacts outside repo in
`~/workspace/nk-boot-work/target`; donor `target/` is a symlink to it
(gitignored).

- `cargo build --release --target x86_64-unknown-uefi -p nkload -p nkkrnl`
  — OK in 4m06s (664 warnings in nkkrnl lib). nkload.efi 178,176 B,
  nkkrnl.efi (selftest) 10,390,016 B.
- `make build-os` — OK in 2m35s. Self-test-free nkkrnl.efi 5,969,920 B.
- `cargo build -p bootset -p peinfo` — OK in 7.1s (host tools win10.py needs).

## ESP

1. Donor tooling as-is: `python3 tools/mkesp.py x86_64 esp-nodrivers.img
   --no-drivers` — 64 MiB FAT, `\EFI\BOOT\BOOTX64.EFI` + `\NK\nkkrnl.exe`
   + empty `\NK\drivers`. Built, not booted (win10 boot superseded it).
2. Donor `tools/win10.py` bundle path **failed in this container**:
   `qemu-storage-daemon FUSE export exited (1): fuse: device not found`
   (no `/dev/fuse`), and Tiny10 has no ESP for it to write into anyway.
3. Glue `make_bundle_esp.py` (this dir) reuses donor `win10.Ntfs`,
   `win10.closure`, `win10.windows_fetch`, `win10.peinfo_imports`,
   `mkesp.binaries` as-is; extracts the NTFS partition with
   `qemu-img dd bs=1048576 skip=1 count=16378`, then writes a standalone
   512 MiB FAT32 ESP: `\EFI\BOOT\BOOTX64.EFI` (nkload),
   `\NK\nkkrnl.exe` (build-os), `\NK\cmdline.txt` (`trace=miss,token`,
   donor `x86_64-win10-ntfs` scenario cmdline), and
   `\NK\boot\Windows\...` bundle = recovered SYSTEM hive + Start=0 closure.
   Bundle: **108 files, 41,892,216 bytes, 89 boot-start drivers**.
4. Dirty hive: Tiny10 SYSTEM hive primary/secondary seq 438/437, logs at
   457/458; `bootset` refuses it (`not a REGF hive: Dirty`), as nkload
   would. Glue replays HvLE `.LOG1`/`.LOG2` mirroring donor
   `lib/registry/log.rs replay_with_slot_capped` (Marvin32-verified):
   `hive replay: primary 438/437 -> 458, 2 HvLE entries applied`, after
   which donor `bootset` accepts it (89 drivers). Recovered hive is what
   went on the ESP; the install's own hive was not modified.

## QEMU command (run-nk-win10.sh, this dir)

System QEMU 8.2.2 + `/usr/share/OVMF/OVMF_{CODE,VARS}_4M.fd` (qemu-extract
build not needed). No `/dev/kvm` in container, so TCG with donor's
`tcg_no_smap` CPU for QEMU < 9.1. Scenario memory 2560M reduced to 2048M
and smp 4 -> 2 (host RAM pressure from parallel lanes).

```
timeout 600 qemu-system-x86_64 -machine q35 -cpu max,-smap -m 2048M -smp 2 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
  -drive if=pflash,format=raw,file=vars.fd \
  -drive if=none,id=esp,format=raw,file=esp-bundle.img \
  -device virtio-blk-pci,drive=esp,bootindex=0 \
  -drive if=none,id=win10,format=qcow2,file=overlay.qcow2 \
  -device ide-hd,drive=win10,bus=ide.0 \
  -vga std -display none -no-reboot \
  -device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0,port=1,id=kbd0 \
  -nic none -monitor none -serial file:serial-win10.log
```

Exit: `qemu rc=124` (timeout SIGTERM at 600 s, guest still running).
Serial log: `~/workspace/nk-boot-work/serial-win10.log`, 66,404 lines.

## Furthest stage (serial log excerpts)

```
BdsDxe: starting Boot0001 "UEFI Non-Block Boot Device" ...
nkload: NK loader 0.11.0 (x86_64)
nkload: kernel 0x5ed000 bytes at 0x7d8e6000 -> 0xfffff80000000000
nkload: module SYSTEM (10153984 bytes)   (+ ~107 driver modules)
nkload: starting kernel
NK 0.11.0 (x86_64)
memory: 1928 MiB free
ke: 2 processors running
cm: registry from the SYSTEM hive (10153984 bytes)
io: boot-start service ACPI started / CNG / Wdf01000 / pci / storahci ...
pnp: SCSI\Disk&Ven_QEMU&Prod_HARDDISK\...: found   (storahci on AHCI)
ps-spawn: "\SystemRoot\System32\smss.exe"
ps-spawn: autochk.exe *            -> ps-exit status=0x0
ps-spawn: csrss.exe (x2, Session 0/1)
ps-spawn: wininit.exe, services.exe, lsass.exe
ps-spawn: svchost.exe -k DcomLaunch/RPCSS/netsvcs/LocalService/... (many)
ps-spawn: winlogon.exe
ps-spawn: fontdrvhost.exe (x2), LogonUI.exe, dwm.exe
ps-spawn: ... SearchIndexer.exe, sppsvc, SgrmBroker, qemu-ga.exe
```

47 `ps-spawn` lines total. NTFS system volume mounted from the overlay
(`C:\Windows\...` paths throughout; kernel replayed 8 HvLE entries for
NetworkService NTUSER.DAT on its own).

## Known failures inside the boot (non-fatal)

- Unresolved-import drivers not loaded, e.g. `intelpep.sys`
  (KeCheckProcessorAffinityEx), `msseccore.sys` (ZwGetCachedSigningLevel),
  `SgrmAgent.sys` (MmCopyMemory), `wcifs.sys`, `luafv.sys`, `cldflt.sys`,
  `bindflt.sys`, `afunix.sys`, `Beep.sys`; `SiSRaid2.sys` NotRelocatable;
  `winhv/vmbus/vpci` LibraryFailed.
- Several svchost instances exit `0xc0000005` / `0xc0000034` /
  `0xc0000409` (StateRepository); services.exe keeps spawning replacements.
- BasicDisplay/USBXHCI/i8042prt devnodes problem 39 (driver image not in
  boot bundle — demand-start, expected at this stage). No display proof:
  GOP framebuffer handed off (1280x800) but `-display none`, no screenshot.

## Remaining blockers / next steps

1. Interactive logon -> userinit/explorer and a frame: needs display
   capture (screendump) + keyboard injection, or Mikal on bare metal.
   Donor README itself lists full desktop shell as not yet implemented.
2. WinPE path needs `boot.wim`+`boot.sdi` (absent; do not download without
   Mikal's say-so) — that is the donor's cmd.exe proof route.
3. KVM unavailable in container: boot is TCG-slow (600 s not enough to
   settle); on Mikal's PC / KVM host this should reach LogonUI far faster.
4. UE-V phase gate unchanged: registry virtualization contract still to
   probe against this NK (per-user hive mount / virtual store / merged
   reads) — now testable against a booting kernel.

## Files

Repo (new, uncommitted): `lx-services/nk-boot/PHASE1-NK-BOOT.md`,
`lx-services/nk-boot/make_bundle_esp.py`,
`lx-services/nk-boot/run-nk-win10.sh`.
Work dir (outside repo): `~/workspace/nk-boot-work/` — `esp-bundle.img`,
`esp-nodrivers.img`, `overlay.qcow2` (31 MB of guest writes),
`serial-win10.log`, `bundle.log`, `target/` build tree. Extracted
`ntfs.raw` (16 GiB) deleted after bundle build; re-extract per above.
