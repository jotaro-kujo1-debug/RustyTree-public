/* user32_wl.h — window-table helpers that user32_x11.c provides for
 * user32_api.c. Only visible when LSW_HAVE_X11 is defined (i.e. the
 * Wayland backend is compiled in). */
#ifndef LSW_USER32_WL_H
#define LSW_USER32_WL_H
#include <stdint.h>

int lsw_wlwin_is_window(void *hwnd);
int lsw_wlwin_is_visible(void *hwnd);
int lsw_wlwin_size(void *hwnd, int *w, int *h);
void lsw_wlwin_set_title(void *hwnd, const uint16_t *title);
int lsw_wlwin_get_title(void *hwnd, uint16_t *buf, int max);
intptr_t lsw_wlwin_get_long(void *hwnd, int idx);
void lsw_wlwin_set_long(void *hwnd, int idx, intptr_t val);
void *lsw_wlwin_find_by_title_w(const uint16_t *title);
void *lsw_wlwin_find_by_title_a(const char *title);
void *lsw_wlwin_foreground(void);

#endif
