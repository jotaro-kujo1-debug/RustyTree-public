/* test_harness.c — Linux harness for the portable core.
 * Feeds frames through seat_serve over in-memory buffers with a
 * fake registry map (same shape as vmci-seat roundtrip.rs fake
 * guest: "LXDirect\Version" -> "10.0.19045"). This proves framing
 * and dispatch only; it is not a Windows or VMCI proof. */
#define _GNU_SOURCE
#include "seat_core.h"
#include "clip_listener.h"
#include "clip_source.h"
#include "shell_agent.h"

#include <stdio.h>
#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)

static int failures = 0;
#define CHECK(cond, name) do { \
    if (cond) { printf("PASS %s\n", name); } \
    else { printf("FAIL %s\n", name); failures++; } \
} while (0)

/* ---- fake clipboard change source for the guest agent
 * listener membrane: queued notifications + render modes.
 * No real clipboard anywhere near this. ---- */
struct fake_clip_source {
    struct clip_change_event queue[16];
    int qlen, qpos, poll_calls, render_calls;
    int poll_error;   /* next poll returns -1 once */
    int render_mode;  /* 0 good, 1 oversize, 2 empty, 3 error */
};
static int fake_clip_poll(void *ctx, struct clip_change_event *ev)
{
    struct fake_clip_source *f = ctx;
    f->poll_calls++;
    if (f->poll_error) { f->poll_error = 0; return -1; }
    if (f->qpos >= f->qlen)
        return 0;
    *ev = f->queue[f->qpos++];
    return 1;
}
static int32_t fake_clip_render(void *ctx, const char *format,
                                uint8_t *out, size_t cap,
                                size_t *out_len)
{
    static const uint8_t hello16[12] = {
        'h',0,'e',0,'l',0,'l',0,'o',0,0,0 };
    struct fake_clip_source *f = ctx;
    f->render_calls++;
    *out_len = 0;
    if (f->render_mode == 1) {
        *out_len = cap + 1;
        return STATUS_BUFFER_TOO_SMALL;
    }
    if (f->render_mode == 2)
        return STATUS_OK; /* empty payload */
    if (f->render_mode == 3)
        return STATUS_NOT_IMPLEMENTED;
    if (strcmp(format, "cf-unicodetext") == 0) {
        if (cap < sizeof(hello16))
            return STATUS_BUFFER_TOO_SMALL;
        memcpy(out, hello16, sizeof(hello16));
        *out_len = sizeof(hello16);
        return STATUS_OK;
    }
    if (cap < 3)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(out, "hi", 3); /* "hi\0" */
    *out_len = 3;
    return STATUS_OK;
}
static void fake_clip_push(struct fake_clip_source *f,
                           uint32_t kind, uint64_t seq,
                           const char *csv)
{
    struct clip_change_event *ev = &f->queue[f->qlen++];
    memset(ev, 0, sizeof(*ev));
    ev->kind = kind;
    ev->seq = seq;
    if (csv)
        snprintf(ev->formats_csv, sizeof(ev->formats_csv),
                 "%s", csv);
}

/* ---- fake shell-agent source: injected identity +
 * window set, no real guest window anywhere near this.
 * The real source is shell_agent_win.c (EnumWindows +
 * token SID/session/profile), proven under Wine by
 * test_shell_agent.sh. ---- */
struct fake_shell_source {
    struct shell_agent_identity ident;
    struct shell_agent_window wins[8];
    uint32_t nwins;
    struct shell_agent_tray tray[4];
    uint32_t ntray;
    struct shell_agent_launch launch[8];
    uint32_t nlaunch;
    struct shell_agent_toast toast[8];
    uint32_t ntoasts;
    struct shell_agent_jump jump[8];
    uint32_t njumps;
    struct shell_agent_assoc assoc[8];
    uint32_t nassocs;
    uint32_t nlaunch_report; /* 0 = report nlaunch */
    int read_error;
    int overflow; /* report nwins > cap */
};
static int fake_shell_read(void *ctx,
                           struct shell_agent_identity *ident,
                           struct shell_agent_window *wins,
                           uint32_t cap, uint32_t *nwins,
                           struct shell_agent_tray *tray,
                           uint32_t tray_cap, uint32_t *ntray,
                           struct shell_agent_launch *launch,
                           uint32_t launch_cap,
                           uint32_t *nlaunch,
                           struct shell_agent_toast *toast,
                           uint32_t toast_cap,
                           uint32_t *ntoast,
                           struct shell_agent_jump *jump,
                           uint32_t jump_cap,
                           uint32_t *njump,
                           struct shell_agent_assoc *assoc,
                           uint32_t assoc_cap,
                           uint32_t *nassoc)
{
    struct fake_shell_source *f = ctx;
    uint32_t i, n = f->nwins < cap ? f->nwins : cap;
    if (f->read_error)
        return -1;
    *ident = f->ident;
    for (i = 0; i < n; i++)
        wins[i] = f->wins[i];
    *nwins = f->overflow ? cap + 1 : f->nwins;
    for (i = 0; i < f->ntray && i < tray_cap; i++)
        tray[i] = f->tray[i];
    *ntray = f->ntray;
    for (i = 0; i < f->nlaunch && i < launch_cap; i++)
        launch[i] = f->launch[i];
    /* Overflow fixture: fill the rest of cap with
     * generated distinct entries, report over cap. */
    for (; i < launch_cap && i < f->nlaunch_report; i++) {
        memset(&launch[i], 0, sizeof(launch[i]));
        snprintf(launch[i].name, sizeof(launch[i].name),
                 "App %u", i);
        snprintf(launch[i].target,
                 sizeof(launch[i].target),
                 "C:\\Apps\\app%u.exe", i);
    }
    *nlaunch = f->nlaunch_report ? f->nlaunch_report
                                  : f->nlaunch;
    for (i = 0; i < f->ntoasts && i < toast_cap; i++)
        toast[i] = f->toast[i];
    *ntoast = f->ntoasts;
    for (i = 0; i < f->njumps && i < jump_cap; i++)
        jump[i] = f->jump[i];
    *njump = f->njumps;
    for (i = 0; i < f->nassocs && i < assoc_cap; i++)
        assoc[i] = f->assoc[i];
    *nassoc = f->nassocs;
    return 0;
}
static int seat_sink(void *ctx, const char *record)
{
    (void)ctx;
    return seat_shell_apply(record);
}
/* Fake frame capture (2026-12-25 frame origination):
 * pattern BGRA at a set size/seed, or blank/fail.
 * Real capture is PrintWindow in shell_agent_win.c,
 * unrun here. */
struct fake_capture {
    uint32_t w, h;
    uint8_t seed;
    int blank;
    int fail;
    int calls;
};
static uint8_t fake_capture_buf[256 * 192 * 4];
static int fake_capture_fn(void *ctx, uint64_t hwnd,
                           int32_t *x, int32_t *y,
                           uint32_t *w, uint32_t *h,
                           const uint8_t **pixels,
                           uint32_t *stride)
{
    struct fake_capture *f = ctx;
    uint32_t i, n;
    (void)hwnd;
    f->calls++;
    if (f->fail)
        return -1;
    *x = 10;
    *y = 20;
    *w = f->w;
    *h = f->h;
    n = f->w * f->h * 4u;
    for (i = 0; i < n; i++)
        fake_capture_buf[i] = f->blank ? 0
            : (uint8_t)(f->seed + i * 7u);
    *pixels = fake_capture_buf;
    *stride = f->w * 4u;
    return 0;
}
static int frame_sink_fn(void *ctx, uint32_t session,
                         const char *sid, uint64_t hwnd,
                         uint64_t seq, int32_t x,
                         int32_t y, uint32_t w,
                         uint32_t h,
                         const uint8_t *pixels,
                         size_t pixel_len)
{
    (void)ctx;
    return seat_frame_deposit(session, sid, hwnd, seq,
                              x, y, w, h, pixels,
                              pixel_len);
}
struct fake_cursor {
    uint64_t hwnd;
    uint32_t shape;
    int fail;
    int calls;
};
static int fake_cursor_fn(void *ctx, uint64_t *hwnd,
                          uint32_t *shape)
{
    struct fake_cursor *f = ctx;
    f->calls++;
    if (f->fail)
        return -1;
    *hwnd = f->hwnd;
    *shape = f->shape;
    return 0;
}
static int cursor_sink_fn(void *ctx, uint32_t session,
                          const char *sid, uint64_t hwnd,
                          uint64_t seq, uint32_t shape)
{
    (void)ctx;
    return seat_cursor_deposit(session, sid, hwnd, seq,
                               shape);
}
struct counting_sink {
    int calls;
    int refuse_at; /* 1-based call to refuse once, 0=never */
    int transport_at; /* 1-based call to fail -1, 0=never */
};
static int counting_sink_fn(void *ctx, const char *record)
{
    struct counting_sink *s = ctx;
    (void)record;
    s->calls++;
    if (s->refuse_at && s->calls == s->refuse_at) {
        s->refuse_at = 0;
        return 0;
    }
    if (s->transport_at && s->calls == s->transport_at)
        return -1;
    return 1;
}
struct capture_sink { char text[8192]; int calls; };
static int capture_sink_fn(void *ctx, const char *record)
{
    struct capture_sink *c = ctx;
    size_t used = strlen(c->text);
    c->calls++;
    if (used + 2 < sizeof(c->text)) {
        strncat(c->text, record,
                sizeof(c->text) - used - 2);
        strcat(c->text, "\n");
    }
    return 1;
}
static void fake_shell_win(struct fake_shell_source *f,
                           uint64_t hwnd, const char *group,
                           const char *title, int focused)
{
    struct shell_agent_window *w = &f->wins[f->nwins++];
    memset(w, 0, sizeof(*w));
    w->hwnd = hwnd;
    w->pid = 4242;
    snprintf(w->group, sizeof(w->group), "%s", group);
    snprintf(w->title, sizeof(w->title), "%s", title);
    w->focused = focused;
}

/* Fake host->guest intent apply: records kind/hwnd and
 * flips the fake source focus, so the next agent poll
 * originates the real new focus (closed loop). Real
 * apply is shell_agent_win_apply, unproven in guest. */
struct fake_shell_apply {
    struct fake_shell_source *fs;
    int calls;
    int last_kind;
    uint64_t last_hwnd;
    uint32_t last_uid, last_cb, last_ver;
};
static int fake_shell_apply_fn(void *ctx, int kind,
                               uint64_t hwnd, uint32_t uid,
                               uint32_t cb, uint32_t ver)
{
    struct fake_shell_apply *a = ctx;
    uint32_t i;
    a->calls++;
    a->last_kind = kind;
    a->last_hwnd = hwnd;
    a->last_uid = uid;
    a->last_cb = cb;
    a->last_ver = ver;
    if (kind == SHELL_AGENT_INTENT_START)
        return a->fs->ident.start_present ? 0 : -1;
    if (kind == SHELL_AGENT_INTENT_TRAY)
        return 0; /* recorded above; no fake delivery */
    if (kind == SHELL_AGENT_INTENT_MINIMIZE) {
        for (i = 0; i < a->fs->nwins; i++)
            if (a->fs->wins[i].hwnd == hwnd) {
                a->fs->wins[i].minimized = 1;
                a->fs->wins[i].focused = 0;
            }
        return 0;
    }
    if (kind == SHELL_AGENT_INTENT_MAXIMIZE) {
        for (i = 0; i < a->fs->nwins; i++)
            if (a->fs->wins[i].hwnd == hwnd)
                a->fs->wins[i].maximized = 1;
        return 0;
    }
    if (kind == SHELL_AGENT_INTENT_TASK_RESTORE) {
        for (i = 0; i < a->fs->nwins; i++)
            if (a->fs->wins[i].hwnd == hwnd) {
                a->fs->wins[i].maximized = 0;
                a->fs->wins[i].minimized = 0;
            }
        return 0;
    }
    if (kind == SHELL_AGENT_INTENT_CLOSE) {
        for (i = 0; i < a->fs->nwins; i++)
            if (a->fs->wins[i].hwnd == hwnd) {
                memmove(&a->fs->wins[i],
                        &a->fs->wins[i + 1],
                        (a->fs->nwins - i - 1) *
                            sizeof(a->fs->wins[0]));
                a->fs->nwins--;
                break;
            }
        return 0;
    }
    for (i = 0; i < a->fs->nwins; i++)
        a->fs->wins[i].focused =
            a->fs->wins[i].hwnd == hwnd;
    return 0;
}

/* Fake kind-11 launch fn: records the exact registry
 * entry handed over. Real launch is
 * shell_agent_win_launch (ShellExecuteA), Wine-proven
 * by test_shell_agent.sh. */
struct fake_shell_launch {
    int calls;
    char id[SHELL_AGENT_MAX_ID + 1];
    char target[SHELL_AGENT_MAX_TARGET + 1];
    char args[SHELL_AGENT_MAX_TARGET + 1];
    char workdir[SHELL_AGENT_MAX_TARGET + 1];
};
static int fake_shell_launch_fn(
    void *ctx, const struct shell_agent_launch *launch)
{
    struct fake_shell_launch *l = ctx;
    l->calls++;
    snprintf(l->id, sizeof(l->id), "%s", launch->id);
    snprintf(l->target, sizeof(l->target), "%s",
             launch->target);
    snprintf(l->args, sizeof(l->args), "%s", launch->args);
    snprintf(l->workdir, sizeof(l->workdir), "%s",
             launch->workdir);
    return 0;
}
struct fake_shell_pin {
    int calls;
    int last_kind;
    char id[SHELL_AGENT_MAX_ID + 1];
    char target[SHELL_AGENT_MAX_TARGET + 1];
};
static int fake_shell_pin_fn(
    void *ctx, int kind,
    const struct shell_agent_launch *launch)
{
    struct fake_shell_pin *l = ctx;
    l->calls++;
    l->last_kind = kind;
    snprintf(l->id, sizeof(l->id), "%s", launch->id);
    snprintf(l->target, sizeof(l->target), "%s",
             launch->target);
    return 0;
}
struct fake_shell_jump {
    int calls;
    char target[257];
};
static int fake_shell_jump_fn(
    void *ctx, const struct shell_agent_jump *jump)
{
    struct fake_shell_jump *l = ctx;
    l->calls++;
    snprintf(l->target, sizeof(l->target), "%s",
             jump->target);
    return 0;
}
static void fake_shell_launch_entry(
    struct fake_shell_source *f, const char *name,
    const char *target, const char *args,
    const char *workdir)
{
    struct shell_agent_launch *l = &f->launch[f->nlaunch++];
    memset(l, 0, sizeof(*l));
    snprintf(l->name, sizeof(l->name), "%s", name);
    snprintf(l->target, sizeof(l->target), "%s", target);
    snprintf(l->args, sizeof(l->args), "%s", args);
    snprintf(l->workdir, sizeof(l->workdir), "%s", workdir);
}

/* ---- fake Windows clipboard ops for the real change
 * source core (clip_source.c): sequence number, dirty
 * flag, examine/read modes. No real clipboard. ---- */
struct fake_clip_ops {
    uint32_t seq;
    int dirty;
    int start_fails, started, examine_calls, read_calls;
    int examine_fails; /* next examines return -1 this many */
    int read_mode;     /* 0 ok, 1 no-text, 2 open error */
    int has_text;
    int has_hdrop;
    uint8_t drop[512];
    size_t drop_len;
    int drop_mode; /* 0 ok, 2 open error */
    uint16_t units[64];
    size_t units_len;
    size_t big_units; /* when set, read reports this total */
    int write_mode; /* 0 ok, 1 refused, 2 cleared */
    int write_calls;
    int has_virtual;
    uint8_t descriptor[4 + 592];
    size_t descriptor_len;
    size_t virtual_len; /* pattern bytes (i % 251) */
    int virtual_mode;   /* 0 ok, 1 early EOF, 2 error */
    int write_virtual_calls;
    size_t write_virtual_desc_len;
    clip_pull_fn write_virtual_pull;
    void *write_virtual_pull_ctx;
    size_t write_count;
    uint32_t write_formats[3];
    uint8_t write_drop[512];
    size_t write_drop_len;
};
static int fake_ops_start(void *ctx)
{
    struct fake_clip_ops *f = ctx;
    if (f->start_fails)
        return -1;
    f->started = 1;
    return 0;
}
static void fake_ops_stop(void *ctx)
{
    ((struct fake_clip_ops *)ctx)->started = 0;
}
static int fake_ops_pump(void *ctx)
{
    struct fake_clip_ops *f = ctx;
    int d = f->dirty;
    f->dirty = 0;
    return d ? 1 : 0;
}
static uint32_t fake_ops_sequence(void *ctx)
{
    return ((struct fake_clip_ops *)ctx)->seq;
}
static int fake_ops_examine(void *ctx, uint32_t *seq_out,
                            int *has_text_out,
                            int *has_hdrop_out)
{
    struct fake_clip_ops *f = ctx;
    f->examine_calls++;
    if (f->examine_fails > 0) {
        f->examine_fails--;
        return -1; /* OpenClipboard held by another window */
    }
    *seq_out = f->seq;
    *has_text_out = f->has_text;
    *has_hdrop_out = f->has_hdrop;
    return 0;
}
static int fake_ops_read_hdrop(void *ctx, uint8_t *bytes,
                               size_t cap, size_t *bytes_out,
                               uint32_t *seq_out)
{
    struct fake_clip_ops *f = ctx;
    size_t copy;
    *seq_out = f->seq;
    if (f->drop_mode == 2)
        return CLIP_READ_ERROR;
    if (!f->has_hdrop)
        return CLIP_READ_NO_TEXT;
    *bytes_out = f->drop_len;
    copy = f->drop_len < cap ? f->drop_len : cap;
    memcpy(bytes, f->drop, copy);
    return f->drop_len > cap ? CLIP_READ_TOO_SMALL
                             : CLIP_READ_OK;
}
/* Build a wide DROPFILES block from ASCII paths. */
static void fake_ops_set_hdrop(struct fake_clip_ops *f,
                               const char *const *paths,
                               size_t n)
{
    size_t len = 20, i;
    memset(f->drop, 0, sizeof(f->drop));
    f->drop[0] = 20; /* pFiles */
    f->drop[16] = 1; /* fWide */
    for (i = 0; i < n; i++) {
        const char *p = paths[i];
        while (*p) {
            f->drop[len++] = (uint8_t)*p++;
            f->drop[len++] = 0;
        }
        len += 2; /* path NUL */
    }
    len += 2; /* list NUL */
    f->drop_len = len;
    f->has_hdrop = 1;
    f->drop_mode = 0;
}
static int fake_ops_read(void *ctx, uint16_t *units,
                         size_t cap, size_t *units_out,
                         uint32_t *seq_out)
{
    struct fake_clip_ops *f = ctx;
    size_t total, copy;
    f->read_calls++;
    *seq_out = f->seq;
    if (f->read_mode == 2)
        return CLIP_READ_ERROR;
    if (f->read_mode == 1 || !f->has_text)
        return CLIP_READ_NO_TEXT;
    total = f->big_units ? f->big_units : f->units_len;
    *units_out = total;
    copy = total < cap ? total : cap;
    if (copy > f->units_len)
        copy = f->units_len;
    memcpy(units, f->units, copy * sizeof(uint16_t));
    return total > cap ? CLIP_READ_TOO_SMALL : CLIP_READ_OK;
}
static int fake_ops_write(void *ctx,
                          const struct clip_write_block *blocks,
                          size_t count, uint32_t *seq_out)
{
    struct fake_clip_ops *f = ctx;
    size_t i;
    f->write_calls++;
    f->write_count = count;
    for (i = 0; i < count && i < 3; i++) {
        f->write_formats[i] = blocks[i].format;
        if (blocks[i].format == 15) {
            size_t copy = blocks[i].len < sizeof(f->write_drop)
                              ? blocks[i].len
                              : sizeof(f->write_drop);
            memcpy(f->write_drop, blocks[i].bytes, copy);
            f->write_drop_len = blocks[i].len;
        }
    }
    if (f->write_mode == 1)
        return CLIP_WRITE_REFUSED; /* nothing changed */
    f->seq++;
    *seq_out = f->seq;
    f->has_text = 0;
    f->has_hdrop = 0;
    if (f->write_mode == 2)
        return CLIP_WRITE_CLEARED; /* emptied, set failed */
    for (i = 0; i < count; i++) {
        if (blocks[i].format == 13 || blocks[i].format == 1)
            f->has_text = 1;
        if (blocks[i].format == 15)
            f->has_hdrop = 1;
    }
    f->dirty = 1; /* WM_CLIPBOARDUPDATE echo */
    return CLIP_WRITE_OK;
}
static int fake_ops_examine_virtual(void *ctx,
                                    int *has_virtual_out)
{
    *has_virtual_out =
        ((struct fake_clip_ops *)ctx)->has_virtual;
    return 0;
}
static int fake_ops_read_descriptor(void *ctx, uint8_t *bytes,
                                    size_t cap,
                                    size_t *bytes_out,
                                    uint32_t *seq_out)
{
    struct fake_clip_ops *f = ctx;
    size_t copy;
    *seq_out = f->seq;
    if (!f->has_virtual)
        return CLIP_READ_NO_TEXT;
    *bytes_out = f->descriptor_len;
    copy = f->descriptor_len < cap ? f->descriptor_len : cap;
    memcpy(bytes, f->descriptor, copy);
    return f->descriptor_len > cap ? CLIP_READ_TOO_SMALL
                                   : CLIP_READ_OK;
}
static int fake_ops_read_virtual(void *ctx, uint32_t index,
                                 uint64_t offset,
                                 uint8_t *bytes, size_t cap,
                                 size_t *bytes_out,
                                 int *eof_out,
                                 uint32_t *seq_out)
{
    struct fake_clip_ops *f = ctx;
    size_t i, n;
    *seq_out = f->seq;
    *bytes_out = 0;
    *eof_out = 0;
    if (!f->has_virtual || index != 0)
        return CLIP_READ_NO_TEXT;
    if (f->virtual_mode == 2)
        return CLIP_READ_ERROR;
    if (offset >= f->virtual_len) {
        *eof_out = 1;
        return CLIP_READ_OK;
    }
    n = f->virtual_len - (size_t)offset;
    if (n > cap)
        n = cap;
    if (f->virtual_mode == 1 && n > 10)
        n = 10; /* early EOF below */
    for (i = 0; i < n; i++)
        bytes[i] = (uint8_t)((offset + i) % 251);
    *bytes_out = n;
    *eof_out = f->virtual_mode == 1 ||
               offset + n >= f->virtual_len;
    return CLIP_READ_OK;
}
/* One-file descriptor: name + FD_FILESIZE|FD_ATTRIBUTES. */
static void fake_ops_set_virtual(struct fake_clip_ops *f,
                                 const char *name,
                                 uint64_t size)
{
    uint8_t *d;
    size_t i;
    memset(f->descriptor, 0, sizeof(f->descriptor));
    f->descriptor[0] = 1; /* cItems */
    d = f->descriptor + 4;
    d[0] = 0x44; /* FD_ATTRIBUTES|FD_FILESIZE */
    d[36] = 0x80; /* FILE_ATTRIBUTE_NORMAL */
    d[64] = (uint8_t)(size >> 32);
    d[68] = (uint8_t)size;
    d[69] = (uint8_t)(size >> 8);
    d[70] = (uint8_t)(size >> 16);
    d[71] = (uint8_t)(size >> 24);
    for (i = 0; name[i]; i++) {
        d[72 + i * 2] = (uint8_t)name[i];
        d[73 + i * 2] = 0;
    }
    f->descriptor_len = 4 + 592;
    f->virtual_len = (size_t)size;
    f->has_virtual = 1;
    f->virtual_mode = 0;
}
static int fake_ops_write_virtual(
    void *ctx, const uint8_t *descriptor,
    size_t descriptor_len, clip_pull_fn pull,
    void *pull_ctx, uint32_t *seq_out)
{
    struct fake_clip_ops *f = ctx;
    (void)descriptor;
    f->write_virtual_calls++;
    f->write_virtual_desc_len = descriptor_len;
    f->write_virtual_pull = pull;
    f->write_virtual_pull_ctx = pull_ctx;
    f->seq++;
    *seq_out = f->seq;
    f->has_virtual = 1;
    f->dirty = 1;
    return CLIP_WRITE_OK;
}
static const struct clip_source_ops fake_clip_ops_vt = {
    fake_ops_start, fake_ops_stop, fake_ops_pump,
    fake_ops_sequence, fake_ops_examine, fake_ops_read,
    fake_ops_read_hdrop, fake_ops_write,
    fake_ops_examine_virtual, fake_ops_read_descriptor,
    fake_ops_read_virtual, fake_ops_write_virtual
};
static void fake_ops_set_text(struct fake_clip_ops *f,
                              const uint16_t *units, size_t n)
{
    memcpy(f->units, units, n * sizeof(uint16_t));
    f->units_len = n;
    f->has_text = 1;
    f->big_units = 0;
}

/* ---- fake registry: static hits + writable store for set ---- */
struct fake_reg_store { int calls; enum seat_hive hive;
    char subkey[128]; char value[64]; uint32_t type;
    uint8_t data[256]; size_t data_len; };
static int32_t fake_reg_set(void *ctx, enum seat_hive hive,
                            const char *subkey, const char *value_name,
                            uint32_t type, const uint8_t *data,
                            size_t data_len)
{
    struct fake_reg_store *f = ctx;
    f->calls++; f->hive = hive; f->type = type;
    snprintf(f->subkey, sizeof(f->subkey), "%s", subkey);
    snprintf(f->value, sizeof(f->value), "%s", value_name);
    if (data_len > sizeof(f->data)) return STATUS_BUFFER_TOO_SMALL;
    memcpy(f->data, data, data_len);
    f->data_len = data_len;
    return STATUS_OK;
}
static int32_t fake_reg(void *ctx, enum seat_hive hive,
                        const char *subkey, const char *value_name,
                        uint8_t *out, size_t out_cap, size_t *out_len)
{
    (void)ctx;
    *out_len = 0;
    if (hive == SEAT_HIVE_HKLM && strcmp(subkey, "LXDirect") == 0 &&
        strcmp(value_name, "Version") == 0) {
        const char *v = "10.0.19045";
        size_t n = strlen(v);
        if (n > out_cap) return STATUS_BUFFER_TOO_SMALL;
        memcpy(out, v, n);
        *out_len = n;
        return STATUS_OK;
    }
    if (hive == SEAT_HIVE_HKCU &&
        strcmp(subkey, "Software\\RustyTree") == 0 &&
        strcmp(value_name, "Seat") == 0) {
        const char *v = "vmci";
        memcpy(out, v, 4);
        *out_len = 4;
        return STATUS_OK;
    }
    return STATUS_OBJECT_NAME_NOT_FOUND;
}

/* ---- fake registry enumeration (service 80): in-memory tree.
 * HKCU\Software\RustyTree: subkeys SeatProof, Doorbell;
 * values ""=SZ "root", Seat=SZ "vmci", Count=DWORD 7 (string
 * data verbatim incl. NUL, as stored). HKLM\LXDirect: value
 * Version. HKCU root: subkey Software. Else not-found. ---- */
struct fake_reg_enum { int calls; };
static int32_t fake_reg_enum(void *ctx, enum seat_hive hive,
                             const char *subkey, uint32_t kind,
                             uint32_t index, char *name,
                             size_t name_cap, size_t *name_len,
                             uint32_t *type, uint8_t *data,
                             size_t data_cap, size_t *data_len)
{
    static const char *rt_sub[] = { "SeatProof", "Doorbell" };
    static const struct { const char *name; uint32_t type;
                          const char *data; size_t len; } rt_val[] = {
        { "", SEAT_REG_SZ, "root", 5 },
        { "Seat", SEAT_REG_SZ, "vmci", 5 },
        { "Count", SEAT_REG_DWORD, "\7\0\0\0", 4 },
    };
    struct fake_reg_enum *f = ctx;
    f->calls++;
    *name_len = 0; *data_len = 0; *type = 0;
    if (hive == SEAT_HIVE_HKCU &&
        strcmp(subkey, "Software\\RustyTree") == 0) {
        if (kind == SEAT_REG_ENUM_SUBKEYS) {
            if (index >= 2) return STATUS_NO_MORE_ENTRIES;
            if (strlen(rt_sub[index]) > name_cap)
                return STATUS_BUFFER_TOO_SMALL;
            memcpy(name, rt_sub[index], strlen(rt_sub[index]));
            *name_len = strlen(rt_sub[index]);
            return STATUS_OK;
        }
        if (index >= 3) return STATUS_NO_MORE_ENTRIES;
        if (strlen(rt_val[index].name) > name_cap ||
            rt_val[index].len > data_cap)
            return STATUS_BUFFER_TOO_SMALL;
        memcpy(name, rt_val[index].name, strlen(rt_val[index].name));
        *name_len = strlen(rt_val[index].name);
        *type = rt_val[index].type;
        memcpy(data, rt_val[index].data, rt_val[index].len);
        *data_len = rt_val[index].len;
        return STATUS_OK;
    }
    if (hive == SEAT_HIVE_HKLM && strcmp(subkey, "LXDirect") == 0) {
        if (kind == SEAT_REG_ENUM_SUBKEYS || index >= 1)
            return STATUS_NO_MORE_ENTRIES;
        if (7 > name_cap || 11 > data_cap)
            return STATUS_BUFFER_TOO_SMALL;
        memcpy(name, "Version", 7); *name_len = 7;
        *type = SEAT_REG_SZ;
        memcpy(data, "10.0.19045", 11); *data_len = 11;
        return STATUS_OK;
    }
    if (hive == SEAT_HIVE_HKCU && subkey[0] == '\0') {
        if (kind == SEAT_REG_ENUM_VALUES || index >= 1)
            return STATUS_NO_MORE_ENTRIES;
        memcpy(name, "Software", 8); *name_len = 8;
        return STATUS_OK;
    }
    return STATUS_OBJECT_NAME_NOT_FOUND;
}

/* ---- fake window lister: ctx int mode 0=hit 1=empty 2=oversize ---- */
static int32_t fake_win_list(void *ctx, uint8_t *out, size_t out_cap,
                             size_t *out_len)
{
    int mode = *(int *)ctx;
    static const char lines[] =
        "12345\t4242\tNotepad\n67890\t4242\tExplorer\n";
    *out_len = 0;
    if (mode == 1)
        return STATUS_OK; /* empty desktop: ok, no data */
    if (mode == 2)
        return STATUS_BUFFER_TOO_SMALL; /* list exceeds frame cap */
    if (sizeof(lines) - 1 > out_cap)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(out, lines, sizeof(lines) - 1);
    *out_len = sizeof(lines) - 1;
    return STATUS_OK;
}

/* ---- fake surface lister: same modes as fake_win_list ---- */
static int32_t fake_surface_list(void *ctx, uint8_t *out, size_t out_cap,
                                 size_t *out_len)
{
    int mode = *(int *)ctx;
    static const char lines[] =
        "12345\t4242\t10\t20\t800\t600\tBGRA8\t0\tNotepad\n"
        "67890\t4242\t-5\t0\t1920\t1080\tBGRA8\t0\tExplorer\n";
    *out_len = 0;
    if (mode == 1)
        return STATUS_OK;
    if (mode == 2)
        return STATUS_BUFFER_TOO_SMALL;
    if (sizeof(lines) - 1 > out_cap)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(out, lines, sizeof(lines) - 1);
    *out_len = sizeof(lines) - 1;
    return STATUS_OK;
}

/* ---- fake spawner: ctx mode 0=hit 1=error; counts calls,
 * records last cmdline ---- */
struct fake_spawn { int mode; int calls; char last[256]; };
static int32_t fake_spawn(void *ctx, char *cmdline,
                          uint8_t *out, size_t out_cap,
                          size_t *out_len)
{
    struct fake_spawn *f = ctx;
    f->calls++;
    snprintf(f->last, sizeof(f->last), "%s", cmdline);
    *out_len = 0;
    if (f->mode == 1)
        return STATUS_OBJECT_NAME_NOT_FOUND;
    if (out_cap < 4) return STATUS_BUFFER_TOO_SMALL;
    memcpy(out, "4242", 4);
    *out_len = 4;
    return STATUS_OK;
}


/* ---- fake named events: retained manual-reset table ---- */
struct fake_events { char name[4][64]; int signaled[4]; int count; int calls; };
static int32_t fake_event(void *ctx, int signal, const char *name)
{
    struct fake_events *e = ctx;
    int i;
    e->calls++;
    for (i = 0; i < e->count; i++)
        if (strcmp(e->name[i], name) == 0)
            break;
    if (i == e->count) {
        if (e->count >= 4) return STATUS_BUFFER_TOO_SMALL;
        snprintf(e->name[i], sizeof(e->name[i]), "%s", name);
        e->signaled[i] = 0;
        e->count++;
    }
    if (signal) {
        e->signaled[i] = 1;
        return STATUS_OK;
    }
    return e->signaled[i] ? STATUS_OK : STATUS_WAIT_TIMEOUT;
}


static size_t build_frame(uint8_t *dst, uint32_t service,
                          const void *payload, size_t len);
/* ---- fake NTFS manager: one in-memory file + dir listing ---- */
struct fake_file_store { int calls; uint8_t data[256]; size_t len; };
static int32_t fake_file(void *ctx, const struct seat_file_op *op,
                         uint8_t *out, size_t out_cap, size_t *out_len)
{
    struct fake_file_store *f = ctx;
    f->calls++;
    *out_len = 0;
    switch (op->kind) {
    case SEAT_FILE_LIST: {
        static const char lines[] = "SeatProof.txt\t11\t0\nDocs\t0\t1\n";
        if (sizeof(lines) - 1 > out_cap) return STATUS_BUFFER_TOO_SMALL;
        memcpy(out, lines, sizeof(lines) - 1);
        *out_len = sizeof(lines) - 1;
        return STATUS_OK;
    }
    case SEAT_FILE_STAT:
        if (out_cap < 24) return STATUS_BUFFER_TOO_SMALL;
        memset(out, 0, 24);
        out[0] = (uint8_t)f->len;
        *out_len = 24;
        return STATUS_OK;
    case SEAT_FILE_READ: {
        size_t avail = op->offset < f->len ? f->len - (size_t)op->offset : 0;
        size_t n = avail < op->length ? avail : op->length;
        if (n > out_cap) n = out_cap;
        memcpy(out, f->data + op->offset, n);
        *out_len = n;
        return STATUS_OK;
    }
    case SEAT_FILE_WRITE:
        if ((op->flags & SEAT_FILE_FLAG_CREATE) && op->offset == 0)
            f->len = 0;
        if (op->offset + op->data_len > sizeof(f->data))
            return STATUS_BUFFER_TOO_SMALL;
        memcpy(f->data + op->offset, op->data, op->data_len);
        if (op->offset + op->data_len > f->len)
            f->len = op->offset + op->data_len;
        memset(out, 0, 4);
        out[0] = (uint8_t)op->data_len;
        *out_len = 4;
        return STATUS_OK;
    default:
        return STATUS_NOT_IMPLEMENTED;
    }
}
static size_t build_file_rw(uint8_t *dst, uint32_t service,
                            uint64_t offset, uint32_t word,
                            const char *path, const void *data,
                            size_t data_len)
{
    uint8_t pl[1024];
    size_t plen = strlen(path), i;
    uint32_t f[4] = { (uint32_t)offset, (uint32_t)(offset >> 32),
                      word, (uint32_t)plen };
    for (i = 0; i < 4; i++) {
        pl[i*4] = f[i] & 0xff; pl[i*4+1] = (f[i] >> 8) & 0xff;
        pl[i*4+2] = (f[i] >> 16) & 0xff; pl[i*4+3] = (f[i] >> 24) & 0xff;
    }
    memcpy(pl + 16, path, plen);
    if (data_len) memcpy(pl + 16 + plen, data, data_len);
    return build_frame(dst, service, pl, 16 + plen + data_len);
}

/* ---- in-memory stream ---- */
struct mem {
    const uint8_t *in; size_t in_len, in_pos;
    uint8_t out[SEAT_MAX_FRAME + 64]; size_t out_len;
};
static int mem_read(void *ctx, uint8_t *buf, size_t len)
{
    struct mem *m = ctx;
    size_t avail = m->in_len - m->in_pos;
    if (avail == 0) return 0;
    if (len > avail) len = avail;
    /* Feed one byte at a time sometimes: framing must not assume
     * whole-frame reads. */
    if (len > 3) len = 3;
    memcpy(buf, m->in + m->in_pos, len);
    m->in_pos += len;
    return (int)len;
}
static int mem_write(void *ctx, const uint8_t *buf, size_t len)
{
    struct mem *m = ctx;
    if (m->out_len + len > sizeof(m->out)) return -1;
    memcpy(m->out + m->out_len, buf, len);
    m->out_len += len;
    return 0;
}

static size_t build_frame(uint8_t *dst, uint32_t service,
                          const void *payload, size_t len)
{
    dst[0] = service & 0xff; dst[1] = (service >> 8) & 0xff;
    dst[2] = (service >> 16) & 0xff; dst[3] = (service >> 24) & 0xff;
    dst[4] = len & 0xff; dst[5] = (len >> 8) & 0xff;
    dst[6] = (len >> 16) & 0xff; dst[7] = (len >> 24) & 0xff;
    memcpy(dst + 8, payload, len);
    return 8 + len;
}

/* ---- fake input injector: records last event ---- */
struct fake_input { int calls; struct seat_input_event last; };
static int32_t fake_input(void *ctx, const struct seat_input_event *ev,
                          uint32_t *injected)
{
    struct fake_input *f = ctx;
    f->calls++;
    f->last = *ev;
    *injected = ev->kind == SEAT_INPUT_MOUSE_BUTTON ||
                        ev->kind == SEAT_INPUT_MOUSE_WHEEL ? 2 : 1;
    return STATUS_OK;
}
static size_t build_input(uint8_t *dst, uint32_t version, uint64_t hwnd,
                          uint32_t kind, int32_t x, int32_t y,
                          uint32_t code, uint32_t flags)
{
    uint8_t pl[SEAT_INPUT_SIZE];
    uint32_t f[8] = { version, (uint32_t)hwnd, (uint32_t)(hwnd >> 32),
                      kind, (uint32_t)x, (uint32_t)y, code, flags };
    int i;
    for (i = 0; i < 8; i++) {
        pl[i*4] = f[i] & 0xff; pl[i*4+1] = (f[i] >> 8) & 0xff;
        pl[i*4+2] = (f[i] >> 16) & 0xff; pl[i*4+3] = (f[i] >> 24) & 0xff;
    }
    return build_frame(dst, SVC_INPUT, pl, sizeof(pl));
}

/* ---- fake window-state layer: one stateful window ---- */
struct fake_state { int calls; struct seat_state_req last;
                    struct seat_window_state ws; };
static int32_t fake_state(void *ctx, const struct seat_state_req *req,
                          struct seat_window_state *ws)
{
    struct fake_state *f = ctx;
    f->calls++; f->last = *req;
    if (req->hwnd != 12345)
        return (int32_t)0xC0000008u; /* STATUS_INVALID_HANDLE */
    switch (req->op) {
    case SEAT_STATE_MOVE_RESIZE:
        f->ws.x = req->x; f->ws.y = req->y;
        f->ws.w = req->w; f->ws.h = req->h;
        f->ws.flags &= ~SEAT_STATE_FLAG_MINIMIZED;
        break;
    case SEAT_STATE_MINIMIZE:
        f->ws.flags |= SEAT_STATE_FLAG_MINIMIZED;
        f->ws.flags &= ~SEAT_STATE_FLAG_MAXIMIZED;
        break;
    case SEAT_STATE_MAXIMIZE:
        f->ws.flags |= SEAT_STATE_FLAG_MAXIMIZED;
        f->ws.flags &= ~SEAT_STATE_FLAG_MINIMIZED;
        break;
    case SEAT_STATE_RESTORE:
        f->ws.flags &= ~(SEAT_STATE_FLAG_MINIMIZED |
                         SEAT_STATE_FLAG_MAXIMIZED);
        break;
    case SEAT_STATE_CLOSE:
        *ws = f->ws;
        ws->flags |= SEAT_STATE_FLAG_CLOSING;
        return STATUS_OK;
    default: break; /* query: no change */
    }
    *ws = f->ws;
    return STATUS_OK;
}
static size_t build_state(uint8_t *dst, uint32_t version, uint64_t hwnd,
                          uint32_t op, int32_t x, int32_t y,
                          int32_t w, int32_t h, uint32_t flags)
{
    uint8_t pl[SEAT_STATE_REQ_SIZE];
    uint32_t f[9] = { version, (uint32_t)hwnd, (uint32_t)(hwnd >> 32),
                      op, (uint32_t)x, (uint32_t)y, (uint32_t)w,
                      (uint32_t)h, flags };
    int i;
    for (i = 0; i < 9; i++) {
        pl[i*4] = f[i] & 0xff; pl[i*4+1] = (f[i] >> 8) & 0xff;
        pl[i*4+2] = (f[i] >> 16) & 0xff; pl[i*4+3] = (f[i] >> 24) & 0xff;
    }
    return build_frame(dst, SVC_WINDOW_STATE, pl, sizeof(pl));
}

static size_t build_reg_enum(uint8_t *dst, uint32_t version,
                             uint32_t kind, uint32_t start,
                             uint32_t max_count, uint32_t reserved,
                             const char *path)
{
    uint8_t pl[24 + 128];
    size_t path_len = strlen(path);
    uint32_t f[6] = { version, kind, start, max_count, reserved,
                      (uint32_t)path_len };
    int i;
    for (i = 0; i < 6; i++) {
        pl[i*4] = f[i] & 0xff; pl[i*4+1] = (f[i] >> 8) & 0xff;
        pl[i*4+2] = (f[i] >> 16) & 0xff; pl[i*4+3] = (f[i] >> 24) & 0xff;
    }
    memcpy(pl + 24, path, path_len);
    return build_frame(dst, SVC_REG_ENUM, pl, 24 + path_len);
}

static uint32_t resp_service(const struct mem *m)
{
    return m->out[0] | (m->out[1] << 8) | (m->out[2] << 16) |
           ((uint32_t)m->out[3] << 24);
}
static int32_t resp_status(const struct mem *m)
{
    return (int32_t)(m->out[8] | (m->out[9] << 8) | (m->out[10] << 16) |
                     ((uint32_t)m->out[11] << 24));
}
/* Response data u32 LE at field idx (data starts at out+12). */
static uint32_t resp_u32(const struct mem *m, int idx)
{
    const uint8_t *p = m->out + 12 + idx * 4;
    return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24);
}
static size_t build_doorbell(uint8_t *dst, uint32_t version,
                             uint32_t since_seq, const char *name)
{
    uint8_t pl[12 + 64];
    size_t name_len = strlen(name);
    uint32_t f[3] = { version, since_seq, (uint32_t)name_len };
    int i;
    for (i = 0; i < 3; i++) {
        pl[i*4] = f[i] & 0xff; pl[i*4+1] = (f[i] >> 8) & 0xff;
        pl[i*4+2] = (f[i] >> 16) & 0xff; pl[i*4+3] = (f[i] >> 24) & 0xff;
    }
    memcpy(pl + 12, name, name_len);
    return build_frame(dst, SVC_DOORBELL, pl, 12 + name_len);
}

/* CustomDestinations fixture LNK (2026-12-25):
 * MS-SHLLINK shortcut, LinkInfo ANSI local path,
 * optional description/arguments StringData
 * (unicode), optional PKEY_Title property-store
 * ExtraData block, terminal block. Returns bytes
 * written at dst. */
static size_t build_task_lnk(unsigned char *dst,
                             const char *target,
                             const char *desc,
                             const char *args,
                             const char *title)
{
    static const unsigned char clsid[16] = {
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
        0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46
    };
    static const unsigned char fmtid[16] = {
        0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10,
        0xab, 0x91, 0x08, 0x00, 0x2b, 0x27, 0xb3, 0xd9
    };
    size_t p = 0, li, k;
    uint32_t flags = 0x2u | 0x80u; /* LinkInfo|Unicode */
    if (desc) flags |= 0x4u;
    if (args) flags |= 0x20u;
    memset(dst, 0, 1024);
    dst[p] = 0x4c; p += 4;
    memcpy(dst + p, clsid, 16); p += 16;
    memcpy(dst + p, &flags, 4); p += 4;
    p = 76;
    /* LinkInfo: header 0x1c, local base at 0x1c. */
    li = p;
    {
        uint32_t v;
        v = 0x1cu + (uint32_t)strlen(target) + 1;
        memcpy(dst + p, &v, 4); p += 4;
        v = 0x1c; memcpy(dst + p, &v, 4); p += 4;
        v = 1; memcpy(dst + p, &v, 4); p += 4;
        p += 4; /* VolumeID offset 0 */
        v = 0x1c; memcpy(dst + p, &v, 4); p += 4;
        p += 4; /* network offset 0 */
        p += 4; /* suffix offset 0 */
        memcpy(dst + p, target, strlen(target) + 1);
        p += strlen(target) + 1;
        (void)li;
    }
    if (desc) {
        uint16_t n = (uint16_t)strlen(desc);
        memcpy(dst + p, &n, 2); p += 2;
        for (k = 0; k < n; k++) {
            dst[p] = (unsigned char)desc[k];
            p += 2;
        }
    }
    if (args) {
        uint16_t n = (uint16_t)strlen(args);
        memcpy(dst + p, &n, 2); p += 2;
        for (k = 0; k < n; k++) {
            dst[p] = (unsigned char)args[k];
            p += 2;
        }
    }
    if (title) {
        /* PropertyStoreDataBlock: storage (size,
         * version, fmtid, value) + terminator. */
        size_t blk = p, vpos, i;
        uint32_t v;
        uint16_t t;
        p += 8;
        vpos = p;
        p += 24; /* storage header */
        {
            size_t val = p;
            p += 12;
            for (i = 0; title[i]; i++) {
                dst[p] = (unsigned char)title[i];
                p += 2;
            }
            p += 2; /* NUL */
            v = (uint32_t)(p - val);
            memcpy(dst + val, &v, 4);
            v = 2; memcpy(dst + val + 4, &v, 4);
            t = 31; memcpy(dst + val + 8, &t, 2);
        }
        v = (uint32_t)(p - vpos);
        memcpy(dst + vpos, &v, 4);
        v = 0x53505331u;
        memcpy(dst + vpos + 4, &v, 4);
        memcpy(dst + vpos + 8, fmtid, 16);
        p += 4; /* storage terminator 0 */
        v = (uint32_t)(p - blk);
        memcpy(dst + blk, &v, 4);
        v = 0xA0000009u;
        memcpy(dst + blk + 4, &v, 4);
    }
    p += 4; /* ExtraData terminal block 0 */
    return p;
}

int main(void)
{
    uint8_t in[4096];
    struct mem m;
    size_t n;
    int rc;
    int win_mode = 0;
    struct fake_spawn spawner = { 0, 0, "" };
    struct fake_events events = { {{0}}, {0}, 0, 0 };
    struct fake_input input_rec = { 0, { 0, 0, 0, 0, 0, 0 } };
    struct fake_reg_store reg_store = { 0 };
    struct fake_reg_enum enum_rec = { 0 };
    struct fake_file_store file_store = { 0 };
    struct fake_state state_rec = { 0, { 0, 0, 0, 0, 0, 0 },
        { 12345, SEAT_STATE_FLAG_VISIBLE | SEAT_STATE_FLAG_FOREGROUND,
          10, 20, 800, 600, 4242 } };

    /* ping echo + registry hit + registry miss + unknown, one
     * connection, four frames back to back. */
    n = 0;
    n += build_frame(in + n, SVC_SEAT_PING, "rt-seat", 7);
    n += build_frame(in + n, SVC_REG_QUERY, "LXDirect\\Version", 16);
    n += build_frame(in + n, SVC_REG_QUERY, "LXDirect\\Nope", 13);
    n += build_frame(in + n, 999, "x", 1);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0, "serve clean EOF rc=0");
    /* frame1: 8 hdr + 4 status + 7 echo = 19 */
    CHECK(m.out_len >= 19 && resp_service(&m) == SVC_SEAT_PING &&
          resp_status(&m) == STATUS_OK &&
          memcmp(m.out + 12, "rt-seat", 7) == 0, "ping 70 echo");
    /* frame2 at 19: status ok, data 10.0.19045 (10 bytes) */
    CHECK(m.out_len >= 19 + 22 &&
          memcmp(m.out + 19 + 12, "10.0.19045", 10) == 0,
          "reg query hit LXDirect\\Version");
    /* frame3 at 41: miss status, no data */
    {
        struct mem t; memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 41, m.out_len - 41);
        t.out_len = m.out_len - 41;
        CHECK(resp_service(&t) == SVC_REG_QUERY &&
              resp_status(&t) == STATUS_OBJECT_NAME_NOT_FOUND,
              "reg query miss OBJECT_NAME_NOT_FOUND");
        /* frame4 at 41+12=53: unknown fail-closed */
        memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 53, m.out_len - 53);
        t.out_len = m.out_len - 53;
        CHECK(resp_service(&t) == 999 &&
              resp_status(&t) == STATUS_NOT_IMPLEMENTED,
              "unknown service 999 NOT_IMPLEMENTED");
        CHECK(m.out_len == 53 + 12, "exact response byte count");
    }

    /* HKCU prefix parse */
    n = build_frame(in, SVC_REG_QUERY, "HKCU\\Software\\RustyTree\\Seat",
                    strlen("HKCU\\Software\\RustyTree\\Seat"));
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          memcmp(m.out + 12, "vmci", 4) == 0, "HKCU prefix parse");

    /* malformed registry payload: no backslash */
    n = build_frame(in, SVC_REG_QUERY, "NoBackslash", 11);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER,
          "reg payload no backslash INVALID_PARAMETER");

    /* oversize header: rejected, no response bytes */
    in[0] = 1; in[1] = in[2] = in[3] = 0;
    {
        uint32_t big = SEAT_MAX_FRAME + 1;
        in[4] = big & 0xff; in[5] = (big >> 8) & 0xff;
        in[6] = (big >> 16) & 0xff; in[7] = (big >> 24) & 0xff;
    }
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = 8;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == -1 && m.out_len == 0, "oversize header reject, no reply");

    /* truncated frame: header promises 10, body 3, then EOF */
    n = build_frame(in, SVC_SEAT_PING, "abc", 3);
    in[4] = 10;
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == -1 && m.out_len == 0, "truncated frame fail-closed");

    /* window list hit: hwnd<TAB>pid<TAB>title lines */
    win_mode = 0;
    n = build_frame(in, SVC_WINDOW_LIST, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    {
        static const char want[] =
            "12345\t4242\tNotepad\n67890\t4242\tExplorer\n";
        CHECK(rc == 0 && resp_service(&m) == SVC_WINDOW_LIST &&
              resp_status(&m) == STATUS_OK &&
              m.out_len == 12 + sizeof(want) - 1 &&
              memcmp(m.out + 12, want, sizeof(want) - 1) == 0,
              "window list 71 hit lines");
    }

    /* window list empty: STATUS_OK, zero data bytes */
    win_mode = 1;
    n = build_frame(in, SVC_WINDOW_LIST, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK && m.out_len == 12,
          "window list 71 empty ok");

    /* window list oversize: fail closed BUFFER_TOO_SMALL, no data
     * (never a truncated list) */
    win_mode = 2;
    n = build_frame(in, SVC_WINDOW_LIST, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_BUFFER_TOO_SMALL &&
          m.out_len == 12,
          "window list 71 oversize BUFFER_TOO_SMALL no partial");

    /* window list with payload: malformed, fail closed */
    win_mode = 0;
    n = build_frame(in, SVC_WINDOW_LIST, "x", 1);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER,
          "window list 71 payload INVALID_PARAMETER");

    /* create-process hit: pid text back, cmdline exact */
    spawner.mode = 0; spawner.calls = 0;
    n = build_frame(in, SVC_CREATE_PROCESS, "notepad.exe C:\\x.txt",
                    strlen("notepad.exe C:\\x.txt"));
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_service(&m) == SVC_CREATE_PROCESS &&
          resp_status(&m) == STATUS_OK && m.out_len == 12 + 4 &&
          memcmp(m.out + 12, "4242", 4) == 0 &&
          spawner.calls == 1 &&
          strcmp(spawner.last, "notepad.exe C:\\x.txt") == 0,
          "create-process 5 hit pid text");

    /* create-process empty payload: fail closed, spawner untouched */
    spawner.calls = 0;
    n = build_frame(in, SVC_CREATE_PROCESS, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          spawner.calls == 0,
          "create-process 5 empty INVALID_PARAMETER no spawn");

    /* create-process embedded NUL: fail closed, spawner untouched */
    spawner.calls = 0;
    n = build_frame(in, SVC_CREATE_PROCESS, "cmd.exe\0evil", 12);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          spawner.calls == 0,
          "create-process 5 NUL INVALID_PARAMETER no spawn");

    /* create-process oversize cmdline: direct dispatch (frame cap
     * allows it, cmdline cap does not), spawner untouched */
    {
        static uint8_t big[SEAT_MAX_CMDLINE + 1];
        uint8_t out[64]; size_t out_len = 0; int32_t st;
        memset(big, 'a', sizeof(big));
        spawner.calls = 0;
        st = seat_dispatch(SVC_CREATE_PROCESS, big, sizeof(big),
                           fake_reg, NULL, fake_reg_set, &reg_store, fake_win_list, &win_mode,
                           fake_surface_list, &win_mode,
                           fake_event, &events, fake_spawn, &spawner,
                           fake_input, &input_rec, fake_file, &file_store,
                           fake_state, &state_rec, fake_reg_enum, &enum_rec, out, sizeof(out), &out_len);
        CHECK(st == STATUS_INVALID_PARAMETER && spawner.calls == 0,
              "create-process 5 oversize INVALID_PARAMETER no spawn");
    }

    /* create-process spawner error: status through, no pid text */
    spawner.mode = 1; spawner.calls = 0;
    n = build_frame(in, SVC_CREATE_PROCESS, "nope.exe", 8);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_OBJECT_NAME_NOT_FOUND &&
          m.out_len == 12 && spawner.calls == 1,
          "create-process 5 error status no pid");


    /* gpu adapter identity: version 1 -> 168-byte GTX 1060/avgpu */
    {
        uint8_t ver[4] = { 1, 0, 0, 0 };
        n = build_frame(in, SVC_GPU_QUERY_ADAPTER, ver, 4);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        /* data at m.out+12: vendor, device, ..., vram at +32 */
        CHECK(rc == 0 && resp_service(&m) == SVC_GPU_QUERY_ADAPTER &&
              resp_status(&m) == STATUS_OK &&
              m.out_len == 12 + SEAT_ADAPTER_SIZE &&
              m.out[12] == 0xDE && m.out[13] == 0x10 &&
              m.out[16] == 0x02 && m.out[17] == 0x1C &&
              memcmp(m.out + 12 + 40, "NVIDIA GeForce GTX 1060", 23) == 0 &&
              memcmp(m.out + 12 + 104, "avgpu_umd.dll", 13) == 0,
              "gpu adapter 30 GTX 1060 avgpu identity");
    }

    /* gpu adapter bad version: fail closed */
    {
        uint8_t ver[4] = { 99, 0, 0, 0 };
        n = build_frame(in, SVC_GPU_QUERY_ADAPTER, ver, 4);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
              m.out_len == 12,
              "gpu adapter 30 bad version INVALID_PARAMETER");
    }

    /* gpu adapter empty payload: fail closed */
    n = build_frame(in, SVC_GPU_QUERY_ADAPTER, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          m.out_len == 12,
          "gpu adapter 30 empty INVALID_PARAMETER");

    /* gpu adapter caps 76: identity + every cap unknown */
    {
        uint8_t req[8] = { 1, 0, 0, 0, 15, 0, 0, 0 };
        n = build_frame(in, SVC_GPU_ADAPTER_CAPS, req, 8);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        /* data at m.out+12: vendor +8, device +12, vram +24,
         * known mask +40, unknown mask +44, caps values +48.. */
        CHECK(rc == 0 && resp_service(&m) == SVC_GPU_ADAPTER_CAPS &&
              resp_status(&m) == STATUS_OK &&
              m.out_len == 12 + SEAT_GPU_CAPS_RESP_SIZE &&
              m.out[12 + 8] == 0xDE && m.out[12 + 9] == 0x10 &&
              m.out[12 + 12] == 0x02 && m.out[12 + 13] == 0x1C &&
              m.out[12 + 24] == 0x00 && m.out[12 + 25] == 0x0C &&
              m.out[12 + 40] == 0 && m.out[12 + 44] == 15 &&
              m.out[12 + 48] == 0 && m.out[12 + 52] == 0 &&
              m.out[12 + 56] == 0 && m.out[12 + 60] == 0 &&
              memcmp(m.out + 12 + 72, "NVIDIA GeForce GTX 1060", 23) == 0 &&
              memcmp(m.out + 12 + 136, "avgpu_umd.dll", 13) == 0,
              "gpu adapter caps 76 identity caps unknown");
    }

    /* gpu adapter caps 76 bad version/mask/length: fail closed */
    {
        static const uint8_t bad[3][8] = {
            { 99, 0, 0, 0, 15, 0, 0, 0 },
            { 1, 0, 0, 0, 0, 0, 0, 0 },
            { 1, 0, 0, 0, 16, 0, 0, 0 },
        };
        static const uint8_t short_req[4] = { 1, 0, 0, 0 };
        int i, ok = 1;
        for (i = 0; i < 3; i++) {
            n = build_frame(in, SVC_GPU_ADAPTER_CAPS, bad[i], 8);
            memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
            rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                           fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
            if (!(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
                  m.out_len == 12))
                ok = 0;
        }
        n = build_frame(in, SVC_GPU_ADAPTER_CAPS, short_req, 4);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(ok && rc == 0 &&
              resp_status(&m) == STATUS_INVALID_PARAMETER && m.out_len == 12,
              "gpu adapter caps 76 bad version/mask/length INVALID_PARAMETER");
    }

    /* gpu submit 77: NOP+CLEAR+DRAW dummy-executed honest */
    {
        static const uint32_t req_words[] = {
            1, 1, 42, 3, 64, 0,                 /* header */
            1, 0,                               /* NOP */
            2, 16, 0xFF000000u, 1000, 0, 0,     /* CLEAR */
            3, 24, 3, 1, 0, 0, 4, 0,            /* DRAW */
        };
        uint8_t req[sizeof(req_words)];
        size_t k;
        for (k = 0; k < sizeof(req_words) / 4; k++) {
            req[k * 4] = (uint8_t)(req_words[k] & 0xff);
            req[k * 4 + 1] = (uint8_t)((req_words[k] >> 8) & 0xff);
            req[k * 4 + 2] = (uint8_t)((req_words[k] >> 16) & 0xff);
            req[k * 4 + 3] = (uint8_t)((req_words[k] >> 24) & 0xff);
        }
        n = build_frame(in, SVC_GPU_SUBMIT, req, sizeof(req));
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        /* data at m.out+12: submit +8, queue +12, validated +16,
         * executed +20, flags +24, bytes +28 */
        CHECK(rc == 0 && resp_service(&m) == SVC_GPU_SUBMIT &&
              resp_status(&m) == STATUS_OK &&
              m.out_len == 12 + SEAT_GPU_SUBMIT_RESP_SIZE &&
              resp_u32(&m, 2) == 42 && resp_u32(&m, 3) == 1 &&
              resp_u32(&m, 4) == 3 && resp_u32(&m, 5) == 3 &&
              resp_u32(&m, 6) == (SEAT_GPU_SUBMIT_VALIDATED |
                                   SEAT_GPU_SUBMIT_EXECUTED |
                                   SEAT_GPU_SUBMIT_DUMMY_EXECUTED) &&
              resp_u32(&m, 7) == 64,
              "gpu submit 77 validated dummy-executed 3");
    }

    /* gpu submit 77 bad opcode/draw/count: fail closed */
    {
        static const uint32_t bad_op[] = { 1, 1, 42, 1, 8, 0, 99, 0 };
        static const uint32_t bad_draw[] = {
            1, 1, 42, 1, 32, 0, 3, 24, 0, 1, 0, 0, 4, 0 };
        static const uint32_t bad_count[] = { 1, 1, 42, 2, 8, 0, 1, 0 };
        const uint32_t *bads[3] = { bad_op, bad_draw, bad_count };
        size_t lens[3] = { sizeof(bad_op), sizeof(bad_draw),
                           sizeof(bad_count) };
        int i, ok = 1;
        for (i = 0; i < 3; i++) {
            uint8_t req[64];
            size_t k;
            for (k = 0; k < lens[i] / 4; k++) {
                req[k * 4] = (uint8_t)(bads[i][k] & 0xff);
                req[k * 4 + 1] = (uint8_t)((bads[i][k] >> 8) & 0xff);
                req[k * 4 + 2] = (uint8_t)((bads[i][k] >> 16) & 0xff);
                req[k * 4 + 3] = (uint8_t)((bads[i][k] >> 24) & 0xff);
            }
            n = build_frame(in, SVC_GPU_SUBMIT, req, lens[i]);
            memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
            rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                           fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                       fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
            if (!(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
                  m.out_len == 12))
                ok = 0;
        }
        CHECK(ok, "gpu submit 77 bad opcode/draw/count INVALID_PARAMETER");
    }

    /* gpu present 78: dummy frame recorded, count bumps */
    {
        static const uint32_t req1_words[] = {
            1, 7, 64, 64, 1, 0xb7c903a8u, 0, 0 };
        static const uint32_t req2_words[] = {
            1, 8, 1920, 1080, 1, 0x12345678u, 0, 0 };
        uint8_t req[32];
        size_t k;
        uint32_t count1;
        for (k = 0; k < 8; k++) {
            req[k * 4] = (uint8_t)(req1_words[k] & 0xff);
            req[k * 4 + 1] = (uint8_t)((req1_words[k] >> 8) & 0xff);
            req[k * 4 + 2] = (uint8_t)((req1_words[k] >> 16) & 0xff);
            req[k * 4 + 3] = (uint8_t)((req1_words[k] >> 24) & 0xff);
        }
        n = build_frame(in, SVC_GPU_PRESENT, req, sizeof(req));
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        /* data words: frame 2, w 3, h 4, flags 5, count 6,
         * checksum 7, format 8, reserved 9 */
        count1 = resp_u32(&m, 6);
        CHECK(rc == 0 && resp_service(&m) == SVC_GPU_PRESENT &&
              resp_status(&m) == STATUS_OK &&
              m.out_len == 12 + SEAT_GPU_PRESENT_RESP_SIZE &&
              resp_u32(&m, 2) == 7 && resp_u32(&m, 3) == 64 &&
              resp_u32(&m, 4) == 64 &&
              resp_u32(&m, 5) == (SEAT_GPU_PRESENT_VALIDATED |
                                   SEAT_GPU_PRESENT_PRESENTED |
                                   SEAT_GPU_PRESENT_DUMMY_PRESENTED) &&
              count1 >= 1 && resp_u32(&m, 7) == 0xb7c903a8u &&
              resp_u32(&m, 8) == SEAT_GPU_PRESENT_FORMAT_BGRA8 &&
              resp_u32(&m, 9) == 0,
              "gpu present 78 dummy-presented frame recorded");
        for (k = 0; k < 8; k++) {
            req[k * 4] = (uint8_t)(req2_words[k] & 0xff);
            req[k * 4 + 1] = (uint8_t)((req2_words[k] >> 8) & 0xff);
            req[k * 4 + 2] = (uint8_t)((req2_words[k] >> 16) & 0xff);
            req[k * 4 + 3] = (uint8_t)((req2_words[k] >> 24) & 0xff);
        }
        n = build_frame(in, SVC_GPU_PRESENT, req, sizeof(req));
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 2) == 8 &&
              resp_u32(&m, 6) == count1 + 1,
              "gpu present 78 presented_count increments");
    }

    /* gpu present 78 bad id/dims/format/checksum/flags/length */
    {
        static const uint32_t bads[5][8] = {
            { 1, 0, 64, 64, 1, 0xb7c903a8u, 0, 0 },
            { 1, 7, 0, 64, 1, 0xb7c903a8u, 0, 0 },
            { 1, 7, 64, 64, 99, 0xb7c903a8u, 0, 0 },
            { 1, 7, 64, 64, 1, 0, 0, 0 },
            { 1, 7, 64, 64, 1, 0xb7c903a8u, 1, 0 },
        };
        int i, ok = 1;
        for (i = 0; i < 5; i++) {
            uint8_t req[32];
            size_t k;
            for (k = 0; k < 8; k++) {
                req[k * 4] = (uint8_t)(bads[i][k] & 0xff);
                req[k * 4 + 1] = (uint8_t)((bads[i][k] >> 8) & 0xff);
                req[k * 4 + 2] = (uint8_t)((bads[i][k] >> 16) & 0xff);
                req[k * 4 + 3] = (uint8_t)((bads[i][k] >> 24) & 0xff);
            }
            n = build_frame(in, SVC_GPU_PRESENT, req, sizeof(req));
            memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
            rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                           fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                       fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
            if (!(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
                  m.out_len == 12))
                ok = 0;
        }
        n = build_frame(in, SVC_GPU_PRESENT, "x", 1);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(ok && rc == 0 &&
              resp_status(&m) == STATUS_INVALID_PARAMETER && m.out_len == 12,
              "gpu present 78 bad id/dims/format/checksum/flags/length INVALID_PARAMETER");
    }

    /* dxg fence 79: wait unsignaled, signal, wait signaled, regress fails */
    {
        static const uint32_t ops[4][8] = {
            {1,2,42,7,0,0,0,0},{1,1,42,7,0,0,0,0},
            {1,2,42,7,0,0,0,0},{1,1,42,3,0,0,0,0}};
        int i, ok=1;
        for(i=0;i<4;i++){ uint8_t req[32]; size_t k;
            for(k=0;k<8;k++){req[k*4]=ops[i][k]&0xff;req[k*4+1]=(ops[i][k]>>8)&0xff;req[k*4+2]=(ops[i][k]>>16)&0xff;req[k*4+3]=(ops[i][k]>>24)&0xff;}
            n=build_frame(in,SVC_DXG_FENCE,req,sizeof(req));
            memset(&m,0,sizeof(m));m.in=in;m.in_len=n;
            rc=seat_serve(mem_read,mem_write,&m,fake_reg,NULL,fake_reg_set,&reg_store,fake_win_list,&win_mode,fake_surface_list,&win_mode,fake_event,&events,fake_spawn,&spawner,fake_input,&input_rec,fake_file,&file_store,fake_state,&state_rec,fake_reg_enum,&enum_rec);
            if(i==0&&!(resp_status(&m)==STATUS_OK&&resp_u32(&m,4)==(SEAT_DXG_FENCE_VALIDATED|SEAT_DXG_FENCE_NTSYNC_SHAPE)&&resp_u32(&m,5)==0))ok=0;
            if(i==1&&!(resp_status(&m)==STATUS_OK&&resp_u32(&m,5)==7))ok=0;
            if(i==2&&!(resp_status(&m)==STATUS_OK&&(resp_u32(&m,4)&SEAT_DXG_FENCE_SIGNALED)))ok=0;
            if(i==3&&resp_status(&m)!=STATUS_INVALID_PARAMETER)ok=0;
        }
        CHECK(ok,"dxg fence 79 signal/wait-check monotonic ntsync-shape");
    }
    /* surface list hit: geometry/format/shm_id metadata lines */
    win_mode = 0;
    n = build_frame(in, SVC_SURFACE_LIST, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    {
        static const char want[] =
            "12345\t4242\t10\t20\t800\t600\tBGRA8\t0\tNotepad\n"
            "67890\t4242\t-5\t0\t1920\t1080\tBGRA8\t0\tExplorer\n";
        CHECK(rc == 0 && resp_service(&m) == SVC_SURFACE_LIST &&
              resp_status(&m) == STATUS_OK &&
              m.out_len == 12 + sizeof(want) - 1 &&
              memcmp(m.out + 12, want, sizeof(want) - 1) == 0,
              "surface list 72 hit metadata lines");
    }

    /* surface list empty + oversize + payload: fail closed like 71 */
    win_mode = 1;
    n = build_frame(in, SVC_SURFACE_LIST, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK && m.out_len == 12,
          "surface list 72 empty ok");

    win_mode = 2;
    n = build_frame(in, SVC_SURFACE_LIST, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_BUFFER_TOO_SMALL &&
          m.out_len == 12,
          "surface list 72 oversize BUFFER_TOO_SMALL no partial");

    win_mode = 0;
    n = build_frame(in, SVC_SURFACE_LIST, "x", 1);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER,
          "surface list 72 payload INVALID_PARAMETER");


    /* event wait-check before signal: 258 not-yet, normal answer */
    n = build_frame(in, SVC_EVENT_WAIT_CHECK, "RustyTreeProof", 14);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_service(&m) == SVC_EVENT_WAIT_CHECK &&
          resp_status(&m) == STATUS_WAIT_TIMEOUT && m.out_len == 12,
          "event 4 wait-check before signal WAIT_TIMEOUT 258");

    /* event signal then wait-check: both STATUS_OK, no data */
    n = 0;
    n += build_frame(in + n, SVC_EVENT_SIGNAL, "RustyTreeProof", 14);
    n += build_frame(in + n, SVC_EVENT_WAIT_CHECK, "RustyTreeProof", 14);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    {
        struct mem t; memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 12, m.out_len - 12);
        t.out_len = m.out_len - 12;
        CHECK(rc == 0 && resp_service(&m) == SVC_EVENT_SIGNAL &&
              resp_status(&m) == STATUS_OK &&
              resp_service(&t) == SVC_EVENT_WAIT_CHECK &&
              resp_status(&t) == STATUS_OK && m.out_len == 24,
              "event 3 signal then 4 wait-check signaled");
    }

    /* event bad names fail closed, event layer untouched */
    events.calls = 0;
    n = build_frame(in, SVC_EVENT_SIGNAL, "", 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          events.calls == 0,
          "event 3 empty name INVALID_PARAMETER no call");
    n = build_frame(in, SVC_EVENT_WAIT_CHECK, "bad\0name", 8);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          events.calls == 0,
          "event 4 NUL name INVALID_PARAMETER no call");


    /* reg set SZ hit: type/path/value exact, NUL appended by core */
    {
        uint8_t pay[128]; size_t pn = 0;
        const char *path = "HKCU\\Software\\RustyTree\\SeatProof";
        reg_store.calls = 0;
        pay[pn++] = 1; pay[pn++] = 0; pay[pn++] = 0; pay[pn++] = 0;
        pay[pn++] = (uint8_t)strlen(path); pay[pn++] = 0; pay[pn++] = 0; pay[pn++] = 0;
        memcpy(pay + pn, path, strlen(path)); pn += strlen(path);
        memcpy(pay + pn, "seat-set", 8); pn += 8;
        n = build_frame(in, SVC_REG_SET, pay, pn);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_service(&m) == SVC_REG_SET &&
              resp_status(&m) == STATUS_OK && m.out_len == 12 &&
              reg_store.calls == 1 && reg_store.hive == SEAT_HIVE_HKCU &&
              strcmp(reg_store.subkey, "Software\\RustyTree") == 0 &&
              strcmp(reg_store.value, "SeatProof") == 0 &&
              reg_store.type == SEAT_REG_SZ &&
              reg_store.data_len == 9 &&
              memcmp(reg_store.data, "seat-set", 8) == 0 &&
              reg_store.data[8] == 0,
              "reg set 2 SZ hit NUL appended");
    }

    /* reg set DWORD wrong size + bad type: fail closed, no call */
    {
        uint8_t pay[64]; size_t pn = 0;
        const char *path = "HKCU\\Software\\RustyTree\\Num";
        reg_store.calls = 0;
        pay[pn++] = 4; pay[pn++] = 0; pay[pn++] = 0; pay[pn++] = 0;
        pay[pn++] = (uint8_t)strlen(path); pay[pn++] = 0; pay[pn++] = 0; pay[pn++] = 0;
        memcpy(pay + pn, path, strlen(path)); pn += strlen(path);
        pay[pn++] = 1; pay[pn++] = 2; /* DWORD needs 4 */
        n = build_frame(in, SVC_REG_SET, pay, pn);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
              reg_store.calls == 0,
              "reg set 2 DWORD bad size INVALID_PARAMETER no call");
        pay[0] = 99;
        n = build_frame(in, SVC_REG_SET, pay, pn);
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
              reg_store.calls == 0,
              "reg set 2 bad type INVALID_PARAMETER no call");
    }

    /* reg set truncated header: fail closed, no call */
    reg_store.calls = 0;
    n = build_frame(in, SVC_REG_SET, "abc", 3);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          reg_store.calls == 0,
          "reg set 2 truncated INVALID_PARAMETER no call");


    /* input mouse button hit: move+down injected count 2 */
    input_rec.calls = 0;
    n = build_input(in, 1, 12345, SEAT_INPUT_MOUSE_BUTTON, 100, 200,
                    0, SEAT_INPUT_FLAG_DOWN);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_service(&m) == SVC_INPUT &&
          resp_status(&m) == STATUS_OK && m.out_len == 16 &&
          m.out[12] == 2 && input_rec.calls == 1 &&
          input_rec.last.hwnd == 12345 && input_rec.last.x == 100 &&
          input_rec.last.y == 200 && input_rec.last.code == 0,
          "input 74 mouse button hit count 2");

    /* XBUTTON1 side button code 3: accepted exact */
    input_rec.calls = 0;
    n = build_input(in, 1, 12345, SEAT_INPUT_MOUSE_BUTTON, 100, 200,
                    3, SEAT_INPUT_FLAG_DOWN);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          m.out[12] == 2 && input_rec.calls == 1 &&
          input_rec.last.code == 3,
          "input 74 XBUTTON1 code3 hit count 2");

    /* Mouse-leave kind 5: accepted exact, count 1
     * (PostMessage WM_MOUSELEAVE in guest). */
    input_rec.calls = 0;
    n = build_input(in, 1, 12345, SEAT_INPUT_MOUSE_LEAVE,
                    100, 200, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          m.out[12] == 1 && input_rec.calls == 1 &&
          input_rec.last.kind == SEAT_INPUT_MOUSE_LEAVE,
          "input 74 mouse-leave kind5 hit count 1");

    /* Button release-all kind 7: accepted exact,
     * count 1 fake; nonzero x refuses no inject. */
    input_rec.calls = 0;
    n = build_input(in, 1, 12345,
                    SEAT_INPUT_BUTTON_RELEASE_ALL,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          m.out[12] == 1 && input_rec.calls == 1 &&
          input_rec.last.kind ==
              SEAT_INPUT_BUTTON_RELEASE_ALL,
          "input 74 button release-all kind7 hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 12345,
                    SEAT_INPUT_BUTTON_RELEASE_ALL,
                    5, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 button release-all x nonzero no inject");

    /* input key tap down: VK_RETURN 13, count 1 */
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_KEY, 0, 0, 13,
                    SEAT_INPUT_FLAG_DOWN);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK && m.out[12] == 1 &&
          input_rec.calls == 1 && input_rec.last.code == 13,
          "input 74 key down hit count 1");

    /* Key repeat flag 16: down|repeat accepted exact
     * (guest re-KEYDOWNs), repeat+up shape refuses
     * whole no inject. */
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_KEY, 0, 0, 13,
                    SEAT_INPUT_FLAG_DOWN |
                    SEAT_INPUT_FLAG_REPEAT);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          m.out[12] == 1 && input_rec.calls == 1 &&
          input_rec.last.flags ==
              (SEAT_INPUT_FLAG_DOWN |
               SEAT_INPUT_FLAG_REPEAT),
          "input 74 key repeat down|16 hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_KEY, 0, 0, 13,
                    SEAT_INPUT_FLAG_UP |
                    SEAT_INPUT_FLAG_REPEAT);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 key repeat+up no inject");

    /* Char-text kind 8: scalar accepted exact,
     * surrogate/control refuse whole no inject. */
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_CHAR_TEXT, 0, 0,
                    128512, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind == SEAT_INPUT_CHAR_TEXT &&
          input_rec.last.code == 128512,
          "input 74 char-text non-BMP hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_CHAR_TEXT, 0, 0,
                    0xd800, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 char-text surrogate no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_CHAR_TEXT, 0, 0,
                    9, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 char-text control no inject");

    /* Focus-request kind 9: hwnd hit exact, hwnd 0 /
     * bad flags refuse whole no inject. */
    input_rec.calls = 0;
    n = build_input(in, 1, 4242, SEAT_INPUT_FOCUS_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind == SEAT_INPUT_FOCUS_REQUEST &&
          input_rec.last.hwnd == 4242,
          "input 74 focus-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_FOCUS_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 focus-request hwnd0 no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242, SEAT_INPUT_FOCUS_REQUEST,
                    0, 0, 0, 1);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 focus-request bad flags no inject");

    /* Close-request kind 10: hwnd hit exact, hwnd 0 /
     * bad code refuse whole no inject. */
    input_rec.calls = 0;
    n = build_input(in, 1, 4242, SEAT_INPUT_CLOSE_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind == SEAT_INPUT_CLOSE_REQUEST &&
          input_rec.last.hwnd == 4242,
          "input 74 close-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_CLOSE_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 close-request hwnd0 no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242, SEAT_INPUT_CLOSE_REQUEST,
                    0, 0, 1, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 close-request bad code no inject");

    /* Resize-request kind 11: size hit exact,
     * hwnd 0 / oversize / bad code refuse whole. */
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_RESIZE_REQUEST,
                    800, 600, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind ==
              SEAT_INPUT_RESIZE_REQUEST &&
          input_rec.last.hwnd == 4242 &&
          input_rec.last.x == 800 &&
          input_rec.last.y == 600,
          "input 74 resize-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0, SEAT_INPUT_RESIZE_REQUEST,
                    800, 600, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 resize-request hwnd0 no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_RESIZE_REQUEST,
                    8193, 600, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 resize-request oversize no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_RESIZE_REQUEST,
                    800, 600, 1, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 resize-request bad code no inject");

    /* Maximize/unmaximize-request kind 12/13:
     * shape hit exact, hwnd 0 / bad x refuse whole. */
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_MAXIMIZE_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind ==
              SEAT_INPUT_MAXIMIZE_REQUEST &&
          input_rec.last.hwnd == 4242,
          "input 74 maximize-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_UNMAXIMIZE_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind ==
              SEAT_INPUT_UNMAXIMIZE_REQUEST &&
          input_rec.last.hwnd == 4242,
          "input 74 unmaximize-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0,
                    SEAT_INPUT_MAXIMIZE_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 maximize-request hwnd0 no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_UNMAXIMIZE_REQUEST,
                    1, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 unmaximize-request bad x no inject");

    /* Fullscreen/unfullscreen kind 14/15: shape
     * hit exact, hwnd 0 / bad flags refuse whole.
     * Distinct from shell pending pin/unpin 14/15. */
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_FULLSCREEN_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind ==
              SEAT_INPUT_FULLSCREEN_REQUEST &&
          input_rec.last.hwnd == 4242,
          "input 74 fullscreen-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_UNFULLSCREEN_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          input_rec.calls == 1 &&
          input_rec.last.kind ==
              SEAT_INPUT_UNFULLSCREEN_REQUEST &&
          input_rec.last.hwnd == 4242,
          "input 74 unfullscreen-request hit count 1");
    input_rec.calls = 0;
    n = build_input(in, 1, 0,
                    SEAT_INPUT_FULLSCREEN_REQUEST,
                    0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 fullscreen-request hwnd0 no inject");
    input_rec.calls = 0;
    n = build_input(in, 1, 4242,
                    SEAT_INPUT_UNFULLSCREEN_REQUEST,
                    0, 0, 0, 1);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 &&
          resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 unfullscreen bad flags no inject");

    /* input bad kind/version/flags/button: fail closed, no inject */
    input_rec.calls = 0;
    n = build_input(in, 1, 0, 99, 0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 bad kind INVALID_PARAMETER no inject");
    n = build_input(in, 99, 0, SEAT_INPUT_MOUSE_MOVE, 1, 2, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 bad version INVALID_PARAMETER no inject");
    n = build_input(in, 1, 0, SEAT_INPUT_KEY, 0, 0, 13,
                    SEAT_INPUT_FLAG_DOWN | SEAT_INPUT_FLAG_UP);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 key down+up INVALID_PARAMETER no inject");
    n = build_input(in, 1, 0, SEAT_INPUT_MOUSE_BUTTON, 0, 0, 7,
                    SEAT_INPUT_FLAG_DOWN);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          input_rec.calls == 0,
          "input 74 bad button INVALID_PARAMETER no inject");


    /* file write chunk -> stat -> read chunk -> list */
    file_store.calls = 0;
    n = build_file_rw(in, SVC_FILE_WRITE, 0, SEAT_FILE_FLAG_CREATE,
                      "C:\\Users\\Public\\SeatProof.txt",
                      "hello-seat!", 11);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK && m.out[12] == 11 &&
          file_store.len == 11, "file 23 write chunk written=11");
    n = build_frame(in, SVC_FILE_STAT, "C:\\Users\\Public\\SeatProof.txt", 29);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK && m.out[12] == 11,
          "file 21 stat size 11");
    n = build_file_rw(in, SVC_FILE_READ, 6, 60000,
                      "C:\\Users\\Public\\SeatProof.txt", NULL, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          memcmp(m.out + 12, "seat!", 5) == 0,
          "file 22 read chunk offset 6 short EOF");
    n = build_frame(in, SVC_FILE_LIST, "C:\\Users\\Public", 15);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          memcmp(m.out + 12, "SeatProof.txt\t11\t0\n", 19) == 0,
          "file 20 list lines");
    /* traversal / relative / oversize chunk: fail closed, no op */
    file_store.calls = 0;
    n = build_frame(in, SVC_FILE_LIST, "C:\\Users\\..\\Windows", 19);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          file_store.calls == 0, "file 20 dotdot INVALID_PARAMETER no op");
    n = build_file_rw(in, SVC_FILE_READ, 0, 60001,
                      "C:\\Users\\Public\\SeatProof.txt", NULL, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          file_store.calls == 0, "file 22 chunk>60000 INVALID_PARAMETER no op");
    n = build_frame(in, SVC_FILE_STAT, "relative\\path.txt", 17);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          file_store.calls == 0, "file 21 relative INVALID_PARAMETER no op");

    /* doorbell 73: baseline -> unchanged -> window change bumps
     * seq -> event signal folds in. First doorbell poll in this
     * process, so baseline bit must be set. */
    win_mode = 0;
    n = build_doorbell(in, SEAT_DOORBELL_VERSION, 0, "DoorbellProof");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_service(&m) == SVC_DOORBELL &&
          resp_status(&m) == STATUS_OK && m.out_len == 12 + SEAT_DOORBELL_SIZE &&
          resp_u32(&m, 0) == 1 &&
          (resp_u32(&m, 1) & SEAT_DOORBELL_BASELINE) != 0 &&
          (resp_u32(&m, 1) & SEAT_DOORBELL_CHANGED) != 0 &&
          resp_u32(&m, 2) == 2 &&
          resp_u32(&m, 4) == SEAT_DOORBELL_EVENT_NOT_YET,
          "doorbell 73 baseline seq=1 changed count=2 event not-yet");
    {
        uint32_t hash1 = resp_u32(&m, 3);
        /* Same desktop, host caught up: unchanged, same seq/hash. */
        n = build_doorbell(in, SEAT_DOORBELL_VERSION, 1, "DoorbellProof");
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                       fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 0) == 1 && resp_u32(&m, 1) == 0 &&
              resp_u32(&m, 3) == hash1,
              "doorbell 73 unchanged poll seq stable flags=0");
        /* Desktop changes (empty list): seq bumps, changed set. */
        win_mode = 1;
        n = build_doorbell(in, SEAT_DOORBELL_VERSION, 1, "");
        memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
        rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                       fake_win_list, &win_mode, fake_surface_list, &win_mode,
                       fake_event, &events, fake_spawn, &spawner,
                       fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 0) == 2 &&
              (resp_u32(&m, 1) & SEAT_DOORBELL_CHANGED) != 0 &&
              resp_u32(&m, 2) == 0 && resp_u32(&m, 3) != hash1 &&
              resp_u32(&m, 4) == SEAT_DOORBELL_EVENT_NONE,
              "doorbell 73 window change seq=2 count=0 no event");
        win_mode = 0;
    }
    /* Signal the event, next poll folds it in, windows back to
     * the 2-window list bumps seq again. */
    n = build_frame(in, SVC_EVENT_SIGNAL, "DoorbellProof", 13);
    n += build_doorbell(in + n, SEAT_DOORBELL_VERSION, 2, "DoorbellProof");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    {
        struct mem t; memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 12, m.out_len - 12);
        t.out_len = m.out_len - 12;
        CHECK(rc == 0 && resp_service(&t) == SVC_DOORBELL &&
              resp_status(&t) == STATUS_OK && resp_u32(&t, 0) == 3 &&
              (resp_u32(&t, 1) & SEAT_DOORBELL_EVENT_SIGNALED) != 0 &&
              resp_u32(&t, 4) == SEAT_DOORBELL_EVENT_SIGNALED_STATE,
              "doorbell 73 event signaled folded in seq=3");
    }
    /* Bad version / bad name: fail closed, event layer untouched. */
    events.calls = 0;
    n = build_doorbell(in, 99, 0, "DoorbellProof");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          events.calls == 0,
          "doorbell 73 bad version INVALID_PARAMETER no event call");
    n = build_doorbell(in, SEAT_DOORBELL_VERSION, 0, "bad\x01name");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          events.calls == 0,
          "doorbell 73 bad event name INVALID_PARAMETER no event call");

    /* window-state 75: query -> move/resize -> minimize ->
     * restore -> close, guest state re-read each time. */
    n = build_state(in, SEAT_STATE_VERSION, 12345, SEAT_STATE_QUERY,
                    0, 0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_service(&m) == SVC_WINDOW_STATE &&
          resp_status(&m) == STATUS_OK &&
          m.out_len == 12 + SEAT_STATE_RESP_SIZE &&
          resp_u32(&m, 0) == 12345 &&
          (resp_u32(&m, 2) & SEAT_STATE_FLAG_VISIBLE) != 0 &&
          (int32_t)resp_u32(&m, 3) == 10 &&
          (int32_t)resp_u32(&m, 5) == 800 && resp_u32(&m, 7) == 4242,
          "state 75 query hwnd/flags/rect/pid");
    n = build_state(in, SEAT_STATE_VERSION, 12345,
                    SEAT_STATE_MOVE_RESIZE, 100, 120, 1024, 768, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          (int32_t)resp_u32(&m, 3) == 100 &&
          (int32_t)resp_u32(&m, 4) == 120 &&
          (int32_t)resp_u32(&m, 5) == 1024 &&
          (int32_t)resp_u32(&m, 6) == 768,
          "state 75 move/resize re-read rect");
    n = build_state(in, SEAT_STATE_VERSION, 12345, SEAT_STATE_MINIMIZE,
                    0, 0, 0, 0, 0);
    n += build_state(in + n, SEAT_STATE_VERSION, 12345,
                     SEAT_STATE_RESTORE, 0, 0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    {
        struct mem t; memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 12 + SEAT_STATE_RESP_SIZE,
               m.out_len - 12 - SEAT_STATE_RESP_SIZE);
        t.out_len = m.out_len - 12 - SEAT_STATE_RESP_SIZE;
        CHECK(rc == 0 &&
              (resp_u32(&m, 2) & SEAT_STATE_FLAG_MINIMIZED) != 0 &&
              resp_status(&t) == STATUS_OK &&
              (resp_u32(&t, 2) & SEAT_STATE_FLAG_MINIMIZED) == 0,
              "state 75 minimize then restore flags");
    }
    n = build_state(in, SEAT_STATE_VERSION, 12345, SEAT_STATE_CLOSE,
                    0, 0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          (resp_u32(&m, 2) & SEAT_STATE_FLAG_CLOSING) != 0,
          "state 75 close posted closing flag");
    /* Bad frames fail closed, window layer untouched. */
    state_rec.calls = 0;
    n = build_state(in, 99, 12345, SEAT_STATE_QUERY, 0, 0, 0, 0, 0);
    n += build_state(in + n, SEAT_STATE_VERSION, 0, SEAT_STATE_QUERY,
                     0, 0, 0, 0, 0);
    n += build_state(in + n, SEAT_STATE_VERSION, 12345, 99,
                     0, 0, 0, 0, 0);
    n += build_state(in + n, SEAT_STATE_VERSION, 12345,
                     SEAT_STATE_MOVE_RESIZE, 0, 0, 0, 600, 0);
    n += build_state(in + n, SEAT_STATE_VERSION, 12345,
                     SEAT_STATE_MINIMIZE, 5, 0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          state_rec.calls == 0,
          "state 75 bad version/hw0/op/geom INVALID_PARAMETER no op");
    n = build_state(in, SEAT_STATE_VERSION, 99999, SEAT_STATE_QUERY,
                    0, 0, 0, 0, 0);
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == (int32_t)0xC0000008u,
          "state 75 dead hwnd INVALID_HANDLE");

    /* Service 80 registry enumeration (membrane: fake tree). */
    n = build_reg_enum(in, 1, SEAT_REG_ENUM_SUBKEYS, 0, 256, 0,
                       "HKCU\\Software\\RustyTree");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    /* hdr: ver,kind,start,returned=2,flags=VALIDATED,res; then
     * name_len=9 "SeatProof", name_len=8 "Doorbell" */
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          resp_u32(&m, 0) == 1 && resp_u32(&m, 1) == 1 &&
          resp_u32(&m, 3) == 2 &&
          resp_u32(&m, 4) == SEAT_REG_ENUM_VALIDATED &&
          resp_u32(&m, 6) == 9 &&
          memcmp(m.out + 12 + 28, "SeatProof", 9) == 0 &&
          memcmp(m.out + 12 + 28 + 9 + 4, "Doorbell", 8) == 0,
          "reg enum 80 subkeys page");
    /* Values page 2 of 3: start=1 max=1 -> Seat, HAS_MORE */
    n = build_reg_enum(in, 1, SEAT_REG_ENUM_VALUES, 1, 1, 0,
                       "HKCU\\Software\\RustyTree");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
          resp_u32(&m, 2) == 1 && resp_u32(&m, 3) == 1 &&
          resp_u32(&m, 4) == (SEAT_REG_ENUM_VALIDATED |
                              SEAT_REG_ENUM_HAS_MORE) &&
          resp_u32(&m, 6) == 4 && resp_u32(&m, 7) == SEAT_REG_SZ &&
          resp_u32(&m, 8) == 5 &&
          memcmp(m.out + 12 + 36, "Seat", 4) == 0 &&
          memcmp(m.out + 12 + 40, "vmci", 5) == 0,
          "reg enum 80 values page has_more verbatim data");
    /* Last value + start past end + hive root + unknown key */
    n = build_reg_enum(in, 1, SEAT_REG_ENUM_VALUES, 2, 256, 0,
                       "HKCU\\Software\\RustyTree");
    n += build_reg_enum(in + n, 1, SEAT_REG_ENUM_VALUES, 99, 8, 0,
                        "HKCU\\Software\\RustyTree");
    n += build_reg_enum(in + n, 1, SEAT_REG_ENUM_SUBKEYS, 0, 8, 0,
                        "HKCU");
    n += build_reg_enum(in + n, 1, SEAT_REG_ENUM_VALUES, 0, 8, 0,
                        "HKCU\\Software\\Nope");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    {
        /* frame sizes: 12+24+12+5+4=57, 12+24=36, 12+24+4+8=48 */
        struct mem t;
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 3) == 1 &&
              resp_u32(&m, 4) == SEAT_REG_ENUM_VALIDATED &&
              resp_u32(&m, 7) == SEAT_REG_DWORD &&
              m.out[12 + 36 + 5] == 7,
              "reg enum 80 last value dword no has_more");
        memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 57, m.out_len - 57);
        CHECK(resp_status(&t) == STATUS_OK && resp_u32(&t, 3) == 0,
              "reg enum 80 start past end empty ok");
        memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 57 + 36, m.out_len - 57 - 36);
        CHECK(resp_status(&t) == STATUS_OK && resp_u32(&t, 3) == 1 &&
              memcmp(t.out + 12 + 28, "Software", 8) == 0,
              "reg enum 80 bare hive root");
        memset(&t, 0, sizeof(t));
        memcpy(t.out, m.out + 57 + 36 + 48, m.out_len - 57 - 36 - 48);
        CHECK(resp_status(&t) == STATUS_OBJECT_NAME_NOT_FOUND,
              "reg enum 80 unknown key OBJECT_NAME_NOT_FOUND");
    }
    /* Bad frames fail closed, registry layer untouched. */
    enum_rec.calls = 0;
    n = build_reg_enum(in, 99, 1, 0, 8, 0, "HKCU\\Software");
    n += build_reg_enum(in + n, 1, 3, 0, 8, 0, "HKCU\\Software");
    n += build_reg_enum(in + n, 1, 1, 0, 0, 0, "HKCU\\Software");
    n += build_reg_enum(in + n, 1, 1, 0, 257, 0, "HKCU\\Software");
    n += build_reg_enum(in + n, 1, 1, 0, 8, 1, "HKCU\\Software");
    n += build_reg_enum(in + n, 1, 1, 0, 8, 0, "HKXX\\Software");
    n += build_reg_enum(in + n, 1, 1, 0, 8, 0, "HKCU\\\\Software");
    n += build_reg_enum(in + n, 1, 1, 0, 8, 0, "HKCU\\Software\\");
    memset(&m, 0, sizeof(m)); m.in = in; m.in_len = n;
    rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, fake_reg_set, &reg_store,
                   fake_win_list, &win_mode, fake_surface_list, &win_mode,
                   fake_event, &events, fake_spawn, &spawner,
                   fake_input, &input_rec, fake_file, &file_store, fake_state, &state_rec, fake_reg_enum, &enum_rec);
    CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER &&
          enum_rec.calls == 0 && m.out_len == 8 * 12,
          "reg enum 80 bad ver/kind/max/reserved/hive/path INVALID no layer");


    /* Services 81/82 NK arm answerer (membrane: recorded arm,
     * established=false, guest run unproven). Malformed first
     * (no state touched), then happy, then duplicate/second. */
    {
        static const char fence_plan[] =
            "fence user=mikal box=default session=1\n"
            "file-root /home/mikal/profile/mikal/default\n"
            "hive-file /home/mikal/profile/mikal/default/RegHive\n"
            "key-root \\REGISTRY\\USER\\RustyTree_mikal_default\n"
            "ipc-root \\RustyTree\\mikal\\default\\Session_1\n"
            "pipe-root \\Device\\NamedPipe\\RustyTree\\mikal\\default\\Session_1\n"
            "object-dir \\RustyTree\\mikal\n"
            "object-dir \\RustyTree\\mikal\\default\\Session_1\n"
            "symlink \\RustyTree\\mikal\\default\\Session_1\\BaseNamedObjects -> \\RustyTree\\mikal\\default\\Session_1\n"
            "process-tag tag every descendant with box=default\n"
            "token restrict token before launch\n"
            "trap ZwLoadKey/ZwUnloadKey nk=implemented mount RegHive\n";
        static const char logon_cfg[] =
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\n"
            "sid=S-1-5-21-111-222-333-1001\n"
            "profile=C:\\Users\\mikal\n";
        /* 4096+64: svc86 tray px record ~2.7k rides
         * ARM_FRAME (2026-12-24 tray icon pixels). */
        uint8_t pl[4096 + 64];
        /* build version+text payload into pl, return frame len */
        #define ARM_FRAME(svc, ver, txt) \
            (pl[0]=(ver)&0xff, pl[1]=((ver)>>8)&0xff, \
             pl[2]=pl[3]=0, memcpy(pl+4, txt, strlen(txt)), \
             build_frame(in + n, svc, pl, 4 + strlen(txt)))
        #define SERVE() do { memset(&m, 0, sizeof(m)); \
            m.in = in; m.in_len = n; \
            rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL, \
                fake_reg_set, &reg_store, fake_win_list, &win_mode, \
                fake_surface_list, &win_mode, fake_event, &events, \
                fake_spawn, &spawner, fake_input, &input_rec, \
                fake_file, &file_store, fake_state, &state_rec, \
                fake_reg_enum, &enum_rec); } while (0)
        #define OUT_HAS(s) (memmem(m.out, m.out_len, s, strlen(s)) != NULL)

        /* 81 malformed batch: bad version, missing key-root,
         * roots outside fence, hive traversal, incomplete plan.
         * All INVALID_PARAMETER, empty data, no state recorded
         * (happy below still records as first). */
        n = 0;
        n += ARM_FRAME(SVC_FENCE_ESTABLISH, 99, fence_plan);
        n += ARM_FRAME(SVC_FENCE_ESTABLISH, 1,
            "hive-file /x/RegHive\nipc-root \\RustyTree\\a\n"
            "object-dir \\RustyTree\\a\nsymlink a -> b\n"
            "process-tag t\ntoken t\n");
        n += ARM_FRAME(SVC_FENCE_ESTABLISH, 1,
            "hive-file /x/RegHive\nkey-root \\REGISTRY\\USER\\Other\n"
            "ipc-root \\RustyTree\\a\nobject-dir \\RustyTree\\a\n"
            "symlink a -> b\nprocess-tag t\ntoken t\n");
        n += ARM_FRAME(SVC_FENCE_ESTABLISH, 1,
            "hive-file /x/../RegHive\n"
            "key-root \\REGISTRY\\USER\\RustyTree_a_b\n"
            "ipc-root \\RustyTree\\a\nobject-dir \\RustyTree\\a\n"
            "symlink a -> b\nprocess-tag t\ntoken t\n");
        n += ARM_FRAME(SVC_FENCE_ESTABLISH, 1,
            "hive-file /x/RegHive\n"
            "key-root \\REGISTRY\\USER\\RustyTree_a_b\n"
            "ipc-root \\RustyTree\\a\n");
        SERVE();
        {
            int ok = rc == 0 && m.out_len == 5 * 12, i;
            for (i = 0; i < 5 && ok; i++) {
                struct mem t; memset(&t, 0, sizeof(t));
                memcpy(t.out, m.out + i * 12, 12);
                ok = resp_service(&t) == SVC_FENCE_ESTABLISH &&
                     resp_status(&t) == STATUS_INVALID_PARAMETER;
            }
            CHECK(ok, "fence 81 malformed batch INVALID no state");
        }
        /* 81 truncated (version only) + non-utf8 */
        n = 0;
        pl[0] = 1; pl[1] = pl[2] = pl[3] = 0;
        n += build_frame(in + n, SVC_FENCE_ESTABLISH, pl, 4);
        pl[4] = 0xff; pl[5] = 'x';
        n += build_frame(in + n, SVC_FENCE_ESTABLISH, pl, 6);
        SERVE();
        CHECK(rc == 0 && m.out_len == 24 &&
              resp_status(&m) == STATUS_INVALID_PARAMETER,
              "fence 81 truncated/non-utf8 INVALID");

        /* 81 happy: recorded, mount FAILED, established=false.
         * Header: ver,est=0,ok=0,total=1,unwound=0,text_len. */
        n = 0; n += ARM_FRAME(SVC_FENCE_ESTABLISH, 1, fence_plan);
        SERVE();
        CHECK(rc == 0 && resp_service(&m) == SVC_FENCE_ESTABLISH &&
              resp_status(&m) == STATUS_OK && resp_u32(&m, 0) == 1 &&
              resp_u32(&m, 1) == 0 && resp_u32(&m, 2) == 0 &&
              resp_u32(&m, 3) == 1 && resp_u32(&m, 4) == 0 &&
              m.out_len == 12 + 24 + resp_u32(&m, 5) &&
              OUT_HAS("arm step mount ZwLoadKey nk=implemented FAILED\n") &&
              OUT_HAS("arm established=false (membrane stub NK") &&
              !OUT_HAS("arm established=true"),
              "fence 81 happy recorded established=false");
        /* 81 duplicate/second establish refused from state */
        n = 0; n += ARM_FRAME(SVC_FENCE_ESTABLISH, 1, fence_plan);
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 0 && resp_u32(&m, 2) == 0 &&
              resp_u32(&m, 3) == 1 &&
              OUT_HAS("duplicate/second fence establish refused") &&
              OUT_HAS("arm established=false"),
              "fence 81 duplicate refused established=false");

        /* 82 plaintext refused un-echoed (both key spellings) */
        n = 0;
        {
            static char evil[1024];
            snprintf(evil, sizeof(evil), "%spassword=hunter2secret\n",
                     logon_cfg);
            n += ARM_FRAME(SVC_LOGON_ARM, 1, evil);
            snprintf(evil, sizeof(evil),
                     "%sDefaultPassword=hunter2secret\n", logon_cfg);
            n += ARM_FRAME(SVC_LOGON_ARM, 1, evil);
        }
        SERVE();
        CHECK(rc == 0 && m.out_len == 24 &&
              resp_status(&m) == STATUS_INVALID_PARAMETER &&
              !OUT_HAS("hunter2secret"),
              "logon 82 plaintext refused un-echoed");
        /* 82 malformed batch: unknown/dup/missing key, bad
         * force/number/target/version. No state touched. */
        n = 0;
        n += ARM_FRAME(SVC_LOGON_ARM, 99, logon_cfg);
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\nextra=1\n");
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\nuser=other\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\n");
        n += ARM_FRAME(SVC_LOGON_ARM, 1, "user=mikal\n");
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=2\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\n");
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=x\nexisting-sessions=\n"
            "target=software-hive\n");
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=elsewhere\n");
        SERVE();
        {
            int ok = rc == 0 && m.out_len == 7 * 12, i;
            for (i = 0; i < 7 && ok; i++) {
                struct mem t; memset(&t, 0, sizeof(t));
                memcpy(t.out, m.out + i * 12, 12);
                ok = resp_service(&t) == SVC_LOGON_ARM &&
                     resp_status(&t) == STATUS_INVALID_PARAMETER;
            }
            CHECK(ok, "logon 82 malformed batch INVALID no state");
        }
        /* 82 semantic refusals before happy (no record):
         * existing session, nk-overlay, count 0, bad secret. */
        n = 0;
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=1\n"
            "target=software-hive\n");
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 0 && resp_u32(&m, 2) == 0 &&
              resp_u32(&m, 3) == 1 && resp_u32(&m, 4) == 0 &&
              OUT_HAS("logon-arm step validate FAILED\n") &&
              OUT_HAS("one root/session/shell/profile") &&
              OUT_HAS("logon-arm established=false (membrane stub NK") &&
              OUT_HAS("autologon not applied in NK guest"),
              "logon 82 existing session refused established=false");
        n = 0;
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=nk-overlay\n");
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:Other\ncount=0\nforce=0\n"
            "target-session=0\nexisting-sessions=\n"
            "target=software-hive\n");
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 0 &&
              OUT_HAS("target nk-overlay refused"),
              "logon 82 nk-overlay/bad-config refused established=false");
        /* 82 identity binding: sid without profile is
         * malformed (INVALID, no state); bad sid shape is a
         * semantic refusal; neither records a session, so
         * the happy arm below still records. */
        n = 0; n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\nsid=S-1-5-21-111-222-333-1001\n");
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_INVALID_PARAMETER,
              "logon 82 sid without profile malformed INVALID");
        n = 0; n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=0\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\nsid=bogus\n"
            "profile=C:\\Users\\mikal\n");
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 0 &&
              OUT_HAS("bad identity binding") &&
              OUT_HAS("logon-arm established=false"),
              "logon 82 bad identity binding refused established=false");
        /* 82 happy: validate ok, fragment FAILED, recorded,
         * established=false. Header ok=1 total=2 unwound=0. */
        n = 0; n += ARM_FRAME(SVC_LOGON_ARM, 1, logon_cfg);
        SERVE();
        CHECK(rc == 0 && resp_service(&m) == SVC_LOGON_ARM &&
              resp_status(&m) == STATUS_OK && resp_u32(&m, 0) == 1 &&
              resp_u32(&m, 1) == 0 && resp_u32(&m, 2) == 1 &&
              resp_u32(&m, 3) == 2 && resp_u32(&m, 4) == 0 &&
              m.out_len == 12 + 24 + resp_u32(&m, 5) &&
              OUT_HAS("logon-arm step validate ok\n") &&
              OUT_HAS("logon-arm step fragment FAILED\n") &&
              OUT_HAS("logon-arm established=false (membrane stub NK") &&
              !OUT_HAS("logon-arm established=true"),
              "logon 82 happy recorded established=false");
        /* Snapshot binding line: seat serves its own
         * svc82-armed record back (presenter fetch, env
         * copy cannot drift), byte-exact with Rust. */
        n = 0; n += ARM_FRAME(SVC_SHELL, 1, "snapshot");
        SERVE();
        CHECK(rc == 0 && resp_service(&m) == SVC_SHELL &&
              resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 1 && resp_u32(&m, 4) == 0 &&
              OUT_HAS("shell binding state=armed "
                  "sid=S-1-5-21-111-222-333-1001 session=1 "
                  "profile=C:\\Users\\mikal "
                  "established=false\n"),
              "shell 86 snapshot binding armed seat record");
        /* 82 second arm: single-session guard from recorded
         * session, validate FAILED, established=false. */
        n = 0; n += ARM_FRAME(SVC_LOGON_ARM, 1, logon_cfg);
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 0 && resp_u32(&m, 2) == 0 &&
              resp_u32(&m, 3) == 1 &&
              OUT_HAS("logon-arm step validate FAILED\n") &&
              OUT_HAS("duplicate/second autologon session") &&
              OUT_HAS("logon-arm established=false"),
              "logon 82 second arm single-session guard");

        /* Services 83/84 session lifecycle on the recorded
         * svc82 arm (session 1, user mikal, force-auto 0).
         * Header: ver, logged_off/shut_down, steps_ok,
         * steps_total, established=0 always, text_len. */
        #define END_CHECK(svc, txt, acc, okc, tot, needle, name) \
            do { n = 0; n += ARM_FRAME(svc, 1, txt); SERVE(); \
                CHECK(rc == 0 && resp_service(&m) == (svc) && \
                      resp_status(&m) == STATUS_OK && \
                      resp_u32(&m, 0) == 1 && \
                      resp_u32(&m, 1) == (acc) && \
                      resp_u32(&m, 2) == (okc) && \
                      resp_u32(&m, 3) == (tot) && \
                      resp_u32(&m, 4) == 0 && \
                      m.out_len == 12 + 24 + resp_u32(&m, 5) && \
                      OUT_HAS(needle) && \
                      !OUT_HAS("established=true"), name); \
            } while (0)
        /* 83/84 malformed batch: bad version, unknown/dup/
         * missing key, bad number, bad force, plaintext
         * (un-echoed). All INVALID, empty data, armed
         * session untouched (refusals/accept below prove). */
        n = 0;
        n += ARM_FRAME(SVC_LOGOFF, 99,
            "session=1\nuser=mikal\nforce=0\n");
        n += ARM_FRAME(SVC_LOGOFF, 1,
            "session=1\nuser=mikal\nforce=0\nextra=1\n");
        n += ARM_FRAME(SVC_SHUTDOWN, 1,
            "session=1\nsession=1\nuser=mikal\nforce=0\n");
        n += ARM_FRAME(SVC_LOGOFF, 1, "session=1\nuser=mikal\n");
        n += ARM_FRAME(SVC_SHUTDOWN, 1,
            "session=x\nuser=mikal\nforce=0\n");
        n += ARM_FRAME(SVC_LOGOFF, 1,
            "session=1\nuser=mikal\nforce=2\n");
        n += ARM_FRAME(SVC_SHUTDOWN, 1,
            "session=1\nuser=mikal\nforce=0\n"
            "password=hunter2secret\n");
        SERVE();
        {
            int ok = rc == 0 && m.out_len == 7 * 12, i;
            for (i = 0; i < 7 && ok; i++) {
                struct mem t; memset(&t, 0, sizeof(t));
                memcpy(t.out, m.out + i * 12, 12);
                ok = resp_status(&t) == STATUS_INVALID_PARAMETER;
            }
            CHECK(ok && !OUT_HAS("hunter2secret"),
                  "logoff/shutdown 83/84 malformed batch INVALID "
                  "plaintext un-echoed no state");
        }
        /* 83 oversize (>4096 payload) + truncated/non-utf8:
         * INVALID, no state touched. */
        {
            static uint8_t big_in[8192];
            static uint8_t big_pl[5000];
            size_t bn;
            memset(big_pl, 'a', sizeof(big_pl));
            big_pl[0] = 1; big_pl[1] = big_pl[2] = big_pl[3] = 0;
            memcpy(big_pl + 4, "session=1\nuser=", 15);
            memcpy(big_pl + 4090, "\nforce=0\n", 9);
            bn = build_frame(big_in, SVC_LOGOFF, big_pl, 4099);
            memset(&m, 0, sizeof(m)); m.in = big_in; m.in_len = bn;
            rc = seat_serve(mem_read, mem_write, &m, fake_reg, NULL,
                fake_reg_set, &reg_store, fake_win_list, &win_mode,
                fake_surface_list, &win_mode, fake_event, &events,
                fake_spawn, &spawner, fake_input, &input_rec,
                fake_file, &file_store, fake_state, &state_rec,
                fake_reg_enum, &enum_rec);
            CHECK(rc == 0 && m.out_len == 12 &&
                  resp_service(&m) == SVC_LOGOFF &&
                  resp_status(&m) == STATUS_INVALID_PARAMETER,
                  "logoff 83 oversize INVALID no state");
        }
        n = 0;
        pl[0] = 1; pl[1] = pl[2] = pl[3] = 0;
        n += build_frame(in + n, SVC_SHUTDOWN, pl, 4);
        pl[4] = 0xff; pl[5] = 'x';
        n += build_frame(in + n, SVC_LOGOFF, pl, 6);
        SERVE();
        CHECK(rc == 0 && m.out_len == 24 &&
              resp_status(&m) == STATUS_INVALID_PARAMETER,
              "logoff/shutdown 83/84 truncated/non-utf8 INVALID");
        /* 83/84 semantic refusals, armed session unchanged:
         * session 0, no user, bad user, wrong session,
         * wrong user (both verbs). */
        END_CHECK(SVC_LOGOFF, "session=0\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal bad target session 0: interactive "
                  "logon is session >= 1; session 0 is "
                  "services-only",
                  "logoff 83 session-zero refused established=false");
        END_CHECK(SVC_SHUTDOWN, "session=0\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal bad target session 0",
                  "shutdown 84 session-zero refused established=false");
        END_CHECK(SVC_LOGOFF, "session=1\nuser=\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal no user: DefaultUserName is "
                  "required (fail closed)",
                  "logoff 83 no-user refused established=false");
        END_CHECK(SVC_SHUTDOWN, "session=1\nuser=\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal no user: DefaultUserName is "
                  "required (fail closed)",
                  "shutdown 84 no-user refused established=false");
        END_CHECK(SVC_LOGOFF, "session=1\nuser=bad\\name\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal bad user name \"bad\\\\name\" "
                  "(fail closed)",
                  "logoff 83 bad-user refused established=false");
        END_CHECK(SVC_SHUTDOWN,
                  "session=1\nuser=bad\\name\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal bad user name \"bad\\\\name\" "
                  "(fail closed)",
                  "shutdown 84 bad-user refused established=false");
        END_CHECK(SVC_LOGOFF, "session=2\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal armed interactive session is 1, "
                  "logoff names session 2; refusing: one "
                  "root/session/shell/profile",
                  "logoff 83 wrong-session refused established=false");
        END_CHECK(SVC_SHUTDOWN, "session=2\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal armed interactive session is 1, "
                  "shutdown names session 2",
                  "shutdown 84 wrong-session refused established=false");
        END_CHECK(SVC_LOGOFF, "session=1\nuser=other\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal session 1 belongs to a different "
                  "user; refusing logoff for \"other\" (fail closed)",
                  "logoff 83 wrong-user refused established=false");
        END_CHECK(SVC_SHUTDOWN, "session=1\nuser=other\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal session 1 belongs to a different "
                  "user; refusing shutdown for \"other\"",
                  "shutdown 84 wrong-user refused established=false");
        /* arm -> logoff accepted (force=0): 3/3 steps,
         * logged_off=1, established=0, exact render lines,
         * no ForceAutoLogon warning (not armed). */
        END_CHECK(SVC_LOGOFF, "session=1\nuser=mikal\nforce=0\n",
                  1, 3, 3,
                  "logoff step validate ok\n"
                  "logoff step logoff-session ok\n"
                  "logoff step disarm-session ok\n"
                  "logoff session=1 user=mikal force=0 "
                  "logged_off=true\n"
                  "logoff established=false (membrane stub NK; "
                  "no NK guest session was logged off)\n",
                  "logoff 83 arm->logoff accepted established=false");
        CHECK(!OUT_HAS("WARNING ForceAutoLogon"),
              "logoff 83 no force-auto warning when not armed");
        /* Second lifecycle call + exclusivity logoff ->
         * shutdown: both refuse no-session-armed. */
        END_CHECK(SVC_LOGOFF, "session=1\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal no interactive session is armed; "
                  "refusing logoff of session 1",
                  "logoff 83 second logoff refused no-session-armed");
        END_CHECK(SVC_SHUTDOWN, "session=1\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal no interactive session is "
                  "armed; refusing shutdown of session 1",
                  "shutdown 84 after logoff refused exclusive");
        /* Re-arm via svc82, then arm -> shutdown accepted
         * (force=1): shut_down=1, established=0, nothing
         * powered off. */
        n = 0; n += ARM_FRAME(SVC_LOGON_ARM, 1, logon_cfg);
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 1) == 0 && resp_u32(&m, 2) == 1 &&
              resp_u32(&m, 3) == 2 &&
              OUT_HAS("logon-arm established=false"),
              "logon 82 re-arm after logoff recorded");
        END_CHECK(SVC_SHUTDOWN, "session=1\nuser=mikal\nforce=1\n",
                  1, 3, 3,
                  "shutdown step validate ok\n"
                  "shutdown step shutdown-session ok\n"
                  "shutdown step disarm-session ok\n"
                  "shutdown session=1 user=mikal force=1 "
                  "shut_down=true\n"
                  "shutdown established=false (membrane stub NK; "
                  "no NK guest session was shut down and nothing "
                  "was powered off)\n",
                  "shutdown 84 arm->shutdown force=1 accepted "
                  "established=false");
        /* Exclusivity shutdown -> logoff + second shutdown. */
        END_CHECK(SVC_LOGOFF, "session=1\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "logoff refusal no interactive session is armed",
                  "logoff 83 after shutdown refused exclusive");
        END_CHECK(SVC_SHUTDOWN, "session=1\nuser=mikal\nforce=0\n",
                  0, 0, 1,
                  "shutdown refusal no interactive session is armed",
                  "shutdown 84 second shutdown refused "
                  "no-session-armed");
        /* Re-arm with ForceAutoLogon=1: logoff (force=1)
         * warns immediate re-logon; re-arm force-auto again,
         * shutdown (force=0) warns values persist/next boot. */
        n = 0;
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=1\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\n");
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 2) == 1 && resp_u32(&m, 3) == 2,
              "logon 82 re-arm force-auto recorded");
        END_CHECK(SVC_LOGOFF, "session=1\nuser=mikal\nforce=1\n",
                  1, 3, 3,
                  "logoff session=1 user=mikal force=1 "
                  "logged_off=true\n"
                  "WARNING ForceAutoLogon=1 was armed: this logoff "
                  "immediately re-logons; Shift-key bypass remains "
                  "the escape hatch\n"
                  "logoff established=false",
                  "logoff 83 force-auto relogon warning "
                  "established=false");
        n = 0;
        n += ARM_FRAME(SVC_LOGON_ARM, 1,
            "user=mikal\ndomain=RUSTYTREE\n"
            "secret-ref=lsa:DefaultPassword\ncount=omit\nforce=1\n"
            "target-session=1\nexisting-sessions=\n"
            "target=software-hive\n");
        SERVE();
        CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
              resp_u32(&m, 2) == 1 && resp_u32(&m, 3) == 2,
              "logon 82 re-arm force-auto again recorded");
        END_CHECK(SVC_SHUTDOWN, "session=1\nuser=mikal\nforce=0\n",
                  1, 3, 3,
                  "shutdown session=1 user=mikal force=0 "
                  "shut_down=true\n"
                  "WARNING ForceAutoLogon=1 was armed: autologon "
                  "values persist across shutdown; next boot "
                  "autologons, Shift-key bypass remains the escape "
                  "hatch\n"
                  "shutdown established=false",
                  "shutdown 84 force-auto next-boot warning "
                  "established=false");
        /* Service 85 clipboard on the same guest state
         * (independent of the svc82 session above: its own
         * arm binds session+user). Header: ver, accepted,
         * generation, formats_count, established=0, text_len.
         * Render text mirrors seat-clipboard byte for byte. */
        #define CLIP_CHECK(txt, acc, gen, fmtc, needle, name) \
            do { n = 0; n += ARM_FRAME(SVC_CLIPBOARD, 1, txt); \
                SERVE(); \
                CHECK(rc == 0 && \
                      resp_service(&m) == SVC_CLIPBOARD && \
                      resp_status(&m) == STATUS_OK && \
                      resp_u32(&m, 0) == 1 && \
                      resp_u32(&m, 1) == (acc) && \
                      resp_u32(&m, 2) == (gen) && \
                      resp_u32(&m, 3) == (fmtc) && \
                      resp_u32(&m, 4) == 0 && \
                      m.out_len == 12 + 24 + resp_u32(&m, 5) && \
                      OUT_HAS(needle) && \
                      OUT_HAS("clipboard established=false " \
                          "(membrane records only; no real " \
                          "Wayland/X11/Windows clipboard touched, " \
                          "no guest agent, no PC/VM)\n") && \
                      !OUT_HAS("established=true"), name); \
            } while (0)
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=cf-unicodetext\n",
                   0, 0, 0,
                   "clipboard refusal: no clipboard owner is "
                   "armed; refusing: arm binds the one "
                   "session+user first, no fallback (fail "
                   "closed)\n"
                   "clipboard owner none (not armed)\n"
                   "clipboard generation=0 formats=none\n",
                   "clipboard 85 advertise before arm refused");
        CLIP_CHECK("verb=arm\nsession=0\nuser=mikal\n",
                   0, 0, 0,
                   "clipboard refusal: bad session 0: clipboard "
                   "is bound to the one interactive session "
                   ">= 1; session 0 is services-only",
                   "clipboard 85 arm session-zero refused");
        CLIP_CHECK("verb=arm\nsession=1\nuser=\n",
                   0, 0, 0,
                   "clipboard refusal: no user: every clipboard "
                   "request names session+user (fail closed)\n",
                   "clipboard 85 arm empty user refused");
        CLIP_CHECK("verb=arm\nsession=1\nuser= mikal\n",
                   0, 0, 0,
                   "clipboard refusal: bad user name "
                   "(fail closed)\n",
                   "clipboard 85 arm bad user refused");
        CLIP_CHECK("verb=arm\nsession=1\nuser=mikal\n",
                   1, 0, 0,
                   "clipboard verb=arm session=1 user=mikal\n"
                   "clipboard owner session=1 user=mikal\n"
                   "clipboard generation=0 formats=none\n",
                   "clipboard 85 arm accepted established=false");
        CLIP_CHECK("verb=arm\nsession=2\nuser=mikal\n",
                   0, 0, 0,
                   "clipboard refusal: clipboard already armed "
                   "for session 1; refusing arm by a different "
                   "owner: first arm wins",
                   "clipboard 85 second owner session refused");
        CLIP_CHECK("verb=arm\nsession=1\nuser=other\n",
                   0, 0, 0,
                   "clipboard refusal: clipboard already armed "
                   "for session 1",
                   "clipboard 85 second owner user refused");
        CLIP_CHECK("verb=arm\nsession=1\nuser=mikal\n",
                   1, 0, 0,
                   "clipboard verb=arm session=1 user=mikal\n",
                   "clipboard 85 re-arm same owner idempotent");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=cf-unicodetext\ngeneration=0\n",
                   0, 0, 0,
                   "clipboard refusal: nothing advertised: "
                   "delayed render needs a format advertisement "
                   "first (fail closed)\n",
                   "clipboard 85 request before advertise refused");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=cf-unicodetext,cf-hdrop\n",
                   1, 1, 2,
                   "clipboard verb=advertise generation=1\n"
                   "clipboard owner session=1 user=mikal\n"
                   "clipboard generation=1 "
                   "formats=cf-unicodetext,cf-hdrop\n",
                   "clipboard 85 advertise generation=1");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=cf-unicodetext,text/html\n",
                   0, 1, 2,
                   "clipboard refusal: unknown clipboard format "
                   "refused: allow-list is CF_TEXT/CF_DIB/"
                   "CF_UNICODETEXT/CF_HDROP/PNG/FileContents",
                   "clipboard 85 advertise unknown format refused "
                   "unchanged");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=png,png\n",
                   0, 1, 2,
                   "clipboard refusal: duplicate format PNG in "
                   "advertisement refused whole (fail closed)\n",
                   "clipboard 85 advertise duplicate refused");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=png,png,png,png,png,png,png,png,png\n",
                   0, 1, 2,
                   "clipboard refusal: advertisement names 9 "
                   "formats, cap is 8; refused whole "
                   "(fail closed)\n",
                   "clipboard 85 advertise over-cap refused");
        CLIP_CHECK("verb=advertise\nsession=2\nuser=mikal\n"
                   "formats=png\n",
                   0, 1, 2,
                   "clipboard refusal: armed clipboard session "
                   "is 1, request names session 2; refusing: one "
                   "root/session/shell/profile (fail closed)\n",
                   "clipboard 85 advertise wrong session refused");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=other\n"
                   "formats=png\n",
                   0, 1, 2,
                   "clipboard refusal: armed clipboard session "
                   "belongs to a different user; refusing "
                   "(fail closed)\n",
                   "clipboard 85 advertise wrong user refused");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=cf-unicodetext\ngeneration=0\n",
                   0, 1, 2,
                   "clipboard refusal: stale generation 0, "
                   "current generation is 1; refusing render "
                   "against a superseded advertisement",
                   "clipboard 85 request stale generation refused");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=png\ngeneration=1\n",
                   0, 1, 2,
                   "clipboard refusal: format PNG is not in the "
                   "current advertisement; refusing render "
                   "(fail closed)\n",
                   "clipboard 85 request unadvertised refused");
        /* Unknown format is judged before binding (host
         * order): wrong session still gets unknown-format. */
        CLIP_CHECK("verb=request\nsession=2\nuser=mikal\n"
                   "format=text/html\ngeneration=1\n",
                   0, 1, 2,
                   "clipboard refusal: unknown clipboard format "
                   "refused",
                   "clipboard 85 request unknown format first");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=cf-unicodetext\ngeneration=1\n",
                   1, 1, 2,
                   "clipboard verb=request ticket=1 "
                   "format=cf-unicodetext generation=1\n",
                   "clipboard 85 request ticket=1");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=cf-hdrop\ngeneration=1\n",
                   0, 1, 2,
                   "clipboard refusal: a delayed-render request "
                   "is already outstanding; supply it or "
                   "clear/re-advertise first (fail closed)\n",
                   "clipboard 85 second request pending refused");
        /* Bad-hex supply: INVALID, un-echoed, ticket NOT
         * consumed (supply below still lands). */
        n = 0;
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=supply\nsession=1\nuser=mikal\nticket=1\n"
            "data-hex=zz\n");
        SERVE();
        CHECK(rc == 0 && m.out_len == 12 &&
              resp_service(&m) == SVC_CLIPBOARD &&
              resp_status(&m) == STATUS_INVALID_PARAMETER,
              "clipboard 85 supply bad hex INVALID ticket kept");
        CLIP_CHECK("verb=supply\nsession=1\nuser=mikal\n"
                   "ticket=99\ndata-hex=6800\n",
                   0, 1, 2,
                   "clipboard refusal: no outstanding render "
                   "ticket with that id (never issued, already "
                   "supplied, or invalidated); refusing "
                   "(fail closed)\n",
                   "clipboard 85 supply wrong ticket refused");
        CLIP_CHECK("verb=supply\nsession=1\nuser=other\n"
                   "ticket=1\ndata-hex=6800\n",
                   0, 1, 2,
                   "clipboard refusal: armed clipboard session "
                   "belongs to a different user",
                   "clipboard 85 supply wrong user refused "
                   "ticket kept");
        /* "hello" UTF-16LE + NUL = 12 bytes; payload hex must
         * never appear in the reply, only the length. */
        CLIP_CHECK("verb=supply\nsession=1\nuser=mikal\n"
                   "ticket=1\n"
                   "data-hex=680065006c006c006f000000\n",
                   1, 1, 2,
                   "clipboard verb=supply "
                   "format=cf-unicodetext generation=1 "
                   "bytes=12\n"
                   "clipboard owner session=1 user=mikal\n"
                   "clipboard generation=1 "
                   "formats=cf-unicodetext,cf-hdrop\n"
                   "clipboard rendered format=cf-unicodetext "
                   "generation=1 bytes=12\n",
                   "clipboard 85 supply accepted bytes=12");
        CHECK(!OUT_HAS("680065006c006c006f000000"),
              "clipboard 85 supply payload never echoed");
        CLIP_CHECK("verb=supply\nsession=1\nuser=mikal\n"
                   "ticket=1\ndata-hex=6800\n",
                   0, 1, 2,
                   "clipboard refusal: no outstanding render "
                   "ticket with that id",
                   "clipboard 85 ticket single-use refused");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=cf-hdrop\ngeneration=1\n",
                   1, 1, 2,
                   "clipboard verb=request ticket=2 "
                   "format=cf-hdrop generation=1\n",
                   "clipboard 85 request hdrop ticket=2");
        CLIP_CHECK("verb=supply\nsession=1\nuser=mikal\n"
                   "ticket=2\ndata-hex=\n",
                   0, 1, 2,
                   "clipboard refusal: empty render payload "
                   "refused whole (fail closed)\n",
                   "clipboard 85 empty supply refused consumed");
        CLIP_CHECK("verb=supply\nsession=1\nuser=mikal\n"
                   "ticket=2\ndata-hex=6800\n",
                   0, 1, 2,
                   "clipboard refusal: no outstanding render "
                   "ticket with that id",
                   "clipboard 85 consumed ticket refused");
        CLIP_CHECK("verb=clear\nsession=2\nuser=mikal\n",
                   0, 1, 2,
                   "clipboard refusal: armed clipboard session "
                   "is 1, request names session 2",
                   "clipboard 85 clear wrong session refused");
        CLIP_CHECK("verb=clear\nsession=1\nuser=mikal\n",
                   1, 2, 0,
                   "clipboard verb=clear generation=2\n"
                   "clipboard owner session=1 user=mikal\n"
                   "clipboard generation=2 formats=none\n",
                   "clipboard 85 clear generation=2");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=cf-unicodetext\ngeneration=2\n",
                   0, 2, 0,
                   "clipboard refusal: nothing advertised",
                   "clipboard 85 request after clear refused");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=png\n",
                   1, 3, 1,
                   "clipboard verb=advertise generation=3\n",
                   "clipboard 85 re-advertise generation=3");
        CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                   "format=png\ngeneration=3\n",
                   1, 3, 1,
                   "clipboard verb=request ticket=3 format=png "
                   "generation=3\n",
                   "clipboard 85 request png ticket=3");
        CLIP_CHECK("verb=advertise\nsession=1\nuser=mikal\n"
                   "formats=cf-text\n",
                   1, 4, 1,
                   "clipboard verb=advertise generation=4\n"
                   "clipboard owner session=1 user=mikal\n"
                   "clipboard generation=4 formats=cf-text\n",
                   "clipboard 85 re-advertise invalidates ticket");
        CLIP_CHECK("verb=supply\nsession=1\nuser=mikal\n"
                   "ticket=3\ndata-hex=6800\n",
                   0, 4, 1,
                   "clipboard refusal: no outstanding render "
                   "ticket with that id",
                   "clipboard 85 invalidated ticket refused");
        /* Malformed batch: bad version, unknown verb,
         * duplicate/missing/extra key, bad number, plaintext
         * password field, odd hex. All INVALID, empty data,
         * un-echoed, state untouched (clear below proves). */
        n = 0;
        n += ARM_FRAME(SVC_CLIPBOARD, 99,
            "verb=arm\nsession=1\nuser=mikal\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=explode\nsession=1\nuser=mikal\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=arm\nsession=1\nsession=1\nuser=mikal\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=arm\nsession=1\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=clear\nsession=1\nuser=mikal\nformats=png\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=clear\nsession=one\nuser=mikal\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=clear\nsession=1\nuser=mikal\n"
            "password=<redacted>\n");
        n += ARM_FRAME(SVC_CLIPBOARD, 1,
            "verb=supply\nsession=1\nuser=mikal\nticket=3\n"
            "data-hex=680\n");
        SERVE();
        {
            int ok = rc == 0 && m.out_len == 8 * 12, i;
            for (i = 0; i < 8 && ok; i++) {
                struct mem t; memset(&t, 0, sizeof(t));
                memcpy(t.out, m.out + i * 12, 12);
                ok = resp_service(&t) == SVC_CLIPBOARD &&
                     resp_status(&t) ==
                         STATUS_INVALID_PARAMETER;
            }
            CHECK(ok && !OUT_HAS("hunter2secret") &&
                  !OUT_HAS("explode"),
                  "clipboard 85 malformed batch INVALID "
                  "plaintext un-echoed no state");
        }
        n = 0;
        pl[0] = 1; pl[1] = pl[2] = pl[3] = 0;
        n += build_frame(in + n, SVC_CLIPBOARD, pl, 4);
        pl[4] = 0xff; pl[5] = 'x';
        n += build_frame(in + n, SVC_CLIPBOARD, pl, 6);
        SERVE();
        CHECK(rc == 0 && m.out_len == 24 &&
              resp_status(&m) == STATUS_INVALID_PARAMETER,
              "clipboard 85 truncated/non-utf8 INVALID");
        /* Frame cap: header alone naming 66561 payload bytes
         * fails closed before the body is read, no response. */
        n = 0;
        in[n++] = SVC_CLIPBOARD; in[n++] = 0; in[n++] = 0;
        in[n++] = 0;
        in[n++] = (SEAT_MAX_FRAME + 1) & 0xff;
        in[n++] = ((SEAT_MAX_FRAME + 1) >> 8) & 0xff;
        in[n++] = ((SEAT_MAX_FRAME + 1) >> 16) & 0xff;
        in[n++] = 0;
        SERVE();
        CHECK(rc == -1 && m.out_len == 0,
              "clipboard 85 oversize frame cap fail-closed");
        CLIP_CHECK("verb=clear\nsession=1\nuser=mikal\n",
                   1, 5, 0,
                   "clipboard verb=clear generation=5\n"
                   "clipboard owner session=1 user=mikal\n"
                   "clipboard generation=5 formats=none\n",
                   "clipboard 85 state intact after malformed");
        /* Guest agent clipboard listener membrane on the
         * svc85 state above (armed session=1 user=mikal,
         * generation=5, cleared, tickets 1-3 issued): fake
         * change source drives arm/advertise/clear/supply
         * through the svc85 wire; host request frames above
         * the listener issue the delayed-render tickets.
         * established=false throughout, payload lengths
         * only, no real clipboard. */
        {
            struct fake_clip_source src;
            struct clip_listener lst;
            struct clip_listener_outcome o;
            struct seat_clipboard_snapshot snap;
            int polls_before;
            memset(&src, 0, sizeof(src));
            clip_listener_init(&lst);
            CHECK(clip_listener_start(&lst, 0, "mikal",
                      fake_clip_poll, fake_clip_render,
                      &src) == -1 &&
                  clip_listener_start(&lst, 1, "",
                      fake_clip_poll, fake_clip_render,
                      &src) == -1 &&
                  clip_listener_start(&lst, 1, "mi\nkal",
                      fake_clip_poll, fake_clip_render,
                      &src) == -1 &&
                  clip_listener_start(&lst, 1, "mikal",
                      NULL, fake_clip_render, &src) == -1 &&
                  clip_listener_start(&lst, 1, "mikal",
                      fake_clip_poll, NULL, &src) == -1 &&
                  !lst.running &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.generation == 5 &&
                  snap.format_count == 0 &&
                  snap.established == 0,
                  "clip listener start refusals fail closed "
                  "state unchanged");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_STOPPED &&
                  src.poll_calls == 0 && o.established == 0,
                  "clip listener poll stopped source untouched");
            CHECK(clip_listener_start(&lst, 1, "mikal",
                      fake_clip_poll, fake_clip_render,
                      &src) == 0 && lst.running,
                  "clip listener start arm same owner");
            CHECK(clip_listener_start(&lst, 1, "mikal",
                      fake_clip_poll, fake_clip_render,
                      &src) == -1 && lst.running,
                  "clip listener start while running refused");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_IDLE &&
                  o.generation == 5 && o.established == 0,
                  "clip listener idle poll generation=5");
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 100,
                           "cf-unicodetext,cf-hdrop");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_ADVERTISED &&
                  o.generation == 6 && o.established == 0 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 2 && !snap.pending,
                  "clip listener change advertises generation=6");
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 100,
                           "png");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_DUPLICATE &&
                  o.generation == 6 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 2,
                  "clip listener duplicate seq skipped unchanged");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-unicodetext\ngeneration=6\n",
                       1, 6, 2,
                       "clipboard verb=request ticket=4 "
                       "format=cf-unicodetext generation=6\n",
                       "clip listener host request ticket=4");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_SUPPLIED &&
                  o.ticket == 4 && o.bytes == 12 &&
                  o.generation == 6 && o.established == 0 &&
                  seat_clipboard_query(&snap) == 0 &&
                  !snap.pending && snap.rendered_count == 1 &&
                  strcmp(snap.rendered[0].format,
                         "cf-unicodetext") == 0 &&
                  snap.rendered[0].generation == 6 &&
                  snap.rendered[0].bytes == 12 &&
                  snap.established == 0,
                  "clip listener supply lands query returns "
                  "rendered bytes=12");
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 101,
                           "cf-foo");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED &&
                  o.generation == 6 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 2 &&
                  snap.rendered_count == 1,
                  "clip listener unknown format refused "
                  "unchanged");
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 102,
                           "png\nverb=clear");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED &&
                  o.generation == 6 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 2 &&
                  snap.rendered_count == 1,
                  "clip listener malformed notification "
                  "refused un-sent unchanged");
            src.poll_error = 1;
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED &&
                  o.generation == 6,
                  "clip listener source error refused unchanged");
            fake_clip_push(&src, 99, 103, "png");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED &&
                  o.generation == 6 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 2,
                  "clip listener bad kind refused unchanged");
            fake_clip_push(&src, CLIP_CHANGE_CLEARED, 104,
                           NULL);
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_CLEARED &&
                  o.generation == 7 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 0 &&
                  snap.rendered_count == 0,
                  "clip listener cleared generation=7");
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 105,
                           "cf-text");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_ADVERTISED &&
                  o.generation == 8,
                  "clip listener re-advertise generation=8");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-text\ngeneration=8\n",
                       1, 8, 1,
                       "clipboard verb=request ticket=5 "
                       "format=cf-text generation=8\n",
                       "clip listener host request ticket=5");
            src.render_mode = 1; /* oversize render */
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED && o.ticket == 5 &&
                  seat_clipboard_query(&snap) == 0 &&
                  !snap.pending && snap.rendered_count == 0 &&
                  snap.generation == 8,
                  "clip listener oversize render refused "
                  "ticket consumed unchanged");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-text\ngeneration=8\n",
                       1, 8, 1,
                       "clipboard verb=request ticket=6 "
                       "format=cf-text generation=8\n",
                       "clip listener re-request ticket=6");
            src.render_mode = 2; /* empty render */
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED && o.ticket == 6 &&
                  seat_clipboard_query(&snap) == 0 &&
                  !snap.pending && snap.rendered_count == 0,
                  "clip listener empty render refused "
                  "ticket consumed unchanged");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-text\ngeneration=8\n",
                       1, 8, 1,
                       "clipboard verb=request ticket=7 "
                       "format=cf-text generation=8\n",
                       "clip listener re-request ticket=7");
            src.render_mode = 3; /* render error */
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_REFUSED && o.ticket == 7 &&
                  seat_clipboard_query(&snap) == 0 &&
                  !snap.pending && snap.rendered_count == 0,
                  "clip listener render error refused "
                  "ticket consumed unchanged");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-text\ngeneration=8\n",
                       1, 8, 1,
                       "clipboard verb=request ticket=8 "
                       "format=cf-text generation=8\n",
                       "clip listener re-request ticket=8");
            src.render_mode = 0;
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_SUPPLIED &&
                  o.ticket == 8 && o.bytes == 3 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.rendered_count == 1 &&
                  strcmp(snap.rendered[0].format,
                         "cf-text") == 0 &&
                  snap.rendered[0].bytes == 3,
                  "clip listener supply after refusals lands "
                  "bytes=3");
            clip_listener_stop(&lst);
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 106,
                           "png");
            polls_before = src.poll_calls;
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_STOPPED &&
                  src.poll_calls == polls_before &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.generation == 8 &&
                  snap.format_count == 1 &&
                  snap.rendered_count == 1,
                  "clip listener stop consumes nothing "
                  "state intact");
            CHECK(clip_listener_start(&lst, 1, "mikal",
                      fake_clip_poll, fake_clip_render,
                      &src) == 0 &&
                  clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_ADVERTISED &&
                  o.generation == 9 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 1 &&
                  snap.rendered_count == 0,
                  "clip listener restart delivers queued "
                  "change generation=9");
            fake_clip_push(&src, CLIP_CHANGE_CHANGED, 106,
                           "cf-text");
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_DUPLICATE &&
                  o.generation == 9,
                  "clip listener dedupe survives restart");
            clip_listener_stop(&lst);
            CHECK(clip_listener_start(&lst, 2, "mikal",
                      fake_clip_poll, fake_clip_render,
                      &src) == -1 && !lst.running &&
                  clip_listener_start(&lst, 1, "other",
                      fake_clip_poll, fake_clip_render,
                      &src) == -1 && !lst.running &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.generation == 9 &&
                  snap.format_count == 1,
                  "clip listener different owner start refused "
                  "unchanged");
            CHECK(clip_listener_start(&lst, 1, "mikal",
                      fake_clip_poll, fake_clip_render,
                      &src) == 0,
                  "clip listener restart same owner again");
            fake_clip_push(&src, CLIP_CHANGE_CLEARED, 107,
                           NULL);
            CHECK(clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_CLEARED &&
                  o.generation == 10 &&
                  clip_listener_poll(&lst, &o) ==
                      CLIP_LISTENER_IDLE &&
                  o.generation == 10 && o.established == 0 &&
                  seat_clipboard_query(NULL) == -1 &&
                  clip_listener_poll(NULL, &o) == -1,
                  "clip listener final clear idle "
                  "established=false");
            clip_listener_stop(&lst);
        }
        /* Real guest clipboard change source core
         * (clip_source.c) over fake Windows ops, then
         * wired through the listener into the svc85 state
         * above (armed session=1 user=mikal, generation=
         * 10, cleared, tickets 1-8 issued). Sequence +
         * dirty coalescing, fail-closed examine/render,
         * UTF-16->UTF-8 exactness, restart dedupe.
         * established=false throughout. */
        {
            struct fake_clip_ops ops;
            struct clip_source src2;
            struct clip_change_event ev;
            struct clip_listener lst2;
            struct clip_listener_outcome o;
            struct seat_clipboard_snapshot snap;
            uint8_t out[128];
            size_t out_len = 0;
            static const uint16_t hi16[] = { 'h', 'i', 0 };
            static const uint16_t mix16[] = {
                'a', 0x00e9, 0x20ac, 0xd83d, 0xde00, 0,
                'b', 0xd800, 'c', 0xdc00, 0 };
            static const uint8_t mix8[] = {
                'a', 0xc3, 0xa9, 0xe2, 0x82, 0xac,
                0xf0, 0x9f, 0x98, 0x80, 0x00, 'b',
                0xef, 0xbf, 0xbd, 'c', 0xef, 0xbf, 0xbd };
            memset(&ops, 0, sizeof(ops));
            ops.seq = 500;
            fake_ops_set_text(&ops, hi16, 3);
            clip_source_init(&src2, &fake_clip_ops_vt, &ops);
            CHECK(clip_source_poll(&src2, &ev) == -1 &&
                  clip_source_render(&src2, "cf-unicodetext",
                      out, sizeof(out), &out_len) ==
                      STATUS_UNSUCCESSFUL,
                  "clip source poll/render before start "
                  "fail closed");
            ops.start_fails = 1;
            CHECK(clip_source_start(&src2) == -1 &&
                  !src2.started && !ops.started,
                  "clip source ops start failure fail closed");
            ops.start_fails = 0;
            CHECK(clip_source_start(&src2) == 0 &&
                  clip_source_start(&src2) == -1,
                  "clip source start once restart refused");
            CHECK(clip_source_poll(&src2, &ev) == 1 &&
                  ev.kind == CLIP_CHANGE_CHANGED &&
                  ev.seq == 500 &&
                  strcmp(ev.formats_csv,
                         "cf-unicodetext") == 0 &&
                  clip_source_poll(&src2, &ev) == 0,
                  "clip source first poll emits current text "
                  "once seq=500");
            ops.dirty = 1;
            CHECK(clip_source_poll(&src2, &ev) == 0 &&
                  clip_source_poll(&src2, &ev) == 0,
                  "clip source dirty same seq no retrigger");
            ops.seq = 501;
            ops.dirty = 1;
            CHECK(clip_source_poll(&src2, &ev) == 1 &&
                  ev.seq == 501 &&
                  clip_source_poll(&src2, &ev) == 0,
                  "clip source dirty+seq change coalesce "
                  "one event seq=501");
            ops.seq = 502; /* no dirty: sequence fallback */
            CHECK(clip_source_poll(&src2, &ev) == 1 &&
                  ev.seq == 502,
                  "clip source sequence poll fallback "
                  "seq=502");
            ops.seq = 503;
            ops.dirty = 1;
            ops.examine_fails = 1;
            CHECK(clip_source_poll(&src2, &ev) == -1 &&
                  clip_source_poll(&src2, &ev) == 1 &&
                  ev.seq == 503,
                  "clip source OpenClipboard fail closed "
                  "seq not consumed retry emits");
            ops.seq = 0; /* no WINSTA_ACCESSCLIPBOARD */
            CHECK(clip_source_poll(&src2, &ev) == -1,
                  "clip source sequence zero fail closed");
            ops.seq = 504;
            ops.has_text = 0; /* image/files only */
            CHECK(clip_source_poll(&src2, &ev) == 1 &&
                  ev.kind == CLIP_CHANGE_CLEARED &&
                  ev.seq == 504,
                  "clip source non-text after text cleared "
                  "once");
            ops.seq = 505;
            CHECK(clip_source_poll(&src2, &ev) == 0,
                  "clip source repeat non-text suppressed "
                  "no churn");
            CHECK(clip_source_render(&src2, "cf-unicodetext",
                      out, sizeof(out), &out_len) ==
                      STATUS_OBJECT_NAME_NOT_FOUND &&
                  out_len == 0 &&
                  clip_source_render(&src2, "cf-hdrop",
                      out, sizeof(out), &out_len) ==
                      STATUS_OBJECT_NAME_NOT_FOUND,
                  "clip source non-text render no supply "
                  "hdrop absent");
            fake_ops_set_text(&ops, mix16,
                              sizeof(mix16) / sizeof(mix16[0]));
            ops.seq = 506;
            CHECK(clip_source_poll(&src2, &ev) == 1 &&
                  clip_source_render(&src2, "cf-unicodetext",
                      out, sizeof(out), &out_len) ==
                      STATUS_OK &&
                  out_len == sizeof(mix8) &&
                  memcmp(out, mix8, sizeof(mix8)) == 0,
                  "clip source utf16 surrogate embedded NUL "
                  "terminator exact utf8");
            memset(out, 0xaa, sizeof(out));
            CHECK(clip_utf16_to_utf8(mix16,
                      sizeof(mix16) / sizeof(mix16[0]),
                      out, sizeof(mix8) - 1, &out_len) ==
                      STATUS_BUFFER_TOO_SMALL &&
                  out_len == 0 && out[0] == 0 &&
                  out[sizeof(mix8) - 2] == 0,
                  "clip source utf8 oversize refused whole "
                  "wiped");
            ops.big_units = SEAT_MAX_FRAME / 2 + 1;
            CHECK(clip_source_render(&src2, "cf-unicodetext",
                      out, sizeof(out), &out_len) ==
                      STATUS_BUFFER_TOO_SMALL && out_len == 0,
                  "clip source oversize text refused whole");
            ops.big_units = 0;
            ops.seq = 507; /* moved since advertisement */
            CHECK(clip_source_render(&src2, "cf-unicodetext",
                      out, sizeof(out), &out_len) ==
                      STATUS_UNSUCCESSFUL && out_len == 0 &&
                  clip_source_poll(&src2, &ev) == 1 &&
                  ev.seq == 507,
                  "clip source stale generation render "
                  "refused next poll advertises");
            ops.read_mode = 2; /* OpenClipboard failure */
            CHECK(clip_source_render(&src2, "cf-unicodetext",
                      out, sizeof(out), &out_len) ==
                      STATUS_UNSUCCESSFUL && out_len == 0,
                  "clip source render open failure no supply");
            ops.read_mode = 0;
            clip_source_note_own_change(&src2, 508);
            ops.seq = 508;
            ops.dirty = 1;
            CHECK(clip_source_poll(&src2, &ev) == 0,
                  "clip source own-change echo suppressed");
            clip_source_stop(&src2);
            CHECK(!ops.started &&
                  clip_source_poll(&src2, &ev) == -1 &&
                  clip_source_start(&src2) == 0 &&
                  clip_source_poll(&src2, &ev) == 0,
                  "clip source restart same seq dedupe "
                  "survives");
            ops.seq = 509; /* changed while running again */
            clip_source_stop(&src2);
            ops.seq = 510; /* and while stopped */
            CHECK(clip_source_start(&src2) == 0 &&
                  clip_source_poll(&src2, &ev) == 1 &&
                  ev.seq == 510 &&
                  clip_source_poll(&src2, &ev) == 0,
                  "clip source change while stopped emits "
                  "once after restart");
            /* Through the listener into svc85: generation
             * 10 cleared above; seq=511 text advertises
             * generation=11, host ticket=9 supplies the
             * UTF-8 bytes, seq=512 advertise 12, render
             * open failure empty-supplies ticket=10,
             * seq=513 non-text clears generation=13. */
            clip_listener_init(&lst2);
            CHECK(clip_listener_start(&lst2, 1, "mikal",
                      clip_source_poll, clip_source_render,
                      &src2) == 0 &&
                  clip_listener_poll(&lst2, &o) ==
                      CLIP_LISTENER_IDLE &&
                  o.generation == 10 && o.established == 0,
                  "clip source listener idle deduped "
                  "generation=10");
            ops.seq = 511;
            ops.dirty = 1;
            fake_ops_set_text(&ops, hi16, 3);
            CHECK(clip_listener_poll(&lst2, &o) ==
                      CLIP_LISTENER_ADVERTISED &&
                  o.generation == 11 && o.established == 0 &&
                  seat_clipboard_query(&snap) == 0 &&
                  snap.format_count == 1 &&
                  snap.established == 0,
                  "clip source listener advertises "
                  "generation=11");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-unicodetext\ngeneration=11\n",
                       1, 11, 1,
                       "clipboard verb=request ticket=9 "
                       "format=cf-unicodetext generation=11\n",
                       "clip source host request ticket=9");
            CHECK(clip_listener_poll(&lst2, &o) ==
                      CLIP_LISTENER_SUPPLIED &&
                  o.ticket == 9 && o.bytes == 2 &&
                  seat_clipboard_query(&snap) == 0 &&
                  !snap.pending && snap.rendered_count == 1 &&
                  snap.rendered[0].bytes == 2 &&
                  snap.established == 0,
                  "clip source listener supplies utf8 "
                  "bytes=2");
            ops.seq = 512;
            CHECK(clip_listener_poll(&lst2, &o) ==
                      CLIP_LISTENER_ADVERTISED &&
                  o.generation == 12,
                  "clip source listener re-advertise "
                  "generation=12");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=cf-unicodetext\ngeneration=12\n",
                       1, 12, 1,
                       "clipboard verb=request ticket=10 "
                       "format=cf-unicodetext generation=12\n",
                       "clip source host request ticket=10");
            ops.read_mode = 2;
            CHECK(clip_listener_poll(&lst2, &o) ==
                      CLIP_LISTENER_REFUSED &&
                  o.ticket == 10 &&
                  seat_clipboard_query(&snap) == 0 &&
                  !snap.pending && snap.rendered_count == 0 &&
                  snap.generation == 12 &&
                  snap.established == 0,
                  "clip source render failure empty supply "
                  "ticket consumed unchanged");
            ops.read_mode = 0;
            ops.seq = 513;
            ops.has_text = 0;
            CHECK(clip_listener_poll(&lst2, &o) ==
                      CLIP_LISTENER_CLEARED &&
                  o.generation == 13 && o.established == 0,
                  "clip source listener clear generation=13 "
                  "established=false");
            /* CF_HDROP through source + listener + svc85:
             * seq=514 files only advertises cf-hdrop
             * generation=14, host ticket=11 supplies the
             * canonical seat list, bad relative supply on
             * ticket=12 refuses bad-file-list consumed,
             * seq=515 text+files advertises both
             * generation=15, seq=516 neither clears 16. */
            {
                const char *paths[2] = {
                    "C:\\Users\\mikal\\a b.txt", "D:\\b.png" };
                static const char want[] =
                    "C:\\Users\\mikal\\a b.txt\nD:\\b.png\n";
                uint8_t block[512];
                size_t block_len = 0;
                ops.seq = 514;
                ops.has_text = 0;
                fake_ops_set_hdrop(&ops, paths, 2);
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_ADVERTISED &&
                      o.generation == 14 &&
                      seat_clipboard_query(&snap) == 0 &&
                      snap.format_count == 1 &&
                      clip_source_render(&src2, "cf-hdrop",
                          out, sizeof(out), &out_len) ==
                          STATUS_OK &&
                      out_len == sizeof(want) - 1 &&
                      memcmp(out, want, out_len) == 0,
                      "clip source hdrop advertise render "
                      "canonical seat list exact");
                CLIP_CHECK("verb=request\nsession=1\n"
                           "user=mikal\nformat=cf-hdrop\n"
                           "generation=14\n",
                           1, 14, 1,
                           "clipboard verb=request "
                           "ticket=11 format=cf-hdrop "
                           "generation=14\n",
                           "clip source host request hdrop "
                           "ticket=11");
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_SUPPLIED &&
                      o.ticket == 11 &&
                      o.bytes == sizeof(want) - 1 &&
                      seat_clipboard_query(&snap) == 0 &&
                      !snap.pending &&
                      snap.rendered_count == 1 &&
                      strcmp(snap.rendered[0].format,
                             "cf-hdrop") == 0 &&
                      snap.established == 0,
                      "clip source listener supplies hdrop "
                      "canonical bytes");
                CLIP_CHECK("verb=request\nsession=1\n"
                           "user=mikal\nformat=cf-hdrop\n"
                           "generation=14\n",
                           1, 14, 1,
                           "ticket=12 format=cf-hdrop",
                           "clipboard 85 request hdrop "
                           "ticket=12");
                CLIP_CHECK("verb=supply\nsession=1\n"
                           "user=mikal\nticket=12\n"
                           "data-hex="
                           "72656c61746976652e7478740a\n",
                           0, 14, 1,
                           "clipboard refusal: bad CF_HDROP "
                           "file-list payload refused whole",
                           "clipboard 85 relative file list "
                           "refused bad-file-list");
                CHECK(seat_clipboard_query(&snap) == 0 &&
                      !snap.pending,
                      "clipboard 85 bad file list ticket "
                      "consumed");
                /* Parser/builder direct: round-trip exact,
                 * ANSI/truncated/relative/lone-surrogate
                 * refuse whole, POSIX builder refuses. */
                CHECK(clip_file_list_to_dropfiles(
                          (const uint8_t *)want,
                          sizeof(want) - 1, block,
                          sizeof(block), &block_len) ==
                          STATUS_OK &&
                      block_len == ops.drop_len &&
                      memcmp(block, ops.drop, block_len) == 0 &&
                      clip_dropfiles_to_file_list(
                          block, block_len, out,
                          sizeof(out), &out_len) ==
                          STATUS_OK &&
                      out_len == sizeof(want) - 1 &&
                      memcmp(out, want, out_len) == 0,
                      "clip dropfiles builder parser "
                      "round-trip exact");
                block[16] = 0; /* fWide=0 ANSI */
                CHECK(clip_dropfiles_to_file_list(
                          block, block_len, out,
                          sizeof(out), &out_len) ==
                          STATUS_NOT_IMPLEMENTED &&
                      out_len == 0,
                      "clip dropfiles ANSI refused no "
                      "codepage guessed");
                block[16] = 1;
                CHECK(clip_dropfiles_to_file_list(
                          block, block_len - 2, out,
                          sizeof(out), &out_len) ==
                          STATUS_INVALID_PARAMETER &&
                      clip_file_list_to_dropfiles(
                          (const uint8_t *)"/home/mikal/a\n",
                          14, block, sizeof(block),
                          &block_len) ==
                          STATUS_NOT_IMPLEMENTED &&
                      clip_file_list_to_dropfiles(
                          (const uint8_t *)"relative.txt\n",
                          13, block, sizeof(block),
                          &block_len) ==
                          STATUS_INVALID_PARAMETER,
                      "clip dropfiles truncated POSIX "
                      "relative refused whole");
                {
                    const char *rel[1] = { "relative.txt" };
                    fake_ops_set_hdrop(&ops, rel, 1);
                    CHECK(clip_dropfiles_to_file_list(
                              ops.drop, ops.drop_len, out,
                              sizeof(out), &out_len) ==
                              STATUS_INVALID_PARAMETER &&
                          out_len == 0,
                          "clip dropfiles relative path "
                          "refused whole");
                    fake_ops_set_hdrop(&ops, paths, 2);
                }
                ops.seq = 515;
                fake_ops_set_text(&ops, hi16, 3);
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_ADVERTISED &&
                      o.generation == 15 &&
                      seat_clipboard_query(&snap) == 0 &&
                      snap.format_count == 2,
                      "clip source text+hdrop advertise "
                      "both generation=15");
                ops.seq = 516;
                ops.has_text = 0;
                ops.has_hdrop = 0;
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_CLEARED &&
                      o.generation == 16 &&
                      o.established == 0,
                      "clip source hdrop clear "
                      "generation=16 established=false");
            }
            /* Shared-root mapping + host->guest write:
             * generation=16 cleared, seq=516, session=1.
             * Host copy under the root writes text+DROPFILES
             * once; guest supply never echoes back; failure
             * paths exact. established=false throughout. */
            {
                struct clip_shared_root root;
                uint8_t mout[256];
                size_t mlen = 0;
                CHECK(clip_shared_root_init(
                          &root, "Z:\\share", "/srv/share") == 0 &&
                      clip_guest_to_host(
                          &root,
                          (const uint8_t *)"z:\\SHARE\\a b.txt",
                          16, mout, sizeof(mout), &mlen) ==
                          STATUS_OK &&
                      mlen == 18 &&
                      memcmp(mout, "/srv/share/a b.txt", 18) == 0 &&
                      clip_host_to_guest(
                          &root,
                          (const uint8_t *)"/srv/share/a b.txt",
                          18, mout, sizeof(mout), &mlen) ==
                          STATUS_OK &&
                      mlen == 16 &&
                      memcmp(mout, "Z:\\share\\a b.txt", 16) == 0,
                      "clip shared root drive both directions");
                CHECK(clip_guest_to_host(
                          &root,
                          (const uint8_t *)"C:\\share\\a.txt",
                          14, mout, sizeof(mout), &mlen) ==
                          STATUS_OBJECT_NAME_NOT_FOUND &&
                      clip_host_to_guest(
                          &root,
                          (const uint8_t *)"/home/mikal/a.txt",
                          17, mout, sizeof(mout), &mlen) ==
                          STATUS_OBJECT_NAME_NOT_FOUND &&
                      clip_guest_to_host(
                          &root,
                          (const uint8_t *)"Z:\\share\\..\\x",
                          13, mout, sizeof(mout), &mlen) ==
                          STATUS_INVALID_PARAMETER &&
                      clip_host_to_guest(
                          &root,
                          (const uint8_t *)"/srv/share/a\\b",
                          14, mout, sizeof(mout), &mlen) ==
                          STATUS_INVALID_PARAMETER &&
                      clip_shared_root_init(
                          &root, "share", "/srv/share") == -1 &&
                      !root.configured,
                      "clip shared root outside ambiguous bad "
                      "config refused exact");
                CHECK(clip_shared_root_init(
                          &root, "\\\\fileserver\\team",
                          "/mnt/team") == 0 &&
                      clip_guest_to_host(
                          &root,
                          (const uint8_t *)
                              "\\\\FILESERVER\\TEAM\\x.txt",
                          23, mout, sizeof(mout), &mlen) ==
                          STATUS_OK &&
                      mlen == 15 &&
                      memcmp(mout, "/mnt/team/x.txt", 15) == 0,
                      "clip shared root UNC guest to host");
                CHECK(clip_source_set_shared_root(
                          &src2, "Z:\\share", "/srv/share") == 0 &&
                      clip_listener_set_writer(
                          &lst2, clip_source_write, &src2) == 0,
                      "clip shared root + writer installed");
                /* Host advertise + host-supply both formats
                 * (no ticket: a ticket would be answered by
                 * the guest listener rendering the guest
                 * clipboard). Stale host-supply refused. */
                CLIP_CHECK("verb=advertise\nsession=1\n"
                           "user=mikal\n"
                           "formats=cf-unicodetext,cf-hdrop\n",
                           1, 17, 2, "generation=17",
                           "clipboard 85 host advertise "
                           "generation=17");
                CLIP_CHECK("verb=host-supply\nsession=1\n"
                           "user=mikal\n"
                           "format=cf-unicodetext\n"
                           "generation=16\n"
                           "data-hex=68006f00730074000000\n",
                           0, 17, 2,
                           "clipboard refusal: stale generation",
                           "clipboard 85 host-supply stale "
                           "refused");
                CLIP_CHECK("verb=host-supply\nsession=1\n"
                           "user=mikal\n"
                           "format=cf-unicodetext\n"
                           "generation=17\n"
                           "data-hex=68006f00730074000000\n",
                           1, 17, 2, "verb=host-supply",
                           "clipboard 85 host-supply text");
                CLIP_CHECK("verb=host-supply\nsession=1\n"
                           "user=mikal\nformat=cf-hdrop\n"
                           "generation=17\n"
                           "data-hex="
                           "2f7372762f73686172652f6120622e"
                           "7478740a\n",
                           1, 17, 2, "verb=host-supply",
                           "clipboard 85 host-supply hdrop "
                           "posix under root");
                /* Poll writes both once: DROPFILES carries
                 * the guest drive form. */
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_WRITTEN &&
                      o.generation == 17 &&
                      o.established == 0 &&
                      ops.write_calls == 1 &&
                      ops.write_count == 2 &&
                      ops.write_formats[0] == 13 &&
                      ops.write_formats[1] == 15 &&
                      clip_dropfiles_to_file_list(
                          ops.write_drop, ops.write_drop_len,
                          out, sizeof(out), &out_len) ==
                          STATUS_OK &&
                      out_len == 17 &&
                      memcmp(out, "Z:\\share\\a b.txt\n",
                             17) == 0,
                      "clip host write text+dropfiles guest "
                      "form once");
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_IDLE &&
                      ops.write_calls == 1,
                      "clip host write echo deduped idle");
                /* Guest copy: advertise + listener supply,
                 * never written back. */
                ops.seq = 518;
                fake_ops_set_text(&ops, hi16, 3);
                ops.has_hdrop = 0;
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_ADVERTISED &&
                      o.generation == 18,
                      "clip guest copy advertise "
                      "generation=18");
                CLIP_CHECK("verb=request\nsession=1\n"
                           "user=mikal\n"
                           "format=cf-unicodetext\n"
                           "generation=18\n",
                           1, 18, 1, "ticket=13",
                           "clipboard 85 request guest text "
                           "ticket=13");
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_SUPPLIED &&
                      clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_IDLE &&
                      ops.write_calls == 1,
                      "clip guest supply never written back");
                /* Direct write refusals: outside root,
                 * ambiguous, case collision, bad text,
                 * unseen guest sequence. Nothing written. */
                {
                    static const uint8_t outside[] =
                        "/home/mikal/a.txt\n";
                    static const uint8_t collide[] =
                        "/srv/share/A.txt\n"
                        "/srv/share/a.txt\n";
                    static const uint8_t badtext[] = {
                        'a', 0, 0, 0, 0, 0 };
                    struct clip_write_entry e;
                    e.token = "cf-hdrop";
                    e.bytes = outside;
                    e.len = sizeof(outside) - 1;
                    CHECK(clip_source_write(&src2, &e, 1) ==
                              STATUS_OBJECT_NAME_NOT_FOUND &&
                          ops.write_calls == 1,
                          "clip write outside root refused "
                          "whole");
                    e.bytes = collide;
                    e.len = sizeof(collide) - 1;
                    CHECK(clip_source_write(&src2, &e, 1) ==
                              STATUS_INVALID_PARAMETER &&
                          ops.write_calls == 1,
                          "clip write case collision refused "
                          "whole");
                    e.token = "cf-unicodetext";
                    e.bytes = badtext;
                    e.len = sizeof(badtext);
                    CHECK(clip_source_write(&src2, &e, 1) ==
                              STATUS_INVALID_PARAMETER &&
                          ops.write_calls == 1,
                          "clip write interior NUL text "
                          "refused whole");
                    e.token = "cf-text";
                    e.bytes = (const uint8_t *)"ok\0";
                    e.len = 3;
                    ops.seq = 519; /* unseen guest change */
                    CHECK(clip_source_write(&src2, &e, 1) ==
                              STATUS_UNSUCCESSFUL &&
                          ops.write_calls == 1,
                          "clip write unseen guest seq never "
                          "clobbered");
                    ops.seq = 518;
                    ops.write_mode = 1; /* refused, unchanged */
                    CHECK(clip_source_write(&src2, &e, 1) ==
                              STATUS_UNSUCCESSFUL &&
                          ops.write_calls == 2 && ops.seq == 518,
                          "clip write ops refused exact "
                          "unchanged");
                    ops.write_mode = 2; /* emptied, set failed */
                    CHECK(clip_source_write(&src2, &e, 1) ==
                              STATUS_UNSUCCESSFUL &&
                          ops.write_calls == 3 && ops.seq == 519,
                          "clip write cleared failure exact");
                    ops.write_mode = 0;
                }
                /* Cleared guest clipboard advertises clear
                 * on next poll; seat truth stays honest. */
                CHECK(clip_listener_poll(&lst2, &o) ==
                          CLIP_LISTENER_CLEARED &&
                      o.generation == 19 &&
                      o.established == 0,
                      "clip cleared write poll clear "
                      "generation=19 established=false");
            }
            clip_listener_stop(&lst2);
            clip_source_stop(&src2);
        }
        /* Virtual-file FileContents streaming (svc85):
         * guest source advertises descriptor+contents
         * formats only, descriptor delayed-renders at
         * paste time, chunks stream per index through the
         * listener, finish exact; mismatch/truncation
         * abort whole. State here: generation=19 cleared,
         * armed session=1 user=mikal. */
        {
            struct fake_clip_ops vops;
            struct clip_source vsrc;
            struct clip_listener vlst;
            struct clip_listener_outcome o;
            struct seat_clipboard_snapshot snap;
            char frame_txt[8192];
            char hex[2 * (4 + 592) + 1];
            size_t i;
            memset(&vops, 0, sizeof(vops));
            vops.seq = 700;
            fake_ops_set_virtual(&vops, "streamed.bin", 20000);
            clip_source_init(&vsrc, &fake_clip_ops_vt, &vops);
            clip_listener_init(&vlst);
            CHECK(clip_source_start(&vsrc) == 0 &&
                  clip_listener_start(&vlst, 1, "mikal",
                      clip_source_poll, clip_source_render,
                      &vsrc) == 0 &&
                  clip_listener_set_stream(&vlst,
                      clip_source_stream_chunk, &vsrc) == 0,
                  "clip virtual source+listener start");
            CHECK(clip_listener_poll(&vlst, &o) ==
                      CLIP_LISTENER_ADVERTISED &&
                  o.generation == 20 && o.established == 0,
                  "clip virtual advertise formats only gen=20");
            CLIP_CHECK("verb=stream-begin\nsession=1\n"
                       "user=mikal\ngeneration=20\nindex=0\n"
                       "total=20000\n",
                       0, 20, 2,
                       "no FileGroupDescriptorW recorded",
                       "clipboard 85 stream before descriptor refused");
            CLIP_CHECK("verb=request\nsession=1\nuser=mikal\n"
                       "format=filecontents\ngeneration=20\n",
                       0, 20, 2,
                       "FileContents is per-index",
                       "clipboard 85 filecontents plain request refused");
            n = 0;
            n += ARM_FRAME(SVC_CLIPBOARD, 1,
                "verb=request\nsession=1\nuser=mikal\n"
                "format=filegroupdescriptorw\ngeneration=20\n");
            SERVE();
            CHECK(rc == 0 && resp_u32(&m, 1) == 1 &&
                  OUT_HAS("format=filegroupdescriptorw"),
                  "clipboard 85 descriptor request ticket");
            CHECK(clip_listener_poll(&vlst, &o) ==
                      CLIP_LISTENER_SUPPLIED &&
                  o.bytes == 4 + 592,
                  "clip descriptor supplied at paste time");
            CLIP_CHECK("verb=stream-begin\nsession=1\n"
                       "user=mikal\ngeneration=20\nindex=1\n"
                       "total=0\n",
                       0, 20, 2, "index out of range",
                       "clipboard 85 stream index refused");
            CLIP_CHECK("verb=stream-begin\nsession=1\n"
                       "user=mikal\ngeneration=20\nindex=0\n"
                       "total=19999\n",
                       0, 20, 2, "does not match the descriptor",
                       "clipboard 85 stream total mismatch refused");
            n = 0;
            n += ARM_FRAME(SVC_CLIPBOARD, 1,
                "verb=stream-begin\nsession=1\nuser=mikal\n"
                "generation=20\nindex=0\ntotal=20000\n");
            SERVE();
            CHECK(rc == 0 && resp_u32(&m, 1) == 1 &&
                  OUT_HAS("verb=stream-begin ticket="),
                  "clipboard 85 stream-begin accepted");
            CHECK(clip_listener_poll(&vlst, &o) ==
                      CLIP_LISTENER_STREAMED &&
                  o.bytes == 20000 && o.established == 0,
                  "clip virtual stream chunked finish exact");
            CHECK(seat_clipboard_query(&snap) == 0 &&
                  !snap.stream_active &&
                  snap.generation == 20,
                  "clip stream snapshot inactive after finish");
            /* Mismatch + truncation abort whole, direct
             * wire legs at generation 21 via host-supply
             * descriptor (same bytes, hex built here). */
            for (i = 0; i < vops.descriptor_len; i++)
                sprintf(hex + i * 2, "%02x",
                        vops.descriptor[i]);
            CLIP_CHECK("verb=advertise\nsession=1\n"
                       "user=mikal\nformats="
                       "filegroupdescriptorw,filecontents\n",
                       1, 21, 2, "verb=advertise generation=21",
                       "clipboard 85 virtual re-advertise gen=21");
            snprintf(frame_txt, sizeof(frame_txt),
                "verb=host-supply\nsession=1\nuser=mikal\n"
                "format=filegroupdescriptorw\n"
                "generation=21\ndata-hex=%s\n", hex);
            CLIP_CHECK(frame_txt, 1, 21, 2,
                       "verb=host-supply "
                       "format=filegroupdescriptorw",
                       "clipboard 85 descriptor host-supply");
            n = 0;
            n += ARM_FRAME(SVC_CLIPBOARD, 1,
                "verb=stream-begin\nsession=1\nuser=mikal\n"
                "generation=21\nindex=0\ntotal=20000\n");
            SERVE();
            CHECK(rc == 0 && resp_u32(&m, 1) == 1,
                  "clipboard 85 stream-begin gen=21");
            /* Ticket ids: descriptor request + two begins
             * moved the counter; read it from the snapshot
             * instead of guessing. */
            seat_clipboard_query(&snap);
            snprintf(frame_txt, sizeof(frame_txt),
                "verb=stream-chunk\nsession=1\nuser=mikal\n"
                "ticket=%llu\nseq=1\noffset=0\n"
                "data-hex=0102\n",
                (unsigned long long)snap.stream_ticket);
            CLIP_CHECK(frame_txt, 0, 21, 2,
                       "chunk sequence mismatch, stream aborted",
                       "clipboard 85 chunk seq mismatch aborts");
            seat_clipboard_query(&snap);
            CHECK(!snap.stream_active,
                  "clip stream inactive after mismatch abort");
            n = 0;
            n += ARM_FRAME(SVC_CLIPBOARD, 1,
                "verb=stream-begin\nsession=1\nuser=mikal\n"
                "generation=21\nindex=0\ntotal=20000\n");
            SERVE();
            seat_clipboard_query(&snap);
            snprintf(frame_txt, sizeof(frame_txt),
                "verb=stream-finish\nsession=1\nuser=mikal\n"
                "ticket=%llu\ntotal=20000\n",
                (unsigned long long)snap.stream_ticket);
            CLIP_CHECK(frame_txt, 0, 21, 2,
                       "truncated stream, stream aborted",
                       "clipboard 85 truncated finish aborts");
            /* Bad descriptor: traversal name refused. */
            fake_ops_set_virtual(&vops, "..\\evil.txt", 3);
            for (i = 0; i < vops.descriptor_len; i++)
                sprintf(hex + i * 2, "%02x",
                        vops.descriptor[i]);
            snprintf(frame_txt, sizeof(frame_txt),
                "verb=host-supply\nsession=1\nuser=mikal\n"
                "format=filegroupdescriptorw\n"
                "generation=21\ndata-hex=%s\n", hex);
            CLIP_CHECK(frame_txt, 0, 21, 2,
                       "bad FileGroupDescriptorW descriptor",
                       "clipboard 85 traversal descriptor refused");
            CHECK(clip_descriptor_validate(vops.descriptor,
                      vops.descriptor_len) != STATUS_OK,
                  "clip descriptor validate traversal refused");

            /* Host->guest virtual writer gen=22: host
             * descriptor, listener installs IDataObject
             * (fake op), host chunks queue, fake paste
             * pulls exact; would-block never fake EOF. */
            fake_ops_set_virtual(&vops, "host.bin", 5);
            for (i = 0; i < vops.descriptor_len; i++)
                sprintf(hex + i * 2, "%02x",
                        vops.descriptor[i]);
            CLIP_CHECK("verb=advertise\nsession=1\n"
                       "user=mikal\nformats="
                       "filegroupdescriptorw,filecontents\n",
                       1, 22, 2, "verb=advertise generation=22",
                       "clipboard 85 host virtual advertise");
            snprintf(frame_txt, sizeof(frame_txt),
                "verb=host-supply\nsession=1\nuser=mikal\n"
                "format=filegroupdescriptorw\n"
                "generation=22\ndata-hex=%s\n", hex);
            CLIP_CHECK(frame_txt, 1, 22, 2,
                       "verb=host-supply",
                       "clipboard 85 host virtual descriptor");
            CHECK(clip_listener_set_virtual_writer(
                      &vlst, clip_source_write_virtual,
                      &vsrc) == 0 &&
                  clip_listener_poll(&vlst, &o) ==
                      CLIP_LISTENER_WRITTEN &&
                  o.generation == 22 &&
                  o.established == 0 &&
                  vops.write_virtual_calls == 1 &&
                  vops.write_virtual_desc_len == 596,
                  "clip host virtual IDataObject written once");
            CLIP_CHECK("verb=host-stream-begin\nsession=1\n"
                       "user=mikal\ngeneration=22\n"
                       "index=0\ntotal=5\n",
                       1, 22, 2, "verb=host-stream-begin",
                       "clipboard 85 host-stream-begin");
            seat_clipboard_query(&snap);
            CHECK(snap.descriptor_host_origin &&
                  snap.host_stream_active &&
                  snap.host_stream_total == 5,
                  "clip host-stream snapshot active");
            {
                uint8_t buf[16];
                size_t blen = 0;
                int eof = 0;
                CHECK(vops.write_virtual_pull(
                          vops.write_virtual_pull_ctx, 0, 0,
                          buf, sizeof(buf), &blen, &eof) ==
                          (int32_t)0x00000102u && blen == 0 &&
                      !eof,
                      "clip host pull would-block not EOF");
                snprintf(frame_txt, sizeof(frame_txt),
                    "verb=host-stream-chunk\nsession=1\n"
                    "user=mikal\nticket=%llu\nseq=0\n"
                    "offset=0\ndata-hex=68656c6c6f\n",
                    (unsigned long long)
                        snap.host_stream_ticket);
                CLIP_CHECK(frame_txt, 1, 22, 2,
                           "verb=host-stream-chunk",
                           "clipboard 85 host-stream-chunk");
                CHECK(vops.write_virtual_pull(
                          vops.write_virtual_pull_ctx, 0, 0,
                          buf, 3, &blen, &eof) == STATUS_OK &&
                      blen == 3 && memcmp(buf, "hel", 3) == 0,
                      "clip host pull split read exact");
                snprintf(frame_txt, sizeof(frame_txt),
                    "verb=host-stream-finish\nsession=1\n"
                    "user=mikal\nticket=%llu\ntotal=5\n",
                    (unsigned long long)
                        snap.host_stream_ticket);
                CLIP_CHECK(frame_txt, 1, 22, 2,
                           "verb=host-stream-finish",
                           "clipboard 85 host-stream-finish");
                CHECK(vops.write_virtual_pull(
                          vops.write_virtual_pull_ctx, 0, 3,
                          buf, sizeof(buf), &blen, &eof) ==
                          STATUS_OK && blen == 2 &&
                      memcmp(buf, "lo", 2) == 0 && !eof &&
                      vops.write_virtual_pull(
                          vops.write_virtual_pull_ctx, 0, 5,
                          buf, sizeof(buf), &blen, &eof) ==
                          STATUS_OK && blen == 0 && eof,
                      "clip host pull drain then EOF exact");
            }
            seat_clipboard_query(&snap);
            CHECK(!snap.host_stream_active,
                  "clip host-stream inactive after EOF");
            CLIP_CHECK("verb=host-stream-pull\nsession=1\n"
                       "user=mikal\ngeneration=22\n"
                       "index=0\noffset=5\ntotal=16384\n",
                       0, 22, 2,
                       "no host virtual-file stream active",
                       "clipboard 85 host pull after complete "
                       "refused");
            clip_listener_stop(&vlst);
            clip_source_stop(&vsrc);
        }
        /* Service 86 shell-merge guest records on the same
         * guest state (own win/tray truth, independent of
         * svc82/85). Header: ver, accepted, wins, tray,
         * established=0, text_len. Render mirrors host
         * svc86 byte for byte; stub/recorded agent only,
         * no real ManagedShell agent or guest window. */
        #define SHELL_CHECK(txt, acc, wins, tray, needle, name) \
            do { n = 0; n += ARM_FRAME(SVC_SHELL, 1, txt); \
                SERVE(); \
                CHECK(rc == 0 && \
                      resp_service(&m) == SVC_SHELL && \
                      resp_status(&m) == STATUS_OK && \
                      resp_u32(&m, 0) == 1 && \
                      resp_u32(&m, 1) == (acc) && \
                      resp_u32(&m, 2) == (wins) && \
                      resp_u32(&m, 3) == (tray) && \
                      resp_u32(&m, 4) == 0 && \
                      m.out_len == 12 + 24 + resp_u32(&m, 5) && \
                      OUT_HAS(needle) && \
                      OUT_HAS("shell established=false " \
                          "(membrane records only; guest " \
                          "shell agent may originate " \
                          "records, no established guest " \
                          "session, no PC/VM)\n") && \
                      !OUT_HAS("established=true"), name); \
            } while (0)
        SHELL_CHECK("snapshot", 1, 0, 0,
                    "shell verb=snapshot\n"
                    "taskbar groups= tray=[] wins=0\n"
                    "pinned []\n"
                    "toasts []\n"
                    "jumps []\n"
                    "apps []\n"
                    "assocs []\n"
                    "focus-pending count=0 ids=[]\n"
                    "shell binding state=unarmed "
                    "established=false\n"
                    "shell wins=0 tray=0 refused=0 gen=0\n",
                    "shell 86 snapshot empty established=false");
        SHELL_CHECK("win|hwnd:1001|notepad|Untitled - Notepad|1|7",
                    1, 1, 0,
                    "shell verb=win\n"
                    "win-added hwnd:1001 group=notepad "
                    "rail_surface=7\n",
                    "shell 86 win recorded established=false");
        SHELL_CHECK("win|hwnd:1002|notepad|notes.txt - Notepad|0|8",
                    1, 2, 0, "win-added hwnd:1002",
                    "shell 86 second win grouped");
        SHELL_CHECK("win|hwnd:2001|explorer|Documents|0|9",
                    1, 3, 0, "win-added hwnd:2001",
                    "shell 86 explorer win recorded");
        SHELL_CHECK("tray-add|tray:simplewall|simplewall 3.8.7",
                    1, 3, 1, "tray-added tray:simplewall",
                    "shell 86 tray-add recorded");
        SHELL_CHECK("tray-add|tray:volume|Volume",
                    1, 3, 2, "tray-added tray:volume",
                    "shell 86 tray volume recorded");
        SHELL_CHECK("tray-update|tray:volume|Volume 40%",
                    1, 3, 2,
                    "tray-updated tray:volume tip=Volume 40%",
                    "shell 86 tray-update recorded");
        SHELL_CHECK("win|hwnd:1001|notepad|duplicate|0|10",
                    0, 3, 2,
                    "shell refusal: duplicate-window hwnd:1001\n",
                    "shell 86 duplicate window refused");
        SHELL_CHECK("tray-add|tray:volume|dup", 0, 3, 2,
                    "shell refusal: duplicate-tray tray:volume\n",
                    "shell 86 duplicate tray refused");
        SHELL_CHECK("tray-update|tray:ghost|nope", 0, 3, 2,
                    "shell refusal: stale-tray tray:ghost\n",
                    "shell 86 stale tray-update refused");
        SHELL_CHECK("bogus|record", 0, 3, 2,
                    "shell refusal: unknown-record bogus|record\n",
                    "shell 86 unknown record refused");
        SHELL_CHECK("win|hwnd:3001|bad|ZeroSurface|0|0", 0, 3, 2,
                    "shell refusal: rail-surface-zero\n",
                    "shell 86 zero surface refused");
        SHELL_CHECK("win|hwnd:3002|bad|BadSurface|0|+7", 0, 3, 2,
                    "shell refusal: bad-surface\n",
                    "shell 86 plus surface refused");
        SHELL_CHECK("win|hwnd:3003|bad|BadFocus|2|7", 0, 3, 2,
                    "shell refusal: bad-focused\n",
                    "shell 86 bad focused refused");
        SHELL_CHECK("win||bad|EmptyId|0|7", 0, 3, 2,
                    "shell refusal: empty-id\n",
                    "shell 86 empty id refused");
        SHELL_CHECK("win|hwnd:3004||EmptyGroup|0|7", 0, 3, 2,
                    "shell refusal: empty-group\n",
                    "shell 86 empty group refused");
        SHELL_CHECK("click|hwnd:1001", 1, 3, 2,
                    "click hwnd:1001 "
                    "route=guest-minimize-toggle "
                    "group=notepad rail_surface=7 "
                    "minimize-pending=1\n",
                    "shell 86 focused click toggles minimize");
        SHELL_CHECK("tray-click|tray:volume", 1, 3, 2,
                    "tray-click tray:volume route=guest-tray "
                    "pending=2\n",
                    "shell 86 tray-click queues tray intent");
        SHELL_CHECK("click|hwnd:9999", 0, 3, 2,
                    "shell refusal: stale-window hwnd:9999\n",
                    "shell 86 stale click refused");
        SHELL_CHECK("tray-remove|tray:simplewall", 1, 3, 1,
                    "tray-removed tray:simplewall",
                    "shell 86 tray-remove recorded");
        SHELL_CHECK("tray-remove|tray:simplewall", 0, 3, 1,
                    "shell refusal: stale-tray tray:simplewall\n",
                    "shell 86 stale tray-remove refused");
        SHELL_CHECK("win-remove|hwnd:2001", 1, 2, 1,
                    "win-removed hwnd:2001",
                    "shell 86 win-remove recorded");
        SHELL_CHECK("win-remove|hwnd:2001", 0, 2, 1,
                    "shell refusal: stale-window hwnd:2001\n",
                    "shell 86 stale win-remove refused");
        SHELL_CHECK("snapshot", 1, 2, 1,
                    "taskbar groups=notepad:[hwnd:1001,hwnd:1002] "
                    "tray=[tray:volume] wins=2\n"
                    "win hwnd:1001 group=notepad "
                    "title=Untitled - Notepad focused=1 surface=7\n"
                    "win hwnd:1002 group=notepad "
                    "title=notes.txt - Notepad focused=0 surface=8\n"
                    "tray tray:volume tip=Volume 40%\n"
                    "pinned []\n"
                    "toasts []\n"
                    "jumps []\n"
                    "apps []\n"
                    "assocs []\n"
                    "focus-pending count=2 "
                    "ids=[minimize:hwnd:1001,tray:tray:volume]\n"
                    "shell binding state=unarmed "
                    "established=false\n"
                    "shell wins=2 tray=1 refused=12 gen=22\n",
                    "shell 86 snapshot merged truth exact");
        /* Malformed: bad version + non-printable record =
         * INVALID, empty reply, no state touched (snapshot
         * counters below unchanged). */
        n = 0;
        n += ARM_FRAME(SVC_SHELL, 99, "snapshot");
        {
            static const uint8_t evil[] = {
                1, 0, 0, 0, 'w', 'i', 'n', '|', 'x', '\n' };
            n += build_frame(in + n, SVC_SHELL, evil,
                             sizeof(evil));
        }
        SERVE();
        CHECK(rc == 0 && m.out_len == 24 &&
              resp_service(&m) == SVC_SHELL &&
              resp_status(&m) == STATUS_INVALID_PARAMETER,
              "shell 86 malformed INVALID no state");
        SHELL_CHECK("snapshot", 1, 2, 1,
                    "shell wins=2 tray=1 refused=12 gen=22\n",
                    "shell 86 malformed left state untouched");
        /* Guest shell agent origination (shell_agent.c)
         * into the same svc86 state above (wins
         * hwnd:1001/1002, tray:volume already recorded):
         * fake source identity + windows diff to records,
         * seat_shell_apply sink, snapshot reads merged
         * truth back. Identity/Start/profile ride as
         * reserved tray markers; grammar unchanged.
         * established=false throughout, no real guest
         * window touched by this harness. */
        {
            static struct shell_agent ag;
            static struct fake_shell_source fs;
            struct shell_agent_result res;
            int arc;
            shell_agent_init(&ag);
            memset(&fs, 0, sizeof(fs));
            snprintf(fs.ident.sid, sizeof(fs.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fs.ident.session = 1;
            snprintf(fs.ident.profile,
                     sizeof(fs.ident.profile),
                     "C:\\Users\\mikal");
            fs.ident.start_present = 1;
            fake_shell_win(&fs, 7001, "notepad.exe",
                           "agent notes - Notepad", 1);
            fake_shell_win(&fs, 7002, "explorer.exe",
                           "Documents", 0);
            fake_shell_win(&fs, 7003, "brave.exe",
                           "a|b\x01" "c", 1);
            fake_shell_win(&fs, 7004, "ghost.exe", "", 0);
            arc = shell_agent_poll(&ag, fake_shell_read,
                                   &fs, seat_sink, NULL,
                                   &res);
            CHECK(arc == 0 && res.originated == 6 &&
                  res.refused == 0 && res.skipped == 1 &&
                  res.focus_cleared == 1 &&
                  res.established == 0,
                  "shell agent originates win+tray markers");
            SHELL_CHECK("snapshot", 1, 5, 4,
                        "taskbar groups=brave:[hwnd:7003] "
                        "explorer:[hwnd:7002] "
                        "notepad:[hwnd:1001,hwnd:1002,"
                        "hwnd:7001] tray=[tray:identity,"
                        "tray:profile,tray:start,"
                        "tray:volume] wins=5\n"
                        "win hwnd:1001 group=notepad "
                        "title=Untitled - Notepad "
                        "focused=1 surface=7\n"
                        "win hwnd:1002 group=notepad "
                        "title=notes.txt - Notepad "
                        "focused=0 surface=8\n"
                        "win hwnd:7001 group=notepad "
                        "title=agent notes - Notepad "
                        "focused=1 surface=7001 "
                        "tooltip=agent notes - Notepad\n"
                        "win hwnd:7002 group=explorer "
                        "title=Documents focused=0 "
                        "surface=7002 tooltip=Documents\n"
                        "win hwnd:7003 group=brave "
                        "title=a/b?c focused=0 "
                        "surface=7003 tooltip=a/b?c\n"
                        "tray tray:identity "
                        "tip=sid=S-1-5-21-111-222-333-1001 "
                        "session=1\n"
                        "tray tray:profile "
                        "tip=C:\\Users\\mikal\n"
                        "tray tray:start tip=Start\n",
                        "shell agent snapshot merged exact");
            arc = shell_agent_poll(&ag, fake_shell_read,
                                   &fs, seat_sink, NULL,
                                   &res);
            CHECK(arc == 0 && res.originated == 0 &&
                  res.established == 0,
                  "shell agent no-change poll originates 0");
            /* Change: 7001 retitled, focus to 7002, 7003
             * gone, Start tray gone. Remove+re-add both
             * changed windows, remove 7003 + tray:start. */
            fs.nwins = 0;
            fake_shell_win(&fs, 7001, "notepad.exe",
                           "agent notes v2 - Notepad", 0);
            fake_shell_win(&fs, 7002, "explorer.exe",
                           "Documents", 1);
            fs.ident.start_present = 0;
            arc = shell_agent_poll(&ag, fake_shell_read,
                                   &fs, seat_sink, NULL,
                                   &res);
            CHECK(arc == 0 && res.originated == 6 &&
                  res.refused == 0,
                  "shell agent diff change originates 6");
            SHELL_CHECK("snapshot", 1, 4, 3,
                        "taskbar groups=explorer:[hwnd:7002] "
                        "notepad:[hwnd:1001,hwnd:1002,"
                        "hwnd:7001] tray=[tray:identity,"
                        "tray:profile,tray:volume] wins=4\n"
                        "win hwnd:1001 group=notepad "
                        "title=Untitled - Notepad "
                        "focused=1 surface=7\n"
                        "win hwnd:1002 group=notepad "
                        "title=notes.txt - Notepad "
                        "focused=0 surface=8\n"
                        "win hwnd:7001 group=notepad "
                        "title=agent notes v2 - Notepad "
                        "focused=0 surface=7001 "
                        "tooltip=agent notes v2 - Notepad\n"
                        "win hwnd:7002 group=explorer "
                        "title=Documents focused=1 "
                        "surface=7002 tooltip=Documents\n",
                        "shell agent snapshot after diff exact");
            SHELL_CHECK("click|hwnd:7002", 1, 4, 3,
                        "click hwnd:7002 "
                        "route=guest-minimize-toggle "
                        "group=explorer rail_surface=7002 "
                        "minimize-pending=3\n",
                        "shell focused click toggles minimize");
            SHELL_CHECK("tray-click|tray:start", 0, 4, 3,
                        "shell refusal: stale-tray "
                        "tray:start\n",
                        "shell agent gone start stale refused");
            SHELL_CHECK("tray-click|tray:identity", 0, 4, 3,
                        "shell refusal: marker-tray "
                        "tray:identity\n",
                        "shell agent identity marker refused");
            /* Fail-closed identity/source legs: counting
             * sink proves zero records sent. */
            {
                static struct shell_agent ag2;
                struct counting_sink cs;
                shell_agent_init(&ag2);
                memset(&cs, 0, sizeof(cs));
                fs.ident.session = 0;
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 1 && cs.calls == 0 &&
                      res.originated == 0,
                      "shell agent session 0 refused whole");
                fs.ident.session = 1;
                snprintf(fs.ident.sid, sizeof(fs.ident.sid),
                         "X-1-2");
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 1 && cs.calls == 0,
                      "shell agent bad sid refused whole");
                snprintf(fs.ident.sid, sizeof(fs.ident.sid),
                         "S-1-5-21-111-222-333-1001");
                fs.ident.profile[0] = '\0';
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 1 && cs.calls == 0,
                      "shell agent empty profile refused");
                snprintf(fs.ident.profile,
                         sizeof(fs.ident.profile),
                         "C:\\Users\\mikal");
                fake_shell_win(&fs, 7001, "dup.exe",
                               "duplicate hwnd", 0);
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 1 && cs.calls == 0,
                      "shell agent duplicate hwnd refused");
                fs.nwins--;
                fs.read_error = 1;
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 1 && cs.calls == 0,
                      "shell agent source error refused");
                fs.read_error = 0;
                fs.overflow = 1;
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 1 && cs.calls == 0,
                      "shell agent overflow refused whole");
                fs.overflow = 0;
                /* Sink refusal partway: stop, retry diff
                 * from last accepted, never double-send.
                 * Set is 2 wins + identity/profile
                 * markers (start absent) = 4 records. */
                cs.refuse_at = 2;
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 2 && res.originated == 1 &&
                      res.refused == 1 && cs.calls == 2,
                      "shell agent sink refusal stops poll");
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 0 && res.originated == 3 &&
                      cs.calls == 5,
                      "shell agent retry lands remainder");
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 0 && res.originated == 0 &&
                      cs.calls == 5,
                      "shell agent retry no double-send");
                /* Identity change: session + profile move
                 * = two tray-update markers, nothing else. */
                fs.ident.session = 2;
                snprintf(fs.ident.profile,
                         sizeof(fs.ident.profile),
                         "C:\\Users\\mikal2");
                arc = shell_agent_poll(&ag2,
                                       fake_shell_read,
                                       &fs,
                                       counting_sink_fn,
                                       &cs, &res);
                CHECK(arc == 0 && res.originated == 2 &&
                      cs.calls == 7,
                      "shell agent identity change updates");
                /* Transport error: no seat, stop exact. */
                {
                    static struct shell_agent ag3;
                    struct counting_sink cs3;
                    shell_agent_init(&ag3);
                    memset(&cs3, 0, sizeof(cs3));
                    cs3.transport_at = 1;
                    arc = shell_agent_poll(&ag3,
                                           fake_shell_read,
                                           &fs,
                                           counting_sink_fn,
                                           &cs3, &res);
                    CHECK(arc == -1 &&
                          res.originated == 0 &&
                          cs3.calls == 1,
                          "shell agent no-seat transport "
                          "refused");
                }
            }
            CHECK(seat_shell_apply("bogus|record") == 0,
                  "shell apply unknown record refused");
            CHECK(seat_shell_apply(
                      "win-remove|hwnd:424242") == 0,
                  "shell apply stale win-remove refused");
            CHECK(seat_shell_apply("") == -1 &&
                  seat_shell_apply(NULL) == -1,
                  "shell apply malformed refused");
            /* Focus sync both sides, closed loop: drain
             * queued intents FIFO, apply, host click on
             * the unfocused window crosses back, guest
             * apply flips source focus, next poll
             * originates real new focus into svc86.
             * Pending: minimize:1001, tray:volume,
             * minimize:7002 (focused toggle kind 5). */
            {
                struct fake_shell_apply fa;
                char intent_id[65];
                int kind;
                memset(&fa, 0, sizeof(fa));
                fa.fs = &fs;
                kind = seat_shell_drain_intent(intent_id,
                                               sizeof(intent_id));
                CHECK(kind == 5 &&
                      strcmp(intent_id, "hwnd:1001") == 0,
                      "shell drain toggle minimize FIFO first");
                CHECK(seat_shell_drain_intent(intent_id, 2) == -1 &&
                      seat_shell_drain_intent(NULL, 0) == -1,
                      "shell drain bad args queue untouched");
                kind = seat_shell_drain_intent(intent_id,
                                               sizeof(intent_id));
                /* Legacy icon, no owner originated: kind 7
                 * drains exact but apply refuses whole,
                 * apply fn never called, no fake callback. */
                CHECK(kind == SHELL_AGENT_INTENT_TRAY &&
                      strcmp(intent_id, "tray:volume") == 0 &&
                      shell_agent_apply_intent(kind,
                          intent_id, fake_shell_apply_fn,
                          &fa) == -1 && fa.calls == 0,
                      "shell legacy tray no owner fails closed");
                kind = seat_shell_drain_intent(intent_id,
                                               sizeof(intent_id));
                CHECK(kind == 5 &&
                      strcmp(intent_id, "hwnd:7002") == 0 &&
                      seat_shell_drain_intent(intent_id,
                          sizeof(intent_id)) == 0,
                      "shell drain toggle minimize kind 5 exact");
                CHECK(shell_agent_apply_intent(1, "hwnd:0",
                          fake_shell_apply_fn, &fa) == -1 &&
                      shell_agent_apply_intent(2, "tray:volume",
                          fake_shell_apply_fn, &fa) == -1 &&
                      shell_agent_apply_intent(9, "hwnd:1",
                          fake_shell_apply_fn, &fa) == -1 &&
                      shell_agent_apply_intent(7,
                          "tray:identity",
                          fake_shell_apply_fn, &fa) == -1 &&
                      shell_agent_apply_intent(7,
                          "tray:start",
                          fake_shell_apply_fn, &fa) == -1 &&
                      shell_agent_apply_intent(7, "tray:",
                          fake_shell_apply_fn, &fa) == -1 &&
                      fa.calls == 0,
                      "shell apply bad intent never calls");
                /* fs back to ag prev identity; focus is
                 * 7002, host clicks 7001. */
                fs.ident.session = 1;
                snprintf(fs.ident.profile,
                         sizeof(fs.ident.profile),
                         "C:\\Users\\mikal");
                fs.ident.start_present = 0;
                SHELL_CHECK("click|hwnd:7001", 1, 4, 3,
                            "focus-pending=1\n",
                            "shell host click queues intent");
                SHELL_CHECK("snapshot", 1, 4, 3,
                            "win hwnd:7001 group=notepad "
                            "title=agent notes v2 - Notepad "
                            "focused=0 surface=7001 "
                            "tooltip=agent notes v2 - "
                            "Notepad\n",
                            "shell queued intent fakes no focus");
                kind = seat_shell_drain_intent(intent_id,
                                               sizeof(intent_id));
                arc = shell_agent_apply_intent(kind, intent_id,
                          fake_shell_apply_fn, &fa);
                CHECK(kind == 1 && arc == 0 &&
                      fa.last_hwnd == 7001 &&
                      fs.wins[0].focused == 1 &&
                      fs.wins[1].focused == 0,
                      "shell guest apply flips source focus");
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                /* Focus-only diff originates one focus|
                 * flip, not win-remove+win pairs. */
                CHECK(arc == 0 && res.originated == 1 &&
                      res.established == 0,
                      "shell poll originates focus flip");
                SHELL_CHECK("snapshot", 1, 4, 3,
                            "win hwnd:7001 group=notepad "
                            "title=agent notes v2 - Notepad "
                            "focused=1 surface=7001 "
                            "tooltip=agent notes v2 - "
                            "Notepad\n"
                            "win hwnd:7002 group=explorer "
                            "title=Documents focused=0 "
                            "surface=7002 "
                            "tooltip=Documents\n",
                            "shell snapshot focus synced exact");
                /* Flip back and forth: each focus-only
                 * poll is exactly one record, unchanged
                 * repoll silent, ends focused 7001. */
                fs.wins[0].focused = 0;
                fs.wins[1].focused = 1;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1,
                      "shell poll focus flip back one record");
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 0,
                      "shell poll focus flip repoll silent");
                fs.wins[0].focused = 1;
                fs.wins[1].focused = 0;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1,
                      "shell poll focus flip restore one");
                /* Maximize-only diff originates one
                 * maximize| flip, not win-remove+win;
                 * repoll silent, unmaximize one record,
                 * ends unmaximized exact. */
                fs.wins[0].maximized = 1;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1 &&
                      res.established == 0,
                      "shell poll originates maximize flip");
                SHELL_CHECK("snapshot", 1, 4, 3,
                            "win hwnd:7001 group=notepad "
                            "title=agent notes v2 - Notepad "
                            "focused=1 surface=7001 "
                            "max=1 tooltip=agent notes v2 - "
                            "Notepad\n",
                            "shell snapshot max synced exact");
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 0,
                      "shell poll maximize repoll silent");
                fs.wins[0].maximized = 0;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1,
                      "shell poll unmaximize flip one");
                /* Minimize-only diff originates one
                 * minimize| flip, not win-remove+win;
                 * repoll silent, restore one record,
                 * ends unminimized exact. */
                fs.wins[0].minimized = 1;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1 &&
                      res.established == 0,
                      "shell poll originates minimize flip");
                SHELL_CHECK("snapshot", 1, 4, 3,
                            "win hwnd:7001 group=notepad "
                            "title=agent notes v2 - Notepad "
                            "focused=1 surface=7001 "
                            "min=1 tooltip=agent notes v2 - "
                            "Notepad\n",
                            "shell snapshot min synced exact");
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 0,
                      "shell poll minimize repoll silent");
                fs.wins[0].minimized = 0;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1,
                      "shell poll restore flip one");
                /* Start intent: marker back, click queues,
                 * drain+apply, remove purges nothing left. */
                fs.ident.start_present = 1;
                arc = shell_agent_poll(&ag, fake_shell_read,
                                       &fs, seat_sink, NULL,
                                       &res);
                CHECK(arc == 0 && res.originated == 1,
                      "shell start marker re-originates");
                SHELL_CHECK("tray-click|tray:start", 1, 4, 4,
                            "tray-click tray:start "
                            "route=guest-tray pending=1\n",
                            "shell start click queues intent");
                kind = seat_shell_drain_intent(intent_id,
                                               sizeof(intent_id));
                arc = shell_agent_apply_intent(kind, intent_id,
                          fake_shell_apply_fn, &fa);
                CHECK(kind == 2 &&
                      strcmp(intent_id, "tray:start") == 0 &&
                      arc == 0 && fa.last_kind == 2,
                      "shell start intent drained+applied");
                /* Queue full refuses whole, drain exact. */
                {
                    int i, okc = 0;
                    char rec[96];
                    for (i = 0; i < 17; i++) {
                        snprintf(rec, sizeof(rec),
                            "win|hwnd:8%03d|g|t|0|%d",
                            i, 8000 + i);
                        okc += seat_shell_apply(rec) == 1;
                    }
                    for (i = 0; i < 16; i++) {
                        snprintf(rec, sizeof(rec),
                                 "click|hwnd:8%03d", i);
                        okc += seat_shell_apply(rec) == 1;
                    }
                    CHECK(okc == 33,
                          "shell intent queue fills to cap");
                }
                SHELL_CHECK("click|hwnd:8016", 0, 21, 4,
                            "shell refusal: intent-queue-full\n",
                            "shell intent queue full refused");
                {
                    int drained = 0;
                    while (seat_shell_drain_intent(intent_id,
                               sizeof(intent_id)) > 0)
                        drained++;
                    CHECK(drained == 16,
                          "shell intent queue drains 16 exact");
                }
                SHELL_CHECK("snapshot", 1, 21, 4,
                            "focus-pending count=0 ids=[]\n",
                            "shell pending empty after drain");
            }
        }
        /* Popup/owned parenting records (2026-12-24):
         * |owner|kind accepted, snapshot carries
         * owner/kind non-top only, taskbar groups top
         * only, bad-kind/bad-owner refuse whole. */
        SHELL_CHECK("win|hwnd:9001|notepad|Save As|0|9001|"
                    "hwnd:7001|owned", 1, 22, 4,
                    "win-added hwnd:9001 group=notepad "
                    "rail_surface=9001 owner=hwnd:7001 "
                    "kind=owned\n",
                    "shell 86 owned dialog recorded");
        SHELL_CHECK("win|hwnd:9002|notepad|File menu|0|9002|"
                    "hwnd:7001|popup", 1, 23, 4,
                    "owner=hwnd:7001 kind=popup\n",
                    "shell 86 popup menu recorded");
        SHELL_CHECK("win|hwnd:9003|g|T|0|7|hwnd:7001|child",
                    0, 23, 4,
                    "shell refusal: bad-kind\n",
                    "shell 86 bad kind refused");
        SHELL_CHECK("win|hwnd:9004|g|T|0|7|-|owned",
                    0, 23, 4,
                    "shell refusal: bad-owner\n",
                    "shell 86 owned without owner refused");
        SHELL_CHECK("win|hwnd:9005|g|T|0|7|hwnd:9005|popup",
                    0, 23, 4,
                    "shell refusal: bad-owner\n",
                    "shell 86 self-owner refused");
        SHELL_CHECK("snapshot", 1, 23, 4,
                    "win hwnd:9001 group=notepad title=Save As "
                    "focused=0 surface=9001 owner=hwnd:7001 "
                    "kind=owned\n"
                    "win hwnd:9002 group=notepad "
                    "title=File menu focused=0 surface=9002 "
                    "owner=hwnd:7001 kind=popup\n",
                    "shell 86 snapshot owner kind exact");
        /* Agent originates owner/kind (2026-12-24):
         * owned dialog + popup menu ride 8-field win
         * records, top stays 6-field, no-change poll
         * sends nothing, kind change is remove+re-add. */
        {
            static struct shell_agent ag4;
            static struct fake_shell_source fs4;
            static struct capture_sink cap;
            struct shell_agent_result res4;
            int arc4;
            shell_agent_init(&ag4);
            memset(&fs4, 0, sizeof(fs4));
            memset(&cap, 0, sizeof(cap));
            snprintf(fs4.ident.sid, sizeof(fs4.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fs4.ident.session = 1;
            snprintf(fs4.ident.profile,
                     sizeof(fs4.ident.profile),
                     "C:\\Users\\mikal");
            fs4.ident.start_present = 1;
            fake_shell_win(&fs4, 9101, "notepad.exe",
                           "notes - Notepad", 1);
            fake_shell_win(&fs4, 9102, "notepad.exe",
                           "Save As", 0);
            fs4.wins[1].owner_hwnd = 9101;
            fs4.wins[1].kind = SHELL_AGENT_KIND_OWNED;
            fake_shell_win(&fs4, 9103, "notepad.exe",
                           "File menu", 0);
            fs4.wins[2].owner_hwnd = 9101;
            fs4.wins[2].kind = SHELL_AGENT_KIND_POPUP;
            arc4 = shell_agent_poll(&ag4, fake_shell_read,
                                    &fs4, capture_sink_fn,
                                    &cap, &res4);
            CHECK(arc4 == 0 && res4.originated == 6 &&
                  strstr(cap.text,
                      "win|hwnd:9101|notepad|notes - "
                      "Notepad|1|9101|tooltip:notes - "
                      "Notepad\n") &&
                  strstr(cap.text,
                      "win|hwnd:9102|notepad|Save As|0|"
                      "9102|hwnd:9101|owned|tooltip:-\n") &&
                  strstr(cap.text,
                      "win|hwnd:9103|notepad|File menu|0|"
                      "9103|hwnd:9101|popup|tooltip:-\n"),
                  "shell agent originates owner kind exact");
            memset(&cap, 0, sizeof(cap));
            arc4 = shell_agent_poll(&ag4, fake_shell_read,
                                    &fs4, capture_sink_fn,
                                    &cap, &res4);
            CHECK(arc4 == 0 && res4.originated == 0 &&
                  cap.calls == 0,
                  "shell agent owner kind no-change silent");
            fs4.wins[2].kind = SHELL_AGENT_KIND_OWNED;
            memset(&cap, 0, sizeof(cap));
            arc4 = shell_agent_poll(&ag4, fake_shell_read,
                                    &fs4, capture_sink_fn,
                                    &cap, &res4);
            CHECK(arc4 == 0 && res4.originated == 2 &&
                  strstr(cap.text,
                      "win-remove|hwnd:9103\n") &&
                  strstr(cap.text,
                      "|hwnd:9101|owned|tooltip:-\n"),
                  "shell agent kind change remove re-add");
            fs4.wins[1].owner_hwnd = 0;
            memset(&cap, 0, sizeof(cap));
            arc4 = shell_agent_poll(&ag4, fake_shell_read,
                                    &fs4, capture_sink_fn,
                                    &cap, &res4);
            CHECK(arc4 == 1 && cap.calls == 0,
                  "shell agent owned no owner refuses whole");
        }
        /* Modal + geometry (2026-12-24): 10-field
         * |modal|geom, owner click redirects to modal,
         * modal remove queues focus-return, bad-modal /
         * bad-geometry refuse whole, agent originates. */
        SHELL_CHECK("win|hwnd:9201|notepad|notes|0|9201|"
                    "-|top|0|100,50,800,600", 1, 24, 4,
                    "win-added hwnd:9201 group=notepad "
                    "rail_surface=9201 geom=100,50,800,600\n",
                    "shell 86 top geometry recorded");
        SHELL_CHECK("win|hwnd:9202|notepad|Save As|1|9202|"
                    "hwnd:9201|owned|1|300,200,400,300",
                    1, 25, 4,
                    "owner=hwnd:9201 kind=owned modal=1 "
                    "geom=300,200,400,300\n",
                    "shell 86 modal owned geometry recorded");
        SHELL_CHECK("win|hwnd:9203|g|T|0|7|hwnd:9201|"
                    "popup|1|-", 0, 25, 4,
                    "shell refusal: bad-modal\n",
                    "shell 86 popup modal refused");
        SHELL_CHECK("win|hwnd:9204|g|T|0|7|hwnd:9201|"
                    "popup|0|1,2,0,4", 0, 25, 4,
                    "shell refusal: bad-geometry\n",
                    "shell 86 bad geometry refused");
        SHELL_CHECK("click|hwnd:9201", 1, 25, 4,
                    "click hwnd:9201 "
                    "route=guest-focus-modal "
                    "modal=hwnd:9202 group=notepad "
                    "rail_surface=9202 focus-pending=1\n",
                    "shell 86 owner click redirects modal");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "surface=9202 owner=hwnd:9201 "
                    "kind=owned modal=1 "
                    "geom=300,200,400,300\n",
                    "shell 86 snapshot modal geometry exact");
        SHELL_CHECK("win-remove|hwnd:9202", 1, 24, 4,
                    "win-removed hwnd:9202 "
                    "focus-return=hwnd:9201 "
                    "focus-pending=1\n",
                    "shell 86 modal close focus return");
        {
            static struct shell_agent ag5;
            static struct fake_shell_source fs5;
            static struct capture_sink cap5;
            struct shell_agent_result res5;
            int arc5;
            shell_agent_init(&ag5);
            memset(&fs5, 0, sizeof(fs5));
            memset(&cap5, 0, sizeof(cap5));
            snprintf(fs5.ident.sid, sizeof(fs5.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fs5.ident.session = 1;
            snprintf(fs5.ident.profile,
                     sizeof(fs5.ident.profile),
                     "C:\\Users\\mikal");
            fs5.ident.start_present = 1;
            fake_shell_win(&fs5, 9301, "notepad.exe",
                           "notes - Notepad", 0);
            fs5.wins[0].has_geom = 1;
            fs5.wins[0].gx = 100; fs5.wins[0].gy = 50;
            fs5.wins[0].gw = 800; fs5.wins[0].gh = 600;
            fake_shell_win(&fs5, 9302, "notepad.exe",
                           "Save As", 1);
            fs5.wins[1].owner_hwnd = 9301;
            fs5.wins[1].kind = SHELL_AGENT_KIND_OWNED;
            fs5.wins[1].modal = 1;
            fs5.wins[1].has_geom = 1;
            fs5.wins[1].gx = 300; fs5.wins[1].gy = 200;
            fs5.wins[1].gw = 400; fs5.wins[1].gh = 300;
            fake_shell_win(&fs5, 9303, "notepad.exe",
                           "File menu", 0);
            fs5.wins[2].owner_hwnd = 9301;
            fs5.wins[2].kind = SHELL_AGENT_KIND_POPUP;
            fs5.wins[2].has_geom = 1;
            fs5.wins[2].gx = 120; fs5.wins[2].gy = 80;
            fs5.wins[2].gw = 220; fs5.wins[2].gh = 300;
            arc5 = shell_agent_poll(&ag5, fake_shell_read,
                                    &fs5, capture_sink_fn,
                                    &cap5, &res5);
            CHECK(arc5 == 0 && res5.originated == 6 &&
                  strstr(cap5.text,
                      "win|hwnd:9301|notepad|notes - "
                      "Notepad|0|9301|-|top|0|"
                      "100,50,800,600|tooltip:notes - "
                      "Notepad\n") &&
                  strstr(cap5.text,
                      "win|hwnd:9302|notepad|Save As|1|"
                      "9302|hwnd:9301|owned|1|"
                      "300,200,400,300|tooltip:-\n") &&
                  strstr(cap5.text,
                      "win|hwnd:9303|notepad|File menu|0|"
                      "9303|hwnd:9301|popup|0|"
                      "120,80,220,300|tooltip:-\n"),
                  "shell agent originates modal geometry");
            memset(&cap5, 0, sizeof(cap5));
            arc5 = shell_agent_poll(&ag5, fake_shell_read,
                                    &fs5, capture_sink_fn,
                                    &cap5, &res5);
            CHECK(arc5 == 0 && res5.originated == 0 &&
                  cap5.calls == 0,
                  "shell agent modal geometry silent");
            fs5.wins[2].modal = 1;
            memset(&cap5, 0, sizeof(cap5));
            arc5 = shell_agent_poll(&ag5, fake_shell_read,
                                    &fs5, capture_sink_fn,
                                    &cap5, &res5);
            CHECK(arc5 == 1 && cap5.calls == 0,
                  "shell agent popup modal refuses whole");
            fs5.wins[2].modal = 0;
            fs5.wins[2].gw = 0;
            memset(&cap5, 0, sizeof(cap5));
            arc5 = shell_agent_poll(&ag5, fake_shell_read,
                                    &fs5, capture_sink_fn,
                                    &cap5, &res5);
            CHECK(arc5 == 1 && cap5.calls == 0,
                  "shell agent bad geometry refuses whole");
        }
        /* Popup grab/dismiss + owned minimize/restore
         * (2026-12-24): 12-field |grab|min, dismiss
         * intent, hidden under minimized owner, click
         * restore+focus, bad tokens refuse whole. */
        SHELL_CHECK("win|hwnd:9205|notepad|File|0|9205|"
                    "hwnd:9201|popup|0|120,80,220,300|1|0",
                    1, 25, 4,
                    "kind=popup geom=120,80,220,300 grab=1\n",
                    "shell 86 popup grab recorded");
        SHELL_CHECK("win|hwnd:9206|g|T|0|7|-|top|0|-|1|0",
                    0, 25, 4, "shell refusal: bad-grab\n",
                    "shell 86 top grab refused");
        SHELL_CHECK("win|hwnd:9206|g|T|0|7|-|top|0|-|0|2",
                    0, 25, 4,
                    "shell refusal: bad-minimized\n",
                    "shell 86 bad minimized refused");
        SHELL_CHECK("dismiss|hwnd:9205", 1, 25, 4,
                    "dismiss hwnd:9205 "
                    "route=guest-dismiss grab=1 "
                    "dismiss-pending=2\n",
                    "shell 86 dismiss routes guest");
        SHELL_CHECK("grab|hwnd:9205|0", 1, 25, 4,
                    "grab hwnd:9205 grab=0\n",
                    "shell 86 grab end guest truth");
        SHELL_CHECK("dismiss|hwnd:9205", 0, 25, 4,
                    "shell refusal: not-grabbed\n",
                    "shell 86 dismiss not grabbed refused");
        SHELL_CHECK("minimize|hwnd:9201", 1, 25, 4,
                    "minimize hwnd:9201 min=1 coupled=1\n",
                    "shell 86 owner minimize coupled");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "kind=popup geom=120,80,220,300 "
                    "hidden=1\n",
                    "shell 86 popup hidden under owner min");
        SHELL_CHECK("click|hwnd:9201", 1, 25, 4,
                    "route=guest-focus group=notepad "
                    "rail_surface=9201 focus-pending=3 "
                    "restore=[hwnd:9201]\n",
                    "shell 86 click queues restore focus");
        SHELL_CHECK("restore|hwnd:9201", 1, 25, 4,
                    "restore hwnd:9201 min=0 coupled=1\n",
                    "shell 86 owner restore coupled");
        /* Classic task menu host intents (2026-12-24):
         * task-minimize/task-close queue minimize/close,
         * top only, already-minimized/modal-open refuse,
         * guest min truth never faked, purge on remove. */
        SHELL_CHECK("task-close|hwnd:9205", 0, 25, 4,
                    "shell refusal: not-task-window "
                    "hwnd:9205\n",
                    "shell 86 task close popup refused");
        SHELL_CHECK("task-minimize|hwnd:9201", 1, 25, 4,
                    "task-minimize hwnd:9201 "
                    "route=guest-minimize "
                    "minimize-pending=4\n",
                    "shell 86 task minimize intent");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "ids=[focus:hwnd:9201,"
                    "dismiss:hwnd:9205,restore:hwnd:9201,"
                    "minimize:hwnd:9201]",
                    "shell 86 minimize intent queued");
        SHELL_CHECK("minimize|hwnd:9201", 1, 25, 4,
                    "minimize hwnd:9201 min=1 coupled=1\n",
                    "shell 86 guest minimize truth again");
        SHELL_CHECK("task-minimize|hwnd:9201", 0, 25, 4,
                    "shell refusal: already-minimized "
                    "hwnd:9201\n",
                    "shell 86 task minimize min refused");
        SHELL_CHECK("restore|hwnd:9201", 1, 25, 4,
                    "restore hwnd:9201 min=0 coupled=1\n",
                    "shell 86 guest restore truth again");
        SHELL_CHECK("win|hwnd:9207|notepad|Save|0|9207|"
                    "hwnd:9201|owned|1|-|0|0",
                    1, 26, 4, "kind=owned modal=1",
                    "shell 86 modal for task close");
        SHELL_CHECK("task-close|hwnd:9201", 0, 26, 4,
                    "shell refusal: modal-open "
                    "modal=hwnd:9207\n",
                    "shell 86 task close modal refused");
        SHELL_CHECK("win-remove|hwnd:9207", 1, 25, 4,
                    "win-removed hwnd:9207",
                    "shell 86 modal removed for close");
        SHELL_CHECK("task-close|hwnd:9201", 1, 25, 4,
                    "task-close hwnd:9201 "
                    "route=guest-close close-pending=5\n",
                    "shell 86 task close intent");
        SHELL_CHECK("win-remove|hwnd:9201", 1, 24, 4,
                    "win-removed hwnd:9201",
                    "shell 86 task window removed");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "ids=[dismiss:hwnd:9205]",
                    "shell 86 menu intents purged");
        /* Guest apply closed loop (2026-12-24): queued
         * minimize/close drain FIFO as kinds 5/6 and
         * shell_agent_apply_intent accepts them exact;
         * bad id/kind never reaches the apply fn. */
        SHELL_CHECK("win|hwnd:9208|notepad|apply me|0|9208",
                    1, 25, 4, "win-added hwnd:9208",
                    "shell 86 apply target added");
        SHELL_CHECK("task-minimize|hwnd:9208", 1, 25, 4,
                    "minimize-pending=2\n",
                    "shell 86 minimize queues for drain");
        {
            static struct fake_shell_source fs2;
            struct fake_shell_apply fa2;
            char iid[65];
            int k1, k2, k3, calls_before;
            memset(&fs2, 0, sizeof(fs2));
            fake_shell_win(&fs2, 9208, "notepad.exe",
                           "apply me", 1);
            memset(&fa2, 0, sizeof(fa2));
            fa2.fs = &fs2;
            k1 = seat_shell_drain_intent(iid, sizeof(iid));
            CHECK(k1 == SHELL_AGENT_INTENT_DISMISS &&
                  strcmp(iid, "hwnd:9205") == 0,
                  "shell drain dismiss before minimize");
            k2 = seat_shell_drain_intent(iid, sizeof(iid));
            CHECK(k2 == SHELL_AGENT_INTENT_MINIMIZE &&
                  strcmp(iid, "hwnd:9208") == 0 &&
                  shell_agent_apply_intent(k2, iid,
                      fake_shell_apply_fn, &fa2) == 0 &&
                  fa2.last_kind ==
                      SHELL_AGENT_INTENT_MINIMIZE &&
                  fa2.last_hwnd == 9208 &&
                  fs2.wins[0].minimized == 1 &&
                  fs2.wins[0].focused == 0,
                  "shell guest applies minimize intent");
            SHELL_CHECK("task-close|hwnd:9208", 1, 25, 4,
                        "close-pending=1\n",
                        "shell 86 close queues for drain");
            k3 = seat_shell_drain_intent(iid, sizeof(iid));
            CHECK(k3 == SHELL_AGENT_INTENT_CLOSE &&
                  strcmp(iid, "hwnd:9208") == 0 &&
                  shell_agent_apply_intent(k3, iid,
                      fake_shell_apply_fn, &fa2) == 0 &&
                  fa2.last_kind == SHELL_AGENT_INTENT_CLOSE &&
                  fa2.last_hwnd == 9208 &&
                  fs2.nwins == 0 &&
                  seat_shell_drain_intent(iid,
                      sizeof(iid)) == 0,
                  "shell guest applies close intent");
            calls_before = fa2.calls;
            CHECK(shell_agent_apply_intent(
                      SHELL_AGENT_INTENT_MINIMIZE,
                      "hwnd:0", fake_shell_apply_fn,
                      &fa2) == -1 &&
                  shell_agent_apply_intent(
                      SHELL_AGENT_INTENT_CLOSE,
                      "tray:start", fake_shell_apply_fn,
                      &fa2) == -1 &&
                  shell_agent_apply_intent(7, "hwnd:9208",
                      fake_shell_apply_fn, &fa2) == -1 &&
                  fa2.calls == calls_before,
                  "shell bad min close intent never calls");
        }
        SHELL_CHECK("win-remove|hwnd:9208", 1, 24, 4,
                    "win-removed hwnd:9208",
                    "shell 86 apply target removed");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "focus-pending count=0 ids=[]\n",
                    "shell 86 intents drained exact");
        /* Maximize (2026-12-24 weave): win max:1 truth,
         * task-maximize queues kind 12, already-max/min
         * + bad-maximized refuse whole, drain+apply. */
        SHELL_CHECK("win|hwnd:9209|wordpad|max|0|9209|"
                    "-|top|0|-|0|0|max:1",
                    1, 25, 4, "win-added hwnd:9209",
                    "shell 86 max truth added");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "win hwnd:9209 group=wordpad "
                    "title=max focused=0 surface=9209 "
                    "max=1\n",
                    "shell 86 snapshot max truth");
        SHELL_CHECK("task-maximize|hwnd:9209", 0, 25, 4,
                    "shell refusal: already-maximized "
                    "hwnd:9209\n",
                    "shell 86 task maximize max refused");
        SHELL_CHECK("win|hwnd:9210|notepad|plain|0|9210",
                    1, 26, 4, "win-added hwnd:9210",
                    "shell 86 maximize target added");
        SHELL_CHECK("win|hwnd:9211|a|t|0|9211|hwnd:9210|"
                    "owned|0|-|0|0|max:1",
                    0, 26, 4,
                    "shell refusal: bad-maximized\n",
                    "shell 86 owned max refused");
        SHELL_CHECK("task-maximize|hwnd:9210", 1, 26, 4,
                    "task-maximize hwnd:9210 "
                    "route=guest-maximize "
                    "maximize-pending=1\n",
                    "shell 86 task maximize intent");
        SHELL_CHECK("snapshot", 1, 26, 4,
                    "ids=[maximize:hwnd:9210]",
                    "shell 86 maximize intent queued");
        {
            static struct fake_shell_source fs3;
            struct fake_shell_apply fa3;
            char iid[65];
            int k;
            memset(&fs3, 0, sizeof(fs3));
            fake_shell_win(&fs3, 9210, "notepad.exe",
                           "plain", 0);
            memset(&fa3, 0, sizeof(fa3));
            fa3.fs = &fs3;
            k = seat_shell_drain_intent(iid, sizeof(iid));
            CHECK(k == SHELL_AGENT_INTENT_MAXIMIZE &&
                  strcmp(iid, "hwnd:9210") == 0 &&
                  shell_agent_apply_intent(k, iid,
                      fake_shell_apply_fn, &fa3) == 0 &&
                  fa3.last_hwnd == 9210 &&
                  fs3.wins[0].maximized == 1,
                  "shell guest applies maximize intent");
        }
        SHELL_CHECK("win-remove|hwnd:9209", 1, 25, 4,
                    "win-removed hwnd:9209",
                    "shell 86 max window removed");
        SHELL_CHECK("win-remove|hwnd:9210", 1, 24, 4,
                    "win-removed hwnd:9210",
                    "shell 86 maximize target removed");
        /* Restore-from-maximized (2026-12-24 weave):
         * task-restore queues kind 13 for max or min
         * truth, neither/owned/stale/marker refuse
         * whole, modal does not block, dedup, purge,
         * drain+apply clears max truth. */
        SHELL_CHECK("win|hwnd:9212|wordpad|max|0|9212|"
                    "-|top|0|-|0|0|max:1",
                    1, 25, 4, "win-added hwnd:9212",
                    "shell 86 restore max added");
        SHELL_CHECK("win|hwnd:9213|notepad|plain|0|9213",
                    1, 26, 4, "win-added hwnd:9213",
                    "shell 86 restore plain added");
        SHELL_CHECK("win|hwnd:9214|wordpad|doc|0|9214|"
                    "-|top|0|-|0|1",
                    1, 27, 4, "win-added hwnd:9214",
                    "shell 86 restore min added");
        SHELL_CHECK("win|hwnd:9215|notepad|Save|0|9215|"
                    "hwnd:9212|owned|1|-|0|0",
                    1, 28, 4, "win-added hwnd:9215",
                    "shell 86 restore modal added");
        SHELL_CHECK("task-restore|hwnd:9213", 0, 28, 4,
                    "shell refusal: not-restorable "
                    "hwnd:9213\n",
                    "shell 86 restore neither refused");
        SHELL_CHECK("task-restore|hwnd:9215", 0, 28, 4,
                    "shell refusal: not-task-window "
                    "hwnd:9215\n",
                    "shell 86 restore owned refused");
        SHELL_CHECK("task-restore|hwnd:9999", 0, 28, 4,
                    "shell refusal: stale-window "
                    "hwnd:9999\n",
                    "shell 86 restore stale refused");
        SHELL_CHECK("task-restore|tray:identity",
                    0, 28, 4,
                    "shell refusal: stale-window "
                    "tray:identity\n",
                    "shell 86 restore marker refused");
        SHELL_CHECK("task-restore|hwnd:9212", 1, 28, 4,
                    "task-restore hwnd:9212 "
                    "route=guest-restore "
                    "task-restore-pending=1\n",
                    "shell 86 task restore max intent");
        SHELL_CHECK("task-restore|hwnd:9212", 1, 28, 4,
                    "task-restore-pending=1\n",
                    "shell 86 task restore dedup");
        SHELL_CHECK("task-restore|hwnd:9214", 1, 28, 4,
                    "task-restore-pending=2\n",
                    "shell 86 task restore min intent");
        SHELL_CHECK("snapshot", 1, 28, 4,
                    "ids=[task-restore:hwnd:9212,"
                    "task-restore:hwnd:9214]",
                    "shell 86 restore intents queued");
        {
            static struct fake_shell_source fs4;
            struct fake_shell_apply fa4;
            char iid[65];
            int k;
            memset(&fs4, 0, sizeof(fs4));
            fake_shell_win(&fs4, 9212, "wordpad.exe",
                           "max", 0);
            fs4.wins[0].maximized = 1;
            memset(&fa4, 0, sizeof(fa4));
            fa4.fs = &fs4;
            k = seat_shell_drain_intent(iid, sizeof(iid));
            CHECK(k == SHELL_AGENT_INTENT_TASK_RESTORE &&
                  strcmp(iid, "hwnd:9212") == 0 &&
                  shell_agent_apply_intent(k, iid,
                      fake_shell_apply_fn, &fa4) == 0 &&
                  fa4.last_hwnd == 9212 &&
                  fs4.wins[0].maximized == 0 &&
                  fs4.wins[0].minimized == 0,
                  "shell guest applies task restore");
        }
        SHELL_CHECK("win-remove|hwnd:9214", 1, 27, 4,
                    "win-removed hwnd:9214",
                    "shell 86 restore min removed purge");
        SHELL_CHECK("snapshot", 1, 27, 4,
                    "focus-pending count=0 ids=[]",
                    "shell 86 restore purge exact");
        SHELL_CHECK("win-remove|hwnd:9215", 1, 26, 4,
                    "win-removed hwnd:9215",
                    "shell 86 restore modal removed");
        SHELL_CHECK("win-remove|hwnd:9212", 1, 25, 4,
                    "win-removed hwnd:9212",
                    "shell 86 restore max removed");
        SHELL_CHECK("win-remove|hwnd:9213", 1, 24, 4,
                    "win-removed hwnd:9213",
                    "shell 86 restore plain removed");
        /* Tray owner (2026-12-24): icon originated with
         * Shell_NotifyIcon owner fields, host click
         * queues kind 7 with owner snapshot, drain_ex +
         * apply_ex carry hwnd/uid/cb/ver exact; bad
         * owner suffixes refuse whole. */
        SHELL_CHECK("tray-add|tray:probe|Probe|hwnd:9301"
                    "|uid:7|cb:32769|ver:0",
                    1, 24, 5,
                    "tray-added tray:probe owner=hwnd:9301 "
                    "uid=7 cb=32769 ver=0\n",
                    "shell 86 tray owner originated");
        SHELL_CHECK("tray-add|tray:bad|Bad|hwnd:0|uid:1"
                    "|cb:32769|ver:0",
                    0, 24, 5, "bad-tray-owner",
                    "shell 86 tray owner hwnd 0 refused");
        SHELL_CHECK("tray-add|tray:bad|Bad|hwnd:9302"
                    "|uid:70000|cb:32769|ver:4",
                    0, 24, 5, "bad-tray-owner",
                    "shell 86 tray ver4 uid 16-bit refused");
        SHELL_CHECK("tray-add|tray:bad|Bad|hwnd:09302"
                    "|uid:1|cb:32769|ver:0",
                    0, 24, 5, "bad-tray-owner",
                    "shell 86 tray owner non-canonical refused");
        SHELL_CHECK("tray-click|tray:probe", 1, 24, 5,
                    "tray-click tray:probe route=guest-tray "
                    "pending=1 owner=hwnd:9301\n",
                    "shell 86 tray click owner exact");
        {
            static struct fake_shell_source fs7;
            struct fake_shell_apply fa7;
            char iid[65];
            uint64_t oh = 0;
            uint32_t ou = 0, oc = 0, ov = 0;
            int k7;
            memset(&fs7, 0, sizeof(fs7));
            memset(&fa7, 0, sizeof(fa7));
            fa7.fs = &fs7;
            k7 = seat_shell_drain_intent_ex(iid, sizeof(iid),
                     &oh, &ou, &oc, &ov);
            CHECK(k7 == 7 && oh == 9301 && ou == 7 &&
                  oc == 32769 && ov == 0 &&
                  shell_agent_apply_intent_ex(k7, iid, oh,
                      ou, oc, ov, fake_shell_apply_fn,
                      &fa7) == 0 && fa7.last_hwnd == 9301 &&
                  fa7.last_uid == 7 && fa7.last_cb == 32769,
                  "shell tray owner drain+apply exact");
            CHECK(shell_agent_apply_intent_ex(7,
                      "tray:probe", 9301, 70000, 32769, 4,
                      fake_shell_apply_fn, &fa7) == -1 &&
                  fa7.calls == 1,
                  "shell tray ver4 bad uid never calls");
        }
        SHELL_CHECK("tray-remove|tray:probe", 1, 24, 4,
                    "tray-removed tray:probe",
                    "shell 86 tray owner icon removed");
        /* Tray hidden/overflow (2026-12-24): 8-field
         * owner+hidden:1 originates, snapshot carries
         * hidden=1, click still routes kind 7,
         * malformed hidden refuses whole, old 3-field
         * update keeps hidden, hidden:0 clears. */
        SHELL_CHECK("tray-add|tray:hid|Hid|hwnd:9301"
                    "|uid:9|cb:32769|ver:0|hidden:1",
                    1, 24, 5,
                    "tray-added tray:hid owner=hwnd:9301 "
                    "uid=9 cb=32769 ver=0 hidden=1\n",
                    "shell 86 tray hidden originated");
        SHELL_CHECK("snapshot", 1, 24, 5,
                    "tray tray:hid tip=Hid hidden=1\n",
                    "shell 86 snapshot tray hidden exact");
        SHELL_CHECK("tray-click|tray:hid", 1, 24, 5,
                    "tray-click tray:hid route=guest-tray "
                    "pending=1 owner=hwnd:9301\n",
                    "shell 86 hidden tray click routes");
        SHELL_CHECK("tray-add|tray:bad|Bad|hidden:2",
                    0, 24, 5, "bad-tray-hidden",
                    "shell 86 tray hidden 2 refused");
        SHELL_CHECK("tray-add|tray:bad|Bad|hidden:01",
                    0, 24, 5, "bad-tray-hidden",
                    "shell 86 tray hidden non-canonical refused");
        SHELL_CHECK("tray-update|tray:hid|Hid2",
                    1, 24, 5,
                    "tray-updated tray:hid tip=Hid2 "
                    "hidden=1\n",
                    "shell 86 old update keeps hidden");
        SHELL_CHECK("tray-update|tray:hid|Hid2|hidden:0",
                    1, 24, 5,
                    "tray-updated tray:hid tip=Hid2\n",
                    "shell 86 tray hidden clears exact");
        SHELL_CHECK("tray-remove|tray:hid", 1, 24, 4,
                    "tray-removed tray:hid",
                    "shell 86 tray hidden icon removed");
        /* Tray icon-ref (2026-12-24): trailing
         * icon:<ref|-> exact Rust, bad/marker refuse
         * whole, absent update keeps, icon:- clears,
         * snapshot hidden+icon order, click routes. */
        SHELL_CHECK("tray-add|tray:ico|Ico|hwnd:9301"
                    "|uid:9|cb:32769|ver:0|hidden:1"
                    "|icon:win-explorer",
                    1, 24, 5,
                    "tray-added tray:ico owner=hwnd:9301 "
                    "uid=9 cb=32769 ver=0 hidden=1 "
                    "icon=win-explorer\n",
                    "shell 86 tray icon originated");
        SHELL_CHECK("snapshot", 1, 24, 5,
                    "tray tray:ico tip=Ico hidden=1 "
                    "icon=win-explorer\n",
                    "shell 86 snapshot tray icon exact");
        SHELL_CHECK("tray-add|tray:bad|Bad|icon:",
                    0, 24, 5, "bad-tray-icon",
                    "shell 86 tray icon empty refused");
        SHELL_CHECK("tray-add|tray:start|Start"
                    "|icon:win-explorer",
                    0, 24, 5, "bad-tray-icon",
                    "shell 86 tray icon marker refused");
        SHELL_CHECK("tray-add|tray:bad|Bad"
                    "|icon:win-x|hidden:1",
                    0, 24, 5, "bad-tray-icon",
                    "shell 86 tray icon misplaced refused");
        SHELL_CHECK("tray-update|tray:ico|Ico2",
                    1, 24, 5,
                    "tray-updated tray:ico tip=Ico2 "
                    "hidden=1 icon=win-explorer\n",
                    "shell 86 old update keeps icon");
        SHELL_CHECK("tray-click|tray:ico", 1, 24, 5,
                    "tray-click tray:ico route=guest-tray "
                    "pending=1 owner=hwnd:9301\n",
                    "shell 86 icon tray click routes");
        SHELL_CHECK("tray-update|tray:ico|Ico2|icon:-",
                    1, 24, 5,
                    "tray-updated tray:ico tip=Ico2 "
                    "hidden=1\n",
                    "shell 86 tray icon clears exact");
        SHELL_CHECK("tray-remove|tray:ico", 1, 24, 4,
                    "tray-removed tray:ico",
                    "shell 86 tray icon icon removed");
        /* Tray tooltip (2026-12-24): trailing
         * tooltip:<text|-> after icon exact Rust,
         * bad/marker/misplaced refuse whole, absent
         * update keeps, tooltip:- clears, snapshot
         * hidden+icon+tooltip order, click routes. */
        SHELL_CHECK("tray-add|tray:tip|Tip|hwnd:9301"
                    "|uid:9|cb:32769|ver:0|hidden:1"
                    "|icon:win-explorer"
                    "|tooltip:Tip hover 40%",
                    1, 24, 5,
                    "tray-added tray:tip owner=hwnd:9301 "
                    "uid=9 cb=32769 ver=0 hidden=1 "
                    "icon=win-explorer "
                    "tooltip=Tip hover 40%\n",
                    "shell 86 tray tooltip originated");
        SHELL_CHECK("snapshot", 1, 24, 5,
                    "tray tray:tip tip=Tip hidden=1 "
                    "icon=win-explorer "
                    "tooltip=Tip hover 40%\n",
                    "shell 86 snapshot tray tooltip exact");
        SHELL_CHECK("tray-add|tray:bad|Bad|tooltip:",
                    0, 24, 5, "bad-tray-tooltip",
                    "shell 86 tray tooltip empty refused");
        SHELL_CHECK("tray-add|tray:start|Start"
                    "|tooltip:Start",
                    0, 24, 5, "bad-tray-tooltip",
                    "shell 86 tray tooltip marker refused");
        SHELL_CHECK("tray-add|tray:bad|Bad"
                    "|tooltip:X|hidden:1",
                    0, 24, 5, "bad-tray-tooltip",
                    "shell 86 tray tooltip misplaced refused");
        SHELL_CHECK("tray-update|tray:tip|Tip2",
                    1, 24, 5,
                    "tray-updated tray:tip tip=Tip2 "
                    "hidden=1 icon=win-explorer "
                    "tooltip=Tip hover 40%\n",
                    "shell 86 old update keeps tooltip");
        SHELL_CHECK("tray-click|tray:tip", 1, 24, 5,
                    "tray-click tray:tip route=guest-tray "
                    "pending=1 owner=hwnd:9301\n",
                    "shell 86 tooltip tray click routes");
        SHELL_CHECK("tray-update|tray:tip|Tip2|tooltip:-",
                    1, 24, 5,
                    "tray-updated tray:tip tip=Tip2 "
                    "hidden=1 icon=win-explorer\n",
                    "shell 86 tray tooltip clears exact");
        SHELL_CHECK("tray-remove|tray:tip", 1, 24, 4,
                    "tray-removed tray:tip",
                    "shell 86 tray tooltip icon removed");
        /* Tray px pixels (2026-12-24): trailing
         * px:<-|16:<2048 lower hex>> after icon,
         * before tooltip, exact Rust; helper converts
         * synthesized 16x16 BGRA (stride padding
         * skipped), bad/marker/misplaced refuse whole,
         * absent update keeps, px:- clears, snapshot
         * px= before tooltip=, click routes. Membrane
         * pattern, no guest HICON run. */
        {
            static unsigned char bgra[16 * 72];
            static char pxval[SHELL_AGENT_TRAY_PX_LEN + 1];
            static char pxrec[4096], pxneedle[4096];
            int bx, by;
            for (by = 0; by < 16; by++)
                for (bx = 0; bx < 16; bx++) {
                    unsigned char *q =
                        bgra + by * 72 + bx * 4;
                    q[0] = 0x00; q[1] = 0x11;
                    q[2] = 0x22; q[3] = 0x33;
                }
            bgra[0] = 0x01; bgra[1] = 0x02;
            bgra[2] = 0x03; bgra[3] = 0xff;
            CHECK(shell_agent_tray_px_from_bgra(
                      bgra, 16, 16, 72, pxval,
                      sizeof(pxval)) == 0 &&
                  strlen(pxval) ==
                      SHELL_AGENT_TRAY_PX_LEN &&
                  strncmp(pxval, "16:010203ff00112233",
                          19) == 0 &&
                  strcmp(pxval + SHELL_AGENT_TRAY_PX_LEN
                             - 8, "00112233") == 0,
                  "shell agent tray px helper exact");
            CHECK(shell_agent_tray_px_from_bgra(
                      bgra, 32, 32, 128, pxval,
                      sizeof(pxval)) == -1 &&
                  pxval[0] == '\0' &&
                  shell_agent_tray_px_from_bgra(
                      bgra, 16, 16, 63, pxval,
                      sizeof(pxval)) == -1 &&
                  shell_agent_tray_px_from_bgra(
                      NULL, 16, 16, 64, pxval,
                      sizeof(pxval)) == -1,
                  "shell agent tray px helper refuses shape");
            shell_agent_tray_px_from_bgra(
                bgra, 16, 16, 72, pxval, sizeof(pxval));
            snprintf(pxrec, sizeof(pxrec),
                     "tray-add|tray:px|Px|hwnd:9301"
                     "|uid:9|cb:32769|ver:0|hidden:1"
                     "|icon:win-explorer|px:%s"
                     "|tooltip:Px hover", pxval);
            snprintf(pxneedle, sizeof(pxneedle),
                     "tray-added tray:px owner=hwnd:9301 "
                     "uid=9 cb=32769 ver=0 hidden=1 "
                     "icon=win-explorer px=%s "
                     "tooltip=Px hover\n", pxval);
            SHELL_CHECK(pxrec, 1, 24, 5, pxneedle,
                        "shell 86 tray px originated");
            snprintf(pxneedle, sizeof(pxneedle),
                     "tray tray:px tip=Px hidden=1 "
                     "icon=win-explorer px=%s "
                     "tooltip=Px hover\n", pxval);
            SHELL_CHECK("snapshot", 1, 24, 5, pxneedle,
                        "shell 86 snapshot tray px exact");
            SHELL_CHECK("tray-add|tray:bad|Bad|px:16:zz",
                        0, 24, 5, "bad-tray-px",
                        "shell 86 tray px malformed refused");
            snprintf(pxrec, sizeof(pxrec),
                     "tray-add|tray:start|Start|px:%s",
                     pxval);
            SHELL_CHECK(pxrec, 0, 24, 5, "bad-tray-px",
                        "shell 86 tray px marker refused");
            snprintf(pxrec, sizeof(pxrec),
                     "tray-add|tray:bad|Bad|px:%s"
                     "|hidden:1", pxval);
            SHELL_CHECK(pxrec, 0, 24, 5, "bad-tray-px",
                        "shell 86 tray px misplaced refused");
            snprintf(pxneedle, sizeof(pxneedle),
                     "tray-updated tray:px tip=Px2 "
                     "hidden=1 icon=win-explorer px=%s "
                     "tooltip=Px hover\n", pxval);
            SHELL_CHECK("tray-update|tray:px|Px2",
                        1, 24, 5, pxneedle,
                        "shell 86 old update keeps px");
            SHELL_CHECK("tray-click|tray:px", 1, 24, 5,
                        "tray-click tray:px "
                        "route=guest-tray "
                        "pending=1 owner=hwnd:9301\n",
                        "shell 86 px tray click routes");
            SHELL_CHECK("tray-update|tray:px|Px2|px:-",
                        1, 24, 5,
                        "tray-updated tray:px tip=Px2 "
                        "hidden=1 icon=win-explorer "
                        "tooltip=Px hover\n",
                        "shell 86 tray px clears exact");
            SHELL_CHECK("tray-remove|tray:px", 1, 24, 4,
                        "tray-removed tray:px",
                        "shell 86 tray px icon removed");
        }
        /* Window attention/flashing (2026-12-24):
         * 14-field flash:1 after max exact Rust,
         * focused/owned/malformed bad-flashing whole,
         * snapshot flash=1, clear remove+re-add. */
        SHELL_CHECK("win|hwnd:9302|chat|ping|0|9302|"
                    "-|top|0|-|0|0|max:0|flash:1",
                    1, 25, 4,
                    "win-added hwnd:9302 group=chat "
                    "rail_surface=9302 flash=1\n",
                    "shell 86 flashing originated");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "win hwnd:9302 group=chat title=ping "
                    "focused=0 surface=9302 flash=1\n",
                    "shell 86 snapshot flashing exact");
        SHELL_CHECK("win|hwnd:9303|a|t|1|9303|-|top|0|"
                    "-|0|0|max:0|flash:1",
                    0, 25, 4, "bad-flashing",
                    "shell 86 focused flash refused");
        SHELL_CHECK("win|hwnd:9303|a|t|0|9303|"
                    "hwnd:9302|owned|0|-|0|0|max:0|"
                    "flash:1",
                    0, 25, 4, "bad-flashing",
                    "shell 86 owned flash refused");
        SHELL_CHECK("win|hwnd:9303|a|t|0|9303|-|top|0|"
                    "-|0|0|max:0|flash:2",
                    0, 25, 4, "bad-flashing",
                    "shell 86 malformed flash refused");
        SHELL_CHECK("win-remove|hwnd:9302", 1, 24, 4,
                    "win-removed hwnd:9302",
                    "shell 86 flashing window removed");
        /* Task-button tooltip (2026-12-24): trailing
         * tooltip:<text|-> after any win form exact
         * Rust, top only, tooltip:-/absent none,
         * malformed/misplaced/non-top bad-win-tooltip
         * whole, snapshot tooltip= last. */
        SHELL_CHECK("win|hwnd:9302|notepad|agent notes - "
                    "Notepad|0|9302|tooltip:agent notes - "
                    "Notepad",
                    1, 25, 4,
                    "win-added hwnd:9302 group=notepad "
                    "rail_surface=9302 "
                    "tooltip=agent notes - Notepad\n",
                    "shell 86 win tooltip originated");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "win hwnd:9302 group=notepad "
                    "title=agent notes - Notepad "
                    "focused=0 surface=9302 "
                    "tooltip=agent notes - Notepad\n",
                    "shell 86 snapshot win tooltip exact");
        SHELL_CHECK("win|hwnd:9303|a|t|0|9303|tooltip: x",
                    0, 25, 4, "bad-win-tooltip",
                    "shell 86 win tooltip malformed refused");
        SHELL_CHECK("win|hwnd:9303|a|t|0|9303|"
                    "hwnd:9302|owned|tooltip:X",
                    0, 25, 4, "bad-win-tooltip",
                    "shell 86 owned win tooltip refused");
        SHELL_CHECK("win|hwnd:9303|a|t|0|9303|"
                    "tooltip:X|hidden:1",
                    0, 25, 4, "bad-win-tooltip",
                    "shell 86 win tooltip misplaced refused");
        SHELL_CHECK("win|hwnd:9303|wordpad|doc|0|9303|"
                    "tooltip:-",
                    1, 26, 4,
                    "win-added hwnd:9303 group=wordpad "
                    "rail_surface=9303\n",
                    "shell 86 win tooltip clear exact");
        SHELL_CHECK("win-remove|hwnd:9302", 1, 25, 4,
                    "win-removed hwnd:9302",
                    "shell 86 win tooltip window removed");
        SHELL_CHECK("win-remove|hwnd:9303", 1, 24, 4,
                    "win-removed hwnd:9303",
                    "shell 86 win tooltip clear removed");
        /* Tray right-click (2026-12-24): tray-context
         * queues kind 8 distinct from kind 7 (both
         * queue, dedup per kind), owner snapshot exact,
         * start/identity markers + stale refuse,
         * snapshot ids tray-context:, remove purges. */
        SHELL_CHECK("tray-add|tray:ctx|Ctx|hwnd:9301"
                    "|uid:7|cb:32769|ver:4",
                    1, 24, 5,
                    "tray-added tray:ctx owner=hwnd:9301 "
                    "uid=7 cb=32769 ver=4\n",
                    "shell 86 tray ctx originated");
        SHELL_CHECK("tray-click|tray:ctx", 1, 24, 5,
                    "tray-click tray:ctx route=guest-tray "
                    "pending=1 owner=hwnd:9301\n",
                    "shell 86 tray ctx left queues");
        SHELL_CHECK("tray-context|tray:ctx", 1, 24, 5,
                    "tray-context tray:ctx route=guest-tray "
                    "pending=2 owner=hwnd:9301\n",
                    "shell 86 tray context queues kind 8");
        SHELL_CHECK("tray-context|tray:ctx", 1, 24, 5,
                    "pending=2",
                    "shell 86 tray context dedup exact");
        SHELL_CHECK("snapshot", 1, 24, 5,
                    "focus-pending count=2 "
                    "ids=[tray:tray:ctx,"
                    "tray-context:tray:ctx]\n",
                    "shell 86 snapshot context ids exact");
        {
            static struct fake_shell_source fs9;
            struct fake_shell_apply fa9;
            char iid[65];
            uint64_t oh = 0;
            uint32_t ou = 0, oc = 0, ov = 0;
            int k7, k8;
            memset(&fs9, 0, sizeof(fs9));
            memset(&fa9, 0, sizeof(fa9));
            fa9.fs = &fs9;
            k7 = seat_shell_drain_intent_ex(iid, sizeof(iid),
                     &oh, &ou, &oc, &ov);
            k8 = seat_shell_drain_intent_ex(iid, sizeof(iid),
                     &oh, &ou, &oc, &ov);
            CHECK(k7 == 7 && k8 == 8 && oh == 9301 &&
                  ou == 7 && oc == 32769 && ov == 4 &&
                  shell_agent_apply_intent_ex(k8, iid, oh,
                      ou, oc, ov, fake_shell_apply_fn,
                      &fa9) == 0 && fa9.last_kind == 8 &&
                  fa9.last_hwnd == 9301,
                  "shell tray context drain+apply exact");
            CHECK(shell_agent_apply_intent_ex(8,
                      "tray:start", 9301, 7, 32769, 4,
                      fake_shell_apply_fn, &fa9) == -1 &&
                  fa9.calls == 1,
                  "shell tray context start never calls");
        }
        SHELL_CHECK("tray-context|tray:start", 0, 24, 5,
                    "marker-tray tray:start",
                    "shell 86 tray context start refused");
        SHELL_CHECK("tray-context|tray:ghost", 0, 24, 5,
                    "stale-tray tray:ghost",
                    "shell 86 tray context stale refused");
        /* Tray double-click (2026-12-24): kind 9
         * distinct, dedup, snapshot ids, drain+apply
         * exact, start marker never calls apply. */
        SHELL_CHECK("tray-dblclick|tray:ctx", 1, 24, 5,
                    "tray-dblclick tray:ctx "
                    "route=guest-tray pending=1 "
                    "owner=hwnd:9301\n",
                    "shell 86 tray dblclick queues kind 9");
        SHELL_CHECK("tray-dblclick|tray:ctx", 1, 24, 5,
                    "pending=1",
                    "shell 86 tray dblclick dedup exact");
        SHELL_CHECK("snapshot", 1, 24, 5,
                    "focus-pending count=1 "
                    "ids=[tray-dblclick:tray:ctx]\n",
                    "shell 86 snapshot dblclick ids exact");
        {
            static struct fake_shell_source fs10;
            struct fake_shell_apply fa10;
            char iid[65];
            uint64_t oh = 0;
            uint32_t ou = 0, oc = 0, ov = 0;
            int k9;
            memset(&fs10, 0, sizeof(fs10));
            memset(&fa10, 0, sizeof(fa10));
            fa10.fs = &fs10;
            k9 = seat_shell_drain_intent_ex(iid,
                     sizeof(iid), &oh, &ou, &oc, &ov);
            CHECK(k9 == 9 && oh == 9301 && ou == 7 &&
                  oc == 32769 && ov == 4 &&
                  shell_agent_apply_intent_ex(k9, iid, oh,
                      ou, oc, ov, fake_shell_apply_fn,
                      &fa10) == 0 && fa10.last_kind == 9 &&
                  fa10.last_hwnd == 9301,
                  "shell tray dblclick drain+apply exact");
            CHECK(shell_agent_apply_intent_ex(9,
                      "tray:start", 9301, 7, 32769, 4,
                      fake_shell_apply_fn, &fa10) == -1 &&
                  fa10.calls == 1,
                  "shell tray dblclick start never calls");
            CHECK(shell_agent_apply_intent_ex(9,
                      "tray:ctx", 0, 7, 32769, 4,
                      fake_shell_apply_fn, &fa10) == -1 &&
                  fa10.calls == 1,
                  "shell tray dblclick no owner refuses");
        }
        SHELL_CHECK("tray-dblclick|tray:start", 0, 24, 5,
                    "marker-tray tray:start",
                    "shell 86 tray dblclick start refused");
        SHELL_CHECK("tray-dblclick|tray:ghost", 0, 24, 5,
                    "stale-tray tray:ghost",
                    "shell 86 tray dblclick stale refused");
        /* Tray middle-click (2026-12-24): kind 10
         * distinct, dedup, snapshot ids, drain+apply
         * exact, start marker never calls apply. */
        SHELL_CHECK("tray-middleclick|tray:ctx", 1, 24, 5,
                    "tray-middleclick tray:ctx "
                    "route=guest-tray pending=1 "
                    "owner=hwnd:9301\n",
                    "shell 86 tray middleclick queues kind 10");
        SHELL_CHECK("tray-middleclick|tray:ctx", 1, 24, 5,
                    "pending=1",
                    "shell 86 tray middleclick dedup exact");
        SHELL_CHECK("snapshot", 1, 24, 5,
                    "focus-pending count=1 "
                    "ids=[tray-middleclick:tray:ctx]\n",
                    "shell 86 snapshot middleclick ids exact");
        {
            static struct fake_shell_source fs11;
            struct fake_shell_apply fa11;
            char iid[65];
            uint64_t oh = 0;
            uint32_t ou = 0, oc = 0, ov = 0;
            int k10;
            memset(&fs11, 0, sizeof(fs11));
            memset(&fa11, 0, sizeof(fa11));
            fa11.fs = &fs11;
            k10 = seat_shell_drain_intent_ex(iid,
                     sizeof(iid), &oh, &ou, &oc, &ov);
            CHECK(k10 == 10 && oh == 9301 && ou == 7 &&
                  oc == 32769 && ov == 4 &&
                  shell_agent_apply_intent_ex(k10, iid, oh,
                      ou, oc, ov, fake_shell_apply_fn,
                      &fa11) == 0 && fa11.last_kind == 10 &&
                  fa11.last_hwnd == 9301,
                  "shell tray middleclick drain+apply exact");
            CHECK(shell_agent_apply_intent_ex(10,
                      "tray:start", 9301, 7, 32769, 4,
                      fake_shell_apply_fn, &fa11) == -1 &&
                  fa11.calls == 1,
                  "shell tray middleclick start never calls");
            CHECK(shell_agent_apply_intent_ex(10,
                      "tray:ctx", 0, 7, 32769, 4,
                      fake_shell_apply_fn, &fa11) == -1 &&
                  fa11.calls == 1,
                  "shell tray middleclick no owner refuses");
        }
        SHELL_CHECK("tray-middleclick|tray:start", 0, 24, 5,
                    "marker-tray tray:start",
                    "shell 86 tray middleclick start refused");
        SHELL_CHECK("tray-middleclick|tray:ghost", 0, 24, 5,
                    "stale-tray tray:ghost",
                    "shell 86 tray middleclick stale refused");
        SHELL_CHECK("tray-remove|tray:ctx", 1, 24, 4,
                    "tray-removed tray:ctx",
                    "shell 86 tray ctx icon removed");
        /* Start choose-side launch (2026-12-24):
         * kind 11 distinct, dedup, snapshot ids,
         * drain exact, apply fails closed (no
         * launcher truth, apply fn never called),
         * host side/marker/bad id refuse whole. */
        SHELL_CHECK("launch|notepad|guest", 1, 24, 4,
                    "launch notepad side=guest "
                    "route=guest-launch pending=1\n",
                    "shell 86 launch queues kind 11");
        SHELL_CHECK("launch|notepad|guest", 1, 24, 4,
                    "pending=1",
                    "shell 86 launch dedup exact");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "focus-pending count=1 "
                    "ids=[launch:notepad]\n",
                    "shell 86 snapshot launch ids exact");
        {
            static struct fake_shell_source fs12;
            struct fake_shell_apply fa12;
            char iid[65];
            int k11;
            memset(&fs12, 0, sizeof(fs12));
            memset(&fa12, 0, sizeof(fa12));
            fa12.fs = &fs12;
            k11 = seat_shell_drain_intent(iid,
                      sizeof(iid));
            CHECK(k11 == 11 &&
                  strcmp(iid, "notepad") == 0 &&
                  shell_agent_apply_intent(k11, iid,
                      fake_shell_apply_fn, &fa12) == -1 &&
                  fa12.calls == 0,
                  "shell launch drain+apply fails closed");
            CHECK(shell_agent_apply_intent(11,
                      "tray:identity",
                      fake_shell_apply_fn, &fa12) == -1 &&
                  fa12.calls == 0,
                  "shell launch marker never calls");
        }
        SHELL_CHECK("launch|notepad|host", 0, 24, 4,
                    "bad-launch-side host",
                    "shell 86 launch host side refused");
        SHELL_CHECK("launch|tray:start|guest", 0, 24, 4,
                    "marker-app tray:start",
                    "shell 86 launch marker refused");
        SHELL_CHECK("launch|Bad Id|guest", 0, 24, 4,
                    "bad-app-id Bad Id",
                    "shell 86 launch bad id refused");
        /* Pinned truth (2026-12-24): host pin queues
         * kind 14 without flipping truth, guest
         * pin-add purges it, unpin queues kind 15,
         * pin-remove purges, refusals exact. */
        SHELL_CHECK("pin|steam", 1, 24, 4,
                    "pin steam route=guest-pin pending=1",
                    "shell 86 pin intent queues");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\npinned []\n",
                    "shell 86 pin intent truth unflipped");
        SHELL_CHECK("pin-add|steam|0", 1, 24, 4,
                    "pin-added steam order=0 pins=1",
                    "shell 86 pin-add truth");
        SHELL_CHECK("pin|steam", 0, 24, 4,
                    "already-pinned steam",
                    "shell 86 pin already refused");
        SHELL_CHECK("pin-add|notepad|0", 0, 24, 4,
                    "duplicate-pin-order 0",
                    "shell 86 pin dup order refused");
        SHELL_CHECK("unpin|steam", 1, 24, 4,
                    "unpin steam route=guest-unpin "
                    "pending=1",
                    "shell 86 unpin intent queues");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\npinned [steam@0]\n",
                    "shell 86 snapshot pinned exact");
        SHELL_CHECK("pin-remove|steam", 1, 24, 4,
                    "pin-removed steam pins=0",
                    "shell 86 pin-remove truth");
        SHELL_CHECK("unpin|steam", 0, 24, 4,
                    "not-pinned steam",
                    "shell 86 unpin not pinned refused");
        /* Toast truth (2026-12-24 guest toast
         * origination): exact host grammar, owner
         * current top, re-add updates in place,
         * stale/bad/bad-owner refuse whole, owner
         * win-remove cascades toast gone. Own win
         * added + removed so counts restore. */
        SHELL_CHECK("win|hwnd:9101|notepad|Toast Owner|0|9101",
                    1, 25, 4, "win-added hwnd:9101",
                    "shell 86 toast owner win added");
        SHELL_CHECK("toast-add|toast:save|hwnd:9101|Saved",
                    1, 25, 4,
                    "toast-added toast:save "
                    "owner=hwnd:9101 toasts=1",
                    "shell 86 toast-add truth");
        SHELL_CHECK("toast-add|toast:save|hwnd:9101|Saved v2",
                    1, 25, 4,
                    "toast-updated toast:save "
                    "owner=hwnd:9101 toasts=1",
                    "shell 86 toast re-add updates");
        SHELL_CHECK("snapshot", 1, 25, 4,
                    "\ntoasts [toast:save@hwnd:9101]\n"
                    "toast toast:save owner=hwnd:9101 "
                    "title=Saved v2\n",
                    "shell 86 snapshot toasts exact");
        SHELL_CHECK("toast-add|toast:Bad|hwnd:9101|X",
                    0, 25, 4, "bad-toast toast:Bad",
                    "shell 86 toast bad slug refused");
        SHELL_CHECK("toast-add|toast:x|hwnd:9999|X",
                    0, 25, 4,
                    "bad-toast-owner hwnd:9999",
                    "shell 86 toast bad owner refused");
        SHELL_CHECK("toast-add|toast:x|hwnd:9101| lead",
                    0, 25, 4, "bad-toast toast:x",
                    "shell 86 toast bad title refused");
        SHELL_CHECK("toast-remove|toast:ghost",
                    0, 25, 4, "stale-toast toast:ghost",
                    "shell 86 toast stale remove refused");
        SHELL_CHECK("win-remove|hwnd:9101", 1, 24, 4,
                    "win-removed hwnd:9101",
                    "shell 86 toast owner win removed");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\ntoasts []\n",
                    "shell 86 toast cascade gone exact");
        /* Jump List truth (2026-12-24): guest jump-add
         * truth, re-add updates in place, host jump|
         * queues kind 16 by key, stale/bad refuse,
         * remove purges intent, snapshot segment +
         * pipe lines exact. */
        SHELL_CHECK("jump-add|wordpad|recent|0|notes.rtf|"
                    "C:\\Users\\mikal\\notes.rtf",
                    1, 24, 4,
                    "jump-added wordpad recent 0 jumps=1",
                    "shell 86 jump-add truth");
        SHELL_CHECK("jump-add|wordpad|recent|0|"
                    "notes v2.rtf|C:\\n2.rtf",
                    1, 24, 4,
                    "jump-updated wordpad recent 0 jumps=1",
                    "shell 86 jump re-add updates");
        SHELL_CHECK("jump|wordpad|recent|0",
                    1, 24, 4,
                    "jump wordpad:recent:0 "
                    "route=guest-jump pending=1",
                    "shell 86 jump intent queues");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\njumps [wordpad:recent:0]\n"
                    "jump wordpad|recent|0|notes v2.rtf|"
                    "C:\\n2.rtf\n",
                    "shell 86 snapshot jumps exact");
        SHELL_CHECK("jump|wordpad|recent|9",
                    0, 24, 4,
                    "stale-jump wordpad recent 9",
                    "shell 86 jump stale refused");
        SHELL_CHECK("jump-add|wordpad|frequent|0|X|C:\\x",
                    0, 24, 4,
                    "bad-jump wordpad frequent 0",
                    "shell 86 jump bad section refused");
        SHELL_CHECK("jump-remove|wordpad|recent|0",
                    1, 24, 4,
                    "jump-removed wordpad recent 0 jumps=0",
                    "shell 86 jump-remove truth");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\njumps []\n",
                    "shell 86 jump remove purges exact");
        /* Unified catalog (2026-12-25 weave, guest C
         * mirror of Rust svc86_catalog_truth): app|
         * originates, re-add updates in place, snapshot
         * apps segment + pipe lines exact, host-claim/
         * bad/stale refuse whole, cap 512. */
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\napps []\n",
                    "shell 86 catalog empty exact");
        SHELL_CHECK("app|notepad|Notepad|notepad|-|"
                    "guest|guest|profile:mikal|"
                    "save:notepad|1",
                    1, 24, 4, "app-added notepad apps=1",
                    "shell 86 app originates");
        SHELL_CHECK("app|steam|Steam|steam|-|guest|"
                    "guest|profile:mikal|save:steam|1",
                    1, 24, 4, "app-added steam apps=2",
                    "shell 86 app second originates");
        SHELL_CHECK("app|notepad|Notepad 2|notepad|-|"
                    "guest|guest|profile:mikal|"
                    "save:notepad|0",
                    1, 24, 4,
                    "app-updated notepad apps=2",
                    "shell 86 app re-add updates in place");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\napps [notepad,steam]\n"
                    "app|notepad|Notepad 2|notepad|-|"
                    "guest|guest|profile:mikal|"
                    "save:notepad|0\n"
                    "app|steam|Steam|steam|-|guest|"
                    "guest|profile:mikal|save:steam|1\n",
                    "shell 86 snapshot apps exact");
        SHELL_CHECK("app|wordpad|WordPad|wordpad|-|"
                    "host|host|profile:mikal|"
                    "save:wordpad|1",
                    0, 24, 4, "shell refusal: bad-sides\n",
                    "shell 86 app host sides refused");
        SHELL_CHECK("app|wordpad|WordPad|wordpad|-|"
                    "guest|host|profile:mikal|"
                    "save:wordpad|1",
                    0, 24, 4,
                    "shell refusal: "
                    "preferred-not-in-sides\n",
                    "shell 86 app preferred refused");
        SHELL_CHECK("app|WordPad|WordPad|wordpad|-|"
                    "guest|guest|profile:mikal|"
                    "save:wordpad|1",
                    0, 24, 4,
                    "shell refusal: bad-id WordPad\n",
                    "shell 86 app bad id refused");
        SHELL_CHECK("app|wordpad|WordPad|wordpad|xyz|"
                    "guest|guest|profile:mikal|"
                    "save:wordpad|1",
                    0, 24, 4,
                    "shell refusal: bad-icon-sha256\n",
                    "shell 86 app bad sha refused");
        SHELL_CHECK("app|wordpad|WordPad|wordpad|-|"
                    "guest|guest|profile:mikal|"
                    "save:wordpad|2",
                    0, 24, 4,
                    "shell refusal: bad-app-record\n",
                    "shell 86 app bad start refused");
        SHELL_CHECK("app|wordpad|WordPad|wordpad|-|"
                    "guest|guest|profile:mikal|"
                    "save:wordpad",
                    0, 24, 4,
                    "shell refusal: bad-app-record\n",
                    "shell 86 app short shape refused");
        SHELL_CHECK("app|wordpad| WordPad|wordpad|-|"
                    "guest|guest|profile:mikal|"
                    "save:wordpad|1",
                    0, 24, 4,
                    "shell refusal: bad-name\n",
                    "shell 86 app edge-space name refused");
        SHELL_CHECK("app|wordpad|WordPad||-|guest|"
                    "guest|profile:mikal|save:wordpad|1",
                    0, 24, 4,
                    "shell refusal: bad-icon-ref\n",
                    "shell 86 app empty icon-ref refused");
        SHELL_CHECK("app-remove|wordpad", 0, 24, 4,
                    "shell refusal: stale-app wordpad\n",
                    "shell 86 app-remove stale refused");
        SHELL_CHECK("app-remove|WordPad", 0, 24, 4,
                    "shell refusal: bad-id WordPad\n",
                    "shell 86 app-remove bad id refused");
        SHELL_CHECK("app-remove|steam|extra", 0, 24, 4,
                    "shell refusal: unknown-record "
                    "app-remove|steam|extra\n",
                    "shell 86 app-remove shape refused");
        SHELL_CHECK("app-remove|steam", 1, 24, 4,
                    "app-removed steam apps=1",
                    "shell 86 app-remove truth");
        {
            /* Cap 512 exact: fill app0..app510 beside
             * notepad, 513th refuses too-many-apps,
             * re-add at cap updates, snapshot carries
             * last pipe line, remove-all restores
             * empty catalog for later legs. */
            char rec[128];
            int ai, cap_ok = 1;
            for (ai = 0; ai < 511 && cap_ok; ai++) {
                snprintf(rec, sizeof(rec),
                         "app|app%d|N|i|-|guest|guest|"
                         "p|s|1", ai);
                n = 0;
                n += ARM_FRAME(SVC_SHELL, 1, rec);
                SERVE();
                cap_ok = rc == 0 &&
                    resp_status(&m) == STATUS_OK &&
                    resp_u32(&m, 1) == 1;
            }
            CHECK(cap_ok, "shell 86 catalog fills 512");
        }
        SHELL_CHECK("app|overflow|N|i|-|guest|guest|"
                    "p|s|1",
                    0, 24, 4,
                    "shell refusal: too-many-apps\n",
                    "shell 86 catalog cap 512 refused");
        SHELL_CHECK("app|app510|N2|i|-|guest|guest|"
                    "p|s|0",
                    1, 24, 4,
                    "app-updated app510 apps=512",
                    "shell 86 catalog re-add at cap");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\napp|app510|N2|i|-|guest|guest|"
                    "p|s|0\n",
                    "shell 86 catalog snapshot at cap");
        {
            char rec[64];
            int ai, rm_ok = 1;
            snprintf(rec, sizeof(rec),
                     "app-remove|notepad");
            n = 0;
            n += ARM_FRAME(SVC_SHELL, 1, rec);
            SERVE();
            rm_ok = rc == 0 &&
                resp_status(&m) == STATUS_OK &&
                resp_u32(&m, 1) == 1;
            for (ai = 0; ai < 511 && rm_ok; ai++) {
                snprintf(rec, sizeof(rec),
                         "app-remove|app%d", ai);
                n = 0;
                n += ARM_FRAME(SVC_SHELL, 1, rec);
                SERVE();
                rm_ok = rc == 0 &&
                    resp_status(&m) == STATUS_OK &&
                    resp_u32(&m, 1) == 1;
            }
            CHECK(rm_ok, "shell 86 catalog removes all");
        }
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\napps []\n",
                    "shell 86 catalog empty restored");
        /* Assoc origination (2026-12-25 weave, guest
         * C mirror of Rust svc86_assoc_truth): assoc|
         * originates, enabled names guest catalog
         * truth, re-add updates in place, snapshot
         * assocs segment + pipe lines exact, bad/
         * stale refuse whole, app-remove cascades. */
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\nassocs []\n",
                    "shell 86 assocs empty exact");
        SHELL_CHECK("assoc|notepad|txt|10|1|text/plain",
                    0, 24, 4,
                    "shell refusal: stale-app notepad\n",
                    "shell 86 assoc enabled unknown app");
        SHELL_CHECK("assoc|ghost|xyz|-5|0|"
                    "application/x-ghost",
                    1, 24, 4,
                    "assoc-added ghost xyz assocs=1",
                    "shell 86 assoc disabled originates");
        SHELL_CHECK("app|notepad|Notepad|notepad|-|"
                    "guest|guest|profile:mikal|"
                    "save:notepad|1",
                    1, 24, 4, "app-added notepad apps=1",
                    "shell 86 assoc app originates");
        SHELL_CHECK("assoc|notepad|txt|10|1|text/plain",
                    1, 24, 4,
                    "assoc-added notepad txt assocs=2",
                    "shell 86 assoc originates");
        SHELL_CHECK("assoc|notepad|log|3|1|text/plain",
                    1, 24, 4,
                    "assoc-added notepad log assocs=3",
                    "shell 86 assoc second originates");
        SHELL_CHECK("assoc|notepad|txt|20|1|text/plain",
                    1, 24, 4,
                    "assoc-updated notepad txt assocs=3",
                    "shell 86 assoc re-add updates");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\nassocs [ghost:xyz,notepad:txt,"
                    "notepad:log]\n"
                    "assoc|ghost|xyz|-5|0|"
                    "application/x-ghost\n"
                    "assoc|notepad|txt|20|1|text/plain\n"
                    "assoc|notepad|log|3|1|text/plain\n",
                    "shell 86 snapshot assocs exact");
        SHELL_CHECK("assoc|notepad|TXT|1|1|text/plain",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc bad ext refused");
        SHELL_CHECK("assoc|notepad|txt|01|1|text/plain",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc leading zero refused");
        SHELL_CHECK("assoc|notepad|txt|-0|1|text/plain",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc minus zero refused");
        SHELL_CHECK("assoc|notepad|txt|1|2|text/plain",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc bad enabled refused");
        SHELL_CHECK("assoc|notepad|txt|1|1|textplain",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc bad mime refused");
        SHELL_CHECK("assoc|Notepad|txt|1|1|text/plain",
                    0, 24, 4,
                    "shell refusal: bad-id Notepad\n",
                    "shell 86 assoc bad id refused");
        SHELL_CHECK("assoc|notepad|txt|1|1",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc short shape refused");
        SHELL_CHECK("assoc-remove|notepad|md",
                    0, 24, 4,
                    "shell refusal: stale-assoc "
                    "notepad md\n",
                    "shell 86 assoc-remove stale refused");
        SHELL_CHECK("assoc-remove|Notepad|txt",
                    0, 24, 4,
                    "shell refusal: bad-id Notepad\n",
                    "shell 86 assoc-remove bad id");
        SHELL_CHECK("assoc-remove|notepad|TXT",
                    0, 24, 4,
                    "shell refusal: bad-assoc-record\n",
                    "shell 86 assoc-remove bad ext");
        SHELL_CHECK("assoc-remove|notepad|txt|extra",
                    0, 24, 4,
                    "shell refusal: unknown-record "
                    "assoc-remove|notepad|txt|extra\n",
                    "shell 86 assoc-remove shape refused");
        SHELL_CHECK("assoc-remove|notepad|log",
                    1, 24, 4,
                    "assoc-removed notepad log assocs=2",
                    "shell 86 assoc-remove truth");
        SHELL_CHECK("app-remove|notepad",
                    1, 24, 4,
                    "app-removed notepad apps=0",
                    "shell 86 assoc cascade app-remove");
        SHELL_CHECK("snapshot", 1, 24, 4,
                    "\nassocs [ghost:xyz]\n"
                    "assoc|ghost|xyz|-5|0|"
                    "application/x-ghost\n",
                    "shell 86 assoc cascade exact");
        SHELL_CHECK("assoc-remove|ghost|xyz",
                    1, 24, 4,
                    "assoc-removed ghost xyz assocs=0",
                    "shell 86 assoc cleanup truth");
        /* Focus/maximize guest flips (2026-12-25
         * weave, C mirror of Rust svc86 focus| /
         * maximize| / unmaximize|): sole focused,
         * minimized clears on focus, flashing stops,
         * max truth flips, refusals whole exact. */
        SHELL_CHECK("win|hwnd:9951|notepad|Flip|0|9951",
                    1, 25, 4, "win-added hwnd:9951",
                    "shell 86 flip win recorded");
        SHELL_CHECK("win|hwnd:9952|g|Owned|0|9952|"
                    "hwnd:9951|owned",
                    1, 26, 4, "win-added hwnd:9952",
                    "shell 86 flip owned recorded");
        SHELL_CHECK("focus|", 0, 26, 4,
                    "shell refusal: empty-id\n",
                    "shell 86 focus empty id");
        SHELL_CHECK("focus|hwnd:9999", 0, 26, 4,
                    "shell refusal: stale-window "
                    "hwnd:9999\n",
                    "shell 86 focus stale refused");
        SHELL_CHECK("focus|hwnd:9951", 1, 26, 4,
                    "shell verb=focus\n"
                    "focus hwnd:9951 focused=1\n",
                    "shell 86 focus flip truth");
        SHELL_CHECK("focus|hwnd:9951", 0, 26, 4,
                    "shell refusal: already-focused "
                    "hwnd:9951\n",
                    "shell 86 focus already refused");
        SHELL_CHECK("minimize|hwnd:9951", 1, 26, 4,
                    "minimize hwnd:9951 min=1",
                    "shell 86 flip minimize truth");
        SHELL_CHECK("maximize|hwnd:9951", 0, 26, 4,
                    "shell refusal: already-minimized "
                    "hwnd:9951\n",
                    "shell 86 maximize minimized refused");
        SHELL_CHECK("focus|hwnd:9951", 1, 26, 4,
                    "focus hwnd:9951 focused=1",
                    "shell 86 focus restores minimized");
        SHELL_CHECK("maximize|hwnd:9951", 1, 26, 4,
                    "shell verb=maximize\n"
                    "maximize hwnd:9951 max=1\n",
                    "shell 86 maximize flip truth");
        SHELL_CHECK("maximize|hwnd:9951", 0, 26, 4,
                    "shell refusal: already-maximized "
                    "hwnd:9951\n",
                    "shell 86 maximize already refused");
        SHELL_CHECK("unmaximize|hwnd:9951", 1, 26, 4,
                    "shell verb=unmaximize\n"
                    "unmaximize hwnd:9951 max=0\n",
                    "shell 86 unmaximize flip truth");
        SHELL_CHECK("unmaximize|hwnd:9951", 0, 26, 4,
                    "shell refusal: not-restorable "
                    "hwnd:9951\n",
                    "shell 86 unmaximize plain refused");
        SHELL_CHECK("maximize|hwnd:9952", 0, 26, 4,
                    "shell refusal: not-task-window "
                    "hwnd:9952\n",
                    "shell 86 maximize owned refused");
        SHELL_CHECK("unmaximize|hwnd:9999", 0, 26, 4,
                    "shell refusal: stale-window "
                    "hwnd:9999\n",
                    "shell 86 unmaximize stale refused");
        SHELL_CHECK("focus|hwnd:9951|extra", 0, 26, 4,
                    "shell refusal: unknown-record "
                    "focus|hwnd:9951|extra\n",
                    "shell 86 focus shape refused");
        SHELL_CHECK("snapshot", 1, 26, 4,
                    "hwnd:9951",
                    "shell 86 flip snapshot paints");
        /* Fullscreen guest flip (2026-12-25 weave):
         * fs= truth flips in place, snapshot fs=1
         * after flash order, refusals whole exact,
         * malformed fs field bad-fullscreen. */
        SHELL_CHECK("unfullscreen|hwnd:9951", 0, 26, 4,
                    "shell refusal: not-fullscreen "
                    "hwnd:9951\n",
                    "shell 86 unfullscreen plain refused");
        SHELL_CHECK("fullscreen|hwnd:9951", 1, 26, 4,
                    "shell verb=fullscreen\n"
                    "fullscreen hwnd:9951 fs=1\n",
                    "shell 86 fullscreen flip truth");
        SHELL_CHECK("fullscreen|hwnd:9951", 0, 26, 4,
                    "shell refusal: already-fullscreen "
                    "hwnd:9951\n",
                    "shell 86 fullscreen already refused");
        SHELL_CHECK("snapshot", 1, 26, 4,
                    "surface=9951 fs=1\n",
                    "shell 86 snapshot fs truth");
        SHELL_CHECK("fullscreen|hwnd:9952", 0, 26, 4,
                    "shell refusal: not-task-window "
                    "hwnd:9952\n",
                    "shell 86 fullscreen owned refused");
        SHELL_CHECK("minimize|hwnd:9951", 1, 26, 4,
                    "minimize hwnd:9951 min=1",
                    "shell 86 minimize clears fs");
        SHELL_CHECK("fullscreen|hwnd:9951", 0, 26, 4,
                    "shell refusal: already-minimized "
                    "hwnd:9951\n",
                    "shell 86 fullscreen min refused");
        SHELL_CHECK("restore|hwnd:9951", 1, 26, 4,
                    "restore hwnd:9951 min=0",
                    "shell 86 restore after fs clear");
        SHELL_CHECK("win|hwnd:9953|game|Game|1|9953|"
                    "-|top|0|0,0,1920,1080|0|0|max:0|"
                    "flash:0|fs:1",
                    1, 27, 4,
                    "win-added hwnd:9953 group=game "
                    "rail_surface=9953 geom=0,0,1920,1080 "
                    "fs=1\n",
                    "shell 86 fs win truth added");
        SHELL_CHECK("win|hwnd:9954|g|T|0|9954|-|top|0|"
                    "-|0|0|max:0|flash:0|fs:2",
                    0, 27, 4,
                    "shell refusal: bad-fullscreen\n",
                    "shell 86 malformed fs refused");
        SHELL_CHECK("win|hwnd:9954|g|T|0|9954|"
                    "hwnd:9951|owned|0|-|0|0|max:0|"
                    "flash:0|fs:1",
                    0, 27, 4,
                    "shell refusal: bad-fullscreen\n",
                    "shell 86 owned fs refused");
        SHELL_CHECK("win|hwnd:9954|g|T|0|9954|-|top|0|"
                    "-|0|1|max:0|flash:0|fs:1",
                    0, 27, 4,
                    "shell refusal: bad-fullscreen\n",
                    "shell 86 minimized fs refused");
        SHELL_CHECK("unfullscreen|hwnd:9953", 1, 27, 4,
                    "shell verb=unfullscreen\n"
                    "unfullscreen hwnd:9953 fs=0\n",
                    "shell 86 unfullscreen flip truth");
        SHELL_CHECK("win-remove|hwnd:9953", 1, 26, 4,
                    "win-removed hwnd:9953",
                    "shell 86 fs win cleanup");
        SHELL_CHECK("win-remove|hwnd:9951", 1, 25, 4,
                    "win-removed hwnd:9951",
                    "shell 86 flip win cleanup");
        SHELL_CHECK("win-remove|hwnd:9952", 1, 24, 4,
                    "win-removed hwnd:9952",
                    "shell 86 flip owned cleanup");
        /* Guest launcher truth (2026-12-24): poll
         * registers Start enumeration entries, id from
         * target exe basename exact; exact duplicate
         * dedupes, conflicting duplicate / relative
         * target skip counted; kind 11 apply launches
         * the exact registered target/args/workdir,
         * unknown/marker/bad/stale refuse uncalled;
         * refused poll clears the registry. */
        {
            static struct shell_agent agl;
            static struct fake_shell_source fsl;
            static struct capture_sink capl;
            struct fake_shell_launch fl;
            struct shell_agent_result resl;
            shell_agent_init(&agl);
            memset(&fsl, 0, sizeof(fsl));
            memset(&capl, 0, sizeof(capl));
            memset(&fl, 0, sizeof(fl));
            snprintf(fsl.ident.sid, sizeof(fsl.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fsl.ident.session = 1;
            snprintf(fsl.ident.profile,
                     sizeof(fsl.ident.profile),
                     "C:\\Users\\mikal");
            fake_shell_launch_entry(
                &fsl, "Notepad",
                "C:\\Windows\\System32\\notepad.exe", "",
                "C:\\Users\\mikal");
            /* user+common exact duplicate dedupes */
            fake_shell_launch_entry(
                &fsl, "Notepad",
                "C:\\Windows\\System32\\notepad.exe", "",
                "C:\\Users\\mikal");
            /* conflicting same-id keeps first */
            fake_shell_launch_entry(
                &fsl, "Notepad 2",
                "C:\\Other\\notepad.exe", "/x", "");
            fake_shell_launch_entry(
                &fsl, "Steam",
                "C:\\Program Files (x86)\\Steam\\steam.exe",
                "-silent", "C:\\Program Files (x86)\\Steam");
            /* relative target never registers */
            fake_shell_launch_entry(&fsl, "Rel",
                                    "notepad.exe", "", "");
            CHECK(shell_agent_poll(&agl, fake_shell_read,
                      &fsl, capture_sink_fn, &capl,
                      &resl) == 0 &&
                  resl.launch_registered == 2 &&
                  resl.launch_skipped == 3 &&
                  agl.nlaunch == 2 &&
                  strcmp(agl.launch[0].id, "notepad") == 0 &&
                  strcmp(agl.launch[1].id, "steam") == 0,
                  "shell launch registry exact dedup skip");
            CHECK(shell_agent_apply_launch(
                      &agl, "notepad",
                      fake_shell_launch_fn, &fl) == 0 &&
                  fl.calls == 1 &&
                  strcmp(fl.target,
                         "C:\\Windows\\System32\\"
                         "notepad.exe") == 0 &&
                  fl.args[0] == '\0' &&
                  strcmp(fl.workdir,
                         "C:\\Users\\mikal") == 0,
                  "shell launch apply exact target");
            CHECK(shell_agent_apply_launch(
                      &agl, "steam", fake_shell_launch_fn,
                      &fl) == 0 &&
                  fl.calls == 2 &&
                  strcmp(fl.args, "-silent") == 0,
                  "shell launch apply exact args");
            CHECK(shell_agent_apply_launch(
                      &agl, "nosuchapp",
                      fake_shell_launch_fn, &fl) == -1 &&
                  shell_agent_apply_launch(
                      &agl, "tray:start",
                      fake_shell_launch_fn, &fl) == -1 &&
                  shell_agent_apply_launch(
                      &agl, "Bad Id",
                      fake_shell_launch_fn, &fl) == -1 &&
                  fl.calls == 2,
                  "shell launch unknown marker bad refuse");
            /* Shortcut removed: re-poll, stale refuses. */
            fsl.nlaunch = 1; /* only notepad entry left */
            capl.text[0] = '\0'; capl.calls = 0;
            CHECK(shell_agent_poll(&agl, fake_shell_read,
                      &fsl, capture_sink_fn, &capl,
                      &resl) == 0 &&
                  resl.launch_registered == 1 &&
                  shell_agent_apply_launch(
                      &agl, "steam", fake_shell_launch_fn,
                      &fl) == -1 &&
                  fl.calls == 2,
                  "shell launch stale refuses after repoll");
            /* Overflow count skips counted, poll lands. */
            fsl.nlaunch_report = SHELL_AGENT_MAX_LAUNCH + 5;
            capl.text[0] = '\0'; capl.calls = 0;
            CHECK(shell_agent_poll(&agl, fake_shell_read,
                      &fsl, capture_sink_fn, &capl,
                      &resl) == 0 &&
                  resl.launch_registered ==
                      SHELL_AGENT_MAX_LAUNCH &&
                  resl.launch_skipped == 5,
                  "shell launch overflow counted exact");
            fsl.nlaunch_report = 0;
            /* Refused poll clears registry fail-closed. */
            fsl.ident.session = 0;
            CHECK(shell_agent_poll(&agl, fake_shell_read,
                      &fsl, capture_sink_fn, &capl,
                      &resl) == 1 &&
                  agl.nlaunch == 0 &&
                  shell_agent_apply_launch(
                      &agl, "notepad",
                      fake_shell_launch_fn, &fl) == -1 &&
                  fl.calls == 2,
                  "shell launch refused poll clears registry");
        }
        /* Pinned origination + apply (2026-12-24):
         * Start+pinned duplicate merges, pinned-only
         * registers, poll originates pin-add after
         * markers, kind 14/15 apply exact, repoll
         * gone originates pin-remove. */
        {
            static struct shell_agent agp;
            static struct fake_shell_source fsp;
            static struct capture_sink capp;
            struct fake_shell_pin fp;
            struct shell_agent_result resp;
            shell_agent_init(&agp);
            memset(&fsp, 0, sizeof(fsp));
            memset(&capp, 0, sizeof(capp));
            memset(&fp, 0, sizeof(fp));
            snprintf(fsp.ident.sid, sizeof(fsp.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fsp.ident.session = 1;
            snprintf(fsp.ident.profile,
                     sizeof(fsp.ident.profile),
                     "C:\\Users\\mikal");
            fake_shell_launch_entry(
                &fsp, "Notepad",
                "C:\\Windows\\System32\\notepad.exe", "",
                "C:\\Users\\mikal");
            fake_shell_launch_entry(
                &fsp, "Notepad",
                "C:\\Windows\\System32\\notepad.exe", "",
                "C:\\Users\\mikal");
            fsp.launch[1].pinned = 1;
            fsp.launch[1].pin_order = 1;
            fake_shell_launch_entry(
                &fsp, "WordPad",
                "C:\\Windows\\System32\\wordpad.exe", "",
                "C:\\Users\\mikal");
            fsp.launch[2].pinned = 1;
            fsp.launch[2].pin_order = 0;
            CHECK(shell_agent_poll(&agp, fake_shell_read,
                      &fsp, capture_sink_fn, &capp,
                      &resp) == 0 &&
                  resp.pins_registered == 2 &&
                  agp.nprev_pin == 2 &&
                  strstr(capp.text,
                         "pin-add|notepad|1\n") &&
                  strstr(capp.text,
                         "pin-add|wordpad|0\n"),
                  "shell pinned origination exact");
            CHECK(shell_agent_apply_pin(
                      &agp, SHELL_AGENT_INTENT_UNPIN,
                      "notepad", fake_shell_pin_fn,
                      &fp) == 0 &&
                  fp.calls == 1 &&
                  fp.last_kind ==
                      SHELL_AGENT_INTENT_UNPIN &&
                  strcmp(fp.target,
                         "C:\\Windows\\System32\\"
                         "notepad.exe") == 0,
                  "shell unpin apply exact target");
            CHECK(shell_agent_apply_pin(
                      &agp, SHELL_AGENT_INTENT_PIN,
                      "notepad", fake_shell_pin_fn,
                      &fp) == -1 &&
                  shell_agent_apply_pin(
                      &agp, SHELL_AGENT_INTENT_PIN,
                      "nosuchapp", fake_shell_pin_fn,
                      &fp) == -1 &&
                  shell_agent_apply_pin(
                      &agp, SHELL_AGENT_INTENT_UNPIN,
                      "steam", fake_shell_pin_fn,
                      &fp) == -1 &&
                  shell_agent_apply_pin(
                      &agp, SHELL_AGENT_INTENT_PIN,
                      "tray:start", fake_shell_pin_fn,
                      &fp) == -1 &&
                  fp.calls == 1,
                  "shell pin already unknown marker refuse");
            /* Pin gone next poll: pin-remove exact. */
            fsp.launch[1].pinned = 0;
            capp.text[0] = '\0'; capp.calls = 0;
            CHECK(shell_agent_poll(&agp, fake_shell_read,
                      &fsp, capture_sink_fn, &capp,
                      &resp) == 0 &&
                  resp.pins_registered == 1 &&
                  strstr(capp.text,
                         "pin-remove|notepad\n") &&
                  agp.nprev_pin == 1,
                  "shell pin-remove origination exact");
            CHECK(shell_agent_apply_pin(
                      &agp, SHELL_AGENT_INTENT_PIN,
                      "notepad", fake_shell_pin_fn,
                      &fp) == 0 &&
                  fp.calls == 2 &&
                  fp.last_kind == SHELL_AGENT_INTENT_PIN,
                  "shell pin apply exact");
        }
        /* Guest toast origination (2026-12-24): fake
         * notification source originates toast-add
         * exact host grammar after identity/profile
         * markers, unchanged repoll silent, title
         * change re-adds, gone + owner gone sends
         * toast-remove before win-remove, bad slug /
         * dangling owner / empty title refuse whole
         * poll zero records. */
        {
            static struct shell_agent agt;
            static struct fake_shell_source fst;
            static struct capture_sink capt;
            struct shell_agent_result rest;
            const char *tpos, *ipos, *rpos, *wpos;
            shell_agent_init(&agt);
            memset(&fst, 0, sizeof(fst));
            memset(&capt, 0, sizeof(capt));
            snprintf(fst.ident.sid, sizeof(fst.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fst.ident.session = 1;
            fst.ident.start_present = 1;
            snprintf(fst.ident.profile,
                     sizeof(fst.ident.profile),
                     "C:\\Users\\mikal");
            fake_shell_win(&fst, 9101, "notepad.exe",
                           "notes - Notepad", 1);
            fst.ntoasts = 1;
            snprintf(fst.toast[0].id,
                     sizeof(fst.toast[0].id),
                     "toast:save");
            fst.toast[0].owner_hwnd = 9101;
            snprintf(fst.toast[0].title,
                     sizeof(fst.toast[0].title),
                     "Saved");
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 0 &&
                  rest.toasts_registered == 1 &&
                  agt.nprev_toast == 1 &&
                  strstr(capt.text,
                      "toast-add|toast:save|hwnd:9101|"
                      "Saved\n") != NULL,
                  "shell toast origination exact");
            ipos = strstr(capt.text, "tray:identity");
            tpos = strstr(capt.text, "toast-add|");
            CHECK(ipos && tpos && ipos < tpos &&
                  strstr(capt.text,
                      "tray:profile") < tpos,
                  "shell toast after identity markers");
            capt.text[0] = '\0'; capt.calls = 0;
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 0 && capt.calls == 0,
                  "shell toast unchanged repoll silent");
            snprintf(fst.toast[0].title,
                     sizeof(fst.toast[0].title),
                     "Saved v2");
            capt.text[0] = '\0'; capt.calls = 0;
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 0 && capt.calls == 1 &&
                  strstr(capt.text,
                      "toast-add|toast:save|hwnd:9101|"
                      "Saved v2\n") != NULL,
                  "shell toast change re-add exact");
            /* Toast + owner gone same poll: remove
             * rides before win-remove exact. */
            fst.ntoasts = 0;
            fst.nwins = 0;
            capt.text[0] = '\0'; capt.calls = 0;
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 0 &&
                  agt.nprev_toast == 0 &&
                  (rpos = strstr(capt.text,
                      "toast-remove|toast:save\n")) &&
                  (wpos = strstr(capt.text,
                      "win-remove|hwnd:9101\n")) &&
                  rpos < wpos,
                  "shell toast-remove before win-remove");
            /* Bad slug refuses whole, zero records. */
            fake_shell_win(&fst, 9101, "notepad.exe",
                           "notes - Notepad", 1);
            fst.ntoasts = 1;
            snprintf(fst.toast[0].id,
                     sizeof(fst.toast[0].id),
                     "toast:Bad");
            capt.text[0] = '\0'; capt.calls = 0;
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 1 && capt.calls == 0,
                  "shell toast bad slug refuses whole");
            /* Dangling owner refuses whole. */
            snprintf(fst.toast[0].id,
                     sizeof(fst.toast[0].id),
                     "toast:save");
            fst.toast[0].owner_hwnd = 9999;
            capt.text[0] = '\0'; capt.calls = 0;
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 1 && capt.calls == 0,
                  "shell toast dangling owner refuses");
            /* Empty title refuses whole. */
            fst.toast[0].owner_hwnd = 9101;
            fst.toast[0].title[0] = '\0';
            capt.text[0] = '\0'; capt.calls = 0;
            CHECK(shell_agent_poll(&agt, fake_shell_read,
                      &fst, capture_sink_fn, &capt,
                      &rest) == 1 && capt.calls == 0,
                  "shell toast empty title refuses");
        }
        /* Guest Jump List origination (2026-12-24):
         * fake destination source originates jump-add
         * exact after identity/profile markers,
         * unchanged repoll silent, label change
         * re-adds, gone originates jump-remove, bad
         * section / dup key refuse whole poll; kind
         * 16 apply executes originated target by key,
         * stale key refuses fn uncalled. */
        {
            static struct shell_agent agj;
            static struct fake_shell_source fsj;
            static struct capture_sink capj;
            struct shell_agent_result resj;
            struct fake_shell_jump fj;
            shell_agent_init(&agj);
            memset(&fsj, 0, sizeof(fsj));
            memset(&capj, 0, sizeof(capj));
            memset(&fj, 0, sizeof(fj));
            snprintf(fsj.ident.sid,
                     sizeof(fsj.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fsj.ident.session = 1;
            fsj.ident.start_present = 1;
            snprintf(fsj.ident.profile,
                     sizeof(fsj.ident.profile),
                     "C:\\Users\\mikal");
            fake_shell_win(&fsj, 9201, "wordpad.exe",
                           "notes - WordPad", 1);
            fsj.njumps = 1;
            snprintf(fsj.jump[0].app,
                     sizeof(fsj.jump[0].app), "wordpad");
            snprintf(fsj.jump[0].section,
                     sizeof(fsj.jump[0].section),
                     "recent");
            fsj.jump[0].order = 0;
            snprintf(fsj.jump[0].label,
                     sizeof(fsj.jump[0].label),
                     "notes.rtf");
            snprintf(fsj.jump[0].target,
                     sizeof(fsj.jump[0].target),
                     "C:\\Users\\mikal\\notes.rtf");
            CHECK(shell_agent_poll(&agj, fake_shell_read,
                      &fsj, capture_sink_fn, &capj,
                      &resj) == 0 &&
                  resj.jumps_registered == 1 &&
                  agj.nprev_jump == 1 &&
                  strstr(capj.text,
                      "jump-add|wordpad|recent|0|"
                      "notes.rtf|"
                      "C:\\Users\\mikal\\notes.rtf\n")
                      != NULL &&
                  strstr(capj.text, "tray:identity") <
                      strstr(capj.text, "jump-add|"),
                  "shell jump origination exact");
            capj.text[0] = '\0'; capj.calls = 0;
            CHECK(shell_agent_poll(&agj, fake_shell_read,
                      &fsj, capture_sink_fn, &capj,
                      &resj) == 0 && capj.calls == 0,
                  "shell jump unchanged repoll silent");
            CHECK(shell_agent_apply_jump(
                      &agj, "wordpad:recent:0",
                      fake_shell_jump_fn, &fj) == 0 &&
                  fj.calls == 1 &&
                  strcmp(fj.target,
                      "C:\\Users\\mikal\\notes.rtf") == 0 &&
                  shell_agent_apply_jump(
                      &agj, "wordpad:recent:9",
                      fake_shell_jump_fn, &fj) == -1 &&
                  fj.calls == 1,
                  "shell jump kind16 apply exact");
            fsj.njumps = 0;
            capj.text[0] = '\0'; capj.calls = 0;
            CHECK(shell_agent_poll(&agj, fake_shell_read,
                      &fsj, capture_sink_fn, &capj,
                      &resj) == 0 &&
                  agj.nprev_jump == 0 &&
                  strstr(capj.text,
                      "jump-remove|wordpad|recent|0\n")
                      != NULL,
                  "shell jump-remove exact");
            fsj.njumps = 1;
            snprintf(fsj.jump[0].section,
                     sizeof(fsj.jump[0].section),
                     "bogus");
            capj.text[0] = '\0'; capj.calls = 0;
            CHECK(shell_agent_poll(&agj, fake_shell_read,
                      &fsj, capture_sink_fn, &capj,
                      &resj) == 1 && capj.calls == 0,
                  "shell jump bad section refuses whole");
        }
        /* Catalog+assoc live origination (2026-12-25):
         * launch registry truth originates app| exact
         * after identity/profile markers, assoc set
         * originates assoc| after its app, unchanged
         * repoll silent, name/prio change re-adds,
         * gone sends assoc-remove before app-remove,
         * enabled assoc naming no catalog app / bad
         * mime / dup key refuse whole poll zero
         * records, disabled may name none. Closed
         * loop into seat truth proves seat accepts. */
        {
            static struct shell_agent agc;
            static struct fake_shell_source fsc;
            static struct capture_sink capc;
            struct shell_agent_result resc;
            shell_agent_init(&agc);
            memset(&fsc, 0, sizeof(fsc));
            memset(&capc, 0, sizeof(capc));
            snprintf(fsc.ident.sid, sizeof(fsc.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fsc.ident.session = 1;
            fsc.ident.start_present = 1;
            snprintf(fsc.ident.profile,
                     sizeof(fsc.ident.profile),
                     "C:\\Users\\mikal");
            fake_shell_launch_entry(
                &fsc, "CatalogPad",
                "C:\\Apps\\catalogpad.exe", "",
                "C:\\Users\\mikal");
            fsc.launch[0].start = 1;
            fake_shell_launch_entry(
                &fsc, "PinnedOnly",
                "C:\\Apps\\pinnedonly.exe", "",
                "C:\\Users\\mikal");
            fsc.launch[1].pinned = 1;
            fsc.launch[1].pin_order = 0;
            fsc.nassocs = 1;
            snprintf(fsc.assoc[0].app,
                     sizeof(fsc.assoc[0].app),
                     "catalogpad");
            snprintf(fsc.assoc[0].ext,
                     sizeof(fsc.assoc[0].ext), "txt");
            fsc.assoc[0].prio = 10;
            fsc.assoc[0].enabled = 1;
            snprintf(fsc.assoc[0].mime,
                     sizeof(fsc.assoc[0].mime),
                     "text/plain");
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 0 &&
                  resc.apps_registered == 2 &&
                  resc.assocs_registered == 1 &&
                  agc.nprev_app == 2 &&
                  agc.nprev_assoc == 1 &&
                  strstr(capc.text,
                      "app|catalogpad|CatalogPad|"
                      "catalogpad|-|guest|guest|"
                      "C:\\Users\\mikal|save:catalogpad|1\n")
                      != NULL &&
                  strstr(capc.text,
                      "app|pinnedonly|PinnedOnly|"
                      "pinnedonly|-|guest|guest|"
                      "C:\\Users\\mikal|save:pinnedonly|0\n")
                      != NULL &&
                  strstr(capc.text,
                      "assoc|catalogpad|txt|10|1|"
                      "text/plain\n") != NULL &&
                  strstr(capc.text, "tray:identity") <
                      strstr(capc.text, "app|catalogpad|") &&
                  strstr(capc.text, "app|catalogpad|") <
                      strstr(capc.text,
                             "assoc|catalogpad|"),
                  "shell catalog assoc origination exact");
            capc.text[0] = '\0'; capc.calls = 0;
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 0 && capc.calls == 0,
                  "shell catalog assoc repoll silent");
            snprintf(fsc.launch[0].name,
                     sizeof(fsc.launch[0].name),
                     "CatalogPad 2");
            fsc.assoc[0].prio = 20;
            capc.text[0] = '\0'; capc.calls = 0;
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 0 && capc.calls == 2 &&
                  strstr(capc.text,
                      "app|catalogpad|CatalogPad 2|")
                      != NULL &&
                  strstr(capc.text,
                      "assoc|catalogpad|txt|20|1|")
                      != NULL,
                  "shell catalog assoc update re-adds");
            fsc.nlaunch = 0;
            fsc.nassocs = 0;
            capc.text[0] = '\0'; capc.calls = 0;
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 0 &&
                  agc.nprev_app == 0 &&
                  agc.nprev_assoc == 0 &&
                  strstr(capc.text,
                      "assoc-remove|catalogpad|txt\n")
                      != NULL &&
                  strstr(capc.text,
                      "assoc-remove|catalogpad|txt") <
                      strstr(capc.text,
                             "app-remove|catalogpad\n") &&
                  strstr(capc.text,
                      "app-remove|pinnedonly\n") != NULL,
                  "shell catalog assoc remove order exact");
            /* Enabled assoc naming no catalog app
             * refuses whole, zero records. */
            fsc.nassocs = 1;
            capc.text[0] = '\0'; capc.calls = 0;
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 1 && capc.calls == 0,
                  "shell assoc enabled stale app refuses");
            /* Disabled may name none, originates exact;
             * bad mime then refuses whole. */
            fsc.assoc[0].enabled = 0;
            capc.text[0] = '\0'; capc.calls = 0;
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 0 &&
                  strstr(capc.text,
                      "assoc|catalogpad|txt|20|0|"
                      "text/plain\n") != NULL,
                  "shell assoc disabled none originates");
            snprintf(fsc.assoc[0].mime,
                     sizeof(fsc.assoc[0].mime), "badmime");
            capc.text[0] = '\0'; capc.calls = 0;
            CHECK(shell_agent_poll(&agc, fake_shell_read,
                      &fsc, capture_sink_fn, &capc,
                      &resc) == 1 && capc.calls == 0,
                  "shell assoc bad mime refuses whole");
            /* Closed loop: agent records land in seat
             * truth exact, gone poll removes exact. */
            {
                static struct shell_agent agd;
                static struct fake_shell_source fsd;
                struct shell_agent_result resd;
                shell_agent_init(&agd);
                /* Markers already seat truth from
                 * earlier legs: seed last-accepted
                 * marker prev exact, no re-add. */
                agd.start_present = 1;
                agd.identity_present = 1;
                snprintf(agd.identity_tip,
                         sizeof(agd.identity_tip),
                         "sid=S-1-5-21-111-222-333-1001"
                         " session=1");
                agd.profile_present = 1;
                snprintf(agd.profile_tip,
                         sizeof(agd.profile_tip),
                         "C:\\Users\\mikal");
                memset(&fsd, 0, sizeof(fsd));
                snprintf(fsd.ident.sid,
                         sizeof(fsd.ident.sid),
                         "S-1-5-21-111-222-333-1001");
                fsd.ident.session = 1;
                fsd.ident.start_present = 1;
                snprintf(fsd.ident.profile,
                         sizeof(fsd.ident.profile),
                         "C:\\Users\\mikal");
                fake_shell_launch_entry(
                    &fsd, "SeatPad",
                    "C:\\Apps\\seatpad.exe", "",
                    "C:\\Users\\mikal");
                fsd.launch[0].start = 1;
                fsd.nassocs = 1;
                snprintf(fsd.assoc[0].app,
                         sizeof(fsd.assoc[0].app),
                         "seatpad");
                snprintf(fsd.assoc[0].ext,
                         sizeof(fsd.assoc[0].ext), "rtx");
                fsd.assoc[0].prio = 5;
                fsd.assoc[0].enabled = 1;
                snprintf(fsd.assoc[0].mime,
                         sizeof(fsd.assoc[0].mime),
                         "text/x-seatpad");
                CHECK(shell_agent_poll(&agd,
                          fake_shell_read, &fsd,
                          seat_sink, NULL, &resd) == 0 &&
                      resd.refused == 0 &&
                      resd.apps_registered == 1 &&
                      resd.assocs_registered == 1 &&
                      seat_shell_apply(
                          "assoc|seatpad|rtx|5|1|"
                          "text/x-seatpad") == 1,
                      "shell catalog assoc seat closed loop");
                fsd.nlaunch = 0;
                fsd.nassocs = 0;
                CHECK(shell_agent_poll(&agd,
                          fake_shell_read, &fsd,
                          seat_sink, NULL, &resd) == 0 &&
                      resd.refused == 0 &&
                      agd.nprev_app == 0 &&
                      agd.nprev_assoc == 0 &&
                      seat_shell_apply(
                          "app-remove|seatpad") == 0,
                      "shell catalog assoc seat remove loop");
            }
        }
        /* Assoc mapper (2026-12-25 UserChoice/ProgId):
         * quoted + unquoted command exe derives catalog
         * id exact, ext/mime lowercased; unmapped app,
         * nameless launch entry, bad mime/ext, non-exe
         * command all skip (never invented). */
        {
            struct shell_agent_launch ml[2];
            struct shell_agent_assoc mo;
            memset(ml, 0, sizeof(ml));
            snprintf(ml[0].name, sizeof(ml[0].name),
                     "MapPad");
            snprintf(ml[0].target, sizeof(ml[0].target),
                     "C:\\Apps\\MapPad.exe");
            snprintf(ml[1].target, sizeof(ml[1].target),
                     "C:\\Apps\\nameless.exe");
            CHECK(shell_agent_assoc_map(
                      ".TXT",
                      "\"C:\\Apps\\MapPad.exe\" \"%1\"",
                      "Text/Plain", ml, 2, &mo) == 1 &&
                  strcmp(mo.app, "mappad") == 0 &&
                  strcmp(mo.ext, "txt") == 0 &&
                  mo.prio == 0 && mo.enabled == 1 &&
                  strcmp(mo.mime, "text/plain") == 0,
                  "shell assoc map quoted exact");
            CHECK(shell_agent_assoc_map(
                      "log",
                      "C:\\Program Files\\MapPad.exe %1",
                      "text/plain", ml, 2, &mo) == 1 &&
                  strcmp(mo.app, "mappad") == 0 &&
                  strcmp(mo.ext, "log") == 0,
                  "shell assoc map unquoted exact");
            CHECK(shell_agent_assoc_map(
                      ".txt", "\"C:\\Apps\\other.exe\" %1",
                      "text/plain", ml, 2, &mo) == 0 &&
                  shell_agent_assoc_map(
                      ".txt",
                      "\"C:\\Apps\\nameless.exe\" %1",
                      "text/plain", ml, 2, &mo) == 0 &&
                  shell_agent_assoc_map(
                      ".txt",
                      "\"C:\\Apps\\MapPad.exe\" %1",
                      "badmime", ml, 2, &mo) == 0 &&
                  shell_agent_assoc_map(
                      ".t|t",
                      "\"C:\\Apps\\MapPad.exe\" %1",
                      "text/plain", ml, 2, &mo) == 0 &&
                  shell_agent_assoc_map(
                      ".txt", "rundll32 shell32.dll,Open",
                      "text/plain", ml, 2, &mo) == 0,
                  "shell assoc map skips unmapped bad");
        }
        /* Jump app-id mapping + DestList parse
         * (2026-12-25 AutomaticDestinations): published
         * Notepad x64/x86 AppIDs map through the
         * System/SystemX86 known-folder candidates to
         * catalog id notepad; Program Files + raw-path
         * forms map exact; unmapped/bad/nameless skip.
         * DestList v3 pinned+recent and v1 recent parse
         * exact; truncated/bad-version/trailing refuse
         * whole; empty stream zero ok. */
        {
            struct shell_agent_launch jl[4];
            char japp[65];
            static unsigned char dl[1024];
            struct shell_agent_jump jo[4];
            uint32_t jn = 99, dp;
            memset(jl, 0, sizeof(jl));
            snprintf(jl[0].name, sizeof(jl[0].name),
                     "Notepad");
            snprintf(jl[0].target, sizeof(jl[0].target),
                     "C:\\Windows\\System32\\notepad.exe");
            snprintf(jl[1].name, sizeof(jl[1].name),
                     "MapPad");
            snprintf(jl[1].target, sizeof(jl[1].target),
                     "C:\\Program Files\\MapPad\\"
                     "MapPad.exe");
            snprintf(jl[2].target, sizeof(jl[2].target),
                     "C:\\Apps\\nameless.exe");
            snprintf(jl[3].name, sizeof(jl[3].name),
                     "UserPad");
            snprintf(jl[3].target, sizeof(jl[3].target),
                     "C:\\Users\\mikal\\Apps\\"
                     "UserPad.exe");
            CHECK(shell_agent_jump_appid_map(
                      "9b9cdc69c1c24e2b."
                      "automaticDestinations-ms",
                      jl, 4, japp, sizeof(japp)) == 1 &&
                  strcmp(japp, "notepad") == 0 &&
                  shell_agent_jump_appid_map(
                      "918e0ecb43d17e23", jl, 4,
                      japp, sizeof(japp)) == 1 &&
                  strcmp(japp, "notepad") == 0,
                  "shell jump appid notepad known exact");
            CHECK(shell_agent_jump_appid_map(
                      "5cc6585fa9b7fde4."
                      "automaticDestinations-ms",
                      jl, 4, japp, sizeof(japp)) == 1 &&
                  strcmp(japp, "mappad") == 0 &&
                  shell_agent_jump_appid_map(
                      "16dfb6cf68c6c7a9", jl, 4,
                      japp, sizeof(japp)) == 1 &&
                  strcmp(japp, "userpad") == 0,
                  "shell jump appid knownfolder exact");
            /* Explicit AppUserModelID (2026-12-25):
             * shortcut System.AppUserModel.ID string
             * hashes to the filename exact (CRC shape
             * already pinned by published Notepad ids
             * above); same ID on two catalog apps is
             * ambiguous skip; space-bearing bad shape
             * never maps even at its own hash. */
            snprintf(jl[1].app_user_model_id,
                     sizeof(jl[1].app_user_model_id),
                     "Contoso.MapPad");
            CHECK(shell_agent_jump_appid_map(
                      "5c3d5eb3bc60603b."
                      "automaticDestinations-ms",
                      jl, 4, japp, sizeof(japp)) == 1 &&
                  strcmp(japp, "mappad") == 0,
                  "shell jump explicit aumid exact");
            snprintf(jl[3].app_user_model_id,
                     sizeof(jl[3].app_user_model_id),
                     "Contoso.MapPad");
            CHECK(shell_agent_jump_appid_map(
                      "5c3d5eb3bc60603b", jl, 4,
                      japp, sizeof(japp)) == 0,
                  "shell jump explicit aumid ambiguous");
            jl[3].app_user_model_id[0] = '\0';
            snprintf(jl[1].app_user_model_id,
                     sizeof(jl[1].app_user_model_id),
                     "Contoso MapPad");
            CHECK(shell_agent_jump_appid_map(
                      "cc152d50b8d872e3", jl, 4,
                      japp, sizeof(japp)) == 0,
                  "shell jump bad aumid shape skips");
            jl[1].app_user_model_id[0] = '\0';
            CHECK(shell_agent_jump_appid_map(
                      "0000000000000000", jl, 4,
                      japp, sizeof(japp)) == 0 &&
                  shell_agent_jump_appid_map(
                      "not-hex-at-all!!", jl, 4,
                      japp, sizeof(japp)) == 0 &&
                  shell_agent_jump_appid_map(
                      "9b9cdc69c1c24e2b.bogus-ms",
                      jl, 4, japp, sizeof(japp)) == 0 &&
                  shell_agent_jump_appid_map(
                      "9b9cdc69c1c24e2b."
                      "customDestinations-ms",
                      jl, 4, japp, sizeof(japp)) == 1 &&
                  strcmp(japp, "notepad") == 0,
                  "shell jump appid skips unmapped bad");
            /* DestList v3: header + pinned + recent. */
            memset(dl, 0, sizeof(dl));
            dl[0] = 3; dl[4] = 2; dl[8] = 1;
            dp = 32;
            {
                const char *paths[2] = {
                    "C:\\Users\\mikal\\todo.txt",
                    "C:\\Users\\mikal\\notes.txt" };
                int pins[2] = {0, -1};
                int e;
                for (e = 0; e < 2; e++) {
                    size_t pl = strlen(paths[e]), k;
                    dl[dp + 88] = (unsigned char)(e + 1);
                    memcpy(dl + dp + 108, &pins[e], 4);
                    dl[dp + 128] = (unsigned char)pl;
                    for (k = 0; k < pl; k++)
                        dl[dp + 130 + k * 2] =
                            (unsigned char)paths[e][k];
                    dp += 130 + (uint32_t)pl * 2 + 4;
                }
            }
            CHECK(shell_agent_jump_destlist_parse(
                      dl, dp, "notepad", jo, 4, &jn) == 0 &&
                  jn == 2 &&
                  strcmp(jo[0].section, "pinned") == 0 &&
                  jo[0].order == 0 &&
                  strcmp(jo[0].label, "todo.txt") == 0 &&
                  strcmp(jo[1].section, "recent") == 0 &&
                  strcmp(jo[1].target,
                      "C:\\Users\\mikal\\notes.txt") == 0,
                  "shell jump destlist v3 exact");
            CHECK(shell_agent_jump_destlist_parse(
                      dl, dp - 1, "notepad", jo, 4,
                      &jn) == -1 && jn == 0 &&
                  shell_agent_jump_destlist_parse(
                      dl, 0, "notepad", jo, 4, &jn) == 0 &&
                  jn == 0,
                  "shell jump destlist truncated empty");
            dl[0] = 9;
            CHECK(shell_agent_jump_destlist_parse(
                      dl, dp, "notepad", jo, 4, &jn) == -1,
                  "shell jump destlist bad version refuses");
            /* DestList v1: path at 114, no trailer. */
            memset(dl, 0, sizeof(dl));
            dl[0] = 1; dl[4] = 1;
            {
                const char *p = "D:\\docs\\a.rtf";
                size_t pl = strlen(p), k;
                int pin = -1;
                memcpy(dl + 32 + 108, &pin, 4);
                dl[32 + 112] = (unsigned char)pl;
                for (k = 0; k < pl; k++)
                    dl[32 + 114 + k * 2] =
                        (unsigned char)p[k];
                dp = 32 + 114 + (uint32_t)pl * 2;
            }
            CHECK(shell_agent_jump_destlist_parse(
                      dl, dp, "wordpad", jo, 4, &jn) == 0 &&
                  jn == 1 &&
                  strcmp(jo[0].label, "a.rtf") == 0 &&
                  strcmp(jo[0].section, "recent") == 0,
                  "shell jump destlist v1 exact");
            /* CustomDestinations tasks (2026-12-25):
             * known category walked, custom
             * categories emit section custom with
             * category-prefixed label, type-2 tasks
             * emit; task label is PKEY_Title
             * (description tooltip never label),
             * args ride quoted target; separator
             * (no title) and indirect title skip. */
            {
                static unsigned char cd[8192];
                static const unsigned char clsid[16] = {
                    0x01, 0x14, 0x02, 0x00,
                    0x00, 0x00, 0x00, 0x00,
                    0xc0, 0x00, 0x00, 0x00,
                    0x00, 0x00, 0x00, 0x46
                };
                size_t cp = 0;
                uint32_t v;
                memset(cd, 0, sizeof(cd));
                v = 2; memcpy(cd + cp, &v, 4); cp += 4;
                v = 4; memcpy(cd + cp, &v, 4); cp += 4;
                cp += 4; /* unknown empty */
                /* known recent category */
                v = 1; memcpy(cd + cp, &v, 4); cp += 4;
                v = 2; memcpy(cd + cp, &v, 4); cp += 4;
                v = 0xbabffbabU;
                memcpy(cd + cp, &v, 4); cp += 4;
                /* custom category, one destination */
                v = 0; memcpy(cd + cp, &v, 4); cp += 4;
                cd[cp] = 6; cp += 2;
                {
                    const char *nm = "Pinned";
                    size_t k;
                    for (k = 0; k < 6; k++) {
                        cd[cp] =
                            (unsigned char)nm[k];
                        cp += 2;
                    }
                }
                v = 1; memcpy(cd + cp, &v, 4); cp += 4;
                cp += build_task_lnk(cd + cp,
                    "C:\\docs\\a.txt", NULL, NULL,
                    "Doc");
                v = 0xbabffbabU;
                memcpy(cd + cp, &v, 4); cp += 4;
                /* second custom category, no title:
                 * label falls back to target
                 * basename, order continues across
                 * custom categories */
                v = 0; memcpy(cd + cp, &v, 4); cp += 4;
                cd[cp] = 11; cp += 2;
                {
                    const char *nm = "Recent docs";
                    size_t k;
                    for (k = 0; k < 11; k++) {
                        cd[cp] =
                            (unsigned char)nm[k];
                        cp += 2;
                    }
                }
                v = 1; memcpy(cd + cp, &v, 4); cp += 4;
                cp += build_task_lnk(cd + cp,
                    "C:\\docs\\b.txt", NULL, NULL,
                    NULL);
                v = 0xbabffbabU;
                memcpy(cd + cp, &v, 4); cp += 4;
                /* tasks: titled+args, separator,
                 * indirect title */
                v = 2; memcpy(cd + cp, &v, 4); cp += 4;
                v = 3; memcpy(cd + cp, &v, 4); cp += 4;
                memcpy(cd + cp, clsid, 16); cp += 16;
                cp += build_task_lnk(cd + cp,
                    "C:\\Windows\\System32\\"
                    "notepad.exe",
                    "tooltip text", "/new",
                    "New window");
                cp += build_task_lnk(cd + cp,
                    "C:\\Windows\\System32\\"
                    "notepad.exe",
                    NULL, NULL, NULL);
                cp += build_task_lnk(cd + cp,
                    "C:\\Windows\\System32\\"
                    "notepad.exe",
                    NULL, NULL, "@shell32.dll,-123");
                v = 0xbabffbabU;
                memcpy(cd + cp, &v, 4); cp += 4;
                CHECK(shell_agent_jump_custom_parse(
                          cd, cp, "notepad", jo, 4,
                          &jn) == 0 && jn == 3 &&
                      strcmp(jo[0].section,
                             "custom") == 0 &&
                      jo[0].order == 0 &&
                      strcmp(jo[0].label,
                             "Pinned: Doc") == 0 &&
                      strcmp(jo[0].target,
                          "C:\\docs\\a.txt") == 0 &&
                      strcmp(jo[1].section,
                             "custom") == 0 &&
                      jo[1].order == 1 &&
                      strcmp(jo[1].label,
                             "Recent docs: b.txt")
                          == 0 &&
                      strcmp(jo[2].section,
                             "task") == 0 &&
                      jo[2].order == 0 &&
                      strcmp(jo[2].label,
                             "New window") == 0 &&
                      strcmp(jo[2].target,
                          "\"C:\\Windows\\System32\\"
                          "notepad.exe\" /new") == 0,
                      "shell jump custom task exact");
                cd[cp - 1] ^= 0xff; /* bad footer */
                CHECK(shell_agent_jump_custom_parse(
                          cd, cp, "notepad", jo, 4,
                          &jn) == -1 && jn == 0,
                      "shell jump custom bad footer");
                cd[cp - 1] ^= 0xff;
                CHECK(shell_agent_jump_custom_parse(
                          cd, cp - 8, "notepad", jo, 4,
                          &jn) == -1 && jn == 0 &&
                      shell_agent_jump_custom_parse(
                          cd, 0, "notepad", jo, 4,
                          &jn) == 0 && jn == 0,
                      "shell jump custom truncated empty");
                cd[0] = 9; /* bad version */
                CHECK(shell_agent_jump_custom_parse(
                          cd, cp, "notepad", jo, 4,
                          &jn) == -1 && jn == 0,
                      "shell jump custom bad version");
                cd[0] = 2;
            }
        }
        /* Agent tray origination diff: fake source icon
         * with owner originates tray-add suffix exact,
         * tip change tray-update, gone tray-remove;
         * marker-shaped source icon refuses whole. */
        {
            static struct shell_agent ag7;
            static struct fake_shell_source fs8;
            static struct capture_sink cap8;
            struct shell_agent_result res8;
            shell_agent_init(&ag7);
            memset(&fs8, 0, sizeof(fs8));
            memset(&cap8, 0, sizeof(cap8));
            snprintf(fs8.ident.sid, sizeof(fs8.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fs8.ident.session = 1;
            snprintf(fs8.ident.profile,
                     sizeof(fs8.ident.profile),
                     "C:\\Users\\mikal");
            fs8.ntray = 1;
            snprintf(fs8.tray[0].id,
                     sizeof(fs8.tray[0].id), "tray:probe");
            snprintf(fs8.tray[0].tip,
                     sizeof(fs8.tray[0].tip), "Probe");
            fs8.tray[0].owner_hwnd = 9301;
            fs8.tray[0].uid = 7;
            fs8.tray[0].callback = 32769;
            fs8.tray[0].version = 4;
            CHECK(shell_agent_poll(&ag7, fake_shell_read,
                      &fs8, capture_sink_fn, &cap8,
                      &res8) == 0 &&
                  strstr(cap8.text,
                      "tray-add|tray:probe|Probe|hwnd:9301"
                      "|uid:7|cb:32769|ver:4|hidden:0|icon:-"
                      "|px:-|tooltip:-\n")
                      != NULL,
                  "shell agent originates tray owner exact");
            cap8.text[0] = '\0'; cap8.calls = 0;
            snprintf(fs8.tray[0].tip,
                     sizeof(fs8.tray[0].tip), "Probe 2");
            CHECK(shell_agent_poll(&ag7, fake_shell_read,
                      &fs8, capture_sink_fn, &cap8,
                      &res8) == 0 && cap8.calls == 1 &&
                  strstr(cap8.text, "tray-update|tray:probe|"
                      "Probe 2|hwnd:9301") != NULL,
                  "shell agent tray update owner exact");
            cap8.text[0] = '\0'; cap8.calls = 0;
            fs8.ntray = 0;
            CHECK(shell_agent_poll(&ag7, fake_shell_read,
                      &fs8, capture_sink_fn, &cap8,
                      &res8) == 0 && cap8.calls == 1 &&
                  strstr(cap8.text,
                      "tray-remove|tray:probe\n") != NULL,
                  "shell agent tray remove exact");
            fs8.ntray = 1;
            snprintf(fs8.tray[0].id,
                     sizeof(fs8.tray[0].id),
                     "tray:identity");
            cap8.text[0] = '\0'; cap8.calls = 0;
            CHECK(shell_agent_poll(&ag7, fake_shell_read,
                      &fs8, capture_sink_fn, &cap8,
                      &res8) == 1 && cap8.calls == 0,
                  "shell agent marker tray refuses whole");
            /* Hidden icon originates hidden:1, flip to
             * visible tray-updates hidden:0, bad hidden
             * value refuses whole poll. */
            {
                static struct shell_agent ag7b;
                shell_agent_init(&ag7b);
                snprintf(fs8.tray[0].id,
                         sizeof(fs8.tray[0].id),
                         "tray:probe");
                snprintf(fs8.tray[0].tip,
                         sizeof(fs8.tray[0].tip), "Probe");
                fs8.tray[0].hidden = 1;
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 &&
                      strstr(cap8.text,
                          "tray-add|tray:probe|Probe|"
                          "hwnd:9301|uid:7|cb:32769|"
                          "ver:4|hidden:1|icon:-|px:-|tooltip:-\n")
                          != NULL,
                      "shell agent originates hidden exact");
                fs8.tray[0].hidden = 0;
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 && cap8.calls == 1 &&
                      strstr(cap8.text,
                          "tray-update|tray:probe|Probe|"
                          "hwnd:9301|uid:7|cb:32769|"
                          "ver:4|hidden:0|icon:-|px:-|tooltip:-\n")
                          != NULL,
                      "shell agent hidden flip update exact");
                fs8.tray[0].hidden = 2;
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 1 && cap8.calls == 0,
                      "shell agent bad hidden refuses whole");
                /* Icon-ref originates trailing exact,
                 * change updates, bad shape refuses. */
                fs8.tray[0].hidden = 0;
                snprintf(fs8.tray[0].icon_ref,
                         sizeof(fs8.tray[0].icon_ref),
                         "win-probe");
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 && cap8.calls == 1 &&
                      strstr(cap8.text,
                          "tray-update|tray:probe|Probe|"
                          "hwnd:9301|uid:7|cb:32769|"
                          "ver:4|hidden:0|icon:win-probe|px:-|tooltip:-\n")
                          != NULL,
                      "shell agent originates icon exact");
                snprintf(fs8.tray[0].icon_ref,
                         sizeof(fs8.tray[0].icon_ref),
                         "bad|icon");
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 1 && cap8.calls == 0,
                      "shell agent bad icon refuses whole");
                fs8.tray[0].icon_ref[0] = '\0';
                /* Tooltip originates trailing exact:
                 * real hover text sanitized ('|' and
                 * newline flatten, trim), change updates,
                 * clear originates tooltip:-. */
                snprintf(fs8.tray[0].tooltip,
                         sizeof(fs8.tray[0].tooltip),
                         "  Probe|tip\n40%%  ");
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 && cap8.calls == 1 &&
                      strstr(cap8.text,
                          "|icon:-|px:-|tooltip:Probe/tip?40%\n")
                          != NULL,
                      "shell agent originates tooltip sanitized");
                fs8.tray[0].tooltip[0] = '\0';
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 && cap8.calls == 1 &&
                      strstr(cap8.text,
                          "|icon:-|px:-|tooltip:-\n") != NULL,
                      "shell agent tooltip clear exact");
                /* Px originates trailing exact from a
                 * synthesized BGRA pattern (membrane),
                 * change updates, clear px:-, bad shape
                 * refuses whole poll. */
                {
                    static unsigned char pbgra[16 * 64];
                    int pi;
                    for (pi = 0; pi < 16 * 16; pi++) {
                        pbgra[pi * 4] = 0x00;
                        pbgra[pi * 4 + 1] = 0x11;
                        pbgra[pi * 4 + 2] = 0x22;
                        pbgra[pi * 4 + 3] = 0x33;
                    }
                    shell_agent_tray_px_from_bgra(
                        pbgra, 16, 16, 64,
                        fs8.tray[0].px,
                        sizeof(fs8.tray[0].px));
                }
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 && cap8.calls == 1 &&
                      strstr(cap8.text,
                          "|icon:-|px:16:00112233")
                          != NULL &&
                      strstr(cap8.text,
                          "00112233|tooltip:-\n") != NULL,
                      "shell agent originates px exact");
                fs8.tray[0].px[0] = '\0';
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 0 && cap8.calls == 1 &&
                      strstr(cap8.text,
                          "|icon:-|px:-|tooltip:-\n")
                          != NULL,
                      "shell agent px clear exact");
                snprintf(fs8.tray[0].px,
                         sizeof(fs8.tray[0].px),
                         "16:zz");
                cap8.text[0] = '\0'; cap8.calls = 0;
                CHECK(shell_agent_poll(&ag7b,
                          fake_shell_read, &fs8,
                          capture_sink_fn, &cap8,
                          &res8) == 1 && cap8.calls == 0,
                      "shell agent bad px refuses whole");
                fs8.tray[0].px[0] = '\0';
            }
        }
        {
            static struct shell_agent ag6;
            static struct fake_shell_source fs6;
            static struct capture_sink cap6;
            struct shell_agent_result res6;
            int arc6;
            shell_agent_init(&ag6);
            memset(&fs6, 0, sizeof(fs6));
            memset(&cap6, 0, sizeof(cap6));
            snprintf(fs6.ident.sid, sizeof(fs6.ident.sid),
                     "S-1-5-21-111-222-333-1001");
            fs6.ident.session = 1;
            snprintf(fs6.ident.profile,
                     sizeof(fs6.ident.profile),
                     "C:\\Users\\mikal");
            fs6.ident.start_present = 1;
            fake_shell_win(&fs6, 9401, "notepad.exe",
                           "notes", 0);
            fs6.wins[0].minimized = 1;
            fake_shell_win(&fs6, 9402, "notepad.exe",
                           "File menu", 0);
            fs6.wins[1].owner_hwnd = 9401;
            fs6.wins[1].kind = SHELL_AGENT_KIND_POPUP;
            fs6.wins[1].grab = 1;
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 &&
                  strstr(cap6.text,
                      "win|hwnd:9401|notepad|notes|0|"
                      "9401|-|top|0|-|0|1|max:0|"
                      "tooltip:notes\n") &&
                  strstr(cap6.text,
                      "win|hwnd:9402|notepad|File menu|0|"
                      "9402|hwnd:9401|popup|0|-|1|0|max:0|"
                      "tooltip:-\n"),
                  "shell agent originates grab minimized");
            fs6.wins[0].grab = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 1 && cap6.calls == 0,
                  "shell agent top grab refuses whole");
            /* Minimized clear alone originates one
             * restore| record exact, then maximized
             * flip originates one maximize| record
             * exact (no win-remove+win teardown;
             * seat min=/max= truth flips in place). */
            fs6.wins[0].grab = 0;
            fs6.wins[0].minimized = 0;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 && res6.originated == 1 &&
                  strcmp(cap6.text,
                      "restore|hwnd:9401\n") == 0,
                  "shell agent originates min cleared");
            fs6.wins[0].maximized = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 && res6.originated == 1 &&
                  strcmp(cap6.text,
                      "maximize|hwnd:9401\n") == 0,
                  "shell agent originates maximized");
            /* Restore clearing flip: max 1->0
             * originates one unmaximize| record
             * (seat maximized truth clears exact). */
            fs6.wins[0].maximized = 0;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 && res6.originated == 1 &&
                  strcmp(cap6.text,
                      "unmaximize|hwnd:9401\n") == 0,
                  "shell agent originates max cleared");
            /* Fullscreen flip (2026-12-25 weave):
             * fs 0->1 originates one fullscreen|
             * record exact (no teardown), unchanged
             * poll originates nothing (no spam), 1->0
             * one unfullscreen|; fs+minimized and
             * popup fs refuse whole zero records. */
            fs6.wins[0].fullscreen = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 && res6.originated == 1 &&
                  strcmp(cap6.text,
                      "fullscreen|hwnd:9401\n") == 0,
                  "shell agent originates fullscreen");
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 && res6.originated == 0 &&
                  cap6.calls == 0,
                  "shell agent fullscreen no-change");
            fs6.wins[0].fullscreen = 0;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 && res6.originated == 1 &&
                  strcmp(cap6.text,
                      "unfullscreen|hwnd:9401\n") == 0,
                  "shell agent originates fs cleared");
            fs6.wins[0].fullscreen = 1;
            fs6.wins[0].minimized = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 1 && cap6.calls == 0,
                  "shell agent min fullscreen refuses");
            fs6.wins[0].fullscreen = 0;
            fs6.wins[0].minimized = 0;
            fs6.wins[1].fullscreen = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 1 && cap6.calls == 0,
                  "shell agent popup fullscreen refuses");
            fs6.wins[1].fullscreen = 0;
            /* Flashing flip originates |flash:1 after
             * max exact; focused flashing refuses whole
             * zero records; clear re-originates plain. */
            fs6.wins[0].flashing = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 &&
                  strstr(cap6.text,
                      "win|hwnd:9401|notepad|notes|0|"
                      "9401|-|top|0|-|0|0|max:0|"
                      "flash:1|tooltip:notes\n"),
                  "shell agent originates flashing");
            fs6.wins[0].focused = 1;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 1 && cap6.calls == 0,
                  "shell agent focused flash refuses");
            fs6.wins[0].focused = 0;
            fs6.wins[0].flashing = 0;
            memset(&cap6, 0, sizeof(cap6));
            arc6 = shell_agent_poll(&ag6, fake_shell_read,
                                    &fs6, capture_sink_fn,
                                    &cap6, &res6);
            CHECK(arc6 == 0 &&
                  strstr(cap6.text,
                      "win-remove|hwnd:9401\n") &&
                  !strstr(cap6.text, "flash:1"),
                  "shell agent originates flash cleared");
            CHECK(shell_agent_apply_intent(
                      SHELL_AGENT_INTENT_MINIMIZE,
                      "hwnd:9401", fake_shell_apply_fn,
                      &(struct fake_shell_apply){&fs6,0,0,0,0,0,0})
                      == 0 &&
                  fs6.wins[0].minimized == 1 &&
                  shell_agent_apply_intent(
                      SHELL_AGENT_INTENT_CLOSE,
                      "hwnd:9402", fake_shell_apply_fn,
                      &(struct fake_shell_apply){&fs6,0,0,0,0,0,0})
                      == 0 &&
                  fs6.nwins == 1 &&
                  fs6.wins[0].hwnd == 9401,
                  "shell agent minimize close source truth");
            CHECK(shell_agent_apply_intent(
                      SHELL_AGENT_INTENT_DISMISS,
                      "hwnd:9402", fake_shell_apply_fn,
                      &(struct fake_shell_apply){&fs6,0,0,0,0,0,0})
                      == 0 &&
                  shell_agent_apply_intent(
                      SHELL_AGENT_INTENT_RESTORE,
                      "hwnd:9401", fake_shell_apply_fn,
                      &(struct fake_shell_apply){&fs6,0,0,0,0,0,0})
                      == 0,
                  "shell agent dismiss restore intents");
            /* Explorer tray enumeration parse
             * (2026-12-24): raw 64-bit TrayItem fixture
             * bytes at the documented offsets, labelled
             * fixture -- the Win32 toolbar scrape that
             * reads these bytes from a real Explorer is
             * shell_agent_win.c, unproven in a guest;
             * Wine Explorer has no toolbar (zero icons
             * honest there). */
            {
                static unsigned char raw[SHELL_AGENT_TRAY_ITEM_SIZE];
                struct shell_agent_tray icon;
                uint64_t owner = 9301;
                uint32_t v;
                const char *tip = "Volume|40%";
                const char *exe = "C:\\Windows\\explorer.exe";
                size_t k;
                memset(raw, 0, sizeof(raw));
                memcpy(raw + 0, &owner, 8);
                v = 7; memcpy(raw + 8, &v, 4);
                v = 32769; memcpy(raw + 12, &v, 4);
                v = 0; memcpy(raw + 20, &v, 4);
                for (k = 0; exe[k]; k++)
                    raw[48 + k * 2] = (unsigned char)exe[k];
                for (k = 0; tip[k]; k++)
                    raw[568 + k * 2] = (unsigned char)tip[k];
                owner = 4242; memcpy(raw + 24, &owner, 8);
                owner = 9301;
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == 0 &&
                      strcmp(icon.id, "tray:9301-7") == 0 &&
                      strcmp(icon.tip, "Volume|40%") == 0 &&
                      strcmp(icon.tooltip,
                             "Volume|40%") == 0 &&
                      icon.owner_hwnd == 9301 &&
                      icon.uid == 7 &&
                      icon.callback == 32769 &&
                      icon.version == 0 &&
                      strcmp(icon.icon_ref,
                             "win-explorer") == 0,
                      "shell explorer tray parse classic exact");
                /* VERSION_4 + empty icon text: tip falls
                 * back to the stored exe basename. */
                memset(raw + 568, 0, 520);
                v = 8; memcpy(raw + 8, &v, 4);
                v = 4; memcpy(raw + 20, &v, 4);
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == 0 &&
                      strcmp(icon.id, "tray:9301-8") == 0 &&
                      strcmp(icon.tip, "explorer.exe") == 0 &&
                      icon.tooltip[0] == '\0' &&
                      icon.version == 4,
                      "shell explorer tray parse v4 exe tip");
                /* Non-ASCII wide char flattens to '?'. */
                raw[568] = 0xe9; raw[569] = 0x00;
                raw[570] = 'x'; raw[571] = 0;
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == 0 &&
                      strcmp(icon.tip, "?x") == 0,
                      "shell explorer tray tip flatten exact");
                memset(raw + 568, 0, 520);
                v = 5; memcpy(raw + 20, &v, 4);
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == -1 &&
                      icon.owner_hwnd == 0,
                      "shell explorer tray bad version refuses");
                v = 4; memcpy(raw + 20, &v, 4);
                v = 0x10000; memcpy(raw + 8, &v, 4);
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == -1,
                      "shell explorer tray v4 uid overflow refuses");
                v = 7; memcpy(raw + 8, &v, 4);
                v = 0; memcpy(raw + 12, &v, 4);
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == -1,
                      "shell explorer tray zero callback refuses");
                v = 32769; memcpy(raw + 12, &v, 4);
                owner = 0; memcpy(raw + 0, &owner, 8);
                CHECK(shell_agent_tray_from_explorer(
                          raw, sizeof(raw), &icon) == -1 &&
                      shell_agent_tray_from_explorer(
                          raw, 100, &icon) == -1 &&
                      shell_agent_tray_from_explorer(
                          NULL, sizeof(raw), &icon) == -1,
                      "shell explorer tray zero owner short null refuse");
                /* Parsed icon originates through the poll
                 * diff exact (core sanitize flattens |). */
                owner = 9301; memcpy(raw + 0, &owner, 8);
                v = 0; memcpy(raw + 20, &v, 4);
                for (k = 0; tip[k]; k++)
                    raw[568 + k * 2] = (unsigned char)tip[k];
                {
                    static struct shell_agent ag8;
                    static struct fake_shell_source fs8;
                    struct capture_sink cap8;
                    struct shell_agent_result res8;
                    shell_agent_init(&ag8);
                    memset(&fs8, 0, sizeof(fs8));
                    memset(&cap8, 0, sizeof(cap8));
                    snprintf(fs8.ident.sid,
                             sizeof(fs8.ident.sid),
                             "S-1-5-21-111-222-333-1001");
                    fs8.ident.session = 1;
                    snprintf(fs8.ident.profile,
                             sizeof(fs8.ident.profile),
                             "C:\\Users\\mikal");
                    fs8.ident.start_present = 1;
                    CHECK(shell_agent_tray_from_explorer(
                              raw, sizeof(raw),
                              &fs8.tray[0]) == 0,
                          "shell explorer tray fixture reparses");
                    fs8.ntray = 1;
                    CHECK(shell_agent_poll(
                              &ag8, fake_shell_read, &fs8,
                              capture_sink_fn, &cap8,
                              &res8) == 0 &&
                          strstr(cap8.text,
                              "tray-add|tray:9301-7|"
                              "Volume/40%|hwnd:9301|uid:7|"
                              "cb:32769|ver:0|hidden:0|"
                              "icon:win-explorer|px:-|"
                              "tooltip:Volume/40%\n")
                              != NULL &&
                          res8.established == 0,
                          "shell explorer tray originates exact");
                }
            }
        }

        /* Seat envelope epoch/LSN (2026-12-24 minimal
         * interop), mirror Rust svc86 envelope test:
         * guest agent origination auto-envelopes (guest
         * stream advances), host wire envelope replay /
         * stale-epoch / malformed refuse whole, LSN
         * commits only on inner accept. Counts are
         * whatever prior legs left; accepted flag +
         * refusal text + snapshot envelope lines exact. */
        #define ENV_CHECK(txt, acc, needle, name) \
            do { n = 0; n += ARM_FRAME(SVC_SHELL, 1, txt); \
                SERVE(); \
                CHECK(rc == 0 && \
                      resp_service(&m) == SVC_SHELL && \
                      resp_status(&m) == STATUS_OK && \
                      resp_u32(&m, 1) == (acc) && \
                      resp_u32(&m, 4) == 0 && \
                      OUT_HAS(needle) && \
                      !OUT_HAS("established=true"), name); \
            } while (0)
        CHECK(seat_shell_apply(
                  "win|hwnd:9901|notepad|Env Doc|1|7") == 1,
              "envelope guest agent auto-envelope accepts");
        ENV_CHECK("snapshot", 1,
                  "shell envelope guest epoch=1 lsn=",
                  "envelope guest stream in snapshot");
        ENV_CHECK("env|host|1|1|click|hwnd:9901", 1,
                  "shell verb=click",
                  "envelope host click accepts");
        ENV_CHECK("env|host|1|1|click|hwnd:9901", 0,
                  "shell refusal: duplicate-lsn host "
                  "epoch=1 lsn=1",
                  "envelope replay refuses duplicate-lsn");
        ENV_CHECK("env|host|1|2|click|hwnd:9999", 0,
                  "shell refusal: stale-window",
                  "envelope refused inner keeps lsn");
        ENV_CHECK("env|host|1|2|tray-add|tray:envnet|Net",
                  1, "shell verb=tray-add",
                  "envelope retry same lsn accepts");
        ENV_CHECK("env|host|2|1|tray-update|tray:envnet|Net2",
                  1, "shell verb=tray-update",
                  "envelope newer epoch resets lsn");
        ENV_CHECK("env|host|1|99|tray-update|tray:envnet|old",
                  0, "shell refusal: stale-epoch host "
                     "epoch=1 current=2",
                  "envelope stale epoch refuses");
        ENV_CHECK("env|host|2|2|snapshot", 0,
                  "shell refusal: bad-envelope",
                  "envelope snapshot inner refuses");
        ENV_CHECK("env|bogus|1|1|click|hwnd:9901", 0,
                  "shell refusal: bad-envelope",
                  "envelope bad origin refuses");
        ENV_CHECK("snapshot", 1,
                  "shell envelope host epoch=2 lsn=1 "
                  "established=false",
                  "envelope host truth in snapshot");
        /* Task-order guest C mirror (2026-12-25
         * weave), mirror Rust svc86_task_order test:
         * drag order queues kind 17 latest-wins,
         * grammar/stale/not-task refuse whole,
         * win-remove drops pending order, drain
         * yields kind 17 joined id exact. */
        CHECK(seat_shell_apply(
                  "win|hwnd:9911|notepad|Order A|1|7")
                  == 1 &&
              seat_shell_apply(
                  "win|hwnd:9912|explorer|Order B|0|8")
                  == 1 &&
              seat_shell_apply(
                  "win|hwnd:9913|notepad|Order Find|0|9"
                  "|hwnd:9911|owned") == 1,
              "task-order guest wins originate");
        ENV_CHECK("env|host|2|2|task-order|linux:-a1-"
                  "|hwnd:9912|hwnd:9911", 1,
                  "task-order linux:-a1-|hwnd:9912|"
                  "hwnd:9911 route=guest-task-order "
                  "task-order-pending=",
                  "task-order env host accepts queues");
        ENV_CHECK("task-order|hwnd:9911|hwnd:9912", 1,
                  "shell verb=task-order",
                  "task-order newer drag replaces");
        ENV_CHECK("snapshot", 1,
                  "task-order:hwnd:9911|hwnd:9912",
                  "task-order latest wins in snapshot");
        ENV_CHECK("task-order|linux:-a1-|linux:-b2-",
                  0, "shell refusal: bad-task-order",
                  "task-order linux-only refuses");
        ENV_CHECK("task-order|hwnd:9911|hwnd:9911",
                  0, "shell refusal: bad-task-order",
                  "task-order duplicate refuses");
        ENV_CHECK("task-order|tray:start|hwnd:9911",
                  0, "shell refusal: bad-task-order",
                  "task-order bad prefix refuses");
        ENV_CHECK("task-order", 0,
                  "shell refusal: bad-task-order",
                  "task-order empty refuses");
        ENV_CHECK("task-order|hwnd:9999", 0,
                  "shell refusal: stale-window "
                  "hwnd:9999",
                  "task-order stale refuses");
        ENV_CHECK("task-order|hwnd:9913", 0,
                  "shell refusal: not-task-window "
                  "hwnd:9913",
                  "task-order owned refuses");
        {
            char iid[4096];
            int k, seen17 = 0;
            while ((k = seat_shell_drain_intent(
                        iid, sizeof(iid))) > 0)
                if (k == 17 &&
                    strcmp(iid, "hwnd:9911|hwnd:9912")
                        == 0)
                    seen17 = 1;
            CHECK(seen17,
                  "task-order drain kind 17 joined id");
        }
        ENV_CHECK("task-order|hwnd:9911|hwnd:9912", 1,
                  "task-order-pending=1",
                  "task-order requeue after drain");
        ENV_CHECK("win-remove|hwnd:9912", 1,
                  "win-removed hwnd:9912",
                  "task-order win-remove accepts");
        ENV_CHECK("snapshot", 1,
                  "focus-pending count=0 ids=[]",
                  "task-order purged on win-remove");
        /* Service 87 frame/input ring guest C mirror
         * (2026-12-25 weave), mirror Rust svc87 tests:
         * binding gate, frame deposit/duplicate/torn/
         * stale, input queue/poll, pull-pixels exact
         * tail, snapshot. Logon is disarmed here (svc84
         * leg above); re-arm + markers + focused win
         * first. Membrane, established=false. */
        {
            static uint8_t fp[1024];
            static const char fsid[] =
                "S-1-5-21-111-222-333-1001";
            uint8_t px[32];
            uint32_t cks = 0x811c9dc5u;
            size_t fo;
            int i;
            #define FPUT32(off, v) do { uint32_t _v = (v); \
                fp[off] = _v & 0xff; \
                fp[(off)+1] = (_v >> 8) & 0xff; \
                fp[(off)+2] = (_v >> 16) & 0xff; \
                fp[(off)+3] = (_v >> 24) & 0xff; } while (0)
            #define FPUT64(off, v) do { uint64_t _w = (v); \
                FPUT32(off, (uint32_t)_w); \
                FPUT32((off)+4, (uint32_t)(_w >> 32)); \
                } while (0)
            #define F87(verb, sess, sid) do { \
                FPUT32(0, 1); FPUT32(4, verb); \
                FPUT32(8, sess); \
                FPUT32(12, (uint32_t)strlen(sid)); \
                memcpy(fp + 16, sid, strlen(sid)); \
                fo = 16 + strlen(sid); } while (0)
            #define FCHECK(acc, verb, count, needle, name) \
                do { SERVE(); \
                    CHECK(rc == 0 && \
                          resp_service(&m) == \
                              SVC_FRAME_INPUT && \
                          resp_status(&m) == STATUS_OK && \
                          resp_u32(&m, 0) == 1 && \
                          resp_u32(&m, 1) == (acc) && \
                          resp_u32(&m, 2) == (verb) && \
                          resp_u32(&m, 3) == 0 && \
                          resp_u32(&m, 4) == (count) && \
                          OUT_HAS(needle) && \
                          OUT_HAS("frame-input " \
                              "established=false " \
                              "(membrane pattern/" \
                              "container payload only; " \
                              "no real Windows window") && \
                          !OUT_HAS("established=true"), \
                          name); } while (0)
            for (i = 0; i < 32; i++)
                px[i] = (uint8_t)(i * 7 + 1);
            for (i = 0; i < 32; i++) {
                cks ^= px[i];
                cks *= 0x01000193u;
            }
            /* Unarmed binding refuses whole. */
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(0, 4, 0,
                   "frame-input refusal: unarmed-session\n",
                   "frame 87 unarmed refuses whole");
            /* Malformed verb: INVALID, empty, no state. */
            F87(9, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            SERVE();
            CHECK(rc == 0 && m.out_len == 12 &&
                  resp_service(&m) == SVC_FRAME_INPUT &&
                  resp_status(&m) ==
                      STATUS_INVALID_PARAMETER,
                  "frame 87 bad verb INVALID empty");
            /* Re-arm + markers + focused/unfocused wins. */
            n = 0;
            n += ARM_FRAME(SVC_LOGON_ARM, 1, logon_cfg);
            SERVE();
            CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
                  OUT_HAS("logon-arm step validate ok\n"),
                  "frame 87 re-arm for binding");
            if (seat_shell_apply(
                    "tray-update|tray:identity|"
                    "sid=S-1-5-21-111-222-333-1001 "
                    "session=1") != 1)
                seat_shell_apply(
                    "tray-add|tray:identity|"
                    "sid=S-1-5-21-111-222-333-1001 "
                    "session=1");
            if (seat_shell_apply(
                    "tray-update|tray:profile|"
                    "C:\\Users\\mikal") != 1)
                seat_shell_apply(
                    "tray-add|tray:profile|"
                    "C:\\Users\\mikal");
            CHECK(seat_shell_apply(
                      "win|hwnd:8801|notepad|Frame Doc|1|88")
                      == 1 &&
                  seat_shell_apply(
                      "win|hwnd:8802|explorer|Docs|0|89")
                      == 1,
                  "frame 87 wins originate");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 4, 0,
                   "snapshot bound sid="
                   "S-1-5-21-111-222-333-1001 session=1 "
                   "profile=C:\\Users\\mikal "
                   "established=false\n",
                   "frame 87 snapshot bound empty");
            /* Frame deposit seq1 4x2 inline. */
            #define FFRAME(hwnd, seq, w, h, ck, dw) \
                do { F87(1, 1, fsid); \
                    FPUT64(fo, hwnd); FPUT64(fo+8, seq); \
                    FPUT32(fo+16, 10); FPUT32(fo+20, 20); \
                    FPUT32(fo+24, w); FPUT32(fo+28, h); \
                    FPUT32(fo+32, 1); \
                    FPUT32(fo+36, (w) * 4); \
                    FPUT32(fo+40, 1); FPUT32(fo+44, 1); \
                    FPUT64(fo+48, 0); FPUT64(fo+56, 0); \
                    FPUT64(fo+64, 32); \
                    FPUT32(fo+72, ck); FPUT32(fo+76, 0); \
                    FPUT32(fo+80, 0); FPUT32(fo+84, 0); \
                    FPUT32(fo+88, dw); FPUT32(fo+92, 2); \
                    memcpy(fp + fo + 96, px, 32); \
                    n = 0; \
                    n += build_frame(in + n, \
                        SVC_FRAME_INPUT, fp, fo + 128); \
                } while (0)
            FFRAME(8801, 1, 4, 2, cks, 4);
            FCHECK(1, 1, 1,
                   "frame hwnd=8801 rail_surface=88 seq=1 "
                   "geometry=10,20 4x2 format=1 dirty=1 "
                   "transport=inline nonzero-pixels=8 ",
                   "frame 87 deposit accepts");
            FFRAME(8801, 1, 4, 2, cks, 4);
            FCHECK(1, 1, 1,
                   "frame-duplicate hwnd=8801 seq=1 "
                   "duplicates=1 repainted=0",
                   "frame 87 duplicate idempotent");
            px[0] ^= 0xff;
            {
                uint32_t c2 = 0x811c9dc5u;
                for (i = 0; i < 32; i++) {
                    c2 ^= px[i];
                    c2 *= 0x01000193u;
                }
                FFRAME(8801, 1, 4, 2, c2, 4);
            }
            FCHECK(0, 1, 0,
                   "frame-input refusal: "
                   "duplicate-seq-conflict\n",
                   "frame 87 duplicate conflict refuses");
            px[0] ^= 0xff;
            FFRAME(8801, 2, 4, 2, cks ^ 1, 4);
            FCHECK(0, 1, 0,
                   "frame-input refusal: torn-frame\n",
                   "frame 87 torn checksum refuses");
            FFRAME(8801, 2, 4, 2, cks, 4);
            FCHECK(1, 1, 1, "frames=2\n",
                   "frame 87 seq2 accepts");
            FFRAME(8801, 1, 4, 2, cks, 4);
            FCHECK(0, 1, 0,
                   "frame-input refusal: stale-seq\n",
                   "frame 87 stale seq refuses");
            FFRAME(9999, 1, 4, 2, cks, 4);
            FCHECK(0, 1, 0,
                   "frame-input refusal: unknown-window\n",
                   "frame 87 unknown window refuses");
            FFRAME(8801, 3, 4, 2, cks, 9);
            FCHECK(0, 1, 0,
                   "frame-input refusal: bad-dirty-rect\n",
                   "frame 87 bad dirty refuses");
            /* Input: focused only, queue + poll drain. */
            #define FINPUT(hwnd, seq, kind, code, flags) \
                do { F87(2, 1, fsid); \
                    FPUT64(fo, hwnd); FPUT64(fo+8, seq); \
                    FPUT32(fo+16, kind); \
                    FPUT32(fo+20, 5); FPUT32(fo+24, 6); \
                    FPUT32(fo+28, code); \
                    FPUT32(fo+32, flags); \
                    FPUT32(fo+36, 0); \
                    n = 0; \
                    n += build_frame(in + n, \
                        SVC_FRAME_INPUT, fp, fo + 40); \
                } while (0)
            FINPUT(8801, 1, 4, 65, 1);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=1 kind=4 x=5 y=6 "
                   "code=65 flags=1 queued=1\n",
                   "frame 87 input queues focused");
            FINPUT(8801, 1, 4, 65, 1);
            FCHECK(1, 2, 1,
                   "input-duplicate hwnd=8801 seq=1 "
                   "requeued=0 queued=1\n",
                   "frame 87 input duplicate idempotent");
            FINPUT(8801, 1, 4, 66, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "duplicate-input-seq-conflict\n",
                   "frame 87 input conflict refuses");
            FINPUT(8802, 1, 4, 65, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 unfocused input refuses");
            FINPUT(8801, 2, 9, 65, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 bad input event refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "drained=1\ninput-record hwnd=8801 "
                   "seq=1 kind=4 x=5 y=6 code=65 flags=1\n",
                   "frame 87 poll drains exact");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 0, "drained=0\n",
                   "frame 87 poll empty drains 0");
            /* In-process guest drain: same queue, FIFO
             * exact, bad args untouched, wire poll then
             * sees 0 (record applies once, never both). */
            FINPUT(8801, 2, 3, (uint32_t)-30, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=2 kind=3 x=5 y=6 "
                   "code=4294967266 flags=0 queued=1\n",
                   "frame 87 wheel queues for guest drain");
            FINPUT(8801, 3, 4, 65, 2);
            FCHECK(1, 2, 2, "queued=2\n",
                   "frame 87 key-up queues for guest drain");
            {
                struct seat_input_event dev;
                uint64_t dseq = 0;
                CHECK(seat_frame_drain_input(NULL, &dseq)
                          == -1 &&
                      seat_frame_drain_input(&dev, NULL)
                          == -1,
                      "frame 87 guest drain bad args");
                CHECK(seat_frame_drain_input(&dev, &dseq)
                          == 1 && dev.hwnd == 8801 &&
                      dseq == 2 && dev.kind == 3 &&
                      dev.x == 5 && dev.y == 6 &&
                      (int32_t)dev.code == -30 &&
                      dev.flags == 0,
                      "frame 87 guest drain wheel FIFO exact");
                CHECK(seat_frame_drain_input(&dev, &dseq)
                          == 1 && dseq == 3 &&
                      dev.kind == 4 && dev.code == 65 &&
                      dev.flags == 2 &&
                      seat_frame_drain_input(&dev, &dseq)
                          == 0,
                      "frame 87 guest drain key then empty");
            }
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 0, "drained=0\n",
                   "frame 87 wire poll after guest drain 0");
            /* Horizontal wheel: flags=8 queues delta
             * positive=right exact, flags=1 refuses
             * bad-input-event whole, drain carries 8. */
            FINPUT(8801, 4, 3, 120, 8);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=4 kind=3 x=5 y=6 "
                   "code=120 flags=8 queued=1\n",
                   "frame 87 horizontal wheel queues");
            FINPUT(8801, 5, 3, 120, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 wheel flags=1 refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "drained=1\ninput-record hwnd=8801 "
                   "seq=4 kind=3 x=5 y=6 code=120 flags=8\n",
                   "frame 87 horizontal drain exact");
            /* XBUTTON2: code 4 queues exact, code 5
             * refuses bad-input-event whole. */
            FINPUT(8801, 5, 2, 4, 2);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=5 kind=2 x=5 y=6 "
                   "code=4 flags=2 queued=1\n",
                   "frame 87 XBUTTON2 queues");
            FINPUT(8801, 6, 2, 5, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 button code5 refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "drained=1\ninput-record hwnd=8801 "
                   "seq=5 kind=2 x=5 y=6 code=4 flags=2\n",
                   "frame 87 XBUTTON2 drain exact");
            /* Mouse-leave kind 5 queues/drains exact;
             * code 1 refuses bad-input-event whole. */
            FINPUT(8801, 7, 5, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=7 kind=5 x=5 y=6 "
                   "code=0 flags=0 queued=1\n",
                   "frame 87 mouse-leave queues");
            FINPUT(8801, 8, 5, 1, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 mouse-leave code1 refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "drained=1\ninput-record hwnd=8801 "
                   "seq=7 kind=5 x=5 y=6 code=0 flags=0\n",
                   "frame 87 mouse-leave drain exact");
            /* Hover-move coalescing: tail move replaced
             * in place (seq9 wins, queued stays 1),
             * button tail breaks it, drain exact no seq8. */
            FINPUT(8801, 8, 1, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=8 kind=1 x=5 y=6 "
                   "code=0 flags=0 queued=1\n",
                   "frame 87 hover move queues");
            FINPUT(8801, 9, 1, 0, 0);
            FCHECK(1, 2, 1,
                   "input-coalesced hwnd=8801 seq=9 "
                   "kind=1 x=5 y=6 queued=1\n",
                   "frame 87 hover move coalesces tail");
            FINPUT(8801, 10, 2, 0, 1);
            FCHECK(1, 2, 2,
                   "input hwnd=8801 seq=10 kind=2 x=5 y=6 "
                   "code=0 flags=1 queued=2\n",
                   "frame 87 button after move queues");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 2,
                   "drained=2\ninput-record hwnd=8801 "
                   "seq=9 kind=1 x=5 y=6 code=0 flags=0\n"
                   "input-record hwnd=8801 seq=10 kind=2 "
                   "x=5 y=6 code=0 flags=1\n",
                   "frame 87 coalesced drain exact");
            /* Cursor shape verb 11: standard shape
             * crosses + snapshot renders it, unknown
             * shape/window + duplicate-conflict refuse
             * whole, duplicate exact idempotent,
             * mouse-leave clears (leave reset). */
            #define FCURSOR(hwnd, seq, shape) do { \
                F87(11, 1, fsid); \
                FPUT64(fo, hwnd); FPUT64(fo+8, seq); \
                FPUT32(fo+16, shape); FPUT32(fo+20, 0); \
                FPUT32(fo+24, 0); FPUT32(fo+28, 0); \
                n = 0; \
                n += build_frame(in + n, \
                                 SVC_FRAME_INPUT, fp, \
                                 fo + 32); } while (0)
            FCURSOR(8801, 1, SEAT_CURSOR_TEXT);
            FCHECK(1, 11, 1,
                   "cursor hwnd=8801 seq=1 shape=2 "
                   "name=text\n",
                   "frame 87 cursor text crosses");
            FCURSOR(8801, 1, SEAT_CURSOR_TEXT);
            FCHECK(1, 11, 1,
                   "cursor-duplicate hwnd=8801 seq=1 "
                   "shape=2 name=text reapplied=0\n",
                   "frame 87 cursor duplicate idempotent");
            FCURSOR(8801, 2, 99);
            FCHECK(0, 11, 0,
                   "frame-input refusal: "
                   "unknown-cursor-shape\n",
                   "frame 87 cursor unknown shape refuses");
            FCURSOR(8899, 1, SEAT_CURSOR_WAIT);
            FCHECK(0, 11, 0,
                   "frame-input refusal: "
                   "unknown-window\n",
                   "frame 87 cursor unknown window refuses");
            FCURSOR(8801, 1, SEAT_CURSOR_WAIT);
            FCHECK(0, 11, 0,
                   "frame-input refusal: "
                   "duplicate-cursor-seq-conflict\n",
                   "frame 87 cursor dup conflict refuses");
            CHECK(seat_cursor_deposit(
                      1, fsid, 8801, 2,
                      SEAT_CURSOR_WAIT) == 1 &&
                  seat_cursor_deposit(
                      1, fsid, 8801, 3, 99) == -1,
                  "frame 87 cursor deposit in-process");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 4, 1,
                   "cursor hwnd=8801 seq=2 shape=3 "
                   "name=wait\n",
                   "frame 87 snapshot cursor line");
            FINPUT(8801, 11, 5, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=11 kind=5 x=5 y=6 "
                   "code=0 flags=0 queued=1\n",
                   "frame 87 leave after cursor queues");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            SERVE();
            CHECK(rc == 0 && resp_u32(&m, 1) == 1 &&
                  !OUT_HAS("cursor hwnd="),
                  "frame 87 leave clears cursor");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1, "drained=1\n",
                   "frame 87 leave drain after cursor");
            #undef FCURSOR
            /* Key release-all kind 6 (2026-12-25 weave):
             * pressed VKs tracked from kind=4 down/up,
             * snapshot keys-down exact sorted + extended
             * suffix, bad shape (x=5) refuses whole;
             * focus flip away: down refuses unfocused,
             * tracked up + kind 6 queue exempt, untracked
             * up refuses; kind 6 clears + drains exact. */
            #define FINPUT0(hwnd, seq, kind, code, flags) \
                do { F87(2, 1, fsid); \
                    FPUT64(fo, hwnd); FPUT64(fo+8, seq); \
                    FPUT32(fo+16, kind); \
                    FPUT32(fo+20, 0); FPUT32(fo+24, 0); \
                    FPUT32(fo+28, code); \
                    FPUT32(fo+32, flags); \
                    FPUT32(fo+36, 0); \
                    n = 0; \
                    n += build_frame(in + n, \
                        SVC_FRAME_INPUT, fp, fo + 40); \
                } while (0)
            FINPUT0(8801, 12, 4, 160, 1);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=12 kind=4 x=0 y=0 "
                   "code=160 flags=1 queued=1\n",
                   "frame 87 shift down queues");
            FINPUT0(8801, 13, 4, 38, 5);
            FCHECK(1, 2, 2, "queued=2\n",
                   "frame 87 ext arrow down queues");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 4, 1,
                   "keys-down hwnd=8801 count=2 "
                   "codes=38e,160\n",
                   "frame 87 snapshot keys-down exact");
            FINPUT(8801, 14, 6, 0, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 release-all x nonzero refuses");
            CHECK(seat_shell_apply("focus|hwnd:8802") == 1,
                  "frame 87 focus flip for release legs");
            FINPUT0(8801, 14, 4, 66, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 unfocused key down refuses");
            FINPUT0(8801, 14, 4, 160, 2);
            FCHECK(1, 2, 3,
                   "input hwnd=8801 seq=14 kind=4 x=0 y=0 "
                   "code=160 flags=2 queued=3\n",
                   "frame 87 tracked key up exempt queues");
            FINPUT0(8801, 15, 4, 66, 2);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 untracked key up refuses");
            FINPUT0(8801, 15, 6, 0, 0);
            FCHECK(1, 2, 4,
                   "input hwnd=8801 seq=15 kind=6 x=0 y=0 "
                   "code=0 flags=0 queued=4\n",
                   "frame 87 release-all exempt queues");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            SERVE();
            CHECK(rc == 0 && resp_u32(&m, 1) == 1 &&
                  !OUT_HAS("keys-down hwnd="),
                  "frame 87 release-all clears keys-down");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 4,
                   "input-record hwnd=8801 seq=15 kind=6 "
                   "x=0 y=0 code=0 flags=0\n",
                   "frame 87 release-all drain exact");
            CHECK(seat_shell_apply("focus|hwnd:8801") == 1,
                  "frame 87 focus back after release legs");
            /* Button release-all kind 7 (2026-12-25
             * weave): pressed buttons tracked from
             * kind=2 down/up, snapshot buttons-down
             * exact sorted, bad shape (x=5) refuses
             * whole; focus flip away: down refuses
             * unfocused, tracked up + kind 7 queue
             * exempt, untracked up refuses; kind 7
             * clears + drains exact. */
            FINPUT(8801, 16, 2, 0, 1);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=16 kind=2 x=5 y=6 "
                   "code=0 flags=1 queued=1\n",
                   "frame 87 left down queues");
            FINPUT(8801, 17, 2, 4, 1);
            FCHECK(1, 2, 2, "queued=2\n",
                   "frame 87 XBUTTON2 down queues");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 4, 1,
                   "buttons-down hwnd=8801 count=2 "
                   "codes=0,4\n",
                   "frame 87 snapshot buttons-down exact");
            FINPUT(8801, 18, 7, 0, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 button release-all x nonzero "
                   "refuses");
            CHECK(seat_shell_apply("focus|hwnd:8802") == 1,
                  "frame 87 focus flip for button legs");
            FINPUT(8801, 18, 2, 1, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 unfocused button down refuses");
            FINPUT(8801, 18, 2, 4, 2);
            FCHECK(1, 2, 3,
                   "input hwnd=8801 seq=18 kind=2 x=5 y=6 "
                   "code=4 flags=2 queued=3\n",
                   "frame 87 tracked button up exempt queues");
            FINPUT(8801, 19, 2, 1, 2);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 untracked button up refuses");
            FINPUT0(8801, 19, 7, 0, 0);
            FCHECK(1, 2, 4,
                   "input hwnd=8801 seq=19 kind=7 x=0 y=0 "
                   "code=0 flags=0 queued=4\n",
                   "frame 87 button release-all exempt queues");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            SERVE();
            CHECK(rc == 0 && resp_u32(&m, 1) == 1 &&
                  !OUT_HAS("buttons-down hwnd="),
                  "frame 87 button release-all clears "
                  "buttons-down");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 4,
                   "input-record hwnd=8801 seq=19 kind=7 "
                   "x=0 y=0 code=0 flags=0\n",
                   "frame 87 button release-all drain exact");
            CHECK(seat_shell_apply("focus|hwnd:8801") == 1,
                  "frame 87 focus back after button legs");
            /* Key repeat flag 16 (2026-12-25 weave):
             * down A, repeat A queues flags=17 pressed
             * truth unchanged count=1, repeat of
             * unpressed B refuses repeat-not-pressed,
             * repeat+up shape refuses bad-input-event,
             * drain carries repeat record exact. */
            FINPUT0(8801, 20, 4, 65, 1);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=20 kind=4 x=0 y=0 "
                   "code=65 flags=1 queued=1\n",
                   "frame 87 A down before repeat queues");
            FINPUT0(8801, 21, 4, 65, 17);
            FCHECK(1, 2, 2,
                   "input hwnd=8801 seq=21 kind=4 x=0 y=0 "
                   "code=65 flags=17 queued=2\n",
                   "frame 87 A repeat flags=17 queues");
            FINPUT0(8801, 22, 4, 66, 17);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "repeat-not-pressed\n",
                   "frame 87 repeat unpressed refuses");
            FINPUT0(8801, 22, 4, 65, 18);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 repeat+up shape refuses");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 4, 1,
                   "keys-down hwnd=8801 count=1 codes=65\n",
                   "frame 87 repeat keeps keys-down count=1");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 2,
                   "input-record hwnd=8801 seq=21 kind=4 "
                   "x=0 y=0 code=65 flags=17\n",
                   "frame 87 repeat drain exact");
            /* Char-text kind 8 (2026-12-25 weave):
             * scalar queues, surrogate shape refuses
             * bad-input-event, drain exact. */
            FINPUT0(8801, 23, 8, 233, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8801 seq=23 kind=8 x=0 y=0 "
                   "code=233 flags=0 queued=1\n",
                   "frame 87 char-text queues");
            FINPUT0(8801, 24, 8, 55296, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 char surrogate refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "input-record hwnd=8801 seq=23 kind=8 "
                   "x=0 y=0 code=233 flags=0\n",
                   "frame 87 char-text drain exact");
            /* Focus-request kind 9 (2026-12-25 weave):
             * known unfocused 8802 queues seat-exempt,
             * bad shape / unknown refuse, focused truth
             * unchanged (key still unfocused), drain. */
            FINPUT0(8802, 1, 9, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8802 seq=1 kind=9 x=0 y=0 "
                   "code=0 flags=0 queued=1\n",
                   "frame 87 focus-request unfocused queues");
            FINPUT0(8802, 2, 9, 1, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 focus bad shape refuses");
            FINPUT0(8899, 1, 9, 0, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: unknown-window\n",
                   "frame 87 focus unknown refuses");
            FINPUT0(8802, 2, 4, 65, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 focus truth unchanged key refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "input-record hwnd=8802 seq=1 kind=9 "
                   "x=0 y=0 code=0 flags=0\n",
                   "frame 87 focus-request drain exact");
            /* Close-request kind 10 (2026-12-25 weave):
             * known unfocused 8802 queues seat-exempt,
             * bad shape / unknown refuse, window truth
             * unchanged (key still unfocused), drain. */
            FINPUT0(8802, 2, 10, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8802 seq=2 kind=10 x=0 y=0 "
                   "code=0 flags=0 queued=1\n",
                   "frame 87 close-request unfocused queues");
            FINPUT0(8802, 3, 10, 1, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 close bad shape refuses");
            FINPUT0(8899, 1, 10, 0, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: unknown-window\n",
                   "frame 87 close unknown refuses");
            FINPUT0(8802, 3, 4, 65, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 close truth unchanged key refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "input-record hwnd=8802 seq=2 kind=10 "
                   "x=0 y=0 code=0 flags=0\n",
                   "frame 87 close-request drain exact");
            /* Resize-request kind 11 (2026-12-25
             * weave): known unfocused 8802 queues
             * seat-exempt x=w y=h, tail resize
             * coalesces, bad size/unknown refuse,
             * truth unchanged, drain newest only. */
            #define FINPUTXY(hwnd, seq, kind, x, y) \
                do { F87(2, 1, fsid); \
                    FPUT64(fo, hwnd); FPUT64(fo+8, seq); \
                    FPUT32(fo+16, kind); \
                    FPUT32(fo+20, x); FPUT32(fo+24, y); \
                    FPUT32(fo+28, 0); \
                    FPUT32(fo+32, 0); \
                    FPUT32(fo+36, 0); \
                    n = 0; \
                    n += build_frame(in + n, \
                        SVC_FRAME_INPUT, fp, fo + 40); \
                } while (0)
            FINPUTXY(8802, 3, 11, 800, 600);
            FCHECK(1, 2, 1,
                   "input hwnd=8802 seq=3 kind=11 x=800 "
                   "y=600 code=0 flags=0 queued=1\n",
                   "frame 87 resize-request unfocused queues");
            FINPUTXY(8802, 4, 11, 1024, 768);
            FCHECK(1, 2, 1,
                   "input-coalesced hwnd=8802 seq=4 "
                   "kind=11 x=1024 y=768 queued=1\n",
                   "frame 87 resize tail coalesces");
            FINPUTXY(8802, 5, 11, 8193, 600);
            FCHECK(0, 2, 0,
                   "frame-input refusal: bad-input-event\n",
                   "frame 87 resize oversize refuses");
            FINPUTXY(8899, 1, 11, 800, 600);
            FCHECK(0, 2, 0,
                   "frame-input refusal: unknown-window\n",
                   "frame 87 resize unknown refuses");
            FINPUT0(8802, 5, 4, 65, 1);
            FCHECK(0, 2, 0,
                   "frame-input refusal: "
                   "unfocused-input-target\n",
                   "frame 87 resize truth unchanged key refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 1,
                   "input-record hwnd=8802 seq=4 kind=11 "
                   "x=1024 y=768 code=0 flags=0\n",
                   "frame 87 resize-request drain newest exact");
            #undef FINPUTXY
            /* Maximize/unmaximize kind 12/13
             * (2026-12-25 weave): known unfocused
             * 8802 queues seat-exempt, bad shape/
             * unknown refuse, drain exact. */
            FINPUT0(8802, 6, 12, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8802 seq=6 kind=12 "
                   "x=0 y=0 code=0 flags=0 queued=1\n",
                   "frame 87 maximize unfocused queues");
            FINPUT0(8802, 7, 13, 0, 0);
            FCHECK(1, 2, 2,
                   "input hwnd=8802 seq=7 kind=13 "
                   "x=0 y=0 code=0 flags=0 queued=2\n",
                   "frame 87 unmaximize unfocused queues");
            FINPUT0(8899, 1, 12, 0, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: unknown-window\n",
                   "frame 87 maximize unknown refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 2,
                   "input-record hwnd=8802 seq=6 kind=12 "
                   "x=0 y=0 code=0 flags=0\n"
                   "input-record hwnd=8802 seq=7 kind=13 "
                   "x=0 y=0 code=0 flags=0\n",
                   "frame 87 maximize/unmaximize drain exact");
            /* Fullscreen/unfullscreen kind 14/15
             * (2026-12-25 weave): known unfocused
             * 8802 queues seat-exempt, unknown
             * refuses, drain exact. Shell pending
             * pin/unpin 14/15 is a distinct channel. */
            FINPUT0(8802, 8, 14, 0, 0);
            FCHECK(1, 2, 1,
                   "input hwnd=8802 seq=8 kind=14 "
                   "x=0 y=0 code=0 flags=0 queued=1\n",
                   "frame 87 fullscreen unfocused queues");
            FINPUT0(8802, 9, 15, 0, 0);
            FCHECK(1, 2, 2,
                   "input hwnd=8802 seq=9 kind=15 "
                   "x=0 y=0 code=0 flags=0 queued=2\n",
                   "frame 87 unfullscreen unfocused queues");
            FINPUT0(8899, 1, 14, 0, 0);
            FCHECK(0, 2, 0,
                   "frame-input refusal: unknown-window\n",
                   "frame 87 fullscreen unknown refuses");
            F87(3, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 3, 2,
                   "input-record hwnd=8802 seq=8 kind=14 "
                   "x=0 y=0 code=0 flags=0\n"
                   "input-record hwnd=8802 seq=9 kind=15 "
                   "x=0 y=0 code=0 flags=0\n",
                   "frame 87 fullscreen/unfullscreen drain exact");
            #undef FINPUT0
            /* Pull-pixels exact tail + drift refusal. */
            F87(5, 1, fsid);
            FPUT64(fo, 8801); FPUT64(fo+8, 2);
            FPUT32(fo+16, cks); FPUT32(fo+20, 0);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp,
                             fo + 24);
            SERVE();
            CHECK(rc == 0 && resp_status(&m) == STATUS_OK &&
                  resp_u32(&m, 1) == 1 &&
                  resp_u32(&m, 2) == 5 &&
                  resp_u32(&m, 4) == 1 &&
                  m.out_len == 12 + 24 + resp_u32(&m, 5) + 32 &&
                  OUT_HAS("pixels hwnd=8801 "
                      "rail_surface=88 seq=2 "
                      "geometry=10,20 4x2 format=1 "
                      "nonzero-pixels=8") &&
                  memcmp(m.out + m.out_len - 32, px, 32) == 0,
                  "frame 87 pull pixels exact tail");
            F87(5, 1, fsid);
            FPUT64(fo, 8801); FPUT64(fo+8, 1);
            FPUT32(fo+16, cks); FPUT32(fo+20, 0);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp,
                             fo + 24);
            FCHECK(0, 5, 0,
                   "frame-input refusal: pixel-drift\n",
                   "frame 87 pull drift refuses");
            F87(5, 1, fsid);
            FPUT64(fo, 8802); FPUT64(fo+8, 1);
            FPUT32(fo+16, cks); FPUT32(fo+20, 0);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp,
                             fo + 24);
            FCHECK(0, 5, 0,
                   "frame-input refusal: unknown-surface\n",
                   "frame 87 pull unknown refuses");
            /* Record sid/session mismatch refuse whole. */
            F87(4, 1, "S-1-5-21-999-888-777-1002");
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(0, 4, 0,
                   "frame-input refusal: sid-mismatch\n",
                   "frame 87 sid mismatch refuses");
            F87(4, 2, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(0, 4, 0,
                   "frame-input refusal: session-mismatch\n",
                   "frame 87 session mismatch refuses");
            F87(4, 1, fsid);
            n = 0;
            n += build_frame(in + n, SVC_FRAME_INPUT, fp, fo);
            FCHECK(1, 4, 1,
                   "surface hwnd=8801 rail_surface=88 seq=2 "
                   "geometry=10,20 4x2 format=1 "
                   "nonzero-pixels=8",
                   "frame 87 snapshot surface exact");
            #undef FFRAME
            #undef FINPUT
            #undef FCHECK
            #undef F87
            #undef FPUT64
            #undef FPUT32
        }
        /* Guest frame origination (2026-12-25 weave):
         * agent captures current windows, downscales
         * to the svc87 inline cap, deposits through
         * seat_frame_deposit under the originated
         * identity; seat state above is armed
         * session 1 + markers + hwnd:8801/8802.
         * Agent prev truth set white-box to those
         * windows (8802 minimized). Membrane,
         * established=false, fake capture only. */
        {
            static struct shell_agent fag;
            struct fake_capture fc;
            struct shell_agent_frame_result fres;
            uint32_t ow = 0, oh = 0;
            int frc;
            CHECK(shell_agent_frame_fit(64, 48, &ow,
                                        &oh) == 0 &&
                  ow == 64 && oh == 48,
                  "frame fit native size unchanged");
            CHECK(shell_agent_frame_fit(1920, 1080,
                                        &ow, &oh) == 0 &&
                  ow == 160 && oh == 90,
                  "frame fit 1080p downscales to cap");
            CHECK(shell_agent_frame_fit(16384, 16,
                                        &ow, &oh) == 0 &&
                  ow == 1024 && oh == 1,
                  "frame fit wide strip dim cap");
            CHECK(shell_agent_frame_fit(0, 48, &ow,
                                        &oh) == -1,
                  "frame fit zero refuses");
            shell_agent_init(&fag);
            memset(&fc, 0, sizeof(fc));
            fc.w = 256;
            fc.h = 192;
            fc.seed = 3;
            /* No identity originated: whole poll
             * refused, zero captures. */
            frc = shell_agent_frame_poll(
                &fag, fake_capture_fn, &fc,
                frame_sink_fn, NULL, &fres);
            CHECK(frc == 1 && fc.calls == 0 &&
                  fres.deposited == 0 &&
                  fres.established == 0,
                  "frame poll no identity refuses whole");
            snprintf(fag.identity_tip,
                     sizeof(fag.identity_tip),
                     "sid=S-1-5-21-111-222-333-1001 "
                     "session=1");
            fag.identity_present = 1;
            fag.nprev = 3;
            snprintf(fag.prev[0].id,
                     sizeof(fag.prev[0].id),
                     "hwnd:8801");
            snprintf(fag.prev[1].id,
                     sizeof(fag.prev[1].id),
                     "hwnd:8802");
            fag.prev[1].minimized = 1;
            snprintf(fag.prev[2].id,
                     sizeof(fag.prev[2].id),
                     "hwnd:9999");
            /* 8801 deposits native 256x192 seq1 (seat
             * surface seq was 2 from wire legs, so
             * seq1 refuses stale whole: sink refusal
             * counted, seq not advanced), 8802 skips
             * minimized, 9999 unknown-window refuses. */
            frc = shell_agent_frame_poll(
                &fag, fake_capture_fn, &fc,
                frame_sink_fn, NULL, &fres);
            CHECK(frc == 0 && fres.deposited == 0 &&
                  fres.refused == 2 &&
                  fres.skipped == 1 &&
                  fag.nprev_frame == 0,
                  "frame poll stale+unknown refuse exact");
            /* Seat surface seq2 held; agent seq must
             * pass it: seed prev_frame seq2, changed
             * capture deposits seq3 exact. */
            fag.prev_frame[0].hwnd = 8801;
            fag.prev_frame[0].seq = 2;
            fag.nprev_frame = 1;
            fag.nprev = 2;
            frc = shell_agent_frame_poll(
                &fag, fake_capture_fn, &fc,
                frame_sink_fn, NULL, &fres);
            CHECK(frc == 0 && fres.deposited == 1 &&
                  fres.refused == 0 &&
                  fres.skipped == 1 &&
                  fag.prev_frame[0].seq == 3 &&
                  fag.prev_frame[0].w == 256 &&
                  fag.prev_frame[0].h == 192,
                  "frame poll deposits native seq3");
            /* Unchanged capture: no deposit. */
            frc = shell_agent_frame_poll(
                &fag, fake_capture_fn, &fc,
                frame_sink_fn, NULL, &fres);
            CHECK(frc == 0 && fres.deposited == 0 &&
                  fres.unchanged == 1 &&
                  fag.prev_frame[0].seq == 3,
                  "frame poll unchanged deposits nothing");
            /* Blank capture refuses, seq held. */
            fc.blank = 1;
            frc = shell_agent_frame_poll(
                &fag, fake_capture_fn, &fc,
                frame_sink_fn, NULL, &fres);
            CHECK(frc == 0 && fres.deposited == 0 &&
                  fres.refused == 1 &&
                  fag.prev_frame[0].seq == 3,
                  "frame poll blank capture refused");
            /* Changed capture deposits seq4; wire
             * snapshot shows the originated surface. */
            fc.blank = 0;
            fc.seed = 9;
            frc = shell_agent_frame_poll(
                &fag, fake_capture_fn, &fc,
                frame_sink_fn, NULL, &fres);
            CHECK(frc == 0 && fres.deposited == 1 &&
                  fag.prev_frame[0].seq == 4,
                  "frame poll changed deposits seq4");
            /* Cursor origination: shape change deposits
             * verb 11, unchanged nothing, unknown/custom
             * refuses whole, pointer over desktop
             * deposits default reset. Seat cursor truth
             * was leave-cleared above, seq starts 1. */
            {
                struct fake_cursor fcu;
                struct shell_agent_cursor_result cres;
                memset(&fcu, 0, sizeof(fcu));
                fcu.hwnd = 8801;
                fcu.shape = SEAT_CURSOR_TEXT;
                frc = shell_agent_cursor_poll(
                    &fag, fake_cursor_fn, &fcu,
                    cursor_sink_fn, NULL, &cres);
                CHECK(frc == 0 && cres.deposited == 1 &&
                      cres.established == 0 &&
                      fag.prev_cursor.seq == 1,
                      "cursor poll deposits text seq1");
                frc = shell_agent_cursor_poll(
                    &fag, fake_cursor_fn, &fcu,
                    cursor_sink_fn, NULL, &cres);
                CHECK(frc == 0 && cres.unchanged == 1 &&
                      fag.prev_cursor.seq == 1,
                      "cursor poll unchanged deposits nothing");
                fcu.fail = 1;
                frc = shell_agent_cursor_poll(
                    &fag, fake_cursor_fn, &fcu,
                    cursor_sink_fn, NULL, &cres);
                CHECK(frc == 0 && cres.refused == 1 &&
                      fag.prev_cursor.seq == 1 &&
                      fag.prev_cursor.shape ==
                          SEAT_CURSOR_TEXT,
                      "cursor poll unknown refuses whole");
                fcu.fail = 0;
                fcu.hwnd = 0; /* desktop */
                frc = shell_agent_cursor_poll(
                    &fag, fake_cursor_fn, &fcu,
                    cursor_sink_fn, NULL, &cres);
                CHECK(frc == 0 && cres.reset == 1 &&
                      fag.prev_cursor.seq == 2 &&
                      fag.prev_cursor.shape ==
                          SEAT_CURSOR_DEFAULT,
                      "cursor poll desktop resets default");
            }
            {
                static uint8_t sp[64];
                const char *ssid =
                    "S-1-5-21-111-222-333-1001";
                size_t sn = strlen(ssid);
                memset(sp, 0, sizeof(sp));
                sp[0] = 1;
                sp[4] = 4;
                sp[8] = 1;
                sp[12] = (uint8_t)sn;
                memcpy(sp + 16, ssid, sn);
                n = 0;
                n += build_frame(in + n,
                                 SVC_FRAME_INPUT, sp,
                                 16 + sn);
                SERVE();
                CHECK(rc == 0 &&
                      resp_status(&m) == STATUS_OK &&
                      OUT_HAS("surface hwnd=8801 "
                              "rail_surface=88 seq=4 "
                              "geometry=10,20 256x192 "
                              "format=1"),
                      "frame originated surface snapshot");
            }
            /* Native wire legs (2026-12-25 weave):
             * verb 5 refuses the native surface whole
             * (frame-too-large-for-pull), pull-chunk
             * tail slice exact, abort no-staging.
             * Surface seq4 256x192 seed9 above, alpha
             * forced opaque by the agent. */
            {
                static uint8_t wp[256];
                const char *wsid =
                    "S-1-5-21-111-222-333-1001";
                size_t wn = strlen(wsid);
                uint32_t csum = 0x811c9dc5u, i2;
                for (i2 = 0; i2 < 256u * 192u * 4u;
                     i2++) {
                    uint8_t b = (i2 % 4u == 3u) ? 255
                        : (uint8_t)(9u + i2 * 7u);
                    csum ^= b;
                    csum *= 0x01000193u;
                }
                memset(wp, 0, sizeof(wp));
                wp[0] = 1; wp[4] = 5; wp[8] = 1;
                wp[12] = (uint8_t)wn;
                memcpy(wp + 16, wsid, wn);
                wp[16 + wn] = 0x61; wp[17 + wn] = 0x22;
                wp[24 + wn] = 4;
                memcpy(wp + 32 + wn, &csum, 4);
                n = 0;
                n += build_frame(in + n,
                                 SVC_FRAME_INPUT, wp,
                                 16 + wn + 24);
                SERVE();
                CHECK(rc == 0 &&
                      OUT_HAS("frame-input refusal: "
                              "frame-too-large-for-pull"),
                      "native verb5 pull too large");
                /* Pull-chunk last 100 bytes exact. */
                memset(wp, 0, sizeof(wp));
                wp[0] = 1; wp[4] = 10; wp[8] = 1;
                wp[12] = (uint8_t)wn;
                memcpy(wp + 16, wsid, wn);
                wp[16 + wn] = 0x61; wp[17 + wn] = 0x22;
                wp[24 + wn] = 4;
                memcpy(wp + 32 + wn, &csum, 4);
                {
                    uint64_t off = 256ull * 192 * 4 - 100;
                    uint32_t ln = 100;
                    memcpy(wp + 40 + wn, &off, 8);
                    memcpy(wp + 48 + wn, &ln, 4);
                }
                n = 0;
                n += build_frame(in + n,
                                 SVC_FRAME_INPUT, wp,
                                 16 + wn + 40);
                SERVE();
                {
                    int tail_ok = rc == 0 &&
                        OUT_HAS("frame-input verb="
                                "pull-chunk") &&
                        OUT_HAS("chunk hwnd=8801 seq=4 "
                                "offset=196508 "
                                "chunk-bytes=100") &&
                        m.out_len >= 100;
                    if (tail_ok) {
                        const uint8_t *tail =
                            m.out + m.out_len - 100;
                        uint32_t k2;
                        for (k2 = 0; k2 < 100; k2++) {
                            uint32_t idx =
                                256u * 192u * 4u - 100 + k2;
                            uint8_t want =
                                (idx % 4u == 3u) ? 255
                                : (uint8_t)(9u +
                                            idx * 7u);
                            if (tail[k2] != want)
                                tail_ok = 0;
                        }
                    }
                    CHECK(tail_ok,
                          "native pull-chunk tail exact");
                }
                /* Abort with no staging refuses exact. */
                memset(wp, 0, sizeof(wp));
                wp[0] = 1; wp[4] = 9; wp[8] = 1;
                wp[12] = (uint8_t)wn;
                memcpy(wp + 16, wsid, wn);
                wp[16 + wn] = 0x61; wp[17 + wn] = 0x22;
                wp[24 + wn] = 5;
                n = 0;
                n += build_frame(in + n,
                                 SVC_FRAME_INPUT, wp,
                                 16 + wn + 16);
                SERVE();
                CHECK(rc == 0 &&
                      OUT_HAS("frame-input refusal: "
                              "no-staging"),
                      "frame abort no staging refuses");
            }
            /* Direct deposit malformed args refuse
             * -1, nothing touched. */
            CHECK(seat_frame_deposit(
                      1, "S-1-5-21-111-222-333-1001",
                      8801, 5, 10, 20, 4, 2, NULL,
                      32) == -1 &&
                  seat_frame_deposit(
                      0, "S-1-5-21-111-222-333-1001",
                      8801, 5, 10, 20, 4, 2,
                      fake_capture_buf, 32) == -1,
                  "frame deposit malformed refuses");
        }
        #undef ENV_CHECK
        #undef SHELL_CHECK
        #undef CLIP_CHECK
        #undef END_CHECK
        #undef ARM_FRAME
        #undef SERVE
        #undef OUT_HAS
    }

    printf(failures ? "RESULT FAIL %d\n" : "RESULT PASS all\n", failures);
    return failures ? 1 : 0;
}
