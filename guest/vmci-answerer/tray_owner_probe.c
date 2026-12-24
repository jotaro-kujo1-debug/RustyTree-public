/* tray_owner_probe.c — Wine/container proof fixture:
 * a real tray owner window. Registers two real
 * Shell_NotifyIcon icons (uid 7 classic callback
 * WM_APP+1, uid 8 VERSION_4 callback WM_APP+2),
 * prints its hwnd, logs every callback received.
 * The host test originates tray-add records carrying
 * this hwnd/uid/cb/ver into svc86, clicks them, and
 * the guest agent must post the real callback here.
 * Membrane: Wine container only, established=false,
 * no real guest. Own code. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shellapi.h>
#include <stdio.h>
#include <string.h>

#define CB_CLASSIC (WM_APP + 1)
#define CB_V4 (WM_APP + 2)

static LRESULT CALLBACK wndproc(HWND hwnd, UINT msg,
                                WPARAM wp, LPARAM lp)
{
    if (msg == CB_CLASSIC) {
        printf("tray-callback classic uid=%llu event=%llu\n",
               (unsigned long long)wp,
               (unsigned long long)lp);
        fflush(stdout);
        return 0;
    }
    if (msg == CB_V4) {
        printf("tray-callback v4 uid=%u event=%u\n",
               (unsigned)HIWORD(lp),
               (unsigned)LOWORD(lp));
        fflush(stdout);
        return 0;
    }
    return DefWindowProcA(hwnd, msg, wp, lp);
}

int main(void)
{
    WNDCLASSA wc;
    HWND hwnd;
    NOTIFYICONDATAA nid;
    MSG msg;
    memset(&wc, 0, sizeof(wc));
    wc.lpfnWndProc = wndproc;
    wc.hInstance = GetModuleHandleA(NULL);
    wc.lpszClassName = "RtTrayOwnerProbe";
    if (!RegisterClassA(&wc))
        return 2;
    hwnd = CreateWindowExA(0, wc.lpszClassName,
                           "RtTrayOwnerProbe", WS_OVERLAPPED,
                           0, 0, 200, 100, NULL, NULL,
                           wc.hInstance, NULL);
    if (!hwnd)
        return 2;
    memset(&nid, 0, sizeof(nid));
    nid.cbSize = sizeof(nid);
    nid.hWnd = hwnd;
    nid.uID = 7;
    nid.uFlags = NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = CB_CLASSIC;
    strcpy(nid.szTip, "Probe");
    if (!Shell_NotifyIconA(NIM_ADD, &nid))
        printf("tray-owner classic add refused\n");
    nid.uID = 8;
    nid.uCallbackMessage = CB_V4;
    strcpy(nid.szTip, "ProbeV4");
    if (!Shell_NotifyIconA(NIM_ADD, &nid))
        printf("tray-owner v4 add refused\n");
    nid.uVersion = NOTIFYICON_VERSION_4;
    Shell_NotifyIconA(NIM_SETVERSION, &nid);
    printf("tray-owner hwnd=%llu cb=%u cbv4=%u\n",
           (unsigned long long)(uintptr_t)hwnd,
           (unsigned)CB_CLASSIC, (unsigned)CB_V4);
    fflush(stdout);
    while (GetMessageA(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }
    return 0;
}
