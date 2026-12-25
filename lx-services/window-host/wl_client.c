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
 * Registry mode (opt-in, 2026-12-24):
 * RT_WINDOW_HOST_SNAPSHOT_FILE=<path> consumes an svc86
 * snapshot render (seat truth handoff file; the binding line
 * inside it is the seat-fetched armed record, mirror of
 * shell_bridge snapshot_records/snapshot_binding grammar).
 * Armed binding + tray:identity/tray:profile markers must
 * match exact or the snapshot refuses whole and no surface
 * is created/changed (fail closed, last good kept). Each
 * win hwnd:<n> record becomes its own xdg_toplevel titled
 * from seat truth (WL_MAX=32), reconciled on poll:
 * create/retitle/focus-change/destroy. Focus is recorded
 * truth only; compositor owns activation. Optional
 * RT_WINDOW_HOST_PIXEL_DIR=<dir>: <hwnd>.pixels per window,
 * validated exact like frame mode, hwnd must match the
 * window, painted on that window's surface; no pixel file
 * yet = labelled black+olive placeholder, never guest
 * pixels. RT_FRAME_POINTER_FILE + real wl_pointer route
 * frame-pointer records to the entered window's hwnd;
 * RT_WINDOW_HOST_POINTER_TEST=hwnd,x,y is the labelled
 * scripted hook. Snapshot file is a recorded handoff;
 * guest origination/KWin proof is PC.
 *
 * Live seat fetch (opt-in, 2026-12-24):
 * RT_WINDOW_HOST_SEAT_ADDR=host:port instead of the
 * snapshot file: registry mode polls the seat svc86
 * snapshot verb over the existing vmci-seat wire as-is
 * (frame service u32 LE + payload_len u32 LE + payload;
 * payload version u32=1 + record verbatim; reply status
 * i32 LE + 24-byte result header + render text,
 * established field pinned 0 -- mirror of shell_bridge
 * seat_shell/parse_shell_result/connect_seat, no new
 * service). Relevance plain: seat ring owns shared
 * truth both sides paint into; per-HWND host surfaces
 * must track the live seat registry, not a stale
 * snapshot file, under the bound one-user session.
 * Reload only on seat seq change (svc86 gen counter);
 * armed binding (SID/session/profile) revalidated on
 * every distinct fetch by the same parse_snapshot path;
 * drift/unarmed/torn/malformed/lying reply refuses
 * whole, last good surfaces kept, counted exact once
 * per distinct state, transport failure closes and the
 * next bounded poll reconnects. Snapshot file and seat
 * addr together refuse (one truth source). Loopback
 * stub seat proves the wire in container only; real
 * guest seat/KWin proof is PC (Mikal exact yes).
 * Membrane, established=false always.
 *
 * Popup/owned parenting (2026-12-24): svc86 win lines
 * may carry owner=hwnd:<n> kind=owned|popup, then
 * modal=1 (owned only) and geom=x,y,w,h seat truth
 * (2026-12-24 modal/geometry). Owned =
 * xdg_toplevel + set_parent(owner toplevel) (unparented
 * labelled until owner surface exists); popup =
 * xdg_popup on the owner xdg_surface via positioner
 * (deferred exact, no surface, until owner exists --
 * never a stray toplevel). Kind change or popup owner
 * change destroys+recreates (popup parent immutable);
 * owned owner change set_parent live. Destroy order
 * children before parents. Relevance plain: seat ring
 * owns shared truth; guest dialog/menu paints under
 * its owner host surface, one root/session/shell.
 * Popup grab/dismiss + owned minimize/restore
 * (2026-12-24): grab=1 popup xdg_popup_grab with last
 * input serial (none = grab-deferred labelled, popup
 * paints; grab change recreates, no xdg ungrab;
 * popup_done = dismiss to guest). min=1/hidden=1
 * surfaces destroy/defer, recreate on restore;
 * lying hidden refuses whole snapshot.
 *
 * Live presenter pull/paint (2026-12-24): relevance
 * plain -- seat ring owns shared truth both sides
 * paint into; per-HWND host surfaces already track
 * the live svc86 registry, so their pixels must come
 * live from the seat too, not static files. Live-seat
 * mode without RT_WINDOW_HOST_PIXEL_DIR (one pixel
 * source; pixel dir set = recorded handoff files as
 * before) pulls svc87 frames per visible hwnd over
 * the same seat wire on seq change: svc86 armed
 * binding (SID/session/profile + markers) revalidated
 * exact every tick before any svc87 traffic, svc87
 * snapshot bound line + verb 5 pull-pixels bound line
 * + record fields + length/FNV-checksum/nonzero
 * revalidated exact, drift/unarmed/torn/malformed
 * refuse whole with last good frame kept, never
 * fake/zero pixels, unchanged seq pulls nothing and
 * does not recommit. Wire mirrored from shell_bridge
 * frame_surfaces_from_seat/frame_pixels_from_seat +
 * vmci-seat svc87 grammar, no new service. Membrane,
 * established=false always; stub seat is not a guest,
 * Weston headless is not KWin/PC.
 *
 * Live input queue (2026-12-24): in that same live-seat
 * mode, registry pointer events (real wl_pointer or the
 * labelled test hook) queue svc87 verb 2 input over the
 * seat wire under the bound tuple instead of appending
 * to the pointer file (one sink; file modes unchanged).
 * Focused svc86 window only, client mirror + seat-side
 * enforcement; unarmed/unfocused/outside/no-frame refuse
 * exact with zero seat traffic on local refusal, seat
 * refusal token surfaced exact, seq per hwnd monotonic.
 * Guest drains via verb 3 poll-input. Membrane,
 * established=false; stub drain is not guest input.
 *
 * Live keyboard queue (2026-12-24): same live-seat
 * mode, real wl_keyboard key events on the entered
 * registry surface queue svc87 verb 2 kind=4 input
 * (code = Windows VK, flags down=1/up=2/extended=4,
 * vmci-seat InputEvent grammar exact) under the bound
 * tuple, focused window only. wl_keyboard key codes
 * are evdev codes; evdev->VK map covers the common
 * keyboard, unmapped keys refuse exact unmapped-key
 * with zero seat traffic, never a guessed VK.
 * Modifier keys queue as their own VKs (shift/ctrl/
 * alt/meta); wl_keyboard modifiers masks are recorded
 * and logged raw (xkb mask order is keymap-defined,
 * not decoded or faked). RT_WINDOW_HOST_KEY_TEST=
 * hwnd,evdev,state[;...] is the labelled scripted
 * hook (scripted=1 real=0, Weston headless has no
 * wl_seat; real keyboard proof is PC/KDE), live-seat
 * mode only. Membrane, established=false.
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
#include <netdb.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/types.h>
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

#define WL_MAX 32 /* donor ntview-wl cap, registry mode */
struct regwin {
    struct client *c;
    int in_use;
    unsigned long long hwnd, surface_id;
    char title[256];
    int focused, configured, closed, placeholder;
    int kind; /* 0 top, 1 owned, 2 popup */
    unsigned long long owner; /* 0 for top */
    int modal; /* modal owned dialog */
    int grab, minimized, maximized, hidden; /* seat truth */
    int has_geom, gx, gy, gw, gh; /* seat rect truth */
    int anchor_x, anchor_y; /* popup anchor applied */
    int parented; /* set_parent/popup parent applied */
    struct wl_surface *surface;
    struct xdg_surface *xdg_surface;
    struct xdg_toplevel *toplevel;
    struct xdg_popup *popup;
    struct zxdg_toplevel_decoration_v1 *deco;
    /* per-window frame state, same rules as frame mode */
    int have_frame, f_w, f_h, f_format, f_dirty;
    unsigned long long f_seq, next_input_seq;
    long f_nonzero;
    unsigned f_checksum;
    unsigned char *f_pixels;
    int f_commits, f_refused, f_unchanged;
    int sig_have, sig_missing;
    ino_t sig_ino; off_t sig_size;
    long sig_msec, sig_mnsec;
    /* live svc87 presenter dedup state per distinct
     * seq/checksum: 1 painted, 2 unchanged-logged,
     * 3 refused (live_reason exact) */
    int live_state;
    unsigned long long live_seq;
    unsigned live_checksum;
    char live_reason[48];
};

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
    /* registry mode state */
    int registry_mode;
    const char *snapshot_path, *pixel_dir, *seat_addr;
    int seat_fd, seat_gen_have, seat_fetches, seat_unchanged;
    long seat_gen;
    char seat_last_reason[48];
    struct regwin wins[WL_MAX];
    int nwins;
    struct regwin *ptr_win;
    struct regwin *kbd_win;
    unsigned kbd_mods_dep, kbd_mods_lat, kbd_mods_lock,
        kbd_mods_grp;
    int r_checks, r_created, r_destroyed, r_retitled;
    int r_focus_changes, r_snapshot_refused;
    int r_popup_deferred, r_reparented;
    uint32_t last_input_serial;
    int r_frame_commits, r_frame_refused;
    int r_frame_pulls, r_frame_unchanged;
    int r_input_queued, r_input_refused;
    char frame_last_reason[48];
    int rsig_have, rsig_missing;
    ino_t rsig_ino; off_t rsig_size;
    long rsig_msec, rsig_mnsec;
    int rhook_have, rhook_done, rhook_x, rhook_y;
    unsigned long long rhook_hwnd;
    int khook_done, nkhook;
    unsigned long long khook_hwnd[8];
    int khook_evdev[8], khook_state[8];
    char bound_sid[128], bound_profile[160];
    long bound_session;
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

static void tl_bounds(void *d, struct xdg_toplevel *t,
                      int32_t w, int32_t h);
static void tl_caps(void *d, struct xdg_toplevel *t,
                    struct wl_array *caps);

/* ---- registry mode: svc86 snapshot -> per-HWND surfaces ---- */
static unsigned reg_argb(struct regwin *w, long i) {
    const unsigned char *q = w->f_pixels + i * 4;
    if (w->f_format == 1)
        return ((unsigned)q[3] << 24) | ((unsigned)q[2] << 16) |
               ((unsigned)q[1] << 8) | q[0];
    return ((unsigned)q[3] << 24) | ((unsigned)q[0] << 16) |
           ((unsigned)q[1] << 8) | q[2];
}

static struct regwin *reg_find(struct client *c,
                               unsigned long long hwnd);
static const char *queue_seat_input(struct client *c,
    struct regwin *w, unsigned long long seq, int kind,
    int x, int y, int code, int flags, char *tok, size_t cap);
static void record_reg_pointer(struct client *c,
                               struct regwin *w,
                               const char *source, int kind,
                               int x, int y, int code, int flags) {
    int live = c->seat_addr && !c->pixel_dir;
    const char *reason = NULL;
    if (!w) reason = "unknown-window";
    else if (!w->have_frame) reason = "no-frame";
    else if (live && !c->bound_sid[0])
        reason = "unarmed-session";
    else if (live && !w->focused)
        reason = "unfocused-window";
    else if (!live && !c->pointer_path)
        reason = "no-pointer-file";
    else if (x < 0 || x >= w->f_w || y < 0 || y >= w->f_h)
        reason = "outside-surface";
    if (reason) {
        c->ptr_refused++;
        printf("window-host: registry-pointer refused source=%s "
               "hwnd=%llu reason=%s records=%d "
               "pointer-refused=%d established=false\n", source,
               w ? w->hwnd : 0, reason,
               c->ptr_records, c->ptr_refused);
        return;
    }
    if (w->next_input_seq < w->f_seq)
        w->next_input_seq = w->f_seq;
    unsigned long long seq = w->next_input_seq;
    if (live) {
        char tok[48] = "";
        const char *qr = queue_seat_input(c, w, seq, kind,
                                          x, y, code, flags,
                                          tok, sizeof tok);
        if (qr) {
            c->ptr_refused++;
            c->r_input_refused++;
            printf("window-host: registry-input refused "
                   "source=%s hwnd=%llu seq=%llu reason=%s "
                   "queued=%d input-refused=%d "
                   "source=seat-svc87 established=false\n",
                   source, w->hwnd, seq,
                   tok[0] ? tok : qr, c->r_input_queued,
                   c->r_input_refused);
            return;
        }
        w->next_input_seq = seq + 1;
        c->ptr_records++;
        c->r_input_queued++;
        printf("window-host: registry-input queued "
               "source=%s hwnd=%llu seq=%llu frame-seq=%llu "
               "kind=%d x=%d y=%d code=%d flags=%d "
               "queued=%d verb=input source=seat-svc87 "
               "binding=bound established=false\n", source,
               w->hwnd, seq, w->f_seq, kind, x, y, code,
               flags, c->r_input_queued);
        return;
    }
    FILE *f = fopen(c->pointer_path, "a");
    if (!f || fprintf(f, "frame-pointer hwnd=%llu seq=%llu "
                      "kind=%d x=%d y=%d code=%d flags=%d "
                      "established=false\n", w->hwnd, seq,
                      kind, x, y, code, flags) < 0 ||
        fclose(f) != 0) {
        if (f) fclose(f);
        c->ptr_refused++;
        printf("window-host: registry-pointer refused source=%s "
               "hwnd=%llu reason=pointer-file-unwritable "
               "records=%d pointer-refused=%d "
               "established=false\n", source, w->hwnd,
               c->ptr_records, c->ptr_refused);
        return;
    }
    w->next_input_seq = seq + 1;
    c->ptr_records++;
    printf("window-host: registry-pointer recorded source=%s "
           "hwnd=%llu seq=%llu frame-seq=%llu kind=%d x=%d "
           "y=%d code=%d flags=%d records=%d "
           "established=false\n", source, w->hwnd, seq,
           w->f_seq, kind, x, y, code, flags, c->ptr_records);
}

/* evdev key code (wl_keyboard key) -> Windows VK for
 * svc87 kind=4; 0 = unmapped, refuse exact, never guess.
 * *ext = INPUT_FLAG_EXTENDED keys. Codes verified
 * against linux/input-event-codes.h in container. */
static int evdev_to_vk(int ev, int *ext) {
    *ext = 0;
    if (ev >= 16 && ev <= 25) return "QWERTYUIOP"[ev - 16];
    if (ev >= 30 && ev <= 38) return "ASDFGHJKL"[ev - 30];
    if (ev >= 44 && ev <= 50) return "ZXCVBNM"[ev - 44];
    if (ev >= 2 && ev <= 10) return '1' + ev - 2;
    if (ev >= 59 && ev <= 68) return 0x70 + ev - 59; /* F1-F10 */
    switch (ev) {
    case 1: return 0x1b;            /* ESC */
    case 11: return '0';
    case 12: return 0xbd;           /* minus */
    case 13: return 0xbb;           /* equal */
    case 14: return 0x08;           /* backspace */
    case 15: return 0x09;           /* tab */
    case 26: return 0xdb;           /* [ */
    case 27: return 0xdd;           /* ] */
    case 28: return 0x0d;           /* enter */
    case 29: return 0xa2;           /* left ctrl */
    case 39: return 0xba;           /* ; */
    case 40: return 0xde;           /* ' */
    case 41: return 0xc0;           /* ` */
    case 42: return 0xa0;           /* left shift */
    case 43: return 0xdc;           /* backslash */
    case 51: return 0xbc;           /* , */
    case 52: return 0xbe;           /* . */
    case 53: return 0xbf;           /* / */
    case 54: return 0xa1;           /* right shift */
    case 55: return 0x6a;           /* numpad * */
    case 56: return 0xa4;           /* left alt */
    case 57: return 0x20;           /* space */
    case 58: return 0x14;           /* caps lock */
    case 69: return 0x90;           /* num lock */
    case 70: return 0x91;           /* scroll lock */
    case 71: case 72: case 73:
        return 0x67 + ev - 71;      /* numpad 7,8,9 */
    case 74: return 0x6d;           /* numpad - */
    case 75: case 76: case 77:
        return 0x64 + ev - 75;      /* numpad 4,5,6 */
    case 78: return 0x6b;           /* numpad + */
    case 79: case 80: case 81:
        return 0x61 + ev - 79;      /* numpad 1,2,3 */
    case 82: return 0x60;           /* numpad 0 */
    case 83: return 0x6e;           /* numpad . */
    case 87: return 0x7a;           /* F11 */
    case 88: return 0x7b;           /* F12 */
    case 96: *ext = 1; return 0x0d; /* numpad enter */
    case 97: *ext = 1; return 0xa3; /* right ctrl */
    case 98: *ext = 1; return 0x6f; /* numpad / */
    case 99: *ext = 1; return 0x2c; /* print screen */
    case 100: *ext = 1; return 0xa5;/* right alt */
    case 102: *ext = 1; return 0x24;/* home */
    case 103: *ext = 1; return 0x26;/* up */
    case 104: *ext = 1; return 0x21;/* page up */
    case 105: *ext = 1; return 0x25;/* left */
    case 106: *ext = 1; return 0x27;/* right */
    case 107: *ext = 1; return 0x23;/* end */
    case 108: *ext = 1; return 0x28;/* down */
    case 109: *ext = 1; return 0x22;/* page down */
    case 110: *ext = 1; return 0x2d;/* insert */
    case 111: *ext = 1; return 0x2e;/* delete */
    case 119: return 0x13;          /* pause */
    case 125: *ext = 1; return 0x5b;/* left meta */
    case 126: *ext = 1; return 0x5c;/* right meta */
    case 127: *ext = 1; return 0x5d;/* menu */
    default: return 0;
    }
}

/* Queue one keyboard event svc87 verb2 kind=4 under the
 * bound tuple, mirroring record_reg_pointer live rules:
 * focused window only, local refusal = zero seat
 * traffic, seat refusal token exact, seq per hwnd
 * monotonic shared with pointer input. */
static void record_reg_key(struct client *c,
                           struct regwin *w,
                           const char *source, int evdev,
                           int state) {
    int live = c->seat_addr && !c->pixel_dir;
    int ext = 0;
    int vk = evdev_to_vk(evdev, &ext);
    const char *reason = NULL;
    if (!live) reason = "no-live-seat";
    else if (!w) reason = "unknown-window";
    else if (!w->have_frame) reason = "no-frame";
    else if (!c->bound_sid[0]) reason = "unarmed-session";
    else if (!w->focused) reason = "unfocused-window";
    else if (state != 0 && state != 1) reason = "bad-state";
    else if (!vk) reason = "unmapped-key";
    if (reason) {
        c->r_input_refused++;
        printf("window-host: registry-key refused source=%s "
               "hwnd=%llu evdev=%d reason=%s queued=%d "
               "input-refused=%d established=false\n",
               source, w ? w->hwnd : 0, evdev, reason,
               c->r_input_queued, c->r_input_refused);
        return;
    }
    int flags = (state ? 1 : 2) | (ext ? 4 : 0);
    if (w->next_input_seq < w->f_seq)
        w->next_input_seq = w->f_seq;
    unsigned long long seq = w->next_input_seq;
    char tok[48] = "";
    const char *qr = queue_seat_input(c, w, seq, 4, 0, 0,
                                      vk, flags,
                                      tok, sizeof tok);
    if (qr) {
        c->r_input_refused++;
        printf("window-host: registry-key refused source=%s "
               "hwnd=%llu seq=%llu evdev=%d vk=%d "
               "reason=%s queued=%d input-refused=%d "
               "source=seat-svc87 established=false\n",
               source, w->hwnd, seq, evdev, vk,
               tok[0] ? tok : qr, c->r_input_queued,
               c->r_input_refused);
        return;
    }
    w->next_input_seq = seq + 1;
    c->r_input_queued++;
    printf("window-host: registry-key queued source=%s "
           "hwnd=%llu seq=%llu frame-seq=%llu kind=4 "
           "evdev=%d vk=%d flags=%d mods-depressed=%u "
           "queued=%d verb=input source=seat-svc87 "
           "binding=bound established=false\n", source,
           w->hwnd, seq, w->f_seq, evdev, vk, flags,
           c->kbd_mods_dep, c->r_input_queued);
}

static void reg_frame_done(void *d, struct wl_callback *cb,
                           uint32_t t) {
    (void)d; (void)t;
    wl_callback_destroy(cb);
}
static const struct wl_callback_listener reg_frame_listener = {
    reg_frame_done
};

static int reg_commit(struct regwin *w, int width, int height,
                      const unsigned char *pixels, int format) {
    struct client *c = w->c;
    int stride = width * 4, size = stride * height;
    int fd = memfd_create("rustytree-frame", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, size) < 0) {
        if (fd >= 0) close(fd);
        return -1;
    }
    uint32_t *px = mmap(NULL, size, PROT_READ | PROT_WRITE,
                        MAP_SHARED, fd, 0);
    if (px == MAP_FAILED) { close(fd); return -1; }
    if (pixels) {
        struct regwin tmp = *w;
        tmp.f_pixels = (unsigned char *)pixels;
        tmp.f_format = format;
        for (long i = 0; i < (long)width * height; i++)
            px[i] = reg_argb(&tmp, i);
    } else {
        for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++)
                px[y * width + x] =
                    (y >= height - 40) ? 0xff6b8e23u
                                       : 0xff000000u;
    }
    struct wl_shm_pool *pool = wl_shm_create_pool(c->shm, fd, size);
    struct wl_buffer *buf = wl_shm_pool_create_buffer(
        pool, 0, width, height, stride, WL_SHM_FORMAT_ARGB8888);
    wl_shm_pool_destroy(pool);
    munmap(px, size);
    close(fd);
    wl_surface_attach(w->surface, buf, 0, 0);
    wl_surface_damage_buffer(w->surface, 0, 0, width, height);
    struct wl_callback *cb = wl_surface_frame(w->surface);
    wl_callback_add_listener(cb, &reg_frame_listener, w);
    wl_surface_commit(w->surface);
    wl_buffer_destroy(buf);
    return 0;
}

static void reg_maybe_hook(struct regwin *w) {
    struct client *c = w->c;
    if (c->rhook_have && !c->rhook_done &&
        c->rhook_hwnd == w->hwnd && w->have_frame) {
        c->rhook_done = 1;
        printf("window-host: registry-pointer-test-hook "
               "scripted=1 real=0 hwnd=%llu x=%d y=%d "
               "established=false\n", w->hwnd, c->rhook_x,
               c->rhook_y);
        record_reg_pointer(c, w, "test-hook", 2, c->rhook_x,
                           c->rhook_y, 0, 1);
    }
    if (c->nkhook && !c->khook_done && w->have_frame &&
        w->focused && (!c->rhook_have || c->rhook_done)) {
        c->khook_done = 1;
        printf("window-host: registry-key-test-hook "
               "scripted=1 real=0 keys=%d "
               "established=false\n", c->nkhook);
        for (int i = 0; i < c->nkhook; i++)
            record_reg_key(c, reg_find(c, c->khook_hwnd[i]),
                           "test-hook", c->khook_evdev[i],
                           c->khook_state[i]);
    }
}

static void reg_present_frame(struct regwin *w) {
    struct client *c = w->c;
    if (reg_commit(w, w->f_w, w->f_h, w->f_pixels,
                   w->f_format) != 0) {
        die_plain("shm frame failed");
        return;
    }
    w->placeholder = 0;
    w->f_dirty = 0;
    w->f_commits++;
    c->r_frame_commits++;
    long n = (long)w->f_w * w->f_h;
    printf("window-host: registry-frame committed hwnd=%llu "
           "seq=%llu geometry=%dx%d format=%d nonzero=%ld "
           "checksum=%08x commits=%d refused=%d unchanged=%d "
           "px00=%08x pxcenter=%08x pxlast=%08x "
           "binding=bound established=false\n", w->hwnd,
           w->f_seq, w->f_w, w->f_h, w->f_format, w->f_nonzero,
           w->f_checksum, w->f_commits, w->f_refused,
           w->f_unchanged, reg_argb(w, 0), reg_argb(w, n / 2),
           reg_argb(w, n - 1));
    reg_maybe_hook(w);
}

static void reg_present_placeholder(struct regwin *w) {
    if (reg_commit(w, 320, 240, NULL, 1) != 0) {
        die_plain("shm frame failed");
        return;
    }
    w->placeholder = 1;
    printf("window-host: registry-window placeholder hwnd=%llu "
           "320x240 placeholder=black-olive guest-pixels=none "
           "established=false\n", w->hwnd);
}

/* Per-window pixel file <dir>/<hwnd>.pixels, frame-mode rules
 * exact; refused keeps last good/placeholder, counted. */
static void reg_check_pixel(struct regwin *w) {
    struct client *c = w->c;
    if (!c->pixel_dir || w->closed) return;
    char path[1024];
    if (snprintf(path, sizeof path, "%s/%llu.pixels",
                 c->pixel_dir, w->hwnd) >= (int)sizeof path)
        return;
    struct stat st;
    if (stat(path, &st) != 0) {
        if (w->sig_have && w->sig_missing) return;
        w->sig_have = 1; w->sig_missing = 1;
        return; /* no guest pixels yet: placeholder stands */
    }
    if (w->sig_have && !w->sig_missing &&
        w->sig_ino == st.st_ino && w->sig_size == st.st_size &&
        w->sig_msec == (long)st.st_mtim.tv_sec &&
        w->sig_mnsec == st.st_mtim.tv_nsec)
        return;
    w->sig_have = 1; w->sig_missing = 0;
    w->sig_ino = st.st_ino; w->sig_size = st.st_size;
    w->sig_msec = (long)st.st_mtim.tv_sec;
    w->sig_mnsec = st.st_mtim.tv_nsec;
    struct loaded_frame o;
    const char *reason = load_pixel_file(path, &o);
    if (!reason && o.hwnd != w->hwnd) reason = "hwnd-mismatch";
    if (!reason && w->have_frame && o.seq < w->f_seq)
        reason = "stale-seq";
    if (!reason && w->have_frame && o.seq == w->f_seq &&
        o.checksum != w->f_checksum)
        reason = "pixel-drift";
    if (reason) {
        free(o.pixels);
        w->f_refused++;
        c->r_frame_refused++;
        printf("window-host: registry-frame refused hwnd=%llu "
               "reason=%s seq=%llu commits=%d refused=%d "
               "last-seq=%llu established=false\n", w->hwnd,
               reason, o.seq, w->f_commits, w->f_refused,
               w->have_frame ? w->f_seq : 0);
        return;
    }
    if (w->have_frame && o.seq == w->f_seq) {
        free(o.pixels);
        w->f_unchanged++;
        printf("window-host: registry-frame unchanged hwnd=%llu "
               "seq=%llu commits=%d unchanged=%d "
               "established=false\n", w->hwnd, o.seq,
               w->f_commits, w->f_unchanged);
        return;
    }
    free(w->f_pixels);
    w->f_seq = o.seq; w->f_w = o.w; w->f_h = o.h;
    w->f_format = o.format; w->f_nonzero = o.nonzero;
    w->f_checksum = o.checksum; w->f_pixels = o.pixels;
    w->have_frame = 1;
    w->f_dirty = 1;
    if (w->configured) reg_present_frame(w);
}

static const char *kind_name(int kind) {
    return kind == 1 ? "owned" : kind == 2 ? "popup" : "top";
}
static void reg_popup_configure(void *d, struct xdg_popup *pp,
                                int32_t x, int32_t y,
                                int32_t width, int32_t height) {
    (void)pp;
    struct regwin *w = d;
    printf("window-host: registry-window popup configure "
           "hwnd=%llu owner=%llu %d,%d %dx%d "
           "established=false\n", w->hwnd, w->owner, x, y,
           width, height);
}
static void reg_popup_done(void *d, struct xdg_popup *pp) {
    (void)pp;
    struct regwin *w = d;
    w->closed = 1;
    printf("window-host: registry-window popup done "
           "hwnd=%llu -> WM_CLOSE to guest "
           "established=false\n", w->hwnd);
}
static void reg_popup_repositioned(void *d,
                                   struct xdg_popup *pp,
                                   uint32_t token) {
    (void)d; (void)pp; (void)token;
}
static const struct xdg_popup_listener reg_popup_listener = {
    reg_popup_configure, reg_popup_done,
    reg_popup_repositioned
};
static void reg_xs_configure(void *d, struct xdg_surface *s,
                             uint32_t serial) {
    struct regwin *w = d;
    xdg_surface_ack_configure(s, serial);
    w->configured = 1;
    printf("window-host: registry-window configure acked "
           "hwnd=%llu serial=%u established=false\n",
           w->hwnd, serial);
    if (w->f_dirty && w->have_frame) reg_present_frame(w);
    else if (!w->have_frame) reg_present_placeholder(w);
}
static const struct xdg_surface_listener reg_xs_listener = {
    reg_xs_configure
};

static void reg_tl_configure(void *d, struct xdg_toplevel *t,
                             int32_t width, int32_t height,
                             struct wl_array *states) {
    (void)t; (void)states;
    struct regwin *w = d;
    printf("window-host: registry-window toplevel configure "
           "hwnd=%llu %dx%d established=false\n", w->hwnd,
           width, height);
}
static void reg_tl_close(void *d, struct xdg_toplevel *t) {
    (void)t;
    struct regwin *w = d;
    w->closed = 1;
    printf("window-host: registry-window host close hwnd=%llu "
           "-> WM_CLOSE to guest established=false\n", w->hwnd);
}
static const struct xdg_toplevel_listener reg_tl_listener = {
    reg_tl_configure, reg_tl_close, tl_bounds, tl_caps
};

static struct regwin *reg_find(struct client *c,
                               unsigned long long hwnd) {
    for (int i = 0; i < WL_MAX; i++)
        if (c->wins[i].in_use && c->wins[i].hwnd == hwnd)
            return &c->wins[i];
    return NULL;
}

static void reg_destroy(struct regwin *w, const char *why) {
    struct client *c = w->c;
    printf("window-host: registry-window destroyed hwnd=%llu "
           "why=%s windows=%d established=false\n", w->hwnd,
           why, c->nwins - 1);
    if (c->ptr_win == w) c->ptr_win = NULL;
    if (c->kbd_win == w) c->kbd_win = NULL;
    if (w->deco) zxdg_toplevel_decoration_v1_destroy(w->deco);
    if (w->popup) xdg_popup_destroy(w->popup);
    if (w->toplevel) xdg_toplevel_destroy(w->toplevel);
    if (w->xdg_surface) xdg_surface_destroy(w->xdg_surface);
    if (w->surface) wl_surface_destroy(w->surface);
    free(w->f_pixels);
    memset(w, 0, sizeof *w);
    c->nwins--;
    c->r_destroyed++;
}

struct snapwin {
    unsigned long long hwnd, surface_id;
    char title[256];
    int focused;
    int kind; /* 0 top, 1 owned, 2 popup */
    unsigned long long owner; /* 0 for top */
    int modal;
    int grab, minimized, maximized, hidden;
    int has_geom, gx, gy, gw, gh;
};

static int valid_sid_str(const char *s) {
    if (strncmp(s, "S-1-", 4) != 0) return 0;
    int groups = 0;
    const char *p = s + 4;
    if (!*p) return 0;
    while (*p) {
        if (*p < '0' || *p > '9') return 0;
        while (*p >= '0' && *p <= '9') p++;
        groups++;
        if (*p == '-') { p++; if (!*p) return 0; }
        else if (*p) return 0;
    }
    return groups >= 2;
}
static int valid_profile_str(const char *s) {
    size_t n = strlen(s);
    if (!n || n > 128 || s[0] == ' ' || s[n - 1] == ' ')
        return 0;
    for (size_t i = 0; i < n; i++)
        if ((unsigned char)s[i] < 0x20 ||
            (unsigned char)s[i] > 0x7e || s[i] == '|')
            return 0;
    return 1;
}
static int digits_only(const char *s, size_t n) {
    if (!n) return 0;
    for (size_t i = 0; i < n; i++)
        if (s[i] < '0' || s[i] > '9') return 0;
    return 1;
}

/* Parse one svc86 snapshot render. Returns NULL + fills
 * wins/binding on a bound snapshot, else refusal reason.
 * Grammar mirrors shell_bridge.snapshot_records +
 * snapshot_binding + session_markers; stricter where the
 * bridge labels legacy fallback: here missing/unarmed/
 * incomplete binding refuses whole, no surfaces change. */
static const char *parse_snapshot(char *text,
                                  struct snapwin *wins,
                                  int *nwins, char *sid,
                                  long *session, char *profile,
                                  long *gen) {
    *nwins = 0;
    *gen = -1;
    char ident[256] = "", prof[256] = "";
    char bs[128] = "", bp[160] = "";
    long bsession = 0;
    int binding = 0; /* 0 missing 1 armed 2 unarmed 3 incomplete */
    int seen_pending = 0, seen_binding = 0, seen_counts = 0;
    int seen_env_host = 0, seen_env_guest = 0;
    int tray_count = 0, focused_count = 0;
    long want_wins = -1, want_tray = -1;
    char tray_ids[64][64];
    int ntray_ids = 0;
    char *save = NULL;
    char *line = strtok_r(text, "\n", &save);
    if (!line || strcmp(line, "shell verb=snapshot") != 0)
        return "seat-bad-snapshot";
    while ((line = strtok_r(NULL, "\n", &save)) != NULL) {
        size_t ln = strlen(line);
        if (ln && line[ln - 1] == '\r') line[--ln] = 0;
        if (!ln) return "seat-bad-snapshot";
        if (strncmp(line, "taskbar groups=", 15) == 0)
            continue;
        if (strncmp(line, "focus-pending count=", 20) == 0) {
            seen_pending = 1;
            continue;
        }
        if (strncmp(line, "shell binding ", 14) == 0) {
            if (!seen_pending || seen_binding || seen_counts)
                return "seat-bad-snapshot";
            seen_binding = 1;
            if (strcmp(line, "shell binding state=unarmed "
                             "established=false") == 0) {
                binding = 2;
                continue;
            }
            if (strncmp(line, "shell binding "
                        "state=armed-record-incomplete "
                        "session=", 52) == 0) {
                const char *sv = line + 52;
                const char *suf2 = " established=false";
                size_t vl = strlen(sv), sl2 = strlen(suf2);
                if (vl <= sl2 ||
                    strcmp(sv + vl - sl2, suf2) != 0 ||
                    !digits_only(sv, vl - sl2) ||
                    (vl - sl2 > 1 && sv[0] == '0') ||
                    strtol(sv, NULL, 10) < 1)
                    return "seat-bad-snapshot";
                binding = 3;
                continue;
            }
            const char *pre = "shell binding state=armed sid=";
            const char *suf = " established=false";
            size_t pl = strlen(pre), sl = strlen(suf);
            if (ln <= pl + sl ||
                strncmp(line, pre, pl) != 0 ||
                strcmp(line + ln - sl, suf) != 0)
                return "seat-bad-snapshot";
            line[ln - sl] = 0;
            char *rest = line + pl;
            char *sp = strstr(rest, " session=");
            if (!sp) return "seat-bad-snapshot";
            *sp = 0;
            char *sess = sp + 9;
            char *pp = strstr(sess, " profile=");
            if (!pp) return "seat-bad-snapshot";
            *pp = 0;
            char *pr = pp + 9;
            if (!valid_sid_str(rest) ||
                !digits_only(sess, strlen(sess)) ||
                (strlen(sess) > 1 && sess[0] == '0') ||
                !valid_profile_str(pr) ||
                strlen(rest) >= sizeof bs ||
                strlen(pr) >= sizeof bp)
                return "seat-bad-snapshot";
            bsession = strtol(sess, NULL, 10);
            if (bsession < 1) return "seat-bad-snapshot";
            strcpy(bs, rest);
            strcpy(bp, pr);
            binding = 1;
            continue;
        }
        if (strncmp(line, "shell envelope ", 15) == 0) {
            /* Envelope truth (2026-12-24): validated
             * exact, paints nothing; after pending,
             * before counts, one per origin host first.
             * Grammar mirror shell_bridge
             * _parse_envelope_line. */
            const char *rest = line + 15;
            int guest;
            unsigned long long epoch, lsn;
            int consumed = 0;
            if (strncmp(rest, "host epoch=", 11) == 0) {
                guest = 0; rest += 11;
            } else if (strncmp(rest, "guest epoch=", 12)
                       == 0) {
                guest = 1; rest += 12;
            } else return "seat-bad-snapshot";
            if (!seen_pending || seen_counts ||
                (guest ? seen_env_guest : seen_env_host) ||
                (!guest && seen_env_guest))
                return "seat-bad-snapshot";
            if (sscanf(rest, "%llu lsn=%llu "
                       "established=false%n",
                       &epoch, &lsn, &consumed) != 2 ||
                consumed != (int)strlen(rest) ||
                epoch < 1 || lsn < 1 ||
                rest[0] == '0')
                return "seat-bad-snapshot";
            /* Canonical: re-render must match exact
             * (kills leading zeros / overflow wrap). */
            {
                char canon[96];
                snprintf(canon, sizeof canon,
                         "%llu lsn=%llu "
                         "established=false", epoch, lsn);
                if (strcmp(canon, rest) != 0)
                    return "seat-bad-snapshot";
            }
            if (guest) seen_env_guest = 1;
            else seen_env_host = 1;
            continue;
        }
        if (strncmp(line, "shell wins=", 11) == 0) {
            long r, g;
            int consumed = 0;
            if (sscanf(line, "shell wins=%ld tray=%ld "
                       "refused=%ld gen=%ld%n", &want_wins,
                       &want_tray, &r, &g, &consumed) != 4 ||
                consumed != (int)ln || want_wins < 0 ||
                want_tray < 0 || g < 0)
                return "seat-bad-snapshot";
            *gen = g;
            seen_counts = 1;
            continue;
        }
        if (strncmp(line, "shell established=false", 23) == 0)
            continue;
        if (strncmp(line, "win hwnd:", 9) == 0) {
            char *grp = strstr(line, " group=");
            char *tit = grp ? strstr(grp, " title=") : NULL;
            char *foc = tit ? strstr(tit + 7, " focused=")
                            : NULL;
            if (!grp || !tit || !foc) return "seat-bad-snapshot";
            if (!digits_only(line + 9, (size_t)(grp - line - 9)))
                return "seat-bad-snapshot";
            unsigned long long hwnd =
                strtoull(line + 9, NULL, 10);
            *grp = 0; *tit = 0; *foc = 0;
            char *group = grp + 7, *title = tit + 7;
            char *tail = foc + 9;
            long surface = 0;
            int consumed = 0, focused = -1;
            if (sscanf(tail, "%d surface=%ld%n", &focused,
                       &surface, &consumed) != 2 ||
                (focused != 0 && focused != 1) ||
                surface < 1 || hwnd < 1 || !*group ||
                strchr(group, '|') || strchr(title, '|') ||
                strstr(group, " title=") ||
                strlen(title) >= 256)
                return "seat-bad-snapshot";
            /* Optional suffixes exact order: owner/kind
             * (non-top), modal=1 (owned only), geom=
             * x,y,w,h seat truth. Dangling owner allowed;
             * malformed modal/geometry refuses whole
             * snapshot, never fake placement. */
            int kind = 0, modal = 0, has_geom = 0;
            int grab = 0, minimized = 0, maximized = 0, hidden = 0;
            int gx = 0, gy = 0, gw = 0, gh = 0;
            unsigned long long owner = 0;
            const char *rest = tail + consumed;
            if (strncmp(rest, " owner=", 7) == 0) {
                char kindbuf[8];
                int c2 = 0;
                if (sscanf(rest, " owner=hwnd:%llu kind=%7s%n",
                           &owner, kindbuf, &c2) != 2 ||
                    owner < 1 || owner == hwnd)
                    return "seat-bad-snapshot";
                if (strcmp(kindbuf, "owned") == 0) kind = 1;
                else if (strcmp(kindbuf, "popup") == 0)
                    kind = 2;
                else return "seat-bad-snapshot";
                rest += c2;
            }
            if (strncmp(rest, " modal=1", 8) == 0 &&
                (rest[8] == 0 || rest[8] == ' ')) {
                if (kind != 1) return "seat-bad-snapshot";
                modal = 1;
                rest += 8;
            }
            if (strncmp(rest, " geom=", 6) == 0) {
                int c2 = 0;
                if (sscanf(rest, " geom=%d,%d,%d,%d%n",
                           &gx, &gy, &gw, &gh, &c2) != 4 ||
                    gx < -100000 || gx > 100000 ||
                    gy < -100000 || gy > 100000 ||
                    gw < 1 || gw > 16384 ||
                    gh < 1 || gh > 16384)
                    return "seat-bad-snapshot";
                has_geom = 1;
                rest += c2;
            }
            if (strncmp(rest, " grab=1", 7) == 0 &&
                (rest[7] == 0 || rest[7] == ' ')) {
                if (kind != 2) return "seat-bad-snapshot";
                grab = 1; rest += 7;
            }
            if (strncmp(rest, " min=1", 6) == 0 &&
                (rest[6] == 0 || rest[6] == ' ')) {
                minimized = 1; rest += 6;
            }
            if (strncmp(rest, " max=1", 6) == 0 &&
                (rest[6] == 0 || rest[6] == ' ')) {
                if (kind != 0) return "seat-bad-snapshot";
                maximized = 1; rest += 6;
            }
            if (strncmp(rest, " flash=1", 8) == 0 &&
                (rest[8] == 0 || rest[8] == ' ')) {
                if (kind != 0 || focused != 0)
                    return "seat-bad-snapshot";
                rest += 8;
            }
            if (strncmp(rest, " hidden=1", 9) == 0 &&
                (rest[9] == 0 || rest[9] == ' ')) {
                if (kind == 0) return "seat-bad-snapshot";
                hidden = 1; rest += 9;
            }
            /* Task-button tooltip suffix last
             * (2026-12-24): tooltip=<full title> seat
             * hover truth, top only, validate + strip;
             * host taskbar paints it, surfaces here do
             * not. Malformed refuses whole snapshot. */
            if (strncmp(rest, " tooltip=", 9) == 0) {
                const char *tip = rest + 9;
                size_t tl = strlen(tip);
                if (kind != 0 || tl == 0 || tl > 128 ||
                    strcmp(tip, "-") == 0 ||
                    tip[0] == ' ' || tip[tl - 1] == ' ' ||
                    strchr(tip, '|'))
                    return "seat-bad-snapshot";
                rest += 9 + tl;
            }
            if (*rest) return "seat-bad-snapshot";
            for (int i = 0; i < *nwins; i++)
                if (wins[i].hwnd == hwnd)
                    return "seat-bad-snapshot";
            if (*nwins >= WL_MAX) return "too-many-windows";
            focused_count += focused;
            if (focused_count > 1) return "two-focused";
            struct snapwin *sw = &wins[(*nwins)++];
            sw->hwnd = hwnd;
            sw->surface_id = (unsigned long long)surface;
            sw->focused = focused;
            sw->kind = kind;
            sw->owner = owner;
            sw->modal = modal;
            sw->grab = grab; sw->minimized = minimized;
            sw->maximized = maximized;
            sw->hidden = hidden;
            sw->has_geom = has_geom;
            sw->gx = gx; sw->gy = gy;
            sw->gw = gw; sw->gh = gh;
            strcpy(sw->title, title);
            continue;
        }
        if (strncmp(line, "tray ", 5) == 0) {
            char *tip = strstr(line, " tip=");
            if (!tip || tip == line + 5)
                return "seat-bad-snapshot";
            *tip = 0;
            char *id = line + 5, *tv = tip + 5;
            if (strchr(id, ' ') || strchr(tv, '|') ||
                strlen(id) >= 64 || ntray_ids >= 64)
                return "seat-bad-snapshot";
            for (int i = 0; i < ntray_ids; i++)
                if (strcmp(tray_ids[i], id) == 0)
                    return "seat-bad-snapshot";
            strcpy(tray_ids[ntray_ids++], id);
            tray_count++;
            if (strcmp(id, "tray:identity") == 0) {
                if (strlen(tv) >= sizeof ident)
                    return "seat-bad-snapshot";
                strcpy(ident, tv);
            } else if (strcmp(id, "tray:profile") == 0) {
                if (strlen(tv) >= sizeof prof)
                    return "seat-bad-snapshot";
                strcpy(prof, tv);
            }
            continue;
        }
        return "seat-bad-snapshot";
    }
    if (want_wins != *nwins || want_tray != tray_count)
        return "seat-bad-snapshot";
    for (int i = 0; i < *nwins; i++) {
        int derived = 0;
        unsigned long long cur = wins[i].owner;
        for (int hops = 0; hops < WL_MAX && cur; hops++) {
            struct snapwin *o = NULL;
            for (int j = 0; j < *nwins; j++)
                if (wins[j].hwnd == cur) o = &wins[j];
            if (!o) break;
            if (o->minimized) { derived = 1; break; }
            if (o->kind == 0) break;
            cur = o->owner;
        }
        if (derived != wins[i].hidden)
            return "seat-bad-snapshot";
    }
    if (binding == 0) return "missing-binding";
    if (binding == 2) return "unarmed-session";
    if (binding == 3) return "armed-record-incomplete";
    if (!ident[0]) return "missing-identity-marker";
    if (!prof[0]) return "missing-profile-marker";
    /* identity marker: sid=<sid> session=<n>, exact match */
    char msid[128] = "";
    long msession = 0;
    const char *sp = strstr(ident, " session=");
    if (strncmp(ident, "sid=", 4) != 0 || !sp ||
        (size_t)(sp - ident - 4) >= sizeof msid)
        return "malformed-identity-marker";
    memcpy(msid, ident + 4, (size_t)(sp - ident - 4));
    msid[sp - ident - 4] = 0;
    if (!digits_only(sp + 9, strlen(sp + 9)))
        return "malformed-identity-marker";
    msession = strtol(sp + 9, NULL, 10);
    if (!valid_sid_str(msid) || msession < 1)
        return "malformed-identity-marker";
    if (!valid_profile_str(prof))
        return "malformed-profile-marker";
    if (strcmp(msid, bs) != 0) return "sid-mismatch";
    if (msession != bsession) return "session-mismatch";
    if (strcmp(prof, bp) != 0) return "profile-mismatch";
    strcpy(sid, bs);
    *session = bsession;
    strcpy(profile, bp);
    return NULL;
}

/* Parent an owned toplevel under its owner toplevel when
 * both exist; unparented is labelled, never faked. */
static void reg_apply_parent(struct client *c, struct regwin *w) {
    struct regwin *o = w->owner ? reg_find(c, w->owner) : NULL;
    int want = o && o->toplevel && !o->closed;
    if (want && !w->parented) {
        xdg_toplevel_set_parent(w->toplevel, o->toplevel);
        w->parented = 1;
        c->r_reparented++;
        printf("window-host: registry-window parented "
               "hwnd=%llu owner=%llu kind=owned "
               "established=false\n", w->hwnd, w->owner);
    } else if (!want && w->parented) {
        xdg_toplevel_set_parent(w->toplevel, NULL);
        w->parented = 0;
        c->r_reparented++;
        printf("window-host: registry-window unparented "
               "hwnd=%llu owner=%llu kind=owned "
               "established=false\n", w->hwnd, w->owner);
    }
}

static void reg_create(struct client *c, struct snapwin *sw) {
    if (sw->hidden || sw->minimized) {
        c->r_popup_deferred++;
        printf("window-host: registry-window deferred "
               "hwnd=%llu owner=%llu reason=%s "
               "popup-deferred=%d established=false\n",
               sw->hwnd, sw->owner,
               sw->hidden ? "owner-minimized" : "minimized",
               c->r_popup_deferred);
        return;
    }
    struct regwin *owner = sw->owner
        ? reg_find(c, sw->owner) : NULL;
    if (sw->kind == 2 && (!owner || !owner->xdg_surface ||
                          owner->closed)) {
        /* xdg_popup needs a parent surface; defer exact,
         * never a stray toplevel. Next snapshot retries. */
        c->r_popup_deferred++;
        printf("window-host: registry-window popup deferred "
               "hwnd=%llu owner=%llu reason=owner-absent "
               "popup-deferred=%d established=false\n",
               sw->hwnd, sw->owner, c->r_popup_deferred);
        return;
    }
    if (sw->kind == 2 &&
        (!sw->has_geom || !owner->has_geom)) {
        /* Placement is seat truth: no popup/owner geom,
         * no surface -- never the old fake 320x240 at
         * 0,0. Next snapshot with geom retries. */
        c->r_popup_deferred++;
        printf("window-host: registry-window popup deferred "
               "hwnd=%llu owner=%llu reason=geometry-absent "
               "popup-deferred=%d established=false\n",
               sw->hwnd, sw->owner, c->r_popup_deferred);
        return;
    }
    struct regwin *w = NULL;
    for (int i = 0; i < WL_MAX; i++)
        if (!c->wins[i].in_use) { w = &c->wins[i]; break; }
    if (!w) return;
    memset(w, 0, sizeof *w);
    w->c = c;
    w->in_use = 1;
    w->hwnd = sw->hwnd;
    w->surface_id = sw->surface_id;
    w->focused = sw->focused;
    w->kind = sw->kind;
    w->owner = sw->owner;
    w->modal = sw->modal;
    w->grab = sw->grab; w->minimized = sw->minimized;
    w->hidden = sw->hidden;
    w->has_geom = sw->has_geom;
    w->gx = sw->gx; w->gy = sw->gy;
    w->gw = sw->gw; w->gh = sw->gh;
    strcpy(w->title, sw->title);
    w->surface = wl_compositor_create_surface(c->compositor);
    w->xdg_surface = xdg_wm_base_get_xdg_surface(c->wm_base,
                                                 w->surface);
    xdg_surface_add_listener(w->xdg_surface,
                             &reg_xs_listener, w);
    if (w->kind == 2) {
        struct xdg_positioner *pos =
            xdg_wm_base_create_positioner(c->wm_base);
        /* Seat geometry: size = popup rect, anchor =
         * popup origin relative to owner rect origin. */
        w->anchor_x = sw->gx - owner->gx;
        w->anchor_y = sw->gy - owner->gy;
        xdg_positioner_set_size(pos, sw->gw, sw->gh);
        xdg_positioner_set_anchor_rect(pos, w->anchor_x,
                                       w->anchor_y, 1, 1);
        xdg_positioner_set_anchor(pos,
            XDG_POSITIONER_ANCHOR_TOP_LEFT);
        xdg_positioner_set_gravity(pos,
            XDG_POSITIONER_GRAVITY_BOTTOM_RIGHT);
        xdg_positioner_set_constraint_adjustment(pos,
            XDG_POSITIONER_CONSTRAINT_ADJUSTMENT_SLIDE_X |
            XDG_POSITIONER_CONSTRAINT_ADJUSTMENT_SLIDE_Y);
        w->popup = xdg_surface_get_popup(w->xdg_surface,
                                         owner->xdg_surface,
                                         pos);
        xdg_positioner_destroy(pos);
        xdg_popup_add_listener(w->popup,
                               &reg_popup_listener, w);
        w->parented = 1;
        if (w->grab && c->seat && c->last_input_serial) {
            xdg_popup_grab(w->popup, c->seat,
                           c->last_input_serial);
            printf("window-host: registry-window popup "
                   "grab hwnd=%llu owner=%llu "
                   "established=false\n", w->hwnd, w->owner);
        } else if (w->grab) {
            printf("window-host: registry-window popup "
                   "grab-deferred hwnd=%llu owner=%llu "
                   "reason=no-input-serial "
                   "established=false\n", w->hwnd, w->owner);
        }
    } else {
        w->toplevel = xdg_surface_get_toplevel(w->xdg_surface);
        xdg_toplevel_add_listener(w->toplevel,
                                  &reg_tl_listener, w);
        xdg_toplevel_set_title(w->toplevel, w->title);
        xdg_toplevel_set_app_id(w->toplevel, "rustytree");
        if (c->deco_mgr) {
            w->deco = zxdg_decoration_manager_v1_get_toplevel_decoration(
                c->deco_mgr, w->toplevel);
            zxdg_toplevel_decoration_v1_set_mode(
                w->deco,
                ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE);
        }
        if (w->kind == 1) reg_apply_parent(c, w);
    }
    wl_surface_commit(w->surface);
    c->nwins++;
    c->r_created++;
    char geombuf[48];
    if (w->has_geom)
        snprintf(geombuf, sizeof(geombuf), "%d,%d,%d,%d",
                 w->gx, w->gy, w->gw, w->gh);
    else
        strcpy(geombuf, "none");
    printf("window-host: registry-window created hwnd=%llu "
           "surface=%llu title=%s focused=%d windows=%d "
           "kind=%s owner=%llu parented=%d modal=%d "
           "geom=%s grab=%d min=%d hidden=%d "
           "binding=bound established=false\n",
           w->hwnd, w->surface_id, w->title, w->focused,
           c->nwins, kind_name(w->kind), w->owner,
           w->parented, w->modal, geombuf,
           w->grab, w->minimized, w->hidden);
}

/* Apply one svc86 snapshot render (file handoff or live
 * seat fetch, same path): parse + armed-binding drift
 * check + reconcile. Refused snapshot changes nothing
 * (last good surfaces kept), counted exact. */
static void apply_snapshot_text(struct client *c, char *text) {
    struct snapwin wins[WL_MAX];
    int nwins = 0;
    char sid[128], profile[160];
    long session = 0;
    long gen = -1;
    const char *reason = parse_snapshot(text, wins, &nwins,
                                        sid, &session,
                                        profile, &gen);
    if (reason) {
        c->r_snapshot_refused++;
        printf("window-host: registry-snapshot refused "
               "reason=%s windows=%d snapshot-refused=%d "
               "established=false\n", reason, c->nwins,
               c->r_snapshot_refused);
        return;
    }
    if (c->bound_sid[0] &&
        (strcmp(c->bound_sid, sid) != 0 ||
         c->bound_session != session ||
         strcmp(c->bound_profile, profile) != 0)) {
        c->r_snapshot_refused++;
        printf("window-host: registry-snapshot refused "
               "reason=binding-drift windows=%d "
               "snapshot-refused=%d established=false\n",
               c->nwins, c->r_snapshot_refused);
        return;
    }
    strcpy(c->bound_sid, sid);
    c->bound_session = session;
    strcpy(c->bound_profile, profile);
    /* Destroy absent children before parents; a popup
     * whose owner left the snapshot destroys with it
     * (deferred recreate if owner returns), an owned
     * window unparents and stays. */
    for (int pass = 2; pass >= 0; pass--) {
        for (int i = 0; i < WL_MAX; i++) {
            struct regwin *w = &c->wins[i];
            if (!w->in_use || w->kind != pass) continue;
            int present = 0, owner_present = 0;
            for (int j = 0; j < nwins; j++) {
                if (wins[j].hwnd == w->hwnd) present = 1;
                if (wins[j].hwnd == w->owner)
                    owner_present = 1;
            }
            if (!present)
                reg_destroy(w, "seat-removed");
            else if (w->kind == 2 && !owner_present)
                reg_destroy(w, "owner-removed");
        }
    }
    /* Create/update top, then owned, then popup so owner
     * surfaces exist before children need them. */
    for (int pass = 0; pass <= 2; pass++) {
        for (int j = 0; j < nwins; j++) {
            if (wins[j].kind != pass) continue;
            struct regwin *w = reg_find(c, wins[j].hwnd);
            if (w && !w->closed &&
                (w->kind != wins[j].kind ||
                 (w->kind == 2 &&
                  w->owner != wins[j].owner))) {
                /* Role/popup-parent immutable: recreate. */
                reg_destroy(w, "kind-change");
                w = NULL;
            }
            if (w && !w->closed && w->kind == 2 &&
                wins[j].kind == 2) {
                /* Popup placement drift: geom gone/changed
                 * or owner rect moved -> recreate from
                 * seat truth (defer exact if geom gone). */
                struct regwin *ow = reg_find(c, wins[j].owner);
                int want_ax = 0, want_ay = 0, drift;
                if (wins[j].has_geom && ow && ow->has_geom) {
                    want_ax = wins[j].gx - ow->gx;
                    want_ay = wins[j].gy - ow->gy;
                }
                drift = !wins[j].has_geom || !ow ||
                    !ow->has_geom ||
                    wins[j].gw != w->gw ||
                    wins[j].gh != w->gh ||
                    want_ax != w->anchor_x ||
                    want_ay != w->anchor_y;
                if (drift) {
                    reg_destroy(w, "geometry-change");
                    w = NULL;
                }
            }
            if (w && !w->closed &&
                (wins[j].hidden || wins[j].minimized)) {
                reg_destroy(w, wins[j].hidden
                    ? "owner-minimized" : "minimized");
                w = NULL;
            }
            if (w && !w->closed && w->kind == 2 &&
                w->grab != wins[j].grab) {
                reg_destroy(w, "grab-change");
                w = NULL;
            }
            if (!w) {
                reg_create(c, &wins[j]);
                continue;
            }
            if (w->closed) continue; /* WM_CLOSE, no respawn */
            if (w->kind == 1 && w->owner != wins[j].owner) {
                if (w->parented) {
                    xdg_toplevel_set_parent(w->toplevel,
                                            NULL);
                    w->parented = 0;
                }
                w->owner = wins[j].owner;
            }
            if (w->kind == 1) reg_apply_parent(c, w);
            if (strcmp(w->title, wins[j].title) != 0) {
                strcpy(w->title, wins[j].title);
                if (w->toplevel) {
                    xdg_toplevel_set_title(w->toplevel,
                                           w->title);
                    wl_surface_commit(w->surface);
                }
                c->r_retitled++;
                printf("window-host: registry-window retitled "
                       "hwnd=%llu title=%s established=false\n",
                       w->hwnd, w->title);
            }
            if (w->focused != wins[j].focused) {
                w->focused = wins[j].focused;
                c->r_focus_changes++;
                printf("window-host: registry-window focus "
                       "hwnd=%llu focused=%d "
                       "activation=compositor "
                       "established=false\n",
                       w->hwnd, w->focused);
            }
            w->surface_id = wins[j].surface_id;
            if (w->modal != wins[j].modal) {
                w->modal = wins[j].modal;
                printf("window-host: registry-window modal "
                       "hwnd=%llu modal=%d owner=%llu "
                       "established=false\n",
                       w->hwnd, w->modal, w->owner);
            }
            w->grab = wins[j].grab;
            w->minimized = wins[j].minimized;
            w->hidden = wins[j].hidden;
            w->has_geom = wins[j].has_geom;
            w->gx = wins[j].gx; w->gy = wins[j].gy;
            w->gw = wins[j].gw; w->gh = wins[j].gh;
        }
    }
    printf("window-host: registry-snapshot accepted wins=%d "
           "windows=%d created=%d destroyed=%d retitled=%d "
           "focus-changes=%d sid=%s session=%ld gen=%ld "
           "binding=bound established=false\n", nwins,
           c->nwins, c->r_created, c->r_destroyed,
           c->r_retitled, c->r_focus_changes, sid, session,
           gen);
}

/* Poll snapshot file once per distinct file state; refused
 * snapshot changes nothing (last good surfaces kept). */
static void check_snapshot_file(struct client *c) {
    struct stat st;
    if (stat(c->snapshot_path, &st) != 0) {
        if (c->rsig_have && c->rsig_missing) return;
        c->rsig_have = 1; c->rsig_missing = 1;
        c->r_checks++; c->r_snapshot_refused++;
        printf("window-host: registry-snapshot refused "
               "reason=missing-snapshot-file windows=%d "
               "snapshot-refused=%d established=false\n",
               c->nwins, c->r_snapshot_refused);
        return;
    }
    if (c->rsig_have && !c->rsig_missing &&
        c->rsig_ino == st.st_ino && c->rsig_size == st.st_size &&
        c->rsig_msec == (long)st.st_mtim.tv_sec &&
        c->rsig_mnsec == st.st_mtim.tv_nsec)
        return;
    c->rsig_have = 1; c->rsig_missing = 0;
    c->rsig_ino = st.st_ino; c->rsig_size = st.st_size;
    c->rsig_msec = (long)st.st_mtim.tv_sec;
    c->rsig_mnsec = st.st_mtim.tv_nsec;
    c->r_checks++;
    static char text[65536];
    FILE *f = fopen(c->snapshot_path, "rb");
    if (!f) {
        c->r_snapshot_refused++;
        printf("window-host: registry-snapshot refused "
               "reason=missing-snapshot-file windows=%d "
               "snapshot-refused=%d established=false\n",
               c->nwins, c->r_snapshot_refused);
        return;
    }
    size_t used = fread(text, 1, sizeof text - 1, f);
    int extra = fgetc(f);
    fclose(f);
    if (extra != EOF) {
        c->r_snapshot_refused++;
        printf("window-host: registry-snapshot refused "
               "reason=seat-bad-snapshot windows=%d "
               "snapshot-refused=%d established=false\n",
               c->nwins, c->r_snapshot_refused);
        return;
    }
    text[used] = 0;
    apply_snapshot_text(c, text);
}

/* ---- live seat fetch: svc86 snapshot verb over the seat
 * socket, wire mirrored exact from shell_bridge seat_shell/
 * parse_shell_result/connect_seat (vmci-seat encode_shell_
 * request/parse_shell_result): frame service u32 LE +
 * payload_len u32 LE + payload (version u32=1 + record
 * verbatim); reply body status i32 LE + 24-byte result
 * header (version, accepted, wins, tray, established
 * pinned 0, text_len) + render text. Lying/malformed
 * reply refuses whole; established=true is a lie. ---- */
#define SVC_SHELL 86
#define SHELL_MAX_FRAME (65536 + 1024)
static uint32_t rd32le(const unsigned char *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static void wr32le(unsigned char *p, uint32_t v) {
    p[0] = v & 0xff; p[1] = (v >> 8) & 0xff;
    p[2] = (v >> 16) & 0xff; p[3] = (v >> 24) & 0xff;
}
static int seat_send_all(int fd, const unsigned char *buf,
                         size_t n) {
    while (n) {
        ssize_t w = send(fd, buf, n, MSG_NOSIGNAL);
        if (w <= 0) return -1;
        buf += w; n -= (size_t)w;
    }
    return 0;
}
static int seat_recv_exact(int fd, unsigned char *buf, size_t n) {
    while (n) {
        ssize_t r = recv(fd, buf, n, 0);
        if (r <= 0) return -1;
        buf += r; n -= (size_t)r;
    }
    return 0;
}
/* host:port -> seat stream (loopback stub in container;
 * real guest seat only behind Mikal exact yes). -1 fail. */
static int connect_seat(const char *addr) {
    const char *colon = strrchr(addr, ':');
    if (!colon || colon == addr || !colon[1]) return -1;
    char host[256], port[16];
    size_t hl = (size_t)(colon - addr);
    if (hl >= sizeof host || strlen(colon + 1) >= sizeof port)
        return -1;
    memcpy(host, addr, hl); host[hl] = 0;
    strcpy(port, colon + 1);
    struct addrinfo hints = { .ai_socktype = SOCK_STREAM,
                              .ai_family = AF_UNSPEC };
    struct addrinfo *res = NULL;
    if (getaddrinfo(host, port, &hints, &res) != 0 || !res)
        return -1;
    int fd = -1;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        fd = socket(ai->ai_family, ai->ai_socktype,
                    ai->ai_protocol);
        if (fd < 0) continue;
        struct timeval tv = { .tv_sec = 1, .tv_usec = 0 };
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
        if (connect(fd, ai->ai_addr, ai->ai_addrlen) == 0)
            break;
        close(fd); fd = -1;
    }
    freeaddrinfo(res);
    return fd;
}
/* One snapshot fetch. NULL + text filled on a bound-shaped
 * accepted reply (binding itself revalidated by
 * apply_snapshot_text), else refusal reason; transport
 * failure closes the stream so next poll reconnects. */
static const char *seat_fetch_snapshot(struct client *c,
                                       char *text, size_t cap) {
    static unsigned char body[SHELL_MAX_FRAME];
    if (c->seat_fd < 0) {
        c->seat_fd = connect_seat(c->seat_addr);
        if (c->seat_fd < 0) return "seat-unreachable";
    }
    const char *reason = NULL;
    unsigned char req[8 + 4 + 8];
    wr32le(req, SVC_SHELL);
    wr32le(req + 4, 4 + 8);
    wr32le(req + 8, 1); /* SHELL_VERSION */
    memcpy(req + 12, "snapshot", 8);
    unsigned char hdr[8];
    if (seat_send_all(c->seat_fd, req, sizeof req) != 0 ||
        seat_recv_exact(c->seat_fd, hdr, sizeof hdr) != 0)
        reason = "seat-eof";
    uint32_t service = 0, length = 0;
    if (!reason) {
        service = rd32le(hdr);
        length = rd32le(hdr + 4);
        if (service != SVC_SHELL)
            reason = "seat-service-mismatch";
        else if (length > SHELL_MAX_FRAME)
            reason = "seat-oversize-frame";
        else if (length &&
                 seat_recv_exact(c->seat_fd, body, length) != 0)
            reason = "seat-eof";
    }
    if (reason) {
        close(c->seat_fd); c->seat_fd = -1;
        return reason;
    }
    if (length < 4 + 24) return "seat-malformed-reply";
    int32_t status = (int32_t)rd32le(body);
    if (status != 0) return "seat-status";
    const unsigned char *h = body + 4;
    uint32_t ver = rd32le(h), accepted = rd32le(h + 4);
    uint32_t hwins = rd32le(h + 8), htray = rd32le(h + 12);
    uint32_t est = rd32le(h + 16), tlen = rd32le(h + 20);
    if (ver != 1 || accepted > 1 || est != 0 || hwins > 128 ||
        htray > 64 || length != 4 + 24 + tlen ||
        tlen + 1 > cap)
        return "seat-malformed-reply";
    memcpy(text, h + 24, tlen);
    text[tlen] = 0;
    if (!strstr(text, "shell established=false") ||
        !strstr(text, "membrane records only") ||
        !strstr(text, "guest shell agent may originate records"))
        return "seat-malformed-reply";
    if (accepted && (!strstr(text, "shell verb=") ||
                     strstr(text, "shell refusal")))
        return "seat-malformed-reply";
    if (!accepted && (!strstr(text, "shell refusal: ") ||
                      strstr(text, "shell verb=")))
        return "seat-malformed-reply";
    const char *counts = strstr(text, "\nshell wins=");
    long cw = -1, ct = -1;
    if (!counts ||
        sscanf(counts + 1, "shell wins=%ld tray=%ld",
               &cw, &ct) != 2 ||
        cw != (long)hwins || ct != (long)htray)
        return "seat-malformed-reply";
    if (!accepted) return "seat-snapshot-refused";
    return NULL;
}
/* Poll the seat once (bounded by the dispatch loop poll
 * interval + 1s socket timeouts); reload only on seat
 * seq (gen) change, refusal counted once per distinct
 * consecutive state, last good surfaces kept. */
static void check_seat_snapshot(struct client *c) {
    static char text[65536];
    c->seat_fetches++;
    const char *reason = seat_fetch_snapshot(c, text,
                                             sizeof text);
    if (reason) {
        if (strcmp(c->seat_last_reason, reason) != 0) {
            snprintf(c->seat_last_reason,
                     sizeof c->seat_last_reason, "%s", reason);
            c->r_checks++; c->r_snapshot_refused++;
            printf("window-host: registry-snapshot refused "
                   "reason=%s source=seat-socket windows=%d "
                   "snapshot-refused=%d established=false\n",
                   reason, c->nwins, c->r_snapshot_refused);
        }
        return;
    }
    c->seat_last_reason[0] = 0;
    long gen = -1;
    const char *counts = strstr(text, "\nshell wins=");
    const char *gp = counts ? strstr(counts, " gen=") : NULL;
    if (gp) gen = strtol(gp + 5, NULL, 10);
    if (c->seat_gen_have && gen >= 0 && gen == c->seat_gen) {
        c->seat_unchanged++;
        return;
    }
    if (gen >= 0) {
        c->seat_gen = gen;
        c->seat_gen_have = 1;
    }
    c->r_checks++;
    apply_snapshot_text(c, text);
}
/* ---- live presenter: svc87 frame pull/paint per hwnd
 * over the same seat wire (mirror shell_bridge
 * frame_surfaces_from_seat/frame_pixels_from_seat +
 * vmci-seat svc87: payload version/verb/session/sid_len
 * + sid [+ hwnd/seq/checksum/reserved for verb 5
 * pull-pixels]; reply status + 24-byte header
 * version/accepted/verb/established-pinned-0/count/
 * text_len + render [+ pixel tail on accepted pull]).
 * Binding gate first every tick: svc86 snapshot fetched
 * and parsed again, armed tuple + markers must equal
 * the bound tuple exact or no svc87 traffic at all. */
#define SVC_FRAME 87
#define FRAME_MAX_BODY (4 + 24 + 16384 + FRAME_PIXEL_MAX)
struct frame_rec {
    unsigned long long hwnd, rail, seq, frames, dups;
    int x, y, w, h, format;
    long nonzero;
    unsigned checksum;
};
static void wr64le(unsigned char *p, unsigned long long v) {
    for (int i = 0; i < 8; i++) p[i] = (v >> (8 * i)) & 0xff;
}
/* One svc87 exchange. NULL + accepted/count/text filled
 * (pixel tail pointed into static body) on a well-shaped
 * reply, else refusal reason; transport failure closes
 * the stream so the next bounded poll reconnects. */
static const char *seat_frame_exchange(
        struct client *c, unsigned verb,
        const unsigned char *extra, size_t extra_len,
        int *accepted, unsigned *count, char *text,
        size_t text_cap, const unsigned char **tail,
        size_t *tail_len) {
    static unsigned char body[FRAME_MAX_BODY];
    *accepted = 0; *count = 0; *tail = NULL; *tail_len = 0;
    text[0] = 0;
    if (c->seat_fd < 0) {
        c->seat_fd = connect_seat(c->seat_addr);
        if (c->seat_fd < 0) return "seat-unreachable";
    }
    unsigned char req[8 + 16 + 128 + 24];
    size_t sid_len = strlen(c->bound_sid);
    size_t payload = 16 + sid_len + extra_len;
    wr32le(req, SVC_FRAME);
    wr32le(req + 4, (unsigned)payload);
    wr32le(req + 8, 1); /* FRAME_INPUT_VERSION */
    wr32le(req + 12, verb);
    wr32le(req + 16, (unsigned)c->bound_session);
    wr32le(req + 20, (unsigned)sid_len);
    memcpy(req + 24, c->bound_sid, sid_len);
    if (extra_len) memcpy(req + 24 + sid_len, extra, extra_len);
    const char *reason = NULL;
    unsigned char hdr[8];
    if (seat_send_all(c->seat_fd, req, 8 + payload) != 0 ||
        seat_recv_exact(c->seat_fd, hdr, sizeof hdr) != 0)
        reason = "seat-eof";
    uint32_t service = 0, length = 0;
    if (!reason) {
        service = rd32le(hdr);
        length = rd32le(hdr + 4);
        if (service != SVC_FRAME)
            reason = "seat-service-mismatch";
        else if (length > FRAME_MAX_BODY)
            reason = "seat-oversize-frame";
        else if (length &&
                 seat_recv_exact(c->seat_fd, body, length) != 0)
            reason = "seat-eof";
    }
    if (reason) {
        close(c->seat_fd); c->seat_fd = -1;
        return reason;
    }
    if (length < 4 + 24) return "seat-malformed-reply";
    if ((int32_t)rd32le(body) != 0) return "seat-status";
    const unsigned char *h = body + 4;
    uint32_t ver = rd32le(h), acc = rd32le(h + 4);
    uint32_t rverb = rd32le(h + 8), est = rd32le(h + 12);
    uint32_t cnt = rd32le(h + 16), tlen = rd32le(h + 20);
    if (ver != 1 || acc > 1 || rverb != verb || est != 0 ||
        length < 4 + 24 + tlen || tlen + 1 > text_cap)
        return "seat-malformed-reply";
    memcpy(text, h + 24, tlen);
    text[tlen] = 0;
    *tail = h + 24 + tlen;
    *tail_len = length - 4 - 24 - tlen;
    if (!strstr(text, "frame-input established=false") ||
        !strstr(text, "membrane pattern/container payload only") ||
        !strstr(text, "no real Windows window"))
        return "seat-malformed-reply";
    if (acc && (!strstr(text, "frame-input verb=") ||
                strstr(text, "frame-input refusal")))
        return "seat-malformed-reply";
    if (!acc && (!strstr(text, "frame-input refusal: ") ||
                 strstr(text, "frame-input verb=") ||
                 cnt != 0 || *tail_len != 0))
        return "seat-malformed-reply";
    if (acc && verb != 5 && *tail_len != 0)
        return "seat-malformed-reply";
    *accepted = (int)acc;
    *count = cnt;
    return NULL;
}
/* Seat refusal token exact from render, sanitized. */
static const char *frame_refusal_token(const char *text,
                                       char *buf, size_t cap) {
    const char *p = strstr(text, "frame-input refusal: ");
    if (!p) return "unknown";
    p += 21;
    size_t n = 0;
    while (p[n] && p[n] != '\n' && p[n] != ' ' && n + 1 < cap &&
           ((p[n] >= 'a' && p[n] <= 'z') ||
            (p[n] >= '0' && p[n] <= '9') || p[n] == '-'))
        n++;
    if (!n) return "unknown";
    memcpy(buf, p, n);
    buf[n] = 0;
    return buf;
}
/* svc87 verb 2 input queue: extra = hwnd/seq u64 +
 * kind/x/y/code/flags/reserved u32 (vmci-seat
 * encode_frame_input_request exact). NULL = seat
 * accepted count=1 verb=input; else refusal reason,
 * tok = seat refusal token when the seat answered. */
static const char *queue_seat_input(struct client *c,
        struct regwin *w, unsigned long long seq, int kind,
        int x, int y, int code, int flags,
        char *tok, size_t cap) {
    unsigned char extra[40];
    wr64le(extra, w->hwnd);
    wr64le(extra + 8, seq);
    wr32le(extra + 16, (unsigned)kind);
    wr32le(extra + 20, (unsigned)x);
    wr32le(extra + 24, (unsigned)y);
    wr32le(extra + 28, (unsigned)code);
    wr32le(extra + 32, (unsigned)flags);
    wr32le(extra + 36, 0);
    static char text[4096];
    int accepted = 0;
    unsigned count = 0;
    const unsigned char *tail = NULL;
    size_t tail_len = 0;
    const char *reason = seat_frame_exchange(
        c, 2, extra, sizeof extra, &accepted, &count,
        text, sizeof text, &tail, &tail_len);
    if (reason) return reason;
    if (!accepted) {
        frame_refusal_token(text, tok, cap);
        return "seat-refused";
    }
    /* seat accept count = queued total, not 1: pointer
     * first hid that; keyboard seq2 exposed it. Detail
     * line must echo this exact event + queued=count. */
    char want[160];
    snprintf(want, sizeof want,
             "input hwnd=%llu seq=%llu kind=%d x=%d y=%d "
             "code=%d flags=%d queued=%u",
             w->hwnd, seq, kind, x, y, code, flags, count);
    if (count < 1 ||
        !strstr(text, "frame-input verb=input") ||
        !strstr(text, want))
        return "seat-malformed-reply";
    return NULL;
}
static void frame_refuse_global(struct client *c,
                                const char *reason) {
    if (strcmp(c->frame_last_reason, reason) == 0) return;
    snprintf(c->frame_last_reason, sizeof c->frame_last_reason,
             "%s", reason);
    c->r_frame_refused++;
    printf("window-host: registry-frame refused hwnd=0 "
           "reason=%s seq=0 commits=%d refused=%d "
           "source=seat-svc87 established=false\n", reason,
           c->r_frame_commits, c->r_frame_refused);
}
static void frame_refuse_win(struct regwin *w,
                             const char *reason,
                             unsigned long long seq,
                             unsigned checksum) {
    struct client *c = w->c;
    if (w->live_state == 3 && w->live_seq == seq &&
        w->live_checksum == checksum &&
        strcmp(w->live_reason, reason) == 0)
        return;
    w->live_state = 3;
    w->live_seq = seq;
    w->live_checksum = checksum;
    snprintf(w->live_reason, sizeof w->live_reason, "%s", reason);
    w->f_refused++;
    c->r_frame_refused++;
    printf("window-host: registry-frame refused hwnd=%llu "
           "reason=%s seq=%llu commits=%d refused=%d "
           "last-seq=%llu source=seat-svc87 "
           "established=false\n", w->hwnd, reason, seq,
           w->f_commits, w->f_refused,
           w->have_frame ? w->f_seq : 0);
}
/* Parse svc87 snapshot render exact (mirror shell_bridge
 * parse_frame_snapshot): bound line equals bound tuple,
 * surface lines strict, duplicate/count mismatch refuse
 * whole seat-bad-frame-snapshot, nothing paints torn. */
static const char *parse_frame_snapshot(
        struct client *c, char *text, struct frame_rec *recs,
        int *nrecs, unsigned header_count) {
    *nrecs = 0;
    char want[512];
    snprintf(want, sizeof want,
             "snapshot bound sid=%s session=%ld profile=%s "
             "established=false", c->bound_sid,
             c->bound_session, c->bound_profile);
    int seen_bound = 0, seen_counts = 0;
    long want_surfaces = -1;
    char *save = NULL;
    char *line = strtok_r(text, "\n", &save);
    if (!line || strcmp(line, "frame-input verb=snapshot") != 0)
        return "seat-bad-frame-snapshot";
    while ((line = strtok_r(NULL, "\n", &save)) != NULL) {
        size_t ln = strlen(line);
        if (ln && line[ln - 1] == '\r') line[--ln] = 0;
        if (!ln) return "seat-bad-frame-snapshot";
        if (strncmp(line, "snapshot bound ", 15) == 0) {
            if (seen_bound || *nrecs)
                return "seat-bad-frame-snapshot";
            if (strcmp(line, want) != 0) return "binding-drift";
            seen_bound = 1;
            continue;
        }
        if (strncmp(line, "surface hwnd=", 13) == 0) {
            if (!seen_bound || *nrecs >= 128)
                return "seat-bad-frame-snapshot";
            struct frame_rec *r = &recs[*nrecs];
            char sumhex[16] = "";
            int consumed = 0;
            if (sscanf(line,
                       "surface hwnd=%llu rail_surface=%llu "
                       "seq=%llu geometry=%d,%d %dx%d "
                       "format=%d nonzero-pixels=%ld "
                       "checksum=%8[0-9a-f] frames=%llu "
                       "duplicates=%llu%n",
                       &r->hwnd, &r->rail, &r->seq, &r->x,
                       &r->y, &r->w, &r->h, &r->format,
                       &r->nonzero, sumhex, &r->frames,
                       &r->dups, &consumed) != 12 ||
                consumed != (int)ln || strlen(sumhex) != 8 ||
                r->hwnd < 1 || r->rail < 1 || r->seq < 1 ||
                r->w < 1 || r->w > 1024 || r->h < 1 ||
                r->h > 1024 ||
                (long)r->w * r->h * 4 > FRAME_PIXEL_MAX ||
                (r->format != 1 && r->format != 2) ||
                r->nonzero < 0 ||
                r->nonzero > (long)r->w * r->h ||
                r->frames < 1)
                return "seat-bad-frame-snapshot";
            r->checksum = (unsigned)strtoul(sumhex, NULL, 16);
            for (int i = 0; i < *nrecs; i++)
                if (recs[i].hwnd == r->hwnd)
                    return "seat-bad-frame-snapshot";
            (*nrecs)++;
            continue;
        }
        if (strncmp(line, "frame-input surfaces=", 21) == 0) {
            long queued, refused, gen;
            int consumed = 0;
            if (sscanf(line,
                       "frame-input surfaces=%ld "
                       "queued-input=%ld refused=%ld gen=%ld%n",
                       &want_surfaces, &queued, &refused,
                       &gen, &consumed) != 4 ||
                consumed != (int)ln || want_surfaces < 0 ||
                queued < 0 || refused < 0 || gen < 0)
                return "seat-bad-frame-snapshot";
            seen_counts = 1;
            continue;
        }
        if (strncmp(line, "frame-input established=false", 29) == 0)
            continue;
        return "seat-bad-frame-snapshot";
    }
    if (!seen_bound || !seen_counts ||
        want_surfaces != *nrecs ||
        header_count != (unsigned)*nrecs)
        return "seat-bad-frame-snapshot";
    return NULL;
}
/* Pull one surface's pixels verb 5 and paint it exact;
 * any drift/torn/malformed refuses whole, last good
 * frame kept, never fake/zero pixels. */
static void pull_and_paint(struct regwin *w,
                           struct frame_rec *r) {
    struct client *c = w->c;
    unsigned char extra[24];
    wr64le(extra, r->hwnd);
    wr64le(extra + 8, r->seq);
    wr32le(extra + 16, r->checksum);
    wr32le(extra + 20, 0);
    static char text[16384];
    int accepted = 0;
    unsigned count = 0;
    const unsigned char *tail = NULL;
    size_t tail_len = 0;
    const char *reason = seat_frame_exchange(
        c, 5, extra, sizeof extra, &accepted, &count, text,
        sizeof text, &tail, &tail_len);
    char tokbuf[48];
    if (!reason && !accepted)
        reason = frame_refusal_token(text, tokbuf, sizeof tokbuf);
    if (!reason && count != 1) reason = "seat-bad-frame-pixels";
    char want_bound[512];
    snprintf(want_bound, sizeof want_bound,
             "pull bound sid=%s session=%ld profile=%s "
             "established=false", c->bound_sid,
             c->bound_session, c->bound_profile);
    struct frame_rec got;
    long pixel_bytes = -1;
    int seen_pixels = 0, seen_bound = 0;
    if (!reason) {
        char *save = NULL;
        char *line = strtok_r(text, "\n", &save);
        if (!line ||
            strcmp(line, "frame-input verb=pull-pixels") != 0)
            reason = "seat-bad-frame-pixels";
        while (!reason &&
               (line = strtok_r(NULL, "\n", &save)) != NULL) {
            if (strncmp(line, "pull bound ", 11) == 0) {
                if (seen_bound || strcmp(line, want_bound) != 0)
                    reason = "binding-drift";
                seen_bound = 1;
                continue;
            }
            if (strncmp(line, "pixels hwnd=", 12) == 0) {
                char sumhex[16] = "";
                int consumed = 0;
                if (seen_pixels ||
                    sscanf(line,
                           "pixels hwnd=%llu rail_surface=%llu "
                           "seq=%llu geometry=%d,%d %dx%d "
                           "format=%d nonzero-pixels=%ld "
                           "checksum=%8[0-9a-f] "
                           "pixel-bytes=%ld%n",
                           &got.hwnd, &got.rail, &got.seq,
                           &got.x, &got.y, &got.w, &got.h,
                           &got.format, &got.nonzero, sumhex,
                           &pixel_bytes, &consumed) != 11 ||
                    consumed != (int)strlen(line) ||
                    strlen(sumhex) != 8)
                    reason = "seat-bad-frame-pixels";
                else {
                    got.checksum =
                        (unsigned)strtoul(sumhex, NULL, 16);
                    seen_pixels = 1;
                }
                continue;
            }
            if (strncmp(line, "frame-input surfaces=", 21) == 0 ||
                strncmp(line, "frame-input established=false",
                        29) == 0)
                continue;
            reason = "seat-bad-frame-pixels";
        }
        if (!reason && (!seen_bound || !seen_pixels))
            reason = "seat-bad-frame-pixels";
    }
    if (!reason &&
        (got.hwnd != r->hwnd || got.rail != r->rail ||
         got.seq != r->seq || got.x != r->x || got.y != r->y ||
         got.w != r->w || got.h != r->h ||
         got.format != r->format || got.nonzero != r->nonzero ||
         got.checksum != r->checksum ||
         pixel_bytes != (long)r->w * r->h * 4))
        reason = "pixel-drift";
    if (!reason && tail_len != (size_t)pixel_bytes)
        reason = "torn-frame";
    if (!reason) {
        unsigned h = 0x811c9dc5u;
        long nonzero = 0;
        for (long i = 0; i < pixel_bytes; i++) {
            h ^= tail[i];
            h *= 0x01000193u;
        }
        for (long i = 0; i < pixel_bytes; i += 4)
            if (tail[i] || tail[i + 1] || tail[i + 2])
                nonzero++;
        if (h != r->checksum || nonzero != r->nonzero)
            reason = "pixel-drift";
    }
    if (reason) {
        frame_refuse_win(w, reason, r->seq, r->checksum);
        return;
    }
    unsigned char *pixels = malloc((size_t)pixel_bytes);
    if (!pixels) {
        frame_refuse_win(w, "seat-bad-frame-pixels", r->seq,
                         r->checksum);
        return;
    }
    memcpy(pixels, tail, (size_t)pixel_bytes);
    free(w->f_pixels);
    w->f_seq = r->seq; w->f_w = r->w; w->f_h = r->h;
    w->f_format = r->format; w->f_nonzero = r->nonzero;
    w->f_checksum = r->checksum; w->f_pixels = pixels;
    w->have_frame = 1;
    w->f_dirty = 1;
    w->live_state = 1;
    w->live_seq = r->seq;
    w->live_checksum = r->checksum;
    w->live_reason[0] = 0;
    c->r_frame_pulls++;
    printf("window-host: registry-frame pulled hwnd=%llu "
           "seq=%llu geometry=%dx%d format=%d nonzero=%ld "
           "checksum=%08x pulls=%d source=seat-svc87 "
           "binding=bound established=false\n", w->hwnd,
           r->seq, r->w, r->h, r->format, r->nonzero,
           r->checksum, c->r_frame_pulls);
    if (w->configured) reg_present_frame(w);
}
/* Live presenter tick: revalidate svc86 armed binding
 * exact, svc87 snapshot, pull+paint changed visible
 * surfaces only. Min/hidden/grab/modal/popup coupling
 * and pointer routing unchanged (registry reconcile
 * owns surfaces; this only paints existing ones). */
static void check_seat_frames(struct client *c) {
    if (!c->bound_sid[0]) {
        frame_refuse_global(c, "unarmed-session");
        return;
    }
    static char text[65536];
    const char *reason = seat_fetch_snapshot(c, text,
                                             sizeof text);
    if (reason) {
        frame_refuse_global(c, reason);
        return;
    }
    struct snapwin wins[WL_MAX];
    int nwins = 0;
    char sid[128], profile[160];
    long session = 0, gen = -1;
    reason = parse_snapshot(text, wins, &nwins, sid, &session,
                            profile, &gen);
    if (!reason &&
        (strcmp(sid, c->bound_sid) != 0 ||
         session != c->bound_session ||
         strcmp(profile, c->bound_profile) != 0))
        reason = "binding-drift";
    if (reason) {
        frame_refuse_global(c, reason);
        return;
    }
    static char ftext[16384];
    int accepted = 0;
    unsigned count = 0;
    const unsigned char *tail = NULL;
    size_t tail_len = 0;
    reason = seat_frame_exchange(c, 4, NULL, 0, &accepted,
                                 &count, ftext, sizeof ftext,
                                 &tail, &tail_len);
    char tokbuf[48];
    if (!reason && !accepted)
        reason = frame_refusal_token(ftext, tokbuf,
                                     sizeof tokbuf);
    static struct frame_rec recs[128];
    int nrecs = 0;
    if (!reason)
        reason = parse_frame_snapshot(c, ftext, recs, &nrecs,
                                      count);
    if (reason) {
        frame_refuse_global(c, reason);
        return;
    }
    c->frame_last_reason[0] = 0;
    for (int i = 0; i < WL_MAX; i++) {
        struct regwin *w = &c->wins[i];
        if (!w->in_use || w->closed || w->minimized ||
            w->hidden)
            continue;
        struct frame_rec *r = NULL;
        for (int j = 0; j < nrecs; j++)
            if (recs[j].hwnd == w->hwnd) r = &recs[j];
        if (!r) {
            frame_refuse_win(w, "unknown-surface", 0, 0);
            continue;
        }
        if (w->have_frame && r->seq < w->f_seq) {
            frame_refuse_win(w, "stale-seq", r->seq,
                             r->checksum);
            continue;
        }
        if (w->have_frame && r->seq == w->f_seq &&
            r->checksum != w->f_checksum) {
            frame_refuse_win(w, "pixel-drift", r->seq,
                             r->checksum);
            continue;
        }
        if (w->have_frame && r->seq == w->f_seq) {
            if (w->live_state != 2 || w->live_seq != r->seq ||
                w->live_checksum != r->checksum) {
                w->live_state = 2;
                w->live_seq = r->seq;
                w->live_checksum = r->checksum;
                w->f_unchanged++;
                c->r_frame_unchanged++;
                printf("window-host: registry-frame unchanged "
                       "hwnd=%llu seq=%llu commits=%d "
                       "unchanged=%d source=seat-svc87 "
                       "established=false\n", w->hwnd, r->seq,
                       w->f_commits, w->f_unchanged);
            }
            continue;
        }
        pull_and_paint(w, r);
    }
}
static void check_registry(struct client *c) {
    if (c->seat_addr) {
        check_seat_snapshot(c);
        /* One pixel source: pixel dir set = recorded
         * handoff files; unset = live svc87 presenter. */
        if (!c->pixel_dir) check_seat_frames(c);
    } else check_snapshot_file(c);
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
    (void)p; (void)s;
    struct client *c = d;
    c->ptr_inside = 1;
    c->ptr_win = NULL;
    if (c->registry_mode) {
        for (int i = 0; i < WL_MAX; i++)
            if (c->wins[i].in_use &&
                c->wins[i].surface == sf)
                c->ptr_win = &c->wins[i];
        printf("window-host: registry-pointer enter hwnd=%llu "
               "%d,%d established=false\n",
               c->ptr_win ? c->ptr_win->hwnd : 0,
               wl_fixed_to_int(x), wl_fixed_to_int(y));
    }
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
    c->ptr_win = NULL;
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
    if (c->registry_mode && c->ptr_held && c->ptr_win)
        record_reg_pointer(c, c->ptr_win, "real", 1, c->ptr_x,
                           c->ptr_y, 0, 0);
    printf("window-host: pointer motion %d,%d (WM_MOUSEMOVE)\n",
           wl_fixed_to_int(x), wl_fixed_to_int(y));
}
static void ptr_button(void *d, struct wl_pointer *p, uint32_t s,
                       uint32_t t, uint32_t btn, uint32_t state) {
    (void)p; (void)t;
    struct client *c = d;
    c->last_input_serial = s;
    printf("window-host: pointer button 0x%x %s\n", btn,
           state ? "down" : "up");
    if (c->registry_mode) {
        int code = btn == 0x110 ? 0 : btn == 0x111 ? 1 :
                   btn == 0x112 ? 2 : -1;
        c->ptr_held = state ? 1 : 0;
        if (code < 0 || !c->ptr_inside || !c->ptr_win) {
            c->ptr_refused++;
            printf("window-host: registry-pointer refused "
                   "source=real hwnd=%llu reason=%s "
                   "records=%d pointer-refused=%d "
                   "established=false\n",
                   c->ptr_win ? c->ptr_win->hwnd : 0,
                   code < 0 ? "bad-button" :
                   "outside-surface", c->ptr_records,
                   c->ptr_refused);
        } else
            record_reg_pointer(c, c->ptr_win, "real", 2,
                               c->ptr_x, c->ptr_y, code,
                               state ? 1 : 2);
    }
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
    (void)k; (void)s; (void)keys;
    struct client *c = d;
    unsigned long long hwnd = 0;
    c->kbd_win = NULL;
    if (c->registry_mode)
        for (int i = 0; i < WL_MAX; i++)
            if (c->wins[i].in_use &&
                c->wins[i].surface == sf) {
                c->kbd_win = &c->wins[i];
                hwnd = c->wins[i].hwnd;
            }
    printf("window-host: keyboard enter hwnd=%llu "
           "(WM_SETFOCUS) established=false\n", hwnd);
}
static void kbd_leave(void *d, struct wl_keyboard *k, uint32_t s,
                      struct wl_surface *sf) {
    (void)k; (void)s;
    struct client *c = d;
    if (c->kbd_win && c->kbd_win->surface == sf)
        c->kbd_win = NULL;
    printf("window-host: keyboard leave (WM_KILLFOCUS) "
           "established=false\n");
}
static void kbd_key(void *d, struct wl_keyboard *k, uint32_t s,
                    uint32_t t, uint32_t key, uint32_t state) {
    (void)k; (void)t;
    struct client *c = d;
    c->last_input_serial = s;
    printf("window-host: key %u %s\n", key, state ? "down" : "up");
    if (c->registry_mode)
        record_reg_key(c, c->kbd_win, "real", (int)key,
                       state ? 1 : 0);
}
static void kbd_mods(void *d, struct wl_keyboard *k, uint32_t s,
                     uint32_t dep, uint32_t lat, uint32_t lock,
                     uint32_t grp) {
    (void)k; (void)s;
    struct client *c = d;
    /* xkb masks recorded/logged raw: bit order is
     * keymap-defined, modifier keys themselves queue
     * as VKs via kbd_key, nothing decoded or faked. */
    c->kbd_mods_dep = dep;
    c->kbd_mods_lat = lat;
    c->kbd_mods_lock = lock;
    c->kbd_mods_grp = grp;
    printf("window-host: keyboard modifiers hwnd=%llu "
           "depressed=%u latched=%u locked=%u group=%u "
           "established=false\n",
           c->kbd_win ? c->kbd_win->hwnd : 0,
           dep, lat, lock, grp);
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

static int count_kind(struct client *c, int kind) {
    int n = 0;
    for (int i = 0; i < WL_MAX; i++)
        if (c->wins[i].in_use && c->wins[i].kind == kind) n++;
    return n;
}
int main(int argc, char **argv) {
    int once = 0, timeout_ms = 5000;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--once")) once = 1;
        else timeout_ms = atoi(argv[i]);
    }
    setvbuf(stdout, NULL, _IOLBF, 0);
    struct client c = { .width = 640, .height = 480,
                        .poll_ms = 100, .seat_fd = -1 };
    c.pixel_path = getenv("RT_FRAME_PIXEL_FILE");
    c.pointer_path = getenv("RT_FRAME_POINTER_FILE");
    const char *einterval = getenv("RT_FRAME_RELOAD_INTERVAL_MS");
    const char *ehook = getenv("RT_FRAME_POINTER_TEST");
    c.snapshot_path = getenv("RT_WINDOW_HOST_SNAPSHOT_FILE");
    c.seat_addr = getenv("RT_WINDOW_HOST_SEAT_ADDR");
    c.pixel_dir = getenv("RT_WINDOW_HOST_PIXEL_DIR");
    const char *erhook = getenv("RT_WINDOW_HOST_POINTER_TEST");
    const char *ekhook = getenv("RT_WINDOW_HOST_KEY_TEST");
    if (c.pixel_path && *c.pixel_path) c.frame_mode = 1;
    if (c.snapshot_path && *c.snapshot_path) c.registry_mode = 1;
    if (c.seat_addr && *c.seat_addr) c.registry_mode = 1;
    if (c.snapshot_path && *c.snapshot_path &&
        c.seat_addr && *c.seat_addr) {
        die_plain("RT_WINDOW_HOST_SNAPSHOT_FILE and "
                  "RT_WINDOW_HOST_SEAT_ADDR both set; "
                  "refusing");
        return 1;
    }
    if (c.seat_addr && *c.seat_addr) {
        const char *colon = strrchr(c.seat_addr, ':');
        long port = colon ? strtol(colon + 1, NULL, 10) : 0;
        int bad = !colon || colon == c.seat_addr ||
                  port < 1 || port > 65535;
        if (colon)
            for (const char *p = colon + 1; *p; p++)
                if (*p < '0' || *p > '9') bad = 1;
        if (bad || strchr(c.seat_addr, ' ')) {
            die_plain("RT_WINDOW_HOST_SEAT_ADDR bad (want "
                      "host:port); refusing");
            return 1;
        }
    } else c.seat_addr = NULL;
    if (c.frame_mode && c.registry_mode) {
        die_plain("RT_FRAME_PIXEL_FILE and registry mode "
                  "(RT_WINDOW_HOST_SNAPSHOT_FILE/SEAT_ADDR) "
                  "both set; refusing");
        return 1;
    }
    if ((c.pixel_dir && !c.registry_mode) ||
        (erhook && !c.registry_mode) ||
        (ekhook && !c.registry_mode)) {
        die_plain("RT_WINDOW_HOST_PIXEL_DIR/POINTER_TEST "
                  "without RT_WINDOW_HOST_SNAPSHOT_FILE/"
                  "SEAT_ADDR; "
                  "refusing");
        return 1;
    }
    if ((c.pointer_path && !c.frame_mode && !c.registry_mode) ||
        (einterval && !c.frame_mode && !c.registry_mode) ||
        (ehook && !c.frame_mode)) {
        die_plain("RT_FRAME_POINTER_FILE/RELOAD_INTERVAL_MS/"
                  "POINTER_TEST without RT_FRAME_PIXEL_FILE; "
                  "refusing");
        return 1;
    }
    if (erhook) {
        int consumed = 0;
        if ((!c.pointer_path &&
             !(c.seat_addr && !c.pixel_dir)) ||
            sscanf(erhook, "%llu,%d,%d%n", &c.rhook_hwnd,
                   &c.rhook_x, &c.rhook_y, &consumed) != 3 ||
            consumed != (int)strlen(erhook) ||
            c.rhook_hwnd < 1) {
            die_plain("RT_WINDOW_HOST_POINTER_TEST bad (want "
                      "hwnd,x,y and RT_FRAME_POINTER_FILE "
                      "or live seat); "
                      "refusing");
            return 1;
        }
        c.rhook_have = 1;
    }
    if (ekhook) {
        /* hwnd,evdev,state[;...] live-seat mode only:
         * keyboard has no file sink, one sink exact. */
        int bad = !(c.seat_addr && !c.pixel_dir);
        const char *p = ekhook;
        while (!bad && *p) {
            int consumed = 0;
            unsigned long long hw;
            int ev, st;
            if (c.nkhook >= 8 ||
                sscanf(p, "%llu,%d,%d%n", &hw, &ev, &st,
                       &consumed) != 3 ||
                hw < 1 || ev < 1 || ev > 1023 ||
                (st != 0 && st != 1)) {
                bad = 1;
                break;
            }
            c.khook_hwnd[c.nkhook] = hw;
            c.khook_evdev[c.nkhook] = ev;
            c.khook_state[c.nkhook] = st;
            c.nkhook++;
            p += consumed;
            if (*p == ';') p++;
            else if (*p) bad = 1;
        }
        if (bad || !c.nkhook) {
            die_plain("RT_WINDOW_HOST_KEY_TEST bad (want "
                      "hwnd,evdev,state[;...] and live "
                      "seat); refusing");
            return 1;
        }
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
    if (c.registry_mode)
        printf("window-host: registry mode %s=%s "
               "pixel-dir=%s pointer-file=%s poll-ms=%d "
               "frame-source=%s established=false\n",
               c.seat_addr ? "seat-addr" : "snapshot-file",
               c.seat_addr ? c.seat_addr : c.snapshot_path,
               c.pixel_dir ? c.pixel_dir : "none",
               c.pointer_path ? c.pointer_path : "none",
               c.poll_ms,
               c.seat_addr && !c.pixel_dir ? "seat-svc87-live"
               : c.pixel_dir ? "pixel-dir" : "none");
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
    if (c.registry_mode) {
        check_registry(&c);
        wl_display_roundtrip(c.display);
        for (int i = 0; i < WL_MAX; i++)
            if (c.wins[i].in_use) reg_check_pixel(&c.wins[i]);
        wl_display_roundtrip(c.display);
    } else {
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
    }

    if (once) {
        wl_display_roundtrip(c.display);
        if (c.frame_mode) {
            check_pixel_file(&c);
            if (c.f_dirty && c.configured) present_frame(&c);
            wl_display_roundtrip(c.display);
        }
        if (c.registry_mode) {
            check_registry(&c);
            for (int i = 0; i < WL_MAX; i++)
                if (c.wins[i].in_use)
                    reg_check_pixel(&c.wins[i]);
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
            if (c.registry_mode) {
                check_registry(&c);
                for (int i = 0; i < WL_MAX; i++)
                    if (c.wins[i].in_use)
                        reg_check_pixel(&c.wins[i]);
            }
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
    if (c.registry_mode) {
        if (c.rhook_have && !c.rhook_done) {
            c.rhook_done = 1;
            printf("window-host: registry-pointer-test-hook "
                   "scripted=1 real=0 hwnd=%llu x=%d y=%d "
                   "established=false\n", c.rhook_hwnd,
                   c.rhook_x, c.rhook_y);
            record_reg_pointer(&c, reg_find(&c, c.rhook_hwnd),
                               "test-hook", 2, c.rhook_x,
                               c.rhook_y, 0, 1);
        }
        if (c.nkhook && !c.khook_done) {
            c.khook_done = 1;
            printf("window-host: registry-key-test-hook "
                   "scripted=1 real=0 keys=%d "
                   "established=false\n", c.nkhook);
            for (int i = 0; i < c.nkhook; i++)
                record_reg_key(&c,
                               reg_find(&c, c.khook_hwnd[i]),
                               "test-hook", c.khook_evdev[i],
                               c.khook_state[i]);
        }
        if (c.seat_addr) {
            printf("window-host: registry-seat done "
                   "fetches=%d unchanged=%d last-gen=%ld "
                   "established=false\n", c.seat_fetches,
                   c.seat_unchanged,
                   c.seat_gen_have ? c.seat_gen : -1);
            if (!c.pixel_dir)
                printf("window-host: registry-frame-seat "
                       "done pulls=%d commits=%d refused=%d "
                       "unchanged=%d input-queued=%d "
                       "input-refused=%d source=seat-svc87 "
                       "established=false\n",
                       c.r_frame_pulls, c.r_frame_commits,
                       c.r_frame_refused,
                       c.r_frame_unchanged,
                       c.r_input_queued,
                       c.r_input_refused);
            if (c.seat_fd >= 0) close(c.seat_fd);
        }
        printf("window-host: registry-mode done checks=%d "
               "windows=%d created=%d destroyed=%d "
               "retitled=%d focus-changes=%d "
               "snapshot-refused=%d frame-commits=%d "
               "frame-refused=%d pointer-records=%d "
               "pointer-refused=%d popups=%d owned=%d "
               "popup-deferred=%d reparented=%d "
               "established=false\n",
               c.r_checks, c.nwins, c.r_created,
               c.r_destroyed, c.r_retitled,
               c.r_focus_changes, c.r_snapshot_refused,
               c.r_frame_commits, c.r_frame_refused,
               c.ptr_records, c.ptr_refused,
               count_kind(&c, 2), count_kind(&c, 1),
               c.r_popup_deferred, c.r_reparented);
        int any_configured = 0;
        for (int pass = 2; pass >= 0; pass--)
            for (int i = 0; i < WL_MAX; i++)
                if (c.wins[i].in_use &&
                    c.wins[i].kind == pass) {
                    any_configured |= c.wins[i].configured;
                    struct regwin *w = &c.wins[i];
                    if (w->deco)
                        zxdg_toplevel_decoration_v1_destroy(
                            w->deco);
                    if (w->popup) xdg_popup_destroy(w->popup);
                    if (w->toplevel)
                        xdg_toplevel_destroy(w->toplevel);
                    xdg_surface_destroy(w->xdg_surface);
                    wl_surface_destroy(w->surface);
                    free(w->f_pixels);
                }
        wl_registry_destroy(reg);
        wl_display_disconnect(c.display);
        /* zero windows is a valid bound state (all refused
         * snapshots also land here, counted exact above) */
        return (c.nwins == 0 || any_configured) ? 0 : 3;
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
