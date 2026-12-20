# Vendored NK crates — pin

Source: https://github.com/jgarzik/nk (MIT)
Pinned upstream commit: d629c20b38ddab86c138699ca2a3c8fb646415df
  ("Merge pull request #74 from jgarzik/updates")

Vendored unmodified except Cargo.toml workspace fields made concrete
(nk-ntabi dev-deps dropped): nk-object (lib/object: tree.rs, handles.rs,
query.rs, descriptors.rs unused), nk-rtl, nk-ntabi, nk-pod.
Verified 2026-12-18: diff vs donors/code/jgarzik-nk/lib/object and vs
scratch clone at d629c20 shows only Cargo.toml differing.
Local snapshot commit ab5c4a8 (TinyNK10 endpoint22 state) sits on top of
d629c20; lib/object and lib/rtl are unchanged between the two.

2026-12-19: vendored remaining native lib crates at same pin
d629c20, unmodified except Cargo.toml concrete fields:
nk-registry, nk-alpc, nk-executive, nk-process, nk-memory,
nk-io, nk-security, nk-apiset, nk-fsrtl (nk-io dep).
MIT license text: third_party/LICENSE-nk (Copyright Jeff Garzik).
Linked into orakernel under nk-native feature gate; adapter
src/nk_pieces.rs nk_native_linked_smoke() calls real functions
from each crate, test nk_native_linked_real_calls.
