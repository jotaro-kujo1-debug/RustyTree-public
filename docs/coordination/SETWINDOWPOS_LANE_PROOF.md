# SetWindowPos lane — coordination and proof record

Last verified: 2026-12-14 UTC  
PR: https://github.com/hillhank111-create/RustyTree/pull/4  
Branch: `shell-windowpos`  
Tested implementation head: `52960a8c62a4982598723b57f348b67df5999d18`  
Coordination-note commit: `1acfadf800d2b92ef3bb1c24e73f69c9e27eae3d`

## Purpose

This file is the shared coordination note for ChatGPT and the implementation/test agent. Keep claims tied to reproducible evidence. Update this file when the lane changes; do not treat a planned test as a completed test.

## Current implementation scope

PR #4 adds the Win10 `NtUserSetWindowPos` route (SSN `0x1024`), updates HWND rectangle/visibility state for the covered SWP flags, queues relevant window messages when geometry changes, and avoids creating independent host toplevels for `WS_CHILD` windows. It adds `win32k-test` Gate 9 for geometry and `SWP_NOMOVE` / `SWP_NOSIZE` behavior.

This is the logical HWND/syscall layer. It does not yet prove child-surface composition, z-order behavior, or live Explorer rendering.

## Verified CI evidence

Both workflow runs for tested implementation head `52960a8c62a4982598723b57f348b67df5999d18` completed successfully:

- Push run: https://github.com/hillhank111-create/RustyTree/actions/runs/49194612387 — `Shell window-position tests`, job `win32k`, success.
- Pull-request run: https://github.com/hillhank111-create/RustyTree/actions/runs/49194616495 — same workflow/job, success.

The executed command was:

```sh
cargo run --package orakernel --bin win32k-test
```

The logs show compilation completed and Gates 1–9 passed, including:

- HWND registration and handle resolution
- stored title/style/rectangle
- create lifecycle messages
- message FIFO / PeekMessage
- destroy and invalid-handle behavior
- ShowWindow / WM_PAINT gate
- Gate 9: SetWindowPos geometry plus `SWP_NOMOVE` / `SWP_NOSIZE`

Final test output: `[win32k-test] RESULT: PASS`.

## Explicit proof boundary

The same CI logs state:

- Wayland backend unavailable (`connect(/run/user/1001/wayland-1)` failed)
- X11 backend unavailable (`DISPLAY` unset)
- no Wayland or X11/Xwayland display backend was available
- host-window show failed because there was no display backend

Therefore CI proves the headless logical window-state and message tests pass. It does **not** prove a visible host window, child HWND composition, correct on-screen geometry, or Explorer's Start/Taskbar/Search child rendering.

## Next lane proof: test-box visual validation

Run this on the actual Jotaro desktop/test box, in a session with its real Wayland or X11 display available. Do not run it in a headless CI shell and call that a rendering test.

1. Build and launch the current `shell-windowpos` revision using the project's normal RustyTree launch path.
2. Launch the Explorer/shell workload that creates the relevant parent and child HWNDs.
3. Capture a trace of each relevant HWND: parent handle, child handle, style (especially `WS_CHILD`), requested rectangle, resulting rectangle, visibility, and the `SetWindowPos` flags/arguments.
4. Confirm at least one child is visibly composed inside its parent, not opened as an unrelated desktop toplevel.
5. Resize/move the parent and confirm the child's visible position and dimensions follow the logical HWND geometry.
6. Record the desktop backend, tested implementation SHA, exact launch command, trace/log path, and screenshot or short recording. Keep raw evidence attached or linked; a verbal “looks good” is not sufficient.

If the child HWND receives correct non-zero geometry but is still invisible, continue down the presentation/composition path (parent-child surface mapping, clipping, invalidation/paint, and host backend). Do not keep changing the SetWindowPos syscall without evidence that its state transition is wrong.

## Coordination rules

- Jotaro owns the active Explorer/shell implementation lane; this note is a proof contract, not an instruction to replace or duplicate that work.
- ChatGPT should review evidence, identify the next missing boundary, and make isolated changes on a separate branch/PR when needed.
- Preserve Jotaro's branch and commits. Do not merge this draft PR merely because headless CI passes.
- Update the proof sections with commit-specific evidence. Mark each claim as `PASS`, `FAIL`, or `NOT RUN`.
- A successful headless test must never be described as a successful desktop-render test.

## Status

- [x] Compile `win32k-test` on GitHub Actions.
- [x] Pass Gates 1–9 on GitHub Actions.
- [ ] Verify syscall argument mapping against the actual Win10 19045 `NtUserSetWindowPos` ABI/disassembly.
- [ ] Verify visible parent/child composition on the Jotaro test box.
- [ ] Verify Explorer child HWND geometry and visibility on the test box.
- [ ] Verify move/resize propagation on the test box.
- [ ] Attach reproducible visual evidence and test-box logs.
