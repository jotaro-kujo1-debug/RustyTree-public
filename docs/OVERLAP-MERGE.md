# Overlap merge (DeepSeek useful parts, wrong deletions rejected)

Merge on overlap: overwrite same shit with best donor piece, source
obvious per part, LGPL parts labelled LGPL. Not a git merge of
36 histories.

DeepSeek corrected record accepted: NekoNT co-winner proven live
(nekogate 5 cycles fails=0), OraKernel retained per-manifest,
wineserver authority seat unchanged, Wine is C LGPL-2.1-or-later
not a Rust crate, translator downstream at the Linux boundary.
Rejected deletions: OraKernel, nanokrnl, NK, NekoNT, wineserver stay.
OraKernel+nanokrnl+NK are one kernel seam.

## Applied

- `DONORS.toml` freeze manifest: all 36 donors, repo, frozen SHA where
  recorded (5 recorded; rest `unrecorded` = pattern-only, no code
  copied, honest), licence, group, adapted_into, card path.
  Seam entries for kernel seam + wineserver authority seat.
- Cargo feature gates per group in `authority`:
  group-kernel/compat/shell/checkpoint/trace/brain/system.
  Default = all groups (Wine-linked build unchanged).
  Verified: default `cargo test -p rustytree-authority` 678 passed
  fails=0; `--no-default-features` core-only 153 passed fails=0;
  `--no-default-features --features group-kernel` check ok.
- Differential installer harness `scripts/installer-differential.sh`:
  lane A stock Wine must fail, lane B translator Wine, lane C Windows
  golden optional. MSI via msiexec. Per-lane prefix/log/counters,
  marker check, only own lane wineserver stopped (running installer
  elsewhere never killed).
- Thin QEMU runtime leg `scripts/qemu-thin-runtime.sh`: QEMU separate
  process GPL-isolated (invoked, never linked; WHPX/qemu-ga isolated,
  virtio-win per-driver), minimal devices (-nodefaults, e1000e,
  ich9-ahci, std VGA), headless, QMP + serial, loopback SMB forward.
  Translator/wineserver authority unchanged; guest oracle/thin
  runtime only.

## Installer run (honest, not a pass)

Installer: Epic Games Launcher MSI x64 (EpicInstaller 20.3.3,
252MB, known hard under stock Wine), /quiet /norestart, 240s/lane.
- Lane A stock Wine 9.0: exit=124 timeout, marker=no.
- Lane B translator Wine 12.0-rc2 build-rc2: exit=124 timeout,
  marker=no.
- Lane C golden: absent, not counted.
Blocker: both lanes hang in fresh-prefix creation / MSI under heavy
parallel build load (RAM avail ~266MB during run); no Epic files
installed either lane. Differential delta NOT proven yet. Next:
rerun with pre-created prefixes + longer timeout on quiet machine,
capture MSI log (/l*v) failing custom action.
Earlier fixture rejected: VS Community bootstrapper is 32-bit,
wow64 ntdll c0000135 both lanes — invalid fixture, not NT semantics.

## Thin QEMU probe (honest label)

No-disk firmware/QMP probe: QEMU 8.2.2, accel=tcg (no /dev/kvm),
256MB/1cpu, QMP query-status running=true, clean quit.
This proves thin runtime starts; it is NOT a Windows boot claim.
Windows guest boot not attempted this pass (RAM avail ~266MB).
