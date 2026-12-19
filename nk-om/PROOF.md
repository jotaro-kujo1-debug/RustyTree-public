# nk-om Friday proof (2026-12-18)

Weekend punt plan, DeepSeek-graded: vendor nk-object substrate, std
adapter, unixlib table, NtQueryObject basic/name allowlist. Wine 12
base for the link step; this proof is the .so + C caller, not a Wine
run. Neko local mode, not NK heart-backed, no guest/ISO.

## Vendored (sources unmodified, diff vs donors/code/jgarzik-nk/lib clean
## except Cargo.toml workspace fields made concrete, nk-ntabi dev-deps dropped)
- third_party/nk-object (lib/object: tree.rs, handles.rs, query.rs, ...)
- third_party/nk-rtl, third_party/nk-ntabi, third_party/nk-pod (its deps)
- MIT, version 0.11.0, edition 2024

## Adapter
- nk-om: Mutex<State{Tree, Handles}>, std allocator, Arc<Object> bodies,
  panic=abort release, cdylib+rlib
- __wine_unix_call_funcs[4]: init, insert_test, query_object, close
- Allowlist: info class 0 basic / 1 name only; else STATUS_NOT_SUPPORTED
  (0xc00000bb) for Wine fallback. descriptors.rs unused.

## Numbers (seat RAM-tight, -j1)
- cargo test -p rustytree-nk-om: 3 passed (handle insert/lookup/close,
  session namespace, query basic/name allowlist), 8.9s
- cargo build --release --features unixlib-table: 7.5s,
  librustytree_nk_om.so 5.5M (feature is opt-in only; default build
  must not export __wine_unix_call_funcs — it collides with ntdll's
  dispatch table when the staticlib links into ntdll.so)
- C caller (nk-om/proof/caller.c, dlopen table):
  init 0x00000000; insert 0 handle=0; query basic 0 ret=56
  granted=0x1f0001; query name short 0xc0000004 ret=82;
  query class2 0xc00000bb; close 0; close again 0xc0000008; exit 0

## Next (weekend order)
1. Link into Wine 12 tree as dlls/nk_object unixlib, route
   NtQueryObject basic/name, compare dlls/ntdll/tests/om.c
2. Token session-id probe (Wine server keeps TOKEN_ADJUST_DEFAULT check)
3. Session \Sessions\<id>\BaseNamedObjects open-directory allowlist
4. Registry test key last
