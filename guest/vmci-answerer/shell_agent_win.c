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
#include <shlobj.h>
#include <shellapi.h>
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

/* Explorer tray enumeration (2026-12-24, layout and
 * fail-closed rules in shell_agent.h). Toolbar button
 * data lives in the Explorer process: TB_GETBUTTON
 * writes a TBBUTTON into a buffer allocated there
 * (VirtualAllocEx), ReadProcessMemory brings it and
 * the dwData TrayItem back. Least privilege:
 * PROCESS_VM_READ | PROCESS_VM_OPERATION only, no
 * write/thread rights. SendMessageTimeout so a hung
 * Explorer cannot hang the poll. */
#define RT_TB_BUTTONCOUNT (WM_USER + 24)
#define RT_TB_GETBUTTON (WM_USER + 23)
/* 64-bit TBBUTTON: iBitmap, idCommand, fsState,
 * fsStyle, reserved[6], dwData at 16, iString at 24.
 * fsState byte at 8; TBSTATE_HIDDEN 0x08 (Microsoft
 * commctrl.h) marks a button not shown in the row. */
#define RT_TBBUTTON_SIZE 32u
#define RT_TBBUTTON_FSSTATE_OFF 8u
#define RT_TBSTATE_HIDDEN 0x08u
#define RT_TBBUTTON_DWDATA_OFF 16u

/* overflow=1: NotifyIconOverflowWindow toolbar, every
 * icon hidden; main TrayNotifyWnd toolbar hidden only
 * when its button state says TBSTATE_HIDDEN. */
static int read_tray_toolbar(HWND toolbar, int overflow,
                             struct shell_agent_tray *tray,
                             uint32_t tray_cap,
                             uint32_t *count,
                             uint32_t *attempted,
                             uint32_t *parsed)
{
    DWORD pid = 0;
    DWORD_PTR result = 0;
    LRESULT buttons;
    HANDLE proc = NULL;
    void *remote = NULL;
    int i;

    GetWindowThreadProcessId(toolbar, &pid);
    if (!pid)
        return -1;
    if (!SendMessageTimeoutA(toolbar, RT_TB_BUTTONCOUNT,
                             0, 0, SMTO_ABORTIFHUNG, 1000,
                             &result))
        return -1;
    buttons = (LRESULT)result;
    if (buttons < 0 || buttons > 4096)
        return -1;
    if (buttons == 0)
        return 0;
    proc = OpenProcess(PROCESS_VM_READ |
                       PROCESS_VM_OPERATION, FALSE, pid);
    if (!proc)
        return -1;
    remote = VirtualAllocEx(proc, NULL, RT_TBBUTTON_SIZE,
                            MEM_COMMIT | MEM_RESERVE,
                            PAGE_READWRITE);
    if (!remote) {
        CloseHandle(proc);
        return -1;
    }
    for (i = 0; i < buttons; i++) {
        unsigned char tb[RT_TBBUTTON_SIZE];
        unsigned char raw[SHELL_AGENT_TRAY_ITEM_SIZE];
        struct shell_agent_tray icon;
        uint64_t dwdata;
        uint32_t j;
        int dup = 0;
        /* Per-button failures skip that icon only: an
         * icon removed mid-poll is a normal race, and
         * the next poll re-reads the truth. Whole-
         * toolbar failure is handled by the caller. */
        if (!SendMessageTimeoutA(toolbar, RT_TB_GETBUTTON,
                                 (WPARAM)i, (LPARAM)remote,
                                 SMTO_ABORTIFHUNG, 1000,
                                 &result) || !result)
            continue;
        if (!ReadProcessMemory(proc, remote, tb,
                               sizeof(tb), NULL))
            continue;
        memcpy(&dwdata, tb + RT_TBBUTTON_DWDATA_OFF,
               sizeof(dwdata));
        if (!dwdata)
            continue; /* separator/system button */
        (*attempted)++;
        if (!ReadProcessMemory(proc, (void *)(uintptr_t)dwdata,
                               raw, sizeof(raw), NULL))
            continue;
        if (shell_agent_tray_from_explorer(raw, sizeof(raw),
                                           &icon) != 0)
            continue;
        icon.hidden = overflow ||
            (tb[RT_TBBUTTON_FSSTATE_OFF] &
             RT_TBSTATE_HIDDEN) != 0;
        for (j = 0; j < *count && j < tray_cap; j++)
            if (strcmp(tray[j].id, icon.id) == 0)
                dup = 1;
        if (dup)
            continue; /* main + overflow transition */
        if (*count < tray_cap)
            tray[*count] = icon;
        (*count)++; /* may exceed cap: core refuses */
        (*parsed)++;
    }
    VirtualFreeEx(proc, remote, 0, MEM_RELEASE);
    CloseHandle(proc);
    return 0;
}

static HWND find_tray_toolbar(void)
{
    HWND traywnd = FindWindowA("Shell_TrayWnd", NULL);
    HWND notify, pager, parent;
    if (!traywnd)
        return NULL;
    notify = FindWindowExA(traywnd, NULL,
                           "TrayNotifyWnd", NULL);
    parent = notify ? notify : traywnd;
    pager = FindWindowExA(parent, NULL, "SysPager", NULL);
    return FindWindowExA(pager ? pager : parent, NULL,
                         "ToolbarWindow32", NULL);
}

static int read_tray(struct shell_agent_tray *tray,
                     uint32_t tray_cap, uint32_t *ntray)
{
    HWND main_bar = find_tray_toolbar();
    HWND overflow = FindWindowA("NotifyIconOverflowWindow",
                                NULL);
    HWND over_bar = overflow
        ? FindWindowExA(overflow, NULL,
                        "ToolbarWindow32", NULL)
        : NULL;
    uint32_t count = 0, attempted = 0, parsed = 0;
    *ntray = 0;
    if (!main_bar && !over_bar)
        return 0; /* no Explorer toolbar: zero is truth
                   * (Wine shape, container-verified) */
    if (main_bar &&
        read_tray_toolbar(main_bar, 0, tray, tray_cap,
                          &count, &attempted,
                          &parsed) != 0)
        return -1;
    if (over_bar && over_bar != main_bar &&
        read_tray_toolbar(over_bar, 1, tray, tray_cap,
                          &count, &attempted,
                          &parsed) != 0)
        return -1;
    /* Buttons carried TrayItem pointers but none
     * parsed: layout/access mismatch. Fail closed
     * whole poll instead of silently originating a
     * zero tray that tray-removes every real icon. */
    if (attempted > 0 && parsed == 0)
        return -1;
    *ntray = count;
    return 0;
}

/* Start-menu launch enumeration (2026-12-24): walk
 * user (CSIDL_PROGRAMS) + common
 * (CSIDL_COMMON_PROGRAMS) Start Menu Programs
 * recursively (depth cap 4, Microsoft SHGetFolderPath
 * known-folder shape), resolve each .lnk through
 * IShellLinkA/IPersistFile (target, arguments,
 * working directory; env vars expanded). Shortcuts
 * with no filesystem target (apps-folder/MSIX) or a
 * target that does not fit are skipped, never
 * truncated into a wrong path. Enumeration failure
 * of one folder is not whole-poll failure: the other
 * folder plus windows/tray truth still land, and a
 * missing app id refuses launch fail-closed. COM is
 * initialized per read and uninitialized after; an
 * already-initialized apartment (S_FALSE) is used
 * as-is and left alone. */
struct launch_ctx {
    struct shell_agent_launch *launch;
    uint32_t cap;
    uint32_t count; /* may exceed cap: overflow count */
};

static void resolve_lnk(const char *lnk_path,
                        const char *name,
                        struct launch_ctx *lc)
{
    IShellLinkA *link = NULL;
    IPersistFile *file = NULL;
    WCHAR wide[MAX_PATH];
    char target[SHELL_AGENT_MAX_TARGET + 1];
    char expanded[SHELL_AGENT_MAX_TARGET + 1];
    struct shell_agent_launch *ent;
    DWORD n;

    if (CoCreateInstance(&CLSID_ShellLink, NULL,
                         CLSCTX_INPROC_SERVER,
                         &IID_IShellLinkA,
                         (void **)&link) != S_OK)
        return;
    if (link->lpVtbl->QueryInterface(
            link, &IID_IPersistFile,
            (void **)&file) != S_OK)
        goto out;
    if (MultiByteToWideChar(CP_ACP, 0, lnk_path, -1,
                            wide, MAX_PATH) == 0)
        goto out;
    if (file->lpVtbl->Load(file, wide, STGM_READ) != S_OK)
        goto out;
    target[0] = '\0';
    if (link->lpVtbl->GetPath(link, target, sizeof(target),
                              NULL, 0) != S_OK ||
        !target[0])
        goto out; /* no filesystem target: skip exact */
    n = ExpandEnvironmentStringsA(target, expanded,
                                  sizeof(expanded));
    if (n == 0 || n > sizeof(expanded))
        goto out;
    lc->count++;
    if (lc->count > lc->cap)
        goto out; /* counted overflow, core skips exact */
    ent = &lc->launch[lc->count - 1];
    memset(ent, 0, sizeof(*ent));
    snprintf(ent->name, sizeof(ent->name), "%s", name);
    snprintf(ent->target, sizeof(ent->target), "%s",
             expanded);
    link->lpVtbl->GetArguments(link, ent->args,
                               sizeof(ent->args));
    link->lpVtbl->GetWorkingDirectory(
        link, ent->workdir, sizeof(ent->workdir));
    if (ent->workdir[0]) {
        n = ExpandEnvironmentStringsA(
            ent->workdir, expanded, sizeof(expanded));
        if (n == 0 || n > sizeof(expanded))
            ent->workdir[0] = '\0';
        else
            snprintf(ent->workdir, sizeof(ent->workdir),
                     "%s", expanded);
    }
out:
    if (file)
        file->lpVtbl->Release(file);
    if (link)
        link->lpVtbl->Release(link);
}

static void walk_programs(const char *dir, int depth,
                          struct launch_ctx *lc)
{
    char pattern[MAX_PATH];
    WIN32_FIND_DATAA fd;
    HANDLE find;
    if (depth > 4)
        return;
    if (snprintf(pattern, sizeof(pattern), "%s\\*",
                 dir) >= (int)sizeof(pattern))
        return;
    find = FindFirstFileA(pattern, &fd);
    if (find == INVALID_HANDLE_VALUE)
        return;
    do {
        char path[MAX_PATH];
        size_t len;
        if (strcmp(fd.cFileName, ".") == 0 ||
            strcmp(fd.cFileName, "..") == 0)
            continue;
        if (snprintf(path, sizeof(path), "%s\\%s", dir,
                     fd.cFileName) >= (int)sizeof(path))
            continue;
        if (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) {
            walk_programs(path, depth + 1, lc);
            continue;
        }
        len = strlen(fd.cFileName);
        if (len > 4 &&
            _stricmp(fd.cFileName + len - 4, ".lnk") == 0) {
            char name[MAX_PATH];
            snprintf(name, sizeof(name), "%s",
                     fd.cFileName);
            name[len - 4] = '\0';
            resolve_lnk(path, name, lc);
        }
    } while (FindNextFileA(find, &fd));
    FindClose(find);
}

static void read_launch(struct shell_agent_launch *launch,
                        uint32_t launch_cap,
                        uint32_t *nlaunch)
{
    struct launch_ctx lc;
    HRESULT hr;
    int csidls[2] = { CSIDL_PROGRAMS,
                      CSIDL_COMMON_PROGRAMS };
    int i;
    lc.launch = launch;
    lc.cap = launch_cap;
    lc.count = 0;
    *nlaunch = 0;
    hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE)
        return; /* zero registry: launch refuses exact */
    for (i = 0; i < 2; i++) {
        char dir[MAX_PATH];
        if (SHGetFolderPathA(NULL, csidls[i], NULL,
                             SHGFP_TYPE_CURRENT,
                             dir) == S_OK)
            walk_programs(dir, 0, &lc);
    }
    if (hr == S_OK)
        CoUninitialize();
    *nlaunch = lc.count;
}

int shell_agent_win_launch(
    void *ctx, const struct shell_agent_launch *launch)
{
    HINSTANCE rc;
    (void)ctx;
    if (!launch || !launch->target[0])
        return -1;
    rc = ShellExecuteA(NULL, "open", launch->target,
                       launch->args[0] ? launch->args
                                        : NULL,
                       launch->workdir[0]
                           ? launch->workdir : NULL,
                       SW_SHOWNORMAL);
    return (INT_PTR)rc > 32 ? 0 : -1;
}

int shell_agent_win_read(void *ctx,
                         struct shell_agent_identity *identity,
                         struct shell_agent_window *wins,
                         uint32_t cap, uint32_t *nwins,
                         struct shell_agent_tray *tray,
                         uint32_t tray_cap, uint32_t *ntray,
                         struct shell_agent_launch *launch,
                         uint32_t launch_cap,
                         uint32_t *nlaunch)
{
    struct shell_agent_win *w = ctx;
    struct enum_ctx c;
    *nwins = 0;
    *ntray = 0;
    *nlaunch = 0;
    if (read_identity(w, identity) != 0)
        return -1;
    if (read_tray(tray, tray_cap, ntray) != 0)
        return -1;
    read_launch(launch, launch_cap, nlaunch);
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
    if (kind == SHELL_AGENT_INTENT_TRAY ||
        kind == SHELL_AGENT_INTENT_TRAY_CONTEXT ||
        kind == SHELL_AGENT_INTENT_TRAY_DBLCLICK ||
        kind == SHELL_AGENT_INTENT_TRAY_MIDDLECLICK) {
        /* Post the real Shell_NotifyIcon callback to the
         * originated owner (Microsoft NOTIFYICONDATA):
         * classic ver 0/3 wParam=uID lParam=mouse msg;
         * VERSION_4 lParam low=event high=uID, wParam
         * anchor coords (0,0: no icon rect originated,
         * labelled exact). Left = WM_LBUTTONUP; right
         * (kind 8) = WM_RBUTTONUP classic, VERSION_4
         * WM_CONTEXTMENU per Microsoft NOTIFYICONDATA
         * (shell sends WM_CONTEXTMENU, not RBUTTONUP,
         * under VERSION_4). Double-click (kind 9) =
         * WM_LBUTTONDBLCLK both shapes (mouse-message
         * event in VERSION_4 low word). Middle-click
         * (kind 10) = WM_MBUTTONUP both shapes (same
         * mouse-message event rule). Posted only:
         * 0 never means
         * the app acted / menu opened. */
        HWND owner = (HWND)(uintptr_t)hwnd;
        if (hwnd == 0 || callback == 0 || !IsWindow(owner))
            return -1;
        if (version == 4)
            return PostMessageA(owner, callback, 0,
                (LPARAM)MAKELONG(
                    kind == SHELL_AGENT_INTENT_TRAY_CONTEXT
                        ? WM_CONTEXTMENU
                    : kind ==
                          SHELL_AGENT_INTENT_TRAY_DBLCLICK
                        ? WM_LBUTTONDBLCLK
                    : kind ==
                          SHELL_AGENT_INTENT_TRAY_MIDDLECLICK
                        ? WM_MBUTTONUP
                        : WM_LBUTTONUP,
                    (WORD)uid))
                ? 0 : -1;
        if (version != 0 && version != 3)
            return -1;
        return PostMessageA(owner, callback,
                            (WPARAM)uid,
                            (LPARAM)(kind ==
                                SHELL_AGENT_INTENT_TRAY_CONTEXT
                                ? WM_RBUTTONUP
                            : kind ==
                                SHELL_AGENT_INTENT_TRAY_DBLCLICK
                                ? WM_LBUTTONDBLCLK
                            : kind ==
                                SHELL_AGENT_INTENT_TRAY_MIDDLECLICK
                                ? WM_MBUTTONUP
                                : WM_LBUTTONUP))
            ? 0 : -1;
    }
    if (kind == SHELL_AGENT_INTENT_LAUNCH) {
        /* Launch needs registry truth this fn does not
         * carry: fail closed here. main_win drain
         * routes kind 11 to shell_agent_apply_launch +
         * shell_agent_win_launch (exact .lnk target). */
        return -1;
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
