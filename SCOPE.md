# RustyTree scope lock

Locked invariants (topology.toml + validator + authority/src/topology.rs):

- Host never mounts guest-owned NTFS (block_server_only). Linux serves
  raw blocks; NK/Win10 guest is sole NTFS writer and identity truth
  (SAM/LSA, Administrator token, SIDs/DACLs, NTUSER.DAT, hives).
- One NTFS writer. Both sides write *files* via SMB; only guest writes
  NTFS. No dual-mount, ever.
- Networking: target binds host loopback only (127.0.0.1:3260, never
  0.0.0.0/LAN). Guest reaches host via QEMU user-net 10.0.2.2:3260
  (guest 127.0.0.1 is itself) or a static tap IP. SMB hostfwd binds
  127.0.0.1:1445 only. No LAN iSCSI/SMB/RDP.
- Deny must be guest NTFS/SMB- or wineserver-sourced, never adapter-
  synthesized, never Unix-mode flattening. SMB/CIFS (cifsacl) must
  preserve owner/group/DACL SID byte parity; virtiofs/9P are bulk-only.
- Deny probe identity is restricted `nkprobe`, never Administrator
  (admin bypass/ownership makes deny meaningless). Token profile
  matches mount_user SID.
- Registry: `wine_prefix_sync`. Guest owns loaded NTUSER.DAT; Wine
  keeps prefix user.reg, syncs selected keys at session boundaries.
  No concurrent hive open.
- Dirty/down guest = fail closed: dirty preflight (metadata-only,
  never mount), ready marker (dirty:false) required, QMP/systemd
  BindsTo unmounts share when QEMU dies. No permissive fallback.
- Guest SMB blocker: LanmanServer/srv2/srvnet must run under NK
  (guest-provision.ps1 verifies, exit 3 BLOCKED if absent). Fallback
  if absent: guest file broker (vsock agent or WinFsp path) carrying
  SID/DACL decisions from guest - bigger integration, not ACL flattening.
- Anti-cheat/VM stealth explicitly out of scope. Kernel anti-cheat
  multiplayer and bare-metal attestation DRM remain native-Windows wall.
- No secrets in repo: SMB/nkprobe credentials runtime-only
  (/run/rustytree/smb.cred, env, guest prompt).
