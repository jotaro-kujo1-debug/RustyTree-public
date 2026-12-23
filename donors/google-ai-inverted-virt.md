# Google AI Mode inverted-virt copy boxes (relayed design)

- Status: pattern_only, woven 2026-12-21 into `pod-weave/`
  (own Rust implementation, std only, no code copied verbatim,
  no upstream LiberNT/NekoNT work, no RAIL)
- Source: Google AI Mode conversation relayed by Mikal
  2026-12-21 (windows-in-userspace / inverted virtualization,
  sections 1-36+). Relayed AI text is design input, not proof;
  every woven piece was re-implemented against primary APIs and
  proven by real buffer/fd/pixel tests in this repo.
- License: no license claimed on relayed AI output; RustyTree
  code MIT/Apache-2.0. Credited here per Mikal's order not to
  leave useful code sitting in page copy boxes.

## Primary sources (verified 2026-12-21)

- Wayland wl_shm format enum (argb8888=0, xrgb8888=1,
  premultiplied alpha, B,G,R,A byte order little-endian):
  https://wayland.freedesktop.org/docs/html/apa.html
- QEMU ivshmem-plain + memory-backend-file share shape:
  https://people.redhat.com/pbonzini/qemu-test-doc/_build/html/topics/pcsys_005fother_005fdevs.html
- SCM_RIGHTS fd passing semantics (OwnedFd, truncation policy,
  stream framing caveat): https://docs.rs/unix-ancillary/latest/unix_ancillary/
- Existing ntview-wl in this repo: wl_shm_pool over memfd,
  XRGB8888 buffers, stride=width*4, seqlock word [14].

## Woven (useful complete pieces only)

- Shared frame header/crop (`pod-weave/src/lib.rs`): magic
  0x4E544642, sequence/width/height/stride from the copy box,
  fixed with seqlock sequence (odd = writer mid-frame, reader
  rejects), explicit pixel format, checked lengths, and crop
  clamping by intersection (copy-box cropper shifted negative-
  origin crops; here destination offset shifts, pixels don't).
- SCM_RIGHTS fd handoff (`pod-weave/src/fd_handoff.rs`):
  sendmsg/recvmsg, one fd + metadata, MSG_CMSG_CLOEXEC,
  MSG_CTRUNC rejected. Real socketpair roundtrip test proves
  shared open-file-description offset.
- wl_shm viewer spec: buffer/pool sizes and offsets matching
  ntview-wl (XRGB8888 default; Argb8888 carried for cursor/
  alpha surfaces). Viewer itself not duplicated -- ntview-wl
  already presents; this is the contract a pod frame feeds.
- Guest-agent protocol dispatch: PodRequest/PodResponse shape
  (Ping, App-V mount/unmount, UE-V sync in/out, LaunchProcess,
  DropFiles, GetWindows, clipboard, SendInput, Shutdown),
  length-prefixed binary framing, handler trait. Default
  handler answers Ping and errors honestly on the rest.

## Not woven (stubs/skeletons in the copy boxes, labelled)

- DXGI Desktop Duplication capture: unchecked COM results,
  leaked interfaces, full-frame CPU copy sold as zero-copy,
  asserted IVSHMEM IOCTL. Needs a real guest + driver to prove;
  not faked here.
- SUD trap skeleton (4 args, no PE/TLS), NT dispatch table
  (3 syscalls), TEB/PEB GS structs, ntsync wait path: prose/
  skeleton only. NekoNT ntlayer already does the real SUD work.
- App-V/UE-V via guest PowerShell, vsock guest agent, Venus
  WDDM claims: unproven, boot/RAM figures unsourced in the
  relay. Pod stays kernel room only; no RAIL/FreeRDP seamless
  (dropped per Mikal 2026-12-21).

## Proof (membrane/container, not PC)

- `cargo test` in `pod-weave/`: 5 passed (frame header/seqlock,
  pixel-exact crop incl. negative origin, wl_shm spec, protocol
  roundtrip + honest dispatch, SCM_RIGHTS fd roundtrip).
- `cargo run`: FRAME PASS seq=100 96x64 crop=56x34 copied=1904,
  FD-HANDOFF PASS, PROTOCOL PASS. Crop image:
  docs/proof/pod-weave-crop.png
- Folder/devmgmt/paint/acceptance legs: see lane report;
  no shell/root script changes in this weave.

## MORE rounds: Norn brain (2026-12-21)

Typing MORE in Ask anything + send produced nt-norn rounds
(brain/genetics/telemetry/vsock/healer/commands/avatar/audio/
hand-cursor, then jealous Clippy). Woven: `nt-norn/` brain
core only -- Chemical/Drive/Action/Dendrite, inject_telemetry
(pod frame FPS + vsock latency + HWND + RSS), tick argmax,
speak, reward/punish feedback. Own Rust, std only,
deterministic xorshift RNG; no rand/serde/eframe/rodio deps.
Learning rule woven with existing nornnt stw/ltw shape.
Jealous Clippy explicitly rejected by Mikal ("I don't want a
jealous Clippy") -- not woven. Avatar/audio/hand-cursor/
genetics/healer/commands not yet woven; telemetry inputs are
caller-supplied measurements, brain touches no hardware.
Proof: `cargo test` in nt-norn/ 6 passed (pain complains,
good pod no pain, reward strengthens / punish weakens, decay,
determinism, fatigue shrink/sleep); `cargo run` NORN PASS.
