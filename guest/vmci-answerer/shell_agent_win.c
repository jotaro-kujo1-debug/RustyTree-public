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
#include <objbase.h>
#include <objidl.h>
#include <shlobj.h>
#include <shellapi.h>
#include <propsys.h>
#include <propkey.h>
#include <userenv.h>
#include <sddl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void shell_agent_win_init(struct shell_agent_win *w,
                          uint32_t session_override)
{
    memset(w, 0, sizeof(*w));
    w->session_override = session_override;
}

/* Window attention/flashing (2026-12-24): a guest app
 * flashing its taskbar button (FlashWindowEx, or
 * SetForegroundWindow denied -- Microsoft Learn
 * RegisterShellHookWindow: HSHELL_FLASH lParam is
 * the window that needs to be flashed, message id
 * from RegisterWindowMessage("SHELLHOOK")) must
 * cross the seat or the host Olive button never
 * shows attention. Hidden top-level hook window on
 * the agent thread, messages pumped non-blocking
 * each poll; set cleared on HSHELL_WINDOWACTIVATED
 * / RUDEAPPACTIVATED / WINDOWDESTROYED (flashing
 * stops on foreground). Registration failure leaves
 * the set empty: flashing originates none, labelled
 * exact, never invented. Guest run unproven. */
static void flash_set(struct shell_agent_win *w,
                      uint64_t hwnd, int on)
{
    uint32_t i;
    for (i = 0; i < w->nflashing; i++)
        if (w->flashing[i] == hwnd)
            break;
    if (on) {
        if (i == w->nflashing &&
            w->nflashing < 128)
            w->flashing[w->nflashing++] = hwnd;
    } else if (i < w->nflashing) {
        w->flashing[i] = w->flashing[--w->nflashing];
    }
}
static int flash_has(struct shell_agent_win *w,
                     uint64_t hwnd)
{
    uint32_t i;
    for (i = 0; i < w->nflashing; i++)
        if (w->flashing[i] == hwnd)
            return 1;
    return 0;
}
static LRESULT CALLBACK flash_wndproc(HWND hwnd,
                                      UINT msg,
                                      WPARAM wp,
                                      LPARAM lp)
{
    struct shell_agent_win *w =
        (struct shell_agent_win *)(uintptr_t)
        GetWindowLongPtrA(hwnd, GWLP_USERDATA);
    if (w && msg == w->hook_msg && lp) {
        if (wp == HSHELL_FLASH)
            flash_set(w, (uint64_t)(uintptr_t)lp, 1);
        else if (wp == HSHELL_WINDOWACTIVATED ||
                 wp == HSHELL_RUDEAPPACTIVATED ||
                 wp == HSHELL_WINDOWDESTROYED)
            flash_set(w, (uint64_t)(uintptr_t)lp, 0);
        return 0;
    }
    return DefWindowProcA(hwnd, msg, wp, lp);
}
static void flash_pump(struct shell_agent_win *w)
{
    MSG msg;
    if (!w->hook_tried) {
        WNDCLASSA wc;
        HWND hwnd;
        w->hook_tried = 1;
        w->hook_msg =
            RegisterWindowMessageA("SHELLHOOK");
        memset(&wc, 0, sizeof(wc));
        wc.lpfnWndProc = flash_wndproc;
        wc.hInstance = GetModuleHandleA(NULL);
        wc.lpszClassName = "RustyTreeShellHook";
        RegisterClassA(&wc); /* may already exist */
        hwnd = w->hook_msg ? CreateWindowExA(
            0, wc.lpszClassName, "", WS_POPUP,
            0, 0, 0, 0, NULL, NULL, wc.hInstance,
            NULL) : NULL;
        if (hwnd) {
            SetWindowLongPtrA(hwnd, GWLP_USERDATA,
                              (LONG_PTR)(uintptr_t)w);
            if (RegisterShellHookWindow(hwnd))
                w->hook_hwnd =
                    (uint64_t)(uintptr_t)hwnd;
            else
                DestroyWindow(hwnd);
        }
    }
    if (!w->hook_hwnd)
        return;
    while (PeekMessageA(&msg, (HWND)(uintptr_t)
                        w->hook_hwnd, 0, 0,
                        PM_REMOVE)) {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }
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
    struct shell_agent_win *agent; /* flashing set */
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
    /* Maximized truth: IsZoomed exact, top only
     * (owned/popup never originate max). */
    win->maximized = win->kind == SHELL_AGENT_KIND_TOP &&
        IsZoomed(hwnd) != 0;
    /* Flashing truth: HSHELL_FLASH set, top +
     * unfocused only (foreground clears it). */
    win->flashing = win->kind == SHELL_AGENT_KIND_TOP &&
        !win->focused && c->agent &&
        flash_has(c->agent,
                  (uint64_t)(uintptr_t)hwnd);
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
    /* Fullscreen truth (2026-12-25 weave): top only,
     * not minimized, caption+thickframe stripped and
     * rect covering MonitorFromWindow rcMonitor exact
     * -- the same shape kind14 apply produces and
     * borderless-fullscreen apps use, so a guest
     * window going fullscreen itself originates fs
     * truth next poll. Captioned maximized (work-area
     * rect, caption kept) and borderless smaller than
     * the monitor never read fullscreen. Any query
     * miss = not fullscreen, never guessed. Guest
     * run unproven. */
    if (win->kind == SHELL_AGENT_KIND_TOP &&
        !win->minimized && win->has_geom) {
        LONG style = GetWindowLongA(hwnd, GWL_STYLE);
        MONITORINFO mi;
        memset(&mi, 0, sizeof(mi));
        mi.cbSize = sizeof(mi);
        win->fullscreen =
            !(style & WS_CAPTION) &&
            !(style & WS_THICKFRAME) &&
            GetMonitorInfoA(
                MonitorFromWindow(
                    hwnd, MONITOR_DEFAULTTONEAREST),
                &mi) &&
            win->gx == mi.rcMonitor.left &&
            win->gy == mi.rcMonitor.top &&
            win->gw == (uint32_t)(mi.rcMonitor.right -
                                  mi.rcMonitor.left) &&
            win->gh == (uint32_t)(mi.rcMonitor.bottom -
                                  mi.rcMonitor.top);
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
    /* Pinned walk (2026-12-24): entries resolved
     * from the pinned folder carry pinned=1 and
     * pin_order = name-sorted shortcut index. */
    int pinned;
    uint32_t pin_order;
    /* Catalog start truth (2026-12-25): Programs walk
     * entries start=1, pinned-folder entries start=0. */
    int start;
};

/* Explicit AppUserModelID read (2026-12-25):
 * System.AppUserModel.ID (PKEY_AppUserModel_ID,
 * propkey.h) from the shortcut's IPropertyStore --
 * Microsoft: the shell groups windows/shortcuts and
 * names the Jump List by this ID when an app sets
 * it explicitly instead of the exe-path form.
 * VT_LPWSTR only, fits 1..128 exact or left empty
 * (never truncated into a wrong AutomaticDestina-
 * tions hash); core re-validates shape. Any failure
 * = none known, the launch entry still stands.
 * Research: Microsoft Learn MsiShortcutProperty /
 * System.AppUserModel.ID on shortcuts
 * (learn.microsoft.com/en-us/archive/blogs/
 * windows_installer_team/windows-7-taskbar-support-
 * with-the-msishortcutproperty-table), confidence
 * high on the property contract; Wine shortcut
 * property persistence + real-guest read unproven. */
static void read_link_aumid(IShellLinkA *link,
                            struct shell_agent_launch *ent)
{
    IPropertyStore *store = NULL;
    PROPVARIANT pv;
    if (link->lpVtbl->QueryInterface(
            link, &IID_IPropertyStore,
            (void **)&store) != S_OK)
        return;
    PropVariantInit(&pv);
    if (store->lpVtbl->GetValue(
            store, &PKEY_AppUserModel_ID, &pv) == S_OK &&
        pv.vt == VT_LPWSTR && pv.pwszVal) {
        size_t len = wcslen(pv.pwszVal);
        if (len >= 1 && len <= 128 &&
            WideCharToMultiByte(CP_UTF8, 0, pv.pwszVal,
                -1, ent->app_user_model_id,
                sizeof(ent->app_user_model_id),
                NULL, NULL) == 0)
            ent->app_user_model_id[0] = '\0';
    }
    PropVariantClear(&pv);
    store->lpVtbl->Release(store);
}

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
    ent->pinned = lc->pinned;
    ent->pin_order = lc->pin_order;
    ent->start = lc->start;
    snprintf(ent->name, sizeof(ent->name), "%s", name);
    snprintf(ent->target, sizeof(ent->target), "%s",
             expanded);
    read_link_aumid(link, ent);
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

/* Pinned folder (2026-12-24): %AppData%\Microsoft\
 * Internet Explorer\Quick Launch\User Pinned\
 * TaskBar holds one .lnk per taskbar pin (order
 * metadata lives in the Taskband registry key, not
 * parsed yet -- order here is name-sorted shortcut
 * order, labelled exact in shell_agent.h). Flat
 * folder, cap 64 names, sorted before resolving so
 * order is deterministic. Missing folder = zero
 * pins, honest (fresh profile). */
static int pinned_folder(char *out, size_t cap)
{
    char appdata[MAX_PATH];
    if (SHGetFolderPathA(NULL, CSIDL_APPDATA, NULL,
                         SHGFP_TYPE_CURRENT,
                         appdata) != S_OK)
        return -1;
    if (snprintf(out, cap,
            "%s\\Microsoft\\Internet Explorer"
            "\\Quick Launch\\User Pinned\\TaskBar",
            appdata) >= (int)cap)
        return -1;
    return 0;
}
static int cmp_names(const void *a, const void *b)
{
    return _stricmp((const char *)a, (const char *)b);
}
static void read_pinned(struct launch_ctx *lc)
{
    char dir[MAX_PATH], pattern[MAX_PATH];
    static char names[64][MAX_PATH];
    uint32_t n = 0, i;
    WIN32_FIND_DATAA fd;
    HANDLE find;
    if (pinned_folder(dir, sizeof(dir)) != 0)
        return;
    if (snprintf(pattern, sizeof(pattern), "%s\\*.lnk",
                 dir) >= (int)sizeof(pattern))
        return;
    find = FindFirstFileA(pattern, &fd);
    if (find == INVALID_HANDLE_VALUE)
        return;
    do {
        if (fd.dwFileAttributes &
                FILE_ATTRIBUTE_DIRECTORY)
            continue;
        if (n < 64)
            snprintf(names[n], MAX_PATH, "%s",
                     fd.cFileName);
        n++;
    } while (FindNextFileA(find, &fd));
    FindClose(find);
    if (n > 64)
        n = 64; /* order cap exact, rest unpinned here */
    qsort(names, n, MAX_PATH, cmp_names);
    lc->pinned = 1;
    for (i = 0; i < n; i++) {
        char path[MAX_PATH], name[MAX_PATH];
        size_t len = strlen(names[i]);
        if (snprintf(path, sizeof(path), "%s\\%s",
                     dir, names[i]) >= (int)sizeof(path))
            continue;
        snprintf(name, sizeof(name), "%s", names[i]);
        if (len > 4)
            name[len - 4] = '\0';
        lc->pin_order = i;
        resolve_lnk(path, name, lc);
    }
    lc->pinned = 0;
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
    lc.pinned = 0;
    lc.pin_order = 0;
    lc.start = 1; /* Programs walk; pinned resets it */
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
    lc.start = 0; /* pinned-folder only: start=0 */
    read_pinned(&lc);
    if (hr == S_OK)
        CoUninitialize();
    *nlaunch = lc.count;
}

/* Assoc enumeration (2026-12-25): per-user FileExts
 * truth -- HKCU\Software\Microsoft\Windows\
 * CurrentVersion\Explorer\FileExts\<.ext>\UserChoice
 * ProgId (Microsoft UserChoice shape), fallback the
 * HKCR\<.ext> default ProgId; ProgId shell-open
 * command HKCR\<ProgId>\shell\open\command default and
 * mime HKCR\<.ext> "Content Type", env-expanded,
 * mapped through shell_agent_assoc_map against this
 * poll's launch registry. Any missing/bad/unmapped
 * entry skips exact -- one bad registry entry never
 * refuses the poll and no association is invented.
 * Extensions the user never touched (no FileExts key)
 * do not originate: bounded per-user truth, labelled
 * exact. Registry read failure = zero assocs this
 * poll (assoc-remove diff then speaks that truth).
 * Guest run unproven, established=false. */
static int reg_sz(HKEY root, const char *sub,
                  const char *value, char *out,
                  DWORD cap)
{
    HKEY key;
    DWORD type = 0, n = cap;
    LONG rc;
    out[0] = '\0';
    if (RegOpenKeyExA(root, sub, 0, KEY_READ, &key)
            != ERROR_SUCCESS)
        return -1;
    rc = RegQueryValueExA(key, value, NULL, &type,
                          (BYTE *)out, &n);
    RegCloseKey(key);
    if (rc != ERROR_SUCCESS ||
        (type != REG_SZ && type != REG_EXPAND_SZ) ||
        n == 0 || n > cap)
        return -1;
    out[cap - 1] = '\0';
    return out[0] ? 0 : -1;
}

static void read_assocs(
    const struct shell_agent_launch *launch,
    uint32_t nlaunch,
    struct shell_agent_assoc *assoc,
    uint32_t assoc_cap, uint32_t *nassoc)
{
    HKEY exts;
    DWORD i;
    *nassoc = 0;
    if (nlaunch > SHELL_AGENT_MAX_LAUNCH)
        nlaunch = SHELL_AGENT_MAX_LAUNCH;
    if (RegOpenKeyExA(HKEY_CURRENT_USER,
            "Software\\Microsoft\\Windows\\"
            "CurrentVersion\\Explorer\\FileExts",
            0, KEY_READ, &exts) != ERROR_SUCCESS)
        return;
    for (i = 0; *nassoc < assoc_cap; i++) {
        char ext[64], sub[512], progid[256];
        char cmd[SHELL_AGENT_MAX_TARGET + 1];
        char expanded[SHELL_AGENT_MAX_TARGET + 1];
        char mime[129];
        DWORD n = sizeof(ext), k;
        int dup = 0;
        struct shell_agent_assoc one;
        if (RegEnumKeyExA(exts, i, ext, &n, NULL, NULL,
                          NULL, NULL) != ERROR_SUCCESS)
            break;
        if (ext[0] != '.' || !ext[1])
            continue;
        if (snprintf(sub, sizeof(sub),
                "Software\\Microsoft\\Windows\\"
                "CurrentVersion\\Explorer\\FileExts\\"
                "%s\\UserChoice", ext)
                >= (int)sizeof(sub))
            continue;
        if (reg_sz(HKEY_CURRENT_USER, sub, "ProgId",
                   progid, sizeof(progid)) != 0 &&
            reg_sz(HKEY_CLASSES_ROOT, ext, NULL,
                   progid, sizeof(progid)) != 0)
            continue;
        if (strchr(progid, '\\') || strchr(progid, '|'))
            continue;
        if (snprintf(sub, sizeof(sub),
                "%s\\shell\\open\\command", progid)
                >= (int)sizeof(sub) ||
            reg_sz(HKEY_CLASSES_ROOT, sub, NULL,
                   cmd, sizeof(cmd)) != 0)
            continue;
        n = ExpandEnvironmentStringsA(cmd, expanded,
                                     sizeof(expanded));
        if (n == 0 || n > sizeof(expanded))
            continue;
        if (reg_sz(HKEY_CLASSES_ROOT, ext,
                   "Content Type", mime,
                   sizeof(mime)) != 0)
            continue;
        if (!shell_agent_assoc_map(ext, expanded, mime,
                                   launch, nlaunch,
                                   &one))
            continue;
        for (k = 0; k < *nassoc; k++)
            if (strcmp(assoc[k].app, one.app) == 0 &&
                strcmp(assoc[k].ext, one.ext) == 0)
                dup = 1;
        if (!dup)
            assoc[(*nassoc)++] = one;
    }
    RegCloseKey(exts);
}

/* Jump List enumeration (2026-12-25): per-user
 * %AppData%\Microsoft\Windows\Recent\
 * AutomaticDestinations\<AppID>.
 * automaticDestinations-ms compound files. Filename
 * AppID maps to catalog truth through
 * shell_agent_jump_appid_map against this poll's
 * launch registry (unmapped/ambiguous files skip
 * exact, never invented; explicit-AppUserModelID
 * files map through the shortcut property read in
 * resolve_lnk, 2026-12-25);
 * the DestList stream is read through structured
 * storage (StgOpenStorage, Microsoft MS-CFB) and
 * parsed by shell_agent_jump_destlist_parse. One
 * locked/corrupt/unmapped file skips that file only,
 * never the poll (assoc precedent); duplicate
 * app+section+target across files (32/64-bit lists
 * for one catalog app) dedupes, orders renumber
 * sequential per app+section cap 16. Missing folder
 * = zero jumps, honest. Guest run unproven,
 * established=false.
 * CustomDestinations beside it (2026-12-25): same
 * AppID filename mapping, flat file read whole
 * (1MiB cap) and parsed by
 * shell_agent_jump_custom_parse into task entries;
 * one bad file skips that file only. Missing
 * Automatic folder no longer skips Custom. */
static void read_jumps(
    const struct shell_agent_launch *launch,
    uint32_t nlaunch,
    struct shell_agent_jump *jump,
    uint32_t jump_cap, uint32_t *njump)
{
    char appdata[MAX_PATH], dir[MAX_PATH];
    char pattern[MAX_PATH];
    WIN32_FIND_DATAA fd;
    HANDLE find;
    HRESULT hr;
    uint32_t i, kept;
    *njump = 0;
    if (nlaunch > SHELL_AGENT_MAX_LAUNCH)
        nlaunch = SHELL_AGENT_MAX_LAUNCH;
    if (SHGetFolderPathA(NULL, CSIDL_APPDATA, NULL,
                         SHGFP_TYPE_CURRENT,
                         appdata) != S_OK)
        return;
    if (snprintf(dir, sizeof(dir),
            "%s\\Microsoft\\Windows\\Recent"
            "\\AutomaticDestinations", appdata)
            >= (int)sizeof(dir) ||
        snprintf(pattern, sizeof(pattern),
            "%s\\*.automaticDestinations-ms", dir)
            >= (int)sizeof(pattern))
        return;
    find = FindFirstFileA(pattern, &fd);
    if (find == INVALID_HANDLE_VALUE)
        goto custom_jumps; /* Custom may still exist */
    hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) {
        FindClose(find);
        goto custom_jumps;
    }
    do {
        char app[SHELL_AGENT_MAX_ID + 1];
        char path[MAX_PATH];
        WCHAR wide[MAX_PATH];
        IStorage *storage = NULL;
        IStream *stream = NULL;
        STATSTG stat;
        unsigned char *buf = NULL;
        struct shell_agent_jump one[SHELL_AGENT_MAX_JUMPS];
        uint32_t none = 0, k;
        if (fd.dwFileAttributes &
                FILE_ATTRIBUTE_DIRECTORY)
            continue;
        if (!shell_agent_jump_appid_map(fd.cFileName,
                launch, nlaunch, app, sizeof(app)))
            continue;
        if (snprintf(path, sizeof(path), "%s\\%s",
                     dir, fd.cFileName)
                >= (int)sizeof(path) ||
            MultiByteToWideChar(CP_ACP, 0, path, -1,
                                wide, MAX_PATH) == 0)
            continue;
        if (StgOpenStorage(wide, NULL,
                STGM_READ | STGM_SHARE_DENY_NONE,
                NULL, 0, &storage) != S_OK)
            continue;
        if (storage->lpVtbl->OpenStream(storage,
                L"DestList", NULL,
                STGM_READ | STGM_SHARE_EXCLUSIVE,
                0, &stream) == S_OK &&
            stream->lpVtbl->Stat(stream, &stat,
                                 STATFLAG_NONAME) == S_OK &&
            stat.cbSize.QuadPart <= (1024 * 1024)) {
            DWORD want = (DWORD)stat.cbSize.QuadPart;
            DWORD got = 0;
            buf = malloc(want ? want : 1);
            if (buf && (want == 0 ||
                    stream->lpVtbl->Read(stream, buf,
                                         want, &got)
                        == S_OK) &&
                got == want &&
                shell_agent_jump_destlist_parse(buf, want,
                    app, one, SHELL_AGENT_MAX_JUMPS,
                    &none) != 0)
                none = 0; /* malformed file skips exact */
        }
        free(buf);
        if (stream)
            stream->lpVtbl->Release(stream);
        storage->lpVtbl->Release(storage);
        for (k = 0; k < none && *njump < jump_cap; k++) {
            uint32_t j;
            int dup = 0;
            for (j = 0; j < *njump; j++)
                if (strcmp(jump[j].app, one[k].app) == 0 &&
                    strcmp(jump[j].section,
                           one[k].section) == 0 &&
                    _stricmp(jump[j].target,
                             one[k].target) == 0)
                    dup = 1;
            if (!dup)
                jump[(*njump)++] = one[k];
        }
    } while (FindNextFileA(find, &fd));
    FindClose(find);
    if (hr == S_OK)
        CoUninitialize();
custom_jumps:
    /* CustomDestinations tasks (2026-12-25): flat
     * per-app files, same AppID mapping, whole-file
     * read capped 1MiB, portable parse. */
    if (snprintf(dir, sizeof(dir),
            "%s\\Microsoft\\Windows\\Recent"
            "\\CustomDestinations", appdata)
            < (int)sizeof(dir) &&
        snprintf(pattern, sizeof(pattern),
            "%s\\*.customDestinations-ms", dir)
            < (int)sizeof(pattern) &&
        (find = FindFirstFileA(pattern, &fd)) !=
            INVALID_HANDLE_VALUE) {
        do {
            char app[SHELL_AGENT_MAX_ID + 1];
            char path[MAX_PATH];
            HANDLE file;
            DWORD size, got = 0;
            unsigned char *buf = NULL;
            struct shell_agent_jump
                one[SHELL_AGENT_MAX_JUMPS];
            uint32_t none = 0, k;
            if (fd.dwFileAttributes &
                    FILE_ATTRIBUTE_DIRECTORY)
                continue;
            if (!shell_agent_jump_appid_map(
                    fd.cFileName, launch, nlaunch,
                    app, sizeof(app)))
                continue;
            if (snprintf(path, sizeof(path),
                    "%s\\%s", dir, fd.cFileName)
                    >= (int)sizeof(path))
                continue;
            file = CreateFileA(path, GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE |
                FILE_SHARE_DELETE, NULL,
                OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL,
                NULL);
            if (file == INVALID_HANDLE_VALUE)
                continue;
            size = GetFileSize(file, NULL);
            if (size != INVALID_FILE_SIZE &&
                size <= (1024 * 1024)) {
                buf = malloc(size ? size : 1);
                if (buf && (size == 0 ||
                        (ReadFile(file, buf, size,
                                  &got, NULL) &&
                         got == size)) &&
                    shell_agent_jump_custom_parse(
                        buf, size, app, one,
                        SHELL_AGENT_MAX_JUMPS,
                        &none) != 0)
                    none = 0; /* bad file skips exact */
            }
            free(buf);
            CloseHandle(file);
            for (k = 0; k < none &&
                        *njump < jump_cap; k++) {
                uint32_t j;
                int dup = 0;
                for (j = 0; j < *njump; j++)
                    if (strcmp(jump[j].app,
                               one[k].app) == 0 &&
                        strcmp(jump[j].section,
                               one[k].section) == 0 &&
                        _stricmp(jump[j].target,
                                 one[k].target) == 0 &&
                        strcmp(jump[j].label,
                               one[k].label) == 0)
                        dup = 1;
                if (!dup)
                    jump[(*njump)++] = one[k];
            }
        } while (FindNextFileA(find, &fd));
        FindClose(find);
    }
    /* Renumber per app+section (merged files), drop
     * past order 15 exact. */
    kept = 0;
    for (i = 0; i < *njump; i++) {
        uint32_t j, order = 0;
        for (j = 0; j < kept; j++)
            if (strcmp(jump[j].app, jump[i].app) == 0 &&
                strcmp(jump[j].section,
                       jump[i].section) == 0)
                order++;
        if (order >= 16)
            continue;
        jump[kept] = jump[i];
        jump[kept].order = order;
        kept++;
    }
    *njump = kept;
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

/* Pin write-back (2026-12-25): a pinned shortcut
 * created for an explicit-AUMID app must carry the
 * same System.AppUserModel.ID or the pin groups
 * under the exe-path identity and its Jump List
 * splits from the Start shortcut's. Set + Commit
 * before IPersistFile::Save; failure refuses the
 * pin whole (never a silently split identity).
 * No AUMID known = nothing set, exact old shape. */
static int write_link_aumid(
    IShellLinkA *link,
    const struct shell_agent_launch *launch)
{
    IPropertyStore *store = NULL;
    PROPVARIANT pv;
    WCHAR wide[129];
    int rc = -1;
    if (!launch->app_user_model_id[0])
        return 0;
    if (MultiByteToWideChar(CP_UTF8, 0,
            launch->app_user_model_id, -1, wide,
            129) == 0)
        return -1;
    if (link->lpVtbl->QueryInterface(
            link, &IID_IPropertyStore,
            (void **)&store) != S_OK)
        return -1;
    PropVariantInit(&pv);
    pv.vt = VT_LPWSTR;
    pv.pwszVal = wide;
    if (store->lpVtbl->SetValue(
            store, &PKEY_AppUserModel_ID, &pv) == S_OK &&
        store->lpVtbl->Commit(store) == S_OK)
        rc = 0;
    /* pv.pwszVal is stack-owned here: do not
     * PropVariantClear (it would CoTaskMemFree it). */
    store->lpVtbl->Release(store);
    return rc;
}

int shell_agent_win_pin(
    void *ctx, int kind,
    const struct shell_agent_launch *launch)
{
    char dir[MAX_PATH], path[MAX_PATH];
    (void)ctx;
    if (!launch || !launch->id[0] ||
        pinned_folder(dir, sizeof(dir)) != 0)
        return -1;
    if (kind == SHELL_AGENT_INTENT_PIN) {
        IShellLinkA *link = NULL;
        IPersistFile *file = NULL;
        WCHAR wide[MAX_PATH];
        int rc = -1;
        if (!launch->target[0])
            return -1;
        SHCreateDirectoryExA(NULL, dir, NULL);
        if (snprintf(path, sizeof(path), "%s\\%s.lnk",
                dir, launch->name[0] ? launch->name
                                     : launch->id)
                >= (int)sizeof(path))
            return -1;
        if (CoCreateInstance(&CLSID_ShellLink, NULL,
                CLSCTX_INPROC_SERVER, &IID_IShellLinkA,
                (void **)&link) != S_OK)
            return -1;
        if (link->lpVtbl->QueryInterface(
                link, &IID_IPersistFile,
                (void **)&file) == S_OK &&
            link->lpVtbl->SetPath(link,
                launch->target) == S_OK &&
            (!launch->args[0] ||
             link->lpVtbl->SetArguments(
                 link, launch->args) == S_OK) &&
            (!launch->workdir[0] ||
             link->lpVtbl->SetWorkingDirectory(
                 link, launch->workdir) == S_OK) &&
            write_link_aumid(link, launch) == 0 &&
            MultiByteToWideChar(CP_ACP, 0, path, -1,
                                wide, MAX_PATH) != 0 &&
            file->lpVtbl->Save(file, wide, TRUE) == S_OK)
            rc = 0;
        if (file)
            file->lpVtbl->Release(file);
        if (link)
            link->lpVtbl->Release(link);
        return rc;
    }
    if (kind == SHELL_AGENT_INTENT_UNPIN) {
        /* Delete the pinned .lnk matching by shortcut
         * name, else by resolved target basename
         * group == app id (stale-pin shape). */
        char pattern[MAX_PATH];
        WIN32_FIND_DATAA fd;
        HANDLE find;
        if (snprintf(pattern, sizeof(pattern),
                "%s\\*.lnk", dir) >= (int)sizeof(pattern))
            return -1;
        find = FindFirstFileA(pattern, &fd);
        if (find == INVALID_HANDLE_VALUE)
            return -1;
        do {
            char name[MAX_PATH];
            size_t len = strlen(fd.cFileName);
            int match = 0;
            snprintf(name, sizeof(name), "%s",
                     fd.cFileName);
            if (len > 4)
                name[len - 4] = '\0';
            if (launch->name[0] &&
                _stricmp(name, launch->name) == 0)
                match = 1;
            if (!match && launch->target[0]) {
                struct shell_agent_launch one[1];
                struct launch_ctx lc;
                memset(&lc, 0, sizeof(lc));
                lc.launch = one;
                lc.cap = 1;
                if (snprintf(path, sizeof(path),
                        "%s\\%s", dir, fd.cFileName)
                        < (int)sizeof(path)) {
                    resolve_lnk(path, name, &lc);
                    if (lc.count == 1 &&
                        _stricmp(one[0].target,
                                 launch->target) == 0)
                        match = 1;
                }
            }
            if (match) {
                int rc;
                if (snprintf(path, sizeof(path),
                        "%s\\%s", dir, fd.cFileName)
                        >= (int)sizeof(path)) {
                    FindClose(find);
                    return -1;
                }
                rc = DeleteFileA(path) ? 0 : -1;
                FindClose(find);
                return rc;
            }
        } while (FindNextFileA(find, &fd));
        FindClose(find);
        return -1;
    }
    return -1;
}

int shell_agent_win_read(void *ctx,
                         struct shell_agent_identity *identity,
                         struct shell_agent_window *wins,
                         uint32_t cap, uint32_t *nwins,
                         struct shell_agent_tray *tray,
                         uint32_t tray_cap, uint32_t *ntray,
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
                         uint32_t *nassoc)
{
    struct shell_agent_win *w = ctx;
    struct enum_ctx c;
    (void)toast;
    (void)toast_cap;
    *nwins = 0;
    *ntray = 0;
    *nlaunch = 0;
    /* Notification-listener seam (shell_agent_win.h):
     * no owner truth available to this source yet, so
     * zero toasts originate, never invented. */
    *ntoast = 0;
    *njump = 0; /* filled after launch registry */
    *nassoc = 0; /* filled after launch registry */
    if (read_identity(w, identity) != 0)
        return -1;
    if (read_tray(tray, tray_cap, ntray) != 0)
        return -1;
    read_launch(launch, launch_cap, nlaunch);
    read_assocs(launch,
                *nlaunch < launch_cap ? *nlaunch
                                      : launch_cap,
                assoc, assoc_cap, nassoc);
    read_jumps(launch,
               *nlaunch < launch_cap ? *nlaunch
                                     : launch_cap,
               jump, jump_cap, njump);
    flash_pump(w);
    c.wins = wins;
    c.cap = cap;
    c.count = 0;
    c.agent = w;
    c.foreground = GetForegroundWindow();
    if (c.foreground)
        flash_set(w, (uint64_t)(uintptr_t)
                  c.foreground, 0);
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
 * SW_MINIMIZE, verified IsIconic exact. Maximize
 * (kind 12): ShowWindow SW_MAXIMIZE, verified
 * IsZoomed exact. Task-restore (kind 13, minimized
 * or maximized): ShowWindow SW_RESTORE, verified
 * not-IsZoomed and not-IsIconic exact. Close (6):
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
        kind == SHELL_AGENT_INTENT_MAXIMIZE ||
        kind == SHELL_AGENT_INTENT_TASK_RESTORE ||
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
        if (kind == SHELL_AGENT_INTENT_MAXIMIZE) {
            if (!IsZoomed(w))
                ShowWindow(w, SW_MAXIMIZE);
            return IsZoomed(w) ? 0 : -1;
        }
        if (kind == SHELL_AGENT_INTENT_TASK_RESTORE) {
            if (IsIconic(w) || IsZoomed(w))
                ShowWindow(w, SW_RESTORE);
            return (!IsIconic(w) && !IsZoomed(w))
                ? 0 : -1;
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

int shell_agent_win_jump(
    void *ctx, const struct shell_agent_jump *jump)
{
    HINSTANCE rc;
    (void)ctx;
    if (!jump || !jump->target[0])
        return -1;
    /* Task targets with arguments ride as
     * "\"<path>\" <args>" (CustomDestinations
     * parse); split exe/args exact, a malformed
     * quoted shape refuses whole, never executes
     * a guessed path. Plain targets (pinned/
     * recent destinations) open as before. */
    if (jump->target[0] == '"') {
        char exe[257];
        const char *close =
            strchr(jump->target + 1, '"');
        size_t n;
        if (!close || close == jump->target + 1 ||
            (close[1] != ' ' && close[1] != '\0'))
            return -1;
        n = (size_t)(close - (jump->target + 1));
        if (n >= sizeof(exe))
            return -1;
        memcpy(exe, jump->target + 1, n);
        exe[n] = '\0';
        rc = ShellExecuteA(NULL, "open", exe,
            close[1] == ' ' && close[2]
                ? close + 2 : NULL,
            NULL, SW_SHOWNORMAL);
        return (INT_PTR)rc > 32 ? 0 : -1;
    }
    rc = ShellExecuteA(NULL, "open", jump->target,
                       NULL, NULL, SW_SHOWNORMAL);
    return (INT_PTR)rc > 32 ? 0 : -1;
}

/* Frame capture (shell_agent_win.h): PrintWindow
 * PW_RENDERFULLCONTENT into a reusable DIB section.
 * One capture at a time on the agent thread; the
 * portable core downscales before the next call. */
int shell_agent_win_capture(void *ctx, uint64_t hwnd,
                            int32_t *x, int32_t *y,
                            uint32_t *w, uint32_t *h,
                            const uint8_t **pixels,
                            uint32_t *stride)
{
    static HDC memdc;
    static HBITMAP dib;
    static uint8_t *bits;
    static uint32_t dib_w, dib_h;
    HWND win = (HWND)(uintptr_t)hwnd;
    RECT rect;
    BITMAPINFO bi;
    HGDIOBJ old;
    (void)ctx;
    if (!x || !y || !w || !h || !pixels || !stride ||
        !win || !IsWindow(win) ||
        !IsWindowVisible(win) || IsIconic(win) ||
        !GetWindowRect(win, &rect))
        return -1;
    *x = rect.left;
    *y = rect.top;
    *w = (uint32_t)(rect.right - rect.left);
    *h = (uint32_t)(rect.bottom - rect.top);
    if (*w == 0 || *h == 0 || *w > 8192u ||
        *h > 8192u ||
        (uint64_t)*w * *h > 16777216u)
        return -1;
    if (!memdc) {
        memdc = CreateCompatibleDC(NULL);
        if (!memdc)
            return -1;
    }
    if (!dib || dib_w != *w || dib_h != *h) {
        if (dib) {
            DeleteObject(dib);
            dib = NULL;
            bits = NULL;
        }
        memset(&bi, 0, sizeof(bi));
        bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
        bi.bmiHeader.biWidth = (LONG)*w;
        bi.bmiHeader.biHeight = -(LONG)*h; /* top-down */
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        dib = CreateDIBSection(memdc, &bi, DIB_RGB_COLORS,
                               (void **)&bits, NULL, 0);
        if (!dib || !bits)
            return -1;
        dib_w = *w;
        dib_h = *h;
    }
    old = SelectObject(memdc, dib);
    if (!old || old == HGDI_ERROR)
        return -1;
    /* PW_RENDERFULLCONTENT = 2 (Win8.1+). */
    if (!PrintWindow(win, memdc, 2)) {
        SelectObject(memdc, old);
        return -1;
    }
    SelectObject(memdc, old);
    *pixels = bits;
    *stride = *w * 4u;
    return 0;
}

/* Cursor read (shell_agent_win.h): standard IDC_*
 * handle match only; custom cursors fail closed. */
int shell_agent_win_cursor(void *ctx, uint64_t *hwnd,
                           uint32_t *shape)
{
    /* seat shape code -> IDC_* resource id */
    static const uint32_t idc[] = {
        0, 32512, /* default IDC_ARROW */
        32513,    /* text IDC_IBEAM */
        32514,    /* wait IDC_WAIT */
        32515,    /* crosshair IDC_CROSS */
        32516,    /* vertical-text IDC_UPARROW */
        32642,    /* nwse-resize IDC_SIZENWSE */
        32643,    /* nesw-resize IDC_SIZENESW */
        32644,    /* ew-resize IDC_SIZEWE */
        32645,    /* ns-resize IDC_SIZENS */
        32646,    /* all-scroll IDC_SIZEALL */
        32648,    /* not-allowed IDC_NO */
        32649,    /* pointer IDC_HAND */
        32650,    /* progress IDC_APPSTARTING */
        32651,    /* help IDC_HELP */
    };
    CURSORINFO ci;
    HWND under, root;
    uint32_t i;
    (void)ctx;
    if (!hwnd || !shape)
        return -1;
    memset(&ci, 0, sizeof(ci));
    ci.cbSize = sizeof(ci);
    if (!GetCursorInfo(&ci))
        return -1;
    under = WindowFromPoint(ci.ptScreenPos);
    root = under ? GetAncestor(under, GA_ROOT) : NULL;
    *hwnd = (uint64_t)(uintptr_t)root;
    if (!(ci.flags & CURSOR_SHOWING) || !ci.hCursor) {
        *shape = 0; /* hidden */
        return 0;
    }
    for (i = 1; i < sizeof(idc) / sizeof(idc[0]); i++) {
        HCURSOR std_cur = LoadCursorA(
            NULL, MAKEINTRESOURCEA(idc[i]));
        if (std_cur && std_cur == ci.hCursor) {
            *shape = i;
            return 0;
        }
    }
    return -1; /* custom/unknown: fail closed */
}
