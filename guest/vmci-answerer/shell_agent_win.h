/* shell_agent_win.h — real Win32 source for the guest
 * shell agent (shell_agent.h). EnumWindows top-level
 * windows + GetForegroundWindow focus + process image
 * basename as group; token SID + session id + profile
 * directory as the one user's identity; Shell_TrayWnd
 * presence as the Start marker; Explorer tray/overflow
 * ToolbarWindow32 enumeration for real tray icons
 * (2026-12-24, layout/fail-closed in shell_agent.h;
 * Wine Explorer has no toolbar, zero icons there
 * exact). Membrane exact: established=false, guest run
 * only on Mikal exact yes; container proof is Wine,
 * labelled exact. */
#ifndef SHELL_AGENT_WIN_H
#define SHELL_AGENT_WIN_H

#include "shell_agent.h"

/* session_override: 0 = read the real guest session
 * (ProcessIdToSessionId); nonzero = logical session to
 * match the svc82-armed session, same override shape as
 * RT_CLIP_SESSION for the clipboard listener. Session 0
 * either way refuses the poll in the core. */
struct shell_agent_win {
    uint32_t session_override;
    /* Attention/flashing truth (2026-12-24): hidden
     * shell-hook window + HSHELL_FLASH hwnd set,
     * cleared on activation/destroy. hook_tried with
     * hook_hwnd 0 = registration failed, flashing
     * honestly originates none, never invented.
     * Guest run unproven, established=false. */
    uint64_t hook_hwnd;
    uint32_t hook_msg; /* RegisterWindowMessage SHELLHOOK */
    uint32_t hook_tried;
    uint64_t flashing[128];
    uint32_t nflashing;
};

void shell_agent_win_init(struct shell_agent_win *w,
                          uint32_t session_override);

/* shell_agent_apply_fn shape: focus/raise the guest
 * window (restore if iconic, BringWindowToTop,
 * SetForegroundWindow, verified against
 * GetForegroundWindow -- foreground lock may refuse,
 * reported exact -1, never faked) or open the guest
 * Start menu (Shell_TrayWnd present + VK_LWIN tap),
 * dismiss/restore, minimize (SW_MINIMIZE verified
 * IsIconic), close (WM_CLOSE posted only, app may
 * refuse; next poll originates the truth) and tray
 * icon click (kind 7: posts the originated
 * Shell_NotifyIcon callback to the owner window;
 * missing owner/callback fails closed -1).
 * Unproven in a real guest, membrane exact. */
int shell_agent_win_apply(void *ctx, int kind,
                          uint64_t hwnd, uint32_t uid,
                          uint32_t callback,
                          uint32_t version);

/* shell_agent_read_fn shape. Toast entries: the
 * notification-listener seam (2026-12-24) -- balloon
 * (tooltips_class32) and modern toast windows do not
 * expose the owning app hwnd a host click must raise,
 * and UserNotificationListener needs package identity
 * + user consent this agent does not have, so the
 * Win32 source honestly originates zero toasts until
 * a listener with owner truth feeds the set. Never
 * an invented owner, labelled exact. Jump entries:
 * per-user AutomaticDestinations compound files
 * (2026-12-25) -- filename AppID CRC-64 mapped to a
 * catalog id through shell_agent_jump_appid_map
 * against the launch registry, DestList stream read
 * via structured storage and parsed portable;
 * CustomDestinations flat files beside them parsed
 * portable into task entries (2026-12-25);
 * unmapped/ambiguous/corrupt files skip exact,
 * never invented. Guest run unproven.
 * Assoc entries: per-user FileExts/UserChoice ProgId
 * (fallback HKCR ext default), ProgId shell-open
 * command + HKCR Content Type mapped through
 * shell_agent_assoc_map against the launch registry;
 * unmapped/bad skips, never invented. Launch entries
 * come from
 * the real user + common Start Menu Programs .lnk
 * walk (IShellLink target/args/workdir resolved);
 * unresolvable shortcuts (apps-folder/MSIX, empty
 * target) are not returned, never invented. Catalog app| records originate in core from the
 * Start enumeration launch registry (Programs
 * start=1, pinned-folder start=0). */
int shell_agent_win_read(void *ctx,
                         struct shell_agent_identity *identity,
                         struct shell_agent_window *wins,
                         uint32_t cap, uint32_t *nwins,
                         struct shell_agent_tray *tray,
                         uint32_t tray_cap,
                         uint32_t *ntray,
                         struct shell_agent_launch *launch,
                         uint32_t launch_cap,
                         uint32_t *nlaunch,
                         struct shell_agent_toast *toast,
                         uint32_t toast_cap,
                         uint32_t *ntoast,
                         struct shell_agent_jump *jump,
                         uint32_t jump_cap,
                         uint32_t *njump,
                         struct shell_agent_assoc *assoc,
                         uint32_t assoc_cap,
                         uint32_t *nassoc);

/* shell_agent_launch_fn shape: ShellExecuteA "open"
 * the exact enumerated target with its args/workdir
 * (empty = NULL). 0 = shell accepted the launch
 * (return > 32, Microsoft ShellExecute), -1 exact
 * failure; the window truth originates next poll,
 * never claimed here. Unproven in a real guest. */
int shell_agent_win_launch(
    void *ctx, const struct shell_agent_launch *launch);

/* shell_agent_pin_fn shape (kind 14/15, 2026-12-24):
 * pin creates the real shortcut in the per-user
 * pinned folder (%AppData%\Microsoft\Internet
 * Explorer\Quick Launch\User Pinned\TaskBar)
 * from the enumerated target/args/workdir; unpin
 * deletes the pinned .lnk whose name or resolved
 * target basename matches the app id. 0 = done,
 * next poll re-originates pin truth; -1 exact
 * failure, never faked. Unproven in a real guest. */
int shell_agent_win_pin(
    void *ctx, int kind,
    const struct shell_agent_launch *launch);

/* shell_agent_jump_fn shape (kind 16, 2026-12-24):
 * ShellExecuteA "open" the originated target exact
 * (destination path or app task argument). 0 =
 * shell accepted, -1 exact failure; window truth
 * originates next poll. Unproven in a real guest. */
int shell_agent_win_jump(
    void *ctx, const struct shell_agent_jump *jump);

/* shell_agent_capture_fn shape (2026-12-25 frame
 * origination): PrintWindow(hwnd, memdc,
 * PW_RENDERFULLCONTENT=2) into a reusable 32bpp
 * top-down DIB section sized to GetWindowRect.
 * Full window, not PW_CLIENTONLY: svc86 geometry
 * is the window rect, frame geometry must match
 * that truth. PW_RENDERFULLCONTENT (Win8.1+,
 * undocumented flag; Chromium snapshot_win +
 * Microsoft Q&A shape) asks DWM/DirectComposition
 * content to render; without it GPU windows
 * capture blank. Failure (dead/invisible window,
 * rect out of bounds, PrintWindow FALSE) refuses
 * whole -1, pixels untouched; blank all-zero
 * success is refused by the portable core, never
 * deposited. Pixels valid until the next capture
 * call (core downscales immediately). Membrane,
 * established=false, guest run Mikal exact yes. */
int shell_agent_win_capture(void *ctx, uint64_t hwnd,
                            int32_t *x, int32_t *y,
                            uint32_t *w, uint32_t *h,
                            const uint8_t **pixels,
                            uint32_t *stride);

/* shell_agent_cursor_fn shape (2026-12-25 cursor
 * origination): GetCursorInfo + WindowFromPoint
 * root; hCursor matched exact against the standard
 * IDC_* LoadCursor handles (seat SEAT_CURSOR_* codes
 * 1..14), not-showing/NULL = hidden 0. Custom/
 * unknown cursor refuses -1 whole, never guessed.
 * Membrane, established=false, guest run exact yes. */
int shell_agent_win_cursor(void *ctx, uint64_t *hwnd,
                           uint32_t *shape);

#endif
