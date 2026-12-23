# lx-files — file service over the ring

Guest asks, host answers, same host-as-LXCore flip as registry and
events: open/read/write/close/list/delete/rename/stat forwarded over the lx-direct ring to
the one-root profile on the Linux side. The guest stub/driver
already forwards any (service number, args <= 240) through
dispatch-marshal, so this needs no new guest transport — only seat
dispatch arms.

## Scope

Profile only, deliberately. Accepted guest forms (prefix
case-insensitive, remainder case preserved):

- `C:\users\mikal\Documents\a.txt`
- `\\10.0.2.4\qemu\Documents\a.txt` (junction target form)

Both translate into the one-root profile
(`~/.local/share/rustytree/root/users/mikal`, override
`RT_PROFILE_DIR` — same default pod.sh uses). Other drives, other
users, `C:\Windows`, other UNC shares: denied. Relative paths:
invalid parameter (ambiguous cwd). Hive files (`NTUSER.DAT*`,
`usrclass.dat`): denied, matching junctions.cmd — hives stay
guest-local, registry goes through the seat.

## Junctions overlap

This is a second path to the same single copy the SMB junctions
point at, not a second copy. Junctions remain the bulk path
(guest apps open files natively through `\\10.0.2.4\qemu`); the
ring service is for the stub/driver side and for when the share
is off. Honest gap: no locking coherence between the two paths —
a file open through both at once gets OS-level behavior only.
Share modes are enforced among seat handles (below), not against
SMB-path opens. Named, not faked.

## Protocol (payloads <= 240, ring slot cap)

| Service | Number | Request payload | Reply payload |
|---|---|---|---|
| file-open | 20 | mode+share byte + guest path UTF-8 | handle u32 LE + size u64 LE |
| file-read | 21 | handle u32 + offset u64 + len u16 (<=200) | raw bytes, empty = EOF |
| file-write | 22 | handle u32 + offset u64 + data (<=228) | written u32 LE |
| file-close | 23 | handle u32 | empty |
| file-list | 24 | start_index u16 LE + guest path | next_index u16 (0xFFFF=done) + entries [kind u8, size u64, name_len u8, name] |
| file-delete | 25 | guest path | empty |
| file-rename | 26 | replace byte + src path + NUL + dst path | empty |
| file-stat | 27 | guest path | kind u8, size/mtime/ctime u64 LE, flags u8 (bit0 readonly) |

Service numbers renumbered 20-27 in integration (proposed 6-9
collided with window/gpu services).

Modes (low two bits): 0 read, 1 write-truncate, 2 append
(offset ignored), 3 read-write. Share bits ORed into the same
byte, NT FILE_SHARE shape: 0x04 share-read, 0x08 share-write,
0x10 share-delete; no share bits = exclusive. Enforcement is
against handles this seat holds: new access needs existing
grants, existing access needs new grants, delete/rename need
SHARE_DELETE from every open handle on the path, else
STATUS_SHARING_VIOLATION (0xC0000043). Write modes create
parent dirs inside the profile. List is sorted, paged to fit
the slot, hive files omitted, symlink entries kind=2 named
never followed. Delete is file or empty dir only, no recursion,
root never deletable. Rename needs dst parent to exist,
replace=0 collision is STATUS_OBJECT_NAME_COLLISION, replacing
a directory or renaming into own subtree denied.
Offset writes zero-fill gaps. Caps, fail closed: 64 open handles,
64 MiB file size, 200-byte guest path. `FileClient` chunks
whole-file read/write over any transport closure; production
binds `lx_direct::call`, tests bind the dispatch directly.

Fail closed, never sanitized: `..`/`.` components, ADS colons,
trailing dot/space (Windows strips them — bypass shape),
Win32-illegal chars, symlink components anywhere in the chain
(legitimate in-profile symlinks are a named casualty), final
canonical containment under the profile root, `O_NOFOLLOW` on
open, unknown/double-closed handles, write-to-read-handle,
oversize payloads (`STATUS_BUFFER_TOO_SMALL`, never truncated),
unknown service (`STATUS_NOT_IMPLEMENTED`).

## Seat integration (seat owner's match block)

Not wired yet — this lane's ownership stopped at this directory.
Wiring is: `lx-files = { path = "../lx-services/files" }` in
lx-direct, a `files: FileService` field in `SeatState`
(`FileService::from_env()`), and in `dispatch`:

```rust
20..=27 => self.files.dispatch(service, data),
```

plus `SVC_FILE_*` constants beside the existing `SVC_*` ones.
Guest side then needs file commands in lxstub / IOCTL callers;
the driver dispatch-marshal already carries numbers 20-27 as-is.

## Proof (membrane, container, 2026-12-21)

`bash test-files.sh` — PASS=12 FAIL=0. Temp profile, real bytes:
1000-byte binary round trip chunked (write + read + on-disk bytes
identical), three path forms hitting one file, 12 traversal /
out-of-scope forms denied with nothing created outside the root,
symlink escape (dir component and final component) denied, hive
denial, handle discipline (unknown, double-close, mode mismatch,
missing, directory), append/offset/EOF semantics, unknown
service and oversize fail closed, list paging over 30 files
sorted with hive omitted and symlink kind=2, delete file/empty
dir plus non-empty/root/traversal refusals, rename collision/
replace/subtree/missing-parent, stat file/dir/root/missing/hive,
share-mode matrix (exclusive, shared-read, share-all writer,
delete gated on SHARE_DELETE).

## Not proven / blockers

- Membrane only: not wired into the seat, no guest file commands,
  never run in a guest. PC proof after seat wiring.
- Throughput: 200-byte read chunks over the ring are for control
  files and saves, not bulk. Bulk stays on the SMB junction path
  until the ring grows a bulk channel.
- No overlapped/async I/O, no recursive delete, no
  delete-on-close / delete-pending semantics: delete with a
  SHARE_DELETE-granting handle open unlinks immediately (Linux
  semantics), the open handle keeps the inode. NT would mark
  delete-pending until last close. Named difference.
- Share modes bind seat handles only; SMB junction opens and
  host-side opens are outside the table.
- Case: prefix match is case-insensitive, remainder is
  case-sensitive on the Linux fs — `Note.txt` vs `note.txt` are
  two files here, one on NTFS. Named collision risk.
- TOCTOU between symlink check and open is narrowed (component
  walk + O_NOFOLLOW + post-open canonical check), not eliminated.
- No sockets, nothing bound anywhere; the ring file stays in the
  session directory. Loopback rule untouched.
