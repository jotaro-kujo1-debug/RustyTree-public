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
/* Raw DROPFILES block copy, same bound reasoning: a file
 * list whose canonical UTF-8 form fits the supply byte
 * cap has a DROPFILES block under twice that (UTF-16
 * paths + 20-byte header), and SEAT_MAX_FRAME/2 bytes
 * here never refuses a list the byte cap would accept
 * for paths up to the frame bound in practice; anything
 * larger refuses whole BUFFER_TOO_SMALL, never cut. */
static uint8_t clip_drop[SEAT_MAX_FRAME / 2];

static int ops_valid(const struct clip_source_ops *ops)
{
    return ops && ops->start && ops->stop &&
           ops->pump_dirty && ops->sequence &&
           ops->examine && ops->read_text && ops->read_hdrop;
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
    /* have_seq/last_seq/emitted survive: restart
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
    int dirty, has_text, has_hdrop, now;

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
    if (s->ops->examine(s->ctx, &eseq, &has_text,
                        &has_hdrop) != 0)
        return -1;
    if (eseq == 0)
        return -1;
    s->dirty_pending = 0;
    if (s->have_seq && eseq == s->last_seq)
        return 0; /* raced back to the emitted sequence */
    s->have_seq = 1;
    s->last_seq = eseq;
    now = (has_text ? 1 : 0) | (has_hdrop ? 2 : 0);
    if (!now && !s->emitted)
        return 0; /* baseline / repeat clear: seat already
                     clear, no generation churn */
    memset(ev, 0, sizeof(*ev));
    ev->seq = eseq;
    if (now) {
        const char *csv = now == 3 ? "cf-unicodetext,cf-hdrop"
                        : now == 1 ? "cf-unicodetext"
                                   : "cf-hdrop";
        ev->kind = CLIP_CHANGE_CHANGED;
        memcpy(ev->formats_csv, csv, strlen(csv) + 1);
        s->emitted = now;
    } else {
        ev->kind = CLIP_CHANGE_CLEARED;
        s->emitted = 0;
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

/* Canonical seat file-list path check on UTF-8 bytes
 * (mirror seat-clipboard valid_file_list_path): absolute
 * POSIX (not //), drive, or UNC with server+share; no
 * control bytes, no dot components. 1 ok, 0 refuse. */
static int clip_path_ok(const uint8_t *p, size_t len)
{
    size_t i, start = 0;
    int win = 0;
    if (len == 0 || len > 4096)
        return 0;
    for (i = 0; i < len; i++)
        if (p[i] < 0x20 || p[i] == 0x7f ||
            (p[i] == 0xc2 && i + 1 < len &&
             p[i + 1] >= 0x80 && p[i + 1] <= 0x9f))
            return 0; /* incl. UTF-8 C1 controls, as Rust */
    if (p[0] == '/') {
        if (len > 1 && p[1] == '/')
            return 0;
    } else if (len >= 3 &&
               ((p[0] >= 'A' && p[0] <= 'Z') ||
                (p[0] >= 'a' && p[0] <= 'z')) &&
               p[1] == ':' && (p[2] == '\\' || p[2] == '/')) {
        win = 1;
        start = 2;
    } else if (len >= 2 && p[0] == '\\' && p[1] == '\\') {
        size_t a = 2, b;
        win = 1;
        while (a < len && p[a] != '\\' && p[a] != '/') a++;
        if (a == 2 || a >= len)
            return 0; /* empty server or no share */
        b = a + 1;
        a = b;
        while (a < len && p[a] != '\\' && p[a] != '/') a++;
        if (a == b)
            return 0; /* empty share */
    } else {
        return 0; /* relative: refuse whole */
    }
    i = start;
    for (;;) {
        size_t j = i;
        while (j < len && p[j] != '/' && (!win || p[j] != '\\'))
            j++;
        if ((j - i == 1 && p[i] == '.') ||
            (j - i == 2 && p[i] == '.' && p[i + 1] == '.'))
            return 0;
        if (j >= len)
            break;
        i = j + 1;
    }
    return 1;
}

static uint32_t clip_u32le(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

int32_t clip_dropfiles_to_file_list(const uint8_t *bytes,
                                    size_t len,
                                    uint8_t *out, size_t cap,
                                    size_t *out_len)
{
    size_t off, pos, total = 0, count = 0;
    if (!out_len || (cap > 0 && !out))
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (!bytes || len < 20)
        return STATUS_INVALID_PARAMETER;
    if (clip_u32le(bytes + 16) == 0)
        return STATUS_NOT_IMPLEMENTED; /* ANSI: no codepage */
    off = clip_u32le(bytes);
    if (off < 20 || off >= len || (off & 1))
        return STATUS_INVALID_PARAMETER;
    pos = off;
    for (;;) {
        size_t start = pos, units, i, need = 0;
        int32_t st;
        /* One UTF-16 string up to its NUL, inside block. */
        while (pos + 2 <= len &&
               (bytes[pos] || bytes[pos + 1]))
            pos += 2;
        if (pos + 2 > len)
            goto invalid; /* no terminator inside block */
        units = (pos - start) / 2;
        pos += 2; /* consume NUL */
        if (units == 0)
            break; /* double NUL: end of list */
        if (++count > 256)
            goto invalid;
        /* Lone surrogate / control refuses whole: a path
         * is never silently rewritten with U+FFFD. */
        for (i = 0; i < units; i++) {
            uint16_t u = (uint16_t)(bytes[start + 2 * i] |
                         (bytes[start + 2 * i + 1] << 8));
            if (u < 0x20 || (u >= 0x7f && u <= 0x9f))
                goto invalid;
            if (u >= 0xd800 && u <= 0xdbff) {
                uint16_t v;
                if (i + 1 >= units)
                    goto invalid;
                v = (uint16_t)(bytes[start + 2 * i + 2] |
                    (bytes[start + 2 * i + 3] << 8));
                if (v < 0xdc00 || v > 0xdfff)
                    goto invalid;
                i++;
            } else if (u >= 0xdc00 && u <= 0xdfff) {
                goto invalid;
            }
        }
        {
            /* Convert into a stack-free second pass: units
             * staged through clip_units is render-only, so
             * convert from a local view by copying units. */
            static uint16_t stage[SEAT_MAX_FRAME / 2];
            if (units > SEAT_MAX_FRAME / 2)
                goto invalid;
            for (i = 0; i < units; i++)
                stage[i] = (uint16_t)(bytes[start + 2 * i] |
                           (bytes[start + 2 * i + 1] << 8));
            st = clip_utf16_to_utf8(stage, units,
                                    out ? out + total : NULL,
                                    total < cap ? cap - total : 0,
                                    &need);
            memset(stage, 0, units * sizeof(uint16_t));
        }
        if (st == STATUS_BUFFER_TOO_SMALL) {
            if (out && cap > 0)
                memset(out, 0, cap);
            return STATUS_BUFFER_TOO_SMALL;
        }
        if (st != STATUS_OK || need == 0 ||
            !clip_path_ok(out + total, need))
            goto invalid;
        total += need;
        if (total + 1 > cap) {
            if (out && cap > 0)
                memset(out, 0, cap);
            return STATUS_BUFFER_TOO_SMALL;
        }
        out[total++] = '\n';
    }
    if (count == 0)
        goto invalid; /* empty list */
    /* Trailing bytes past the double NUL: zero padding
     * only (GlobalSize slack), nonzero refuses. */
    while (pos < len)
        if (bytes[pos++])
            goto invalid;
    *out_len = total;
    return STATUS_OK;
invalid:
    if (out && cap > 0)
        memset(out, 0, cap);
    *out_len = 0;
    return STATUS_INVALID_PARAMETER;
}

/* Strict UTF-8 decode one codepoint; 0 ok. */
static int clip_utf8_decode(const uint8_t *p, size_t len,
                            uint32_t *cp, size_t *adv)
{
    uint8_t c = p[0];
    if (c < 0x80) { *cp = c; *adv = 1; return 0; }
    if ((c & 0xe0) == 0xc0 && len >= 2 &&
        (p[1] & 0xc0) == 0x80) {
        *cp = ((uint32_t)(c & 0x1f) << 6) | (p[1] & 0x3f);
        *adv = 2;
        return *cp < 0x80 ? -1 : 0;
    }
    if ((c & 0xf0) == 0xe0 && len >= 3 &&
        (p[1] & 0xc0) == 0x80 && (p[2] & 0xc0) == 0x80) {
        *cp = ((uint32_t)(c & 0x0f) << 12) |
              ((uint32_t)(p[1] & 0x3f) << 6) | (p[2] & 0x3f);
        *adv = 3;
        return (*cp < 0x800 ||
                (*cp >= 0xd800 && *cp <= 0xdfff)) ? -1 : 0;
    }
    if ((c & 0xf8) == 0xf0 && len >= 4 &&
        (p[1] & 0xc0) == 0x80 && (p[2] & 0xc0) == 0x80 &&
        (p[3] & 0xc0) == 0x80) {
        *cp = ((uint32_t)(c & 0x07) << 18) |
              ((uint32_t)(p[1] & 0x3f) << 12) |
              ((uint32_t)(p[2] & 0x3f) << 6) | (p[3] & 0x3f);
        *adv = 4;
        return (*cp < 0x10000 || *cp > 0x10ffff) ? -1 : 0;
    }
    return -1;
}

int32_t clip_file_list_to_dropfiles(const uint8_t *bytes,
                                    size_t len,
                                    uint8_t *out, size_t cap,
                                    size_t *out_len)
{
    size_t pos = 0, total = 20, count = 0;
    if (!out_len || (cap > 0 && !out))
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (!bytes || len == 0 || bytes[len - 1] != '\n')
        return STATUS_INVALID_PARAMETER;
    if (cap < 22) {
        if (out && cap > 0)
            memset(out, 0, cap);
        return STATUS_BUFFER_TOO_SMALL;
    }
    memset(out, 0, 20);
    out[0] = 20; /* pFiles */
    out[16] = 1; /* fWide */
    while (pos < len) {
        size_t start = pos, i;
        while (pos < len && bytes[pos] != '\n')
            pos++;
        if (pos >= len || pos == start)
            goto invalid;
        if (++count > 256 ||
            !clip_path_ok(bytes + start, pos - start))
            goto invalid;
        if (bytes[start] == '/') {
            if (out && cap > 0)
                memset(out, 0, cap);
            return STATUS_NOT_IMPLEMENTED; /* POSIX: no map */
        }
        i = start;
        while (i < pos) {
            uint32_t cp;
            size_t adv;
            if (clip_utf8_decode(bytes + i, pos - i,
                                 &cp, &adv) != 0 ||
                cp < 0x20 || (cp >= 0x7f && cp <= 0x9f))
                goto invalid;
            i += adv;
            if (cp < 0x10000) {
                if (total + 2 > cap)
                    goto too_small;
                out[total++] = (uint8_t)cp;
                out[total++] = (uint8_t)(cp >> 8);
            } else {
                uint32_t v = cp - 0x10000;
                uint16_t hi = (uint16_t)(0xd800 + (v >> 10));
                uint16_t lo = (uint16_t)(0xdc00 + (v & 0x3ff));
                if (total + 4 > cap)
                    goto too_small;
                out[total++] = (uint8_t)hi;
                out[total++] = (uint8_t)(hi >> 8);
                out[total++] = (uint8_t)lo;
                out[total++] = (uint8_t)(lo >> 8);
            }
        }
        if (total + 2 > cap)
            goto too_small;
        out[total++] = 0;
        out[total++] = 0;
        pos++; /* consume LF */
    }
    if (count == 0)
        goto invalid;
    if (total + 2 > cap)
        goto too_small;
    out[total++] = 0;
    out[total++] = 0;
    *out_len = total;
    return STATUS_OK;
too_small:
    if (out && cap > 0)
        memset(out, 0, cap);
    *out_len = 0;
    return STATUS_BUFFER_TOO_SMALL;
invalid:
    if (out && cap > 0)
        memset(out, 0, cap);
    *out_len = 0;
    return STATUS_INVALID_PARAMETER;
}

int32_t clip_source_render(void *ctx, const char *format_token,
                           uint8_t *out, size_t cap,
                           size_t *out_len)
{
    struct clip_source *s = ctx;
    size_t units = 0, nbytes = 0;
    uint32_t seq = 0;
    int rc, hdrop;
    int32_t st;

    if (!out_len)
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (!s || !format_token || !out)
        return STATUS_INVALID_PARAMETER;
    hdrop = strcmp(format_token, "cf-hdrop") == 0;
    if (!hdrop && strcmp(format_token, "cf-unicodetext") != 0)
        return STATUS_NOT_IMPLEMENTED;
    if (!s->started)
        return STATUS_UNSUCCESSFUL;
    if (hdrop) {
        rc = s->ops->read_hdrop(s->ctx, clip_drop,
                                sizeof(clip_drop),
                                &nbytes, &seq);
        if (rc == CLIP_READ_NO_TEXT) {
            memset(clip_drop, 0, sizeof(clip_drop));
            return STATUS_OBJECT_NAME_NOT_FOUND;
        }
        if (rc == CLIP_READ_TOO_SMALL) {
            memset(clip_drop, 0, sizeof(clip_drop));
            return STATUS_BUFFER_TOO_SMALL;
        }
        if (rc != CLIP_READ_OK) {
            memset(clip_drop, 0, sizeof(clip_drop));
            return STATUS_UNSUCCESSFUL;
        }
        if (s->have_seq && seq != s->last_seq) {
            memset(clip_drop, 0, sizeof(clip_drop));
            return STATUS_UNSUCCESSFUL; /* stale generation */
        }
        st = clip_dropfiles_to_file_list(clip_drop, nbytes,
                                         out, cap, out_len);
        memset(clip_drop, 0, sizeof(clip_drop));
        return st;
    }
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
