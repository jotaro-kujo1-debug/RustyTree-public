# Tetrahymena nuclear dimorphism — pattern card (2026-12-14)

Pattern only, no code. Relevance: RustyTree binucleate shape —
which nucleus is truth, which is the working copy, and how the
working copy is regenerated without corrupting truth.

## Biology (Tetrahymena thermophila)

- **Micronucleus (MIC):** diploid germline genome. Transcriptionally
  silent during vegetative growth. The archive: complete, faithful,
  not used for day-to-day expression.
- **Macronucleus (MAC):** somatic working genome. Polyploid
  (~45 copies), chromosomes fragmented into ~200 gene-sized pieces,
  transcriptionally active — it runs the cell day to day.
- **Conjugation:** MIC undergoes meiosis; a new MAC develops from a
  MIC copy with programmed DNA elimination (germline-limited
  sequences removed) and chromosome rearrangement/fragmentation.
  The old MAC is destroyed.
- **Amitosis:** MAC divides without mitotic fidelity — copy numbers
  drift between daughter cells. Somatic MAC changes are not
  inherited through the germline.

## Mapping to RustyTree

| Tetrahymena | RustyTree |
|---|---|
| Micronucleus, silent archive | NK/heart truth: genuine hives/DLLs/session, authoritative, not on the hot path |
| Macronucleus, fragmented polyploid working copy | Membrane + Norn cache: per-door fragmented entries, many copies, runs programs day to day |
| DNA elimination in MAC development | Never-guess doors (identity/secrets/consent/activation) eliminated from cache by construction — they cannot be expressed membrane-side |
| Rearrangement/fragmentation | Full NK execution path fragmented into per-door cache entries with epoch/dep binding |
| Old MAC destroyed at conjugation | Epoch bump: stale cache quarantined/demoted, regenerated from NK truth, never patched forward as authority |
| Amitotic drift | Cache copies drift/poison locally; hash/epoch mismatch = Grendel, fall back to MIC (NK ack), somatic error never writes back to heart |
| MIC silent but indispensable | NK headless, rarely consulted, but every served door and promotion traces to it |

## What it adds / doesn't

- Adds a regeneration discipline name: cache is a MAC — disposable,
  regenerable from NK, fragmentation is a feature (per-door entries),
  elimination list is explicit (never-guess set).
- Already implemented pieces match: cache `observed_demoted` import,
  epoch/dep exact-match gate, stale quarantine, NK served-door ack
  as MIC consultation, knowledge-not-authority.
- Does not add mechanism: no new wire, no new authority. Analogy
  must not be used to claim membrane serve is heart-backed — MAC
  expression is still not germline truth.
- Failure mode it names: treating MAC drift as inheritance (cache
  write-back into heart truth) — prohibited, same as somatic
  mutation not entering the germline.

Grade: A- topology (archive vs working copy, elimination,
regeneration), F mechanism (biology supplies no protocol).
