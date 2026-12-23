/* clip_source_win.c — Windows ops for the real guest
 * clipboard change source. See clip_source.h for the
 * semantics this implements and clip_source_win.h for
 * the honest limits (membrane, guest run unproven).
 *
 * Research decisions (Microsoft Learn, checked
 * 2026-12-23; full URLs in README):
 * - AddClipboardFormatListener posts WM_CLIPBOARDUPDATE
 *   (0x031D) to the registered window whenever clipboard
 *   contents change; RemoveClipboardFormatListener ends
 *   it. Posted, not sent: the creating thread must pump
 *   messages, so poll drains PeekMessage between seat
 *   connections and the dirty flag only wakes the
 *   sequence check — the sequence number is the truth.
 * - A message-only window (HWND_MESSAGE parent) is never
 *   visible, has no z-order, cannot be enumerated, and
 *   receives only messages posted/sent to it: exactly a
 *   clipboard listener, no shell window faked.
 * - GetClipboardSequenceNumber increments on every
 *   content change or emptying, is not incremented for
 *   delayed rendering until rendered, and returns 0
 *   without WINSTA_ACCESSCLIPBOARD access (fail closed
 *   in the core, never treated as a real sequence).
 * - OpenClipboard fails while another window holds the
 *   clipboard open; every successful open is closed.
 *   GetClipboardData needs the clipboard open, the
 *   returned handle is system-owned (copy immediately
 *   while GlobalLock'ed, never free, never use after
 *   CloseClipboard), and clipboard data is untrusted
 *   (bounds from GlobalSize only). The system synthesizes
 *   CF_UNICODETEXT from CF_TEXT/CF_OEMTEXT, so text
 *   copied by ANSI apps still reads as Unicode text.
 */
#include "clip_source_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

static LRESULT CALLBACK clip_wndproc(HWND hwnd, UINT msg,
                                     WPARAM wp, LPARAM lp)
{
    if (msg == WM_CLIPBOARDUPDATE) {
        struct clip_source_win *w =
            (struct clip_source_win *)(void *)
                GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if (w)
            w->dirty = 1;
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

void clip_source_win_init(struct clip_source_win *w)
{
    if (w)
        memset(w, 0, sizeof(*w));
}

static int win_start(void *ctx)
{
    struct clip_source_win *w = ctx;
    WNDCLASSEXW wc;
    HWND hwnd;

    if (!w || w->hwnd)
        return -1;
    memset(&wc, 0, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = clip_wndproc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"RustyTreeClipSource";
    if (!RegisterClassExW(&wc) &&
        GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        fprintf(stderr, "clipboard source RegisterClassEx "
                        "failed: %lu\n", GetLastError());
        return -1;
    }
    hwnd = CreateWindowExW(0, wc.lpszClassName,
                           L"RustyTreeClipSource", 0,
                           0, 0, 0, 0, HWND_MESSAGE, NULL,
                           wc.hInstance, NULL);
    if (!hwnd) {
        fprintf(stderr, "clipboard source message-only "
                        "window failed: %lu\n",
                GetLastError());
        return -1;
    }
    SetWindowLongPtrW(hwnd, GWLP_USERDATA,
                      (LONG_PTR)(void *)w);
    if (!AddClipboardFormatListener(hwnd)) {
        fprintf(stderr, "AddClipboardFormatListener "
                        "failed: %lu\n", GetLastError());
        DestroyWindow(hwnd);
        return -1; /* fail closed, nothing registered */
    }
    w->hwnd = hwnd;
    w->dirty = 0;
    w->registered = 1;
    return 0;
}

static void win_stop(void *ctx)
{
    struct clip_source_win *w = ctx;
    if (!w || !w->hwnd)
        return;
    if (w->registered)
        RemoveClipboardFormatListener((HWND)w->hwnd);
    DestroyWindow((HWND)w->hwnd);
    w->hwnd = NULL;
    w->dirty = 0;
    w->registered = 0;
}

static int win_pump_dirty(void *ctx)
{
    struct clip_source_win *w = ctx;
    MSG msg;
    int dirty;
    if (!w || !w->hwnd)
        return -1;
    /* Drain this thread's queue; the only window on it
     * is the message-only listener, whose proc sets the
     * dirty flag. Bounded so a message flood cannot
     * starve the accept loop; leftover messages pump
     * next poll and the sequence check stays correct. */
    {
        int budget = 256;
        while (budget-- > 0 &&
               PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    dirty = w->dirty;
    w->dirty = 0;
    return dirty ? 1 : 0;
}

static uint32_t win_sequence(void *ctx)
{
    (void)ctx;
    return (uint32_t)GetClipboardSequenceNumber();
}

static int win_examine(void *ctx, uint32_t *seq_out,
                       int *has_text_out, int *has_hdrop_out)
{
    struct clip_source_win *w = ctx;
    if (!w || !w->hwnd)
        return -1;
    if (!OpenClipboard((HWND)w->hwnd))
        return -1; /* another window holds it; retry */
    *seq_out = (uint32_t)GetClipboardSequenceNumber();
    *has_text_out =
        IsClipboardFormatAvailable(CF_UNICODETEXT) != 0;
    *has_hdrop_out =
        IsClipboardFormatAvailable(CF_HDROP) != 0;
    CloseClipboard();
    return 0;
}

static int win_read_hdrop(void *ctx, uint8_t *bytes,
                          size_t cap, size_t *bytes_out,
                          uint32_t *seq_out)
{
    struct clip_source_win *w = ctx;
    HANDLE h;
    SIZE_T total_sz;
    size_t total, copy;
    const uint8_t *locked;

    *bytes_out = 0;
    *seq_out = 0;
    if (!w || !w->hwnd)
        return CLIP_READ_ERROR;
    if (!OpenClipboard((HWND)w->hwnd))
        return CLIP_READ_ERROR;
    *seq_out = (uint32_t)GetClipboardSequenceNumber();
    /* Same system-owned handle rules as text: copy the
     * DROPFILES global while locked and open, never free,
     * never use after CloseClipboard. Bounds from
     * GlobalSize only; contents untrusted, core parses. */
    h = GetClipboardData(CF_HDROP);
    if (!h) {
        CloseClipboard();
        return CLIP_READ_NO_TEXT;
    }
    total_sz = GlobalSize(h);
    total = (size_t)total_sz;
    *bytes_out = total;
    locked = (const uint8_t *)GlobalLock(h);
    if (!locked) {
        CloseClipboard();
        return CLIP_READ_ERROR;
    }
    copy = total < cap ? total : cap;
    if (copy > 0)
        memcpy(bytes, locked, copy);
    GlobalUnlock(h);
    CloseClipboard();
    return total > cap ? CLIP_READ_TOO_SMALL
                       : CLIP_READ_OK;
}

static int win_read_text(void *ctx, uint16_t *units,
                         size_t cap_units, size_t *units_out,
                         uint32_t *seq_out)
{
    struct clip_source_win *w = ctx;
    HANDLE h;
    SIZE_T bytes;
    size_t total, copy;
    const uint16_t *locked;

    *units_out = 0;
    *seq_out = 0;
    if (!w || !w->hwnd)
        return CLIP_READ_ERROR;
    if (!OpenClipboard((HWND)w->hwnd))
        return CLIP_READ_ERROR;
    *seq_out = (uint32_t)GetClipboardSequenceNumber();
    /* Delayed-render owners render on this call; a NULL
     * handle is the honest no-text/error answer. The
     * handle is system-owned: copy while locked and
     * open, never free, never touch after close. */
    h = GetClipboardData(CF_UNICODETEXT);
    if (!h) {
        CloseClipboard();
        return CLIP_READ_NO_TEXT;
    }
    bytes = GlobalSize(h);
    total = (size_t)(bytes / sizeof(uint16_t));
    *units_out = total;
    locked = (const uint16_t *)GlobalLock(h);
    if (!locked) {
        CloseClipboard();
        return CLIP_READ_ERROR;
    }
    copy = total < cap_units ? total : cap_units;
    if (copy > 0)
        memcpy(units, locked, copy * sizeof(uint16_t));
    GlobalUnlock(h);
    CloseClipboard();
    return total > cap_units ? CLIP_READ_TOO_SMALL
                             : CLIP_READ_OK;
}

/* Host->guest write: real SetClipboardData caller.
 * Microsoft Learn (checked 2026-12-23, URLs in README):
 * the window must be the current clipboard owner and
 * OpenClipboard must have been called; EmptyClipboard
 * assigns ownership to the OpenClipboard window (a NULL
 * owner makes SetClipboardData fail, so the message-only
 * listener window is the owner); the memory object must
 * be GMEM_MOVEABLE; on SetClipboardData success the
 * system owns the global (never write/free it after),
 * on failure the caller still owns and frees it.
 * Order here is fail-closed: allocate+copy every global
 * first (failure changes nothing), then open (failure
 * changes nothing), empty, set each format, capture the
 * new sequence while open, close. A set failure after
 * empty reports CLIP_WRITE_CLEARED exact: Win32 has no
 * clipboard transaction and the old contents are gone. */
static int win_write_formats(void *ctx,
                             const struct clip_write_block *blocks,
                             size_t count, uint32_t *seq_out)
{
    struct clip_source_win *w = ctx;
    HGLOBAL globals[3] = { NULL, NULL, NULL };
    size_t i;
    int cleared = 0;

    *seq_out = 0;
    if (!w || !w->hwnd || !blocks || count == 0 || count > 3)
        return CLIP_WRITE_REFUSED;
    for (i = 0; i < count; i++) {
        void *locked;
        globals[i] = GlobalAlloc(GMEM_MOVEABLE, blocks[i].len);
        if (!globals[i])
            goto refused;
        locked = GlobalLock(globals[i]);
        if (!locked)
            goto refused;
        memcpy(locked, blocks[i].bytes, blocks[i].len);
        GlobalUnlock(globals[i]);
    }
    if (!OpenClipboard((HWND)w->hwnd))
        goto refused; /* another window holds it */
    if (!EmptyClipboard()) {
        CloseClipboard();
        goto refused;
    }
    cleared = 1;
    for (i = 0; i < count; i++) {
        if (!SetClipboardData(blocks[i].format, globals[i])) {
            fprintf(stderr, "SetClipboardData format %lu "
                            "failed: %lu\n",
                    (unsigned long)blocks[i].format,
                    GetLastError());
            /* Still ours: free it and any not yet set.
             * Already-set globals are system-owned. */
            for (; i < count; i++)
                GlobalFree(globals[i]);
            CloseClipboard();
            return CLIP_WRITE_CLEARED;
        }
        globals[i] = NULL; /* system owns it now */
    }
    *seq_out = (uint32_t)GetClipboardSequenceNumber();
    CloseClipboard();
    (void)cleared;
    return CLIP_WRITE_OK;
refused:
    for (i = 0; i < count; i++)
        if (globals[i])
            GlobalFree(globals[i]);
    return CLIP_WRITE_REFUSED;
}

const struct clip_source_ops clip_source_win_ops = {
    win_start, win_stop, win_pump_dirty, win_sequence,
    win_examine, win_read_text, win_read_hdrop,
    win_write_formats
};
