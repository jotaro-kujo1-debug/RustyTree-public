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


/* ---- Host->guest virtual-file IDataObject writer ----
 * Relevance plain: host copy of virtual files must
 * paste into Windows apps in the one session/profile
 * via a guest IDataObject pulling FileContents chunks
 * from the seat queue, else clipboard is one-way.
 * EnumFormatEtc: FileGroupDescriptorW (HGLOBAL,
 * lindex -1) + FileContents (ISTREAM|HGLOBAL, lindex
 * -1 in enumeration, per-index in GetData). IStream is
 * sequential: Read pulls exact-offset chunks from the
 * seat (would-block = E_PENDING, never fake EOF; EOF
 * only on the seat EOF pull), Seek only tells / stays,
 * Stat reports the declared descriptor size. HGLOBAL
 * GetData pulls the whole index exact or fails whole
 * (partial global freed, no partial medium). Mixed
 * formats are refused in the listener, never partial.
 * Membrane: OleSetClipboard delayed-render object,
 * never flushed (flush would pull every index);
 * guest/Explorer proof needs Mikal exact go-ahead. */
struct rt_vobj;
struct rt_vstream {
    void *lpVtbl;
    LONG ref;
    struct rt_vobj *parent;
    uint32_t index;
    uint64_t offset;
    uint64_t size;
    int eof;
};
struct rt_venum {
    void *lpVtbl;
    LONG ref;
    struct rt_vobj *parent;
    ULONG pos;
};
struct rt_vobj {
    void *lpVtbl;
    LONG ref;
    UINT cf_desc;
    UINT cf_contents;
    uint8_t *descriptor;
    size_t descriptor_len;
    uint32_t count;
    uint64_t sizes[64];
    clip_pull_fn pull;
    void *pull_ctx;
};

static int rt_guid_eq(const void *a, DWORD d1)
{
    const GUID *g = (const GUID *)a;
    return g && g->Data1 == d1 && g->Data2 == 0 &&
           g->Data3 == 0 && g->Data4[0] == 0xc0 &&
           g->Data4[1] == 0 && g->Data4[2] == 0 &&
           g->Data4[3] == 0 && g->Data4[4] == 0 &&
           g->Data4[5] == 0 && g->Data4[6] == 0 &&
           g->Data4[7] == 0x46;
}
/* IID Data1: IUnknown 0, IStream 0x0c,
 * IEnumFORMATETC 0x103, IDataObject 0x10e. */

static ULONG WINAPI rt_vobj_addref(void *self)
{
    return (ULONG)InterlockedIncrement(
        &((struct rt_vobj *)self)->ref);
}
static ULONG WINAPI rt_vobj_release(void *self)
{
    struct rt_vobj *o = self;
    LONG ref = InterlockedDecrement(&o->ref);
    if (ref == 0) {
        HeapFree(GetProcessHeap(), 0, o->descriptor);
        HeapFree(GetProcessHeap(), 0, o);
    }
    return (ULONG)ref;
}
static HRESULT WINAPI rt_vobj_qi(void *self, const void *iid,
                                 void **out)
{
    if (!out)
        return E_POINTER;
    *out = NULL;
    if (rt_guid_eq(iid, 0) || rt_guid_eq(iid, 0x10e)) {
        *out = self;
        rt_vobj_addref(self);
        return S_OK;
    }
    return E_NOINTERFACE;
}

static HRESULT rt_vobj_validate(struct rt_vobj *o,
                                FORMATETC *fe, int *is_desc)
{
    if (!fe)
        return E_POINTER;
    if (fe->dwAspect != DVASPECT_CONTENT)
        return DV_E_DVASPECT;
    if (fe->cfFormat == (CLIPFORMAT)o->cf_desc) {
        if (fe->lindex != -1)
            return DV_E_LINDEX;
        if (!(fe->tymed & TYMED_HGLOBAL))
            return DV_E_TYMED;
        *is_desc = 1;
        return S_OK;
    }
    if (fe->cfFormat == (CLIPFORMAT)o->cf_contents) {
        if (fe->lindex < 0 ||
            (uint32_t)fe->lindex >= o->count)
            return DV_E_LINDEX;
        if (!(fe->tymed & (TYMED_ISTREAM | TYMED_HGLOBAL)))
            return DV_E_TYMED;
        *is_desc = 0;
        return S_OK;
    }
    return DV_E_FORMATETC;
}

static HRESULT WINAPI rt_vobj_query(void *self, FORMATETC *fe)
{
    int is_desc = 0;
    return rt_vobj_validate(self, fe, &is_desc);
}

static ULONG WINAPI rt_vstream_addref(void *self)
{
    return (ULONG)InterlockedIncrement(
        &((struct rt_vstream *)self)->ref);
}
static ULONG WINAPI rt_vstream_release(void *self)
{
    struct rt_vstream *st = self;
    LONG ref = InterlockedDecrement(&st->ref);
    if (ref == 0) {
        rt_vobj_release(st->parent);
        HeapFree(GetProcessHeap(), 0, st);
    }
    return (ULONG)ref;
}
static HRESULT WINAPI rt_vstream_qi(void *self,
                                    const void *iid, void **out)
{
    if (!out)
        return E_POINTER;
    *out = NULL;
    if (rt_guid_eq(iid, 0) || rt_guid_eq(iid, 0x0c)) {
        *out = self;
        rt_vstream_addref(self);
        return S_OK;
    }
    return E_NOINTERFACE;
}
static HRESULT WINAPI rt_vstream_read(void *self, void *pv,
                                      ULONG cb, ULONG *pcb)
{
    struct rt_vstream *st = self;
    ULONG got = 0;
    if (!pv && cb > 0)
        return E_POINTER;
    while (got < cb && !st->eof) {
        size_t len = 0;
        int eof = 0;
        ULONG want = cb - got;
        int32_t rc;
        if (want > 16 * 1024)
            want = 16 * 1024;
        rc = st->parent->pull(st->parent->pull_ctx,
                              st->index, st->offset,
                              (uint8_t *)pv + got, want,
                              &len, &eof);
        if (rc == (int32_t)0x00000102u) { /* would-block */
            if (pcb)
                *pcb = got;
            return got ? S_OK : E_PENDING;
        }
        if (rc != 0 || len > want || (eof && len != 0))
            return E_FAIL;
        if (eof) {
            if (st->offset != st->size)
                return E_FAIL;
            st->eof = 1;
            break;
        }
        if (len == 0)
            return E_FAIL;
        got += (ULONG)len;
        st->offset += len;
    }
    if (pcb)
        *pcb = got;
    return got < cb ? S_FALSE : S_OK;
}
static HRESULT WINAPI rt_vstream_write(void *self,
                                       const void *pv,
                                       ULONG cb, ULONG *pcb)
{
    (void)self; (void)pv; (void)cb; (void)pcb;
    return STG_E_ACCESSDENIED;
}
static HRESULT WINAPI rt_vstream_seek(void *self,
                                      LARGE_INTEGER move,
                                      DWORD origin,
                                      ULARGE_INTEGER *pos)
{
    struct rt_vstream *st = self;
    int ok = 0;
    if (origin == STREAM_SEEK_CUR && move.QuadPart == 0)
        ok = 1;
    else if (origin == STREAM_SEEK_SET &&
             move.QuadPart >= 0 &&
             (uint64_t)move.QuadPart == st->offset)
        ok = 1;
    else if (origin == STREAM_SEEK_END &&
             move.QuadPart == 0 && st->offset == st->size)
        ok = 1;
    if (!ok)
        return STG_E_INVALIDFUNCTION;
    if (pos)
        pos->QuadPart = st->offset;
    return S_OK;
}
static HRESULT WINAPI rt_vstream_setsize(void *self,
                                         ULARGE_INTEGER n)
{
    (void)self; (void)n;
    return STG_E_ACCESSDENIED;
}
static HRESULT WINAPI rt_vstream_copyto(void *self, void *dst,
                                        ULARGE_INTEGER cb,
                                        ULARGE_INTEGER *read,
                                        ULARGE_INTEGER *written)
{
    (void)self; (void)dst; (void)cb;
    (void)read; (void)written;
    return E_NOTIMPL;
}
static HRESULT WINAPI rt_vstream_commit(void *self, DWORD f)
{
    (void)self; (void)f;
    return S_OK;
}
static HRESULT WINAPI rt_vstream_revert(void *self)
{
    (void)self;
    return E_NOTIMPL;
}
static HRESULT WINAPI rt_vstream_lock(void *self,
                                      ULARGE_INTEGER o,
                                      ULARGE_INTEGER cb,
                                      DWORD type)
{
    (void)self; (void)o; (void)cb; (void)type;
    return E_NOTIMPL;
}
static HRESULT WINAPI rt_vstream_stat(void *self,
                                      STATSTG *stat, DWORD flag)
{
    struct rt_vstream *st = self;
    (void)flag;
    if (!stat)
        return E_POINTER;
    memset(stat, 0, sizeof(*stat));
    stat->type = STGTY_STREAM;
    stat->cbSize.QuadPart = st->size;
    stat->grfMode = STGM_READ;
    return S_OK;
}
static HRESULT WINAPI rt_vstream_clone(void *self, void **out)
{
    (void)self;
    if (out)
        *out = NULL;
    return E_NOTIMPL;
}
struct rt_vstream_vt {
    HRESULT (WINAPI *QueryInterface)(void *, const void *,
                                     void **);
    ULONG (WINAPI *AddRef)(void *);
    ULONG (WINAPI *Release)(void *);
    HRESULT (WINAPI *Read)(void *, void *, ULONG, ULONG *);
    HRESULT (WINAPI *Write)(void *, const void *, ULONG,
                            ULONG *);
    HRESULT (WINAPI *Seek)(void *, LARGE_INTEGER, DWORD,
                           ULARGE_INTEGER *);
    HRESULT (WINAPI *SetSize)(void *, ULARGE_INTEGER);
    HRESULT (WINAPI *CopyTo)(void *, void *, ULARGE_INTEGER,
                             ULARGE_INTEGER *,
                             ULARGE_INTEGER *);
    HRESULT (WINAPI *Commit)(void *, DWORD);
    HRESULT (WINAPI *Revert)(void *);
    HRESULT (WINAPI *LockRegion)(void *, ULARGE_INTEGER,
                                 ULARGE_INTEGER, DWORD);
    HRESULT (WINAPI *UnlockRegion)(void *, ULARGE_INTEGER,
                                   ULARGE_INTEGER, DWORD);
    HRESULT (WINAPI *Stat)(void *, STATSTG *, DWORD);
    HRESULT (WINAPI *Clone)(void *, void **);
};
static const struct rt_vstream_vt rt_vstream_vtbl = {
    rt_vstream_qi, rt_vstream_addref, rt_vstream_release,
    rt_vstream_read, rt_vstream_write, rt_vstream_seek,
    rt_vstream_setsize, rt_vstream_copyto, rt_vstream_commit,
    rt_vstream_revert, rt_vstream_lock, rt_vstream_lock,
    rt_vstream_stat, rt_vstream_clone
};

static ULONG WINAPI rt_venum_addref(void *self)
{
    return (ULONG)InterlockedIncrement(
        &((struct rt_venum *)self)->ref);
}
static ULONG WINAPI rt_venum_release(void *self)
{
    struct rt_venum *e = self;
    LONG ref = InterlockedDecrement(&e->ref);
    if (ref == 0) {
        rt_vobj_release(e->parent);
        HeapFree(GetProcessHeap(), 0, e);
    }
    return (ULONG)ref;
}
static HRESULT WINAPI rt_venum_qi(void *self, const void *iid,
                                  void **out)
{
    if (!out)
        return E_POINTER;
    *out = NULL;
    if (rt_guid_eq(iid, 0) || rt_guid_eq(iid, 0x103)) {
        *out = self;
        rt_venum_addref(self);
        return S_OK;
    }
    return E_NOINTERFACE;
}
static void rt_venum_entry(struct rt_vobj *o, ULONG pos,
                           FORMATETC *fe)
{
    memset(fe, 0, sizeof(*fe));
    fe->dwAspect = DVASPECT_CONTENT;
    fe->lindex = -1;
    if (pos == 0) {
        fe->cfFormat = (CLIPFORMAT)o->cf_desc;
        fe->tymed = TYMED_HGLOBAL;
    } else {
        fe->cfFormat = (CLIPFORMAT)o->cf_contents;
        fe->tymed = TYMED_ISTREAM | TYMED_HGLOBAL;
    }
}
static HRESULT WINAPI rt_venum_next(void *self, ULONG celt,
                                    FORMATETC *rgelt,
                                    ULONG *fetched)
{
    struct rt_venum *e = self;
    ULONG n = 0;
    if (!rgelt)
        return E_POINTER;
    while (n < celt && e->pos < 2) {
        rt_venum_entry(e->parent, e->pos, &rgelt[n]);
        e->pos++;
        n++;
    }
    if (fetched)
        *fetched = n;
    return n == celt ? S_OK : S_FALSE;
}
static HRESULT WINAPI rt_venum_skip(void *self, ULONG celt)
{
    struct rt_venum *e = self;
    if (e->pos + celt > 2) {
        e->pos = 2;
        return S_FALSE;
    }
    e->pos += celt;
    return S_OK;
}
static HRESULT WINAPI rt_venum_reset(void *self)
{
    ((struct rt_venum *)self)->pos = 0;
    return S_OK;
}
static HRESULT WINAPI rt_venum_clone(void *self, void **out)
{
    struct rt_venum *e = self;
    struct rt_venum *copy;
    if (!out)
        return E_POINTER;
    *out = NULL;
    copy = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY,
                     sizeof(*copy));
    if (!copy)
        return E_OUTOFMEMORY;
    copy->lpVtbl = e->lpVtbl;
    copy->ref = 1;
    copy->parent = e->parent;
    copy->pos = e->pos;
    rt_vobj_addref(copy->parent);
    *out = copy;
    return S_OK;
}
struct rt_venum_vt {
    HRESULT (WINAPI *QueryInterface)(void *, const void *,
                                     void **);
    ULONG (WINAPI *AddRef)(void *);
    ULONG (WINAPI *Release)(void *);
    HRESULT (WINAPI *Next)(void *, ULONG, FORMATETC *,
                           ULONG *);
    HRESULT (WINAPI *Skip)(void *, ULONG);
    HRESULT (WINAPI *Reset)(void *);
    HRESULT (WINAPI *Clone)(void *, void **);
};
static const struct rt_venum_vt rt_venum_vtbl = {
    rt_venum_qi, rt_venum_addref, rt_venum_release,
    rt_venum_next, rt_venum_skip, rt_venum_reset,
    rt_venum_clone
};

static HRESULT WINAPI rt_vobj_getdata(void *self,
                                      FORMATETC *fe,
                                      STGMEDIUM *medium)
{
    struct rt_vobj *o = self;
    int is_desc = 0;
    HRESULT hr;
    if (!medium)
        return E_POINTER;
    memset(medium, 0, sizeof(*medium));
    hr = rt_vobj_validate(o, fe, &is_desc);
    if (FAILED(hr))
        return hr;
    if (is_desc) {
        void *locked;
        medium->tymed = TYMED_HGLOBAL;
        medium->hGlobal = GlobalAlloc(GMEM_MOVEABLE,
                                      o->descriptor_len);
        if (!medium->hGlobal)
            return E_OUTOFMEMORY;
        locked = GlobalLock(medium->hGlobal);
        if (!locked) {
            GlobalFree(medium->hGlobal);
            memset(medium, 0, sizeof(*medium));
            return E_FAIL;
        }
        memcpy(locked, o->descriptor, o->descriptor_len);
        GlobalUnlock(medium->hGlobal);
        return S_OK;
    }
    if (fe->tymed & TYMED_ISTREAM) {
        struct rt_vstream *st = HeapAlloc(
            GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof(*st));
        if (!st)
            return E_OUTOFMEMORY;
        st->lpVtbl = (void *)&rt_vstream_vtbl;
        st->ref = 1;
        st->parent = o;
        st->index = (uint32_t)fe->lindex;
        st->size = o->sizes[fe->lindex];
        rt_vobj_addref(o);
        medium->tymed = TYMED_ISTREAM;
        medium->pstm = (IStream *)(void *)st;
        return S_OK;
    }
    /* TYMED_HGLOBAL: pull the whole index exact or
     * fail whole; partial global freed. */
    {
        uint64_t size = o->sizes[fe->lindex], offset = 0;
        void *locked;
        medium->tymed = TYMED_HGLOBAL;
        medium->hGlobal = GlobalAlloc(
            GMEM_MOVEABLE, size ? (SIZE_T)size : 1);
        if (!medium->hGlobal)
            return E_OUTOFMEMORY;
        locked = GlobalLock(medium->hGlobal);
        if (!locked) {
            GlobalFree(medium->hGlobal);
            memset(medium, 0, sizeof(*medium));
            return E_FAIL;
        }
        for (;;) {
            size_t len = 0;
            int eof = 0;
            size_t want = size - offset > 16 * 1024
                ? 16 * 1024 : (size_t)(size - offset);
            int32_t rc;
            if (offset == size)
                want = 16 * 1024; /* EOF pull */
            rc = o->pull(o->pull_ctx, (uint32_t)fe->lindex,
                         offset,
                         (uint8_t *)locked +
                             (offset < size ? offset : 0),
                         want, &len, &eof);
            if (rc != 0 || len > want ||
                offset + len > size || (eof && len != 0)) {
                GlobalUnlock(medium->hGlobal);
                GlobalFree(medium->hGlobal);
                memset(medium, 0, sizeof(*medium));
                return rc == (int32_t)0x00000102u
                    ? E_PENDING : E_FAIL;
            }
            if (eof) {
                if (offset != size) {
                    GlobalUnlock(medium->hGlobal);
                    GlobalFree(medium->hGlobal);
                    memset(medium, 0, sizeof(*medium));
                    return E_FAIL;
                }
                break;
            }
            if (len == 0) {
                GlobalUnlock(medium->hGlobal);
                GlobalFree(medium->hGlobal);
                memset(medium, 0, sizeof(*medium));
                return E_FAIL;
            }
            offset += len;
        }
        GlobalUnlock(medium->hGlobal);
        return S_OK;
    }
}
static HRESULT WINAPI rt_vobj_getdatahere(void *self,
                                          FORMATETC *fe,
                                          STGMEDIUM *medium)
{
    (void)self; (void)fe; (void)medium;
    return E_NOTIMPL;
}
static HRESULT WINAPI rt_vobj_canonical(void *self,
                                        FORMATETC *in,
                                        FORMATETC *out)
{
    (void)self; (void)in;
    if (out)
        out->ptd = NULL;
    return E_NOTIMPL;
}
static HRESULT WINAPI rt_vobj_setdata(void *self,
                                      FORMATETC *fe,
                                      STGMEDIUM *medium,
                                      BOOL release)
{
    (void)self; (void)fe; (void)medium; (void)release;
    return E_NOTIMPL;
}
static HRESULT WINAPI rt_vobj_enum(void *self, DWORD dir,
                                   void **out)
{
    struct rt_vobj *o = self;
    struct rt_venum *e;
    if (!out)
        return E_POINTER;
    *out = NULL;
    if (dir != DATADIR_GET)
        return E_NOTIMPL;
    e = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY,
                  sizeof(*e));
    if (!e)
        return E_OUTOFMEMORY;
    e->lpVtbl = (void *)&rt_venum_vtbl;
    e->ref = 1;
    e->parent = o;
    rt_vobj_addref(o);
    *out = e;
    return S_OK;
}
static HRESULT WINAPI rt_vobj_dadvise(void *self,
                                      FORMATETC *fe, DWORD adv,
                                      void *sink, DWORD *conn)
{
    (void)self; (void)fe; (void)adv; (void)sink;
    if (conn)
        *conn = 0;
    return OLE_E_ADVISENOTSUPPORTED;
}
static HRESULT WINAPI rt_vobj_dunadvise(void *self, DWORD conn)
{
    (void)self; (void)conn;
    return OLE_E_ADVISENOTSUPPORTED;
}
static HRESULT WINAPI rt_vobj_enumdadvise(void *self,
                                          void **out)
{
    (void)self;
    if (out)
        *out = NULL;
    return OLE_E_ADVISENOTSUPPORTED;
}
struct rt_vobj_vt {
    HRESULT (WINAPI *QueryInterface)(void *, const void *,
                                     void **);
    ULONG (WINAPI *AddRef)(void *);
    ULONG (WINAPI *Release)(void *);
    HRESULT (WINAPI *GetData)(void *, FORMATETC *,
                              STGMEDIUM *);
    HRESULT (WINAPI *GetDataHere)(void *, FORMATETC *,
                                  STGMEDIUM *);
    HRESULT (WINAPI *QueryGetData)(void *, FORMATETC *);
    HRESULT (WINAPI *GetCanonicalFormatEtc)(void *,
                                            FORMATETC *,
                                            FORMATETC *);
    HRESULT (WINAPI *SetData)(void *, FORMATETC *,
                              STGMEDIUM *, BOOL);
    HRESULT (WINAPI *EnumFormatEtc)(void *, DWORD, void **);
    HRESULT (WINAPI *DAdvise)(void *, FORMATETC *, DWORD,
                              void *, DWORD *);
    HRESULT (WINAPI *DUnadvise)(void *, DWORD);
    HRESULT (WINAPI *EnumDAdvise)(void *, void **);
};
static const struct rt_vobj_vt rt_vobj_vtbl = {
    rt_vobj_qi, rt_vobj_addref, rt_vobj_release,
    rt_vobj_getdata, rt_vobj_getdatahere, rt_vobj_query,
    rt_vobj_canonical, rt_vobj_setdata, rt_vobj_enum,
    rt_vobj_dadvise, rt_vobj_dunadvise, rt_vobj_enumdadvise
};

static uint32_t rt_u32le(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static int win_write_virtual(void *ctx,
                             const uint8_t *descriptor,
                             size_t descriptor_len,
                             clip_pull_fn pull, void *pull_ctx,
                             uint32_t *seq_out)
{
    struct clip_source_win *w = ctx;
    struct rt_vobj *o;
    uint32_t count, i;
    HRESULT hr;
    *seq_out = 0;
    if (!w || !w->hwnd || !w->ole_inited || !descriptor ||
        !pull || descriptor_len < 4)
        return CLIP_WRITE_REFUSED;
    count = rt_u32le(descriptor);
    if (count == 0 || count > 64 ||
        descriptor_len != 4 + (size_t)count * 592)
        return CLIP_WRITE_REFUSED;
    o = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY,
                  sizeof(*o));
    if (!o)
        return CLIP_WRITE_REFUSED;
    o->lpVtbl = (void *)&rt_vobj_vtbl;
    o->ref = 1;
    o->cf_desc = win_cf_descriptor();
    o->cf_contents = win_cf_contents();
    o->descriptor = HeapAlloc(GetProcessHeap(), 0,
                              descriptor_len);
    if (!o->cf_desc || !o->cf_contents || !o->descriptor) {
        rt_vobj_release(o);
        return CLIP_WRITE_REFUSED;
    }
    memcpy(o->descriptor, descriptor, descriptor_len);
    o->descriptor_len = descriptor_len;
    o->count = count;
    o->pull = pull;
    o->pull_ctx = pull_ctx;
    for (i = 0; i < count; i++) {
        const uint8_t *d = descriptor + 4 + (size_t)i * 592;
        if (!(rt_u32le(d) & 0x40)) {
            /* Declared size required exact (Stat/HGLOBAL). */
            rt_vobj_release(o);
            return CLIP_WRITE_REFUSED;
        }
        o->sizes[i] =
            ((uint64_t)rt_u32le(d + 64) << 32) |
            rt_u32le(d + 68);
    }
    hr = OleSetClipboard((IDataObject *)(void *)o);
    if (FAILED(hr)) {
        rt_vobj_release(o);
        return CLIP_WRITE_REFUSED;
    }
    *seq_out = (uint32_t)GetClipboardSequenceNumber();
    rt_vobj_release(o); /* system holds its own ref */
    return CLIP_WRITE_OK;
}

const struct clip_source_ops clip_source_win_ops = {
    win_start, win_stop, win_pump_dirty, win_sequence,
    win_examine, win_read_text, win_read_hdrop,
    win_write_formats, win_examine_virtual,
    win_read_descriptor, win_read_virtual_chunk,
    win_write_virtual
};
