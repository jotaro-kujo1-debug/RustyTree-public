/* clip_source.c — real guest clipboard change source core.
 * See clip_source.h for the shape and exact semantics:
 * sequence dedupe, dirty/sequence coalescing, fail-closed
 * examination and render, UTF-16LE -> UTF-8 supply bytes,
 * established=false owned by the listener/svc85 layer. */
#include "clip_source.h"

#include <stdio.h>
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
           ops->examine && ops->read_text && ops->read_hdrop &&
           ops->write_formats;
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
    int dirty, has_text, has_hdrop, has_virtual = 0, now;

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
    if (s->ops->examine_virtual &&
        s->ops->examine_virtual(s->ctx, &has_virtual) != 0)
        return -1; /* fail closed, sequence not consumed */
    s->dirty_pending = 0;
    if (s->have_seq && eseq == s->last_seq)
        return 0; /* raced back to the emitted sequence */
    s->have_seq = 1;
    s->last_seq = eseq;
    now = (has_text ? 1 : 0) | (has_hdrop ? 2 : 0) |
          (has_virtual ? 4 : 0);
    if (!now && !s->emitted)
        return 0; /* baseline / repeat clear: seat already
                     clear, no generation churn */
    memset(ev, 0, sizeof(*ev));
    ev->seq = eseq;
    if (now) {
        /* Formats only at advertisement: descriptor and
         * FileContents bytes are fetched at paste time. */
        char *w = ev->formats_csv;
        ev->kind = CLIP_CHANGE_CHANGED;
        *w = '\0';
        if (now & 1) w += sprintf(w, "%scf-unicodetext",
                                  w == ev->formats_csv ? "" : ",");
        if (now & 2) w += sprintf(w, "%scf-hdrop",
                                  w == ev->formats_csv ? "" : ",");
        if (now & 4) w += sprintf(w, "%sfilegroupdescriptorw,filecontents",
                                  w == ev->formats_csv ? "" : ",");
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
    if (strcmp(format_token, "filegroupdescriptorw") == 0) {
        if (!s->started)
            return STATUS_UNSUCCESSFUL;
        if (!s->ops->read_descriptor)
            return STATUS_NOT_IMPLEMENTED;
        rc = s->ops->read_descriptor(s->ctx, clip_drop,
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
        if (rc != CLIP_READ_OK ||
            (s->have_seq && seq != s->last_seq) ||
            nbytes > cap ||
            clip_descriptor_validate(clip_drop, nbytes) !=
                STATUS_OK) {
            memset(clip_drop, 0, sizeof(clip_drop));
            return STATUS_UNSUCCESSFUL;
        }
        memcpy(out, clip_drop, nbytes);
        *out_len = nbytes;
        memset(clip_drop, 0, sizeof(clip_drop));
        return STATUS_OK;
    }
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

/* ---- virtual files (FileGroupDescriptorW +
 * FileContents) ---- */

/* Descriptor validation, same decisions as seat_core.c
 * clip_descriptor_ok / seat-clipboard parse. */
static uint32_t clip_src_u32le(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
int32_t clip_descriptor_validate(const uint8_t *bytes,
                                 size_t len)
{
    uint32_t count, i, j;
    uint64_t declared = 0;
    if (!bytes || len < 4)
        return STATUS_INVALID_PARAMETER;
    count = clip_src_u32le(bytes);
    if (count == 0 || count > 64 ||
        len != 4 + (size_t)count * 592)
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < count; i++) {
        const uint8_t *d = bytes + 4 + (size_t)i * 592;
        uint32_t flags = clip_src_u32le(d);
        size_t n = 0, start = 0, k;
        if ((flags & 0x04) &&
            (clip_src_u32le(d + 36) & 0x10))
            return STATUS_INVALID_PARAMETER;
        if (flags & 0x40) {
            uint64_t v =
                ((uint64_t)clip_src_u32le(d + 64) << 32) |
                clip_src_u32le(d + 68);
            if (v > 64ull * 1024 * 1024)
                return STATUS_INVALID_PARAMETER;
            declared += v;
            if (declared > 128ull * 1024 * 1024)
                return STATUS_INVALID_PARAMETER;
        }
        while (n < 260 &&
               (d[72 + n * 2] || d[73 + n * 2]))
            n++;
        if (n == 0 || n > 259)
            return STATUS_INVALID_PARAMETER;
        for (k = 0; k <= n; k++) {
            uint16_t u = k < n
                ? (uint16_t)(d[72 + k * 2] |
                             ((uint16_t)d[73 + k * 2] << 8))
                : (uint16_t)'\\';
            if (k == n || u == '\\') {
                size_t clen = k - start, stem = clen, m;
                uint16_t last;
                char folded[8];
                if (clen == 0)
                    return STATUS_INVALID_PARAMETER;
                last = (uint16_t)(d[72 + (k - 1) * 2] |
                        ((uint16_t)d[73 + (k - 1) * 2] << 8));
                if (last == '.' || last == ' ')
                    return STATUS_INVALID_PARAMETER;
                if (clen == 1 && last == '.')
                    return STATUS_INVALID_PARAMETER;
                if (clen == 2 && last == '.' &&
                    d[72 + start * 2] == '.' &&
                    d[73 + start * 2] == 0)
                    return STATUS_INVALID_PARAMETER;
                for (m = start; m < k; m++) {
                    uint16_t c = (uint16_t)(
                        d[72 + m * 2] |
                        ((uint16_t)d[73 + m * 2] << 8));
                    if (c < 0x20 || (c >= 0x7f && c <= 0x9f) ||
                        c == '<' || c == '>' || c == ':' ||
                        c == '"' || c == '|' || c == '?' ||
                        c == '*' || c == '/')
                        return STATUS_INVALID_PARAMETER;
                    if (c == '.' && stem == clen)
                        stem = m - start;
                    if (c >= 0xd800 && c <= 0xdbff) {
                        uint16_t v;
                        if (m + 1 >= k)
                            return STATUS_INVALID_PARAMETER;
                        v = (uint16_t)(
                            d[72 + (m + 1) * 2] |
                            ((uint16_t)d[73 + (m + 1) * 2] << 8));
                        if (v < 0xdc00 || v > 0xdfff)
                            return STATUS_INVALID_PARAMETER;
                        m++;
                    } else if (c >= 0xdc00 && c <= 0xdfff)
                        return STATUS_INVALID_PARAMETER;
                }
                if (stem >= 3 && stem <= 4) {
                    size_t m2;
                    for (m2 = 0; m2 < stem; m2++) {
                        uint16_t c = (uint16_t)(
                            d[72 + (start + m2) * 2] |
                            ((uint16_t)d[73 + (start + m2) * 2] << 8));
                        if (c >= 'A' && c <= 'Z')
                            c = (uint16_t)(c + 32);
                        folded[m2] = c < 0x80 ? (char)c : '?';
                    }
                    folded[stem] = '\0';
                    if (strcmp(folded, "con") == 0 ||
                        strcmp(folded, "prn") == 0 ||
                        strcmp(folded, "aux") == 0 ||
                        strcmp(folded, "nul") == 0 ||
                        (stem == 4 &&
                         (memcmp(folded, "com", 3) == 0 ||
                          memcmp(folded, "lpt", 3) == 0) &&
                         folded[3] >= '1' && folded[3] <= '9'))
                        return STATUS_INVALID_PARAMETER;
                }
                start = k + 1;
            }
        }
        for (j = 0; j < i; j++) {
            const uint8_t *e = bytes + 4 + (size_t)j * 592;
            size_t m = 0, min, t;
            int same = 1;
            while (m < 260 && (e[72 + m * 2] || e[73 + m * 2]))
                m++;
            min = n < m ? n : m;
            for (t = 0; t < min; t++) {
                uint16_t a = (uint16_t)(d[72 + t * 2] |
                        ((uint16_t)d[73 + t * 2] << 8));
                uint16_t b = (uint16_t)(e[72 + t * 2] |
                        ((uint16_t)e[73 + t * 2] << 8));
                if (a >= 'A' && a <= 'Z') a = (uint16_t)(a + 32);
                if (b >= 'A' && b <= 'Z') b = (uint16_t)(b + 32);
                if (a != b)
                    same = 0;
            }
            if (same && n == m)
                return STATUS_INVALID_PARAMETER;
            if (same && n > m &&
                d[72 + m * 2] == '\\' && d[73 + m * 2] == 0)
                return STATUS_INVALID_PARAMETER;
            if (same && m > n &&
                e[72 + n * 2] == '\\' && e[73 + n * 2] == 0)
                return STATUS_INVALID_PARAMETER;
        }
    }
    return STATUS_OK;
}

int32_t clip_source_stream_chunk(void *ctx, uint32_t index,
                                 uint64_t offset, uint8_t *out,
                                 size_t cap, size_t *out_len,
                                 int *eof)
{
    struct clip_source *s = ctx;
    uint32_t seq = 0;
    int rc;
    if (!out_len || !eof)
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    *eof = 0;
    if (!s || !out || cap == 0 || cap > 16 * 1024)
        return STATUS_INVALID_PARAMETER;
    if (!s->started || !(s->emitted & 4) ||
        !s->ops->read_virtual_chunk)
        return STATUS_NOT_IMPLEMENTED;
    rc = s->ops->read_virtual_chunk(s->ctx, index, offset,
                                    out, cap, out_len, eof,
                                    &seq);
    if (rc != CLIP_READ_OK) {
        memset(out, 0, cap);
        *out_len = 0;
        return rc == CLIP_READ_NO_TEXT
                   ? STATUS_OBJECT_NAME_NOT_FOUND
                   : STATUS_UNSUCCESSFUL;
    }
    if (s->have_seq && seq != s->last_seq) {
        memset(out, 0, cap);
        *out_len = 0;
        return STATUS_UNSUCCESSFUL; /* stale generation */
    }
    if (*out_len > cap) {
        memset(out, 0, cap);
        *out_len = 0;
        return STATUS_UNSUCCESSFUL;
    }
    return STATUS_OK;
}

/* ---- shared-root mapping (mirror seat-clipboard
 * SharedRoot; same accept/refuse decisions) ---- */

struct clip_comp {
    const uint8_t *p;
    size_t len;
};
#define CLIP_MAX_COMPS 512
static struct clip_comp clip_comps_a[CLIP_MAX_COMPS];
static struct clip_comp clip_comps_b[CLIP_MAX_COMPS];
static uint8_t clip_head_a[CLIP_SHARED_ROOT_MAX + 8];
static uint8_t clip_head_b[CLIP_SHARED_ROOT_MAX + 8];

/* Component check, mirror Rust map_component_ok. */
static int clip_map_comp_ok(const uint8_t *p, size_t len)
{
    size_t i;
    if (len == 0 || (len == 1 && p[0] == '.') ||
        (len == 2 && p[0] == '.' && p[1] == '.') ||
        p[len - 1] == '.' || p[len - 1] == ' ')
        return 0;
    for (i = 0; i < len; i++) {
        uint8_t c = p[i];
        if (c < 0x20 || c == 0x7f ||
            (c == 0xc2 && i + 1 < len &&
             p[i + 1] >= 0x80 && p[i + 1] <= 0x9f) ||
            c == '<' || c == '>' || c == ':' || c == '"' ||
            c == '|' || c == '?' || c == '*')
            return 0;
    }
    return 1;
}

/* Split guest drive/UNC path into components; comps[0]
 * is the head (drive "Z:" uppercased, or UNC
 * "\\server\share") staged in head[]. One trailing
 * separator yields no extra component (callers preserve
 * it). Returns count, or 0 ambiguous. */
static size_t clip_split_guest(const uint8_t *p, size_t len,
                               struct clip_comp *comps,
                               uint8_t *head, size_t head_cap)
{
    size_t n = 0, pos;
    if (len == 0 || len > 4096)
        return 0;
    if (len >= 3 &&
        ((p[0] >= 'A' && p[0] <= 'Z') ||
         (p[0] >= 'a' && p[0] <= 'z')) &&
        p[1] == ':' && (p[2] == '\\' || p[2] == '/')) {
        if (head_cap < 3)
            return 0;
        head[0] = (uint8_t)(p[0] >= 'a' ? p[0] - 32 : p[0]);
        head[1] = ':';
        comps[n].p = head;
        comps[n].len = 2;
        n++;
        pos = 3;
    } else if (len >= 2 && p[0] == '\\' && p[1] == '\\') {
        size_t a = 2, b, c, hlen;
        while (a < len && p[a] != '\\' && p[a] != '/') a++;
        if (a == 2 || a >= len ||
            !clip_map_comp_ok(p + 2, a - 2))
            return 0;
        b = a + 1;
        c = b;
        while (c < len && p[c] != '\\' && p[c] != '/') c++;
        if (c == b || !clip_map_comp_ok(p + b, c - b))
            return 0;
        hlen = 2 + (a - 2) + 1 + (c - b);
        if (hlen > head_cap)
            return 0;
        head[0] = '\\';
        head[1] = '\\';
        memcpy(head + 2, p + 2, a - 2);
        head[2 + (a - 2)] = '\\';
        memcpy(head + 2 + (a - 2) + 1, p + b, c - b);
        comps[n].p = head;
        comps[n].len = hlen;
        n++;
        pos = c < len ? c + 1 : len;
    } else {
        return 0;
    }
    if (pos < len) {
        size_t end = len;
        if (p[end - 1] == '\\' || p[end - 1] == '/')
            end--;
        if (end <= pos)
            return 0; /* doubled trailing separator */
        while (pos < end) {
            size_t j = pos;
            while (j < end && p[j] != '\\' && p[j] != '/')
                j++;
            if (n >= CLIP_MAX_COMPS ||
                !clip_map_comp_ok(p + pos, j - pos))
                return 0;
            comps[n].p = p + pos;
            comps[n].len = j - pos;
            n++;
            pos = j + 1;
            if (j < end && pos > end)
                return 0;
        }
        if (pos == end + 1 && end < len) {
            /* ended exactly at the trailing separator */
        } else if (pos != end && !(pos == end + 1))
            return 0;
    }
    return n;
}

/* Split host POSIX path into components (root "/" = 0
 * components). Backslash in a component is ambiguous. */
static size_t clip_split_host(const uint8_t *p, size_t len,
                              struct clip_comp *comps,
                              int *ok)
{
    size_t n = 0, pos = 1, end = len;
    *ok = 0;
    if (len == 0 || len > 4096 || p[0] != '/' ||
        (len > 1 && p[1] == '/'))
        return 0;
    if (len == 1) {
        *ok = 1;
        return 0;
    }
    if (p[end - 1] == '/')
        end--;
    if (end <= pos)
        return 0;
    while (pos < end) {
        size_t j = pos, i;
        while (j < end && p[j] != '/')
            j++;
        for (i = pos; i < j; i++)
            if (p[i] == '\\')
                return 0;
        if (n >= CLIP_MAX_COMPS ||
            !clip_map_comp_ok(p + pos, j - pos))
            return 0;
        comps[n].p = p + pos;
        comps[n].len = j - pos;
        n++;
        pos = j + 1;
    }
    if (pos != end && pos != end + 1)
        return 0;
    *ok = 1;
    return n;
}

static int clip_comp_fold_eq(const struct clip_comp *a,
                             const struct clip_comp *b)
{
    size_t i;
    if (a->len != b->len)
        return 0;
    for (i = 0; i < a->len; i++) {
        uint8_t x = a->p[i], y = b->p[i];
        if (x >= 'A' && x <= 'Z') x = (uint8_t)(x + 32);
        if (y >= 'A' && y <= 'Z') y = (uint8_t)(y + 32);
        if (x != y)
            return 0;
    }
    return 1;
}

int clip_shared_root_init(struct clip_shared_root *root,
                          const char *guest, const char *host)
{
    size_t glen, hlen, n, i, pos;
    int ok;
    if (!root)
        return -1;
    memset(root, 0, sizeof(*root));
    if (!guest || !host)
        return -1;
    glen = strlen(guest);
    hlen = strlen(host);
    if (glen == 0 || hlen == 0 ||
        glen > CLIP_SHARED_ROOT_MAX ||
        hlen > CLIP_SHARED_ROOT_MAX ||
        (glen > 3 && (guest[glen - 1] == '\\' ||
                      guest[glen - 1] == '/')) ||
        (hlen > 1 && host[hlen - 1] == '/'))
        return -1;
    n = clip_split_guest((const uint8_t *)guest, glen,
                         clip_comps_a, clip_head_a,
                         sizeof(clip_head_a));
    if (n == 0)
        return -1;
    pos = 0;
    for (i = 0; i < n; i++) {
        if (i > 0)
            root->guest[pos++] = '\\';
        memcpy(root->guest + pos, clip_comps_a[i].p,
               clip_comps_a[i].len);
        pos += clip_comps_a[i].len;
    }
    if (n == 1 && clip_comps_a[0].len == 2)
        root->guest[pos++] = '\\'; /* drive root Z:\ */
    root->guest[pos] = '\0';
    n = clip_split_host((const uint8_t *)host, hlen,
                        clip_comps_a, &ok);
    if (!ok)
        goto bad;
    pos = 0;
    root->host[pos++] = '/';
    for (i = 0; i < n; i++) {
        if (i > 0)
            root->host[pos++] = '/';
        memcpy(root->host + pos, clip_comps_a[i].p,
               clip_comps_a[i].len);
        pos += clip_comps_a[i].len;
    }
    root->host[pos] = '\0';
    root->configured = 1;
    return 0;
bad:
    memset(root, 0, sizeof(*root));
    return -1;
}

static int32_t clip_map_out(uint8_t *out, size_t cap,
                            size_t *out_len,
                            const uint8_t *prefix,
                            size_t prefix_len, char sep,
                            const struct clip_comp *rest,
                            size_t rest_count, int trailing)
{
    size_t total = prefix_len, i;
    for (i = 0; i < rest_count; i++) {
        if (total == 0 ||
            (i == 0 && prefix_len > 0 &&
             prefix[prefix_len - 1] != (uint8_t)sep) ||
            i > 0)
            total += 1;
        total += rest[i].len;
    }
    if (trailing && rest_count > 0)
        total += 1;
    if (total > 4096)
        return STATUS_INVALID_PARAMETER;
    if (total > cap) {
        if (out && cap > 0)
            memset(out, 0, cap);
        return STATUS_BUFFER_TOO_SMALL;
    }
    memcpy(out, prefix, prefix_len);
    total = prefix_len;
    for (i = 0; i < rest_count; i++) {
        if (total == 0 || out[total - 1] != (uint8_t)sep)
            out[total++] = (uint8_t)sep;
        memcpy(out + total, rest[i].p, rest[i].len);
        total += rest[i].len;
    }
    if (trailing && rest_count > 0)
        out[total++] = (uint8_t)sep;
    *out_len = total;
    return STATUS_OK;
}

int32_t clip_guest_to_host(const struct clip_shared_root *root,
                           const uint8_t *path, size_t len,
                           uint8_t *out, size_t cap,
                           size_t *out_len)
{
    size_t rn, pn, i;
    int trailing;
    if (!out_len || (cap > 0 && !out) || !path)
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (!root || !root->configured)
        return STATUS_INVALID_PARAMETER;
    rn = clip_split_guest((const uint8_t *)root->guest,
                          strlen(root->guest), clip_comps_a,
                          clip_head_a, sizeof(clip_head_a));
    pn = clip_split_guest(path, len, clip_comps_b,
                          clip_head_b, sizeof(clip_head_b));
    if (rn == 0 || pn == 0) {
        if (out && cap > 0)
            memset(out, 0, cap);
        return STATUS_INVALID_PARAMETER;
    }
    if (pn < rn)
        return STATUS_OBJECT_NAME_NOT_FOUND;
    for (i = 0; i < rn; i++)
        if (!clip_comp_fold_eq(&clip_comps_a[i],
                               &clip_comps_b[i]))
            return STATUS_OBJECT_NAME_NOT_FOUND;
    trailing = len > 0 &&
               (path[len - 1] == '\\' || path[len - 1] == '/');
    return clip_map_out(out, cap, out_len,
                        (const uint8_t *)root->host,
                        strlen(root->host), '/',
                        clip_comps_b + rn, pn - rn, trailing);
}

int32_t clip_host_to_guest(const struct clip_shared_root *root,
                           const uint8_t *path, size_t len,
                           uint8_t *out, size_t cap,
                           size_t *out_len)
{
    size_t rn, pn, i;
    int ok_r, ok_p, trailing;
    if (!out_len || (cap > 0 && !out) || !path)
        return STATUS_INVALID_PARAMETER;
    *out_len = 0;
    if (!root || !root->configured)
        return STATUS_INVALID_PARAMETER;
    rn = clip_split_host((const uint8_t *)root->host,
                         strlen(root->host), clip_comps_a,
                         &ok_r);
    pn = clip_split_host(path, len, clip_comps_b, &ok_p);
    if (!ok_r || !ok_p) {
        if (out && cap > 0)
            memset(out, 0, cap);
        return STATUS_INVALID_PARAMETER;
    }
    if (pn < rn)
        return STATUS_OBJECT_NAME_NOT_FOUND;
    for (i = 0; i < rn; i++)
        if (clip_comps_a[i].len != clip_comps_b[i].len ||
            memcmp(clip_comps_a[i].p, clip_comps_b[i].p,
                   clip_comps_a[i].len) != 0)
            return STATUS_OBJECT_NAME_NOT_FOUND;
    trailing = len > 1 && path[len - 1] == '/';
    return clip_map_out(out, cap, out_len,
                        (const uint8_t *)root->guest,
                        strlen(root->guest), '\\',
                        clip_comps_b + rn, pn - rn, trailing);
}

int clip_source_set_shared_root(struct clip_source *s,
                                const char *guest,
                                const char *host)
{
    struct clip_shared_root root;
    if (!s)
        return -1;
    if (!guest && !host) {
        memset(&s->root, 0, sizeof(s->root));
        return 0;
    }
    if (clip_shared_root_init(&root, guest, host) != 0)
        return -1; /* previous root unchanged */
    s->root = root;
    return 0;
}

/* ---- host->guest write ---- */

static uint8_t clip_write_blocks[3][SEAT_MAX_FRAME];
static uint8_t clip_write_list[SEAT_MAX_FRAME / 2];

/* Canonical seat list -> guest-form canonical list:
 * POSIX entries translate through the root (no root =
 * NOT_IMPLEMENTED, no fake mapping), drive/UNC entries
 * verbatim after component validation, outside-root /
 * ambiguous / case-colliding refused whole. */
static int32_t clip_list_to_guest(struct clip_source *s,
                                  const uint8_t *bytes,
                                  size_t len, uint8_t *out,
                                  size_t cap, size_t *out_len)
{
    size_t pos = 0, total = 0, count = 0;
    static uint8_t seen[256][4097];
    static size_t seen_len[256];
    *out_len = 0;
    if (!bytes || len == 0 || bytes[len - 1] != '\n')
        return STATUS_INVALID_PARAMETER;
    while (pos < len) {
        size_t start = pos, plen, glen = 0, i;
        uint8_t guest[4097];
        int32_t st;
        while (pos < len && bytes[pos] != '\n')
            pos++;
        if (pos >= len || pos == start || ++count > 256)
            goto invalid;
        plen = pos - start;
        if (bytes[start] == '/') {
            if (!s->root.configured)
                return STATUS_NOT_IMPLEMENTED;
            st = clip_host_to_guest(&s->root, bytes + start,
                                    plen, guest,
                                    sizeof(guest) - 1, &glen);
            if (st != STATUS_OK)
                return st;
        } else {
            size_t n = clip_split_guest(bytes + start, plen,
                                        clip_comps_a,
                                        clip_head_a,
                                        sizeof(clip_head_a));
            if (n == 0 || plen > sizeof(guest) - 1)
                goto invalid;
            memcpy(guest, bytes + start, plen);
            glen = plen;
        }
        /* Case-collision across the list (ASCII fold). */
        for (i = 0; i + 1 < count; i++) {
            size_t j;
            if (seen_len[i] != glen ||
                memcmp(seen[i], guest, glen) == 0)
                continue;
            for (j = 0; j < glen; j++) {
                uint8_t x = seen[i][j], y = guest[j];
                if (x >= 'A' && x <= 'Z') x = (uint8_t)(x + 32);
                if (y >= 'A' && y <= 'Z') y = (uint8_t)(y + 32);
                if (x != y)
                    break;
            }
            if (j == glen)
                goto invalid;
        }
        if (glen <= sizeof(seen[0])) {
            memcpy(seen[count - 1], guest, glen);
            seen_len[count - 1] = glen;
        } else {
            seen_len[count - 1] = 0;
        }
        if (total + glen + 1 > cap) {
            if (out && cap > 0)
                memset(out, 0, cap);
            return STATUS_BUFFER_TOO_SMALL;
        }
        memcpy(out + total, guest, glen);
        total += glen;
        out[total++] = '\n';
        pos++;
    }
    if (count == 0)
        goto invalid;
    *out_len = total;
    return STATUS_OK;
invalid:
    if (out && cap > 0)
        memset(out, 0, cap);
    *out_len = 0;
    return STATUS_INVALID_PARAMETER;
}

int32_t clip_source_write(void *ctx,
                          const struct clip_write_entry *entries,
                          size_t count)
{
    struct clip_source *s = ctx;
    struct clip_write_block blocks[3];
    int bits = 0;
    size_t i;
    uint32_t seq, new_seq = 0;
    int rc;

    if (!s || !entries || count == 0 || count > 3)
        return STATUS_INVALID_PARAMETER;
    if (!s->started || !ops_valid(s->ops))
        return STATUS_UNSUCCESSFUL;
    /* Sequence guard: an unseen guest change (or no
     * clipboard access) is never clobbered by a host
     * write; the next poll advertises the guest state. */
    seq = s->ops->sequence(s->ctx);
    if (seq == 0 || !s->have_seq || seq != s->last_seq)
        return STATUS_UNSUCCESSFUL;
    /* Validate + build every block before touching the
     * clipboard: any refusal changes nothing. */
    for (i = 0; i < count; i++) {
        const struct clip_write_entry *e = &entries[i];
        size_t blen = 0;
        int32_t st;
        if (!e->token || !e->bytes || e->len == 0)
            return STATUS_INVALID_PARAMETER;
        if (strcmp(e->token, "cf-unicodetext") == 0) {
            size_t j;
            if (bits & 1)
                return STATUS_INVALID_PARAMETER;
            bits |= 1;
            if (e->len < 2 || (e->len & 1) ||
                e->len > sizeof(clip_write_blocks[0]))
                return STATUS_INVALID_PARAMETER;
            for (j = 0; j + 2 <= e->len; j += 2) {
                uint16_t u = (uint16_t)(e->bytes[j] |
                             (e->bytes[j + 1] << 8));
                if (j + 2 == e->len) {
                    if (u != 0)
                        return STATUS_INVALID_PARAMETER;
                } else if (u == 0) {
                    return STATUS_INVALID_PARAMETER;
                } else if (u >= 0xd800 && u <= 0xdbff) {
                    uint16_t v;
                    if (j + 4 > e->len)
                        return STATUS_INVALID_PARAMETER;
                    v = (uint16_t)(e->bytes[j + 2] |
                         (e->bytes[j + 3] << 8));
                    if (v < 0xdc00 || v > 0xdfff)
                        return STATUS_INVALID_PARAMETER;
                    j += 2;
                } else if (u >= 0xdc00 && u <= 0xdfff) {
                    return STATUS_INVALID_PARAMETER;
                }
            }
            memcpy(clip_write_blocks[i], e->bytes, e->len);
            blen = e->len;
            blocks[i].format = 13; /* CF_UNICODETEXT */
        } else if (strcmp(e->token, "cf-text") == 0) {
            size_t j;
            if (bits & 1)
                return STATUS_INVALID_PARAMETER;
            bits |= 1;
            if (e->len < 2 ||
                e->len > sizeof(clip_write_blocks[0]) ||
                e->bytes[e->len - 1] != 0)
                return STATUS_INVALID_PARAMETER;
            for (j = 0; j + 1 < e->len; j++)
                if (e->bytes[j] == 0 || e->bytes[j] >= 0x80)
                    return STATUS_INVALID_PARAMETER;
            memcpy(clip_write_blocks[i], e->bytes, e->len);
            blen = e->len;
            blocks[i].format = 1; /* CF_TEXT */
        } else if (strcmp(e->token, "cf-hdrop") == 0) {
            size_t glen = 0;
            if (bits & 2)
                return STATUS_INVALID_PARAMETER;
            bits |= 2;
            st = clip_list_to_guest(s, e->bytes, e->len,
                                    clip_write_list,
                                    sizeof(clip_write_list),
                                    &glen);
            if (st != STATUS_OK)
                return st;
            st = clip_file_list_to_dropfiles(
                clip_write_list, glen, clip_write_blocks[i],
                sizeof(clip_write_blocks[0]), &blen);
            memset(clip_write_list, 0, sizeof(clip_write_list));
            if (st != STATUS_OK)
                return st;
            blocks[i].format = 15; /* CF_HDROP */
        } else {
            return STATUS_NOT_IMPLEMENTED;
        }
        blocks[i].bytes = clip_write_blocks[i];
        blocks[i].len = blen;
    }
    rc = s->ops->write_formats(s->ctx, blocks, count,
                               &new_seq);
    for (i = 0; i < count; i++)
        memset(clip_write_blocks[i], 0,
               sizeof(clip_write_blocks[i]));
    if (rc == CLIP_WRITE_OK) {
        s->emitted = bits;
        if (new_seq != 0)
            clip_source_note_own_change(s, new_seq);
        return STATUS_OK;
    }
    /* REFUSED: nothing changed. CLEARED: clipboard now
     * empty, sequence deliberately not noted so the
     * next poll advertises the clear. Either way the
     * write is an honest failure, never partial success. */
    return STATUS_UNSUCCESSFUL;
}

int32_t clip_source_write_virtual(
    void *ctx, const uint8_t *descriptor,
    size_t descriptor_len, clip_pull_fn pull,
    void *pull_ctx)
{
    struct clip_source *s = ctx;
    uint32_t seq, new_seq = 0;
    int rc;
    if (!s || !descriptor || !pull)
        return STATUS_INVALID_PARAMETER;
    if (!s->started || !ops_valid(s->ops) ||
        !s->ops->write_virtual)
        return STATUS_UNSUCCESSFUL;
    if (clip_descriptor_validate(descriptor,
                                 descriptor_len) != STATUS_OK)
        return STATUS_INVALID_PARAMETER;
    seq = s->ops->sequence(s->ctx);
    if (seq == 0 || !s->have_seq || seq != s->last_seq)
        return STATUS_UNSUCCESSFUL;
    rc = s->ops->write_virtual(s->ctx, descriptor,
                               descriptor_len, pull,
                               pull_ctx, &new_seq);
    if (rc == CLIP_WRITE_OK) {
        s->emitted = 4;
        if (new_seq != 0)
            clip_source_note_own_change(s, new_seq);
        return STATUS_OK;
    }
    return STATUS_UNSUCCESSFUL;
}
