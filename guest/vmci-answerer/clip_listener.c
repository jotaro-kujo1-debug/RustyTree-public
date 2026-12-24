/* clip_listener.c — guest agent clipboard listener membrane.
 * See clip_listener.h for the shape and the honest limits:
 * injected change source, svc85 wire for every state
 * change, established=false always, no real clipboard. */
#include "clip_listener.h"
#include "clip_source.h"

#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)

/* Wire buffers are static, like seat_core.c: the agent
 * serves one seat connection at a time and polls the
 * listener from that same loop, never concurrently. */
static uint8_t clip_payload[SEAT_MAX_FRAME];
static uint8_t clip_reply[SEAT_MAX_FRAME];
static uint8_t clip_data[SEAT_MAX_FRAME / 2];

static int append_bytes(char *buf, size_t cap, size_t *len,
                        const char *s, size_t n)
{
    if (*len + n > cap)
        return 0;
    memcpy(buf + *len, s, n);
    *len += n;
    return 1;
}

static int append_str(char *buf, size_t cap, size_t *len,
                      const char *s)
{
    return append_bytes(buf, cap, len, s, strlen(s));
}

static int append_u64(char *buf, size_t cap, size_t *len,
                      uint64_t v)
{
    char tmp[20];
    size_t n = 0;
    if (v == 0)
        tmp[n++] = '0';
    while (v > 0) {
        tmp[n++] = (char)('0' + v % 10);
        v /= 10;
    }
    if (*len + n > cap)
        return 0;
    while (n > 0)
        buf[(*len)++] = tmp[--n];
    return 1;
}

static uint32_t get_u32le(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

/* Listener-side user shape, stricter than svc85 (which
 * stays the authority): bounded, no wire-unsafe bytes, so
 * the key=value payload can never be injected through the
 * user field. */
static int valid_user(const char *user)
{
    size_t i, n;
    if (!user)
        return 0;
    n = strlen(user);
    if (n == 0 || n > CLIP_LISTENER_MAX_USER)
        return 0;
    if (user[0] == ' ' || user[n - 1] == ' ')
        return 0;
    for (i = 0; i < n; i++) {
        unsigned char c = (unsigned char)user[i];
        if (c < 0x20 || c == 0x7f || c == '\\' || c == '"' ||
            c == '=')
            return 0;
    }
    return 1;
}

/* Format token list shape: svc85 tokens are lowercase
 * [a-z0-9-], comma-joined. Anything else (newline or '='
 * injection, empty token, oversize) is refused whole
 * before sending; unknown/duplicate/over-cap tokens are
 * svc85's own semantic refusal, accepted=0 unchanged. */
static int valid_formats_csv(const char *csv, size_t cap)
{
    size_t i, n = 0;
    while (n < cap && csv[n] != '\0')
        n++;
    if (n == 0 || n >= cap)
        return 0;
    if (csv[0] == ',' || csv[n - 1] == ',')
        return 0;
    for (i = 0; i < n; i++) {
        char c = csv[i];
        if (!((c >= 'a' && c <= 'z') ||
              (c >= '0' && c <= '9') || c == '-' || c == ','))
            return 0;
        if (c == ',' && csv[i + 1] == ',')
            return 0;
    }
    return 1;
}

/* One svc85 verb over the seat dispatch shape. Exactly one
 * of formats_csv (advertise) / have_supply (supply with
 * ticket + data, data_len 0 = empty supply) / neither
 * (arm, clear) applies. On STATUS_OK, *accepted is the
 * reply header's accepted flag; the header shape and
 * established=0 are verified, anything else fails closed.
 * The payload (supply hex included) is wiped after use. */
static int32_t clip_svc85(struct clip_listener *l,
                          const char *verb,
                          const char *formats_csv,
                          int have_supply, uint64_t ticket,
                          const uint8_t *data, size_t data_len,
                          int *accepted)
{
    char *text = (char *)clip_payload + 4;
    size_t cap = SEAT_MAX_FRAME - 4, len = 0, rlen = 0, i;
    int ok;
    int32_t st;
    static const char hexd[] = "0123456789abcdef";

    *accepted = 0;
    clip_payload[0] = SEAT_CLIPBOARD_VERSION & 0xff;
    clip_payload[1] = (SEAT_CLIPBOARD_VERSION >> 8) & 0xff;
    clip_payload[2] = (SEAT_CLIPBOARD_VERSION >> 16) & 0xff;
    clip_payload[3] = (SEAT_CLIPBOARD_VERSION >> 24) & 0xff;
    ok = append_str(text, cap, &len, "verb=") &&
         append_str(text, cap, &len, verb) &&
         append_str(text, cap, &len, "\nsession=") &&
         append_u64(text, cap, &len, l->session) &&
         append_str(text, cap, &len, "\nuser=") &&
         append_str(text, cap, &len, l->user) &&
         append_str(text, cap, &len, "\n");
    if (ok && formats_csv)
        ok = append_str(text, cap, &len, "formats=") &&
             append_str(text, cap, &len, formats_csv) &&
             append_str(text, cap, &len, "\n");
    if (ok && have_supply) {
        ok = append_str(text, cap, &len, "ticket=") &&
             append_u64(text, cap, &len, ticket) &&
             append_str(text, cap, &len, "\ndata-hex=");
        if (ok && len + 2 * data_len + 1 > cap)
            ok = 0; /* past one frame: refuse whole, unsent */
        for (i = 0; ok && i < data_len; i++) {
            text[len++] = hexd[data[i] >> 4];
            text[len++] = hexd[data[i] & 0xf];
        }
        if (ok)
            text[len++] = '\n';
    }
    if (!ok) {
        memset(clip_payload, 0, sizeof(clip_payload));
        return STATUS_BUFFER_TOO_SMALL;
    }
    st = seat_dispatch(SVC_CLIPBOARD, clip_payload, 4 + len,
                       NULL, NULL, NULL, NULL, NULL, NULL,
                       NULL, NULL, NULL, NULL, NULL, NULL,
                       NULL, NULL, NULL, NULL, NULL, NULL,
                       NULL, NULL,
                       clip_reply, sizeof(clip_reply), &rlen);
    memset(clip_payload, 0, sizeof(clip_payload));
    if (st != STATUS_OK)
        return st;
    if (rlen < SEAT_CLIPBOARD_HDR_SIZE ||
        get_u32le(clip_reply) != SEAT_CLIPBOARD_VERSION ||
        get_u32le(clip_reply + 16) != 0 || /* established */
        (size_t)get_u32le(clip_reply + 20) !=
            rlen - SEAT_CLIPBOARD_HDR_SIZE)
        return STATUS_UNSUCCESSFUL;
    *accepted = get_u32le(clip_reply + 4) != 0;
    return STATUS_OK;
}

static void refresh_generation(struct clip_listener *l,
                               struct clip_listener_outcome *o)
{
    struct seat_clipboard_snapshot snap;
    if (seat_clipboard_query(&snap) == 0)
        l->generation = snap.generation;
    if (o)
        o->generation = l->generation;
}

void clip_listener_init(struct clip_listener *l)
{
    if (l)
        memset(l, 0, sizeof(*l));
}

int clip_listener_start(struct clip_listener *l,
                        uint32_t session, const char *user,
                        clip_poll_fn poll,
                        clip_render_fn render, void *ctx)
{
    int accepted = 0;
    if (!l || l->running || session == 0 ||
        !valid_user(user) || !poll || !render)
        return -1;
    if (l->session != session || strcmp(l->user, user) != 0) {
        /* New owner identity: old seq dedupe must not skip
         * this owner's first notification. */
        l->have_seq = 0;
        l->last_seq = 0;
        l->have_supplied = 0;
        l->have_attempted = 0;
    }
    l->session = session;
    memcpy(l->user, user, strlen(user) + 1);
    l->poll = poll;
    l->render = render;
    l->ctx = ctx;
    /* Bind through svc85 arm: first arm wins, same owner
     * idempotent, different owner refused whole. */
    if (clip_svc85(l, "arm", NULL, 0, 0, NULL, 0,
                   &accepted) != STATUS_OK || !accepted) {
        l->running = 0;
        l->poll = NULL;
        l->render = NULL;
        l->ctx = NULL;
        refresh_generation(l, NULL);
        return -1;
    }
    l->running = 1;
    refresh_generation(l, NULL);
    return 0;
}

void clip_listener_stop(struct clip_listener *l)
{
    if (l)
        l->running = 0;
}

/* Answer the host's outstanding delayed-render ticket:
 * render the one requested format, supply through svc85.
 * Render error / empty / oversize answers with an empty
 * supply, consuming the ticket exactly once with the
 * svc85 empty-payload refusal recorded; rendered records
 * unchanged either way on refusal. */
static int poll_supply(struct clip_listener *l,
                       const struct seat_clipboard_snapshot *snap,
                       struct clip_listener_outcome *o)
{
    int accepted = 0;
    size_t dlen = 0, overhead, cap;
    int32_t rst;
    char num[20];
    size_t nlen = 0;

    o->ticket = snap->pending_ticket;
    if (!snap->armed || snap->session != l->session) {
        o->kind = CLIP_LISTENER_REFUSED;
        return o->kind;
    }
    /* Largest payload whose hex fits one svc85 frame with
     * this session/user/ticket, exact overhead. */
    overhead = strlen("verb=supply\nsession=\nuser=\n"
                      "ticket=\ndata-hex=\n") +
               strlen(l->user);
    nlen = 0;
    append_u64(num, sizeof(num), &nlen, l->session);
    overhead += nlen;
    nlen = 0;
    append_u64(num, sizeof(num), &nlen, snap->pending_ticket);
    overhead += nlen;
    cap = (SEAT_MAX_FRAME - 4 - overhead) / 2;
    if (cap > sizeof(clip_data))
        cap = sizeof(clip_data);
    rst = l->render(l->ctx, snap->pending_format,
                    clip_data, cap, &dlen);
    if (rst == STATUS_OK && dlen >= 1 && dlen <= cap &&
        clip_svc85(l, "supply", NULL, 1,
                   snap->pending_ticket, clip_data, dlen,
                   &accepted) == STATUS_OK && accepted) {
        o->kind = CLIP_LISTENER_SUPPLIED;
        o->bytes = dlen;
        l->have_supplied = 1;
        l->supplied_generation = snap->generation;
    } else if (rst == STATUS_OK && dlen >= 1 && dlen <= cap) {
        /* Supply itself refused (binding): svc85 kept the
         * ticket and changed nothing. */
        o->kind = CLIP_LISTENER_REFUSED;
    } else {
        /* Render failed/empty/oversize: empty supply
         * consumes the ticket once, refusal recorded. */
        accepted = 0;
        (void)clip_svc85(l, "supply", NULL, 1,
                         snap->pending_ticket, NULL, 0,
                         &accepted);
        o->kind = CLIP_LISTENER_REFUSED;
    }
    memset(clip_data, 0, sizeof(clip_data));
    refresh_generation(l, o);
    return o->kind;
}

int clip_listener_set_writer(struct clip_listener *l,
                             clip_write_fn write, void *ctx)
{
    if (!l || !write)
        return -1;
    l->write = write;
    l->write_ctx = ctx;
    return 0;
}

int clip_listener_set_virtual_writer(
    struct clip_listener *l,
    clip_virtual_write_fn write, void *ctx)
{
    if (!l || !write)
        return -1;
    l->virtual_write = write;
    l->virtual_write_ctx = ctx;
    return 0;
}

/* Seat pull for the IDataObject writer: session +
 * generation bound in the seat accessor, exact
 * offset, would-block mapped to STATUS_TIMEOUT. */
static int32_t listener_pull(void *ctx, uint32_t index,
                             uint64_t offset, uint8_t *out,
                             size_t cap, size_t *out_len,
                             int *eof)
{
    struct clip_listener *l = ctx;
    int rc = seat_clipboard_host_stream_pull(
        l->session, l->pull_generation, index, offset,
        out, cap, out_len, eof);
    if (rc == 0)
        return STATUS_OK;
    if (rc == 1)
        return (int32_t)0x00000102u; /* STATUS_TIMEOUT */
    return STATUS_UNSUCCESSFUL;
}

int clip_listener_set_stream(struct clip_listener *l,
                             clip_stream_fn stream, void *ctx)
{
    if (!l || !stream)
        return -1;
    l->stream = stream;
    l->stream_ctx = ctx;
    return 0;
}

/* One svc85 stream verb (stream-chunk / stream-finish /
 * stream-abort) over the seat dispatch shape, exact key
 * sets as the host wire. Payload wiped after use. */
static int32_t clip_svc85_stream(struct clip_listener *l,
                                 const char *verb,
                                 uint64_t ticket, uint64_t seq,
                                 uint64_t offset, uint64_t total,
                                 const uint8_t *data,
                                 size_t data_len, int *accepted)
{
    char *text = (char *)clip_payload + 4;
    size_t cap = SEAT_MAX_FRAME - 4, len = 0, rlen = 0, i;
    int ok;
    int32_t st;
    static const char hexd[] = "0123456789abcdef";
    *accepted = 0;
    clip_payload[0] = SEAT_CLIPBOARD_VERSION & 0xff;
    clip_payload[1] = (SEAT_CLIPBOARD_VERSION >> 8) & 0xff;
    clip_payload[2] = (SEAT_CLIPBOARD_VERSION >> 16) & 0xff;
    clip_payload[3] = (SEAT_CLIPBOARD_VERSION >> 24) & 0xff;
    ok = append_str(text, cap, &len, "verb=") &&
         append_str(text, cap, &len, verb) &&
         append_str(text, cap, &len, "\nsession=") &&
         append_u64(text, cap, &len, l->session) &&
         append_str(text, cap, &len, "\nuser=") &&
         append_str(text, cap, &len, l->user) &&
         append_str(text, cap, &len, "\nticket=") &&
         append_u64(text, cap, &len, ticket) &&
         append_str(text, cap, &len, "\n");
    if (ok && strcmp(verb, "stream-chunk") == 0) {
        ok = append_str(text, cap, &len, "seq=") &&
             append_u64(text, cap, &len, seq) &&
             append_str(text, cap, &len, "\noffset=") &&
             append_u64(text, cap, &len, offset) &&
             append_str(text, cap, &len, "\ndata-hex=");
        if (ok && len + 2 * data_len + 1 > cap)
            ok = 0;
        for (i = 0; ok && i < data_len; i++) {
            text[len++] = hexd[data[i] >> 4];
            text[len++] = hexd[data[i] & 0xf];
        }
        if (ok)
            text[len++] = '\n';
    } else if (ok && strcmp(verb, "stream-finish") == 0) {
        ok = append_str(text, cap, &len, "total=") &&
             append_u64(text, cap, &len, total) &&
             append_str(text, cap, &len, "\n");
    }
    if (!ok) {
        memset(clip_payload, 0, sizeof(clip_payload));
        return STATUS_BUFFER_TOO_SMALL;
    }
    st = seat_dispatch(SVC_CLIPBOARD, clip_payload, 4 + len,
                       NULL, NULL, NULL, NULL, NULL, NULL,
                       NULL, NULL, NULL, NULL, NULL, NULL,
                       NULL, NULL, NULL, NULL, NULL, NULL,
                       NULL, NULL,
                       clip_reply, sizeof(clip_reply), &rlen);
    memset(clip_payload, 0, sizeof(clip_payload));
    if (st != STATUS_OK)
        return st;
    if (rlen < SEAT_CLIPBOARD_HDR_SIZE ||
        get_u32le(clip_reply) != SEAT_CLIPBOARD_VERSION ||
        get_u32le(clip_reply + 16) != 0 ||
        (size_t)get_u32le(clip_reply + 20) !=
            rlen - SEAT_CLIPBOARD_HDR_SIZE)
        return STATUS_UNSUCCESSFUL;
    *accepted = get_u32le(clip_reply + 4) != 0;
    return STATUS_OK;
}

/* Answer the host's active virtual-file stream: fetch
 * chunks from the source at the exact running offset
 * (paste-time, per index), stream-chunk each, finish
 * exact at the declared total. Any source error, early
 * EOF, empty non-EOF chunk, or over-total chunk aborts
 * the stream whole; partial bytes are never a paste. */
static int poll_stream(struct clip_listener *l,
                       const struct seat_clipboard_snapshot *snap,
                       struct clip_listener_outcome *o)
{
    int accepted = 0;
    uint64_t offset = snap->stream_received;
    uint64_t seq = snap->stream_next_seq;
    o->ticket = snap->stream_ticket;
    if (!snap->armed || snap->session != l->session ||
        !l->stream) {
        (void)clip_svc85_stream(l, "stream-abort",
                                snap->stream_ticket, 0, 0, 0,
                                NULL, 0, &accepted);
        o->kind = CLIP_LISTENER_REFUSED;
        refresh_generation(l, o);
        return o->kind;
    }
    for (;;) {
        size_t dlen = 0;
        int eof = 0;
        int32_t rst;
        if (offset == snap->stream_total) {
            if (clip_svc85_stream(l, "stream-finish",
                                  snap->stream_ticket, 0, 0,
                                  snap->stream_total,
                                  NULL, 0, &accepted) ==
                    STATUS_OK && accepted) {
                o->kind = CLIP_LISTENER_STREAMED;
                o->bytes = (size_t)snap->stream_total;
                l->have_supplied = 1;
                l->supplied_generation = snap->generation;
            } else {
                o->kind = CLIP_LISTENER_REFUSED;
            }
            break;
        }
        rst = l->stream(l->stream_ctx, snap->stream_index,
                        offset, clip_data, 16 * 1024,
                        &dlen, &eof);
        if (rst != STATUS_OK || dlen == 0 ||
            dlen > 16 * 1024 ||
            offset + dlen > snap->stream_total ||
            (eof && offset + dlen != snap->stream_total)) {
            (void)clip_svc85_stream(l, "stream-abort",
                                    snap->stream_ticket, 0, 0,
                                    0, NULL, 0, &accepted);
            o->kind = CLIP_LISTENER_REFUSED;
            break;
        }
        if (clip_svc85_stream(l, "stream-chunk",
                              snap->stream_ticket, seq, offset,
                              0, clip_data, dlen,
                              &accepted) != STATUS_OK ||
            !accepted) {
            o->kind = CLIP_LISTENER_REFUSED;
            break;
        }
        offset += dlen;
        seq++;
    }
    memset(clip_data, 0, sizeof(clip_data));
    refresh_generation(l, o);
    return o->kind;
}

/* Host-origin rendered supply -> guest clipboard, once
 * per generation. Payload bytes are taken in-process via
 * seat_clipboard_rendered_payload (session + current
 * generation checked there), wiped after the write, and
 * never logged. Returns 1 when this poll step handled a
 * write attempt (outcome set), 0 when there is nothing
 * to write and the caller should poll the source. */
static uint8_t clip_write_data[3][SEAT_MAX_FRAME / 2];
static uint8_t clip_descriptor_data[4 + 64 * 592];

static int poll_write(struct clip_listener *l,
                      const struct seat_clipboard_snapshot *snap,
                      struct clip_listener_outcome *o)
{
    struct clip_write_entry entries[3];
    const char *tokens[3];
    size_t i, count = 0, total = 0;
    int mask = 0;
    int32_t st;

    if ((!l->write && !l->virtual_write) ||
        snap->rendered_count == 0 ||
        !snap->armed || snap->session != l->session)
        return 0;
    if (l->have_supplied &&
        l->supplied_generation == snap->generation)
        return 0; /* guest-origin: never echo back */
    /* Pass 1: writable format set at this generation. */
    for (i = 0; i < snap->rendered_count; i++) {
        const char *token = snap->rendered[i].format;
        int bit;
        if (snap->rendered[i].generation != snap->generation)
            continue;
        bit = strcmp(token, "cf-unicodetext") == 0 ? 1
            : strcmp(token, "cf-text") == 0 ? 2
            : strcmp(token, "cf-hdrop") == 0 ? 4
            : strcmp(token, "filegroupdescriptorw") == 0 &&
              snap->descriptor_host_origin ? 8 : 0;
        if (!bit || (mask & bit))
            continue; /* not writable yet (dib/png/...) */
        mask |= bit;
        if (bit == 8)
            continue; /* virtual: descriptor path below */
        if (count >= 3)
            break;
        tokens[count++] = token;
    }
    if (l->have_attempted &&
        l->attempted_generation == snap->generation &&
        l->attempted_mask == mask)
        return 0; /* same set already attempted */
    l->have_attempted = 1;
    l->attempted_generation = snap->generation;
    l->attempted_mask = mask;
    if (mask & 8) {
        /* Host virtual files: IDataObject writer only.
         * Mixed with text/hdrop refuses whole (never a
         * partial clipboard), attempted once. */
        size_t dlen = 0;
        int32_t vst;
        if ((mask & 7) || !l->virtual_write ||
            seat_clipboard_rendered_payload(
                l->session, "filegroupdescriptorw",
                snap->generation, clip_descriptor_data,
                sizeof(clip_descriptor_data), &dlen) != 0) {
            memset(clip_descriptor_data, 0,
                   sizeof(clip_descriptor_data));
            o->kind = CLIP_LISTENER_REFUSED;
            return 1;
        }
        l->pull_generation = snap->generation;
        vst = l->virtual_write(l->virtual_write_ctx,
                               clip_descriptor_data, dlen,
                               listener_pull, l);
        memset(clip_descriptor_data, 0,
               sizeof(clip_descriptor_data));
        if (vst == STATUS_OK) {
            o->kind = CLIP_LISTENER_WRITTEN;
            o->bytes = dlen;
        } else {
            o->kind = CLIP_LISTENER_REFUSED;
        }
        refresh_generation(l, o);
        return 1;
    }
    if (count == 0 || !l->write) {
        /* Rendered, but nothing writable: exact refusal,
         * attempted once, no retry loop. */
        o->kind = CLIP_LISTENER_REFUSED;
        return 1;
    }
    /* Pass 2: take payloads in-process, write all formats
     * in one atomic set (a later format at the same
     * generation rewrites the whole set, so EmptyClipboard
     * never drops an earlier format). */
    for (i = 0; i < count; i++) {
        size_t len = 0;
        if (seat_clipboard_rendered_payload(
                l->session, tokens[i], snap->generation,
                clip_write_data[i],
                sizeof(clip_write_data[i]), &len) != 0) {
            memset(clip_write_data, 0, sizeof(clip_write_data));
            o->kind = CLIP_LISTENER_REFUSED;
            return 1;
        }
        entries[i].token = tokens[i];
        entries[i].bytes = clip_write_data[i];
        entries[i].len = len;
        total += len;
    }
    st = l->write(l->write_ctx, entries, count);
    memset(clip_write_data, 0, sizeof(clip_write_data));
    if (st == STATUS_OK) {
        o->kind = CLIP_LISTENER_WRITTEN;
        o->bytes = total;
    } else {
        o->kind = CLIP_LISTENER_REFUSED;
    }
    refresh_generation(l, o);
    return 1;
}

int clip_listener_poll(struct clip_listener *l,
                       struct clip_listener_outcome *outcome)
{
    struct clip_listener_outcome o;
    struct seat_clipboard_snapshot snap;
    struct clip_change_event ev;
    int accepted = 0, rc;

    if (!l)
        return -1;
    memset(&o, 0, sizeof(o));
    o.kind = CLIP_LISTENER_REFUSED;
    o.generation = l->generation;
    o.established = 0;
    if (!l->running) {
        o.kind = CLIP_LISTENER_STOPPED;
        if (outcome)
            *outcome = o;
        return o.kind;
    }
    if (seat_clipboard_query(&snap) != 0) {
        if (outcome)
            *outcome = o;
        return o.kind;
    }
    l->generation = snap.generation;
    o.generation = snap.generation;
    if (snap.stream_active) {
        rc = poll_stream(l, &snap, &o);
        if (outcome)
            *outcome = o;
        return rc;
    }
    if (snap.pending) {
        rc = poll_supply(l, &snap, &o);
        if (outcome)
            *outcome = o;
        return rc;
    }
    if (poll_write(l, &snap, &o)) {
        if (outcome)
            *outcome = o;
        return o.kind;
    }
    rc = l->poll(l->ctx, &ev);
    if (rc == 0) {
        o.kind = CLIP_LISTENER_IDLE;
    } else if (rc < 0) {
        o.kind = CLIP_LISTENER_REFUSED;
    } else if (l->have_seq && ev.seq == l->last_seq) {
        o.kind = CLIP_LISTENER_DUPLICATE;
    } else {
        /* Processed exactly once, accepted or refused:
         * record the seq so a re-delivery dedupes instead
         * of retrying a refused notification forever. */
        l->have_seq = 1;
        l->last_seq = ev.seq;
        if (ev.kind == CLIP_CHANGE_CHANGED &&
            valid_formats_csv(ev.formats_csv,
                              sizeof(ev.formats_csv))) {
            if (clip_svc85(l, "advertise", ev.formats_csv,
                           0, 0, NULL, 0, &accepted) ==
                    STATUS_OK && accepted)
                o.kind = CLIP_LISTENER_ADVERTISED;
        } else if (ev.kind == CLIP_CHANGE_CLEARED) {
            if (clip_svc85(l, "clear", NULL, 0, 0, NULL, 0,
                           &accepted) == STATUS_OK && accepted)
                o.kind = CLIP_LISTENER_CLEARED;
        }
        refresh_generation(l, &o);
    }
    if (outcome)
        *outcome = o;
    return o.kind;
}
