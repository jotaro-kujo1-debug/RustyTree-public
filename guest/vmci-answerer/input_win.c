/* input_win.c — service 74 host->guest input injection.
 *
 * Real guest SendInput: mouse move/button/wheel and key down/up
 * land in the answerer's session/desktop like physical input.
 * hwnd 0 = inject at current focus/pointer; nonzero hwnd must be
 * a real window (IsWindow, else STATUS_INVALID_HANDLE) and is
 * brought to the foreground best-effort before injecting (the
 * foreground lock may refuse; mouse coordinates still hit the
 * target window, key input goes to whoever holds focus — the
 * host verifies via window-list/title, honest stub).
 *
 * Mouse coordinates are guest screen pixels; SendInput absolute
 * mode wants 0..65535 across the virtual desktop, so we map via
 * SM_XVIRTUALSCREEN/SM_YVIRTUALSCREEN/SM_CXVIRTUALSCREEN/
 * SM_CYVIRTUALSCREEN. Button/wheel first move to (x,y) in the
 * same SendInput batch. Injected count is the SendInput return;
 * a short count is STATUS_UNSUCCESSFUL, never fake success.
 */
#include "input_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)
#undef STATUS_INVALID_HANDLE
#define STATUS_INVALID_HANDLE ((int32_t)0xC0000008u)

static LONG abs_coord(int32_t pos, int origin, int size)
{
    /* Map screen pixel to 0..65535 absolute, clamped. */
    long v;
    if (size <= 1)
        return 0;
    v = (long)(((double)(pos - origin) * 65535.0) / (double)(size - 1));
    if (v < 0) v = 0;
    if (v > 65535) v = 65535;
    return (LONG)v;
}

static void mouse_move(INPUT *in, int32_t x, int32_t y)
{
    memset(in, 0, sizeof(*in));
    in->type = INPUT_MOUSE;
    in->mi.dx = abs_coord(x, GetSystemMetrics(SM_XVIRTUALSCREEN),
                          GetSystemMetrics(SM_CXVIRTUALSCREEN));
    in->mi.dy = abs_coord(y, GetSystemMetrics(SM_YVIRTUALSCREEN),
                          GetSystemMetrics(SM_CYVIRTUALSCREEN));
    in->mi.dwFlags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE |
                     MOUSEEVENTF_VIRTUALDESK;
}

int32_t input_win_inject(void *ctx, const struct seat_input_event *ev,
                         uint32_t *injected)
{
    INPUT in[2];
    UINT n = 0, sent;

    (void)ctx;
    *injected = 0;
    if (ev->hwnd != 0) {
        HWND hwnd = (HWND)(uintptr_t)ev->hwnd;
        if (!IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        if (GetForegroundWindow() != hwnd)
            SetForegroundWindow(hwnd); /* best effort, see header */
    }

    switch (ev->kind) {
    case SEAT_INPUT_MOUSE_MOVE:
        mouse_move(&in[n++], ev->x, ev->y);
        break;
    case SEAT_INPUT_MOUSE_BUTTON: {
        static const DWORD down[3] = { MOUSEEVENTF_LEFTDOWN,
                                       MOUSEEVENTF_RIGHTDOWN,
                                       MOUSEEVENTF_MIDDLEDOWN };
        static const DWORD up[3] = { MOUSEEVENTF_LEFTUP,
                                     MOUSEEVENTF_RIGHTUP,
                                     MOUSEEVENTF_MIDDLEUP };
        mouse_move(&in[n++], ev->x, ev->y);
        memset(&in[n], 0, sizeof(in[n]));
        in[n].type = INPUT_MOUSE;
        in[n].mi.dwFlags = (ev->flags & SEAT_INPUT_FLAG_DOWN)
                               ? down[ev->code] : up[ev->code];
        n++;
        break;
    }
    case SEAT_INPUT_MOUSE_WHEEL:
        mouse_move(&in[n++], ev->x, ev->y);
        memset(&in[n], 0, sizeof(in[n]));
        in[n].type = INPUT_MOUSE;
        in[n].mi.mouseData = (DWORD)(int32_t)ev->code; /* delta */
        in[n].mi.dwFlags = MOUSEEVENTF_WHEEL;
        n++;
        break;
    case SEAT_INPUT_KEY:
        memset(&in[n], 0, sizeof(in[n]));
        in[n].type = INPUT_KEYBOARD;
        in[n].ki.wVk = (WORD)ev->code;
        if (ev->flags & SEAT_INPUT_FLAG_UP)
            in[n].ki.dwFlags |= KEYEVENTF_KEYUP;
        if (ev->flags & SEAT_INPUT_FLAG_EXTENDED)
            in[n].ki.dwFlags |= KEYEVENTF_EXTENDEDKEY;
        n++;
        break;
    default:
        return STATUS_INVALID_PARAMETER; /* core already checked */
    }

    sent = SendInput(n, in, sizeof(INPUT));
    if (sent != n) {
        DWORD err = GetLastError();
        fprintf(stderr, "SendInput kind=%u sent %u/%u err %lu\n",
                ev->kind, sent, n, err);
        fflush(stderr);
        return STATUS_UNSUCCESSFUL;
    }
    *injected = sent;
    printf("input injected: kind=%u x=%d y=%d code=%u flags=%u hwnd=%llu sent=%u\n",
           ev->kind, ev->x, ev->y, ev->code, ev->flags,
           (unsigned long long)ev->hwnd, sent);
    fflush(stdout);
    return STATUS_OK;
}
