# pod-weave

Useful complete pieces from the relayed Google AI Mode inverted-virt
copy boxes, lifted into RustyTree glue (own Rust, std only, no
upstream LiberNT/NekoNT work, no RAIL). See
donors/google-ai-inverted-virt.md for credit, primary sources, and
which copy-box pieces were stubs and stayed out.

Woven:
- ivshmem/shared frame header (magic NTfb, seqlock sequence,
  width/height/stride/format) + validated crop reader with correct
  negative-origin clamping.
- SCM_RIGHTS fd handoff over AF_UNIX (sendmsg/recvmsg,
  MSG_CMSG_CLOEXEC, MSG_CTRUNC rejected).
- wl_shm viewer buffer spec matching existing ntview-wl
  (XRGB8888, stride = width*4, double-buffer pool offsets).
- Guest-agent protocol dispatch shape: length-prefixed binary
  PodRequest/PodResponse, handler trait, honest not-wired errors.

Not woven (stubs in the copy boxes, labelled): SUD trap skeleton,
NT dispatch table, TEB/PEB GS, ntsync wait path, DXGI capture
(unchecked COM, full-frame CPU copy), App-V/UE-V PowerShell guest
calls. No fake success anywhere: unwired requests return Error.

Proof: cargo test (pixel crop, fd roundtrip, protocol roundtrip),
cargo run (PASS lines + crop PPM).

## USB pod-as-wineserver/kernel seat (2026-12-21)
Mikal priority: pod as wineserver/kernel off USB (Google MORE).
`src/usb_wineserver.rs`: USB root layout pod/profile/state/frame,
manifest (kernel_seat=wineserver, vsock CID3:5000, ivshmem frame,
profile preserved, rail=off refused if on, anti_cheat=blocked),
stateful WineServerSeat handler (HWND allocation, window list,
clipboard, App-V mount set, UE-V profile check, input queue),
checksummed seat state persisted on USB root, QEMU launch plan
(virtio drive + ivshmem-plain + vhost-vsock guest-cid=3 +
restrict=on net, no hostfwd/RAIL). LaunchProcess records seat
window only; no process/guest faked.
Proof: scripts/usb-pod-wineserver-proof.sh — cargo test 9 passed,
real run USB-POD-WINESERVER PASS membrane, frame_seq=200.
Exact blocker: guest kernel-pod image absent
(pod/kernel-pod.img on USB root); guest boot/win32k not proven.
