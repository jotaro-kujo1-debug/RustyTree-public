# Desktop Integration — investigation + minimal design

## Findings in the build VM (2026-10-28, verified by inspection)

| Check | Result |
|---|---|
| `WAYLAND_DISPLAY` | unset |
| `DISPLAY` | unset |
| `XDG_SESSION_TYPE` | unset |
| weston / Xwayland / sway / kwin_wayland / mutter | all MISSING |
| Xvfb | present (`/usr/bin/Xvfb`) |
| Wayland client libraries (`libwayland-*`) | none found in `/usr/lib/x86_64-linux-gnu` |
| X11 libraries | `libX11.so.6`, `libX11-xcb`, `libGL`/`libGLX` (Mesa) present |

Conclusion: **no Wayland compositor and no X server is running** in
this VM; only Xvfb (a headless X server, usable for off-screen
testing) and X11/GL client libraries exist. Any GUI backend work must
either target Xvfb/X11 first or bring up a compositor. No GUI code
was written on the basis of these findings; the `gui` module holds
the backend trait and stubs only.

## Minimal design (not implemented)

1. **Native window backend** (`gui::WindowBackend` trait): create a
   native top-level window, pump native events, destroy the window.
   First target: X11 via Xvfb (libraries present); Wayland
   (`xdg_toplevel`) second, once a compositor and client libraries are
   available.
2. **Input handling**: native key/pointer events map to Win32
   messages (`WM_KEYDOWN`/`WM_KEYUP`, `WM_MOUSEMOVE`, button
   messages). The `WindowEvent` enum in `gui.rs` is the mapping
   surface.
3. **Window lifecycle**: create → show → event pump → close-request →
   destroy. `WM_CLOSE`/`WM_DESTROY`/`WM_QUIT` semantics map onto the
   native close path; `DestroyWindow` ordering follows the Win32
   lifecycle, not the native one.
4. **Win32 message-loop mapping**: `GetMessage`/`PeekMessage` block on
   / poll the native event queue; `DispatchMessage` routes to the
   window procedure; `TranslateMessage` handles keyboard translation.
   The loop cannot run until an execution harness exists (ladder
   stage 3), so the loop is a stub (`run_message_loop_stub`).

## Explorer.exe

Explorer.exe stays **optional**. It is not required for a message box
or for the ladder, and no work on it is planned. If a shell/desktop
surface is ever wanted, it is a separate project phase with its own
blocker analysis.

## Security note

The window backend must run inside the same Linux user-space
boundaries as everything else: no privileged helper, no global host
changes. Wayland's per-client isolation is preferred long-term; X11
via Xvfb is a test convenience, not a security claim.
