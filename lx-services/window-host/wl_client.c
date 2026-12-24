/* wl_client: real Wayland client loop, glue shape for window-host.
 *
 * Binds wl_compositor, wl_shm, xdg_wm_base, wl_seat (and
 * zxdg_decoration_manager_v1 when offered), creates one
 * xdg_toplevel titled RustyTree / app_id rustytree, acks configure,
 * attaches a wl_shm ARGB8888 frame (black, Luna Olive bar -- the
 * shell colors, never white), frame-callback paced, and prints
 * pointer/keyboard/close/configure events in plain words. This is
 * the loop FakeCompositor stands in for in window_host.py; the
 * registry ops map 1:1 onto these calls. Pattern credited to
 * donors/code/nekont/ntview-wl.c (NekoNT, GPL-3.0, shape only);
 * this client code is written fresh.
 *
 * Frame mode (opt-in, 2026-12-24): RT_FRAME_PIXEL_FILE=<path>
 * consumes the bridge presenter pixel file in-process
 * (header+raw, revalidated exact like dwm_top: binding=bound,
 * established=false, exact length, FNV checksum, nonzero;
 * torn/drift/unbound/stale refused whole, last good frame
 * kept, never fake/zero pixels), repaints the wl_shm surface
 * on seq change only, and real wl_pointer button/motion-held
 * events append frame-pointer records to
 * RT_FRAME_POINTER_FILE (bridge grammar exact) for the
 * painted hwnd. RT_FRAME_RELOAD_INTERVAL_MS bounds the poll
 * (default 100). RT_FRAME_POINTER_TEST=x,y is a labelled
 * scripted test hook (scripted=1 real=0, Weston headless has
 * no wl_seat; real pointer proof is PC/KDE). Unset env =
 * demo behavior unchanged. Membrane, established=false.
 *
 * Headless honest: no $WAYLAND_DISPLAY -> plain line, exit 2.
 * Missing required global -> plain line naming it, exit 3.
 * Usage: wl_client [--once] [timeout_ms]
 *   --once: roundtrip, present one frame, exit 0.
 *   default: dispatch loop until close event or timeout (5s).
 * Build: bash build.sh  (wayland-scanner xdg-shell + decoration)
 */
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include "xdg-shell-client-protocol.h"
#include "xdg-decoration-client-protocol.h"

struct client {
    struct wl_display *display;
    struct wl_compositor *compositor;
    struct wl_shm *shm;
    struct xdg_wm_base *wm_base;
    struct wl_seat *seat;
    struct zxdg_decoration_manager_v1 *deco_mgr;
    struct wl_surface *surface;
    struct xdg_surface *xdg_surface;
    struct xdg_toplevel *toplevel;
    struct zxdg_toplevel_decoration_v1 *deco;
    struct wl_pointer *pointer;
    struct wl_keyboard *keyboard;
    int width, height;
    int configured, closed, frames;
    /* frame mode state */
    int frame_mode, poll_ms;
    const char *pixel_path, *pointer_path;
    unsigned long long f_hwnd, f_rail, f_seq;
    int f_x, f_y, f_w, f_h, f_format, f_dirty, have_frame;
    long f_nonzero;
    unsigned f_checksum;
    char f_source[16];
    unsigned char *f_pixels;
    int f_checks, f_commits, f_refused, f_unchanged;
    int sig_have, sig_missing;
    ino_t sig_ino; off_t sig_size;
    long sig_msec, sig_mnsec;
    int ptr_inside, ptr_held, ptr_x, ptr_y;
    int ptr_records, ptr_refused;
    unsigned long long next_input_seq;
    int hook_have, hook_done, hook_x, hook_y;
};

static void die_plain(const char *what) {
    printf("window-host: %s\n", what);
}

/* ---- xdg_wm_base: ping must be ponged or compositor kills us ---- */
static void wm_ping(void *d, struct xdg_wm_base *b, uint32_t serial) {
    (void)d;
    xdg_wm_base_pong(b, serial);
}
static const struct xdg_wm_base_listener wm_listener = { wm_ping };

/* ---- shm frame: black with Luna Olive bar, frame-paced ---- */
static struct wl_buffer *make_frame(struct client *c) {
    int stride = c->width * 4;
    int size = stride * c->height;
    int fd = memfd_create("rustytree-frame", MFD_CLOEXEC);
    if (fd < 0) return NULL;
    if (ftruncate(fd, size) < 0) { close(fd); return NULL; }
    uint32_t *px = mmap(NULL, size, PROT_READ | PROT_WRITE,
                        MAP_SHARED, fd, 0);
    if (px == MAP_FAILED) { close(fd); return NULL; }
    for (int y = 0; y < c->height; y++)
        for (int x = 0; x < c->width; x++)
            /* ARGB8888: olive bar bottom 40px, black elsewhere */
            px[y * c->width + x] =
                (y >= c->height - 40) ? 0xff6b8e23u : 0xff000000u;
    struct wl_shm_pool *pool = wl_shm_create_pool(c->shm, fd, size);
    struct wl_buffer *buf = wl_shm_pool_create_buffer(
        pool, 0, c->width, c->height, stride, WL_SHM_FORMAT_ARGB8888);
    wl_shm_pool_destroy(pool);
    munmap(px, size);
    close(fd);
    return buf;
}

static void frame_done(void *d, struct wl_callback *cb, uint32_t t);
static const struct wl_callback_listener frame_listener = { frame_done };


/* ---- frame mode: bridge pixel file -> wl_shm surface ---- */
#define FRAME_PIXEL_MAX 61440 /* vmci-seat FRAME_MAX_PIXEL_BYTES */
struct loaded_frame {
    unsigned long long hwnd, rail, seq;
    int x, y, w, h, format;
    long nonzero, bytes;
    unsigned checksum;
    char source[16];
    unsigned char *pixels;
};

/* Mirror dwm_top load_frame_pixels validation exact. Returns
 * NULL on valid (pixels malloc'd), else refusal reason. */
static const char *load_pixel_file(const char *path,
                                   struct loaded_frame *o) {
    static unsigned char buf[FRAME_PIXEL_MAX + 1024];
    memset(o, 0, sizeof *o);
    FILE *f = fopen(path, "rb");
    if (!f) return "missing-pixel-file";
    size_t used = fread(buf, 1, sizeof buf, f);
    int extra = fgetc(f);
    fclose(f);
    if (extra != EOF) return "torn-pixel-file";
    unsigned char *nl = memchr(buf, '\n', used < 512 ? used : 512);
    if (!nl) return "malformed-pixel-file";
    *nl = 0;
    if (strstr((char *)buf, "binding=unbound"))
        return "unbound-pixel-file";
    char sumhex[16] = "";
    int consumed = 0;
    if (sscanf((char *)buf,
               "rt-frame-pixels hwnd=%llu rail=%llu "
               "seq=%llu geometry=%d,%d %dx%d format=%d "
               "nonzero=%ld checksum=%8[0-9a-f] "
               "pixel-bytes=%ld binding=bound source=%15s "
               "established=false%n",
               &o->hwnd, &o->rail, &o->seq, &o->x, &o->y,
               &o->w, &o->h, &o->format, &o->nonzero, sumhex,
               &o->bytes, o->source, &consumed) != 12 ||
        consumed != (int)strlen((char *)buf) ||
        strlen(sumhex) != 8 ||
        (strcmp(o->source, "seat") != 0 &&
         strcmp(o->source, "env-fallback") != 0) ||
        o->hwnd < 1 || o->rail < 1 || o->seq < 1 ||
        o->x < -1024 || o->x > 1024 ||
        o->y < -1024 || o->y > 1024 ||
        o->w < 1 || o->w > 1024 || o->h < 1 || o->h > 1024 ||
        (o->format != 1 && o->format != 2) ||
        o->bytes != (long)o->w * o->h * 4 ||
        o->bytes > FRAME_PIXEL_MAX || o->nonzero < 0 ||
        o->nonzero > (long)o->w * o->h)
        return "malformed-pixel-file";
    o->checksum = (unsigned)strtoul(sumhex, NULL, 16);
    size_t hdr = (size_t)(nl - buf) + 1;
    if (used != hdr + (size_t)o->bytes)
        return "torn-pixel-file";
    unsigned h = 0x811c9dc5u;
    long nonzero = 0;
    for (long i = 0; i < o->bytes; i++) {
        h ^= buf[hdr + i];
        h *= 0x01000193u;
    }
    for (long i = 0; i < o->bytes; i += 4)
        if (buf[hdr + i] || buf[hdr + i + 1] || buf[hdr + i + 2])
            nonzero++;
    if (h != o->checksum || nonzero != o->nonzero)
        return "pixel-drift";
    o->pixels = malloc((size_t)o->bytes);
    if (!o->pixels) return "malformed-pixel-file";
    memcpy(o->pixels, buf + hdr, (size_t)o->bytes);
    return NULL;
}

/* Converted ARGB8888 value (A<<24|R<<16|G<<8|B) at pixel i:
 * format 1 BGRA8 bytes B,G,R,A; format 2 RGBA8 bytes R,G,B,A. */
static unsigned frame_argb(struct client *c, long i) {
    const unsigned char *q = c->f_pixels + i * 4;
    if (c->f_format == 1)
        return ((unsigned)q[3] << 24) | ((unsigned)q[2] << 16) |
               ((unsigned)q[1] << 8) | q[0];
    return ((unsigned)q[3] << 24) | ((unsigned)q[0] << 16) |
           ((unsigned)q[1] << 8) | q[2];
}

/* Append one frame-pointer record (bridge grammar exact:
 * kind 1 move code0 flags0; kind 2 button code 0..2 flags
 * 1 down / 2 up). No painted frame / outside / no pointer
 * file records nothing and counts refused exact. */
static void record_pointer(struct client *c, const char *source,
                           int kind, int x, int y,
                           int code, int flags) {
    const char *reason = NULL;
    if (!c->have_frame) reason = "no-frame";
    else if (!c->pointer_path) reason = "no-pointer-file";
    else if (x < 0 || x >= c->f_w || y < 0 || y >= c->f_h)
        reason = "outside-surface";
    if (reason) {
        c->ptr_refused++;
        printf("window-host: frame-pointer refused source=%s "
               "reason=%s records=%d pointer-refused=%d "
               "established=false\n", source, reason,
               c->ptr_records, c->ptr_refused);
        return;
    }
    if (c->next_input_seq < c->f_seq)
        c->next_input_seq = c->f_seq;
    unsigned long long seq = c->next_input_seq;
    FILE *f = fopen(c->pointer_path, "a");
    if (!f || fprintf(f, "frame-pointer hwnd=%llu seq=%llu "
                      "kind=%d x=%d y=%d code=%d flags=%d "
                      "established=false\n", c->f_hwnd, seq,
                      kind, x, y, code, flags) < 0 ||
        fclose(f) != 0) {
        if (f) fclose(f);
        c->ptr_refused++;
        printf("window-host: frame-pointer refused source=%s "
               "reason=pointer-file-unwritable records=%d "
               "pointer-refused=%d established=false\n",
               source, c->ptr_records, c->ptr_refused);
        return;
    }
    c->next_input_seq = seq + 1;
    c->ptr_records++;
    printf("window-host: frame-pointer recorded source=%s "
           "hwnd=%llu seq=%llu frame-seq=%llu kind=%d x=%d y=%d "
           "code=%d flags=%d records=%d established=false\n",
           source, c->f_hwnd, seq, c->f_seq, kind, x, y,
           code, flags, c->ptr_records);
}

static void present_frame(struct client *c) {
    int stride = c->f_w * 4, size = stride * c->f_h;
    int fd = memfd_create("rustytree-frame", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, size) < 0) {
        if (fd >= 0) close(fd);
        die_plain("shm frame failed");
        return;
    }
    uint32_t *px = mmap(NULL, size, PROT_READ | PROT_WRITE,
                        MAP_SHARED, fd, 0);
    if (px == MAP_FAILED) { close(fd); die_plain("shm frame failed"); return; }
    for (long i = 0; i < (long)c->f_w * c->f_h; i++)
        px[i] = frame_argb(c, i);
    struct wl_shm_pool *pool = wl_shm_create_pool(c->shm, fd, size);
    struct wl_buffer *buf = wl_shm_pool_create_buffer(
        pool, 0, c->f_w, c->f_h, stride, WL_SHM_FORMAT_ARGB8888);
    wl_shm_pool_destroy(pool);
    munmap(px, size);
    close(fd);
    c->width = c->f_w;
    c->height = c->f_h;
    wl_surface_attach(c->surface, buf, 0, 0);
    wl_surface_damage_buffer(c->surface, 0, 0, c->f_w, c->f_h);
    struct wl_callback *cb = wl_surface_frame(c->surface);
    wl_callback_add_listener(cb, &frame_listener, c);
    wl_surface_commit(c->surface);
    wl_buffer_destroy(buf);
    c->frames++;
    c->f_commits++;
    c->f_dirty = 0;
    long n = (long)c->f_w * c->f_h;
    printf("window-host: frame-pixels committed seq=%llu "
           "hwnd=%llu rail=%llu geometry=%d,%d %dx%d format=%d "
           "nonzero=%ld checksum=%08x commits=%d refused=%d "
           "unchanged=%d px00=%08x pxcenter=%08x pxlast=%08x "
           "binding=bound source=%s established=false\n",
           c->f_seq, c->f_hwnd, c->f_rail, c->f_x, c->f_y,
           c->f_w, c->f_h, c->f_format, c->f_nonzero,
           c->f_checksum, c->f_commits, c->f_refused,
           c->f_unchanged, frame_argb(c, 0),
           frame_argb(c, n / 2), frame_argb(c, n - 1),
           c->f_source);
    if (c->hook_have && !c->hook_done) {
        c->hook_done = 1;
        printf("window-host: pointer-test-hook scripted=1 "
               "real=0 x=%d y=%d established=false\n",
               c->hook_x, c->hook_y);
        record_pointer(c, "test-hook", 2, c->hook_x, c->hook_y,
                       0, 1);
    }
}

/* Poll the pixel file once per distinct file state (inode/
 * size/mtime): unchanged state is not rechecked, unchanged
 * seq+checksum does not recommit, refused keeps last good. */
static void check_pixel_file(struct client *c) {
    struct stat st;
    if (stat(c->pixel_path, &st) != 0) {
        if (c->sig_have && c->sig_missing) return;
        c->sig_have = 1; c->sig_missing = 1;
        c->f_checks++; c->f_refused++;
        printf("window-host: frame-pixels refused "
               "reason=missing-pixel-file seq=0 commits=%d "
               "refused=%d unchanged=%d last-seq=%llu "
               "established=false\n", c->f_commits, c->f_refused,
               c->f_unchanged, c->have_frame ? c->f_seq : 0);
        return;
    }
    if (c->sig_have && !c->sig_missing &&
        c->sig_ino == st.st_ino && c->sig_size == st.st_size &&
        c->sig_msec == (long)st.st_mtim.tv_sec &&
        c->sig_mnsec == st.st_mtim.tv_nsec)
        return;
    c->sig_have = 1; c->sig_missing = 0;
    c->sig_ino = st.st_ino; c->sig_size = st.st_size;
    c->sig_msec = (long)st.st_mtim.tv_sec;
    c->sig_mnsec = st.st_mtim.tv_nsec;
    c->f_checks++;
    struct loaded_frame o;
    const char *reason = load_pixel_file(c->pixel_path, &o);
    if (!reason && c->have_frame && o.hwnd != c->f_hwnd)
        reason = "hwnd-mismatch";
    if (!reason && c->have_frame && o.seq < c->f_seq)
        reason = "stale-seq";
    if (!reason && c->have_frame && o.seq == c->f_seq &&
        o.checksum != c->f_checksum)
        reason = "pixel-drift";
    if (reason) {
        free(o.pixels);
        c->f_refused++;
        printf("window-host: frame-pixels refused reason=%s "
               "seq=%llu commits=%d refused=%d unchanged=%d "
               "last-seq=%llu established=false\n", reason,
               o.seq, c->f_commits, c->f_refused, c->f_unchanged,
               c->have_frame ? c->f_seq : 0);
        return;
    }
    if (c->have_frame && o.seq == c->f_seq) {
        free(o.pixels);
        c->f_unchanged++;
        printf("window-host: frame-pixels unchanged seq=%llu "
               "hwnd=%llu commits=%d refused=%d unchanged=%d "
               "established=false\n", o.seq, o.hwnd,
               c->f_commits, c->f_refused, c->f_unchanged);
        return;
    }
    free(c->f_pixels);
    c->f_hwnd = o.hwnd; c->f_rail = o.rail; c->f_seq = o.seq;
    c->f_x = o.x; c->f_y = o.y; c->f_w = o.w; c->f_h = o.h;
    c->f_format = o.format; c->f_nonzero = o.nonzero;
    c->f_checksum = o.checksum;
    strcpy(c->f_source, o.source);
    c->f_pixels = o.pixels;
    c->have_frame = 1;
    c->f_dirty = 1;
    if (c->configured) present_frame(c);
}

static void present(struct client *c) {
    if (c->frame_mode) {
        check_pixel_file(c);
        if (c->f_dirty && c->configured) present_frame(c);
        return;
    }
    struct wl_buffer *buf = make_frame(c);
    if (!buf) { die_plain("shm frame failed"); return; }
    wl_surface_attach(c->surface, buf, 0, 0);
    wl_surface_damage_buffer(c->surface, 0, 0, c->width, c->height);
    struct wl_callback *cb = wl_surface_frame(c->surface);
    wl_callback_add_listener(cb, &frame_listener, c);
    wl_surface_commit(c->surface);
    wl_buffer_destroy(buf); /* compositor keeps its own ref via pool */
    c->frames++;
    printf("window-host: frame %d committed %dx%d black+olive\n",
           c->frames, c->width, c->height);
}

static void frame_done(void *d, struct wl_callback *cb, uint32_t t) {
    (void)t;
    wl_callback_destroy(cb);
    struct client *c = d;
    if (c->frame_mode) return; /* repaint only on seq change */
    if (!c->closed) present(c); /* pace: one commit per refresh */
}

/* ---- xdg_surface / toplevel ---- */
static void xs_configure(void *d, struct xdg_surface *s, uint32_t serial) {
    struct client *c = d;
    xdg_surface_ack_configure(s, serial);
    c->configured = 1;
    printf("window-host: configure acked serial=%u size=%dx%d\n",
           serial, c->width, c->height);
    present(c);
}
static const struct xdg_surface_listener xs_listener = { xs_configure };

static void tl_configure(void *d, struct xdg_toplevel *t,
                         int32_t w, int32_t h, struct wl_array *states) {
    (void)t; (void)states;
    struct client *c = d;
    if (!c->frame_mode) {
        if (w > 0) c->width = w;
        if (h > 0) c->height = h;
    } /* frame mode: surface sized to frame geometry */
    printf("window-host: toplevel configure %dx%d (guest WM_SIZE)\n",
           c->width, c->height);
}
static void tl_close(void *d, struct xdg_toplevel *t) {
    (void)t;
    struct client *c = d;
    c->closed = 1;
    printf("window-host: host close -> WM_CLOSE to guest\n");
}
static void tl_bounds(void *d, struct xdg_toplevel *t,
                      int32_t w, int32_t h) {
    (void)d; (void)t; (void)w; (void)h;
}
static void tl_caps(void *d, struct xdg_toplevel *t,
                    struct wl_array *caps) {
    (void)d; (void)t; (void)caps;
}
static const struct xdg_toplevel_listener tl_listener = {
    tl_configure, tl_close, tl_bounds, tl_caps
};

/* ---- seat: pointer + keyboard, plain event words ---- */
static void ptr_enter(void *d, struct wl_pointer *p, uint32_t s,
                      struct wl_surface *sf, wl_fixed_t x, wl_fixed_t y) {
    (void)p; (void)s; (void)sf;
    struct client *c = d;
    c->ptr_inside = 1;
    c->ptr_x = wl_fixed_to_int(x);
    c->ptr_y = wl_fixed_to_int(y);
    printf("window-host: pointer enter %d,%d\n",
           wl_fixed_to_int(x), wl_fixed_to_int(y));
}
static void ptr_leave(void *d, struct wl_pointer *p, uint32_t s,
                      struct wl_surface *sf) {
    (void)p; (void)s; (void)sf;
    struct client *c = d;
    c->ptr_inside = 0;
    c->ptr_held = 0;
    printf("window-host: pointer leave\n");
}
static void ptr_motion(void *d, struct wl_pointer *p, uint32_t t,
                       wl_fixed_t x, wl_fixed_t y) {
    (void)p; (void)t;
    struct client *c = d;
    c->ptr_x = wl_fixed_to_int(x);
    c->ptr_y = wl_fixed_to_int(y);
    if (c->frame_mode && c->ptr_held)
        record_pointer(c, "real", 1, c->ptr_x, c->ptr_y, 0, 0);
    printf("window-host: pointer motion %d,%d (WM_MOUSEMOVE)\n",
           wl_fixed_to_int(x), wl_fixed_to_int(y));
}
static void ptr_button(void *d, struct wl_pointer *p, uint32_t s,
                       uint32_t t, uint32_t btn, uint32_t state) {
    (void)p; (void)s; (void)t;
    struct client *c = d;
    printf("window-host: pointer button 0x%x %s\n", btn,
           state ? "down" : "up");
    if (c->frame_mode) {
        /* BTN_LEFT/RIGHT/MIDDLE -> code 0/1/2, flags 1/2 */
        int code = btn == 0x110 ? 0 : btn == 0x111 ? 1 :
                   btn == 0x112 ? 2 : -1;
        c->ptr_held = state ? 1 : 0;
        if (code < 0 || !c->ptr_inside) {
            c->ptr_refused++;
            printf("window-host: frame-pointer refused "
                   "source=real reason=%s records=%d "
                   "pointer-refused=%d established=false\n",
                   code < 0 ? "bad-button" : "outside-surface",
                   c->ptr_records, c->ptr_refused);
        } else
            record_pointer(c, "real", 2, c->ptr_x, c->ptr_y,
                           code, state ? 1 : 2);
    }
}
static void ptr_axis(void *d, struct wl_pointer *p, uint32_t t,
                     uint32_t axis, wl_fixed_t v) {
    (void)d; (void)p; (void)t;
    printf("window-host: pointer axis %u %d (WM_MOUSEWHEEL)\n",
           axis, wl_fixed_to_int(v));
}
static void ptr_frame(void *d, struct wl_pointer *p) { (void)d; (void)p; }
static void ptr_axis_source(void *d, struct wl_pointer *p, uint32_t s) {
    (void)d; (void)p; (void)s;
}
static void ptr_axis_stop(void *d, struct wl_pointer *p, uint32_t t,
                          uint32_t a) { (void)d; (void)p; (void)t; (void)a; }
static void ptr_axis_discrete(void *d, struct wl_pointer *p,
                              uint32_t a, int32_t v) {
    (void)d; (void)p; (void)a; (void)v;
}
static void ptr_axis_value120(void *d, struct wl_pointer *p,
                              uint32_t a, int32_t v) {
    (void)d; (void)p; (void)a; (void)v;
}
static void ptr_axis_rel_dir(void *d, struct wl_pointer *p,
                             uint32_t a, uint32_t dir) {
    (void)d; (void)p; (void)a; (void)dir;
}
static const struct wl_pointer_listener ptr_listener = {
    ptr_enter, ptr_leave, ptr_motion, ptr_button, ptr_axis,
    ptr_frame, ptr_axis_source, ptr_axis_stop, ptr_axis_discrete,
    ptr_axis_value120, ptr_axis_rel_dir
};

static void kbd_keymap(void *d, struct wl_keyboard *k, uint32_t fmt,
                       int32_t fd, uint32_t size) {
    (void)d; (void)k; (void)fmt; (void)size;
    if (fd >= 0) close(fd);
}
static void kbd_enter(void *d, struct wl_keyboard *k, uint32_t s,
                      struct wl_surface *sf, struct wl_array *keys) {
    (void)d; (void)k; (void)s; (void)sf; (void)keys;
    printf("window-host: keyboard enter (WM_SETFOCUS)\n");
}
static void kbd_leave(void *d, struct wl_keyboard *k, uint32_t s,
                      struct wl_surface *sf) {
    (void)d; (void)k; (void)s; (void)sf;
    printf("window-host: keyboard leave (WM_KILLFOCUS)\n");
}
static void kbd_key(void *d, struct wl_keyboard *k, uint32_t s,
                    uint32_t t, uint32_t key, uint32_t state) {
    (void)d; (void)k; (void)s; (void)t;
    printf("window-host: key %u %s\n", key, state ? "down" : "up");
}
static void kbd_mods(void *d, struct wl_keyboard *k, uint32_t s,
                     uint32_t dep, uint32_t lat, uint32_t lock,
                     uint32_t grp) {
    (void)d; (void)k; (void)s; (void)dep; (void)lat; (void)lock;
    (void)grp;
}
static void kbd_repeat(void *d, struct wl_keyboard *k, int32_t rate,
                       int32_t delay) {
    (void)d; (void)k; (void)rate; (void)delay;
}
static const struct wl_keyboard_listener kbd_listener = {
    kbd_keymap, kbd_enter, kbd_leave, kbd_key, kbd_mods, kbd_repeat
};

static void seat_caps(void *d, struct wl_seat *seat, uint32_t caps) {
    struct client *c = d;
    if ((caps & WL_SEAT_CAPABILITY_POINTER) && !c->pointer) {
        c->pointer = wl_seat_get_pointer(seat);
        wl_pointer_add_listener(c->pointer, &ptr_listener, c);
        printf("window-host: seat pointer bound\n");
    }
    if ((caps & WL_SEAT_CAPABILITY_KEYBOARD) && !c->keyboard) {
        c->keyboard = wl_seat_get_keyboard(seat);
        wl_keyboard_add_listener(c->keyboard, &kbd_listener, c);
        printf("window-host: seat keyboard bound\n");
    }
}
static void seat_name(void *d, struct wl_seat *seat, const char *name) {
    (void)d; (void)seat;
    printf("window-host: seat name %s\n", name);
}
static const struct wl_seat_listener seat_listener = {
    seat_caps, seat_name
};

/* ---- registry: bind exactly the globals the registry needs ---- */
static void reg_global(void *d, struct wl_registry *r, uint32_t id,
                       const char *iface, uint32_t ver) {
    struct client *c = d;
    if (!strcmp(iface, wl_compositor_interface.name))
        c->compositor = wl_registry_bind(
            r, id, &wl_compositor_interface, ver < 4 ? ver : 4);
    else if (!strcmp(iface, wl_shm_interface.name))
        c->shm = wl_registry_bind(r, id, &wl_shm_interface, 1);
    else if (!strcmp(iface, xdg_wm_base_interface.name)) {
        c->wm_base = wl_registry_bind(
            r, id, &xdg_wm_base_interface, ver < 2 ? ver : 2);
        xdg_wm_base_add_listener(c->wm_base, &wm_listener, c);
    } else if (!strcmp(iface, wl_seat_interface.name)) {
        c->seat = wl_registry_bind(
            r, id, &wl_seat_interface, ver < 5 ? ver : 5);
        wl_seat_add_listener(c->seat, &seat_listener, c);
    } else if (!strcmp(iface,
                       zxdg_decoration_manager_v1_interface.name))
        c->deco_mgr = wl_registry_bind(
            r, id, &zxdg_decoration_manager_v1_interface, 1);
    else
        return;
    printf("window-host: bound %s v%u\n", iface, ver);
}
static void reg_remove(void *d, struct wl_registry *r, uint32_t id) {
    (void)d; (void)r; (void)id;
}
static const struct wl_registry_listener reg_listener = {
    reg_global, reg_remove
};

int main(int argc, char **argv) {
    int once = 0, timeout_ms = 5000;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--once")) once = 1;
        else timeout_ms = atoi(argv[i]);
    }
    setvbuf(stdout, NULL, _IOLBF, 0);
    struct client c = { .width = 640, .height = 480,
                        .poll_ms = 100 };
    c.pixel_path = getenv("RT_FRAME_PIXEL_FILE");
    c.pointer_path = getenv("RT_FRAME_POINTER_FILE");
    const char *einterval = getenv("RT_FRAME_RELOAD_INTERVAL_MS");
    const char *ehook = getenv("RT_FRAME_POINTER_TEST");
    if (c.pixel_path && *c.pixel_path) c.frame_mode = 1;
    if ((c.pointer_path && !c.frame_mode) ||
        (einterval && !c.frame_mode) || (ehook && !c.frame_mode)) {
        die_plain("RT_FRAME_POINTER_FILE/RELOAD_INTERVAL_MS/"
                  "POINTER_TEST without RT_FRAME_PIXEL_FILE; "
                  "refusing");
        return 1;
    }
    if (einterval) {
        char *end = NULL;
        long v = strtol(einterval, &end, 10);
        if (!end || *end || v < 10 || v > 5000) {
            die_plain("RT_FRAME_RELOAD_INTERVAL_MS bad "
                      "(want 10-5000); refusing");
            return 1;
        }
        c.poll_ms = (int)v;
    }
    if (ehook) {
        int consumed = 0;
        if (!c.pointer_path ||
            sscanf(ehook, "%d,%d%n", &c.hook_x, &c.hook_y,
                   &consumed) != 2 ||
            consumed != (int)strlen(ehook)) {
            die_plain("RT_FRAME_POINTER_TEST bad (want x,y and "
                      "RT_FRAME_POINTER_FILE); refusing");
            return 1;
        }
        c.hook_have = 1;
    }
    if (c.frame_mode)
        printf("window-host: frame mode pixel-file=%s "
               "pointer-file=%s poll-ms=%d established=false\n",
               c.pixel_path,
               c.pointer_path ? c.pointer_path : "none",
               c.poll_ms);
    c.display = wl_display_connect(NULL);
    if (!c.display) {
        die_plain("no wayland display (headless): client loop "
                  "compile-checked, compositor proof pending PC");
        return 2;
    }
    struct wl_registry *reg = wl_display_get_registry(c.display);
    wl_registry_add_listener(reg, &reg_listener, &c);
    wl_display_roundtrip(c.display);
    if (!c.compositor || !c.shm || !c.wm_base) {
        printf("window-host: missing global compositor=%d shm=%d "
               "xdg_wm_base=%d seat=%d\n", !!c.compositor, !!c.shm,
               !!c.wm_base, !!c.seat);
        return 3;
    }
    if (!c.seat) /* headless compositor: draw-only, named plainly */
        printf("window-host: no wl_seat (headless): input pending PC\n");
    c.surface = wl_compositor_create_surface(c.compositor);
    c.xdg_surface = xdg_wm_base_get_xdg_surface(c.wm_base, c.surface);
    xdg_surface_add_listener(c.xdg_surface, &xs_listener, &c);
    c.toplevel = xdg_surface_get_toplevel(c.xdg_surface);
    xdg_toplevel_add_listener(c.toplevel, &tl_listener, &c);
    xdg_toplevel_set_title(c.toplevel, "RustyTree");
    xdg_toplevel_set_app_id(c.toplevel, "rustytree");
    if (c.deco_mgr) {
        c.deco = zxdg_decoration_manager_v1_get_toplevel_decoration(
            c.deco_mgr, c.toplevel);
        zxdg_toplevel_decoration_v1_set_mode(
            c.deco, ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE);
        printf("window-host: server-side decoration set\n");
    }
    wl_surface_commit(c.surface); /* first commit: configure follows */

    if (once) {
        wl_display_roundtrip(c.display);
        if (c.frame_mode) {
            check_pixel_file(&c);
            if (c.f_dirty && c.configured) present_frame(&c);
            wl_display_roundtrip(c.display);
        }
        printf("window-host: once roundtrip configured=%d frames=%d\n",
               c.configured, c.frames);
    } else {
        /* dispatch loop beside the seat: poll display fd, bounded */
        int fd = wl_display_get_fd(c.display);
        struct timespec start;
        clock_gettime(CLOCK_MONOTONIC, &start);
        while (!c.closed) {
            while (wl_display_prepare_read(c.display) != 0)
                wl_display_dispatch_pending(c.display);
            wl_display_flush(c.display);
            struct pollfd pfd = { fd, POLLIN, 0 };
            int r = poll(&pfd, 1, c.poll_ms);
            if (r > 0) wl_display_read_events(c.display);
            else wl_display_cancel_read(c.display);
            wl_display_dispatch_pending(c.display);
            if (c.frame_mode) check_pixel_file(&c);
            struct timespec now;
            clock_gettime(CLOCK_MONOTONIC, &now);
            long elapsed = (now.tv_sec - start.tv_sec) * 1000 +
                           (now.tv_nsec - start.tv_nsec) / 1000000;
            if (timeout_ms > 0 && elapsed >= timeout_ms) break;
        }
        printf("window-host: loop done frames=%d closed=%d\n",
               c.frames, c.closed);
    }
    if (c.frame_mode) {
        if (c.hook_have && !c.hook_done) {
            c.hook_done = 1;
            printf("window-host: pointer-test-hook scripted=1 "
                   "real=0 x=%d y=%d established=false\n",
                   c.hook_x, c.hook_y);
            record_pointer(&c, "test-hook", 2, c.hook_x,
                           c.hook_y, 0, 1);
        }
        printf("window-host: frame-mode done checks=%d "
               "commits=%d refused=%d unchanged=%d "
               "pointer-records=%d pointer-refused=%d "
               "last-seq=%llu established=false\n",
               c.f_checks, c.f_commits, c.f_refused,
               c.f_unchanged, c.ptr_records, c.ptr_refused,
               c.have_frame ? c.f_seq : 0);
        free(c.f_pixels);
    }
    /* destroy order: decoration, toplevel, xdg_surface, wl_surface */
    if (c.deco) zxdg_toplevel_decoration_v1_destroy(c.deco);
    xdg_toplevel_destroy(c.toplevel);
    xdg_surface_destroy(c.xdg_surface);
    wl_surface_destroy(c.surface);
    wl_registry_destroy(reg);
    wl_display_disconnect(c.display);
    return c.configured ? 0 : 3;
}
