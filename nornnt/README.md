# nornnt — NornNT core library

A Norn is an artificial-life creature (after the Creatures game: a small
neural brain, biochemistry, and a ~10 KB digital genome) wrapped around a
real Windows subsystem component. The Norn does NOT replace the Windows
code — it observes execution, manages its wrapper, learns from outcomes,
and adapts how that subsystem integrates into the Linux-backed
environment.

This crate is a pure library with no runtime dependency on `orakernel`:
`ApiEvent`s in, `NornDecision`s out. The root runtime depends on this crate;
the live pre/post-dispatch glue is in `src/norn.rs`.

## Layout

- `lib.rs` — `ApiEvent`, `NornDecision`, the `Norn` trait, lobe/subsystem ids.
- `genome.rs` — the genome: header (`NORN` magic, version, moniker,
  generation, subsystem, flags) + lobe genes + drive genes + biochemistry
  + mutation genes. Hand-rolled little-endian serialization, no crates.
- `brain.rs` — live brain state: cells (0-255 activations), dendrites
  (susceptibility / STW / LTW / strength), spreading activation, Hebbian
  reinforcement (`stw = ltw + (susceptibility/255) * reinforcement`),
  STW decay toward LTW, LTW consolidation.
- `svrule.rs` — simplified SVRule interpreter: 16 entries x 3 bytes
  (opcode, operand, value), after the Creatures SVRule layout.
- `drives.rs` — the six drives: curiosity, competence, sociability,
  discovery, satisfaction, rest.
- `biochem.rs` — chemicals with half-life decay.
- `verifier.rs` — invariants that approve/reject a Norn's proposed
  decision before it reaches the runtime.
- `registry.rs` — which Norn owns which syscall, DLL-load export index
  (the "documentation sense"), and the inter-Norn social channel.

## Test

```
cargo test -p nornnt
```

## Sources

- openc2e (github.com/openc2e/openc2e) — genome parsing, brain
  lobe/dendrite structures, SVRule interpreter, biochemistry tick loop.
- creatures.wiki — MFC serialized data (CBrain/CGenome layouts), Brain
  (SVRule opcode table, dendrite weight formulas).
- GEN File Format doc (lisdude.com) — `dna3` cookie, `gene` delimiters,
  brain lobe/tract gene layouts, SVRule 16x3-byte entries.
