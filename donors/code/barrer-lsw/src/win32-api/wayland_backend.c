/* wayland_backend.c — LSW 2D backend: USER32/GDI straight to Wayland.
 * No Raven, no IPC, no socket. LSW is the Wayland client.
 * CreateWindowExW -> wl_surface + xdg_toplevel.
 * BeginPaint -> wl_shm_buffer (pixman surface W*H*4). GDI Draw* -> pixman.
 * EndPaint -> wl_surface.attach(buffer) + wl_surface.commit.
 * Step 1: empty window on screen. Step 2: text. Step 3: full GDI.
 */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <sys/mman.h>
#include <wayland-client.h>
#include <pixman-1/pixman.h>
#include "xdg-shell-client-protocol.h"
#include "wayland_backend.h"

/* ---- globals ---- */
static struct wl_display *g_display;
static struct wl_registry *g_registry;
static struct wl_compositor *g_compositor;
static struct wl_shm *g_shm;
static struct xdg_wm_base *g_wm_base;
static pthread_t g_ev_thread;
static int g_ev_running;
static int g_wl_fd = -1;

/* ---- window ---- */
struct lsw_wl_window {
    struct wl_surface *surface;
    struct xdg_surface *xdg_surface;
    struct xdg_toplevel *toplevel;
    struct wl_shm_pool *pool;
    struct wl_buffer *buffer;
    pixman_image_t *pix;
    void *shm_data;
    int w, h;
    int shown;
    char title[256];
    struct lsw_wl_window *next;
};
static struct lsw_wl_window *g_windows;
static pthread_mutex_t g_win_lock = PTHREAD_MUTEX_INITIALIZER;

/* Close callback registered by the USER32 layer (X button -> WM_CLOSE). */
static void (*g_close_cb)(void *hwnd);

/* Find one of our windows by its HWND value (the lsw_wl_window*).
 * Caller must hold g_win_lock. */
static struct lsw_wl_window *win_find_locked(void *hwnd)
{
    struct lsw_wl_window *w;
    for (w = g_windows; w; w = w->next)
        if (w == hwnd)
            return w;
    return NULL;
}

struct lsw_wl_dc {
    struct lsw_wl_window *win;
    pixman_image_t *pix;
};

/* ---- registry ---- */
static void registry_global(void *data, struct wl_registry *reg,
    uint32_t name, const char *interface, uint32_t version)
{
    (void)data; (void)version;
    if (!strcmp(interface, wl_compositor_interface.name))
        g_compositor = wl_registry_bind(reg, name, &wl_compositor_interface, 4);
    else if (!strcmp(interface, wl_shm_interface.name))
        g_shm = wl_registry_bind(reg, name, &wl_shm_interface, 1);
    else if (!strcmp(interface, xdg_wm_base_interface.name))
        g_wm_base = wl_registry_bind(reg, name, &xdg_wm_base_interface, 1);
}
static void registry_global_remove(void *data, struct wl_registry *reg, uint32_t name)
{ (void)data; (void)reg; (void)name; }
static const struct wl_registry_listener g_reg_listener = {
    .global = registry_global, .global_remove = registry_global_remove,
};

static void xdg_ping(void *data, struct xdg_wm_base *base, uint32_t serial)
{ (void)data; xdg_wm_base_pong(base, serial); }
static const struct xdg_wm_base_listener g_wm_listener = { .ping = xdg_ping };

static void *event_thread(void *arg)
{
    (void)arg;
    while (g_ev_running) {
        struct pollfd pfd = { .fd = g_wl_fd, .events = POLLIN };
        int r = poll(&pfd, 1, 100);
        if (r > 0 && (pfd.revents & POLLIN))
            wl_display_dispatch(g_display);
        else
            wl_display_dispatch_pending(g_display);
    }
    return NULL;
}

int lsw_wl_init(void)
{
    if (g_display) return 0;
    g_display = wl_display_connect(NULL);
    if (!g_display) return -1;
    g_registry = wl_display_get_registry(g_display);
    wl_registry_add_listener(g_registry, &g_reg_listener, NULL);
    wl_display_roundtrip(g_display);
    if (!g_compositor || !g_shm || !g_wm_base) return -1;
    xdg_wm_base_add_listener(g_wm_base, &g_wm_listener, NULL);
    g_wl_fd = wl_display_get_fd(g_display);
    g_ev_running = 1;
    if (pthread_create(&g_ev_thread, NULL, event_thread, NULL) != 0)
        return -1;
    return 0;
}

static void toplevel_configure(void *data, struct xdg_toplevel *t, int32_t w, int32_t h, struct wl_array *states)
{
    (void)data; (void)t; (void)states;
    struct lsw_wl_window *win = data;
    if (w > 0) win->w = w;
    if (h > 0) win->h = h;
}
static void toplevel_close(void *data, struct xdg_toplevel *t)
{
    (void)t;
    struct lsw_wl_window *win = data;
    if (g_close_cb && win)
        g_close_cb(win);
}
static const struct xdg_toplevel_listener g_toplevel_listener = {
    .configure = toplevel_configure, .close = toplevel_close,
};
static void xdg_surface_configure(void *data, struct xdg_surface *s, uint32_t serial)
{
    (void)data; xdg_surface_ack_configure(s, serial);
}
static const struct xdg_surface_listener g_xdg_surface_listener = {
    .configure = xdg_surface_configure,
};

/* CreateWindowExW -> wl_surface + xdg_toplevel. Returns window (as HWND). */
void *lsw_wl_create_window(const uint16_t *wnd_name, int x, int y, int w, int h)
{
    (void)x; (void)y;
    if (lsw_wl_init() != 0) return NULL;
    if (w <= 0) w = 640;
    if (h <= 0) h = 480;
    struct lsw_wl_window *win = calloc(1, sizeof(*win));
    if (!win) return NULL;
    win->w = w; win->h = h;
    /* title: UTF-16 -> UTF-8 (ASCII fast path, rest -> '?') */
    if (wnd_name) {
        int i;
        for (i = 0; i < 255 && wnd_name[i]; i++)
            win->title[i] = (wnd_name[i] < 128) ? (char)wnd_name[i] : '?';
        win->title[i] = 0;
    } else {
        strcpy(win->title, "RustyTree");
    }
    win->surface = wl_compositor_create_surface(g_compositor);
    win->xdg_surface = xdg_wm_base_get_xdg_surface(g_wm_base, win->surface);
    xdg_surface_add_listener(win->xdg_surface, &g_xdg_surface_listener, win);
    win->toplevel = xdg_surface_get_toplevel(win->xdg_surface);
    xdg_toplevel_add_listener(win->toplevel, &g_toplevel_listener, win);
    xdg_toplevel_set_title(win->toplevel, win->title);
    xdg_toplevel_set_app_id(win->toplevel, "rustytree");
    wl_surface_commit(win->surface);
    wl_display_flush(g_display);
    pthread_mutex_lock(&g_win_lock);
    win->next = g_windows; g_windows = win;
    pthread_mutex_unlock(&g_win_lock);
    return win;
}

int lsw_wl_show_window(void *hwnd, int cmd)
{
    struct lsw_wl_window *win = hwnd;
    if (!win) return 0;
    /* SW_HIDE = 0. xdg has no hide; hide = destroy surface content by
     * committing an empty (0-size) buffer is wrong; for now hide is a
     * no-op that keeps the window, show commits. */
    if (cmd == 0) { win->shown = 0; return 1; }
    win->shown = 1;
    wl_surface_commit(win->surface);
    wl_display_flush(g_display);
    return 1;
}

/* SetWindowTextW path: retitle the toplevel and commit so the
 * compositor picks the new title up. */
void lsw_wl_set_title(void *hwnd, const uint16_t *title)
{
    char utf8[256];
    int i;

    if (!hwnd || !title) return;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_wl_window *win = win_find_locked(hwnd);
    if (!win) { pthread_mutex_unlock(&g_win_lock); return; }
    for (i = 0; i < 255 && title[i]; i++)
        utf8[i] = (title[i] < 128) ? (char)title[i] : '?';
    utf8[i] = 0;
    memcpy(win->title, utf8, (size_t)i + 1);
    xdg_toplevel_set_title(win->toplevel, win->title);
    wl_surface_commit(win->surface);
    wl_display_flush(g_display);
    pthread_mutex_unlock(&g_win_lock);
}

void lsw_wl_set_close_callback(void (*cb)(void *hwnd))
{
    g_close_cb = cb;
}

int lsw_wl_window_size(void *hwnd, int *w, int *h)
{
    int r = 0;
    if (!hwnd) return 0;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_wl_window *win = win_find_locked(hwnd);
    if (win) {
        if (w) *w = win->w;
        if (h) *h = win->h;
        r = 1;
    }
    pthread_mutex_unlock(&g_win_lock);
    return r;
}

int lsw_wl_destroy_window(void *hwnd)
{
    struct lsw_wl_window *win = hwnd;
    if (!win) return 0;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_wl_window **p = &g_windows;
    while (*p && *p != win) p = &(*p)->next;
    if (*p) *p = win->next;
    pthread_mutex_unlock(&g_win_lock);
    if (win->buffer) wl_buffer_destroy(win->buffer);
    if (win->pool) wl_shm_pool_destroy(win->pool);
    if (win->pix) pixman_image_unref(win->pix);
    if (win->shm_data) munmap(win->shm_data, (size_t)win->w * win->h * 4);
    if (win->toplevel) xdg_toplevel_destroy(win->toplevel);
    if (win->xdg_surface) xdg_surface_destroy(win->xdg_surface);
    if (win->surface) wl_surface_destroy(win->surface);
    free(win);
    return 1;
}

/* BeginPaint -> shm buffer + pixman surface. Returns DC (as HDC). */
void *lsw_wl_begin_paint(void *hwnd)
{
    struct lsw_wl_window *win = hwnd;
    if (!win) return NULL;
    int w = win->w, h = win->h;
    int stride = w * 4;
    int size = stride * h;
    int fd = -1;
    /* memfd for the shm pool */
    fd = memfd_create("lsw-shm", MFD_CLOEXEC);
    if (fd < 0) return NULL;
    if (ftruncate(fd, size) != 0) { close(fd); return NULL; }
    void *data = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (data == MAP_FAILED) { close(fd); return NULL; }
    memset(data, 0, size);
    struct wl_shm_pool *pool = wl_shm_create_pool(g_shm, fd, size);
    struct wl_buffer *buf = wl_shm_pool_create_buffer(pool, 0, w, h, stride,
        WL_SHM_FORMAT_ARGB8888);
    pixman_image_t *pix = pixman_image_create_bits(PIXMAN_a8r8g8b8, w, h,
        (uint32_t*)data, stride);
    if (!pix) { wl_buffer_destroy(buf); wl_shm_pool_destroy(pool);
        munmap(data, size); close(fd); return NULL; }
    /* drop the old buffer */
    if (win->buffer) wl_buffer_destroy(win->buffer);
    if (win->pool) wl_shm_pool_destroy(win->pool);
    if (win->pix) pixman_image_unref(win->pix);
    if (win->shm_data) munmap(win->shm_data, (size_t)win->w * win->h * 4);
    win->pool = pool; win->buffer = buf; win->pix = pix; win->shm_data = data;
    close(fd);
    struct lsw_wl_dc *dc = calloc(1, sizeof(*dc));
    if (!dc) return NULL;
    dc->win = win; dc->pix = pix;
    return dc;
}

int lsw_wl_end_paint(void *hdc)
{
    struct lsw_wl_dc *dc = hdc;
    if (!dc || !dc->win) return 0;
    struct lsw_wl_window *win = dc->win;
    wl_surface_attach(win->surface, win->buffer, 0, 0);
    wl_surface_damage(win->surface, 0, 0, win->w, win->h);
    wl_surface_commit(win->surface);
    wl_display_flush(g_display);
    free(dc);
    return 1;
}

/* GDI Draw* -> pixman ops on the DC pixman surface (Step 2/3). */
pixman_image_t *lsw_wl_dc_pix(void *hdc)
{
    struct lsw_wl_dc *dc = hdc;
    return dc ? dc->pix : NULL;
}
void lsw_wl_dc_size(void *hdc, int *w, int *h)
{
    struct lsw_wl_dc *dc = hdc;
    if (!dc || !dc->win) { *w = 0; *h = 0; return; }
    *w = dc->win->w; *h = dc->win->h;
}
