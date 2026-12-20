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
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef HWND (WINAPI *find_taskbar_fn)(DWORD);
typedef HWND (WINAPI *toggle_fn)(int, BOOL);
typedef void (WINAPI *init_managers_fn)(BOOL);
typedef void (WINAPI *wait_init_fn)(void);

static HWND g_progman, g_tray, g_menu;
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

static LRESULT WINAPI progman_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_ERASEBKGND) {
        RECT r; GetClientRect(h, &r);
        FillRect((HDC)w, &r, (HBRUSH)GetStockObject(BLACK_BRUSH));
        return 1;
    }
    if (m == WM_CLOSE) { PostQuitMessage(0); return 0; }
    if (m == WM_SIZE && g_tray) {
        RECT r; GetClientRect(h, &r);
        POINT p = {0, r.bottom - 40};
        ClientToScreen(h, &p);
        SetWindowPos(g_tray, HWND_TOPMOST, p.x, p.y,
                     r.right - r.left, 40, SWP_SHOWWINDOW);
    }
    return DefWindowProcW(h, m, w, l);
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
        TextOutW((HDC)w, 18, 12, L"start", 5);
        return 1;
    }
    if (m == WM_TIMER && w == 1) { KillTimer(h, 1); toggle_menu(); return 0; }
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
            seed_dword(HKEY_CURRENT_USER, s2, L"MinMainHeight", 480);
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
    seed_dword(HKEY_CURRENT_USER, s, L"MinMainHeight", 480);
    seed_dword(HKEY_CURRENT_USER, s, L"MaxMainMenuWidth", 640);
    seed_dword(HKEY_CURRENT_USER, s, L"ReportSkinErrors", 1);
    seed_dword(HKEY_CURRENT_USER, s, L"AlignToWorkArea", 1);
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
            L"ComputerItem.Label=$Menu.Computer\0"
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
            diag("patched import SHGetUserPicturePath", 1);
            return;
        }
    }
    diag("patched import SHGetUserPicturePath", 0);
}

static void load_openshell(void)
{
    HMODULE dll = LoadLibraryW(L"C:\\Program Files\\Open-Shell\\StartMenuDLL.dll");
    diag("LoadLibrary StartMenuDLL.dll", (long long)(LONG_PTR)dll);
    if (!dll) return;
    patch_import(dll, "shell32.dll", "SHGetUserPicturePath",
                 (void *)sh_get_user_picture_path);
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
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show)
{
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

    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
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
    CreateWindowExW(0, L"SHELLDLL_DefView", NULL,
        WS_CHILD | WS_VISIBLE, 0, 0, g_win_w, g_win_h - 40,
        g_progman, NULL, inst, NULL);
    CreateWindowExW(0, L"Button", L"start",
        WS_CHILD | WS_VISIBLE, 0, 0, 90, 40,
        g_tray, NULL, inst, NULL);
    CreateWindowExW(0, L"ReBarWindow32", NULL,
        WS_CHILD | WS_VISIBLE, 90, 0, g_win_w - 290, 40,
        g_tray, NULL, inst, NULL);
    CreateWindowExW(0, L"MSTaskSwWClass", NULL,
        WS_CHILD | WS_VISIBLE, 90, 0, g_win_w - 290, 40,
        g_tray, NULL, inst, NULL);
    CreateWindowExW(0, L"TrayNotifyWnd", NULL,
        WS_CHILD | WS_VISIBLE, g_win_w - 200, 0, 200, 40,
        g_tray, NULL, inst, NULL);
    diag("Progman hwnd", (long long)(LONG_PTR)g_progman);
    diag("Shell_TrayWnd hwnd", (long long)(LONG_PTR)g_tray);
    ShowWindow(g_progman, SW_SHOW);
    ShowWindow(g_tray, SW_SHOW);
    SetWindowPos(g_tray, HWND_TOPMOST, 0, 0, 0, 0,
                 SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    UpdateWindow(g_progman);
    UpdateWindow(g_tray);

    seed_openshell();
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
