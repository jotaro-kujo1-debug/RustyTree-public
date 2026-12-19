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

## Installer run (differential delta, install not yet success)

Installer: Epic Games Launcher MSI x64 (EpicInstaller 20.3.3,
252MB, known hard under stock Wine), /quiet /norestart, MSI /l*v log,
pre-created prefixes (wineboot --init separate, exit=0 both lanes),
sequential quiet lanes, 600s timeout.
- Lane A stock Wine 9.0: exit=124 timeout, marker=no. MSI log stops
  at WixQueryOsWellKnownSID (32-bit WixCA custom action) — hang.
- Lane B translator-on-Wine (not native, not heart-backed) Wine
  12.0-rc2 wow64 build, wow64 builtins populated into prefix:
  exit=91 in seconds, marker=no. Same action fails honestly:
  custom-action server start error 731, INSTALL return 0.
Exact blocker: container seccomp (Seccomp:2, 5 filters) kills the
32-bit custom-action server process with SIGSYS (Bad system call,
exit 159 running syswow64 cmd/msiexec directly). Stock hangs on the
pipe; translator fails fast instead. Differential delta proven in
failure mode; install+run marker NOT proven in this container.
Next: run lane B where 32-bit processes are allowed (Actions runner
or host), or native WiX CA semantics in translator msi.
Lane C golden: absent, not counted.

Actions result (32-bit allowed, Seccomp:0): private run 50534596704
built wow64 translator (cache saved), runner died in lanes as private
Actions minutes exhausted (all private runs then failed in ~8s).
Public run 50542850454: lane A stock exit=0 marker=yes, lane B
translator exit=0 marker=yes, INSTALL Return value 1 both lanes;
artifact upload failed EACCES scanning prefix dosdevices (fixed:
logs/counters only, run path Program Files not x86).
Public rerun 50547034685 success, artifact counters: lane_A_exit=0
marker=yes run_exit=124 (launcher alive, Slate/self-update logs),
lane_B_exit=0 marker=yes run_exit=46 (empty run log).
Verdict: Epic MSI install+marker proven on translator where 32-bit
allowed; differential NOT_PROVEN — stock Wine also installs on
Actions, fixture invalid there (local stock hang was container
seccomp, not Wine). Launcher run-alive proven stock, not translator
(run_exit=46 blocker, next fix).

## Thin QEMU probe (locked subset, distinct from heart substrate)

microvm+pcie=on+qboot.rom, QEMU 8.2.2 (upstream tag v8.2.2),
accel=tcg, 512MB/1cpu, QMP query-status running=true, clean quit,
virtio-serial guest channel socket created. GPL firewall: separate
process, incremental pieces only (vendor/qemu-thin/ patches+recipe,
DONORS.toml [donors.qemu-thin] per-file manifest + source_offer),
feature runtime-qemu-thin spec tests 2 passed fails=0.
This leg is distinct from the TCG heart substrate (q35 Tiny10 guest
oracle) and does NOT boot a Windows desktop. Paired checkpoint:
DMTCP translator + savevm guest, one epoch, guest stopped first.

## Licence texts

LICENSES/: LGPL-2.1, LGPL-3.0, Apache-2.0, MIT, BSD-3-Clause,
GPL-3.0, GPL-2.0 + README mapping donors. GPL-2.0-only donors
(CRIU, Xen) pattern-only/process-isolated, never linked.
