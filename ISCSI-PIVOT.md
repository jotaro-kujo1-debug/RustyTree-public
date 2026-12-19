# iSCSI pivot — Linux serves root LUN, NK guest boots it

Decision kept (2026-12-18): Linux host serves the Win10 root disk as a
loopback-only iSCSI LUN. KVM guest boots the NK drop-in Win10 from that
LUN. No bare-metal NK boot. Host never rw-mounts the NTFS volume.

## Shape

```
Linux host
  root image file (NTFS inside, opaque to host)
    -> iSCSI target bound 127.0.0.1 only (LIO/targetcli or tgt)
    -> QEMU iSCSI initiator (host side, loopback)
    -> guest sees a SCSI disk (virtio-scsi / pvscsi-class presentation)
    -> NK drop-in Win10 boots, unmodified Microsoft inbox storage
       drivers (storport / disk.sys class) own the NTFS volume
  Wine host process (translator) — separate, no NTFS mount
    -> profile/saves over SMB from guest (see export below)
```

Why QEMU-side initiator, not guest iSCSI boot: guest-native iSCSI boot
needs NIC option-ROM / iBFT handoff and the MS iSCSI initiator in the
boot path — fragile in KVM and pointless here. Host-side initiator over
loopback keeps the guest on plain inbox SCSI storage drivers, which is
the compatibility surface NK already boots against. The iSCSI hop is a
host-internal transport detail; the guest never sees it.

What this buys over a plain qcow2/raw file: the LUN is a block device
with a single initiator session, so single-writer is enforced by target
session exclusivity + host lock (below), and the same LUN can later be
served to a second machine shape without copying the image. It does not
make NTFS safe to mount from Linux — host rw-mount stays forbidden.

## Single-writer / dirty guard (enforced, not assumed)

Actions NTFS leg proved the kernel does NOT refuse a second ntfs3 mount
(`second_writer=ALLOWED`, run 50442381936 lineage), so refusal must come
from our guard, `scripts/iscsi-guard.sh`:

1. Exclusive `flock` on `<image>.lock` for the whole guest lifetime.
   Second launcher fails immediately, no queueing.
2. Refuse start if the image (or its loop device) appears in
   `/proc/mounts` — host must not have NTFS mounted, rw or ro, while
   the guest owns the LUN. (Ro mount for offline inspection only when
   guest is stopped and lock is free.)
3. Target portal bound to 127.0.0.1 only; guard checks the configured
   portal string is loopback before start. No LAN exposure, ever
   (same rule as no LAN RDP).
4. Dirty/hibernation: guest owns `$LogFile` replay. Host never runs
   ntfsfix/ntfs-3g repair on a live or hibernated volume. If guest was
   killed hard, next boot is guest-side replay/chkdsk, not host repair.
   Fast Startup / hibernation inside guest must be disabled so a
   "shutdown" is a real shutdown before any offline host inspection.

Guard is tested locally: lock contention refused, mounted-image check,
non-loopback portal refused. Live LUN boot itself is NOT yet proven —
container has no /dev/kvm; that leg runs on Actions/host KVM.

## Profile/save export: SMB authoritative, virtiofs/9P not

Requirement: SID/DACL byte parity, allow/deny authoritative.

- **SMB from the NK guest: authoritative path.** Guest NTFS stores the
  real SD; SMB carries owner/group/DACL (SMB2 security descriptor
  query/set). Wine host reads/writes saves through the share; deny
  decisions are made by the guest kernel against the real token/SD.
  This is the only one of the three that preserves NT security
  semantics end to end.
- **virtiofs / 9P: transport only, not authoritative.** Both map to
  POSIX uid/gid/mode (9P) or FUSE xattrs (virtiofs). Neither carries NT
  SIDs or DACLs natively; byte parity would need a sidecar SD store and
  our own enforcement — that re-creates the authority split we already
  rejected. Use only for bulk non-security data (game assets), never
  for profile/save ACL truth.

So: profile + saves + ProgramData/AppData shared state = SMB share from
guest, mounted on host, Wine prefix points profile paths at it.
Allow/deny test: deny-write DACL set in guest -> Wine host open
GENERIC_WRITE must fail err=5, read ok, restore ok (same assertion
shape as profile_probe save deny-write, fa7a0d6, but crossing SMB).

## Confirmed state this pivot builds on

- Profile probe pinned: commit `fa7a0d6`, fails=0, 5 cycles.
  Token classes routed through Rust nk-om formatters, wineserver owns
  TOKEN_QUERY deny (`0xc0000022`): TokenUser `S-1-5-21-0-0-0-1000`
  len44, TokenOwner same, TokenGroups count8 len264, TokenLogonSid
  `S-1-5-5-0-0` attrs `0xc0000007`, TokenPrivileges count21 len256,
  TokenDefaultDacl aces2 len72, TokenIntegrityLevel rid12288
  attrs `0x60`. HKCU/AppData/ProgramData save round-trip exact.
  Identity is Wine prefix identity, not SAM/LSA — guest SMB export is
  what supplies real Windows-boot identity to the host side.
- NTsync: PRESENT on Actions runner, closed. Kernel
  `7.0.0-1024-azure`/`7.0.0-1021-aws`, `CONFIG_NTSYNC=m`, modprobe ok,
  `/dev/ntsync` 10,265 open ok, `/dev/kvm` 10,232 present. Container
  here has neither device — local fallback only, not faked.
- NTFS: mount + SD store/persist proven on Actions (ntfs-3g
  `system.ntfs_acl` set, same-mount readback byte-identical, `$Secure`
  key `0x102`, hash `0xb2246671`, owner/group `S-1-5-32-544`).
  Open: xattr readback after remount ENODATA, second-writer allowed by
  kernel (guard above is the fix), dirty-state not asserted host-side
  (by design now: guest owns replay).
- Anti-cheat kernel multiplayer: untouched, hard wall stands.

## Next legs, in order

1. Actions/host KVM: loopback target + QEMU iscsi:// boot of NK
   drop-in image, guard lock held, serial proof dwm session1.
2. Guest SMB share profile/saves; host Wine profile_probe variant
   against share, deny-write err=5 crossing SMB, 5 cycles fails=0.
3. Kill-guest dirty test: hard kill, reboot, guest replays, saves
   intact; host mount attempt while lock held refused by guard.

## Topology contract + legs A/B/C (2026-12-18, this commit)

Contract encoded in `authority/src/topology.rs`
(`SharedBootTopology::validate`, `locked_topology`, `qemu_args`,
`share_access` fail-closed state decision). Strengthened over the
proposal struct: loopback portal enforced in validate, IQN/backing/
export must be named, profile share must be SMB (virtiofs/9P refused
for SID/DACL parity), guest disk/NIC restricted to inbox-driver
surfaces — `ich9-ahci`/`ide-hd` (storahci) + `e1000e`, no VirtIO
storage/NIC injection (corrects the virtio-scsi presentation sketched
above). Only network forward: guest SMB 445 -> host 127.0.0.1:1445.
Topology record: portal 127.0.0.1:3260,
iqn.2026-12.tree.rustytree:win10-root, q35/accel=kvm, smp2, m3072,
host-side iSCSI initiator `iscsi://127.0.0.1/<iqn>/0`.

Leg harness `scripts/iscsi-legs.sh` (A live LUN boot exclusive
5 cycles, B SMB deny-write parity 5 cycles, C hard-kill fail-closed
replay 5 cycles), wired as Actions job `iscsi-topology-leg` with
artifacts. Local container run: legs A/B/C explicitly BLOCKED
(no /dev/kvm, no targetcli/tgt, no IMAGE, no smbclient), exit 3,
fails not counted — not a pass. Guard re-verified: non-loopback
portal refused exit 2, second launcher under held lock refused
exit 2. Topology contract tests: 7 passed.

Live closure still needs a KVM host/Actions run with the private NK
Win10 root image supplied as IMAGE (Microsoft binaries stay out of
this repo), targetcli/tgt, and guest SMB share with a protected
deny-write file. Until that run reports fails=0 per leg, A/B/C are
harness-ready and blocked, not proven.
