# Norn cache sync (the slice)

Stored Norn knowledge, synced through this private repo so a
`git pull` carries what the Norns learned to the runtime, and a
heartbeat/free-token lane can keep learning on the same slice.

## Shape

```
NK oracle + membrane run (real program, real pixels)
  -> tools/rt_cache_sync.py export-result <result.json>
  -> cache/entries/<program>-epoch<N>-<record>.json
     cache/manifest.json            (committed, diffable)
  -> git pull (other machine / heartbeat lane)
  -> tools/rt_cache_sync.py apply --epoch <current>
       verifies manifest + entry hashes, quarantines stale
       epochs, atomically installs to
       ~/.cache/rustytree/norn-cache/
  -> tools/rt_cache_sync.py check --program ... --epoch ...
       --dep ... --record-hash ...
       exact match = knowledge current; miss (exit 3) =
       fall back to NK/heart, never serve on near knowledge
```

## Rules

- Knowledge, not authority. An entry cannot widen what the
  membrane serves; the Rust supervisor still gates every knock
  on epoch + dependency hash + launch binding.
- No Microsoft binaries, hives, fonts, icons, product
  identifiers, secrets, handles, tokens, or activation material
  ever enter an entry. The exporter refuses absolute paths,
  binary artifacts (including opaque `.brn` blobs), forbidden
  keys, `heart_backed` claims, and session-complete claims its
  own process list denies.
- A `.brn` brain file is a local runtime artifact regenerated
  from knowledge. The synced form is JSON so review shows
  exactly what a Norn learned.
- Stale epoch = quarantine on apply, not silent serve.
  Dependency or record mismatch = NK/heart fallback.
- Only proven runs export (`ok=true`); unproven knowledge does
  not sync.

## Heartbeat lane contract

A background lane working this slice: pull, `verify`, run one
bounded learn/serve step, export only on a real proven run,
commit entry + manifest together, push. It questions wording
that looks wrong instead of acting on it, and it never touches
the user's PC/VM.
