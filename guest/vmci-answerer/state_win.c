/* state_win.c — service 75 window state, Windows guest side.
 *
 * Guest DWM/win32k stays authoritative; the host only asks.
 * Query re-reads real state (GetWindowRect / IsWindowVisible /
 * IsIconic / IsZoomed / foreground / pid). Move/resize is
 * SetWindowPos with SWP_NOZORDER|SWP_NOACTIVATE so mirroring a
 * host drag never steals focus or restacks. Min/max/restore is
 * ShowWindow. Close posts WM_CLOSE (async: the app may prompt
 * or refuse, so the reply is the pre-close snapshot with the
 * CLOSING flag, never a claim the window is gone). After every
 * non-close op the state is re-read from the real window; if
 * the window died under the op, STATUS_INVALID_HANDLE.
 */
#include "state_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)
#undef STATUS_INVALID_HANDLE
#define STATUS_INVALID_HANDLE ((int32_t)0xC0000008u)

static int32_t snapshot(HWND hwnd, struct seat_window_state *ws)
{
    RECT r;
    DWORD pid = 0;
    if (!IsWindow(hwnd))
        return STATUS_INVALID_HANDLE;
    if (!GetWindowRect(hwnd, &r))
        return STATUS_UNSUCCESSFUL;
    GetWindowThreadProcessId(hwnd, &pid);
    memset(ws, 0, sizeof(*ws));
    ws->hwnd = (uint64_t)(uintptr_t)hwnd;
    if (IsWindowVisible(hwnd)) ws->flags |= SEAT_STATE_FLAG_VISIBLE;
    if (IsIconic(hwnd)) ws->flags |= SEAT_STATE_FLAG_MINIMIZED;
    if (IsZoomed(hwnd)) ws->flags |= SEAT_STATE_FLAG_MAXIMIZED;
    if (GetForegroundWindow() == hwnd)
        ws->flags |= SEAT_STATE_FLAG_FOREGROUND;
    ws->x = r.left;
    ws->y = r.top;
    ws->w = r.right - r.left;
    ws->h = r.bottom - r.top;
    if (ws->w < 0) ws->w = 0;
    if (ws->h < 0) ws->h = 0;
    ws->pid = pid;
    return STATUS_OK;
}

int32_t state_win_op(void *ctx, const struct seat_state_req *req,
                     struct seat_window_state *state)
{
    HWND hwnd = (HWND)(uintptr_t)req->hwnd;
    int32_t st;
    (void)ctx;
    st = snapshot(hwnd, state); /* also the IsWindow gate */
    if (st != STATUS_OK)
        return st;
    switch (req->op) {
    case SEAT_STATE_QUERY:
        return STATUS_OK;
    case SEAT_STATE_MOVE_RESIZE:
        if (!SetWindowPos(hwnd, NULL, req->x, req->y, req->w, req->h,
                          SWP_NOZORDER | SWP_NOACTIVATE))
            return STATUS_UNSUCCESSFUL;
        break;
    case SEAT_STATE_MINIMIZE:
        ShowWindow(hwnd, SW_MINIMIZE);
        break;
    case SEAT_STATE_MAXIMIZE:
        ShowWindow(hwnd, SW_MAXIMIZE);
        break;
    case SEAT_STATE_RESTORE:
        ShowWindow(hwnd, SW_RESTORE);
        break;
    case SEAT_STATE_CLOSE:
        if (!PostMessageA(hwnd, WM_CLOSE, 0, 0))
            return STATUS_UNSUCCESSFUL;
        state->flags |= SEAT_STATE_FLAG_CLOSING;
        printf("state close posted hwnd=%llu\n",
               (unsigned long long)req->hwnd);
        fflush(stdout);
        return STATUS_OK;
    default:
        return STATUS_INVALID_PARAMETER; /* core already checked */
    }
    st = snapshot(hwnd, state);
    if (st == STATUS_OK)
        printf("state op=%u hwnd=%llu flags=%u rect=%d,%d %dx%d pid=%u\n",
               req->op, (unsigned long long)req->hwnd, state->flags,
               state->x, state->y, state->w, state->h, state->pid),
        fflush(stdout);
    return st;
}
