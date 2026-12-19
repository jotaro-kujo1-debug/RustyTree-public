/*
 * user32_x11.c — LSW GUI backend: USER32/GDI on Wayland.
 *
 * The file is named user32_x11.c for historical reasons (the Makefile's
 * LSW_HAVE_X11 gate), but the backend is Wayland, not X11. All window
 * management, message loop, and GDI drawing go through wayland_backend.c
 * (wl_surface + xdg_toplevel + wl_shm + pixman). No X11 calls anywhere.
 *
 * What: real implementations for the functions declared extern in
 * user32_api.c under #ifdef LSW_HAVE_X11. When this file is in the tree
 * the Makefile defines LSW_HAVE_X11 and the no-X11 stubs in user32_api.c
 * are excluded, so these definitions are the ones the export table uses.
 *
 * How: class table (RegisterClassEx stores WNDPROC, returns a real atom),
 * window table (HWND = lsw_wl_window*), a thread-safe message queue
 * (GetMessage blocks on a condvar, PostMessage signals it, the Wayland
 * close callback posts WM_CLOSE), and a DC that wraps the backend's
 * shm/pixman buffer so GDI drawing lands in the Wayland surface.
 *
 * Text is drawn as solid 8x16 blocks per character for now (position and
 * length are correct, glyphs are not). Real font rendering (FreeType) is
 * the next step after the window itself displays.
 */

#define _GNU_SOURCE
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <pthread.h>
#include <pixman-1/pixman.h>
#include "win32_api.h"
#include "lsw_log.h"
#include "wayland_backend.h"
#include "user32_wl.h"

/* ---- Windows type aliases (match user32_api.c) ---- */
typedef uint32_t DWORD;
typedef uint16_t WORD;
typedef uint8_t  BYTE;
typedef int32_t  BOOL;
typedef int32_t  LONG;
typedef void*    HANDLE;
typedef void*    HWND;
typedef void*    HINSTANCE;
typedef void*    HDC;
typedef void*    HGDIOBJ;
typedef void*    HBITMAP;
typedef void*    HBRUSH;
typedef void*    HFONT;
typedef void*    HPEN;
typedef void*    HRGN;
typedef void*    HICON;
typedef void*    HCURSOR;
typedef void*    HMENU;
typedef void*    HMONITOR;
typedef uint64_t WPARAM;
typedef int64_t  LPARAM;
typedef int64_t  LRESULT;
typedef uint32_t COLORREF;
typedef LRESULT (__attribute__((ms_abi)) *WNDPROC)(HWND, uint32_t, WPARAM, LPARAM);
typedef int      UINT;
typedef int      INT;

/* ---- Win32 message numbers ---- */
#define WM_CREATE       0x0001
#define WM_DESTROY      0x0002
#define WM_PAINT        0x000F
#define WM_CLOSE        0x0010
#define WM_QUIT         0x0012
#define WM_ERASEBKGND   0x0014
#define WM_SHOWWINDOW   0x0018
#define WM_SETCURSOR    0x0020
#define WM_NCDESTROY    0x0082
#define WM_KEYDOWN      0x0100
#define WM_CHAR         0x0102
#define WM_COMMAND      0x0111
#define WM_TIMER        0x0113
#define WM_HSCROLL      0x0114
#define WM_VSCROLL      0x0115
#define WM_MOUSEMOVE    0x0200
#define WM_LBUTTONDOWN  0x0201
#define WM_LBUTTONUP    0x0202

/* ShowWindow commands */
#define SW_HIDE         0
#define SW_SHOWNORMAL   1
#define SW_SHOW         5

/* GWL indices */
#define GWL_STYLE       (-16)
#define GWL_EXSTYLE     (-20)
#define GWLP_USERDATA   (-21)
#define GWLP_WNDPROC    (-4)

/* System colors (COLOR_*) */
#define COLOR_WINDOW    5
#define COLOR_BTNFACE   15

/* Stock objects */
#define WHITE_BRUSH     0
#define LTGRAY_BRUSH    1
#define GRAY_BRUSH      2
#define DKGRAY_BRUSH    3
#define BLACK_BRUSH     4
#define NULL_BRUSH      5
#define WHITE_PEN       6
#define BLACK_PEN       7
#define NULL_PEN        8
#define SYSTEM_FONT     13

/* BkMode */
#define TRANSPARENT     1
#define OPAQUE          2

/* ROPs */
#define SRCCOPY         0x00CC0020

/* ---- MSG (must match user32_api.c's lsw_MSG_fwd layout: 48 bytes) ---- */
typedef struct {
    void* hwnd; UINT message; uint64_t wParam; int64_t lParam;
    uint32_t time; int pt_x, pt_y;
} lsw_MSG_fwd;

/* ---- Forward declarations (A-functions call the W-forms, and
 * CreateWindowExW's error path calls DestroyWindow, before their
 * definitions below; without these the implicit declarations clash
 * with the real definitions) ---- */
BOOL __attribute__((ms_abi)) lsw_GetMessageW(lsw_MSG_fwd *msg, HWND hwnd, UINT min, UINT max);
BOOL __attribute__((ms_abi)) lsw_PeekMessageW(lsw_MSG_fwd *msg, HWND hwnd, UINT min, UINT max, UINT remove);
LRESULT __attribute__((ms_abi)) lsw_DispatchMessageW(const lsw_MSG_fwd *msg);
LRESULT __attribute__((ms_abi)) lsw_SendMessageW(HWND h, UINT m, WPARAM w, LPARAM l);
LRESULT __attribute__((ms_abi)) lsw_DefWindowProcW(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
BOOL __attribute__((ms_abi)) lsw_DestroyWindow(HWND hwnd);

/* ---- RECT / POINT ---- */
typedef struct { int32_t left, top, right, bottom; } lsw_RECT;
typedef struct { int32_t x, y; } lsw_POINT;

/* ---- PAINTSTRUCT (68 bytes) ---- */
typedef struct {
    void* hdc; int32_t fErase;
    int32_t left, top, right, bottom;
    int32_t fRestore; int32_t fIncUpdate; uint8_t reserved[32];
} lsw_PAINTSTRUCT;

/* ---- WNDCLASSEX (80 bytes) ---- */
typedef struct {
    UINT      cbSize;
    UINT      style;
    WNDPROC   lpfnWndProc;
    int       cbClsExtra;
    int       cbWndExtra;
    HINSTANCE hInstance;
    HICON     hIcon;
    HCURSOR   hCursor;
    HBRUSH    hbrBackground;
    const char* lpszMenuName;
    const char* lpszClassName;
    HICON     hIconSm;
} WNDCLASSEXA;

typedef struct {
    UINT        cbSize;
    UINT        style;
    WNDPROC     lpfnWndProc;
    int         cbClsExtra;
    int         cbWndExtra;
    HINSTANCE   hInstance;
    HICON       hIcon;
    HCURSOR     hCursor;
    HBRUSH      hbrBackground;
    const uint16_t* lpszMenuName;
    const uint16_t* lpszClassName;
    HICON       hIconSm;
} WNDCLASSEXW;

/* ---- CREATESTRUCTW (80 bytes, WM_CREATE lParam) ---- */
typedef struct {
    void* lpCreateParams;
    void* hInstance;
    void* hMenu;
    void* hwndParent;
    int32_t cy, cx, y, x;
    int32_t style;
    const uint16_t* lpszName;
    const uint16_t* lpszClass;
    uint32_t dwExStyle;
} lsw_CREATESTRUCTW;

/* ============================================================
 * Class table — RegisterClassEx stores the class, returns a real atom.
 * ============================================================ */
#define LSW_MAX_CLASSES 64
struct lsw_class {
    int used;
    uint16_t atom;
    uint16_t name_w[256];
    char name_a[256];
    WNDPROC wndproc;
    UINT style;
    HBRUSH hbrBackground;
    HINSTANCE hInstance;
};
static struct lsw_class g_classes[LSW_MAX_CLASSES];
static uint16_t g_next_atom = 1;
static pthread_mutex_t g_class_lock = PTHREAD_MUTEX_INITIALIZER;

static void w16_to_a(const uint16_t *w, char *a, int max) {
    int i;
    if (!w) { a[0] = 0; return; }
    for (i = 0; i < max - 1 && w[i]; i++)
        a[i] = (w[i] < 128) ? (char)w[i] : '?';
    a[i] = 0;
}
static void a_to_w16(const char *a, uint16_t *w, int max) {
    int i;
    if (!a) { w[0] = 0; return; }
    for (i = 0; i < max - 1 && a[i]; i++)
        w[i] = (uint8_t)a[i];
    w[i] = 0;
}
static int w16_cmp(const uint16_t *a, const uint16_t *b) {
    while (*a && *b) {
        if (*a != *b) return (int)*a - (int)*b;
        a++; b++;
    }
    return (int)*a - (int)*b;
}

static struct lsw_class *class_find_w(const uint16_t *name) {
    int i;
    if (!name) return NULL;
    for (i = 0; i < LSW_MAX_CLASSES; i++)
        if (g_classes[i].used && w16_cmp(g_classes[i].name_w, name) == 0)
            return &g_classes[i];
    return NULL;
}
static struct lsw_class *class_find_a(const char *name) {
    uint16_t w[256];
    a_to_w16(name, w, 256);
    return class_find_w(w);
}

static uint16_t class_register(const uint16_t *name_w, const char *name_a,
                               WNDPROC proc, UINT style, HBRUSH bg,
                               HINSTANCE inst) {
    uint16_t atom = 0;
    pthread_mutex_lock(&g_class_lock);
    struct lsw_class *c = name_w ? class_find_w(name_w)
                                 : class_find_a(name_a);
    if (c) {
        /* Re-registering an existing class: update it, return its atom. */
        c->wndproc = proc; c->style = style;
        c->hbrBackground = bg; c->hInstance = inst;
        atom = c->atom;
        pthread_mutex_unlock(&g_class_lock);
        return atom;
    }
    int i;
    for (i = 0; i < LSW_MAX_CLASSES; i++) {
        if (!g_classes[i].used) {
            c = &g_classes[i];
            break;
        }
    }
    if (!c) { pthread_mutex_unlock(&g_class_lock); return 0; }
    memset(c, 0, sizeof(*c));
    c->used = 1;
    c->atom = g_next_atom++;
    if (name_w) {
        int j;
        for (j = 0; j < 255 && name_w[j]; j++) c->name_w[j] = name_w[j];
        c->name_w[j] = 0;
        w16_to_a(name_w, c->name_a, 256);
    } else {
        a_to_w16(name_a, c->name_w, 256);
        int j;
        for (j = 0; j < 255 && name_a[j]; j++) c->name_a[j] = name_a[j];
        c->name_a[j] = 0;
    }
    c->wndproc = proc; c->style = style;
    c->hbrBackground = bg; c->hInstance = inst;
    atom = c->atom;
    pthread_mutex_unlock(&g_class_lock);
    LSW_LOG_INFO("RegisterClassEx: '%s' atom=%u proc=%p", c->name_a, atom,
                 (void*)proc);
    return atom;
}

uint16_t __attribute__((ms_abi)) lsw_RegisterClassExA(const void *wc_in) {
    const WNDCLASSEXA *wc = wc_in;
    if (!wc || !wc->lpszClassName) return 0;
    return class_register(NULL, wc->lpszClassName, wc->lpfnWndProc, wc->style,
                          wc->hbrBackground, wc->hInstance);
}
uint16_t __attribute__((ms_abi)) lsw_RegisterClassExW(const void *wc_in) {
    const WNDCLASSEXW *wc = wc_in;
    if (!wc || !wc->lpszClassName) return 0;
    return class_register(wc->lpszClassName, NULL, wc->lpfnWndProc, wc->style,
                          wc->hbrBackground, wc->hInstance);
}
uint16_t __attribute__((ms_abi)) lsw_RegisterClassA(const void *wc_in) {
    /* WNDCLASSA: cbSize absent; layout is style(4) wndproc(8) clsExtra(4)
     * wndExtra(4) hInstance(8) hIcon(8) hCursor(8) hbrBackground(8)
     * lpszMenuName(8) lpszClassName(8). Read it as WNDCLASSEXA minus cbSize. */
    const uint8_t *b = wc_in;
    if (!b) return 0;
    UINT style;
    WNDPROC proc;
    HBRUSH bg;
    HINSTANCE inst;
    const char *cls;
    memcpy(&style, b + 0, 4);
    memcpy(&proc, b + 8, 8);
    memcpy(&inst, b + 24, 8);
    memcpy(&bg, b + 48, 8);
    memcpy(&cls, b + 64, 8);
    return class_register(NULL, cls, proc, style, bg, inst);
}
uint16_t __attribute__((ms_abi)) lsw_RegisterClassW(const void *wc_in) {
    const uint8_t *b = wc_in;
    if (!b) return 0;
    UINT style;
    WNDPROC proc;
    HBRUSH bg;
    HINSTANCE inst;
    const uint16_t *cls;
    memcpy(&style, b + 0, 4);
    memcpy(&proc, b + 8, 8);
    memcpy(&inst, b + 24, 8);
    memcpy(&bg, b + 48, 8);
    memcpy(&cls, b + 64, 8);
    return class_register(cls, NULL, proc, style, bg, inst);
}
BOOL __attribute__((ms_abi)) lsw_UnregisterClassA(const char *name,
                                                  HINSTANCE inst) {
    (void)inst;
    pthread_mutex_lock(&g_class_lock);
    struct lsw_class *c = class_find_a(name);
    if (c) c->used = 0;
    pthread_mutex_unlock(&g_class_lock);
    return c ? 1 : 0;
}
BOOL __attribute__((ms_abi)) lsw_UnregisterClassW(const uint16_t *name,
                                                  HINSTANCE inst) {
    (void)inst;
    pthread_mutex_lock(&g_class_lock);
    struct lsw_class *c = class_find_w(name);
    if (c) c->used = 0;
    pthread_mutex_unlock(&g_class_lock);
    return c ? 1 : 0;
}

/* ============================================================
 * Window table — HWND is the lsw_wl_window* from the backend.
 * ============================================================ */
#define LSW_MAX_WINDOWS 64
struct lsw_window {
    int used;
    void *wl_win;          /* HWND value: lsw_wl_window* */
    WNDPROC wndproc;
    HINSTANCE hInstance;
    DWORD style, ex_style;
    uint16_t atom;
    uint16_t title_w[256];
    int shown;
    int needs_paint;
    void *paint_dc;        /* current BeginPaint DC (lsw_dc*) */
    intptr_t userdata;
    void *focus_next;      /* unused */
};
static struct lsw_window g_windows[LSW_MAX_WINDOWS];
static pthread_mutex_t g_win_lock = PTHREAD_MUTEX_INITIALIZER;
static void *g_foreground = NULL;
static void *g_focus = NULL;
static void *g_active = NULL;

static struct lsw_window *win_find(void *hwnd) {
    int i;
    if (!hwnd) return NULL;
    for (i = 0; i < LSW_MAX_WINDOWS; i++)
        if (g_windows[i].used && g_windows[i].wl_win == hwnd)
            return &g_windows[i];
    return NULL;
}
static struct lsw_window *win_alloc(void *wl_win) {
    int i;
    for (i = 0; i < LSW_MAX_WINDOWS; i++) {
        if (!g_windows[i].used) {
            memset(&g_windows[i], 0, sizeof(g_windows[i]));
            g_windows[i].used = 1;
            g_windows[i].wl_win = wl_win;
            return &g_windows[i];
        }
    }
    return NULL;
}

/* ---- helpers exposed to user32_api.c (user32_wl.h) ---- */
int lsw_wlwin_is_window(void *hwnd) {
    int r;
    pthread_mutex_lock(&g_win_lock);
    r = win_find(hwnd) != NULL;
    pthread_mutex_unlock(&g_win_lock);
    return r;
}
int lsw_wlwin_is_visible(void *hwnd) {
    int r = 0;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *w = win_find(hwnd);
    if (w) r = w->shown;
    pthread_mutex_unlock(&g_win_lock);
    return r;
}
int lsw_wlwin_size(void *hwnd, int *w, int *h) {
    return lsw_wl_window_size(hwnd, w, h);
}
void lsw_wlwin_set_title(void *hwnd, const uint16_t *title) {
    lsw_wl_set_title(hwnd, title);
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (win && title) {
        int i;
        for (i = 0; i < 255 && title[i]; i++) win->title_w[i] = title[i];
        win->title_w[i] = 0;
    }
    pthread_mutex_unlock(&g_win_lock);
}
int lsw_wlwin_get_title(void *hwnd, uint16_t *buf, int max) {
    int n = 0;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (win && buf && max > 0) {
        int i;
        for (i = 0; i < max - 1 && win->title_w[i]; i++) buf[i] = win->title_w[i];
        buf[i] = 0;
        n = i;
    }
    pthread_mutex_unlock(&g_win_lock);
    return n;
}
intptr_t lsw_wlwin_get_long(void *hwnd, int idx) {
    intptr_t r = 0;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *w = win_find(hwnd);
    if (w) {
        if (idx == GWLP_USERDATA) r = w->userdata;
        else if (idx == GWL_STYLE) r = (intptr_t)w->style;
        else if (idx == GWL_EXSTYLE) r = (intptr_t)w->ex_style;
        else if (idx == GWLP_WNDPROC) r = (intptr_t)w->wndproc;
    }
    pthread_mutex_unlock(&g_win_lock);
    return r;
}
void lsw_wlwin_set_long(void *hwnd, int idx, intptr_t val) {
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *w = win_find(hwnd);
    if (w) {
        if (idx == GWLP_USERDATA) w->userdata = val;
        else if (idx == GWL_STYLE) w->style = (DWORD)val;
        else if (idx == GWL_EXSTYLE) w->ex_style = (DWORD)val;
        else if (idx == GWLP_WNDPROC) w->wndproc = (WNDPROC)val;
    }
    pthread_mutex_unlock(&g_win_lock);
}
void *lsw_wlwin_find_by_title_w(const uint16_t *title) {
    void *r = NULL;
    pthread_mutex_lock(&g_win_lock);
    int i;
    for (i = 0; i < LSW_MAX_WINDOWS; i++) {
        if (g_windows[i].used && title &&
            w16_cmp(g_windows[i].title_w, title) == 0) {
            r = g_windows[i].wl_win;
            break;
        }
    }
    pthread_mutex_unlock(&g_win_lock);
    return r;
}
void *lsw_wlwin_find_by_title_a(const char *title) {
    uint16_t w[256];
    a_to_w16(title, w, 256);
    return lsw_wlwin_find_by_title_w(w);
}
void *lsw_wlwin_foreground(void) {
    return g_foreground;
}

/* ============================================================
 * Message queue — one global queue, condvar, quit flag.
 * ============================================================ */
struct lsw_msg_node {
    lsw_MSG_fwd msg;
    struct lsw_msg_node *next;
};
static struct lsw_msg_node *g_msg_head, *g_msg_tail;
static pthread_mutex_t g_msg_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_msg_cond = PTHREAD_COND_INITIALIZER;
static int g_quit = 0;
static int g_quit_code = 0;

static void msg_enqueue(void *hwnd, UINT message, WPARAM wp, LPARAM lp) {
    struct lsw_msg_node *n = malloc(sizeof(*n));
    if (!n) return;
    memset(n, 0, sizeof(*n));
    n->msg.hwnd = hwnd;
    n->msg.message = message;
    n->msg.wParam = wp;
    n->msg.lParam = lp;
    pthread_mutex_lock(&g_msg_lock);
    if (g_msg_tail) g_msg_tail->next = n;
    else g_msg_head = n;
    g_msg_tail = n;
    pthread_cond_signal(&g_msg_cond);
    pthread_mutex_unlock(&g_msg_lock);
}

/* Wayland close callback (backend event thread): X button -> WM_CLOSE. */
static void wl_close_cb(void *hwnd) {
    LSW_LOG_INFO("Wayland close on window %p -> WM_CLOSE", hwnd);
    msg_enqueue(hwnd, WM_CLOSE, 0, 0);
}

/* ============================================================
 * Message loop
 * ============================================================ */
BOOL __attribute__((ms_abi)) lsw_GetMessageA(lsw_MSG_fwd *msg, HWND hwnd,
                                             UINT min, UINT max) {
    return lsw_GetMessageW(msg, hwnd, min, max);
}
BOOL __attribute__((ms_abi)) lsw_GetMessageW(lsw_MSG_fwd *msg, HWND hwnd,
                                             UINT min, UINT max) {
    (void)min; (void)max;
    pthread_mutex_lock(&g_msg_lock);
    for (;;) {
        /* Find first message for this hwnd (NULL = any window). */
        struct lsw_msg_node **pp = &g_msg_head, *n = g_msg_head;
        while (n) {
            if (!hwnd || n->msg.hwnd == hwnd) break;
            pp = &n->next; n = n->next;
        }
        if (n) {
            if (msg) *msg = n->msg;
            *pp = n->next;
            if (g_msg_tail == n) {
                /* Removed the tail: recompute it. */
                g_msg_tail = NULL;
                struct lsw_msg_node *t = g_msg_head;
                while (t && t->next) t = t->next;
                g_msg_tail = t;
            }
            free(n);
            pthread_mutex_unlock(&g_msg_lock);
            if (msg && msg->message == WM_QUIT) return 0;
            return 1;
        }
        if (g_quit) {
            pthread_mutex_unlock(&g_msg_lock);
            if (msg) {
                memset(msg, 0, sizeof(*msg));
                msg->message = WM_QUIT;
                msg->wParam = (uint64_t)g_quit_code;
            }
            return 0;
        }
        pthread_cond_wait(&g_msg_cond, &g_msg_lock);
    }
}
BOOL __attribute__((ms_abi)) lsw_PeekMessageA(lsw_MSG_fwd *msg, HWND hwnd,
                                              UINT min, UINT max, UINT remove) {
    return lsw_PeekMessageW(msg, hwnd, min, max, remove);
}
BOOL __attribute__((ms_abi)) lsw_PeekMessageW(lsw_MSG_fwd *msg, HWND hwnd,
                                              UINT min, UINT max, UINT remove) {
    (void)min; (void)max;
    int found = 0;
    pthread_mutex_lock(&g_msg_lock);
    struct lsw_msg_node **pp = &g_msg_head, *n = g_msg_head;
    while (n) {
        if (!hwnd || n->msg.hwnd == hwnd) break;
        pp = &n->next; n = n->next;
    }
    if (n) {
        found = 1;
        if (msg) *msg = n->msg;
        if (remove) {
            *pp = n->next;
            if (g_msg_tail == n) {
                g_msg_tail = NULL;
                struct lsw_msg_node *t = g_msg_head;
                while (t && t->next) t = t->next;
                g_msg_tail = t;
            }
            free(n);
        }
    } else if (g_quit) {
        found = 1;
        if (msg) {
            memset(msg, 0, sizeof(*msg));
            msg->message = WM_QUIT;
            msg->wParam = (uint64_t)g_quit_code;
        }
        if (remove) g_quit = 0;
    }
    pthread_mutex_unlock(&g_msg_lock);
    return found;
}
BOOL __attribute__((ms_abi)) lsw_TranslateMessage(const lsw_MSG_fwd *msg) {
    if (!msg) return 0;
    if (msg->message == WM_KEYDOWN) {
        /* No keyboard input yet (gap #2). WM_CHAR generation comes with it. */
        return 0;
    }
    return 0;
}
LRESULT __attribute__((ms_abi)) lsw_DispatchMessageA(const lsw_MSG_fwd *msg) {
    return lsw_DispatchMessageW(msg);
}
LRESULT __attribute__((ms_abi)) lsw_DispatchMessageW(const lsw_MSG_fwd *msg) {
    if (!msg) return 0;
    WNDPROC proc = NULL;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *w = win_find(msg->hwnd);
    if (w) proc = w->wndproc;
    pthread_mutex_unlock(&g_win_lock);
    if (!proc) {
        /* No window / no proc: DefWindowProc. */
        return lsw_DefWindowProcW(msg->hwnd, msg->message, msg->wParam,
                                  msg->lParam);
    }
    return proc(msg->hwnd, msg->message, msg->wParam, msg->lParam);
}
void __attribute__((ms_abi)) lsw_PostQuitMessage(int exit_code) {
    pthread_mutex_lock(&g_msg_lock);
    g_quit = 1;
    g_quit_code = exit_code;
    pthread_cond_broadcast(&g_msg_cond);
    pthread_mutex_unlock(&g_msg_lock);
}
BOOL __attribute__((ms_abi)) lsw_PostMessageA(HWND h, UINT m, WPARAM w,
                                              LPARAM l) {
    msg_enqueue(h, m, w, l);
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_PostMessageW(HWND h, UINT m, WPARAM w,
                                              LPARAM l) {
    return lsw_PostMessageA(h, m, w, l);
}
LRESULT __attribute__((ms_abi)) lsw_SendMessageA(HWND h, UINT m, WPARAM w,
                                                 LPARAM l) {
    return lsw_SendMessageW(h, m, w, l);
}
LRESULT __attribute__((ms_abi)) lsw_SendMessageW(HWND h, UINT m, WPARAM w,
                                                 LPARAM l) {
    WNDPROC proc = NULL;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(h);
    if (win) proc = win->wndproc;
    pthread_mutex_unlock(&g_win_lock);
    if (!proc) return lsw_DefWindowProcW(h, m, w, l);
    return proc(h, m, w, l);
}

/* ============================================================
 * Window creation / management
 * ============================================================ */
static LRESULT call_wndproc(struct lsw_window *w, UINT msg, WPARAM wp,
                            LPARAM lp) {
    if (!w || !w->wndproc) return 0;
    return w->wndproc(w->wl_win, msg, wp, lp);
}

HWND __attribute__((ms_abi)) lsw_CreateWindowExW(
    DWORD ex_style, const uint16_t *class_name, const uint16_t *wnd_name,
    DWORD style, int x, int y, int w, int h,
    HWND parent, HMENU menu, HINSTANCE inst, void *param) {
    (void)parent; (void)menu;
    if (!class_name) return NULL;
    pthread_mutex_lock(&g_class_lock);
    struct lsw_class *cls = class_find_w(class_name);
    pthread_mutex_unlock(&g_class_lock);
    if (!cls) {
        char cname[256];
        w16_to_a(class_name, cname, 256);
        LSW_LOG_WARN("CreateWindowExW: class '%s' not registered", cname);
        return NULL;
    }
    if (w <= 0) w = 640;
    if (h <= 0) h = 480;
    void *wl_win = lsw_wl_create_window(wnd_name, x, y, w, h);
    if (!wl_win) {
        LSW_LOG_WARN("CreateWindowExW: Wayland window creation failed");
        return NULL;
    }
    lsw_wl_set_close_callback(wl_close_cb);
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_alloc(wl_win);
    if (!win) {
        pthread_mutex_unlock(&g_win_lock);
        lsw_wl_destroy_window(wl_win);
        return NULL;
    }
    win->wndproc = cls->wndproc;
    win->hInstance = inst;
    win->style = style;
    win->ex_style = ex_style;
    win->atom = cls->atom;
    if (wnd_name) {
        int i;
        for (i = 0; i < 255 && wnd_name[i]; i++) win->title_w[i] = wnd_name[i];
        win->title_w[i] = 0;
    }
    pthread_mutex_unlock(&g_win_lock);
    char cname[256];
    w16_to_a(class_name, cname, 256);
    LSW_LOG_INFO("CreateWindowExW: class='%s' title='%s' %dx%d hwnd=%p",
                 cname, win->title_w[0] ? "(set)" : "(none)", w, h,
                 wl_win);
    /* WM_CREATE (synchronous, CREATESTRUCTW on the stack). */
    lsw_CREATESTRUCTW cs;
    memset(&cs, 0, sizeof(cs));
    cs.lpCreateParams = param;
    cs.hInstance = inst;
    cs.hMenu = menu;
    cs.hwndParent = parent;
    cs.cy = h; cs.cx = w; cs.y = y; cs.x = x;
    cs.style = (int32_t)style;
    cs.lpszName = wnd_name;
    cs.lpszClass = class_name;
    cs.dwExStyle = ex_style;
    LRESULT cr = call_wndproc(win, WM_CREATE, 0, (LPARAM)(uintptr_t)&cs);
    if (cr == (LRESULT)-1) {
        /* WndProc rejected creation. */
        lsw_DestroyWindow(wl_win);
        return NULL;
    }
    win->needs_paint = 1;
    return (HWND)wl_win;
}

HWND __attribute__((ms_abi)) lsw_CreateWindowExA(
    DWORD ex_style, const char *class_name, const char *wnd_name,
    DWORD style, int x, int y, int w, int h,
    HWND parent, HMENU menu, HINSTANCE inst, void *param) {
    uint16_t cls_w[256], name_w[256];
    a_to_w16(class_name, cls_w, 256);
    a_to_w16(wnd_name, name_w, 256);
    return lsw_CreateWindowExW(ex_style, cls_w, name_w, style, x, y, w, h,
                               parent, menu, inst, param);
}

BOOL __attribute__((ms_abi)) lsw_DestroyWindow(HWND hwnd) {
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (!win) { pthread_mutex_unlock(&g_win_lock); return 0; }
    WNDPROC proc = win->wndproc;
    pthread_mutex_unlock(&g_win_lock);
    if (proc) proc(hwnd, WM_DESTROY, 0, 0);
    if (proc) proc(hwnd, WM_NCDESTROY, 0, 0);
    if (g_foreground == hwnd) g_foreground = NULL;
    if (g_focus == hwnd) g_focus = NULL;
    if (g_active == hwnd) g_active = NULL;
    lsw_wl_destroy_window(hwnd);
    pthread_mutex_lock(&g_win_lock);
    win = win_find(hwnd);
    if (win) win->used = 0;
    pthread_mutex_unlock(&g_win_lock);
    return 1;
}

BOOL __attribute__((ms_abi)) lsw_ShowWindow(HWND hwnd, int cmd) {
    int was_visible;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (!win) { pthread_mutex_unlock(&g_win_lock); return 0; }
    was_visible = win->shown;
    if (cmd == SW_HIDE) win->shown = 0;
    else win->shown = 1;
    pthread_mutex_unlock(&g_win_lock);
    lsw_wl_show_window(hwnd, cmd);
    if (cmd != SW_HIDE) {
        g_foreground = hwnd;
        g_active = hwnd;
        msg_enqueue(hwnd, WM_SHOWWINDOW, 1, 0);
        msg_enqueue(hwnd, WM_PAINT, 0, 0);
    }
    return was_visible;
}
BOOL __attribute__((ms_abi)) lsw_UpdateWindow(HWND hwnd) {
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (!win) { pthread_mutex_unlock(&g_win_lock); return 0; }
    int needs = win->needs_paint;
    pthread_mutex_unlock(&g_win_lock);
    if (!needs) return 1;
    /* Synchronous WM_PAINT. */
    WNDPROC proc = NULL;
    pthread_mutex_lock(&g_win_lock);
    win = win_find(hwnd);
    if (win) proc = win->wndproc;
    pthread_mutex_unlock(&g_win_lock);
    if (proc) proc(hwnd, WM_PAINT, 0, 0);
    else lsw_DefWindowProcW(hwnd, WM_PAINT, 0, 0);
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_InvalidateRect(HWND hwnd, const void *rect,
                                                BOOL erase) {
    (void)rect; (void)erase;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (!win) { pthread_mutex_unlock(&g_win_lock); return 0; }
    win->needs_paint = 1;
    pthread_mutex_unlock(&g_win_lock);
    msg_enqueue(hwnd, WM_PAINT, 0, 0);
    return 1;
}

HWND __attribute__((ms_abi)) lsw_GetDesktopWindow(void) {
    /* Desktop is not a real window; return a sentinel apps can compare
     * against but must not draw on. */
    return (HWND)(uintptr_t)0xFFFF0001;
}
HWND __attribute__((ms_abi)) lsw_GetForegroundWindow(void) {
    return (HWND)g_foreground;
}
HWND __attribute__((ms_abi)) lsw_GetActiveWindow(void) {
    return (HWND)g_active;
}
HWND __attribute__((ms_abi)) lsw_SetFocus(HWND hwnd) {
    HWND prev = (HWND)g_focus;
    g_focus = hwnd;
    return prev;
}
HWND __attribute__((ms_abi)) lsw_GetFocus(void) {
    return (HWND)g_focus;
}
BOOL __attribute__((ms_abi)) lsw_SetForegroundWindow(HWND hwnd) {
    g_foreground = hwnd;
    g_active = hwnd;
    return 1;
}

/* ---- brush color: HBRUSH is either a created brush (pointer) or a
 * system-color index + 1 (COLOR_WINDOW+1 = 6 etc.). ---- */
static COLORREF syscolor_to_rgb(int idx);
static struct lsw_class *class_find_atom(uint16_t atom);
static void fill_rect_pix(pixman_image_t *pix, int x, int y, int w, int h,
                          uint32_t color);
static COLORREF syscolor_to_rgb(int idx) {
    switch (idx) {
        case COLOR_WINDOW:  return 0x00FFFFFF; /* white */
        case COLOR_BTNFACE: return 0x00F0F0F0; /* light gray */
        default:            return 0x00FFFFFF;
    }
}

/* ============================================================
 * GDI objects — heap structs with a magic + type tag.
 * HBRUSH/HPEN/HFONT/HBITMAP are pointers to these.
 * ============================================================ */
#define LSW_GDIOBJ_MAGIC 0x47444F42u /* "GDOB" */
enum { GDIOBJ_BRUSH = 1, GDIOBJ_PEN = 2, GDIOBJ_FONT = 3, GDIOBJ_BITMAP = 4 };
struct lsw_gdiobj {
    uint32_t magic;
    int type;
    int is_stock;
    COLORREF color;
    int width;
    int style;
    int height;            /* font height */
    pixman_image_t *pix;   /* bitmap */
    uint32_t *data;        /* bitmap pixel buffer */
    int bw, bh;
};
static struct lsw_gdiobj g_stock_white_brush  = { LSW_GDIOBJ_MAGIC, GDIOBJ_BRUSH, 1, 0x00FFFFFF, 0, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_black_brush  = { LSW_GDIOBJ_MAGIC, GDIOBJ_BRUSH, 1, 0x00000000, 0, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_ltgray_brush = { LSW_GDIOBJ_MAGIC, GDIOBJ_BRUSH, 1, 0x00C0C0C0, 0, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_null_brush   = { LSW_GDIOBJ_MAGIC, GDIOBJ_BRUSH, 1, 0xFFFFFFFF, 0, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_white_pen    = { LSW_GDIOBJ_MAGIC, GDIOBJ_PEN,   1, 0x00FFFFFF, 1, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_black_pen    = { LSW_GDIOBJ_MAGIC, GDIOBJ_PEN,   1, 0x00000000, 1, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_null_pen     = { LSW_GDIOBJ_MAGIC, GDIOBJ_PEN,   1, 0xFFFFFFFF, 1, 0, 0, NULL, NULL, 0, 0 };
static struct lsw_gdiobj g_stock_font         = { LSW_GDIOBJ_MAGIC, GDIOBJ_FONT,  1, 0, 0, 0, 16, NULL, NULL, 0, 0 };

static int gdiobj_is(struct lsw_gdiobj *o, int type) {
    return o && o->magic == LSW_GDIOBJ_MAGIC && o->type == type;
}
static struct lsw_gdiobj *gdiobj_new(int type) {
    struct lsw_gdiobj *o = calloc(1, sizeof(*o));
    if (!o) return NULL;
    o->magic = LSW_GDIOBJ_MAGIC;
    o->type = type;
    return o;
}
/* Brush color: handles NULL_BRUSH (0xFFFFFFFF = transparent), a created
 * brush, or a system-color index+1 (small integer, not a pointer). */
static COLORREF brush_color(HBRUSH br) {
    uintptr_t v = (uintptr_t)br;
    if (!br) return 0x00FFFFFF;
    if (v <= 32) return syscolor_to_rgb((int)v - 1);
    struct lsw_gdiobj *o = br;
    if (gdiobj_is(o, GDIOBJ_BRUSH)) return o->color;
    return 0x00FFFFFF;
}
static COLORREF pen_color(HPEN pen) {
    uintptr_t v = (uintptr_t)pen;
    if (!pen) return 0x00000000;
    if (v <= 32) return 0x00000000;
    struct lsw_gdiobj *o = pen;
    if (gdiobj_is(o, GDIOBJ_PEN)) return o->color;
    return 0x00000000;
}
/* COLORREF 0x00BBGGRR -> pixman a8r8g8b8 0xFFRRGGBB. */
static uint32_t colorref_to_pix(COLORREF c) {
    uint32_t r = c & 0xFF, g = (c >> 8) & 0xFF, b = (c >> 16) & 0xFF;
    return 0xFF000000u | (r << 16) | (g << 8) | b;
}
static COLORREF pix_to_colorref(uint32_t p) {
    uint32_t r = (p >> 16) & 0xFF, g = (p >> 8) & 0xFF, b = p & 0xFF;
    return (COLORREF)(r | (g << 8) | (b << 16));
}

/* ============================================================
 * DC — wraps a backend DC (window) or owns a pixman image (memory).
 * ============================================================ */
struct lsw_dc {
    void *win;             /* lsw_wl_window* or NULL (memory DC) */
    void *wl_dc;           /* backend DC (window DCs only) */
    pixman_image_t *pix;
    int w, h;
    int is_memory;
    uint32_t *data;        /* memory DC pixel buffer */
    COLORREF text_color, bk_color;
    int bk_mode;
    HBRUSH brush;
    HPEN pen;
    HFONT font;
    struct lsw_gdiobj *bitmap;
    int pen_x, pen_y;
    int rop2;
};
static struct lsw_dc *dc_new_window(void *hwnd) {
    void *wl_dc = lsw_wl_begin_paint(hwnd);
    if (!wl_dc) return NULL;
    struct lsw_dc *dc = calloc(1, sizeof(*dc));
    if (!dc) { lsw_wl_end_paint(wl_dc); return NULL; }
    dc->win = hwnd;
    dc->wl_dc = wl_dc;
    dc->pix = lsw_wl_dc_pix(wl_dc);
    lsw_wl_dc_size(wl_dc, &dc->w, &dc->h);
    dc->text_color = 0x00000000;
    dc->bk_color = 0x00FFFFFF;
    dc->bk_mode = OPAQUE;
    dc->brush = (HBRUSH)&g_stock_white_brush;
    dc->pen = (HPEN)&g_stock_black_pen;
    dc->font = (HFONT)&g_stock_font;
    dc->rop2 = 13; /* R2_COPYPEN */
    return dc;
}
static void dc_free(struct lsw_dc *dc) {
    if (!dc) return;
    if (dc->wl_dc) lsw_wl_end_paint(dc->wl_dc);
    else if (dc->pix) pixman_image_unref(dc->pix);
    free(dc->data);
    free(dc);
}
static int dc_is(struct lsw_dc *dc) { return dc && dc->pix != NULL; }

HDC __attribute__((ms_abi)) lsw_GetDC(HWND hwnd) {
    if (!hwnd) return NULL;
    struct lsw_dc *dc = dc_new_window(hwnd);
    return (HDC)dc;
}
HDC __attribute__((ms_abi)) lsw_GetWindowDC(HWND hwnd) {
    return lsw_GetDC(hwnd);
}
int __attribute__((ms_abi)) lsw_ReleaseDC(HWND hwnd, HDC hdc) {
    (void)hwnd;
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    dc_free(dc);
    return 1;
}
HDC __attribute__((ms_abi)) lsw_CreateCompatibleDC(HDC hdc) {
    struct lsw_dc *src = hdc;
    int w = 1, h = 1;
    if (src && src->pix) { w = src->w; h = src->h; }
    struct lsw_dc *dc = calloc(1, sizeof(*dc));
    if (!dc) return NULL;
    dc->is_memory = 1;
    dc->w = w; dc->h = h;
    dc->data = calloc((size_t)w * h, 4);
    if (!dc->data) { free(dc); return NULL; }
    dc->pix = pixman_image_create_bits(PIXMAN_a8r8g8b8, w, h, dc->data, w * 4);
    if (!dc->pix) { free(dc->data); free(dc); return NULL; }
    dc->text_color = 0x00000000;
    dc->bk_color = 0x00FFFFFF;
    dc->bk_mode = OPAQUE;
    dc->brush = (HBRUSH)&g_stock_white_brush;
    dc->pen = (HPEN)&g_stock_black_pen;
    dc->font = (HFONT)&g_stock_font;
    dc->rop2 = 13;
    return (HDC)dc;
}
BOOL __attribute__((ms_abi)) lsw_DeleteDC(HDC hdc) {
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    dc_free(dc);
    return 1;
}

HDC __attribute__((ms_abi)) lsw_BeginPaint(HWND hwnd, void *ps) {
    struct lsw_dc *dc = dc_new_window(hwnd);
    if (!dc) return NULL;
    /* Erase the background with the class brush now, so the window is
     * never black even if the app ignores WM_ERASEBKGND. */
    HBRUSH bg = NULL;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    if (win) {
        struct lsw_class *c = class_find_atom(win->atom);
        if (c) bg = c->hbrBackground;
    }
    pthread_mutex_unlock(&g_win_lock);
    COLORREF col = bg ? brush_color(bg) : 0x00FFFFFF;
    if (col != 0xFFFFFFFF)
        fill_rect_pix(dc->pix, 0, 0, dc->w, dc->h, colorref_to_pix(col));
    if (ps) {
        lsw_PAINTSTRUCT *pps = ps;
        memset(pps, 0, sizeof(*pps));
        pps->hdc = (HDC)dc;
        pps->fErase = 1;
        pps->left = 0; pps->top = 0;
        pps->right = dc->w; pps->bottom = dc->h;
        pps->fRestore = 0; pps->fIncUpdate = 0;
    }
    pthread_mutex_lock(&g_win_lock);
    win = win_find(hwnd);
    if (win) { win->paint_dc = dc; win->needs_paint = 0; }
    pthread_mutex_unlock(&g_win_lock);
    return (HDC)dc;
}
BOOL __attribute__((ms_abi)) lsw_EndPaint(HWND hwnd, const void *ps) {
    (void)ps;
    pthread_mutex_lock(&g_win_lock);
    struct lsw_window *win = win_find(hwnd);
    struct lsw_dc *dc = win ? win->paint_dc : NULL;
    if (win) win->paint_dc = NULL;
    pthread_mutex_unlock(&g_win_lock);
    if (!dc) return 1;
    dc_free(dc);
    return 1;
}

/* ---- GDI object creation / selection ---- */
HGDIOBJ __attribute__((ms_abi)) lsw_GetStockObject(int idx) {
    switch (idx) {
        case WHITE_BRUSH: return (HGDIOBJ)&g_stock_white_brush;
        case LTGRAY_BRUSH: return (HGDIOBJ)&g_stock_ltgray_brush;
        case GRAY_BRUSH: return (HGDIOBJ)&g_stock_ltgray_brush;
        case DKGRAY_BRUSH: return (HGDIOBJ)&g_stock_black_brush;
        case BLACK_BRUSH: return (HGDIOBJ)&g_stock_black_brush;
        case NULL_BRUSH: return (HGDIOBJ)&g_stock_null_brush;
        case WHITE_PEN: return (HGDIOBJ)&g_stock_white_pen;
        case BLACK_PEN: return (HGDIOBJ)&g_stock_black_pen;
        case NULL_PEN: return (HGDIOBJ)&g_stock_null_pen;
        case SYSTEM_FONT: return (HGDIOBJ)&g_stock_font;
        default: return NULL;
    }
}
HGDIOBJ __attribute__((ms_abi)) lsw_SelectObject(HDC hdc, HGDIOBJ obj) {
    struct lsw_dc *dc = hdc;
    struct lsw_gdiobj *o = obj;
    if (!dc || !o || o->magic != LSW_GDIOBJ_MAGIC) return NULL;
    switch (o->type) {
        case GDIOBJ_BRUSH: { HGDIOBJ old = dc->brush; dc->brush = obj; return old; }
        case GDIOBJ_PEN: { HGDIOBJ old = dc->pen; dc->pen = obj; return old; }
        case GDIOBJ_FONT: { HGDIOBJ old = dc->font; dc->font = obj; return old; }
        case GDIOBJ_BITMAP: {
            if (!dc->is_memory) return NULL;
            HGDIOBJ old = (HGDIOBJ)dc->bitmap;
            dc->bitmap = o;
            if (dc->pix) pixman_image_unref(dc->pix);
            dc->pix = o->pix;
            dc->w = o->bw; dc->h = o->bh;
            return old;
        }
        default: return NULL;
    }
}
BOOL __attribute__((ms_abi)) lsw_DeleteObject(HGDIOBJ obj) {
    struct lsw_gdiobj *o = obj;
    if (!o || o->magic != LSW_GDIOBJ_MAGIC) return 0;
    if (o->is_stock) return 1;
    if (o->pix) pixman_image_unref(o->pix);
    free(o->data);
    free(o);
    return 1;
}
HBITMAP __attribute__((ms_abi)) lsw_CreateCompatibleBitmap(HDC hdc, int w,
                                                           int h) {
    (void)hdc;
    if (w <= 0) w = 1;
    if (h <= 0) h = 1;
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_BITMAP);
    if (!o) return NULL;
    o->bw = w; o->bh = h;
    o->data = calloc((size_t)w * h, 4);
    if (!o->data) { free(o); return NULL; }
    o->pix = pixman_image_create_bits(PIXMAN_a8r8g8b8, w, h, o->data, w * 4);
    if (!o->pix) { free(o->data); free(o); return NULL; }
    return (HBITMAP)o;
}
HBITMAP __attribute__((ms_abi)) lsw_CreateBitmap(int w, int h, UINT planes,
                                                 UINT bits,
                                                 const void *bits_ptr) {
    (void)planes; (void)bits;
    if (w <= 0) w = 1;
    if (h <= 0) h = 1;
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_BITMAP);
    if (!o) return NULL;
    o->bw = w; o->bh = h;
    o->data = calloc((size_t)w * h, 4);
    if (!o->data) { free(o); return NULL; }
    if (bits_ptr) memcpy(o->data, bits_ptr, (size_t)w * h * 4);
    o->pix = pixman_image_create_bits(PIXMAN_a8r8g8b8, w, h, o->data, w * 4);
    if (!o->pix) { free(o->data); free(o); return NULL; }
    return (HBITMAP)o;
}

/* ---- drawing ---- */
static void fill_rect_pix(pixman_image_t *pix, int x, int y, int w, int h,
                          uint32_t color) {
    if (!pix || w <= 0 || h <= 0) return;
    /* color is ARGB (0xAARRGGBB from colorref_to_pix). pixman wants a
     * 16-bit-per-channel color struct and 16-bit rectangles — the old
     * code passed the raw uint32 as a pointer and a rectangle32, which
     * segfaulted inside pixman_image_fill_boxes. */
    pixman_color_t c;
    c.red   = (uint16_t)(((color >> 16) & 0xFF) * 0x101);
    c.green = (uint16_t)(((color >> 8) & 0xFF) * 0x101);
    c.blue  = (uint16_t)((color & 0xFF) * 0x101);
    c.alpha = 0xFFFF;
    pixman_rectangle16_t r = { (int16_t)x, (int16_t)y, (uint16_t)w,
                               (uint16_t)h };
    pixman_image_fill_rectangles(PIXMAN_OP_SRC, pix, &c, 1, &r);
}
static void draw_hline(pixman_image_t *pix, int x0, int x1, int y,
                       uint32_t color) {
    if (x1 < x0) { int t = x0; x0 = x1; x1 = t; }
    fill_rect_pix(pix, x0, y, x1 - x0 + 1, 1, color);
}
static void draw_vline(pixman_image_t *pix, int x, int y0, int y1,
                       uint32_t color) {
    if (y1 < y0) { int t = y0; y0 = y1; y1 = t; }
    fill_rect_pix(pix, x, y0, 1, y1 - y0 + 1, color);
}

BOOL __attribute__((ms_abi)) lsw_BitBlt(HDC dst, int x, int y, int w, int h,
                                        HDC src, int sx, int sy, DWORD rop) {
    (void)rop; /* SRCCOPY only for now; other ROPs approximate as SRC. */
    struct lsw_dc *d = dst, *s = src;
    if (!dc_is(d) || !dc_is(s)) return 0;
    if (w <= 0 || h <= 0) return 0;
    pixman_image_composite32(PIXMAN_OP_SRC, s->pix, NULL, d->pix,
                             sx, sy, 0, 0, x, y, w, h);
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_StretchBlt(HDC dst, int dx, int dy, int dw,
                                            int dh, HDC src, int sx, int sy,
                                            int sw, int sh, DWORD rop) {
    (void)rop;
    struct lsw_dc *d = dst, *s = src;
    if (!dc_is(d) || !dc_is(s)) return 0;
    if (dw <= 0 || dh <= 0 || sw <= 0 || sh <= 0) return 0;
    if (dw == sw && dh == sh)
        return lsw_BitBlt(dst, dx, dy, dw, dh, src, sx, sy, rop);
    /* Scale via a pixman transform on the source. */
    pixman_transform_t tr;
    pixman_transform_init_identity(&tr);
    pixman_transform_scale(&tr, NULL,
        pixman_double_to_fixed((double)sw / dw),
        pixman_double_to_fixed((double)sh / dh));
    pixman_transform_translate(&tr, NULL,
        pixman_double_to_fixed(sx), pixman_double_to_fixed(sy));
    pixman_image_set_transform(s->pix, &tr);
    pixman_image_composite32(PIXMAN_OP_SRC, s->pix, NULL, d->pix,
                             0, 0, 0, 0, dx, dy, dw, dh);
    pixman_image_set_transform(s->pix, NULL);
    return 1;
}

/* Text: solid 8x16 blocks per character (position + length correct).
 * Real glyph rendering (FreeType) is the next step. */
static BOOL text_blocks(struct lsw_dc *dc, int x, int y, int count) {
    if (!dc_is(dc) || count <= 0) return 0;
    if (dc->bk_mode == OPAQUE)
        fill_rect_pix(dc->pix, x, y, count * 8, 16,
                      colorref_to_pix(dc->bk_color));
    uint32_t fg = colorref_to_pix(dc->text_color);
    int i;
    for (i = 0; i < count; i++)
        fill_rect_pix(dc->pix, x + i * 8, y, 8, 16, fg);
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_TextOutA(HDC dc, int x, int y,
                                          const char *s, int len) {
    if (!s) return 0;
    if (len < 0) len = (int)strlen(s);
    return text_blocks(dc, x, y, len);
}
BOOL __attribute__((ms_abi)) lsw_TextOutW(HDC dc, int x, int y,
                                          const uint16_t *s, int len) {
    if (!s) return 0;
    if (len < 0) { len = 0; while (s[len]) len++; }
    return text_blocks(dc, x, y, len);
}
BOOL __attribute__((ms_abi)) lsw_ExtTextOutA(HDC dc, int x, int y, UINT opts,
                                             const void *r, const char *s,
                                             UINT cnt, const int *dx) {
    (void)opts; (void)r; (void)dx;
    return text_blocks(dc, x, y, (int)cnt);
}

COLORREF __attribute__((ms_abi)) lsw_SetTextColor(HDC hdc, COLORREF c) {
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    COLORREF old = dc->text_color;
    dc->text_color = c;
    return old;
}
COLORREF __attribute__((ms_abi)) lsw_GetTextColor(HDC hdc) {
    struct lsw_dc *dc = hdc;
    return dc ? dc->text_color : 0;
}
COLORREF __attribute__((ms_abi)) lsw_SetBkColor(HDC hdc, COLORREF c) {
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    COLORREF old = dc->bk_color;
    dc->bk_color = c;
    return old;
}
int __attribute__((ms_abi)) lsw_SetBkMode(HDC hdc, int mode) {
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    int old = dc->bk_mode;
    dc->bk_mode = mode;
    return old;
}
BOOL __attribute__((ms_abi)) lsw_Rectangle(HDC hdc, int l, int t, int r,
                                           int b) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc)) return 0;
    COLORREF bg = brush_color(dc->brush);
    if (bg != 0xFFFFFFFF)
        fill_rect_pix(dc->pix, l + 1, t + 1, r - l - 1, b - t - 1,
                      colorref_to_pix(bg));
    COLORREF pc = pen_color(dc->pen);
    if (pc != 0xFFFFFFFF) {
        uint32_t p = colorref_to_pix(pc);
        draw_hline(dc->pix, l, r - 1, t, p);
        draw_hline(dc->pix, l, r - 1, b - 1, p);
        draw_vline(dc->pix, l, t, b - 1, p);
        draw_vline(dc->pix, r - 1, t, b - 1, p);
    }
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_FillRect(HDC hdc, const void *rect,
                                          HBRUSH br) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc) || !rect) return 0;
    const int32_t *rc = rect;
    COLORREF c = brush_color(br);
    if (c == 0xFFFFFFFF) return 1; /* NULL_BRUSH: nothing to fill. */
    fill_rect_pix(dc->pix, rc[0], rc[1], rc[2] - rc[0], rc[3] - rc[1],
                  colorref_to_pix(c));
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_DrawFocusRect(HDC hdc, const void *rect) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc) || !rect) return 0;
    const int32_t *rc = rect;
    uint32_t black = colorref_to_pix(0x00000000);
    draw_hline(dc->pix, rc[0], rc[2] - 1, rc[1], black);
    draw_hline(dc->pix, rc[0], rc[2] - 1, rc[3] - 1, black);
    draw_vline(dc->pix, rc[0], rc[1], rc[3] - 1, black);
    draw_vline(dc->pix, rc[2] - 1, rc[1], rc[3] - 1, black);
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_DrawText(HDC hdc, const char *s, int cnt,
                                          void *rect, UINT fmt) {
    /* DT_CALCRECT = 0x400: compute the rect, draw nothing. */
    struct lsw_dc *dc = hdc;
    if (!s || !rect) return 0;
    if (cnt < 0) cnt = (int)strlen(s);
    int32_t *rc = rect;
    int w = cnt * 8, h = 16;
    if (fmt & 0x400) {
        /* DT_CALCRECT: grow the rect to fit. */
        rc[2] = rc[0] + w;
        rc[3] = rc[1] + h;
        return h;
    }
    /* DT_WORDBREAK / multiline: split on \n. */
    int y = rc[1], x = rc[0];
    int i = 0;
    while (i < cnt) {
        int start = i;
        while (i < cnt && s[i] != '\n') i++;
        text_blocks(dc, x, y, i - start);
        y += 16;
        if (i < cnt && s[i] == '\n') i++;
    }
    return h;
}

int __attribute__((ms_abi)) lsw_GetDeviceCaps(HDC hdc, int idx) {
    struct lsw_dc *dc = hdc;
    switch (idx) {
        case 8:  return 96;  /* LOGPIXELSX */
        case 10: return 96;  /* LOGPIXELSY */
        case 88: return 32;  /* BITSPIXEL */
        case 14: return (dc && dc->pix) ? dc->w : 1920; /* HORZRES */
        case 16: return (dc && dc->pix) ? dc->h : 1080; /* VERTRES */
        default: return 0;
    }
}

HFONT __attribute__((ms_abi)) lsw_CreateFontA(
    int h, int w, int esc, int ori, int weight, DWORD italic, DWORD underline,
    DWORD strike, DWORD charset, DWORD outprecision, DWORD clipprecision,
    DWORD quality, DWORD pitch, const char *face) {
    (void)w; (void)esc; (void)ori; (void)weight; (void)italic;
    (void)underline; (void)strike; (void)charset; (void)outprecision;
    (void)clipprecision; (void)quality; (void)pitch; (void)face;
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_FONT);
    if (!o) return NULL;
    o->height = h ? h : 16;
    return (HFONT)o;
}
HFONT __attribute__((ms_abi)) lsw_CreateFontW(
    int h, int w, int esc, int ori, int weight, DWORD italic, DWORD underline,
    DWORD strike, DWORD charset, DWORD outprecision, DWORD clipprecision,
    DWORD quality, DWORD pitch, const uint16_t *face) {
    (void)w; (void)esc; (void)ori; (void)weight; (void)italic;
    (void)underline; (void)strike; (void)charset; (void)outprecision;
    (void)clipprecision; (void)quality; (void)pitch; (void)face;
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_FONT);
    if (!o) return NULL;
    o->height = h ? h : 16;
    return (HFONT)o;
}
HFONT __attribute__((ms_abi)) lsw_CreateFontIndirectA(const void *lf) {
    int h = 16;
    if (lf) memcpy(&h, lf, 4);
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_FONT);
    if (!o) return NULL;
    o->height = h ? h : 16;
    return (HFONT)o;
}
HFONT __attribute__((ms_abi)) lsw_CreateFontIndirectW(const void *lf) {
    return lsw_CreateFontIndirectA(lf);
}
BOOL __attribute__((ms_abi)) lsw_GetTextMetricsA(HDC hdc, void *tm) {
    (void)hdc;
    if (!tm) return 0;
    /* TEXTMETRIC: 56 bytes. */
    memset(tm, 0, 56);
    int32_t *t = tm;
    t[0] = 16; /* tmHeight */
    t[1] = 12; /* tmAscent */
    t[2] = 4;  /* tmDescent */
    t[5] = 8;  /* tmAveCharWidth */
    t[6] = 8;  /* tmMaxCharWidth */
    t[7] = 400; /* tmWeight */
    uint8_t *b = tm;
    b[48] = 32;  /* tmFirstChar */
    b[49] = 126; /* tmLastChar */
    b[50] = '?'; /* tmDefaultChar */
    b[51] = ' '; /* tmBreakChar */
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_GetTextMetricsW(HDC hdc, void *tm) {
    return lsw_GetTextMetricsA(hdc, tm);
}
BOOL __attribute__((ms_abi)) lsw_GetTextExtentPoint32A(HDC hdc, const char *s,
                                                       int cnt, void *sz) {
    (void)hdc; (void)s;
    if (!sz) return 0;
    int32_t *p = sz;
    p[0] = cnt * 8;
    p[1] = 16;
    return 1;
}

HPEN __attribute__((ms_abi)) lsw_CreatePen(int style, int width,
                                           COLORREF color) {
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_PEN);
    if (!o) return NULL;
    o->style = style; o->width = width ? width : 1; o->color = color;
    return (HPEN)o;
}
HBRUSH __attribute__((ms_abi)) lsw_CreateSolidBrush(COLORREF color) {
    struct lsw_gdiobj *o = gdiobj_new(GDIOBJ_BRUSH);
    if (!o) return NULL;
    o->color = color;
    return (HBRUSH)o;
}
HBRUSH __attribute__((ms_abi)) lsw_CreateHatchBrush(int style,
                                                    COLORREF color) {
    (void)style; /* hatch pattern ignored: solid fill. */
    return lsw_CreateSolidBrush(color);
}
BOOL __attribute__((ms_abi)) lsw_MoveToEx(HDC hdc, int x, int y,
                                          void *prev) {
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    if (prev) {
        int32_t *p = prev;
        p[0] = dc->pen_x; p[1] = dc->pen_y;
    }
    dc->pen_x = x; dc->pen_y = y;
    return 1;
}
static void draw_line(struct lsw_dc *dc, int x0, int y0, int x1, int y1) {
    uint32_t c = colorref_to_pix(pen_color(dc->pen));
    int dx = abs(x1 - x0), sx = x0 < x1 ? 1 : -1;
    int dy = -abs(y1 - y0), sy = y0 < y1 ? 1 : -1;
    int err = dx + dy;
    for (;;) {
        if (x0 >= 0 && y0 >= 0 && x0 < dc->w && y0 < dc->h)
            fill_rect_pix(dc->pix, x0, y0, 1, 1, c);
        if (x0 == x1 && y0 == y1) break;
        int e2 = 2 * err;
        if (e2 >= dy) { err += dy; x0 += sx; }
        if (e2 <= dx) { err += dx; y0 += sy; }
    }
}
BOOL __attribute__((ms_abi)) lsw_LineTo(HDC hdc, int x, int y) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc)) return 0;
    draw_line(dc, dc->pen_x, dc->pen_y, x, y);
    dc->pen_x = x; dc->pen_y = y;
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_Ellipse(HDC hdc, int l, int t, int r,
                                         int b) {
    /* Approximate: bounding-box outline. */
    return lsw_Rectangle(hdc, l, t, r, b);
}
BOOL __attribute__((ms_abi)) lsw_Polygon(HDC hdc, const void *pts, int cnt) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc) || !pts || cnt < 2) return 0;
    const int32_t *p = pts;
    int i;
    for (i = 0; i < cnt - 1; i++)
        draw_line(dc, p[i * 2], p[i * 2 + 1], p[(i + 1) * 2],
                  p[(i + 1) * 2 + 1]);
    draw_line(dc, p[(cnt - 1) * 2], p[(cnt - 1) * 2 + 1], p[0], p[1]);
    return 1;
}
BOOL __attribute__((ms_abi)) lsw_Polyline(HDC hdc, const void *pts, int cnt) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc) || !pts || cnt < 2) return 0;
    const int32_t *p = pts;
    int i;
    for (i = 0; i < cnt - 1; i++)
        draw_line(dc, p[i * 2], p[i * 2 + 1], p[(i + 1) * 2],
                  p[(i + 1) * 2 + 1]);
    return 1;
}
int __attribute__((ms_abi)) lsw_SetROP2(HDC hdc, int rop) {
    struct lsw_dc *dc = hdc;
    if (!dc) return 0;
    int old = dc->rop2;
    dc->rop2 = rop;
    return old;
}
int __attribute__((ms_abi)) lsw_GetROP2(HDC hdc) {
    struct lsw_dc *dc = hdc;
    return dc ? dc->rop2 : 0;
}
COLORREF __attribute__((ms_abi)) lsw_GetPixel(HDC hdc, int x, int y) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc) || x < 0 || y < 0 || x >= dc->w || y >= dc->h) return 0xFFFFFFFF;
    uint32_t *data = pixman_image_get_data(dc->pix);
    int stride = pixman_image_get_stride(dc->pix) / 4;
    return pix_to_colorref(data[y * stride + x]);
}
COLORREF __attribute__((ms_abi)) lsw_SetPixel(HDC hdc, int x, int y,
                                              COLORREF c) {
    struct lsw_dc *dc = hdc;
    if (!dc_is(dc) || x < 0 || y < 0 || x >= dc->w || y >= dc->h) return 0xFFFFFFFF;
    uint32_t *data = pixman_image_get_data(dc->pix);
    int stride = pixman_image_get_stride(dc->pix) / 4;
    COLORREF old = pix_to_colorref(data[y * stride + x]);
    data[y * stride + x] = colorref_to_pix(c);
    return old;
}

/* ============================================================
 * DefWindowProc — default handling.
 * ============================================================ */
static struct lsw_class *class_find_atom(uint16_t atom) {
    int i;
    for (i = 0; i < LSW_MAX_CLASSES; i++)
        if (g_classes[i].used && g_classes[i].atom == atom)
            return &g_classes[i];
    return NULL;
}
LRESULT __attribute__((ms_abi)) lsw_DefWindowProcW(HWND hwnd, UINT msg,
                                                   WPARAM wp, LPARAM lp) {
    switch (msg) {
        case WM_CLOSE:
            lsw_DestroyWindow(hwnd);
            return 0;
        case WM_DESTROY:
            lsw_PostQuitMessage(0);
            return 0;
        case WM_NCDESTROY:
            return 0;
        case WM_CREATE:
            return 0;
        case WM_SHOWWINDOW:
            return 0;
        case WM_SETCURSOR:
            return 1;
        case WM_ERASEBKGND: {
            /* Fill with the class background brush. */
            struct lsw_dc *dc = (struct lsw_dc *)wp;
            if (!dc_is(dc)) return 0;
            HBRUSH bg = NULL;
            pthread_mutex_lock(&g_win_lock);
            struct lsw_window *win = win_find(hwnd);
            if (win) {
                struct lsw_class *c = class_find_atom(win->atom);
                if (c) bg = c->hbrBackground;
            }
            pthread_mutex_unlock(&g_win_lock);
            COLORREF col = bg ? brush_color(bg) : 0x00FFFFFF;
            if (col == 0xFFFFFFFF) return 1; /* NULL_BRUSH */
            int w = 0, h = 0;
            lsw_wl_window_size(hwnd, &w, &h);
            fill_rect_pix(dc->pix, 0, 0, w, h, colorref_to_pix(col));
            return 1;
        }
        case WM_PAINT: {
            /* Default paint: BeginPaint/EndPaint (erases background). */
            lsw_PAINTSTRUCT ps;
            HDC hdc = lsw_BeginPaint(hwnd, &ps);
            if (hdc) lsw_EndPaint(hwnd, &ps);
            return 0;
        }
        default:
            return 0;
    }
}
LRESULT __attribute__((ms_abi)) lsw_DefWindowProcA(HWND hwnd, UINT msg,
                                                   WPARAM wp, LPARAM lp) {
    return lsw_DefWindowProcW(hwnd, msg, wp, lp);
}
