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
#include <ole2.h>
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
    /* OLE for OleGetClipboard IDataObject FileContents
     * reads; failure only disables virtual files (the
     * examine_virtual op then reports unavailable). */
    {
        HRESULT hr = OleInitialize(NULL);
        w->ole_inited = hr == S_OK || hr == S_FALSE;
    }
    return 0;
}

static void win_virtual_close(struct clip_source_win *w)
{
    if (w->vmedium_valid) {
        ReleaseStgMedium((STGMEDIUM *)(void *)w->vmedium);
        w->vmedium_valid = 0;
    }
}

static void win_stop(void *ctx)
{
    struct clip_source_win *w = ctx;
    if (!w || !w->hwnd)
        return;
    win_virtual_close(w);
    if (w->ole_inited) {
        OleUninitialize();
        w->ole_inited = 0;
    }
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

/* Virtual files: registered FileGroupDescriptorW +
 * FileContents formats. Microsoft Learn Shell Clipboard
 * Formats (checked 2026-12-23, URLs in README):
 * FileContents is per-file, FORMATETC lindex is the
 * zero-based descriptor index, normally TYMED_ISTREAM
 * (TYMED_HGLOBAL also accepted here); descriptor is an
 * HGLOBAL FILEGROUPDESCRIPTORW block. Bytes are fetched
 * at paste time chunk by chunk, never at copy. */
static UINT win_cf_descriptor(void)
{
    return RegisterClipboardFormatW(L"FileGroupDescriptorW");
}
static UINT win_cf_contents(void)
{
    return RegisterClipboardFormatW(L"FileContents");
}

static int win_examine_virtual(void *ctx, int *has_virtual_out)
{
    struct clip_source_win *w = ctx;
    UINT desc, contents;
    *has_virtual_out = 0;
    if (!w || !w->hwnd || !w->ole_inited)
        return 0; /* unavailable, not an error */
    desc = win_cf_descriptor();
    contents = win_cf_contents();
    if (!desc || !contents)
        return 0;
    if (!OpenClipboard((HWND)w->hwnd))
        return -1; /* held by another window; retry */
    *has_virtual_out =
        IsClipboardFormatAvailable(desc) &&
        IsClipboardFormatAvailable(contents);
    CloseClipboard();
    return 0;
}

static int win_read_descriptor(void *ctx, uint8_t *bytes,
                               size_t cap, size_t *bytes_out,
                               uint32_t *seq_out)
{
    struct clip_source_win *w = ctx;
    HANDLE h;
    size_t total, copy;
    const uint8_t *locked;
    UINT desc;
    *bytes_out = 0;
    *seq_out = 0;
    if (!w || !w->hwnd)
        return CLIP_READ_ERROR;
    desc = win_cf_descriptor();
    if (!desc)
        return CLIP_READ_ERROR;
    if (!OpenClipboard((HWND)w->hwnd))
        return CLIP_READ_ERROR;
    *seq_out = (uint32_t)GetClipboardSequenceNumber();
    h = GetClipboardData(desc);
    if (!h) {
        CloseClipboard();
        return CLIP_READ_NO_TEXT;
    }
    total = (size_t)GlobalSize(h);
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
    return total > cap ? CLIP_READ_TOO_SMALL : CLIP_READ_OK;
}

/* Manual COM vtables (IDataObject/IStream/IUnknown
 * prefixes): avoids COBJMACROS header variance under
 * mingw; slot order is the documented COM layout. */
struct clip_unknown_vt {
    HRESULT (WINAPI *QueryInterface)(void *, const void *,
                                     void **);
    ULONG (WINAPI *AddRef)(void *);
    ULONG (WINAPI *Release)(void *);
};
struct clip_data_object {
    struct {
        struct clip_unknown_vt unk;
        HRESULT (WINAPI *GetData)(void *, FORMATETC *,
                                  STGMEDIUM *);
    } *lpVtbl;
};
struct clip_stream {
    struct {
        struct clip_unknown_vt unk;
        HRESULT (WINAPI *Read)(void *, void *, ULONG,
                               ULONG *);
        HRESULT (WINAPI *Write)(void *, const void *,
                                ULONG, ULONG *);
        HRESULT (WINAPI *Seek)(void *, LARGE_INTEGER,
                               DWORD, ULARGE_INTEGER *);
    } *lpVtbl;
};

static int win_read_virtual_chunk(void *ctx, uint32_t index,
                                  uint64_t offset,
                                  uint8_t *bytes, size_t cap,
                                  size_t *bytes_out,
                                  int *eof_out,
                                  uint32_t *seq_out)
{
    struct clip_source_win *w = ctx;
    STGMEDIUM *medium;
    uint32_t seq;
    *bytes_out = 0;
    *eof_out = 0;
    *seq_out = 0;
    if (!w || !w->hwnd || !w->ole_inited)
        return CLIP_READ_ERROR;
    seq = (uint32_t)GetClipboardSequenceNumber();
    *seq_out = seq;
    if (seq == 0)
        return CLIP_READ_ERROR;
    if (!w->vmedium_valid || w->vindex != index ||
        w->vseq != seq || w->voffset > offset) {
        /* (Re)open the per-index FileContents stream. */
        struct clip_data_object *obj = NULL;
        FORMATETC fe;
        UINT contents = win_cf_contents();
        HRESULT hr;
        win_virtual_close(w);
        if (!contents)
            return CLIP_READ_ERROR;
        hr = OleGetClipboard((IDataObject **)(void *)&obj);
        if (FAILED(hr) || !obj)
            return CLIP_READ_ERROR;
        memset(&fe, 0, sizeof(fe));
        fe.cfFormat = (CLIPFORMAT)contents;
        fe.dwAspect = DVASPECT_CONTENT;
        fe.lindex = (LONG)index;
        fe.tymed = TYMED_ISTREAM | TYMED_HGLOBAL;
        memset(w->vmedium, 0, sizeof(w->vmedium));
        hr = obj->lpVtbl->GetData(obj, &fe,
                                  (STGMEDIUM *)(void *)
                                      w->vmedium);
        obj->lpVtbl->unk.Release(obj);
        if (FAILED(hr))
            return CLIP_READ_NO_TEXT;
        w->vmedium_valid = 1;
        w->vindex = index;
        w->vseq = seq;
        w->voffset = 0;
    }
    medium = (STGMEDIUM *)(void *)w->vmedium;
    if (medium->tymed == TYMED_HGLOBAL) {
        size_t total = (size_t)GlobalSize(medium->hGlobal);
        const uint8_t *locked;
        size_t n;
        if (offset > total)
            return CLIP_READ_ERROR;
        n = total - (size_t)offset;
        if (n > cap)
            n = cap;
        locked = (const uint8_t *)GlobalLock(medium->hGlobal);
        if (!locked && total > 0)
            return CLIP_READ_ERROR;
        if (n > 0)
            memcpy(bytes, locked + offset, n);
        if (locked)
            GlobalUnlock(medium->hGlobal);
        *bytes_out = n;
        *eof_out = offset + n >= total;
        w->voffset = offset + n;
        return CLIP_READ_OK;
    }
    if (medium->tymed != TYMED_ISTREAM || !medium->pstm)
        return CLIP_READ_ERROR;
    {
        struct clip_stream *stream =
            (struct clip_stream *)(void *)medium->pstm;
        ULONG got = 0;
        HRESULT hr;
        if (w->voffset < offset) {
            LARGE_INTEGER pos;
            pos.QuadPart = (LONGLONG)offset;
            hr = stream->lpVtbl->Seek(stream, pos,
                                      STREAM_SEEK_SET, NULL);
            if (FAILED(hr)) {
                /* Unseekable stream: skip-read forward in
                 * bounded pieces, never buffer whole. */
                uint8_t skip[4096];
                while (w->voffset < offset) {
                    ULONG want = (ULONG)(
                        offset - w->voffset > sizeof(skip)
                            ? sizeof(skip)
                            : offset - w->voffset);
                    got = 0;
                    hr = stream->lpVtbl->Read(stream, skip,
                                              want, &got);
                    if (FAILED(hr) || got == 0)
                        return CLIP_READ_ERROR;
                    w->voffset += got;
                }
            } else {
                w->voffset = offset;
            }
        }
        hr = stream->lpVtbl->Read(stream, bytes,
                                  (ULONG)cap, &got);
        if (FAILED(hr))
            return CLIP_READ_ERROR;
        *bytes_out = got;
        *eof_out = got < cap;
        w->voffset = offset + got;
        return CLIP_READ_OK;
    }
}

const struct clip_source_ops clip_source_win_ops = {
    win_start, win_stop, win_pump_dirty, win_sequence,
    win_examine, win_read_text, win_read_hdrop,
    win_write_formats, win_examine_virtual,
    win_read_descriptor, win_read_virtual_chunk
};
