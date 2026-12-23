# app-split — application splitter membrane

Mikal order 2026-12-23: take the execution part of the application,
hand the parts Linux always fakes into the VM with the Windows
kernel, keep the parts Linux can do on the Linux side. One process,
split into two pieces, remerged when the Windows-kernel side
finishes its part, over a little channel.

## Shape

- Genuine-shape Nt stubs (`mov r10,rcx; mov eax,SSN; syscall; ret`)
  in a guest exec range trap through the existing windroid-seam
  inverted-seccomp trap (`../windroid-seam/`, own code, winDroid MIT
  pattern credit there). Reused, not rewritten.
- `rt_appsplit_route` is the splitter: a per-SSN route table.
  LOCAL routes (system time, process id) are answered Linux side in
  the calling process. GUEST routes (registry-shaped create / set /
  query / close key) are marshalled copy-in/copy-out over a real TCP
  loopback channel.
- `guest_answerer` is the far end: a separate process holding
  registry-shaped truth in its own memory, issuing raw guest
  handles. **Membrane stand-in for the VM Windows kernel — not a VM,
  not NK.** The router translates guest handle <-> host handle
  (`0xA5000000|slot`); the caller never sees the raw guest handle.
- Return value and output buffer remerge into the same host caller
  process; execution continues there. One process identity.
- Unknown SSN: `STATUS_NOT_IMPLEMENTED`. Channel down:
  `STATUS_PIPE_DISCONNECTED`. Closed translated handle:
  `STATUS_INVALID_HANDLE`. No zero placeholders, no silent local
  fallback for guest routes.

## Run

`./build.sh` — builds guest + test to `/tmp`, starts the guest
answerer on `127.0.0.1:${RT_APPSPLIT_PORT:-27361}`, runs the host
test, prints the guest log. Membrane SSNs are chosen for this seam,
not claimed as real Windows syscall numbers.

## Limits (exact)

Membrane guest process, not VM/NK; no genuine DLL yet (stub range is
mmap membrane); pointer coherence by copy, not shared VA; wire is
native-endian loopback only; async/callbacks unwired; route table is
static per-SSN, no per-app profile yet.

## Next piece

Same router/channel into the Mikals guest seat answerer as a service
(far end becomes the real guest), then one genuine ntdll stub
through the split.
