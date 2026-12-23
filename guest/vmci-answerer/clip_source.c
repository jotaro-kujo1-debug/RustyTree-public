/* clip_source.c — real guest clipboard change source core.
 * See clip_source.h for the shape and exact semantics:
 * sequence dedupe, dirty/sequence coalescing, fail-closed
 * examination and render, UTF-16LE -> UTF-8 supply bytes,
 * established=false owned by the listener/svc85 layer. */
#include "clip_source.h"

#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)

/* Render unit buffer. The listener caps supply bytes at
 * what fits one svc85 frame hex-encoded (under
 * SEAT_MAX_FRAME/2 bytes); every UTF-16 unit converts to
 * at least one UTF-8 byte (surrogate pair: 2 units -> 4
 * bytes; lone surrogate -> 3), so text that could fit
 * the byte cap has at most cap+1 units including the
 * terminator. SEAT_MAX_FRAME/2 units therefore never
 * refuses text the byte cap would have accepted. */
static uint16_t clip_units[SEAT_MAX_FRAME / 2];

static int ops_valid(const struct clip_source_ops *ops)
{
    return ops && ops->start && ops->stop &&
           ops->pump_dirty && ops->sequence &&
           ops->examine && ops->read_text;
}

void clip_source_init(struct clip_source *s,
                      const struct clip_source_ops *ops,
                      void *ctx)
{
    if (!s)
        return;
    memset(s, 0, sizeof(*s));
    s->ops = ops;
    s->ctx = ctx;
}

int clip_source_start(struct clip_source *s)
{
    if (!s || s->started || !ops_valid(s->ops))
        return -1;
    if (s->ops->start(s->ctx) != 0)
        return -1; /* fail closed, nothing registered */
    s->started = 1;
    s->dirty_pending = 0;
    return 0;
}

void clip_source_stop(struct clip_source *s)
{
    if (!s || !s->started)
        return;
    s->ops->stop(s->ctx);
    s->started = 0;
    s->dirty_pending = 0;
    /* have_seq/last_seq/emitted_text survive: restart
     * dedupe, and a change while stopped still emits. */
}

void clip_source_note_own_change(struct clip_source *s,
                                 uint32_t seq)
{
    if (!s || seq == 0)
        return;
    s->have_seq = 1;
    s->last_seq = seq;
    s->dirty_pending = 0;
}

int clip_source_poll(void *ctx, struct clip_change_event *ev)
{
    struct clip_source *s = ctx;
    uint32_t seq, eseq;
    int dirty, has_text;

    if (!s || !ev || !s->started)
        return -1;
    dirty = s->ops->pump_dirty(s->ctx);
    if (dirty < 0)
        return -1;
    if (dirty)
        s->dirty_pending = 1;
    seq = s->ops->sequence(s->ctx);
    if (seq == 0)
        return -1; /* no clipboard access; retry, dirty kept */
    if (s->have_seq && seq == s->last_seq) {
        /* Same sequence: dirty message was a coalesced
         * echo of the change already emitted. */
        s->dirty_pending = 0;
        return 0;
    }
    /* Changed (or first poll): examine under
     * OpenClipboard so the event sequence names the
     * state actually examined. Failure consumes
     * nothing; the next poll retries the same change. */
    if (s->ops->examine(s->ctx, &eseq, &has_text) != 0)
        return -1;
    if (eseq == 0)
        return -1;
    s->dirty_pending = 0;
    if (s->have_seq && eseq == s->last_seq)
        return 0; /* raced back to the emitted sequence */
    s->have_seq = 1;
    s->last_seq = eseq;
    if (!has_text && !s->emitted_text)
        return 0; /* baseline / repeat clear: seat already
                     clear, no generation churn */
    memset(ev, 0, sizeof(*ev));
    ev->seq = eseq;
    if (has_text) {
        ev->kind = CLIP_CHANGE_CHANGED;
        memcpy(ev->formats_csv, "cf-unicodetext",
               sizeof("cf-unicodetext"));
        s->emitted_text = 1;
    } else {
        ev->kind = CLIP_CHANGE_CLEARED;
        s->emitted_text = 0;
    }
    return 1;
}

int32_t clip_utf16_to_utf8(const uint16_t *units, size_t n_units,
                           uint8_t *out, size_t cap,
                           size_t *out_len)
{
    size_t i = 0, len = 0;

    if (!out_len || (n_units > 0 && !units) ||
        (cap > 0 && !out))
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (n_units > 0 && units[n_units - 1] == 0)
        n_units--; /* one CF_UNICODETEXT terminator */
    while (i < n_units) {
        uint32_t cp = units[i];
        size_t adv = 1, need;
        if (cp >= 0xd800 && cp <= 0xdbff) {
            if (i + 1 < n_units && units[i + 1] >= 0xdc00 &&
                units[i + 1] <= 0xdfff) {
                cp = 0x10000u + ((cp - 0xd800u) << 10) +
                     (units[i + 1] - 0xdc00u);
                adv = 2;
            } else {
                cp = 0xfffd; /* lone high surrogate */
            }
        } else if (cp >= 0xdc00 && cp <= 0xdfff) {
            cp = 0xfffd; /* lone low surrogate */
        }
        need = cp < 0x80 ? 1 : cp < 0x800 ? 2 :
               cp < 0x10000 ? 3 : 4;
        if (len + need > cap) {
            if (out && cap > 0)
                memset(out, 0, cap); /* wipe partial payload */
            return STATUS_BUFFER_TOO_SMALL;
        }
        if (need == 1) {
            out[len] = (uint8_t)cp; /* embedded NUL kept */
        } else if (need == 2) {
            out[len] = (uint8_t)(0xc0 | (cp >> 6));
            out[len + 1] = (uint8_t)(0x80 | (cp & 0x3f));
        } else if (need == 3) {
            out[len] = (uint8_t)(0xe0 | (cp >> 12));
            out[len + 1] =
                (uint8_t)(0x80 | ((cp >> 6) & 0x3f));
            out[len + 2] = (uint8_t)(0x80 | (cp & 0x3f));
        } else {
            out[len] = (uint8_t)(0xf0 | (cp >> 18));
            out[len + 1] =
                (uint8_t)(0x80 | ((cp >> 12) & 0x3f));
            out[len + 2] =
                (uint8_t)(0x80 | ((cp >> 6) & 0x3f));
            out[len + 3] = (uint8_t)(0x80 | (cp & 0x3f));
        }
        len += need;
        i += adv;
    }
    *out_len = len;
    return STATUS_OK;
}

int32_t clip_source_render(void *ctx, const char *format_token,
                           uint8_t *out, size_t cap,
                           size_t *out_len)
{
    struct clip_source *s = ctx;
    size_t units = 0;
    uint32_t seq = 0;
    int rc;
    int32_t st;

    if (!out_len)
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (!s || !format_token || !out)
        return STATUS_INVALID_PARAMETER;
    if (strcmp(format_token, "cf-unicodetext") != 0)
        return STATUS_NOT_IMPLEMENTED; /* CF_HDROP deferred */
    if (!s->started)
        return STATUS_UNSUCCESSFUL;
    rc = s->ops->read_text(s->ctx, clip_units,
                           SEAT_MAX_FRAME / 2, &units, &seq);
    if (rc == CLIP_READ_NO_TEXT) {
        memset(clip_units, 0, sizeof(clip_units));
        return STATUS_OBJECT_NAME_NOT_FOUND;
    }
    if (rc == CLIP_READ_TOO_SMALL) {
        memset(clip_units, 0, sizeof(clip_units));
        return STATUS_BUFFER_TOO_SMALL; /* refused whole */
    }
    if (rc != CLIP_READ_OK) {
        memset(clip_units, 0, sizeof(clip_units));
        return STATUS_UNSUCCESSFUL; /* open/lock failure */
    }
    if (s->have_seq && seq != s->last_seq) {
        /* Clipboard moved since the advertisement: never
         * supply newer bytes under the old generation.
         * The next poll advertises the new sequence. */
        memset(clip_units, 0, sizeof(clip_units));
        return STATUS_UNSUCCESSFUL;
    }
    st = clip_utf16_to_utf8(clip_units, units, out, cap,
                            out_len);
    memset(clip_units, 0, sizeof(clip_units));
    return st;
}
