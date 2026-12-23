/* RustyTree LiberNT shell host (glue only).
   LiberNT explorer.exe asserts before creating Progman /
   Shell_TrayWnd, so Open-Shell cannot find the shell.
   Session splice (2026-12-20): each ntlayer process loads
   its own win32k.sys, so a StartMenu.exe CHILD is a separate
   win32k session and NtUserFindWindowEx(Progman) = 0 there.
   Fix is splicing, not a new shell: this host creates
   Progman + Shell_TrayWnd and loads Open-Shell's own
   StartMenuDLL.dll IN THIS PROCESS (same session, same
   desktop arena), then calls its exported InitManagers /
   FindTaskBar / ToggleStartMenu — the same exports
   StartMenu.exe -nohook uses (HOOK_NONE path).
   Windowed by default (Mikal 2026-12-20: "Don't start in
   full screen. Start it in windowed mode."): 1280x720
   window with caption/close box; RT_FULLSCREEN=1 only on
   explicit request. Membrane arm: LiberNT is
   ReactOS-derived, not genuine Windows. Open-Shell credit
   in docs/ONE-ROOT-SPLICE.md. */
#define INITGUID
#include <windows.h>
#include <shlobj.h>
#include <knownfolders.h>
#include <shlwapi.h>
static const GUID BHID_SFObject_RT =
    {0x3981e225,0xf559,0x11d3,{0x8e,0x3a,0x00,0xc0,0x4f,0x68,0x37,0xd5}};
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef HWND (WINAPI *find_taskbar_fn)(DWORD);
typedef HWND (WINAPI *toggle_fn)(int, BOOL);
typedef void (WINAPI *init_managers_fn)(BOOL);
typedef void (WINAPI *wait_init_fn)(void);

static HWND g_progman, g_tray, g_menu, g_clock, g_defview;
static toggle_fn g_toggle;
static int g_win_w = 1280, g_win_h = 720;

static void diag(const char *what, long long v)
{
    fprintf(stderr, "[shell-host] %s = %lld (0x%llx) err=%lu\n",
            what, v, v, (unsigned long)GetLastError());
    fflush(stderr);
}

static void diag_metrics(void)
{
    HDC dc = GetDC(NULL);
    diag("LOGPIXELSX", GetDeviceCaps(dc, LOGPIXELSX));
    diag("LOGPIXELSY", GetDeviceCaps(dc, LOGPIXELSY));
    TEXTMETRICW tm; GetTextMetricsW(dc, &tm);
    diag("text tmHeight", tm.tmHeight);
    diag("text tmAveCharWidth", tm.tmAveCharWidth);
    ReleaseDC(NULL, dc);
    diag("SM_CYMENU", GetSystemMetrics(SM_CYMENU));
    diag("SM_CYMENUCHECK", GetSystemMetrics(SM_CYMENUCHECK));
    diag("SM_CXSMICON", GetSystemMetrics(SM_CXSMICON));
    diag("SM_CYSMICON", GetSystemMetrics(SM_CYSMICON));
    diag("SM_CXICON", GetSystemMetrics(SM_CXICON));
    diag("SM_CYICON", GetSystemMetrics(SM_CYICON));
    diag("SM_CXSCREEN", GetSystemMetrics(SM_CXSCREEN));
    diag("SM_CYSCREEN", GetSystemMetrics(SM_CYSCREEN));
    NONCLIENTMETRICSW ncm; ncm.cbSize = sizeof ncm;
    if (SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof ncm, &ncm, 0)) {
        diag("ncm menu font lfHeight", ncm.lfMenuFont.lfHeight);
        diag("ncm caption font lfHeight", ncm.lfCaptionFont.lfHeight);
        diag("ncm iMenuHeight", ncm.iMenuHeight);
    } else diag("SPI_GETNONCLIENTMETRICS failed", 0);
    RECT wa; SystemParametersInfoW(SPI_GETWORKAREA, 0, &wa, 0);
    diag("workarea left", wa.left); diag("workarea top", wa.top);
    diag("workarea right", wa.right); diag("workarea bottom", wa.bottom);
}
static void toggle_menu(void)
{
    diag_metrics();
    if (!g_toggle) { diag("toggle: StartMenuDLL not loaded", 0); return; }
    g_menu = g_toggle(-1, FALSE);
    diag("ToggleStartMenu(-1,FALSE) menu hwnd", (long long)(LONG_PTR)g_menu);
    if (!g_menu) {
        g_menu = g_toggle(0, FALSE);
        diag("ToggleStartMenu(0,FALSE) menu hwnd", (long long)(LONG_PTR)g_menu);
    }
    diag("FindWindow OpenShell.CMenuContainer",
         (long long)(LONG_PTR)FindWindowW(L"OpenShell.CMenuContainer", NULL));
    if (g_menu) {
        RECT r; GetWindowRect(g_menu, &r);
        diag("menu rect left", r.left); diag("menu rect top", r.top);
        diag("menu rect right", r.right); diag("menu rect bottom", r.bottom);
        diag("menu visible", IsWindowVisible(g_menu));
        diag("menu exstyle", GetWindowLongW(g_menu, GWL_EXSTYLE));
        diag("menu style", GetWindowLongW(g_menu, GWL_STYLE));
        { int kids=0; HWND c=NULL;
          while ((c=FindWindowExW(g_menu,c,NULL,NULL))!=NULL) {
            wchar_t cls[64]={0}, txt[64]={0}; RECT cr;
            GetClassNameW(c,cls,63); GetWindowTextW(c,txt,63);
            GetWindowRect(c,&cr);
            fprintf(stderr,"[shell-host] menu child %d hwnd=%p class=%ls text=%ls rect=%ld,%ld-%ld,%ld vis=%d\n",
              kids,(void*)c,cls,txt,cr.left,cr.top,cr.right,cr.bottom,IsWindowVisible(c));
            kids++; if(kids>40) break;
          }
          diag("menu child count", kids); fflush(stderr); }
        if (r.left < 0 || r.right <= 0) {
            /* Menu placed offscreen left (work-area math with
               windowed tray): splice it above the tray. */
            int w = r.right - r.left, h = r.bottom - r.top;
            if (w < 200) w = 348;
            if (h < 200) h = 480;
            SetWindowPos(g_menu, HWND_TOPMOST, 0,
                         g_win_h - 40 - h, w, h, SWP_SHOWWINDOW);
            GetWindowRect(g_menu, &r);
            diag("menu rect left after splice", r.left);
            diag("menu rect top after splice", r.top);
            diag("menu rect right after splice", r.right);
            diag("menu rect bottom after splice", r.bottom);
        }
        ShowWindow(g_menu, SW_SHOW);
        SetForegroundWindow(g_menu);
        InvalidateRect(g_menu, NULL, TRUE);
        UpdateWindow(g_menu);
    }
}

static LRESULT WINAPI clock_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT || m == WM_ERASEBKGND) {
        HDC dc = GetDC(h); RECT r; GetClientRect(h,&r);
        HBRUSH b = CreateSolidBrush(RGB(107,130,74));
        FillRect(dc,&r,b); DeleteObject(b);
        SYSTEMTIME st; GetLocalTime(&st);
        wchar_t buf[32];
        wsprintfW(buf, L"%02u:%02u", st.wHour, st.wMinute);
        SetBkMode(dc,TRANSPARENT); SetTextColor(dc,RGB(255,255,255));
        DrawTextW(dc,buf,-1,&r,DT_CENTER|DT_VCENTER|DT_SINGLELINE);
        ReleaseDC(h,dc);
        if (m == WM_PAINT) { PAINTSTRUCT ps; BeginPaint(h,&ps); EndPaint(h,&ps); }
        return 1;
    }
    return DefWindowProcW(h,m,w,l);
}
static const wchar_t *g_icon_target[8];
static HWND g_icons[8];
static HICON g_icon_img[8];
static int g_icon_count, g_icon_sel = -1;
static int g_drag_id = -1, g_dragging;
static POINT g_drag_start, g_drag_origin;
static void icon_select(int id, int focus)
{
    int old = g_icon_sel; g_icon_sel = id;
    if (old >= 0 && g_icons[old]) InvalidateRect(g_icons[old], NULL, TRUE);
    if (id >= 0 && g_icons[id]) {
        InvalidateRect(g_icons[id], NULL, TRUE);
        if (focus) SetFocus(g_icons[id]);
    }
    diag("desktop icon selected", id);
}
/* Folder window (2026-12-21, Mikal voice report: desktop
   folder double-click does nothing). Root cause: Home target
   C:\users\mikal went to ShellExecuteW "open" with no working
   Explorer association in the LiberNT root (explorer.exe
   asserts before Progman), so the click died silently.
   Glue fix in this host, same process/session/root: a real
   folder window listing the real directory (FindFirstFileW),
   double-click navigates into subfolders / opens files via
   ShellExecuteW, Backspace goes up, Esc closes. No fake
   contents: empty folder says so, missing folder errors. */
#define RT_FOLDER_MAX 512
#define RT_FOLDER_ROW_H 24
#define RT_FOLDER_HDR_H 34
typedef struct { wchar_t name[MAX_PATH]; int is_dir; } folder_entry;
typedef struct {
    wchar_t path[MAX_PATH];
    folder_entry entries[RT_FOLDER_MAX];
    int count, sel;
} folder_state;
static HWND g_folder;
static int folder_entry_cmp(const void *a, const void *b)
{
    const folder_entry *ea = a, *eb = b;
    if (ea->is_dir != eb->is_dir) return eb->is_dir - ea->is_dir;
    return _wcsicmp(ea->name, eb->name);
}
static void folder_load(HWND h, folder_state *fs)
{
    wchar_t pat[MAX_PATH];
    fs->count = 0; fs->sel = -1;
    wsprintfW(pat, L"%s\\*", fs->path);
    WIN32_FIND_DATAW fd;
    HANDLE fh = FindFirstFileW(pat, &fd);
    if (fh != INVALID_HANDLE_VALUE) {
        do {
            if (!wcscmp(fd.cFileName, L".") ||
                !wcscmp(fd.cFileName, L"..")) continue;
            if (fs->count >= RT_FOLDER_MAX) break;
            folder_entry *e = &fs->entries[fs->count++];
            wcsncpy(e->name, fd.cFileName, MAX_PATH - 1);
            e->name[MAX_PATH - 1] = 0;
            e->is_dir = (fd.dwFileAttributes &
                         FILE_ATTRIBUTE_DIRECTORY) != 0;
        } while (FindNextFileW(fh, &fd));
        FindClose(fh);
    }
    qsort(fs->entries, fs->count, sizeof(folder_entry),
          folder_entry_cmp);
    SetWindowTextW(h, fs->path);
    fprintf(stderr, "[shell-host] folder window path=%ls count=%d err=%lu\n",
            fs->path, fs->count, (unsigned long)GetLastError());
    for (int i = 0; i < fs->count && i < 40; i++)
        fprintf(stderr, "[shell-host] folder entry %d %s %ls\n", i,
                fs->entries[i].is_dir ? "dir" : "file",
                fs->entries[i].name);
    fflush(stderr);
    InvalidateRect(h, NULL, TRUE);
}
static void folder_open_entry(HWND h, folder_state *fs, int idx)
{
    if (idx < 0 || idx >= fs->count) return;
    wchar_t full[MAX_PATH];
    wsprintfW(full, L"%s\\%s", fs->path, fs->entries[idx].name);
    fprintf(stderr, "[shell-host] folder open entry %ls dir=%d\n",
            full, fs->entries[idx].is_dir); fflush(stderr);
    if (fs->entries[idx].is_dir) {
        wcsncpy(fs->path, full, MAX_PATH - 1);
        fs->path[MAX_PATH - 1] = 0;
        folder_load(h, fs);
        SetTimer(g_tray,16,600,NULL);
    } else {
        HINSTANCE r = ShellExecuteW(NULL, L"open", full, NULL, NULL,
                                    SW_SHOWNORMAL);
        diag("folder entry ShellExecute result",
             (long long)(LONG_PTR)r);
    }
}
static void folder_up(HWND h, folder_state *fs)
{
    wchar_t *slash = wcsrchr(fs->path, L'\\');
    if (!slash || slash == fs->path) return;
    if (slash[-1] == L':') slash[1] = 0; /* keep C:\ */
    else *slash = 0;
    folder_load(h, fs);
}
static LRESULT WINAPI folder_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    folder_state *fs =
        (folder_state *)(LONG_PTR)GetWindowLongPtrW(h, GWLP_USERDATA);
    if (m == WM_PAINT && fs) {
        PAINTSTRUCT ps; HDC dc = BeginPaint(h, &ps);
        RECT r; GetClientRect(h, &r);
        FillRect(dc, &r, (HBRUSH)GetStockObject(WHITE_BRUSH));
        RECT hdr = {0, 0, r.right, RT_FOLDER_HDR_H};
        HBRUSH hb = CreateSolidBrush(RGB(107,130,74)); /* Luna Olive */
        FillRect(dc, &hdr, hb); DeleteObject(hb);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(255,255,255));
        RECT ht = {8, 0, r.right - 8, RT_FOLDER_HDR_H};
        DrawTextW(dc, fs->path, -1, &ht,
                  DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        SetTextColor(dc, RGB(0,0,0));
        if (!fs->count) {
            RECT et = {12, RT_FOLDER_HDR_H + 10, r.right - 12,
                       RT_FOLDER_HDR_H + 34};
            DrawTextW(dc, L"(empty folder)", -1, &et, DT_LEFT);
        }
        for (int i = 0; i < fs->count; i++) {
            int y = RT_FOLDER_HDR_H + i * RT_FOLDER_ROW_H;
            if (y > r.bottom) break;
            if (i == fs->sel) {
                RECT sr = {0, y, r.right, y + RT_FOLDER_ROW_H};
                HBRUSH sb = CreateSolidBrush(RGB(0,51,153));
                FillRect(dc, &sr, sb); DeleteObject(sb);
                SetTextColor(dc, RGB(255,255,255));
            } else SetTextColor(dc, RGB(0,0,0));
            RECT ir = {10, y + 4, 26, y + RT_FOLDER_ROW_H - 4};
            HBRUSH ib = CreateSolidBrush(fs->entries[i].is_dir
                ? RGB(230,190,80) : RGB(170,170,170));
            FillRect(dc, &ir, ib); DeleteObject(ib);
            RECT tr = {34, y, r.right - 8, y + RT_FOLDER_ROW_H};
            DrawTextW(dc, fs->entries[i].name, -1, &tr,
                      DT_LEFT | DT_VCENTER | DT_SINGLELINE |
                      DT_END_ELLIPSIS);
        }
        EndPaint(h, &ps); return 0;
    }
    if ((m == WM_LBUTTONDOWN || m == WM_LBUTTONDBLCLK) && fs) {
        int y = (short)HIWORD(l);
        int idx = (y - RT_FOLDER_HDR_H) / RT_FOLDER_ROW_H;
        if (y >= RT_FOLDER_HDR_H && idx >= 0 && idx < fs->count) {
            fs->sel = idx; SetFocus(h);
            InvalidateRect(h, NULL, TRUE);
            diag("folder entry selected", idx);
            if (m == WM_LBUTTONDBLCLK) folder_open_entry(h, fs, idx);
        }
        return 0;
    }
    if (m == WM_KEYDOWN && fs) {
        if (w == VK_RETURN) { folder_open_entry(h, fs, fs->sel); return 0; }
        if (w == VK_BACK) { folder_up(h, fs); return 0; }
        if (w == VK_ESCAPE) { DestroyWindow(h); return 0; }
        if (w == VK_DOWN && fs->sel + 1 < fs->count) fs->sel++;
        if (w == VK_UP && fs->sel > 0) fs->sel--;
        InvalidateRect(h, NULL, TRUE);
        return 0;
    }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    if (m == WM_DESTROY) {
        if (g_folder == h) g_folder = NULL;
        free(fs); SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        diag("folder window closed", 1);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}
static void open_folder(const wchar_t *path)
{
    DWORD attrs = GetFileAttributesW(path);
    fprintf(stderr, "[shell-host] open folder %ls attrs=0x%lx err=%lu\n",
            path, (unsigned long)attrs, (unsigned long)GetLastError());
    fflush(stderr);
    if (attrs == INVALID_FILE_ATTRIBUTES ||
        !(attrs & FILE_ATTRIBUTE_DIRECTORY)) {
        diag("open folder: not a directory", 0);
        return;
    }
    folder_state *fs = calloc(1, sizeof *fs);
    if (!fs) return;
    wcsncpy(fs->path, path, MAX_PATH - 1);
    /* Trim trailing slash except drive root C:\ */
    size_t n = wcslen(fs->path);
    while (n > 3 && fs->path[n-1] == L'\\') fs->path[--n] = 0;
    fs->sel = -1;
    HWND h = CreateWindowExW(0, L"RustyTreeFolder", fs->path,
        WS_OVERLAPPEDWINDOW | WS_VISIBLE, 180, 70, 760, 520,
        NULL, NULL, GetModuleHandleW(NULL), NULL);
    diag("folder window hwnd", (long long)(LONG_PTR)h);
    if (!h) { free(fs); return; }
    SetWindowLongPtrW(h, GWLP_USERDATA, (LONG_PTR)fs);
    g_folder = h;
    folder_load(h, fs);
    ShowWindow(h, SW_SHOW);
    SetForegroundWindow(h);
    SetFocus(h);
    UpdateWindow(h);
    /* Stale-paint band over new windows (PC tearing report):
       repaint pulses so contents paint over it. */
    SetTimer(g_tray,16,600,NULL);
}
/* LiberNT explorer first (Mikal 2026-12-21: genuine Microsoft
   explorer opening is tripping him out; use LiberNT explorer
   explicitly, never KDE/Dolphin, never silent MS fallback).
   Proven 2026-12-21 container: C:\\Windows\\explorer.exe in
   this root IS LiberNT (sha256 matches seed), and it asserts
   sdk\\lib\\atl\\atlwin.h:1210 ::IsWindow(hWnd) standalone,
   with folder arg, /n, and with this shell host present.
   Wire: launch it explicitly, auto-click Ignore on its
   assertion dialog (same NT_SESSION), watch for a real
   CabinetWClass/ExploreWClass folder window; only if none
   paints, open the shell-host folder window and log loudly. */
static wchar_t g_pending_folder[MAX_PATH];
static int g_explorer_polls;
static BOOL CALLBACK explorer_enum_cb(HWND h, LPARAM lp)
{
    wchar_t cls[128]={0}, txt[256]={0};
    GetClassNameW(h,cls,127); GetWindowTextW(h,txt,255);
    if (!wcscmp(cls,L"CabinetWClass") || !wcscmp(cls,L"ExploreWClass")) {
        *(HWND*)lp = h; return FALSE;
    }
    if (wcsstr(txt,L"ReactOS") || wcsstr(txt,L"Assertion")) {
        HWND btn = FindWindowExW(h,NULL,L"Button",L"Ignore");
        if (!btn) btn = FindWindowExW(h,NULL,NULL,L"&Ignore");
        fprintf(stderr,"[shell-host] explorer assertion dialog hwnd=%p class=%ls title=%ls ignore=%p\n",
                (void*)h,cls,txt,(void*)btn); fflush(stderr);
        if (btn) SendMessageW(btn,BM_CLICK,0,0);
    }
    return TRUE;
}
static void open_folder_explorer(const wchar_t *path)
{
    /* Default folder opener (2026-12-21, proven membrane):
       real LiberNT CabinetWClass via browseui in this shell
       process. Root causes fixed: Progman registered
       SetShellWindow + Winlogon Shell=shell-host (explorer
       no longer StartWithDesktop ignoring path),
       InitCommonControlsEx (ReBarWindow32 class), ShellWindows
       + MenuBand CLSID registrations (80040154).
       RT_EXPLORER_ARGS=<args> probes explorer.exe child;
       RT_FOLDER_FALLBACK=1 forces shell-host folder window.
       No cabinet in 40 polls -> shell-host fallback, logged. */
    { char ea[128]={0};
      BOOL probe_exe = GetEnvironmentVariableA("RT_EXPLORER_ARGS",ea,sizeof ea)
          && ea[0] && strcmp(ea,"browseui");
      char fb[8]={0};
      if (GetEnvironmentVariableA("RT_FOLDER_FALLBACK",fb,sizeof fb)
          && fb[0]=='1') { open_folder(path); return; }
      if (!probe_exe) {
        /* Direct browseui cabinet in shell process:
           SHOpenNewFrame (browseui ordinal 103) ->
           SHOpenFolderWindow -> BrowserThreadProc ->
           CShellBrowser BrowseObject -> CabinetWClass. */
        typedef HRESULT (WINAPI *open_frame_fn)(void*,void*,long,DWORD);
        typedef void* (WINAPI *il_create_fn)(LPCWSTR);
        HMODULE bu=LoadLibraryW(L"browseui.dll");
        HMODULE sh=LoadLibraryW(L"shell32.dll");
        open_frame_fn open_frame=bu?(open_frame_fn)(void*)
            GetProcAddress(bu,MAKEINTRESOURCEA(103)):NULL;
        il_create_fn il_create=sh?(il_create_fn)(void*)
            GetProcAddress(sh,"ILCreateFromPathW"):NULL;
        void *pidl=il_create?il_create(path):NULL;
        if (!pidl && path[0]==L':' && path[1]==L':') {
            /* ILCreateFromPathW returns NULL for ::{CLSID}
               namespace (proven paint leg pidl=0 hr=0, no
               window). SHParseDisplayName is the documented
               shell-namespace parse. RustyTree glue only. */
            typedef HRESULT (WINAPI *parse_fn)(LPCWSTR,void*,void**,ULONG,ULONG*);
            parse_fn parse=sh?(parse_fn)(void*)
                GetProcAddress(sh,"SHParseDisplayName"):NULL;
            ULONG attr=0; HRESULT phr=parse?parse(path,NULL,&pidl,0,&attr):E_FAIL; /* psfgaoOut must be non-NULL (Wine/ReactOS SHParseDisplayName E_INVALIDARG otherwise, proven) */
            fprintf(stderr,"[shell-host] SHParseDisplayName %ls pidl=%p hr=0x%lx\n",
                    path,pidl,(unsigned long)phr); fflush(stderr);
            if (!pidl) {
                /* CSIDL_CONTROLS=3: virtual folder containing
                   icons for Control Panel applications. */
                typedef HRESULT (WINAPI *csidl_fn)(HWND,int,void**);
                csidl_fn csidl=sh?(csidl_fn)(void*)GetProcAddress(
                    sh,"SHGetSpecialFolderLocation"):NULL;
                HRESULT chr=csidl?csidl(NULL,3,&pidl):E_FAIL;
                fprintf(stderr,"[shell-host] SHGetSpecialFolderLocation CSIDL_CONTROLS pidl=%p hr=0x%lx\n",
                        pidl,(unsigned long)chr); fflush(stderr);
            }
        }
        HRESULT hr=open_frame?open_frame(pidl,NULL,-1,1):E_FAIL;
        fprintf(stderr,"[shell-host] browseui direct cabinet path=%ls bu=%p open_frame=%p pidl=%p hr=0x%lx err=%lu\n",
                path,(void*)bu,(void*)open_frame,pidl,(unsigned long)hr,
                (unsigned long)GetLastError()); fflush(stderr);
        wcsncpy(g_pending_folder,path,MAX_PATH-1);
        g_pending_folder[MAX_PATH-1]=0;
        g_explorer_polls=0;
        SetTimer(g_tray,15,700,NULL);
        return;
      } }
    wcsncpy(g_pending_folder,path,MAX_PATH-1);
    g_pending_folder[MAX_PATH-1]=0;
    /* Spawn on a thread: CreateProcess of probe/explorer can
       block on session init while this WndProc holds the
       shell loop (proven 2026-12-21: parent stuck, probe
       child already looping). Probe child shares session
       arena via NT_SESSION_FD inheritance; separate ntlayer
       tree sees zero windows. */
    extern DWORD WINAPI explorer_spawn_thread(LPVOID);
    HANDLE th=CreateThread(NULL,0,explorer_spawn_thread,NULL,0,NULL);
    if (th) CloseHandle(th);
    g_explorer_polls=0;
    SetTimer(g_tray,15,700,NULL);
}
DWORD WINAPI explorer_spawn_thread(LPVOID unused)
{
    (void)unused;
    SetEnvironmentVariableA("RT_EXPLORER_IGNORE","1");
    STARTUPINFOW psi; PROCESS_INFORMATION ppi;
    memset(&psi,0,sizeof psi); psi.cb=sizeof psi;
    memset(&ppi,0,sizeof ppi);
    BOOL pok=CreateProcessW(L"C:\\RustyTree\\shell-host.exe",
        L"\"C:\\RustyTree\\shell-host.exe\"",NULL,NULL,
        FALSE,0,NULL,NULL,&psi,&ppi);
    fprintf(stderr,"[shell-host] explorer-ignore probe child ok=%d pid=%lu err=%lu\n",
            pok,(unsigned long)ppi.dwProcessId,
            (unsigned long)GetLastError()); fflush(stderr);
    if (ppi.hProcess) CloseHandle(ppi.hProcess);
    if (ppi.hThread) CloseHandle(ppi.hThread);
    SetEnvironmentVariableA("RT_EXPLORER_IGNORE",NULL);
    wchar_t cmd[MAX_PATH+128];
    /* RT_EXPLORER_ARGS probe override: %s = folder path. */
    char ea[128]={0};
    if (GetEnvironmentVariableA("RT_EXPLORER_ARGS",ea,sizeof ea) && ea[0]) {
        wchar_t fmt[160]; MultiByteToWideChar(CP_ACP,0,ea,-1,fmt,160);
        wsprintfW(cmd,L"\"C:\\Windows\\explorer.exe\" %s",fmt);
        /* substitute %s placeholder manually */
        wchar_t *ph=wcsstr(cmd,L"%s");
        if (ph) { wchar_t tail[MAX_PATH+128];
            wcsncpy(tail,ph+2,MAX_PATH+127); tail[MAX_PATH+127]=0;
            *ph=0; wcsncat(cmd,g_pending_folder,MAX_PATH+127);
            wcsncat(cmd,tail,MAX_PATH+127); }
    } else
        wsprintfW(cmd,L"\"C:\\Windows\\explorer.exe\" /n,\"%s\"",g_pending_folder);
    fprintf(stderr,"[shell-host] explorer cmd=%ls\n",cmd); fflush(stderr);
    STARTUPINFOW si; PROCESS_INFORMATION pi;
    memset(&si,0,sizeof si); si.cb=sizeof si; memset(&pi,0,sizeof pi);
    BOOL ok=CreateProcessW(L"C:\\Windows\\explorer.exe",cmd,NULL,NULL,
                           FALSE,0,NULL,NULL,&si,&pi);
    fprintf(stderr,"[shell-host] LiberNT explorer explicit launch path=%ls ok=%d pid=%lu err=%lu\n",
            g_pending_folder,ok,(unsigned long)pi.dwProcessId,
            (unsigned long)GetLastError()); fflush(stderr);
    if (pi.hProcess) {
        DWORD wr=WaitForSingleObject(pi.hProcess,45000);
        DWORD ec=0; GetExitCodeProcess(pi.hProcess,&ec);
        fprintf(stderr,"[shell-host] explorer child wait=%lu exit=%lu\n",
                (unsigned long)wr,(unsigned long)ec); fflush(stderr);
        CloseHandle(pi.hProcess);
    }
    if (pi.hThread) CloseHandle(pi.hThread);
    return 0;
}
static void icon_launch(int id)
{
    const wchar_t *target = (id>=0 && id<8) ? g_icon_target[id] : NULL;
    fprintf(stderr,"[shell-host] desktop icon launch id=%d target=%ls\n",
            id, target?target:L"(null)"); fflush(stderr);
    if (!target) return;
    DWORD attrs = GetFileAttributesW(target);
    if (attrs != INVALID_FILE_ATTRIBUTES &&
        (attrs & FILE_ATTRIBUTE_DIRECTORY)) {
        open_folder_explorer(target);
        return;
    }
    if (wcsstr(target,L"explorer.exe")) {
        open_folder_explorer(L"C:\\");
        return;
    }
    if (wcsstr(target,L"control.exe")) {
        /* Classic-view cabinet route (2026-12-21): control.exe
           opens category DUI view; its top band tears in
           LiberNT win32k buffered-DC blit (heal x3, child
           invalidate, WM_SIZE, ForceClassicControlPanel=1
           all proven ignored/no-heal). Icons view is a
           different shell namespace CLSID
           {21EC2020-3AEA-1069-A2DD-08002B30309D} ("always
           Icons view"; category is {26EE0668-...}), painted
           by browseui cabinet listview, same clean path as
           folder cabinet. Route dblclick there via
           SHOpenNewFrame; no-cabinet fallback opens
           control.exe category view, logged, never silent. */
        fprintf(stderr,"[shell-host] control panel classic cabinet route ::{21EC2020-3AEA-1069-A2DD-08002B30309D}\n");
        fflush(stderr);
        open_folder_explorer(
          L"::{21EC2020-3AEA-1069-A2DD-08002B30309D}");
        return;
    }
    HINSTANCE r = ShellExecuteW(NULL,L"open",target,NULL,NULL,SW_SHOWNORMAL);
    diag("desktop icon ShellExecute result",(long long)(LONG_PTR)r);
}
static LRESULT WINAPI icon_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    int id = (int)(LONG_PTR)GetWindowLongPtrW(h,GWLP_USERDATA);
    if (m == WM_ERASEBKGND) return 1;
    if (m == WM_PAINT) {
        PAINTSTRUCT ps; HDC dc = BeginPaint(h,&ps); RECT r; GetClientRect(h,&r);
        FillRect(dc,&r,(HBRUSH)GetStockObject(BLACK_BRUSH));
        if (id == g_icon_sel) {
            HBRUSH b=CreateSolidBrush(RGB(0,51,153));
            RECT sr={2,2,r.right-2,r.bottom-2}; FillRect(dc,&sr,b); DeleteObject(b);
            DrawFocusRect(dc,&sr);
        }
        if (id>=0 && id<8 && g_icon_img[id])
            DrawIconEx(dc,(r.right-32)/2,4,g_icon_img[id],32,32,0,NULL,DI_NORMAL);
        else {
            RECT ir={(r.right-32)/2,4,(r.right+32)/2,36};
            HBRUSH ib=CreateSolidBrush(RGB(107,130,74));
            FillRect(dc,&ir,ib); DeleteObject(ib);
        }
        SetBkMode(dc,TRANSPARENT); SetTextColor(dc,RGB(255,255,255));
        wchar_t txt[64]={0}; GetWindowTextW(h,txt,63);
        RECT tr={2,40,r.right-2,r.bottom-2};
        DrawTextW(dc,txt,-1,&tr,DT_CENTER|DT_WORDBREAK|DT_END_ELLIPSIS);
        EndPaint(h,&ps); return 0;
    }
    if (m == WM_LBUTTONDOWN) {
        icon_select(id,1); SetCapture(h);
        g_drag_id=id; g_dragging=0;
        g_drag_start.x=(short)LOWORD(l); g_drag_start.y=(short)HIWORD(l);
        RECT wr; GetWindowRect(h,&wr);
        POINT p={wr.left,wr.top}; ScreenToClient(GetParent(h),&p);
        g_drag_origin=p;
        diag("desktop icon click id",id); return 0;
    }
    if (m == WM_MOUSEMOVE && g_drag_id==id && (w & MK_LBUTTON)) {
        int dx=(short)LOWORD(l)-g_drag_start.x;
        int dy=(short)HIWORD(l)-g_drag_start.y;
        if (!g_dragging && (dx*dx+dy*dy >= 16)) {
            g_dragging=1; diag("desktop icon drag start id",id);
        }
        if (g_dragging) {
            RECT pr,wr; GetClientRect(GetParent(h),&pr); GetWindowRect(h,&wr);
            int nw=wr.right-wr.left, nh=wr.bottom-wr.top;
            int nx=g_drag_origin.x+dx, ny=g_drag_origin.y+dy;
            if (nx<0) nx=0; if (ny<0) ny=0;
            if (nx>pr.right-nw) nx=pr.right-nw;
            if (ny>pr.bottom-nh) ny=pr.bottom-nh;
            SetWindowPos(h,HWND_TOP,nx,ny,0,0,SWP_NOSIZE|SWP_SHOWWINDOW);
            InvalidateRect(GetParent(h),NULL,TRUE);
        }
        return 0;
    }
    if (m == WM_LBUTTONUP) {
        if (GetCapture()==h) ReleaseCapture();
        RECT wr; GetWindowRect(h,&wr);
        fprintf(stderr,"[shell-host] desktop icon %s id=%d rect=%ld,%ld-%ld,%ld\n",
          g_dragging?"drag end":"click up",id,wr.left,wr.top,wr.right,wr.bottom);
        fflush(stderr); g_drag_id=-1; g_dragging=0; return 0;
    }
    if (m == WM_LBUTTONDBLCLK) { icon_select(id,1); icon_launch(id); return 0; }
    if (m == WM_RBUTTONDOWN) { icon_select(id,1); return 0; }
    if (m == WM_CONTEXTMENU) {
        icon_select(id,1);
        POINT p={(short)LOWORD(l),(short)HIWORD(l)};
        if (p.x==-1 && p.y==-1) { RECT wr; GetWindowRect(h,&wr); p.x=wr.left+20; p.y=wr.top+20; }
        HMENU menu=CreatePopupMenu();
        AppendMenuW(menu,MF_STRING,1,L"Open");
        AppendMenuW(menu,MF_SEPARATOR,0,NULL);
        AppendMenuW(menu,MF_STRING,2,L"Properties");
        diag("desktop icon context menu id",id);
        int cmd=TrackPopupMenu(menu,TPM_RETURNCMD|TPM_RIGHTBUTTON,p.x,p.y,0,h,NULL);
        DestroyMenu(menu);
        diag("desktop icon context command",cmd);
        if (cmd==1) icon_launch(id);
        return 0;
    }
    if (m == WM_KEYDOWN) {
        if (w==VK_RETURN) { icon_launch(id); return 0; }
        int next=id;
        if (w==VK_DOWN) next=id+1;
        if (w==VK_UP) next=id-1;
        if (next!=id && next>=0 && next<g_icon_count) icon_select(next,1);
        return 0;
    }
    if (m == WM_SETFOCUS || m == WM_KILLFOCUS) { InvalidateRect(h,NULL,TRUE); return 0; }
    return DefWindowProcW(h,m,w,l);
}
static LRESULT WINAPI defview_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_ERASEBKGND) {
        RECT r; GetClientRect(h,&r);
        FillRect((HDC)w,&r,(HBRUSH)GetStockObject(BLACK_BRUSH)); return 1;
    }
    if (m == WM_LBUTTONDOWN || m == WM_RBUTTONDOWN) {
        icon_select(-1,0); SetFocus(h); diag("desktop empty click deselect",1); return 0;
    }
    return DefWindowProcW(h,m,w,l);
}
static LRESULT WINAPI progman_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_ERASEBKGND) {
        RECT r; GetClientRect(h, &r);
        FillRect((HDC)w, &r, (HBRUSH)GetStockObject(BLACK_BRUSH));
        return 1;
    }
    if (m == WM_CLOSE) { PostQuitMessage(0); return 0; }
    /* browseui SHCreateFromDesktop (no /SEPARATE): finds
       shell window (this Progman, SetShellWindow above),
       posts WM_EXPLORER_OPEN_NEW_WINDOW (WM_USER+11) with
       shared packet; desktop owner calls browseui
       SHOnCWMCommandLine -> SHOpenFolderWindow -> cabinet
       thread. Same handler as ReactOS CProxyDesktop. */
    if (m == WM_USER+11) {
        typedef BOOL (WINAPI *on_cwm_fn)(HANDLE);
        HMODULE bu = LoadLibraryW(L"browseui.dll");
        on_cwm_fn on_cwm = bu ? (on_cwm_fn)(void*)
            GetProcAddress(bu,"SHOnCWMCommandLine") : NULL;
        BOOL r = on_cwm ? on_cwm((HANDLE)l) : FALSE;
        fprintf(stderr,"[shell-host] WM_EXPLORER_OPEN_NEW_WINDOW browseui=%p on_cwm=%p r=%d err=%lu\n",
                (void*)bu,(void*)on_cwm,r,(unsigned long)GetLastError());
        fflush(stderr);
        return 0;
    }
    if (m == WM_USER+13) return TRUE; /* WM_EXPLORER_1037 */
    if (m == WM_SIZE && g_tray) {
        RECT r; GetClientRect(h, &r);
        POINT p = {0, r.bottom - 40};
        ClientToScreen(h, &p);
        SetWindowPos(g_tray, HWND_TOPMOST, p.x, p.y,
                     r.right - r.left, 40, SWP_SHOWWINDOW);
    }
    return DefWindowProcW(h, m, w, l);
}


/* Paint heal (2026-12-21): LiberNT win32k resize invalidate
   misses the top band of app windows (Control Panel sparse
   streak rows, persistent; scan-out itself torn, publish
   A/B identical). The app repaints only what was invalidated,
   so the shell watches top-level app windows: new or
   resized -> after a settle tick, force whole client +
   children invalid and let the app's own paint fill it.
   Glue only, no fake pixels. */
static struct { HWND h; RECT r; int pending; } g_heal[32];
static BOOL WINAPI heal_enum_cb(HWND h, LPARAM lp)
{
    if (h == g_progman || h == g_tray || h == g_menu
        || h == g_defview) return TRUE;
    if (!IsWindowVisible(h) || IsIconic(h)) return TRUE;
    LONG style = GetWindowLongW(h, GWL_STYLE);
    /* Control Panel/cabinet windows are shell children of
       Progman (SHCreateFromDesktop), not top-level: lp=1
       (EnumChildWindows) allows large direct children. */
    if ((style & WS_CHILD) && !lp) return TRUE;
    if ((style & WS_CHILD) && GetParent(h) != g_progman
        && GetParent(h) != g_defview) return TRUE;
    wchar_t cls[64] = {0}; GetClassNameW(h, cls, 63);
    if (wcsstr(cls, L"OpenShell") || wcsstr(cls, L"CMenuContainer")
        || !wcscmp(cls, L"Progman") || !wcscmp(cls, L"Shell_TrayWnd")
        || !wcscmp(cls, L"RustyTreeDesktopIcon"))
        return TRUE;
    RECT r; if (!GetWindowRect(h, &r)) return TRUE;
    if (r.right - r.left < 80 || r.bottom - r.top < 60) return TRUE;
    int slot = -1;
    for (int i = 0; i < 32; i++) {
        if (g_heal[i].h == h) { slot = i; break; }
        if (slot < 0 && !g_heal[i].h) slot = i;
    }
    if (slot < 0) return TRUE;
    if (g_heal[slot].h != h
        || memcmp(&g_heal[slot].r, &r, sizeof r)) {
        g_heal[slot].h = h; g_heal[slot].r = r;
        g_heal[slot].pending = 6; /* settle, redraw x3 */
        fprintf(stderr,"[shell-host] paint heal track hwnd=%p class=%ls rect=%ld,%ld-%ld,%ld\n",
          (void*)h,cls,r.left,r.top,r.right,r.bottom); fflush(stderr);
    }
    return TRUE;
}

static void paint_heal_tick(void)
{
    EnumWindows(heal_enum_cb, 0);
    /* No EnumChildWindows(Progman): proven paint leg it
       blocks the heal thread once Control11Frame exists
       (win32k child walk vs busy app thread). Cabinet /
       Control windows are top-level in this session. */
    for (int i = 0; i < 32; i++) {
        if (!g_heal[i].h) continue;
        if (!IsWindow(g_heal[i].h)) { g_heal[i].h = NULL; continue; }
        if (g_heal[i].pending > 0 && --g_heal[i].pending % 2 == 0) {
            /* No SetWindowPos / RDW_UPDATENOW here: proven
               paint leg both block cross-process on the
               busy app thread. Async invalidate only. */
            RECT cr; GetClientRect(g_heal[i].h, &cr);
            PostMessageW(g_heal[i].h, WM_SIZE, SIZE_RESTORED,
                MAKELPARAM(cr.right, cr.bottom));
            BOOL r = RedrawWindow(g_heal[i].h, NULL, NULL,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
            /* ALLCHILDREN alone proven not enough (paint leg:
               top band stayed torn): invalidate each child
               explicitly, async. */
            { HWND c = NULL; int n = 0;
              while ((c = FindWindowExW(g_heal[i].h, c, NULL, NULL))
                     && n++ < 64)
                  RedrawWindow(c, NULL, NULL,
                      RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
            }
            fprintf(stderr,
              "[shell-host] paint heal redraw hwnd=%p r=%d err=%lu\n",
              (void*)g_heal[i].h, r, (unsigned long)GetLastError());
            fflush(stderr);
        }
    }
}

/* Heal on its own thread: shell startup enumeration and
   app modal loops can block the tray message loop for
   seconds (proven paint leg), timers then never fire. */
static DWORD WINAPI paint_heal_thread(LPVOID unused)
{
    (void)unused;
    Sleep(15000); /* let OpenShell menu init finish first */
    for (;;) { Sleep(700); paint_heal_tick(); }
    return 0;
}
static LRESULT WINAPI tray_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_ERASEBKGND) {
        RECT r; GetClientRect(h, &r);
        HBRUSH b = CreateSolidBrush(RGB(107, 130, 74)); /* Luna Olive */
        FillRect((HDC)w, &r, b);
        DeleteObject(b);
        SetBkMode((HDC)w, TRANSPARENT);
        SetTextColor((HDC)w, RGB(255, 255, 255));
        
        return 1;
    }
    if (m == WM_TIMER && w == 1) { KillTimer(h, 1); toggle_menu();
        char lt[8]={0};
        if (GetEnvironmentVariableA("RT_MENU_LAUNCH_TEST",lt,sizeof lt) && lt[0]=='1' && g_menu) {
            /* Polish test: real keyboard path into menu.
               Down x N + Enter launches highlighted item;
               caller screenshots launched app / menu closed. */
            int downs = lt[1] ? atoi(lt+1) : 1; if (downs<1) downs=1;
            SetForegroundWindow(g_menu);
            for (int i=0;i<downs;i++) {
                PostMessageW(g_menu, WM_KEYDOWN, VK_DOWN, 0);
                PostMessageW(g_menu, WM_KEYUP, VK_DOWN, 0);
            }
            PostMessageW(g_menu, WM_KEYDOWN, VK_RETURN, 0);
            PostMessageW(g_menu, WM_KEYUP, VK_RETURN, 0);
            diag("menu launch test keys posted downs", downs);
        }
        return 0; }
    if (m == WM_TIMER && w == 2) {
        if (g_clock) { InvalidateRect(g_clock,NULL,TRUE); UpdateWindow(g_clock); }
        return 0; }
    if (m == WM_TIMER && w == 10) {
        KillTimer(h,10);
        /* Real message path: select Notepad, drag Home, then
           context menu; timer 11 escapes menu, 12 dblclicks. */
        if (g_icons[2]) {
            SendMessageW(g_icons[2],WM_LBUTTONDOWN,MK_LBUTTON,MAKELPARAM(44,20));
            SendMessageW(g_icons[2],WM_LBUTTONUP,0,MAKELPARAM(44,20));
        }
        if (g_icons[1]) {
            SendMessageW(g_icons[1],WM_LBUTTONDOWN,MK_LBUTTON,MAKELPARAM(44,20));
            SendMessageW(g_icons[1],WM_MOUSEMOVE,MK_LBUTTON,MAKELPARAM(164,60));
            SendMessageW(g_icons[1],WM_LBUTTONUP,0,MAKELPARAM(164,60));
            icon_select(1,1);
        }
        SetTimer(h,11,9000,NULL);
        if (g_icons[1]) {
            RECT wr; GetWindowRect(g_icons[1],&wr);
            SendMessageW(g_icons[1],WM_CONTEXTMENU,0,MAKELPARAM(wr.left+44,wr.top+20));
        }
        return 0;
    }
    if (m == WM_TIMER && w == 11) {
        KillTimer(h,11); diag("icon test escape context menu",1);
        keybd_event(VK_ESCAPE,0,0,0); keybd_event(VK_ESCAPE,0,KEYEVENTF_KEYUP,0);
        SetTimer(h,12,1000,NULL); return 0;
    }
    if (m == WM_TIMER && w == 12) {
        KillTimer(h,12);
        if (g_icons[2]) SendMessageW(g_icons[2],WM_LBUTTONDBLCLK,MK_LBUTTON,MAKELPARAM(44,20));
        diag("icon test complete",1); return 0;
    }
    if (m == WM_TIMER && w == 13) {
        KillTimer(h,13);
        /* Folder test: real dblclick message on Home icon. */
        if (g_icons[1]) SendMessageW(g_icons[1],WM_LBUTTONDBLCLK,MK_LBUTTON,MAKELPARAM(44,20));
        diag("folder test home dblclick sent",1);
        SetTimer(h,14,6500,NULL); return 0;
    }
    if (m == WM_TIMER && w == 14) {
        KillTimer(h,14);
        /* Navigate: dblclick Documents row in folder window. */
        folder_state *fs = g_folder ? (folder_state *)(LONG_PTR)
            GetWindowLongPtrW(g_folder,GWLP_USERDATA) : NULL;
        int idx=-1;
        if (fs) for (int i=0;i<fs->count;i++)
            if (!_wcsicmp(fs->entries[i].name,L"Documents")) idx=i;
        diag("folder test documents row",idx);
        if (g_folder && idx>=0)
            SendMessageW(g_folder,WM_LBUTTONDBLCLK,MK_LBUTTON,
                MAKELPARAM(60,RT_FOLDER_HDR_H+idx*RT_FOLDER_ROW_H+10));
        diag("folder test complete",1); return 0;
    }
    if (m == WM_TIMER && w == 15) {
        HWND found=NULL;
        EnumWindows(explorer_enum_cb,(LPARAM)&found);
        if (found) {
            KillTimer(h,15);
            diag("LiberNT explorer folder window hwnd",(long long)(LONG_PTR)found);
            SetForegroundWindow(found);
            return 0;
        }
        if (++g_explorer_polls >= 40) {
            KillTimer(h,15);
            fprintf(stderr,"[shell-host] LiberNT explorer no CabinetWClass folder window after %d polls (assert woven off, standalone shell desktop paints; in-session /n,path creates no cabinet); opening shell-host folder window for %ls (not Microsoft explorer, not KDE)\n",
                    g_explorer_polls,g_pending_folder); fflush(stderr);
            if (g_pending_folder[0]==L':' && g_pending_folder[1]==L':') {
                fprintf(stderr,"[shell-host] classic cabinet no window; fallback control.exe category view (DUI tear known)\n");
                fflush(stderr);
                ShellExecuteW(NULL,L"open",
                  L"C:\\Windows\\system32\\control.exe",
                  NULL,NULL,SW_SHOWNORMAL);
            } else open_folder(g_pending_folder);
        }
        return 0;
    }
    if (m == WM_TIMER && w == 16) {
        static int pulses;
        if (g_folder) { InvalidateRect(g_folder,NULL,TRUE); UpdateWindow(g_folder); }
        if (++pulses >= 8) { KillTimer(h,16); pulses=0; }
        return 0;
    }
    if (m == WM_TIMER && w == 17) { paint_heal_tick(); return 0; }
    if (m == WM_TIMER && w == 18) {
        KillTimer(h,18);
        /* Paint test: real dblclick message on Control Panel. */
        if (g_icons[4]) SendMessageW(g_icons[4],WM_LBUTTONDBLCLK,MK_LBUTTON,MAKELPARAM(44,20));
        diag("paint test control panel dblclick sent",1);
        return 0;
    }
    if (m == WM_LBUTTONDOWN && LOWORD(l) < 90) { toggle_menu(); return 0; }
    return DefWindowProcW(h, m, w, l);
}

static void seed_dword(HKEY root, const wchar_t *key, const wchar_t *name, DWORD v)
{
    HKEY k; if (RegCreateKeyExW(root, key, 0, NULL, 0, KEY_SET_VALUE,
                                NULL, &k, NULL) == ERROR_SUCCESS) {
        RegSetValueExW(k, name, 0, REG_DWORD, (BYTE *)&v, sizeof v);
        RegCloseKey(k);
    }
}
static void seed_sz(HKEY root, const wchar_t *key, const wchar_t *name,
                    const wchar_t *v)
{
    HKEY k; if (RegCreateKeyExW(root, key, 0, NULL, 0, KEY_SET_VALUE,
                                NULL, &k, NULL) == ERROR_SUCCESS) {
        RegSetValueExW(k, name, 0, REG_SZ, (BYTE *)v,
                       (DWORD)((wcslen(v) + 1) * sizeof(wchar_t)));
        RegCloseKey(k);
    }
}
/* Proven Open-Shell seeds (Wine shell proof 2026-12-19), only
   when MenuStyle absent so user settings stay theirs. Without
   them first-run style state blocks ToggleStartMenu. */
static void seed_openshell(void)
{
    HKEY k; DWORD v = 0, sz = sizeof v;
    if (RegOpenKeyExW(HKEY_CURRENT_USER,
            L"Software\\OpenShell\\StartMenu\\Settings", 0,
            KEY_QUERY_VALUE, &k) == ERROR_SUCCESS) {
        LONG r = RegQueryValueExW(k, L"MenuStyle", NULL, NULL,
                                  (BYTE *)&v, &sz);
        RegCloseKey(k);
        char fb[8] = {0};
        int force = GetEnvironmentVariableA("RT_FORCE_SEED", fb, sizeof fb)
                    && fb[0] == '1';
        /* Partial first-run state (MenuStyle seeded, skin/items
           not yet) poisons menu: hwnd=0, StartMenuDLL segv
           (fresh root 2026-12-20). Full-seed when SkinC1 absent. */
        DWORD sksz = 0;
        LONG skr = RegQueryValueExW(k, L"SkinC1", NULL, NULL, NULL, &sksz);
        if (r == ERROR_SUCCESS && skr != ERROR_SUCCESS) force = 1;
        if (r == ERROR_SUCCESS && !force) {
            /* MenuStyle present: keep user style/skin, but still
               seed paint-critical values below (animation/glass/
               DPI/min-height). Early return here left defaults
               that collapse menu to 74px header (2026-12-20). */
            diag("OpenShell MenuStyle present", v);
            const wchar_t *s2 = L"Software\\OpenShell\\StartMenu\\Settings";
            seed_dword(HKEY_CURRENT_USER, s2, L"MainMenuAnimation", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"SubMenuAnimation", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"MainMenuAnimate", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"EnableGlass", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"GlassOpacity", 100);
            seed_dword(HKEY_CURRENT_USER, s2, L"MenuShadow", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"MenuFadeSpeed", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"OverrideDPI", 96);
            seed_dword(HKEY_CURRENT_USER, s2, L"SmallIconSize", 16);
            seed_dword(HKEY_CURRENT_USER, s2, L"LargeIconSize", 32);
            seed_dword(HKEY_CURRENT_USER, s2, L"MinMainHeight", 20);
            seed_dword(HKEY_CURRENT_USER, s2, L"CompatibilityFixes", 3);
            seed_dword(HKEY_CURRENT_USER, s2, L"Computer", 2);
            seed_dword(HKEY_CURRENT_USER, s2, L"Favorites", 2);
            seed_dword(HKEY_CURRENT_USER, s2, L"Documents", 2);
            seed_dword(HKEY_CURRENT_USER, s2, L"Shutdown", 2);
            seed_dword(HKEY_CURRENT_USER, s2, L"LogOff", 1);
            seed_dword(HKEY_CURRENT_USER, s2, L"AlignToWorkArea", 0);
            seed_dword(HKEY_CURRENT_USER, s2, L"MaxMainMenuWidth", 640);
            seed_dword(HKEY_CURRENT_USER, s2, L"ReportSkinErrors", 1);
            diag("OpenShell paint-critical seeded", 1);
            return;
        }
    }
    const wchar_t *s = L"Software\\OpenShell\\StartMenu\\Settings";
    char ms[8] = {0}; int style = 1;
    if (GetEnvironmentVariableA("RT_MENU_STYLE", ms, sizeof ms)) style = atoi(ms);
    seed_dword(HKEY_CURRENT_USER, s, L"MenuStyle", (DWORD)style);
    seed_dword(HKEY_CURRENT_USER, s, L"EnableSettings", 1);
    seed_dword(HKEY_CURRENT_USER, s, L"EnableStartButton", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"CustomTaskbar", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"GlassOverride", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"MainMenuAnimation", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"SubMenuAnimation", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"MainMenuAnimate", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"EnableGlass", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"GlassOpacity", 100);
    seed_dword(HKEY_CURRENT_USER, s, L"MenuShadow", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"MenuFadeSpeed", 0);
    seed_dword(HKEY_CURRENT_USER, s, L"OverrideDPI", 96);
    seed_dword(HKEY_CURRENT_USER, s, L"SmallIconSize", 16);
    seed_dword(HKEY_CURRENT_USER, s, L"LargeIconSize", 32);
    seed_dword(HKEY_CURRENT_USER, s, L"MinMainHeight", 20);
    seed_dword(HKEY_CURRENT_USER, s, L"CompatibilityFixes", 3);
    seed_dword(HKEY_CURRENT_USER, s, L"Computer", 2);
    seed_dword(HKEY_CURRENT_USER, s, L"Favorites", 2);
    seed_dword(HKEY_CURRENT_USER, s, L"Documents", 2);
    seed_dword(HKEY_CURRENT_USER, s, L"Shutdown", 2);
    seed_dword(HKEY_CURRENT_USER, s, L"LogOff", 1);
    seed_dword(HKEY_CURRENT_USER, s, L"MaxMainMenuWidth", 640);
    seed_dword(HKEY_CURRENT_USER, s, L"ReportSkinErrors", 1);
    seed_dword(HKEY_CURRENT_USER, s, L"AlignToWorkArea", 0);
    seed_sz(HKEY_CURRENT_USER, s, L"Language", L"en-US");
    char sk[8] = {0};
    int no_skin = GetEnvironmentVariableA("RT_NO_SKIN", sk, sizeof sk)
                  && sk[0] == '1';
    if (!no_skin) {
    seed_sz(HKEY_CURRENT_USER, s, L"SkinW7", L"Windows XP Luna");
    seed_sz(HKEY_CURRENT_USER, s, L"SkinC1", L"Windows XP Luna");
    seed_sz(HKEY_CURRENT_USER, s, L"SkinC2", L"Windows XP Luna");
    seed_sz(HKEY_CURRENT_USER, s, L"SkinVariationC1", L"Olive green");
    seed_sz(HKEY_CURRENT_USER, s, L"SkinVariationC2", L"Olive green");
    } else {
    seed_sz(HKEY_CURRENT_USER, s, L"SkinW7", L"");
    seed_sz(HKEY_CURRENT_USER, s, L"SkinC1", L"");
    seed_sz(HKEY_CURRENT_USER, s, L"SkinC2", L"");
    }
    /* LiberNT shell32 SHGetUserPicturePath is a raising stub
       (fatal 0xd0000144 in Toggle, 2026-12-20): user picture
       off until that export is spliced. */
    {
        static const wchar_t opts[] =
            L"NO_ICONS=1\0USER_IMAGE=0\0USER_NAME=1\0CENTER_NAME=0\0"
            L"SMALL_ICONS=0\0LARGE_FONT=0\0";
        HKEY k;
        if (RegCreateKeyExW(HKEY_CURRENT_USER, s, 0, NULL, 0,
                KEY_SET_VALUE, NULL, &k, NULL) == ERROR_SUCCESS) {
            RegSetValueExW(k, L"SkinOptionsC1", 0, REG_MULTI_SZ,
                           (BYTE *)opts, sizeof opts);
            RegSetValueExW(k, L"SkinOptionsC2", 0, REG_MULTI_SZ,
                           (BYTE *)opts, sizeof opts);
            RegCloseKey(k);
        }
    }
    /* Explicit customize items: defaults enumerate empty under
       LiberNT (74px header, all styles, 2026-12-20). */
    {
        static const wchar_t items[] =
            L"Items=ProgramsMenu,SearchBoxItem,COLUMN_BREAK,FavoritesItem,ComputerItem,ControlPanelItem,NetworkItem,PrintersItem,SEPARATOR,RunItem,SEPARATOR,ShutdownBoxItem\0"
            L"ProgramsMenu.Command=programs\0"
            L"ProgramsMenu.Label=$Menu.Programs\0"
            L"ProgramsMenu.Icon=shell32.dll,326\0"
            L"SearchBoxItem.Command=search_box\0"
            L"SearchBoxItem.Label=$Menu.SearchBox\0"
            L"SearchBoxItem.Icon=none\0"
            L"SearchBoxItem.Settings=OPEN_UP|TRACK_RECENT\0"
            L"FavoritesItem.Command=favorites\0"
            L"FavoritesItem.Label=$Menu.Favorites\0"
            L"ComputerItem.Command=computer\0"
            L"ComputerItem.Label=Computer\0"
            L"ControlPanelItem.Command=control_panel\0"
            L"ControlPanelItem.Label=$Menu.ControlPanel\0"
            L"NetworkItem.Command=network\0"
            L"NetworkItem.Label=$Menu.Network\0"
            L"PrintersItem.Command=printers\0"
            L"PrintersItem.Label=$Menu.Printers\0"
            L"RunItem.Command=run\0"
            L"RunItem.Label=$Menu.Run\0"
            L"ShutdownBoxItem.Command=shutdown_box\0"
            L"ShutdownBoxItem.Label=$Menu.ShutdownBox\0"
            L"ShutdownBoxItem.Icon=shell32.dll,329\0"
            L"ShutdownBoxItem.Settings=SPLIT\0";
        HKEY k;
        if (RegCreateKeyExW(HKEY_CURRENT_USER, s, 0, NULL, 0,
                KEY_SET_VALUE, NULL, &k, NULL) == ERROR_SUCCESS) {
            RegSetValueExW(k, L"MenuItems1", 0, REG_MULTI_SZ,
                           (BYTE *)items, sizeof items);
            RegSetValueExW(k, L"MenuItems2", 0, REG_MULTI_SZ,
                           (BYTE *)items, sizeof items);
            RegSetValueExW(k, L"MenuItems7", 0, REG_MULTI_SZ,
                           (BYTE *)items, sizeof items);
            RegCloseKey(k);
        }
    }
    seed_sz(HKEY_LOCAL_MACHINE, L"Software\\OpenShell\\OpenShell",
            L"DefaultLanguage", L"en-US");
    seed_dword(HKEY_LOCAL_MACHINE, L"Software\\OpenShell\\OpenShell",
               L"WinVersion", 167791205);
    diag("OpenShell settings seeded", 1);
}

/* LiberNT shell32 SHGetUserPicturePath is a raising stub
   (fatal 0xd0000144 inside ToggleStartMenu, 2026-12-20).
   Splice: rewire StartMenuDLL's import slot to an honest
   E_NOTIMPL answer in this glue host. Donor DLL unchanged. */
static HRESULT WINAPI sh_get_user_picture_path(LPCWSTR user, DWORD flags,
                                               LPWSTR path, UINT cch)
{
    (void)user; (void)flags;
    if (path && cch) path[0] = 0;
    return (HRESULT)0x80004001; /* E_NOTIMPL, no fake picture */
}
static void patch_import(HMODULE mod, const char *dll_name,
                         const char *func, void *replacement)
{
    BYTE *base = (BYTE *)mod;
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)base;
    IMAGE_NT_HEADERS *nt = (IMAGE_NT_HEADERS *)(base + dos->e_lfanew);
    DWORD rva = nt->OptionalHeader
        .DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress;
    if (!rva) return;
    IMAGE_IMPORT_DESCRIPTOR *imp =
        (IMAGE_IMPORT_DESCRIPTOR *)(base + rva);
    for (; imp->Name; imp++) {
        if (_stricmp((char *)(base + imp->Name), dll_name)) continue;
        IMAGE_THUNK_DATA *orig =
            (IMAGE_THUNK_DATA *)(base + imp->OriginalFirstThunk);
        IMAGE_THUNK_DATA *iat =
            (IMAGE_THUNK_DATA *)(base + imp->FirstThunk);
        for (; orig->u1.AddressOfData; orig++, iat++) {
            if (orig->u1.Ordinal & IMAGE_ORDINAL_FLAG) continue;
            IMAGE_IMPORT_BY_NAME *by =
                (IMAGE_IMPORT_BY_NAME *)(base + orig->u1.AddressOfData);
            if (strcmp((char *)by->Name, func)) continue;
            DWORD old;
            VirtualProtect(&iat->u1.Function, sizeof(void *),
                           PAGE_READWRITE, &old);
            iat->u1.Function = (ULONGLONG)(ULONG_PTR)replacement;
            VirtualProtect(&iat->u1.Function, sizeof(void *), old, &old);
            fprintf(stderr,"[shell-host] patched import %s\n",func);
            return;
        }
    }
    fprintf(stderr,"[shell-host] patched import %s FAILED\n",func);
}

/* Enumeration trace (2026-12-20): which shell API returns
   empty inside LiberNT? Open-Shell resolves std items via
   ShGetKnownFolderItem/Path/IDList (ItemManager.cpp) and
   enumerates via IShellFolder::EnumObjects. Log every leg
   honestly; no fake success. */
static void probe_known(const char *name, const KNOWNFOLDERID *id)
{
    PWSTR path = NULL;
    HRESULT hr = SHGetKnownFolderPath(id, 0, NULL, &path);
    fprintf(stderr, "[shell-host] probe %s SHGetKnownFolderPath hr=0x%lx path=%ls\n",
            name, (unsigned long)hr, path ? path : L"(null)");
    if (path) CoTaskMemFree(path);
    PIDLIST_ABSOLUTE pidl = NULL;
    hr = SHGetKnownFolderIDList(id, 0, NULL, &pidl);
    fprintf(stderr, "[shell-host] probe %s SHGetKnownFolderIDList hr=0x%lx pidl=%p\n",
            name, (unsigned long)hr, (void *)pidl);
    if (pidl) CoTaskMemFree(pidl);
    IShellItem *item = NULL;
    hr = SHGetKnownFolderItem(id, 0, NULL, &IID_IShellItem, (void **)&item);
    fprintf(stderr, "[shell-host] probe %s SHGetKnownFolderItem hr=0x%lx item=%p\n",
            name, (unsigned long)hr, (void *)item);
    if (item) {
        PWSTR disp = NULL;
        HRESULT hr2 = item->lpVtbl->GetDisplayName(item,
            SIGDN_DESKTOPABSOLUTEPARSING, &disp);
        fprintf(stderr, "[shell-host] probe %s GetDisplayName hr=0x%lx disp=%ls\n",
                name, (unsigned long)hr2, disp ? disp : L"(null)");
        if (disp) CoTaskMemFree(disp);
        IShellFolder *folder = NULL;
        hr2 = item->lpVtbl->BindToHandler(item, NULL, &BHID_SFObject_RT,
                                          &IID_IShellFolder, (void **)&folder);
        fprintf(stderr, "[shell-host] probe %s BindToHandler(SFObject) hr=0x%lx folder=%p\n",
                name, (unsigned long)hr2, (void *)folder);
        if (folder) {
            IEnumIDList *en = NULL;
            hr2 = folder->lpVtbl->EnumObjects(folder, NULL,
                SHCONTF_FOLDERS | SHCONTF_NONFOLDERS, &en);
            fprintf(stderr, "[shell-host] probe %s EnumObjects hr=0x%lx enum=%p\n",
                    name, (unsigned long)hr2, (void *)en);
            if (en) {
                int n = 0; PITEMID_CHILD child = NULL;
                while (en->lpVtbl->Next(en, 1, &child, NULL) == S_OK) {
                    STRRET sr; memset(&sr, 0, sizeof sr);
                    folder->lpVtbl->GetDisplayNameOf(folder, child,
                        SHGDN_INFOLDER, &sr);
                    wchar_t buf[MAX_PATH] = {0};
                    StrRetToBufW(&sr, child, buf, MAX_PATH);
                    fprintf(stderr, "[shell-host] probe %s child %d %ls\n",
                            name, n, buf);
                    CoTaskMemFree(child); child = NULL;
                    if (++n > 20) break;
                }
                fprintf(stderr, "[shell-host] probe %s enum count=%d\n", name, n);
                en->lpVtbl->Release(en);
            }
            folder->lpVtbl->Release(folder);
        }
        /* Compatibility path: BHID_EnumItems / IEnumShellItems
           (Open-Shell CompatibilityFixes=1). */
        static const GUID BHID_EnumItems_RT =
            {0x94f60519,0x2850,0x4924,{0xaa,0x5a,0xd1,0x5e,0x84,0x86,0x80,0x39}};
        IEnumShellItems *esi = NULL;
        hr2 = item->lpVtbl->BindToHandler(item, NULL, &BHID_EnumItems_RT,
                                          &IID_IEnumShellItems, (void **)&esi);
        fprintf(stderr, "[shell-host] probe %s BindToHandler(EnumItems) hr=0x%lx enum=%p\n",
                name, (unsigned long)hr2, (void *)esi);
        if (esi) {
            int n = 0; IShellItem *child = NULL;
            while (esi->lpVtbl->Next(esi, 1, &child, NULL) == S_OK) {
                PWSTR disp = NULL;
                child->lpVtbl->GetDisplayName(child, SIGDN_NORMALDISPLAY, &disp);
                fprintf(stderr, "[shell-host] probe %s enumitem %d %ls\n",
                        name, n, disp ? disp : L"(null)");
                if (disp) CoTaskMemFree(disp);
                child->lpVtbl->Release(child); child = NULL;
                if (++n > 20) break;
            }
            fprintf(stderr, "[shell-host] probe %s enumitems count=%d\n", name, n);
            esi->lpVtbl->Release(esi);
        }
        item->lpVtbl->Release(item);
    }
    fflush(stderr);
}
static void probe_enumeration(void)
{
    static const char *envs[] = { "USERPROFILE", "APPDATA",
        "LOCALAPPDATA", "PROGRAMDATA", "USERNAME", "USERDOMAIN" };
    for (int i = 0; i < 6; i++) {
        char buf[MAX_PATH] = {0};
        DWORD n = GetEnvironmentVariableA(envs[i], buf, sizeof buf);
        fprintf(stderr, "[shell-host] probe env %s=%s (len %lu)\n",
                envs[i], n ? buf : "(unset)", (unsigned long)n);
    }
    wchar_t user[128] = {0}; DWORD ulen = 128;
    GetUserNameW(user, &ulen);
    fprintf(stderr, "[shell-host] probe GetUserName=%ls\n", user);
    static const struct { const char *n; int csidl; } cs[] = {
        { "CSIDL_PROGRAMS", CSIDL_PROGRAMS },
        { "CSIDL_COMMON_PROGRAMS", CSIDL_COMMON_PROGRAMS },
        { "CSIDL_STARTMENU", CSIDL_STARTMENU },
        { "CSIDL_COMMON_STARTMENU", CSIDL_COMMON_STARTMENU },
        { "CSIDL_APPDATA", CSIDL_APPDATA },
        { "CSIDL_PROFILE", CSIDL_PROFILE },
        { "CSIDL_RECENT", CSIDL_RECENT },
        { "CSIDL_FAVORITES", CSIDL_FAVORITES },
    };
    for (int i = 0; i < 8; i++) {
        wchar_t path[MAX_PATH] = {0};
        HRESULT hr = SHGetFolderPathW(NULL, cs[i].csidl, NULL, 0, path);
        fprintf(stderr, "[shell-host] probe %s SHGetFolderPath hr=0x%lx path=%ls\n",
                cs[i].n, (unsigned long)hr, path);
    }
    probe_known("Programs", &FOLDERID_Programs);
    probe_known("CommonPrograms", &FOLDERID_CommonPrograms);
    probe_known("StartMenu", &FOLDERID_StartMenu);
    probe_known("CommonStartMenu", &FOLDERID_CommonStartMenu);
    probe_known("Favorites", &FOLDERID_Favorites);
    probe_known("Recent", &FOLDERID_Recent);
    probe_known("ComputerFolder", &FOLDERID_ComputerFolder);
    probe_known("ControlPanelFolder", &FOLDERID_ControlPanelFolder);
    probe_known("Profile", &FOLDERID_Profile);
    /* Desktop-folder BindToObject leg (classic namespace). */
    {
        IShellFolder *desktop = NULL;
        HRESULT hr = SHGetDesktopFolder(&desktop);
        fprintf(stderr, "[shell-host] probe SHGetDesktopFolder hr=0x%lx %p\n",
                (unsigned long)hr, (void *)desktop);
        if (desktop) {
            PIDLIST_ABSOLUTE pidl = NULL;
            hr = SHGetKnownFolderIDList(&FOLDERID_Programs, 0, NULL, &pidl);
            IShellFolder *folder = NULL;
            HRESULT hr2 = pidl ? desktop->lpVtbl->BindToObject(desktop, pidl,
                NULL, &IID_IShellFolder, (void **)&folder) : E_FAIL;
            fprintf(stderr, "[shell-host] probe desktop BindToObject(Programs) hr=0x%lx folder=%p\n",
                    (unsigned long)hr2, (void *)folder);
            if (folder) {
                IEnumIDList *en = NULL;
                hr2 = folder->lpVtbl->EnumObjects(folder, NULL,
                    SHCONTF_FOLDERS | SHCONTF_NONFOLDERS, &en);
                fprintf(stderr, "[shell-host] probe desktop-folder EnumObjects hr=0x%lx enum=%p\n",
                        (unsigned long)hr2, (void *)en);
                if (en) {
                    int n = 0; PITEMID_CHILD child = NULL;
                    while (en->lpVtbl->Next(en, 1, &child, NULL) == S_OK) {
                        STRRET sr; memset(&sr, 0, sizeof sr);
                        folder->lpVtbl->GetDisplayNameOf(folder, child,
                            SHGDN_INFOLDER, &sr);
                        wchar_t buf[MAX_PATH] = {0};
                        StrRetToBufW(&sr, child, buf, MAX_PATH);
                        fprintf(stderr, "[shell-host] probe desktop child %d %ls\n", n, buf);
                        CoTaskMemFree(child); child = NULL;
                        if (++n > 20) break;
                    }
                    fprintf(stderr, "[shell-host] probe desktop enum count=%d\n", n);
                    en->lpVtbl->Release(en);
                }
                folder->lpVtbl->Release(folder);
            }
            if (pidl) CoTaskMemFree(pidl);
            desktop->lpVtbl->Release(desktop);
        }
        /* SHBindToParent leg. */
        PIDLIST_ABSOLUTE pidl = NULL;
        if (SUCCEEDED(SHGetKnownFolderIDList(&FOLDERID_Programs, 0, NULL, &pidl))) {
            IShellFolder *parent = NULL; PCUITEMID_CHILD last = NULL;
            HRESULT hr2 = SHBindToParent(pidl, &IID_IShellFolder,
                                         (void **)&parent, &last);
            fprintf(stderr, "[shell-host] probe SHBindToParent(Programs) hr=0x%lx parent=%p last=%p\n",
                    (unsigned long)hr2, (void *)parent, (const void *)last);
            if (parent) parent->lpVtbl->Release(parent);
            CoTaskMemFree(pidl);
        }
        fflush(stderr);
    }
    /* Raw filesystem leg: do seeded .url items exist where
       enumeration should look? */
    static const wchar_t *dirs[] = {
        L"C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\*",
        L"C:\\users\\mikal\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\*",
        L"C:\\users\\Default\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\*",
    };
    for (int i = 0; i < 3; i++) {
        WIN32_FIND_DATAW fd; HANDLE h = FindFirstFileW(dirs[i], &fd);
        int n = 0;
        if (h != INVALID_HANDLE_VALUE) {
            do { n++; } while (FindNextFileW(h, &fd));
            FindClose(h);
        }
        fprintf(stderr, "[shell-host] probe FindFirstFile %ls count=%d err=%lu\n",
                dirs[i], n, (unsigned long)GetLastError());
    }
    fflush(stderr);
}

/* BindToHandler splice (2026-12-20): LiberNT shell32
   IShellItem::BindToHandler returns E_NOINTERFACE for
   BHID_SFObject and 0x800401e5 for BHID_EnumItems, so
   Open-Shell CShellItemEnumerator is invalid and menu rows
   enumerate empty (348x74 header). Classic namespace works:
   SHGetDesktopFolder->BindToObject(Programs pidl)->
   EnumObjects returns seeded items. Splice the vtable slot
   in this glue process only; donor DLL unchanged. Honest
   semantics: real folder/enum from real pidl, errors pass
   through, no fake success. */
typedef HRESULT (WINAPI *bind_handler_fn)(IShellItem *, IBindCtx *,
                                          const GUID *, const GUID *,
                                          void **);
static bind_handler_fn g_orig_bind_handler;
static const GUID BHID_SFObject_G =
    {0x3981e225,0xf559,0x11d3,{0x8e,0x3a,0x00,0xc0,0x4f,0x68,0x37,0xd5}};
static const GUID BHID_EnumItems_G =
    {0x94f60519,0x2850,0x4924,{0xaa,0x5a,0xd1,0x5e,0x84,0x86,0x80,0x39}};

typedef struct {
    IEnumShellItemsVtbl *vtbl;
    LONG refs;
    IShellFolder *folder;
    IEnumIDList *en;
    PIDLIST_ABSOLUTE root;
} enum_wrap;
static HRESULT WINAPI ew_qi(IEnumShellItems *self, const GUID *riid, void **ppv)
{
    if (!ppv) return E_POINTER;
    if (IsEqualGUID(riid, &IID_IUnknown) ||
        IsEqualGUID(riid, &IID_IEnumShellItems)) {
        *ppv = self; self->lpVtbl->AddRef(self); return S_OK;
    }
    *ppv = NULL; return E_NOINTERFACE;
}
static ULONG WINAPI ew_addref(IEnumShellItems *self)
{ return InterlockedIncrement(&((enum_wrap *)self)->refs); }
static ULONG WINAPI ew_release(IEnumShellItems *self)
{
    enum_wrap *w = (enum_wrap *)self;
    LONG r = InterlockedDecrement(&w->refs);
    if (!r) {
        if (w->en) w->en->lpVtbl->Release(w->en);
        if (w->folder) w->folder->lpVtbl->Release(w->folder);
        if (w->root) CoTaskMemFree(w->root);
        free(w);
    }
    return r;
}
static HRESULT WINAPI ew_next(IEnumShellItems *self, ULONG celt,
                              IShellItem **rgelt, ULONG *fetched)
{
    enum_wrap *w = (enum_wrap *)self;
    ULONG done = 0;
    while (done < celt) {
        PITEMID_CHILD child = NULL;
        if (w->en->lpVtbl->Next(w->en, 1, &child, NULL) != S_OK) break;
        PIDLIST_ABSOLUTE abs = ILCombine(w->root, child);
        CoTaskMemFree(child);
        if (!abs) break;
        HRESULT hr = SHCreateItemFromIDList(abs, &IID_IShellItem,
                                            (void **)&rgelt[done]);
        CoTaskMemFree(abs);
        if (FAILED(hr)) break;
        done++;
    }
    if (fetched) *fetched = done;
    return done == celt ? S_OK : S_FALSE;
}
static HRESULT WINAPI ew_skip(IEnumShellItems *self, ULONG celt)
{
    enum_wrap *w = (enum_wrap *)self;
    return w->en->lpVtbl->Skip(w->en, celt);
}
static HRESULT WINAPI ew_reset(IEnumShellItems *self)
{
    enum_wrap *w = (enum_wrap *)self;
    return w->en->lpVtbl->Reset(w->en);
}
static HRESULT WINAPI ew_clone(IEnumShellItems *self, IEnumShellItems **ppv)
{ (void)self; *ppv = NULL; return E_NOTIMPL; }
static IEnumShellItemsVtbl g_ew_vtbl = {
    ew_qi, ew_addref, ew_release, ew_next, ew_skip, ew_reset, ew_clone
};

static HRESULT WINAPI rt_bind_handler(IShellItem *item, IBindCtx *bc,
                                      const GUID *bhid, const GUID *riid,
                                      void **ppv)
{
    if (!ppv) return E_POINTER;
    *ppv = NULL;
    int want_folder = bhid && IsEqualGUID(bhid, &BHID_SFObject_G);
    int want_enum = bhid && IsEqualGUID(bhid, &BHID_EnumItems_G);
    if (!want_folder && !want_enum)
        return g_orig_bind_handler(item, bc, bhid, riid, ppv);
    PIDLIST_ABSOLUTE pidl = NULL;
    HRESULT hr = SHGetIDListFromObject((IUnknown *)item, &pidl);
    if (FAILED(hr) || !pidl) {
        fprintf(stderr, "[shell-host] bind splice: SHGetIDListFromObject hr=0x%lx\n",
                (unsigned long)hr);
        return FAILED(hr) ? hr : E_FAIL;
    }
    IShellFolder *desktop = NULL;
    hr = SHGetDesktopFolder(&desktop);
    IShellFolder *folder = NULL;
    if (SUCCEEDED(hr))
        hr = desktop->lpVtbl->BindToObject(desktop, pidl, bc,
                                           &IID_IShellFolder, (void **)&folder);
    if (desktop) desktop->lpVtbl->Release(desktop);
    if (FAILED(hr) || !folder) {
        PWSTR disp = NULL;
        item->lpVtbl->GetDisplayName(item, SIGDN_DESKTOPABSOLUTEPARSING, &disp);
        fprintf(stderr, "[shell-host] bind splice: BindToObject hr=0x%lx item=%ls\n",
                (unsigned long)hr, disp ? disp : L"(null)");
        if (disp) CoTaskMemFree(disp);
        CoTaskMemFree(pidl);
        return FAILED(hr) ? hr : E_FAIL;
    }
    if (want_folder) {
        CoTaskMemFree(pidl);
        if (IsEqualGUID(riid, &IID_IShellFolder) ||
            IsEqualGUID(riid, &IID_IUnknown)) {
            *ppv = folder; return S_OK;
        }
        hr = folder->lpVtbl->QueryInterface(folder, riid, ppv);
        folder->lpVtbl->Release(folder);
        return hr;
    }
    IEnumIDList *en = NULL;
    hr = folder->lpVtbl->EnumObjects(folder, NULL,
        SHCONTF_FOLDERS | SHCONTF_NONFOLDERS, &en);
    if (FAILED(hr) || !en) {
        folder->lpVtbl->Release(folder);
        CoTaskMemFree(pidl);
        return FAILED(hr) ? hr : E_FAIL;
    }
    enum_wrap *w = calloc(1, sizeof *w);
    if (!w) {
        en->lpVtbl->Release(en);
        folder->lpVtbl->Release(folder);
        CoTaskMemFree(pidl);
        return E_OUTOFMEMORY;
    }
    w->vtbl = &g_ew_vtbl; w->refs = 1;
    w->folder = folder; w->en = en; w->root = pidl;
    *ppv = w;
    return S_OK;
}

static void patch_bind_handler(void)
{
    IShellItem *item = NULL;
    HRESULT hr = SHGetKnownFolderItem(&FOLDERID_Programs, 0, NULL,
                                      &IID_IShellItem, (void **)&item);
    if (FAILED(hr) || !item) {
        diag("bind splice: no Programs item", hr); return;
    }
    /* IShellItem vtbl: QI,AddRef,Release,BindToHandler,... */
    void **vtbl = (void **)item->lpVtbl;
    g_orig_bind_handler = (bind_handler_fn)vtbl[3];
    DWORD old;
    if (VirtualProtect(&vtbl[3], sizeof(void *), PAGE_READWRITE, &old)) {
        vtbl[3] = (void *)rt_bind_handler;
        VirtualProtect(&vtbl[3], sizeof(void *), old, &old);
        diag("bind splice: BindToHandler vtbl patched", 1);
    } else diag("bind splice: VirtualProtect failed", GetLastError());
    item->lpVtbl->Release(item);
    probe_known("Programs-after-splice", &FOLDERID_Programs);
}

/* AppBar splice: LiberNT SHAppBarMessage(ABM_GETTASKBARPOS)
   returns 0/empty rect, so Open-Shell CalculateWorkArea
   caps classic menu height at header (74px, 2026-12-20).
   Answer from our real tray window; other messages forward
   to original shell32 implementation. */
typedef UINT_PTR (WINAPI *appbar_fn)(DWORD, PAPPBARDATA);
static appbar_fn g_orig_appbar;
static UINT_PTR WINAPI rt_appbar(DWORD msg, PAPPBARDATA data)
{
    if (msg == ABM_GETTASKBARPOS && data && g_tray) {
        GetWindowRect(g_tray, &data->rc);
        data->uEdge = ABE_BOTTOM;
        fprintf(stderr, "[shell-host] appbar splice GETTASKBARPOS rect=%ld,%ld-%ld,%ld\n",
                data->rc.left, data->rc.top, data->rc.right, data->rc.bottom);
        fflush(stderr);
        return 1;
    }
    if (msg == ABM_GETSTATE)
        return ABS_ALWAYSONTOP;
    if (g_orig_appbar) return g_orig_appbar(msg, data);
    return 0;
}

static void load_openshell(void)
{
    HMODULE dll = LoadLibraryW(L"C:\\Program Files\\Open-Shell\\StartMenuDLL.dll");
    diag("LoadLibrary StartMenuDLL.dll", (long long)(LONG_PTR)dll);
    if (!dll) return;
    patch_import(dll, "shell32.dll", "SHGetUserPicturePath",
                 (void *)sh_get_user_picture_path);
    {
        HMODULE sh = GetModuleHandleW(L"shell32.dll");
        g_orig_appbar = sh ? (appbar_fn)GetProcAddress(sh, "SHAppBarMessage")
                           : NULL;
        patch_import(dll, "shell32.dll", "SHAppBarMessage",
                     (void *)rt_appbar);
    }
    /* Open-Shell resolves it dynamically by ordinal 261
       (geoffchappell SHELL32 list); LiberNT stub raises.
       Splice a jump at the stub entry to the honest answer. */
    {
        HMODULE sh = GetModuleHandleW(L"shell32.dll");
        void *stub = sh ? (void *)GetProcAddress(
            sh, MAKEINTRESOURCEA(261)) : NULL;
        diag("shell32 ordinal 261 stub", (long long)(LONG_PTR)stub);
        if (stub) {
            unsigned char jmp[14] = { 0xFF, 0x25, 0, 0, 0, 0 };
            void *dst = (void *)sh_get_user_picture_path;
            memcpy(jmp + 6, &dst, 8);
            DWORD old;
            if (VirtualProtect(stub, sizeof jmp,
                               PAGE_EXECUTE_READWRITE, &old)) {
                memcpy(stub, jmp, sizeof jmp);
                VirtualProtect(stub, sizeof jmp, old, &old);
                FlushInstructionCache(GetCurrentProcess(), stub, sizeof jmp);
                diag("patched shell32 ordinal 261", 1);
            }
        }
    }
    init_managers_fn init = (init_managers_fn)GetProcAddress(
        dll, "?InitManagers@@YAX_N@Z");
    wait_init_fn wait_init = (wait_init_fn)GetProcAddress(
        dll, "?WaitDllInitThread@@YAXXZ");
    find_taskbar_fn find_tb = (find_taskbar_fn)GetProcAddress(
        dll, "?FindTaskBar@@YAPEAUHWND__@@K@Z");
    g_toggle = (toggle_fn)GetProcAddress(
        dll, "?ToggleStartMenu@@YAPEAUHWND__@@H_N@Z");
    diag("InitManagers export", (long long)(LONG_PTR)init);
    diag("FindTaskBar export", (long long)(LONG_PTR)find_tb);
    diag("ToggleStartMenu export", (long long)(LONG_PTR)g_toggle);
    if (init) init(TRUE); /* bNohook: menu hosted here, no explorer hook */
    if (wait_init) wait_init();
    HWND *owner = (HWND *)GetProcAddress(dll, "?g_OwnerWindow@@3PEAUHWND__@@EA");
    if (owner) *owner = g_progman;
    diag("g_OwnerWindow set to Progman", (long long)(LONG_PTR)owner);
    if (find_tb) {
        HWND tb = find_tb(GetCurrentProcessId());
        diag("FindTaskBar(own pid) tray hwnd", (long long)(LONG_PTR)tb);
        diag("own Shell_TrayWnd hwnd", (long long)(LONG_PTR)g_tray);
    }
    /* Same-session proof: FindWindow must see our own shell. */
    diag("FindWindow Progman (same session)",
         (long long)(LONG_PTR)FindWindowW(L"Progman", NULL));
    diag("FindWindow Shell_TrayWnd (same session)",
         (long long)(LONG_PTR)FindWindowW(L"Shell_TrayWnd", NULL));
    {
        APPBARDATA abd; memset(&abd, 0, sizeof abd);
        abd.cbSize = sizeof abd; abd.hWnd = g_tray;
        UINT_PTR r = SHAppBarMessage(ABM_GETTASKBARPOS, &abd);
        fprintf(stderr, "[shell-host] probe ABM_GETTASKBARPOS r=%llu edge=%u rect=%ld,%ld-%ld,%ld\n",
                (unsigned long long)r, abd.uEdge,
                abd.rc.left, abd.rc.top, abd.rc.right, abd.rc.bottom);
        memset(&abd, 0, sizeof abd); abd.cbSize = sizeof abd;
        r = SHAppBarMessage(ABM_GETSTATE, &abd);
        fprintf(stderr, "[shell-host] probe ABM_GETSTATE r=%llu\n",
                (unsigned long long)r);
        MONITORINFO mi; mi.cbSize = sizeof mi;
        GetMonitorInfoW(MonitorFromWindow(g_tray, MONITOR_DEFAULTTONEAREST), &mi);
        fprintf(stderr, "[shell-host] probe monitor rc=%ld,%ld-%ld,%ld work=%ld,%ld-%ld,%ld\n",
                mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right, mi.rcMonitor.bottom,
                mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom);
        fflush(stderr);
    }
}

/* Explorer assertion probe (2026-12-21): LiberNT explorer
   asserts atlwin.h:1210 ::IsWindow(hWnd) in SubclassWindow
   (toolbar/tooltip subclass, ReactOS CORE-18016 shape) and
   its modal dialog stalls the shell-host message loop, so
   auto-Ignore from inside shell-host never fires. This
   probe runs as a SEPARATE process in the same NT_SESSION:
   poll EnumWindows, click Ignore on the assertion dialog,
   report the real CabinetWClass/ExploreWClass folder
   window when it paints. RT_EXPLORER_IGNORE=1. */
static HWND g_probe_cabinet;
static int g_probe_ignored;
static BOOL CALLBACK probe_enum_cb(HWND h, LPARAM lp)
{
    (void)lp;
    wchar_t cls[128]={0}, txt[256]={0};
    GetClassNameW(h,cls,127); GetWindowTextW(h,txt,255);
    if (!wcscmp(cls,L"CabinetWClass") || !wcscmp(cls,L"ExploreWClass")) {
        g_probe_cabinet = h;
        fprintf(stderr,"[explorer-probe] folder window hwnd=%p class=%ls title=%ls\n",
                (void*)h,cls,txt); fflush(stderr);
        return FALSE;
    }
    if (wcsstr(txt,L"ReactOS") || wcsstr(txt,L"Assertion")) {
        HWND btn = FindWindowExW(h,NULL,L"Button",L"Ignore");
        if (!btn) btn = FindWindowExW(h,NULL,NULL,L"&Ignore");
        fprintf(stderr,"[explorer-probe] assertion dialog hwnd=%p class=%ls title=%ls ignore=%p\n",
                (void*)h,cls,txt,(void*)btn); fflush(stderr);
        if (btn) {
            /* BM_CLICK cross-process did not dismiss (proven
               2026-12-21); WM_COMMAND/IDIGNORE to dialog. */
            BOOL r = PostMessageW(h,WM_COMMAND,IDIGNORE,(LPARAM)btn);
            BOOL r2 = PostMessageW(btn,BM_CLICK,0,0);
            BOOL r3 = PostMessageW(btn,WM_LBUTTONDOWN,MK_LBUTTON,MAKELPARAM(10,10));
            BOOL r4 = PostMessageW(btn,WM_LBUTTONUP,0,MAKELPARAM(10,10));
            fprintf(stderr,"[explorer-probe] ignore ctrlid=%d post cmd=%d bmclick=%d down=%d up=%d err=%lu\n",
                    GetDlgCtrlID(btn),r,r2,r3,r4,
                    (unsigned long)GetLastError());
            fflush(stderr);
            g_probe_ignored++;
        }
    }
    return TRUE;
}
static BOOL CALLBACK probe_dump_cb(HWND h, LPARAM lp)
{
    (void)lp;
    wchar_t cls[128]={0}, txt[256]={0}; DWORD pid=0;
    GetClassNameW(h,cls,127); GetWindowTextW(h,txt,255);
    GetWindowThreadProcessId(h,&pid);
    fprintf(stderr,"[explorer-probe] win hwnd=%p pid=%lu vis=%d class=%ls title=%ls\n",
            (void*)h,(unsigned long)pid,IsWindowVisible(h),cls,txt);
    return TRUE;
}
static int explorer_ignore_probe(void)
{
    for (int i=0;i<120 && !g_probe_cabinet;i++) {
        EnumWindows(probe_enum_cb,0);
        if (!g_probe_cabinet && i%10==9) {
            fprintf(stderr,"[explorer-probe] window dump poll=%d\n",i);
            EnumWindows(probe_dump_cb,0); fflush(stderr);
        }
        if (!g_probe_cabinet) Sleep(500);
    }
    fprintf(stderr,"[explorer-probe] done cabinet=%p ignored=%d\n",
            (void*)g_probe_cabinet,g_probe_ignored); fflush(stderr);
    return g_probe_cabinet ? 0 : 2;
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show)
{
    char ei[8]={0};
    if (GetEnvironmentVariableA("RT_EXPLORER_IGNORE",ei,sizeof ei)
        && ei[0]=='1')
        return explorer_ignore_probe();
    WNDCLASSW pc = {0}, tc = {0};
    int sw = GetSystemMetrics(SM_CXSCREEN);
    int sh = GetSystemMetrics(SM_CYSCREEN);
    MSG msg;
    (void)prev; (void)cmd; (void)show;
    if (sw <= 0) sw = 1280;
    if (sh <= 0) sh = 720;
    /* Windowed default; fullscreen only explicit RT_FULLSCREEN=1. */
    char fs[8] = {0};
    int fullscreen = GetEnvironmentVariableA("RT_FULLSCREEN", fs, sizeof fs)
                     && fs[0] == '1';
    char buf[32];
    if (GetEnvironmentVariableA("RT_SHELL_W", buf, sizeof buf))
        g_win_w = atoi(buf);
    if (GetEnvironmentVariableA("RT_SHELL_H", buf, sizeof buf))
        g_win_h = atoi(buf);
    if (g_win_w < 640) g_win_w = 640;
    if (g_win_h < 480) g_win_h = 480;
    if (fullscreen) { g_win_w = sw; g_win_h = sh; }
    if (g_win_w > sw) g_win_w = sw;
    if (g_win_h > sh) g_win_h = sh;
    diag("windowed width", g_win_w);
    diag("windowed height", g_win_h);
    diag("fullscreen explicit", fullscreen);
    /* Seat wire (2026-12-21): one-root seat_probe asks the
       rt-google-glue seat over $ROOT/session/seat.sock before
       launch and splices the answer into this session's env
       (NTENV_RT_SEAT_*). Log what the session actually got;
       absent = seat leg did not run, named plainly. */
    char seat_api[128] = {0}, seat_src[128] = {0};
    if (GetEnvironmentVariableA("RT_SEAT_APISET", seat_api, sizeof seat_api)
        && seat_api[0]) {
        GetEnvironmentVariableA("RT_SEAT_SOURCE", seat_src, sizeof seat_src);
        fprintf(stderr, "[shell-host] seat answer apiset=%s source=%s\n",
                seat_api, seat_src[0] ? seat_src : "unknown");
    } else {
        fprintf(stderr, "[shell-host] seat answer absent (seat leg not run)\n");
    }
    /* Trap-path seat wire (2026-12-21): when RT_SEAT_TRAP=1 in
       session env, ask the two NT services ntlayer dispatch
       routes to the seat on ST_NOTIMPL (power capabilities,
       token BNO isolation). Real queries from this Windows
       process; status logged either way, gate off = no call. */
    {
        char trap[8] = {0};
        if (GetEnvironmentVariableA("RT_SEAT_TRAP", trap, sizeof trap)
            && trap[0] == '1') {
            HMODULE ntdll = GetModuleHandleA("ntdll.dll");
            typedef LONG (WINAPI *NtPowerInformationFn)(int, void *, ULONG, void *, ULONG);
            typedef LONG (WINAPI *NtQueryInformationTokenFn)(HANDLE, int, void *, ULONG, ULONG *);
            NtPowerInformationFn pNtPower = ntdll ? (NtPowerInformationFn)
                GetProcAddress(ntdll, "NtPowerInformation") : NULL;
            NtQueryInformationTokenFn pNtToken = ntdll ? (NtQueryInformationTokenFn)
                GetProcAddress(ntdll, "NtQueryInformationToken") : NULL;
            unsigned char caps[76] = {0};
            LONG pst = pNtPower ? pNtPower(4, NULL, 0, caps, sizeof caps) : -1;
            fprintf(stderr, "[shell-host] NtPowerInformation(4) status=%#lx SystemS5=%u\n",
                    (unsigned long)pst, caps[7]);
            HANDLE tok = NULL;
            unsigned char bno[16] = {0};
            ULONG retlen = 0;
            LONG tst = -1;
            if (pNtToken && OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok)) {
                tst = pNtToken(tok, 44, bno, sizeof bno, &retlen);
                CloseHandle(tok);
            }
            fprintf(stderr, "[shell-host] NtQueryInformationToken(44) status=%#lx retlen=%lu isolation=%u\n",
                    (unsigned long)tst, (unsigned long)retlen, bno[8]);
        }
    }

    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    /* Classic Control Panel icon view: category DUI paint
       top band tears in LiberNT win32k (proven paint leg,
       async invalidate + WM_SIZE do not heal it); icon
       listview paint path is clean (folder/devmgmt).
       Policy: HKCU Policies\Explorer
       ForceClassicControlPanel=1 (Microsoft ADMX). */
    seed_dword(HKEY_CURRENT_USER,
        L"Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer",
        L"ForceClassicControlPanel", 1);
    /* browseui cabinet toolbar needs comctl32 classes
       (ReBarWindow32/ToolbarWindow32/StatusBar): without
       InitCommonControlsEx cabinet Create fails
       "Class ReBarWindow32 not found" (proven 2026-12-21).
       Explorer desktop path calls InitCommonControls;
       folder thread does not. */
    { typedef struct { DWORD dwSize; DWORD dwICC; } iccex;
      typedef BOOL (WINAPI *icc_fn)(const iccex*);
      HMODULE cc=LoadLibraryW(L"comctl32.dll");
      icc_fn icc=cc?(icc_fn)(void*)GetProcAddress(cc,"InitCommonControlsEx"):NULL;
      iccex i={sizeof i,0x0000FFFF}; /* all ICC_* classes */
      BOOL r=icc?icc(&i):FALSE;
      fprintf(stderr,"[shell-host] InitCommonControlsEx comctl32=%p r=%d err=%lu\n",
              (void*)cc,r,(unsigned long)GetLastError()); fflush(stderr); }
    pc.lpfnWndProc = progman_proc;
    pc.hInstance = inst;
    pc.lpszClassName = L"Progman";
    tc.lpfnWndProc = tray_proc;
    tc.hInstance = inst;
    tc.lpszClassName = L"Shell_TrayWnd";
    RegisterClassW(&pc);
    RegisterClassW(&tc);
    /* Dummy explorer child classes so DefView/rebar/tasklist/
       tray-notify children actually exist for FindTaskBar. */
    static const wchar_t *kids[] = { L"SHELLDLL_DefView",
        L"ReBarWindow32", L"MSTaskSwWClass", L"MSTaskListWClass",
        L"TrayNotifyWnd", L"SysPager", L"ToolbarWindow32" };
    for (int i = 0; i < (int)(sizeof kids / sizeof kids[0]); i++) {
        WNDCLASSW kc = {0};
        kc.lpfnWndProc = DefWindowProcW;
        kc.hInstance = inst;
        kc.lpszClassName = kids[i];
        RegisterClassW(&kc);
    }
    { WNDCLASSW dc2={0}; dc2.lpfnWndProc=defview_proc; dc2.hInstance=inst;
      dc2.lpszClassName=L"SHELLDLL_DefView"; dc2.style=CS_DBLCLKS;
      UnregisterClassW(L"SHELLDLL_DefView",inst); RegisterClassW(&dc2); }
    { WNDCLASSW cc={0}; cc.lpfnWndProc=clock_proc; cc.hInstance=inst;
      cc.lpszClassName=L"TrayClockWClass"; RegisterClassW(&cc);
      WNDCLASSW ic={0}; ic.lpfnWndProc=icon_proc; ic.hInstance=inst;
      ic.lpszClassName=L"RustyTreeDesktopIcon"; ic.style=CS_DBLCLKS;
      RegisterClassW(&ic);
      WNDCLASSW fc={0}; fc.lpfnWndProc=folder_proc; fc.hInstance=inst;
      fc.lpszClassName=L"RustyTreeFolder"; fc.style=CS_DBLCLKS;
      fc.hCursor=LoadCursorW(NULL,(LPCWSTR)IDC_ARROW);
      RegisterClassW(&fc); }
    /* Caption + close box: escape is obvious, no trap. */
    g_progman = CreateWindowExW(0, L"Progman", L"RustyTree",
        WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, g_win_w, g_win_h,
        NULL, NULL, inst, NULL);
    g_tray = CreateWindowExW(WS_EX_TOPMOST, L"Shell_TrayWnd", L"",
        WS_POPUP | WS_VISIBLE, 0, g_win_h - 40, g_win_w, 40,
        NULL, NULL, inst, NULL);
    /* Explorer-shaped children Open-Shell's FindTaskBar /
       menu placement dereference: DefView on Progman, Start
       button + rebar + task list + tray notify on the tray. */
    g_defview = CreateWindowExW(0, L"SHELLDLL_DefView", NULL,
        WS_CHILD | WS_VISIBLE, 0, 0, g_win_w, g_win_h - 40,
        g_progman, NULL, inst, NULL);
    /* Black desktop icons, left column, real launch targets.
       Labels/targets only; no fake app semantics. */
    { static const struct { const wchar_t *label,*target; } icons[] = {
        {L"Recycle Bin", L"C:\\Windows\\explorer.exe"},
        {L"Home", L"C:\\users\\mikal"},
        {L"Notepad", L"C:\\Windows\\system32\\notepad.exe"},
        {L"Task Manager", L"C:\\Windows\\system32\\taskmgr.exe"},
        {L"Control Panel", L"C:\\Windows\\system32\\control.exe"},
      };
      static const int shell_idx[5]={31,3,0,0,0};
      g_icon_count=5;
      for (int i=0;i<5;i++) {
        g_icon_target[i]=icons[i].target;
        HICON big=NULL,small=NULL;
        if (shell_idx[i]) ExtractIconExW(L"C:\\Windows\\system32\\shell32.dll",shell_idx[i],&big,&small,1);
        else ExtractIconExW(icons[i].target,0,&big,&small,1);
        g_icon_img[i]=big?big:small;
        diag("desktop icon image",g_icon_img[i]?1:0);
        HWND ih=CreateWindowExW(0,L"RustyTreeDesktopIcon",icons[i].label,
          WS_CHILD|WS_VISIBLE|WS_TABSTOP,12,12+i*88,88,84,g_defview,NULL,inst,NULL);
        g_icons[i]=ih;
        SetWindowLongPtrW(ih,GWLP_USERDATA,(LONG_PTR)i);
        diag("desktop icon hwnd",(long long)(LONG_PTR)ih);
      } }
    CreateWindowExW(0, L"Button", L"start",
        WS_CHILD | WS_VISIBLE, 6, 2, 96, 36,
        g_tray, NULL, inst, NULL);
    CreateWindowExW(0, L"ReBarWindow32", NULL,
        WS_CHILD | WS_VISIBLE, 108, 0, g_win_w - 308, 40,
        g_tray, NULL, inst, NULL);
    CreateWindowExW(0, L"MSTaskSwWClass", NULL,
        WS_CHILD | WS_VISIBLE, 108, 0, g_win_w - 308, 40,
        g_tray, NULL, inst, NULL);
    HWND notify = CreateWindowExW(0, L"TrayNotifyWnd", NULL,
        WS_CHILD | WS_VISIBLE, g_win_w - 200, 0, 200, 40,
        g_tray, NULL, inst, NULL);
    /* Real clock child: Shell_TrayWnd>TrayNotifyWnd>
       TrayClockWClass (documented hierarchy). */
    g_clock = CreateWindowExW(0, L"TrayClockWClass", NULL,
        WS_CHILD | WS_VISIBLE, 124, 0, 72, 40, notify, NULL, inst, NULL);
    diag("TrayClockWClass hwnd",(long long)(LONG_PTR)g_clock);
    SetTimer(g_tray, 2, 1000, NULL);
    { HANDLE th = CreateThread(NULL,0,paint_heal_thread,NULL,0,NULL);
      if (th) CloseHandle(th); }
    diag("Progman hwnd", (long long)(LONG_PTR)g_progman);
    /* LiberNT explorer folder wire (ReactOS explorer.cpp):
       bExplorerIsShell = GetShellWindow()==NULL &&
       Winlogon Shell contains explorer.exe. Unregistered
       Progman => explorer StartWithDesktop, folder arg
       ignored, no CabinetWClass (proven 2026-12-21).
       Register this Progman as shell window and name
       shell-host as Winlogon Shell: explorer then takes
       StartWithCommandLine -> SHCreateFromDesktop. */
    { typedef BOOL (WINAPI *set_shell_fn)(HWND);
      typedef BOOL (WINAPI *set_shell_ex_fn)(HWND,HWND);
      HMODULE u32 = GetModuleHandleW(L"user32.dll");
      set_shell_fn set_shell = u32 ? (set_shell_fn)(void*)
          GetProcAddress(u32,"SetShellWindow") : NULL;
      set_shell_ex_fn set_shell_ex = u32 ? (set_shell_ex_fn)(void*)
          GetProcAddress(u32,"SetShellWindowEx") : NULL;
      BOOL r1 = set_shell ? set_shell(g_progman) : FALSE;
      BOOL r2 = set_shell_ex ? set_shell_ex(g_progman,g_tray) : FALSE;
      fprintf(stderr,"[shell-host] SetShellWindow r=%d SetShellWindowEx r=%d GetShellWindow=%p progman=%p err=%lu\n",
              r1,r2,(void*)GetShellWindow(),(void*)g_progman,
              (unsigned long)GetLastError()); fflush(stderr); }
    seed_sz(HKEY_LOCAL_MACHINE,
        L"Software\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon",
        L"Shell", L"C:\\RustyTree\\shell-host.exe");
    diag("Shell_TrayWnd hwnd", (long long)(LONG_PTR)g_tray);
    ShowWindow(g_progman, SW_SHOW);
    ShowWindow(g_tray, SW_SHOW);
    SetWindowPos(g_tray, HWND_TOPMOST, 0, 0, 0, 0,
                 SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    UpdateWindow(g_progman);
    UpdateWindow(g_tray);

    { char it[8]={0};
      if (GetEnvironmentVariableA("RT_ICON_TEST",it,sizeof it) && it[0]=='1') {
          diag("icon test armed",1); SetTimer(g_tray,10,2500,NULL);
      }
      if (GetEnvironmentVariableA("RT_FOLDER_TEST",it,sizeof it) && it[0]=='1') {
          diag("folder test armed",1); SetTimer(g_tray,13,2500,NULL);
      }
      if (GetEnvironmentVariableA("RT_CONTROL_TEST",it,sizeof it) && it[0]=='1') {
          diag("paint test armed",1); SetTimer(g_tray,18,3000,NULL);
      } }
    seed_openshell();
    probe_enumeration();
    patch_bind_handler();
    load_openshell();
    /* Open menu once shortly after start so acceptance run
       shows menu paint without synthetic input; Start click
       toggles it thereafter. RT_NO_AUTO_MENU=1 disables. */
    char nm[8] = {0};
    if (!(GetEnvironmentVariableA("RT_NO_AUTO_MENU", nm, sizeof nm)
          && nm[0] == '1'))
        { char db[16]={0}; int delay=6000;
          if (GetEnvironmentVariableA("RT_MENU_DELAY_MS",db,sizeof db)) delay=atoi(db);
          diag("menu auto-open delay ms", delay);
          SetTimer(g_tray, 1, delay, NULL); }
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return 0;
}
