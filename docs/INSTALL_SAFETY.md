# INSTALL_SAFETY.md — Protected-disk installation safety

Master Spec §4. Implemented in `src/install_safety.rs`, exposed via
`rustytree-inspect disks`. Detection + decision API only.

## Absolute rule

RustyTree must NEVER install over a disk containing a detected
Windows installation. This prohibition is not overridable by a
confirmation dialog. There is deliberately NO "force" parameter
anywhere in the API, and no installer exists in RustyTree at all.

## What this subsystem does

Read-only discovery + a fail-closed install-target decision:

1. Discover disks and partitions with read-only inspection
   (`lsblk -P`, plus `/dev/disk/by-id` resolution). No writes, no
   mounts.
2. Identify Windows installations from markers on MOUNTED
   partitions (read-only path presence only; no file contents read):
   `Windows/System32`, the SOFTWARE hive, `winload.exe`,
   `EFI/Microsoft/Boot/bootmgfw.efi` (case-insensitive walk),
   `Boot/BCD`.
3. Identify physical disks using stable device identity
   (`/dev/disk/by-id`, by-uuid, by-partuuid). Bare `/dev/sdX` names
   are never used alone for identity.
4. Protect the ENTIRE physical disk if ANY partition on it contains
   Windows.
5. Refuse protected targets. No override.
6. Refuse when a disk or partition cannot be inspected, or its
   identity/contents are ambiguous.
7. Revalidate the target immediately before any write operation
   (`revalidate_target` compares fingerprints).
8. Abort if identity/contents changed between discovery and write.

## What it does NOT do

- No formatting, repartitioning, erasing, overwriting, or
  repurposing code exists anywhere in this module (or in RustyTree).
- It never mounts anything, read-write or otherwise.
- It never modifies a reference installation, EFI partition, boot
  files, recovery partitions, or shared partitions.

## Ambiguity rule (fail-closed)

A partition that is not mounted and has a real filesystem cannot
have its contents inspected by this detector, so it is AMBIGUOUS
and its disk is refused. Empty/unformatted partitions carry no
files and are not ambiguous on that ground. Read-only offline
mounting (e.g. via a loop device) is a possible follow-up requiring
privilege approval; it is NOT implemented here, and the limitation
is recorded rather than papered over.

## Fingerprints

`fingerprint_disk` deterministically summarizes device + stable id +
per-partition filesystem, markers, and inspectability. Any change
alters the fingerprint, and `revalidate_target` aborts on mismatch.

## Tests

`tests/synthetic_install_safety.rs` — synthetic layouts only, plus
a live-discovery smoke test asserting structural sanity (never
environment-specific outcomes). No test writes, mounts, or modifies
any disk.

## Current status

- Detection + decision API: implemented, tested (synthetic).
- Live behavior in the build VM: `rustytree-inspect disks` reports
  the virtual disks with no Windows markers (no NTFS partitions,
  nothing mounted); decisions follow the rules above.
- Destructive operations: none exist. NOT TESTED: behavior against
  a real multi-partition Windows disk (no such disk in this VM);
  the gated real-file path for this subsystem is the user's machine
  running `rustytree-inspect disks` read-only.
