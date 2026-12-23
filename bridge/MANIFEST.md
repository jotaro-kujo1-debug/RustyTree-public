# bridge/ — best-of-four cherry-pick, glue only

Direction (Mikal, 2026-12-21 voice): cherry-pick the best of LSW,
WinApps, WinPodX, WinBoat; Rust preferred; userspace/NK deeper
integration later; fastest usable path wins. Thin VM is fine — the
bridge pod IS the thin VM shape; no contorting to avoid VM-ness.

## What came from where (shape/idea vs code)

| Piece | Source | What was taken | Code copied? |
|---|---|---|---|
| rt-pod | Muse's own pod (`pod/rustytree-pod/`, commit 874cd29) | pod.sh guard, fixed loopback ports 8005/8007, backup/restore | No — wrapper calls pod.sh |
| rt-apps | WinApps (winapps-org/winapps, AGPL-3.0) | Shape: per-app RemoteApp windows, menu .desktop entries, manual-backend config idea | No — argv built from FreeRDP's documented flags |
| rt-agent | WinPodX (kernalix7/winpodx) | Shape: guest agent answering health/apps/launch, agent port 8765 | No — wire format is our seat protocol (pod/nt-adapter) |
| GUI | WinBoat (TibixDev/winboat) | Shape: buttons in a window instead of terminal commands | No — existing pod GUI extended |
| Display/GPU core (later) | LSW (accel-virt/remotewin, avgpu) | Native Wayland mirror + avgpu GTX 1060 path is the long pole; RDP windows stand in, labeled stand-in, until it lands in the pod | No |

Licenses: WinApps AGPL-3.0, WinBoat GPL-3.0, WinPodX and LSW per
their repos — credited here; no code from any of them is in this
tree. FreeRDP (Apache-2.0) is invoked as an external binary, not
linked. No Microsoft binaries anywhere in bridge/.

## Crates

- `rt-pod` — pod control over pod.sh. Guard semantics preserved by
  construction: one logic path. Fresh install still needs typed
  FRESH + backup first; the wrapper cannot feed stdin to bypass it.
- `rt-apps` — app manifest, FreeRDP RemoteApp argv against
  127.0.0.1:8005, .desktop generation. User from
  `~/.config/rustytree-bridge/bridge.conf`; password only from
  `$RT_BRIDGE_PASSWORD`, else FreeRDP prompts. Keyring lookup is a
  named TODO, not faked.
- `rt-agent` — guest agent line-protocol client (OK/ERR replies,
  same as pod/nt-adapter seat protocol), 127.0.0.1:8765,
  fail-closed when absent. Guest-side agent binary is not built
  yet; host side proves the contract and refuses cleanly without it.
- `rt-bridge` — CLI: status, apps, launch <app>, desktop-entries,
  pod <cmd>. Plain output, exit 0/1/2.

## Loopback audit

No crate binds a socket. rt-agent connects to 127.0.0.1:8765 only
and refuses non-loopback addresses. rt-apps refuses non-loopback
RDP addresses. 0.0.0.0 appears only in refusal tests.

## Membrane vs PC-proven

Membrane (container): cargo test, rt-bridge status/apps/launch
dry-run/desktop-entries against fixtures/, GUI apps endpoint.
Not PC-proven: pod boot, Windows install, RemoteApp window paint,
guest agent answering, KDE menu click. Those are Mikal's PC run.
