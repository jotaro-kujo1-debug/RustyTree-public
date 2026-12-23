/* win_list.c — service 71 window list, Windows guest side.
 *
 * EnumWindows over top-level windows; only visible windows with a
 * non-empty title are reported, one line each:
 *   "hwnd<TAB>pid<TAB>title\n"  (hwnd decimal, title ANSI)
 * Tabs/newlines inside a title are flattened to spaces so one
 * window is always exactly one line. If the full list would not
 * fit the frame cap, fail closed STATUS_BUFFER_TOO_SMALL with no
 * partial list — host must never compose from a truncated set.
 */
#include "win_list.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)

struct win_ctx {
    uint8_t *out;
    size_t cap;
    size_t len;
    int32_t status;
    int surfaces; /* 0 = svc 71 lines, 1 = svc 72 surface lines */
};

static BOOL CALLBACK enum_cb(HWND hwnd, LPARAM lparam)
{
    struct win_ctx *c = (struct win_ctx *)lparam;
    char title[512];
    char line[700];
    DWORD pid = 0;
    int tlen, n, i;

    if (!IsWindowVisible(hwnd))
        return TRUE;
    tlen = GetWindowTextLengthA(hwnd);
    if (tlen <= 0)
        return TRUE;
    if (tlen >= (int)sizeof(title))
        tlen = (int)sizeof(title) - 1;
    if (GetWindowTextA(hwnd, title, tlen + 1) <= 0)
        return TRUE;
    for (i = 0; title[i]; i++)
        if (title[i] == '\t' || title[i] == '\n' || title[i] == '\r')
            title[i] = ' ';
    GetWindowThreadProcessId(hwnd, &pid);
    if (c->surfaces) {
        RECT r;
        long w = 0, h = 0;
        if (GetWindowRect(hwnd, &r)) {
            w = r.right - r.left;
            h = r.bottom - r.top;
            if (w < 0) w = 0;
            if (h < 0) h = 0;
        } else {
            r.left = 0;
            r.top = 0;
        }
        /* shm_id 0: stub, no shared buffer yet; host falls back
         * to RAIL/dirty-rect until svc 72 shm path lands. */
        n = snprintf(line, sizeof(line),
                     "%llu\t%lu\t%ld\t%ld\t%ld\t%ld\tBGRA8\t0\t%s\n",
                     (unsigned long long)(uintptr_t)hwnd,
                     (unsigned long)pid, r.left, r.top, w, h, title);
    } else {
        n = snprintf(line, sizeof(line), "%llu\t%lu\t%s\n",
                     (unsigned long long)(uintptr_t)hwnd,
                     (unsigned long)pid, title);
    }
    if (n < 0 || (size_t)n >= sizeof(line)) {
        c->status = STATUS_UNSUCCESSFUL;
        return FALSE;
    }
    if (c->len + (size_t)n > c->cap) {
        c->status = STATUS_BUFFER_TOO_SMALL;
        return FALSE; /* stop: whole answer fails, no truncation */
    }
    memcpy(c->out + c->len, line, (size_t)n);
    c->len += (size_t)n;
    return TRUE;
}

static int32_t win_list_common(int surfaces, uint8_t *out,
                               size_t out_cap, size_t *out_len)
{
    struct win_ctx c;
    c.out = out;
    c.cap = out_cap;
    c.len = 0;
    c.status = STATUS_OK;
    c.surfaces = surfaces;
    *out_len = 0;
    if (!EnumWindows(enum_cb, (LPARAM)&c) && c.status == STATUS_OK)
        return STATUS_UNSUCCESSFUL;
    if (c.status != STATUS_OK)
        return c.status;
    *out_len = c.len;
    return STATUS_OK;
}

int32_t win_list_windows(void *ctx, uint8_t *out, size_t out_cap,
                         size_t *out_len)
{
    (void)ctx;
    return win_list_common(0, out, out_cap, out_len);
}

int32_t win_list_surfaces(void *ctx, uint8_t *out, size_t out_cap,
                          size_t *out_len)
{
    (void)ctx;
    return win_list_common(1, out, out_cap, out_len);
}
