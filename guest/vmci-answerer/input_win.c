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
 *
 * Key release-all kind 6 (2026-12-25 weave, keyboard
 * focus-loss reset): pressed VKs tracked here from
 * successful kind=4 injects (press order, extended bit
 * kept); kind 6 SendInputs KEYUP for every pressed VK
 * reverse press order in one batch, injected = released
 * count (0 pressed = honest 0), clears only on full
 * success. Never foregrounds: focus already left host-
 * side, release must not steal it back (mouse-leave
 * rule). Short SendInput keeps the pressed set exact
 * for the next reset, never fake-cleared.
 *
 * Button release-all kind 7 (2026-12-25 weave, pointer/
 * focus-loss reset): pressed buttons tracked here from
 * successful kind=2 injects (press order, codes 0..4);
 * kind 7 SendInputs button-up for every pressed button
 * reverse press order in one batch (XUP + mouseData
 * 1/2 for XBUTTON1/2), injected = released count
 * (0 pressed = honest 0), clears only on full success,
 * never foregrounds. Short SendInput keeps the set.
 *
 * Key repeat flag 16 (2026-12-25 weave): host Wayland
 * repeat_info timer synthesizes re-downs of the held
 * key; kind=4 flags down|16 SendInputs another KEYDOWN
 * (no KEYUP between) so Windows raises WM_KEYDOWN with
 * previous-state set + WM_CHAR, like a physical held
 * key. Repeat for a VK this layer does not track
 * pressed refuses STATUS_INVALID_PARAMETER before any
 * foreground steal; pressed set unchanged on repeat.
 *
 * Char-text kind 8 (2026-12-25 weave): code is one
 * Unicode scalar; SendInput KEYEVENTF_UNICODE down/up
 * per UTF-16 unit (wVk=0, wScan=unit, surrogate pair
 * for non-BMP) so Windows synthesizes VK_PACKET and
 * TranslateMessage posts WM_CHAR -- composed/non-ASCII
 * text no VK carries, layout-independent. Microsoft
 * KEYBDINPUT docs: KEYEVENTF_UNICODE combines only
 * with KEYEVENTF_KEYUP. Injected = 2 (BMP) or 4.
 *
 * Focus-request kind 9 (2026-12-25 weave): host
 * wl_keyboard enter (KDE click/alt-tab focus gain)
 * never reached the guest, so guest focus truth went
 * stale and later keys refused unfocused. Same apply
 * as svc86 focus intent (shell_agent_win_apply):
 * restore if iconic + BringWindowToTop +
 * SetForegroundWindow, verified GetForegroundWindow
 * exact -- foreground lock refusal is STATUS_
 * UNSUCCESSFUL honest, never faked; next svc86 poll
 * originates the real flip. hwnd required, dead =
 * STATUS_INVALID_HANDLE. Injected = 1.
 *
 * Close-request kind 10 (2026-12-25 weave): host
 * X button (xdg_toplevel close / popup done) printed
 * "-> WM_CLOSE to guest" and queued nothing, so the
 * guest window never heard it. Same apply as svc86
 * close intent (shell_agent_win_apply): PostMessage
 * WM_CLOSE only -- ask, never force; the app may
 * prompt or refuse, next svc86 poll originates
 * win-remove only when really gone. Never
 * foregrounds (X on unfocused window). hwnd
 * required, dead = STATUS_INVALID_HANDLE, post
 * failure = STATUS_UNSUCCESSFUL honest. Injected=1.
 *
 * Resize-request kind 11 (2026-12-25 weave): host
 * toplevel configure (KWin drag-resize/maximize)
 * printed "(guest WM_SIZE)" and queued nothing, so
 * guest window kept old size while host surface
 * changed. x=width y=height 1..8192. Apply:
 * SetWindowPos SWP_NOMOVE|SWP_NOZORDER|
 * SWP_NOACTIVATE only -- never foregrounds (host
 * resizes unfocused too), app WM_GETMINMAXINFO may
 * clamp, next frame/svc86 poll originates real
 * geometry (intent never fakes size). hwnd
 * required, dead = STATUS_INVALID_HANDLE,
 * SetWindowPos failure = STATUS_UNSUCCESSFUL
 * honest. Injected=1.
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

/* Pressed buttons in press order; codes 0..4. */
static uint32_t pressed_btns[5];
static uint32_t pressed_btn_count;

static void pressed_btn_apply(uint32_t code, uint32_t flags)
{
    uint32_t i;
    if (flags & SEAT_INPUT_FLAG_DOWN) {
        for (i = 0; i < pressed_btn_count; i++)
            if (pressed_btns[i] == code)
                return;
        if (pressed_btn_count < 5)
            pressed_btns[pressed_btn_count++] = code;
    } else {
        for (i = 0; i < pressed_btn_count; i++)
            if (pressed_btns[i] == code) {
                memmove(&pressed_btns[i],
                        &pressed_btns[i + 1],
                        (pressed_btn_count - i - 1) *
                            sizeof(pressed_btns[0]));
                pressed_btn_count--;
                return;
            }
    }
}

/* Pressed VKs in press order; bit 8 = extended. */
static uint16_t pressed_vks[255];
static uint32_t pressed_count;

static void pressed_apply(uint32_t code, uint32_t flags)
{
    uint16_t key = (uint16_t)(code |
        ((flags & SEAT_INPUT_FLAG_EXTENDED) ? 0x100 : 0));
    uint32_t i;
    if (flags & SEAT_INPUT_FLAG_DOWN) {
        for (i = 0; i < pressed_count; i++)
            if (pressed_vks[i] == key)
                return;
        if (pressed_count < 255)
            pressed_vks[pressed_count++] = key;
    } else {
        for (i = 0; i < pressed_count; i++)
            if (pressed_vks[i] == key) {
                memmove(&pressed_vks[i],
                        &pressed_vks[i + 1],
                        (pressed_count - i - 1) *
                            sizeof(pressed_vks[0]));
                pressed_count--;
                return;
            }
    }
}

int32_t input_win_inject(void *ctx, const struct seat_input_event *ev,
                         uint32_t *injected)
{
    INPUT in[4];
    UINT n = 0, sent;

    (void)ctx;
    *injected = 0;
    if (ev->kind == SEAT_INPUT_MOUSE_LEAVE) {
        /* SendInput cannot synthesize WM_MOUSELEAVE; post it
         * direct (wParam/lParam unused). Never foreground:
         * pointer leaving must not steal focus back. hwnd 0
         * = foreground window; none/dead = fail closed. */
        HWND hwnd = ev->hwnd
            ? (HWND)(uintptr_t)ev->hwnd
            : GetForegroundWindow();
        if (!hwnd || !IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        if (!PostMessageW(hwnd, 0x02a3 /* WM_MOUSELEAVE */,
                          0, 0))
            return STATUS_UNSUCCESSFUL;
        *injected = 1;
        printf("input injected: kind=%u x=%d y=%d code=%u "
               "flags=%u hwnd=%llu sent=1\n",
               ev->kind, ev->x, ev->y, ev->code, ev->flags,
               (unsigned long long)(uintptr_t)hwnd);
        fflush(stdout);
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_KEY_RELEASE_ALL) {
        static INPUT batch[255];
        uint32_t i;
        if (ev->hwnd != 0 &&
            !IsWindow((HWND)(uintptr_t)ev->hwnd))
            return STATUS_INVALID_HANDLE;
        for (i = 0; i < pressed_count; i++) {
            uint16_t key =
                pressed_vks[pressed_count - 1 - i];
            memset(&batch[i], 0, sizeof(batch[i]));
            batch[i].type = INPUT_KEYBOARD;
            batch[i].ki.wVk = (WORD)(key & 0xff);
            batch[i].ki.dwFlags = KEYEVENTF_KEYUP |
                ((key & 0x100) ? KEYEVENTF_EXTENDEDKEY : 0);
        }
        if (pressed_count > 0) {
            sent = SendInput(pressed_count, batch,
                             sizeof(INPUT));
            if (sent != pressed_count) {
                DWORD err = GetLastError();
                fprintf(stderr, "SendInput kind=%u sent "
                        "%u/%u err %lu\n", ev->kind, sent,
                        pressed_count, err);
                fflush(stderr);
                return STATUS_UNSUCCESSFUL;
            }
        }
        *injected = pressed_count;
        printf("input injected: kind=%u released=%u "
               "hwnd=%llu established=false\n",
               ev->kind, pressed_count,
               (unsigned long long)ev->hwnd);
        fflush(stdout);
        pressed_count = 0;
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_BUTTON_RELEASE_ALL) {
        static const DWORD up[3] = { MOUSEEVENTF_LEFTUP,
                                     MOUSEEVENTF_RIGHTUP,
                                     MOUSEEVENTF_MIDDLEUP };
        INPUT batch[5];
        uint32_t i;
        if (ev->hwnd != 0 &&
            !IsWindow((HWND)(uintptr_t)ev->hwnd))
            return STATUS_INVALID_HANDLE;
        for (i = 0; i < pressed_btn_count; i++) {
            uint32_t code =
                pressed_btns[pressed_btn_count - 1 - i];
            memset(&batch[i], 0, sizeof(batch[i]));
            batch[i].type = INPUT_MOUSE;
            if (code >= 3) { /* XBUTTON1/2 */
                batch[i].mi.mouseData = code - 2;
                batch[i].mi.dwFlags = MOUSEEVENTF_XUP;
            } else
                batch[i].mi.dwFlags = up[code];
        }
        if (pressed_btn_count > 0) {
            sent = SendInput(pressed_btn_count, batch,
                             sizeof(INPUT));
            if (sent != pressed_btn_count) {
                DWORD err = GetLastError();
                fprintf(stderr, "SendInput kind=%u sent "
                        "%u/%u err %lu\n", ev->kind, sent,
                        pressed_btn_count, err);
                fflush(stderr);
                return STATUS_UNSUCCESSFUL;
            }
        }
        *injected = pressed_btn_count;
        printf("input injected: kind=%u released=%u "
               "hwnd=%llu established=false\n",
               ev->kind, pressed_btn_count,
               (unsigned long long)ev->hwnd);
        fflush(stdout);
        pressed_btn_count = 0;
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_FOCUS_REQUEST) {
        HWND hwnd = (HWND)(uintptr_t)ev->hwnd;
        if (ev->hwnd == 0 || !IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        if (IsIconic(hwnd))
            ShowWindow(hwnd, SW_RESTORE);
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        if (GetForegroundWindow() != hwnd)
            return STATUS_UNSUCCESSFUL;
        *injected = 1;
        printf("input injected: kind=%u focus hwnd=%llu "
               "sent=1 established=false\n",
               ev->kind, (unsigned long long)ev->hwnd);
        fflush(stdout);
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_CLOSE_REQUEST) {
        HWND hwnd = (HWND)(uintptr_t)ev->hwnd;
        if (ev->hwnd == 0 || !IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        if (!PostMessageA(hwnd, WM_CLOSE, 0, 0))
            return STATUS_UNSUCCESSFUL;
        *injected = 1;
        printf("input injected: kind=%u close hwnd=%llu "
               "sent=1 established=false\n",
               ev->kind, (unsigned long long)ev->hwnd);
        fflush(stdout);
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_RESIZE_REQUEST) {
        HWND hwnd = (HWND)(uintptr_t)ev->hwnd;
        if (ev->hwnd == 0 || !IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        if (!SetWindowPos(hwnd, NULL, 0, 0, ev->x,
                          ev->y, SWP_NOMOVE |
                          SWP_NOZORDER |
                          SWP_NOACTIVATE))
            return STATUS_UNSUCCESSFUL;
        *injected = 1;
        printf("input injected: kind=%u resize "
               "hwnd=%llu size=%dx%d sent=1 "
               "established=false\n",
               ev->kind, (unsigned long long)ev->hwnd,
               ev->x, ev->y);
        fflush(stdout);
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_MAXIMIZE_REQUEST ||
        ev->kind == SEAT_INPUT_UNMAXIMIZE_REQUEST) {
        /* Host configure maximized-state flip ask:
         * ShowWindow SW_MAXIMIZE / SW_RESTORE only,
         * verified IsZoomed / not-IsZoomed+not-
         * IsIconic exact (same verify as shell-agent
         * pending kind 12/13); app refusal honest
         * STATUS_UNSUCCESSFUL, svc86 max= is truth. */
        HWND hwnd = (HWND)(uintptr_t)ev->hwnd;
        int maximize =
            ev->kind == SEAT_INPUT_MAXIMIZE_REQUEST;
        if (ev->hwnd == 0 || !IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        if (maximize) {
            if (!IsZoomed(hwnd))
                ShowWindow(hwnd, SW_MAXIMIZE);
            if (!IsZoomed(hwnd))
                return STATUS_UNSUCCESSFUL;
        } else {
            if (IsZoomed(hwnd))
                ShowWindow(hwnd, SW_RESTORE);
            if (IsZoomed(hwnd) || IsIconic(hwnd))
                return STATUS_UNSUCCESSFUL;
        }
        *injected = 1;
        printf("input injected: kind=%u %s "
               "hwnd=%llu sent=1 "
               "established=false\n",
               ev->kind,
               maximize ? "maximize" : "unmaximize",
               (unsigned long long)ev->hwnd);
        fflush(stdout);
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_FULLSCREEN_REQUEST ||
        ev->kind == SEAT_INPUT_UNFULLSCREEN_REQUEST) {
        /* Host configure fullscreen-state flip ask.
         * Fullscreen: save style+placement per hwnd,
         * strip WS_CAPTION|WS_THICKFRAME|
         * WS_MINIMIZEBOX|WS_MAXIMIZEBOX|WS_SYSMENU
         * (SetWindowLongPtr GWL_STYLE), SetWindowPos
         * covering MonitorFromWindow rcMonitor exact,
         * verified GetWindowRect == rcMonitor.
         * Unfullscreen: restore saved style+placement
         * exact, verified rect != rcMonitor. No saved
         * entry / any verify miss = honest
         * STATUS_UNSUCCESSFUL (restore attempted on
         * fullscreen miss). svc86 fs= truth is the
         * shell agent's next poll (style-strip +
         * rcMonitor detection, 2026-12-25 weave):
         * intent/apply never fakes fullscreen truth.
         * Sources: Microsoft Learn multiple-display
         * positioning (rcMonitor/SetWindowPos/
         * placement) + caption/border removal Q&A. */
        static struct {
            uint64_t hwnd;
            LONG_PTR style;
            WINDOWPLACEMENT placement;
        } fs_saved[16];
        static uint32_t fs_nsaved;
        HWND hwnd = (HWND)(uintptr_t)ev->hwnd;
        int fullscreen =
            ev->kind == SEAT_INPUT_FULLSCREEN_REQUEST;
        MONITORINFO mi;
        RECT rect;
        uint32_t i;
        if (ev->hwnd == 0 || !IsWindow(hwnd))
            return STATUS_INVALID_HANDLE;
        for (i = 0; i < fs_nsaved; i++)
            if (fs_saved[i].hwnd == ev->hwnd)
                break;
        memset(&mi, 0, sizeof(mi));
        mi.cbSize = sizeof(mi);
        if (!GetMonitorInfoA(
                MonitorFromWindow(
                    hwnd, MONITOR_DEFAULTTONEAREST),
                &mi))
            return STATUS_UNSUCCESSFUL;
        if (fullscreen) {
            if (i == fs_nsaved) {
                if (fs_nsaved >= 16)
                    return STATUS_UNSUCCESSFUL;
                fs_saved[i].hwnd = ev->hwnd;
                fs_saved[i].style =
                    GetWindowLongPtrA(hwnd, GWL_STYLE);
                memset(&fs_saved[i].placement, 0,
                       sizeof(WINDOWPLACEMENT));
                fs_saved[i].placement.length =
                    sizeof(WINDOWPLACEMENT);
                if (!GetWindowPlacement(
                        hwnd, &fs_saved[i].placement))
                    return STATUS_UNSUCCESSFUL;
                fs_nsaved++;
            }
            SetWindowLongPtrA(
                hwnd, GWL_STYLE,
                fs_saved[i].style &
                    ~(LONG_PTR)(WS_CAPTION |
                                WS_THICKFRAME |
                                WS_MINIMIZEBOX |
                                WS_MAXIMIZEBOX |
                                WS_SYSMENU));
            if (!SetWindowPos(
                    hwnd, HWND_TOP, mi.rcMonitor.left,
                    mi.rcMonitor.top,
                    mi.rcMonitor.right -
                        mi.rcMonitor.left,
                    mi.rcMonitor.bottom -
                        mi.rcMonitor.top,
                    SWP_FRAMECHANGED) ||
                !GetWindowRect(hwnd, &rect) ||
                rect.left != mi.rcMonitor.left ||
                rect.top != mi.rcMonitor.top ||
                rect.right != mi.rcMonitor.right ||
                rect.bottom != mi.rcMonitor.bottom) {
                SetWindowLongPtrA(hwnd, GWL_STYLE,
                                  fs_saved[i].style);
                SetWindowPlacement(
                    hwnd, &fs_saved[i].placement);
                memmove(&fs_saved[i], &fs_saved[i + 1],
                        (fs_nsaved - i - 1) *
                            sizeof(fs_saved[0]));
                fs_nsaved--;
                return STATUS_UNSUCCESSFUL;
            }
        } else {
            if (i == fs_nsaved)
                return STATUS_UNSUCCESSFUL;
            SetWindowLongPtrA(hwnd, GWL_STYLE,
                              fs_saved[i].style);
            if (!SetWindowPlacement(
                    hwnd, &fs_saved[i].placement) ||
                !SetWindowPos(hwnd, NULL, 0, 0, 0, 0,
                              SWP_NOMOVE | SWP_NOSIZE |
                              SWP_NOZORDER |
                              SWP_NOACTIVATE |
                              SWP_FRAMECHANGED) ||
                GetWindowLongPtrA(hwnd, GWL_STYLE) !=
                    fs_saved[i].style ||
                !GetWindowRect(hwnd, &rect) ||
                (rect.left == mi.rcMonitor.left &&
                 rect.top == mi.rcMonitor.top &&
                 rect.right == mi.rcMonitor.right &&
                 rect.bottom == mi.rcMonitor.bottom))
                return STATUS_UNSUCCESSFUL;
            memmove(&fs_saved[i], &fs_saved[i + 1],
                    (fs_nsaved - i - 1) *
                        sizeof(fs_saved[0]));
            fs_nsaved--;
        }
        *injected = 1;
        printf("input injected: kind=%u %s "
               "hwnd=%llu sent=1 "
               "established=false\n",
               ev->kind,
               fullscreen ? "fullscreen"
                          : "unfullscreen",
               (unsigned long long)ev->hwnd);
        fflush(stdout);
        return STATUS_OK;
    }
    if (ev->kind == SEAT_INPUT_KEY &&
        (ev->flags & SEAT_INPUT_FLAG_REPEAT)) {
        uint16_t key = (uint16_t)(ev->code |
            ((ev->flags & SEAT_INPUT_FLAG_EXTENDED)
                 ? 0x100 : 0));
        uint32_t i;
        for (i = 0; i < pressed_count; i++)
            if (pressed_vks[i] == key)
                break;
        if (i >= pressed_count)
            return STATUS_INVALID_PARAMETER;
    }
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
        if (ev->code >= 3) { /* XBUTTON1/2 side buttons */
            in[n].mi.mouseData = ev->code - 2; /* 1 / 2 */
            in[n].mi.dwFlags = (ev->flags & SEAT_INPUT_FLAG_DOWN)
                                   ? MOUSEEVENTF_XDOWN
                                   : MOUSEEVENTF_XUP;
        } else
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
        in[n].mi.dwFlags =
            (ev->flags & SEAT_INPUT_FLAG_HORIZONTAL)
                ? MOUSEEVENTF_HWHEEL : MOUSEEVENTF_WHEEL;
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
    case SEAT_INPUT_CHAR_TEXT: {
        uint16_t units[2];
        uint32_t nu = 1, i;
        if (ev->code > 0xffff) {
            uint32_t v = ev->code - 0x10000;
            units[0] = (uint16_t)(0xd800 + (v >> 10));
            units[1] = (uint16_t)(0xdc00 + (v & 0x3ff));
            nu = 2;
        } else
            units[0] = (uint16_t)ev->code;
        for (i = 0; i < nu; i++) {
            memset(&in[n], 0, sizeof(in[n]));
            in[n].type = INPUT_KEYBOARD;
            in[n].ki.wVk = 0;
            in[n].ki.wScan = units[i];
            in[n].ki.dwFlags = KEYEVENTF_UNICODE;
            n++;
            memset(&in[n], 0, sizeof(in[n]));
            in[n].type = INPUT_KEYBOARD;
            in[n].ki.wVk = 0;
            in[n].ki.wScan = units[i];
            in[n].ki.dwFlags = KEYEVENTF_UNICODE |
                KEYEVENTF_KEYUP;
            n++;
        }
        break;
    }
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
    if (ev->kind == SEAT_INPUT_KEY)
        pressed_apply(ev->code, ev->flags);
    if (ev->kind == SEAT_INPUT_MOUSE_BUTTON)
        pressed_btn_apply(ev->code, ev->flags);
    *injected = sent;
    printf("input injected: kind=%u x=%d y=%d code=%u flags=%u hwnd=%llu sent=%u\n",
           ev->kind, ev->x, ev->y, ev->code, ev->flags,
           (unsigned long long)ev->hwnd, sent);
    fflush(stdout);
    return STATUS_OK;
}
