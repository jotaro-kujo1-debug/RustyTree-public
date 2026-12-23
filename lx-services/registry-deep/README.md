# lx-registry-deep — deep registry over the ring

Guest forwards registry questions the shallow seat services
(1 query `Value`, 2 set `Value`) cannot express. Answers come
from the same vendored nk-registry Hive the seat brain uses
(jgarzik/nk, MIT) — `subkey`/`value_at`/`delete_value`/`delete`/
`notify::Watches`/`save::save`. This crate is the ring door,
not a second hive. Paths relative under `\LXDirect\`, same as
the shallow door, one brain two doors.

## Services (proposed 20–28)

1–5 taken by lx-direct; 6–11 claimed by window/files/gpu lanes
(collisions named in wave commit 6c424ed); reverse at 101+.
Integration renumbers in one table.

| # | Service | Request | Reply |
|---|---------|---------|-------|
| 20 | ENUM_KEYS | index u32 + path | total u32 + name; NO_MORE_ENTRIES past end |
| 21 | ENUM_VALUES | index u32 + offset u32 + path | total, kind, name_len, data_len, offset, name, data chunk |
| 22 | QUERY_VALUE | offset u32 + path NUL name | kind, data_len, offset, chunk |
| 23 | SET_VALUE | kind, total, offset, path NUL name NUL chunk | staged u32; commits on final chunk |
| 24 | DELETE_VALUE | path NUL name | — |
| 25 | DELETE_KEY | path (leaf only) | — |
| 26 | NOTIFY_REGISTER | filter u32 + subtree u8 + path | watch id u32 |
| 27 | NOTIFY_POLL | watch id u32 | change kind / WAIT_TIMEOUT |
| 28 | CREATE_KEY | path | created u8 |

Chunking: every slot ≤240 B, oversize rejected never truncated.
Set chunks stage in order; half-staged sets never touch the
hive. Caps: path 200, name 128, staged value 1 MiB (hive allows
16 MiB), 64 watches. Empty value name = (Default). Traversal,
absolute, dot segments, control chars refused.

Notify: NT one-shot semantics via nk-registry `Watches`;
filter legality is its own `filter_is_legal`; mutations through
this door fire CHANGE_LAST_SET / CHANGE_NAME up the parent
chain. Poll shape for the ring; reverse-channel push (proposed
rev 103, seat asks guest stub to wake) is the integration form.

## nk-registry overlap

Already existed and reused: enum order (upper-cased subkeys,
first-set values), delete rules (subkeys/root refuse), notify
watch table + filters, REGF save (`save_regf()` returns real
`regf` bytes — persistence shape + proof state is a real hive).
New here: ring protocol, chunking/staging, path door policy,
client helper. Google nk-registry crate untouched (paste holes);
vendored third_party is the brain, same as lx-direct.

## Wire-in (seat owner)

```rust
20..=28 => self.registry_deep.dispatch(service, data),
```
with `RegistryDeep::with_hive(...)` sharing the seat Hive, or
move the Hive into RegistryDeep and point shallow services at
`registry_deep.hive()`. Guest stub commands + security
allowlist entries (registry-deep services default-deny there)
are the other halves.

## Blockers, honest

- Not wired into lx-direct SeatState; no guest stub/driver
  commands; PC proof pending. Membrane.
- Notify only fires for mutations through this door; shallow
  SVC_REG_SET (2) bypasses it until seat shares one Hive and
  routes change events through `changed()`.
- No security descriptor / volatile / link / class services;
  no rename; value kind is opaque u32 (REG_* by convention).
- Staged sets are per (path,name) with no owner/session binding;
  security lane token must gate before guest exposure.
