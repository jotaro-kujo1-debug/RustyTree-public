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

static void present(struct client *c) {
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
    if (w > 0) c->width = w;
    if (h > 0) c->height = h;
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
    (void)d; (void)p; (void)s; (void)sf;
    printf("window-host: pointer enter %d,%d\n",
           wl_fixed_to_int(x), wl_fixed_to_int(y));
}
static void ptr_leave(void *d, struct wl_pointer *p, uint32_t s,
                      struct wl_surface *sf) {
    (void)d; (void)p; (void)s; (void)sf;
    printf("window-host: pointer leave\n");
}
static void ptr_motion(void *d, struct wl_pointer *p, uint32_t t,
                       wl_fixed_t x, wl_fixed_t y) {
    (void)d; (void)p; (void)t;
    printf("window-host: pointer motion %d,%d (WM_MOUSEMOVE)\n",
           wl_fixed_to_int(x), wl_fixed_to_int(y));
}
static void ptr_button(void *d, struct wl_pointer *p, uint32_t s,
                       uint32_t t, uint32_t btn, uint32_t state) {
    (void)d; (void)p; (void)s; (void)t;
    printf("window-host: pointer button 0x%x %s\n", btn,
           state ? "down" : "up");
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
    struct client c = { .width = 640, .height = 480 };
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
            int r = poll(&pfd, 1, 100);
            if (r > 0) wl_display_read_events(c.display);
            else wl_display_cancel_read(c.display);
            wl_display_dispatch_pending(c.display);
            struct timespec now;
            clock_gettime(CLOCK_MONOTONIC, &now);
            long elapsed = (now.tv_sec - start.tv_sec) * 1000 +
                           (now.tv_nsec - start.tv_nsec) / 1000000;
            if (timeout_ms > 0 && elapsed >= timeout_ms) break;
        }
        printf("window-host: loop done frames=%d closed=%d\n",
               c.frames, c.closed);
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
