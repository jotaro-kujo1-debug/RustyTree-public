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

/* shell_agent_read_fn shape. Launch entries come from
 * the real user + common Start Menu Programs .lnk
 * walk (IShellLink target/args/workdir resolved);
 * unresolvable shortcuts (apps-folder/MSIX, empty
 * target) are not returned, never invented. */
int shell_agent_win_read(void *ctx,
                         struct shell_agent_identity *identity,
                         struct shell_agent_window *wins,
                         uint32_t cap, uint32_t *nwins,
                         struct shell_agent_tray *tray,
                         uint32_t tray_cap,
                         uint32_t *ntray,
                         struct shell_agent_launch *launch,
                         uint32_t launch_cap,
                         uint32_t *nlaunch);

/* shell_agent_launch_fn shape: ShellExecuteA "open"
 * the exact enumerated target with its args/workdir
 * (empty = NULL). 0 = shell accepted the launch
 * (return > 32, Microsoft ShellExecute), -1 exact
 * failure; the window truth originates next poll,
 * never claimed here. Unproven in a real guest. */
int shell_agent_win_launch(
    void *ctx, const struct shell_agent_launch *launch);

#endif
