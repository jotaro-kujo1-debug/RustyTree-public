# Aya (aya-rs/aya)

- URL: https://github.com/aya-rs/aya
- License: MIT OR Apache-2.0 (verified README/Cargo.toml via search 2026-12-13); eBPF-side template code GPL-2.0-or-MIT
- Status: pattern_only
- Mapping: candidate loader if/when eBPF observer is built (container/VM first, never straight on Mikal PC); nothing built, no code copied
- Blocker: needs privileged loader + kernel BPF; container has no such access; observer-only scope
- Pieces: pure-Rust eBPF loader/library, no libbpf/bcc, libc syscalls only, aya-ebpf program crates, BTF portability, maps, async integration
- Jobs: future Tier-0 eBPF observer
