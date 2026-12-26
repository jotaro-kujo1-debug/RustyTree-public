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
 * present -- icon identity truth, not pixels), plus
 * trailing |px:<-|16:<hex>> (2026-12-24 tray icon
 * pixels: seat ring owns shared truth both sides
 * paint into; catalog win-<exe> art is wrong when
 * the real tray icon differs, so real guest pixels
 * cross: exactly 16x16 BGRA top-down row-major,
 * 1024 bytes as 2048 lowercase hex; 32x32 exceeds
 * the 4096 svc86 record cap. Agent always carries
 * it, px:- = none known, never fabricated; seat
 * refuses bad-tray-px whole, markers refuse px.
 * Extraction helper below converts an HICON-like
 * 16x16 BGRA bitmap buffer; Explorer TrayItem hIcon
 * is an Explorer-process handle, so enumeration
 * alone cannot extract -- px stays empty there
 * until an in-Explorer/owner helper feeds the
 * buffer, labelled exact, no guest run yet), plus
 * trailing |tooltip:<text|-> (2026-12-24 tray tooltip:
 * the real Shell_NotifyIcon szTip text Explorer stored
 * as szIconText, sanitized '|' -> '/' + printable
 * flatten + trim at origination, '-' = no tooltip
 * text known, never invented from the exe name -- the
 * tip field stays the button label with its exe
 * fallback, tooltip is hover truth only; agent always
 * carries it so a tooltip change/clear updates exact,
 * markers refuse it seat-side bad-tray-tooltip),
 * plus trailing |flash:1 on the win record after
 * |max:0|1 (2026-12-24 window attention/flashing:
 * guest app flashing its taskbar button, FlashWindowEx
 * / foreground-denied, originates from HSHELL_FLASH
 * shell-hook truth in shell_agent_win.c, clears on
 * activation; top+unfocused only, absent = not
 * flashing, clear re-originates remove+add without it;
 * seat refuses bad-flashing whole, host Olive task
 * button paints attention from this truth only),
 * plus trailing |tooltip:<text|-> on every win record
 * (2026-12-24 task-button tooltip: hover truth is the
 * window's real full title -- the button label elides
 * host-side -- sanitized + trimmed at origination,
 * top windows only, owned/popup and empty/lone-"-"
 * titles originate tooltip:- explicit none, never the
 * exe/group label dressed as hover truth; agent always
 * carries it so a title change/clear updates exact via
 * remove+re-add, seat refuses bad-win-tooltip whole,
 * old records parse tooltip-less), plus
 * toast-add|toast:<slug>|hwnd:<owner>|<title> /
 * toast-remove|toast:<slug> (2026-12-24 guest toast
 * origination: seat ring owns shared truth both sides
 * paint into; a guest notification is shell truth, so
 * the guest arm originates it in the exact host
 * grammar the plasma toast stack already paints --
 * slug [a-z0-9][a-z0-9._-]*, owner a current top
 * window in the same poll, title 1..128 sanitized +
 * trimmed, cap 8, re-add updates in place keeping
 * stack position, gone originates toast-remove before
 * the owner win-remove so no dangling owner ever
 * paints; identity/profile markers land earlier in
 * the same poll, so a toast never originates without
 * SID/session/profile truth beside it. Source shape
 * is the notification-listener seam in
 * shell_agent_win.c: balloon/toast windows do not
 * expose the owning app hwnd, so the Win32 source
 * honestly originates zero toasts until a listener
 * with owner truth feeds this set, labelled exact,
 * never an invented owner; fixture/harness sources
 * prove the origination path container-side), plus
 * jump-add|<app>|<pinned|recent|custom|task>|<order>|
 * <label>|<target> / jump-remove|<app>|<section>|
 * <order> (2026-12-24 taskbar Jump List: per-app
 * pinned/recent destinations + custom categories + app tasks are guest
 * profile truth, seat ring owns the shared list,
 * host Olive right-click paints it above the classic
 * window menu; order 0..15 per app+section, cap 64,
 * label 1..128 / target 1..256 sanitized + trimmed,
 * re-add same key updates in place, gone originates
 * jump-remove, markers land earlier in the same
 * poll. Source in shell_agent_win.c (2026-12-25):
 * per-app AutomaticDestinations compound files, the
 * filename AppID CRC-64 mapped back to a catalog id
 * through shell_agent_jump_appid_map against the
 * launch registry (unmapped/ambiguous files skip
 * exact, never invented; explicit-AppUserModelID
 * files map when a shortcut carries that exact
 * System.AppUserModel.ID, 2026-12-25),
 * DestList stream parsed by
 * shell_agent_jump_destlist_parse into pinned/recent
 * entries, CustomDestinations flat files parsed by
 * shell_agent_jump_custom_parse into task entries
 * (2026-12-25); harness proves mapper+parsers
 * container-side, guest run unproven), plus
 * app|<id>|<name>|<id>|-|guest|guest|<profile dir>|
 * save:<id>|<start 0|1> / app-remove|<id> and
 * assoc|<app>|<ext>|<prio>|<enabled 0|1>|<mime> /
 * assoc-remove|<app>|<ext> (2026-12-25 catalog+assoc
 * live origination: seat ring owns shared truth both
 * faces paint into, one catalog; svc86 accepted guest
 * app|/assoc| on all three faces but this agent never
 * originated them, so host Start painted a list the
 * guest never said. Catalog diffs from the real Start
 * enumeration launch registry already held (id from
 * target exe basename, shortcut name trimmed nonempty
 * or the entry does not originate, start = Programs
 * truth, pinned-only start=0, icon-ref id fallback,
 * sha '-' none known, profile-ref the sanitized
 * profile directory, save-ref save:<id> naming
 * convention only). Assoc diffs from the source assoc
 * set exact seat grammar; enabled naming an app
 * outside the current catalog refuses whole poll.
 * Order after identity/profile markers + pins:
 * assoc-remove gone, app-remove gone (seat cascade
 * drops its assocs, prev mirrors it), app add/update,
 * assoc add/update; unchanged repoll silent. Win32
 * assoc source enumerates per-user FileExts/UserChoice
 * (fallback HKCR ext default ProgId), maps ProgId
 * shell-open command exe + HKCR Content Type through
 * shell_agent_assoc_map below; unmapped/bad entries
 * skip, never invented, labelled exact).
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
/* Tray px value "16:<2048 hex>" length (svc86). */
#define SHELL_AGENT_TRAY_PX_LEN 2051u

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
    int maximized; /* IsZoomed truth, top only */
    int fullscreen; /* style-strip+rcMonitor, top only */
    int flashing; /* HSHELL_FLASH truth, top+unfocused */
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
    /* Px pixel payload "16:<2048 lower hex>" (16x16
     * BGRA), empty = none known (originates px:-).
     * Bad shape refuses whole poll. */
    char px[SHELL_AGENT_TRAY_PX_LEN + 1];
    /* Tooltip hover text (szTip/szIconText truth),
     * empty = none known (originates tooltip:-),
     * never the exe-name label fallback. Core
     * sanitizes + trims; lone "-" reads as none. */
    char tooltip[SHELL_AGENT_MAX_TITLE + 1];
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
 * "tray:<owner_hwnd>-<uid>", tip label from szIconText
 * (WCHAR flattened to printable ASCII, '?' otherwise;
 * empty icon text falls back to the szExeName basename
 * Explorer stored, never invented text), tooltip from
 * szIconText only (empty = none, tooltip:- on the
 * wire, the exe fallback never becomes a tooltip).
 * Returns 0 ok, -1 refuse (out zeroed). */
int shell_agent_tray_from_explorer(const unsigned char *raw,
                                   size_t len,
                                   struct shell_agent_tray *out);
/* Tray pixel extraction (2026-12-24): convert one
 * HICON-like bitmap buffer to the svc86 px value
 * "16:<2048 lowercase hex>". Exact shape only:
 * w=h=16, BGRA bytes top-down row-major, stride
 * >= 64 bytes/row (padding skipped), cap must hold
 * SHELL_AGENT_TRAY_PX_LEN + NUL. Anything else
 * refuses whole (-1, out empty when cap > 0) --
 * no rescale, no fabricated pixels. Membrane: the
 * harness synthesizes a known pattern; no real
 * guest HICON has fed this yet. */
int shell_agent_tray_px_from_bgra(
    const unsigned char *bgra, uint32_t w, uint32_t h,
    uint32_t stride, char *out, size_t cap);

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
    /* Pinned taskbar truth (2026-12-24): source
     * enumerates the real per-user pinned-shortcut
     * folder (%AppData%\Microsoft\Internet
     * Explorer\Quick Launch\User Pinned\TaskBar,
     * .lnk per pin) beside Start Programs; pinned=1
     * entries also register launch truth so a
     * pinned-only app still launches kind 11.
     * pin_order is enumeration order (name-sorted
     * shortcut order in the Win32 source); the
     * Taskband registry order blob is not parsed
     * yet, labelled exact. Core validates pinned
     * 0|1 and unique order 0..63 among pinned,
     * bad entries skip counted like launch. */
    int pinned;
    uint32_t pin_order;
    /* Start-menu truth (2026-12-25 catalog live
     * origination): 1 = enumerated from Start Menu
     * Programs, 0 = pinned-folder only. Core merges
     * duplicates with OR, validates 0|1, and carries
     * it as the app| start field exact. */
    int start;
    /* Explicit AppUserModelID truth (2026-12-25):
     * System.AppUserModel.ID (PKEY_AppUserModel_ID)
     * read from the shortcut property store in
     * shell_agent_win.c, empty = none known. This is
     * the string AutomaticDestinations filenames hash
     * for explicit-ID apps (not a path), so the jump
     * mapper hashes it as one more candidate. Core
     * keeps it only when exact AUMID shape (1..128
     * printable ASCII, no spaces -- Microsoft
     * AppUserModelIDs); a bad value reads as none,
     * never truncated into a wrong hash. */
    char app_user_model_id[129];
};
#define SHELL_AGENT_MAX_PINS 64u
#define SHELL_AGENT_MAX_TOASTS 8u /* plasma toast cap */
/* One guest notification (toast/balloon truth): id is
 * "toast:<slug>" exact host grammar, owner_hwnd the
 * top window a host toast click raises, title the
 * notification text (core sanitizes + trims, empty
 * refuses whole poll). Origination carries all three
 * or the toast does not originate: a click that
 * cannot raise the real owner is never faked. */
struct shell_agent_toast {
    char id[SHELL_AGENT_MAX_ID + 1];
    uint64_t owner_hwnd;
    char title[SHELL_AGENT_MAX_TITLE + 1];
};
#define SHELL_AGENT_MAX_JUMPS 64u
/* One Jump List destination/task: app catalog id,
 * section pinned/recent/custom/task, order 0..15, label
 * paint text, target guest-local path/verb argument
 * the kind-16 apply executes -- target originates
 * guest->seat as truth but never crosses back from
 * the host click (key only). */
struct shell_agent_jump {
    char app[SHELL_AGENT_MAX_ID + 1];
    char section[8];
    uint32_t order;
    char label[SHELL_AGENT_MAX_TITLE + 1];
    char target[257];
};
struct shell_agent_pin_prev {
    char id[SHELL_AGENT_MAX_ID + 1];
    uint32_t order;
};
#define SHELL_AGENT_MAX_ASSOCS 512u /* svc86 assoc cap */
/* One guest file association (2026-12-25 catalog+assoc
 * live origination): app catalog id, ext slug, priority
 * (canonical decimal on the wire), enabled 0|1, mime
 * type/subtype exact seat grammar. Enabled naming an
 * app outside the current catalog set refuses the
 * whole poll (seat stale-app, never originate a record
 * the seat refuses); disabled may name none. Source
 * seam in shell_agent_win.c: real associations live in
 * per-user UserChoice/ProgId registry truth, mapped by
 * shell_agent_assoc_map (command exe basename derived
 * exact as catalog id, must name a named launch entry,
 * Content Type mime exact seat grammar or skip).
 * Never an invented association; harness proves the
 * mapper container-side, guest run unproven. */
struct shell_agent_assoc {
    char app[SHELL_AGENT_MAX_ID + 1];
    char ext[33];
    int32_t prio;
    int enabled;
    char mime[129];
};
/* Catalog truth last accepted (app|/app-remove| diff):
 * id + trimmed name + profile-ref + start, the fields
 * that can change under one id. Icon-ref is the id
 * (app-catalog fallback precedent), sha '-' none
 * known, sides/preferred guest, save-ref save:<id>
 * seat naming convention (no save location verified,
 * established=false). */
struct shell_agent_app_prev {
    char id[SHELL_AGENT_MAX_ID + 1];
    char name[SHELL_AGENT_MAX_TITLE + 1];
    char profile[SHELL_AGENT_MAX_TITLE + 1];
    int start;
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
    uint32_t *nlaunch,
    struct shell_agent_toast *toast, uint32_t toast_cap,
    uint32_t *ntoast,
    struct shell_agent_jump *jump, uint32_t jump_cap,
    uint32_t *njump,
    struct shell_agent_assoc *assoc, uint32_t assoc_cap,
    uint32_t *nassoc);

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
    uint32_t pins_registered; /* pinned truth now */
    uint32_t toasts_registered; /* toast truth now */
    uint32_t jumps_registered; /* jump truth now */
    uint32_t apps_registered; /* catalog truth now */
    uint32_t assocs_registered; /* assoc truth now */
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
    uint32_t maximized;
    uint32_t fullscreen;
    uint32_t flashing;
    /* Task-button tooltip hover text (full title,
     * top only), empty = tooltip:- on the wire. */
    char tooltip[SHELL_AGENT_MAX_TITLE + 1];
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
    /* Pinned truth, last accepted set (pin-add/
     * update/remove diff, markers first). */
    struct shell_agent_pin_prev
        prev_pin[SHELL_AGENT_MAX_PINS];
    uint32_t nprev_pin;
    /* Toast truth, last accepted set in stack order
     * (toast-add re-add updates in place, position
     * kept; toast-remove diff runs before win-remove). */
    struct shell_agent_toast
        prev_toast[SHELL_AGENT_MAX_TOASTS];
    uint32_t nprev_toast;
    /* Jump List truth, last accepted set (jump-add
     * re-add updates in place, position kept). */
    struct shell_agent_jump
        prev_jump[SHELL_AGENT_MAX_JUMPS];
    uint32_t nprev_jump;
    /* Catalog truth, last accepted set (app re-add
     * updates in place, position kept both sides;
     * app-remove cascades assocs seat-side exact). */
    struct shell_agent_app_prev
        prev_app[SHELL_AGENT_MAX_LAUNCH];
    uint32_t nprev_app;
    /* Assoc truth, last accepted set (assoc re-add
     * updates in place, position kept both sides). */
    struct shell_agent_assoc
        prev_assoc[SHELL_AGENT_MAX_ASSOCS];
    uint32_t nprev_assoc;
    /* Frame truth last deposited (svc87 origination,
     * 2026-12-25): per-hwnd seq + checksum/geometry
     * of the last accepted deposit, so an unchanged
     * capture deposits nothing and seq only advances
     * on a real change. Entries for gone windows are
     * kept (hwnd reuse must not restart seq under a
     * seat surface that already holds a higher one). */
    struct shell_agent_frame_prev {
        uint64_t hwnd;
        uint64_t seq;
        uint32_t checksum;
        int32_t x, y;
        uint32_t w, h;
    } prev_frame[SHELL_AGENT_MAX_WINS];
    uint32_t nprev_frame;
    /* Cursor truth last deposited (svc87 verb 11,
     * 2026-12-25): one guest pointer, seq monotonic
     * agent-global so per-hwnd seat seq never rewinds
     * when the pointer crosses windows. */
    struct shell_agent_cursor_prev {
        uint64_t hwnd;
        uint64_t seq;
        uint32_t shape;
        int present;
    } prev_cursor;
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
 * Kind 12 maximize (classic task menu Maximize):
 * id "hwnd:<n>"; guest applies real ShowWindow
 * SW_MAXIMIZE verified IsZoomed, next poll originates
 * max:1 truth (win 13-field trailing |max:0|1 after
 * grab/min, max:1 top only), never faked seat-side.
 * Kind 13 task-restore (menu Restore, minimized or
 * maximized): guest applies ShowWindow SW_RESTORE
 * verified not-IsZoomed and not-IsIconic, next poll
 * re-originates clearing max/min truth; kind 4
 * click-restore stays the button-click path.
 * Duplicate id exact (same target/args/workdir, the
 * user+common Start overlap) dedupes; conflicting
 * duplicate id, relative/control-char target, or
 * registry overflow skips that entry counted in
 * result launch_skipped, never a partial registration
 * and never a dead agent over one messy shortcut.
 * Kind 14 pin / kind 15 unpin (pinned row
 * 2026-12-24): host Pin/Unpin crosses as pin|/
 * unpin| intent; guest creates/deletes the real
 * pinned-folder shortcut and next poll originates
 * pin-add/pin-remove truth with identity/profile
 * markers, host quick-launch paints that truth
 * only.
 * Kind 16 jump (Jump List 2026-12-24): host click
 * crosses as jump|<app>|<section>|<order> intent,
 * drained id "app:section:order"; guest looks the
 * key up in last accepted jump truth and executes
 * that originated target, never a host-named path.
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
#define SHELL_AGENT_INTENT_MAXIMIZE 12
#define SHELL_AGENT_INTENT_TASK_RESTORE 13
#define SHELL_AGENT_INTENT_PIN 14
#define SHELL_AGENT_INTENT_UNPIN 15
#define SHELL_AGENT_INTENT_JUMP 16
#define SHELL_AGENT_INTENT_TASK_ORDER 17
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
/* Kind 14 pin / kind 15 unpin against current
 * truth: id exact catalog grammar, markers never.
 * Pin requires the id in the current launch
 * registry (real target known) and not already
 * pinned in last accepted truth; unpin requires
 * currently pinned (registry entry passed when
 * known, else a name-only entry with empty target
 * so a stale pin still unpins clean). Pin fn
 * receives kind + entry; Win32 creates/deletes
 * the real pinned-folder shortcut, next poll
 * re-originates pin-add/pin-remove, never faked
 * seat-side. Refuse -1, fn uncalled. */
typedef int (*shell_agent_pin_fn)(
    void *ctx, int kind,
    const struct shell_agent_launch *launch);
int shell_agent_apply_pin(struct shell_agent *a,
                          int kind, const char *id,
                          shell_agent_pin_fn pin_fn,
                          void *pin_ctx);
/* Kind 16 jump against last accepted truth: id is
 * "app:section:order" exact; stale/bad refuses -1,
 * jump fn uncalled. On a hit the fn receives the
 * originated entry (Win32: ShellExecuteA open the
 * target, shell_agent_win.c). */
typedef int (*shell_agent_jump_fn)(
    void *ctx, const struct shell_agent_jump *jump);
int shell_agent_apply_jump(struct shell_agent *a,
                           const char *id,
                           shell_agent_jump_fn jump_fn,
                           void *jump_ctx);

/* Frame origination (2026-12-25 weave): relevance
 * plain -- seat ring owns shared truth both sides
 * paint into; svc87 deposit/pull-pixels + presenter
 * paint + drained-input SendInput all existed, but
 * nothing in the guest originated a frame, so the
 * host Olive face only ever painted stub deposits.
 * After a shell poll lands, this captures each
 * current non-minimized window through the injected
 * capture fn (Win32: PrintWindow PW_RENDERFULLCONTENT
 * into a 32bpp top-down DIB, shell_agent_win.c),
 * deposits native size through svc87 chunked
 * transport (verbs 6-8; no real IVSHMEM surface in
 * tree) at the real window x/y, downscaling BGRA
 * nearest-neighbour to the inline cap only past the
 * native cap (labelled membrane), through
 * the sink (seat_frame_deposit, same svc87 binding
 * gate as the wire) under the identity SID/session
 * this agent originated. Unchanged capture (same
 * checksum/geometry) deposits nothing; seq advances
 * only on accepted change; blank all-zero capture
 * refuses that window (PrintWindow failure shape,
 * never a zero placeholder); minimized windows
 * skip; one window's capture/sink refusal never
 * blocks the rest and never advances its seq, so
 * the next poll retries it exact. No identity
 * originated = whole frame poll refused, zero
 * captures. Alpha is forced opaque (PrintWindow
 * alpha is not window transparency truth).
 * established=false always; guest run Mikal exact
 * yes. */
#define SHELL_AGENT_FRAME_MAX_BYTES 61440u
#define SHELL_AGENT_FRAME_MAX_DIM 1024u
/* Native chunked cap (svc87 verbs 6-8 mirror). */
#define SHELL_AGENT_FRAME_NATIVE_MAX_BYTES 33177600u
#define SHELL_AGENT_FRAME_NATIVE_MAX_DIM 8192u
/* Capture one window: 0 ok with rect + BGRA
 * top-down pixels (stride >= w*4) valid until the
 * next capture call, -1 refused whole. */
typedef int (*shell_agent_capture_fn)(
    void *ctx, uint64_t hwnd, int32_t *x, int32_t *y,
    uint32_t *w, uint32_t *h, const uint8_t **pixels,
    uint32_t *stride);
/* Deposit one fitted frame: 1 accepted, 0 refused
 * by seat state, -1 malformed (seat_frame_deposit
 * shape). */
typedef int (*shell_agent_frame_sink_fn)(
    void *ctx, uint32_t session, const char *sid,
    uint64_t hwnd, uint64_t seq, int32_t x, int32_t y,
    uint32_t w, uint32_t h, const uint8_t *pixels,
    size_t pixel_len);
struct shell_agent_frame_result {
    uint32_t deposited;
    uint32_t unchanged;
    uint32_t refused; /* capture/blank/sink, per window */
    uint32_t skipped; /* minimized */
    int established;  /* always 0 */
};
/* Fit native w/h into the svc87 inline cap by an
 * integer divisor (aspect kept, never upscale).
 * 0 ok, -1 bad dims. */
int shell_agent_frame_fit(uint32_t w, uint32_t h,
                          uint32_t *out_w,
                          uint32_t *out_h);
/* Downscale/copy BGRA into dst (cap bytes) at the
 * fitted size, alpha forced 255. Returns fitted
 * pixel bytes, 0 refused whole. */
size_t shell_agent_frame_downscale(
    const uint8_t *src, uint32_t w, uint32_t h,
    uint32_t stride, uint8_t *dst, size_t cap,
    uint32_t *out_w, uint32_t *out_h);
/* Poll frames once. 0 = ran (per-window outcomes in
 * result), 1 = whole poll refused before any
 * capture (no/bad identity, bad args). */
int shell_agent_frame_poll(
    struct shell_agent *a,
    shell_agent_capture_fn capture_fn, void *capture_ctx,
    shell_agent_frame_sink_fn sink_fn, void *sink_ctx,
    struct shell_agent_frame_result *result);

/* Cursor origination (2026-12-25 weave): relevance
 * plain -- seat ring owns shared truth both sides
 * paint into; host hover/input crossed guest-ward but
 * the guest cursor shape (text/wait/resize/...) never
 * crossed back, so the host face always showed its
 * default arrow over guest windows. After a shell
 * poll lands, read the one guest pointer (Win32:
 * GetCursorInfo + WindowFromPoint root, standard
 * IDC_* handle match only, shell_agent_win.c) and
 * deposit shape changes through svc87 verb 11 under
 * the originated identity. Unknown/custom cursor =
 * refused whole, nothing deposited, never guessed.
 * Pointer over no originated window deposits a
 * default reset for the previous hwnd (leave/close
 * reset guest-side). Unchanged deposits nothing.
 * established=false always; guest run Mikal exact
 * yes. Shape codes mirror seat_core SEAT_CURSOR_*. */
/* Read pointer: 0 ok (hwnd root under pointer or 0,
 * shape 0..14), -1 unknown/custom/unreadable. */
typedef int (*shell_agent_cursor_fn)(
    void *ctx, uint64_t *hwnd, uint32_t *shape);
typedef int (*shell_agent_cursor_sink_fn)(
    void *ctx, uint32_t session, const char *sid,
    uint64_t hwnd, uint64_t seq, uint32_t shape);
struct shell_agent_cursor_result {
    uint32_t deposited;
    uint32_t unchanged;
    uint32_t refused; /* unknown/custom/sink */
    uint32_t reset;   /* default reset deposited */
    int established;  /* always 0 */
};
int shell_agent_cursor_poll(
    struct shell_agent *a,
    shell_agent_cursor_fn cursor_fn, void *cursor_ctx,
    shell_agent_cursor_sink_fn sink_fn, void *sink_ctx,
    struct shell_agent_cursor_result *result);

/* UserChoice/ProgId assoc mapping (2026-12-25):
 * portable half of the Win32 assoc enumeration.
 * ext (leading dot optional) + ProgId shell-open
 * command + Content Type mime -> one enabled prio-0
 * (the default handler) assoc, only when the command
 * exe basename derives (sanitize_group exact, same as
 * catalog id derivation) to a launch entry whose name
 * is trimmed-nonempty (so core catalog will carry it;
 * enabled naming no catalog app would refuse the
 * whole poll). Quoted command path taken exact;
 * unquoted taken through the first .exe. Ext/mime
 * lowercased, exact seat grammar or skip. Returns 1
 * mapped into *out, 0 skip (never invented, never a
 * whole-poll refusal for one bad registry entry). */
int shell_agent_assoc_map(const char *ext,
                          const char *command,
                          const char *mime,
                          const struct shell_agent_launch *launch,
                          uint32_t nlaunch,
                          struct shell_agent_assoc *out);

/* AutomaticDestinations app-id mapping (2026-12-25):
 * portable half of the Win32 Jump List enumeration.
 * The .automaticDestinations-ms filename is a 16-hex
 * AppID: CRC-64 (poly 0x92C64265D32139A4 used as the
 * reflected table poly, init all-ones, no final xor)
 * over the uppercase UTF-16LE AppUserModelID string
 * or exe path after KNOWNFOLDERID normalization
 * (Hexacorn appid_calc research; verified here
 * against the published Notepad x64/x86 and explicit
 * AppUserModelID values). This maps a filename (or
 * bare 16-hex id) back to catalog truth by hashing
 * candidate forms of every named launch-registry
 * target (raw path + known-folder GUID forms for
 * System/SystemX86/Windows/ProgramFiles(+Common)/
 * ProgramData/Public/Roaming/Local/LocalLow/Profile
 * roots) plus each entry's explicit
 * app_user_model_id string when exact AUMID shape,
 * and requiring exactly one distinct catalog id to
 * match (the same explicit ID on two catalog apps
 * is ambiguous and skips). Unmapped and ambiguous
 * ids skip (return 0, never invented, never
 * whole-poll refusal). Returns 1 with the catalog
 * id in out. */
int shell_agent_jump_appid_map(
    const char *filename,
    const struct shell_agent_launch *launch,
    uint32_t nlaunch, char *out, size_t cap);

/* DestList stream parse (2026-12-25): the index
 * stream inside an AutomaticDestinations compound
 * file (libyal Jump lists format: 32-byte header,
 * version 1..4, entry count; variable entries, pin
 * status i32 at 108 (-1 unpinned, >=0 pinned), path
 * UTF-16LE at 114 v1 / 130 v2+ with u16 char count
 * just before it, 4-byte trailer v2+). Emits jump
 * entries for app: section pinned/recent from pin
 * status, order sequential per section in DestList
 * order (cap 16/section, extras skip), label the
 * path basename, target the path exact (flattened
 * printable ASCII like tray text). Entries whose
 * target/label do not fit skip exact, never
 * truncated into a wrong path. Empty stream = zero
 * entries ok. Malformed/truncated/count-mismatch
 * refuses whole (-1, *nout=0): a half-parsed list
 * never originates. Task entries live in
 * CustomDestinations, not here, labelled exact. */
int shell_agent_jump_destlist_parse(
    const unsigned char *data, size_t len,
    const char *app, struct shell_agent_jump *out,
    uint32_t cap, uint32_t *nout);

/* CustomDestinations parse (2026-12-25): relevance
 * plain -- seat ring owns shared truth both faces
 * paint into, one catalog; AutomaticDestinations
 * pinned/recent originated but the app's own Tasks
 * (CustomDestinations, ICustomDestinationList::
 * AddUserTasks) never did, so host Olive right-click
 * painted no guest task verbs. Flat file (libyal
 * Jump lists format section 3): header version 2 +
 * category count + unknown-empty, then categories
 * (type 0 custom: u16 name chars + UTF-16LE name +
 * entry count + entries; type 1 known: identifier
 * 1 frequent / 2 recent, no entries; type 2 user
 * tasks: entry count + entries), each category
 * closed by footer 0xbabffbab. Entry is a shell
 * object: Shell Link CLSID + MS-SHLLINK shortcut
 * (bare shortcut also accepted, both framings
 * documented; anything else refuses whole). The
 * shortcut is walked exact (header/IDList/LinkInfo/
 * StringData/ExtraData sizes) to find its end --
 * there is no per-entry length. Type-0 custom
 * categories emit section custom (2026-12-25 custom
 * section: order sequential across custom
 * categories cap 16, label "<category>: <title or
 * target basename>", unnamed/oversize/indirect
 * skips exact, never mapped to recent). Type-2
 * tasks emit (section task, order sequential cap 16):
 * label is the System.Title (PKEY_Title) property-
 * store string, the display name Microsoft requires
 * on task links (description is tooltip only, never
 * the label; no title = separator, skipped exact;
 * indirect "@dll,-id" title skipped, unresolved in
 * portable core, never painted raw); target is the
 * LinkInfo local path, with arguments carried as
 * "\"<path>\" <args>" when present so kind-16 apply
 * splits exe/args exact. Type-1 known categories
 * carry no entries.
 * Entries with no local target or oversize
 * label/target skip exact, never truncated.
 * Malformed/truncated/bad-footer/count-mismatch
 * refuses whole (-1, *nout=0). Empty file = zero
 * ok. Filename AppID mapping is the same
 * shell_agent_jump_appid_map (now accepting the
 * .customDestinations-ms suffix too). */
int shell_agent_jump_custom_parse(
    const unsigned char *data, size_t len,
    const char *app, struct shell_agent_jump *out,
    uint32_t cap, uint32_t *nout);

int shell_agent_poll(struct shell_agent *a,
                     shell_agent_read_fn read_fn,
                     void *read_ctx,
                     shell_agent_sink_fn sink_fn,
                     void *sink_ctx,
                     struct shell_agent_result *result);

#endif
