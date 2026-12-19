/* wayland_backend.h — LSW 2D backend interface (Wayland direct, no Raven). */
#ifndef LSW_WAYLAND_BACKEND_H
#define LSW_WAYLAND_BACKEND_H
#include <stdint.h>
#include <pixman-1/pixman.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Init the Wayland connection + event thread. 0 ok, -1 fail. */
int lsw_wl_init(void);

/* CreateWindowExW -> wl_surface + xdg_toplevel. Returns window (HWND). */
void *lsw_wl_create_window(const uint16_t *wnd_name, int x, int y, int w, int h);

/* Set the toplevel title on an existing window (SetWindowTextW path).
 * hwnd is the lsw_wl_window* returned by lsw_wl_create_window;
 * title is UTF-16. No-op if the window is not ours. */
void lsw_wl_set_title(void *hwnd, const uint16_t *title);

/* Register the close callback: compositor close (X button) -> cb(hwnd).
 * The callback runs on the backend event thread. */
void lsw_wl_set_close_callback(void (*cb)(void *hwnd));

/* Window size. Returns 1 ok, 0 if hwnd is not one of our windows. */
int lsw_wl_window_size(void *hwnd, int *w, int *h);

/* ShowWindow. cmd 0 = hide, else show. Returns 1 ok. */
int lsw_wl_show_window(void *hwnd, int cmd);

/* DestroyWindow. Returns 1 ok. */
int lsw_wl_destroy_window(void *hwnd);

/* BeginPaint -> shm buffer + pixman surface. Returns DC (HDC). */
void *lsw_wl_begin_paint(void *hwnd);

/* EndPaint -> attach + commit. Returns 1 ok. */
int lsw_wl_end_paint(void *hdc);

/* GDI Draw* helpers: pixman image + size for a DC. */
pixman_image_t *lsw_wl_dc_pix(void *hdc);
void lsw_wl_dc_size(void *hdc, int *w, int *h);

#ifdef __cplusplus
}
#endif
#endif
