/* shell_agent_win.c — real Win32 source for the guest
 * shell agent. Glues the win_list.c EnumWindows pattern
 * (visible + titled top-level windows, one truth per
 * window) to the shell_agent core diff; adds focus,
 * group (process image basename), identity (token SID,
 * session, profile directory) and the Shell_TrayWnd
 * Start marker. No donor code. Established=false
 * always; nothing here has run in a real guest. */
#include "shell_agent_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <userenv.h>
#include <sddl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void shell_agent_win_init(struct shell_agent_win *w,
                          uint32_t session_override)
{
    w->session_override = session_override;
}

static int read_identity(struct shell_agent_win *w,
                         struct shell_agent_identity *ident)
{
    HANDLE token = NULL;
    DWORD need = 0, plen;
    void *buf = NULL;
    LPSTR sid_text = NULL;
    int ok = 0;

    memset(ident, 0, sizeof(*ident));
    if (w->session_override) {
        ident->session = w->session_override;
    } else {
        DWORD session = 0;
        if (!ProcessIdToSessionId(GetCurrentProcessId(),
                                  &session))
            return -1;
        ident->session = session; /* 0 refuses in core */
    }
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY,
                          &token))
        return -1;
    GetTokenInformation(token, TokenUser, NULL, 0, &need);
    if (need == 0)
        goto out;
    buf = malloc(need);
    if (!buf)
        goto out;
    if (!GetTokenInformation(token, TokenUser, buf, need,
                             &need))
        goto out;
    if (!ConvertSidToStringSidA(
            ((TOKEN_USER *)buf)->User.Sid, &sid_text))
        goto out;
    if (strlen(sid_text) >= sizeof(ident->sid))
        goto out;
    strcpy(ident->sid, sid_text);
    plen = sizeof(ident->profile);
    if (!GetUserProfileDirectoryA(token, ident->profile,
                                  &plen))
        goto out;
    ident->start_present =
        FindWindowA("Shell_TrayWnd", NULL) != NULL;
    ok = 1;
out:
    if (sid_text)
        LocalFree(sid_text);
    free(buf);
    CloseHandle(token);
    return ok ? 0 : -1;
}

struct enum_ctx {
    struct shell_agent_window *wins;
    uint32_t cap;
    uint32_t count; /* may exceed cap: overflow signal */
    HWND foreground;
};

static void group_of(DWORD pid, char *group, size_t cap)
{
    HANDLE proc;
    char path[512];
    DWORD n = sizeof(path);
    const char *base;
    group[0] = '\0'; /* core labels empty "unknown" */
    if (!pid)
        return;
    proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,
                       FALSE, pid);
    if (!proc)
        return;
    if (QueryFullProcessImageNameA(proc, 0, path, &n)) {
        base = strrchr(path, '\\');
        base = base ? base + 1 : path;
        snprintf(group, cap, "%s", base);
    }
    CloseHandle(proc);
}

static BOOL CALLBACK enum_cb(HWND hwnd, LPARAM lparam)
{
    struct enum_ctx *c = (struct enum_ctx *)lparam;
    char title[256];
    LONG exstyle;
    HWND owner;
    struct shell_agent_window *win;
    DWORD pid = 0;

    if (!IsWindowVisible(hwnd))
        return TRUE;
    if (GetWindowTextA(hwnd, title, sizeof(title)) <= 0)
        return TRUE;
    /* Window truth (2026-12-24 popup/owned): owned
     * dialogs/menus originate with owner+kind so the
     * host paints them under the owner surface and
     * off the taskbar (kind carries that, seat-side).
     * Unowned tool windows stay skipped unless
     * WS_EX_APPWINDOW. Captioned owned = owned dialog;
     * uncaptioned owned = popup (window_host classify
     * shape: captioned is toplevel even owned). */
    exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
    owner = GetWindow(hwnd, GW_OWNER);
    if (!owner && (exstyle & WS_EX_TOOLWINDOW) &&
        !(exstyle & WS_EX_APPWINDOW))
        return TRUE;
    c->count++;
    if (c->count > c->cap)
        return TRUE; /* keep counting, core refuses whole */
    win = &c->wins[c->count - 1];
    memset(win, 0, sizeof(*win));
    win->hwnd = (uint64_t)(uintptr_t)hwnd;
    GetWindowThreadProcessId(hwnd, &pid);
    win->pid = pid;
    group_of(pid, win->group, sizeof(win->group));
    snprintf(win->title, sizeof(win->title), "%s", title);
    win->focused = hwnd == c->foreground;
    if (owner && owner != hwnd) {
        LONG style = GetWindowLongA(hwnd, GWL_STYLE);
        win->owner_hwnd = (uint64_t)(uintptr_t)owner;
        win->kind = (style & WS_CAPTION) == WS_CAPTION
            ? SHELL_AGENT_KIND_OWNED
            : SHELL_AGENT_KIND_POPUP;
        /* Modal truth (2026-12-24): a modal dialog
         * disables its owner (DialogBox shape); owned
         * + owner disabled originates modal=1 so the
         * seat redirects owner focus. Heuristic
         * labelled exact: owner disabled for another
         * reason reads modal too, guest run unproven. */
        win->modal = win->kind == SHELL_AGENT_KIND_OWNED &&
            !IsWindowEnabled(owner);
    } else {
        win->owner_hwnd = 0;
        win->kind = SHELL_AGENT_KIND_TOP;
        win->modal = 0;
    }
    /* Grab/minimized truth (2026-12-24): popup grab
     * heuristic labelled exact -- GetCapture()==hwnd
     * is the menu/popup capture shape; minimized is
     * IsIconic exact. Guest run unproven. */
    win->grab = win->kind == SHELL_AGENT_KIND_POPUP &&
        GetCapture() == hwnd;
    win->minimized = IsIconic(hwnd) != 0;
    /* Geometry truth: real guest rect or none exact
     * (has_geom=0), never a guessed placement. */
    {
        RECT rc;
        if (GetWindowRect(hwnd, &rc) &&
            rc.right > rc.left && rc.bottom > rc.top) {
            win->has_geom = 1;
            win->gx = rc.left;
            win->gy = rc.top;
            win->gw = (uint32_t)(rc.right - rc.left);
            win->gh = (uint32_t)(rc.bottom - rc.top);
        }
    }
    return TRUE;
}

int shell_agent_win_read(void *ctx,
                         struct shell_agent_identity *identity,
                         struct shell_agent_window *wins,
                         uint32_t cap, uint32_t *nwins,
                         struct shell_agent_tray *tray,
                         uint32_t tray_cap, uint32_t *ntray)
{
    struct shell_agent_win *w = ctx;
    struct enum_ctx c;
    (void)tray; (void)tray_cap;
    *nwins = 0;
    /* Real tray enumeration (explorer toolbar truth)
     * is the next seam, labelled exact: zero icons
     * originated here, never invented owner fields.
     * Icons originated with owner fields (agent core /
     * seat record) already click through kind 7. */
    *ntray = 0;
    if (read_identity(w, identity) != 0)
        return -1;
    c.wins = wins;
    c.cap = cap;
    c.count = 0;
    c.foreground = GetForegroundWindow();
    if (!EnumWindows(enum_cb, (LPARAM)&c))
        return -1;
    *nwins = c.count;
    return 0;
}

/* Host->guest intent apply, real Win32 (unproven in a
 * real guest). Focus: restore + raise + foreground,
 * verified exact -- Windows foreground lock can refuse
 * SetForegroundWindow for a background process; that
 * returns -1 honest, the next poll originates whatever
 * focus truth actually is. Start: guest Shell_TrayWnd
 * must exist, then a VK_LWIN tap opens its Start menu;
 * no tray, no tap, -1. Minimize (kind 5): ShowWindow
 * SW_MINIMIZE, verified IsIconic exact. Close (kind 6):
 * PostMessage WM_CLOSE only -- the app may prompt or
 * refuse, so 0 means posted, never closed; next poll
 * originates win-remove or the still-open truth. */
int shell_agent_win_apply(void *ctx, int kind, uint64_t hwnd,
                          uint32_t uid, uint32_t callback,
                          uint32_t version)
{
    (void)ctx;
    if (kind == SHELL_AGENT_INTENT_TRAY) {
        /* Post the real Shell_NotifyIcon callback to the
         * originated owner (Microsoft NOTIFYICONDATA):
         * classic ver 0/3 wParam=uID lParam=mouse msg;
         * VERSION_4 lParam low=event high=uID, wParam
         * anchor coords (0,0: no icon rect originated,
         * labelled exact). Left click = WM_LBUTTONUP;
         * right-click verb is a later seam. Posted only:
         * 0 never means the app acted. */
        HWND owner = (HWND)(uintptr_t)hwnd;
        if (hwnd == 0 || callback == 0 || !IsWindow(owner))
            return -1;
        if (version == 4)
            return PostMessageA(owner, callback, 0,
                (LPARAM)MAKELONG(WM_LBUTTONUP,
                                 (WORD)uid))
                ? 0 : -1;
        if (version != 0 && version != 3)
            return -1;
        return PostMessageA(owner, callback,
                            (WPARAM)uid,
                            (LPARAM)WM_LBUTTONUP)
            ? 0 : -1;
    }
    if (kind == SHELL_AGENT_INTENT_START) {
        if (!FindWindowA("Shell_TrayWnd", NULL))
            return -1;
        keybd_event(VK_LWIN, 0, 0, 0);
        keybd_event(VK_LWIN, 0, KEYEVENTF_KEYUP, 0);
        return 0;
    }
    if (kind == SHELL_AGENT_INTENT_DISMISS ||
        kind == SHELL_AGENT_INTENT_RESTORE ||
        kind == SHELL_AGENT_INTENT_MINIMIZE ||
        kind == SHELL_AGENT_INTENT_CLOSE) {
        HWND w = (HWND)(uintptr_t)hwnd;
        if (hwnd == 0 || !IsWindow(w))
            return -1;
        if (kind == SHELL_AGENT_INTENT_DISMISS)
            /* Cancel menu/popup mode; next poll
             * originates grab end / win-remove truth. */
            return PostMessageA(w, WM_CANCELMODE, 0, 0)
                ? 0 : -1;
        if (kind == SHELL_AGENT_INTENT_CLOSE)
            /* Ask, never force: WM_CLOSE posted exact;
             * app refusal/prompt is guest truth the
             * next poll originates. */
            return PostMessageA(w, WM_CLOSE, 0, 0)
                ? 0 : -1;
        if (kind == SHELL_AGENT_INTENT_MINIMIZE) {
            if (!IsIconic(w))
                ShowWindow(w, SW_MINIMIZE);
            return IsIconic(w) ? 0 : -1;
        }
        if (IsIconic(w))
            ShowWindow(w, SW_RESTORE);
        return IsIconic(w) ? -1 : 0;
    }
    if (kind != SHELL_AGENT_INTENT_FOCUS || hwnd == 0)
        return -1;
    {
        HWND w = (HWND)(uintptr_t)hwnd;
        if (!IsWindow(w))
            return -1;
        if (IsIconic(w))
            ShowWindow(w, SW_RESTORE);
        BringWindowToTop(w);
        SetForegroundWindow(w);
        return GetForegroundWindow() == w ? 0 : -1;
    }
}
