/* seat_core.c — portable framing + dispatch. See seat_core.h. */
#include "seat_core.h"

#include <stdlib.h>
#include <string.h>

static uint32_t get_u32le(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static void put_u32le(uint8_t *p, uint32_t v)
{
    p[0] = (uint8_t)(v & 0xff);
    p[1] = (uint8_t)((v >> 8) & 0xff);
    p[2] = (uint8_t)((v >> 16) & 0xff);
    p[3] = (uint8_t)((v >> 24) & 0xff);
}

/* Winlator-style dummy/software GPU state, shared by
 * service 77 (submit dummy-executes into the framebuffer)
 * and service 78 (present records the frame here). Static
 * so presented_count/last-frame persist across frames for
 * the answerer lifetime; no real GTX/Vulkan/Wayland work. */
static uint32_t dummy_fb[64 * 64];
static uint32_t dummy_depth_milli = 1000, dummy_stencil;
static uint64_t dummy_pixels, dummy_workgroups;
static uint32_t dummy_draws, dummy_dispatches, dummy_barriers;
static uint32_t dummy_presented_count;
static uint32_t dummy_last_frame_id, dummy_last_width;
static uint32_t dummy_last_height, dummy_last_checksum;

static int ci_equal_n(const char *a, const char *b, size_t n)
{
    size_t i;
    for (i = 0; i < n; i++) {
        char ca = a[i], cb = b[i];
        if (ca >= 'a' && ca <= 'z') ca = (char)(ca - 'a' + 'A');
        if (cb >= 'a' && cb <= 'z') cb = (char)(cb - 'a' + 'A');
        if (ca != cb) return 0;
    }
    return 1;
}

/* Parse registry payload into hive/subkey/value. Payload is raw
 * bytes, no NUL terminator (host test shape: "LXDirect\Version").
 * Returns STATUS_OK or STATUS_INVALID_PARAMETER. */
static int32_t parse_reg_path(const uint8_t *payload, size_t len,
                              enum seat_hive *hive,
                              char *subkey, size_t subkey_cap,
                              char *value, size_t value_cap)
{
    static const struct { const char *prefix; enum seat_hive hive; } hives[] = {
        { "HKEY_LOCAL_MACHINE\\", SEAT_HIVE_HKLM },
        { "HKEY_CURRENT_USER\\", SEAT_HIVE_HKCU },
        { "HKEY_CLASSES_ROOT\\", SEAT_HIVE_HKCR },
        { "HKEY_USERS\\", SEAT_HIVE_HKU },
        { "HKLM\\", SEAT_HIVE_HKLM },
        { "HKCU\\", SEAT_HIVE_HKCU },
        { "HKCR\\", SEAT_HIVE_HKCR },
        { "HKU\\", SEAT_HIVE_HKU },
    };
    size_t i, start = 0, last_bs;
    int found_bs = 0;

    if (len == 0 || len > 1024)
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < len; i++)
        if (payload[i] == 0)
            return STATUS_INVALID_PARAMETER;

    *hive = SEAT_HIVE_HKLM;
    for (i = 0; i < sizeof(hives) / sizeof(hives[0]); i++) {
        size_t plen = strlen(hives[i].prefix);
        if (len > plen && ci_equal_n((const char *)payload,
                                     hives[i].prefix, plen)) {
            *hive = hives[i].hive;
            start = plen;
            break;
        }
    }

    /* Split at last backslash: subkey \ value name. A trailing
     * backslash means the default value (empty name). No backslash
     * at all is not a path\value shape: fail closed. */
    last_bs = 0;
    for (i = start; i < len; i++) {
        if (payload[i] == '\\') {
            last_bs = i;
            found_bs = 1;
        }
    }
    if (!found_bs || last_bs == start)
        return STATUS_INVALID_PARAMETER;

    if (last_bs - start >= subkey_cap || len - last_bs - 1 >= value_cap)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(subkey, payload + start, last_bs - start);
    subkey[last_bs - start] = '\0';
    memcpy(value, payload + last_bs + 1, len - last_bs - 1);
    value[len - last_bs - 1] = '\0';
    return STATUS_OK;
}

/* Parse a service-80 key path (no value split): hive prefix
 * optional (default HKLM, as service 1), bare hive = root
 * (subkey ""). Unknown HK/HKEY hive, empty component,
 * leading/trailing backslash, NUL/control all fail closed:
 * enumeration must never silently walk the wrong tree. */
static int32_t parse_reg_key_path(const uint8_t *payload, size_t len,
                                  enum seat_hive *hive,
                                  char *subkey, size_t subkey_cap)
{
    static const struct { const char *name; enum seat_hive hive; } hives[] = {
        { "HKEY_LOCAL_MACHINE", SEAT_HIVE_HKLM },
        { "HKEY_CURRENT_USER", SEAT_HIVE_HKCU },
        { "HKEY_CLASSES_ROOT", SEAT_HIVE_HKCR },
        { "HKEY_USERS", SEAT_HIVE_HKU },
        { "HKLM", SEAT_HIVE_HKLM },
        { "HKCU", SEAT_HIVE_HKCU },
        { "HKCR", SEAT_HIVE_HKCR },
        { "HKU", SEAT_HIVE_HKU },
    };
    size_t i, start = 0, comp;
    if (len == 0 || len > 1024)
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < len; i++)
        if (payload[i] < 0x20 || payload[i] == 0x7f)
            return STATUS_INVALID_PARAMETER;
    if (payload[0] == '\\' || payload[len - 1] == '\\')
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i + 1 < len; i++)
        if (payload[i] == '\\' && payload[i + 1] == '\\')
            return STATUS_INVALID_PARAMETER;
    *hive = SEAT_HIVE_HKLM;
    comp = 0;
    while (comp < len && payload[comp] != '\\')
        comp++;
    for (i = 0; i < sizeof(hives) / sizeof(hives[0]); i++) {
        if (comp == strlen(hives[i].name) &&
            ci_equal_n((const char *)payload, hives[i].name, comp)) {
            *hive = hives[i].hive;
            start = comp == len ? len : comp + 1;
            break;
        }
    }
    if (start == 0 && comp >= 3 &&
        ci_equal_n((const char *)payload, "HK", 2) &&
        (comp <= 4 || ci_equal_n((const char *)payload, "HKEY_", 5)))
        return STATUS_INVALID_PARAMETER; /* bad hive, not a subkey */
    if (len - start >= subkey_cap)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(subkey, payload + start, len - start);
    subkey[len - start] = '\0';
    return STATUS_OK;
}

static int32_t parse_file_path(const uint8_t *payload, size_t len,
                               char *path)
{
    /* Drive-absolute only: X:\\... No NUL/control, no ".."
     * component, no forward slash (NT spelling only, so the
     * windows-boot table has one canonical spelling). */
    size_t i;
    if (len < 3 || len > SEAT_MAX_FILE_PATH)
        return STATUS_INVALID_PARAMETER;
    if (!((payload[0] >= 'A' && payload[0] <= 'Z') ||
          (payload[0] >= 'a' && payload[0] <= 'z')) ||
        payload[1] != ':' || payload[2] != '\\')
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < len; i++) {
        if (payload[i] < 0x20 || payload[i] == 0x7f ||
            payload[i] == '/')
            return STATUS_INVALID_PARAMETER;
        if (payload[i] == '.' && i + 1 < len && payload[i + 1] == '.' &&
            (i == 0 || payload[i - 1] == '\\') &&
            (i + 2 == len || payload[i + 2] == '\\'))
            return STATUS_INVALID_PARAMETER;
    }
    memcpy(path, payload, len);
    path[len] = '\0';
    return STATUS_OK;
}

/* ---- services 81/82/83/84: NK arm answerer (membrane) ----
 * Relevance plain: UE-V + NK arms + Wine Mono + fences, one
 * root/session/shell/profile. LOG OFF/SHUT DOWN menu rows
 * request session lifecycle over seat svc83/84; wiring them
 * into the same guest state svc82 armed completes one
 * session lifecycle (arm -> logoff/shutdown) on the guest
 * side and moves RustyTree toward one real session on Linux.
 * Guest mirror of the host stub NK arms (fence-root
 * StubNkArm::establish, nk-logon StubNkLogonArm::apply/
 * logoff/shutdown) wire validation, with one honest
 * difference: no NK hive mount, object dirs, SOFTWARE
 * merge, LSA secret or autologon is wired in this guest
 * answerer yet, so the first step that would do real guest
 * work FAILED and established=false. Svc83/84 acceptance
 * only disarms the recorded session: it ends no NK guest
 * session and powers nothing off, established=false always.
 * Validated arm state is recorded for the answerer lifetime
 * (static, like doorbell/dummy-GPU state: one host, one
 * connection at a time) so a duplicate fence establish /
 * second logon arm fails closed instead of re-arming, and
 * svc83/84 bind to that exact recorded session+user.
 * Response shape is the host's: 24-byte header (version,
 * established, steps_ok, steps_total, unwound, text_len) +
 * render text for 81/82; 83/84 header is (version,
 * logged_off/shut_down, steps_ok, steps_total,
 * established=0, text_len). Header counts agree with the
 * text exactly (host parser counts " ok\n" lines). */
static char fence_recorded_key[1024];
static char fence_recorded_ipc[1024];
static int fence_recorded;
static uint32_t logon_recorded_session;
static char logon_recorded_user[4097];
/* Expected identity binding of the armed session (svc82
 * optional sid/profile pair): svc86 identity/profile
 * markers must match this record or the host binding
 * refuses whole. Empty = legacy unbound arm. */
static char logon_recorded_sid[129];
static char logon_recorded_profile[129];
static int logon_recorded_force_auto;
static int logon_recorded;

static int valid_utf8(const uint8_t *p, size_t len)
{
    size_t i = 0;
    while (i < len) {
        uint8_t c = p[i];
        uint32_t cp;
        size_t n, j;
        if (c < 0x80) { i++; continue; }
        if ((c & 0xe0) == 0xc0) { n = 2; cp = c & 0x1f; }
        else if ((c & 0xf0) == 0xe0) { n = 3; cp = c & 0x0f; }
        else if ((c & 0xf8) == 0xf0) { n = 4; cp = c & 0x07; }
        else return 0;
        if (i + n > len) return 0;
        for (j = 1; j < n; j++) {
            if ((p[i + j] & 0xc0) != 0x80) return 0;
            cp = (cp << 6) | (p[i + j] & 0x3f);
        }
        if ((n == 2 && cp < 0x80) || (n == 3 && cp < 0x800) ||
            (n == 4 && (cp < 0x10000 || cp > 0x10ffff)) ||
            (cp >= 0xd800 && cp <= 0xdfff))
            return 0; /* overlong / surrogate / out of range */
        i += n;
    }
    return 1;
}

/* One text line: [start, start+len), newline and a trailing
 * CR excluded (Rust lines() shape). Returns next offset. */
static size_t next_line(const uint8_t *p, size_t len, size_t off,
                        size_t *line_len)
{
    size_t i = off;
    while (i < len && p[i] != '\n') i++;
    *line_len = i - off;
    if (*line_len > 0 && p[off + *line_len - 1] == '\r')
        (*line_len)--;
    return i < len ? i + 1 : i;
}

static int bytes_eq(const uint8_t *p, size_t len, const char *s)
{
    return len == strlen(s) && memcmp(p, s, len) == 0;
}
static int bytes_ci_eq(const uint8_t *p, size_t len, const char *s)
{
    return len == strlen(s) && ci_equal_n((const char *)p, s, len);
}
static int bytes_has_prefix(const uint8_t *p, size_t len, const char *s)
{
    size_t n = strlen(s);
    return len >= n && memcmp(p, s, n) == 0;
}
static int bytes_contains(const uint8_t *p, size_t len, const char *s)
{
    size_t n = strlen(s), i;
    if (n > len) return 0;
    for (i = 0; i + n <= len; i++)
        if (memcmp(p + i, s, n) == 0) return 1;
    return 0;
}

/* First line starting with prefix: value after it, trimmed
 * (space/tab/CR), copied NUL-terminated. 1 = found (value may
 * be empty, as in the stub), 0 = absent, -1 = value too long
 * for cap (fail closed; host plan names are <=64 chars). */
static int plan_get(const uint8_t *p, size_t len, const char *prefix,
                    char *out, size_t cap)
{
    size_t off = 0, plen = strlen(prefix);
    while (off < len) {
        size_t ll, next = next_line(p, len, off, &ll), a, b;
        if (ll >= plen && memcmp(p + off, prefix, plen) == 0) {
            a = off + plen; b = off + ll;
            while (a < b && (p[a] == ' ' || p[a] == '\t' || p[a] == '\r')) a++;
            while (b > a && (p[b - 1] == ' ' || p[b - 1] == '\t' ||
                             p[b - 1] == '\r')) b--;
            if (b - a >= cap) return -1;
            memcpy(out, p + a, b - a);
            out[b - a] = '\0';
            return 1;
        }
        if (next == off) break;
        off = next;
    }
    return 0;
}
static int plan_has_line_prefix(const uint8_t *p, size_t len,
                                const char *prefix)
{
    size_t off = 0, plen = strlen(prefix);
    while (off < len) {
        size_t ll, next = next_line(p, len, off, &ll);
        if (ll >= plen && memcmp(p + off, prefix, plen) == 0)
            return 1;
        if (next == off) break;
        off = next;
    }
    return 0;
}

/* Pack an arm result: 24-byte header + text. established is
 * always 0 here (see above); counts are the caller's exact
 * step/unwind record. */
static int32_t arm_reply(uint8_t *out, size_t out_cap, size_t *out_len,
                         uint32_t steps_ok, uint32_t steps_total,
                         uint32_t unwound, const char *text)
{
    size_t tl = strlen(text);
    if (out_cap < SEAT_FENCE_ESTABLISH_HDR_SIZE + tl)
        return STATUS_BUFFER_TOO_SMALL;
    put_u32le(out, 1);
    put_u32le(out + 4, 0); /* established=false, never faked */
    put_u32le(out + 8, steps_ok);
    put_u32le(out + 12, steps_total);
    put_u32le(out + 16, unwound);
    put_u32le(out + 20, (uint32_t)tl);
    memcpy(out + SEAT_FENCE_ESTABLISH_HDR_SIZE, text, tl);
    *out_len = SEAT_FENCE_ESTABLISH_HDR_SIZE + tl;
    return STATUS_OK;
}

/* Pack a svc83/84 result: 24-byte header (version,
 * logged_off/shut_down, steps_ok, steps_total,
 * established=0 always, text_len) + render text. */
static int32_t session_end_reply(uint8_t *out, size_t out_cap,
                                 size_t *out_len, uint32_t accepted,
                                 uint32_t steps_ok,
                                 uint32_t steps_total,
                                 const char *text)
{
    size_t tl = strlen(text);
    if (out_cap < SEAT_LOGOFF_HDR_SIZE + tl)
        return STATUS_BUFFER_TOO_SMALL;
    put_u32le(out, 1);
    put_u32le(out + 4, accepted);
    put_u32le(out + 8, steps_ok);
    put_u32le(out + 12, steps_total);
    put_u32le(out + 16, 0); /* established=false, never faked */
    put_u32le(out + 20, (uint32_t)tl);
    memcpy(out + SEAT_LOGOFF_HDR_SIZE, text, tl);
    *out_len = SEAT_LOGOFF_HDR_SIZE + tl;
    return STATUS_OK;
}

/* Bounded text builder for svc83/84 render text. Returns 0
 * on overflow (caller fails closed, state untouched: the
 * reply text is built before any disarm). */
static int text_append(char *buf, size_t cap, size_t *len,
                       const char *s, size_t n)
{
    if (*len + n >= cap)
        return 0;
    memcpy(buf + *len, s, n);
    *len += n;
    buf[*len] = '\0';
    return 1;
}
static int text_append_str(char *buf, size_t cap, size_t *len,
                           const char *s)
{
    return text_append(buf, cap, len, s, strlen(s));
}
static int text_append_u32(char *buf, size_t cap, size_t *len,
                           uint32_t v)
{
    char tmp[16];
    size_t n = 0;
    if (v == 0)
        tmp[n++] = '0';
    while (v > 0) {
        tmp[n++] = (char)('0' + v % 10);
        v /= 10;
    }
    /* tmp holds digits reversed */
    if (*len + n >= cap)
        return 0;
    while (n > 0)
        buf[(*len)++] = tmp[--n];
    buf[*len] = '\0';
    return 1;
}
/* Rust {:?} quoting of the user in refusal text: double
 * quotes, backslash/quote/control escaped, other bytes
 * (valid UTF-8 checked by caller) verbatim. */
static int text_append_debug_user(char *buf, size_t cap,
                                  size_t *len, const uint8_t *p,
                                  size_t n)
{
    size_t i;
    if (!text_append_str(buf, cap, len, "\""))
        return 0;
    for (i = 0; i < n; i++) {
        uint8_t c = p[i];
        if (c == '"' || c == '\\') {
            char esc[2] = { '\\', (char)c };
            if (!text_append(buf, cap, len, esc, 2))
                return 0;
        } else if (c == 0) {
            if (!text_append_str(buf, cap, len, "\\0"))
                return 0;
        } else if (c == '\n') {
            if (!text_append_str(buf, cap, len, "\\n"))
                return 0;
        } else if (c == '\r') {
            if (!text_append_str(buf, cap, len, "\\r"))
                return 0;
        } else if (c == '\t') {
            if (!text_append_str(buf, cap, len, "\\t"))
                return 0;
        } else if (c < 0x20 || c == 0x7f) {
            static const char hex[] = "0123456789abcdef";
            char esc[8] = { '\\', 'u', '{', 0, 0, '}', 0, 0 };
            size_t en = 3;
            if (c >= 0x10)
                esc[en++] = hex[c >> 4];
            esc[en++] = hex[c & 0xf];
            esc[en++] = '}';
            if (!text_append(buf, cap, len, esc, en))
                return 0;
        } else if (!text_append(buf, cap, len, (const char *)p + i, 1)) {
            return 0;
        }
    }
    return text_append_str(buf, cap, len, "\"");
}

static int bytes_bad_name(const uint8_t *p, size_t len)
{
    size_t i;
    if (len == 0) return 1;
    if (p[0] == ' ' || p[0] == '\t' || p[len - 1] == ' ' ||
        p[len - 1] == '\t')
        return 1;
    for (i = 0; i < len; i++)
        if (p[i] == '\\' || p[i] == '"' || p[i] < 0x20 || p[i] == 0x7f)
            return 1;
    return 0;
}

/* nk-logon valid_sid shape: S-1-<digits>(-<digits>)+. */
static int bytes_valid_sid(const uint8_t *p, size_t len)
{
    size_t i = 4, groups = 0;
    if (len < 8 || memcmp(p, "S-1-", 4) != 0) return 0;
    while (i < len) {
        size_t start = i;
        while (i < len && p[i] >= '0' && p[i] <= '9') i++;
        if (i == start) return 0;
        groups++;
        if (i < len) {
            if (p[i] != '-') return 0;
            i++;
            if (i >= len) return 0;
        }
    }
    return groups >= 2;
}
/* nk-logon valid_profile shape: printable, no '|', <=128. */
static int bytes_valid_profile(const uint8_t *p, size_t len)
{
    size_t i;
    if (len == 0 || len > 128) return 0;
    if (p[0] == ' ' || p[len - 1] == ' ') return 0;
    for (i = 0; i < len; i++)
        if (p[i] < 0x20 || p[i] > 0x7e || p[i] == '|') return 0;
    return 1;
}

/* Rust u32 parse shape: optional '+', digits, no overflow. */
static int parse_u32_wire(const uint8_t *p, size_t len, uint32_t *out)
{
    size_t i = 0;
    uint64_t v = 0;
    if (len > 0 && p[0] == '+') i = 1;
    if (i >= len) return 0;
    for (; i < len; i++) {
        if (p[i] < '0' || p[i] > '9') return 0;
        v = v * 10 + (uint64_t)(p[i] - '0');
        if (v > 0xffffffffu) return 0;
    }
    *out = (uint32_t)v;
    return 1;
}

/* Rust u64 parse shape: optional '+', digits, no overflow. */
static int parse_u64_wire(const uint8_t *p, size_t len, uint64_t *out)
{
    size_t i = 0;
    uint64_t v = 0;
    if (len > 0 && p[0] == '+') i = 1;
    if (i >= len) return 0;
    for (; i < len; i++) {
        uint64_t d;
        if (p[i] < '0' || p[i] > '9') return 0;
        d = (uint64_t)(p[i] - '0');
        if (v > (UINT64_MAX - d) / 10) return 0;
        v = v * 10 + d;
    }
    *out = v;
    return 1;
}

static int text_append_u64(char *buf, size_t cap, size_t *len,
                           uint64_t v)
{
    char tmp[24];
    size_t n = 0;
    if (v == 0)
        tmp[n++] = '0';
    while (v > 0) {
        tmp[n++] = (char)('0' + v % 10);
        v /= 10;
    }
    if (*len + n >= cap)
        return 0;
    while (n > 0)
        buf[(*len)++] = tmp[--n];
    buf[*len] = '\0';
    return 1;
}

/* ---- service 85: clipboard (seat arm, membrane) ----
 * Relevance plain: UE-V + NK arms + Wine Mono + fences, one
 * root/session/shell/profile; the guest clipboard service
 * must speak the same svc85 wire as the host seat so one
 * profile's clipboard crosses the fence, membrane exact.
 * Guest mirror of lx-services/seat-clipboard
 * (SeatClipboard::apply_wire + render_state) and vmci-seat
 * answer_clipboard_with_state: same decode order (unknown
 * advertise token / unknown request format / bad supply hex
 * are judged before the session binding, as host), same
 * semantic refusal order and text, same 24-byte header +
 * render shape. State is static for the answerer lifetime
 * (one host, one connection at a time, like svc81-84), so
 * arm -> advertise -> request -> supply across connections
 * is one clipboard bound to the one armed session+user.
 * Membrane exact: recorded payloads are membrane records
 * only (bytes kept, never echoed, lengths only in replies);
 * no real Wayland/X11/Windows clipboard is read or written,
 * established=false always. The guest agent clipboard
 * listener membrane (clip_listener.c) drives these verbs
 * from an injected change source; the real Windows source
 * (clip_source_win.c) is wired in main_win.c behind the
 * RT_CLIP_LISTEN opt-in, guest run unproven. A reply that cannot fit the frame rolls the whole
 * call back (snapshot/restore), state untouched, fail
 * closed: never a truncated render the host could mistake
 * for the record. */
static const char *clip_tokens[7] = { "cf-text", "cf-dib",
    "cf-unicodetext", "cf-hdrop", "png", "filecontents",
    "filegroupdescriptorw" };
static const char *clip_names[7] = { "CF_TEXT", "CF_DIB",
    "CF_UNICODETEXT", "CF_HDROP", "PNG", "FileContents",
    "FileGroupDescriptorW" };
/* Format indexes: 5 FileContents (per-index stream only),
 * 6 FileGroupDescriptorW (descriptor record). */

struct clip_state {
    int armed;
    uint32_t session;
    char user[SEAT_MAX_FRAME + 1];
    size_t user_len;
    uint64_t generation;
    int formats[SEAT_CLIPBOARD_MAX_FORMATS];
    size_t format_count;
    int pending;
    uint64_t pending_ticket;
    uint64_t pending_generation;
    int pending_format;
    uint64_t next_ticket;
    struct { int format; uint64_t generation; size_t len; }
        rendered[7];
    size_t rendered_count;
    /* Recorded supply bytes per format (one rendered record
     * per format+generation; advertise/clear drop the
     * records). Frame cap bounds hex, so half a frame holds
     * any supply that can arrive. Never echoed. */
    uint8_t payloads[7][SEAT_MAX_FRAME / 2];
    /* Virtual-file stream (mirror seat-clipboard): one
     * active per-index FileContents stream, chunk bytes
     * transit counted/hashed only, never retained whole;
     * completed metadata per index at this generation. */
    int stream_active;
    uint64_t stream_ticket;
    uint64_t stream_generation;
    uint32_t stream_index;
    uint64_t stream_total;
    uint64_t stream_received;
    uint64_t stream_next_seq;
    uint64_t stream_hash;
    struct { uint32_t index; uint64_t generation;
             uint64_t total; uint64_t hash; } streamed[64];
    size_t streamed_count;
    /* Host->guest virtual-file writer (mirror
     * seat-clipboard host-stream-*): descriptor origin,
     * one active per-index stream, bounded pull queue
     * (8 x 16 KiB, backpressure exact), guest pulls
     * sequentially; mismatch/abort discards the queue,
     * completion only after finish + exact drain. */
    int descriptor_host_origin;
    int host_stream_active;
    uint64_t host_stream_ticket;
    uint64_t host_stream_generation;
    uint32_t host_stream_index;
    uint64_t host_stream_total;
    uint64_t host_stream_received;
    uint64_t host_stream_next_seq;
    uint64_t host_stream_hash;
    uint64_t host_stream_drained;
    int host_stream_finished;
    uint8_t host_queue[8][16 * 1024];
    size_t host_queue_len[8];
    size_t host_queue_head;
    size_t host_queue_count;
    size_t host_queue_front_off;
    struct { uint32_t index; uint64_t generation;
             uint64_t total; uint64_t hash; } host_streamed[64];
    size_t host_streamed_count;
};
static struct clip_state clip;
static struct clip_state clip_snapshot;

static int clip_format_from_token(const uint8_t *p, size_t len)
{
    int i;
    for (i = 0; i < 7; i++)
        if (bytes_eq(p, len, clip_tokens[i]))
            return i;
    return -1;
}

/* Next codepoint of already-validated UTF-8. */
static uint32_t clip_next_cp(const uint8_t *p, size_t *adv)
{
    uint8_t c = p[0];
    if (c < 0x80) { *adv = 1; return c; }
    if ((c & 0xe0) == 0xc0) {
        *adv = 2;
        return ((uint32_t)(c & 0x1f) << 6) | (p[1] & 0x3f);
    }
    if ((c & 0xf0) == 0xe0) {
        *adv = 3;
        return ((uint32_t)(c & 0x0f) << 12) |
               ((uint32_t)(p[1] & 0x3f) << 6) | (p[2] & 0x3f);
    }
    *adv = 4;
    return ((uint32_t)(c & 0x07) << 18) |
           ((uint32_t)(p[1] & 0x3f) << 12) |
           ((uint32_t)(p[2] & 0x3f) << 6) | (p[3] & 0x3f);
}

/* Rust char::is_whitespace (Unicode White_Space) set. */
static int clip_cp_whitespace(uint32_t cp)
{
    return (cp >= 0x09 && cp <= 0x0d) || cp == 0x20 ||
           cp == 0x85 || cp == 0xa0 || cp == 0x1680 ||
           (cp >= 0x2000 && cp <= 0x200a) || cp == 0x2028 ||
           cp == 0x2029 || cp == 0x202f || cp == 0x205f ||
           cp == 0x3000;
}

/* seat-clipboard check_user: 0 ok, 1 missing, 2 bad (trim
 * would change it, or backslash/quote/control anywhere). */
static int clip_check_user(const uint8_t *p, size_t len)
{
    size_t i = 0;
    uint32_t first = 0, last = 0;
    if (len == 0)
        return 1;
    while (i < len) {
        size_t adv;
        uint32_t cp = clip_next_cp(p + i, &adv);
        if (i == 0)
            first = cp;
        last = cp;
        if (cp == '\\' || cp == '"' || cp < 0x20 ||
            (cp >= 0x7f && cp <= 0x9f))
            return 2;
        i += adv;
    }
    if (clip_cp_whitespace(first) || clip_cp_whitespace(last))
        return 2;
    return 0;
}

enum clip_refusal {
    CLIP_R_BAD_SESSION, CLIP_R_MISSING_USER, CLIP_R_BAD_USER,
    CLIP_R_NOT_ARMED, CLIP_R_WRONG_SESSION, CLIP_R_WRONG_USER,
    CLIP_R_OWNER_ARMED, CLIP_R_EMPTY_ADVERTISEMENT,
    CLIP_R_DUPLICATE_FORMAT, CLIP_R_TOO_MANY_FORMATS,
    CLIP_R_UNKNOWN_FORMAT, CLIP_R_NOTHING_ADVERTISED,
    CLIP_R_FORMAT_NOT_ADVERTISED, CLIP_R_STALE_GENERATION,
    CLIP_R_RENDER_PENDING, CLIP_R_NO_SUCH_TICKET,
    CLIP_R_EMPTY_PAYLOAD, CLIP_R_OVERSIZE_PAYLOAD,
    CLIP_R_BAD_FILE_LIST, CLIP_R_BAD_DESCRIPTOR,
    CLIP_R_STREAM_REFUSED
};
static const char *clip_stream_reason;

/* "clipboard refusal: <seat-clipboard Error text>\n", byte
 * for byte the host render. a/b/fmt carry the numbers/name
 * the variant names; input content is never echoed. */
static int clip_append_refusal(char *buf, size_t cap, size_t *len,
                               enum clip_refusal kind,
                               uint64_t a, uint64_t b, int fmt)
{
    int ok = text_append_str(buf, cap, len, "clipboard refusal: ");
    switch (kind) {
    case CLIP_R_BAD_SESSION:
        ok = ok && text_append_str(buf, cap, len, "bad session ") &&
             text_append_u64(buf, cap, len, a) &&
             text_append_str(buf, cap, len,
                 ": clipboard is bound to the one interactive "
                 "session >= 1; session 0 is services-only and "
                 "there is no session-0 fallback (fail closed)");
        break;
    case CLIP_R_MISSING_USER:
        ok = ok && text_append_str(buf, cap, len,
                 "no user: every clipboard request names "
                 "session+user (fail closed)");
        break;
    case CLIP_R_BAD_USER:
        ok = ok && text_append_str(buf, cap, len,
                 "bad user name (fail closed)");
        break;
    case CLIP_R_NOT_ARMED:
        ok = ok && text_append_str(buf, cap, len,
                 "no clipboard owner is armed; refusing: arm "
                 "binds the one session+user first, no fallback "
                 "(fail closed)");
        break;
    case CLIP_R_WRONG_SESSION:
        ok = ok && text_append_str(buf, cap, len,
                 "armed clipboard session is ") &&
             text_append_u64(buf, cap, len, a) &&
             text_append_str(buf, cap, len,
                 ", request names session ") &&
             text_append_u64(buf, cap, len, b) &&
             text_append_str(buf, cap, len,
                 "; refusing: one root/session/shell/profile "
                 "(fail closed)");
        break;
    case CLIP_R_WRONG_USER:
        ok = ok && text_append_str(buf, cap, len,
                 "armed clipboard session belongs to a different "
                 "user; refusing (fail closed)");
        break;
    case CLIP_R_OWNER_ARMED:
        ok = ok && text_append_str(buf, cap, len,
                 "clipboard already armed for session ") &&
             text_append_u64(buf, cap, len, a) &&
             text_append_str(buf, cap, len,
                 "; refusing arm by a different owner: first arm "
                 "wins, owner transfer is the svc85 seam "
                 "(fail closed)");
        break;
    case CLIP_R_EMPTY_ADVERTISEMENT:
        ok = ok && text_append_str(buf, cap, len,
                 "empty format advertisement refused: advertise "
                 "at least one allow-listed format, or clear "
                 "(fail closed)");
        break;
    case CLIP_R_DUPLICATE_FORMAT:
        ok = ok && text_append_str(buf, cap, len,
                 "duplicate format ") &&
             text_append_str(buf, cap, len, clip_names[fmt]) &&
             text_append_str(buf, cap, len,
                 " in advertisement refused whole (fail closed)");
        break;
    case CLIP_R_TOO_MANY_FORMATS:
        ok = ok && text_append_str(buf, cap, len,
                 "advertisement names ") &&
             text_append_u64(buf, cap, len, a) &&
             text_append_str(buf, cap, len, " formats, cap is ") &&
             text_append_u64(buf, cap, len, b) &&
             text_append_str(buf, cap, len,
                 "; refused whole (fail closed)");
        break;
    case CLIP_R_UNKNOWN_FORMAT:
        ok = ok && text_append_str(buf, cap, len,
                 "unknown clipboard format refused: allow-list "
                 "is CF_TEXT/CF_DIB/CF_UNICODETEXT/CF_HDROP/PNG/"
                 "FileContents/FileGroupDescriptorW (fail closed)");
        break;
    case CLIP_R_NOTHING_ADVERTISED:
        ok = ok && text_append_str(buf, cap, len,
                 "nothing advertised: delayed render needs a "
                 "format advertisement first (fail closed)");
        break;
    case CLIP_R_FORMAT_NOT_ADVERTISED:
        ok = ok && text_append_str(buf, cap, len, "format ") &&
             text_append_str(buf, cap, len, clip_names[fmt]) &&
             text_append_str(buf, cap, len,
                 " is not in the current advertisement; refusing "
                 "render (fail closed)");
        break;
    case CLIP_R_STALE_GENERATION:
        ok = ok && text_append_str(buf, cap, len,
                 "stale generation ") &&
             text_append_u64(buf, cap, len, b) &&
             text_append_str(buf, cap, len,
                 ", current generation is ") &&
             text_append_u64(buf, cap, len, a) &&
             text_append_str(buf, cap, len,
                 "; refusing render against a superseded "
                 "advertisement (fail closed)");
        break;
    case CLIP_R_RENDER_PENDING:
        ok = ok && text_append_str(buf, cap, len,
                 "a delayed-render request is already "
                 "outstanding; supply it or clear/re-advertise "
                 "first (fail closed)");
        break;
    case CLIP_R_NO_SUCH_TICKET:
        ok = ok && text_append_str(buf, cap, len,
                 "no outstanding render ticket with that id "
                 "(never issued, already supplied, or "
                 "invalidated); refusing (fail closed)");
        break;
    case CLIP_R_EMPTY_PAYLOAD:
        ok = ok && text_append_str(buf, cap, len,
                 "empty render payload refused whole "
                 "(fail closed)");
        break;
    case CLIP_R_BAD_FILE_LIST:
        ok = ok && text_append_str(buf, cap, len,
                 "bad CF_HDROP file-list payload refused "
                 "whole: canonical seat form is UTF-8 "
                 "absolute paths, one per LF-terminated "
                 "line (fail closed)");
        break;
    case CLIP_R_BAD_DESCRIPTOR:
        ok = ok && text_append_str(buf, cap, len,
                 "bad FileGroupDescriptorW descriptor refused "
                 "whole: exact FILEGROUPDESCRIPTORW block, "
                 "relative sanitized names, no duplicates or "
                 "directory entries (fail closed)");
        break;
    case CLIP_R_STREAM_REFUSED:
        ok = ok && text_append_str(buf, cap, len,
                 "virtual-file FileContents stream refused "
                 "whole: ") &&
             text_append_str(buf, cap, len,
                 clip_stream_reason ? clip_stream_reason
                                    : "refused") &&
             text_append_str(buf, cap, len, " (fail closed)");
        break;
    case CLIP_R_OVERSIZE_PAYLOAD:
        ok = ok && text_append_str(buf, cap, len,
                 "render payload ") &&
             text_append_u64(buf, cap, len, a) &&
             text_append_str(buf, cap, len, " bytes over cap ") &&
             text_append_u64(buf, cap, len, b) &&
             text_append_str(buf, cap, len,
                 "; refused whole (fail closed)");
        break;
    }
    return ok && text_append_str(buf, cap, len, "\n");
}

/* seat-clipboard render_state(), byte for byte. Payload
 * bytes never rendered, only lengths; established=false. */
static int clip_render_state(char *buf, size_t cap, size_t *len)
{
    size_t i;
    int ok;
    if (clip.armed)
        ok = text_append_str(buf, cap, len,
                 "clipboard owner session=") &&
             text_append_u32(buf, cap, len, clip.session) &&
             text_append_str(buf, cap, len, " user=") &&
             text_append(buf, cap, len, clip.user,
                         clip.user_len) &&
             text_append_str(buf, cap, len, "\n");
    else
        ok = text_append_str(buf, cap, len,
                 "clipboard owner none (not armed)\n");
    ok = ok && text_append_str(buf, cap, len,
             "clipboard generation=") &&
         text_append_u64(buf, cap, len, clip.generation) &&
         text_append_str(buf, cap, len, " formats=");
    if (ok && clip.format_count == 0)
        ok = text_append_str(buf, cap, len, "none");
    for (i = 0; ok && i < clip.format_count; i++)
        ok = (i == 0 ||
              text_append_str(buf, cap, len, ",")) &&
             text_append_str(buf, cap, len,
                             clip_tokens[clip.formats[i]]);
    ok = ok && text_append_str(buf, cap, len, "\n");
    for (i = 0; ok && i < clip.rendered_count; i++)
        ok = text_append_str(buf, cap, len,
                 "clipboard rendered format=") &&
             text_append_str(buf, cap, len,
                 clip_tokens[clip.rendered[i].format]) &&
             text_append_str(buf, cap, len, " generation=") &&
             text_append_u64(buf, cap, len,
                             clip.rendered[i].generation) &&
             text_append_str(buf, cap, len, " bytes=") &&
             text_append_u64(buf, cap, len,
                             (uint64_t)clip.rendered[i].len) &&
             text_append_str(buf, cap, len, "\n");
    if (ok && clip.stream_active)
        ok = text_append_str(buf, cap, len,
                 "clipboard stream ticket=") &&
             text_append_u64(buf, cap, len, clip.stream_ticket) &&
             text_append_str(buf, cap, len, " index=") &&
             text_append_u64(buf, cap, len, clip.stream_index) &&
             text_append_str(buf, cap, len, " generation=") &&
             text_append_u64(buf, cap, len,
                             clip.stream_generation) &&
             text_append_str(buf, cap, len, " received=") &&
             text_append_u64(buf, cap, len, clip.stream_received) &&
             text_append_str(buf, cap, len, " total=") &&
             text_append_u64(buf, cap, len, clip.stream_total) &&
             text_append_str(buf, cap, len, "\n");
    for (i = 0; ok && i < clip.streamed_count; i++) {
        static const char hexd[] = "0123456789abcdef";
        char hash[17];
        int h;
        for (h = 0; h < 16; h++)
            hash[h] = hexd[(clip.streamed[i].hash >>
                             (60 - 4 * h)) & 0xf];
        hash[16] = '\0';
        ok = text_append_str(buf, cap, len,
                 "clipboard streamed index=") &&
             text_append_u64(buf, cap, len,
                             clip.streamed[i].index) &&
             text_append_str(buf, cap, len, " generation=") &&
             text_append_u64(buf, cap, len,
                             clip.streamed[i].generation) &&
             text_append_str(buf, cap, len, " bytes=") &&
             text_append_u64(buf, cap, len,
                             clip.streamed[i].total) &&
             text_append_str(buf, cap, len, " hash=") &&
             text_append_str(buf, cap, len, hash) &&
             text_append_str(buf, cap, len, "\n");
    }
    if (ok && clip.host_stream_active)
        ok = text_append_str(buf, cap, len,
                 "clipboard host-stream ticket=") &&
             text_append_u64(buf, cap, len,
                             clip.host_stream_ticket) &&
             text_append_str(buf, cap, len, " index=") &&
             text_append_u64(buf, cap, len,
                             clip.host_stream_index) &&
             text_append_str(buf, cap, len, " generation=") &&
             text_append_u64(buf, cap, len,
                             clip.host_stream_generation) &&
             text_append_str(buf, cap, len, " received=") &&
             text_append_u64(buf, cap, len,
                             clip.host_stream_received) &&
             text_append_str(buf, cap, len, " drained=") &&
             text_append_u64(buf, cap, len,
                             clip.host_stream_drained) &&
             text_append_str(buf, cap, len, " queued=") &&
             text_append_u64(buf, cap, len,
                             (uint64_t)clip.host_queue_count) &&
             text_append_str(buf, cap, len, " total=") &&
             text_append_u64(buf, cap, len,
                             clip.host_stream_total) &&
             text_append_str(buf, cap, len, " finished=") &&
             text_append_u64(buf, cap, len,
                             (uint64_t)clip.host_stream_finished) &&
             text_append_str(buf, cap, len, "\n");
    for (i = 0; ok && i < clip.host_streamed_count; i++) {
        static const char hexd[] = "0123456789abcdef";
        char hash[17];
        int h;
        for (h = 0; h < 16; h++)
            hash[h] = hexd[(clip.host_streamed[i].hash >>
                             (60 - 4 * h)) & 0xf];
        hash[16] = '\0';
        ok = text_append_str(buf, cap, len,
                 "clipboard host-streamed index=") &&
             text_append_u64(buf, cap, len,
                             clip.host_streamed[i].index) &&
             text_append_str(buf, cap, len, " generation=") &&
             text_append_u64(buf, cap, len,
                             clip.host_streamed[i].generation) &&
             text_append_str(buf, cap, len, " bytes=") &&
             text_append_u64(buf, cap, len,
                             clip.host_streamed[i].total) &&
             text_append_str(buf, cap, len, " hash=") &&
             text_append_str(buf, cap, len, hash) &&
             text_append_str(buf, cap, len, "\n");
    }
    return ok && text_append_str(buf, cap, len,
        "clipboard established=false (membrane records only; "
        "no real Wayland/X11/Windows clipboard touched, no "
        "guest agent, no PC/VM)\n");
}

/* check_binding: refusal kind, or -1 when the named
 * session+user is the armed owner. Changes nothing. */
static int clip_binding_refusal(uint32_t session,
                                const uint8_t *user, size_t ulen,
                                uint64_t *ra, uint64_t *rb)
{
    int uc;
    if (session == 0) {
        *ra = 0;
        return CLIP_R_BAD_SESSION;
    }
    uc = clip_check_user(user, ulen);
    if (uc == 1)
        return CLIP_R_MISSING_USER;
    if (uc == 2)
        return CLIP_R_BAD_USER;
    if (!clip.armed)
        return CLIP_R_NOT_ARMED;
    if (clip.session != session) {
        *ra = clip.session;
        *rb = session;
        return CLIP_R_WRONG_SESSION;
    }
    if (clip.user_len != ulen ||
        memcmp(clip.user, user, ulen) != 0)
        return CLIP_R_WRONG_USER;
    return -1;
}


/* Canonical CF_HDROP seat payload (mirror seat-clipboard
 * parse_file_list): UTF-8, 1..256 absolute paths (POSIX
 * not //, drive, UNC server+share), each LF-terminated
 * incl. last, no CR/empty/control/dot component, each
 * path <= 4096 bytes. 1 ok, 0 refuse whole. */
static int clip_file_list_ok(const uint8_t *p, size_t len)
{
    size_t pos = 0, count = 0;
    if (len == 0 || p[len - 1] != '\n' || !valid_utf8(p, len))
        return 0;
    while (pos < len) {
        size_t start = pos, i, comp;
        int win = 0;
        while (pos < len && p[pos] != '\n')
            pos++;
        if (pos >= len || pos == start || pos - start > 4096)
            return 0;
        if (++count > 256)
            return 0;
        for (i = start; i < pos; i++)
            if (p[i] < 0x20 || p[i] == 0x7f ||
                (p[i] == 0xc2 && i + 1 < pos &&
                 p[i + 1] >= 0x80 && p[i + 1] <= 0x9f))
                return 0; /* incl. UTF-8 C1 controls, as Rust */
        if (p[start] == '/') {
            if (pos - start > 1 && p[start + 1] == '/')
                return 0;
            comp = start;
        } else if (pos - start >= 3 &&
                   ((p[start] >= 'A' && p[start] <= 'Z') ||
                    (p[start] >= 'a' && p[start] <= 'z')) &&
                   p[start + 1] == ':' &&
                   (p[start + 2] == '\\' || p[start + 2] == '/')) {
            win = 1;
            comp = start + 2;
        } else if (pos - start >= 2 && p[start] == '\\' &&
                   p[start + 1] == '\\') {
            size_t a = start + 2, b;
            win = 1;
            while (a < pos && p[a] != '\\' && p[a] != '/') a++;
            if (a == start + 2 || a >= pos)
                return 0;
            b = a + 1;
            a = b;
            while (a < pos && p[a] != '\\' && p[a] != '/') a++;
            if (a == b)
                return 0;
            comp = start;
        } else {
            return 0;
        }
        i = comp;
        for (;;) {
            size_t j = i;
            while (j < pos && p[j] != '/' &&
                   (!win || p[j] != '\\'))
                j++;
            if ((j - i == 1 && p[i] == '.') ||
                (j - i == 2 && p[i] == '.' && p[i + 1] == '.'))
                return 0;
            if (j >= pos)
                break;
            i = j + 1;
        }
        pos++; /* consume LF */
    }
    return count > 0;
}

/* FileGroupDescriptorW validation (mirror seat-clipboard
 * parse_file_group_descriptor): exact block, 1..64
 * FILEDESCRIPTORW (592 bytes), sanitized relative names
 * (no traversal/reserved/Win32-invalid/trailing dot or
 * space/lone surrogate), duplicates + ASCII-case
 * collisions + file-as-parent refused, directory entries
 * refused, FD_FILESIZE sizes within per-file (64 MiB) and
 * per-generation (128 MiB) caps. 1 ok, 0 refuse whole. */
static uint32_t clip_u32le_at(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static uint16_t clip_name_unit(const uint8_t *d, size_t i)
{
    return (uint16_t)(d[72 + i * 2] |
                      ((uint16_t)d[73 + i * 2] << 8));
}
static size_t clip_name_len(const uint8_t *d)
{
    size_t i;
    for (i = 0; i < 260; i++)
        if (clip_name_unit(d, i) == 0)
            return i;
    return 260; /* unterminated */
}
static uint16_t clip_fold_unit(uint16_t u)
{
    return (u >= 'A' && u <= 'Z') ? (uint16_t)(u + 32) : u;
}
static int clip_virtual_name_ok(const uint8_t *d, size_t n)
{
    size_t start = 0, i;
    if (n == 0 || n > 259)
        return 0;
    for (i = 0; i <= n; i++) {
        if (i == n || clip_name_unit(d, i) == '\\') {
            size_t len = i - start, j, stem = len;
            uint16_t last;
            if (len == 0)
                return 0;
            if (len == 1 && clip_name_unit(d, start) == '.')
                return 0;
            if (len == 2 && clip_name_unit(d, start) == '.' &&
                clip_name_unit(d, start + 1) == '.')
                return 0;
            last = clip_name_unit(d, i - 1);
            if (last == '.' || last == ' ')
                return 0;
            for (j = start; j < i; j++) {
                uint16_t u = clip_name_unit(d, j);
                if (u < 0x20 || (u >= 0x7f && u <= 0x9f) ||
                    u == '<' || u == '>' || u == ':' ||
                    u == '"' || u == '|' || u == '?' ||
                    u == '*' || u == '/')
                    return 0;
                if (u == '.' && stem == len)
                    stem = j - start;
                /* Lone surrogate refused; pair consumed. */
                if (u >= 0xd800 && u <= 0xdbff) {
                    uint16_t v;
                    if (j + 1 >= i)
                        return 0;
                    v = clip_name_unit(d, j + 1);
                    if (v < 0xdc00 || v > 0xdfff)
                        return 0;
                    j++;
                } else if (u >= 0xdc00 && u <= 0xdfff)
                    return 0;
            }
            /* Reserved device stem, ASCII-folded. */
            {
                char folded[8];
                size_t k;
                if (stem >= 3 && stem <= 4) {
                    for (k = 0; k < stem; k++) {
                        uint16_t u = clip_fold_unit(
                            clip_name_unit(d, start + k));
                        folded[k] = u < 0x80 ? (char)u : '?';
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
                        return 0;
                }
            }
            start = i + 1;
        }
    }
    return 1;
}
static int clip_descriptor_ok(const uint8_t *p, size_t len)
{
    uint32_t count, i, j;
    uint64_t declared = 0;
    if (len < 4)
        return 0;
    count = clip_u32le_at(p);
    if (count == 0 || count > 64 ||
        len != 4 + (size_t)count * 592)
        return 0;
    for (i = 0; i < count; i++) {
        const uint8_t *d = p + 4 + (size_t)i * 592;
        uint32_t flags = clip_u32le_at(d);
        size_t n = clip_name_len(d);
        if ((flags & 0x04) &&
            (clip_u32le_at(d + 36) & 0x10))
            return 0; /* directory entry */
        if (flags & 0x40) {
            uint64_t v = ((uint64_t)clip_u32le_at(d + 64) << 32) |
                         clip_u32le_at(d + 68);
            if (v > 64u * 1024 * 1024)
                return 0;
            declared += v;
            if (declared > 128u * 1024 * 1024)
                return 0;
        }
        if (!clip_virtual_name_ok(d, n))
            return 0;
        for (j = 0; j < i; j++) {
            const uint8_t *e = p + 4 + (size_t)j * 592;
            size_t m = clip_name_len(e), k, min = n < m ? n : m;
            int same = 1;
            for (k = 0; k < min; k++)
                if (clip_fold_unit(clip_name_unit(d, k)) !=
                    clip_fold_unit(clip_name_unit(e, k)))
                    same = 0;
            if (same && n == m)
                return 0; /* duplicate / case collide */
            if (same && n > m && clip_name_unit(d, m) == '\\')
                return 0; /* file as parent */
            if (same && m > n && clip_name_unit(e, n) == '\\')
                return 0;
        }
    }
    return 1;
}
/* Descriptor entry size for stream-begin: 1 with
 * has_size/size_out, 0 index out of range. Caller has
 * already validated the block with clip_descriptor_ok. */
static int clip_descriptor_entry(const uint8_t *p, size_t len,
                                 uint32_t index,
                                 int *has_size, uint64_t *size_out)
{
    const uint8_t *d;
    if (len < 4 || index >= clip_u32le_at(p))
        return 0;
    d = p + 4 + (size_t)index * 592;
    *has_size = (clip_u32le_at(d) & 0x40) != 0;
    *size_out = ((uint64_t)clip_u32le_at(d + 64) << 32) |
                clip_u32le_at(d + 68);
    return 1;
}
static uint64_t clip_stream_hash(uint64_t hash,
                                 const uint8_t *p, size_t len)
{
    size_t i;
    for (i = 0; i < len; i++) {
        hash ^= p[i];
        hash *= 0x00000100000001b3ull;
    }
    return hash;
}

static void clip_host_stream_discard(void)
{
    clip.host_stream_active = 0;
    clip.host_queue_head = 0;
    clip.host_queue_count = 0;
    clip.host_queue_front_off = 0;
    memset(clip.host_queue, 0, sizeof(clip.host_queue));
    memset(clip.host_queue_len, 0, sizeof(clip.host_queue_len));
}

/* Guest pull from the host queue (mirror Rust
 * host_stream_pull): 0 ok (*len_out bytes, *eof_out
 * only after finish + exact drain, completion
 * recorded), 1 would-block (empty, unfinished; exact
 * refusal, never fake EOF), -1 refused (wrong
 * index/offset aborts whole and discards queue).
 * clip_stream_reason carries the exact Rust reason. */
static int clip_host_stream_pull_locked(
    uint32_t index, uint64_t offset, uint64_t max,
    uint8_t *out, size_t *len_out, int *eof_out)
{
    *len_out = 0;
    *eof_out = 0;
    if (max == 0 || max > 16 * 1024) {
        clip_stream_reason =
            "pull size outside 1..=stream chunk cap";
        return -1;
    }
    if (!clip.host_stream_active) {
        clip_stream_reason =
            "no host virtual-file stream active to pull";
        return -1;
    }
    if (index != clip.host_stream_index ||
        offset != clip.host_stream_drained) {
        clip_host_stream_discard();
        clip_stream_reason =
            "pull index or offset mismatch, stream aborted";
        return -1;
    }
    if (clip.host_queue_count > 0) {
        size_t slot = clip.host_queue_head;
        size_t avail = clip.host_queue_len[slot] -
                       clip.host_queue_front_off;
        size_t n = avail < (size_t)max ? avail : (size_t)max;
        memcpy(out, clip.host_queue[slot] +
               clip.host_queue_front_off, n);
        clip.host_queue_front_off += n;
        if (clip.host_queue_front_off >=
            clip.host_queue_len[slot]) {
            memset(clip.host_queue[slot], 0,
                   sizeof(clip.host_queue[slot]));
            clip.host_queue_len[slot] = 0;
            clip.host_queue_head =
                (clip.host_queue_head + 1) % 8;
            clip.host_queue_count--;
            clip.host_queue_front_off = 0;
        }
        clip.host_stream_drained += n;
        *len_out = n;
        return 0;
    }
    if (clip.host_stream_finished &&
        clip.host_stream_drained == clip.host_stream_total) {
        size_t i = clip.host_streamed_count;
        if (i < 64) {
            clip.host_streamed[i].index =
                clip.host_stream_index;
            clip.host_streamed[i].generation =
                clip.host_stream_generation;
            clip.host_streamed[i].total =
                clip.host_stream_total;
            clip.host_streamed[i].hash =
                clip.host_stream_hash;
            clip.host_streamed_count++;
        }
        clip_host_stream_discard();
        *eof_out = 1;
        return 0;
    }
    clip_stream_reason =
        "host stream chunk not yet supplied, pull would block";
    return 1;
}

static int32_t handle_clipboard(const uint8_t *payload,
                                size_t payload_len,
                                uint8_t *out, size_t out_cap,
                                size_t *out_len)
{
    static const char *keys[12] = { "verb", "session", "user",
        "formats", "format", "generation", "ticket", "data-hex",
        "index", "total", "seq", "offset" };
    static const char *verbs[15] = { "arm", "advertise", "clear",
        "request", "supply", "host-supply", "stream-begin",
        "stream-chunk", "stream-finish", "stream-abort",
        "host-stream-begin", "host-stream-chunk",
        "host-stream-finish", "host-stream-abort",
        "host-stream-pull" };
    /* Exact key mask per verb, host decode_wire_request. */
    static const int want[15] = { 0x07, 0x0f, 0x07, 0x37, 0xc7,
        0xb7, 0x327, 0xcc7, 0x247, 0x47,
        0x327, 0xcc7, 0x247, 0x47, 0xb27 };
    static char buf[2 * SEAT_MAX_FRAME + 4096];
    static uint8_t decoded[SEAT_MAX_FRAME / 2];
    const uint8_t *val[12];
    size_t vlen[12], off = 0, tlen, blen = 0, dlen = 0;
    const uint8_t *text;
    int seen = 0, verb = -1, accepted = 0, ok = 1, have_refusal = 0;
    int rfmt = -1, bind;
    uint32_t session = 0, index = 0;
    uint64_t generation = 0, ticket = 0, ra = 0, rb = 0;
    uint64_t total = 0, seq = 0, offset = 0;
    enum clip_refusal refusal = CLIP_R_NOT_ARMED;

    /* Wire decode, host order: malformed = INVALID, empty
     * reply, un-echoed, no state touched. */
    if (payload_len < 5 || payload_len > SEAT_CLIPBOARD_MAX ||
        get_u32le(payload) != SEAT_CLIPBOARD_VERSION)
        return STATUS_INVALID_PARAMETER;
    text = payload + 4;
    tlen = payload_len - 4;
    if (!valid_utf8(text, tlen))
        return STATUS_INVALID_PARAMETER;
    while (off < tlen) {
        size_t ll, next = next_line(text, tlen, off, &ll), eq, ki;
        const uint8_t *line = text + off;
        for (eq = 0; eq < ll && line[eq] != '='; eq++) ;
        if (eq >= ll)
            return STATUS_INVALID_PARAMETER;
        /* Plaintext on the wire: refused, value never stored
         * or echoed (empty reply). */
        if (bytes_ci_eq(line, eq, "password") ||
            bytes_ci_eq(line, eq, "defaultpassword"))
            return STATUS_INVALID_PARAMETER;
        for (ki = 0; ki < 12; ki++)
            if (bytes_eq(line, eq, keys[ki])) break;
        if (ki == 12 || (seen & (1 << ki)))
            return STATUS_INVALID_PARAMETER;
        seen |= 1 << ki;
        val[ki] = line + eq + 1;
        vlen[ki] = ll - eq - 1;
        if (next == off) break;
        off = next;
    }
    if (!(seen & 1))
        return STATUS_INVALID_PARAMETER;
    for (verb = 0; verb < 15; verb++)
        if (bytes_eq(val[0], vlen[0], verbs[verb]))
            break;
    if (verb == 15 || seen != want[verb])
        return STATUS_INVALID_PARAMETER;
    if (!parse_u32_wire(val[1], vlen[1], &session))
        return STATUS_INVALID_PARAMETER;
    if ((seen & 0x20) &&
        !parse_u64_wire(val[5], vlen[5], &generation))
        return STATUS_INVALID_PARAMETER;
    if ((seen & 0x40) && !parse_u64_wire(val[6], vlen[6], &ticket))
        return STATUS_INVALID_PARAMETER;
    if ((seen & 0x100) && !parse_u32_wire(val[8], vlen[8], &index))
        return STATUS_INVALID_PARAMETER;
    if ((seen & 0x200) && !parse_u64_wire(val[9], vlen[9], &total))
        return STATUS_INVALID_PARAMETER;
    if ((seen & 0x400) && !parse_u64_wire(val[10], vlen[10], &seq))
        return STATUS_INVALID_PARAMETER;
    if ((seen & 0x800) && !parse_u64_wire(val[11], vlen[11], &offset))
        return STATUS_INVALID_PARAMETER;
    if (verb == 4 || verb == 5 || verb == 7 || verb == 11) {
        /* Supply hex decodes before the binding check, host
         * order: bad hex = INVALID, ticket not consumed. */
        size_t i;
        if (vlen[7] % 2 != 0 ||
            vlen[7] / 2 > SEAT_CLIPBOARD_MAX_RENDER ||
            vlen[7] / 2 > sizeof(decoded))
            return STATUS_INVALID_PARAMETER;
        for (i = 0; i < vlen[7]; i += 2) {
            int hi, lo, j;
            int nib[2];
            for (j = 0; j < 2; j++) {
                uint8_t c = val[7][i + j];
                if (c >= '0' && c <= '9') nib[j] = c - '0';
                else if (c >= 'a' && c <= 'f') nib[j] = c - 'a' + 10;
                else if (c >= 'A' && c <= 'F') nib[j] = c - 'A' + 10;
                else return STATUS_INVALID_PARAMETER;
            }
            hi = nib[0]; lo = nib[1];
            decoded[dlen++] = (uint8_t)((hi << 4) | lo);
        }
    }

    /* Semantic half: snapshot first so a reply that cannot
     * fit rolls the whole call back, state untouched. */
    clip_snapshot = clip;
    buf[0] = '\0';
    switch (verb) {
    case 0: { /* arm: first wins, same owner idempotent */
        int uc = clip_check_user(val[2], vlen[2]);
        if (session == 0) {
            refusal = CLIP_R_BAD_SESSION; ra = 0;
            have_refusal = 1;
        } else if (uc == 1) {
            refusal = CLIP_R_MISSING_USER; have_refusal = 1;
        } else if (uc == 2) {
            refusal = CLIP_R_BAD_USER; have_refusal = 1;
        } else if (!clip.armed ||
                   (clip.session == session &&
                    clip.user_len == vlen[2] &&
                    memcmp(clip.user, val[2], vlen[2]) == 0)) {
            clip.armed = 1;
            clip.session = session;
            memcpy(clip.user, val[2], vlen[2]);
            clip.user[vlen[2]] = '\0';
            clip.user_len = vlen[2];
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=arm session=") &&
                 text_append_u32(buf, sizeof(buf), &blen,
                                 session) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " user=") &&
                 text_append(buf, sizeof(buf), &blen,
                             (const char *)val[2], vlen[2]) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        } else {
            refusal = CLIP_R_OWNER_ARMED;
            ra = clip.session;
            have_refusal = 1;
        }
        break;
    }
    case 1: { /* advertise: tokens judged before binding */
        int fmts[SEAT_CLIPBOARD_MAX_FORMATS];
        size_t count = 0, a = 0, i, j;
        int unknown = 0, dup = -1;
        for (;;) {
            size_t b = a;
            int idx;
            while (b < vlen[3] && val[3][b] != ',') b++;
            idx = clip_format_from_token(val[3] + a, b - a);
            if (idx < 0)
                unknown = 1;
            else if (count < SEAT_CLIPBOARD_MAX_FORMATS)
                fmts[count] = idx;
            count++;
            if (b >= vlen[3]) break;
            a = b + 1;
        }
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (unknown) {
            refusal = CLIP_R_UNKNOWN_FORMAT; have_refusal = 1;
        } else if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (count == 0) {
            refusal = CLIP_R_EMPTY_ADVERTISEMENT;
            have_refusal = 1;
        } else if (count > SEAT_CLIPBOARD_MAX_FORMATS) {
            refusal = CLIP_R_TOO_MANY_FORMATS;
            ra = count; rb = SEAT_CLIPBOARD_MAX_FORMATS;
            have_refusal = 1;
        } else {
            for (i = 0; i < count && dup < 0; i++)
                for (j = 0; j < i; j++)
                    if (fmts[j] == fmts[i])
                        dup = fmts[i];
            if (dup >= 0) {
                refusal = CLIP_R_DUPLICATE_FORMAT;
                rfmt = dup; have_refusal = 1;
            } else {
                for (i = 0; i < count; i++)
                    clip.formats[i] = fmts[i];
                clip.format_count = count;
                clip.generation++;
                clip.pending = 0;
                clip.stream_active = 0;
                clip.streamed_count = 0;
                clip.descriptor_host_origin = 0;
                clip_host_stream_discard();
                clip.host_streamed_count = 0;
                clip.rendered_count = 0;
                accepted = 1;
                ok = text_append_str(buf, sizeof(buf), &blen,
                         "clipboard verb=advertise generation=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     clip.generation) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     "\n");
            }
        }
        break;
    }
    case 2: /* clear */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else {
            clip.format_count = 0;
            clip.generation++;
            clip.pending = 0;
            clip.stream_active = 0;
            clip.streamed_count = 0;
            clip.descriptor_host_origin = 0;
            clip_host_stream_discard();
            clip.host_streamed_count = 0;
            clip.rendered_count = 0;
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=clear generation=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.generation) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    case 3: { /* request: format judged before binding */
        int idx = clip_format_from_token(val[4], vlen[4]);
        size_t i;
        int advertised = 0;
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (idx < 0) {
            refusal = CLIP_R_UNKNOWN_FORMAT; have_refusal = 1;
        } else if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (clip.format_count == 0) {
            refusal = CLIP_R_NOTHING_ADVERTISED;
            have_refusal = 1;
        } else if (generation != clip.generation) {
            refusal = CLIP_R_STALE_GENERATION;
            ra = clip.generation; rb = generation;
            have_refusal = 1;
        } else {
            for (i = 0; i < clip.format_count; i++)
                if (clip.formats[i] == idx)
                    advertised = 1;
            if (!advertised) {
                refusal = CLIP_R_FORMAT_NOT_ADVERTISED;
                rfmt = idx; have_refusal = 1;
            } else if (idx == 5) {
                refusal = CLIP_R_STREAM_REFUSED;
                clip_stream_reason =
                    "FileContents is per-index: record the "
                    "descriptor, then stream-begin";
                have_refusal = 1;
            } else if (clip.pending || clip.stream_active ||
                   clip.host_stream_active) {
                refusal = CLIP_R_RENDER_PENDING;
                have_refusal = 1;
            } else {
                clip.next_ticket++;
                clip.pending = 1;
                clip.pending_ticket = clip.next_ticket;
                clip.pending_generation = clip.generation;
                clip.pending_format = idx;
                accepted = 1;
                ok = text_append_str(buf, sizeof(buf), &blen,
                         "clipboard verb=request ticket=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     clip.pending_ticket) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " format=") &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     clip_tokens[idx]) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " generation=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     clip.generation) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     "\n");
            }
        }
        break;
    }
    case 5: { /* host-supply: host-origin bytes, no ticket;
                 format judged before binding, host order.
                 Recorded for the listener host->guest
                 write; refusals change nothing. */
        int idx = clip_format_from_token(val[4], vlen[4]);
        size_t i;
        int advertised = 0;
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (idx < 0) {
            refusal = CLIP_R_UNKNOWN_FORMAT; have_refusal = 1;
        } else if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (clip.format_count == 0) {
            refusal = CLIP_R_NOTHING_ADVERTISED;
            have_refusal = 1;
        } else if (generation != clip.generation) {
            refusal = CLIP_R_STALE_GENERATION;
            ra = clip.generation; rb = generation;
            have_refusal = 1;
        } else {
            for (i = 0; i < clip.format_count; i++)
                if (clip.formats[i] == idx)
                    advertised = 1;
            if (!advertised) {
                refusal = CLIP_R_FORMAT_NOT_ADVERTISED;
                rfmt = idx; have_refusal = 1;
            } else if (idx == 5) {
                refusal = CLIP_R_STREAM_REFUSED;
                clip_stream_reason =
                    "FileContents is per-index: record the "
                    "descriptor, then stream-begin";
                have_refusal = 1;
            } else if (clip.pending || clip.stream_active ||
                   clip.host_stream_active) {
                refusal = CLIP_R_RENDER_PENDING;
                have_refusal = 1;
            } else if (dlen == 0) {
                refusal = CLIP_R_EMPTY_PAYLOAD;
                have_refusal = 1;
            } else if (dlen > SEAT_CLIPBOARD_MAX_RENDER) {
                refusal = CLIP_R_OVERSIZE_PAYLOAD;
                ra = dlen; rb = SEAT_CLIPBOARD_MAX_RENDER;
                have_refusal = 1;
            } else if (idx == 3 &&
                       !clip_file_list_ok(decoded, dlen)) {
                refusal = CLIP_R_BAD_FILE_LIST;
                have_refusal = 1;
            } else if (idx == 6 &&
                       !clip_descriptor_ok(decoded, dlen)) {
                refusal = CLIP_R_BAD_DESCRIPTOR;
                have_refusal = 1;
            } else {
                for (i = 0; i < clip.rendered_count; i++)
                    if (clip.rendered[i].format == idx &&
                        clip.rendered[i].generation ==
                            clip.generation) {
                        memmove(&clip.rendered[i],
                                &clip.rendered[i + 1],
                                (clip.rendered_count - i - 1) *
                                    sizeof(clip.rendered[0]));
                        clip.rendered_count--;
                        break;
                    }
                clip.rendered[clip.rendered_count].format = idx;
                clip.rendered[clip.rendered_count].generation =
                    clip.generation;
                clip.rendered[clip.rendered_count].len = dlen;
                clip.rendered_count++;
                if (idx == 6) {
                    clip.descriptor_host_origin = 1;
                    clip.host_streamed_count = 0;
                }
                memcpy(clip.payloads[idx], decoded, dlen);
                accepted = 1;
                ok = text_append_str(buf, sizeof(buf), &blen,
                         "clipboard verb=host-supply format=") &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     clip_tokens[idx]) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " generation=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     clip.generation) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " bytes=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     (uint64_t)dlen) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     "\n");
            }
        }
        break;
    }
    case 6: { /* stream-begin: per-index FileContents,
               * descriptor recorded at paste time first */
        size_t i;
        int has_desc_fmt = 0, has_contents_fmt = 0;
        int desc_recorded = 0, has_size = 0;
        size_t desc_len = 0;
        uint64_t desc_size = 0, done_total = 0;
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        for (i = 0; i < clip.format_count; i++) {
            if (clip.formats[i] == 6) has_desc_fmt = 1;
            if (clip.formats[i] == 5) has_contents_fmt = 1;
        }
        for (i = 0; i < clip.rendered_count; i++)
            if (clip.rendered[i].format == 6 &&
                clip.rendered[i].generation == clip.generation) {
                desc_recorded = 1;
                desc_len = clip.rendered[i].len;
            }
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (clip.format_count == 0) {
            refusal = CLIP_R_NOTHING_ADVERTISED;
            have_refusal = 1;
        } else if (generation != clip.generation) {
            refusal = CLIP_R_STALE_GENERATION;
            ra = clip.generation; rb = generation;
            have_refusal = 1;
        } else if (!has_desc_fmt || !has_contents_fmt) {
            refusal = CLIP_R_FORMAT_NOT_ADVERTISED;
            rfmt = has_desc_fmt ? 5 : 6; have_refusal = 1;
        } else if (clip.pending || clip.stream_active ||
                   clip.host_stream_active) {
            refusal = CLIP_R_RENDER_PENDING;
            have_refusal = 1;
        } else if (!desc_recorded) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "no FileGroupDescriptorW recorded at this "
                "generation";
            have_refusal = 1;
        } else if (!clip_descriptor_entry(
                       clip.payloads[6], desc_len,
                       index, &has_size, &desc_size)) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "virtual-file index out of range for the "
                "recorded descriptor";
            have_refusal = 1;
        } else if (total > 64ull * 1024 * 1024) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "declared total over the per-file "
                "virtual-file cap";
            have_refusal = 1;
        } else if (has_size && desc_size != total) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "declared total does not match the "
                "descriptor size";
            have_refusal = 1;
        } else {
            for (i = 0; i < clip.streamed_count; i++)
                if (clip.streamed[i].index != index)
                    done_total += clip.streamed[i].total;
            if (done_total + total > 128ull * 1024 * 1024) {
                refusal = CLIP_R_STREAM_REFUSED;
                clip_stream_reason =
                    "declared total over the per-generation "
                    "virtual-file cap";
                have_refusal = 1;
            } else {
                clip.next_ticket++;
                clip.stream_active = 1;
                clip.stream_ticket = clip.next_ticket;
                clip.stream_generation = clip.generation;
                clip.stream_index = index;
                clip.stream_total = total;
                clip.stream_received = 0;
                clip.stream_next_seq = 0;
                clip.stream_hash = 0xcbf29ce484222325ull;
                accepted = 1;
                ok = text_append_str(buf, sizeof(buf), &blen,
                         "clipboard verb=stream-begin ticket=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     clip.stream_ticket) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " index=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     index) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " generation=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     clip.generation) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " total=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     total) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     "\n");
            }
        }
        break;
    }
    case 7: { /* stream-chunk: bounded, strict seq/offset;
               * mismatch naming the active ticket aborts */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.stream_active ||
                   clip.stream_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else if (seq != clip.stream_next_seq ||
                   offset != clip.stream_received ||
                   dlen == 0 || dlen > 16 * 1024 ||
                   clip.stream_received + dlen >
                       clip.stream_total) {
            clip_stream_reason =
                seq != clip.stream_next_seq
                    ? "chunk sequence mismatch, stream aborted"
                : offset != clip.stream_received
                    ? "chunk offset mismatch, stream aborted"
                : dlen == 0
                    ? "empty chunk, stream aborted"
                : dlen > 16 * 1024
                    ? "chunk over the stream chunk cap, "
                      "stream aborted"
                    : "chunk over the declared total, "
                      "stream aborted";
            clip.stream_active = 0;
            refusal = CLIP_R_STREAM_REFUSED;
            have_refusal = 1;
        } else {
            clip.stream_hash = clip_stream_hash(
                clip.stream_hash, decoded, dlen);
            clip.stream_received += dlen;
            clip.stream_next_seq++;
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=stream-chunk ticket=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 ticket) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " index=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.stream_index) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " seq=") &&
                 text_append_u64(buf, sizeof(buf), &blen, seq) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " offset=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 offset) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " bytes=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 (uint64_t)dlen) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " received=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.stream_received) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 8: { /* stream-finish: exact total or abort whole */
        size_t i;
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.stream_active ||
                   clip.stream_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else if (total != clip.stream_total ||
                   clip.stream_received != total) {
            clip.stream_active = 0;
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "finish total mismatch or truncated stream, "
                "stream aborted";
            have_refusal = 1;
        } else {
            static const char hexd[] = "0123456789abcdef";
            char hash[17];
            int h;
            uint32_t idx = clip.stream_index;
            uint64_t gen = clip.stream_generation;
            uint64_t hashv = clip.stream_hash;
            clip.stream_active = 0;
            for (i = 0; i < clip.streamed_count; i++)
                if (clip.streamed[i].index == idx) {
                    memmove(&clip.streamed[i],
                            &clip.streamed[i + 1],
                            (clip.streamed_count - i - 1) *
                                sizeof(clip.streamed[0]));
                    clip.streamed_count--;
                    break;
                }
            clip.streamed[clip.streamed_count].index = idx;
            clip.streamed[clip.streamed_count].generation = gen;
            clip.streamed[clip.streamed_count].total = total;
            clip.streamed[clip.streamed_count].hash = hashv;
            clip.streamed_count++;
            for (h = 0; h < 16; h++)
                hash[h] = hexd[(hashv >> (60 - 4 * h)) & 0xf];
            hash[16] = '\0';
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=stream-finish index=") &&
                 text_append_u64(buf, sizeof(buf), &blen, idx) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " generation=") &&
                 text_append_u64(buf, sizeof(buf), &blen, gen) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " bytes=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 total) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " hash=") &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 hash) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 9: { /* stream-abort */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.stream_active ||
                   clip.stream_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else {
            uint32_t idx = clip.stream_index;
            uint64_t gen = clip.stream_generation;
            clip.stream_active = 0;
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=stream-abort ticket=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 ticket) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " index=") &&
                 text_append_u64(buf, sizeof(buf), &blen, idx) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " generation=") &&
                 text_append_u64(buf, sizeof(buf), &blen, gen) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 10: { /* host-stream-begin: host-supplied
                * descriptor, declared size exact */
        size_t i;
        int has_desc_fmt = 0, has_contents_fmt = 0;
        int desc_recorded = 0, has_size = 0;
        size_t desc_len = 0;
        uint64_t desc_size = 0, done_total = 0;
        int already = 0;
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        for (i = 0; i < clip.format_count; i++) {
            if (clip.formats[i] == 6) has_desc_fmt = 1;
            if (clip.formats[i] == 5) has_contents_fmt = 1;
        }
        for (i = 0; i < clip.rendered_count; i++)
            if (clip.rendered[i].format == 6 &&
                clip.rendered[i].generation == clip.generation) {
                desc_recorded = 1;
                desc_len = clip.rendered[i].len;
            }
        for (i = 0; i < clip.host_streamed_count; i++) {
            done_total += clip.host_streamed[i].total;
            if (clip.host_streamed[i].index == index)
                already = 1;
        }
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (clip.format_count == 0) {
            refusal = CLIP_R_NOTHING_ADVERTISED;
            have_refusal = 1;
        } else if (generation != clip.generation) {
            refusal = CLIP_R_STALE_GENERATION;
            ra = clip.generation; rb = generation;
            have_refusal = 1;
        } else if (!has_desc_fmt || !has_contents_fmt) {
            refusal = CLIP_R_FORMAT_NOT_ADVERTISED;
            rfmt = has_desc_fmt ? 5 : 6; have_refusal = 1;
        } else if (clip.pending || clip.stream_active ||
                   clip.host_stream_active) {
            refusal = CLIP_R_RENDER_PENDING;
            have_refusal = 1;
        } else if (!desc_recorded || !clip.descriptor_host_origin) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "host stream needs a host-supplied "
                "FileGroupDescriptorW at this generation";
            have_refusal = 1;
        } else if (!clip_descriptor_entry(
                       clip.payloads[6], desc_len,
                       index, &has_size, &desc_size)) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "virtual-file index out of range for the "
                "recorded descriptor";
            have_refusal = 1;
        } else if (total > 64ull * 1024 * 1024) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "declared total over the per-file "
                "virtual-file cap";
            have_refusal = 1;
        } else if (!has_size) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "host stream needs a declared descriptor size";
            have_refusal = 1;
        } else if (desc_size != total) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "declared total does not match the "
                "descriptor size";
            have_refusal = 1;
        } else if (already) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "host virtual-file index already completed "
                "at this generation";
            have_refusal = 1;
        } else if (done_total + total > 128ull * 1024 * 1024) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "declared total over the per-generation "
                "virtual-file cap";
            have_refusal = 1;
        } else {
            clip.next_ticket++;
            clip.host_stream_active = 1;
            clip.host_stream_ticket = clip.next_ticket;
            clip.host_stream_generation = clip.generation;
            clip.host_stream_index = index;
            clip.host_stream_total = total;
            clip.host_stream_received = 0;
            clip.host_stream_next_seq = 0;
            clip.host_stream_hash = 0xcbf29ce484222325ull;
            clip.host_stream_drained = 0;
            clip.host_stream_finished = 0;
            clip.host_queue_head = 0;
            clip.host_queue_count = 0;
            clip.host_queue_front_off = 0;
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=host-stream-begin ticket=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.host_stream_ticket) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " index=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 index) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " generation=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.generation) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " total=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 total) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 11: { /* host-stream-chunk into bounded pull queue */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.host_stream_active ||
                   clip.host_stream_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else if (clip.host_stream_finished) {
            clip_host_stream_discard();
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "chunk after host-stream-finish, stream aborted";
            have_refusal = 1;
        } else if (seq != clip.host_stream_next_seq ||
                   offset != clip.host_stream_received ||
                   dlen == 0 || dlen > 16 * 1024 ||
                   clip.host_stream_received + dlen >
                       clip.host_stream_total) {
            clip_stream_reason =
                seq != clip.host_stream_next_seq
                    ? "chunk sequence mismatch, stream aborted"
                : offset != clip.host_stream_received
                    ? "chunk offset mismatch, stream aborted"
                : dlen == 0
                    ? "empty chunk, stream aborted"
                : dlen > 16 * 1024
                    ? "chunk over the stream chunk cap, "
                      "stream aborted"
                    : "chunk over the declared total, "
                      "stream aborted";
            clip_host_stream_discard();
            refusal = CLIP_R_STREAM_REFUSED;
            have_refusal = 1;
        } else if (clip.host_queue_count >= 8) {
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "host stream queue full, guest must pull "
                "before more chunks";
            have_refusal = 1;
        } else {
            size_t slot = (clip.host_queue_head +
                           clip.host_queue_count) % 8;
            memcpy(clip.host_queue[slot], decoded, dlen);
            clip.host_queue_len[slot] = dlen;
            clip.host_queue_count++;
            clip.host_stream_hash = clip_stream_hash(
                clip.host_stream_hash, decoded, dlen);
            clip.host_stream_received += dlen;
            clip.host_stream_next_seq++;
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=host-stream-chunk ticket=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 ticket) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " index=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.host_stream_index) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " seq=") &&
                 text_append_u64(buf, sizeof(buf), &blen, seq) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " offset=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 offset) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " bytes=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 (uint64_t)dlen) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " received=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.host_stream_received) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 12: { /* host-stream-finish: exact, await drain */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.host_stream_active ||
                   clip.host_stream_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else if (clip.host_stream_finished ||
                   total != clip.host_stream_total ||
                   clip.host_stream_received != total) {
            clip_host_stream_discard();
            refusal = CLIP_R_STREAM_REFUSED;
            clip_stream_reason =
                "finish total mismatch or truncated stream, "
                "stream aborted";
            have_refusal = 1;
        } else {
            clip.host_stream_finished = 1;
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=host-stream-finish ticket=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 ticket) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " index=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.host_stream_index) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " generation=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 clip.host_stream_generation) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " total=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 total) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 13: { /* host-stream-abort: queue discarded */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.host_stream_active ||
                   clip.host_stream_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else {
            uint32_t idx = clip.host_stream_index;
            uint64_t gen = clip.host_stream_generation;
            clip_host_stream_discard();
            accepted = 1;
            ok = text_append_str(buf, sizeof(buf), &blen,
                     "clipboard verb=host-stream-abort ticket=") &&
                 text_append_u64(buf, sizeof(buf), &blen,
                                 ticket) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " index=") &&
                 text_append_u64(buf, sizeof(buf), &blen, idx) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " generation=") &&
                 text_append_u64(buf, sizeof(buf), &blen, gen) &&
                 text_append_str(buf, sizeof(buf), &blen, "\n");
        }
        break;
    }
    case 14: { /* host-stream-pull: total = max bytes */
        static uint8_t pull_bytes[16 * 1024];
        size_t pull_len = 0;
        int pull_eof = 0, pull_rc;
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (generation != clip.generation) {
            refusal = CLIP_R_STALE_GENERATION;
            ra = clip.generation; rb = generation;
            have_refusal = 1;
        } else {
            uint64_t pticket = clip.host_stream_ticket;
            uint64_t ptotal = clip.host_stream_total;
            pull_rc = clip_host_stream_pull_locked(
                index, offset, total, pull_bytes,
                &pull_len, &pull_eof);
            if (pull_rc != 0) {
                refusal = CLIP_R_STREAM_REFUSED;
                have_refusal = 1;
            } else {
                static const char hexd[] = "0123456789abcdef";
                size_t i;
                uint64_t drained = pull_eof
                    ? ptotal
                    : offset + pull_len;
                accepted = 1;
                ok = text_append_str(buf, sizeof(buf), &blen,
                         "clipboard verb=host-stream-pull ticket=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     pticket) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " index=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     index) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " offset=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     offset) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " bytes=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     (uint64_t)pull_len) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " drained=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     drained) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " total=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     ptotal) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " eof=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     (uint64_t)pull_eof) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " data-hex=");
                for (i = 0; ok && i < pull_len; i++) {
                    char pair[2];
                    pair[0] = hexd[pull_bytes[i] >> 4];
                    pair[1] = hexd[pull_bytes[i] & 0xf];
                    ok = text_append(buf, sizeof(buf), &blen,
                                     pair, 2);
                }
                ok = ok && text_append_str(buf, sizeof(buf),
                                           &blen, "\n");
                memset(pull_bytes, 0, sizeof(pull_bytes));
            }
        }
        break;
    }
    default: { /* supply: hex already decoded above */
        bind = clip_binding_refusal(session, val[2], vlen[2],
                                    &ra, &rb);
        if (bind >= 0) {
            refusal = (enum clip_refusal)bind; have_refusal = 1;
        } else if (!clip.pending ||
                   clip.pending_ticket != ticket) {
            refusal = CLIP_R_NO_SUCH_TICKET; have_refusal = 1;
        } else {
            int fmt = clip.pending_format;
            uint64_t gen = clip.pending_generation;
            size_t i;
            /* Ticket consumed by any supply naming it. */
            clip.pending = 0;
            if (dlen == 0) {
                refusal = CLIP_R_EMPTY_PAYLOAD;
                have_refusal = 1;
            } else if (dlen > SEAT_CLIPBOARD_MAX_RENDER) {
                refusal = CLIP_R_OVERSIZE_PAYLOAD;
                ra = dlen; rb = SEAT_CLIPBOARD_MAX_RENDER;
                have_refusal = 1;
            } else if (fmt == 3 &&
                       !clip_file_list_ok(decoded, dlen)) {
                /* cf-hdrop canonical form, ticket consumed
                 * above exactly as host BadFileList. */
                refusal = CLIP_R_BAD_FILE_LIST;
                have_refusal = 1;
            } else if (fmt == 6 &&
                       !clip_descriptor_ok(decoded, dlen)) {
                refusal = CLIP_R_BAD_DESCRIPTOR;
                have_refusal = 1;
            } else {
                for (i = 0; i < clip.rendered_count; i++)
                    if (clip.rendered[i].format == fmt &&
                        clip.rendered[i].generation == gen) {
                        memmove(&clip.rendered[i],
                                &clip.rendered[i + 1],
                                (clip.rendered_count - i - 1) *
                                    sizeof(clip.rendered[0]));
                        clip.rendered_count--;
                        break;
                    }
                clip.rendered[clip.rendered_count].format = fmt;
                clip.rendered[clip.rendered_count].generation =
                    gen;
                clip.rendered[clip.rendered_count].len = dlen;
                clip.rendered_count++;
                if (fmt == 6)
                    clip.descriptor_host_origin = 0;
                memcpy(clip.payloads[fmt], decoded, dlen);
                accepted = 1;
                ok = text_append_str(buf, sizeof(buf), &blen,
                         "clipboard verb=supply format=") &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     clip_tokens[fmt]) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " generation=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     gen) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " bytes=") &&
                     text_append_u64(buf, sizeof(buf), &blen,
                                     (uint64_t)dlen) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     "\n");
            }
        }
        break;
    }
    }
    if (ok && have_refusal)
        ok = clip_append_refusal(buf, sizeof(buf), &blen,
                                 refusal, ra, rb, rfmt);
    ok = ok && clip_render_state(buf, sizeof(buf), &blen);
    if (!ok || out_cap < SEAT_CLIPBOARD_HDR_SIZE + blen) {
        clip = clip_snapshot;
        return STATUS_BUFFER_TOO_SMALL;
    }
    put_u32le(out, SEAT_CLIPBOARD_VERSION);
    put_u32le(out + 4, accepted ? 1u : 0u);
    /* Generation past u32 caps, never wraps, as host. */
    put_u32le(out + 8, clip.generation > 0xffffffffu
                           ? 0xffffffffu
                           : (uint32_t)clip.generation);
    put_u32le(out + 12, (uint32_t)clip.format_count);
    put_u32le(out + 16, 0); /* established=false, never faked */
    put_u32le(out + 20, (uint32_t)blen);
    memcpy(out + SEAT_CLIPBOARD_HDR_SIZE, buf, blen);
    *out_len = SEAT_CLIPBOARD_HDR_SIZE + blen;
    return STATUS_OK;
}

/* Read-only svc85 snapshot for the guest clipboard listener
 * (clip_listener.c). Changes nothing; payload bytes are
 * never copied out, only lengths; established stays 0. */
int seat_clipboard_query(struct seat_clipboard_snapshot *out)
{
    size_t i;
    if (!out)
        return -1;
    memset(out, 0, sizeof(*out));
    out->armed = clip.armed;
    out->session = clip.armed ? clip.session : 0;
    out->generation = clip.generation;
    out->format_count = clip.format_count;
    out->pending = clip.pending;
    if (clip.pending) {
        out->pending_ticket = clip.pending_ticket;
        out->pending_generation = clip.pending_generation;
        memcpy(out->pending_format,
               clip_tokens[clip.pending_format],
               strlen(clip_tokens[clip.pending_format]) + 1);
    }
    out->stream_active = clip.stream_active;
    if (clip.stream_active) {
        out->stream_ticket = clip.stream_ticket;
        out->stream_generation = clip.stream_generation;
        out->stream_index = clip.stream_index;
        out->stream_total = clip.stream_total;
        out->stream_received = clip.stream_received;
        out->stream_next_seq = clip.stream_next_seq;
    }
    out->descriptor_host_origin = 0;
    if (clip.descriptor_host_origin)
        for (i = 0; i < clip.rendered_count; i++)
            if (clip.rendered[i].format == 6 &&
                clip.rendered[i].generation ==
                    clip.generation)
                out->descriptor_host_origin = 1;
    out->host_stream_active = clip.host_stream_active;
    if (clip.host_stream_active) {
        out->host_stream_ticket = clip.host_stream_ticket;
        out->host_stream_generation =
            clip.host_stream_generation;
        out->host_stream_index = clip.host_stream_index;
        out->host_stream_total = clip.host_stream_total;
        out->host_stream_received =
            clip.host_stream_received;
        out->host_stream_drained = clip.host_stream_drained;
        out->host_stream_queued = clip.host_queue_count;
        out->host_stream_finished =
            clip.host_stream_finished;
    }
    out->rendered_count = clip.rendered_count;
    for (i = 0; i < clip.rendered_count; i++) {
        memcpy(out->rendered[i].format,
               clip_tokens[clip.rendered[i].format],
               strlen(clip_tokens[clip.rendered[i].format]) + 1);
        out->rendered[i].generation = clip.rendered[i].generation;
        out->rendered[i].bytes = clip.rendered[i].len;
    }
    out->established = 0; /* membrane, never faked */
    return 0;
}

/* In-process rendered-payload read (see seat_core.h):
 * session + current-generation + rendered checks, fail
 * closed, never on the wire. */
int seat_clipboard_rendered_payload(uint32_t session,
                                    const char *format_token,
                                    uint64_t generation,
                                    uint8_t *out, size_t cap,
                                    size_t *out_len)
{
    size_t i;
    int fmt = -1;
    if (!out_len || (cap > 0 && !out) || !format_token)
        return -1;
    *out_len = 0;
    if (out && cap > 0)
        memset(out, 0, cap);
    if (!clip.armed || session == 0 || clip.session != session ||
        generation != clip.generation)
        return -1;
    for (i = 0; i < 7; i++)
        if (strcmp(format_token, clip_tokens[i]) == 0)
            fmt = (int)i;
    if (fmt < 0)
        return -1;
    for (i = 0; i < clip.rendered_count; i++) {
        if (clip.rendered[i].format == fmt &&
            clip.rendered[i].generation == generation) {
            if (clip.rendered[i].len > cap)
                return -1;
            memcpy(out, clip.payloads[fmt],
                   clip.rendered[i].len);
            *out_len = clip.rendered[i].len;
            return 0;
        }
    }
    return -1;
}

/* In-process host-stream pull for the guest
 * IDataObject writer (clip_listener.c): session +
 * current-generation checked, sequential exact
 * offset, split reads. Returns 0 ok, 1 would-block
 * (chunk not yet supplied, never fake EOF), -1
 * refused/aborted whole. Never on the wire as bytes
 * except the host-stream-pull verb reply. */
int seat_clipboard_host_stream_pull(
    uint32_t session, uint64_t generation,
    uint32_t index, uint64_t offset,
    uint8_t *out, size_t cap, size_t *out_len, int *eof)
{
    if (!out || !out_len || !eof)
        return -1;
    *out_len = 0;
    *eof = 0;
    if (!clip.armed || session == 0 ||
        clip.session != session ||
        generation != clip.generation)
        return -1;
    return clip_host_stream_pull_locked(
        index, offset, cap, out, out_len, eof);
}

/* ---- service 86: shell-merge guest records (seat arm,
 * membrane) ----
 *
 * Relevance, plain: one Olive taskbar both sides use --
 * guest window/tray truth (ManagedShell-shaped
 * GroupedWindows + NotificationArea, pattern credit only,
 * no donor code) must cross the same seat channel as
 * fence/logon/clipboard so the host merge consumes real
 * guest records, not recorded stand-ins; presenter paint
 * boxes carry no truth. Guest mirror of host
 * answer_shell_with_state (lx-services/vmci-seat svc86):
 * payload version u32 LE (1) + one shell-merge record
 * verbatim (win|id|group|title|focused|surface
 * [|owner|kind] popup/owned parenting 2026-12-24:
 * kind top|owned|popup, owner "-" iff top else owner
 * id, dangling allowed; snapshot appends owner/kind
 * for non-top only, taskbar groups top only,
 * bad-kind/bad-owner refuse; modal+geometry
 * 2026-12-24: optional |modal|geom after |owner|kind,
 * modal 1 only owned (bad-modal), geom "-" or
 * x,y,w,h exact (bad-geometry), snapshot/win-added
 * append modal=1 / geom=... only when set, click on
 * modal owner redirects route=guest-focus-modal,
 * modal remove queues focus-return; popup
 * grab/dismiss + owned minimize/restore 2026-12-24:
 * optional |grab|min after |modal|geom (grab 1 only
 * popup bad-grab, min 0|1 bad-minimized),
 * grab|id|0|1 guest grab begin/end, dismiss|id host
 * queues dismiss intent (bad-dismiss/not-grabbed
 * refuse whole, grab stays guest truth),
 * minimize|id/restore|id guest truth, owner min
 * hides owned/popup descendants (hidden=1 derived),
 * click on minimized owner queues restore chain +
 * focus to modal target; classic task menu
 * 2026-12-24: task-minimize|id / task-close|id host
 * intents queue minimize/close (top only
 * not-task-window, already-minimized / modal-open
 * refuse whole), click Restore rides coupling;
 * maximize 2026-12-24 weave: win 13-field trailing
 * |max:0|1 (max:1 top only bad-maximized), snapshot
 * max=1, task-maximize|id queues kind 12 (already-
 * minimized/already-maximized refuse whole);
 * restore-from-maximized 2026-12-24 weave:
 * task-restore|id queues kind 13 (min or max guest
 * truth required, neither not-restorable whole),
 * guest min truth never faked; window attention/
 * flashing 2026-12-24 weave: win 14-field trailing
 * |flash:0|1 after max (flash:1 top+unfocused only
 * bad-flashing, HSHELL_FLASH guest truth, snapshot
 * flash=1); fullscreen 2026-12-25 weave: win
 * 15-field trailing |fs:0|1 after flash (fs:1 top
 * only, never minimized, bad-fullscreen otherwise,
 * style-strip+rcMonitor guest truth), snapshot
 * fs=1 after flash=1, guest fullscreen|id /
 * unfullscreen|id flips (already-fullscreen /
 * not-fullscreen / already-minimized /
 * not-task-window refuse whole), reply fs=0|1;
 * task-button tooltip 2026-12-24 weave:
 * optional trailing |tooltip:<text|-> after any win
 * form (real full-title hover text, top only,
 * tooltip:- explicit none, absent old-record none,
 * malformed/misplaced/non-top bad-win-tooltip whole,
 * snapshot tooltip= last); byte-exact Rust,
 * win-remove|id, tray-add|id|tip[|owner][|hidden:0|1]
 * [|icon:<ref|->][|px:<-|16:<hex>>]
 * [|tooltip:<text|->] (win field-13
 * ref exact, bad-tray-icon whole, markers refuse
 * icon; px = real guest 16x16 BGRA tray pixels
 * 2026-12-24, exactly 2048 lowercase hex, '-'
 * none, absent keep, bad-tray-px whole, markers
 * refuse px, snapshot px= before tooltip=, icon-ref
 * fallback identity, never fabricated; tooltip =
 * real szTip hover text after px,
 * '-' none, absent keep, bad-tray-tooltip whole,
 * markers refuse tooltip, snapshot tooltip= last),
 * tray-update same, tray-remove|id) or seat verbs
 * snapshot / click|id /
 * tray-click|id. Semantic refusals mirror shell-merge
 * Host::apply_guest exact (duplicate/stale/unknown/
 * zero-surface) plus bounded-shape refusals, STATUS_OK
 * accepted=0, state unchanged apart from refused/gen
 * counters; snapshot is query-only (gen untouched).
 * Malformed (bad version/size, empty/non-printable
 * record) = STATUS_INVALID_PARAMETER, empty reply,
 * un-echoed, no state touched. Response 24-byte header
 * (version, accepted, wins_count, tray_count,
 * established=0, text_len) + render text byte-exact
 * with the Rust answerer. Membrane exact: state is fed
 * by a stub/recorded agent, not a real guest
 * ManagedShell agent, established=false always, no real
 * guest window or tray icon touched, guest run unproven.
 */
struct shell_win_rec {
    char id[SEAT_SHELL_MAX_ID + 1];
    char group[SEAT_SHELL_MAX_GROUP + 1];
    char title[SEAT_SHELL_MAX_TITLE + 1];
    uint32_t focused;
    uint32_t surface;
    char owner[SEAT_SHELL_MAX_ID + 1]; /* "-" for top */
    uint32_t kind; /* 0 top, 1 owned, 2 popup */
    uint32_t modal; /* 1 = modal owned dialog */
    uint32_t has_geom;
    int32_t gx, gy;
    uint32_t gw, gh;
    uint32_t grab; /* popup grab, guest truth */
    uint32_t minimized; /* guest truth */
    uint32_t maximized; /* guest truth, top only */
    uint32_t fullscreen; /* guest truth, top only */
    uint32_t flashing; /* guest truth, top+unfocused */
    /* Task-button tooltip (2026-12-24): trailing
     * tooltip:<text|-> on win, real full-title hover
     * text top only; empty = none, snapshot tooltip=
     * last so spaces ride exact. */
    char tooltip[SEAT_SHELL_MAX_TITLE + 1];
};
struct shell_tray_rec {
    char id[SEAT_SHELL_MAX_ID + 1];
    char tip[SEAT_SHELL_MAX_TITLE + 1];
    /* Shell_NotifyIcon owner originated with the icon
     * (tray-add suffix); has_owner=0 = legacy/marker
     * record, kind-7 click then fails closed guest
     * side, never a faked callback. */
    uint64_t owner_hwnd;
    uint32_t uid, callback, version;
    uint32_t has_owner;
    /* Hidden/overflow truth (2026-12-24): trailing
     * hidden:0|1 on tray-add/update, old records
     * visible; snapshot tip line carries hidden=1. */
    uint32_t hidden;
    /* Icon-ref truth (2026-12-24): trailing
     * icon:<ref|-> after owner/hidden, win field-13
     * format exact; empty = none, snapshot icon=. */
    char icon[257];
    /* Px truth (2026-12-24 tray icon pixels):
     * trailing px:<-|16:<hex>> after icon, real
     * guest 16x16 BGRA; empty = none, snapshot px=
     * before tooltip=. */
    char px[SEAT_SHELL_TRAY_PX_LEN + 1];
    /* Tooltip truth (2026-12-24): trailing
     * tooltip:<text|-> after px, real szTip hover
     * text; empty = none known, snapshot tooltip=
     * last so spaces ride exact. */
    char tooltip[SEAT_SHELL_MAX_TITLE + 1];
};
/* Id-sorted (strcmp order, same as Rust BTreeMap<String>
 * byte order for printable ASCII), persistent across
 * frames/connections: one shell truth on one seat. */
static struct shell_win_rec shell_wins[SEAT_SHELL_MAX_WINS];
static uint32_t shell_nwins;
static struct shell_tray_rec shell_tray[SEAT_SHELL_MAX_TRAY];
static uint32_t shell_ntray;
/* Pinned taskbar apps (2026-12-24): guest-originated
 * pin-add/pin-update/pin-remove truth, catalog app id
 * -> unique order 0..63, id-sorted storage, snapshot
 * `pinned [id@order,...]` order-sorted, mirror exact
 * Rust vmci-seat. Host pin|/unpin| queue kind 14/15
 * intents only, never flip this state. */
struct shell_pin_rec {
    char id[SEAT_SHELL_MAX_ID + 1];
    uint32_t order;
};
static struct shell_pin_rec shell_pins[SEAT_SHELL_MAX_PINS];
static uint32_t shell_npins;
/* Toast notifications (2026-12-24 guest toast
 * origination): toast-add|toast:<slug>|<owner>|<title>
 * / toast-remove|toast:<slug>, exact host grammar the
 * plasma stack paints; insertion order is stack order,
 * re-add updates owner/title in place keeping position,
 * cap 8, owner must be a current top window either
 * side (bad-toast-owner whole), stale remove refuses,
 * win-remove cascades owned toasts gone. Snapshot
 * `toasts [id@owner,...]` stack order plus per-toast
 * title lines, mirror exact Rust vmci-seat. */
struct shell_toast_rec {
    char id[SEAT_SHELL_MAX_ID + 1];
    char owner[SEAT_SHELL_MAX_ID + 1];
    char title[SEAT_SHELL_MAX_TITLE + 1];
};
static struct shell_toast_rec
    shell_toasts[SEAT_SHELL_MAX_TOASTS];
static uint32_t shell_ntoasts;
/* Jump List destinations (2026-12-24): jump-add|
 * <app>|<pinned|recent|custom|task>|<order 0..15>|<label>|
 * <target> / jump-remove|<app>|<section>|<order>,
 * guest profile truth, insertion order, re-add same
 * key updates in place, cap 64, stale remove
 * refuses. Snapshot `jumps [app:section:order,...]`
 * plus per-jump pipe lines, mirror Rust vmci-seat.
 * Host jump|<app>|<section>|<order> queues kind 16
 * only for a current key; target never crosses
 * back from the host. */
struct shell_jump_rec {
    char app[SEAT_SHELL_MAX_ID + 1];
    char section[8];
    uint32_t order;
    char label[SEAT_SHELL_MAX_TITLE + 1];
    char target[257];
};
static struct shell_jump_rec
    shell_jumps[SEAT_SHELL_MAX_JUMPS];
static uint32_t shell_njumps;
/* Unified catalog (2026-12-25 weave, guest C mirror
 * of Rust vmci-seat svc86 app|/app-remove| landed
 * 3884df5): guest-originated Start Menu app truth,
 * insertion order, re-add updates in place keeping
 * paint position, cap 512, sides/preferred exactly
 * guest on the wire (host merge unions sides
 * presenter-side), app-remove stale refuses
 * stale-app. Snapshot `apps [id,...]` plus per-app
 * pipe lines after jumps, byte-exact Rust.
 * app-remove cascades assocs naming it (assoc arm
 * below, nested exact). */
struct shell_app_rec {
    char id[SEAT_SHELL_MAX_ID + 1];
    char name[257];
    char icon[257];
    char sha[65]; /* "-" or 64 lower hex */
    char profile[257];
    char save[257];
    uint32_t start;
};
static struct shell_app_rec
    shell_apps[SEAT_SHELL_MAX_APPS];
static uint32_t shell_napps;
/* File associations (2026-12-25 weave, guest C
 * mirror of Rust vmci-seat svc86 assoc|/
 * assoc-remove|): guest-originated rt-publish
 * assoc truth, insertion order, re-add updates in
 * place, cap 512, enabled must name current guest
 * catalog truth, disabled may name none. Snapshot
 * `assocs [id:ext,...]` plus per-assoc pipe lines
 * after app lines, byte-exact Rust. Priority kept
 * canonical wire form; mime record-bounded. */
struct shell_assoc_rec {
    char id[SEAT_SHELL_MAX_ID + 1];
    char ext[33];
    char prio[12]; /* canonical, <=10 digits + sign */
    uint32_t enabled;
    char mime[SEAT_SHELL_MAX];
};
static struct shell_assoc_rec
    shell_assocs[SEAT_SHELL_MAX_ASSOCS];
static uint32_t shell_nassocs;
/* Pending host->guest intents FIFO (focus sync both
 * sides): kind 1 focus window id from click|id, kind 2
 * start from tray-click|tray:start. Deduped, capped,
 * purged when the target record is removed; drained
 * in-process by the guest agent (seat_shell_drain_intent)
 * which applies it and originates the real new focus on
 * its next poll. Focused flags are guest truth only. */
struct shell_pending_rec {
    uint32_t kind; /* 1 focus, 2 start, 3 dismiss,
                     * 4 restore, 5 minimize, 6 close,
                     * 7 tray icon click, 8 tray
                     * context (right-click), 9 tray
                     * dblclick, 10 tray middleclick,
                     * 11 launch (Start choose guest),
                     * 12 maximize, 13 task-restore,
                     * 14 pin, 15 unpin, 16 jump,
                     * 17 task-order (id = joined
                     * drag order, mirror Rust) */
    /* SEAT_SHELL_MAX: kind 17 id is the joined
     * task-order (record-capped); kind 16 id is
     * app:section:order. */
    char id[SEAT_SHELL_MAX];
    /* Kind 7/8 owner snapshot at click time. */
    uint64_t owner_hwnd;
    uint32_t uid, callback, version;
};
static struct shell_pending_rec
    shell_pending[SEAT_SHELL_MAX_PENDING];
static uint32_t shell_npending;
static uint64_t shell_gen, shell_refused;
/* Seat envelope idempotency (2026-12-24 minimal
 * interop), mirror exact Rust vmci-seat ShellState:
 * per-origin (epoch, last accepted lsn), epoch 0 =
 * none yet. env|host|epoch|lsn|<record> replay /
 * duplicate / stale-epoch refuses whole; lsn commits
 * only on inner accept; bare legacy still applies. */
static uint64_t shell_env_epoch[2]; /* 0 host, 1 guest */
static uint64_t shell_env_lsn[2];

/* Queue one intent deduped. Returns queue length after,
 * or -1 when full (caller refuses whole). */
static int shell_queue_intent(uint32_t kind, const char *id,
                              size_t idn)
{
    uint32_t i;
    if (idn >= sizeof(shell_pending[0].id))
        return -1;
    for (i = 0; i < shell_npending; i++)
        if (shell_pending[i].kind == kind &&
            strlen(shell_pending[i].id) == idn &&
            memcmp(shell_pending[i].id, id, idn) == 0)
            return (int)shell_npending;
    if (shell_npending >= SEAT_SHELL_MAX_PENDING)
        return -1;
    shell_pending[shell_npending].kind = kind;
    memcpy(shell_pending[shell_npending].id, id, idn);
    shell_pending[shell_npending].id[idn] = '\0';
    shell_pending[shell_npending].owner_hwnd = 0;
    shell_pending[shell_npending].uid = 0;
    shell_pending[shell_npending].callback = 0;
    shell_pending[shell_npending].version = 0;
    shell_npending++;
    return (int)shell_npending;
}

/* Parse tray owner suffix fields f[3..6]:
 * hwnd:<n>|uid:<n>|cb:<n>|ver:<0|3|4>, canonical
 * decimal (no leading zeros), hwnd/cb nonzero, ver4
 * uid 16-bit (Microsoft NOTIFYICONDATA). 1 ok. */
static int shell_parse_u64(const char *f, size_t n,
                           const char *prefix,
                           uint64_t *out)
{
    size_t plen = strlen(prefix), i;
    uint64_t v = 0;
    if (n <= plen || memcmp(f, prefix, plen) != 0)
        return 0;
    if (n - plen > 1 && f[plen] == '0')
        return 0;
    for (i = plen; i < n; i++) {
        if (f[i] < '0' || f[i] > '9')
            return 0;
        if (v > (UINT64_MAX - 9) / 10)
            return 0;
        v = v * 10 + (uint64_t)(f[i] - '0');
    }
    *out = v;
    return 1;
}
static int shell_parse_tray_owner(const char **f,
                                  const size_t *fl,
                                  uint64_t *hwnd,
                                  uint32_t *uid,
                                  uint32_t *cb,
                                  uint32_t *ver)
{
    uint64_t u, c, v;
    if (!shell_parse_u64(f[3], fl[3], "hwnd:", hwnd) ||
        !shell_parse_u64(f[4], fl[4], "uid:", &u) ||
        !shell_parse_u64(f[5], fl[5], "cb:", &c) ||
        !shell_parse_u64(f[6], fl[6], "ver:", &v))
        return 0;
    if (*hwnd == 0 || c == 0 || u > 0xffffffffu ||
        c > 0xffffffffu ||
        (v != 0 && v != 3 && v != 4) ||
        (v == 4 && u > 0xffffu))
        return 0;
    *uid = (uint32_t)u;
    *cb = (uint32_t)c;
    *ver = (uint32_t)v;
    return 1;
}

/* Optional trailing hidden:0|hidden:1 (nf 4 no-owner,
 * nf 8 with owner), mirror exact Rust
 * parse_tray_hidden. Returns 1 ok (*out -1 absent:
 * add visible / update keep, else 0/1), 0 malformed
 * (caller refuses bad-tray-hidden whole). */
static int shell_parse_tray_hidden(const char **f,
                                   const size_t *fl,
                                   int nf, int *out)
{
    *out = -1;
    if (nf == 3 || nf == 7)
        return 1;
    if (nf != 4 && nf != 8)
        return 0;
    if (fl[nf - 1] == 8 &&
        memcmp(f[nf - 1], "hidden:0", 8) == 0) {
        *out = 0;
        return 1;
    }
    if (fl[nf - 1] == 8 &&
        memcmp(f[nf - 1], "hidden:1", 8) == 0) {
        *out = 1;
        return 1;
    }
    return 0;
}

static int shell_field_eq(const char *f, size_t n,
                          const char *s);
/* Optional trailing icon:<ref|-> (2026-12-24), mirror
 * exact Rust parse_tray_icon: win field-13 validation
 * ('-' none, else 1..256, no lead/trail space, no
 * control), markers refuse, misplaced refuses.
 * Returns 1 ok (*out: -1 absent keep/none, 0 icon:-
 * clear, 1 ref via ref/reflen), 0 malformed
 * (caller refuses bad-tray-icon whole). *base = field
 * count with icon stripped for owner/hidden parsers. */
static int shell_parse_tray_icon(const char **f,
                                 const size_t *fl, int nf,
                                 int *out, const char **ref,
                                 size_t *reflen, int *base)
{
    int i;
    *out = -1; *ref = NULL; *reflen = 0; *base = nf;
    if (fl[nf - 1] < 5 ||
        memcmp(f[nf - 1], "icon:", 5) != 0) {
        for (i = 3; i < nf; i++)
            if (fl[i] >= 5 &&
                memcmp(f[i], "icon:", 5) == 0)
                return 0; /* misplaced */
        return 1;
    }
    *base = nf - 1;
    if (*base != 3 && *base != 4 && *base != 7 &&
        *base != 8)
        return 0;
    if (shell_field_eq(f[1], fl[1], "tray:start") ||
        shell_field_eq(f[1], fl[1], "tray:identity") ||
        shell_field_eq(f[1], fl[1], "tray:profile"))
        return 0;
    *ref = f[nf - 1] + 5;
    *reflen = fl[nf - 1] - 5;
    if (*reflen == 1 && (*ref)[0] == '-') {
        *out = 0;
        return 1;
    }
    if (*reflen == 0 || *reflen > 256 ||
        (*ref)[0] == ' ' ||
        (*ref)[*reflen - 1] == ' ')
        return 0;
    for (i = 0; (size_t)i < *reflen; i++)
        if ((unsigned char)(*ref)[i] < 32)
            return 0;
    *out = 1;
    return 1;
}
/* Optional trailing tooltip:<text|-> (2026-12-24),
 * mirror exact Rust parse_tray_tooltip: '-' none,
 * else 1..128, no lead/trail space, no control,
 * markers refuse, misplaced refuses. Returns 1 ok
 * (*out: -1 absent keep/none, 0 tooltip:- clear, 1
 * text via ref/reflen), 0 malformed (caller refuses
 * bad-tray-tooltip whole). *base = field count with
 * tooltip stripped for icon/owner/hidden parsers. */
static int shell_parse_tray_tooltip(const char **f,
                                    const size_t *fl,
                                    int nf, int *out,
                                    const char **ref,
                                    size_t *reflen,
                                    int *base)
{
    int i;
    *out = -1; *ref = NULL; *reflen = 0; *base = nf;
    if (fl[nf - 1] < 8 ||
        memcmp(f[nf - 1], "tooltip:", 8) != 0) {
        for (i = 3; i < nf; i++)
            if (fl[i] >= 8 &&
                memcmp(f[i], "tooltip:", 8) == 0)
                return 0; /* misplaced */
        return 1;
    }
    *base = nf - 1;
    if (*base < 3 || *base > 10)
        return 0;
    if (shell_field_eq(f[1], fl[1], "tray:start") ||
        shell_field_eq(f[1], fl[1], "tray:identity") ||
        shell_field_eq(f[1], fl[1], "tray:profile"))
        return 0;
    *ref = f[nf - 1] + 8;
    *reflen = fl[nf - 1] - 8;
    if (*reflen == 1 && (*ref)[0] == '-') {
        *out = 0;
        return 1;
    }
    if (*reflen == 0 ||
        *reflen > SEAT_SHELL_MAX_TITLE ||
        (*ref)[0] == ' ' ||
        (*ref)[*reflen - 1] == ' ')
        return 0;
    for (i = 0; (size_t)i < *reflen; i++)
        if ((unsigned char)(*ref)[i] < 32)
            return 0;
    *out = 1;
    return 1;
}
/* Optional trailing px:<-|16:<hex>> (2026-12-24
 * tray icon pixels), mirror exact Rust
 * parse_tray_px: 16x16 BGRA top-down row-major,
 * exactly 2048 lowercase hex chars, '-' none,
 * markers refuse, misplaced refuses. Returns 1 ok
 * (*out: -1 absent keep/none, 0 px:- clear, 1
 * value via ref/reflen), 0 malformed (caller
 * refuses bad-tray-px whole). *base = field count
 * with px stripped for icon/owner/hidden parsers. */
static int shell_parse_tray_px(const char **f,
                               const size_t *fl, int nf,
                               int *out, const char **ref,
                               size_t *reflen, int *base)
{
    int i;
    *out = -1; *ref = NULL; *reflen = 0; *base = nf;
    if (fl[nf - 1] < 3 ||
        memcmp(f[nf - 1], "px:", 3) != 0) {
        for (i = 3; i < nf; i++)
            if (fl[i] >= 3 &&
                memcmp(f[i], "px:", 3) == 0)
                return 0; /* misplaced */
        return 1;
    }
    *base = nf - 1;
    if (*base != 3 && *base != 4 && *base != 5 &&
        *base != 7 && *base != 8 && *base != 9)
        return 0;
    if (shell_field_eq(f[1], fl[1], "tray:start") ||
        shell_field_eq(f[1], fl[1], "tray:identity") ||
        shell_field_eq(f[1], fl[1], "tray:profile"))
        return 0;
    *ref = f[nf - 1] + 3;
    *reflen = fl[nf - 1] - 3;
    if (*reflen == 1 && (*ref)[0] == '-') {
        *out = 0;
        return 1;
    }
    if (*reflen != SEAT_SHELL_TRAY_PX_LEN ||
        memcmp(*ref, "16:", 3) != 0)
        return 0;
    for (i = 3; (size_t)i < *reflen; i++) {
        char c = (*ref)[i];
        if (!((c >= '0' && c <= '9') ||
              (c >= 'a' && c <= 'f')))
            return 0;
    }
    *out = 1;
    return 1;
}
/* Optional trailing tooltip:<text|-> on win
 * (2026-12-24 task-button tooltip), mirror exact Rust
 * parse_win_tooltip: '-' none, else 1..128, no
 * lead/trail space, no control, misplaced (field 5+
 * not last; title field itself exempt) refuses.
 * Returns 1 ok (*out: -1 absent none, 0 tooltip:-
 * clear, 1 text via ref/reflen), 0 malformed (caller
 * refuses bad-win-tooltip whole when *base is a known
 * win shape, else unknown-record). *base = field
 * count with tooltip stripped. Non-top text checked
 * by caller once kind is known. */
static int shell_parse_win_tooltip(const char **f,
                                   const size_t *fl,
                                   int nf, int *out,
                                   const char **ref,
                                   size_t *reflen,
                                   int *base)
{
    int i;
    *out = -1; *ref = NULL; *reflen = 0; *base = nf;
    if (nf < 2)
        return 1;
    if (fl[nf - 1] < 8 ||
        memcmp(f[nf - 1], "tooltip:", 8) != 0) {
        for (i = 4; i < nf; i++)
            if (fl[i] >= 8 &&
                memcmp(f[i], "tooltip:", 8) == 0)
                return 0; /* misplaced */
        return 1;
    }
    *base = nf - 1;
    if (*base != 6 && *base != 8 && *base != 10 &&
        *base != 12 && *base != 13 && *base != 14 &&
        *base != 15)
        return 0;
    *ref = f[nf - 1] + 8;
    *reflen = fl[nf - 1] - 8;
    if (*reflen == 1 && (*ref)[0] == '-') {
        *out = 0;
        return 1;
    }
    if (*reflen == 0 ||
        *reflen > SEAT_SHELL_MAX_TITLE ||
        (*ref)[0] == ' ' ||
        (*ref)[*reflen - 1] == ' ')
        return 0;
    for (i = 0; (size_t)i < *reflen; i++)
        if ((unsigned char)(*ref)[i] < 32)
            return 0;
    *out = 1;
    return 1;
}
static void shell_purge_pending(uint32_t kind, const char *id,
                                size_t idn)
{
    uint32_t i = 0;
    while (i < shell_npending) {
        if (shell_pending[i].kind == kind &&
            strlen(shell_pending[i].id) == idn &&
            memcmp(shell_pending[i].id, id, idn) == 0) {
            memmove(&shell_pending[i], &shell_pending[i + 1],
                (shell_npending - i - 1) *
                    sizeof(shell_pending[0]));
            shell_npending--;
        } else
            i++;
    }
}

static int shell_field_eq(const char *f, size_t n, const char *s)
{
    return strlen(s) == n && memcmp(f, s, n) == 0;
}
static int shell_id_cmp(const char *id, size_t n, const char *stored)
{
    size_t m = strlen(stored), k = n < m ? n : m;
    int c = memcmp(id, stored, k);
    if (c != 0)
        return c;
    return n < m ? -1 : n > m ? 1 : 0;
}
static int shell_win_find(const char *id, size_t n, uint32_t *pos)
{
    uint32_t i;
    for (i = 0; i < shell_nwins; i++) {
        int c = shell_id_cmp(id, n, shell_wins[i].id);
        if (c == 0) { *pos = i; return 1; }
        if (c < 0) break;
    }
    *pos = i;
    return 0;
}
static int shell_tray_find(const char *id, size_t n, uint32_t *pos)
{
    uint32_t i;
    for (i = 0; i < shell_ntray; i++) {
        int c = shell_id_cmp(id, n, shell_tray[i].id);
        if (c == 0) { *pos = i; return 1; }
        if (c < 0) break;
    }
    *pos = i;
    return 0;
}
static void shell_copy(char *dst, const char *src, size_t n)
{
    memcpy(dst, src, n);
    dst[n] = '\0';
}

/* Parse geom field exact as Rust parse_shell_geom:
 * "-" unknown, else x,y,w,h canonical. 1 ok, 0 bad. */
static int shell_parse_geom(const char *f, size_t n,
                            uint32_t *has, int32_t *gx,
                            int32_t *gy, uint32_t *gw,
                            uint32_t *gh)
{
    int64_t v[4];
    size_t i = 0;
    int part;
    *has = 0;
    if (n == 1 && f[0] == '-')
        return 1;
    for (part = 0; part < 4; part++) {
        int neg = 0;
        size_t start, digits = 0;
        int64_t val = 0;
        if (i < n && f[i] == '-' && part < 2) {
            neg = 1;
            i++;
        }
        start = i;
        while (i < n && f[i] >= '0' && f[i] <= '9') {
            val = val * 10 + (f[i] - '0');
            if (val > 1000000)
                return 0;
            i++;
            digits++;
        }
        if (!digits || (digits > 1 && f[start] == '0') ||
            (neg && val == 0))
            return 0;
        v[part] = neg ? -val : val;
        if (part < 3) {
            if (i >= n || f[i] != ',')
                return 0;
            i++;
        }
    }
    if (i != n || v[0] < -100000 || v[0] > 100000 ||
        v[1] < -100000 || v[1] > 100000 ||
        v[2] < 1 || v[2] > 16384 ||
        v[3] < 1 || v[3] > 16384)
        return 0;
    *has = 1;
    *gx = (int32_t)v[0]; *gy = (int32_t)v[1];
    *gw = (uint32_t)v[2]; *gh = (uint32_t)v[3];
    return 1;
}
static int text_append_i32(char *buf, size_t cap,
                           size_t *len, int32_t v)
{
    char tmp[16];
    size_t n = 0;
    uint32_t u;
    if (v < 0) {
        tmp[n++] = '-';
        u = (uint32_t)(-(v + 1)) + 1u;
    } else {
        u = (uint32_t)v;
    }
    {
        char rev[12];
        size_t r = 0;
        do {
            rev[r++] = (char)('0' + u % 10u);
            u /= 10u;
        } while (u);
        while (r)
            tmp[n++] = rev[--r];
    }
    return text_append(buf, cap, len, tmp, n);
}
/* " modal=1" / " geom=x,y,w,h" suffixes when set. */
static int shell_append_modal_geom(char *buf, size_t cap,
                                   size_t *len,
                                   const struct shell_win_rec *w)
{
    int ok = 1;
    if (w->modal)
        ok = ok && text_append_str(buf, cap, len, " modal=1");
    if (w->has_geom)
        ok = ok && text_append_str(buf, cap, len, " geom=") &&
            text_append_i32(buf, cap, len, w->gx) &&
            text_append_str(buf, cap, len, ",") &&
            text_append_i32(buf, cap, len, w->gy) &&
            text_append_str(buf, cap, len, ",") &&
            text_append_u32(buf, cap, len, w->gw) &&
            text_append_str(buf, cap, len, ",") &&
            text_append_u32(buf, cap, len, w->gh);
    return ok;
}
/* Modal descendant index of wins[pos] (smallest id
 * first, array id-sorted), pos itself when no modal
 * child, -1 on owner cycle. */
static int shell_modal_target(uint32_t pos)
{
    uint32_t cur = pos, seen[SEAT_SHELL_MAX_WINS], nseen = 0;
    seen[nseen++] = cur;
    for (;;) {
        uint32_t i, child = shell_nwins;
        for (i = 0; i < shell_nwins; i++) {
            if (shell_wins[i].modal &&
                strcmp(shell_wins[i].owner,
                       shell_wins[cur].id) == 0) {
                child = i;
                break;
            }
        }
        if (child == shell_nwins)
            return (int)cur;
        for (i = 0; i < nseen; i++)
            if (seen[i] == child)
                return -1;
        seen[nseen++] = child;
        cur = child;
    }
}

/* Hidden derived: non-top with minimized owner
 * ancestor (cycle-safe), byte-exact Rust hidden(). */
static int shell_hidden(uint32_t pos)
{
    uint32_t cur = pos, seen[SEAT_SHELL_MAX_WINS], nseen = 0;
    seen[nseen++] = cur;
    for (;;) {
        uint32_t opos, i;
        if (shell_wins[cur].kind == 0)
            return 0;
        if (!shell_win_find(shell_wins[cur].owner,
                strlen(shell_wins[cur].owner), &opos))
            return 0;
        if (shell_wins[opos].minimized)
            return 1;
        for (i = 0; i < nseen; i++)
            if (seen[i] == opos)
                return 0;
        seen[nseen++] = opos;
        cur = opos;
    }
}
/* Owned/popup descendants of wins[pos] (coupling). */
static uint32_t shell_coupled_count(uint32_t pos)
{
    uint32_t i, n = 0;
    for (i = 0; i < shell_nwins; i++) {
        uint32_t cur = i, seen[SEAT_SHELL_MAX_WINS],
                 nseen = 0;
        seen[nseen++] = cur;
        for (;;) {
            uint32_t opos, j;
            int cycle = 0;
            if (shell_wins[cur].kind == 0)
                break;
            if (strcmp(shell_wins[cur].owner,
                       shell_wins[pos].id) == 0) {
                n++;
                break;
            }
            if (!shell_win_find(shell_wins[cur].owner,
                    strlen(shell_wins[cur].owner), &opos))
                break;
            for (j = 0; j < nseen; j++)
                if (seen[j] == opos)
                    cycle = 1;
            if (cycle)
                break;
            seen[nseen++] = opos;
            cur = opos;
        }
    }
    return n;
}
/* " grab=1" / " min=1" / " hidden=1" when set. */
static int shell_append_grab_min(char *buf, size_t cap,
                                 size_t *len, uint32_t pos)
{
    int ok = 1;
    if (shell_wins[pos].grab)
        ok = ok && text_append_str(buf, cap, len, " grab=1");
    if (shell_wins[pos].minimized)
        ok = ok && text_append_str(buf, cap, len, " min=1");
    if (shell_wins[pos].maximized)
        ok = ok && text_append_str(buf, cap, len, " max=1");
    if (shell_wins[pos].flashing)
        ok = ok && text_append_str(buf, cap, len,
                                   " flash=1");
    if (shell_wins[pos].fullscreen)
        ok = ok && text_append_str(buf, cap, len,
                                   " fs=1");
    if (shell_hidden(pos))
        ok = ok && text_append_str(buf, cap, len,
                                   " hidden=1");
    if (shell_wins[pos].tooltip[0])
        ok = ok && text_append_str(buf, cap, len,
                                   " tooltip=") &&
             text_append_str(buf, cap, len,
                             shell_wins[pos].tooltip);
    return ok;
}

/* Render head + detail + counts + membrane label, same
 * bytes as Rust ShellState::render. detail is built by
 * the caller in a separate buffer. */
static int shell_render(char *buf, size_t cap, size_t *len,
                        const char *head, const char *detail)
{
    int ok = text_append_str(buf, cap, len, head) &&
        text_append_str(buf, cap, len, "\n") &&
        text_append_str(buf, cap, len, detail) &&
        text_append_str(buf, cap, len, "\nshell wins=") &&
        text_append_u32(buf, cap, len, shell_nwins) &&
        text_append_str(buf, cap, len, " tray=") &&
        text_append_u32(buf, cap, len, shell_ntray) &&
        text_append_str(buf, cap, len, " refused=") &&
        text_append_u64(buf, cap, len, shell_refused) &&
        text_append_str(buf, cap, len, " gen=") &&
        text_append_u64(buf, cap, len, shell_gen) &&
        text_append_str(buf, cap, len,
            "\nshell established=false (membrane records only; "
            "guest shell agent may originate records, "
            "no established guest session, no PC/VM)\n");
    return ok;
}

/* Catalog icon sha: exactly 64 lower hex (caller
 * checked length). Mirror Rust app arm. */
static int shell_app_sha_ok(const char *f)
{
    size_t i;
    for (i = 0; i < 64; i++)
        if (!((f[i] >= '0' && f[i] <= '9') ||
              (f[i] >= 'a' && f[i] <= 'f')))
            return 0;
    return 1;
}

/* Canonical envelope number: digits, no leading zero,
 * 1..19 digits, nonzero. 1 ok. */
static int shell_env_num(const char *f, size_t n,
                         uint64_t *out)
{
    uint64_t v = 0;
    size_t i;
    if (n == 0 || n > 19 || (n > 1 && f[0] == '0'))
        return 0;
    for (i = 0; i < n; i++) {
        if (f[i] < '0' || f[i] > '9')
            return 0;
        v = v * 10 + (uint64_t)(f[i] - '0');
    }
    if (v == 0)
        return 0;
    *out = v;
    return 1;
}
static int32_t handle_shell(const uint8_t *payload,
                            size_t payload_len,
                            uint8_t *out, size_t out_cap,
                            size_t *out_len)
{
    static char buf[70000];
    static char detail[70000];
    static char head[4400];
    const char *rec;
    size_t rlen, i, blen = 0, dlen = 0, hlen = 0;
    const char *f[130];
    size_t fl[130];
    int nf = 0, accepted = 0, ok;
    uint32_t pos;
    /* Envelope pending commit: origin -1 none, else
     * 0 host / 1 guest; committed at render iff the
     * inner record was accepted. env_refuse != NULL =
     * refuse whole before dispatch (gen++ like Rust). */
    int env_origin = -1;
    uint64_t env_epoch = 0, env_lsn = 0;
    const char *env_refuse = NULL;
    char env_refuse_buf[96];

    if (payload_len < 5 || payload_len > SEAT_SHELL_MAX ||
        get_u32le(payload) != SEAT_SHELL_VERSION)
        return STATUS_INVALID_PARAMETER;
    rec = (const char *)payload + 4;
    rlen = payload_len - 4;
    for (i = 0; i < rlen; i++)
        if (rec[i] < 0x20 || rec[i] > 0x7e)
            return STATUS_INVALID_PARAMETER;

    /* Envelope unwrap: env|host|epoch|lsn|<inner> /
     * env|guest|... Inner rides verbatim after the 4th
     * '|'. Snapshot/nested/malformed = bad-envelope;
     * epoch older than current = stale-epoch; same
     * epoch lsn <= last accepted = duplicate-lsn
     * (replay). Newer epoch resets lsn. Mirror Rust. */
    if ((rlen == 3 && memcmp(rec, "env", 3) == 0) ||
        (rlen >= 4 && memcmp(rec, "env|", 4) == 0)) {
        const char *p = rec + 4, *end = rec + rlen;
        const char *sep[3];
        int nsep = 0, bad = rlen == 3;
        const char *q;
        for (q = p; q < end && nsep < 3; q++)
            if (*q == '|')
                sep[nsep++] = q;
        if (!bad && nsep == 3) {
            const char *inner = sep[2] + 1;
            size_t ilen = (size_t)(end - inner);
            if (sep[0] - p == 4 &&
                memcmp(p, "host", 4) == 0)
                env_origin = 0;
            else if (sep[0] - p == 5 &&
                     memcmp(p, "guest", 5) == 0)
                env_origin = 1;
            if (env_origin < 0 ||
                !shell_env_num(sep[0] + 1,
                    (size_t)(sep[1] - sep[0] - 1),
                    &env_epoch) ||
                !shell_env_num(sep[1] + 1,
                    (size_t)(sep[2] - sep[1] - 1),
                    &env_lsn) ||
                ilen == 0 ||
                (ilen == 8 &&
                 memcmp(inner, "snapshot", 8) == 0) ||
                (ilen == 3 &&
                 memcmp(inner, "env", 3) == 0) ||
                (ilen >= 4 &&
                 memcmp(inner, "env|", 4) == 0))
                bad = 1;
            else if (env_epoch <
                     shell_env_epoch[env_origin]) {
                size_t el = 0;
                ok = text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        "stale-epoch ") &&
                    text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        env_origin ? "guest" : "host") &&
                    text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        " epoch=") &&
                    text_append_u64(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        env_epoch) &&
                    text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        " current=") &&
                    text_append_u64(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        shell_env_epoch[env_origin]);
                env_refuse_buf[el] = '\0';
                env_refuse = ok ? env_refuse_buf
                                : "stale-epoch";
            } else if (env_epoch ==
                           shell_env_epoch[env_origin] &&
                       env_lsn <=
                           shell_env_lsn[env_origin]) {
                size_t el = 0;
                ok = text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        "duplicate-lsn ") &&
                    text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        env_origin ? "guest" : "host") &&
                    text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        " epoch=") &&
                    text_append_u64(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        env_epoch) &&
                    text_append_str(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        " lsn=") &&
                    text_append_u64(env_refuse_buf,
                        sizeof(env_refuse_buf), &el,
                        env_lsn);
                env_refuse_buf[el] = '\0';
                env_refuse = ok ? env_refuse_buf
                                : "duplicate-lsn";
            } else {
                rec = inner;
                rlen = ilen;
            }
        } else {
            bad = 1;
        }
        if (bad) {
            env_origin = -1;
            env_refuse = "bad-envelope";
        }
    }

    /* Split on '|' (max 129 fields kept -- task-order
     * verb + 128 ids, 2026-12-25; every other arm
     * checks its exact field count, more = unknown). */
    f[0] = rec;
    for (i = 0; i < rlen; i++) {
        if (rec[i] == '|') {
            if (nf < 129) {
                fl[nf] = (size_t)(rec + i - f[nf]);
                nf++;
                if (nf < 129)
                    f[nf] = rec + i + 1;
            }
        }
    }
    if (nf < 129) {
        fl[nf] = (size_t)(rec + rlen - f[nf]);
        nf++;
    } else {
        nf = 130; /* too many fields: unknown-record */
    }

#define SHELL_REFUSE(reason) do { \
        shell_refused++; \
        hlen = 0; \
        ok = text_append_str(head, sizeof(head), &hlen, \
                 "shell refusal: ") && \
             text_append_str(head, sizeof(head), &hlen, reason); \
        accepted = 0; \
        dlen = 0; \
        ok = ok && text_append_str(detail, sizeof(detail), \
                 &dlen, "shell unchanged"); \
    } while (0)
#define SHELL_REFUSE_ID(prefix, idf, idn) do { \
        shell_refused++; \
        hlen = 0; \
        ok = text_append_str(head, sizeof(head), &hlen, \
                 "shell refusal: " prefix) && \
             text_append(head, sizeof(head), &hlen, idf, idn); \
        accepted = 0; \
        dlen = 0; \
        ok = ok && text_append_str(detail, sizeof(detail), \
                 &dlen, "shell unchanged"); \
    } while (0)
#define SHELL_ACCEPT(verb) do { \
        hlen = 0; \
        ok = text_append_str(head, sizeof(head), &hlen, \
                 "shell verb=" verb); \
        accepted = 1; \
    } while (0)
#define SHELL_ID_BAD(idf, idn) \
    ((idn) == 0 ? "empty-id" : \
     (idn) > SEAT_SHELL_MAX_ID ? "field-too-long" : NULL)

    ok = 1;
    if (env_refuse) {
        shell_gen++;
        SHELL_REFUSE(env_refuse);
    } else if (nf == 1 && shell_field_eq(f[0], fl[0], "snapshot")) {
        /* Query only: gen/refused untouched. Grouped
         * taskbar line mirrors shell-merge Host::taskbar
         * exact (guest records only), then id-sorted
         * window/tray lines. Groups sorted by name: walk
         * wins in id order collecting group order by
         * repeated min-scan (bounded 128, membrane). */
        uint32_t gi, wi;
        const char *done_group = NULL;
        SHELL_ACCEPT("snapshot");
        dlen = 0;
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "taskbar groups=");
        for (gi = 0; gi < shell_nwins; gi++) {
            const char *best = NULL;
            int first_id = 1;
            for (wi = 0; wi < shell_nwins; wi++) {
                const char *g = shell_wins[wi].group;
                if (shell_wins[wi].kind != 0)
                    continue; /* taskbar: top only */
                if (done_group && strcmp(g, done_group) <= 0)
                    continue;
                if (!best || strcmp(g, best) < 0)
                    best = g;
            }
            if (!best)
                break;
            if (done_group)
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen, " ");
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, best) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, ":[");
            for (wi = 0; wi < shell_nwins; wi++) {
                if (shell_wins[wi].kind != 0)
                    continue;
                if (strcmp(shell_wins[wi].group, best) != 0)
                    continue;
                if (!first_id)
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen, ",");
                first_id = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         shell_wins[wi].id);
            }
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "]");
            done_group = best;
        }
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, " tray=[");
        for (i = 0; i < shell_ntray; i++) {
            if (i > 0)
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen, ",");
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, shell_tray[i].id);
        }
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "] wins=") &&
             text_append_u32(detail, sizeof(detail), &dlen,
                 shell_nwins);
        for (i = 0; i < shell_nwins; i++)
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "\nwin ") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_wins[i].id) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " group=") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_wins[i].group) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " title=") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_wins[i].title) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " focused=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     shell_wins[i].focused) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " surface=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     shell_wins[i].surface) &&
                 (shell_wins[i].kind == 0 ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " owner=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_wins[i].owner) &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, " kind=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_wins[i].kind == 1
                           ? "owned" : "popup"))) &&
                 shell_append_modal_geom(detail,
                     sizeof(detail), &dlen, &shell_wins[i]) &&
                 shell_append_grab_min(detail,
                     sizeof(detail), &dlen, (uint32_t)i);
        for (i = 0; i < shell_ntray; i++)
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "\ntray ") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_tray[i].id) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " tip=") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_tray[i].tip) &&
                 (!shell_tray[i].hidden ||
                  text_append_str(detail, sizeof(detail),
                      &dlen, " hidden=1")) &&
                 (!shell_tray[i].icon[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " icon=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_tray[i].icon))) &&
                 (!shell_tray[i].px[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " px=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_tray[i].px))) &&
                 (!shell_tray[i].tooltip[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " tooltip=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_tray[i].tooltip)));
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "\npinned [");
        {
            uint32_t ord;
            int first_pin = 1;
            for (ord = 0; ord < SEAT_SHELL_MAX_PINS;
                 ord++)
                for (i = 0; i < shell_npins; i++)
                    if (shell_pins[i].order == ord) {
                        ok = ok && text_append_str(
                                 detail, sizeof(detail),
                                 &dlen,
                                 first_pin ? "" : ",") &&
                             text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, shell_pins[i].id) &&
                             text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, "@") &&
                             text_append_u32(
                                 detail, sizeof(detail),
                                 &dlen, ord);
                        first_pin = 0;
                    }
        }
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "]\ntoasts [");
        for (i = 0; i < shell_ntoasts; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     i ? "," : "") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_toasts[i].id) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "@") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_toasts[i].owner);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "]");
        for (i = 0; i < shell_ntoasts; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen, "\ntoast ") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_toasts[i].id) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " owner=") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_toasts[i].owner) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " title=") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_toasts[i].title);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "\njumps [");
        for (i = 0; i < shell_njumps; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     i ? "," : "") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_jumps[i].app) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, ":") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_jumps[i].section) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, ":") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, shell_jumps[i].order);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "]");
        for (i = 0; i < shell_njumps; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen, "\njump ") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_jumps[i].app) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_jumps[i].section) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, shell_jumps[i].order) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_jumps[i].label) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_jumps[i].target);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "\napps [");
        for (i = 0; i < shell_napps; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     i ? "," : "") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].id);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "]");
        for (i = 0; i < shell_napps; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen, "\napp|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].id) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].name) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].icon) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].sha) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|guest|guest|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].profile) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_apps[i].save) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, shell_apps[i].start);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "\nassocs [");
        for (i = 0; i < shell_nassocs; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     i ? "," : "") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_assocs[i].id) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, ":") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_assocs[i].ext);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "]");
        for (i = 0; i < shell_nassocs; i++)
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen, "\nassoc|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_assocs[i].id) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_assocs[i].ext) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_assocs[i].prio) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, shell_assocs[i].enabled) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, "|") &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, shell_assocs[i].mime);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "\nfocus-pending count=") &&
             text_append_u32(detail, sizeof(detail), &dlen,
                 shell_npending) &&
             text_append_str(detail, sizeof(detail), &dlen,
                 " ids=[");
        for (i = 0; i < shell_npending; i++)
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, i ? "," : "") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_pending[i].kind == 1 ? "focus:"
                     : shell_pending[i].kind == 2 ? "start:"
                     : shell_pending[i].kind == 3
                         ? "dismiss:"
                     : shell_pending[i].kind == 4
                         ? "restore:"
                     : shell_pending[i].kind == 5
                         ? "minimize:"
                     : shell_pending[i].kind == 6
                         ? "close:"
                     : shell_pending[i].kind == 8
                         ? "tray-context:"
                     : shell_pending[i].kind == 9
                         ? "tray-dblclick:"
                     : shell_pending[i].kind == 10
                         ? "tray-middleclick:"
                     : shell_pending[i].kind == 11
                         ? "launch:"
                     : shell_pending[i].kind == 12
                         ? "maximize:"
                     : shell_pending[i].kind == 13
                         ? "task-restore:"
                     : shell_pending[i].kind == 14
                         ? "pin:"
                     : shell_pending[i].kind == 15
                         ? "unpin:"
                     : shell_pending[i].kind == 16
                         ? "jump:"
                     : shell_pending[i].kind == 17
                         ? "task-order:" : "tray:") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_pending[i].id);
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "]");
        /* Snapshot binding line: this seat's own svc82-armed
         * record, byte-exact with Rust vmci-seat
         * SnapshotBinding, so presenters fetch armed truth
         * from the seat and an env copy cannot drift.
         * established=false always (membrane). */
        if (!logon_recorded)
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "\nshell binding state=unarmed "
                            "established=false");
        else if (!logon_recorded_sid[0] ||
                 !logon_recorded_profile[0])
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "\nshell binding "
                            "state=armed-record-incomplete "
                            "session=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     logon_recorded_session) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " established=false");
        else
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "\nshell binding state=armed sid=") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     logon_recorded_sid) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " session=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     logon_recorded_session) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " profile=") &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     logon_recorded_profile) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " established=false");
        /* Envelope truth lines, host then guest, only
         * origins with an accepted enveloped record;
         * byte-exact Rust snapshot_detail. */
        {
            int oi;
            for (oi = 0; oi < 2; oi++)
                if (shell_env_epoch[oi] > 0)
                    ok = ok && text_append_str(detail,
                            sizeof(detail), &dlen,
                            "\nshell envelope ") &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            oi ? "guest" : "host") &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " epoch=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen,
                            shell_env_epoch[oi]) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " lsn=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen,
                            shell_env_lsn[oi]) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " established=false");
        }
    } else if (shell_field_eq(f[0], fl[0], "win") &&
               (nf == 6 || nf == 8 || nf == 10 ||
                nf == 12 || nf == 13 || nf == 14 ||
                nf == 7 || nf == 9 || nf == 11 ||
                nf == 15 || nf == 16) &&
               /* Trailing tooltip strips to a known win
                * shape or this is not the win arm. */
               (nf == 6 || nf == 8 || nf == 10 ||
                nf == 12 || nf == 13 || nf == 14 ||
                nf == 15 ||
                (fl[nf - 1] >= 8 &&
                 memcmp(f[nf - 1], "tooltip:", 8) == 0))) {
        const char *bad;
        int win_tip = -1, win_base = nf;
        const char *win_tip_ref = NULL;
        size_t win_tip_len = 0;
        int win_tip_ok = shell_parse_win_tooltip(
            f, fl, nf, &win_tip, &win_tip_ref,
            &win_tip_len, &win_base);
        nf = win_base;
        uint32_t geom_has = 0, geom_w = 0, geom_h = 0;
        int32_t geom_x = 0, geom_y = 0;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (!win_tip_ok) {
            SHELL_REFUSE("bad-win-tooltip");
        } else if (bad) {
            SHELL_REFUSE(bad);
        } else if (fl[2] > SEAT_SHELL_MAX_GROUP ||
                   fl[3] > SEAT_SHELL_MAX_TITLE) {
            SHELL_REFUSE("field-too-long");
        } else if (fl[2] == 0) {
            SHELL_REFUSE("empty-group");
        } else if (shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("duplicate-window ", f[1], fl[1]);
        } else if (!(fl[4] == 1 &&
                     (f[4][0] == '0' || f[4][0] == '1'))) {
            SHELL_REFUSE("bad-focused");
        } else {
            uint64_t surf = 0;
            int surf_ok = fl[5] > 0;
            size_t k;
            for (k = 0; k < fl[5] && surf_ok; k++) {
                if (f[5][k] < '0' || f[5][k] > '9')
                    surf_ok = 0;
                else {
                    surf = surf * 10 + (uint64_t)(f[5][k] - '0');
                    if (surf > 0xffffffffull)
                        surf_ok = 0;
                }
            }
            if (!surf_ok) {
                SHELL_REFUSE("bad-surface");
            } else if (surf == 0) {
                SHELL_REFUSE("rail-surface-zero");
            } else if (nf >= 8 &&
                       !shell_field_eq(f[7], fl[7], "top") &&
                       !shell_field_eq(f[7], fl[7], "owned") &&
                       !shell_field_eq(f[7], fl[7], "popup")) {
                SHELL_REFUSE("bad-kind");
            } else if (nf >= 8 &&
                       (fl[6] == 0 ||
                        fl[6] > SEAT_SHELL_MAX_ID ||
                        (fl[6] == fl[1] &&
                         memcmp(f[6], f[1], fl[1]) == 0) ||
                        (shell_field_eq(f[7], fl[7], "top") !=
                         shell_field_eq(f[6], fl[6], "-")))) {
                SHELL_REFUSE("bad-owner");
            } else if (nf >= 10 &&
                       !(shell_field_eq(f[8], fl[8], "0") ||
                         (shell_field_eq(f[8], fl[8], "1") &&
                          shell_field_eq(f[7], fl[7],
                                         "owned")))) {
                SHELL_REFUSE("bad-modal");
            } else if (nf >= 10 &&
                       !shell_parse_geom(f[9], fl[9],
                           &geom_has, &geom_x, &geom_y,
                           &geom_w, &geom_h)) {
                SHELL_REFUSE("bad-geometry");
            } else if (nf >= 12 &&
                       !(shell_field_eq(f[10], fl[10], "0") ||
                         (shell_field_eq(f[10], fl[10], "1") &&
                          shell_field_eq(f[7], fl[7],
                                         "popup")))) {
                SHELL_REFUSE("bad-grab");
            } else if (nf >= 12 &&
                       !shell_field_eq(f[11], fl[11], "0") &&
                       !shell_field_eq(f[11], fl[11], "1")) {
                SHELL_REFUSE("bad-minimized");
            } else if (nf >= 13 &&
                       !(shell_field_eq(f[12], fl[12],
                                        "max:0") ||
                         (shell_field_eq(f[12], fl[12],
                                         "max:1") &&
                          shell_field_eq(f[7], fl[7],
                                         "top")))) {
                SHELL_REFUSE("bad-maximized");
            } else if (nf >= 14 &&
                       !(shell_field_eq(f[13], fl[13],
                                        "flash:0") ||
                         (shell_field_eq(f[13], fl[13],
                                         "flash:1") &&
                          shell_field_eq(f[7], fl[7],
                                         "top") &&
                          f[4][0] == '0'))) {
                SHELL_REFUSE("bad-flashing");
            } else if (nf == 15 &&
                       !(shell_field_eq(f[14], fl[14],
                                        "fs:0") ||
                         (shell_field_eq(f[14], fl[14],
                                         "fs:1") &&
                          shell_field_eq(f[7], fl[7],
                                         "top") &&
                          f[11][0] == '0'))) {
                SHELL_REFUSE("bad-fullscreen");
            } else if (win_tip == 1 && nf >= 8 &&
                       !shell_field_eq(f[7], fl[7],
                                       "top")) {
                SHELL_REFUSE("bad-win-tooltip");
            } else if (shell_nwins >= SEAT_SHELL_MAX_WINS) {
                SHELL_REFUSE("too-many-windows");
            } else {
                memmove(&shell_wins[pos + 1], &shell_wins[pos],
                    (shell_nwins - pos) *
                        sizeof(shell_wins[0]));
                shell_copy(shell_wins[pos].id, f[1], fl[1]);
                shell_copy(shell_wins[pos].group, f[2], fl[2]);
                shell_copy(shell_wins[pos].title, f[3], fl[3]);
                shell_wins[pos].focused =
                    f[4][0] == '1' ? 1 : 0;
                shell_wins[pos].surface = (uint32_t)surf;
                if (nf >= 8) {
                    shell_copy(shell_wins[pos].owner,
                               f[6], fl[6]);
                    shell_wins[pos].kind =
                        shell_field_eq(f[7], fl[7], "owned")
                            ? 1
                        : shell_field_eq(f[7], fl[7], "popup")
                            ? 2 : 0;
                } else {
                    strcpy(shell_wins[pos].owner, "-");
                    shell_wins[pos].kind = 0;
                }
                shell_wins[pos].modal =
                    nf >= 10 && f[8][0] == '1' ? 1 : 0;
                shell_wins[pos].has_geom =
                    nf >= 10 ? geom_has : 0;
                shell_wins[pos].grab =
                    nf >= 12 && f[10][0] == '1' ? 1 : 0;
                shell_wins[pos].minimized =
                    nf >= 12 && f[11][0] == '1' ? 1 : 0;
                shell_wins[pos].maximized =
                    nf >= 13 &&
                    shell_field_eq(f[12], fl[12], "max:1")
                        ? 1 : 0;
                shell_wins[pos].flashing =
                    nf >= 14 &&
                    shell_field_eq(f[13], fl[13],
                                   "flash:1")
                        ? 1 : 0;
                shell_wins[pos].fullscreen =
                    nf == 15 &&
                    shell_field_eq(f[14], fl[14],
                                   "fs:1")
                        ? 1 : 0;
                if (win_tip == 1)
                    shell_copy(shell_wins[pos].tooltip,
                               win_tip_ref, win_tip_len);
                else
                    shell_wins[pos].tooltip[0] = '\0';
                shell_wins[pos].gx = geom_x;
                shell_wins[pos].gy = geom_y;
                shell_wins[pos].gw = geom_w;
                shell_wins[pos].gh = geom_h;
                shell_nwins++;
                SHELL_ACCEPT("win");
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen, "win-added ") &&
                     text_append(detail, sizeof(detail), &dlen,
                         f[1], fl[1]) &&
                     text_append_str(detail, sizeof(detail),
                         &dlen, " group=") &&
                     text_append(detail, sizeof(detail), &dlen,
                         f[2], fl[2]) &&
                     text_append_str(detail, sizeof(detail),
                         &dlen, " rail_surface=") &&
                     text_append_u32(detail, sizeof(detail),
                         &dlen, (uint32_t)surf) &&
                     (shell_wins[pos].kind == 0 ||
                      (text_append_str(detail,
                           sizeof(detail), &dlen,
                           " owner=") &&
                       text_append(detail, sizeof(detail),
                           &dlen, f[6], fl[6]) &&
                       text_append_str(detail,
                           sizeof(detail), &dlen,
                           " kind=") &&
                       text_append(detail, sizeof(detail),
                           &dlen, f[7], fl[7]))) &&
                     shell_append_modal_geom(detail,
                         sizeof(detail), &dlen,
                         &shell_wins[pos]) &&
                     shell_append_grab_min(detail,
                         sizeof(detail), &dlen, pos);
            }
        }
    } else if (nf == 2 &&
               shell_field_eq(f[0], fl[0], "win-remove")) {
        const char *bad;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (shell_win_find(f[1], fl[1], &pos)) {
            /* Modal close returns focus to owner; queue
             * full refuses whole, modal stays. */
            char focus_return[SEAT_SHELL_MAX_ID + 1] = "";
            uint32_t opos;
            int npend = -1;
            if (shell_wins[pos].modal &&
                shell_win_find(shell_wins[pos].owner,
                    strlen(shell_wins[pos].owner), &opos))
                strcpy(focus_return, shell_wins[pos].owner);
            if (focus_return[0]) {
                uint32_t pi;
                int queued = 0;
                for (pi = 0; pi < shell_npending; pi++)
                    if (shell_pending[pi].kind == 1 &&
                        strcmp(shell_pending[pi].id,
                               focus_return) == 0)
                        queued = 1;
                if (!queued &&
                    shell_npending >= SEAT_SHELL_MAX_PENDING) {
                    SHELL_REFUSE("intent-queue-full");
                    goto win_remove_done;
                }
            }
            memmove(&shell_wins[pos], &shell_wins[pos + 1],
                (shell_nwins - pos - 1) *
                    sizeof(shell_wins[0]));
            shell_nwins--;
            /* Toast owner gone = toast gone (2026-12-24):
             * cascade so no dangling owner paints; the
             * guest agent sends toast-remove first, this
             * covers direct record senders exact. */
            {
                uint32_t ti = 0;
                while (ti < shell_ntoasts) {
                    if (strlen(shell_toasts[ti].owner) ==
                            fl[1] &&
                        memcmp(shell_toasts[ti].owner,
                               f[1], fl[1]) == 0) {
                        if (ti + 1 < shell_ntoasts)
                            memmove(
                                &shell_toasts[ti],
                                &shell_toasts[ti + 1],
                                (shell_ntoasts - ti - 1) *
                                    sizeof(
                                        shell_toasts[0]));
                        shell_ntoasts--;
                    } else {
                        ti++;
                    }
                }
            }
            shell_purge_pending(1, f[1], fl[1]);
            shell_purge_pending(3, f[1], fl[1]);
            shell_purge_pending(4, f[1], fl[1]);
            shell_purge_pending(5, f[1], fl[1]);
            shell_purge_pending(6, f[1], fl[1]);
            shell_purge_pending(12, f[1], fl[1]);
            shell_purge_pending(13, f[1], fl[1]);
            /* Pending drag order naming the closed
             * window is stale whole (mirror Rust). */
            {
                uint32_t qi = 0;
                while (qi < shell_npending) {
                    int hit = 0;
                    if (shell_pending[qi].kind == 17) {
                        const char *seg =
                            shell_pending[qi].id;
                        for (;;) {
                            const char *bar =
                                strchr(seg, '|');
                            size_t sn = bar
                                ? (size_t)(bar - seg)
                                : strlen(seg);
                            if (sn == fl[1] &&
                                memcmp(seg, f[1],
                                       sn) == 0)
                                hit = 1;
                            if (!bar)
                                break;
                            seg = bar + 1;
                        }
                    }
                    if (hit) {
                        memmove(&shell_pending[qi],
                            &shell_pending[qi + 1],
                            (shell_npending - qi - 1) *
                                sizeof(shell_pending[0]));
                        shell_npending--;
                    } else
                        qi++;
                }
            }
            if (focus_return[0])
                npend = shell_queue_intent(1, focus_return,
                    strlen(focus_return));
            SHELL_ACCEPT("win-remove");
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "win-removed ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 (!focus_return[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " focus-return=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, focus_return) &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, " focus-pending=") &&
                   text_append_u32(detail, sizeof(detail),
                       &dlen, (uint32_t)npend)));
            win_remove_done: ;
        } else {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        }
    } else if (nf >= 3 && nf <= 11 &&
               shell_field_eq(f[0], fl[0], "tray-add")) {
        const char *bad;
        uint64_t ohwnd = 0;
        uint32_t ouid = 0, ocb = 0, over = 0;
        int thidden = -1, ticon = -1, tbase = nf;
        int ttooltip = -1, ttbase = nf;
        int tpx = -1, tpbase = nf;
        const char *iref = NULL, *tref = NULL;
        const char *pref = NULL;
        size_t ireflen = 0, treflen = 0, preflen = 0;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (fl[2] > SEAT_SHELL_MAX_TITLE) {
            SHELL_REFUSE("field-too-long");
        } else if (!shell_parse_tray_tooltip(f, fl, nf,
                       &ttooltip, &tref, &treflen,
                       &ttbase)) {
            SHELL_REFUSE("bad-tray-tooltip");
        } else if (!shell_parse_tray_px(f, fl, ttbase,
                       &tpx, &pref, &preflen,
                       &tpbase)) {
            SHELL_REFUSE("bad-tray-px");
        } else if (!shell_parse_tray_icon(f, fl, tpbase,
                       &ticon, &iref, &ireflen, &tbase)) {
            SHELL_REFUSE("bad-tray-icon");
        } else if (tbase >= 7 &&
                   !shell_parse_tray_owner(f, fl, &ohwnd,
                       &ouid, &ocb, &over)) {
            SHELL_REFUSE("bad-tray-owner");
        } else if (!shell_parse_tray_hidden(f, fl, tbase,
                       &thidden)) {
            SHELL_REFUSE("bad-tray-hidden");
        } else if (shell_tray_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("duplicate-tray ", f[1], fl[1]);
        } else if (shell_ntray >= SEAT_SHELL_MAX_TRAY) {
            SHELL_REFUSE("too-many-tray");
        } else {
            memmove(&shell_tray[pos + 1], &shell_tray[pos],
                (shell_ntray - pos) * sizeof(shell_tray[0]));
            shell_copy(shell_tray[pos].id, f[1], fl[1]);
            shell_copy(shell_tray[pos].tip, f[2], fl[2]);
            shell_tray[pos].owner_hwnd = ohwnd;
            shell_tray[pos].uid = ouid;
            shell_tray[pos].callback = ocb;
            shell_tray[pos].version = over;
            shell_tray[pos].has_owner = tbase >= 7;
            shell_tray[pos].hidden =
                thidden == 1 ? 1u : 0u;
            if (ticon == 1)
                shell_copy(shell_tray[pos].icon, iref,
                           ireflen);
            else
                shell_tray[pos].icon[0] = '\0';
            if (tpx == 1)
                shell_copy(shell_tray[pos].px, pref,
                           preflen);
            else
                shell_tray[pos].px[0] = '\0';
            if (ttooltip == 1)
                shell_copy(shell_tray[pos].tooltip, tref,
                           treflen);
            else
                shell_tray[pos].tooltip[0] = '\0';
            shell_ntray++;
            SHELL_ACCEPT("tray-add");
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "tray-added ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 (tbase < 7 ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " owner=hwnd:") &&
                   text_append_u64(detail, sizeof(detail),
                       &dlen, ohwnd) &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, " uid=") &&
                   text_append_u32(detail, sizeof(detail),
                       &dlen, ouid) &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, " cb=") &&
                   text_append_u32(detail, sizeof(detail),
                       &dlen, ocb) &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, " ver=") &&
                   text_append_u32(detail, sizeof(detail),
                       &dlen, over))) &&
                 (thidden != 1 ||
                  text_append_str(detail, sizeof(detail),
                      &dlen, " hidden=1")) &&
                 (ticon != 1 ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " icon=") &&
                   text_append(detail, sizeof(detail),
                       &dlen, iref, ireflen))) &&
                 (tpx != 1 ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " px=") &&
                   text_append(detail, sizeof(detail),
                       &dlen, pref, preflen))) &&
                 (ttooltip != 1 ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " tooltip=") &&
                   text_append(detail, sizeof(detail),
                       &dlen, tref, treflen)));
        }
    } else if (nf >= 3 && nf <= 11 &&
               shell_field_eq(f[0], fl[0], "tray-update")) {
        const char *bad;
        uint64_t ohwnd = 0;
        uint32_t ouid = 0, ocb = 0, over = 0;
        int thidden = -1, ticon = -1, tbase = nf;
        int ttooltip = -1, ttbase = nf;
        int tpx = -1, tpbase = nf;
        const char *iref = NULL, *tref = NULL;
        const char *pref = NULL;
        size_t ireflen = 0, treflen = 0, preflen = 0;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (fl[2] > SEAT_SHELL_MAX_TITLE) {
            SHELL_REFUSE("field-too-long");
        } else if (!shell_parse_tray_tooltip(f, fl, nf,
                       &ttooltip, &tref, &treflen,
                       &ttbase)) {
            SHELL_REFUSE("bad-tray-tooltip");
        } else if (!shell_parse_tray_px(f, fl, ttbase,
                       &tpx, &pref, &preflen,
                       &tpbase)) {
            SHELL_REFUSE("bad-tray-px");
        } else if (!shell_parse_tray_icon(f, fl, tpbase,
                       &ticon, &iref, &ireflen, &tbase)) {
            SHELL_REFUSE("bad-tray-icon");
        } else if (tbase >= 7 &&
                   !shell_parse_tray_owner(f, fl, &ohwnd,
                       &ouid, &ocb, &over)) {
            SHELL_REFUSE("bad-tray-owner");
        } else if (!shell_parse_tray_hidden(f, fl, tbase,
                       &thidden)) {
            SHELL_REFUSE("bad-tray-hidden");
        } else if (shell_tray_find(f[1], fl[1], &pos)) {
            shell_copy(shell_tray[pos].tip, f[2], fl[2]);
            if (tbase >= 7) {
                shell_tray[pos].owner_hwnd = ohwnd;
                shell_tray[pos].uid = ouid;
                shell_tray[pos].callback = ocb;
                shell_tray[pos].version = over;
                shell_tray[pos].has_owner = 1;
            }
            if (thidden >= 0)
                shell_tray[pos].hidden = (uint32_t)thidden;
            if (ticon == 1)
                shell_copy(shell_tray[pos].icon, iref,
                           ireflen);
            else if (ticon == 0)
                shell_tray[pos].icon[0] = '\0';
            if (tpx == 1)
                shell_copy(shell_tray[pos].px, pref,
                           preflen);
            else if (tpx == 0)
                shell_tray[pos].px[0] = '\0';
            if (ttooltip == 1)
                shell_copy(shell_tray[pos].tooltip, tref,
                           treflen);
            else if (ttooltip == 0)
                shell_tray[pos].tooltip[0] = '\0';
            SHELL_ACCEPT("tray-update");
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "tray-updated ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " tip=") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[2], fl[2]) &&
                 (!shell_tray[pos].hidden ||
                  text_append_str(detail, sizeof(detail),
                      &dlen, " hidden=1")) &&
                 (!shell_tray[pos].icon[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " icon=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_tray[pos].icon))) &&
                 (!shell_tray[pos].px[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " px=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_tray[pos].px))) &&
                 (!shell_tray[pos].tooltip[0] ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " tooltip=") &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, shell_tray[pos].tooltip)));
        } else {
            SHELL_REFUSE_ID("stale-tray ", f[1], fl[1]);
        }
    } else if (nf == 2 &&
               shell_field_eq(f[0], fl[0], "tray-remove")) {
        const char *bad;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (shell_tray_find(f[1], fl[1], &pos)) {
            memmove(&shell_tray[pos], &shell_tray[pos + 1],
                (shell_ntray - pos - 1) *
                    sizeof(shell_tray[0]));
            shell_ntray--;
            shell_purge_pending(2, f[1], fl[1]);
            shell_purge_pending(7, f[1], fl[1]);
            shell_purge_pending(8, f[1], fl[1]);
            shell_purge_pending(9, f[1], fl[1]);
            shell_purge_pending(10, f[1], fl[1]);
            SHELL_ACCEPT("tray-remove");
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "tray-removed ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]);
        } else {
            SHELL_REFUSE_ID("stale-tray ", f[1], fl[1]);
        }
    } else if (nf == 2 && shell_field_eq(f[0], fl[0], "click")) {
        const char *bad;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (shell_win_find(f[1], fl[1], &pos)) {
            int target = shell_modal_target(pos);
            int npend;
            /* Task-button toggle (2026-12-24 classic
             * taskbar, vmci-seat mirror): click on the
             * already-focused top window (guest focused
             * truth, not minimized, no modal child)
             * queues minimize kind 5 instead of focus
             * kind 1. Truth stays guest-originated:
             * nothing flips here; guest agent applies
             * kind 5 and re-originates min/focused. */
            int toggle = target >= 0 &&
                (uint32_t)target == pos &&
                shell_wins[pos].focused &&
                shell_wins[pos].kind == 0 &&
                !shell_wins[pos].minimized;
            /* Minimized chain of target, topmost first. */
            uint32_t restore_pos[SEAT_SHELL_MAX_WINS];
            uint32_t nrestore = 0, ri;
            if (target < 0) {
                SHELL_REFUSE("modal-cycle");
                goto click_done;
            }
            {
                uint32_t cur = (uint32_t)target,
                         seen[SEAT_SHELL_MAX_WINS], nseen = 0;
                for (;;) {
                    uint32_t opos, j;
                    int cycle = 0;
                    for (j = 0; j < nseen; j++)
                        if (seen[j] == cur)
                            cycle = 1;
                    if (cycle)
                        break;
                    seen[nseen++] = cur;
                    if (shell_wins[cur].minimized)
                        restore_pos[nrestore++] = cur;
                    if (shell_wins[cur].kind == 0)
                        break;
                    if (!shell_win_find(
                            shell_wins[cur].owner,
                            strlen(shell_wins[cur].owner),
                            &opos))
                        break;
                    cur = opos;
                }
                for (ri = 0; ri < nrestore / 2; ri++) {
                    uint32_t t = restore_pos[ri];
                    restore_pos[ri] =
                        restore_pos[nrestore - 1 - ri];
                    restore_pos[nrestore - 1 - ri] = t;
                }
            }
            {
                uint32_t need = 0, pi;
                int focus_queued = 0;
                for (ri = 0; ri < nrestore; ri++) {
                    int q = 0;
                    for (pi = 0; pi < shell_npending; pi++)
                        if (shell_pending[pi].kind == 4 &&
                            strcmp(shell_pending[pi].id,
                                shell_wins[restore_pos[ri]]
                                    .id) == 0)
                            q = 1;
                    if (!q)
                        need++;
                }
                for (pi = 0; pi < shell_npending; pi++)
                    if (shell_pending[pi].kind ==
                            (toggle ? 5 : 1) &&
                        strcmp(shell_pending[pi].id,
                               shell_wins[target].id) == 0)
                        focus_queued = 1;
                if (!focus_queued)
                    need++;
                if (shell_npending + need >
                    SEAT_SHELL_MAX_PENDING) {
                    SHELL_REFUSE("intent-queue-full");
                    goto click_done;
                }
            }
            for (ri = 0; ri < nrestore; ri++)
                shell_queue_intent(4,
                    shell_wins[restore_pos[ri]].id,
                    strlen(shell_wins[restore_pos[ri]].id));
            npend = shell_queue_intent(toggle ? 5 : 1,
                shell_wins[target].id,
                strlen(shell_wins[target].id));
            if (npend < 0) {
                SHELL_REFUSE("intent-queue-full");
            } else {
            SHELL_ACCEPT("click");
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "click ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     toggle
                         ? " route=guest-minimize-toggle group="
                         : (uint32_t)target == pos
                         ? " route=guest-focus group="
                         : " route=guest-focus-modal modal=") &&
                 ((uint32_t)target == pos ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, shell_wins[target].id) &&
                   text_append_str(detail, sizeof(detail),
                       &dlen, " group="))) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     shell_wins[target].group) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " rail_surface=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     shell_wins[target].surface) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     toggle ? " minimize-pending="
                            : " focus-pending=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     (uint32_t)npend);
            if (nrestore) {
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         " restore=[");
                for (ri = 0; ri < nrestore; ri++)
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             ri ? "," : "") &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             shell_wins[restore_pos[ri]].id);
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen, "]");
            }
            }
            click_done: ;
        } else {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        }
    } else if (nf == 3 &&
               shell_field_eq(f[0], fl[0], "grab")) {
        const char *bad;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else if (!shell_field_eq(f[2], fl[2], "0") &&
                   !shell_field_eq(f[2], fl[2], "1")) {
            SHELL_REFUSE("bad-grab");
        } else if (shell_wins[pos].kind != 2) {
            SHELL_REFUSE("bad-grab");
        } else {
            shell_wins[pos].grab = f[2][0] == '1' ? 1 : 0;
            SHELL_ACCEPT("grab");
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, "grab ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " grab=") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, shell_wins[pos].grab);
        }
    } else if (nf == 2 &&
               shell_field_eq(f[0], fl[0], "dismiss")) {
        const char *bad;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else if (shell_wins[pos].kind != 2) {
            SHELL_REFUSE("bad-dismiss");
        } else if (!shell_wins[pos].grab) {
            SHELL_REFUSE("not-grabbed");
        } else {
            int npend = shell_queue_intent(3, f[1], fl[1]);
            if (npend < 0) {
                SHELL_REFUSE("intent-queue-full");
            } else {
                SHELL_ACCEPT("dismiss");
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen, "dismiss ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[1], fl[1]) &&
                     text_append_str(detail, sizeof(detail),
                         &dlen, " route=guest-dismiss grab=1"
                                " dismiss-pending=") &&
                     text_append_u32(detail, sizeof(detail),
                         &dlen, (uint32_t)npend);
            }
        }
    } else if (nf == 2 &&
               (shell_field_eq(f[0], fl[0],
                               "task-restore") ||
                shell_field_eq(f[0], fl[0],
                               "task-minimize") ||
                shell_field_eq(f[0], fl[0],
                               "task-maximize") ||
                shell_field_eq(f[0], fl[0],
                               "task-close"))) {
        /* Classic task menu host intents (2026-12-24,
         * svc86 mirror exact): top only, already-
         * minimized / modal-open refuse whole, guest
         * min truth never faked host-side. */
        const char *bad;
        int is_min = shell_field_eq(f[0], fl[0],
                                    "task-minimize");
        int is_max = shell_field_eq(f[0], fl[0],
                                    "task-maximize");
        int is_restore = shell_field_eq(f[0], fl[0],
                                    "task-restore");
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else if (shell_wins[pos].kind != 0) {
            SHELL_REFUSE_ID("not-task-window ",
                            f[1], fl[1]);
        } else if ((is_min || is_max) &&
                   shell_wins[pos].minimized) {
            SHELL_REFUSE_ID("already-minimized ",
                            f[1], fl[1]);
        } else if (is_max && shell_wins[pos].maximized) {
            SHELL_REFUSE_ID("already-maximized ",
                            f[1], fl[1]);
        } else if (is_restore &&
                   !shell_wins[pos].minimized &&
                   !shell_wins[pos].maximized) {
            SHELL_REFUSE_ID("not-restorable ",
                            f[1], fl[1]);
        } else if (!is_min && !is_max && !is_restore &&
                   shell_modal_target(pos) < 0) {
            SHELL_REFUSE("modal-cycle");
        } else if (!is_min && !is_max && !is_restore &&
                   shell_modal_target(pos) != (int)pos) {
            shell_refused++;
            hlen = 0;
            ok = text_append_str(head, sizeof(head),
                     &hlen,
                     "shell refusal: modal-open modal=")
                 && text_append_str(head, sizeof(head),
                     &hlen,
                     shell_wins[shell_modal_target(pos)]
                         .id);
            accepted = 0;
            dlen = 0;
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     "shell unchanged");
        } else {
            int npend = shell_queue_intent(
                is_restore ? 13 : is_min ? 5
                : is_max ? 12 : 6, f[1], fl[1]);
            if (npend < 0) {
                SHELL_REFUSE("intent-queue-full");
            } else {
                if (is_restore) {
                    SHELL_ACCEPT("task-restore");
                } else if (is_min) {
                    SHELL_ACCEPT("task-minimize");
                } else if (is_max) {
                    SHELL_ACCEPT("task-maximize");
                } else {
                    SHELL_ACCEPT("task-close");
                }
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         is_restore ? "task-restore "
                         : is_min ? "task-minimize "
                         : is_max ? "task-maximize "
                                : "task-close ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[1], fl[1]) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen,
                         is_restore
                             ? " route=guest-restore"
                               " task-restore-pending="
                         : is_min
                             ? " route=guest-minimize"
                               " minimize-pending="
                         : is_max
                             ? " route=guest-maximize"
                               " maximize-pending="
                             : " route=guest-close"
                               " close-pending=") &&
                     text_append_u32(detail,
                         sizeof(detail), &dlen,
                         (uint32_t)npend);
            }
        }
    } else if (nf == 2 &&
               shell_field_eq(f[0], fl[0], "focus")) {
        /* Guest-originated focus flip (2026-12-25
         * weave): relevance plain -- seat ring owns
         * shared truth both faces paint into, one
         * taskbar; Rust vmci-seat + shell-merge accept
         * focus|id (241480b) but this answerer refused
         * it unknown-record, so the guest face kept
         * painting the old window pressed. Mirror the
         * Rust arm exact: empty-id / field-too-long /
         * stale-window / already-focused (sole focused,
         * not minimized) refuse whole; target sole
         * focused, minimized clears, flashing stops. */
        const char *bad;
        uint32_t wi, nfoc = 0, focpos = 0;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        for (wi = 0; wi < shell_nwins; wi++)
            if (shell_wins[wi].focused) {
                nfoc++;
                focpos = wi;
            }
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else if (nfoc == 1 && focpos == pos &&
                   !shell_wins[pos].minimized) {
            SHELL_REFUSE_ID("already-focused ",
                            f[1], fl[1]);
        } else {
            for (wi = 0; wi < shell_nwins; wi++)
                shell_wins[wi].focused =
                    wi == pos ? 1 : 0;
            shell_wins[pos].minimized = 0;
            shell_wins[pos].flashing = 0;
            SHELL_ACCEPT("focus");
            dlen = 0;
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen, "focus ") &&
                 text_append(detail, sizeof(detail),
                     &dlen, f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " focused=1");
        }
    } else if (nf == 2 &&
               (shell_field_eq(f[0], fl[0],
                               "maximize") ||
                shell_field_eq(f[0], fl[0],
                               "unmaximize"))) {
        /* Guest-originated maximized flip (2026-12-25
         * weave): same gap family -- Rust vmci-seat +
         * shell-merge accept maximize|id /
         * unmaximize|id (41741b3), this answerer
         * refused unknown-record, so guest max= truth
         * came from win-add only. Mirror Rust exact
         * refusal order: empty-id / field-too-long /
         * stale-window / not-task-window, then
         * maximize already-minimized before already-
         * maximized; unmaximize not-restorable. */
        const char *bad;
        int is_max = shell_field_eq(f[0], fl[0],
                                    "maximize");
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else if (shell_wins[pos].kind != 0) {
            SHELL_REFUSE_ID("not-task-window ",
                            f[1], fl[1]);
        } else if (is_max && shell_wins[pos].minimized) {
            SHELL_REFUSE_ID("already-minimized ",
                            f[1], fl[1]);
        } else if (is_max && shell_wins[pos].maximized) {
            SHELL_REFUSE_ID("already-maximized ",
                            f[1], fl[1]);
        } else if (!is_max &&
                   !shell_wins[pos].maximized) {
            SHELL_REFUSE_ID("not-restorable ",
                            f[1], fl[1]);
        } else {
            shell_wins[pos].maximized = is_max ? 1 : 0;
            if (is_max) { SHELL_ACCEPT("maximize"); }
            else { SHELL_ACCEPT("unmaximize"); }
            dlen = 0;
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     is_max ? "maximize "
                            : "unmaximize ") &&
                 text_append(detail, sizeof(detail),
                     &dlen, f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, is_max ? " max=1" : " max=0");
        }
    } else if (nf == 2 &&
               (shell_field_eq(f[0], fl[0],
                               "fullscreen") ||
                shell_field_eq(f[0], fl[0],
                               "unfullscreen"))) {
        /* Guest-originated fullscreen flip
         * (2026-12-25 weave): relevance plain -- seat
         * ring owns shared window truth both faces
         * paint into, one root/session/shell/profile;
         * host kind14/15 asked, but a guest window
         * going fullscreen itself never told the host
         * presenter. Mirror the maximize arm exact
         * refusal order: empty-id / field-too-long /
         * stale-window / not-task-window, then
         * fullscreen already-minimized before already-
         * fullscreen; unfullscreen not-fullscreen.
         * Reply fs=1 / fs=0 is the truth both faces
         * paint; intent never fakes it. */
        const char *bad;
        int is_fs = shell_field_eq(f[0], fl[0],
                                   "fullscreen");
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else if (shell_wins[pos].kind != 0) {
            SHELL_REFUSE_ID("not-task-window ",
                            f[1], fl[1]);
        } else if (is_fs && shell_wins[pos].minimized) {
            SHELL_REFUSE_ID("already-minimized ",
                            f[1], fl[1]);
        } else if (is_fs && shell_wins[pos].fullscreen) {
            SHELL_REFUSE_ID("already-fullscreen ",
                            f[1], fl[1]);
        } else if (!is_fs &&
                   !shell_wins[pos].fullscreen) {
            SHELL_REFUSE_ID("not-fullscreen ",
                            f[1], fl[1]);
        } else {
            shell_wins[pos].fullscreen = is_fs ? 1 : 0;
            if (is_fs) { SHELL_ACCEPT("fullscreen"); }
            else { SHELL_ACCEPT("unfullscreen"); }
            dlen = 0;
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     is_fs ? "fullscreen "
                           : "unfullscreen ") &&
                 text_append(detail, sizeof(detail),
                     &dlen, f[1], fl[1]) &&
                 text_append_str(detail,
                     sizeof(detail), &dlen,
                     is_fs ? " fs=1" : " fs=0");
        }
    } else if (nf == 2 &&
               (shell_field_eq(f[0], fl[0], "minimize") ||
                shell_field_eq(f[0], fl[0], "restore"))) {
        const char *bad;
        int minimized =
            shell_field_eq(f[0], fl[0], "minimize");
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (!shell_win_find(f[1], fl[1], &pos)) {
            SHELL_REFUSE_ID("stale-window ", f[1], fl[1]);
        } else {
            shell_wins[pos].minimized =
                minimized ? 1 : 0;
            /* Minimized is never fullscreen (win fs:1
             * rule exact): minimize clears fs truth. */
            if (minimized)
                shell_wins[pos].fullscreen = 0;
            if (minimized) { SHELL_ACCEPT("minimize"); }
            else { SHELL_ACCEPT("restore"); }
            dlen = 0;
            ok = ok && text_append_str(detail, sizeof(detail),
                     &dlen, minimized ? "minimize "
                                      : "restore ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " min=") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, minimized ? 1 : 0) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " coupled=") &&
                 text_append_u32(detail, sizeof(detail),
                     &dlen, shell_coupled_count(pos));
        }
    } else if ((nf == 4 &&
                shell_field_eq(f[0], fl[0],
                               "toast-add")) ||
               (nf == 2 &&
                shell_field_eq(f[0], fl[0],
                               "toast-remove"))) {
        /* Toast truth (2026-12-24 guest toast
         * origination): exact host grammar, mirror
         * Rust vmci-seat/shell-merge + plasma parse.
         * id toast:<slug>, owner current top window
         * either side, title 1..128 no lead/trail/
         * control, cap 8, re-add updates in place,
         * stale remove refuses whole. */
        int is_add = shell_field_eq(f[0], fl[0],
                                    "toast-add");
        int id_bad = 0;
        uint32_t ti, at = SEAT_SHELL_MAX_TOASTS;
        size_t ci;
        shell_gen++;
        if (fl[1] > SEAT_SHELL_MAX_ID ||
            fl[1] < 7 ||
            memcmp(f[1], "toast:", 6) != 0 ||
            !((f[1][6] >= 'a' && f[1][6] <= 'z') ||
              (f[1][6] >= '0' && f[1][6] <= '9')))
            id_bad = 1;
        for (ci = 7; !id_bad && ci < fl[1]; ci++) {
            char c = f[1][ci];
            if (!((c >= 'a' && c <= 'z') ||
                  (c >= '0' && c <= '9') ||
                  c == '.' || c == '_' || c == '-'))
                id_bad = 1;
        }
        for (ti = 0; ti < shell_ntoasts; ti++)
            if (strlen(shell_toasts[ti].id) == fl[1] &&
                memcmp(shell_toasts[ti].id, f[1],
                       fl[1]) == 0)
                at = ti;
        if (id_bad) {
            SHELL_REFUSE_ID("bad-toast ", f[1], fl[1]);
        } else if (!is_add) {
            if (at == SEAT_SHELL_MAX_TOASTS) {
                SHELL_REFUSE_ID("stale-toast ",
                                f[1], fl[1]);
            } else {
                if (at + 1 < shell_ntoasts)
                    memmove(&shell_toasts[at],
                        &shell_toasts[at + 1],
                        (shell_ntoasts - at - 1) *
                            sizeof(shell_toasts[0]));
                shell_ntoasts--;
                SHELL_ACCEPT("toast-remove");
                dlen = 0;
                ok = ok && text_append_str(
                         detail, sizeof(detail),
                         &dlen, "toast-removed ") &&
                     text_append(detail,
                         sizeof(detail), &dlen,
                         f[1], fl[1]) &&
                     text_append_str(
                         detail, sizeof(detail),
                         &dlen, " toasts=") &&
                     text_append_u32(
                         detail, sizeof(detail),
                         &dlen, shell_ntoasts);
            }
        } else {
            int shape_bad = 0, owner_top = 0;
            uint32_t opos;
            if (fl[2] > SEAT_SHELL_MAX_ID ||
                !((fl[2] > 6 &&
                   memcmp(f[2], "linux:", 6) == 0) ||
                  (fl[2] > 5 &&
                   memcmp(f[2], "hwnd:", 5) == 0)) ||
                fl[3] == 0 ||
                fl[3] > SEAT_SHELL_MAX_TITLE ||
                f[3][0] == ' ' ||
                f[3][fl[3] - 1] == ' ')
                shape_bad = 1;
            for (ci = 0; !shape_bad && ci < fl[3];
                 ci++)
                if ((unsigned char)f[3][ci] < 32 ||
                    (unsigned char)f[3][ci] > 126)
                    shape_bad = 1;
            if (shape_bad) {
                SHELL_REFUSE_ID("bad-toast ",
                                f[1], fl[1]);
            } else if (at == SEAT_SHELL_MAX_TOASTS &&
                       shell_ntoasts >=
                           SEAT_SHELL_MAX_TOASTS) {
                SHELL_REFUSE("too-many-toasts");
            } else {
                if (shell_win_find(f[2], fl[2], &opos) &&
                    shell_wins[opos].kind == 0)
                    owner_top = 1;
                if (!owner_top) {
                    SHELL_REFUSE_ID(
                        "bad-toast-owner ",
                        f[2], fl[2]);
                } else {
                    int updated =
                        at != SEAT_SHELL_MAX_TOASTS;
                    if (!updated)
                        at = shell_ntoasts++;
                    memcpy(shell_toasts[at].id,
                           f[1], fl[1]);
                    shell_toasts[at].id[fl[1]] = '\0';
                    memcpy(shell_toasts[at].owner,
                           f[2], fl[2]);
                    shell_toasts[at].owner[fl[2]] =
                        '\0';
                    memcpy(shell_toasts[at].title,
                           f[3], fl[3]);
                    shell_toasts[at].title[fl[3]] =
                        '\0';
                    SHELL_ACCEPT("toast-add");
                    dlen = 0;
                    ok = ok && text_append_str(
                             detail, sizeof(detail),
                             &dlen, updated
                                 ? "toast-updated "
                                 : "toast-added ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[1], fl[1]) &&
                         text_append_str(
                             detail, sizeof(detail),
                             &dlen, " owner=") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[2], fl[2]) &&
                         text_append_str(
                             detail, sizeof(detail),
                             &dlen, " toasts=") &&
                         text_append_u32(
                             detail, sizeof(detail),
                             &dlen, shell_ntoasts);
                }
            }
        }
    } else if ((nf == 6 &&
                shell_field_eq(f[0], fl[0],
                               "jump-add")) ||
               (nf == 4 &&
                (shell_field_eq(f[0], fl[0],
                                "jump-remove") ||
                 shell_field_eq(f[0], fl[0],
                                "jump")))) {
        /* Jump List truth + jump intent (2026-12-24):
         * mirror Rust vmci-seat/shell-merge + plasma
         * exact. Key (app,section,order 0..15), cap
         * 64, re-add updates in place; host jump|
         * queues kind 16 by key only, stale refuses. */
        int is_add = shell_field_eq(f[0], fl[0],
                                    "jump-add");
        int is_remove = shell_field_eq(f[0], fl[0],
                                       "jump-remove");
        int app_bad = 0, shape_bad = 0;
        uint32_t ji, at = SEAT_SHELL_MAX_JUMPS;
        uint64_t ord64 = 0;
        int ord_ok;
        size_t ci;
        char key[97];
        size_t klen = 0;
        shell_gen++;
        if (fl[1] == 0 || fl[1] > SEAT_SHELL_MAX_ID ||
            shell_field_eq(f[1], fl[1], "tray:start") ||
            shell_field_eq(f[1], fl[1],
                           "tray:identity") ||
            shell_field_eq(f[1], fl[1], "tray:profile") ||
            !((f[1][0] >= 'a' && f[1][0] <= 'z') ||
              (f[1][0] >= '0' && f[1][0] <= '9')))
            app_bad = 1;
        for (ci = 1; !app_bad && ci < fl[1]; ci++) {
            char c = f[1][ci];
            if (!((c >= 'a' && c <= 'z') ||
                  (c >= '0' && c <= '9') ||
                  c == '.' || c == '_' || c == '-'))
                app_bad = 1;
        }
        ord_ok = shell_parse_u64(f[3], fl[3], "",
                                 &ord64) && ord64 < 16;
        if (fl[3] > 1 && f[3][0] == '0')
            ord_ok = 0;
        if (app_bad ||
            !(shell_field_eq(f[2], fl[2], "pinned") ||
              shell_field_eq(f[2], fl[2], "recent") ||
              shell_field_eq(f[2], fl[2], "custom") ||
              shell_field_eq(f[2], fl[2], "task")) ||
            !ord_ok)
            shape_bad = 1;
        for (ji = 0; ji < shell_njumps; ji++)
            if (strlen(shell_jumps[ji].app) == fl[1] &&
                memcmp(shell_jumps[ji].app, f[1],
                       fl[1]) == 0 &&
                strlen(shell_jumps[ji].section) ==
                    fl[2] &&
                memcmp(shell_jumps[ji].section, f[2],
                       fl[2]) == 0 &&
                shell_jumps[ji].order ==
                    (uint32_t)ord64)
                at = ji;
        /* key app:section:order for detail/pending */
        if (!shape_bad) {
            memcpy(key, f[1], fl[1]);
            klen = fl[1];
            key[klen++] = ':';
            memcpy(key + klen, f[2], fl[2]);
            klen += fl[2];
            key[klen++] = ':';
            if (ord64 >= 10)
                key[klen++] =
                    (char)('0' + ord64 / 10);
            key[klen++] = (char)('0' + ord64 % 10);
            key[klen] = '\0';
        }
        if (shape_bad) {
            hlen = 0;
            ok = ok && text_append_str(head,
                     sizeof(head), &hlen,
                     "shell refusal: bad-jump ") &&
                 text_append(head, sizeof(head), &hlen,
                     f[1], fl[1]) &&
                 text_append_str(head, sizeof(head),
                     &hlen, " ") &&
                 text_append(head, sizeof(head), &hlen,
                     f[2], fl[2]) &&
                 text_append_str(head, sizeof(head),
                     &hlen, " ") &&
                 text_append(head, sizeof(head), &hlen,
                     f[3], fl[3]);
            shell_refused++;
            accepted = 0;
            dlen = 0;
            ok = ok && text_append_str(detail,
                     sizeof(detail), &dlen,
                     "shell unchanged");
        } else if (!is_add && !is_remove) {
            if (at == SEAT_SHELL_MAX_JUMPS) {
                hlen = 0;
                ok = ok && text_append_str(head,
                         sizeof(head), &hlen,
                         "shell refusal: stale-jump ") &&
                     text_append(head, sizeof(head),
                         &hlen, f[1], fl[1]) &&
                     text_append_str(head, sizeof(head),
                         &hlen, " ") &&
                     text_append(head, sizeof(head),
                         &hlen, f[2], fl[2]) &&
                     text_append_str(head, sizeof(head),
                         &hlen, " ") &&
                     text_append_u32(head, sizeof(head),
                         &hlen, (uint32_t)ord64);
                shell_refused++;
                accepted = 0;
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         "shell unchanged");
            } else {
                int npend = shell_queue_intent(
                    16, key, klen);
                if (npend < 0) {
                    SHELL_REFUSE("intent-queue-full");
                } else {
                    SHELL_ACCEPT("jump");
                    dlen = 0;
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             "jump ") &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             key) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             " route=guest-jump"
                             " pending=") &&
                         text_append_u32(detail,
                             sizeof(detail), &dlen,
                             (uint32_t)npend);
                }
            }
        } else if (is_remove) {
            if (at == SEAT_SHELL_MAX_JUMPS) {
                hlen = 0;
                ok = ok && text_append_str(head,
                         sizeof(head), &hlen,
                         "shell refusal: stale-jump ") &&
                     text_append(head, sizeof(head),
                         &hlen, f[1], fl[1]) &&
                     text_append_str(head, sizeof(head),
                         &hlen, " ") &&
                     text_append(head, sizeof(head),
                         &hlen, f[2], fl[2]) &&
                     text_append_str(head, sizeof(head),
                         &hlen, " ") &&
                     text_append_u32(head, sizeof(head),
                         &hlen, (uint32_t)ord64);
                shell_refused++;
                accepted = 0;
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         "shell unchanged");
            } else {
                if (at + 1 < shell_njumps)
                    memmove(&shell_jumps[at],
                        &shell_jumps[at + 1],
                        (shell_njumps - at - 1) *
                            sizeof(shell_jumps[0]));
                shell_njumps--;
                shell_purge_pending(16, key, klen);
                SHELL_ACCEPT("jump-remove");
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         "jump-removed ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[1], fl[1]) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen, " ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[2], fl[2]) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen, " ") &&
                     text_append_u32(detail,
                         sizeof(detail), &dlen,
                         (uint32_t)ord64) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen,
                         " jumps=") &&
                     text_append_u32(detail,
                         sizeof(detail), &dlen,
                         shell_njumps);
            }
        } else {
            int text_bad = 0;
            if (fl[4] == 0 ||
                fl[4] > SEAT_SHELL_MAX_TITLE ||
                f[4][0] == ' ' ||
                f[4][fl[4] - 1] == ' ' ||
                fl[5] == 0 || fl[5] > 256 ||
                f[5][0] == ' ' ||
                f[5][fl[5] - 1] == ' ')
                text_bad = 1;
            for (ci = 0; !text_bad && ci < fl[4]; ci++)
                if ((unsigned char)f[4][ci] < 32 ||
                    (unsigned char)f[4][ci] > 126)
                    text_bad = 1;
            for (ci = 0; !text_bad && ci < fl[5]; ci++)
                if ((unsigned char)f[5][ci] < 32 ||
                    (unsigned char)f[5][ci] > 126)
                    text_bad = 1;
            if (text_bad) {
                hlen = 0;
                ok = ok && text_append_str(head,
                         sizeof(head), &hlen,
                         "shell refusal: bad-jump ") &&
                     text_append(head, sizeof(head),
                         &hlen, f[1], fl[1]) &&
                     text_append_str(head,
                         sizeof(head), &hlen, " ") &&
                     text_append(head, sizeof(head),
                         &hlen, f[2], fl[2]) &&
                     text_append_str(head,
                         sizeof(head), &hlen, " ") &&
                     text_append_u32(head,
                         sizeof(head), &hlen,
                         (uint32_t)ord64);
                shell_refused++;
                accepted = 0;
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         "shell unchanged");
            } else if (at == SEAT_SHELL_MAX_JUMPS &&
                       shell_njumps >=
                           SEAT_SHELL_MAX_JUMPS) {
                SHELL_REFUSE("too-many-jumps");
            } else {
                int updated =
                    at != SEAT_SHELL_MAX_JUMPS;
                if (!updated)
                    at = shell_njumps++;
                memcpy(shell_jumps[at].app, f[1],
                       fl[1]);
                shell_jumps[at].app[fl[1]] = '\0';
                memcpy(shell_jumps[at].section, f[2],
                       fl[2]);
                shell_jumps[at].section[fl[2]] = '\0';
                shell_jumps[at].order =
                    (uint32_t)ord64;
                memcpy(shell_jumps[at].label, f[4],
                       fl[4]);
                shell_jumps[at].label[fl[4]] = '\0';
                memcpy(shell_jumps[at].target, f[5],
                       fl[5]);
                shell_jumps[at].target[fl[5]] = '\0';
                SHELL_ACCEPT("jump-add");
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         updated ? "jump-updated "
                                 : "jump-added ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[1], fl[1]) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen, " ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[2], fl[2]) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen, " ") &&
                     text_append_u32(detail,
                         sizeof(detail), &dlen,
                         (uint32_t)ord64) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen,
                         " jumps=") &&
                     text_append_u32(detail,
                         sizeof(detail), &dlen,
                         shell_njumps);
            }
        }
    } else if (((nf == 3 &&
                 (shell_field_eq(f[0], fl[0], "pin-add") ||
                  shell_field_eq(f[0], fl[0],
                                 "pin-update"))) ||
                (nf == 2 &&
                 (shell_field_eq(f[0], fl[0],
                                 "pin-remove") ||
                  shell_field_eq(f[0], fl[0], "pin") ||
                  shell_field_eq(f[0], fl[0],
                                 "unpin"))))) {
        /* Pinned truth + pin/unpin intents
         * (2026-12-24): mirror Rust vmci-seat exact.
         * Guest truth verbs mutate shell_pins; host
         * pin|/unpin| queue kind 14/15 only. */
        const char *bad;
        size_t ci;
        int id_bad = 0, is_add, is_update, is_remove;
        uint32_t pi, at = SEAT_SHELL_MAX_PINS;
        shell_gen++;
        is_add = shell_field_eq(f[0], fl[0], "pin-add");
        is_update = shell_field_eq(f[0], fl[0],
                                   "pin-update");
        is_remove = shell_field_eq(f[0], fl[0],
                                   "pin-remove");
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (shell_field_eq(f[1], fl[1],
                       "tray:start") ||
                   shell_field_eq(f[1], fl[1],
                       "tray:identity") ||
                   shell_field_eq(f[1], fl[1],
                       "tray:profile")) {
            SHELL_REFUSE_ID("marker-app ", f[1], fl[1]);
        } else {
            if (!((f[1][0] >= 'a' && f[1][0] <= 'z') ||
                  (f[1][0] >= '0' && f[1][0] <= '9')))
                id_bad = 1;
            for (ci = 1; ci < fl[1]; ci++) {
                char c = f[1][ci];
                if (!((c >= 'a' && c <= 'z') ||
                      (c >= '0' && c <= '9') ||
                      c == '.' || c == '_' || c == '-'))
                    id_bad = 1;
            }
            for (pi = 0; pi < shell_npins; pi++)
                if (strlen(shell_pins[pi].id) == fl[1] &&
                    memcmp(shell_pins[pi].id, f[1],
                           fl[1]) == 0)
                    at = pi;
            if (id_bad) {
                SHELL_REFUSE_ID("bad-app-id ",
                                f[1], fl[1]);
            } else if (!is_add && !is_update &&
                       !is_remove) {
                int is_pin = shell_field_eq(f[0], fl[0],
                                            "pin");
                if (is_pin &&
                    at != SEAT_SHELL_MAX_PINS) {
                    SHELL_REFUSE_ID("already-pinned ",
                                    f[1], fl[1]);
                } else if (!is_pin &&
                           at == SEAT_SHELL_MAX_PINS) {
                    SHELL_REFUSE_ID("not-pinned ",
                                    f[1], fl[1]);
                } else {
                    int npend = shell_queue_intent(
                        is_pin ? 14 : 15, f[1], fl[1]);
                    if (npend < 0) {
                        SHELL_REFUSE(
                            "intent-queue-full");
                    } else {
                        hlen = 0;
                        ok = ok && text_append_str(
                                 head, sizeof(head),
                                 &hlen, "shell verb=") &&
                             text_append(head,
                                 sizeof(head), &hlen,
                                 f[0], fl[0]);
                        accepted = 1;
                        dlen = 0;
                        ok = ok && text_append(
                                 detail, sizeof(detail),
                                 &dlen, f[0], fl[0]) &&
                             text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, " ") &&
                             text_append(detail,
                                 sizeof(detail), &dlen,
                                 f[1], fl[1]) &&
                             text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, is_pin
                                     ? " route=guest-pin"
                                       " pending="
                                     : " route=guest-unpin"
                                       " pending=") &&
                             text_append_u32(
                                 detail, sizeof(detail),
                                 &dlen, (uint32_t)npend);
                    }
                }
            } else if (is_remove) {
                if (at == SEAT_SHELL_MAX_PINS) {
                    SHELL_REFUSE_ID("stale-pin ",
                                    f[1], fl[1]);
                } else {
                    if (at + 1 < shell_npins)
                        memmove(&shell_pins[at],
                            &shell_pins[at + 1],
                            (shell_npins - at - 1) *
                                sizeof(shell_pins[0]));
                    shell_npins--;
                    shell_purge_pending(15, f[1], fl[1]);
                    SHELL_ACCEPT("pin-remove");
                    dlen = 0;
                    ok = ok && text_append_str(
                             detail, sizeof(detail),
                             &dlen, "pin-removed ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[1], fl[1]) &&
                         text_append_str(
                             detail, sizeof(detail),
                             &dlen, " pins=") &&
                         text_append_u32(
                             detail, sizeof(detail),
                             &dlen, shell_npins);
                }
            } else {
                uint64_t ord64;
                int ord_ok = shell_parse_u64(
                        f[2], fl[2], "", &ord64) &&
                    ord64 < SEAT_SHELL_MAX_PINS;
                /* shell_parse_u64 needs a prefix;
                 * empty prefix parses canonical
                 * decimal exact (leading zero
                 * refused by its prefix check only
                 * when digits follow the prefix --
                 * verify shape here too). */
                if (fl[2] > 1 && f[2][0] == '0')
                    ord_ok = 0;
                if (!ord_ok) {
                    SHELL_REFUSE("bad-pin-order");
                } else if (is_add &&
                           at != SEAT_SHELL_MAX_PINS) {
                    SHELL_REFUSE_ID("duplicate-pin ",
                                    f[1], fl[1]);
                } else if (is_update &&
                           at == SEAT_SHELL_MAX_PINS) {
                    SHELL_REFUSE_ID("stale-pin ",
                                    f[1], fl[1]);
                } else {
                    int dup_ord = 0;
                    for (pi = 0; pi < shell_npins; pi++)
                        if (pi != at &&
                            shell_pins[pi].order ==
                                (uint32_t)ord64)
                            dup_ord = 1;
                    if (dup_ord) {
                        hlen = 0;
                        ok = ok && text_append_str(
                                 head, sizeof(head),
                                 &hlen,
                                 "shell refusal: "
                                 "duplicate-pin-order ") &&
                             text_append_u64(
                                 head, sizeof(head),
                                 &hlen, ord64);
                        shell_refused++;
                        accepted = 0;
                        dlen = 0;
                        ok = ok && text_append_str(
                                 detail, sizeof(detail),
                                 &dlen,
                                 "shell unchanged");
                    } else if (is_add &&
                               shell_npins >=
                                   SEAT_SHELL_MAX_PINS) {
                        SHELL_REFUSE("too-many-pins");
                    } else {
                        if (is_add) {
                            uint32_t ins = shell_npins;
                            while (ins > 0 &&
                                   shell_id_cmp(
                                       f[1], fl[1],
                                       shell_pins[ins - 1]
                                           .id) < 0)
                                ins--;
                            if (ins < shell_npins)
                                memmove(
                                    &shell_pins[ins + 1],
                                    &shell_pins[ins],
                                    (shell_npins - ins) *
                                        sizeof(
                                            shell_pins[0]));
                            memcpy(shell_pins[ins].id,
                                   f[1], fl[1]);
                            shell_pins[ins].id[fl[1]] =
                                '\0';
                            shell_pins[ins].order =
                                (uint32_t)ord64;
                            shell_npins++;
                            shell_purge_pending(
                                14, f[1], fl[1]);
                        } else {
                            shell_pins[at].order =
                                (uint32_t)ord64;
                        }
                        hlen = 0;
                        ok = ok && text_append_str(
                                 head, sizeof(head),
                                 &hlen, "shell verb=") &&
                             text_append(head,
                                 sizeof(head), &hlen,
                                 f[0], fl[0]);
                        accepted = 1;
                        dlen = 0;
                        ok = ok && text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, is_add
                                     ? "pin-added "
                                     : "pin-updated ") &&
                             text_append(detail,
                                 sizeof(detail), &dlen,
                                 f[1], fl[1]) &&
                             text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, " order=") &&
                             text_append_u32(
                                 detail, sizeof(detail),
                                 &dlen, (uint32_t)ord64) &&
                             text_append_str(
                                 detail, sizeof(detail),
                                 &dlen, " pins=") &&
                             text_append_u32(
                                 detail, sizeof(detail),
                                 &dlen, shell_npins);
                    }
                }
            }
        }
    } else if (nf == 3 &&
               shell_field_eq(f[0], fl[0], "launch")) {
        /* Start right-click choose-side (2026-12-24):
         * launch|<app-id>|guest queues kind 11, dedup
         * exact, mirror vmci-seat/shell-merge byte-
         * exact. Only guest crosses (host choice stays
         * host); bad side/id/marker refuse whole.
         * Catalog truth is the host sink's (not svc86
         * state, no purge source here); guest apply
         * fails closed, no launcher truth faked. */
        const char *bad;
        size_t ci;
        int id_bad = 0;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (shell_field_eq(f[1], fl[1],
                       "tray:start") ||
                   shell_field_eq(f[1], fl[1],
                       "tray:identity") ||
                   shell_field_eq(f[1], fl[1],
                       "tray:profile")) {
            SHELL_REFUSE_ID("marker-app ", f[1], fl[1]);
        } else {
            if (!((f[1][0] >= 'a' && f[1][0] <= 'z') ||
                  (f[1][0] >= '0' && f[1][0] <= '9')))
                id_bad = 1;
            for (ci = 1; ci < fl[1]; ci++) {
                char c = f[1][ci];
                if (!((c >= 'a' && c <= 'z') ||
                      (c >= '0' && c <= '9') ||
                      c == '.' || c == '_' || c == '-'))
                    id_bad = 1;
            }
            if (id_bad) {
                SHELL_REFUSE_ID("bad-app-id ",
                                f[1], fl[1]);
            } else if (!shell_field_eq(f[2], fl[2],
                           "guest")) {
                SHELL_REFUSE_ID("bad-launch-side ",
                                f[2], fl[2]);
            } else {
                int npend = shell_queue_intent(11, f[1],
                                               fl[1]);
                if (npend < 0) {
                    SHELL_REFUSE("intent-queue-full");
                } else {
                    SHELL_ACCEPT("launch");
                    dlen = 0;
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             "launch ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[1], fl[1]) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             " side=guest"
                             " route=guest-launch"
                             " pending=") &&
                         text_append_u32(detail,
                             sizeof(detail), &dlen,
                             (uint32_t)npend);
                }
            }
        }
    } else if (nf == 2 &&
               (shell_field_eq(f[0], fl[0], "tray-click") ||
                shell_field_eq(f[0], fl[0],
                               "tray-context") ||
                shell_field_eq(f[0], fl[0],
                               "tray-dblclick") ||
                shell_field_eq(f[0], fl[0],
                               "tray-middleclick"))) {
        /* tray-context = right-click (2026-12-24):
         * distinct kind 8 so left+right both queue;
         * tray-dblclick = double-click kind 9
         * WM_LBUTTONDBLCLK; tray-middleclick =
         * middle-click kind 10 WM_MBUTTONUP;
         * tray:start context/dblclick/middleclick
         * refuses marker below. */
        const char *bad;
        shell_gen++;
        bad = SHELL_ID_BAD(f[1], fl[1]);
        if (bad) {
            SHELL_REFUSE(bad);
        } else if (shell_field_eq(f[1], fl[1],
                       "tray:identity") ||
                   shell_field_eq(f[1], fl[1],
                       "tray:profile") ||
                   ((shell_field_eq(f[0], fl[0],
                         "tray-context") ||
                     shell_field_eq(f[0], fl[0],
                         "tray-dblclick") ||
                     shell_field_eq(f[0], fl[0],
                         "tray-middleclick")) &&
                    shell_field_eq(f[1], fl[1],
                        "tray:start"))) {
            /* Session markers are truth, not icons. */
            SHELL_REFUSE_ID("marker-tray ", f[1], fl[1]);
        } else if (shell_tray_find(f[1], fl[1], &pos)) {
            /* Non-start icon queues kind 7 tray intent
             * for the guest agent to drain; before this
             * the click was accepted and dropped. */
            uint32_t ikind = shell_field_eq(f[0], fl[0],
                                 "tray-context") ? 8
                : shell_field_eq(f[0], fl[0],
                                 "tray-dblclick") ? 9
                : shell_field_eq(f[0], fl[0],
                                 "tray-middleclick") ? 10 : 7;
            int npend = shell_field_eq(f[1], fl[1],
                            "tray:start")
                ? shell_queue_intent(2, f[1], fl[1])
                : shell_queue_intent(ikind, f[1], fl[1]);
            if (npend >= 0 &&
                !shell_field_eq(f[1], fl[1], "tray:start") &&
                shell_tray[pos].has_owner) {
                uint32_t qi;
                for (qi = 0; qi < shell_npending; qi++)
                    if (shell_pending[qi].kind == ikind &&
                        strlen(shell_pending[qi].id) ==
                            fl[1] &&
                        memcmp(shell_pending[qi].id, f[1],
                               fl[1]) == 0) {
                        shell_pending[qi].owner_hwnd =
                            shell_tray[pos].owner_hwnd;
                        shell_pending[qi].uid =
                            shell_tray[pos].uid;
                        shell_pending[qi].callback =
                            shell_tray[pos].callback;
                        shell_pending[qi].version =
                            shell_tray[pos].version;
                    }
            }
            if (npend < 0) {
                SHELL_REFUSE("intent-queue-full");
            } else {
            /* Verb echoed exact: tray-click/-context/
             * -dblclick/-middleclick. */
            hlen = 0;
            ok = ok && text_append_str(head, sizeof(head),
                     &hlen, "shell verb=") &&
                 text_append(head, sizeof(head), &hlen,
                     f[0], fl[0]);
            accepted = 1;
            dlen = 0;
            ok = ok && text_append(detail, sizeof(detail),
                     &dlen, f[0], fl[0]) &&
                 text_append_str(detail, sizeof(detail),
                     &dlen, " ") &&
                 text_append(detail, sizeof(detail), &dlen,
                     f[1], fl[1]) &&
                 text_append_str(detail, sizeof(detail), &dlen,
                     " route=guest-tray pending=") &&
                 text_append_u32(detail, sizeof(detail), &dlen,
                     (uint32_t)npend) &&
                 (!shell_tray[pos].has_owner ||
                  shell_field_eq(f[1], fl[1], "tray:start") ||
                  (text_append_str(detail, sizeof(detail),
                       &dlen, " owner=hwnd:") &&
                   text_append_u64(detail, sizeof(detail),
                       &dlen,
                       shell_tray[pos].owner_hwnd)));
            }
        } else {
            SHELL_REFUSE_ID("stale-tray ", f[1], fl[1]);
        }
    } else if (shell_field_eq(f[0], fl[0],
                              "task-order")) {
        /* Drag-reorder order (2026-12-25 weave, guest
         * C mirror of Rust vmci-seat task-order arm):
         * host task-order|top-id[|top-id...] full
         * painted order; grammar exact -- 1..128 ids,
         * no duplicates, linux:/hwnd: prefixed, clean
         * fields, at least one hwnd:, else
         * bad-task-order whole. Every hwnd: id current
         * top else stale-window / not-task-window;
         * linux: ids host paint positions, relative
         * order only. Queues kind 17, id the joined
         * order; newer drag replaces pending in place
         * latest-wins; win-remove drops a pending
         * order naming the closed window whole. */
        int bad, npend = -1, a, b;
        shell_gen++;
        bad = nf < 2 ||
            nf - 1 > (int)SEAT_SHELL_MAX_WINS;
        {
            int any_hwnd = 0;
            for (a = 1; a < nf && !bad; a++) {
                if (fl[a] > SEAT_SHELL_MAX_ID ||
                    (fl[a] > 0 &&
                     (f[a][0] == ' ' ||
                      f[a][fl[a] - 1] == ' ')) ||
                    (!(fl[a] >= 6 &&
                       memcmp(f[a], "linux:", 6) == 0) &&
                     !(fl[a] >= 5 &&
                       memcmp(f[a], "hwnd:", 5) == 0)))
                    bad = 1;
                if (fl[a] >= 5 &&
                    memcmp(f[a], "hwnd:", 5) == 0)
                    any_hwnd = 1;
                for (b = 1; b < a && !bad; b++)
                    if (fl[b] == fl[a] &&
                        memcmp(f[b], f[a], fl[a]) == 0)
                        bad = 1;
            }
            if (!any_hwnd)
                bad = 1;
        }
        if (bad) {
            SHELL_REFUSE("bad-task-order");
        } else {
            const char *refuse_id = NULL;
            size_t refuse_idn = 0;
            const char *refuse_pre = NULL;
            for (a = 1; a < nf && !refuse_pre; a++) {
                if (!(fl[a] >= 5 &&
                      memcmp(f[a], "hwnd:", 5) == 0))
                    continue;
                if (!shell_win_find(f[a], fl[a], &pos)) {
                    refuse_pre = "stale-window ";
                    refuse_id = f[a];
                    refuse_idn = fl[a];
                } else if (shell_wins[pos].kind != 0) {
                    refuse_pre = "not-task-window ";
                    refuse_id = f[a];
                    refuse_idn = fl[a];
                }
            }
            if (refuse_pre) {
                /* SHELL_REFUSE_ID takes a literal
                 * prefix; inline the variable form. */
                shell_refused++;
                hlen = 0;
                ok = text_append_str(head, sizeof(head),
                         &hlen, "shell refusal: ") &&
                     text_append_str(head, sizeof(head),
                         &hlen, refuse_pre) &&
                     text_append(head, sizeof(head),
                         &hlen, refuse_id, refuse_idn);
                accepted = 0;
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         "shell unchanged");
            } else {
                /* Joined order = record after verb. */
                const char *joined = f[1];
                size_t joinedn =
                    (size_t)(rec + rlen - joined);
                uint32_t qi;
                int replaced = 0;
                for (qi = 0; qi < shell_npending; qi++)
                    if (shell_pending[qi].kind == 17) {
                        memcpy(shell_pending[qi].id,
                               joined, joinedn);
                        shell_pending[qi].id[joinedn] =
                            '\0';
                        npend = (int)shell_npending;
                        replaced = 1;
                    }
                if (!replaced)
                    npend = shell_queue_intent(17, joined,
                                               joinedn);
                if (npend < 0) {
                    SHELL_REFUSE("intent-queue-full");
                } else {
                    SHELL_ACCEPT("task-order");
                    dlen = 0;
                    ok = ok &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            "task-order ") &&
                        text_append(detail,
                            sizeof(detail), &dlen,
                            joined, joinedn) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " route=guest-task-order "
                            "task-order-pending=") &&
                        text_append_u32(detail,
                            sizeof(detail), &dlen,
                            (uint32_t)npend);
                }
            }
        }
    } else if (shell_field_eq(f[0], fl[0], "app") ||
               shell_field_eq(f[0], fl[0],
                              "app-remove")) {
        /* Unified catalog origination (2026-12-25
         * weave, guest C mirror of Rust vmci-seat
         * svc86 app arm exact): relevance plain --
         * seat ring owns shared truth both sides
         * paint into; the guest Start Menu app table
         * must originate over the seat or host Start
         * paints a list the guest never said, and
         * this answerer refused it unknown-record
         * while the Rust seat accepted it. Grammar/
         * refusal order exact Rust: app-remove shape
         * (unknown-record), id slug capped at seat
         * id bound (bad-id), stale-app; app shape
         * 10 fields + start 0|1 (bad-app-record),
         * bad-id, icon sha '-' or 64 lower hex
         * (bad-icon-sha256), sides exactly guest
         * (bad-sides), preferred guest
         * (preferred-not-in-sides), clean name/
         * icon-ref/profile-ref/save-ref 1..256 no
         * edge space (bad-<what>), cap 512
         * (too-many-apps, re-add at cap updates).
         * Membrane, established=false. */
        int is_remove = shell_field_eq(f[0], fl[0],
                                       "app-remove");
        int id_bad = 0;
        uint32_t ai, at = SEAT_SHELL_MAX_APPS;
        size_t ci;
        shell_gen++;
        if (is_remove && nf != 2) {
            SHELL_REFUSE_ID("unknown-record ", rec, rlen);
        } else if (!is_remove &&
                   (nf != 10 ||
                    (!shell_field_eq(f[9], fl[9], "0") &&
                     !shell_field_eq(f[9], fl[9],
                                     "1")))) {
            SHELL_REFUSE("bad-app-record");
        } else {
            if (fl[1] == 0 ||
                fl[1] > SEAT_SHELL_MAX_ID ||
                !((f[1][0] >= 'a' && f[1][0] <= 'z') ||
                  (f[1][0] >= '0' && f[1][0] <= '9')))
                id_bad = 1;
            for (ci = 1; !id_bad && ci < fl[1]; ci++) {
                char c = f[1][ci];
                if (!((c >= 'a' && c <= 'z') ||
                      (c >= '0' && c <= '9') ||
                      c == '.' || c == '_' || c == '-'))
                    id_bad = 1;
            }
            for (ai = 0; ai < shell_napps; ai++)
                if (strlen(shell_apps[ai].id) == fl[1] &&
                    memcmp(shell_apps[ai].id, f[1],
                           fl[1]) == 0)
                    at = ai;
            if (id_bad) {
                SHELL_REFUSE_ID("bad-id ", f[1], fl[1]);
            } else if (is_remove) {
                if (at == SEAT_SHELL_MAX_APPS) {
                    SHELL_REFUSE_ID("stale-app ",
                                    f[1], fl[1]);
                } else {
                    if (at + 1 < shell_napps)
                        memmove(&shell_apps[at],
                            &shell_apps[at + 1],
                            (shell_napps - at - 1) *
                                sizeof(shell_apps[0]));
                    shell_napps--;
                    /* Assoc cascade exact Rust/nested:
                     * owner gone = assoc gone. */
                    {
                        uint32_t ki = 0;
                        while (ki < shell_nassocs) {
                            if (strlen(shell_assocs[ki].id)
                                    == fl[1] &&
                                memcmp(shell_assocs[ki].id,
                                       f[1], fl[1]) == 0) {
                                if (ki + 1 < shell_nassocs)
                                    memmove(
                                        &shell_assocs[ki],
                                        &shell_assocs[ki + 1],
                                        (shell_nassocs - ki - 1)
                                            * sizeof(
                                                shell_assocs[0]));
                                shell_nassocs--;
                            } else
                                ki++;
                        }
                    }
                    SHELL_ACCEPT("app-remove");
                    dlen = 0;
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             "app-removed ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[1], fl[1]) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             " apps=") &&
                         text_append_u32(detail,
                             sizeof(detail), &dlen,
                             shell_napps);
                }
            } else if (!shell_field_eq(f[4], fl[4],
                                       "-") &&
                       !(fl[4] == 64 &&
                         shell_app_sha_ok(f[4]))) {
                SHELL_REFUSE("bad-icon-sha256");
            } else if (!shell_field_eq(f[5], fl[5],
                                       "guest")) {
                SHELL_REFUSE("bad-sides");
            } else if (!shell_field_eq(f[6], fl[6],
                                       "guest")) {
                SHELL_REFUSE("preferred-not-in-sides");
            } else if (fl[2] == 0 || fl[2] > 256 ||
                       f[2][0] == ' ' ||
                       f[2][fl[2] - 1] == ' ') {
                SHELL_REFUSE("bad-name");
            } else if (fl[3] == 0 || fl[3] > 256 ||
                       f[3][0] == ' ' ||
                       f[3][fl[3] - 1] == ' ') {
                SHELL_REFUSE("bad-icon-ref");
            } else if (fl[7] == 0 || fl[7] > 256 ||
                       f[7][0] == ' ' ||
                       f[7][fl[7] - 1] == ' ') {
                SHELL_REFUSE("bad-profile-ref");
            } else if (fl[8] == 0 || fl[8] > 256 ||
                       f[8][0] == ' ' ||
                       f[8][fl[8] - 1] == ' ') {
                SHELL_REFUSE("bad-save-ref");
            } else if (at == SEAT_SHELL_MAX_APPS &&
                       shell_napps >=
                           SEAT_SHELL_MAX_APPS) {
                SHELL_REFUSE("too-many-apps");
            } else {
                int updated =
                    at != SEAT_SHELL_MAX_APPS;
                if (!updated)
                    at = shell_napps++;
                memcpy(shell_apps[at].id, f[1], fl[1]);
                shell_apps[at].id[fl[1]] = '\0';
                memcpy(shell_apps[at].name, f[2], fl[2]);
                shell_apps[at].name[fl[2]] = '\0';
                memcpy(shell_apps[at].icon, f[3], fl[3]);
                shell_apps[at].icon[fl[3]] = '\0';
                memcpy(shell_apps[at].sha, f[4], fl[4]);
                shell_apps[at].sha[fl[4]] = '\0';
                memcpy(shell_apps[at].profile, f[7],
                       fl[7]);
                shell_apps[at].profile[fl[7]] = '\0';
                memcpy(shell_apps[at].save, f[8], fl[8]);
                shell_apps[at].save[fl[8]] = '\0';
                shell_apps[at].start =
                    f[9][0] == '1' ? 1 : 0;
                SHELL_ACCEPT("app");
                dlen = 0;
                ok = ok && text_append_str(detail,
                         sizeof(detail), &dlen,
                         updated ? "app-updated "
                                 : "app-added ") &&
                     text_append(detail, sizeof(detail),
                         &dlen, f[1], fl[1]) &&
                     text_append_str(detail,
                         sizeof(detail), &dlen,
                         " apps=") &&
                     text_append_u32(detail,
                         sizeof(detail), &dlen,
                         shell_napps);
            }
        }
    } else if (shell_field_eq(f[0], fl[0], "assoc") ||
               shell_field_eq(f[0], fl[0],
                              "assoc-remove")) {
        /* Assoc origination (2026-12-25 weave, guest
         * C mirror of Rust vmci-seat svc86 assoc arm
         * exact): relevance plain -- seat ring owns
         * shared truth both sides paint into; guest
         * file-association truth must originate over
         * the seat or host double-click resolves a
         * list the guest never said, and this
         * answerer refused it unknown-record while
         * the Rust seat accepted it. Grammar/refusal
         * order exact Rust/nested _assoc: remove
         * shape (unknown-record), bad-id, ext
         * (bad-assoc-record), stale-assoc; add shape/
         * ext/priority canonical/enabled/mime
         * (bad-assoc-record), bad-id, enabled naming
         * no guest catalog app (stale-app), cap 512
         * (too-many-assocs, re-add at cap updates).
         * Membrane, established=false. */
        int is_remove = shell_field_eq(f[0], fl[0],
                                       "assoc-remove");
        int id_bad = 0, ext_bad = 0, app_present = 0;
        uint32_t ai, at = SEAT_SHELL_MAX_ASSOCS;
        size_t ci;
        shell_gen++;
        if (is_remove && nf != 3) {
            SHELL_REFUSE_ID("unknown-record ", rec, rlen);
        } else if (!is_remove && nf != 6) {
            SHELL_REFUSE("bad-assoc-record");
        } else {
            /* ext field: f[2] both forms */
            if (fl[2] == 0 || fl[2] > 32 ||
                !((f[2][0] >= 'a' && f[2][0] <= 'z') ||
                  (f[2][0] >= '0' && f[2][0] <= '9')))
                ext_bad = 1;
            for (ci = 1; !ext_bad && ci < fl[2]; ci++) {
                char c = f[2][ci];
                if (!((c >= 'a' && c <= 'z') ||
                      (c >= '0' && c <= '9') ||
                      c == '.' || c == '_' ||
                      c == '+' || c == '-'))
                    ext_bad = 1;
            }
            if (fl[1] == 0 ||
                fl[1] > SEAT_SHELL_MAX_ID ||
                !((f[1][0] >= 'a' && f[1][0] <= 'z') ||
                  (f[1][0] >= '0' && f[1][0] <= '9')))
                id_bad = 1;
            for (ci = 1; !id_bad && ci < fl[1]; ci++) {
                char c = f[1][ci];
                if (!((c >= 'a' && c <= 'z') ||
                      (c >= '0' && c <= '9') ||
                      c == '.' || c == '_' || c == '-'))
                    id_bad = 1;
            }
            for (ai = 0; ai < shell_napps; ai++)
                if (strlen(shell_apps[ai].id) == fl[1] &&
                    memcmp(shell_apps[ai].id, f[1],
                           fl[1]) == 0)
                    app_present = 1;
            for (ai = 0; ai < shell_nassocs; ai++)
                if (strlen(shell_assocs[ai].id) == fl[1] &&
                    memcmp(shell_assocs[ai].id, f[1],
                           fl[1]) == 0 &&
                    strlen(shell_assocs[ai].ext) == fl[2] &&
                    memcmp(shell_assocs[ai].ext, f[2],
                           fl[2]) == 0)
                    at = ai;
            if (is_remove) {
                if (id_bad) {
                    SHELL_REFUSE_ID("bad-id ", f[1], fl[1]);
                } else if (ext_bad) {
                    SHELL_REFUSE("bad-assoc-record");
                } else if (at == SEAT_SHELL_MAX_ASSOCS) {
                    /* stale-assoc <id> <ext> exact */
                    shell_refused++;
                    hlen = 0;
                    ok = text_append_str(head,
                             sizeof(head), &hlen,
                             "shell refusal: stale-assoc ") &&
                         text_append(head, sizeof(head),
                             &hlen, f[1], fl[1]) &&
                         text_append_str(head,
                             sizeof(head), &hlen, " ") &&
                         text_append(head, sizeof(head),
                             &hlen, f[2], fl[2]);
                    accepted = 0;
                    dlen = 0;
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             "shell unchanged");
                } else {
                    if (at + 1 < shell_nassocs)
                        memmove(&shell_assocs[at],
                            &shell_assocs[at + 1],
                            (shell_nassocs - at - 1) *
                                sizeof(shell_assocs[0]));
                    shell_nassocs--;
                    SHELL_ACCEPT("assoc-remove");
                    dlen = 0;
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             "assoc-removed ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[1], fl[1]) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen, " ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[2], fl[2]) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             " assocs=") &&
                         text_append_u32(detail,
                             sizeof(detail), &dlen,
                             shell_nassocs);
                }
            } else {
                /* priority canonical + enabled + mime */
                int bad = ext_bad;
                size_t pi = (fl[3] > 0 && f[3][0] == '-')
                    ? 1 : 0;
                size_t digits = fl[3] - pi;
                size_t slash = fl[5], mi;
                if (digits == 0 || digits > 10 ||
                    (digits > 1 && f[3][pi] == '0') ||
                    (pi == 1 && digits == 1 &&
                     f[3][pi] == '0'))
                    bad = 1;
                for (ci = pi; !bad && ci < fl[3]; ci++)
                    if (f[3][ci] < '0' || f[3][ci] > '9')
                        bad = 1;
                if (!shell_field_eq(f[4], fl[4], "0") &&
                    !shell_field_eq(f[4], fl[4], "1"))
                    bad = 1;
                for (mi = 0; mi < fl[5]; mi++)
                    if (f[5][mi] == '/') {
                        if (slash != fl[5])
                            bad = 1; /* second slash */
                        slash = mi;
                    }
                if (slash == fl[5] || slash == 0 ||
                    slash + 1 >= fl[5])
                    bad = 1;
                for (mi = 0; !bad && mi < fl[5]; mi++) {
                    char c = f[5][mi];
                    if (mi == slash)
                        continue;
                    if (mi == 0 || mi == slash + 1) {
                        if (!((c >= 'a' && c <= 'z') ||
                              (c >= '0' && c <= '9')))
                            bad = 1;
                    } else if (!((c >= 'a' && c <= 'z') ||
                                 (c >= '0' && c <= '9') ||
                                 c == '.' || c == '+' ||
                                 c == '-'))
                        bad = 1;
                }
                if (bad) {
                    SHELL_REFUSE("bad-assoc-record");
                } else if (id_bad) {
                    SHELL_REFUSE_ID("bad-id ", f[1], fl[1]);
                } else if (f[4][0] == '1' &&
                           !app_present) {
                    SHELL_REFUSE_ID("stale-app ",
                                    f[1], fl[1]);
                } else if (at == SEAT_SHELL_MAX_ASSOCS &&
                           shell_nassocs >=
                               SEAT_SHELL_MAX_ASSOCS) {
                    SHELL_REFUSE("too-many-assocs");
                } else {
                    int updated =
                        at != SEAT_SHELL_MAX_ASSOCS;
                    if (!updated)
                        at = shell_nassocs++;
                    memcpy(shell_assocs[at].id, f[1],
                           fl[1]);
                    shell_assocs[at].id[fl[1]] = '\0';
                    memcpy(shell_assocs[at].ext, f[2],
                           fl[2]);
                    shell_assocs[at].ext[fl[2]] = '\0';
                    memcpy(shell_assocs[at].prio, f[3],
                           fl[3]);
                    shell_assocs[at].prio[fl[3]] = '\0';
                    shell_assocs[at].enabled =
                        f[4][0] == '1' ? 1 : 0;
                    memcpy(shell_assocs[at].mime, f[5],
                           fl[5]);
                    shell_assocs[at].mime[fl[5]] = '\0';
                    SHELL_ACCEPT("assoc");
                    dlen = 0;
                    ok = ok && text_append_str(detail,
                             sizeof(detail), &dlen,
                             updated ? "assoc-updated "
                                     : "assoc-added ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[1], fl[1]) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen, " ") &&
                         text_append(detail,
                             sizeof(detail), &dlen,
                             f[2], fl[2]) &&
                         text_append_str(detail,
                             sizeof(detail), &dlen,
                             " assocs=") &&
                         text_append_u32(detail,
                             sizeof(detail), &dlen,
                             shell_nassocs);
                }
            }
        }
    } else {
        shell_gen++;
        shell_refused++;
        hlen = 0;
        ok = text_append_str(head, sizeof(head), &hlen,
                 "shell refusal: unknown-record ") &&
             text_append(head, sizeof(head), &hlen, rec, rlen);
        accepted = 0;
        dlen = 0;
        ok = ok && text_append_str(detail, sizeof(detail),
                 &dlen, "shell unchanged");
    }
#undef SHELL_REFUSE
#undef SHELL_REFUSE_ID
#undef SHELL_ACCEPT
#undef SHELL_ID_BAD

    /* Envelope commit: lsn consumed only on inner
     * accept, so a refused inner record may retry the
     * same lsn; replay after accept refuses above. */
    if (ok && accepted && env_origin >= 0) {
        shell_env_epoch[env_origin] = env_epoch;
        shell_env_lsn[env_origin] = env_lsn;
    }
    if (!ok || !shell_render(buf, sizeof(buf), &blen,
                             head, detail))
        return STATUS_BUFFER_TOO_SMALL;
    if (out_cap < SEAT_SHELL_HDR_SIZE + blen)
        return STATUS_BUFFER_TOO_SMALL;
    put_u32le(out, SEAT_SHELL_VERSION);
    put_u32le(out + 4, accepted ? 1 : 0);
    put_u32le(out + 8, shell_nwins);
    put_u32le(out + 12, shell_ntray);
    put_u32le(out + 16, 0);
    put_u32le(out + 20, (uint32_t)blen);
    memcpy(out + SEAT_SHELL_HDR_SIZE, buf, blen);
    *out_len = SEAT_SHELL_HDR_SIZE + blen;
    return STATUS_OK;
}

/* ---- service 87: frame/input ring (seat arm, membrane) ----
 * Relevance plain: seat ring owns shared truth both sides
 * paint into; guest native windows need frames copied to
 * the host presenter and host input routed back to the
 * focused guest window, both bound to the one svc82-armed
 * session, or guest windows cannot paint or take input in
 * the host Olive shell. Guest mirror exact of Rust
 * answer_frame_input_with_state (lx-services/vmci-seat
 * svc87): binding gate (svc82 record + svc86 identity/
 * profile markers), frame/input/poll-input/snapshot/
 * pull-pixels verbs, torn/stale/duplicate refusals,
 * render byte-exact. Membrane: container pattern payload
 * only, no real Windows window, no real IVSHMEM/GPU, no
 * Wayland/KWin surface, established=false always, guest
 * run unproven (Mikal exact yes). */
struct frame_surface_rec {
    uint64_t hwnd, seq;
    int32_t x, y;
    uint32_t w, h, format, rail_surface, checksum;
    uint64_t frames, duplicates;
    /* Heap pixels: inline cap or native chunked size
     * (2026-12-25 weave); freed on replace. */
    uint8_t *pixels;
    uint32_t pixel_len;
};
/* Hwnd-sorted (Rust BTreeMap order), persistent across
 * frames/connections: one presenter truth on one seat. */
static struct frame_surface_rec
    frame_surfaces[SEAT_FRAME_MAX_SURFACES];
static uint32_t frame_nsurfaces;
/* Native chunked staging, one per hwnd (Rust
 * FrameStaging mirror): surface truth changes only
 * at frame-finish, last good kept on abort/torn. */
struct frame_staging_rec {
    uint64_t hwnd, seq;
    int32_t x, y;
    uint32_t w, h, format, rail_surface, checksum;
    uint32_t pixel_bytes, staged;
    uint8_t *pixels;
};
static struct frame_staging_rec
    frame_staging[SEAT_FRAME_MAX_SURFACES];
static uint32_t frame_nstaging;
struct frame_input_rec {
    uint64_t hwnd, seq;
    uint32_t kind;
    int32_t x, y;
    uint32_t code, flags;
};
static struct frame_input_rec
    frame_queue[SEAT_FRAME_MAX_QUEUED_INPUT];
static uint32_t frame_nqueue;
/* Per-hwnd last accepted input (seq truth). Rust map is
 * unbounded; guest cap 1024 distinct hwnds (svc86 wins
 * cap 128 live), a new hwnd past that refuses whole
 * input-queue-full rather than dropping seq truth. */
static struct frame_input_rec frame_last_input[1024];
static uint32_t frame_nlast;
static uint64_t frame_gen, frame_refused;
/* Cursor shape truth per hwnd (Rust cursors mirror,
 * hwnd-sorted insert like surfaces). */
struct frame_cursor_rec {
    uint64_t hwnd, seq;
    uint32_t shape;
};
static struct frame_cursor_rec
    frame_cursors[SEAT_FRAME_MAX_SURFACES];
static uint32_t frame_ncursors;
static const char *cursor_shape_name(uint32_t shape)
{
    static const char *names[] = {
        "hidden", "default", "text", "wait", "crosshair",
        "vertical-text", "nwse-resize", "nesw-resize",
        "ew-resize", "ns-resize", "all-scroll",
        "not-allowed", "pointer", "progress", "help",
    };
    return shape < sizeof(names) / sizeof(names[0])
        ? names[shape] : NULL;
}
static void frame_cursor_clear(uint64_t hwnd)
{
    uint32_t i;
    for (i = 0; i < frame_ncursors; i++)
        if (frame_cursors[i].hwnd == hwnd) {
            memmove(&frame_cursors[i],
                    &frame_cursors[i + 1],
                    (frame_ncursors - i - 1) *
                        sizeof(frame_cursors[0]));
            frame_ncursors--;
            return;
        }
}
/* Pressed-key truth per hwnd (Rust keys_down mirror,
 * hwnd-sorted records, codes sorted by (vk, extended)
 * with extended as bit 8). Kind 6 release-all clears;
 * snapshot keys-down lines render live windows only. */
struct frame_keys_rec {
    uint64_t hwnd;
    uint16_t codes[255];
    uint32_t count;
};
static struct frame_keys_rec
    frame_keys[SEAT_FRAME_MAX_SURFACES];
static uint32_t frame_nkeys;
static struct frame_keys_rec *frame_keys_find(
    uint64_t hwnd, int create)
{
    uint32_t i;
    for (i = 0; i < frame_nkeys; i++)
        if (frame_keys[i].hwnd >= hwnd)
            break;
    if (i < frame_nkeys && frame_keys[i].hwnd == hwnd)
        return &frame_keys[i];
    if (!create ||
        frame_nkeys >= SEAT_FRAME_MAX_SURFACES)
        return NULL;
    memmove(&frame_keys[i + 1], &frame_keys[i],
            (frame_nkeys - i) * sizeof(frame_keys[0]));
    memset(&frame_keys[i], 0, sizeof(frame_keys[i]));
    frame_keys[i].hwnd = hwnd;
    frame_nkeys++;
    return &frame_keys[i];
}
static void frame_keys_clear(uint64_t hwnd)
{
    uint32_t i;
    for (i = 0; i < frame_nkeys; i++)
        if (frame_keys[i].hwnd == hwnd) {
            memmove(&frame_keys[i], &frame_keys[i + 1],
                    (frame_nkeys - i - 1) *
                        sizeof(frame_keys[0]));
            frame_nkeys--;
            return;
        }
}
static int frame_key_pressed(uint64_t hwnd, uint32_t code,
                             uint32_t flags)
{
    struct frame_keys_rec *r = frame_keys_find(hwnd, 0);
    uint16_t key = (uint16_t)(code |
        ((flags & SEAT_INPUT_FLAG_EXTENDED) ? 0x100 : 0));
    uint32_t i;
    if (!r)
        return 0;
    for (i = 0; i < r->count; i++)
        if (r->codes[i] == key)
            return 1;
    return 0;
}
static void frame_keys_apply(const struct frame_input_rec *q)
{
    struct frame_keys_rec *r;
    uint16_t key;
    uint32_t i;
    if (q->kind == SEAT_INPUT_KEY_RELEASE_ALL) {
        frame_keys_clear(q->hwnd);
        return;
    }
    if (q->kind != SEAT_INPUT_KEY)
        return;
    key = (uint16_t)(q->code |
        ((q->flags & SEAT_INPUT_FLAG_EXTENDED) ? 0x100 : 0));
    if (q->flags & SEAT_INPUT_FLAG_DOWN) {
        r = frame_keys_find(q->hwnd, 1);
        if (!r)
            return; /* cap: svc86 wins cap 128 live */
        for (i = 0; i < r->count; i++)
            if ((r->codes[i] & 0xff) > q->code ||
                ((r->codes[i] & 0xff) == q->code &&
                 r->codes[i] >= key))
                break;
        if (i < r->count && r->codes[i] == key)
            return;
        if (r->count >= 255)
            return;
        memmove(&r->codes[i + 1], &r->codes[i],
                (r->count - i) * sizeof(r->codes[0]));
        r->codes[i] = key;
        r->count++;
    } else {
        r = frame_keys_find(q->hwnd, 0);
        if (!r)
            return;
        for (i = 0; i < r->count; i++)
            if (r->codes[i] == key) {
                memmove(&r->codes[i], &r->codes[i + 1],
                        (r->count - i - 1) *
                            sizeof(r->codes[0]));
                r->count--;
                break;
            }
        if (r->count == 0)
            frame_keys_clear(q->hwnd);
    }
}

/* Pressed-button truth per hwnd (Rust buttons_down
 * mirror, hwnd-sorted records, codes 0..4 sorted).
 * Kind 7 release-all clears; kind=5 leave does not
 * (guest button still down until kind 7 lands);
 * snapshot buttons-down lines live windows only. */
struct frame_buttons_rec {
    uint64_t hwnd;
    uint32_t codes[5];
    uint32_t count;
};
static struct frame_buttons_rec
    frame_buttons[SEAT_FRAME_MAX_SURFACES];
static uint32_t frame_nbuttons;
static struct frame_buttons_rec *frame_buttons_find(
    uint64_t hwnd, int create)
{
    uint32_t i;
    for (i = 0; i < frame_nbuttons; i++)
        if (frame_buttons[i].hwnd >= hwnd)
            break;
    if (i < frame_nbuttons &&
        frame_buttons[i].hwnd == hwnd)
        return &frame_buttons[i];
    if (!create ||
        frame_nbuttons >= SEAT_FRAME_MAX_SURFACES)
        return NULL;
    memmove(&frame_buttons[i + 1], &frame_buttons[i],
            (frame_nbuttons - i) *
                sizeof(frame_buttons[0]));
    memset(&frame_buttons[i], 0,
           sizeof(frame_buttons[i]));
    frame_buttons[i].hwnd = hwnd;
    frame_nbuttons++;
    return &frame_buttons[i];
}
static void frame_buttons_clear(uint64_t hwnd)
{
    uint32_t i;
    for (i = 0; i < frame_nbuttons; i++)
        if (frame_buttons[i].hwnd == hwnd) {
            memmove(&frame_buttons[i],
                    &frame_buttons[i + 1],
                    (frame_nbuttons - i - 1) *
                        sizeof(frame_buttons[0]));
            frame_nbuttons--;
            return;
        }
}
static int frame_button_pressed(uint64_t hwnd,
                                uint32_t code)
{
    struct frame_buttons_rec *r =
        frame_buttons_find(hwnd, 0);
    uint32_t i;
    if (!r)
        return 0;
    for (i = 0; i < r->count; i++)
        if (r->codes[i] == code)
            return 1;
    return 0;
}
static void frame_buttons_apply(
    const struct frame_input_rec *q)
{
    struct frame_buttons_rec *r;
    uint32_t i;
    if (q->kind == SEAT_INPUT_BUTTON_RELEASE_ALL) {
        frame_buttons_clear(q->hwnd);
        return;
    }
    if (q->kind != SEAT_INPUT_MOUSE_BUTTON)
        return;
    if (q->flags & SEAT_INPUT_FLAG_DOWN) {
        r = frame_buttons_find(q->hwnd, 1);
        if (!r)
            return; /* cap: svc86 wins cap 128 live */
        for (i = 0; i < r->count; i++)
            if (r->codes[i] >= q->code)
                break;
        if (i < r->count && r->codes[i] == q->code)
            return;
        if (r->count >= 5)
            return;
        memmove(&r->codes[i + 1], &r->codes[i],
                (r->count - i) * sizeof(r->codes[0]));
        r->codes[i] = q->code;
        r->count++;
    } else {
        r = frame_buttons_find(q->hwnd, 0);
        if (!r)
            return;
        for (i = 0; i < r->count; i++)
            if (r->codes[i] == q->code) {
                memmove(&r->codes[i], &r->codes[i + 1],
                        (r->count - i - 1) *
                            sizeof(r->codes[0]));
                r->count--;
                break;
            }
        if (r->count == 0)
            frame_buttons_clear(q->hwnd);
    }
}

static uint64_t get_u64le(const uint8_t *p)
{
    return (uint64_t)get_u32le(p) |
           ((uint64_t)get_u32le(p + 4) << 32);
}
static uint32_t frame_checksum(const uint8_t *p, size_t n)
{
    uint32_t h = 0x811c9dc5u;
    size_t i;
    for (i = 0; i < n; i++) {
        h ^= p[i];
        h *= 0x01000193u;
    }
    return h;
}
static int text_append_hex32(char *buf, size_t cap,
                             size_t *len, uint32_t v)
{
    static const char hex[] = "0123456789abcdef";
    char tmp[8];
    int i;
    for (i = 7; i >= 0; i--) {
        tmp[i] = hex[v & 0xf];
        v >>= 4;
    }
    return text_append(buf, cap, len, tmp, 8);
}
/* Rust FrameInputState::render exact. */
static int frame_render(char *buf, size_t cap, size_t *len,
                        const char *head, const char *detail)
{
    *len = 0;
    buf[0] = '\0';
    return text_append_str(buf, cap, len, head) &&
        text_append_str(buf, cap, len, "\n") &&
        text_append_str(buf, cap, len, detail) &&
        text_append_str(buf, cap, len,
            "\nframe-input surfaces=") &&
        text_append_u32(buf, cap, len, frame_nsurfaces) &&
        text_append_str(buf, cap, len, " queued-input=") &&
        text_append_u32(buf, cap, len, frame_nqueue) &&
        text_append_str(buf, cap, len, " refused=") &&
        text_append_u64(buf, cap, len, frame_refused) &&
        text_append_str(buf, cap, len, " gen=") &&
        text_append_u64(buf, cap, len, frame_gen) &&
        text_append_str(buf, cap, len,
            "\nframe-input established=false (membrane "
            "pattern/container payload only; no real "
            "Windows window, no real IVSHMEM/GPU, no "
            "Wayland/KWin surface, no PC/VM)\n");
}
static int32_t frame_reply(uint8_t *out, size_t out_cap,
                           size_t *out_len, int accepted,
                           uint32_t verb, uint32_t count,
                           const char *head,
                           const char *detail,
                           const uint8_t *tail,
                           size_t tail_len)
{
    static char buf[40000];
    size_t blen = 0;
    if (!frame_render(buf, sizeof(buf), &blen, head, detail))
        return STATUS_BUFFER_TOO_SMALL;
    if (out_cap < SEAT_FRAME_INPUT_HDR_SIZE + blen + tail_len)
        return STATUS_BUFFER_TOO_SMALL;
    put_u32le(out, SEAT_FRAME_INPUT_VERSION);
    put_u32le(out + 4, accepted ? 1 : 0);
    put_u32le(out + 8, verb);
    put_u32le(out + 12, 0); /* established=false */
    put_u32le(out + 16, count);
    put_u32le(out + 20, (uint32_t)blen);
    memcpy(out + SEAT_FRAME_INPUT_HDR_SIZE, buf, blen);
    if (tail_len > 0)
        memcpy(out + SEAT_FRAME_INPUT_HDR_SIZE + blen,
               tail, tail_len);
    *out_len = SEAT_FRAME_INPUT_HDR_SIZE + blen + tail_len;
    return STATUS_OK;
}
static int32_t frame_refuse(uint8_t *out, size_t out_cap,
                            size_t *out_len, uint32_t verb,
                            const char *reason)
{
    char head[128];
    size_t hlen = 0;
    frame_refused++;
    if (!text_append_str(head, sizeof(head), &hlen,
                         "frame-input refusal: ") ||
        !text_append_str(head, sizeof(head), &hlen, reason))
        return STATUS_BUFFER_TOO_SMALL;
    return frame_reply(out, out_cap, out_len, 0, verb, 0,
                       head, "frame-input unchanged",
                       NULL, 0);
}
static int32_t frame_accept(uint8_t *out, size_t out_cap,
                            size_t *out_len, uint32_t verb,
                            uint32_t count,
                            const char *detail)
{
    const char *name = verb == SEAT_FRAME_VERB_FRAME
        ? "frame" : verb == SEAT_FRAME_VERB_INPUT
        ? "input" : verb == SEAT_FRAME_VERB_POLL_INPUT
        ? "poll-input" : verb == SEAT_FRAME_VERB_PULL_PIXELS
        ? "pull-pixels" : verb == SEAT_FRAME_VERB_FRAME_BEGIN
        ? "frame-begin" : verb == SEAT_FRAME_VERB_FRAME_CHUNK
        ? "frame-chunk" : verb == SEAT_FRAME_VERB_FRAME_FINISH
        ? "frame-finish" : verb == SEAT_FRAME_VERB_FRAME_ABORT
        ? "frame-abort" : verb == SEAT_FRAME_VERB_PULL_CHUNK
        ? "pull-chunk" : verb == SEAT_FRAME_VERB_CURSOR
        ? "cursor" : "snapshot";
    char head[64];
    size_t hlen = 0;
    if (!text_append_str(head, sizeof(head), &hlen,
                         "frame-input verb=") ||
        !text_append_str(head, sizeof(head), &hlen, name))
        return STATUS_BUFFER_TOO_SMALL;
    return frame_reply(out, out_cap, out_len, 1, verb,
                       count, head, detail, NULL, 0);
}
/* Binding gate mirror Rust shell_session_binding: NULL
 * when bound (bound profile = tray:profile tip), else
 * the exact refusal reason. */
static const char *frame_binding_refusal(void)
{
    uint32_t pos;
    const char *tip, *rest, *sess;
    size_t tip_len, sid_len, sess_len, i;
    uint64_t sess_v = 0;
    if (!logon_recorded)
        return "unarmed-session";
    if (!logon_recorded_sid[0] || !logon_recorded_profile[0])
        return "armed-record-incomplete";
    if (!shell_tray_find("tray:identity", 13, &pos))
        return "missing-identity-marker";
    tip = shell_tray[pos].tip;
    tip_len = strlen(tip);
    if (tip_len < 4 || memcmp(tip, "sid=", 4) != 0)
        return "malformed-identity-marker";
    rest = tip + 4;
    sess = strstr(rest, " session=");
    if (!sess)
        return "malformed-identity-marker";
    sid_len = (size_t)(sess - rest);
    sess += 9;
    sess_len = strlen(sess);
    if (!bytes_valid_sid((const uint8_t *)rest, sid_len) ||
        sess_len == 0 ||
        (sess_len > 1 && sess[0] == '0'))
        return "malformed-identity-marker";
    for (i = 0; i < sess_len; i++) {
        if (sess[i] < '0' || sess[i] > '9')
            return "malformed-identity-marker";
        sess_v = sess_v * 10 + (uint64_t)(sess[i] - '0');
        if (sess_v > 0xffffffffu)
            return "malformed-identity-marker";
    }
    if (sid_len != strlen(logon_recorded_sid) ||
        memcmp(rest, logon_recorded_sid, sid_len) != 0)
        return "sid-mismatch";
    if (sess_v != logon_recorded_session)
        return "session-mismatch";
    if (!shell_tray_find("tray:profile", 12, &pos))
        return "missing-profile-marker";
    if (!bytes_valid_profile(
            (const uint8_t *)shell_tray[pos].tip,
            strlen(shell_tray[pos].tip)))
        return "malformed-profile-marker";
    if (strcmp(shell_tray[pos].tip,
               logon_recorded_profile) != 0)
        return "profile-mismatch";
    return NULL;
}
/* svc86 win lookup by numeric hwnd ("hwnd:<n>" id). */
static int frame_win_find(uint64_t hwnd, uint32_t *pos)
{
    char id[32];
    size_t len = 0;
    if (!text_append_str(id, sizeof(id), &len, "hwnd:") ||
        !text_append_u64(id, sizeof(id), &len, hwnd))
        return 0;
    return shell_win_find(id, len, pos);
}
static uint64_t frame_nonzero(const struct frame_surface_rec *s)
{
    uint64_t n = 0;
    uint32_t i;
    for (i = 0; i + 4 <= s->pixel_len; i += 4)
        if (s->pixels[i] || s->pixels[i + 1] ||
            s->pixels[i + 2])
            n++;
    return n;
}
/* svc74 InputEvent::encode validation exact. */
static int frame_input_event_ok(uint32_t kind, int32_t x,
                                int32_t y, uint32_t code,
                                uint32_t flags)
{
    if (x < -32768 || x > 65535 || y < -32768 || y > 65535)
        return 0;
    switch (kind) {
    case SEAT_INPUT_MOUSE_MOVE:
    case SEAT_INPUT_MOUSE_LEAVE:
        return code == 0 && flags == 0;
    case SEAT_INPUT_MOUSE_BUTTON:
        return code <= 4 && /* 3/4 = XBUTTON1/2 */
            (flags == SEAT_INPUT_FLAG_DOWN ||
             flags == SEAT_INPUT_FLAG_UP);
    case SEAT_INPUT_MOUSE_WHEEL: {
        int32_t d = (int32_t)code;
        return (flags == 0 ||
                flags == SEAT_INPUT_FLAG_HORIZONTAL) &&
               d != 0 && d >= -12000 && d <= 12000;
    }
    case SEAT_INPUT_KEY:
        return code >= 1 && code <= 255 &&
            (flags & ~(SEAT_INPUT_FLAG_DOWN |
                       SEAT_INPUT_FLAG_UP |
                       SEAT_INPUT_FLAG_EXTENDED |
                       SEAT_INPUT_FLAG_REPEAT)) == 0 &&
            ((flags & SEAT_INPUT_FLAG_DOWN) != 0) !=
            ((flags & SEAT_INPUT_FLAG_UP) != 0) &&
            /* repeat rides a down, never an up */
            (!(flags & SEAT_INPUT_FLAG_REPEAT) ||
             (flags & SEAT_INPUT_FLAG_DOWN));
    case SEAT_INPUT_KEY_RELEASE_ALL:
    case SEAT_INPUT_BUTTON_RELEASE_ALL:
    case SEAT_INPUT_FOCUS_REQUEST:
    case SEAT_INPUT_CLOSE_REQUEST:
        return x == 0 && y == 0 && code == 0 &&
            flags == 0;
    case SEAT_INPUT_RESIZE_REQUEST:
        return x >= 1 && x <= 8192 && y >= 1 &&
            y <= 8192 && code == 0 && flags == 0;
    case SEAT_INPUT_MAXIMIZE_REQUEST:
    case SEAT_INPUT_UNMAXIMIZE_REQUEST:
    case SEAT_INPUT_FULLSCREEN_REQUEST:
    case SEAT_INPUT_UNFULLSCREEN_REQUEST:
        return x == 0 && y == 0 && code == 0 &&
            flags == 0;
    case SEAT_INPUT_CHAR_TEXT:
        return x == 0 && y == 0 && flags == 0 &&
            code >= 0x20 && code <= 0x10ffff &&
            code != 0x7f &&
            !(code >= 0xd800 && code <= 0xdfff);
    default:
        return 0;
    }
}

static int frame_staging_find(uint64_t hwnd)
{
    uint32_t i;
    for (i = 0; i < frame_nstaging; i++)
        if (frame_staging[i].hwnd == hwnd)
            return (int)i;
    return -1;
}
static void frame_staging_drop(uint32_t at)
{
    free(frame_staging[at].pixels);
    memmove(&frame_staging[at], &frame_staging[at + 1],
            (frame_nstaging - at - 1) *
                sizeof(frame_staging[0]));
    frame_nstaging--;
}

static int32_t handle_frame_input(const uint8_t *payload,
                                  size_t payload_len,
                                  uint8_t *out,
                                  size_t out_cap,
                                  size_t *out_len)
{
    static char detail[32768];
    uint32_t version, verb, session, sid_len;
    const uint8_t *body;
    size_t body_len, dlen;
    const char *bind;
    int ok;
    if (payload_len < 17 || payload_len > SEAT_MAX_FRAME)
        return STATUS_INVALID_PARAMETER;
    version = get_u32le(payload);
    verb = get_u32le(payload + 4);
    session = get_u32le(payload + 8);
    sid_len = get_u32le(payload + 12);
    if (version != SEAT_FRAME_INPUT_VERSION ||
        verb < SEAT_FRAME_VERB_FRAME ||
        verb > SEAT_FRAME_VERB_CURSOR ||
        sid_len == 0 || sid_len > 128 ||
        payload_len < 16 + (size_t)sid_len)
        return STATUS_INVALID_PARAMETER;
    if (!bytes_valid_sid(payload + 16, sid_len))
        return STATUS_INVALID_PARAMETER;
    body = payload + 16 + sid_len;
    body_len = payload_len - 16 - sid_len;
    ok = verb == SEAT_FRAME_VERB_FRAME ? body_len >= 80
        : verb == SEAT_FRAME_VERB_INPUT ? body_len == 40
        : verb == SEAT_FRAME_VERB_PULL_PIXELS
            ? body_len == 24
        : verb == SEAT_FRAME_VERB_FRAME_BEGIN
            ? body_len == 56
        : verb == SEAT_FRAME_VERB_FRAME_CHUNK
            ? body_len > 24 &&
                body_len <= 24 + SEAT_FRAME_CHUNK_MAX
        : verb == SEAT_FRAME_VERB_FRAME_FINISH ||
                verb == SEAT_FRAME_VERB_FRAME_ABORT
            ? body_len == 16
        : verb == SEAT_FRAME_VERB_PULL_CHUNK
            ? body_len == 40
        : verb == SEAT_FRAME_VERB_CURSOR
            ? body_len == 32
            : body_len == 0;
    if (!ok)
        return STATUS_INVALID_PARAMETER;
    frame_gen++;
    bind = frame_binding_refusal();
    if (bind)
        return frame_refuse(out, out_cap, out_len, verb,
                            bind);
    if (sid_len != strlen(logon_recorded_sid) ||
        memcmp(payload + 16, logon_recorded_sid,
               sid_len) != 0)
        return frame_refuse(out, out_cap, out_len, verb,
                            "sid-mismatch");
    if (session != logon_recorded_session)
        return frame_refuse(out, out_cap, out_len, verb,
                            "session-mismatch");
    dlen = 0;
    detail[0] = '\0';
    if (verb == SEAT_FRAME_VERB_FRAME) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        int32_t x = (int32_t)get_u32le(body + 16);
        int32_t y = (int32_t)get_u32le(body + 20);
        uint32_t w = get_u32le(body + 24);
        uint32_t h = get_u32le(body + 28);
        uint32_t format = get_u32le(body + 32);
        uint32_t stride = get_u32le(body + 36);
        uint32_t dirty_count = get_u32le(body + 40);
        uint32_t kind = get_u32le(body + 44);
        uint64_t buffer_id = get_u64le(body + 48);
        uint64_t buffer_offset = get_u64le(body + 56);
        uint64_t buffer_len = get_u64le(body + 64);
        uint32_t checksum = get_u32le(body + 72);
        uint32_t reserved = get_u32le(body + 76);
        uint32_t pos, rail_surface, i, at;
        const uint8_t *pixels;
        size_t want;
        struct frame_surface_rec *s;
        if (hwnd == 0 || seq == 0 || reserved != 0)
            return STATUS_INVALID_PARAMETER;
        if (!frame_win_find(hwnd, &pos))
            return frame_refuse(out, out_cap, out_len,
                                verb, "unknown-window");
        rail_surface = shell_wins[pos].surface;
        if (w == 0 || h == 0 || w > SEAT_FRAME_MAX_DIM ||
            h > SEAT_FRAME_MAX_DIM ||
            (uint64_t)w * h * 4 >
                SEAT_FRAME_MAX_PIXEL_BYTES ||
            stride != w * 4)
            return frame_refuse(out, out_cap, out_len,
                                verb, "bad-geometry");
        if ((format != SEAT_FRAME_FORMAT_BGRA8 &&
             format != SEAT_FRAME_FORMAT_RGBA8) ||
            (kind != SEAT_FRAME_PAYLOAD_INLINE &&
             kind != SEAT_FRAME_PAYLOAD_IVSHMEM_SHAPED))
            return frame_refuse(out, out_cap, out_len,
                                verb, "bad-format");
        if (dirty_count == 0 ||
            dirty_count > SEAT_FRAME_MAX_DIRTY ||
            body_len < 80 + (size_t)dirty_count * 16)
            return frame_refuse(out, out_cap, out_len,
                                verb, "bad-dirty-rect");
        for (i = 0; i < dirty_count; i++) {
            const uint8_t *r = body + 80 + i * 16;
            int32_t dx = (int32_t)get_u32le(r);
            int32_t dy = (int32_t)get_u32le(r + 4);
            uint32_t dw = get_u32le(r + 8);
            uint32_t dh = get_u32le(r + 12);
            if (dx < 0 || dy < 0 || dw == 0 || dh == 0 ||
                (uint64_t)(uint32_t)dx + dw > w ||
                (uint64_t)(uint32_t)dy + dh > h)
                return frame_refuse(out, out_cap, out_len,
                                    verb, "bad-dirty-rect");
        }
        pixels = body + 80 + (size_t)dirty_count * 16;
        want = (size_t)w * h * 4;
        if (body_len - 80 - (size_t)dirty_count * 16 !=
                want ||
            buffer_len != want ||
            frame_checksum(pixels, want) != checksum)
            return frame_refuse(out, out_cap, out_len,
                                verb, "torn-frame");
        {
            uint8_t *copy = malloc(want);
            if (!copy)
                return STATUS_BUFFER_TOO_SMALL;
            memcpy(copy, pixels, want);
            pixels = copy;
        }
        at = 0;
        while (at < frame_nsurfaces &&
               frame_surfaces[at].hwnd < hwnd)
            at++;
        if (at < frame_nsurfaces &&
            frame_surfaces[at].hwnd == hwnd) {
            s = &frame_surfaces[at];
            if (seq < s->seq) {
                free((void *)pixels);
                return frame_refuse(out, out_cap, out_len,
                                    verb, "stale-seq");
            }
            if (seq == s->seq) {
                if (checksum == s->checksum && w == s->w &&
                    h == s->h && x == s->x && y == s->y &&
                    format == s->format) {
                    s->duplicates++;
                    ok = text_append_str(detail,
                            sizeof(detail), &dlen,
                            "frame-duplicate hwnd=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen, hwnd) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen, " seq=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen, seq) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " duplicates=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen,
                            s->duplicates) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " repainted=0 checksum=") &&
                        text_append_hex32(detail,
                            sizeof(detail), &dlen, checksum);
                    free((void *)pixels);
                    if (!ok)
                        return STATUS_BUFFER_TOO_SMALL;
                    return frame_accept(out, out_cap,
                                        out_len, verb, 1,
                                        detail);
                }
                free((void *)pixels);
                return frame_refuse(out, out_cap, out_len,
                    verb, "duplicate-seq-conflict");
            }
        } else {
            if (frame_nsurfaces >= SEAT_FRAME_MAX_SURFACES) {
                free((void *)pixels);
                return frame_refuse(out, out_cap, out_len,
                                    verb,
                                    "too-many-surfaces");
            }
            memmove(&frame_surfaces[at + 1],
                    &frame_surfaces[at],
                    (frame_nsurfaces - at) *
                        sizeof(frame_surfaces[0]));
            frame_nsurfaces++;
            memset(&frame_surfaces[at], 0,
                   sizeof(frame_surfaces[0]));
            frame_surfaces[at].hwnd = hwnd;
        }
        s = &frame_surfaces[at];
        s->seq = seq; s->x = x; s->y = y; s->w = w;
        s->h = h; s->format = format;
        s->rail_surface = rail_surface;
        s->checksum = checksum;
        s->frames++;
        s->pixel_len = (uint32_t)want;
        free(s->pixels);
        s->pixels = (uint8_t *)pixels;
        ok = text_append_str(detail, sizeof(detail), &dlen,
                "frame hwnd=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            hwnd) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " rail_surface=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            rail_surface) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " seq=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            seq) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " geometry=") &&
            text_append_i32(detail, sizeof(detail), &dlen,
                            x) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            ",") &&
            text_append_i32(detail, sizeof(detail), &dlen,
                            y) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " ") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            w) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            "x") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            h) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " format=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            format) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " dirty=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            dirty_count) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " transport=");
        if (ok && kind == SEAT_FRAME_PAYLOAD_INLINE)
            ok = text_append_str(detail, sizeof(detail),
                                 &dlen, "inline");
        else if (ok)
            ok = text_append_str(detail, sizeof(detail),
                    &dlen,
                    "ivshmem-shaped-descriptor buffer=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, buffer_id) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " offset=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, buffer_offset) &&
                text_append_str(detail, sizeof(detail),
                    &dlen,
                    " (container payload, no real "
                    "IVSHMEM)");
        {
            const uint8_t *corner = s->pixels;
            const uint8_t *center = s->pixels +
                ((size_t)(h / 2) * w + w / 2) * 4;
            int j;
            ok = ok && text_append_str(detail,
                    sizeof(detail), &dlen,
                    " nonzero-pixels=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, frame_nonzero(s)) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " checksum=") &&
                text_append_hex32(detail, sizeof(detail),
                                  &dlen, checksum) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " corner-bgra=[");
            for (j = 0; ok && j < 4; j++)
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        j ? ", " : "") &&
                    text_append_u32(detail, sizeof(detail),
                                    &dlen, corner[j]);
            ok = ok && text_append_str(detail,
                    sizeof(detail), &dlen,
                    "] center-bgra=[");
            for (j = 0; ok && j < 4; j++)
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        j ? ", " : "") &&
                    text_append_u32(detail, sizeof(detail),
                                    &dlen, center[j]);
            ok = ok && text_append_str(detail,
                    sizeof(detail), &dlen, "] frames=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, s->frames);
        }
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb, 1,
                            detail);
    }
    if (verb == SEAT_FRAME_VERB_INPUT) {
        struct frame_input_rec q;
        uint32_t pos, i;
        q.hwnd = get_u64le(body);
        q.seq = get_u64le(body + 8);
        q.kind = get_u32le(body + 16);
        q.x = (int32_t)get_u32le(body + 20);
        q.y = (int32_t)get_u32le(body + 24);
        q.code = get_u32le(body + 28);
        q.flags = get_u32le(body + 32);
        if (q.hwnd == 0 || q.seq == 0 ||
            get_u32le(body + 36) != 0)
            return STATUS_INVALID_PARAMETER;
        if (!frame_input_event_ok(q.kind, q.x, q.y, q.code,
                                  q.flags))
            return frame_refuse(out, out_cap, out_len,
                                verb, "bad-input-event");
        if (!frame_win_find(q.hwnd, &pos))
            return frame_refuse(out, out_cap, out_len,
                                verb, "unknown-window");
        /* Focus-loss reset + focus/close/resize-
         * request exemption mirror: kind
         * 6/7/9/10/11 and a tracked kind=4/kind=2
         * up queue unfocused (known window only);
         * rest keep focused gate exact. Kind
         * 9/10/11 never set focused/closed/
         * geometry truth: guest applies,
         * svc86/frame originates real. */
        if (!shell_wins[pos].focused &&
            q.kind != SEAT_INPUT_KEY_RELEASE_ALL &&
            q.kind != SEAT_INPUT_BUTTON_RELEASE_ALL &&
            q.kind != SEAT_INPUT_FOCUS_REQUEST &&
            q.kind != SEAT_INPUT_CLOSE_REQUEST &&
            q.kind != SEAT_INPUT_RESIZE_REQUEST &&
            q.kind != SEAT_INPUT_MAXIMIZE_REQUEST &&
            q.kind != SEAT_INPUT_UNMAXIMIZE_REQUEST &&
            q.kind != SEAT_INPUT_FULLSCREEN_REQUEST &&
            q.kind != SEAT_INPUT_UNFULLSCREEN_REQUEST &&
            !(q.kind == SEAT_INPUT_KEY &&
              (q.flags & SEAT_INPUT_FLAG_UP) &&
              frame_key_pressed(q.hwnd, q.code, q.flags)) &&
            !(q.kind == SEAT_INPUT_MOUSE_BUTTON &&
              (q.flags & SEAT_INPUT_FLAG_UP) &&
              frame_button_pressed(q.hwnd, q.code)))
            return frame_refuse(out, out_cap, out_len, verb,
                                "unfocused-input-target");
        /* Key repeat truth: a repeat is a re-down of a
         * VK the seat already tracks pressed for this
         * hwnd; anything else is invented input. */
        if (q.kind == SEAT_INPUT_KEY &&
            (q.flags & SEAT_INPUT_FLAG_REPEAT) &&
            !frame_key_pressed(q.hwnd, q.code, q.flags))
            return frame_refuse(out, out_cap, out_len, verb,
                                "repeat-not-pressed");
        for (i = 0; i < frame_nlast; i++)
            if (frame_last_input[i].hwnd == q.hwnd)
                break;
        if (i < frame_nlast) {
            struct frame_input_rec *last =
                &frame_last_input[i];
            if (q.seq < last->seq)
                return frame_refuse(out, out_cap, out_len,
                                    verb, "stale-input-seq");
            if (q.seq == last->seq) {
                if (last->kind == q.kind &&
                    last->x == q.x && last->y == q.y &&
                    last->code == q.code &&
                    last->flags == q.flags) {
                    ok = text_append_str(detail,
                            sizeof(detail), &dlen,
                            "input-duplicate hwnd=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen, q.hwnd) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen, " seq=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen, q.seq) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " requeued=0 queued=") &&
                        text_append_u32(detail,
                            sizeof(detail), &dlen,
                            frame_nqueue);
                    if (!ok)
                        return STATUS_BUFFER_TOO_SMALL;
                    return frame_accept(out, out_cap,
                        out_len, verb, frame_nqueue, detail);
                }
                return frame_refuse(out, out_cap, out_len,
                    verb, "duplicate-input-seq-conflict");
            }
        }
        /* Hover-move/resize coalescing mirror:
         * undrained tail move or resize same hwnd
         * replaced in place (seq/x/y exact, order
         * kept); full queue still accepts a
         * coalescable move. */
        if ((q.kind == SEAT_INPUT_MOUSE_MOVE ||
             q.kind == SEAT_INPUT_RESIZE_REQUEST) &&
            frame_nqueue > 0 &&
            frame_queue[frame_nqueue - 1].kind ==
                q.kind &&
            frame_queue[frame_nqueue - 1].hwnd == q.hwnd) {
            frame_queue[frame_nqueue - 1] = q;
            if (i >= frame_nlast)
                i = frame_nlast++;
            frame_last_input[i] = q;
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "input-coalesced hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                        &dlen, q.hwnd) &&
                text_append_str(detail, sizeof(detail),
                        &dlen, " seq=") &&
                text_append_u64(detail, sizeof(detail),
                        &dlen, q.seq) &&
                text_append_str(detail, sizeof(detail),
                        &dlen, " kind=") &&
                text_append_u32(detail, sizeof(detail),
                        &dlen, q.kind) &&
                text_append_str(detail, sizeof(detail),
                        &dlen, " x=") &&
                text_append_i32(detail, sizeof(detail),
                        &dlen, q.x) &&
                text_append_str(detail, sizeof(detail),
                        &dlen, " y=") &&
                text_append_i32(detail, sizeof(detail),
                        &dlen, q.y) &&
                text_append_str(detail, sizeof(detail),
                        &dlen, " queued=") &&
                text_append_u32(detail, sizeof(detail),
                        &dlen, frame_nqueue);
            if (!ok)
                return STATUS_BUFFER_TOO_SMALL;
            return frame_accept(out, out_cap, out_len, verb,
                                frame_nqueue, detail);
        }
        if (frame_nqueue >= SEAT_FRAME_MAX_QUEUED_INPUT ||
            (i >= frame_nlast &&
             frame_nlast >=
                 sizeof(frame_last_input) /
                     sizeof(frame_last_input[0])))
            return frame_refuse(out, out_cap, out_len, verb,
                                "input-queue-full");
        if (q.kind == SEAT_INPUT_MOUSE_LEAVE)
            frame_cursor_clear(q.hwnd); /* leave reset */
        frame_keys_apply(&q);
        frame_buttons_apply(&q);
        if (i >= frame_nlast)
            i = frame_nlast++;
        frame_last_input[i] = q;
        frame_queue[frame_nqueue++] = q;
        ok = text_append_str(detail, sizeof(detail), &dlen,
                "input hwnd=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            q.hwnd) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " seq=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            q.seq) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " kind=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            q.kind) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " x=") &&
            text_append_i32(detail, sizeof(detail), &dlen,
                            q.x) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " y=") &&
            text_append_i32(detail, sizeof(detail), &dlen,
                            q.y) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " code=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            q.code) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " flags=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            q.flags) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " queued=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            frame_nqueue);
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb,
                            frame_nqueue, detail);
    }
    if (verb == SEAT_FRAME_VERB_POLL_INPUT) {
        uint32_t drained = frame_nqueue, i;
        ok = text_append_str(detail, sizeof(detail), &dlen,
                             "drained=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            drained);
        for (i = 0; ok && i < drained; i++) {
            struct frame_input_rec *q = &frame_queue[i];
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "\ninput-record hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, q->hwnd) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " seq=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, q->seq) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " kind=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, q->kind) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " x=") &&
                text_append_i32(detail, sizeof(detail),
                                &dlen, q->x) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " y=") &&
                text_append_i32(detail, sizeof(detail),
                                &dlen, q->y) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " code=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, q->code) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " flags=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, q->flags);
        }
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        frame_nqueue = 0;
        return frame_accept(out, out_cap, out_len, verb,
                            drained, detail);
    }
    if (verb == SEAT_FRAME_VERB_PULL_PIXELS) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        uint32_t want_checksum = get_u32le(body + 16);
        uint32_t i;
        struct frame_surface_rec *s = NULL;
        if (hwnd == 0 || seq == 0 ||
            get_u32le(body + 20) != 0)
            return STATUS_INVALID_PARAMETER;
        for (i = 0; i < frame_nsurfaces; i++)
            if (frame_surfaces[i].hwnd == hwnd)
                s = &frame_surfaces[i];
        if (!s)
            return frame_refuse(out, out_cap, out_len, verb,
                                "unknown-surface");
        if (seq != s->seq || want_checksum != s->checksum)
            return frame_refuse(out, out_cap, out_len, verb,
                                "pixel-drift");
        if (s->pixel_len > SEAT_FRAME_MAX_PIXEL_BYTES)
            return frame_refuse(out, out_cap, out_len, verb,
                                "frame-too-large-for-pull");
        ok = text_append_str(detail, sizeof(detail), &dlen,
                "pull bound sid=") &&
            text_append_str(detail, sizeof(detail), &dlen,
                            logon_recorded_sid) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " session=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            logon_recorded_session) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " profile=") &&
            text_append_str(detail, sizeof(detail), &dlen,
                            logon_recorded_profile) &&
            text_append_str(detail, sizeof(detail), &dlen,
                " established=false\npixels hwnd=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            hwnd) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " rail_surface=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            s->rail_surface) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " seq=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            seq) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " geometry=") &&
            text_append_i32(detail, sizeof(detail), &dlen,
                            s->x) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            ",") &&
            text_append_i32(detail, sizeof(detail), &dlen,
                            s->y) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " ") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            s->w) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            "x") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            s->h) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " format=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            s->format) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " nonzero-pixels=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            frame_nonzero(s)) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " checksum=") &&
            text_append_hex32(detail, sizeof(detail), &dlen,
                              s->checksum) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " pixel-bytes=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            s->pixel_len);
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_reply(out, out_cap, out_len, 1, verb, 1,
                           "frame-input verb=pull-pixels",
                           detail, s->pixels, s->pixel_len);
    }
    if (verb == SEAT_FRAME_VERB_FRAME_BEGIN) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        int32_t x = (int32_t)get_u32le(body + 16);
        int32_t y = (int32_t)get_u32le(body + 20);
        uint32_t w = get_u32le(body + 24);
        uint32_t h = get_u32le(body + 28);
        uint32_t format = get_u32le(body + 32);
        uint32_t stride = get_u32le(body + 36);
        uint64_t pixel_bytes = get_u64le(body + 40);
        uint32_t checksum = get_u32le(body + 48);
        uint32_t pos, rail_surface;
        int at;
        struct frame_staging_rec *g;
        if (hwnd == 0 || seq == 0 ||
            get_u32le(body + 52) != 0)
            return STATUS_INVALID_PARAMETER;
        if (!frame_win_find(hwnd, &pos))
            return frame_refuse(out, out_cap, out_len,
                                verb, "unknown-window");
        rail_surface = shell_wins[pos].surface;
        if (w == 0 || h == 0 ||
            w > SEAT_FRAME_NATIVE_MAX_DIM ||
            h > SEAT_FRAME_NATIVE_MAX_DIM ||
            pixel_bytes != (uint64_t)w * h * 4 ||
            pixel_bytes >
                SEAT_FRAME_NATIVE_MAX_PIXEL_BYTES ||
            stride != w * 4)
            return frame_refuse(out, out_cap, out_len,
                                verb, "bad-geometry");
        if (format != SEAT_FRAME_FORMAT_BGRA8 &&
            format != SEAT_FRAME_FORMAT_RGBA8)
            return frame_refuse(out, out_cap, out_len,
                                verb, "bad-format");
        at = frame_staging_find(hwnd);
        if (at < 0) {
            uint32_t i;
            int have_surface = 0;
            for (i = 0; i < frame_nsurfaces; i++)
                if (frame_surfaces[i].hwnd == hwnd)
                    have_surface = 1;
            if (!have_surface &&
                frame_nsurfaces + frame_nstaging >=
                    SEAT_FRAME_MAX_SURFACES)
                return frame_refuse(out, out_cap,
                    out_len, verb, "too-many-surfaces");
            if (frame_nstaging >=
                    SEAT_FRAME_MAX_SURFACES)
                return frame_refuse(out, out_cap,
                    out_len, verb, "too-many-surfaces");
            at = (int)frame_nstaging++;
            memset(&frame_staging[at], 0,
                   sizeof(frame_staging[0]));
        }
        g = &frame_staging[at];
        free(g->pixels);
        g->pixels = malloc((size_t)pixel_bytes);
        if (!g->pixels) {
            frame_staging_drop((uint32_t)at);
            return STATUS_BUFFER_TOO_SMALL;
        }
        g->hwnd = hwnd; g->seq = seq; g->x = x; g->y = y;
        g->w = w; g->h = h; g->format = format;
        g->rail_surface = rail_surface;
        g->checksum = checksum;
        g->pixel_bytes = (uint32_t)pixel_bytes;
        g->staged = 0;
        ok = text_append_str(detail, sizeof(detail),
                &dlen, "frame-begin hwnd=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, hwnd) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " rail_surface=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, rail_surface) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " seq=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, seq) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " geometry=") &&
            text_append_i32(detail, sizeof(detail),
                            &dlen, x) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, ",") &&
            text_append_i32(detail, sizeof(detail),
                            &dlen, y) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " ") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, w) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, "x") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, h) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " format=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, format) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " pixel-bytes=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, pixel_bytes) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " checksum=") &&
            text_append_hex32(detail, sizeof(detail),
                              &dlen, checksum) &&
            text_append_str(detail, sizeof(detail), &dlen,
                " transport=chunked-native staged=0");
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb,
                            1, detail);
    }
    if (verb == SEAT_FRAME_VERB_FRAME_CHUNK) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        uint64_t offset = get_u64le(body + 16);
        size_t chunk_len = body_len - 24;
        int at;
        struct frame_staging_rec *g;
        if (hwnd == 0 || seq == 0)
            return STATUS_INVALID_PARAMETER;
        at = frame_staging_find(hwnd);
        if (at < 0)
            return frame_refuse(out, out_cap, out_len,
                                verb, "no-staging");
        g = &frame_staging[at];
        if (seq != g->seq)
            return frame_refuse(out, out_cap, out_len,
                                verb, "staging-mismatch");
        if (offset != g->staged ||
            (uint64_t)g->staged + chunk_len >
                g->pixel_bytes) {
            frame_staging_drop((uint32_t)at);
            return frame_refuse(out, out_cap, out_len,
                verb, "chunk-offset-mismatch");
        }
        memcpy(g->pixels + g->staged, body + 24,
               chunk_len);
        g->staged += (uint32_t)chunk_len;
        ok = text_append_str(detail, sizeof(detail),
                &dlen, "frame-chunk hwnd=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, hwnd) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " seq=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, seq) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " offset=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, offset) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " chunk-bytes=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, chunk_len) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " staged=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, g->staged) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " pixel-bytes=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, g->pixel_bytes);
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb,
                            1, detail);
    }
    if (verb == SEAT_FRAME_VERB_FRAME_FINISH) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        int at;
        struct frame_staging_rec g;
        uint32_t i, sat;
        struct frame_surface_rec *s;
        if (hwnd == 0 || seq == 0)
            return STATUS_INVALID_PARAMETER;
        at = frame_staging_find(hwnd);
        if (at < 0)
            return frame_refuse(out, out_cap, out_len,
                                verb, "no-staging");
        if (seq != frame_staging[at].seq)
            return frame_refuse(out, out_cap, out_len,
                                verb, "staging-mismatch");
        g = frame_staging[at];
        memmove(&frame_staging[at],
                &frame_staging[at + 1],
                (frame_nstaging - (uint32_t)at - 1) *
                    sizeof(frame_staging[0]));
        frame_nstaging--;
        if (g.staged != g.pixel_bytes ||
            frame_checksum(g.pixels, g.pixel_bytes) !=
                g.checksum) {
            free(g.pixels);
            return frame_refuse(out, out_cap, out_len,
                                verb, "torn-frame");
        }
        sat = 0;
        while (sat < frame_nsurfaces &&
               frame_surfaces[sat].hwnd < hwnd)
            sat++;
        if (sat < frame_nsurfaces &&
            frame_surfaces[sat].hwnd == hwnd) {
            s = &frame_surfaces[sat];
            if (seq < s->seq) {
                free(g.pixels);
                return frame_refuse(out, out_cap,
                    out_len, verb, "stale-seq");
            }
            if (seq == s->seq) {
                if (g.checksum == s->checksum &&
                    g.w == s->w && g.h == s->h &&
                    g.x == s->x && g.y == s->y &&
                    g.format == s->format) {
                    s->duplicates++;
                    free(g.pixels);
                    ok = text_append_str(detail,
                            sizeof(detail), &dlen,
                            "frame-duplicate hwnd=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen, hwnd) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " seq=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen, seq) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " duplicates=") &&
                        text_append_u64(detail,
                            sizeof(detail), &dlen,
                            s->duplicates) &&
                        text_append_str(detail,
                            sizeof(detail), &dlen,
                            " repainted=0 checksum=") &&
                        text_append_hex32(detail,
                            sizeof(detail), &dlen,
                            g.checksum);
                    if (!ok)
                        return STATUS_BUFFER_TOO_SMALL;
                    return frame_accept(out, out_cap,
                                        out_len, verb, 1,
                                        detail);
                }
                free(g.pixels);
                return frame_refuse(out, out_cap,
                    out_len, verb,
                    "duplicate-seq-conflict");
            }
        } else {
            memmove(&frame_surfaces[sat + 1],
                    &frame_surfaces[sat],
                    (frame_nsurfaces - sat) *
                        sizeof(frame_surfaces[0]));
            frame_nsurfaces++;
            memset(&frame_surfaces[sat], 0,
                   sizeof(frame_surfaces[0]));
            frame_surfaces[sat].hwnd = hwnd;
        }
        s = &frame_surfaces[sat];
        s->seq = seq; s->x = g.x; s->y = g.y;
        s->w = g.w; s->h = g.h; s->format = g.format;
        s->rail_surface = g.rail_surface;
        s->checksum = g.checksum;
        s->frames++;
        s->pixel_len = g.pixel_bytes;
        free(s->pixels);
        s->pixels = g.pixels;
        {
            const uint8_t *corner = s->pixels;
            const uint8_t *center = s->pixels +
                ((size_t)(g.h / 2) * g.w + g.w / 2) * 4;
            int j;
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "frame hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, hwnd) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " rail_surface=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, g.rail_surface) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " seq=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, seq) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " geometry=") &&
                text_append_i32(detail, sizeof(detail),
                                &dlen, g.x) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, ",") &&
                text_append_i32(detail, sizeof(detail),
                                &dlen, g.y) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " ") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, g.w) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, "x") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, g.h) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " format=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, g.format) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " dirty=1") &&
                text_append_str(detail, sizeof(detail),
                                &dlen,
                                " transport="
                                "chunked-native") &&
                text_append_str(detail, sizeof(detail),
                                &dlen,
                                " nonzero-pixels=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, frame_nonzero(s)) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " checksum=") &&
                text_append_hex32(detail, sizeof(detail),
                                  &dlen, g.checksum) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " corner-bgra=[");
            for (j = 0; ok && j < 4; j++)
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        j ? ", " : "") &&
                    text_append_u32(detail,
                                    sizeof(detail),
                                    &dlen, corner[j]);
            ok = ok && text_append_str(detail,
                    sizeof(detail), &dlen,
                    "] center-bgra=[");
            for (j = 0; ok && j < 4; j++)
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        j ? ", " : "") &&
                    text_append_u32(detail,
                                    sizeof(detail),
                                    &dlen, center[j]);
            ok = ok && text_append_str(detail,
                    sizeof(detail), &dlen,
                    "] frames=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, s->frames);
            (void)i;
        }
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb,
                            1, detail);
    }
    if (verb == SEAT_FRAME_VERB_FRAME_ABORT) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        int at;
        uint32_t discarded, pixel_bytes;
        if (hwnd == 0 || seq == 0)
            return STATUS_INVALID_PARAMETER;
        at = frame_staging_find(hwnd);
        if (at < 0)
            return frame_refuse(out, out_cap, out_len,
                                verb, "no-staging");
        if (seq != frame_staging[at].seq)
            return frame_refuse(out, out_cap, out_len,
                                verb, "staging-mismatch");
        discarded = frame_staging[at].staged;
        pixel_bytes = frame_staging[at].pixel_bytes;
        frame_staging_drop((uint32_t)at);
        ok = text_append_str(detail, sizeof(detail),
                &dlen, "frame-abort hwnd=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, hwnd) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " seq=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, seq) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " discarded=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, discarded) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " pixel-bytes=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, pixel_bytes);
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb,
                            1, detail);
    }
    if (verb == SEAT_FRAME_VERB_PULL_CHUNK) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        uint32_t want_checksum = get_u32le(body + 16);
        uint64_t offset = get_u64le(body + 24);
        uint32_t len = get_u32le(body + 32);
        uint32_t i;
        struct frame_surface_rec *s = NULL;
        if (hwnd == 0 || seq == 0 ||
            get_u32le(body + 20) != 0 ||
            get_u32le(body + 36) != 0)
            return STATUS_INVALID_PARAMETER;
        for (i = 0; i < frame_nsurfaces; i++)
            if (frame_surfaces[i].hwnd == hwnd)
                s = &frame_surfaces[i];
        if (!s)
            return frame_refuse(out, out_cap, out_len,
                                verb, "unknown-surface");
        if (seq != s->seq ||
            want_checksum != s->checksum)
            return frame_refuse(out, out_cap, out_len,
                                verb, "pixel-drift");
        if (len == 0 || len > SEAT_FRAME_CHUNK_MAX ||
            offset > s->pixel_len ||
            offset + len > s->pixel_len)
            return frame_refuse(out, out_cap, out_len,
                                verb,
                                "chunk-out-of-range");
        ok = text_append_str(detail, sizeof(detail),
                &dlen, "pull bound sid=") &&
            text_append_str(detail, sizeof(detail), &dlen,
                            logon_recorded_sid) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " session=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen,
                            logon_recorded_session) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " profile=") &&
            text_append_str(detail, sizeof(detail),
                            &dlen,
                            logon_recorded_profile) &&
            text_append_str(detail, sizeof(detail), &dlen,
                " established=false\npixels hwnd=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, hwnd) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " rail_surface=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, s->rail_surface) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " seq=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, seq) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " geometry=") &&
            text_append_i32(detail, sizeof(detail),
                            &dlen, s->x) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, ",") &&
            text_append_i32(detail, sizeof(detail),
                            &dlen, s->y) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " ") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, s->w) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, "x") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, s->h) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " format=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, s->format) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " nonzero-pixels=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, frame_nonzero(s)) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " checksum=") &&
            text_append_hex32(detail, sizeof(detail),
                              &dlen, s->checksum) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " pixel-bytes=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, s->pixel_len) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            "\nchunk hwnd=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, hwnd) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " seq=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, seq) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " offset=") &&
            text_append_u64(detail, sizeof(detail),
                            &dlen, offset) &&
            text_append_str(detail, sizeof(detail),
                            &dlen, " chunk-bytes=") &&
            text_append_u32(detail, sizeof(detail),
                            &dlen, len);
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_reply(out, out_cap, out_len, 1, verb,
                           1,
                           "frame-input verb=pull-chunk",
                           detail,
                           s->pixels + (size_t)offset, len);
    }
    if (verb == SEAT_FRAME_VERB_CURSOR) {
        uint64_t hwnd = get_u64le(body);
        uint64_t seq = get_u64le(body + 8);
        uint32_t shape = get_u32le(body + 16);
        const char *name = cursor_shape_name(shape);
        uint32_t pos, i;
        if (hwnd == 0 || seq == 0 ||
            get_u32le(body + 20) != 0 ||
            get_u32le(body + 24) != 0 ||
            get_u32le(body + 28) != 0)
            return STATUS_INVALID_PARAMETER;
        if (!name)
            return frame_refuse(out, out_cap, out_len,
                                verb,
                                "unknown-cursor-shape");
        if (!frame_win_find(hwnd, &pos))
            return frame_refuse(out, out_cap, out_len,
                                verb, "unknown-window");
        for (i = 0; i < frame_ncursors; i++)
            if (frame_cursors[i].hwnd >= hwnd)
                break;
        if (i < frame_ncursors &&
            frame_cursors[i].hwnd == hwnd) {
            if (seq < frame_cursors[i].seq)
                return frame_refuse(out, out_cap, out_len,
                                    verb, "stale-cursor-seq");
            if (seq == frame_cursors[i].seq) {
                if (shape != frame_cursors[i].shape)
                    return frame_refuse(out, out_cap,
                        out_len, verb,
                        "duplicate-cursor-seq-conflict");
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        "cursor-duplicate hwnd=") &&
                    text_append_u64(detail, sizeof(detail),
                                    &dlen, hwnd) &&
                    text_append_str(detail, sizeof(detail),
                                    &dlen, " seq=") &&
                    text_append_u64(detail, sizeof(detail),
                                    &dlen, seq) &&
                    text_append_str(detail, sizeof(detail),
                                    &dlen, " shape=") &&
                    text_append_u32(detail, sizeof(detail),
                                    &dlen, shape) &&
                    text_append_str(detail, sizeof(detail),
                                    &dlen, " name=") &&
                    text_append_str(detail, sizeof(detail),
                                    &dlen, name) &&
                    text_append_str(detail, sizeof(detail),
                                    &dlen, " reapplied=0");
                if (!ok)
                    return STATUS_BUFFER_TOO_SMALL;
                return frame_accept(out, out_cap, out_len,
                                    verb, 1, detail);
            }
            frame_cursors[i].seq = seq;
            frame_cursors[i].shape = shape;
        } else {
            if (frame_ncursors >= SEAT_FRAME_MAX_SURFACES)
                return frame_refuse(out, out_cap, out_len,
                                    verb, "too-many-surfaces");
            memmove(&frame_cursors[i + 1],
                    &frame_cursors[i],
                    (frame_ncursors - i) *
                        sizeof(frame_cursors[0]));
            frame_cursors[i].hwnd = hwnd;
            frame_cursors[i].seq = seq;
            frame_cursors[i].shape = shape;
            frame_ncursors++;
        }
        ok = text_append_str(detail, sizeof(detail), &dlen,
                "cursor hwnd=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            hwnd) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " seq=") &&
            text_append_u64(detail, sizeof(detail), &dlen,
                            seq) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " shape=") &&
            text_append_u32(detail, sizeof(detail), &dlen,
                            shape) &&
            text_append_str(detail, sizeof(detail), &dlen,
                            " name=") &&
            text_append_str(detail, sizeof(detail), &dlen,
                            name);
        if (!ok)
            return STATUS_BUFFER_TOO_SMALL;
        return frame_accept(out, out_cap, out_len, verb, 1,
                            detail);
    }
    /* Snapshot. Close reset: purge cursor truth for
     * windows no longer in svc86 truth. */
    {
        uint32_t i = 0;
        while (i < frame_ncursors) {
            uint32_t pos;
            if (frame_win_find(frame_cursors[i].hwnd,
                               &pos))
                i++;
            else
                frame_cursor_clear(frame_cursors[i].hwnd);
        }
        i = 0;
        while (i < frame_nkeys) {
            uint32_t pos;
            if (frame_win_find(frame_keys[i].hwnd, &pos))
                i++;
            else
                frame_keys_clear(frame_keys[i].hwnd);
        }
        i = 0;
        while (i < frame_nbuttons) {
            uint32_t pos;
            if (frame_win_find(frame_buttons[i].hwnd,
                               &pos))
                i++;
            else
                frame_buttons_clear(
                    frame_buttons[i].hwnd);
        }
    }
    ok = text_append_str(detail, sizeof(detail), &dlen,
            "snapshot bound sid=") &&
        text_append_str(detail, sizeof(detail), &dlen,
                        logon_recorded_sid) &&
        text_append_str(detail, sizeof(detail), &dlen,
                        " session=") &&
        text_append_u32(detail, sizeof(detail), &dlen,
                        logon_recorded_session) &&
        text_append_str(detail, sizeof(detail), &dlen,
                        " profile=") &&
        text_append_str(detail, sizeof(detail), &dlen,
                        logon_recorded_profile) &&
        text_append_str(detail, sizeof(detail), &dlen,
                        " established=false");
    {
        uint32_t i;
        for (i = 0; ok && i < frame_nsurfaces; i++) {
            struct frame_surface_rec *s =
                &frame_surfaces[i];
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "\nsurface hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, s->hwnd) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " rail_surface=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, s->rail_surface) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " seq=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, s->seq) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " geometry=") &&
                text_append_i32(detail, sizeof(detail),
                                &dlen, s->x) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, ",") &&
                text_append_i32(detail, sizeof(detail),
                                &dlen, s->y) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " ") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, s->w) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, "x") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, s->h) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " format=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, s->format) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " nonzero-pixels=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, frame_nonzero(s)) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " checksum=") &&
                text_append_hex32(detail, sizeof(detail),
                                  &dlen, s->checksum) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " frames=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, s->frames) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " duplicates=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, s->duplicates);
        }
    }
    {
        uint32_t i;
        for (i = 0; ok && i < frame_ncursors; i++) {
            struct frame_cursor_rec *cu =
                &frame_cursors[i];
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "\ncursor hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, cu->hwnd) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " seq=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, cu->seq) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " shape=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, cu->shape) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " name=") &&
                text_append_str(detail, sizeof(detail),
                                &dlen,
                                cursor_shape_name(cu->shape));
        }
    }
    {
        uint32_t i, j;
        for (i = 0; ok && i < frame_nkeys; i++) {
            struct frame_keys_rec *kr = &frame_keys[i];
            if (kr->count == 0)
                continue;
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "\nkeys-down hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, kr->hwnd) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " count=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, kr->count) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " codes=");
            for (j = 0; ok && j < kr->count; j++)
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        j ? "," : "") &&
                    text_append_u32(detail,
                        sizeof(detail), &dlen,
                        kr->codes[j] & 0xff) &&
                    (!(kr->codes[j] & 0x100) ||
                     text_append_str(detail,
                        sizeof(detail), &dlen, "e"));
        }
    }
    {
        uint32_t i, j;
        for (i = 0; ok && i < frame_nbuttons; i++) {
            struct frame_buttons_rec *br =
                &frame_buttons[i];
            if (br->count == 0)
                continue;
            ok = text_append_str(detail, sizeof(detail),
                    &dlen, "\nbuttons-down hwnd=") &&
                text_append_u64(detail, sizeof(detail),
                                &dlen, br->hwnd) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " count=") &&
                text_append_u32(detail, sizeof(detail),
                                &dlen, br->count) &&
                text_append_str(detail, sizeof(detail),
                                &dlen, " codes=");
            for (j = 0; ok && j < br->count; j++)
                ok = text_append_str(detail,
                        sizeof(detail), &dlen,
                        j ? "," : "") &&
                    text_append_u32(detail,
                        sizeof(detail), &dlen,
                        br->codes[j]);
        }
    }
    if (!ok)
        return STATUS_BUFFER_TOO_SMALL;
    return frame_accept(out, out_cap, out_len, verb,
                        frame_nsurfaces, detail);
}

/* In-process svc86 origination for the guest shell agent
 * (shell_agent.c): one record verbatim, same handle_shell
 * state the host snapshot/click verbs read back over the
 * wire, so agent truth and host truth are one state, not
 * two copies. Returns 1 accepted, 0 refused by svc86
 * state, -1 malformed (never reaches state). The render
 * is discarded here; established stays 0 in the header
 * handle_shell writes, membrane exact. */
int seat_shell_apply(const char *record)
{
    static uint8_t payload[SEAT_SHELL_MAX];
    static uint8_t out[SEAT_MAX_FRAME];
    size_t rlen, out_len = 0;
    int32_t st;
    if (!record)
        return -1;
    rlen = strlen(record);
    if (rlen == 0 || rlen + 4 > SEAT_SHELL_MAX)
        return -1;
    put_u32le(payload, SEAT_SHELL_VERSION);
    /* Guest agent origination rides the guest envelope
     * stream (2026-12-24): epoch = current guest epoch
     * or 1, lsn = last accepted + 1. Already-enveloped
     * and snapshot records pass verbatim. A refused
     * inner record consumes no lsn (commit on accept
     * in handle_shell), next poll reuses it exact. */
    if (strcmp(record, "snapshot") != 0 &&
        strncmp(record, "env|", 4) != 0 &&
        strcmp(record, "env") != 0) {
        static char wrapped[SEAT_SHELL_MAX];
        size_t wl = 0;
        uint64_t epoch = shell_env_epoch[1] ?
            shell_env_epoch[1] : 1;
        int wok = text_append_str(wrapped,
                sizeof(wrapped), &wl, "env|guest|") &&
            text_append_u64(wrapped, sizeof(wrapped),
                &wl, epoch) &&
            text_append_str(wrapped, sizeof(wrapped),
                &wl, "|") &&
            text_append_u64(wrapped, sizeof(wrapped),
                &wl, shell_env_lsn[1] + 1) &&
            text_append_str(wrapped, sizeof(wrapped),
                &wl, "|") &&
            text_append(wrapped, sizeof(wrapped), &wl,
                record, rlen);
        if (!wok || wl + 4 > SEAT_SHELL_MAX)
            return -1;
        memcpy(payload + 4, wrapped, wl);
        rlen = wl;
    } else {
        memcpy(payload + 4, record, rlen);
    }
    st = handle_shell(payload, rlen + 4, out, sizeof(out),
                      &out_len);
    if (st != STATUS_OK || out_len < SEAT_SHELL_HDR_SIZE)
        return -1;
    return get_u32le(out + 4) == 1 ? 1 : 0;
}

/* Drain one pending host->guest shell intent FIFO (see
 * seat_core.h). Kind 1 focus window id, kind 2 start.
 * Bad args leave the queue untouched, fail closed. */
int seat_shell_drain_intent(char *id_out, size_t cap)
{
    return seat_shell_drain_intent_ex(id_out, cap, NULL,
                                      NULL, NULL, NULL);
}

int seat_shell_drain_intent_ex(char *id_out, size_t cap,
                               uint64_t *owner_hwnd,
                               uint32_t *uid,
                               uint32_t *callback,
                               uint32_t *version)
{
    uint32_t kind;
    size_t idn;
    if (!id_out || cap == 0)
        return -1;
    if (shell_npending == 0)
        return 0;
    idn = strlen(shell_pending[0].id);
    if (cap <= idn)
        return -1;
    kind = shell_pending[0].kind;
    if (owner_hwnd)
        *owner_hwnd = shell_pending[0].owner_hwnd;
    if (uid)
        *uid = shell_pending[0].uid;
    if (callback)
        *callback = shell_pending[0].callback;
    if (version)
        *version = shell_pending[0].version;
    memcpy(id_out, shell_pending[0].id, idn + 1);
    memmove(&shell_pending[0], &shell_pending[1],
        (shell_npending - 1) * sizeof(shell_pending[0]));
    shell_npending--;
    return (int)kind;
}

/* Drain one queued svc87 input record FIFO (see
 * seat_core.h). Same queue wire verb 3 drains, so a
 * record applies exactly once whichever path takes it.
 * Bad args leave the queue untouched, fail closed. */
int seat_frame_drain_input(struct seat_input_event *ev,
                           uint64_t *seq)
{
    if (!ev || !seq)
        return -1;
    if (frame_nqueue == 0)
        return 0;
    ev->hwnd = frame_queue[0].hwnd;
    ev->kind = frame_queue[0].kind;
    ev->x = frame_queue[0].x;
    ev->y = frame_queue[0].y;
    ev->code = frame_queue[0].code;
    ev->flags = frame_queue[0].flags;
    *seq = frame_queue[0].seq;
    memmove(&frame_queue[0], &frame_queue[1],
        (frame_nqueue - 1) * sizeof(frame_queue[0]));
    frame_nqueue--;
    return 1;
}

/* Guest frame origination deposit (see seat_core.h):
 * build the svc87 verb 1 payload exact and run the
 * same handler the wire runs. No second state, no
 * binding shortcut: an unarmed/mismatched/unknown
 * deposit refuses whole exactly as a wire deposit. */
int seat_frame_deposit(uint32_t session, const char *sid,
                       uint64_t hwnd, uint64_t seq,
                       int32_t x, int32_t y,
                       uint32_t w, uint32_t h,
                       const uint8_t *pixels,
                       size_t pixel_len)
{
    static uint8_t payload[SEAT_MAX_FRAME];
    static uint8_t out[SEAT_MAX_FRAME];
    size_t sid_len, off, out_len = 0;
    uint8_t *body;
    int32_t st;
    if (!sid || !pixels || session == 0 || hwnd == 0 ||
        seq == 0 || w == 0 || h == 0 ||
        w > SEAT_FRAME_NATIVE_MAX_DIM ||
        h > SEAT_FRAME_NATIVE_MAX_DIM ||
        pixel_len != (size_t)w * h * 4 ||
        pixel_len > SEAT_FRAME_NATIVE_MAX_PIXEL_BYTES)
        return -1;
    sid_len = strlen(sid);
    if (sid_len == 0 || sid_len > 128 ||
        !bytes_valid_sid((const uint8_t *)sid, sid_len))
        return -1;
    if (w > SEAT_FRAME_MAX_DIM ||
        h > SEAT_FRAME_MAX_DIM ||
        pixel_len > SEAT_FRAME_MAX_PIXEL_BYTES) {
        /* Native-size: verbs 6-8 chunked in-process,
         * same handler/gate as the wire; any refusal
         * aborts staging whole, last good kept. */
        size_t done = 0;
        uint8_t *b;
        put_u32le(payload, SEAT_FRAME_INPUT_VERSION);
        put_u32le(payload + 4,
                  SEAT_FRAME_VERB_FRAME_BEGIN);
        put_u32le(payload + 8, session);
        put_u32le(payload + 12, (uint32_t)sid_len);
        memcpy(payload + 16, sid, sid_len);
        b = payload + 16 + sid_len;
        put_u32le(b, (uint32_t)hwnd);
        put_u32le(b + 4, (uint32_t)(hwnd >> 32));
        put_u32le(b + 8, (uint32_t)seq);
        put_u32le(b + 12, (uint32_t)(seq >> 32));
        put_u32le(b + 16, (uint32_t)x);
        put_u32le(b + 20, (uint32_t)y);
        put_u32le(b + 24, w);
        put_u32le(b + 28, h);
        put_u32le(b + 32, SEAT_FRAME_FORMAT_BGRA8);
        put_u32le(b + 36, w * 4);
        put_u32le(b + 40, (uint32_t)pixel_len);
        put_u32le(b + 44, 0);
        put_u32le(b + 48,
                  frame_checksum(pixels, pixel_len));
        put_u32le(b + 52, 0);
        st = handle_frame_input(payload,
                                16 + sid_len + 56, out,
                                sizeof(out), &out_len);
        if (st != STATUS_OK ||
            out_len < SEAT_FRAME_INPUT_HDR_SIZE)
            return -1;
        if (!get_u32le(out + 4))
            return 0;
        while (done < pixel_len) {
            size_t chunk = pixel_len - done;
            if (chunk > SEAT_FRAME_CHUNK_MAX)
                chunk = SEAT_FRAME_CHUNK_MAX;
            put_u32le(payload + 4,
                      SEAT_FRAME_VERB_FRAME_CHUNK);
            b = payload + 16 + sid_len;
            put_u32le(b, (uint32_t)hwnd);
            put_u32le(b + 4, (uint32_t)(hwnd >> 32));
            put_u32le(b + 8, (uint32_t)seq);
            put_u32le(b + 12, (uint32_t)(seq >> 32));
            put_u32le(b + 16, (uint32_t)done);
            put_u32le(b + 20, 0);
            memcpy(b + 24, pixels + done, chunk);
            st = handle_frame_input(
                payload, 16 + sid_len + 24 + chunk, out,
                sizeof(out), &out_len);
            if (st != STATUS_OK ||
                out_len < SEAT_FRAME_INPUT_HDR_SIZE ||
                !get_u32le(out + 4)) {
                put_u32le(payload + 4,
                          SEAT_FRAME_VERB_FRAME_ABORT);
                handle_frame_input(
                    payload, 16 + sid_len + 16, out,
                    sizeof(out), &out_len);
                return st == STATUS_OK ? 0 : -1;
            }
            done += chunk;
        }
        put_u32le(payload + 4,
                  SEAT_FRAME_VERB_FRAME_FINISH);
        st = handle_frame_input(payload,
                                16 + sid_len + 16, out,
                                sizeof(out), &out_len);
        if (st != STATUS_OK ||
            out_len < SEAT_FRAME_INPUT_HDR_SIZE)
            return -1;
        return get_u32le(out + 4) ? 1 : 0;
    }
    put_u32le(payload, SEAT_FRAME_INPUT_VERSION);
    put_u32le(payload + 4, SEAT_FRAME_VERB_FRAME);
    put_u32le(payload + 8, session);
    put_u32le(payload + 12, (uint32_t)sid_len);
    memcpy(payload + 16, sid, sid_len);
    body = payload + 16 + sid_len;
    put_u32le(body, (uint32_t)hwnd);
    put_u32le(body + 4, (uint32_t)(hwnd >> 32));
    put_u32le(body + 8, (uint32_t)seq);
    put_u32le(body + 12, (uint32_t)(seq >> 32));
    put_u32le(body + 16, (uint32_t)x);
    put_u32le(body + 20, (uint32_t)y);
    put_u32le(body + 24, w);
    put_u32le(body + 28, h);
    put_u32le(body + 32, SEAT_FRAME_FORMAT_BGRA8);
    put_u32le(body + 36, w * 4);
    put_u32le(body + 40, 1); /* one full-frame dirty rect */
    put_u32le(body + 44, SEAT_FRAME_PAYLOAD_INLINE);
    put_u32le(body + 48, 0);
    put_u32le(body + 52, 0);
    put_u32le(body + 56, 0);
    put_u32le(body + 60, 0);
    put_u32le(body + 64, (uint32_t)pixel_len);
    put_u32le(body + 68, 0);
    put_u32le(body + 72, frame_checksum(pixels, pixel_len));
    put_u32le(body + 76, 0);
    put_u32le(body + 80, 0);
    put_u32le(body + 84, 0);
    put_u32le(body + 88, w);
    put_u32le(body + 92, h);
    memcpy(body + 96, pixels, pixel_len);
    off = 16 + sid_len + 96 + pixel_len;
    st = handle_frame_input(payload, off, out,
                            sizeof(out), &out_len);
    if (st != STATUS_OK || out_len < SEAT_FRAME_INPUT_HDR_SIZE)
        return -1;
    return get_u32le(out + 4) ? 1 : 0;
}

/* Guest cursor origination deposit (see seat_core.h):
 * exact svc87 verb 11 payload, same handler/gate. */
int seat_cursor_deposit(uint32_t session, const char *sid,
                        uint64_t hwnd, uint64_t seq,
                        uint32_t shape)
{
    static uint8_t payload[16 + 128 + 32];
    static uint8_t out[SEAT_MAX_FRAME];
    size_t sid_len, out_len = 0;
    uint8_t *body;
    int32_t st;
    if (!sid || session == 0 || hwnd == 0 || seq == 0 ||
        !cursor_shape_name(shape))
        return -1;
    sid_len = strlen(sid);
    if (sid_len == 0 || sid_len > 128 ||
        !bytes_valid_sid((const uint8_t *)sid, sid_len))
        return -1;
    put_u32le(payload, SEAT_FRAME_INPUT_VERSION);
    put_u32le(payload + 4, SEAT_FRAME_VERB_CURSOR);
    put_u32le(payload + 8, session);
    put_u32le(payload + 12, (uint32_t)sid_len);
    memcpy(payload + 16, sid, sid_len);
    body = payload + 16 + sid_len;
    put_u32le(body, (uint32_t)hwnd);
    put_u32le(body + 4, (uint32_t)(hwnd >> 32));
    put_u32le(body + 8, (uint32_t)seq);
    put_u32le(body + 12, (uint32_t)(seq >> 32));
    put_u32le(body + 16, shape);
    put_u32le(body + 20, 0);
    put_u32le(body + 24, 0);
    put_u32le(body + 28, 0);
    st = handle_frame_input(payload, 16 + sid_len + 32,
                            out, sizeof(out), &out_len);
    if (st != STATUS_OK ||
        out_len < SEAT_FRAME_INPUT_HDR_SIZE)
        return -1;
    return get_u32le(out + 4) ? 1 : 0;
}

int32_t seat_dispatch(uint32_t service, const uint8_t *payload,
                      size_t payload_len,
                      seat_reg_lookup_fn reg_lookup, void *reg_ctx,
                      seat_reg_set_fn reg_set, void *reg_set_ctx,
                      seat_window_list_fn window_list, void *win_ctx,
                      seat_surface_list_fn surface_list, void *surf_ctx,
                      seat_event_fn event, void *event_ctx,
                      seat_spawn_fn spawn, void *spawn_ctx,
                      seat_input_fn input, void *input_ctx, seat_file_fn file, void *file_ctx,
                      seat_state_fn state, void *state_ctx,
                      seat_reg_enum_fn reg_enum, void *reg_enum_ctx,
                      uint8_t *out, size_t out_cap, size_t *out_len)
{
    *out_len = 0;
    switch (service) {
    case SVC_SEAT_PING:
        if (payload_len > out_cap)
            return STATUS_BUFFER_TOO_SMALL;
        memcpy(out, payload, payload_len);
        *out_len = payload_len;
        return STATUS_OK;
    case SVC_REG_QUERY: {
        enum seat_hive hive;
        char subkey[1024], value[512];
        int32_t st = parse_reg_path(payload, payload_len, &hive,
                                    subkey, sizeof(subkey),
                                    value, sizeof(value));
        if (st != STATUS_OK)
            return st;
        if (!reg_lookup)
            return STATUS_NOT_IMPLEMENTED;
        return reg_lookup(reg_ctx, hive, subkey, value,
                          out, out_cap, out_len);
    }
    case SVC_REG_SET: {
        /* type u32 LE, path_len u32 LE, path, raw value bytes.
         * Validate everything before the registry layer: a bad
         * frame writes nothing. */
        enum seat_hive hive;
        char subkey[1024], value[512];
        uint32_t type, path_len;
        const uint8_t *data;
        size_t data_len;
        int32_t st;
        if (payload_len < 8)
            return STATUS_INVALID_PARAMETER;
        type = get_u32le(payload);
        path_len = get_u32le(payload + 4);
        if (path_len == 0 || (size_t)path_len > payload_len - 8)
            return STATUS_INVALID_PARAMETER;
        switch (type) {
        case SEAT_REG_SZ: case SEAT_REG_EXPAND_SZ:
        case SEAT_REG_BINARY: case SEAT_REG_MULTI_SZ:
            break;
        case SEAT_REG_DWORD:
            if (payload_len - 8 - path_len != 4)
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_REG_QWORD:
            if (payload_len - 8 - path_len != 8)
                return STATUS_INVALID_PARAMETER;
            break;
        default:
            return STATUS_INVALID_PARAMETER;
        }
        st = parse_reg_path(payload + 8, path_len, &hive,
                            subkey, sizeof(subkey),
                            value, sizeof(value));
        if (st != STATUS_OK)
            return st;
        if (!reg_set)
            return STATUS_NOT_IMPLEMENTED;
        data = payload + 8 + path_len;
        data_len = payload_len - 8 - path_len;
        /* String types: ensure trailing NUL (RegSetValueEx wants
         * it counted). Copy when missing; frame cap bounds it. */
        if ((type == SEAT_REG_SZ || type == SEAT_REG_EXPAND_SZ ||
             type == SEAT_REG_MULTI_SZ) &&
            (data_len == 0 || data[data_len - 1] != 0)) {
            static uint8_t buf[SEAT_MAX_FRAME];
            if (data_len + 1 > sizeof(buf))
                return STATUS_BUFFER_TOO_SMALL;
            memcpy(buf, data, data_len);
            buf[data_len] = 0;
            return reg_set(reg_set_ctx, hive, subkey, value, type,
                           buf, data_len + 1);
        }
        return reg_set(reg_set_ctx, hive, subkey, value, type,
                       data, data_len);
    }
    case SVC_REG_ENUM: {
        /* Service 80: one page of subkeys or values under a
         * key, for recursive UE-V capture. Everything is
         * validated before the registry layer; entries are
         * sanity-checked as they are packed and a page that
         * does not fit fails whole (no partial page the host
         * could mistake for complete, same rule as 71/72). */
        enum seat_hive hive;
        char subkey[1025];
        static char name[SEAT_REG_ENUM_MAX_NAME + 1];
        static uint8_t data[SEAT_MAX_FRAME];
        uint32_t kind, start, max_count, returned = 0, flags;
        size_t off = SEAT_REG_ENUM_HDR_SIZE, path_len;
        int32_t st;
        if (payload_len < SEAT_REG_ENUM_HDR_SIZE ||
            get_u32le(payload) != SEAT_REG_ENUM_VERSION)
            return STATUS_INVALID_PARAMETER;
        kind = get_u32le(payload + 4);
        start = get_u32le(payload + 8);
        max_count = get_u32le(payload + 12);
        path_len = get_u32le(payload + 20);
        if ((kind != SEAT_REG_ENUM_SUBKEYS &&
             kind != SEAT_REG_ENUM_VALUES) ||
            max_count == 0 || max_count > SEAT_REG_ENUM_MAX_COUNT ||
            get_u32le(payload + 16) != 0 ||
            path_len == 0 ||
            payload_len != SEAT_REG_ENUM_HDR_SIZE + path_len)
            return STATUS_INVALID_PARAMETER;
        st = parse_reg_key_path(payload + SEAT_REG_ENUM_HDR_SIZE,
                                path_len, &hive,
                                subkey, sizeof(subkey));
        if (st != STATUS_OK)
            return st;
        if (!reg_enum)
            return STATUS_NOT_IMPLEMENTED;
        if (out_cap < SEAT_REG_ENUM_HDR_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        flags = SEAT_REG_ENUM_VALIDATED;
        while (returned < max_count) {
            size_t name_len = 0, data_len = 0, entry;
            uint32_t type = 0, i;
            size_t hdr = kind == SEAT_REG_ENUM_VALUES ? 12 : 4;
            if (off + hdr > out_cap)
                return STATUS_BUFFER_TOO_SMALL;
            st = reg_enum(reg_enum_ctx, hive, subkey, kind,
                          start + returned, name, sizeof(name) - 1,
                          &name_len, &type, data, sizeof(data),
                          &data_len);
            if (st == STATUS_NO_MORE_ENTRIES)
                break;
            if (st != STATUS_OK)
                return st; /* incl. BUFFER_TOO_SMALL: whole page */
            if (name_len > SEAT_REG_ENUM_MAX_NAME ||
                data_len > SEAT_MAX_FRAME ||
                (kind == SEAT_REG_ENUM_SUBKEYS &&
                 (name_len == 0 || type != 0 || data_len != 0)))
                return STATUS_BUFFER_TOO_SMALL; /* layer lied */
            for (i = 0; i < name_len; i++)
                if (name[i] < 0x20 || name[i] == 0x7f ||
                    (kind == SEAT_REG_ENUM_SUBKEYS && name[i] == '\\'))
                    return STATUS_BUFFER_TOO_SMALL;
            entry = hdr + name_len +
                    (kind == SEAT_REG_ENUM_VALUES ? data_len : 0);
            if (off + entry > out_cap)
                return STATUS_BUFFER_TOO_SMALL;
            if (kind == SEAT_REG_ENUM_VALUES && data_len > 0)
                memcpy(out + off + hdr + name_len, data, data_len);
            put_u32le(out + off, (uint32_t)name_len);
            if (kind == SEAT_REG_ENUM_VALUES) {
                put_u32le(out + off + 4, type);
                put_u32le(out + off + 8, (uint32_t)data_len);
            }
            memcpy(out + off + hdr, name, name_len);
            off += entry;
            returned++;
        }
        if (returned == max_count) {
            /* Probe one past the page so HAS_MORE is a fact,
             * not a guess. A too-big next entry still proves
             * existence; any other error fails the page. */
            size_t name_len = 0, data_len = 0;
            uint32_t type = 0;
            static uint8_t probe[1];
            st = reg_enum(reg_enum_ctx, hive, subkey, kind,
                          start + returned, name, sizeof(name) - 1,
                          &name_len, &type, probe, 0, &data_len);
            if (st == STATUS_OK || st == STATUS_BUFFER_TOO_SMALL)
                flags |= SEAT_REG_ENUM_HAS_MORE;
            else if (st != STATUS_NO_MORE_ENTRIES)
                return st;
        }
        put_u32le(out, SEAT_REG_ENUM_VERSION);
        put_u32le(out + 4, kind);
        put_u32le(out + 8, start);
        put_u32le(out + 12, returned);
        put_u32le(out + 16, flags);
        put_u32le(out + 20, 0);
        *out_len = off;
        return STATUS_OK;
    }
    case SVC_EVENT_SIGNAL:
    case SVC_EVENT_WAIT_CHECK: {
        /* Named manual-reset event in the guest. Name bytes, no
         * NUL, printable ASCII (backslash allowed: Global\...).
         * Anything else fails closed before the event layer. */
        char name[SEAT_MAX_EVENT_NAME + 1];
        size_t i;
        if (payload_len == 0 || payload_len > SEAT_MAX_EVENT_NAME)
            return STATUS_INVALID_PARAMETER;
        for (i = 0; i < payload_len; i++)
            if (payload[i] < 0x20 || payload[i] > 0x7e)
                return STATUS_INVALID_PARAMETER;
        if (!event)
            return STATUS_NOT_IMPLEMENTED;
        memcpy(name, payload, payload_len);
        name[payload_len] = '\0';
        return event(event_ctx, service == SVC_EVENT_SIGNAL, name);
    }
    case SVC_CREATE_PROCESS: {
        /* Mutable NUL-terminated copy: CreateProcessA may write
         * into its command-line buffer. Validation first, spawn
         * only on a clean command line. */
        static char cmdline[SEAT_MAX_CMDLINE + 1];
        size_t i;
        int32_t st;
        if (payload_len == 0 || payload_len > SEAT_MAX_CMDLINE)
            return STATUS_INVALID_PARAMETER;
        for (i = 0; i < payload_len; i++)
            if (payload[i] == 0)
                return STATUS_INVALID_PARAMETER;
        if (!spawn)
            return STATUS_NOT_IMPLEMENTED;
        memcpy(cmdline, payload, payload_len);
        cmdline[payload_len] = '\0';
        st = spawn(spawn_ctx, cmdline, out, out_cap, out_len);
        if (st != STATUS_OK)
            *out_len = 0; /* error carries no pid text */
        else if (*out_len == 0 || *out_len > out_cap) {
            *out_len = 0;
            return STATUS_BUFFER_TOO_SMALL;
        }
        return st;
    }
    case SVC_WINDOW_LIST:
    case SVC_SURFACE_LIST: {
        /* 71 = window identity lines, 72 = same windows with
         * surface geometry/format/shm_id metadata (stub: shm_id
         * 0 until shared buffers land). Same fail-closed rules. */
        seat_window_list_fn lister =
            service == SVC_SURFACE_LIST ? surface_list : window_list;
        void *lister_ctx =
            service == SVC_SURFACE_LIST ? surf_ctx : win_ctx;
        int32_t st;
        if (payload_len != 0)
            return STATUS_INVALID_PARAMETER;
        if (!lister)
            return STATUS_NOT_IMPLEMENTED;
        st = lister(lister_ctx, out, out_cap, out_len);
        if (st != STATUS_OK) {
            *out_len = 0; /* no partial list, ever */
            return st;
        }
        if (*out_len > out_cap) {
            *out_len = 0;
            return STATUS_BUFFER_TOO_SMALL;
        }
        return STATUS_OK;
    }

    case SVC_DOORBELL: {
        /* Doorbell poll: window-change sequence + named-event
         * state in one round trip, so the host compositor can
         * sleep-poll cheaply and only re-list 71/72 when bit0
         * says the guest desktop actually changed. State lives
         * for the answerer lifetime (one host, one connection
         * at a time, same as the frame buffers). Everything is
         * validated before the window/event layers run. */
        static uint8_t win_buf[SEAT_MAX_FRAME];
        static uint32_t last_hash = 0, seq = 0;
        static int have_baseline = 0;
        uint32_t since_seq, name_len, hash, count, flags;
        uint32_t event_state = SEAT_DOORBELL_EVENT_NONE;
        size_t win_len = 0, i;
        int32_t st;
        if (payload_len < 12 ||
            get_u32le(payload) != SEAT_DOORBELL_VERSION)
            return STATUS_INVALID_PARAMETER;
        since_seq = get_u32le(payload + 4);
        name_len = get_u32le(payload + 8);
        if (name_len > SEAT_MAX_EVENT_NAME ||
            payload_len != 12 + (size_t)name_len)
            return STATUS_INVALID_PARAMETER;
        for (i = 0; i < name_len; i++)
            if (payload[12 + i] < 0x20 || payload[12 + i] > 0x7e)
                return STATUS_INVALID_PARAMETER;
        if (!window_list || (name_len > 0 && !event))
            return STATUS_NOT_IMPLEMENTED;
        if (out_cap < SEAT_DOORBELL_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        st = window_list(win_ctx, win_buf, sizeof(win_buf), &win_len);
        if (st != STATUS_OK)
            return st; /* no seq bump on a failed list */
        if (win_len > sizeof(win_buf))
            return STATUS_BUFFER_TOO_SMALL;
        /* FNV-1a over the exact list bytes the host would get
         * from service 71: title/pid/hwnd change = hash change. */
        hash = 2166136261u;
        count = 0;
        for (i = 0; i < win_len; i++) {
            hash ^= win_buf[i];
            hash *= 16777619u;
            if (win_buf[i] == '\n')
                count++;
        }
        flags = 0;
        if (!have_baseline) {
            have_baseline = 1;
            seq = 1;
            flags |= SEAT_DOORBELL_BASELINE;
        } else if (hash != last_hash) {
            seq++;
            if (seq == 0)
                seq = 1; /* wrap: 0 stays "unknown" */
        }
        last_hash = hash;
        if (since_seq != seq)
            flags |= SEAT_DOORBELL_CHANGED;
        if (name_len > 0) {
            char name[SEAT_MAX_EVENT_NAME + 1];
            memcpy(name, payload + 12, name_len);
            name[name_len] = '\0';
            st = event(event_ctx, 0, name);
            if (st == STATUS_OK) {
                event_state = SEAT_DOORBELL_EVENT_SIGNALED_STATE;
                flags |= SEAT_DOORBELL_EVENT_SIGNALED;
            } else if (st == STATUS_WAIT_TIMEOUT) {
                event_state = SEAT_DOORBELL_EVENT_NOT_YET;
            } else {
                return st;
            }
        }
        put_u32le(out, seq);
        put_u32le(out + 4, flags);
        put_u32le(out + 8, count);
        put_u32le(out + 12, hash);
        put_u32le(out + 16, event_state);
        *out_len = SEAT_DOORBELL_SIZE;
        return STATUS_OK;
    }
    case SVC_INPUT: {
        /* Host -> guest input, SendInput in the guest. Fixed
         * 32-byte event, everything validated here so a bad
         * frame never reaches the input layer. */
        struct seat_input_event ev;
        uint32_t injected = 0;
        int32_t st;
        if (payload_len != SEAT_INPUT_SIZE ||
            get_u32le(payload) != SEAT_INPUT_VERSION)
            return STATUS_INVALID_PARAMETER;
        ev.hwnd = (uint64_t)get_u32le(payload + 4) |
                  ((uint64_t)get_u32le(payload + 8) << 32);
        ev.kind = get_u32le(payload + 12);
        ev.x = (int32_t)get_u32le(payload + 16);
        ev.y = (int32_t)get_u32le(payload + 20);
        ev.code = get_u32le(payload + 24);
        ev.flags = get_u32le(payload + 28);
        if (ev.x < -32768 || ev.x > 65535 ||
            ev.y < -32768 || ev.y > 65535)
            return STATUS_INVALID_PARAMETER;
        switch (ev.kind) {
        case SEAT_INPUT_MOUSE_MOVE:
        case SEAT_INPUT_MOUSE_LEAVE:
            if (ev.code != 0 || ev.flags != 0)
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_MOUSE_BUTTON:
            if (ev.code > 4 ||
                (ev.flags != SEAT_INPUT_FLAG_DOWN &&
                 ev.flags != SEAT_INPUT_FLAG_UP))
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_MOUSE_WHEEL: {
            int32_t delta = (int32_t)ev.code;
            if ((ev.flags != 0 &&
                 ev.flags != SEAT_INPUT_FLAG_HORIZONTAL) ||
                delta == 0 ||
                delta < -12000 || delta > 12000)
                return STATUS_INVALID_PARAMETER;
            break;
        }
        case SEAT_INPUT_KEY:
            if (ev.code < 1 || ev.code > 255 ||
                (ev.flags & ~(SEAT_INPUT_FLAG_DOWN |
                              SEAT_INPUT_FLAG_UP |
                              SEAT_INPUT_FLAG_EXTENDED |
                              SEAT_INPUT_FLAG_REPEAT)) != 0 ||
                ((ev.flags & SEAT_INPUT_FLAG_DOWN) != 0) ==
                ((ev.flags & SEAT_INPUT_FLAG_UP) != 0) ||
                ((ev.flags & SEAT_INPUT_FLAG_REPEAT) &&
                 !(ev.flags & SEAT_INPUT_FLAG_DOWN)))
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_KEY_RELEASE_ALL:
        case SEAT_INPUT_BUTTON_RELEASE_ALL:
            if (ev.x != 0 || ev.y != 0 || ev.code != 0 ||
                ev.flags != 0)
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_CHAR_TEXT:
            if (ev.x != 0 || ev.y != 0 || ev.flags != 0 ||
                ev.code < 0x20 || ev.code > 0x10ffff ||
                ev.code == 0x7f ||
                (ev.code >= 0xd800 && ev.code <= 0xdfff))
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_FOCUS_REQUEST:
        case SEAT_INPUT_CLOSE_REQUEST:
            /* Target required: hwnd 0 = no window to
             * foreground/close, refuse whole. */
            if (ev.hwnd == 0 || ev.x != 0 || ev.y != 0 ||
                ev.code != 0 || ev.flags != 0)
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_RESIZE_REQUEST:
            /* Target + size required: x=width y=height
             * 1..8192 (frame native max dim). */
            if (ev.hwnd == 0 || ev.x < 1 || ev.x > 8192 ||
                ev.y < 1 || ev.y > 8192 || ev.code != 0 ||
                ev.flags != 0)
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_INPUT_MAXIMIZE_REQUEST:
        case SEAT_INPUT_UNMAXIMIZE_REQUEST:
        case SEAT_INPUT_FULLSCREEN_REQUEST:
        case SEAT_INPUT_UNFULLSCREEN_REQUEST:
            /* Target required, shape pinned 0. */
            if (ev.hwnd == 0 || ev.x != 0 || ev.y != 0 ||
                ev.code != 0 || ev.flags != 0)
                return STATUS_INVALID_PARAMETER;
            break;
        default:
            return STATUS_INVALID_PARAMETER;
        }
        if (!input)
            return STATUS_NOT_IMPLEMENTED;
        if (out_cap < 4)
            return STATUS_BUFFER_TOO_SMALL;
        st = input(input_ctx, &ev, &injected);
        if (st != STATUS_OK)
            return st;
        /* Release-all honest count: 0 pressed = 0
         * injected success, up to 255 VKs / 5 buttons;
         * every other kind keeps 1..16 exact. */
        if (ev.kind == SEAT_INPUT_KEY_RELEASE_ALL
                ? injected > 255
            : ev.kind == SEAT_INPUT_BUTTON_RELEASE_ALL
                ? injected > 5
                : (injected == 0 || injected > 16))
            return STATUS_BUFFER_TOO_SMALL; /* no fake success */
        put_u32le(out, injected);
        *out_len = 4;
        return STATUS_OK;
    }
    case SVC_WINDOW_STATE: {
        /* Host mirrors/requests, guest DWM decides: validate
         * the whole fixed frame here so a bad request never
         * touches a real window. Response is the guest's
         * re-read state, sanity-checked before it goes out:
         * wrong hwnd / negative size / unknown flags from the
         * layer = fail closed, never a fake mirror. */
        struct seat_state_req req;
        struct seat_window_state ws;
        int32_t st;
        if (payload_len != SEAT_STATE_REQ_SIZE ||
            get_u32le(payload) != SEAT_STATE_VERSION)
            return STATUS_INVALID_PARAMETER;
        req.hwnd = (uint64_t)get_u32le(payload + 4) |
                   ((uint64_t)get_u32le(payload + 8) << 32);
        req.op = get_u32le(payload + 12);
        req.x = (int32_t)get_u32le(payload + 16);
        req.y = (int32_t)get_u32le(payload + 20);
        req.w = (int32_t)get_u32le(payload + 24);
        req.h = (int32_t)get_u32le(payload + 28);
        if (req.hwnd == 0 || get_u32le(payload + 32) != 0)
            return STATUS_INVALID_PARAMETER;
        switch (req.op) {
        case SEAT_STATE_MOVE_RESIZE:
            if (req.x < -32768 || req.x > 65535 ||
                req.y < -32768 || req.y > 65535 ||
                req.w < 1 || req.w > 65535 ||
                req.h < 1 || req.h > 65535)
                return STATUS_INVALID_PARAMETER;
            break;
        case SEAT_STATE_QUERY:
        case SEAT_STATE_MINIMIZE:
        case SEAT_STATE_MAXIMIZE:
        case SEAT_STATE_RESTORE:
        case SEAT_STATE_CLOSE:
            if (req.x != 0 || req.y != 0 || req.w != 0 || req.h != 0)
                return STATUS_INVALID_PARAMETER;
            break;
        default:
            return STATUS_INVALID_PARAMETER;
        }
        if (!state)
            return STATUS_NOT_IMPLEMENTED;
        if (out_cap < SEAT_STATE_RESP_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        memset(&ws, 0, sizeof(ws));
        st = state(state_ctx, &req, &ws);
        if (st != STATUS_OK)
            return st;
        if (ws.hwnd != req.hwnd || ws.w < 0 || ws.h < 0 ||
            (ws.flags & ~SEAT_STATE_FLAGS_KNOWN) != 0 ||
            ((ws.flags & SEAT_STATE_FLAG_CLOSING) != 0) !=
                (req.op == SEAT_STATE_CLOSE))
            return STATUS_BUFFER_TOO_SMALL; /* no fake mirror */
        put_u32le(out, (uint32_t)ws.hwnd);
        put_u32le(out + 4, (uint32_t)(ws.hwnd >> 32));
        put_u32le(out + 8, ws.flags);
        put_u32le(out + 12, (uint32_t)ws.x);
        put_u32le(out + 16, (uint32_t)ws.y);
        put_u32le(out + 20, (uint32_t)ws.w);
        put_u32le(out + 24, (uint32_t)ws.h);
        put_u32le(out + 28, ws.pid);
        *out_len = SEAT_STATE_RESP_SIZE;
        return STATUS_OK;
    }
    case SVC_GPU_QUERY_ADAPTER: {
        /* Adapter identity, guest view: Linux host owns the
         * GTX 1060 (3GB, device 0x1C02), avgpu shape driver.
         * Same 168-byte struct as lx-direct gpu_dispatch so host
         * pieces parse one shape. Identity only for now; DX
         * packet split across the seat comes later. */
        static const uint32_t fields[10] = {
            0x10DEu, /* vendor NVIDIA */
            0x1C02u, /* device GTX 1060 3GB */
            0,       /* subsys */
            0,       /* revision */
            0x4E544C59u, /* luid_lo, container-proven identity */
            0,       /* luid_hi */
            3, 1,    /* wddm 3.1 */
            3072,    /* vram_mb */
            SEAT_GPU_FLAG_HOST_PCI_IDENTITY,
        };
        static const char name[] = "NVIDIA GeForce GTX 1060";
        static const char driver[] = "avgpu_umd.dll";
        size_t i;
        if (payload_len != 4 || get_u32le(payload) != SEAT_GPU_VERSION)
            return STATUS_INVALID_PARAMETER;
        if (out_cap < SEAT_ADAPTER_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        memset(out, 0, SEAT_ADAPTER_SIZE);
        for (i = 0; i < 10; i++)
            put_u32le(out + i * 4, fields[i]);
        memcpy(out + 40, name, sizeof(name) - 1);
        memcpy(out + 104, driver, sizeof(driver) - 1);
        *out_len = SEAT_ADAPTER_SIZE;
        return STATUS_OK;
    }
    case SVC_GPU_ADAPTER_CAPS: {
        /* Service 76: host avgpu identity + caps. Identity
         * matches service 30 (GTX 1060 3GB); caps all unknown
         * (known mask 0, values 0, requested bits echoed in
         * unknown mask) until a host probe/Vulkan query is
         * wired into the seat. Never invent a feature level. */
        static const char name[] = "NVIDIA GeForce GTX 1060";
        static const char driver[] = "avgpu_umd.dll";
        uint32_t mask;
        uint32_t fields[18];
        size_t i;
        if (payload_len != SEAT_GPU_CAPS_REQ_SIZE ||
            get_u32le(payload) != SEAT_GPU_CAPS_VERSION)
            return STATUS_INVALID_PARAMETER;
        mask = get_u32le(payload + 4);
        if (mask == 0 || (mask & ~SEAT_GPU_CAPS_ALL) != 0)
            return STATUS_INVALID_PARAMETER;
        if (out_cap < SEAT_GPU_CAPS_RESP_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        memset(fields, 0, sizeof(fields));
        fields[0] = SEAT_GPU_CAPS_VERSION;
        fields[1] = SEAT_GPU_CAPS_RESP_SIZE;
        fields[2] = 0x10DEu; /* vendor NVIDIA */
        fields[3] = 0x1C02u; /* device GTX 1060 3GB */
        fields[6] = 3072;    /* vram_mb */
        fields[7] = 3;       /* wddm_major */
        fields[8] = 1;       /* wddm_minor */
        fields[9] = SEAT_GPU_FLAG_HOST_PCI_IDENTITY |
                    SEAT_GPU_FLAG_HOST_ANSWERED;
        fields[10] = 0;      /* caps_known_mask: none yet */
        fields[11] = mask;   /* caps_unknown_mask */
        /* fields[12..17]: caps values + reserved, all zero */
        memset(out, 0, SEAT_GPU_CAPS_RESP_SIZE);
        for (i = 0; i < 18; i++)
            put_u32le(out + i * 4, fields[i]);
        memcpy(out + 72, name, sizeof(name) - 1);
        memcpy(out + 136, driver, sizeof(driver) - 1);
        *out_len = SEAT_GPU_CAPS_RESP_SIZE;
        return STATUS_OK;
    }
    case SVC_GPU_SUBMIT: {
        /* Service 77: validate every command packet first
         * (fail closed, nothing executes on a bad packet),
         * then dummy-execute on a Winlator-style software
         * GPU: static 64x64 BGRA framebuffer + state, CLEAR
         * fills, DRAW raster-stubs a capped pixel pattern,
         * DISPATCH counts workgroups, BARRIER counts stage
         * transitions. Answer says dummy: executed=count +
         * EXECUTED + DUMMY_EXECUTED, never a claim of real
         * GTX/Vulkan execution. Checksum echoes the exact
         * packet stream. */
        uint32_t queue_id, submit_id, count, packets_len, i;
        uint32_t checksum = 2166136261u;
        size_t off;
        if (payload_len < SEAT_GPU_SUBMIT_HDR_SIZE + 8 ||
            get_u32le(payload) != SEAT_GPU_SUBMIT_VERSION)
            return STATUS_INVALID_PARAMETER;
        queue_id = get_u32le(payload + 4);
        submit_id = get_u32le(payload + 8);
        count = get_u32le(payload + 12);
        packets_len = get_u32le(payload + 16);
        if (queue_id == 0 || submit_id == 0 || count == 0 ||
            count > SEAT_GPU_SUBMIT_MAX_PACKETS ||
            get_u32le(payload + 20) != 0 ||
            (size_t)packets_len != payload_len - SEAT_GPU_SUBMIT_HDR_SIZE)
            return STATUS_INVALID_PARAMETER;
        off = SEAT_GPU_SUBMIT_HDR_SIZE;
        for (i = 0; i < count; i++) {
            uint32_t opcode, plen;
            const uint8_t *w;
            int ok = 0;
            if (off + 8 > payload_len)
                return STATUS_INVALID_PARAMETER;
            opcode = get_u32le(payload + off);
            plen = get_u32le(payload + off + 4);
            if (plen % 4 != 0 ||
                plen > SEAT_GPU_SUBMIT_MAX_PACKET_PAYLOAD ||
                off + 8 + (size_t)plen > payload_len)
                return STATUS_INVALID_PARAMETER;
            w = payload + off + 8;
            switch (opcode) {
            case SEAT_GPU_OP_NOP:
                ok = plen == 0;
                break;
            case SEAT_GPU_OP_CLEAR:
                ok = plen == 16 && get_u32le(w + 4) <= 1000 &&
                     get_u32le(w + 8) <= 255 && get_u32le(w + 12) == 0;
                break;
            case SEAT_GPU_OP_DRAW:
                ok = plen == 24 &&
                     get_u32le(w) >= 1 && get_u32le(w) <= 16000000u &&
                     get_u32le(w + 4) >= 1 && get_u32le(w + 4) <= 65535 &&
                     get_u32le(w + 16) >= 1 && get_u32le(w + 16) <= 5 &&
                     get_u32le(w + 20) == 0;
                break;
            case SEAT_GPU_OP_DISPATCH:
                ok = plen == 12 &&
                     get_u32le(w) >= 1 && get_u32le(w) <= 65535 &&
                     get_u32le(w + 4) >= 1 && get_u32le(w + 4) <= 65535 &&
                     get_u32le(w + 8) >= 1 && get_u32le(w + 8) <= 65535 &&
                     (uint64_t)get_u32le(w) * get_u32le(w + 4) *
                         get_u32le(w + 8) <= 16000000u;
                break;
            case SEAT_GPU_OP_BARRIER:
                ok = plen == 8 && get_u32le(w) != 0 &&
                     get_u32le(w + 4) != 0 &&
                     (get_u32le(w) & ~0x3Fu) == 0 &&
                     (get_u32le(w + 4) & ~0x3Fu) == 0;
                break;
            default:
                ok = 0;
                break;
            }
            if (!ok)
                return STATUS_INVALID_PARAMETER;
            off += 8 + (size_t)plen;
        }
        if (off != payload_len)
            return STATUS_INVALID_PARAMETER;
        /* Second pass: dummy-execute, validation already passed. */
        off = SEAT_GPU_SUBMIT_HDR_SIZE;
        for (i = 0; i < count; i++) {
            uint32_t opcode = get_u32le(payload + off);
            uint32_t plen = get_u32le(payload + off + 4);
            const uint8_t *w = payload + off + 8;
            uint32_t k;
            switch (opcode) {
            case SEAT_GPU_OP_CLEAR:
                for (k = 0; k < 64u * 64u; k++)
                    dummy_fb[k] = get_u32le(w);
                dummy_depth_milli = get_u32le(w + 4);
                dummy_stencil = get_u32le(w + 8);
                dummy_pixels += 64u * 64u;
                break;
            case SEAT_GPU_OP_DRAW: {
                uint64_t n = (uint64_t)get_u32le(w) * get_u32le(w + 4);
                if (n > 64u * 64u)
                    n = 64u * 64u;
                for (k = 0; k < n; k++)
                    dummy_fb[(get_u32le(w + 8) + k) % (64u * 64u)] =
                        0xFF000000u | ((k & 0xFFu) << 8) |
                        (get_u32le(w + 16) & 0xFFu);
                dummy_draws++;
                dummy_pixels += n;
                break;
            }
            case SEAT_GPU_OP_DISPATCH:
                dummy_dispatches++;
                dummy_workgroups += (uint64_t)get_u32le(w) *
                    get_u32le(w + 4) * get_u32le(w + 8);
                break;
            case SEAT_GPU_OP_BARRIER:
                dummy_barriers++;
                break;
            default: /* NOP */
                break;
            }
            off += 8 + (size_t)plen;
        }
        (void)dummy_fb; (void)dummy_depth_milli; (void)dummy_stencil;
        (void)dummy_pixels; (void)dummy_workgroups;
        (void)dummy_draws; (void)dummy_dispatches;
        (void)dummy_barriers;
        if (out_cap < SEAT_GPU_SUBMIT_RESP_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        for (off = SEAT_GPU_SUBMIT_HDR_SIZE; off < payload_len; off++) {
            checksum ^= payload[off];
            checksum *= 16777619u;
        }
        memset(out, 0, SEAT_GPU_SUBMIT_RESP_SIZE);
        put_u32le(out, SEAT_GPU_SUBMIT_VERSION);
        put_u32le(out + 4, SEAT_GPU_SUBMIT_RESP_SIZE);
        put_u32le(out + 8, submit_id);
        put_u32le(out + 12, queue_id);
        put_u32le(out + 16, count); /* validated_packets */
        put_u32le(out + 20, count); /* executed_packets: dummy */
        put_u32le(out + 24, SEAT_GPU_SUBMIT_VALIDATED |
                                SEAT_GPU_SUBMIT_EXECUTED |
                                SEAT_GPU_SUBMIT_DUMMY_EXECUTED);
        put_u32le(out + 28, packets_len);
        put_u32le(out + 32, checksum);
        *out_len = SEAT_GPU_SUBMIT_RESP_SIZE;
        return STATUS_OK;
    }
    case SVC_GPU_PRESENT: {
        /* Service 78: validate the present request first
         * (fail closed, nothing recorded on a bad request),
         * then record the frame in the dummy framebuffer
         * state shared with service 77. Answer says dummy:
         * PRESENTED + DUMMY_PRESENTED + running count, never
         * a claim of a real Wayland/Vulkan present. */
        uint32_t frame_id, width, height, format, checksum;
        if (payload_len != SEAT_GPU_PRESENT_REQ_SIZE ||
            get_u32le(payload) != SEAT_GPU_PRESENT_VERSION)
            return STATUS_INVALID_PARAMETER;
        frame_id = get_u32le(payload + 4);
        width = get_u32le(payload + 8);
        height = get_u32le(payload + 12);
        format = get_u32le(payload + 16);
        checksum = get_u32le(payload + 20);
        if (frame_id == 0 || checksum == 0 ||
            width == 0 || width > SEAT_GPU_PRESENT_MAX_DIM ||
            height == 0 || height > SEAT_GPU_PRESENT_MAX_DIM ||
            (uint64_t)width * height >
                SEAT_GPU_PRESENT_MAX_PIXELS ||
            format != SEAT_GPU_PRESENT_FORMAT_BGRA8 ||
            get_u32le(payload + 24) != 0 ||
            get_u32le(payload + 28) != 0)
            return STATUS_INVALID_PARAMETER;
        if (out_cap < SEAT_GPU_PRESENT_RESP_SIZE)
            return STATUS_BUFFER_TOO_SMALL;
        dummy_presented_count++;
        dummy_last_frame_id = frame_id;
        dummy_last_width = width;
        dummy_last_height = height;
        dummy_last_checksum = checksum;
        (void)dummy_last_frame_id; (void)dummy_last_width;
        (void)dummy_last_height; (void)dummy_last_checksum;
        memset(out, 0, SEAT_GPU_PRESENT_RESP_SIZE);
        put_u32le(out, SEAT_GPU_PRESENT_VERSION);
        put_u32le(out + 4, SEAT_GPU_PRESENT_RESP_SIZE);
        put_u32le(out + 8, frame_id);
        put_u32le(out + 12, width);
        put_u32le(out + 16, height);
        put_u32le(out + 20, SEAT_GPU_PRESENT_VALIDATED |
                                SEAT_GPU_PRESENT_PRESENTED |
                                SEAT_GPU_PRESENT_DUMMY_PRESENTED);
        put_u32le(out + 24, dummy_presented_count);
        put_u32le(out + 28, checksum);
        put_u32le(out + 32, format);
        /* out + 36: reserved, zero */
        *out_len = SEAT_GPU_PRESENT_RESP_SIZE;
        return STATUS_OK;
    }
    case SVC_DXG_FENCE: {
        static uint32_t fence_ids[64]; static uint64_t fence_vals[64];
        uint32_t op,id; uint64_t value,completed; int slot=-1,i;
        if(payload_len!=SEAT_DXG_FENCE_REQ_SIZE||get_u32le(payload)!=1)return STATUS_INVALID_PARAMETER;
        op=get_u32le(payload+4);id=get_u32le(payload+8);
        value=(uint64_t)get_u32le(payload+12)|((uint64_t)get_u32le(payload+16)<<32);
        if(id==0||(op!=1&&op!=2)||get_u32le(payload+20)||get_u32le(payload+24)||get_u32le(payload+28))return STATUS_INVALID_PARAMETER;
        for(i=0;i<64;i++){if(fence_ids[i]==id){slot=i;break;}if(fence_ids[i]==0&&slot<0)slot=i;}
        if(slot<0)return STATUS_BUFFER_TOO_SMALL;
        if(fence_ids[slot]!=id){fence_ids[slot]=id;fence_vals[slot]=0;}
        if(op==1&&value<fence_vals[slot])return STATUS_INVALID_PARAMETER;
        if(op==1)fence_vals[slot]=value;
        completed=fence_vals[slot];
        if(out_cap<SEAT_DXG_FENCE_RESP_SIZE)return STATUS_BUFFER_TOO_SMALL;
        memset(out,0,40);put_u32le(out,1);put_u32le(out+4,40);
        put_u32le(out+8,id);put_u32le(out+12,op);
        put_u32le(out+16,SEAT_DXG_FENCE_VALIDATED|SEAT_DXG_FENCE_NTSYNC_SHAPE|(completed>=value?SEAT_DXG_FENCE_SIGNALED:0));
        put_u32le(out+20,(uint32_t)completed);put_u32le(out+24,(uint32_t)(completed>>32));
        put_u32le(out+28,id);*out_len=40;return STATUS_OK;
    }
    case SVC_FILE_LIST:
    case SVC_FILE_STAT: {
        struct seat_file_op op;
        int32_t st;
        memset(&op, 0, sizeof(op));
        op.kind = service == SVC_FILE_LIST ? SEAT_FILE_LIST
                                           : SEAT_FILE_STAT;
        st = parse_file_path(payload, payload_len, op.path);
        if (st != STATUS_OK)
            return st;
        if (!file)
            return STATUS_NOT_IMPLEMENTED;
        st = file(file_ctx, &op, out, out_cap, out_len);
        if (st != STATUS_OK)
            *out_len = 0;
        return st;
    }
    case SVC_FILE_READ:
    case SVC_FILE_WRITE: {
        /* offset u64, length|flags u32, path_len u32, path,
         * [write data]. Chunk cap keeps one frame = one chunk;
         * host loops for bigger files. Validate all first. */
        struct seat_file_op op;
        uint32_t path_len, word;
        int32_t st;
        if (payload_len < 16)
            return STATUS_INVALID_PARAMETER;
        memset(&op, 0, sizeof(op));
        op.offset = (uint64_t)get_u32le(payload) |
                    ((uint64_t)get_u32le(payload + 4) << 32);
        word = get_u32le(payload + 8);
        path_len = get_u32le(payload + 12);
        if (path_len == 0 || (size_t)path_len > payload_len - 16)
            return STATUS_INVALID_PARAMETER;
        st = parse_file_path(payload + 16, path_len, op.path);
        if (st != STATUS_OK)
            return st;
        if (service == SVC_FILE_READ) {
            op.kind = SEAT_FILE_READ;
            op.length = word;
            if (word == 0 || word > SEAT_FILE_CHUNK ||
                payload_len != 16 + (size_t)path_len)
                return STATUS_INVALID_PARAMETER;
        } else {
            op.kind = SEAT_FILE_WRITE;
            op.flags = word;
            op.data = payload + 16 + path_len;
            op.data_len = payload_len - 16 - path_len;
            if ((word & ~SEAT_FILE_FLAG_CREATE) != 0 ||
                op.data_len > SEAT_FILE_CHUNK)
                return STATUS_INVALID_PARAMETER;
        }
        if (!file)
            return STATUS_NOT_IMPLEMENTED;
        st = file(file_ctx, &op, out, out_cap, out_len);
        if (st != STATUS_OK)
            *out_len = 0;
        return st;
    }
    case SVC_FENCE_ESTABLISH: {
        /* Service 81: validate the fence-root plan exactly as
         * the stub NK arm, record it, answer mount FAILED /
         * established=false (no NK mount wired here yet).
         * Malformed = INVALID_PARAMETER, no state touched;
         * duplicate/second establish refused from recorded
         * state. No step completes, so nothing to unwind. */
        static char hive[1024], key[1024], ipc[1024], scratch[1024];
        const uint8_t *text;
        size_t tlen;
        int dup;
        if (payload_len < 5 || payload_len > SEAT_FENCE_ESTABLISH_MAX ||
            get_u32le(payload) != SEAT_FENCE_ESTABLISH_VERSION)
            return STATUS_INVALID_PARAMETER;
        text = payload + 4; tlen = payload_len - 4;
        if (!valid_utf8(text, tlen) ||
            plan_get(text, tlen, "hive-file ", hive, sizeof(hive)) != 1 ||
            plan_get(text, tlen, "key-root ", key, sizeof(key)) != 1 ||
            plan_get(text, tlen, "ipc-root ", ipc, sizeof(ipc)) != 1)
            return STATUS_INVALID_PARAMETER;
        if (!bytes_has_prefix((const uint8_t *)key, strlen(key),
                              "\\REGISTRY\\USER\\RustyTree_") ||
            !bytes_has_prefix((const uint8_t *)ipc, strlen(ipc),
                              "\\RustyTree\\") ||
            bytes_contains((const uint8_t *)hive, strlen(hive), ".."))
            return STATUS_INVALID_PARAMETER;
        if (!plan_has_line_prefix(text, tlen, "object-dir ") ||
            !plan_has_line_prefix(text, tlen, "symlink ") ||
            plan_get(text, tlen, "process-tag ", scratch,
                     sizeof(scratch)) != 1 ||
            plan_get(text, tlen, "token ", scratch,
                     sizeof(scratch)) != 1)
            return STATUS_INVALID_PARAMETER;
        /* One fence per answerer lifetime: any second
         * establish is a duplicate/second root, same plan
         * or not. */
        dup = fence_recorded;
        if (!fence_recorded) {
            strcpy(fence_recorded_key, key);
            strcpy(fence_recorded_ipc, ipc);
            fence_recorded = 1;
        }
        if (dup)
            return arm_reply(out, out_cap, out_len, 0, 1, 0,
                "arm step mount ZwLoadKey nk=implemented FAILED\n"
                "arm refusal duplicate/second fence establish refused: "
                "one root/session/shell/profile, fence arm already "
                "recorded by this guest answerer (fail closed)\n"
                "arm established=false (membrane stub NK; actual NK "
                "guest mount unproven)\n");
        return arm_reply(out, out_cap, out_len, 0, 1, 0,
            "arm step mount ZwLoadKey nk=implemented FAILED\n"
            "arm refusal guest answerer recorded the fence arm; NK "
            "hive mount/object dirs/symlinks/tag/token not wired in "
            "guest answerer yet, launch must not proceed\n"
            "arm established=false (membrane stub NK; actual NK "
            "guest mount unproven)\n");
    }
    case SVC_LOGON_ARM: {
        /* Service 82: decode exactly as nk-logon (8 keys,
         * plaintext refused un-echoed), semantic refusals as
         * validate FAILED / established=false, valid arm
         * recorded then fragment FAILED (no hive merge/LSA/
         * autologon wired here yet). Second arm hits the
         * recorded-session single-session guard. */
        static const char *keys[10] = { "user", "domain", "secret-ref",
            "count", "force", "target-session", "existing-sessions",
            "target", "sid", "profile" };
        const uint8_t *val[10];
        size_t vlen[10], off = 0, tlen;
        const uint8_t *text;
        int seen = 0;
        uint32_t count = 0, target_session = 0;
        int count_omit = 0, existing_any = 0;
        const char *refusal = NULL;
        if (payload_len < 5 || payload_len > SEAT_LOGON_ARM_MAX ||
            get_u32le(payload) != SEAT_LOGON_ARM_VERSION)
            return STATUS_INVALID_PARAMETER;
        text = payload + 4; tlen = payload_len - 4;
        if (!valid_utf8(text, tlen))
            return STATUS_INVALID_PARAMETER;
        while (off < tlen) {
            size_t ll, next = next_line(text, tlen, off, &ll), eq, ki;
            const uint8_t *line = text + off;
            for (eq = 0; eq < ll && line[eq] != '='; eq++) ;
            if (eq >= ll)
                return STATUS_INVALID_PARAMETER;
            /* Plaintext on the wire: refused, value never
             * stored or echoed (empty reply). */
            if (bytes_ci_eq(line, eq, "password") ||
                bytes_ci_eq(line, eq, "defaultpassword"))
                return STATUS_INVALID_PARAMETER;
            for (ki = 0; ki < 10; ki++)
                if (bytes_eq(line, eq, keys[ki])) break;
            if (ki == 10 || (seen & (1 << ki)))
                return STATUS_INVALID_PARAMETER;
            seen |= 1 << ki;
            val[ki] = line + eq + 1;
            vlen[ki] = ll - eq - 1;
            if (next == off) break;
            off = next;
        }
        /* 8 required keys; sid+profile optional as a pair. */
        if ((seen & 0xff) != 0xff ||
            ((seen & 0x100) != 0) != ((seen & 0x200) != 0))
            return STATUS_INVALID_PARAMETER;
        if (bytes_eq(val[3], vlen[3], "omit"))
            count_omit = 1;
        else if (!parse_u32_wire(val[3], vlen[3], &count))
            return STATUS_INVALID_PARAMETER;
        if (!bytes_eq(val[4], vlen[4], "0") &&
            !bytes_eq(val[4], vlen[4], "1"))
            return STATUS_INVALID_PARAMETER;
        if (!parse_u32_wire(val[5], vlen[5], &target_session))
            return STATUS_INVALID_PARAMETER;
        if (vlen[6] > 0) {
            size_t a = 0;
            existing_any = 1;
            for (;;) {
                size_t b = a;
                uint32_t n;
                while (b < vlen[6] && val[6][b] != ',') b++;
                if (!parse_u32_wire(val[6] + a, b - a, &n))
                    return STATUS_INVALID_PARAMETER;
                if (b >= vlen[6]) break;
                a = b + 1;
            }
        }
        if (!bytes_eq(val[7], vlen[7], "software-hive") &&
            !bytes_eq(val[7], vlen[7], "nk-overlay"))
            return STATUS_INVALID_PARAMETER;
        /* Semantic validation, plan() order. Values are not
         * echoed into the refusal (session/count are numeric
         * facts in the stub text; here the reason suffices). */
        if (bytes_eq(val[7], vlen[7], "nk-overlay"))
            refusal = "target nk-overlay refused: NK boot overlay is "
                      "SYSTEM-hive only and cannot carry Winlogon "
                      "values (fail closed)";
        else if (vlen[0] == 0)
            refusal = "no user: DefaultUserName is required "
                      "(fail closed)";
        else if (bytes_bad_name(val[0], vlen[0]))
            refusal = "bad user name (fail closed)";
        else if (vlen[1] == 0)
            refusal = "no domain: DefaultDomainName is required "
                      "(fail closed)";
        else if (bytes_bad_name(val[1], vlen[1]))
            refusal = "bad domain (fail closed)";
        else if (vlen[2] == 0)
            refusal = "no secret source: pass secret-ref "
                      "lsa:DefaultPassword; without it Windows flips "
                      "AutoAdminLogon to 0 (fail closed)";
        else if (!bytes_eq(val[2], vlen[2], "lsa:DefaultPassword"))
            refusal = "bad secret reference: the only accepted "
                      "reference is lsa:DefaultPassword (fail closed)";
        else if ((seen & 0x100) &&
                 (!bytes_valid_sid(val[8], vlen[8]) ||
                  !bytes_valid_profile(val[9], vlen[9])))
            refusal = "bad identity binding: sid/profile shape "
                      "refused (fail closed)";
        else if (!count_omit && count == 0)
            refusal = "AutoLogonCount 0 refused: 0 is the exhausted "
                      "state; omit the count for unlimited autologon";
        else if (target_session == 0)
            refusal = "bad target session 0: interactive logon is "
                      "session >= 1, no session-0 fallback "
                      "(fail closed)";
        else if (existing_any || logon_recorded)
            refusal = "interactive session already exists/recorded; "
                      "refusing duplicate/second autologon session: "
                      "one root/session/shell/profile (fail closed)";
        if (refusal) {
            static char buf[1024];
            size_t a = 0;
            const char *parts[3];
            int i;
            parts[0] = "logon-arm step validate FAILED\n"
                       "logon-arm refusal ";
            parts[1] = refusal;
            parts[2] = "\nlogon-arm established=false (membrane stub "
                       "NK; autologon not applied in NK guest, LSA "
                       "secret not stored)\n";
            for (i = 0; i < 3; i++) {
                size_t n = strlen(parts[i]);
                if (a + n >= sizeof(buf))
                    return STATUS_BUFFER_TOO_SMALL;
                memcpy(buf + a, parts[i], n);
                a += n;
            }
            buf[a] = '\0';
            return arm_reply(out, out_cap, out_len, 0, 1, 0, buf);
        }
        logon_recorded = 1;
        logon_recorded_session = target_session;
        /* Record user + ForceAutoLogon too: svc83/84 bind to
         * this exact session+user and warn on force-auto,
         * same as nk-logon StubNkLogonArm state. User length
         * is bounded by the 4096 payload cap. */
        memcpy(logon_recorded_user, val[0], vlen[0]);
        logon_recorded_user[vlen[0]] = '\0';
        if (seen & 0x100) {
            memcpy(logon_recorded_sid, val[8], vlen[8]);
            logon_recorded_sid[vlen[8]] = '\0';
            memcpy(logon_recorded_profile, val[9], vlen[9]);
            logon_recorded_profile[vlen[9]] = '\0';
        } else {
            logon_recorded_sid[0] = '\0';
            logon_recorded_profile[0] = '\0';
        }
        logon_recorded_force_auto = bytes_eq(val[4], vlen[4], "1");
        return arm_reply(out, out_cap, out_len, 1, 2, 0,
            "logon-arm step validate ok\n"
            "logon-arm step fragment FAILED\n"
            "logon-arm refusal guest answerer recorded the logon arm; "
            "SOFTWARE hive merge/LSA secret/autologon not wired in "
            "guest answerer yet, launch must not proceed\n"
            "logon-arm established=false (membrane stub NK; "
            "autologon not applied in NK guest, LSA secret not "
            "stored)\n");
    }
    case SVC_LOGOFF:
    case SVC_SHUTDOWN: {
        /* Services 83/84: decode exactly as nk-logon
         * decode_logoff_request/decode_shutdown_request
         * (3 keys session/user/force, plaintext refused
         * un-echoed), semantic refusals in Rust logoff()/
         * shutdown() order as validate FAILED /
         * established=false, accepted disarms the recorded
         * svc82 session (re-arm works; second lifecycle
         * call refuses no-session-armed, so logoff/shutdown
         * are exclusive both orders). Render text mirrors
         * LogoffResult/ShutdownResult::render byte for byte
         * for the same inputs. Membrane: acceptance ends
         * no NK guest session and powers nothing off. */
        static const char *keys[3] = { "session", "user", "force" };
        static char buf[49152];
        const int is_shutdown = service == SVC_SHUTDOWN;
        const char *verb = is_shutdown ? "shutdown" : "logoff";
        const uint8_t *val[3];
        size_t vlen[3], off = 0, tlen, blen = 0;
        const uint8_t *text;
        int seen = 0, force = 0, ok = 1;
        uint32_t session = 0;
        if (payload_len < 5 || payload_len > SEAT_LOGOFF_MAX ||
            get_u32le(payload) != SEAT_LOGOFF_VERSION)
            return STATUS_INVALID_PARAMETER;
        text = payload + 4; tlen = payload_len - 4;
        if (!valid_utf8(text, tlen))
            return STATUS_INVALID_PARAMETER;
        while (off < tlen) {
            size_t ll, next = next_line(text, tlen, off, &ll), eq, ki;
            const uint8_t *line = text + off;
            for (eq = 0; eq < ll && line[eq] != '='; eq++) ;
            if (eq >= ll)
                return STATUS_INVALID_PARAMETER;
            /* Plaintext on the wire: refused, value never
             * stored or echoed (empty reply). */
            if (bytes_ci_eq(line, eq, "password") ||
                bytes_ci_eq(line, eq, "defaultpassword"))
                return STATUS_INVALID_PARAMETER;
            for (ki = 0; ki < 3; ki++)
                if (bytes_eq(line, eq, keys[ki])) break;
            if (ki == 3 || (seen & (1 << ki)))
                return STATUS_INVALID_PARAMETER;
            seen |= 1 << ki;
            val[ki] = line + eq + 1;
            vlen[ki] = ll - eq - 1;
            if (next == off) break;
            off = next;
        }
        if (seen != 0x7)
            return STATUS_INVALID_PARAMETER;
        if (!parse_u32_wire(val[0], vlen[0], &session))
            return STATUS_INVALID_PARAMETER;
        if (bytes_eq(val[2], vlen[2], "0"))
            force = 0;
        else if (bytes_eq(val[2], vlen[2], "1"))
            force = 1;
        else
            return STATUS_INVALID_PARAMETER;
        /* Semantic validation, Rust order. Every refusal
         * changes nothing. */
        buf[0] = '\0';
        if (session == 0 || vlen[1] == 0 ||
            bytes_bad_name(val[1], vlen[1]) || !logon_recorded ||
            logon_recorded_session != session ||
            !bytes_eq(val[1], vlen[1], logon_recorded_user)) {
            ok = text_append_str(buf, sizeof(buf), &blen, verb) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " step validate FAILED\n") &&
                 text_append_str(buf, sizeof(buf), &blen, verb) &&
                 text_append_str(buf, sizeof(buf), &blen,
                                 " refusal ");
            if (ok && session == 0)
                ok = text_append_str(buf, sizeof(buf), &blen,
                    "bad target session 0: interactive logon is "
                    "session >= 1; session 0 is services-only and "
                    "there is no session-0 fallback (fail closed)");
            else if (ok && vlen[1] == 0)
                ok = text_append_str(buf, sizeof(buf), &blen,
                    "no user: DefaultUserName is required "
                    "(fail closed)");
            else if (ok && bytes_bad_name(val[1], vlen[1]))
                ok = text_append_str(buf, sizeof(buf), &blen,
                                     "bad user name ") &&
                     text_append_debug_user(buf, sizeof(buf), &blen,
                                            val[1], vlen[1]) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " (fail closed)");
            else if (ok && !logon_recorded)
                ok = text_append_str(buf, sizeof(buf), &blen,
                        "no interactive session is armed; refusing ") &&
                     text_append_str(buf, sizeof(buf), &blen, verb) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " of session ") &&
                     text_append_u32(buf, sizeof(buf), &blen,
                                     session) &&
                     text_append_str(buf, sizeof(buf), &blen,
                        ": there is no session to end and no "
                        "session-0 fallback (fail closed)");
            else if (ok && logon_recorded_session != session)
                ok = text_append_str(buf, sizeof(buf), &blen,
                        "armed interactive session is ") &&
                     text_append_u32(buf, sizeof(buf), &blen,
                                     logon_recorded_session) &&
                     text_append_str(buf, sizeof(buf), &blen, ", ") &&
                     text_append_str(buf, sizeof(buf), &blen, verb) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " names session ") &&
                     text_append_u32(buf, sizeof(buf), &blen,
                                     session) &&
                     text_append_str(buf, sizeof(buf), &blen,
                        "; refusing: one root/session/shell/profile, ") &&
                     text_append_str(buf, sizeof(buf), &blen, verb) &&
                     text_append_str(buf, sizeof(buf), &blen,
                        " ends the armed session or none "
                        "(fail closed)");
            else if (ok)
                ok = text_append_str(buf, sizeof(buf), &blen,
                                     "session ") &&
                     text_append_u32(buf, sizeof(buf), &blen,
                                     session) &&
                     text_append_str(buf, sizeof(buf), &blen,
                        " belongs to a different user; refusing ") &&
                     text_append_str(buf, sizeof(buf), &blen, verb) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " for ") &&
                     text_append_debug_user(buf, sizeof(buf), &blen,
                                            val[1], vlen[1]) &&
                     text_append_str(buf, sizeof(buf), &blen,
                                     " (fail closed)");
            ok = ok &&
                 text_append_str(buf, sizeof(buf), &blen, "\n") &&
                 text_append_str(buf, sizeof(buf), &blen, verb) &&
                 text_append_str(buf, sizeof(buf), &blen,
                     is_shutdown ?
                     " established=false (membrane stub NK; no NK "
                     "guest session was shut down and nothing was "
                     "powered off)\n" :
                     " established=false (membrane stub NK; no NK "
                     "guest session was logged off)\n");
            if (!ok)
                return STATUS_BUFFER_TOO_SMALL;
            return session_end_reply(out, out_cap, out_len, 0, 0, 1,
                                     buf);
        }
        /* Accepted: build the full render text first, then
         * disarm, so a too-small reply buffer changes
         * nothing. Winlogon values/LSA-secret reference
         * persist across logoff/shutdown in the Rust stub;
         * this answerer records none of them. */
        ok = text_append_str(buf, sizeof(buf), &blen, verb) &&
             text_append_str(buf, sizeof(buf), &blen,
                             " step validate ok\n") &&
             text_append_str(buf, sizeof(buf), &blen, verb) &&
             text_append_str(buf, sizeof(buf), &blen,
                 is_shutdown ? " step shutdown-session ok\n"
                             : " step logoff-session ok\n") &&
             text_append_str(buf, sizeof(buf), &blen, verb) &&
             text_append_str(buf, sizeof(buf), &blen,
                             " step disarm-session ok\n") &&
             text_append_str(buf, sizeof(buf), &blen, verb) &&
             text_append_str(buf, sizeof(buf), &blen, " session=") &&
             text_append_u32(buf, sizeof(buf), &blen, session) &&
             text_append_str(buf, sizeof(buf), &blen, " user=") &&
             text_append(buf, sizeof(buf), &blen,
                         (const char *)val[1], vlen[1]) &&
             text_append_str(buf, sizeof(buf), &blen, " force=") &&
             text_append_u32(buf, sizeof(buf), &blen,
                             (uint32_t)force) &&
             text_append_str(buf, sizeof(buf), &blen,
                 is_shutdown ? " shut_down=true\n"
                             : " logged_off=true\n");
        if (ok && logon_recorded_force_auto)
            ok = text_append_str(buf, sizeof(buf), &blen,
                is_shutdown ?
                "WARNING ForceAutoLogon=1 was armed: autologon "
                "values persist across shutdown; next boot "
                "autologons, Shift-key bypass remains the escape "
                "hatch\n" :
                "WARNING ForceAutoLogon=1 was armed: this logoff "
                "immediately re-logons; Shift-key bypass remains "
                "the escape hatch\n");
        ok = ok &&
             text_append_str(buf, sizeof(buf), &blen, verb) &&
             text_append_str(buf, sizeof(buf), &blen,
                 is_shutdown ?
                 " established=false (membrane stub NK; no NK "
                 "guest session was shut down and nothing was "
                 "powered off)\n" :
                 " established=false (membrane stub NK; no NK "
                 "guest session was logged off)\n");
        if (!ok || out_cap < SEAT_LOGOFF_HDR_SIZE + blen)
            return STATUS_BUFFER_TOO_SMALL;
        logon_recorded = 0;
        logon_recorded_session = 0;
        logon_recorded_user[0] = '\0';
        logon_recorded_sid[0] = '\0';
        logon_recorded_profile[0] = '\0';
        logon_recorded_force_auto = 0;
        return session_end_reply(out, out_cap, out_len, 1,
                                 SEAT_LOGOFF_STEPS,
                                 SEAT_LOGOFF_STEPS, buf);
    }
    case SVC_CLIPBOARD:
        /* Service 85: full clipboard state machine above;
         * no callback, membrane records only. */
        return handle_clipboard(payload, payload_len,
                                out, out_cap, out_len);
    case SVC_SHELL:
        /* Service 86: shell-merge guest records above;
         * no callback, membrane records only. */
        return handle_shell(payload, payload_len,
                            out, out_cap, out_len);
    case SVC_FRAME_INPUT:
        /* Service 87: frame/input ring above; no
         * callback, membrane records only. */
        return handle_frame_input(payload, payload_len,
                                  out, out_cap, out_len);
    default:
        return STATUS_NOT_IMPLEMENTED;
    }
}

/* Read exactly len bytes. 1 = ok, 0 = clean EOF before first byte,
 * -1 = EOF mid-buffer or IO error. */
static int read_exact(seat_read_fn read_fn, void *ctx,
                      uint8_t *buf, size_t len)
{
    size_t got = 0;
    while (got < len) {
        int n = read_fn(ctx, buf + got, len - got);
        if (n < 0)
            return -1;
        if (n == 0)
            return got == 0 ? 0 : -1;
        got += (size_t)n;
    }
    return 1;
}

int seat_serve(seat_read_fn read_fn, seat_write_fn write_fn, void *io_ctx,
               seat_reg_lookup_fn reg_lookup, void *reg_ctx,
               seat_reg_set_fn reg_set, void *reg_set_ctx,
               seat_window_list_fn window_list, void *win_ctx,
               seat_surface_list_fn surface_list, void *surf_ctx,
               seat_event_fn event, void *event_ctx,
               seat_spawn_fn spawn, void *spawn_ctx,
               seat_input_fn input, void *input_ctx,
               seat_file_fn file, void *file_ctx,
               seat_state_fn state, void *state_ctx,
               seat_reg_enum_fn reg_enum, void *reg_enum_ctx)
{
    /* Static-sized buffers: one connection at a time, no alloc,
     * oversize rejected from the header before body is read. */
    static uint8_t payload[SEAT_MAX_FRAME];
    static uint8_t resp_data[SEAT_MAX_FRAME];
    uint8_t hdr[8];

    for (;;) {
        int r = read_exact(read_fn, io_ctx, hdr, sizeof(hdr));
        uint32_t service, len;
        size_t out_len = 0;
        int32_t status;
        uint8_t out_hdr[8], status_bytes[4];

        if (r == 0)
            return 0; /* host hung up between frames: clean end */
        if (r < 0)
            return -1;
        service = get_u32le(hdr);
        len = get_u32le(hdr + 4);
        if (len > SEAT_MAX_FRAME)
            return -1; /* oversize: fail closed, no response */
        if (len > 0 && read_exact(read_fn, io_ctx, payload, len) != 1)
            return -1;

        /* Response payload is status + data and must itself fit
         * the frame cap, so data gets MAX-4. */
        status = seat_dispatch(service, payload, len,
                               reg_lookup, reg_ctx,
                               reg_set, reg_set_ctx,
                               window_list, win_ctx,
                               surface_list, surf_ctx,
                               event, event_ctx,
                               spawn, spawn_ctx,
                               input, input_ctx, file, file_ctx, state, state_ctx,
                               reg_enum, reg_enum_ctx,
                               resp_data, SEAT_MAX_FRAME - 4, &out_len);
        if (out_len > SEAT_MAX_FRAME - 4) {
            status = STATUS_BUFFER_TOO_SMALL;
            out_len = 0;
        }
        put_u32le(out_hdr, service);
        put_u32le(out_hdr + 4, (uint32_t)(4 + out_len));
        put_u32le(status_bytes, (uint32_t)status);
        if (write_fn(io_ctx, out_hdr, 8) != 0 ||
            write_fn(io_ctx, status_bytes, 4) != 0 ||
            (out_len > 0 && write_fn(io_ctx, resp_data, out_len) != 0))
            return -1;
    }
}
