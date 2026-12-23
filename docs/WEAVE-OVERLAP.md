# Weave overlap — side-by-side then weaving (2026-12-20)

Mikal: no pivots that restart; only side-by-side code comparison
then weaving. Overlap is meant to be woven.

## Tool
- Ataraxy-Labs/weave v0.7.1, MIT OR Apache-2.0, credited.
- Built container dev profile (release LTO too slow here):
  `~/workspace/.cache-weave/weave/target/debug/weave` 330M,
  `weave-driver` 249M. `weave --version` = weave 0.7.1.
- `weave setup --local` in repo: 102 patterns in
  `.git/info/attributes`. Issue found: hatch-git strips
  `merge.weave.driver` from `.git/config` (moved to
  config.untrusted), so plain `git merge` falls back to line
  conflict in this container. Fix path: `weave preview <branch>`
  + direct `weave-driver %O %A %B %L %P`, scripted in
  `scripts/weave-overlap.sh` (WEAVE_PROOF=1).

## Entity proof
Scratch: base `fn base`, ours adds `nekont_side`, theirs adds
`nk_side`, same file.
- git merge: CONFLICT (config stripped, above).
- `weave preview theirs`: auto-resolved, unchanged 1,
  added-ours 1, added-theirs 1, merge clean.
- direct weave-driver: rc=0, merged file has base +
  nekont_side + nk_side. WEAVE-PROOF: PASS.

## Side-by-side overlap (current route, no restart)
NT-symbol inventory (.c/.h/.rs/.inc):
- NekoNT donors/code/nekont: 192 files, 250 symbols
- NK donors/code/jgarzik-nk: 864 files, 1424 symbols
- shell scripts: 3 files, 11 symbols
- overlap nekont∩nk = 60, nekont∩shell = 7, nk∩shell = 3
Overlap 60 = kernel seam already named (Ex/Ke/Io/Nt object,
process, memory). Weave only proven overlap there; LiberNT
userspace + userspace-ntos stay arm/oracle until Explorer
seal; Wine stays DLL surface; Winlator pattern only (Android
pieces do not close NekoNT gap, donors/winlator-gamenative.md).

## Review (code-review skill) + fixes
1. Important: acceptance() returned 0 even INCOMPLETE —
   automation gate lied. Fixed: rc=1 unless all legs PASS.
2. Important: icons() had no verdict. Fixed: PASS only with
   selected+drag+context+ShellExecute log lines, else rc=1.
3. Important: menu-region crop checked acceptance.png but
   cropped acceptance-menu.png. Fixed filename check.
4. Important: DONORS.toml missing userspace-ntos, Winlator,
   Weave entries (68 donors now); CREDITS.md missing
   Winlator/Weave rows. Fixed, licenses credited.
5. Nit: shell-host.c no strcpy/sprintf/system; wsprintfW
   bounded format. No change.

## Acceptance
- WEAVE_PROOF=1 scripts/weave-overlap.sh: PASS (above).
- icons acceptance: PASS rc=0 with toolchain mingw on PATH
  (~/workspace/toolchain/usr/bin): selected id=2, drag id=1
  rect 139,166-227,250, context menu id=1 command=0,
  ShellExecute result=33 Notepad. Without mingw gate fails
  rc=1 honestly (compile fail), no silent pass.
- Overall: membrane, NOT READY. No PC instruction.
