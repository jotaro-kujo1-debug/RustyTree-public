# Rust VMM GuestMemory / VolatileSlice / seccomp — pattern

Pattern only (Firecracker/rust-vmm shape, Apache-2.0/BSD components
vary; audit before any code use). Container: no /dev/kvm, TCG only,
no VMM proof claimed.
- GuestMemory: checked GPA->host translation, region bounds,
  overflow-checked offset+len, no raw pointer from guest values.
- VolatileSlice: guest memory is volatile/hostile; copy in/out with
  bounds, never hold &mut across guest mutation, validate after copy
  (TOCTOU), length-prefix caps before allocation.
- Guard: RAII slice guard releases mapping/ref exactly once,
  generation/epoch tag, stale guard fails closed.
- Seccomp boundary: VMM/device threads least-privilege syscall
  allowlist, separate thread per device/channel, no seccomp in
  membrane app path hot loop; supervisor mediates escalation.
- RustyTree: strings stub boundary + paravirt mux offsets use same
  checked-copy discipline; NK/heart truth, Norns cache knowledge.
