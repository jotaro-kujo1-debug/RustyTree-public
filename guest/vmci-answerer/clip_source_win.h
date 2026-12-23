/* clip_source_win.h — Windows ops for the real guest
 * clipboard change source (clip_source.h).
 *
 * Relevance, plain: Windows apps running native-like on
 * Linux under one root/session/shell/profile need one
 * clipboard truth, so the guest agent watches the real
 * Windows clipboard (message-only format-listener window
 * + sequence-number poll) and reports changes through
 * svc85 instead of a fake source.
 *
 * Membrane exact: real Win32 calls, wired into
 * main_win.c behind the RT_CLIP_LISTEN opt-in, but never
 * run in a guest or on a PC/VM yet; established=false
 * always, no Wayland/X11 clipboard touched. CF_HDROP
 * examined/read as raw DROPFILES bytes; core converts. Thread affinity: start/poll/render/stop on
 * the one accept-loop thread that created the window. */
#ifndef CLIP_SOURCE_WIN_H
#define CLIP_SOURCE_WIN_H

#include "clip_source.h"

struct clip_source_win {
    void *hwnd; /* HWND, kept opaque for portable includers */
    int dirty;  /* WM_CLIPBOARDUPDATE seen since last pump */
    int registered;
    /* Cached FileContents stream for sequential chunk
     * reads (IStream + its STGMEDIUM, opaque bytes):
     * reopened whenever index/sequence/offset does not
     * continue the cached stream exact. */
    uint8_t vmedium[32];
    int vmedium_valid;
    uint32_t vindex;
    uint64_t voffset;
    uint32_t vseq;
    int ole_inited;
};

void clip_source_win_init(struct clip_source_win *w);

/* Ops vtable over struct clip_source_win. */
extern const struct clip_source_ops clip_source_win_ops;

#endif
