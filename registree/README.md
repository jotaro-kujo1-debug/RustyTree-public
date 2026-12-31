# Registree Heart — membrane

Registry + tree. The always-alive user, in membrane form.

## Shape

- `broker/` — Go. Owns session truth: hash-chained journal of tiny state
  records, session registry, HMAC launch tokens, window-create requests
  held open until an NT answerer replies. Bulk data never enters it.
- `rust-worker/` — Rust, std-only. NT-answerer seat: answers held
  window-create requests with class/style/session truth.
- `guest-answerer/` — C#/.NET. The same answerer seat for inside
  LiberNT/Windows, where registry and Win32 are native.
- `control-client/` — Node. Phone/control-window seat: state query and
  launch token over the same frame protocol the hosted space will speak.
- `scripts/integration.py` — end-to-end membrane proof with journal replay
  across a broker restart.

Go and Rust are separate processes over a socket, not cgo. Window creation,
profile deltas, heartbeats, and launch tokens are tiny records; either side
can crash, restart, and replay the journal without taking the user down.

## The core move

CreateWindowEx does not complete when the host asks. The broker holds the
request, forwards it to the NT answerer seat, and only the answer completes
it. The guest never owns the HWND. No answerer connected means an honest
error, never a fake window.

## Proof status

Membrane only. `established=false`. No guest, no HWND, no pixels, no PC
touched. Not driver-ready, not fully built. GitHub Actions runs Go tests,
Rust tests, the C# build, the integration proof, and broker cross-compiles
for linux/amd64, linux/arm64, and windows/amd64.
