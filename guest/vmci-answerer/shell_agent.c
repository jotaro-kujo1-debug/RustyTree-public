/* shell_agent.c — portable origination core. See
 * shell_agent.h for relevance, wire shape, fail-closed
 * rules. Own code; ManagedShell pattern credit only
 * (GroupedWindows + NotificationArea shape), no donor
 * code. Established=false always. */
#include "shell_agent.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void shell_agent_init(struct shell_agent *a)
{
    memset(a, 0, sizeof(*a));
}

/* Explorer TrayItem parse (shell_agent.h): 64-bit
 * layout offsets exact. Reads are little-endian byte
 * assembly, no alignment or host-endian assumption. */
static uint32_t tray_rd32(const unsigned char *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
        ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static uint64_t tray_rd64(const unsigned char *p)
{
    return (uint64_t)tray_rd32(p) |
        ((uint64_t)tray_rd32(p + 4) << 32);
}
/* WCHAR[260] at raw+off -> printable ASCII in dst
 * (cap includes NUL); non-ASCII/control -> '?', the
 * core sanitize flattens '|' after. */
static void tray_wide_ascii(char *dst, size_t cap,
                            const unsigned char *src)
{
    size_t i, n = 0;
    for (i = 0; i < 260 && n + 1 < cap; i++) {
        uint32_t w = (uint32_t)src[i * 2] |
            ((uint32_t)src[i * 2 + 1] << 8);
        if (w == 0)
            break;
        dst[n++] = (w >= 0x20 && w <= 0x7e) ? (char)w : '?';
    }
    dst[n] = '\0';
}
static int sanitize_group(char *dst, const char *src);
int shell_agent_tray_from_explorer(const unsigned char *raw,
                                   size_t len,
                                   struct shell_agent_tray *out)
{
    char exe[SHELL_AGENT_MAX_TITLE + 1];
    const char *base;
    if (!out)
        return -1;
    memset(out, 0, sizeof(*out));
    /* Through szIconText end (568 + 260*2). */
    if (!raw || len < 1088u)
        return -1;
    out->owner_hwnd = tray_rd64(raw + 0);
    out->uid = tray_rd32(raw + 8);
    out->callback = tray_rd32(raw + 12);
    out->version = tray_rd32(raw + 20);
    if (out->owner_hwnd == 0 || out->callback == 0 ||
        (out->version != 0 && out->version != 3 &&
         out->version != 4) ||
        (out->version == 4 && out->uid > 0xffffu)) {
        memset(out, 0, sizeof(*out));
        return -1;
    }
    tray_wide_ascii(out->tip, sizeof(out->tip), raw + 568);
    /* Tooltip = szIconText (the szTip Explorer stored)
     * exact, empty stays empty; only the tip label
     * below falls back to the exe basename. */
    tray_wide_ascii(out->tooltip, sizeof(out->tooltip),
                    raw + 568);
    tray_wide_ascii(exe, sizeof(exe), raw + 48);
    base = strrchr(exe, '\\');
    base = base ? base + 1 : exe;
    if (!out->tip[0])
        snprintf(out->tip, sizeof(out->tip), "%s", base);
    /* Icon-ref: hIcon (raw+24) is Explorer-local and
     * never crosses; present + real exe basename ->
     * win-<group> identity ref, else none (icon:-). */
    if (tray_rd64(raw + 24) != 0 && base[0]) {
        char group[SHELL_AGENT_MAX_GROUP + 1];
        size_t gi;
        int alnum = 0;
        sanitize_group(group, base);
        for (gi = 0; group[gi]; gi++)
            if ((group[gi] >= 'a' && group[gi] <= 'z') ||
                (group[gi] >= '0' && group[gi] <= '9'))
                alnum = 1;
        if (alnum)
            snprintf(out->icon_ref, sizeof(out->icon_ref),
                     "win-%s", group);
    }
    snprintf(out->id, sizeof(out->id), "tray:%llu-%u",
             (unsigned long long)out->owner_hwnd,
             out->uid);
    return 0;
}

/* Tray px extraction (shell_agent.h): exact 16x16
 * BGRA top-down, stride padding skipped, lowercase
 * hex out. Refuses whole on any other shape. */
int shell_agent_tray_px_from_bgra(
    const unsigned char *bgra, uint32_t w, uint32_t h,
    uint32_t stride, char *out, size_t cap)
{
    static const char hexd[] = "0123456789abcdef";
    uint32_t x, y;
    size_t n = 0;
    if (out && cap)
        out[0] = '\0';
    if (!bgra || !out || w != 16 || h != 16 ||
        stride < 64 ||
        cap < SHELL_AGENT_TRAY_PX_LEN + 1)
        return -1;
    out[n++] = '1'; out[n++] = '6'; out[n++] = ':';
    for (y = 0; y < 16; y++)
        for (x = 0; x < 64; x++) {
            unsigned char b =
                bgra[(size_t)y * stride + x];
            out[n++] = hexd[b >> 4];
            out[n++] = hexd[b & 15];
        }
    out[n] = '\0';
    return 0;
}
/* Px value exact shape or empty (core validation,
 * mirror svc86 parse_tray_px): empty = none, else
 * "16:" + 2048 lowercase hex. 1 ok, 0 refuse. */
static int tray_px_ok(const char *px)
{
    size_t i;
    if (!px[0])
        return 1;
    if (strlen(px) != SHELL_AGENT_TRAY_PX_LEN ||
        memcmp(px, "16:", 3) != 0)
        return 0;
    for (i = 3; i < SHELL_AGENT_TRAY_PX_LEN; i++) {
        char c = px[i];
        if (!((c >= '0' && c <= '9') ||
              (c >= 'a' && c <= 'f')))
            return 0;
    }
    return 1;
}

/* Flatten to printable ASCII, clip at max. Returns 1 if
 * anything changed (flattened or clipped). */
static int sanitize(char *dst, size_t dst_cap, const char *src,
                    size_t max)
{
    size_t i, n = strlen(src);
    int changed = 0;
    if (n > max) {
        n = max;
        changed = 1;
    }
    if (n >= dst_cap)
        n = dst_cap - 1;
    for (i = 0; i < n; i++) {
        unsigned char c = (unsigned char)src[i];
        if (c == '|') {
            dst[i] = '/';
            changed = 1;
        } else if (c < 0x20 || c > 0x7e) {
            dst[i] = '?';
            changed = 1;
        } else {
            dst[i] = (char)c;
        }
    }
    dst[n] = '\0';
    /* Trailing spaces carry no truth and would break
     * exact title compare churn; trim, counted. */
    while (n > 0 && dst[n - 1] == ' ') {
        dst[--n] = '\0';
        changed = 1;
    }
    return changed;
}

/* Group: exe basename -> lowercase [a-z0-9._-], strip
 * trailing .exe, empty -> "unknown". */
static int sanitize_group(char *dst, const char *src)
{
    char tmp[64];
    size_t i, n;
    int changed = sanitize(tmp, sizeof(tmp), src,
                           sizeof(tmp) - 1);
    n = strlen(tmp);
    if (n > 4 && strcmp(tmp + n - 4, ".exe") == 0) {
        tmp[n - 4] = '\0';
        n -= 4;
        changed = 1;
    }
    for (i = 0; i < n; i++) {
        char c = tmp[i];
        if (c >= 'A' && c <= 'Z') {
            tmp[i] = (char)(c - 'A' + 'a');
            changed = 1;
        } else if (!((c >= 'a' && c <= 'z') ||
                     (c >= '0' && c <= '9') || c == '.' ||
                     c == '_' || c == '-')) {
            tmp[i] = '-';
            changed = 1;
        }
    }
    if (n == 0) {
        strcpy(tmp, "unknown");
        changed = 1;
    }
    if (strlen(tmp) > SHELL_AGENT_MAX_GROUP) {
        tmp[SHELL_AGENT_MAX_GROUP] = '\0';
        changed = 1;
    }
    strcpy(dst, tmp);
    return changed;
}

static int sid_ok(const char *sid)
{
    size_t i, n = strlen(sid);
    if (n < 5 || n > 120)
        return 0;
    if (strncmp(sid, "S-1-", 4) != 0)
        return 0;
    for (i = 4; i < n; i++) {
        char c = sid[i];
        if (!((c >= '0' && c <= '9') || c == '-'))
            return 0;
    }
    return sid[n - 1] != '-';
}

/* Assoc mapping (shell_agent.h): ext/mime lowercase
 * exact seat grammar, command exe basename derived
 * exact as catalog id, named launch entry required. */
static int assoc_slug(char *dst, size_t cap,
                      const char *src, int mime)
{
    size_t i, n = strlen(src);
    const char *slash = NULL;
    if (!n || n >= cap)
        return 0;
    for (i = 0; i < n; i++) {
        char ch = src[i];
        if (ch >= 'A' && ch <= 'Z')
            ch = (char)(ch - 'A' + 'a');
        dst[i] = ch;
    }
    dst[n] = '\0';
    if (mime) {
        slash = strchr(dst, '/');
        if (!slash || slash == dst || !slash[1] ||
            strchr(slash + 1, '/'))
            return 0;
    }
    for (i = 0; i < n; i++) {
        char ch = dst[i];
        int alnum = (ch >= 'a' && ch <= 'z') ||
                    (ch >= '0' && ch <= '9');
        if (mime && dst + i == slash)
            continue;
        if (i == 0 || (mime && dst + i == slash + 1)) {
            if (!alnum)
                return 0;
        } else if (!alnum && ch != '.' && ch != '+' &&
                   ch != '-' &&
                   (mime || ch != '_'))
            return 0;
    }
    return 1;
}

int shell_agent_assoc_map(const char *ext,
                          const char *command,
                          const char *mime,
                          const struct shell_agent_launch *launch,
                          uint32_t nlaunch,
                          struct shell_agent_assoc *out)
{
    char exe[SHELL_AGENT_MAX_TARGET + 1];
    char id[SHELL_AGENT_MAX_ID + 1];
    const char *base;
    uint32_t i;
    size_t n;
    if (!ext || !command || !mime || !out ||
        (nlaunch && !launch))
        return 0;
    memset(out, 0, sizeof(*out));
    if (ext[0] == '.')
        ext++;
    if (!assoc_slug(out->ext, sizeof(out->ext), ext, 0) ||
        !assoc_slug(out->mime, sizeof(out->mime), mime, 1))
        return 0;
    while (*command == ' ')
        command++;
    if (*command == '"') {
        const char *end = strchr(command + 1, '"');
        if (!end || end == command + 1 ||
            (size_t)(end - command - 1) >= sizeof(exe))
            return 0;
        memcpy(exe, command + 1,
               (size_t)(end - command - 1));
        exe[end - command - 1] = '\0';
    } else {
        /* Unquoted: through first .exe (any case),
         * spaces in the path kept (registry shape
         * C:\Program Files\...\app.exe %1). */
        const char *s;
        size_t at = 0;
        for (s = command; *s; s++) {
            if ((s[0] == '.') &&
                (s[1] == 'e' || s[1] == 'E') &&
                (s[2] == 'x' || s[2] == 'X') &&
                (s[3] == 'e' || s[3] == 'E') &&
                (s[4] == '\0' || s[4] == ' ' ||
                 s[4] == '"')) {
                at = (size_t)(s - command) + 4;
                break;
            }
        }
        if (!at || at >= sizeof(exe))
            return 0;
        memcpy(exe, command, at);
        exe[at] = '\0';
    }
    base = strrchr(exe, '\\');
    {
        const char *slash = strrchr(exe, '/');
        if (slash && (!base || slash > base))
            base = slash;
    }
    base = base ? base + 1 : exe;
    n = strlen(base);
    if (n <= 4)
        return 0;
    sanitize_group(id, base);
    if (strcmp(id, "unknown") == 0 ||
        !((id[0] >= 'a' && id[0] <= 'z') ||
          (id[0] >= '0' && id[0] <= '9')))
        return 0;
    for (i = 0; i < nlaunch; i++) {
        char lid[SHELL_AGENT_MAX_ID + 1];
        const char *lb = strrchr(launch[i].target, '\\');
        const char *nm = launch[i].name;
        const char *slash = strrchr(launch[i].target, '/');
        if (slash && (!lb || slash > lb))
            lb = slash;
        lb = lb ? lb + 1 : launch[i].target;
        if (!lb[0])
            continue;
        sanitize_group(lid, lb);
        while (*nm == ' ')
            nm++;
        if (strcmp(lid, id) == 0 && *nm) {
            strcpy(out->app, id);
            out->prio = 0;
            out->enabled = 1;
            return 1;
        }
    }
    return 0;
}

/* Explicit AppUserModelID shape (2026-12-25):
 * 1..128 printable ASCII, no spaces (Microsoft
 * AppUserModelIDs: max 128 chars, no spaces).
 * Bounded scan: no NUL inside the 129-byte field
 * reads as bad, never over-read. Empty = none. */
static int jump_aumid_valid(const char *s)
{
    size_t i;
    for (i = 0; i < 129; i++) {
        unsigned char ch = (unsigned char)s[i];
        if (ch == '\0')
            return i >= 1;
        if (ch < 0x21 || ch > 0x7e)
            return 0;
    }
    return 0;
}

/* AutomaticDestinations app-id mapping
 * (shell_agent.h): CRC-64 candidate hashing of
 * launch-registry targets + explicit
 * AppUserModelID strings, unique catalog id only. */
static uint64_t jump_crc64(const char *s)
{
    /* Table poly used reflected as-is, init all-ones,
     * no final xor (Hexacorn appid_calc shape). Input
     * is the uppercase string as UTF-16LE code units:
     * low byte then zero high byte per ASCII char. */
    uint64_t crc = ~(uint64_t)0;
    const unsigned char *p = (const unsigned char *)s;
    for (; *p; p++) {
        int k;
        unsigned char pair[2];
        pair[0] = (*p >= 'a' && *p <= 'z')
            ? (unsigned char)(*p - 'a' + 'A') : *p;
        pair[1] = 0;
        for (k = 0; k < 2; k++) {
            int j;
            crc ^= pair[k];
            for (j = 0; j < 8; j++)
                crc = (crc & 1)
                    ? (crc >> 1) ^
                          (uint64_t)0x92C64265D32139A4ULL
                    : crc >> 1;
        }
    }
    return crc;
}
/* Case-insensitive prefix at a path boundary: rest
 * ("" or "\...") returned, else NULL. */
static const char *jump_prefix(const char *s,
                               const char *prefix)
{
    size_t i;
    for (i = 0; prefix[i]; i++) {
        char a = s[i], b = prefix[i];
        if (a >= 'a' && a <= 'z')
            a = (char)(a - 'a' + 'A');
        if (b >= 'a' && b <= 'z')
            b = (char)(b - 'a' + 'A');
        if (a != b)
            return NULL;
    }
    if (s[i] != '\0' && s[i] != '\\')
        return NULL;
    return s + i;
}
struct jump_cands {
    char text[8][SHELL_AGENT_MAX_TARGET + 64];
    uint32_t n;
};
static void jump_cand_add(struct jump_cands *c,
                          const char *guid,
                          const char *rest)
{
    uint32_t i;
    if (c->n >= 8)
        return;
    if (snprintf(c->text[c->n], sizeof(c->text[0]),
                 "%s%s", guid ? guid : "", rest)
            >= (int)sizeof(c->text[0]))
        return;
    for (i = 0; i < c->n; i++)
        if (strcmp(c->text[i], c->text[c->n]) == 0)
            return;
    c->n++;
}
static void jump_candidates(const char *target,
                            struct jump_cands *c)
{
    const char *rest, *r;
    c->n = 0;
    jump_cand_add(c, NULL, target); /* raw path form */
    if (!target[0] || target[1] != ':' ||
        target[2] != '\\')
        return;
    rest = target + 3;
    if ((r = jump_prefix(rest, "Windows\\System32"))) {
        /* WOW64 ambiguity: both folder ids are real
         * candidates for the same catalog app. */
        jump_cand_add(c,
            "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", r);
        jump_cand_add(c,
            "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}", r);
    } else if ((r = jump_prefix(rest,
                                "Windows\\SysWOW64"))) {
        jump_cand_add(c,
            "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}", r);
    } else if ((r = jump_prefix(rest,
                                "Windows\\Sysnative"))) {
        jump_cand_add(c,
            "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", r);
    } else if ((r = jump_prefix(rest, "Windows"))) {
        jump_cand_add(c,
            "{F38BF404-1D43-42F2-9305-67DE0B28FC23}", r);
    } else if ((r = jump_prefix(rest,
            "Program Files (x86)\\Common Files"))) {
        jump_cand_add(c,
            "{DE974D24-D9C6-4D3E-BF91-F4455120B917}", r);
        jump_cand_add(c,
            "{F7F1ED05-9F6D-47A2-AAAE-29D317C6F066}", r);
    } else if ((r = jump_prefix(rest,
            "Program Files\\Common Files"))) {
        jump_cand_add(c,
            "{6365D5A7-0F0D-45E5-87F6-0DA56B6A4F7D}", r);
        jump_cand_add(c,
            "{F7F1ED05-9F6D-47A2-AAAE-29D317C6F066}", r);
    } else if ((r = jump_prefix(rest,
                                "Program Files (x86)"))) {
        jump_cand_add(c,
            "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", r);
        jump_cand_add(c,
            "{905E63B6-C1BF-494E-B29C-65B732D3D21A}", r);
    } else if ((r = jump_prefix(rest, "Program Files"))) {
        jump_cand_add(c,
            "{6D809377-6AF0-444B-8957-A3773F02200E}", r);
        jump_cand_add(c,
            "{905E63B6-C1BF-494E-B29C-65B732D3D21A}", r);
    } else if ((r = jump_prefix(rest, "ProgramData"))) {
        jump_cand_add(c,
            "{62AB5D82-FDC1-4DC3-A9DD-070D1D495D97}", r);
    } else if ((r = jump_prefix(rest, "Users\\Public"))) {
        jump_cand_add(c,
            "{DFDF76A2-C82A-4D63-906A-5644AC457385}", r);
    } else if ((r = jump_prefix(rest, "Users")) &&
               r[0] == '\\' && r[1]) {
        /* Users\<name>\... profile-rooted forms. */
        const char *sub = strchr(r + 1, '\\');
        if (sub) {
            const char *s;
            jump_cand_add(c,
                "{5E6C858F-0E22-4760-9AFE-EA3317B67173}",
                sub);
            if ((s = jump_prefix(sub + 1,
                                 "AppData\\Roaming")))
                jump_cand_add(c,
                    "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}",
                    s);
            else if ((s = jump_prefix(sub + 1,
                                      "AppData\\LocalLow")))
                jump_cand_add(c,
                    "{A520A1A4-1780-4FF6-BD18-167343C5AF16}",
                    s);
            else if ((s = jump_prefix(sub + 1,
                                      "AppData\\Local")))
                jump_cand_add(c,
                    "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}",
                    s);
        }
    }
}
int shell_agent_jump_appid_map(
    const char *filename,
    const struct shell_agent_launch *launch,
    uint32_t nlaunch, char *out, size_t cap)
{
    uint64_t want = 0;
    char found[SHELL_AGENT_MAX_ID + 1];
    size_t i, n;
    uint32_t li;
    if (!filename || !out || cap == 0 ||
        (nlaunch && !launch))
        return 0;
    out[0] = '\0';
    n = strlen(filename);
    if (n > 16) {
        /* Both Jump List stores name files by the
         * same AppID (2026-12-25 CustomDestinations
         * tasks beside AutomaticDestinations). */
        static const char suffix_a[] =
            ".automaticdestinations-ms";
        static const char suffix_c[] =
            ".customdestinations-ms";
        const char *suffix = NULL;
        size_t sl = 0, k;
        if (n == 16 + sizeof(suffix_a) - 1) {
            suffix = suffix_a;
            sl = sizeof(suffix_a) - 1;
        } else if (n == 16 + sizeof(suffix_c) - 1) {
            suffix = suffix_c;
            sl = sizeof(suffix_c) - 1;
        } else {
            return 0;
        }
        for (k = 0; k < sl; k++) {
            char a = filename[16 + k];
            if (a >= 'A' && a <= 'Z')
                a = (char)(a - 'A' + 'a');
            if (a != suffix[k])
                return 0;
        }
    } else if (n != 16) {
        return 0;
    }
    for (i = 0; i < 16; i++) {
        char ch = filename[i];
        uint64_t v;
        if (ch >= '0' && ch <= '9')
            v = (uint64_t)(ch - '0');
        else if (ch >= 'a' && ch <= 'f')
            v = (uint64_t)(ch - 'a' + 10);
        else if (ch >= 'A' && ch <= 'F')
            v = (uint64_t)(ch - 'A' + 10);
        else
            return 0;
        want = (want << 4) | v;
    }
    found[0] = '\0';
    for (li = 0; li < nlaunch; li++) {
        struct jump_cands c;
        char id[SHELL_AGENT_MAX_ID + 1];
        const char *base, *slash, *nm;
        uint32_t ci;
        int hit = 0;
        nm = launch[li].name;
        while (*nm == ' ')
            nm++;
        if (!*nm || !launch[li].target[0])
            continue; /* catalog carries named only */
        base = strrchr(launch[li].target, '\\');
        slash = strrchr(launch[li].target, '/');
        if (slash && (!base || slash > base))
            base = slash;
        base = base ? base + 1 : launch[li].target;
        if (!base[0])
            continue;
        sanitize_group(id, base);
        if (strcmp(id, "unknown") == 0 ||
            !((id[0] >= 'a' && id[0] <= 'z') ||
              (id[0] >= '0' && id[0] <= '9')))
            continue;
        jump_candidates(launch[li].target, &c);
        for (ci = 0; ci < c.n; ci++)
            if (jump_crc64(c.text[ci]) == want)
                hit = 1;
        if (jump_aumid_valid(
                launch[li].app_user_model_id) &&
            jump_crc64(launch[li].app_user_model_id)
                == want)
            hit = 1;
        if (!hit)
            continue;
        if (found[0] && strcmp(found, id) != 0)
            return 0; /* ambiguous: two catalog apps */
        strcpy(found, id);
    }
    if (!found[0] || strlen(found) + 1 > cap)
        return 0;
    strcpy(out, found);
    return 1;
}

/* DestList parse (shell_agent.h). */
int shell_agent_jump_destlist_parse(
    const unsigned char *data, size_t len,
    const char *app, struct shell_agent_jump *out,
    uint32_t cap, uint32_t *nout)
{
    uint32_t version, count, i, orders[2] = {0, 0};
    size_t pos = 32;
    if (!nout)
        return -1;
    *nout = 0;
    if (!app || !app[0] ||
        strlen(app) > SHELL_AGENT_MAX_ID ||
        (cap && !out))
        { *nout = 0; return -1; }
    if (len == 0)
        return 0; /* empty DestList: zero truth */
    if (!data || len < 32)
        { *nout = 0; return -1; }
    version = tray_rd32(data);
    count = tray_rd32(data + 4);
    if (version < 1 || version > 4 || count > 4096)
        { *nout = 0; return -1; }
    for (i = 0; i < count; i++) {
        size_t fixed = version == 1 ? 114 : 130;
        size_t chars, entry_len, k;
        int32_t pin;
        char target[512];
        const char *base;
        if (pos + fixed > len)
            { *nout = 0; return -1; }
        pin = (int32_t)tray_rd32(data + pos + 108);
        chars = (size_t)data[pos + fixed - 2] |
            ((size_t)data[pos + fixed - 1] << 8);
        entry_len = fixed + chars * 2 +
            (version == 1 ? 0 : 4);
        if (entry_len < fixed || pos + entry_len > len)
            { *nout = 0; return -1; }
        if (chars > 0 && chars < sizeof(target)) {
            uint32_t sec = pin >= 0 ? 0 : 1;
            for (k = 0; k < chars; k++) {
                uint32_t w =
                    (uint32_t)data[pos + fixed + k * 2] |
                    ((uint32_t)data[pos + fixed + k * 2 + 1]
                     << 8);
                target[k] = (w >= 0x20 && w <= 0x7e)
                    ? (char)w : '?';
            }
            target[chars] = '\0';
            base = strrchr(target, '\\');
            {
                const char *slash = strrchr(target, '/');
                if (slash && (!base || slash > base))
                    base = slash;
            }
            base = base ? base + 1 : target;
            if (base[0] && strlen(target) <= 256 &&
                strlen(base) <= SHELL_AGENT_MAX_TITLE &&
                orders[sec] < 16 && *nout < cap) {
                struct shell_agent_jump *jm =
                    &out[*nout];
                memset(jm, 0, sizeof(*jm));
                strcpy(jm->app, app);
                strcpy(jm->section,
                       sec == 0 ? "pinned" : "recent");
                jm->order = orders[sec];
                strcpy(jm->label, base);
                strcpy(jm->target, target);
                (*nout)++;
            }
            if (base[0] && strlen(target) <= 256 &&
                strlen(base) <= SHELL_AGENT_MAX_TITLE)
                orders[sec]++;
        }
        pos += entry_len;
    }
    /* Trailing nonzero bytes = shape we do not know:
     * refuse whole rather than half-originate. */
    for (; pos < len; pos++)
        if (data[pos] != 0) {
            *nout = 0;
            { *nout = 0; return -1; }
        }
    return 0;
}

/* CustomDestinations parse (shell_agent.h). */
static uint32_t jump_rd16(const unsigned char *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8);
}
/* Flatten a counted string (UTF-16LE or ANSI) into
 * dst printable ASCII; returns 0 ok, 1 overflow
 * (dst left empty, never truncated truth). */
static int jump_flat(char *dst, size_t cap,
                     const unsigned char *src,
                     size_t chars, int wide)
{
    size_t k;
    dst[0] = '\0';
    if (chars + 1 > cap)
        return 1;
    for (k = 0; k < chars; k++) {
        uint32_t w = wide
            ? jump_rd16(src + k * 2) : src[k];
        dst[k] = (w >= 0x20 && w <= 0x7e)
            ? (char)w : '?';
    }
    dst[chars] = '\0';
    return 0;
}
/* NUL-terminated string inside [base, base+limit):
 * flatten exact, 0 ok / 1 overflow / -1 no NUL. */
static int jump_flat_z(char *dst, size_t cap,
                       const unsigned char *base,
                       size_t limit, size_t off, int wide)
{
    size_t chars = 0, step = wide ? 2 : 1;
    dst[0] = '\0';
    if (off >= limit)
        return -1;
    for (;;) {
        size_t at = off + chars * step;
        uint32_t w;
        if (at + step > limit)
            return -1;
        w = wide ? jump_rd16(base + at) : base[at];
        if (w == 0)
            break;
        chars++;
        if (chars > 4096)
            return -1;
    }
    return jump_flat(dst, cap, base + off, chars, wide);
}
/* System.Title from a PropertyStoreDataBlock
 * (0xA0000009): serialized storages, the
 * {F29F85E0-4FF9-1068-AB91-08002B27B3D9} storage,
 * value id 2, VT_LPWSTR. Inner malformation =
 * no title (task then skips exact), never a guess. */
static void jump_title_from_block(
    const unsigned char *blk, size_t blk_len,
    char *title, size_t cap)
{
    static const unsigned char fmtid[16] = {
        0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10,
        0xab, 0x91, 0x08, 0x00, 0x2b, 0x27, 0xb3, 0xd9
    };
    size_t pos = 8; /* block size + signature */
    while (pos + 4 <= blk_len) {
        uint32_t ssize = tray_rd32(blk + pos);
        size_t send, vpos;
        if (ssize == 0)
            break; /* storage terminator */
        if (ssize < 32 || pos + ssize > blk_len)
            return;
        send = pos + ssize;
        if (tray_rd32(blk + pos + 4) != 0x53505331u ||
            memcmp(blk + pos + 8, fmtid, 16) != 0) {
            pos = send;
            continue;
        }
        vpos = pos + 24;
        while (vpos + 4 <= send) {
            uint32_t vsize = tray_rd32(blk + vpos);
            if (vsize == 0)
                break;
            if (vsize < 12 || vpos + vsize > send)
                return;
            if (tray_rd32(blk + vpos + 4) == 2 &&
                jump_rd16(blk + vpos + 8) == 31) {
                /* VT_LPWSTR, padding u16, UTF-16LE
                 * NUL-terminated value. */
                if (jump_flat_z(title, cap,
                        blk + vpos + 12,
                        vsize - 12, 0, 1) != 0)
                    title[0] = '\0';
                return;
            }
            vpos += vsize;
        }
        pos = send;
    }
}
/* Walk one MS-SHLLINK shortcut at data[pos..len):
 * exact end via section sizes, LinkInfo local
 * target, arguments StringData, PKEY_Title.
 * Returns 0 ok (*end past terminal block), -1
 * malformed. Overflow of title/target/args leaves
 * that field empty (entry then skips exact). */
static int jump_lnk_walk(const unsigned char *data,
                         size_t len, size_t pos,
                         size_t *end, char *title,
                         char *target, char *args)
{
    static const unsigned char clsid[16] = {
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
        0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46
    };
    uint32_t flags;
    size_t cur;
    int bit;
    title[0] = target[0] = args[0] = '\0';
    if (pos + 76 > len ||
        tray_rd32(data + pos) != 0x4cu ||
        memcmp(data + pos + 4, clsid, 16) != 0)
        return -1;
    flags = tray_rd32(data + pos + 20);
    cur = pos + 76;
    if (flags & 0x1u) { /* LinkTargetIDList */
        uint32_t n;
        if (cur + 2 > len)
            return -1;
        n = jump_rd16(data + cur);
        cur += 2;
        if (cur + n > len)
            return -1;
        cur += n;
    }
    if (flags & 0x2u) { /* LinkInfo */
        uint32_t size, hsize, lflags;
        const unsigned char *li;
        if (cur + 4 > len)
            return -1;
        size = tray_rd32(data + cur);
        if (size < 0x1cu || cur + size > len)
            return -1;
        li = data + cur;
        hsize = tray_rd32(li + 4);
        lflags = tray_rd32(li + 8);
        if (hsize < 0x1cu || hsize > size)
            return -1;
        if (lflags & 0x1u) {
            /* VolumeIDAndLocalBasePath: unicode
             * offsets win when the header carries
             * them, ANSI otherwise. */
            char suffix[257];
            int wide = 0, rc;
            uint32_t boff = tray_rd32(li + 16);
            uint32_t soff = tray_rd32(li + 24);
            suffix[0] = '\0';
            if (hsize >= 0x24u &&
                tray_rd32(li + 28) != 0) {
                wide = 1;
                boff = tray_rd32(li + 28);
                soff = tray_rd32(li + 32);
            }
            if (boff == 0 ||
                jump_flat_z(target, 257, li, size,
                            boff, wide) != 0)
                target[0] = '\0';
            if (target[0] && soff != 0) {
                rc = jump_flat_z(suffix,
                        sizeof(suffix), li, size,
                        soff, wide);
                if (rc != 0)
                    suffix[0] = '\0';
            }
            if (target[0] && suffix[0]) {
                size_t tl = strlen(target);
                size_t sl = strlen(suffix);
                int ends = tl >= sl;
                size_t k;
                for (k = 0; ends && k < sl; k++) {
                    char a = target[tl - sl + k];
                    char b = suffix[k];
                    if (a >= 'A' && a <= 'Z')
                        a = (char)(a - 'A' + 'a');
                    if (b >= 'A' && b <= 'Z')
                        b = (char)(b - 'A' + 'a');
                    if (a != b)
                        ends = 0;
                }
                if (!ends) {
                    int sep = target[tl - 1] != '\\' &&
                              suffix[0] != '\\';
                    if (tl + (size_t)sep + sl > 256)
                        target[0] = '\0';
                    else {
                        if (sep)
                            strcat(target, "\\");
                        strcat(target, suffix);
                    }
                }
            }
        }
        cur += size;
    }
    /* StringData in flag order: name (tooltip, not
     * label), relative, working dir, arguments,
     * icon location. Counted chars, unicode per
     * IsUnicode flag. */
    for (bit = 0; bit < 5; bit++) {
        uint32_t chars;
        size_t bytes;
        if (!(flags & (0x4u << bit)))
            continue;
        if (cur + 2 > len)
            return -1;
        chars = jump_rd16(data + cur);
        cur += 2;
        bytes = (size_t)chars *
                ((flags & 0x80u) ? 2 : 1);
        if (cur + bytes > len)
            return -1;
        if (bit == 3 &&
            jump_flat(args, 257, data + cur, chars,
                      (flags & 0x80u) != 0) != 0)
            args[0] = '\0';
        cur += bytes;
    }
    /* ExtraData blocks to the terminal block. */
    for (;;) {
        uint32_t size, sig;
        if (cur + 4 > len)
            return -1;
        size = tray_rd32(data + cur);
        if (size < 4) {
            cur += 4;
            break;
        }
        if (size < 8 || cur + size > len)
            return -1;
        sig = tray_rd32(data + cur + 4);
        if (sig == 0xA0000009u && !title[0])
            jump_title_from_block(data + cur, size,
                                  title, 129);
        cur += size;
    }
    *end = cur;
    return 0;
}
int shell_agent_jump_custom_parse(
    const unsigned char *data, size_t len,
    const char *app, struct shell_agent_jump *out,
    uint32_t cap, uint32_t *nout)
{
    static const unsigned char clsid[16] = {
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
        0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46
    };
    uint32_t cats, ci, order = 0, corder = 0;
    size_t pos = 12;
    if (!nout)
        return -1;
    *nout = 0;
    if (!app || !app[0] ||
        strlen(app) > SHELL_AGENT_MAX_ID ||
        (cap && !out))
        return -1;
    if (len == 0)
        return 0; /* empty file: zero truth */
    if (!data || len < 12 ||
        tray_rd32(data) != 2)
        return -1;
    cats = tray_rd32(data + 4);
    if (cats > 64 || tray_rd32(data + 8) != 0)
        return -1;
    for (ci = 0; ci < cats; ci++) {
        uint32_t type, entries, ei;
        char catname[65];
        catname[0] = '\0';
        if (pos + 4 > len)
            { *nout = 0; return -1; }
        type = tray_rd32(data + pos);
        pos += 4;
        if (type == 1) { /* known category */
            uint32_t id;
            if (pos + 4 > len)
                { *nout = 0; return -1; }
            id = tray_rd32(data + pos);
            pos += 4;
            if (id != 1 && id != 2)
                { *nout = 0; return -1; }
            entries = 0;
        } else if (type == 0 || type == 2) {
            if (type == 0) {
                uint32_t chars;
                if (pos + 2 > len)
                    { *nout = 0; return -1; }
                chars = jump_rd16(data + pos);
                pos += 2;
                if (chars > 1024 ||
                    pos + (size_t)chars * 2 > len)
                    { *nout = 0; return -1; }
                /* Category name is paint truth: keep
                 * it exact (flattened); oversize or
                 * separator-bearing name leaves it
                 * empty and its entries skip exact
                 * below, never painted unnamed. */
                if (jump_flat(catname,
                              sizeof(catname),
                              data + pos, chars,
                              1) != 0 ||
                    strchr(catname, '|'))
                    catname[0] = '\0';
                pos += (size_t)chars * 2;
            }
            if (pos + 4 > len)
                { *nout = 0; return -1; }
            entries = tray_rd32(data + pos);
            pos += 4;
            if (entries > 4096)
                { *nout = 0; return -1; }
        } else {
            *nout = 0;
            return -1;
        }
        for (ei = 0; ei < entries; ei++) {
            char title[129], target[257], args[257];
            size_t end = 0;
            /* Shell object: CLSID + shortcut, or a
             * bare shortcut (both documented). */
            if (pos + 16 <= len &&
                memcmp(data + pos, clsid, 16) == 0 &&
                !(pos + 20 <= len &&
                  tray_rd32(data + pos) == 0x4cu))
                pos += 16;
            if (jump_lnk_walk(data, len, pos, &end,
                              title, target,
                              args) != 0)
                { *nout = 0; return -1; }
            pos = end;
            if (type == 0) {
                /* Custom category destination emit
                 * (2026-12-25 custom section): seat
                 * section custom, order sequential
                 * across custom categories cap 16,
                 * label "<category>: <title or
                 * target basename>" so the category
                 * truth paints exact -- never mapped
                 * to recent. Unnamed category, no
                 * local target, indirect title, or
                 * oversize label/target skips exact. */
                const char *base = target;
                const char *bs = strrchr(target, '\\');
                char label[129], full[257];
                int n;
                if (bs && bs[1])
                    base = bs + 1;
                if (!catname[0] || !target[0] ||
                    title[0] == '@')
                    continue;
                n = snprintf(label, sizeof(label),
                             "%s: %s", catname,
                             title[0] ? title : base);
                if (n < 0 || n >= (int)sizeof(label))
                    continue;
                n = args[0]
                    ? snprintf(full, sizeof(full),
                               "\"%s\" %s", target, args)
                    : snprintf(full, sizeof(full),
                               "%s", target);
                if (n < 0 || n >= (int)sizeof(full))
                    continue;
                if (corder < 16 && *nout < cap) {
                    struct shell_agent_jump *jm =
                        &out[*nout];
                    memset(jm, 0, sizeof(*jm));
                    strcpy(jm->app, app);
                    strcpy(jm->section, "custom");
                    jm->order = corder;
                    strcpy(jm->label, label);
                    strcpy(jm->target, full);
                    (*nout)++;
                }
                corder++;
                continue;
            }
            /* Task emit: title is the label (no
             * title = separator; indirect title
             * unresolved), local target required. */
            if (!title[0] || title[0] == '@' ||
                !target[0])
                continue;
            {
                char full[257];
                int n = args[0]
                    ? snprintf(full, sizeof(full),
                               "\"%s\" %s", target, args)
                    : snprintf(full, sizeof(full),
                               "%s", target);
                if (n < 0 || n >= (int)sizeof(full))
                    continue; /* oversize skips exact */
                if (order < 16 && *nout < cap) {
                    struct shell_agent_jump *jm =
                        &out[*nout];
                    memset(jm, 0, sizeof(*jm));
                    strcpy(jm->app, app);
                    strcpy(jm->section, "task");
                    jm->order = order;
                    strcpy(jm->label, title);
                    strcpy(jm->target, full);
                    (*nout)++;
                }
                order++;
            }
        }
        if (pos + 4 > len ||
            tray_rd32(data + pos) != 0xbabffbabU)
            { *nout = 0; return -1; }
        pos += 4;
    }
    for (; pos < len; pos++)
        if (data[pos] != 0)
            { *nout = 0; return -1; }
    return 0;
}

struct cur_win {
    char id[SHELL_AGENT_MAX_ID + 1];
    char group[SHELL_AGENT_MAX_GROUP + 1];
    char title[SHELL_AGENT_MAX_TITLE + 1];
    uint32_t focused;
    uint32_t surface;
    char owner[SHELL_AGENT_MAX_ID + 1]; /* "-" for top */
    uint32_t kind; /* SHELL_AGENT_KIND_* */
    uint32_t modal;
    uint32_t grab;
    uint32_t minimized;
    uint32_t maximized;
    uint32_t fullscreen;
    uint32_t flashing;
    char tooltip[SHELL_AGENT_MAX_TITLE + 1];
    uint32_t has_geom;
    int32_t gx, gy;
    uint32_t gw, gh;
};

static uint32_t surface_of(uint64_t hwnd)
{
    uint32_t s = (uint32_t)(hwnd ^ (hwnd >> 32));
    return s ? s : 1u;
}

static int prev_find(struct shell_agent *a, const char *id)
{
    uint32_t i;
    for (i = 0; i < a->nprev; i++)
        if (strcmp(a->prev[i].id, id) == 0)
            return (int)i;
    return -1;
}

static void prev_remove_at(struct shell_agent *a, uint32_t at)
{
    if (at + 1 < a->nprev)
        memmove(&a->prev[at], &a->prev[at + 1],
                (a->nprev - at - 1) * sizeof(a->prev[0]));
    a->nprev--;
}

/* Send one record; on accept count it. Returns sink rc. */
static int send_rec(struct shell_agent *a,
                    shell_agent_sink_fn sink, void *ctx,
                    const char *rec,
                    struct shell_agent_result *res)
{
    int rc = sink(ctx, rec);
    if (rc == 1) {
        res->originated++;
        a->originated_total++;
    } else if (rc == 0) {
        res->refused++;
        a->refused_total++;
    }
    return rc;
}

int shell_agent_poll(struct shell_agent *a,
                     shell_agent_read_fn read_fn,
                     void *read_ctx,
                     shell_agent_sink_fn sink_fn,
                     void *sink_ctx,
                     struct shell_agent_result *result)
{
    static struct shell_agent_window raw[SHELL_AGENT_MAX_WINS];
    static struct cur_win cur[SHELL_AGENT_MAX_WINS];
    static struct shell_agent_tray raw_tray[SHELL_AGENT_MAX_TRAY];
    static struct shell_agent_tray cur_tray[SHELL_AGENT_MAX_TRAY];
    static struct shell_agent_launch
        raw_launch[SHELL_AGENT_MAX_LAUNCH];
    static struct shell_agent_toast
        raw_toast[SHELL_AGENT_MAX_TOASTS];
    static struct shell_agent_toast
        cur_toast[SHELL_AGENT_MAX_TOASTS];
    static struct shell_agent_jump
        raw_jump[SHELL_AGENT_MAX_JUMPS];
    static struct shell_agent_jump
        cur_jump[SHELL_AGENT_MAX_JUMPS];
    static struct shell_agent_assoc
        raw_assoc[SHELL_AGENT_MAX_ASSOCS];
    static struct shell_agent_assoc
        cur_assoc[SHELL_AGENT_MAX_ASSOCS];
    static struct shell_agent_app_prev
        cur_app[SHELL_AGENT_MAX_LAUNCH];
    uint32_t nraw_tray = 0, ncur_tray = 0;
    uint32_t nraw_launch = 0;
    uint32_t nraw_toast = 0, ncur_toast = 0;
    uint32_t nraw_jump = 0, ncur_jump = 0;
    uint32_t nraw_assoc = 0, ncur_assoc = 0;
    uint32_t ncur_app = 0;
    struct shell_agent_identity ident;
    struct shell_agent_result res;
    uint32_t nraw = 0, ncur = 0, i, j;
    int focused_seen = 0;
    char rec[SHELL_AGENT_MAX_ID + SHELL_AGENT_MAX_GROUP +
             SHELL_AGENT_MAX_TITLE + SHELL_AGENT_MAX_ID +
             SHELL_AGENT_MAX_TITLE + 96 + 262 +
             SHELL_AGENT_TRAY_PX_LEN + 8 +
             SHELL_AGENT_MAX_TITLE + 16];
    char identity_tip[SHELL_AGENT_MAX_TITLE + 1];
    char profile_tip[SHELL_AGENT_MAX_TITLE + 1];

    memset(&res, 0, sizeof(res));
    res.established = 0;
    if (result)
        *result = res;
    if (!a || !read_fn || !sink_fn)
        return 1;
    a->polls++;
    /* Registry is current-enumeration truth only: a
     * refused poll leaves it empty, kind 11 then
     * refuses fail-closed instead of launching from
     * stale truth. Rebuilt below after validation. */
    a->nlaunch = 0;

    memset(&ident, 0, sizeof(ident));
    if (read_fn(read_ctx, &ident, raw, SHELL_AGENT_MAX_WINS,
                &nraw, raw_tray, SHELL_AGENT_MAX_TRAY,
                &nraw_tray, raw_launch,
                SHELL_AGENT_MAX_LAUNCH,
                &nraw_launch, raw_toast,
                SHELL_AGENT_MAX_TOASTS,
                &nraw_toast, raw_jump,
                SHELL_AGENT_MAX_JUMPS,
                &nraw_jump, raw_assoc,
                SHELL_AGENT_MAX_ASSOCS,
                &nraw_assoc) != 0)
        return 1;
    if (nraw > SHELL_AGENT_MAX_WINS ||
        nraw_tray > SHELL_AGENT_MAX_TRAY ||
        nraw_toast > SHELL_AGENT_MAX_TOASTS ||
        nraw_jump > SHELL_AGENT_MAX_JUMPS ||
        nraw_assoc > SHELL_AGENT_MAX_ASSOCS)
        return 1;
    /* Identity first, established session or nothing:
     * session 0, bad SID, empty profile refuse whole. */
    if (ident.session == 0 || !sid_ok(ident.sid))
        return 1;
    if (sanitize(profile_tip, sizeof(profile_tip),
                 ident.profile, SHELL_AGENT_MAX_TITLE))
        res.clipped++;
    if (profile_tip[0] == '\0')
        return 1;
    {
        int n = snprintf(identity_tip, sizeof(identity_tip),
                         "sid=%s session=%u", ident.sid,
                         ident.session);
        if (n < 0 || (size_t)n >= sizeof(identity_tip))
            return 1; /* identity tip cannot ride svc86 */
    }

    /* Build current set; duplicate hwnd refuses whole. */
    for (i = 0; i < nraw; i++) {
        struct cur_win *c;
        if (raw[i].hwnd == 0)
            return 1;
        for (j = 0; j < i; j++)
            if (raw[j].hwnd == raw[i].hwnd)
                return 1;
        c = &cur[ncur];
        snprintf(c->id, sizeof(c->id), "hwnd:%llu",
                 (unsigned long long)raw[i].hwnd);
        if (sanitize_group(c->group, raw[i].group))
            res.clipped++;
        if (sanitize(c->title, sizeof(c->title),
                     raw[i].title, SHELL_AGENT_MAX_TITLE))
            res.clipped++;
        if (c->title[0] == '\0') {
            res.skipped++;
            continue;
        }
        c->focused = raw[i].focused ? 1u : 0u;
        if (c->focused && focused_seen) {
            c->focused = 0;
            res.focus_cleared++;
        }
        if (c->focused)
            focused_seen = 1;
        c->surface = surface_of(raw[i].hwnd);
        /* Owner/kind exact: top has no owner; owned/
         * popup need a real other owner or the whole
         * poll refuses (never invent parenting). */
        if (raw[i].kind == SHELL_AGENT_KIND_TOP) {
            if (raw[i].owner_hwnd != 0)
                return 1;
            strcpy(c->owner, "-");
            c->kind = SHELL_AGENT_KIND_TOP;
        } else if (raw[i].kind == SHELL_AGENT_KIND_OWNED ||
                   raw[i].kind == SHELL_AGENT_KIND_POPUP) {
            if (raw[i].owner_hwnd == 0 ||
                raw[i].owner_hwnd == raw[i].hwnd)
                return 1;
            snprintf(c->owner, sizeof(c->owner),
                     "hwnd:%llu",
                     (unsigned long long)raw[i].owner_hwnd);
            c->kind = (uint32_t)raw[i].kind;
        } else {
            return 1;
        }
        /* Modal/geometry exact: modal only on owned,
         * geom bounds as svc86 or whole poll refuses
         * (never originate fake placement). */
        if (raw[i].modal && c->kind != SHELL_AGENT_KIND_OWNED)
            return 1;
        c->modal = raw[i].modal ? 1u : 0u;
        /* Grab/minimized exact: grab only on popup or
         * whole poll refuses (never invent grab). */
        if (raw[i].grab && c->kind != SHELL_AGENT_KIND_POPUP)
            return 1;
        c->grab = raw[i].grab ? 1u : 0u;
        c->minimized = raw[i].minimized ? 1u : 0u;
        /* Maximized exact: top only or whole poll
         * refuses (never invent max truth). */
        if (raw[i].maximized &&
            c->kind != SHELL_AGENT_KIND_TOP)
            return 1;
        c->maximized = raw[i].maximized ? 1u : 0u;
        /* Fullscreen exact: top only, never minimized
         * (style-strip + rect==rcMonitor guest truth,
         * 2026-12-25 weave) or whole poll refuses
         * (never invent fs truth). */
        if (raw[i].fullscreen &&
            (c->kind != SHELL_AGENT_KIND_TOP ||
             c->minimized))
            return 1;
        c->fullscreen = raw[i].fullscreen ? 1u : 0u;
        /* Flashing exact: top+unfocused only or whole
         * poll refuses (flashing stops on foreground;
         * never invent attention truth). */
        if (raw[i].flashing &&
            (c->kind != SHELL_AGENT_KIND_TOP ||
             c->focused))
            return 1;
        c->flashing = raw[i].flashing ? 1u : 0u;
        /* Task-button tooltip exact: top windows hover
         * their real full title (sanitized above, trim
         * lead space here; sanitize trimmed trail);
         * owned/popup, empty and lone "-" originate
         * tooltip:- explicit none, never exe/group. */
        c->tooltip[0] = '\0';
        if (c->kind == SHELL_AGENT_KIND_TOP) {
            const char *t = c->title;
            while (*t == ' ')
                t++;
            if (*t && strcmp(t, "-") != 0)
                strcpy(c->tooltip, t);
        }
        c->has_geom = raw[i].has_geom ? 1u : 0u;
        c->gx = raw[i].gx; c->gy = raw[i].gy;
        c->gw = raw[i].gw; c->gh = raw[i].gh;
        if (c->has_geom &&
            (c->gx < -100000 || c->gx > 100000 ||
             c->gy < -100000 || c->gy > 100000 ||
             c->gw < 1 || c->gw > 16384 ||
             c->gh < 1 || c->gh > 16384))
            return 1;
        ncur++;
    }

    /* Tray set exact: real icons only, never markers,
     * owner fields complete or whole poll refuses. */
    for (i = 0; i < nraw_tray; i++) {
        struct shell_agent_tray *t = &cur_tray[ncur_tray];
        const char *s;
        if (strncmp(raw_tray[i].id, "tray:", 5) != 0 ||
            !raw_tray[i].id[5] ||
            strcmp(raw_tray[i].id, "tray:start") == 0 ||
            strcmp(raw_tray[i].id, "tray:identity") == 0 ||
            strcmp(raw_tray[i].id, "tray:profile") == 0)
            return 1;
        for (s = raw_tray[i].id + 5; *s; s++)
            if (!((*s >= 'a' && *s <= 'z') ||
                  (*s >= 'A' && *s <= 'Z') ||
                  (*s >= '0' && *s <= '9') ||
                  *s == '.' || *s == '_' || *s == '-'))
                return 1;
        for (j = 0; j < i; j++)
            if (strcmp(raw_tray[j].id, raw_tray[i].id) == 0)
                return 1;
        /* Icon-ref exact win field-13 or whole poll
         * refuses: empty = none, else 1..256, no
         * lead/trail space, no control, no '|'. */
        {
            const char *ir = raw_tray[i].icon_ref;
            size_t il = strlen(ir), k;
            if (il > 256 ||
                (il && (ir[0] == ' ' ||
                        ir[il - 1] == ' ' ||
                        strcmp(ir, "-") == 0)))
                return 1;
            for (k = 0; k < il; k++)
                if ((unsigned char)ir[k] < 32 ||
                    ir[k] == '|')
                    return 1;
        }
        /* Px exact shape or whole poll refuses:
         * empty = none, else 16:<2048 lower hex>. */
        if (!tray_px_ok(raw_tray[i].px))
            return 1;
        if ((raw_tray[i].hidden != 0 &&
             raw_tray[i].hidden != 1) ||
            raw_tray[i].owner_hwnd == 0 ||
            raw_tray[i].callback == 0 ||
            (raw_tray[i].version != 0 &&
             raw_tray[i].version != 3 &&
             raw_tray[i].version != 4) ||
            (raw_tray[i].version == 4 &&
             raw_tray[i].uid > 0xffffu))
            return 1;
        *t = raw_tray[i];
        if (sanitize(t->tip, sizeof(t->tip),
                     raw_tray[i].tip,
                     SHELL_AGENT_MAX_TITLE))
            res.clipped++;
        /* Tooltip sanitize exact: delimiters/newlines
         * flatten ('|' -> '/', control -> '?'), trim
         * lead/trail space, lone "-" = none (the wire
         * none marker), empty originates tooltip:-. */
        if (sanitize(t->tooltip, sizeof(t->tooltip),
                     raw_tray[i].tooltip,
                     SHELL_AGENT_MAX_TITLE))
            res.clipped++;
        {
            char *s = t->tooltip;
            size_t l = strlen(s);
            while (l && s[l - 1] == ' ')
                s[--l] = '\0';
            while (*s == ' ')
                memmove(s, s + 1, strlen(s));
            if (strcmp(s, "-") == 0)
                s[0] = '\0';
        }
        ncur_tray++;
    }

    /* Launch registry from Start enumeration truth:
     * id derived from target exe basename exact,
     * target must be an absolute drive/UNC path with
     * no control chars or '|' (illegal in Windows
     * filenames), args/workdir printable-or-empty.
     * Bad/conflicting-duplicate/overflow entries skip
     * counted; exact duplicates (user+common Start)
     * dedupe. Never invent a path, never register
     * partial truth. */
    {
        uint32_t nreg = nraw_launch < SHELL_AGENT_MAX_LAUNCH
            ? nraw_launch : SHELL_AGENT_MAX_LAUNCH;
        if (nraw_launch > SHELL_AGENT_MAX_LAUNCH)
            res.launch_skipped +=
                nraw_launch - SHELL_AGENT_MAX_LAUNCH;
        for (i = 0; i < nreg; i++) {
            struct shell_agent_launch *src = &raw_launch[i];
            struct shell_agent_launch ent;
            const char *base, *s;
            int bad = 0, dup = 0;
            size_t tl = strlen(src->target);
            memset(&ent, 0, sizeof(ent));
            if (tl < 4 || tl > SHELL_AGENT_MAX_TARGET ||
                (!((((src->target[0] >= 'A' &&
                      src->target[0] <= 'Z') ||
                     (src->target[0] >= 'a' &&
                      src->target[0] <= 'z')) &&
                    src->target[1] == ':' &&
                    (src->target[2] == '\\' ||
                     src->target[2] == '/'))) &&
                 !(src->target[0] == '\\' &&
                   src->target[1] == '\\')))
                bad = 1;
            for (s = src->target; *s && !bad; s++)
                if ((unsigned char)*s < 0x20 ||
                    (unsigned char)*s > 0x7e || *s == '|')
                    bad = 1;
            for (s = src->args; *s && !bad; s++)
                if ((unsigned char)*s < 0x20 ||
                    (unsigned char)*s > 0x7e)
                    bad = 1;
            for (s = src->workdir; *s && !bad; s++)
                if ((unsigned char)*s < 0x20 ||
                    (unsigned char)*s > 0x7e || *s == '|')
                    bad = 1;
            if (bad) {
                res.launch_skipped++;
                continue;
            }
            base = strrchr(src->target, '\\');
            {
                const char *slash = strrchr(src->target,
                                            '/');
                if (slash && (!base || slash > base))
                    base = slash;
            }
            base = base ? base + 1 : src->target;
            if (!base[0]) {
                res.launch_skipped++;
                continue;
            }
            sanitize_group(ent.id, base);
            /* Catalog grammar exact, unknown never. */
            if (strcmp(ent.id, "unknown") == 0 ||
                !((ent.id[0] >= 'a' && ent.id[0] <= 'z') ||
                  (ent.id[0] >= '0' && ent.id[0] <= '9'))) {
                res.launch_skipped++;
                continue;
            }
            if (sanitize(ent.name, sizeof(ent.name),
                         src->name,
                         SHELL_AGENT_MAX_TITLE))
                res.clipped++;
            strcpy(ent.target, src->target);
            strcpy(ent.args, src->args);
            strcpy(ent.workdir, src->workdir);
            /* Pinned truth exact: flag 0|1, order
             * 0..63 when pinned, else skip counted
             * (never originate a guessed order). */
            if ((src->pinned != 0 && src->pinned != 1) ||
                (src->start != 0 && src->start != 1) ||
                (src->pinned &&
                 src->pin_order >= SHELL_AGENT_MAX_PINS)) {
                res.launch_skipped++;
                continue;
            }
            ent.pinned = src->pinned;
            ent.pin_order = src->pin_order;
            ent.start = src->start;
            /* Explicit AUMID kept only exact shape;
             * bad reads as none, launch truth stands. */
            if (jump_aumid_valid(
                    src->app_user_model_id))
                strcpy(ent.app_user_model_id,
                       src->app_user_model_id);
            for (j = 0; j < a->nlaunch; j++) {
                if (strcmp(a->launch[j].id, ent.id) != 0)
                    continue;
                dup = 1;
                break;
            }
            if (dup) {
                /* Same app in Start + pinned folder:
                 * merge pinned truth into the first
                 * registration when its order is free,
                 * start truth ORs exact; conflicting
                 * duplicate keeps first, counted
                 * either way. */
                if (ent.start)
                    a->launch[j].start = 1;
                /* Start + pinned duplicates: explicit
                 * AUMID fills from whichever shortcut
                 * carries it; first exact value wins,
                 * a conflicting second never replaces
                 * it (mapper ambiguity stays honest). */
                if (!a->launch[j].app_user_model_id[0] &&
                    ent.app_user_model_id[0])
                    strcpy(a->launch[j]
                               .app_user_model_id,
                           ent.app_user_model_id);
                if (ent.pinned && !a->launch[j].pinned) {
                    uint32_t k;
                    int order_free = 1;
                    for (k = 0; k < a->nlaunch; k++)
                        if (a->launch[k].pinned &&
                            a->launch[k].pin_order ==
                                ent.pin_order)
                            order_free = 0;
                    if (order_free) {
                        a->launch[j].pinned = 1;
                        a->launch[j].pin_order =
                            ent.pin_order;
                    }
                }
                res.launch_skipped++;
                continue;
            }
            if (ent.pinned) {
                uint32_t k;
                int order_free = 1;
                for (k = 0; k < a->nlaunch; k++)
                    if (a->launch[k].pinned &&
                        a->launch[k].pin_order ==
                            ent.pin_order)
                        order_free = 0;
                if (!order_free) {
                    res.launch_skipped++;
                    continue;
                }
            }
            a->launch[a->nlaunch++] = ent;
        }
        res.launch_registered = a->nlaunch;
        for (i = 0; i < a->nlaunch; i++)
            if (a->launch[i].pinned)
                res.pins_registered++;
    }

    /* Toast set exact (2026-12-24 guest toast
     * origination): id toast:<slug> host grammar,
     * owner a current top window in this same poll
     * (never a dangling/invented owner), title
     * sanitized + trimmed 1..128, dup refuses whole. */
    for (i = 0; i < nraw_toast; i++) {
        struct shell_agent_toast *t =
            &cur_toast[ncur_toast];
        const char *s;
        int owner_top = 0;
        if (strncmp(raw_toast[i].id, "toast:", 6) != 0 ||
            !((raw_toast[i].id[6] >= 'a' &&
               raw_toast[i].id[6] <= 'z') ||
              (raw_toast[i].id[6] >= '0' &&
               raw_toast[i].id[6] <= '9')))
            return 1;
        for (s = raw_toast[i].id + 7; *s; s++)
            if (!((*s >= 'a' && *s <= 'z') ||
                  (*s >= '0' && *s <= '9') ||
                  *s == '.' || *s == '_' || *s == '-'))
                return 1;
        for (j = 0; j < i; j++)
            if (strcmp(raw_toast[j].id,
                       raw_toast[i].id) == 0)
                return 1;
        if (raw_toast[i].owner_hwnd == 0)
            return 1;
        for (j = 0; j < ncur; j++) {
            char oid[SHELL_AGENT_MAX_ID + 1];
            snprintf(oid, sizeof(oid), "hwnd:%llu",
                     (unsigned long long)
                         raw_toast[i].owner_hwnd);
            if (cur[j].kind == SHELL_AGENT_KIND_TOP &&
                strcmp(cur[j].id, oid) == 0)
                owner_top = 1;
        }
        if (!owner_top)
            return 1;
        *t = raw_toast[i];
        if (sanitize(t->title, sizeof(t->title),
                     raw_toast[i].title,
                     SHELL_AGENT_MAX_TITLE))
            res.clipped++;
        {
            char *s2 = t->title;
            while (*s2 == ' ')
                memmove(s2, s2 + 1, strlen(s2));
        }
        if (t->title[0] == '\0')
            return 1;
        ncur_toast++;
    }
    res.toasts_registered = ncur_toast;

    /* Jump set exact (2026-12-24 Jump List): app
     * catalog grammar, section pinned/recent/custom/task,
     * order 0..15, label/target sanitized + trimmed
     * nonempty, dup key refuses whole poll. */
    for (i = 0; i < nraw_jump; i++) {
        struct shell_agent_jump *jm =
            &cur_jump[ncur_jump];
        const char *s;
        if (!((raw_jump[i].app[0] >= 'a' &&
               raw_jump[i].app[0] <= 'z') ||
              (raw_jump[i].app[0] >= '0' &&
               raw_jump[i].app[0] <= '9')))
            return 1;
        for (s = raw_jump[i].app + 1; *s; s++)
            if (!((*s >= 'a' && *s <= 'z') ||
                  (*s >= '0' && *s <= '9') ||
                  *s == '.' || *s == '_' || *s == '-'))
                return 1;
        if (strcmp(raw_jump[i].section, "pinned") &&
            strcmp(raw_jump[i].section, "recent") &&
            strcmp(raw_jump[i].section, "custom") &&
            strcmp(raw_jump[i].section, "task"))
            return 1;
        if (raw_jump[i].order >= 16)
            return 1;
        for (j = 0; j < i; j++)
            if (strcmp(raw_jump[j].app,
                       raw_jump[i].app) == 0 &&
                strcmp(raw_jump[j].section,
                       raw_jump[i].section) == 0 &&
                raw_jump[j].order == raw_jump[i].order)
                return 1;
        *jm = raw_jump[i];
        if (sanitize(jm->label, sizeof(jm->label),
                     raw_jump[i].label,
                     SHELL_AGENT_MAX_TITLE))
            res.clipped++;
        if (sanitize(jm->target, sizeof(jm->target),
                     raw_jump[i].target, 256))
            res.clipped++;
        {
            char *s2 = jm->label;
            while (*s2 == ' ')
                memmove(s2, s2 + 1, strlen(s2));
            s2 = jm->target;
            while (*s2 == ' ')
                memmove(s2, s2 + 1, strlen(s2));
            while (jm->label[0] &&
                   jm->label[strlen(jm->label) - 1]
                       == ' ')
                jm->label[strlen(jm->label) - 1] = '\0';
            while (jm->target[0] &&
                   jm->target[strlen(jm->target) - 1]
                       == ' ')
                jm->target[strlen(jm->target) - 1]
                    = '\0';
        }
        if (jm->label[0] == '\0' ||
            jm->target[0] == '\0')
            return 1;
        ncur_jump++;
    }
    res.jumps_registered = ncur_jump;

    /* Catalog set from launch registry truth
     * (2026-12-25 catalog live origination): name
     * trimmed nonempty or the entry does not
     * originate (seat bad-name never sent), profile-
     * ref trimmed profile directory exact. */
    {
        char prof[SHELL_AGENT_MAX_TITLE + 1];
        const char *p = profile_tip;
        while (*p == ' ')
            p++;
        strcpy(prof, p);
        for (i = 0; i < a->nlaunch; i++) {
            struct shell_agent_app_prev *ap =
                &cur_app[ncur_app];
            const char *nm = a->launch[i].name;
            while (*nm == ' ')
                nm++;
            if (!*nm)
                continue;
            strcpy(ap->id, a->launch[i].id);
            strcpy(ap->name, nm);
            strcpy(ap->profile, prof);
            ap->start = a->launch[i].start;
            ncur_app++;
        }
    }
    res.apps_registered = ncur_app;

    /* Assoc set exact seat grammar (2026-12-25 assoc
     * live origination): app/ext slugs, enabled 0|1,
     * mime type/subtype, dup key refuses whole;
     * enabled naming an app outside the current
     * catalog refuses whole (seat stale-app), disabled
     * may name none. Validated before any record
     * sends, like every other set. */
    for (i = 0; i < nraw_assoc; i++) {
        struct shell_agent_assoc *as =
            &cur_assoc[ncur_assoc];
        const char *s;
        const char *slash;
        int app_present = 0;
        if (!((raw_assoc[i].app[0] >= 'a' &&
               raw_assoc[i].app[0] <= 'z') ||
              (raw_assoc[i].app[0] >= '0' &&
               raw_assoc[i].app[0] <= '9')))
            return 1;
        for (s = raw_assoc[i].app + 1; *s; s++)
            if (!((*s >= 'a' && *s <= 'z') ||
                  (*s >= '0' && *s <= '9') ||
                  *s == '.' || *s == '_' || *s == '-'))
                return 1;
        if (!((raw_assoc[i].ext[0] >= 'a' &&
               raw_assoc[i].ext[0] <= 'z') ||
              (raw_assoc[i].ext[0] >= '0' &&
               raw_assoc[i].ext[0] <= '9')))
            return 1;
        for (s = raw_assoc[i].ext + 1; *s; s++)
            if (!((*s >= 'a' && *s <= 'z') ||
                  (*s >= '0' && *s <= '9') ||
                  *s == '.' || *s == '_' ||
                  *s == '+' || *s == '-'))
                return 1;
        if (raw_assoc[i].enabled != 0 &&
            raw_assoc[i].enabled != 1)
            return 1;
        slash = strchr(raw_assoc[i].mime, '/');
        if (!slash || slash == raw_assoc[i].mime ||
            !slash[1] || strchr(slash + 1, '/'))
            return 1;
        for (s = raw_assoc[i].mime; *s; s++) {
            if (s == slash)
                continue;
            if (s == raw_assoc[i].mime ||
                s == slash + 1) {
                if (!((*s >= 'a' && *s <= 'z') ||
                      (*s >= '0' && *s <= '9')))
                    return 1;
            } else if (!((*s >= 'a' && *s <= 'z') ||
                         (*s >= '0' && *s <= '9') ||
                         *s == '.' || *s == '+' ||
                         *s == '-'))
                return 1;
        }
        for (j = 0; j < i; j++)
            if (strcmp(raw_assoc[j].app,
                       raw_assoc[i].app) == 0 &&
                strcmp(raw_assoc[j].ext,
                       raw_assoc[i].ext) == 0)
                return 1;
        for (j = 0; j < ncur_app; j++)
            if (strcmp(cur_app[j].id,
                       raw_assoc[i].app) == 0)
                app_present = 1;
        if (raw_assoc[i].enabled && !app_present)
            return 1;
        *as = raw_assoc[i];
        ncur_assoc++;
    }
    res.assocs_registered = ncur_assoc;

    /* Jump-remove gone first (profile truth, no
     * window dependency; markers already in seat
     * truth from the poll that added them). */
    i = 0;
    while (i < a->nprev_jump) {
        int keep = 0;
        for (j = 0; j < ncur_jump; j++)
            if (strcmp(cur_jump[j].app,
                       a->prev_jump[i].app) == 0 &&
                strcmp(cur_jump[j].section,
                       a->prev_jump[i].section) == 0 &&
                cur_jump[j].order ==
                    a->prev_jump[i].order) {
                keep = 1;
                break;
            }
        if (keep) { i++; continue; }
        snprintf(rec, sizeof(rec),
                 "jump-remove|%.64s|%.7s|%u",
                 a->prev_jump[i].app,
                 a->prev_jump[i].section,
                 a->prev_jump[i].order);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
            if (rc != 1) {
                if (result) *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        if (i + 1 < a->nprev_jump)
            memmove(&a->prev_jump[i],
                &a->prev_jump[i + 1],
                (a->nprev_jump - i - 1) *
                    sizeof(a->prev_jump[0]));
        a->nprev_jump--;
    }

    /* Toast-remove gone first: before win-remove, so
     * an owner closing in the same poll never leaves
     * a dangling toast owner in seat truth. */
    i = 0;
    while (i < a->nprev_toast) {
        int keep = 0;
        for (j = 0; j < ncur_toast; j++)
            if (strcmp(cur_toast[j].id,
                       a->prev_toast[i].id) == 0) {
                keep = 1;
                break;
            }
        if (keep) { i++; continue; }
        snprintf(rec, sizeof(rec), "toast-remove|%.64s",
                 a->prev_toast[i].id);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
            if (rc != 1) {
                if (result) *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        if (i + 1 < a->nprev_toast)
            memmove(&a->prev_toast[i],
                &a->prev_toast[i + 1],
                (a->nprev_toast - i - 1) *
                    sizeof(a->prev_toast[0]));
        a->nprev_toast--;
    }

    /* Focus flip origination (2026-12-25 weave):
     * relevance plain -- seat ring owns shared truth
     * both faces paint into, one taskbar; svc86 now
     * accepts guest focus|id on all three faces, but
     * this agent still originated a focus-only change
     * as win-remove+win pairs, tearing down and
     * re-adding both windows (and their pending
     * intents/toasts cascade) for a pressed-state
     * flip. When the window set is identical and
     * every field except focused matches prev, with
     * exactly one cur focused window that is not
     * minimized/flashing (seat focus| clears both on
     * the target, so originating it otherwise would
     * diverge seat truth from prev), originate one
     * focus|id and fold focused into prev; the
     * remove/add loops below then keep every window.
     * Focus lost (none focused) or any other field
     * changed falls through to remove+add exact.
     * Refusal leaves prev untouched, next poll
     * retries from last accepted truth. */
    if (ncur > 0 && ncur == a->nprev) {
        int flip = -1, ok = 1;
        for (j = 0; j < ncur && ok; j++) {
            int p = prev_find(a, cur[j].id);
            if (p < 0 ||
                strcmp(cur[j].group,
                       a->prev[p].group) != 0 ||
                strcmp(cur[j].title,
                       a->prev[p].title) != 0 ||
                cur[j].surface != a->prev[p].surface ||
                strcmp(cur[j].owner,
                       a->prev[p].owner) != 0 ||
                cur[j].kind != a->prev[p].kind ||
                cur[j].modal != a->prev[p].modal ||
                cur[j].grab != a->prev[p].grab ||
                cur[j].minimized !=
                    a->prev[p].minimized ||
                cur[j].maximized !=
                    a->prev[p].maximized ||
                cur[j].fullscreen !=
                    a->prev[p].fullscreen ||
                cur[j].flashing != a->prev[p].flashing ||
                strcmp(cur[j].tooltip,
                       a->prev[p].tooltip) != 0 ||
                cur[j].has_geom != a->prev[p].has_geom ||
                (cur[j].has_geom &&
                 (cur[j].gx != a->prev[p].gx ||
                  cur[j].gy != a->prev[p].gy ||
                  cur[j].gw != a->prev[p].gw ||
                  cur[j].gh != a->prev[p].gh)))
                ok = 0;
            else if (cur[j].focused) {
                if (flip >= 0 || cur[j].minimized ||
                    cur[j].flashing)
                    ok = 0;
                else
                    flip = (int)j;
            }
        }
        if (ok && flip >= 0) {
            int p = prev_find(a, cur[flip].id);
            int differs = !a->prev[p].focused;
            for (i = 0; i < a->nprev && !differs; i++)
                if (a->prev[i].focused &&
                    strcmp(a->prev[i].id,
                           cur[flip].id) != 0)
                    differs = 1;
            if (differs) {
                int rc;
                snprintf(rec, sizeof(rec), "focus|%.64s",
                         cur[flip].id);
                rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
                if (rc != 1) {
                    if (result)
                        *result = res;
                    return rc == 0 ? 2 : -1;
                }
                for (i = 0; i < a->nprev; i++)
                    a->prev[i].focused =
                        strcmp(a->prev[i].id,
                               cur[flip].id) == 0;
            }
        }
    }

    /* Maximize flip origination (2026-12-25 weave):
     * relevance plain -- seat ring owns shared truth
     * both faces paint into, one taskbar; svc86
     * accepts guest maximize|id / unmaximize|id on
     * all three faces, but this agent still
     * originated a maximized-only change as
     * win-remove+win, tearing the window down (and
     * its pending intents/toasts cascade) for a max=
     * flip. When the window set is identical and
     * every field except maximized matches prev,
     * originate one maximize|id / unmaximize|id per
     * differing top window and fold maximized into
     * prev; the remove/add loops below then keep
     * every window. A maximize target that is
     * minimized (seat refuses already-minimized),
     * a non-top flip (not-task-window), or any
     * other field changed (geometry included, so
     * seat geom truth never goes stale) falls
     * through to remove+add exact. Refusal mid-way
     * keeps already-accepted flips folded, next
     * poll retries the remainder. */
    if (ncur > 0 && ncur == a->nprev) {
        uint32_t flips[SHELL_AGENT_MAX_WINS];
        uint32_t nflip = 0;
        int ok = 1;
        for (j = 0; j < ncur && ok; j++) {
            int p = prev_find(a, cur[j].id);
            if (p < 0 ||
                strcmp(cur[j].group,
                       a->prev[p].group) != 0 ||
                strcmp(cur[j].title,
                       a->prev[p].title) != 0 ||
                cur[j].focused != a->prev[p].focused ||
                cur[j].surface != a->prev[p].surface ||
                strcmp(cur[j].owner,
                       a->prev[p].owner) != 0 ||
                cur[j].kind != a->prev[p].kind ||
                cur[j].modal != a->prev[p].modal ||
                cur[j].grab != a->prev[p].grab ||
                cur[j].minimized !=
                    a->prev[p].minimized ||
                cur[j].fullscreen !=
                    a->prev[p].fullscreen ||
                cur[j].flashing != a->prev[p].flashing ||
                strcmp(cur[j].tooltip,
                       a->prev[p].tooltip) != 0 ||
                cur[j].has_geom != a->prev[p].has_geom ||
                (cur[j].has_geom &&
                 (cur[j].gx != a->prev[p].gx ||
                  cur[j].gy != a->prev[p].gy ||
                  cur[j].gw != a->prev[p].gw ||
                  cur[j].gh != a->prev[p].gh)))
                ok = 0;
            else if (cur[j].maximized !=
                     a->prev[p].maximized) {
                if (cur[j].kind !=
                        SHELL_AGENT_KIND_TOP ||
                    (cur[j].maximized &&
                     cur[j].minimized))
                    ok = 0;
                else
                    flips[nflip++] = j;
            }
        }
        if (ok) {
            uint32_t k;
            for (k = 0; k < nflip; k++) {
                int p, rc;
                j = flips[k];
                p = prev_find(a, cur[j].id);
                snprintf(rec, sizeof(rec), "%s|%.64s",
                         cur[j].maximized
                             ? "maximize"
                             : "unmaximize",
                         cur[j].id);
                rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
                if (rc != 1) {
                    if (result)
                        *result = res;
                    return rc == 0 ? 2 : -1;
                }
                a->prev[p].maximized =
                    cur[j].maximized;
            }
        }
    }

    /* Fullscreen flip origination (2026-12-25 weave):
     * relevance plain -- seat ring owns shared window
     * truth both faces paint into (windows, focus,
     * taskbar, clipboard, files, profile, input), one
     * root/session/shell/profile; host kind14/15 could
     * ask the guest to strip style to rcMonitor, but a
     * guest window going fullscreen itself never told
     * the host presenter. Mirror the maximize flip
     * exact: window set identical and every field
     * except fullscreen matches prev, originate one
     * fullscreen|id / unfullscreen|id per differing
     * top window and fold fullscreen into prev; the
     * remove/add loops below then keep every window.
     * A fullscreen target minimized (seat refuses
     * already-minimized), a non-top flip
     * (not-task-window), or any other field changed
     * (geometry included, so the usual rect-to-monitor
     * entry falls through to win-remove+win carrying
     * |fs:1 exact, seat geom truth never stale)
     * falls through to remove+add exact. Refusal
     * mid-way keeps already-accepted flips folded,
     * next poll retries the remainder. */
    if (ncur > 0 && ncur == a->nprev) {
        uint32_t flips[SHELL_AGENT_MAX_WINS];
        uint32_t nflip = 0;
        int ok = 1;
        for (j = 0; j < ncur && ok; j++) {
            int p = prev_find(a, cur[j].id);
            if (p < 0 ||
                strcmp(cur[j].group,
                       a->prev[p].group) != 0 ||
                strcmp(cur[j].title,
                       a->prev[p].title) != 0 ||
                cur[j].focused != a->prev[p].focused ||
                cur[j].surface != a->prev[p].surface ||
                strcmp(cur[j].owner,
                       a->prev[p].owner) != 0 ||
                cur[j].kind != a->prev[p].kind ||
                cur[j].modal != a->prev[p].modal ||
                cur[j].grab != a->prev[p].grab ||
                cur[j].minimized !=
                    a->prev[p].minimized ||
                cur[j].maximized !=
                    a->prev[p].maximized ||
                cur[j].flashing != a->prev[p].flashing ||
                strcmp(cur[j].tooltip,
                       a->prev[p].tooltip) != 0 ||
                cur[j].has_geom != a->prev[p].has_geom ||
                (cur[j].has_geom &&
                 (cur[j].gx != a->prev[p].gx ||
                  cur[j].gy != a->prev[p].gy ||
                  cur[j].gw != a->prev[p].gw ||
                  cur[j].gh != a->prev[p].gh)))
                ok = 0;
            else if (cur[j].fullscreen !=
                     a->prev[p].fullscreen) {
                if (cur[j].kind !=
                        SHELL_AGENT_KIND_TOP ||
                    (cur[j].fullscreen &&
                     cur[j].minimized))
                    ok = 0;
                else
                    flips[nflip++] = j;
            }
        }
        if (ok) {
            uint32_t k;
            for (k = 0; k < nflip; k++) {
                int p, rc;
                j = flips[k];
                p = prev_find(a, cur[j].id);
                snprintf(rec, sizeof(rec), "%s|%.64s",
                         cur[j].fullscreen
                             ? "fullscreen"
                             : "unfullscreen",
                         cur[j].id);
                rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
                if (rc != 1) {
                    if (result)
                        *result = res;
                    return rc == 0 ? 2 : -1;
                }
                a->prev[p].fullscreen =
                    cur[j].fullscreen;
            }
        }
    }

    /* Minimize flip origination (2026-12-25 weave):
     * relevance plain -- seat ring owns shared truth
     * both faces paint into, one taskbar; svc86
     * accepts guest minimize|id / restore|id on all
     * three faces (no kind/already refusal, sets
     * minimized only), but this agent still
     * originated a minimized-only change as
     * win-remove+win, tearing the window down (and
     * its pending intents/toasts cascade) for a min=
     * flip. When the window set is identical and
     * every field except minimized matches prev,
     * originate one minimize|id / restore|id per
     * differing window and fold minimized into
     * prev; the remove/add loops below then keep
     * every window. Any other field changed
     * (geometry/focused included, so seat truth
     * never goes stale) falls through to
     * remove+add exact. Refusal mid-way keeps
     * already-accepted flips folded, next poll
     * retries the remainder. */
    if (ncur > 0 && ncur == a->nprev) {
        uint32_t flips[SHELL_AGENT_MAX_WINS];
        uint32_t nflip = 0;
        int ok = 1;
        for (j = 0; j < ncur && ok; j++) {
            int p = prev_find(a, cur[j].id);
            if (p < 0 ||
                strcmp(cur[j].group,
                       a->prev[p].group) != 0 ||
                strcmp(cur[j].title,
                       a->prev[p].title) != 0 ||
                cur[j].focused != a->prev[p].focused ||
                cur[j].surface != a->prev[p].surface ||
                strcmp(cur[j].owner,
                       a->prev[p].owner) != 0 ||
                cur[j].kind != a->prev[p].kind ||
                cur[j].modal != a->prev[p].modal ||
                cur[j].grab != a->prev[p].grab ||
                cur[j].maximized !=
                    a->prev[p].maximized ||
                cur[j].fullscreen !=
                    a->prev[p].fullscreen ||
                cur[j].flashing != a->prev[p].flashing ||
                strcmp(cur[j].tooltip,
                       a->prev[p].tooltip) != 0 ||
                cur[j].has_geom != a->prev[p].has_geom ||
                (cur[j].has_geom &&
                 (cur[j].gx != a->prev[p].gx ||
                  cur[j].gy != a->prev[p].gy ||
                  cur[j].gw != a->prev[p].gw ||
                  cur[j].gh != a->prev[p].gh)))
                ok = 0;
            else if (cur[j].minimized !=
                     a->prev[p].minimized)
                flips[nflip++] = j;
        }
        if (ok) {
            uint32_t k;
            for (k = 0; k < nflip; k++) {
                int p, rc;
                j = flips[k];
                p = prev_find(a, cur[j].id);
                snprintf(rec, sizeof(rec), "%s|%.64s",
                         cur[j].minimized
                             ? "minimize"
                             : "restore",
                         cur[j].id);
                rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
                if (rc != 1) {
                    if (result)
                        *result = res;
                    return rc == 0 ? 2 : -1;
                }
                a->prev[p].minimized =
                    cur[j].minimized;
            }
        }
    }

    /* win-remove: gone or changed (no win-update verb). */
    i = 0;
    while (i < a->nprev) {
        int keep = 0;
        for (j = 0; j < ncur; j++) {
            if (strcmp(cur[j].id, a->prev[i].id) == 0 &&
                strcmp(cur[j].group, a->prev[i].group) == 0 &&
                strcmp(cur[j].title, a->prev[i].title) == 0 &&
                cur[j].focused == a->prev[i].focused &&
                cur[j].surface == a->prev[i].surface &&
                strcmp(cur[j].owner, a->prev[i].owner) == 0 &&
                cur[j].kind == a->prev[i].kind &&
                cur[j].modal == a->prev[i].modal &&
                cur[j].grab == a->prev[i].grab &&
                cur[j].minimized == a->prev[i].minimized &&
                cur[j].maximized == a->prev[i].maximized &&
                cur[j].fullscreen ==
                    a->prev[i].fullscreen &&
                cur[j].flashing == a->prev[i].flashing &&
                strcmp(cur[j].tooltip,
                       a->prev[i].tooltip) == 0 &&
                cur[j].has_geom == a->prev[i].has_geom &&
                (!cur[j].has_geom ||
                 (cur[j].gx == a->prev[i].gx &&
                  cur[j].gy == a->prev[i].gy &&
                  cur[j].gw == a->prev[i].gw &&
                  cur[j].gh == a->prev[i].gh))) {
                keep = 1;
                break;
            }
        }
        if (keep) {
            i++;
            continue;
        }
        snprintf(rec, sizeof(rec), "win-remove|%.64s",
                 a->prev[i].id);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
            if (rc != 1) {
                if (result)
                    *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        prev_remove_at(a, i);
    }

    /* win: new or changed. */
    for (j = 0; j < ncur; j++) {
        int rc;
        if (prev_find(a, cur[j].id) >= 0)
            continue;
        if (cur[j].grab || cur[j].minimized ||
            cur[j].maximized || cur[j].flashing ||
            cur[j].fullscreen) {
            /* 13-field grab/min/max, 14-field plus
             * |flash:1 attention truth exact, 15-field
             * plus |flash:0|1|fs:0|1 fullscreen truth
             * exact (2026-12-25 weave, fs field after
             * flash positional), geom or "-" exact,
             * never dropped. */
            char geombuf[48];
            char fsbuf[24];
            if (cur[j].has_geom)
                snprintf(geombuf, sizeof(geombuf),
                         "%d,%d,%u,%u", (int)cur[j].gx,
                         (int)cur[j].gy, cur[j].gw,
                         cur[j].gh);
            else
                strcpy(geombuf, "-");
            if (cur[j].fullscreen)
                snprintf(fsbuf, sizeof(fsbuf),
                         "|flash:%u|fs:1",
                         cur[j].flashing);
            else
                snprintf(fsbuf, sizeof(fsbuf), "%s",
                         cur[j].flashing
                             ? "|flash:1" : "");
            snprintf(rec, sizeof(rec),
                     "win|%.64s|%.32s|%.128s|%u|%u|%.64s|%s"
                     "|%u|%s|%u|%u|max:%u%s",
                     cur[j].id, cur[j].group, cur[j].title,
                     cur[j].focused, cur[j].surface,
                     cur[j].owner,
                     cur[j].kind == SHELL_AGENT_KIND_OWNED
                         ? "owned"
                     : cur[j].kind == SHELL_AGENT_KIND_POPUP
                         ? "popup" : "top",
                     cur[j].modal, geombuf,
                     cur[j].grab, cur[j].minimized,
                     cur[j].maximized, fsbuf);
        } else if (cur[j].kind == SHELL_AGENT_KIND_TOP &&
            !cur[j].has_geom)
            snprintf(rec, sizeof(rec),
                     "win|%.64s|%.32s|%.128s|%u|%u",
                     cur[j].id, cur[j].group, cur[j].title,
                     cur[j].focused, cur[j].surface);
        else if (!cur[j].modal && !cur[j].has_geom)
            snprintf(rec, sizeof(rec),
                     "win|%.64s|%.32s|%.128s|%u|%u|%.64s|%s",
                     cur[j].id, cur[j].group, cur[j].title,
                     cur[j].focused, cur[j].surface,
                     cur[j].owner,
                     cur[j].kind == SHELL_AGENT_KIND_OWNED
                         ? "owned" : "popup");
        else if (cur[j].has_geom)
            snprintf(rec, sizeof(rec),
                     "win|%.64s|%.32s|%.128s|%u|%u|%.64s|%s"
                     "|%u|%d,%d,%u,%u",
                     cur[j].id, cur[j].group, cur[j].title,
                     cur[j].focused, cur[j].surface,
                     cur[j].owner,
                     cur[j].kind == SHELL_AGENT_KIND_OWNED
                         ? "owned"
                     : cur[j].kind == SHELL_AGENT_KIND_POPUP
                         ? "popup" : "top",
                     cur[j].modal,
                     (int)cur[j].gx, (int)cur[j].gy,
                     cur[j].gw, cur[j].gh);
        else
            snprintf(rec, sizeof(rec),
                     "win|%.64s|%.32s|%.128s|%u|%u|%.64s|%s"
                     "|%u|-",
                     cur[j].id, cur[j].group, cur[j].title,
                     cur[j].focused, cur[j].surface,
                     cur[j].owner,
                     cur[j].kind == SHELL_AGENT_KIND_OWNED
                         ? "owned" : "popup",
                     cur[j].modal);
        /* Always carry trailing tooltip (tray shape):
         * change/clear updates exact, never stale. */
        {
            size_t rl = strlen(rec);
            snprintf(rec + rl, sizeof(rec) - rl,
                     "|tooltip:%.128s",
                     cur[j].tooltip[0]
                         ? cur[j].tooltip : "-");
        }
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result)
                *result = res;
            return rc == 0 ? 2 : -1;
        }
        strcpy(a->prev[a->nprev].id, cur[j].id);
        strcpy(a->prev[a->nprev].group, cur[j].group);
        strcpy(a->prev[a->nprev].title, cur[j].title);
        a->prev[a->nprev].focused = cur[j].focused;
        a->prev[a->nprev].surface = cur[j].surface;
        strcpy(a->prev[a->nprev].owner, cur[j].owner);
        a->prev[a->nprev].kind = cur[j].kind;
        a->prev[a->nprev].modal = cur[j].modal;
        a->prev[a->nprev].grab = cur[j].grab;
        a->prev[a->nprev].minimized = cur[j].minimized;
        a->prev[a->nprev].maximized = cur[j].maximized;
        a->prev[a->nprev].fullscreen =
            cur[j].fullscreen;
        a->prev[a->nprev].flashing = cur[j].flashing;
        strcpy(a->prev[a->nprev].tooltip, cur[j].tooltip);
        a->prev[a->nprev].has_geom = cur[j].has_geom;
        a->prev[a->nprev].gx = cur[j].gx;
        a->prev[a->nprev].gy = cur[j].gy;
        a->prev[a->nprev].gw = cur[j].gw;
        a->prev[a->nprev].gh = cur[j].gh;
        a->nprev++;
    }

    /* Real tray icons: remove gone, add new, update
     * changed tip/owner (owner suffix always carried). */
    i = 0;
    while (i < a->nprev_tray) {
        int keep = 0;
        for (j = 0; j < ncur_tray; j++)
            if (strcmp(cur_tray[j].id,
                       a->prev_tray[i].id) == 0) {
                keep = 1;
                break;
            }
        if (keep) { i++; continue; }
        snprintf(rec, sizeof(rec), "tray-remove|%.64s",
                 a->prev_tray[i].id);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
            if (rc != 1) {
                if (result) *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        if (i + 1 < a->nprev_tray)
            memmove(&a->prev_tray[i], &a->prev_tray[i + 1],
                (a->nprev_tray - i - 1) *
                    sizeof(a->prev_tray[0]));
        a->nprev_tray--;
    }
    for (j = 0; j < ncur_tray; j++) {
        int at = -1, rc;
        for (i = 0; i < a->nprev_tray; i++)
            if (strcmp(a->prev_tray[i].id,
                       cur_tray[j].id) == 0)
                at = (int)i;
        if (at >= 0 &&
            strcmp(a->prev_tray[at].tip,
                   cur_tray[j].tip) == 0 &&
            a->prev_tray[at].owner_hwnd ==
                cur_tray[j].owner_hwnd &&
            a->prev_tray[at].uid == cur_tray[j].uid &&
            a->prev_tray[at].callback ==
                cur_tray[j].callback &&
            a->prev_tray[at].version ==
                cur_tray[j].version &&
            a->prev_tray[at].hidden ==
                cur_tray[j].hidden &&
            strcmp(a->prev_tray[at].icon_ref,
                   cur_tray[j].icon_ref) == 0 &&
            strcmp(a->prev_tray[at].px,
                   cur_tray[j].px) == 0 &&
            strcmp(a->prev_tray[at].tooltip,
                   cur_tray[j].tooltip) == 0)
            continue;
        snprintf(rec, sizeof(rec),
                 "%s|%.64s|%.128s|hwnd:%llu|uid:%u|cb:%u"
                 "|ver:%u|hidden:%u|icon:%.256s"
                 "|px:%.2051s|tooltip:%.128s",
                 at >= 0 ? "tray-update" : "tray-add",
                 cur_tray[j].id, cur_tray[j].tip,
                 (unsigned long long)
                     cur_tray[j].owner_hwnd,
                 cur_tray[j].uid, cur_tray[j].callback,
                 cur_tray[j].version,
                 cur_tray[j].hidden ? 1u : 0u,
                 cur_tray[j].icon_ref[0]
                     ? cur_tray[j].icon_ref : "-",
                 cur_tray[j].px[0]
                     ? cur_tray[j].px : "-",
                 cur_tray[j].tooltip[0]
                     ? cur_tray[j].tooltip : "-");
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result) *result = res;
            return rc == 0 ? 2 : -1;
        }
        if (at >= 0)
            a->prev_tray[at] = cur_tray[j];
        else
            a->prev_tray[a->nprev_tray++] = cur_tray[j];
    }

    /* Reserved tray markers: start / identity / profile. */
    {
        struct marker {
            const char *id;
            const char *tip; /* NULL = must be absent */
            int *present;
            char *prev_tip;
        } markers[3];
        markers[0].id = "tray:start";
        markers[0].tip = ident.start_present ? "Start" : NULL;
        markers[0].present = &a->start_present;
        markers[0].prev_tip = NULL;
        markers[1].id = "tray:identity";
        markers[1].tip = identity_tip;
        markers[1].present = &a->identity_present;
        markers[1].prev_tip = a->identity_tip;
        markers[2].id = "tray:profile";
        markers[2].tip = profile_tip;
        markers[2].present = &a->profile_present;
        markers[2].prev_tip = a->profile_tip;
        for (i = 0; i < 3; i++) {
            struct marker *m = &markers[i];
            int rc;
            if (!m->tip && !*m->present)
                continue;
            if (!m->tip) {
                snprintf(rec, sizeof(rec), "tray-remove|%.64s",
                         m->id);
            } else if (!*m->present) {
                snprintf(rec, sizeof(rec), "tray-add|%.64s|%.128s",
                         m->id, m->tip);
            } else if (m->prev_tip &&
                       strcmp(m->prev_tip, m->tip) != 0) {
                snprintf(rec, sizeof(rec),
                         "tray-update|%.64s|%.128s", m->id, m->tip);
            } else {
                continue; /* already exact */
            }
            rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
            if (rc != 1) {
                if (result)
                    *result = res;
                return rc == 0 ? 2 : -1;
            }
            *m->present = m->tip != NULL;
            if (m->prev_tip && m->tip)
                strcpy(m->prev_tip, m->tip);
        }
    }

    /* Pinned truth diff (2026-12-24): markers above
     * already carry SID/session/profile, so pins
     * never originate without identity in the same
     * poll. Remove gone, add new, update order. */
    i = 0;
    while (i < a->nprev_pin) {
        int keep = 0;
        for (j = 0; j < a->nlaunch; j++)
            if (a->launch[j].pinned &&
                strcmp(a->launch[j].id,
                       a->prev_pin[i].id) == 0) {
                keep = 1;
                break;
            }
        if (keep) { i++; continue; }
        snprintf(rec, sizeof(rec), "pin-remove|%.64s",
                 a->prev_pin[i].id);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
            if (rc != 1) {
                if (result) *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        if (i + 1 < a->nprev_pin)
            memmove(&a->prev_pin[i], &a->prev_pin[i + 1],
                (a->nprev_pin - i - 1) *
                    sizeof(a->prev_pin[0]));
        a->nprev_pin--;
    }
    for (j = 0; j < a->nlaunch; j++) {
        int at = -1, rc;
        if (!a->launch[j].pinned)
            continue;
        for (i = 0; i < a->nprev_pin; i++)
            if (strcmp(a->prev_pin[i].id,
                       a->launch[j].id) == 0)
                at = (int)i;
        if (at >= 0 &&
            a->prev_pin[at].order ==
                a->launch[j].pin_order)
            continue;
        snprintf(rec, sizeof(rec), "%s|%.64s|%u",
                 at >= 0 ? "pin-update" : "pin-add",
                 a->launch[j].id,
                 a->launch[j].pin_order);
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result) *result = res;
            return rc == 0 ? 2 : -1;
        }
        if (at >= 0) {
            a->prev_pin[at].order =
                a->launch[j].pin_order;
        } else {
            strcpy(a->prev_pin[a->nprev_pin].id,
                   a->launch[j].id);
            a->prev_pin[a->nprev_pin].order =
                a->launch[j].pin_order;
            a->nprev_pin++;
        }
    }

    /* Catalog+assoc diff (2026-12-25): relevance
     * plain -- seat ring owns shared truth both faces
     * paint into, one catalog; svc86 accepted guest
     * app|/assoc| on all three faces but this agent
     * never originated them, so host Start painted a
     * list the guest never said. After markers + pins
     * in the same poll: assoc-remove gone first,
     * app-remove gone (seat cascades its assocs,
     * prev_assoc mirrors the cascade exact, a cur
     * disabled assoc naming the gone app re-adds
     * below), app add/update, assoc add/update.
     * Re-add updates in place both sides, unchanged
     * originates nothing, refusal stops at that
     * record and prev keeps last accepted truth. */
    i = 0;
    while (i < a->nprev_assoc) {
        int keep = 0;
        for (j = 0; j < ncur_assoc; j++)
            if (strcmp(cur_assoc[j].app,
                       a->prev_assoc[i].app) == 0 &&
                strcmp(cur_assoc[j].ext,
                       a->prev_assoc[i].ext) == 0) {
                keep = 1;
                break;
            }
        if (keep) { i++; continue; }
        snprintf(rec, sizeof(rec),
                 "assoc-remove|%.64s|%.32s",
                 a->prev_assoc[i].app,
                 a->prev_assoc[i].ext);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
            if (rc != 1) {
                if (result) *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        if (i + 1 < a->nprev_assoc)
            memmove(&a->prev_assoc[i],
                &a->prev_assoc[i + 1],
                (a->nprev_assoc - i - 1) *
                    sizeof(a->prev_assoc[0]));
        a->nprev_assoc--;
    }
    i = 0;
    while (i < a->nprev_app) {
        int keep = 0;
        uint32_t k = 0;
        for (j = 0; j < ncur_app; j++)
            if (strcmp(cur_app[j].id,
                       a->prev_app[i].id) == 0) {
                keep = 1;
                break;
            }
        if (keep) { i++; continue; }
        snprintf(rec, sizeof(rec), "app-remove|%.64s",
                 a->prev_app[i].id);
        {
            int rc = send_rec(a, sink_fn, sink_ctx, rec,
                              &res);
            if (rc != 1) {
                if (result) *result = res;
                return rc == 0 ? 2 : -1;
            }
        }
        /* Seat cascade exact: assocs naming the gone
         * app left seat truth with it. */
        while (k < a->nprev_assoc) {
            if (strcmp(a->prev_assoc[k].app,
                       a->prev_app[i].id) == 0) {
                if (k + 1 < a->nprev_assoc)
                    memmove(&a->prev_assoc[k],
                        &a->prev_assoc[k + 1],
                        (a->nprev_assoc - k - 1) *
                            sizeof(a->prev_assoc[0]));
                a->nprev_assoc--;
            } else
                k++;
        }
        if (i + 1 < a->nprev_app)
            memmove(&a->prev_app[i],
                &a->prev_app[i + 1],
                (a->nprev_app - i - 1) *
                    sizeof(a->prev_app[0]));
        a->nprev_app--;
    }
    for (j = 0; j < ncur_app; j++) {
        int at = -1, rc;
        for (i = 0; i < a->nprev_app; i++)
            if (strcmp(a->prev_app[i].id,
                       cur_app[j].id) == 0)
                at = (int)i;
        if (at >= 0 &&
            strcmp(a->prev_app[at].name,
                   cur_app[j].name) == 0 &&
            strcmp(a->prev_app[at].profile,
                   cur_app[j].profile) == 0 &&
            a->prev_app[at].start == cur_app[j].start)
            continue;
        snprintf(rec, sizeof(rec),
                 "app|%.64s|%.128s|%.64s|-|guest|guest|"
                 "%.128s|save:%.64s|%d",
                 cur_app[j].id, cur_app[j].name,
                 cur_app[j].id, cur_app[j].profile,
                 cur_app[j].id, cur_app[j].start);
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result) *result = res;
            return rc == 0 ? 2 : -1;
        }
        if (at >= 0)
            a->prev_app[at] = cur_app[j];
        else
            a->prev_app[a->nprev_app++] = cur_app[j];
    }
    for (j = 0; j < ncur_assoc; j++) {
        int at = -1, rc;
        for (i = 0; i < a->nprev_assoc; i++)
            if (strcmp(a->prev_assoc[i].app,
                       cur_assoc[j].app) == 0 &&
                strcmp(a->prev_assoc[i].ext,
                       cur_assoc[j].ext) == 0)
                at = (int)i;
        if (at >= 0 &&
            a->prev_assoc[at].prio ==
                cur_assoc[j].prio &&
            a->prev_assoc[at].enabled ==
                cur_assoc[j].enabled &&
            strcmp(a->prev_assoc[at].mime,
                   cur_assoc[j].mime) == 0)
            continue;
        snprintf(rec, sizeof(rec),
                 "assoc|%.64s|%.32s|%d|%d|%.128s",
                 cur_assoc[j].app, cur_assoc[j].ext,
                 (int)cur_assoc[j].prio,
                 cur_assoc[j].enabled,
                 cur_assoc[j].mime);
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result) *result = res;
            return rc == 0 ? 2 : -1;
        }
        if (at >= 0)
            a->prev_assoc[at] = cur_assoc[j];
        else
            a->prev_assoc[a->nprev_assoc++] =
                cur_assoc[j];
    }

    /* Toast-add new / re-add changed (2026-12-24):
     * after windows + identity/profile markers + pins
     * in the same poll, exact host grammar; re-add
     * updates owner/title in place, stack position
     * kept both sides. Unchanged originates nothing. */
    for (j = 0; j < ncur_toast; j++) {
        int at = -1, rc;
        for (i = 0; i < a->nprev_toast; i++)
            if (strcmp(a->prev_toast[i].id,
                       cur_toast[j].id) == 0)
                at = (int)i;
        if (at >= 0 &&
            a->prev_toast[at].owner_hwnd ==
                cur_toast[j].owner_hwnd &&
            strcmp(a->prev_toast[at].title,
                   cur_toast[j].title) == 0)
            continue;
        snprintf(rec, sizeof(rec),
                 "toast-add|%.64s|hwnd:%llu|%.128s",
                 cur_toast[j].id,
                 (unsigned long long)
                     cur_toast[j].owner_hwnd,
                 cur_toast[j].title);
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result) *result = res;
            return rc == 0 ? 2 : -1;
        }
        if (at >= 0)
            a->prev_toast[at] = cur_toast[j];
        else
            a->prev_toast[a->nprev_toast++] =
                cur_toast[j];
    }

    /* Jump-add new / re-add changed (2026-12-24):
     * after markers + pins + toasts in the same
     * poll; re-add updates label/target in place,
     * position kept both sides. */
    for (j = 0; j < ncur_jump; j++) {
        int at = -1, rc;
        for (i = 0; i < a->nprev_jump; i++)
            if (strcmp(a->prev_jump[i].app,
                       cur_jump[j].app) == 0 &&
                strcmp(a->prev_jump[i].section,
                       cur_jump[j].section) == 0 &&
                a->prev_jump[i].order ==
                    cur_jump[j].order)
                at = (int)i;
        if (at >= 0 &&
            strcmp(a->prev_jump[at].label,
                   cur_jump[j].label) == 0 &&
            strcmp(a->prev_jump[at].target,
                   cur_jump[j].target) == 0)
            continue;
        snprintf(rec, sizeof(rec),
                 "jump-add|%.64s|%.7s|%u|%.128s|%.256s",
                 cur_jump[j].app, cur_jump[j].section,
                 cur_jump[j].order, cur_jump[j].label,
                 cur_jump[j].target);
        rc = send_rec(a, sink_fn, sink_ctx, rec, &res);
        if (rc != 1) {
            if (result) *result = res;
            return rc == 0 ? 2 : -1;
        }
        if (at >= 0)
            a->prev_jump[at] = cur_jump[j];
        else
            a->prev_jump[a->nprev_jump++] =
                cur_jump[j];
    }

    if (result)
        *result = res;
    return 0;
}

/* Apply one drained host->guest intent (see header).
 * Parse exact, fail closed: bad kind/id never reaches
 * the apply fn. Returns apply fn result (0 applied). */
int shell_agent_apply_intent(int kind, const char *id,
                             shell_agent_apply_fn apply_fn,
                             void *apply_ctx)
{
    return shell_agent_apply_intent_ex(kind, id, 0, 0, 0,
                                       0, apply_fn,
                                       apply_ctx);
}

int shell_agent_apply_intent_ex(int kind, const char *id,
                                uint64_t tray_hwnd,
                                uint32_t uid,
                                uint32_t callback,
                                uint32_t version,
                                shell_agent_apply_fn apply_fn,
                                void *apply_ctx)
{
    uint64_t hwnd = 0;
    const char *p;
    if (!id || !apply_fn)
        return -1;
    if (kind == SHELL_AGENT_INTENT_START) {
        if (strcmp(id, "tray:start") != 0)
            return -1;
        return apply_fn(apply_ctx, kind, 0, 0, 0, 0);
    }
    if (kind == SHELL_AGENT_INTENT_LAUNCH) {
        /* Catalog app id exact, markers never; then
         * fail closed here: this entry has no registry,
         * so no launcher truth, apply fn never called.
         * The registry path is shell_agent_apply_launch
         * below (main_win drain routes kind 11 there). */
        if (strcmp(id, "tray:start") == 0 ||
            strcmp(id, "tray:identity") == 0 ||
            strcmp(id, "tray:profile") == 0)
            return -1;
        if (!((id[0] >= 'a' && id[0] <= 'z') ||
              (id[0] >= '0' && id[0] <= '9')))
            return -1;
        for (p = id + 1; *p; p++)
            if (!((*p >= 'a' && *p <= 'z') ||
                  (*p >= '0' && *p <= '9') ||
                  *p == '.' || *p == '_' || *p == '-'))
                return -1;
        return -1;
    }
    if (kind == SHELL_AGENT_INTENT_TRAY ||
        kind == SHELL_AGENT_INTENT_TRAY_CONTEXT ||
        kind == SHELL_AGENT_INTENT_TRAY_DBLCLICK ||
        kind == SHELL_AGENT_INTENT_TRAY_MIDDLECLICK) {
        if (strncmp(id, "tray:", 5) != 0 || !id[5] ||
            strcmp(id, "tray:start") == 0 ||
            strcmp(id, "tray:identity") == 0 ||
            strcmp(id, "tray:profile") == 0)
            return -1;
        for (p = id + 5; *p; p++)
            if (!((*p >= 'a' && *p <= 'z') ||
                  (*p >= 'A' && *p <= 'Z') ||
                  (*p >= '0' && *p <= '9') ||
                  *p == '.' || *p == '_' || *p == '-'))
                return -1;
        /* Owner fields originated with the icon or the
         * click refuses whole: no fake callback. */
        if (tray_hwnd == 0 || callback == 0 ||
            (version != 0 && version != 3 &&
             version != 4) ||
            (version == 4 && uid > 0xffffu))
            return -1;
        return apply_fn(apply_ctx, kind, tray_hwnd, uid,
                        callback, version);
    }
    if (kind == SHELL_AGENT_INTENT_TASK_ORDER)
        /* Drag order drained exact, but no Explorer
         * taskbar reorder apply is wired guest-side:
         * fail closed, apply fn never called, never
         * claim the guest face repainted. */
        return -1;
    if (kind != SHELL_AGENT_INTENT_FOCUS &&
        kind != SHELL_AGENT_INTENT_DISMISS &&
        kind != SHELL_AGENT_INTENT_RESTORE &&
        kind != SHELL_AGENT_INTENT_MINIMIZE &&
        kind != SHELL_AGENT_INTENT_MAXIMIZE &&
        kind != SHELL_AGENT_INTENT_TASK_RESTORE &&
        kind != SHELL_AGENT_INTENT_CLOSE)
        return -1;
    if (strncmp(id, "hwnd:", 5) != 0 || !id[5])
        return -1;
    for (p = id + 5; *p; p++) {
        if (*p < '0' || *p > '9')
            return -1;
        if (hwnd > (UINT64_MAX - 9) / 10)
            return -1;
        hwnd = hwnd * 10 + (uint64_t)(*p - '0');
    }
    if (hwnd == 0)
        return -1;
    return apply_fn(apply_ctx, kind, hwnd, 0, 0, 0);
}

/* Kind 11 launch against the current registry (see
 * header): exact id grammar, markers never, registry
 * hit or refuse whole with the launch fn uncalled. */
int shell_agent_apply_launch(struct shell_agent *a,
                             const char *id,
                             shell_agent_launch_fn launch_fn,
                             void *launch_ctx)
{
    const char *p;
    uint32_t i;
    if (!a || !id || !launch_fn)
        return -1;
    if (strcmp(id, "tray:start") == 0 ||
        strcmp(id, "tray:identity") == 0 ||
        strcmp(id, "tray:profile") == 0)
        return -1;
    if (!((id[0] >= 'a' && id[0] <= 'z') ||
          (id[0] >= '0' && id[0] <= '9')))
        return -1;
    for (p = id + 1; *p; p++)
        if (!((*p >= 'a' && *p <= 'z') ||
              (*p >= '0' && *p <= '9') ||
              *p == '.' || *p == '_' || *p == '-'))
            return -1;
    for (i = 0; i < a->nlaunch; i++)
        if (strcmp(a->launch[i].id, id) == 0)
            return launch_fn(launch_ctx, &a->launch[i]);
    return -1; /* unknown/stale: never invent a path */
}

/* Kind 14 pin / kind 15 unpin (see header). */
int shell_agent_apply_pin(struct shell_agent *a,
                          int kind, const char *id,
                          shell_agent_pin_fn pin_fn,
                          void *pin_ctx)
{
    const char *p;
    uint32_t i;
    int pinned_now = 0;
    if (!a || !id || !pin_fn ||
        (kind != SHELL_AGENT_INTENT_PIN &&
         kind != SHELL_AGENT_INTENT_UNPIN))
        return -1;
    if (strcmp(id, "tray:start") == 0 ||
        strcmp(id, "tray:identity") == 0 ||
        strcmp(id, "tray:profile") == 0)
        return -1;
    if (!((id[0] >= 'a' && id[0] <= 'z') ||
          (id[0] >= '0' && id[0] <= '9')))
        return -1;
    for (p = id + 1; *p; p++)
        if (!((*p >= 'a' && *p <= 'z') ||
              (*p >= '0' && *p <= '9') ||
              *p == '.' || *p == '_' || *p == '-'))
            return -1;
    for (i = 0; i < a->nprev_pin; i++)
        if (strcmp(a->prev_pin[i].id, id) == 0)
            pinned_now = 1;
    if (kind == SHELL_AGENT_INTENT_PIN && pinned_now)
        return -1; /* already pinned truth */
    if (kind == SHELL_AGENT_INTENT_UNPIN && !pinned_now)
        return -1; /* not pinned truth */
    for (i = 0; i < a->nlaunch; i++)
        if (strcmp(a->launch[i].id, id) == 0)
            return pin_fn(pin_ctx, kind, &a->launch[i]);
    if (kind == SHELL_AGENT_INTENT_UNPIN) {
        /* Stale pin, app left the registry: unpin by
         * id alone, empty target, never invented. */
        struct shell_agent_launch ent;
        memset(&ent, 0, sizeof(ent));
        strcpy(ent.id, id);
        ent.pinned = 1;
        return pin_fn(pin_ctx, kind, &ent);
    }
    return -1; /* pin unknown app: no target truth */
}

/* Kind 16 jump against last accepted truth (see
 * header): id "app:section:order" exact, stale/bad
 * refuses whole with the jump fn uncalled. */
int shell_agent_apply_jump(struct shell_agent *a,
                           const char *id,
                           shell_agent_jump_fn jump_fn,
                           void *jump_ctx)
{
    char app[SHELL_AGENT_MAX_ID + 1];
    char section[8];
    const char *c1, *c2, *p;
    uint32_t order = 0, i;
    size_t n;
    if (!a || !id || !jump_fn)
        return -1;
    c1 = strchr(id, ':');
    if (!c1 || c1 == id)
        return -1;
    c2 = strchr(c1 + 1, ':');
    if (!c2 || c2 == c1 + 1 || !c2[1] ||
        strchr(c2 + 1, ':'))
        return -1;
    n = (size_t)(c1 - id);
    if (n > SHELL_AGENT_MAX_ID)
        return -1;
    memcpy(app, id, n);
    app[n] = '\0';
    n = (size_t)(c2 - (c1 + 1));
    if (n >= sizeof(section))
        return -1;
    memcpy(section, c1 + 1, n);
    section[n] = '\0';
    if (strcmp(section, "pinned") &&
        strcmp(section, "recent") &&
        strcmp(section, "custom") &&
        strcmp(section, "task"))
        return -1;
    if (c2[1] == '0' && c2[2])
        return -1;
    for (p = c2 + 1; *p; p++) {
        if (*p < '0' || *p > '9')
            return -1;
        order = order * 10 + (uint32_t)(*p - '0');
        if (order >= 16)
            return -1;
    }
    for (i = 0; i < a->nprev_jump; i++)
        if (strcmp(a->prev_jump[i].app, app) == 0 &&
            strcmp(a->prev_jump[i].section,
                   section) == 0 &&
            a->prev_jump[i].order == order)
            return jump_fn(jump_ctx, &a->prev_jump[i]);
    return -1; /* stale: never invent a target */
}

/* Frame origination (shell_agent.h): capture current
 * windows, fit the svc87 inline cap, deposit only
 * real changes under the originated identity. */
int shell_agent_frame_fit(uint32_t w, uint32_t h,
                          uint32_t *out_w,
                          uint32_t *out_h)
{
    uint64_t px, want;
    uint32_t d;
    if (!out_w || !out_h || w == 0 || h == 0 ||
        w > 16384u || h > 16384u)
        return -1;
    px = (uint64_t)w * h;
    want = SHELL_AGENT_FRAME_MAX_BYTES / 4u;
    d = 1;
    while ((uint64_t)d * d * want < px)
        d++;
    while ((w + d - 1) / d > SHELL_AGENT_FRAME_MAX_DIM ||
           (h + d - 1) / d > SHELL_AGENT_FRAME_MAX_DIM)
        d++;
    *out_w = (w + d - 1) / d;
    *out_h = (h + d - 1) / d;
    return 0;
}

size_t shell_agent_frame_downscale(
    const uint8_t *src, uint32_t w, uint32_t h,
    uint32_t stride, uint8_t *dst, size_t cap,
    uint32_t *out_w, uint32_t *out_h)
{
    uint32_t ow, oh, x, y;
    if (!src || !dst || stride < w * 4u ||
        shell_agent_frame_fit(w, h, &ow, &oh) != 0 ||
        cap < (size_t)ow * oh * 4u)
        return 0;
    for (y = 0; y < oh; y++) {
        const uint8_t *row =
            src + (size_t)(y * h / oh) * stride;
        uint8_t *drow = dst + (size_t)y * ow * 4u;
        for (x = 0; x < ow; x++) {
            const uint8_t *p = row + (size_t)(x * w / ow) * 4u;
            drow[x * 4u] = p[0];
            drow[x * 4u + 1] = p[1];
            drow[x * 4u + 2] = p[2];
            drow[x * 4u + 3] = 255;
        }
    }
    if (out_w)
        *out_w = ow;
    if (out_h)
        *out_h = oh;
    return (size_t)ow * oh * 4u;
}

static uint32_t frame_fnv(const uint8_t *p, size_t n)
{
    uint32_t hash = 0x811c9dc5u;
    size_t i;
    for (i = 0; i < n; i++) {
        hash ^= p[i];
        hash *= 0x01000193u;
    }
    return hash;
}

int shell_agent_frame_poll(
    struct shell_agent *a,
    shell_agent_capture_fn capture_fn, void *capture_ctx,
    shell_agent_frame_sink_fn sink_fn, void *sink_ctx,
    struct shell_agent_frame_result *result)
{
    static uint8_t fitted[SHELL_AGENT_FRAME_MAX_BYTES];
    char sid[128];
    uint32_t session = 0, i;
    const char *tip, *sess;
    size_t sid_len;
    if (!result)
        return 1;
    memset(result, 0, sizeof(*result));
    if (!a || !capture_fn || !sink_fn ||
        !a->identity_present)
        return 1;
    /* Identity tip exact shape: sid=<SID> session=<n>. */
    tip = a->identity_tip;
    if (strncmp(tip, "sid=", 4) != 0)
        return 1;
    sess = strstr(tip + 4, " session=");
    if (!sess)
        return 1;
    sid_len = (size_t)(sess - (tip + 4));
    if (sid_len == 0 || sid_len >= sizeof(sid))
        return 1;
    memcpy(sid, tip + 4, sid_len);
    sid[sid_len] = '\0';
    sess += 9;
    if (!*sess)
        return 1;
    for (; *sess; sess++) {
        if (*sess < '0' || *sess > '9')
            return 1;
        session = session * 10u + (uint32_t)(*sess - '0');
        if (session > 0x7fffffffu)
            return 1;
    }
    if (session == 0)
        return 1;
    for (i = 0; i < a->nprev; i++) {
        uint64_t hwnd = 0, seq;
        const char *p;
        int32_t x = 0, y = 0;
        uint32_t w = 0, h = 0, stride = 0, ow, oh, j;
        const uint8_t *pixels = NULL;
        size_t len, k;
        uint32_t checksum;
        int nonzero = 0, arc;
        if (a->prev[i].minimized) {
            result->skipped++;
            continue;
        }
        if (strncmp(a->prev[i].id, "hwnd:", 5) != 0) {
            result->refused++;
            continue;
        }
        for (p = a->prev[i].id + 5; *p; p++) {
            if (*p < '0' || *p > '9') {
                hwnd = 0;
                break;
            }
            hwnd = hwnd * 10u + (uint64_t)(*p - '0');
        }
        if (hwnd == 0) {
            result->refused++;
            continue;
        }
        if (capture_fn(capture_ctx, hwnd, &x, &y, &w, &h,
                       &pixels, &stride) != 0 ||
            !pixels) {
            result->refused++;
            continue;
        }
        /* Native size first (chunked svc87 verbs
         * 6-8); downscale only past the native cap. */
        {
            uint8_t *native = NULL;
            const uint8_t *deposit = fitted;
            if (w >= 1 && h >= 1 &&
                w <= SHELL_AGENT_FRAME_NATIVE_MAX_DIM &&
                h <= SHELL_AGENT_FRAME_NATIVE_MAX_DIM &&
                (uint64_t)w * h * 4 <=
                    SHELL_AGENT_FRAME_NATIVE_MAX_BYTES &&
                stride >= w * 4u) {
                native = malloc((size_t)w * h * 4u);
                if (native) {
                    uint32_t ry;
                    for (ry = 0; ry < h; ry++) {
                        const uint8_t *row = pixels +
                            (size_t)ry * stride;
                        uint8_t *drow = native +
                            (size_t)ry * w * 4u;
                        uint32_t rx;
                        memcpy(drow, row,
                               (size_t)w * 4u);
                        for (rx = 0; rx < w; rx++)
                            drow[rx * 4u + 3] = 255;
                    }
                    ow = w; oh = h;
                    len = (size_t)w * h * 4u;
                    deposit = native;
                }
            }
            if (!native) {
                len = shell_agent_frame_downscale(
                    pixels, w, h, stride, fitted,
                    sizeof(fitted), &ow, &oh);
                deposit = fitted;
            }
            if (len == 0) {
                free(native);
                result->refused++;
                continue;
            }
            for (k = 0; k + 4 <= len; k += 4)
                if (deposit[k] || deposit[k + 1] ||
                    deposit[k + 2]) {
                    nonzero = 1;
                    break;
                }
            if (!nonzero) {
                /* Blank capture = PrintWindow failure
                 * shape; never a zero placeholder. */
                free(native);
                result->refused++;
                continue;
            }
            checksum = frame_fnv(deposit, len);
        for (j = 0; j < a->nprev_frame; j++)
            if (a->prev_frame[j].hwnd == hwnd)
                break;
        if (j < a->nprev_frame &&
            a->prev_frame[j].checksum == checksum &&
            a->prev_frame[j].x == x &&
            a->prev_frame[j].y == y &&
            a->prev_frame[j].w == ow &&
            a->prev_frame[j].h == oh) {
            free(native);
            result->unchanged++;
            continue;
        }
        if (j == a->nprev_frame &&
            a->nprev_frame >= SHELL_AGENT_MAX_WINS) {
            free(native);
            result->refused++;
            continue;
        }
        seq = j < a->nprev_frame
            ? a->prev_frame[j].seq + 1 : 1;
        arc = sink_fn(sink_ctx, session, sid, hwnd, seq,
                      x, y, ow, oh, deposit, len);
        free(native);
        }
        if (arc != 1) {
            result->refused++;
            continue;
        }
        if (j == a->nprev_frame)
            a->nprev_frame++;
        a->prev_frame[j].hwnd = hwnd;
        a->prev_frame[j].seq = seq;
        a->prev_frame[j].checksum = checksum;
        a->prev_frame[j].x = x;
        a->prev_frame[j].y = y;
        a->prev_frame[j].w = ow;
        a->prev_frame[j].h = oh;
        result->deposited++;
    }
    return 0;
}

/* Cursor origination (shell_agent.h): deposit guest
 * pointer shape changes through svc87 verb 11. */
int shell_agent_cursor_poll(
    struct shell_agent *a,
    shell_agent_cursor_fn cursor_fn, void *cursor_ctx,
    shell_agent_cursor_sink_fn sink_fn, void *sink_ctx,
    struct shell_agent_cursor_result *result)
{
    char sid[128];
    uint32_t session = 0, i;
    uint64_t hwnd = 0, seq;
    uint32_t shape = 0;
    const char *tip, *sess;
    size_t sid_len;
    int known = 0, arc;
    if (!result)
        return 1;
    memset(result, 0, sizeof(*result));
    if (!a || !cursor_fn || !sink_fn ||
        !a->identity_present)
        return 1;
    tip = a->identity_tip;
    if (strncmp(tip, "sid=", 4) != 0)
        return 1;
    sess = strstr(tip + 4, " session=");
    if (!sess)
        return 1;
    sid_len = (size_t)(sess - (tip + 4));
    if (sid_len == 0 || sid_len >= sizeof(sid))
        return 1;
    memcpy(sid, tip + 4, sid_len);
    sid[sid_len] = '\0';
    sess += 9;
    if (!*sess)
        return 1;
    for (; *sess; sess++) {
        if (*sess < '0' || *sess > '9')
            return 1;
        session = session * 10u + (uint32_t)(*sess - '0');
        if (session > 0x7fffffffu)
            return 1;
    }
    if (session == 0)
        return 1;
    if (cursor_fn(cursor_ctx, &hwnd, &shape) != 0 ||
        shape > 14u) {
        /* Unknown/custom cursor: fail closed whole. */
        result->refused++;
        return 0;
    }
    for (i = 0; i < a->nprev; i++) {
        uint64_t wh = 0;
        const char *p;
        if (strncmp(a->prev[i].id, "hwnd:", 5) != 0)
            continue;
        for (p = a->prev[i].id + 5; *p; p++) {
            if (*p < '0' || *p > '9') {
                wh = 0;
                break;
            }
            wh = wh * 10u + (uint64_t)(*p - '0');
        }
        if (wh != 0 && wh == hwnd)
            known = 1;
    }
    if (!known) {
        /* Pointer left originated windows (desktop /
         * closed): reset previous hwnd to default. */
        if (!a->prev_cursor.present ||
            a->prev_cursor.shape == 1u) {
            result->unchanged++;
            return 0;
        }
        seq = a->prev_cursor.seq + 1;
        arc = sink_fn(sink_ctx, session, sid,
                      a->prev_cursor.hwnd, seq, 1u);
        if (arc != 1) {
            result->refused++;
            return 0;
        }
        a->prev_cursor.seq = seq;
        a->prev_cursor.shape = 1u;
        result->reset++;
        return 0;
    }
    if (a->prev_cursor.present &&
        a->prev_cursor.hwnd == hwnd &&
        a->prev_cursor.shape == shape) {
        result->unchanged++;
        return 0;
    }
    seq = a->prev_cursor.present
        ? a->prev_cursor.seq + 1 : 1;
    arc = sink_fn(sink_ctx, session, sid, hwnd, seq,
                  shape);
    if (arc != 1) {
        result->refused++;
        return 0;
    }
    a->prev_cursor.hwnd = hwnd;
    a->prev_cursor.seq = seq;
    a->prev_cursor.shape = shape;
    a->prev_cursor.present = 1;
    result->deposited++;
    return 0;
}
