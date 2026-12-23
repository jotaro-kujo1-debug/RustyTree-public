# Leo crates — donor text, graded

Source: Brave Leo thread pasted by Mikal 2026-12-21. Saved untouched,
byte-for-byte as pasted. Donor text only — nothing here is wired in,
and nothing here is fixed in place. Glue goes around it or it stays
on the shelf.

## nt-adapter/ (crate 1)

`Cargo.toml` + `src/main.rs`, as pasted. TCP listener on port 9527,
dispatch table, handle table mapping u32 to Windows HANDLE, handlers
for registry key create/set/get, event create/op, file create/read/write.

### Grade

- **Request IDs 0–9 are invented.** The comment claims they "match the
  enum in server/protocol.def". They do not. Wine 12.0-rc2
  `server/protocol.def` has 310 @REQ requests, SERVER_PROTOCOL_VERSION
  998, 424 handle-typed fields. First contact is not a request at all:
  the server passes the thread request-pipe fd plus version via
  SCM_RIGHTS, then `init_first_thread` passes reply_fd/wait_fd as fds.
  A TCP byte pipe carries none of that, so a real Wine client dies at
  handshake before any registry call. (Same finding as pod/nt-adapter
  grading, commit 409643d.)
- **Wire layouts are invented.** Every handler's field offsets, the
  12-byte request header, the reply header, rootdir handle values
  (0x001c/0x0020/0x0024), and event op codes are made up. None match
  protocol.def struct layouts, variable-length data rules, or the
  fixed max-16-ints request shape.
- **`0.0.0.0:9527` bind violates the loopback rule.** RustyTree pod
  surfaces are loopback-only (127.0.0.1). This listens on every
  interface, unauthenticated, with registry-write and file-write
  handlers behind it. Never run as pasted.
- **Handle table is per-connection.** `main` creates a fresh
  `HandleTable` inside the accept loop, so handles do not survive a
  reconnect and are not shared between connections. Wineserver handles
  are per-process/thread state with lifetime rules; this is neither.
- **`CloseHandle` on an HKEY is wrong.** Registry keys close with
  `RegCloseKey` (imported, never used). `handle_close_handle` calls
  `CloseHandle` on everything, including keys from
  `RegCreateKeyExW`.
- **Pulse is wrong.** `PULSE_EVENT` does SetEvent then ResetEvent,
  which does not wake exactly the current waiters the way PulseEvent
  semantics require; waiters arriving between the two calls also see
  the signal. Race, not semantics.
- **Does not compile.** `cargo +stable check --target
  x86_64-pc-windows-gnu` (target installed, checked on a /tmp copy so
  the crate stays untouched): exit 101, 1 error, 0 warnings —
  manifest resolution fails first: windows-sys 0.59 has no feature
  `Win32_Networking_WindowsSockets` (real name:
  `Win32_Networking_WinSock`). Code errors behind that wall were not
  reached and are not counted.
- Also noted, unreached by compiler: REQ_OPEN_EVENT declared with no
  handler (falls to STATUS_NOT_IMPLEMENTED), WaitForSingleObject /
  INFINITE imported with no wait handler at all, unchecked slicing
  throughout (short message = panic), file offset read and ignored.

### Glue note

The working shape already in tree is `pod/nt-adapter/` (409643d):
guest adapter speaking the seat line protocol, real Reg/Event calls
in the mingw guest build, seat routes candidates when present,
fail-closed when absent, loopback only, prototype 10/10 PASS.
Leo's crate is donor text only until a real transport and handshake
exist — and the handshake problem is exactly why the seat protocol,
not the wineserver wire protocol, is the seam.

## transport/ (crate 2)

`Cargo.toml` + `src/main.rs`, as pasted. Unix socket
`/tmp/.wine-nt-transport` pumped to TCP `127.0.0.1:9527`, dumb
byte relay, no protocol awareness.

### Grade

- **Does not compile.** `~/.cargo/bin/cargo check` on a /tmp copy:
  exit 101, 3 errors. `UnixStream::into_split` and
  `TcpStream::into_split` do not exist in std (that is tokio;
  std way is `try_clone`), and `to_socket_addrs().next()` calls
  `.next()` on a `Result` — the iterator is inside the Ok.
- **Single-threaded accept.** `handle()` blocks in the accept loop
  pumping until disconnect, so a second connection is never
  accepted while the first lives. Wine is many threads/processes,
  each with its own server connection.
- **Wrong socket path.** `/tmp/.wine-nt-transport` is not Wine's
  socket. Real path is prefix device/inode-derived
  (`/tmp/.wine-<uid>/server-<dev>-<ino>/socket`) and
  ownership-checked; no Wine client will ever connect here.
- **Byte pipe cannot carry the handshake.** First contact passes
  fds via SCM_RIGHTS (thread request pipe + version, then
  reply_fd/wait_fd). TCP forwards bytes only, so even a fixed
  relay dies at handshake. Same wall as crate 1.

## display/ (crate 3)

`Cargo.toml` + `src/main.rs`, as pasted. TCP listener on port
9528, window create/destroy/geometry messages plus BGRA frame
buffers, blitted into X11 windows via x11rb.

### Grade

- **`0.0.0.0:9528` bind violates the loopback rule.** Listens on
  every interface, unauthenticated; anyone on the network can
  create windows and paint frames on the desktop. Never run as
  pasted.
- **Does not compile.** `~/.cargo/bin/cargo check` on a /tmp copy
  (x11rb 0.13.2 resolved): exit 101, 14 errors, 3 warnings.
  Unresolved imports `ChangeWindowAttributes` and `Xid` (real:
  `ChangeWindowAttributesAux`, xid types are plain u32 aliases),
  `ConfigureWindow` not in xproto (real: `ConfigureWindowAux`),
  `Pixmap::DEFAULT_DEPTH` invented (Pixmap is a u32 alias, depth
  is a u8 argument), `conn.screen()` does not exist (setup roots
  via `conn.setup().roots[screen_num]`), and every xproto request
  method (`create_window`, `put_image`, `copy_area`, `map_window`,
  `destroy_window`, `configure_window`, `create_pixmap`,
  `free_pixmap`, `change_attribute`) is out of scope because
  `x11rb::protocol::xproto::ConnectionExt` is never imported —
  `wrapper::ConnectionExt` is a different trait. Signatures behind
  that wall are also mismatched (create_window argument order,
  put_image/copy_area argument shapes, screen.root passed as a
  GC), unreached and not counted.
- **X11, not Wayland native.** RustyTree draws HWNDs to Wayland
  surfaces; this needs XWayland and inherits its limits. The
  working mirror shape in tree is ntview-wl / remotewin-style
  Wayland, not X11 blits.
- **No input back-channel.** Event mask asks for button/motion
  but nothing reads X events or sends input to the guest. Windows
  would paint and ignore clicks and keys entirely.
- **Full BGRA frames over TCP.** Every frame is w*h*4 raw bytes
  through a socket with a fresh pixmap alloc/free per frame. No
  damage regions, no shared memory, no dma-buf. 1080p60 is
  ~500 MB/s of copying for a slideshow-grade path.
- Also noted: unchecked payload slicing throughout (short message
  = panic), title via change_property32 with byte data,
  single-connection accept loop, windows map dropped on
  disconnect without destroying X windows.

## capture/ (crate 4)

`Cargo.toml` + `src/main.rs`, as pasted. Windows-side frame
grabber: FindWindowW by title, PrintWindow into a DIB section,
BGRA frames plus geometry over TCP to the display crate at
`10.0.2.2:9528`, 30fps loop, single window.

### Grade

- **Same fake windows-sys feature.** `Win32_Networking_WindowsSockets`
  does not exist in windows-sys 0.59 (real: `Win32_Networking_WinSock`),
  same invented name as crate 1. `~/.cargo/bin/cargo check --target
  x86_64-pc-windows-gnu` on a /tmp copy: exit 101, manifest resolution
  fails before any code is checked. Code errors behind that wall were
  not reached by the compiler and are graded by reading, below.
- **Imports from wrong modules.** `GetModuleHandleW` is in
  `Win32::System::LibraryLoader`, not `Win32::Foundation`;
  `WNDPROC` is in `Win32::UI::WindowsAndMessaging`, not Foundation;
  `CREATESTRUCTW` is in `Win32::UI::WindowsAndMessaging`, not
  `Win32::Graphics::Gdi`. `DIB_RGB_COLORS` is imported twice
  (once plain, once `as _`). Most imports are never used
  (BitBlt, GetDIBits, WNDPROC machinery, CaptureState struct).
- **EnumWindows closure cannot compile as a fn pointer.**
  `EnumWindows` takes an `extern "system" fn` callback; the pasted
  closure captures `found` by mutable reference, and capturing
  closures do not coerce to fn pointers. `found` is also typed
  `*mut HWND` where HWND is already a pointer type, the callback
  return type and LPARAM argument do not match the real signature,
  and the second argument passes a null pointer where an LPARAM
  integer belongs. The fallback path is dead code as written.
- **Framing mismatch with Leo's own display crate.** `send_msg`
  writes `msg_type`, then a length header of `4 + payload.len()`,
  then the payload. The display crate reads `msg_type`, then
  `payload_len`, then exactly `payload_len` bytes. Every message
  therefore over-reads by 4 bytes, eating the next message's type
  field; the stream desyncs on the first frame. Leo's capture and
  display crates cannot talk to each other as pasted.
- **PrintWindow is not DWM capture.** `PrintWindow` with
  PW_RENDERFULLCONTENT asks the window to paint itself into a DC;
  it is not Windows.Graphics.Capture and does not read DWM's
  composed surface. Hardware-accelerated, occluded, minimized, or
  non-cooperating windows return black or stale frames. The
  working mirror shape is WGC/remotewin-style capture of the
  composed surface, not a GDI repaint request at 30fps with a
  fresh DIB section allocated per frame.
- **`10.0.2.2` NAT assumption.** Hardcoded QEMU user-net gateway
  address for the host. RustyTree's pod is loopback-only with
  fixed hostfwd ports; there is no user-net NAT gateway in that
  shape, and a guest dialing out to a hardcoded host address is
  the opposite direction from the seat/hostfwd seam.
- **Single window, hardcoded `win_id = 1`.** One FindWindowW title
  match (exact title only, first match wins), placeholder 800x600
  geometry on the fallback path, destroy message sent after
  `capture_loop` returns on a stream already moved into it
  (use-after-move, another unreached compile error; `stream` is
  also borrowed mutably in `main` without being declared `mut`).
  No window enumeration, no popups/menus, no per-app process tree.
- **No input.** Nothing receives clicks, keys, or focus from the
  Linux side, matching the display crate's missing back-channel.
  Paint-only mirror of one window.

## Scripts + workspace (final paste)

`run.sh`, `build.sh`, `deploy-vm.sh`, `Makefile` at leo-crates/
root, as pasted. Workspace root `Cargo.toml` saved renamed as
`workspace-Cargo.toml` (rename noted here) so it does not turn
leo-crates/ into a live workspace and break per-crate checks;
content untouched.

### Grade

- **Socket path invented.** `SOCK="/tmp/.wine-$(whoami)-wine-server"`
  is not a path Wine ever uses. Real server socket is prefix
  device/inode-derived (`/tmp/.wine-<uid>/server-<dev>-<ino>/socket`)
  and ownership-checked. The symlink therefore points a file
  nobody opens at the transport socket; Wine ntdll connects to
  its real prefix socket and starts a real wineserver. Even if
  the path were right, symlinking only moves bytes — the
  SCM_RIGHTS fd handshake (thread request pipe + version, then
  reply_fd/wait_fd) cannot cross the TCP relay, same wall as
  crates 1–2.
- **`wineserver -k` without WINEPREFIX.** Kills the wineserver
  for the default prefix, not `$WINEPREFIX` (default
  `/tmp/test-wine` here). The test prefix's server, if any,
  keeps running; the user's real prefix server gets killed
  instead. Backwards and destructive to unrelated Wine state.
- **`pkill -f transport` / `pkill -f display` kill unrelated
  processes.** `-f` matches the substring anywhere in any
  command line on the machine. Any process with "transport" or
  "display" in its argv dies. No PID file, no exact match.
- **`cargo run --release` rebuilds on every launch.** run.sh
  recompiles/relinks transport and display each start (and
  `set -e` plus backgrounding hides build failure behind
  `sleep 1`), instead of running built binaries. SSD writes
  and startup latency for nothing; also assumes cwd is the
  workspace root for the relative manifest paths.
- **NAT + ssh/scp direction vs loopback rule.** `VM_IP`
  defaults to `10.0.2.15` (QEMU user-net guest), deploy scp/ssh
  into the guest as `Administrator`, adapter check probes
  `$VM_IP:9527` over the virtual NIC. RustyTree pod surfaces
  are loopback-only with fixed hostfwd ports; no LAN/NAT
  reachability, no ssh into guest, no Administrator account
  assumption. Combined with crates binding `0.0.0.0`, the
  pasted pipeline exposes unauthenticated registry/file/window
  injection beyond loopback. Never run as pasted.
- **target/ paths wrong for manifest-path builds.** build.sh
  builds with `--manifest-path nt-adapter/Cargo.toml` etc. but
  copies from `./target/...` at the root. Without a workspace
  root in place, each crate builds into its own
  `nt-adapter/target/`, `capture/target/`; with the workspace
  Cargo.toml in place it would be root `target/`, but then the
  Linux crates are workspace members too and the per-crate
  manifest-path builds share one target dir — the script
  assumes both shapes at once. The echoed
  `./target/release/transport` path is likewise wrong in the
  no-workspace shape. `cargo clean` in the Makefile has the
  same root assumption.
- **`sudo apt install` on Fedora.** Mikal's host is Fedora/KDE;
  apt does not exist there (dnf, package `mingw64-gcc`). The
  fallback branch also exits 0 after building nothing on the
  Windows side, so "=== Done ===" prints with no .exe files.
- Also noted: `wineboot --init` output discarded, `nc -z`
  probe only warns then launches anyway, cleanup kills cargo
  wrapper PIDs (child binaries can outlive), `rm -f` of socket
  paths without ownership check, deploy backgrounds ssh with
  no readiness check or log, `C:/wine-nt/` assumed to exist
  for scp.

## Full set summary

Four crates, three scripts, one Makefile, one workspace file.
**0 of 4 crates compile as pasted:**

- nt-adapter: exit 101, fake windows-sys feature name; behind
  it, invented request IDs/layouts vs protocol.def 310
  requests / version 998 / SCM_RIGHTS handshake.
- transport: exit 101, 3 errors (`into_split` does not exist
  in std, Result `.next()`); single-thread accept, wrong
  socket path, byte pipe cannot carry fd handshake.
- display: exit 101, 14 errors (invented x11rb types/methods,
  wrong trait); `0.0.0.0` bind, X11 not Wayland, no input.
- capture: exit 101, same fake feature; wrong-module imports,
  EnumWindows closure, framing mismatch vs Leo's own display
  crate, PrintWindow not WGC/DWM, single window, no input.

Shape vs APIs: the architecture Leo was dragged to is the
right shape — NT kernel in the VM as authority, thin adapter
decoding to real Reg/Event/file calls, Linux draws the
window. That is RustyTree's seat + guest arm + mirror, and
the working pieces already in tree are `pod/nt-adapter/`
(409643d, seat protocol, 10/10 PASS), the google-seat
dispatch, and ntview-wl/remotewin-style Wayland mirroring.
Every concrete API, ID, layout, path, and bind address Leo
supplied is invented or wrong, and its own halves do not
frame-sync with each other. Donor text only, on the shelf,
nothing wired in, nothing fixed in place.
