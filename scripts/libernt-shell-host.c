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
