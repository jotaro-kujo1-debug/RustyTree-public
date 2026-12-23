/* wl_probe: real libwayland-client linkage check, headless-honest.
 * Connects to $WAYLAND_DISPLAY if a compositor exists and lists
 * registry globals; with no display it reports that plainly and
 * exits 2. This proves the client library path the registry's
 * FakeCompositor seam will bind to; it is not a compositor proof.
 * Build: gcc -O2 -o wl_probe wl_probe.c -lwayland-client */
#include <stdio.h>
#include <string.h>
#include <wayland-client.h>

static void reg(void *d, struct wl_registry *r, uint32_t id,
                const char *iface, uint32_t ver) {
    (void)d; (void)r;
    if (!strcmp(iface, "wl_compositor") || !strcmp(iface, "wl_shm") ||
        !strcmp(iface, "xdg_wm_base") || !strcmp(iface, "wl_seat"))
        printf("global %u %s v%u\n", id, iface, ver);
}
static void reg_rm(void *d, struct wl_registry *r, uint32_t id) {
    (void)d; (void)r; (void)id;
}
static const struct wl_registry_listener rl = { reg, reg_rm };

int main(void) {
    struct wl_display *dp = wl_display_connect(NULL);
    if (!dp) {
        printf("no wayland display (headless): client lib linked, "
               "compositor proof pending PC\n");
        return 2;
    }
    struct wl_registry *r = wl_display_get_registry(dp);
    wl_registry_add_listener(r, &rl, NULL);
    wl_display_roundtrip(dp);
    wl_registry_destroy(r);
    wl_display_disconnect(dp);
    printf("wayland registry roundtrip ok\n");
    return 0;
}
