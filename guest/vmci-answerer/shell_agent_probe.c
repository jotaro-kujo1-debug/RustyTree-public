/* shell_agent_probe.c — fixture driver for the guest
 * shell agent core (shell_agent.c), container proof
 * only. Reads one source snapshot from stdin:
 *   identity|<sid>|<session>|<profile>|<start 0/1>
 *   win|<hwnd>|<pid>|<group>|<title>|<focused 0/1>
 *   launch|<name>|<target>|<args>|<workdir>
 *       [|<pinned 0/1>|<pin order>[|<start 0/1>]]
 *   assoc|<app>|<ext>|<prio>|<enabled 0/1>|<mime>
 *   toast|<slug>|<owner hwnd>|<title>
 *   jump|<app>|<pinned|recent|task>|<order>|<label>|<target>
 * Toast fixture entries feed the notification set
 * (stderr toasts= count); the agent originates
 * toast-add exact host grammar after markers.
 * Launch fixture entries feed the registry (stderr
 * launch=/launch_skipped=/apps= counts) and originate
 * catalog app| records (2026-12-25; plain launch =
 * Start entry start=1, pinned suffix start=0 unless
 * the optional start field says otherwise); target
 * truth itself stays guest-local. Assoc fixture
 * entries feed the assoc set (stderr assocs= count)
 * and originate assoc| exact; Win32 source honestly
 * zero until UserChoice/ProgId mapping is proven.
 * and prints the svc86 records the agent originates, one
 * per line, through the real diff/sanitize/fail-closed
 * code path. The fixture is a labelled stand-in for the
 * Win32 source (shell_agent_win.c); the Wine leg of
 * test_shell_agent.sh proves that source for real.
 * Exit 0 = poll landed, 2 = whole poll refused (zero
 * records printed), established=false always. */
#include "shell_agent.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static struct shell_agent_identity ident;
static struct shell_agent_window wins[SHELL_AGENT_MAX_WINS];
static uint32_t nwins;
static struct shell_agent_tray tray[SHELL_AGENT_MAX_TRAY];
static uint32_t ntray;
static struct shell_agent_launch
    launch[SHELL_AGENT_MAX_LAUNCH];
static uint32_t nlaunch;
static struct shell_agent_toast
    toast[SHELL_AGENT_MAX_TOASTS];
static uint32_t ntoasts;
static struct shell_agent_jump
    jump[SHELL_AGENT_MAX_JUMPS];
static uint32_t njumps;
static struct shell_agent_assoc
    assoc[SHELL_AGENT_MAX_ASSOCS];
static uint32_t nassocs;
static int have_identity;

static int probe_read(void *ctx,
                      struct shell_agent_identity *out_ident,
                      struct shell_agent_window *out_wins,
                      uint32_t cap, uint32_t *out_n,
                      struct shell_agent_tray *out_tray,
                      uint32_t tray_cap, uint32_t *out_ntray,
                      struct shell_agent_launch *out_launch,
                      uint32_t launch_cap,
                      uint32_t *out_nlaunch,
                      struct shell_agent_toast *out_toast,
                      uint32_t toast_cap,
                      uint32_t *out_ntoast,
                      struct shell_agent_jump *out_jump,
                      uint32_t jump_cap,
                      uint32_t *out_njump,
                      struct shell_agent_assoc *out_assoc,
                      uint32_t assoc_cap,
                      uint32_t *out_nassoc)
{
    uint32_t i;
    (void)ctx;
    if (!have_identity)
        return -1;
    *out_ident = ident;
    for (i = 0; i < nwins && i < cap; i++)
        out_wins[i] = wins[i];
    *out_n = nwins;
    for (i = 0; i < ntray && i < tray_cap; i++)
        out_tray[i] = tray[i];
    *out_ntray = ntray;
    for (i = 0; i < nlaunch && i < launch_cap; i++)
        out_launch[i] = launch[i];
    *out_nlaunch = nlaunch;
    for (i = 0; i < ntoasts && i < toast_cap; i++)
        out_toast[i] = toast[i];
    *out_ntoast = ntoasts;
    for (i = 0; i < njumps && i < jump_cap; i++)
        out_jump[i] = jump[i];
    *out_njump = njumps;
    for (i = 0; i < nassocs && i < assoc_cap; i++)
        out_assoc[i] = assoc[i];
    *out_nassoc = nassocs;
    return 0;
}

static int probe_sink(void *ctx, const char *record)
{
    (void)ctx;
    printf("%s\n", record);
    fflush(stdout);
    return 1;
}

/* Split line on '|' into at most max fields, in place. */
static int split(char *line, char **f, int max)
{
    int n = 0;
    char *p = line;
    while (n < max) {
        char *bar = strchr(p, '|');
        f[n++] = p;
        if (!bar)
            break;
        *bar = '\0';
        p = bar + 1;
    }
    return n;
}

int main(void)
{
    /* 4096: tray px fixture line carries 2051-char
     * px value (2026-12-24 tray icon pixels). */
    char line[4096];
    static struct shell_agent ag;
    struct shell_agent_result res;
    int rc;
    while (fgets(line, sizeof(line), stdin)) {
        char *f[11];
        int n;
        size_t len = strlen(line);
        while (len && (line[len - 1] == '\n' ||
                       line[len - 1] == '\r'))
            line[--len] = '\0';
        if (!len)
            continue;
        n = split(line, f, 11);
        if (n == 5 && strcmp(f[0], "identity") == 0) {
            memset(&ident, 0, sizeof(ident));
            snprintf(ident.sid, sizeof(ident.sid), "%s",
                     f[1]);
            ident.session = (uint32_t)strtoul(f[2], NULL, 10);
            snprintf(ident.profile, sizeof(ident.profile),
                     "%s", f[3]);
            ident.start_present = strcmp(f[4], "1") == 0;
            have_identity = 1;
        } else if ((n == 6 || n == 7) &&
                   strcmp(f[0], "win") == 0) {
            struct shell_agent_window *w;
            if (nwins >= SHELL_AGENT_MAX_WINS) {
                fprintf(stderr, "probe: too many windows\n");
                return 2;
            }
            w = &wins[nwins++];
            memset(w, 0, sizeof(*w));
            w->hwnd = strtoull(f[1], NULL, 10);
            w->pid = (uint32_t)strtoul(f[2], NULL, 10);
            snprintf(w->group, sizeof(w->group), "%s", f[3]);
            snprintf(w->title, sizeof(w->title), "%s", f[4]);
            w->focused = strcmp(f[5], "1") == 0;
            /* Optional 7th field: flashing 0|1
             * attention truth fixture. */
            w->flashing = n == 7 &&
                strcmp(f[6], "1") == 0;
        } else if ((n == 7 || n == 8 || n == 9 ||
                    n == 10 || n == 11) &&
                   strcmp(f[0], "tray") == 0) {
            /* tray|<icon>|<tip>|<hwnd>|<uid>|<cb>|<ver>
             * [|<hidden 0|1>[|<icon-ref|->[|<px|->[
             * |<tooltip|->]]]] fixture, default visible,
             * no icon-ref, no px, no tooltip */
            struct shell_agent_tray *t;
            if (ntray >= SHELL_AGENT_MAX_TRAY)
                return 2;
            t = &tray[ntray++];
            memset(t, 0, sizeof(*t));
            snprintf(t->id, sizeof(t->id), "tray:%s", f[1]);
            snprintf(t->tip, sizeof(t->tip), "%s", f[2]);
            t->owner_hwnd = strtoull(f[3], NULL, 10);
            t->uid = (uint32_t)strtoul(f[4], NULL, 10);
            t->callback = (uint32_t)strtoul(f[5], NULL, 10);
            t->version = (uint32_t)strtoul(f[6], NULL, 10);
            t->hidden = n >= 8 && strcmp(f[7], "1") == 0;
            if (n >= 9 && strcmp(f[8], "-") != 0)
                snprintf(t->icon_ref, sizeof(t->icon_ref),
                         "%s", f[8]);
            if (n >= 10 && strcmp(f[9], "-") != 0)
                snprintf(t->px, sizeof(t->px),
                         "%s", f[9]);
            if (n == 11 && strcmp(f[10], "-") != 0)
                snprintf(t->tooltip, sizeof(t->tooltip),
                         "%s", f[10]);
        } else if ((n == 5 || n == 7 || n == 8) &&
                   strcmp(f[0], "launch") == 0) {
            struct shell_agent_launch *l;
            if (nlaunch >= SHELL_AGENT_MAX_LAUNCH)
                return 2;
            l = &launch[nlaunch++];
            memset(l, 0, sizeof(*l));
            snprintf(l->name, sizeof(l->name), "%s", f[1]);
            snprintf(l->target, sizeof(l->target), "%s",
                     f[2]);
            snprintf(l->args, sizeof(l->args), "%s", f[3]);
            snprintf(l->workdir, sizeof(l->workdir), "%s",
                     f[4]);
            /* Plain launch = Start entry; pinned
             * suffix = pinned-folder entry start=0
             * unless optional start field exact. */
            l->start = n == 5;
            if (n >= 7) {
                l->pinned = strcmp(f[5], "1") == 0;
                l->pin_order = (uint32_t)strtoul(
                    f[6], NULL, 10);
            }
            if (n == 8)
                l->start = strcmp(f[7], "1") == 0;
        } else if (n == 6 &&
                   strcmp(f[0], "assoc") == 0) {
            struct shell_agent_assoc *as;
            if (nassocs >= SHELL_AGENT_MAX_ASSOCS)
                return 2;
            as = &assoc[nassocs++];
            memset(as, 0, sizeof(*as));
            snprintf(as->app, sizeof(as->app), "%s", f[1]);
            snprintf(as->ext, sizeof(as->ext), "%s", f[2]);
            as->prio = (int32_t)strtol(f[3], NULL, 10);
            as->enabled = strcmp(f[4], "1") == 0;
            snprintf(as->mime, sizeof(as->mime), "%s",
                     f[5]);
        } else if (n == 4 &&
                   strcmp(f[0], "toast") == 0) {
            struct shell_agent_toast *t;
            if (ntoasts >= SHELL_AGENT_MAX_TOASTS)
                return 2;
            t = &toast[ntoasts++];
            memset(t, 0, sizeof(*t));
            snprintf(t->id, sizeof(t->id), "toast:%s",
                     f[1]);
            t->owner_hwnd = strtoull(f[2], NULL, 10);
            snprintf(t->title, sizeof(t->title), "%s",
                     f[3]);
        } else if (n == 6 &&
                   strcmp(f[0], "jump") == 0) {
            struct shell_agent_jump *jm;
            if (njumps >= SHELL_AGENT_MAX_JUMPS)
                return 2;
            jm = &jump[njumps++];
            memset(jm, 0, sizeof(*jm));
            snprintf(jm->app, sizeof(jm->app), "%s",
                     f[1]);
            snprintf(jm->section, sizeof(jm->section),
                     "%s", f[2]);
            jm->order = (uint32_t)strtoul(f[3], NULL,
                                          10);
            snprintf(jm->label, sizeof(jm->label),
                     "%s", f[4]);
            snprintf(jm->target, sizeof(jm->target),
                     "%s", f[5]);
        } else {
            fprintf(stderr, "probe: bad fixture line\n");
            return 2;
        }
    }
    shell_agent_init(&ag);
    rc = shell_agent_poll(&ag, probe_read, NULL, probe_sink,
                          NULL, &res);
    fprintf(stderr,
            "probe rc=%d originated=%u refused=%u "
            "skipped=%u clipped=%u launch=%u "
            "launch_skipped=%u pins=%u toasts=%u "
            "jumps=%u apps=%u assocs=%u "
            "established=false\n",
            rc, res.originated, res.refused, res.skipped,
            res.clipped, res.launch_registered,
            res.launch_skipped, res.pins_registered,
            res.toasts_registered,
            res.jumps_registered, res.apps_registered,
            res.assocs_registered);
    return rc == 0 ? 0 : 2;
}
