/* RustyTree LiberNT shell host (glue only).
   LiberNT explorer.exe asserts before creating Progman /
   Shell_TrayWnd, so Open-Shell StartMenu cannot find the shell
   (NtUserFindWindowEx = 0, verified 2026-12-20). This host
   creates just those two windows plus a Start button that
   launches Open-Shell -nohook -open. Membrane arm: LiberNT is
   ReactOS-derived, not genuine Windows. */
#include <windows.h>

static LRESULT WINAPI progman_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_ERASEBKGND) {
        RECT r; GetClientRect(h, &r);
        FillRect((HDC)w, &r, (HBRUSH)GetStockObject(BLACK_BRUSH));
        return 1;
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
    if (m == WM_TIMER) KillTimer(h, 1);
    if ((m == WM_TIMER) || (m == WM_LBUTTONDOWN && LOWORD(l) < 90)) {
        ShellExecuteW(NULL, L"open",
                      L"C:\\Program Files\\Open-Shell\\StartMenu.exe",
                      L"-nohook -open", NULL, SW_SHOWDEFAULT);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show)
{
    WNDCLASSW pc = {0}, tc = {0};
    int sw = GetSystemMetrics(SM_CXSCREEN);
    int sh = GetSystemMetrics(SM_CYSCREEN);
    HWND progman, tray;
    MSG msg;
    (void)prev; (void)cmd; (void)show;
    if (sw <= 0) sw = 1920;
    if (sh <= 0) sh = 1080;
    pc.lpfnWndProc = progman_proc;
    pc.hInstance = inst;
    pc.lpszClassName = L"Progman";
    tc.lpfnWndProc = tray_proc;
    tc.hInstance = inst;
    tc.lpszClassName = L"Shell_TrayWnd";
    RegisterClassW(&pc);
    RegisterClassW(&tc);
    progman = CreateWindowExW(0, L"Progman", L"Program Manager",
                              WS_POPUP | WS_VISIBLE, 0, 0, sw, sh - 40,
                              NULL, NULL, inst, NULL);
    tray = CreateWindowExW(WS_EX_TOPMOST, L"Shell_TrayWnd", L"",
                           WS_POPUP | WS_VISIBLE, 0, sh - 40, sw, 40,
                           NULL, NULL, inst, NULL);
    ShowWindow(progman, SW_SHOW);
    ShowWindow(tray, SW_SHOW);
    SetWindowPos(tray, HWND_TOPMOST, 0, 0, 0, 0,
                 SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    UpdateWindow(tray);
    /* Separate ntlayer processes do not share a win32k session
       (FindWindowEx = 0 across processes, 2026-12-20), so the
       host launches StartMenu as a child in its own session. */
    SetTimer(tray, 1, 2000, NULL);
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return 0;
}
