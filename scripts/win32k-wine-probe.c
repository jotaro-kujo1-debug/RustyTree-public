/* Wine probe: consumes guest frames live in same run.
 * EnumDisplayMonitors + CreateWindowEx + PostMessage +
 * GetMessage + DestroyWindow through patched win32u crossing
 * (RUSTYTREE_WIN32K_CROSSING_SOCK unix, or
 * RUSTYTREE_WIN32K_CROSSING_TCP=127.0.0.1:PORT live bridge).
 * Prints PROBE lines; exit 0 only if all crossed answers sane. */
#include <windows.h>
#include <stdio.h>
static int monitors;
static BOOL CALLBACK mon_proc(HMONITOR m, HDC dc, LPRECT r, LPARAM l) {
    printf("PROBE MONITOR %ld %ld %ld %ld\n", r->left, r->top, r->right, r->bottom);
    monitors++; return TRUE;
}
int main(void) {
    if (!EnumDisplayMonitors(NULL, NULL, mon_proc, 0) || monitors < 1) {
        printf("PROBE FAIL monitors=%d\n", monitors); return 1;
    }
    HWND hwnd = CreateWindowExW(0, L"STATIC", L"RustyTree",
        WS_OVERLAPPEDWINDOW, 10, 10, 320, 200, NULL, NULL,
        GetModuleHandleW(NULL), NULL);
    printf("PROBE WINDOW hwnd=0x%lx\n", (unsigned long)(ULONG_PTR)hwnd);
    if (!hwnd) return 1;
    if (!PostMessageW(hwnd, WM_USER + 7, 7, 0)) {
        printf("PROBE FAIL post\n"); return 1;
    }
    MSG msg;
    int got = GetMessageW(&msg, hwnd, WM_USER + 7, WM_USER + 7);
    printf("PROBE QUEUE got=%d msg=0x%x corr=%lu\n", got, msg.message,
           (unsigned long)msg.wParam);
    if (got <= 0 || msg.message != WM_USER + 7 || msg.wParam != 7) return 1;
    if (!DestroyWindow(hwnd)) { printf("PROBE FAIL destroy\n"); return 1; }
    printf("PROBE ok=1 monitors=%d window_ok=1 queue_ok=1\n", monitors);
    return 0;
}
