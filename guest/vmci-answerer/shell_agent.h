/* shell_agent.h — guest shell agent: originates svc86
 * shell-merge records from real guest window/tray truth.
 *
 * Relevance, plain: the seat ring owns shared shell truth
 * and both taskbars (guest Olive shape, host Olive bar)
 * paint from it, so the guest arm must originate the real
 * window/tray/focus truth with the one user's
 * SID/session/profile or the two sides disagree about
 * whose session this is. One root/session/shell/profile,
 * established identity first (ring-between-rings plan,
 * Mikal 2026-12-23). svc86 already carries the records
 * and the dwm-top presenter already renders them; until
 * now only stub/recorded records fed the state. This
 * agent is the originating half, glued beside the
 * clipboard listener (clip_listener.c) in the same guest
 * answerer process, opt-in RT_SHELL_AGENT=1 in
 * main_win.c.
 *
 * Membrane exact: established=false in every outcome.
 * The agent code is real (Win32 source in
 * shell_agent_win.c: EnumWindows, GetForegroundWindow,
 * token SID, session id, profile directory,
 * Shell_TrayWnd), but it has not run in a real guest or
 * on a PC/VM; container proof is the portable harness
 * plus Wine. Guest run only on Mikal exact yes.
 *
 * Wire shape is the svc86 grammar verbatim:
 * win|hwnd:<n>|group|title|focused|surface, plus
 * |hwnd:<owner>|owned|popup for owned dialogs/menus
 * (2026-12-24 popup/owned parenting: seat ring owns
 * shared truth; dialogs/menus paint under their owner
 * host surface, no own taskbar button), plus
 * |modal|geom when modal or geometry is known
 * (2026-12-24 modal/geometry: modal=1 only owned,
 * geom x,y,w,h guest rect; host redirects owner
 * focus to the modal and places popups from geom,
 * never fake placement), plus |grab|min when grab
 * or minimized is set (2026-12-24 popup grab/dismiss
 * + owned minimize/restore: grab=1 only popup,
 * min=1 minimized truth; seat hides owned/popup
 * under a minimized owner, host dismiss routes
 * back as intent kind 3, click restore kind 4),
 * win-remove|id, tray-add/update/remove|id|tip plus
 * optional owner suffix |hwnd:<n>|uid:<n>|cb:<n>|ver:<n>
 * on tray-add/update (2026-12-24 tray owner: real icon
 * origination carries Shell_NotifyIcon owner so a host
 * tray click posts the real callback guest-side), plus
 * trailing |hidden:<0|1> on real-icon tray-add/update
 * (2026-12-24 tray hidden/overflow: overflow-toolbar
 * or TBSTATE_HIDDEN icon originates hidden:1, main
 * TrayNotifyWnd toolbar hidden:0; seat ring carries
 * it so the host Olive tray main row excludes it and
 * both taskbars agree; old records parse visible
 * seat-side, malformed refuses whole), plus trailing
 * |icon:<ref|-> (2026-12-24 tray icon-ref: ref format
 * exact win field-13, '-' = none; agent always
 * carries it so an icon change/clear updates exact.
 * Explorer TrayItem hIcon is an Explorer-process
 * handle and cannot cross processes/the seat, so the
 * ref is win-<exe group> from szExeName when hIcon is
 * present -- icon identity truth, not pixels; pixel
 * extraction is a later seam, labelled exact).
 * Identity
 * and the Start marker ride as reserved tray records so
 * the byte-exact taskbar reconstruction the presenter
 * already validates keeps passing unchanged:
 *   tray:start    tip "Start" (only while the guest
 *                 Shell_TrayWnd exists; removed when it
 *                 goes away)
 *   tray:identity tip "sid=<SID> session=<n>"
 *   tray:profile  tip "<profile directory>"
 * The presenter lifts these out of the tray into
 * first-class identity/session/profile/Start state
 * (2026-12-23 focus/taskbar sync seam). surface is the
 * hwnd folded to a
 * nonzero u32 routing token until the RAIL arm assigns
 * real surface ids; click|id returns it as rail_surface.
 *
 * One poll = one source read + one diff against the last
 * accepted set, in this order: win-remove for gone or
 * changed windows (the grammar has no win-update, so a
 * title/focus/group change is remove + re-add), win for
 * new/changed, then the three tray markers
 * add/update/remove. A no-change poll originates zero
 * records. Prev state advances per accepted record only:
 * a sink refusal or transport error stops the poll at
 * that record and the next poll re-diffs from the last
 * accepted truth, so a refused record is retried, never
 * silently dropped and never double-sent.
 *
 * Fail closed, whole poll, zero records sent: source
 * error, session 0 (no session-0 fallback, same rule as
 * svc82/85), SID not S-1-... shaped, empty profile,
 * duplicate hwnd in one source read, more windows than
 * the svc86 cap. Sanitizing is bounded and counted, not
 * silent: titles/groups/tips flatten to printable ASCII
 * ('|' -> '/', other non-printable -> '?'), group is
 * lowercased to [a-z0-9._-] with a trailing .exe
 * stripped (empty -> "unknown", the honest label when
 * the process image could not be read), fields clip at
 * the svc86 bounds (id 64, group 32, title/tip 128).
 * Empty-title windows are skipped and counted, matching
 * win_list.c. More than one focused window: first wins,
 * the rest clear, counted.
 */
#ifndef SHELL_AGENT_H
#define SHELL_AGENT_H

#include <stddef.h>
#include <stdint.h>

#define SHELL_AGENT_MAX_WINS 128u /* svc86 SEAT_SHELL_MAX_WINS */
#define SHELL_AGENT_MAX_TRAY 61u /* svc86 tray cap 64 - 3 markers */
#define SHELL_AGENT_MAX_ID 64u
#define SHELL_AGENT_MAX_GROUP 32u
#define SHELL_AGENT_MAX_TITLE 128u
#define SHELL_AGENT_MAX_LAUNCH 256u /* Start .lnk registry */
#define SHELL_AGENT_MAX_TARGET 512u

struct shell_agent_identity {
    char sid[128];
    uint32_t session; /* 0 = refuse whole poll */
    char profile[256];
    int start_present; /* Shell_TrayWnd exists */
};

#define SHELL_AGENT_KIND_TOP 0
#define SHELL_AGENT_KIND_OWNED 1
#define SHELL_AGENT_KIND_POPUP 2
struct shell_agent_window {
    uint64_t hwnd;
    uint32_t pid;
    char group[64];  /* exe basename, core sanitizes */
    char title[256]; /* core sanitizes + clips */
    int focused;
    uint64_t owner_hwnd; /* 0 iff kind top */
    int kind; /* SHELL_AGENT_KIND_* */
    int modal; /* 1 only when kind owned */
    int grab; /* 1 only when kind popup */
    int minimized; /* IsIconic truth */
    int has_geom; /* rect below is real guest truth */
    int32_t gx, gy;
    uint32_t gw, gh;
};

/* One real guest tray icon (Shell_NotifyIcon truth):
 * id is "tray:<icon>", owner hwnd + uID + callback
 * message + uVersion (0/3 classic packing, 4 =
 * NOTIFYICON_VERSION_4 packing; Microsoft
 * NOTIFYICONDATA). Origination carries all four or
 * the icon does not originate: a click that cannot
 * post the real callback is never faked. */
struct shell_agent_tray {
    char id[SHELL_AGENT_MAX_ID + 1];
    char tip[SHELL_AGENT_MAX_TITLE + 1];
    uint64_t owner_hwnd;
    uint32_t uid;
    uint32_t callback;
    uint32_t version; /* 0, 3, or 4 */
    int hidden; /* 1 = overflow/hidden, 0 = main row */
    /* Icon-ref (win field-13 format), empty = none
     * (originates icon:-). Bad shape refuses poll. */
    char icon_ref[257];
};

/* Explorer tray enumeration (2026-12-24): the guest
 * agent originates tray-add records from the actual
 * Explorer tray toolbar buttons, not only synthetic
 * records. Win32 glue (shell_agent_win.c) walks
 * Shell_TrayWnd > TrayNotifyWnd > [SysPager >]
 * ToolbarWindow32 plus NotifyIconOverflowWindow >
 * ToolbarWindow32, TB_BUTTONCOUNT/TB_GETBUTTON into a
 * buffer allocated in the Explorer process
 * (VirtualAllocEx + ReadProcessMemory; Microsoft
 * TB_GETBUTTON doc, lParam is a TBBUTTON pointer in
 * the toolbar owner's address space), then reads the
 * per-button dwData TrayItem Explorer keeps for each
 * Shell_NotifyIcon icon. TrayItem layout is the
 * ManagedShell-documented Explorer shape (pattern
 * credit, no donor code): hWnd, uID, uCallbackMessage,
 * dwState, uVersion, hIcon, timer, dwUserPref,
 * dwLastSoundTime, szExeName WCHAR[260], szIconText
 * WCHAR[260], uNumSeconds, guidItem. 64-bit Explorer
 * only (the guest shape); offsets below are exact for
 * that layout and the parser fails closed on anything
 * that does not validate (zero owner/callback, version
 * not 0/3/4, VERSION_4 uID over 16 bits, short read).
 * Hidden/overflow icons originate too, marked
 * hidden=1 (which toolbar the button came from, or
 * TBBUTTON fsState TBSTATE_HIDDEN 0x08, Microsoft
 * commctrl.h): svc86 carries hidden:1 trailing, the
 * host main tray row excludes it, its callback posts
 * the same either way. Wine
 * Explorer has Shell_TrayWnd with __wine_tray_icon
 * children and no toolbar (container-verified
 * 2026-12-24), so under Wine enumeration honestly
 * originates zero icons; real-guest run unproven,
 * established=false. */
#define SHELL_AGENT_TRAY_ITEM_SIZE 1112u
/* Parse one raw 64-bit Explorer TrayItem (len bytes at
 * raw, little-endian) into a tray record: id
 * "tray:<owner_hwnd>-<uid>", tip from szIconText
 * (WCHAR flattened to printable ASCII, '?' otherwise;
 * empty icon text falls back to the szExeName basename
 * Explorer stored, never invented text). Returns 0 ok,
 * -1 refuse (out zeroed). */
int shell_agent_tray_from_explorer(const unsigned char *raw,
                                   size_t len,
                                   struct shell_agent_tray *out);

/* One enumerated Start-menu launch target: name is
 * the shortcut name, target/args/workdir the resolved
 * .lnk truth (args/workdir may be empty). id is
 * derived by the core from the target exe basename;
 * the source leaves it empty. */
struct shell_agent_launch {
    char id[SHELL_AGENT_MAX_ID + 1];
    char name[SHELL_AGENT_MAX_TITLE + 1];
    char target[SHELL_AGENT_MAX_TARGET + 1];
    char args[SHELL_AGENT_MAX_TARGET + 1];
    char workdir[SHELL_AGENT_MAX_TARGET + 1];
};

/* Source read: fill identity + up to cap windows.
 * Returns 0 ok, -1 error (whole poll refused). Setting
 * *nwins > cap is also a whole-poll refusal (overflow
 * is never truncated into a partial truth). Launch
 * entries are the exception: *nlaunch may exceed
 * launch_cap, the core registers the first launch_cap
 * valid and counts the rest launch_skipped (partial
 * registry = those ids refuse launch fail-closed,
 * window/tray truth unaffected). */
typedef int (*shell_agent_read_fn)(
    void *ctx, struct shell_agent_identity *identity,
    struct shell_agent_window *wins, uint32_t cap,
    uint32_t *nwins,
    struct shell_agent_tray *tray, uint32_t tray_cap,
    uint32_t *ntray,
    struct shell_agent_launch *launch, uint32_t launch_cap,
    uint32_t *nlaunch);

/* Sink: one svc86 record, no version prefix.
 * Returns 1 accepted, 0 refused by svc86 state,
 * -1 transport/malformed (no seat). */
typedef int (*shell_agent_sink_fn)(void *ctx,
                                   const char *record);

struct shell_agent_result {
    uint32_t originated; /* records accepted this poll */
    uint32_t refused;    /* sink refusals this poll (0/1) */
    uint32_t skipped;    /* empty-title windows skipped */
    uint32_t clipped;    /* fields clipped/flattened */
    uint32_t focus_cleared;
    uint32_t launch_registered; /* registry size now */
    uint32_t launch_skipped; /* dup/bad/overflow .lnk */
    int established; /* always 0 */
};

struct shell_agent_win_prev {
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
    uint32_t has_geom;
    int32_t gx, gy;
    uint32_t gw, gh;
};

struct shell_agent {
    struct shell_agent_win_prev prev[SHELL_AGENT_MAX_WINS];
    uint32_t nprev;
    /* Reserved tray markers, last accepted tips.
     * present=0 means not currently in svc86 state. */
    int start_present;
    char identity_tip[SHELL_AGENT_MAX_TITLE + 1];
    int identity_present;
    char profile_tip[SHELL_AGENT_MAX_TITLE + 1];
    int profile_present;
    /* Real tray icons, last accepted set. */
    struct shell_agent_tray prev_tray[SHELL_AGENT_MAX_TRAY];
    uint32_t nprev_tray;
    /* Launch registry: current Start enumeration
     * truth, refreshed every poll, cleared on a
     * whole-poll refusal. Kind 11 looks up here. */
    struct shell_agent_launch launch[SHELL_AGENT_MAX_LAUNCH];
    uint32_t nlaunch;
    uint64_t polls;
    uint64_t originated_total;
    uint64_t refused_total;
};

void shell_agent_init(struct shell_agent *a);

/* Poll once. Returns 0 when the diff fully landed
 * (including zero records), 1 when the whole poll was
 * refused before sending (bad identity/source; result
 * zeroed apart from established=0), 2 when a sink
 * refusal stopped the poll partway, -1 on sink
 * transport error. established is 0 in every outcome. */
/* Host->guest intent apply (focus sync both sides):
 * the seat ring owns shared truth both taskbars paint,
 * so a host taskbar click crosses back through svc86 as
 * a pending intent (seat_shell_drain_intent) and this
 * agent applies it to the real guest window/Start; the
 * next poll then originates the real new focus, never a
 * faked focused flag. Kind 1 focus: id "hwnd:<n>"
 * nonzero decimal. Kind 2 start: id "tray:start".
 * Kind 3 dismiss / kind 4 restore: id "hwnd:<n>".
 * Kind 5 minimize / kind 6 close (classic task menu
 * 2026-12-24): id "hwnd:<n>"; guest applies real
 * ShowWindow SW_MINIMIZE / PostMessage WM_CLOSE, next
 * poll originates min truth / win-remove, never faked
 * seat-side (app may refuse close; that truth stands).
 * Kind 7 tray: id "tray:<icon>" (never start/identity/
 * profile markers) plus the owner hwnd/uID/callback/
 * version originated with the icon; apply posts the
 * real Shell_NotifyIcon callback (classic: wParam=uID,
 * lParam=WM_LBUTTONUP; VERSION_4: lParam low=event,
 * high=uID). Missing/invalid owner fields refuse
 * whole, apply fn never called, never faked.
 * Kind 8 tray-context (right-click): same id/owner
 * rules; apply posts WM_RBUTTONUP classic,
 * VERSION_4 WM_CONTEXTMENU (Microsoft
 * NOTIFYICONDATA). tray:start never kind 8.
 * Kind 9 tray-dblclick (double-click): same id/owner
 * rules; apply posts WM_LBUTTONDBLCLK classic and
 * VERSION_4 (mouse-message event, Microsoft
 * NOTIFYICONDATA). tray:start never kind 9.
 * Kind 10 tray-middleclick (middle-click): same
 * id/owner rules; apply posts WM_MBUTTONUP classic
 * and VERSION_4 (mouse-message event, Microsoft
 * NOTIFYICONDATA). tray:start never kind 10.
 * Kind 11 launch (Start right-click Open in guest):
 * id is the svc88 catalog app id (lowercase catalog
 * grammar, markers never). Launcher truth is real
 * guest enumeration (2026-12-24): each poll the Win32
 * source walks the user + common Start Menu Programs
 * folders, resolves every .lnk (IShellLink target /
 * arguments / working directory), and the core keeps
 * a launch registry id -> exact target/args/workdir,
 * id derived in core from the target exe basename
 * (sanitize_group shape, so notepad.exe -> notepad,
 * the catalog id convention). The target path never
 * crosses the seat: the guest is the authority for
 * its own exe paths, the seat carries launch|<id>|
 * guest byte-exact, and apply looks the id up in the
 * current registry only. Unknown/stale (shortcut
 * removed since last poll)/marker/bad id refuses -1,
 * launch fn never called, a path is never invented
 * from an app id. Registry refreshes every poll;
 * a whole-poll refusal clears it (fail closed).
 * Duplicate id exact (same target/args/workdir, the
 * user+common Start overlap) dedupes; conflicting
 * duplicate id, relative/control-char target, or
 * registry overflow skips that entry counted in
 * result launch_skipped, never a partial registration
 * and never a dead agent over one messy shortcut.
 * App id+name seat origination for the host catalog
 * is a later seam: svc86 tray cap 64 is the wrong
 * vehicle for a Start catalog, it needs its own
 * app table; labelled exact, not faked here.
 * Anything else refuses whole, apply fn never called.
 * Win32 apply in shell_agent_win.c, unproven in a real
 * guest; portable core here is harness-proven. */
#define SHELL_AGENT_INTENT_FOCUS 1
#define SHELL_AGENT_INTENT_START 2
#define SHELL_AGENT_INTENT_DISMISS 3
#define SHELL_AGENT_INTENT_RESTORE 4
#define SHELL_AGENT_INTENT_MINIMIZE 5
#define SHELL_AGENT_INTENT_CLOSE 6
#define SHELL_AGENT_INTENT_TRAY 7
#define SHELL_AGENT_INTENT_TRAY_CONTEXT 8
#define SHELL_AGENT_INTENT_TRAY_DBLCLICK 9
#define SHELL_AGENT_INTENT_TRAY_MIDDLECLICK 10
#define SHELL_AGENT_INTENT_LAUNCH 11
typedef int (*shell_agent_apply_fn)(void *ctx, int kind,
                                    uint64_t hwnd,
                                    uint32_t uid,
                                    uint32_t callback,
                                    uint32_t version);
int shell_agent_apply_intent(int kind, const char *id,
                             shell_agent_apply_fn apply_fn,
                             void *apply_ctx);
/* Kind 7 with originated owner fields (hwnd = owner). */
int shell_agent_apply_intent_ex(int kind, const char *id,
                                uint64_t hwnd, uint32_t uid,
                                uint32_t callback,
                                uint32_t version,
                                shell_agent_apply_fn apply_fn,
                                void *apply_ctx);

/* Kind 11 launch apply against the agent registry:
 * id exact catalog grammar, markers never, must be
 * in the current registry or refuse -1 with the
 * launch fn never called. On a hit the launch fn
 * receives the exact enumerated target/args/workdir
 * (Win32: ShellExecuteA open, shell_agent_win.c);
 * its result is returned exact (0 = launch accepted
 * by the shell, window truth originates next poll). */
typedef int (*shell_agent_launch_fn)(
    void *ctx, const struct shell_agent_launch *launch);
int shell_agent_apply_launch(struct shell_agent *a,
                             const char *id,
                             shell_agent_launch_fn launch_fn,
                             void *launch_ctx);

int shell_agent_poll(struct shell_agent *a,
                     shell_agent_read_fn read_fn,
                     void *read_ctx,
                     shell_agent_sink_fn sink_fn,
                     void *sink_ctx,
                     struct shell_agent_result *result);

#endif
