# nornnt-llm — the Norn's cognitive organ

A helper crate inside the orakernel/RustyTree codebase. It is the Norn's
cognitive organ: a shared tiny local model (Qwen2.5-Coder 1.5B via
Ollama) that a Norn consults on unfamiliar failures.

## Identity

NORNNT IS RUSTYTREE. One project, one subsystem. This crate is a helper
the Norn uses, part of the subsystem. It is NOT a separate runtime, NOT
a separate AI management layer, NOT a separate "NornNT project." The
model is an ORGAN of a Norn, and the Norn is an adaptive component
WITHIN the RustyTree subsystem.

## What it is

- `OllamaClient` — a minimal std-only HTTP client for a local Ollama
  server (one instance shared by all Norns: one shared model,
  multiple Norn minds). Returns `Unavailable` when the organ is
  offline; the Norn then falls back to its own brain.
- `Retrieval` — keyword retrieval over the subsystem source
  (`src/heap.rs`, `src/teb.rs`, `src/dllmain.rs`, `src/pe.rs`,
  `src/sud.rs`, `src/ntshim_impl.rs`, `ourdlls/`, ...). Selects the
  excerpts relevant to a failure. Never dumps whole files.
- `CrashRecord` — a failure in the Grendel's footprint shape (API,
  expected vs actual, args, history, Linux op underneath, source
  locations, repro test). Mirrors `norn_trace::Grendel` (which lives
  in the orakernel binary crate and cannot be a dependency here).
- `Discovery` / `DiscoveryStore` — the Norn's episodic memory: a
  failure signature -> the model's diagnosis + proposed test.
  Persisted alongside the Norn's own save() bytes.
- `HybridNorn` — a Memory Norn + its episodic memory + its model-call
  count. `recognize()` answers from memory (no model call).
  `investigate_with_model()` wakes the organ once, stores the
  discovery, and reinforces the Norn's brain. `save()`/`load()`
  persist the Norn + discoveries together.

## What it is NOT

- It does not modify the NanoKernel core (src/) or the Norn crates
  (nornnt, nornnt-sync, nornnt-mem). Those crates never depend on
  this one. The model client is used by the test harness only.
- It does not give the model write access to the repo. The model
  investigates, explains, proposes. The verifier and tests decide.
- It does not load a separate model per Norn. One Ollama client,
  one model, shared.

## The experiment

`src/bin/hybrid-norn-test.rs` runs the four-way comparison on the
msvcrt DllMain crash (the current Notepad blocker):

- (a) What the Norn recognizes WITHOUT the model.
- (b) What the model discovers.
- (c) What the Norn remembers afterward.
- (d) Whether the Norn recognizes the same failure independently
  next time (without calling the model).

Plus the Ollama-down fallback: the Norn must keep functioning with
the organ offline.

Run on the box (from the orakernel repo root):

    cargo run -p nornnt-llm --bin hybrid-norn-test

or from this crate dir:

    cargo run --bin hybrid-norn-test

The model is `qwen2.5-coder:1.5b` via Ollama at 127.0.0.1:11434.
No other model is pulled. Prompts are kept small (retrieval
excerpts only) because the GPU has 3 GB VRAM.
