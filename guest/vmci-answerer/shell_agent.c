/* shell_agent.c — portable origination core. See
 * shell_agent.h for relevance, wire shape, fail-closed
 * rules. Own code; ManagedShell pattern credit only
 * (GroupedWindows + NotificationArea shape), no donor
 * code. Established=false always. */
#include "shell_agent.h"

#include <stdio.h>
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
    uint32_t nraw_tray = 0, ncur_tray = 0;
    uint32_t nraw_launch = 0;
    uint32_t nraw_toast = 0, ncur_toast = 0;
    uint32_t nraw_jump = 0, ncur_jump = 0;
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
                &nraw_jump) != 0)
        return 1;
    if (nraw > SHELL_AGENT_MAX_WINS ||
        nraw_tray > SHELL_AGENT_MAX_TRAY ||
        nraw_toast > SHELL_AGENT_MAX_TOASTS ||
        nraw_jump > SHELL_AGENT_MAX_JUMPS)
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
                (src->pinned &&
                 src->pin_order >= SHELL_AGENT_MAX_PINS)) {
                res.launch_skipped++;
                continue;
            }
            ent.pinned = src->pinned;
            ent.pin_order = src->pin_order;
            for (j = 0; j < a->nlaunch; j++) {
                if (strcmp(a->launch[j].id, ent.id) != 0)
                    continue;
                dup = 1;
                break;
            }
            if (dup) {
                /* Same app in Start + pinned folder:
                 * merge pinned truth into the first
                 * registration when its order is free;
                 * conflicting duplicate keeps first,
                 * counted either way. */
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
     * catalog grammar, section pinned/recent/task,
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
            cur[j].maximized || cur[j].flashing) {
            /* 13-field grab/min/max, 14-field plus
             * |flash:1 attention truth exact, geom
             * or "-" exact, never dropped. */
            char geombuf[48];
            if (cur[j].has_geom)
                snprintf(geombuf, sizeof(geombuf),
                         "%d,%d,%u,%u", (int)cur[j].gx,
                         (int)cur[j].gy, cur[j].gw,
                         cur[j].gh);
            else
                strcpy(geombuf, "-");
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
                     cur[j].maximized,
                     cur[j].flashing ? "|flash:1" : "");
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
