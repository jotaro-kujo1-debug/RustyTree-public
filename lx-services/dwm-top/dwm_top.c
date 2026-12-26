/* DWM-on-top userspace presenter harness: frame pacing / tear-free seam.
 *
 * The old harness composited into one static framebuffer and dumped it:
 * presenting that buffer while composing is exactly how tearing happens.
 * This version mirrors the contract the real donor presenter
 * (donors/code/nekont/ntview-wl.c, untouched) already uses on Wayland:
 *
 *   writer (win32k/DWM side)  publishes each finished frame into the
 *                             shared framebuffer inside a seqlock
 *                             (seq odd while writing, even when whole)
 *   presenter (host side)     copies a frame out only if the seq was
 *                             even and unchanged across the copy,
 *                             retries otherwise -- never a torn frame
 *   mailbox                   latest whole frame wins; frames the
 *                             presenter cannot show at the refresh
 *                             rate are coalesced/skipped, not queued
 *   pacing                    one present per refresh deadline
 *                             (60 Hz default, RT_PRESENT_HZ overrides),
 *                             absolute-deadline sleep, no drift
 *
 * Proof: every presented frame's checksum must equal the checksum of
 * exactly one published frame (recomputed from its seq). A torn frame
 * mixes two seqs and cannot match. Final presented frame is dumped as
 * PPM (argv[1], default dwm-top.ppm) and pixel-checked: black desktop,
 * Luna Olive taskbar, green start, title bar.
 *
 * Membrane/container only: no Wayland compositor, no dwm.exe (donor
 * ntlayer/sysroot absent in this checkout). Bare-metal proof is Mikal's.
 */
#define _POSIX_C_SOURCE 200809L
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define W 640
#define H 480
#define NFRAMES 294 /* writer publishes at ~2x refresh: mailbox must coalesce */

static unsigned shared_fb[W * H];   /* the memfd-shaped scan-out buffer */
static atomic_uint seq;             /* seqlock: odd = writer inside */
static atomic_int writer_done;

/* --- start-menu interaction seam (own code) ---
 * Pointer hit-test on the green start button toggles a classic
 * two-column Olive menu overlay (dark olive, no white flash).
 * Second start click, click outside, item select, or Esc closes.
 * Selecting an item records intent; the harness itself spawns
 * nothing. If RT_MENU_LAUNCH_HELPER is set, the recorded intent
 * label is handed to that own-code helper (menu-launch.sh) after
 * the present loop: launch-plan validation + seat create-process
 * default-deny decide, fail closed, exact status line. Helper
 * set without RT_MENU_LAUNCH_EXPECT_RC fails the harness.
 * RT_MENU_INTENT_ITEM (0-11, default 6 SETTINGS) picks which item
 * the scripted click selects, so each launch status is a harness
 * leg with the same pixel checks. Out-of-bounds input is
 * rejected with no state change. Input here is a deterministic
 * scripted sequence in the harness: scripted-input membrane, no
 * real Wayland input claim.
 *
 * Programs submenu (RT_MENU_PROGRAMS=1, helper required): the
 * presenter queries the real discovery path (helper
 * --list-programs, fork/exec, no shell) before the present
 * loop and renders the discovered entries in a submenu panel
 * beside the start menu, 10 rows per page (page follows the
 * scripted RT_MENU_PROGRAM_INDEX, default 0; names over 26
 * chars clip with a '>' marker, counted in the status line,
 * the full name still launches). Clicking PROGRAMS opens the
 * submenu; clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper --program
 * '<relative name>' (fork/exec argv, never shell-quoted, so
 * quotes/$() in a discovered name are inert) through the same
 * fenced lnk-parse/launch-plan/seat svc5 default-deny path.
 * Empty discovery renders NO PROGRAMS, refused/malformed
 * discovery renders REFUSED + reason; either, or a scripted
 * index with no rendered row, selects nothing and spawns
 * nothing. LOG OFF/SHUT DOWN and conf items are unchanged.
 *
 * Desktop icons (RT_DESKTOP_ICONS=1, helper required): the
 * presenter queries real Desktop discovery (helper
 * --list-desktop, fork/exec, no shell) before the present
 * loop and renders the discovered shortcuts as icon tiles
 * with labels in a left column on the black desktop (icons
 * left, desktop never white; columns wrap right after 6
 * rows, at most 42 tiles rendered; names over 9 chars clip
 * with a '>' marker, counted, the full name still
 * launches). The scripted RT_DESKTOP_ICON_INDEX click
 * (menu closed, as on a real desktop) records that exact
 * entry and, after the loop, launches it via helper
 * --desktop-item '<name>' (fork/exec argv, quotes/$()
 * inert) through the same fenced lnk-parse/launch-plan/
 * seat svc5 default-deny path. Empty discovery renders no
 * icons; refused/malformed renders REFUSED + reason at the
 * top-left; either, or a scripted index with no rendered
 * tile, selects nothing and spawns nothing. May combine
 * with RT_MENU_PROGRAMS=1 (both selections launch).
 *
 * Taskbar pinned apps (RT_TASKBAR_PINNED=1, helper
 * required): relevance -- UE-V + NK arms + Wine Mono +
 * fences, one root/session/shell/profile; a real Windows
 * taskbar shows the profile's pinned shortcuts right of
 * the start button and clicking one launches it. The
 * presenter queries real pinned discovery (helper
 * --list-pinned, fork/exec, no shell) before the present
 * loop and renders pinned buttons on the Olive taskbar
 * right of the green start button (start click never
 * swallowed: buttons start at x=94, start is 0..90; tray
 * area x>=544 reserved). At most 5 buttons fit the 640px
 * taskbar, overflow beyond that is counted exact in the
 * status line, never silently dropped; labels over 9
 * chars clip with a '>' marker, counted, the full name
 * still launches. Precedence exact: while the start menu
 * is open a pinned-button click is blocked (counted
 * blocked=N, selects/spawns nothing, menu stays open);
 * the scripted RT_PINNED_INDEX click with the menu closed
 * records that exact entry and, after the loop, launches
 * it via helper --pinned-item '<name>' (fork/exec argv,
 * quotes/$() inert) through the same fenced lnk-parse/
 * launch-plan/seat svc5 default-deny path. Empty
 * discovery renders no pinned buttons; refused/malformed
 * renders REFUSED + reason on the taskbar; either, or a
 * scripted index with no rendered button (out-of-range
 * or overflowed), selects nothing and spawns nothing.
 * May combine with RT_MENU_PROGRAMS=1 and
 * RT_DESKTOP_ICONS=1 (all selections launch).
 *
 * Start Menu pinned apps (RT_START_PINNED=1, helper
 * required): relevance -- UE-V + NK arms + Wine Mono +
 * fences, one root/session/shell/profile; a real Windows
 * Start Menu shows the profile's pinned shortcuts and
 * selecting one launches it. The presenter queries real
 * Start-pinned discovery (helper --list-start-pinned,
 * fork/exec, no shell) before the present loop and
 * renders pinned rows in a panel directly above the
 * Olive start menu (x=0..380, y=0..120, header + 4 rows;
 * the menu items and the Programs submenu beside the
 * menu keep their exact geometry). Overflow beyond the
 * 4 rows that fit is counted exact in the status line
 * and the panel header, never silently dropped; labels
 * over 44 chars clip with a '>' marker, counted, the
 * full name still launches. The scripted
 * RT_START_PINNED_INDEX selection with the menu open
 * records that exact entry and, after the loop, launches
 * it via helper --start-pinned-item '<name>' (fork/exec
 * argv, quotes/$() inert) through the same fenced
 * lnk-parse/launch-plan/seat svc5 default-deny path.
 * Empty discovery renders no panel (pixel diff exactly
 * 0); refused/malformed renders REFUSED + reason in the
 * panel; either, or a scripted index with no rendered
 * row (out-of-range or overflowed), selects nothing and
 * spawns nothing. May combine with RT_MENU_PROGRAMS=1,
 * RT_DESKTOP_ICONS=1, and RT_TASKBAR_PINNED=1 (all
 * selections launch). LOG OFF/SHUT DOWN unchanged.
 *
 * Recent items (RT_RECENT=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu shows Recent items from the profile's Recent
 * folder, and without it the shell cannot reopen
 * recently used apps/documents like Windows. The
 * presenter queries real Recent discovery (helper
 * --list-recent, fork/exec, no shell; the helper
 * orders most-recent-first by .lnk mtime) before the
 * present loop and renders RECENT rows in a panel
 * above the Programs submenu, beside the Start-pinned
 * panel (x=380..620, y=0..120, header + 4 rows; menu
 * items, Programs submenu, and Start-pinned geometry
 * never move). Overflow beyond the 4 rows that fit is
 * counted exact in the status line and the panel
 * header, never silently dropped; labels over 26
 * chars clip with a '>' marker, counted, the full
 * name still launches. The scripted RT_RECENT_INDEX
 * selection with the menu open records that exact
 * entry and, after the loop, launches it via helper
 * --recent-item '<name>' (fork/exec argv, quotes/$()
 * inert) through the same fenced lnk-parse/launch-
 * plan/seat svc5 default-deny path. Empty discovery
 * renders the panel with NO RECENT; refused/malformed
 * renders REFUSED + reason in the panel; either, or a
 * scripted index with no rendered row (out-of-range
 * or overflowed), selects nothing and spawns nothing.
 * May combine with RT_MENU_PROGRAMS=1,
 * RT_DESKTOP_ICONS=1, RT_TASKBAR_PINNED=1, and
 * RT_START_PINNED=1 (all selections launch; a Recent
 * selection closes the menu, so the scripted
 * Start-pinned click reopens it first -- opens/closes
 * each +1 exactly in that combination). LOG OFF/SHUT
 * DOWN unchanged.
 *
 * Documents submenu (RT_DOCUMENTS=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu Documents entry opens the user's Documents, and
 * without it the shell cannot reach profile documents
 * like Windows. The presenter queries real Documents
 * discovery (helper --list-documents, fork/exec, no
 * shell; flat .lnk shortcuts in the profile Documents
 * folder only -- regular documents have no fenced
 * association opener yet and are counted skipped by
 * the helper, never opened or faked) before the
 * present loop. Clicking the DOCUMENTS row opens a
 * DOCUMENTS submenu panel beside the Olive start menu
 * in the same geometry as the Programs submenu (the
 * two submenus are mutually exclusive; menu items,
 * Start-pinned, and Recent geometry never move), 10
 * rows per page, page follows the scripted
 * RT_DOCUMENTS_INDEX, names over 26 chars clip with a
 * '>' marker counted, the full name still launches.
 * Clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper
 * --documents-item '<name>' (fork/exec argv, quotes/
 * $() inert) through the same fenced lnk-parse/
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the target. Empty discovery renders
 * NO DOCUMENTS; refused/malformed renders REFUSED +
 * reason; either, or a scripted index with no rendered
 * row, selects nothing and spawns nothing. May combine
 * with RT_MENU_PROGRAMS=1, RT_DESKTOP_ICONS=1,
 * RT_TASKBAR_PINNED=1, RT_START_PINNED=1, and
 * RT_RECENT=1 (all selections launch; a Documents
 * selection closes the menu, so the scripted Recent /
 * Start-pinned clicks reopen it first -- opens/closes
 * each +1 exactly when Documents selected and either
 * of those modes runs). LOG OFF/SHUT DOWN unchanged.
 *
 * Pictures submenu (RT_PICTURES=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu Pictures entry opens the user's Pictures, and
 * without it the shell cannot reach profile pictures
 * like Windows. The presenter queries real Pictures
 * discovery (helper --list-pictures, fork/exec, no
 * shell; flat .lnk shortcuts in the profile Pictures
 * folder only -- regular picture files have no fenced
 * association opener yet and are counted skipped by
 * the helper, never opened or faked) before the
 * present loop. Clicking the PICTURES row (menu item
 * 2, between DOCUMENTS and SETTINGS; the menu is two
 * columns of five rows, second column's last row
 * empty) opens a PICTURES submenu panel beside the
 * Olive start menu in the same geometry as the
 * Programs/Documents submenus (all three mutually
 * exclusive; Start-pinned and Recent geometry never
 * move), 10 rows per page, page follows the scripted
 * RT_PICTURES_INDEX, names over 26 chars clip with a
 * '>' marker counted, the full name still launches.
 * Clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper
 * --pictures-item '<name>' (fork/exec argv, quotes/
 * $() inert) through the same fenced lnk-parse/
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the target. Empty discovery renders
 * NO PICTURES; refused/malformed renders REFUSED +
 * reason; either, or a scripted index with no rendered
 * row, selects nothing and spawns nothing. May combine
 * with RT_MENU_PROGRAMS=1, RT_DESKTOP_ICONS=1,
 * RT_TASKBAR_PINNED=1, RT_START_PINNED=1, RT_RECENT=1,
 * and RT_DOCUMENTS=1 (all selections launch; a
 * Pictures selection closes the menu, so the scripted
 * Recent / Start-pinned clicks reopen it first, and a
 * Documents selection reopens it for the Pictures
 * click -- opens/closes each +1 exactly per such
 * reopen). LOG OFF/SHUT DOWN unchanged.
 *
 * Music submenu (RT_MUSIC=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu Music entry opens the user's Music, and
 * without it the shell cannot reach profile music
 * like Windows. The presenter queries real Music
 * discovery (helper --list-music, fork/exec, no
 * shell; flat .lnk shortcuts in the profile Music
 * folder only -- regular music files have no fenced
 * association opener yet and are counted skipped by
 * the helper, never opened or faked) before the
 * present loop. Clicking the MUSIC row (menu item
 * 3, between PICTURES and SETTINGS; the menu is two
 * columns of five rows, now full) opens a MUSIC
 * submenu panel beside the Olive start menu in the same geometry as the
 * Programs/Documents/Pictures submenus (all four mutually
 * exclusive; Start-pinned and Recent geometry never
 * move), 10 rows per page, page follows the scripted
 * RT_MUSIC_INDEX, names over 26 chars clip with a
 * '>' marker counted, the full name still launches.
 * Clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper
 * --music-item '<name>' (fork/exec argv, quotes/
 * $() inert) through the same fenced lnk-parse/
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the target. Empty discovery renders
 * NO MUSIC; refused/malformed renders REFUSED +
 * reason; either, or a scripted index with no rendered
 * row, selects nothing and spawns nothing. May combine
 * with RT_MENU_PROGRAMS=1, RT_DESKTOP_ICONS=1,
 * RT_TASKBAR_PINNED=1, RT_START_PINNED=1, RT_RECENT=1,
 * RT_DOCUMENTS=1, and RT_PICTURES=1 (all selections launch; a
 * Music selection closes the menu, so the scripted
 * Recent / Start-pinned clicks reopen it first, and a
 * Documents/Pictures selection reopens it for the
 * Music click -- opens/closes each +1 exactly per such
 * reopen). LOG OFF/SHUT DOWN unchanged.
 *
 * Videos submenu (RT_VIDEOS=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu Videos entry opens the user's Videos, and
 * without it the shell cannot reach profile videos
 * like Windows. The presenter queries real Videos
 * discovery (helper --list-videos, fork/exec, no
 * shell; flat .lnk shortcuts in the profile Videos
 * folder only -- regular video files have no fenced
 * association opener yet and are counted skipped by
 * the helper, never opened or faked) before the
 * present loop. Clicking the VIDEOS row (menu item
 * 4, between MUSIC and SETTINGS; the menu is two
 * columns of six rows, second column last cell
 * empty) opens a VIDEOS submenu panel beside the
 * Olive start menu in the same geometry as the
 * Programs/Documents/Pictures/Music submenus (all five mutually
 * exclusive; Start-pinned and Recent geometry never
 * move), 10 rows per page, page follows the scripted
 * RT_VIDEOS_INDEX, names over 26 chars clip with a
 * '>' marker counted, the full name still launches.
 * Clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper
 * --videos-item '<name>' (fork/exec argv, quotes/
 * $() inert) through the same fenced lnk-parse/
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the target. Empty discovery renders
 * NO VIDEOS; refused/malformed renders REFUSED +
 * reason; either, or a scripted index with no rendered
 * row, selects nothing and spawns nothing. May combine
 * with RT_MENU_PROGRAMS=1, RT_DESKTOP_ICONS=1,
 * RT_TASKBAR_PINNED=1, RT_START_PINNED=1, RT_RECENT=1,
 * RT_DOCUMENTS=1, RT_PICTURES=1, and RT_MUSIC=1 (all
 * selections launch; a Videos selection closes the menu, so the scripted
 * Recent / Start-pinned clicks reopen it first, and a
 * Documents/Pictures/Music selection reopens it for
 * the Videos click -- opens/closes each +1 exactly per such
 * reopen). LOG OFF/SHUT DOWN unchanged.
 *
 *
 * Downloads submenu (RT_DOWNLOADS=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu Downloads entry opens the user's Downloads, and
 * without it the shell cannot reach profile downloads
 * like Windows. The presenter queries real Downloads
 * discovery (helper --list-downloads, fork/exec, no
 * shell; flat .lnk shortcuts in the profile Downloads
 * folder only -- regular downloaded files have no fenced
 * association opener yet and are counted skipped by
 * the helper, never opened or faked) before the
 * present loop. Clicking the DOWNLOADS row (menu item
 * 5, between VIDEOS and SETTINGS; the menu is two
 * columns of six rows, both columns full) opens a
 * DOWNLOADS submenu panel beside the
 * Olive start menu in the same geometry as the
 * Programs/Documents/Pictures/Music/Videos submenus (all six mutually
 * exclusive; Start-pinned and Recent geometry never
 * move), 10 rows per page, page follows the scripted
 * RT_DOWNLOADS_INDEX, names over 26 chars clip with a
 * '>' marker counted, the full name still launches.
 * Clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper
 * --downloads-item '<name>' (fork/exec argv, quotes/
 * $() inert) through the same fenced lnk-parse/
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the target. Empty discovery renders
 * NO DOWNLOADS; refused/malformed renders REFUSED +
 * reason; either, or a scripted index with no rendered
 * row, selects nothing and spawns nothing. May combine
 * with RT_MENU_PROGRAMS=1, RT_DESKTOP_ICONS=1,
 * RT_TASKBAR_PINNED=1, RT_START_PINNED=1, RT_RECENT=1,
 * RT_DOCUMENTS=1, RT_PICTURES=1, RT_MUSIC=1, and
 * RT_VIDEOS=1 (all
 * selections launch; a Downloads selection closes the menu, so the scripted
 * Recent / Start-pinned clicks reopen it first, and a
 * Documents/Pictures/Music/Videos selection reopens it for
 * the Downloads click -- opens/closes each +1 exactly per such
 * reopen). LOG OFF/SHUT DOWN unchanged.
 *
 * Settings submenu (RT_SETTINGS=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows Start
 * Menu Settings entry opens Control Panel applets, and
 * without it the shell cannot reach system settings
 * like Windows. The presenter queries real Settings
 * discovery (helper --list-settings, fork/exec, no
 * shell; flat .cpl applets in the guest
 * Windows\System32 only -- registry-registered CPLs
 * and namespace .exe items are not merged, no registry
 * reader here, never faked) before the present loop.
 * Clicking the SETTINGS row (menu item 6, first row of
 * the second column; the menu is two columns of six
 * rows, both columns full) opens a SETTINGS submenu
 * panel beside the Olive start menu in the same
 * geometry as the Programs/Documents/Pictures/Music/
 * Videos/Downloads submenus (all seven mutually
 * exclusive; Start-pinned and Recent geometry never
 * move), 10 rows per page, page follows the scripted
 * RT_SETTINGS_INDEX, names over 26 chars clip with a
 * '>' marker counted, the full name still launches.
 * Clicking a rendered row records that exact entry
 * and, after the loop, launches it via helper
 * --settings-item '<name>' (fork/exec argv, quotes/
 * $() inert) through the fenced rundll32.exe
 * shell32.dll,Control_RunDLL <applet>.cpl argv +
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the .cpl. Empty discovery renders
 * NO SETTINGS; refused/malformed renders REFUSED +
 * reason; either, or a scripted index with no rendered
 * row, selects nothing and spawns nothing. Without
 * RT_SETTINGS=1 the SETTINGS row keeps its conf-mapped
 * intent behavior unchanged. May combine with
 * RT_MENU_PROGRAMS=1, RT_DESKTOP_ICONS=1,
 * RT_TASKBAR_PINNED=1, RT_START_PINNED=1, RT_RECENT=1,
 * RT_DOCUMENTS=1, RT_PICTURES=1, RT_MUSIC=1,
 * RT_VIDEOS=1, and RT_DOWNLOADS=1 (all selections
 * launch; a Settings selection closes the menu, so the
 * scripted Recent / Start-pinned clicks reopen it
 * first, and a Documents/Pictures/Music/Videos/
 * Downloads selection reopens it for the Settings
 * click -- opens/closes each +1 exactly per such
 * reopen). LOG OFF/SHUT DOWN unchanged.
 *
 * Search submenu (RT_SEARCH=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences, one
 * root/session/shell/profile; a real Windows Start Menu
 * Search finds installed/profile apps by name and
 * launches them, and without it the shell cannot find
 * apps like Windows, so wiring search discovery+render+
 * select moves RustyTree toward running Windows apps
 * natively on Linux. The presenter queries real search
 * discovery (helper --list-search '<query>', fork/exec
 * argv, no shell; scripted query RT_SEARCH_QUERY, unset
 * = empty query, quotes/$() inert) before the present
 * loop: ASCII case-insensitive substring match on the
 * display name over every already-wired profile .lnk
 * source in exact order programs/desktop/pinned/
 * start-pinned/recent/documents/pictures/music/videos/
 * downloads, no dedup across sources (Settings .cpl
 * system applets not merged, named limit in helper).
 * Clicking the SEARCH row (menu item 7, second column
 * second row; menu two columns of six rows full,
 * indices unchanged) opens a SEARCH submenu in the
 * Programs/Documents/Pictures/Music/Videos/Downloads/
 * Settings geometry (all eight mutually exclusive),
 * 10 rows/page, page follows scripted RT_SEARCH_INDEX,
 * rows render '<SOURCE>: <name>' clipped over 26 chars
 * with '>' counted, full name still launches. Clicking
 * a rendered row launches it via helper --search-item
 * '<query>' '<source>' '<name>' (fork/exec argv)
 * through the same fenced lnk-parse/launch-plan/seat
 * svc5 default-deny path as that source. Empty query /
 * no matches renders NO RESULTS; refused/malformed
 * renders REFUSED + reason; either, or a scripted index
 * with no rendered row, selects/spawns nothing. Without
 * RT_SEARCH=1 the SEARCH row keeps its conf-mapped
 * intent behavior unchanged. Combines with all other
 * modes (all selections launch; Search selection closes
 * the menu, Recent/Start-pinned clicks reopen it, and a
 * Documents/Pictures/Music/Videos/Downloads/Settings
 * selection reopens it for the Search click -- opens/
 * closes +1 exactly per such reopen). LOG OFF/SHUT
 * DOWN unchanged.
 *
 * Help submenu (RT_HELP=1, helper required):
 * relevance -- UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; a real Windows
 * Start Menu Help entry opens Help topics, and
 * without it the shell cannot reach guest help like
 * Windows, so wiring Help discovery+render+select
 * through the fenced path moves RustyTree toward
 * running Windows apps natively on Linux. The
 * presenter queries real Help discovery (helper
 * --list-help, fork/exec, no shell; flat .chm topics
 * in the guest Windows\Help only -- topics elsewhere
 * and other formats are not merged, no registry or
 * association reader here, never faked) before the
 * present loop. Clicking the HELP row (menu item 8,
 * second column third row; menu two columns of six
 * rows full, indices unchanged) opens a HELP submenu
 * panel beside the Olive start menu in the same
 * geometry as the Programs/Documents/Pictures/Music/
 * Videos/Downloads/Settings/Search submenus (all ten
 * mutually exclusive; Start-pinned and Recent
 * geometry never move), 10 rows per page, page
 * follows the scripted RT_HELP_INDEX, names over 26
 * chars clip with a '>' marker counted, the full
 * name still launches. Clicking a rendered row
 * records that exact entry and, after the loop,
 * launches it via helper --help-item '<name>'
 * (fork/exec argv, quotes/$() inert) through the
 * fenced hh.exe "C:\Windows\Help\<name>.chm" argv +
 * launch-plan/seat svc5 default-deny path, never a
 * direct exec of the .chm, never a host binary.
 * Empty discovery renders NO HELP; refused/malformed
 * renders REFUSED + reason; either, or a scripted
 * index with no rendered row, selects nothing and
 * spawns nothing. Without RT_HELP=1 the HELP row
 * keeps its conf-mapped intent behavior unchanged.
 * May combine with every other mode (all selections
 * launch; a Help selection closes the menu, so the
 * scripted Recent / Start-pinned clicks reopen it
 * first, and a Documents/Pictures/Music/Videos/
 * Downloads/Settings/Search selection reopens it for
 * the Help click -- opens/closes each +1 exactly per
 * such reopen). LOG OFF/SHUT DOWN unchanged, never
 * spawn.
 *
 * Run panel (RT_RUN=1, helper required): relevance --
 * UE-V + NK arms + Wine Mono + fences, one root/session/
 * shell/profile; a real Windows Start Menu Run entry lets
 * the user type a program/command and launch it, and
 * without it the shell cannot launch anything not already
 * a discovered shortcut, so wiring RUN through the same
 * fenced launch-plan/seat default-deny path moves
 * RustyTree toward running Windows apps native on Linux.
 * The presenter queries helper --list-run '<command>'
 * (fork/exec argv, no shell; scripted command
 * RT_RUN_COMMAND, unset = empty, quotes/$() inert) before
 * the present loop: validation only, spawns nothing.
 * Clicking the RUN row (menu item 9, second column fourth
 * row; menu two columns of six rows full, indices
 * unchanged) opens a RUN panel in the Programs/
 * Documents/Pictures/Music/Videos/Downloads/Settings/
 * Search/Help geometry (all ten mutually
 * exclusive) rendering the scripted command text clipped
 * over 26 chars with a '>' marker counted clipped=0/1,
 * the full command still launches. Clicking the rendered
 * command row confirms and, after the loop, launches it
 * via helper --run-item '<command>' (fork/exec argv)
 * through the fenced path exact in menu-launch.sh:
 * same conf-arg tokenizer (double-quote grouping,
 * escapes), first token must be an absolute guest .exe
 * path forwarded as-is like a .lnk target (launch-plan
 * for its basename, seat svc5 allowlist-by-basename +
 * root confinement decide), remaining tokens are child
 * args; empty/whitespace renders NO RUN COMMAND,
 * refused/malformed renders REFUSED + reason, either
 * selects/spawns nothing. Without RT_RUN=1 the RUN row
 * keeps its conf-mapped intent behavior unchanged.
 * Combines with all other modes (all selections launch;
 * Run selection closes the menu, Recent/Start-pinned
 * clicks reopen it, and a Documents/Pictures/Music/
 * Videos/Downloads/Settings/Search/Help selection
 * reopens it for the Run click -- opens/closes +1 exactly per such
 * reopen). LOG OFF/SHUT DOWN unchanged, never spawn.
 *
 * Log Off panel (RT_LOGOFF=1, helper required): relevance
 * -- UE-V + NK arms + Wine Mono + fences, one root/session/
 * shell/profile; a real Windows Start Menu Log Off ends the
 * user's session through the logon authority (winlogon), it
 * does not spawn a program, so wiring LOG OFF to the
 * nk-logon arm instead of a dead intent-only row moves
 * RustyTree toward one real session lifecycle on Linux. The
 * presenter queries helper --list-logoff (fork/exec argv, no
 * shell) before the present loop: session+user config
 * validation only (RT_PROFILE_USER required,
 * RT_LOGOFF_SESSION default 1, RT_LOGOFF_FORCE opt-in),
 * spawns nothing. Clicking the LOG OFF row (menu item 10,
 * second column fifth row; menu two columns of six rows
 * full, indices unchanged) opens a LOG OFF confirm panel in
 * the Programs/Documents/Pictures/Music/Videos/Downloads/
 * Settings/Search/Help/Run geometry (all twelve mutually
 * exclusive) rendering 'LOG OFF <user> SESSION <n>' clipped
 * over 26 chars with a '>' marker counted, the full request
 * still sent; refused/malformed renders REFUSED + reason
 * and selects/spawns nothing. Clicking the rendered confirm
 * row requests the logoff via helper --logoff (fork/exec
 * argv) after the loop: seat svc83 to the nk-logon arm,
 * session+user bound to the armed session, spawns nothing
 * on the host in every outcome, established=false membrane
 * exact (stub accepted + disarmed, no NK guest session
 * ended). Without RT_LOGOFF=1 the LOG OFF row keeps its
 * intent-only behavior unchanged, never spawns even if
 * conf-mapped; SHUT DOWN has its own opt-in below.
 * Combines with all other modes (all selections launch; a
 * Log Off confirm closes the menu, so the scripted Shut
 * Down/Recent/Start-pinned clicks reopen it first, and a
 * Documents/Pictures/Music/Videos/Downloads/Settings/
 * Search/Help/Run selection reopens it for the Log Off
 * click -- opens/closes +1 exactly per such reopen).
 *
 * Shut Down panel (RT_SHUTDOWN=1, helper required): relevance
 * -- UE-V + NK arms + Wine Mono + fences, one root/session/
 * shell/profile; a real Windows Start Menu Shut Down ends
 * the session through the logon authority (winlogon), it
 * does not spawn a program and it is not a host poweroff, so
 * wiring SHUT DOWN to the nk-logon arm instead of a dead
 * intent-only row completes the menu's session lifecycle
 * (logon arm svc82, logoff svc83, shutdown svc84) and moves
 * RustyTree toward one real session lifecycle on Linux. The
 * presenter queries helper --list-shutdown (fork/exec argv, no
 * shell) before the present loop: session+user config
 * validation only (RT_PROFILE_USER required,
 * RT_SHUTDOWN_SESSION default 1, RT_SHUTDOWN_FORCE opt-in),
 * spawns nothing. Clicking the SHUT DOWN row (menu item 11,
 * second column sixth row; menu two columns of six rows
 * full, indices unchanged) opens a SHUT DOWN confirm panel in
 * the Programs/Documents/Pictures/Music/Videos/Downloads/
 * Settings/Search/Help/Run/LogOff geometry (all twelve mutually
 * exclusive) rendering 'SHUT DOWN <user> SESSION <n>' clipped
 * over 26 chars with a '>' marker counted, the full request
 * still sent; refused/malformed renders REFUSED + reason
 * and selects/spawns nothing. Clicking the rendered confirm
 * row requests the shutdown via helper --shutdown (fork/exec
 * argv) after the loop: seat svc84 to the nk-logon arm,
 * session+user bound to the armed session, spawns nothing
 * on the host in every outcome, powers nothing off,
 * established=false membrane exact (stub accepted +
 * disarmed, no NK guest session shut down). Without
 * RT_SHUTDOWN=1 the SHUT DOWN row keeps its intent-only
 * behavior unchanged, never spawns even if conf-mapped, in
 * every mode. LOG OFF and SHUT DOWN are lifecycle-exclusive:
 * whichever confirm runs first disarms the session, the
 * second refuses no-session-armed. Combines with all other
 * modes (all selections launch; a Shut Down confirm closes
 * the menu, so the scripted Recent/Start-pinned clicks
 * reopen it first, and a Documents/Pictures/Music/Videos/
 * Downloads/Settings/Search/Help/Run/LogOff selection
 * reopens it for the Shut Down click -- opens/closes +1
 * exactly per such reopen).
 *
 * Shell taskbar guest truth (RT_SHELL_TASKBAR=1, helper
 * required): relevance -- one Olive taskbar both sides
 * use; guest window/tray truth already crosses the seat
 * as svc86 shell-merge records, and the host presenter
 * must render that merged truth (grouped windows + tray)
 * instead of paint boxes carrying no truth, so the shell
 * is one root/session/shell/profile. The presenter
 * queries helper --list-shell-taskbar (fork/exec argv, no
 * shell) before the present loop; the helper reads the
 * svc86 snapshot over the seat and prints grouped/tray
 * presenter records (malformed/refused = REFUSED +
 * reason, never partial/guessed). Grouped buttons render
 * on the Olive taskbar after any pinned buttons (five
 * button slots total, overflow counted exact, focused
 * group highlighted, window count badge, labels over 9
 * chars clip with '>' counted); tray icons render as
 * tiles in the tray panel above the clock label (five
 * fit, overflow counted). Scripted RT_SHELL_INDEX /
 * RT_SHELL_TRAY_INDEX clicks (menu closed) route back
 * over svc86 via helper --shell-window-click '<focused
 * or first window id>' / --shell-tray-click '<tray id>'
 * after the loop; menu-open group click blocked counted,
 * empty/refused/out-of-range selects/routes nothing.
 * Taskbar region pixel-checked against a shell-suppressed
 * compose of the final seq, restored exact outside the
 * shell regions, torn=0. Membrane exact: stub/recorded
 * svc86 agent, established=false always, no real
 * ManagedShell agent or guest window touched, scripted
 * input only, no Wayland input, not PC, not fully built.
 *
 * Focus/taskbar sync both sides (2026-12-23): relevance
 * plain -- the seat ring owns shared shell truth both
 * sides paint into; guest identity/session/profile/Start
 * markers lift out of the tray into first-class state
 * (identity strip above the taskbar, guest Start shown
 * as a pressed inset on the host Start button, never
 * tray tiles), guest focus shows as the pressed group
 * button, a host group click flips pressed paint here
 * and queues the focus intent back through svc86 to the
 * guest arm (snapshot focus-pending line), and opening
 * the host menu with a guest Start present queues the
 * guest Start intent once. No KDE flash/marker fallback,
 * one root/session/shell. established=false always.
 *
 * Taskbar tray clock (always drawn): relevance -- UE-V +
 * NK arms + Wine Mono + fences, one root/session/shell/
 * profile; a real Windows taskbar shows the clock in the
 * tray, and the reserved tray area (x>=544) was empty.
 * The writer samples the time for every published frame
 * and records the exact label per seq (like menu/submenu
 * state), so the presenter's tear check recomposes the
 * identical label -- a minute flip mid-run is a new seq,
 * never a torn frame. Rendered Windows-default 12-hour
 * "h:mm AM/PM" (no leading zero; 00:xx = 12:xx AM,
 * 12:xx = 12:xx PM) in an inset tray panel x=544..636,
 * y=H-36..H-4; start/pinned geometry never moves.
 * RT_TRAY_CLOCK=HH:MM is the deterministic scripted
 * override: strict 24-hour, exactly five chars, hour
 * 00-23, minute 00-59; any other value refuses rc=1
 * before presenting, no guessed time. Unset = real
 * localtime per frame; a localtime failure refuses at
 * startup, and mid-run renders REFUSED (never digits)
 * and fails the harness. A tray click selects/spawns
 * nothing (counted tray_clicks; menu-open tray click is
 * the existing click-outside close, menu-closed is a
 * no-op); the scripted sequence clicks the tray once
 * with the menu closed. Clock pixels are counted exact
 * against a clock-suppressed compose of the final seq. */
#define MENU_W 380
#define MENU_H 320
#define MENU_X 0
#define MENU_Y (H - 40 - MENU_H)
#define ITEMS 12
#define ITEM_ROWS 6 /* two columns of six, both full */
static const char *item_label[ITEMS] = {
    "PROGRAMS", "DOCUMENTS", "PICTURES", "MUSIC", "VIDEOS",
    "DOWNLOADS",
    "SETTINGS", "SEARCH", "HELP", "RUN", "LOG OFF", "SHUT DOWN"
};
static atomic_int menu_open;
static int intent_item = -1, intent_count = 0;
static int script_item = 6; /* SETTINGS; RT_MENU_INTENT_ITEM overrides */
static int opens = 0, closes = 0, oob_rejected = 0;
static unsigned char gen_menu[NFRAMES + 1]; /* menu state per published seq */

/* Programs submenu state: filled from helper --list-programs
 * before the writer thread starts, read-only afterwards. */
#define SUB_X (MENU_X + MENU_W)
#define SUB_W 240
#define SUB_Y MENU_Y
#define SUB_H MENU_H
#define SUB_HEADER 32
#define SUB_ROW_H 26
#define SUB_ROWS 10
#define SUB_CLIP 26 /* rendered chars per row, '>' marks clipping */
#define PROG_MAX 256
static int prog_mode = 0;
static int prog_state = 0; /* 0 listed, 1 refused */
static char prog_entries[PROG_MAX][161];
static int prog_count = 0, prog_skipped = 0;
static char prog_reason[64] = "";
static int script_prog_index = 0;
static atomic_int submenu_open;
static int submenu_opens = 0, intent_prog = -1;
static unsigned char gen_submenu[NFRAMES + 1];

static int prog_page(void)
{
    if (prog_state == 0 && script_prog_index < prog_count)
        return script_prog_index / SUB_ROWS;
    return 0;
}
static int prog_pages(void)
{
    return prog_count ? (prog_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int prog_rendered(void)
{
    int left;
    if (prog_state != 0)
        return 0;
    left = prog_count - prog_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int prog_clipped(void)
{
    int n = 0, base = prog_page() * SUB_ROWS;
    for (int i = 0; i < prog_rendered(); i++)
        if ((int)strlen(prog_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Desktop icon state: filled from helper --list-desktop
 * before the writer thread starts, read-only afterwards. */
#define TILE_X0 8
#define TILE_Y0 8
#define TILE_W 80
#define TILE_H 64
#define TILE_STEP_X 88
#define TILE_STEP_Y 72
#define TILE_ROWS 6
#define TILE_COLS 7
#define TILE_MAX (TILE_ROWS * TILE_COLS)
#define TILE_CLIP 9 /* rendered label chars, '>' marks clipping */
static int desk_mode = 0;
static int desk_state = 0; /* 0 listed, 1 refused */
static char desk_entries[PROG_MAX][161];
static int desk_count = 0, desk_skipped = 0;
static char desk_reason[64] = "";
static int script_desk_index = 0;
static int intent_desk = -1;

static int desk_rendered(void)
{
    if (desk_state != 0)
        return 0;
    return desk_count > TILE_MAX ? TILE_MAX : desk_count;
}
static int desk_clipped(void)
{
    int n = 0;
    for (int i = 0; i < desk_rendered(); i++)
        if ((int)strlen(desk_entries[i]) > TILE_CLIP)
            n++;
    return n;
}
static void tile_pos(int idx, int *x, int *y)
{
    *x = TILE_X0 + (idx / TILE_ROWS) * TILE_STEP_X;
    *y = TILE_Y0 + (idx % TILE_ROWS) * TILE_STEP_Y;
}

/* Taskbar pinned state: filled from helper --list-pinned
 * before the writer thread starts, read-only afterwards.
 * Buttons right of the 90px start button, tray reserved. */
#define PIN_X0 94
#define PIN_Y (H - 36)
#define PIN_W 86
#define PIN_H 32
#define PIN_STEP 90
#define PIN_MAX 5 /* 94 + 4*90 + 86 = 540, tray x>=544 */
#define PIN_CLIP 9 /* rendered label chars, '>' marks clipping */
static int pin_mode = 0;
static int pin_state = 0; /* 0 listed, 1 refused */
static char pin_entries[PROG_MAX][161];
static int pin_count = 0, pin_skipped = 0;
static char pin_reason[64] = "";
static int script_pin_index = 0;
static int intent_pin = -1;
static int pin_blocked = 0; /* menu-open pinned clicks blocked */

/* Shell taskbar state: filled from helper
 * --list-shell-taskbar (svc86 snapshot guest truth)
 * before the writer thread starts, read-only afterwards.
 * Grouped buttons share the pinned button row (after any
 * pinned buttons, five slots total); tray tiles share
 * the tray panel above the clock label. */
#define SHELL_GROUP_MAX 128
#define SHELL_TRAY_MAX 64
#define SHELL_CLIP 9 /* rendered group label chars, '>' clips */
#define SHELL_TRAY_TILE_W 14
#define SHELL_TRAY_TILE_H 12
#define SHELL_TRAY_TILE_STEP 18
#define SHELL_TRAY_TILE_MAX 5 /* 4 + 4*18 + 14 = 90 <= 92 panel */
static int shell_mode = 0;
static int shell_state = 0; /* 0 listed, 1 refused */
static char shell_reason[64] = "";
static struct {
    char group[33];
    int wins, focused;
    char first_id[65], focus_id[65];
} shell_groups[SHELL_GROUP_MAX];
static int shell_group_count = 0, shell_win_count = 0;
static struct { char id[65], tip[129], icon[257]; }
    shell_tray[SHELL_TRAY_MAX];
static int shell_tray_count = 0;
static int script_shell_index = 0, script_shell_tray_index = 0;
static int intent_shell = -1, intent_shell_tray = -1;
static int shell_blocked = 0; /* menu-open group clicks blocked */
/* Lifted svc86 markers + pending intents (first-class
 * identity/session/profile/Start state, not tray). */
static char shell_sid[65] = "";
static int shell_session = 0;
static char shell_profile[129] = "";
/* One-user session binding label from the helper gate:
 * "bound" (svc86 markers matched the svc82-armed record
 * in RT_ARMED_*) or "unbound" (no armed record wired,
 * honest label, established=false either way). A
 * mismatched armed record never reaches paint: helper
 * refuses whole and this presenter renders REFUSED. */
static char shell_binding[8] = "unbound";
static int shell_guest_start = 0;
static int shell_pending_count = 0;
static char shell_pending_ids[1089] = "-";
static int intent_shell_start = 0; /* guest Start intent */
/* Rendered-group focused mask per published seq: a host
 * group click flips pressed paint mid-run, so the tear
 * check must recompose each frame with the mask recorded
 * for that seq, never current globals (torn=1 race). */
static unsigned char gen_shell_focus[NFRAMES + 1];

/* svc87 frame pixel paint (2026-12-23): relevance plain
 * -- seat ring owns shared truth both sides paint into,
 * one root/session/shell/profile; guest native window
 * frames must actually paint host-side for the bound
 * one-user session, not just surface metadata. The
 * bridge (plasma-shell shell_bridge.py
 * frame_pixels_from_seat, seat-fetched armed tuple gate
 * exact) pulls deposited bytes via svc87 verb 5 and
 * writes a header+raw pixel file; this presenter
 * revalidates header/length/checksum/nonzero exact
 * before painting into the existing framebuffer shape
 * (over desktop/icons, under menu/taskbar). Torn/drift/
 * malformed file = REFUSED panel, never fake pixels.
 * Membrane: stub seat is not a guest, no Wayland/KWin
 * surface, established=false always. */
/* Native mirror (2026-12-25 weave): bridge now pulls
 * native surfaces verb 10 chunked; this presenter was
 * capped at the 61440 inline size, so native guest
 * frames painted REFUSED. Cap mirrors vmci-seat
 * FRAME_NATIVE_MAX_PIXEL_BYTES exact; buffers heap,
 * allocated once, never 33MB of BSS x3. */
#define FRAME_PIXEL_MAX 33177600L /* 3840x2160x4 */
static int frame_mode = 0;
static int frame_state = 0; /* 0 painted, 1 refused */
static char frame_reason[64] = "";
static unsigned long long frame_hwnd = 0, frame_rail = 0;
static unsigned long long frame_seq = 0;
static int frame_x = 0, frame_y = 0, frame_w = 0, frame_h = 0;
static int frame_format = 0;
static long frame_nonzero = 0, frame_pixel_bytes = 0;
static unsigned frame_checksum = 0;
static char frame_source[16] = "";
/* Cursor shape (2026-12-25 weave): bridge pixel-file
 * header carries cursor=<name> from svc87 verb 11
 * guest shape truth (standard IDC_* names only,
 * unknown refuses the file whole); absent = legacy
 * default. This PPM presenter has no X/Wayland
 * cursor to set, so it validates + reports exact;
 * window-host applies the real Wayland shape. A
 * recorded mouse-leave resets it to default. */
static char frame_cursor[16] = "default";
static int frame_cursor_ok(const char *name)
{
    static const char *names[] = {
        "hidden", "default", "text", "wait", "crosshair",
        "vertical-text", "nwse-resize", "nesw-resize",
        "ew-resize", "ns-resize", "all-scroll",
        "not-allowed", "pointer", "progress", "help",
    };
    size_t i;
    for (i = 0; i < sizeof(names) / sizeof(names[0]); i++)
        if (strcmp(name, names[i]) == 0)
            return 1;
    return 0;
}
static unsigned char *frame_pixels = NULL;
/* Live presenter reload + pointer route (2026-12-24):
 * relevance plain -- seat ring owns shared truth both
 * sides paint into, one root/session/shell/profile;
 * guest frames must paint host-side live and host
 * pointer input must reach the guest window, only for
 * the bound one-user session. RT_FRAME_RELOAD_TICKS /
 * RT_FRAME_RELOAD_INTERVAL_MS bound a pre-present poll
 * of the bridge-repainted pixel file: seq change reloads
 * (revalidated exact by load_frame_pixels), torn/drift
 * reload keeps the old frame exact and counts refused,
 * never fake/zero pixels. RT_FRAME_POINTER=x,y[,code|,leave
 * |,move|,release-all] (code 0..4, 3/4 = XBUTTON1/2,
 * default 0 left; ,leave records kind=5 mouse-leave
 * WM_MOUSELEAVE; ,release-all records kind=7 button
 * release-all x/y/code/flags 0, pointer/focus-loss
 * reset, seat-exempt, guest button-ups pressed) is
 * scripted harness input (labelled exact, no real
 * Wayland pointer claim): a click inside the painted
 * surface appends one frame-pointer record (surface-
 * local coords) to RT_FRAME_POINTER_FILE for the bridge
 * presenter loop to route into the svc87 input queue
 * under the same seat-fetched binding; outside/refused
 * frame records nothing. Membrane, established=false. */
static int frame_reload_checked = 0, frame_reload_changed = 0;
static int frame_reload_refused = 0;
static int pointer_mode = 0, pointer_state = 1;
static char pointer_reason[64] = "none";
static int pointer_x = 0, pointer_y = 0, pointer_code = 0;
static int pointer_kind = 2; /* 2 btn, 5 leave, 1 move, 7 rel */
static unsigned long long pointer_seq = 1;
/* Keyboard hop (2026-12-24 weave): RT_FRAME_KEY=code,flags
 * scripted harness input (labelled exact, no real Wayland
 * keyboard claim), mirror of pointer: VK code 1..255,
 * flags down(1)/up(2) exclusive (+4 modifier, +16
 * key repeat down-only of a pressed VK), appends one
 * frame-key kind=4 record to RT_FRAME_KEY_FILE for the
 * bridge presenter loop to route into the svc87 queue
 * under the same seat-fetched binding; refused frame or
 * bad code/flags records nothing. Membrane,
 * established=false. */
static int key_mode = 0, key_state = 1;
static char key_reason[64] = "none";
static int key_code = 0, key_flags = 0;
static int key_x = 0, key_y = 0; /* kind 11 size */
static int key_kind = 4; /* 6 rel 8 char 9 foc 10 close 11 resize 12 max 13 unmax 14 fs 15 unfs */
static unsigned long long key_seq = 1;
/* Wheel hop (2026-12-25 weave): RT_FRAME_WHEEL=x,y,delta
 * scripted harness input (labelled exact, no real Wayland
 * wheel claim), mirror of pointer/key: svc87 kind 3,
 * delta signed nonzero -12000..12000 (vmci-seat
 * InputEvent wheel rule exact), optional ,h suffix =
 * horizontal (flags 8, positive delta = right), appends
 * one frame-wheel record to RT_FRAME_WHEEL_FILE for the
 * bridge presenter loop to route into the svc87 queue
 * under the same seat-fetched binding; refused frame,
 * outside surface, or bad delta records nothing.
 * Membrane, established=false. */
static int wheel_mode = 0, wheel_state = 1;
static char wheel_reason[64] = "none";
static int wheel_x = 0, wheel_y = 0, wheel_delta = 0;
static int wheel_flags = 0;
static unsigned long long wheel_seq = 1;
static unsigned frame_px_color(long i)
{
    const unsigned char *q = frame_pixels + i * 4;
    if (frame_format == 1) /* BGRA8 */
        return ((unsigned)q[2] << 16) | ((unsigned)q[1] << 8) | q[0];
    return ((unsigned)q[0] << 16) | ((unsigned)q[1] << 8) | q[2];
}
static long frame_visible_px(void)
{
    long n = 0;
    for (int dy = 0; dy < frame_h; dy++)
        for (int dx = 0; dx < frame_w; dx++) {
            int x = frame_x + dx, y = frame_y + dy;
            if (x >= 0 && x < W && y >= 0 && y < H - 40)
                n++;
        }
    return n;
}

/* Start Menu pinned state: filled from helper
 * --list-start-pinned before the writer thread starts,
 * read-only afterwards. Panel above the menu so menu
 * items / Programs submenu geometry never moves. */
#define SP_X0 MENU_X
#define SP_Y 0
#define SP_W MENU_W
#define SP_H MENU_Y /* 120: header + 4 rows, flush on menu */
#define SP_HEADER 24
#define SP_ROW_H 24
#define SP_ROWS 4
#define SP_CLIP 44 /* rendered label chars, '>' marks clipping */
static int sp_mode = 0;
static int sp_state = 0; /* 0 listed, 1 refused */
static char sp_entries[PROG_MAX][161];
static int sp_count = 0, sp_skipped = 0;
static char sp_reason[64] = "";
static int script_sp_index = 0;
static int intent_sp = -1;

static int sp_rendered(void)
{
    if (sp_state != 0)
        return 0;
    return sp_count > SP_ROWS ? SP_ROWS : sp_count;
}
static int sp_overflow(void)
{
    return sp_state == 0 && sp_count > SP_ROWS
               ? sp_count - SP_ROWS : 0;
}
static int sp_clipped(void)
{
    int n = 0;
    for (int i = 0; i < sp_rendered(); i++)
        if ((int)strlen(sp_entries[i]) > SP_CLIP)
            n++;
    return n;
}

/* Recent items state: filled from helper --list-recent
 * before the writer thread starts, read-only afterwards.
 * Panel above the Programs submenu, beside the
 * Start-pinned panel, so no existing geometry moves.
 * Helper order is most-recent-first; rows render in
 * that exact order, never re-sorted here. */
#define REC_X0 SUB_X
#define REC_Y 0
#define REC_W SUB_W
#define REC_H MENU_Y /* 120: header + 4 rows, flush on submenu */
#define REC_HEADER 24
#define REC_ROW_H 24
#define REC_ROWS 4
#define REC_CLIP 26 /* rendered label chars, '>' marks clipping */
static int rec_mode = 0;
static int rec_state = 0; /* 0 listed, 1 refused */
static char rec_entries[PROG_MAX][161];
static int rec_count = 0, rec_skipped = 0;
static char rec_reason[64] = "";
static int script_rec_index = 0;
static int intent_rec = -1;

static int rec_rendered(void)
{
    if (rec_state != 0)
        return 0;
    return rec_count > REC_ROWS ? REC_ROWS : rec_count;
}
static int rec_overflow(void)
{
    return rec_state == 0 && rec_count > REC_ROWS
               ? rec_count - REC_ROWS : 0;
}
static int rec_clipped(void)
{
    int n = 0;
    for (int i = 0; i < rec_rendered(); i++)
        if ((int)strlen(rec_entries[i]) > REC_CLIP)
            n++;
    return n;
}

/* Documents submenu state: filled from helper
 * --list-documents before the writer thread starts,
 * read-only afterwards. Same panel geometry as the
 * Programs submenu (SUB_*), mutually exclusive with
 * it; helper order is name-sorted, rows render in
 * that exact order, never re-sorted here. */
static int doc_mode = 0;
static int doc_state = 0; /* 0 listed, 1 refused */
static char doc_entries[PROG_MAX][161];
static int doc_count = 0, doc_skipped = 0;
static char doc_reason[64] = "";
static int script_doc_index = 0;
static atomic_int doc_open;
static int doc_opens = 0, intent_doc = -1;
static unsigned char gen_doc[NFRAMES + 1];

static int doc_page(void)
{
    if (doc_state == 0 && script_doc_index < doc_count)
        return script_doc_index / SUB_ROWS;
    return 0;
}
static int doc_pages(void)
{
    return doc_count ? (doc_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int doc_rendered(void)
{
    int left;
    if (doc_state != 0)
        return 0;
    left = doc_count - doc_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int doc_clipped(void)
{
    int n = 0, base = doc_page() * SUB_ROWS;
    for (int i = 0; i < doc_rendered(); i++)
        if ((int)strlen(doc_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Pictures submenu state: filled from helper
 * --list-pictures before the writer thread starts,
 * read-only afterwards. Same panel geometry as the
 * Programs/Documents submenus (SUB_*), mutually
 * exclusive with both; helper order is name-sorted,
 * rows render in that exact order, never re-sorted. */
static int pic_mode = 0;
static int pic_state = 0; /* 0 listed, 1 refused */
static char pic_entries[PROG_MAX][161];
static int pic_count = 0, pic_skipped = 0;
static char pic_reason[64] = "";
static int script_pic_index = 0;
static atomic_int pic_open;
static int pic_opens = 0, intent_pic = -1;
static unsigned char gen_pic[NFRAMES + 1];

static int pic_page(void)
{
    if (pic_state == 0 && script_pic_index < pic_count)
        return script_pic_index / SUB_ROWS;
    return 0;
}
static int pic_pages(void)
{
    return pic_count ? (pic_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int pic_rendered(void)
{
    int left;
    if (pic_state != 0)
        return 0;
    left = pic_count - pic_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int pic_clipped(void)
{
    int n = 0, base = pic_page() * SUB_ROWS;
    for (int i = 0; i < pic_rendered(); i++)
        if ((int)strlen(pic_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Music submenu state: filled from helper
 * --list-music before the writer thread starts,
 * read-only afterwards. Same panel geometry as the
 * Programs/Documents/Pictures submenus (SUB_*),
 * mutually exclusive with all three; helper order
 * is name-sorted, rows render in that exact order,
 * never re-sorted. */
static int mus_mode = 0;
static int mus_state = 0; /* 0 listed, 1 refused */
static char mus_entries[PROG_MAX][161];
static int mus_count = 0, mus_skipped = 0;
static char mus_reason[64] = "";
static int script_mus_index = 0;
static atomic_int mus_open;
static int mus_opens = 0, intent_mus = -1;
static unsigned char gen_mus[NFRAMES + 1];

static int mus_page(void)
{
    if (mus_state == 0 && script_mus_index < mus_count)
        return script_mus_index / SUB_ROWS;
    return 0;
}
static int mus_pages(void)
{
    return mus_count ? (mus_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int mus_rendered(void)
{
    int left;
    if (mus_state != 0)
        return 0;
    left = mus_count - mus_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int mus_clipped(void)
{
    int n = 0, base = mus_page() * SUB_ROWS;
    for (int i = 0; i < mus_rendered(); i++)
        if ((int)strlen(mus_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Videos submenu state: filled from helper
 * --list-videos before the writer thread starts,
 * read-only afterwards. Same panel geometry as the
 * Programs/Documents/Pictures/Music submenus
 * (SUB_*), mutually exclusive with all four; helper order
 * is name-sorted, rows render in that exact order,
 * never re-sorted. */
static int vid_mode = 0;
static int vid_state = 0; /* 0 listed, 1 refused */
static char vid_entries[PROG_MAX][161];
static int vid_count = 0, vid_skipped = 0;
static char vid_reason[64] = "";
static int script_vid_index = 0;
static atomic_int vid_open;
static int vid_opens = 0, intent_vid = -1;
static unsigned char gen_vid[NFRAMES + 1];

static int vid_page(void)
{
    if (vid_state == 0 && script_vid_index < vid_count)
        return script_vid_index / SUB_ROWS;
    return 0;
}
static int vid_pages(void)
{
    return vid_count ? (vid_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int vid_rendered(void)
{
    int left;
    if (vid_state != 0)
        return 0;
    left = vid_count - vid_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int vid_clipped(void)
{
    int n = 0, base = vid_page() * SUB_ROWS;
    for (int i = 0; i < vid_rendered(); i++)
        if ((int)strlen(vid_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Downloads submenu state: filled from helper
 * --list-downloads before the writer thread starts,
 * read-only afterwards. Same panel geometry as the
 * Programs/Documents/Pictures/Music/Videos submenus
 * (SUB_*), mutually exclusive with all five; helper order
 * is name-sorted, rows render in that exact order,
 * never re-sorted. */
static int dwn_mode = 0;
static int dwn_state = 0; /* 0 listed, 1 refused */
static char dwn_entries[PROG_MAX][161];
static int dwn_count = 0, dwn_skipped = 0;
static char dwn_reason[64] = "";
static int script_dwn_index = 0;
static atomic_int dwn_open;
static int dwn_opens = 0, intent_dwn = -1;
static unsigned char gen_dwn[NFRAMES + 1];

static int dwn_page(void)
{
    if (dwn_state == 0 && script_dwn_index < dwn_count)
        return script_dwn_index / SUB_ROWS;
    return 0;
}
static int dwn_pages(void)
{
    return dwn_count ? (dwn_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int dwn_rendered(void)
{
    int left;
    if (dwn_state != 0)
        return 0;
    left = dwn_count - dwn_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int dwn_clipped(void)
{
    int n = 0, base = dwn_page() * SUB_ROWS;
    for (int i = 0; i < dwn_rendered(); i++)
        if ((int)strlen(dwn_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Settings submenu state: filled from helper
 * --list-settings before the writer thread starts,
 * read-only afterwards. Same panel geometry as the
 * Programs/Documents/Pictures/Music/Videos/Downloads
 * submenus (SUB_*), mutually exclusive with all six;
 * helper order is name-sorted, rows render in that
 * exact order, never re-sorted. */
static int cfg_mode = 0;
static int cfg_state = 0; /* 0 listed, 1 refused */
static char cfg_entries[PROG_MAX][161];
static int cfg_count = 0, cfg_skipped = 0;
static char cfg_reason[64] = "";
static int script_cfg_index = 0;
static atomic_int cfg_open;
static int cfg_opens = 0, intent_cfg = -1;
static unsigned char gen_cfg[NFRAMES + 1];

static int cfg_page(void)
{
    if (cfg_state == 0 && script_cfg_index < cfg_count)
        return script_cfg_index / SUB_ROWS;
    return 0;
}
static int cfg_pages(void)
{
    return cfg_count ? (cfg_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int cfg_rendered(void)
{
    int left;
    if (cfg_state != 0)
        return 0;
    left = cfg_count - cfg_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int cfg_clipped(void)
{
    int n = 0, base = cfg_page() * SUB_ROWS;
    for (int i = 0; i < cfg_rendered(); i++)
        if ((int)strlen(cfg_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Search submenu state: filled from helper
 * --list-search '<query>' before the writer thread
 * starts, read-only afterwards. Same panel geometry as
 * the other seven submenus (SUB_*), mutually exclusive
 * with all seven; helper order is source order then
 * that source's exact order, rows render in that exact
 * order, never re-sorted. Each entry keeps its source
 * so the launch routes to that source's exact shortcut
 * and duplicate names stay distinguishable. */
static int srch_mode = 0;
static int srch_state = 0; /* 0 listed, 1 refused */
static char srch_entries[PROG_MAX][161];
static char srch_sources[PROG_MAX][16];
static int srch_count = 0, srch_skipped = 0;
static char srch_reason[64] = "";
static char srch_query[512] = "";
static int script_srch_index = 0;
static atomic_int srch_open;
static int srch_opens = 0, intent_srch = -1;
static unsigned char gen_srch[NFRAMES + 1];

static int srch_page(void)
{
    if (srch_state == 0 && script_srch_index < srch_count)
        return script_srch_index / SUB_ROWS;
    return 0;
}
static int srch_pages(void)
{
    return srch_count ? (srch_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int srch_rendered(void)
{
    int left;
    if (srch_state != 0)
        return 0;
    left = srch_count - srch_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
/* Rendered row label '<SOURCE>: <name>'; clipping is
 * counted on this exact rendered label. */
static void srch_label(int i, char *buf, size_t bufsz)
{
    snprintf(buf, bufsz, "%s: %s", srch_sources[i],
             srch_entries[i]);
}
static int srch_clipped(void)
{
    int n = 0, base = srch_page() * SUB_ROWS;
    for (int i = 0; i < srch_rendered(); i++) {
        char buf[192];
        srch_label(base + i, buf, sizeof buf);
        if ((int)strlen(buf) > SUB_CLIP)
            n++;
    }
    return n;
}

/* Help submenu state: filled from helper --list-help
 * before the writer thread starts, read-only
 * afterwards. Same panel geometry as the other nine
 * submenus (SUB_*), mutually exclusive with all nine;
 * helper order is name-sorted, rows render in that
 * exact order, never re-sorted. */
static int hlp_mode = 0;
static int hlp_state = 0; /* 0 listed, 1 refused */
static char hlp_entries[PROG_MAX][161];
static int hlp_count = 0, hlp_skipped = 0;
static char hlp_reason[64] = "";
static int script_hlp_index = 0;
static atomic_int hlp_open;
static int hlp_opens = 0, intent_hlp = -1;
static unsigned char gen_hlp[NFRAMES + 1];

static int hlp_page(void)
{
    if (hlp_state == 0 && script_hlp_index < hlp_count)
        return script_hlp_index / SUB_ROWS;
    return 0;
}
static int hlp_pages(void)
{
    return hlp_count ? (hlp_count + SUB_ROWS - 1) / SUB_ROWS : 1;
}
static int hlp_rendered(void)
{
    int left;
    if (hlp_state != 0)
        return 0;
    left = hlp_count - hlp_page() * SUB_ROWS;
    return left > SUB_ROWS ? SUB_ROWS : (left > 0 ? left : 0);
}
static int hlp_clipped(void)
{
    int n = 0, base = hlp_page() * SUB_ROWS;
    for (int i = 0; i < hlp_rendered(); i++)
        if ((int)strlen(hlp_entries[base + i]) > SUB_CLIP)
            n++;
    return n;
}

/* Run panel state: filled from helper --list-run
 * '<command>' before the writer thread starts, read-only
 * afterwards. Same panel geometry as the other eight
 * submenus (SUB_*), mutually exclusive with all nine;
 * count is 1 for a valid command, 0 for empty. */
static int run_mode = 0;
static int run_state = 0; /* 0 listed, 1 refused */
static int run_count = 0;
static char run_reason[64] = "";
static char run_command[1024] = "";
static atomic_int run_open;
static int run_opens = 0, intent_run = -1;
static unsigned char gen_run[NFRAMES + 1];

static int run_clipped(void)
{
    return run_state == 0 && run_count > 0 &&
           (int)strlen(run_command) > SUB_CLIP ? 1 : 0;
}

/* Log Off panel state: filled from helper --list-logoff
 * before the writer thread starts, read-only afterwards.
 * Same panel geometry as the other eleven submenus (SUB_*),
 * mutually exclusive with all eleven; count is 1 for a valid
 * session+user config. The confirm label is composed from
 * the same env the helper validates; refused renders
 * REFUSED + reason, never the label. */
static int loff_mode = 0;
static int loff_state = 0; /* 0 listed, 1 refused */
static int loff_count = 0;
static char loff_reason[64] = "";
static char loff_label[192] = "";
static atomic_int loff_open;
static int loff_opens = 0, intent_loff = -1;
static unsigned char gen_loff[NFRAMES + 1];

static int loff_clipped(void)
{
    return loff_state == 0 && loff_count > 0 &&
           (int)strlen(loff_label) > SUB_CLIP ? 1 : 0;
}

/* Shut Down panel state: filled from helper --list-shutdown
 * before the writer thread starts, read-only afterwards.
 * Same panel geometry as the other eleven submenus (SUB_*),
 * mutually exclusive with all eleven; count is 1 for a valid
 * session+user config. The confirm label is composed from
 * the same env the helper validates; refused renders
 * REFUSED + reason, never the label. */
static int shut_mode = 0;
static int shut_state = 0; /* 0 listed, 1 refused */
static int shut_count = 0;
static char shut_reason[64] = "";
static char shut_label[192] = "";
static atomic_int shut_open;
static int shut_opens = 0, intent_shut = -1;
static unsigned char gen_shut[NFRAMES + 1];

static int shut_clipped(void)
{
    return shut_state == 0 && shut_count > 0 &&
           (int)strlen(shut_label) > SUB_CLIP ? 1 : 0;
}

/* Tray clock state: override parsed in main before the
 * writer starts; the writer samples per published frame
 * and records the label per seq for the tear check. */
#define TRAY_X 544 /* reserved tray area x>=544 */
#define TRAY_W (W - TRAY_X)
#define TRAY_PANEL_W 92 /* 544..636, 4px taskbar margin right */
#define TRAY_PANEL_Y (H - 36)
#define TRAY_PANEL_H 32
static int clock_override = 0;
static int clock_override_hour = 0, clock_override_min = 0;
static atomic_int clock_failed;
static int tray_clicks = 0;
static char gen_clock[NFRAMES + 1][16];
static int gen_clock_hour[NFRAMES + 1];
static int gen_clock_min[NFRAMES + 1];

/* Windows-default 12-hour label: h:mm AM/PM, no leading
 * zero; hour24 0 -> 12 AM, 12 -> 12 PM, 13 -> 1 PM. */
static void format_clock_label(int hour24, int minute, char *out,
                               size_t outsz)
{
    int hour12 = hour24 % 12;
    if (hour12 == 0)
        hour12 = 12;
    snprintf(out, outsz, "%d:%02d %s", hour12, minute,
             hour24 < 12 ? "AM" : "PM");
}

/* Sample the clock once: scripted override, else real
 * localtime. Failure is honest: REFUSED label, hour/min
 * -1, clock_failed set -- never guessed digits. */
static int sample_clock(char *label, size_t labelsz, int *hour24,
                        int *minute)
{
    if (clock_override) {
        *hour24 = clock_override_hour;
        *minute = clock_override_min;
    } else {
        time_t now = time(NULL);
        struct tm tmv;
        if (now == (time_t)-1 || !localtime_r(&now, &tmv)) {
            snprintf(label, labelsz, "REFUSED");
            *hour24 = -1;
            *minute = -1;
            atomic_store(&clock_failed, 1);
            return -1;
        }
        *hour24 = tmv.tm_hour;
        *minute = tmv.tm_min;
    }
    format_clock_label(*hour24, *minute, label, labelsz);
    return 0;
}

static int pin_rendered(void)
{
    if (pin_state != 0)
        return 0;
    return pin_count > PIN_MAX ? PIN_MAX : pin_count;
}
static int pin_overflow(void)
{
    return pin_state == 0 && pin_count > PIN_MAX
               ? pin_count - PIN_MAX : 0;
}
static int pin_clipped(void)
{
    int n = 0;
    for (int i = 0; i < pin_rendered(); i++)
        if ((int)strlen(pin_entries[i]) > PIN_CLIP)
            n++;
    return n;
}

/* Shell grouped buttons start after the rendered pinned
 * buttons; a refused pinned list owns the whole row, so
 * shell groups overflow exact instead of painting over
 * the pinned REFUSED panel. */
static int shell_slot_offset(void)
{
    if (!pin_mode)
        return 0;
    return pin_state == 0 ? pin_rendered() : PIN_MAX;
}
static int shell_rendered(void)
{
    int slots;
    if (shell_state != 0)
        return 0;
    slots = PIN_MAX - shell_slot_offset();
    if (slots < 0)
        slots = 0;
    return shell_group_count > slots ? slots : shell_group_count;
}
static int shell_overflow(void)
{
    return shell_state == 0
               ? shell_group_count - shell_rendered() : 0;
}
static int shell_clipped(void)
{
    int n = 0;
    for (int i = 0; i < shell_rendered(); i++)
        if ((int)strlen(shell_groups[i].group) > SHELL_CLIP)
            n++;
    return n;
}
static int shell_tray_rendered(void)
{
    if (shell_state != 0)
        return 0;
    return shell_tray_count > SHELL_TRAY_TILE_MAX
               ? SHELL_TRAY_TILE_MAX : shell_tray_count;
}
static int shell_tray_overflow(void)
{
    return shell_state == 0
               ? shell_tray_count - shell_tray_rendered() : 0;
}
static const char *shell_click_id(int idx)
{
    return shell_groups[idx].focused > 0
               ? shell_groups[idx].focus_id
               : shell_groups[idx].first_id;
}
/* Pressed group = group holding guest focus truth (or
 * the host click flip before guest confirmation). */
static const char *shell_pressed_group(void)
{
    if (shell_state != 0)
        return "none";
    for (int i = 0; i < shell_group_count; i++)
        if (shell_groups[i].focused > 0)
            return shell_groups[i].group;
    return "none";
}

static int in_rect(int x, int y, int rx, int ry, int rw, int rh)
{
    return x >= rx && x < rx + rw && y >= ry && y < ry + rh;
}
/* item row geometry: two columns of six below a 40px
 * header, column-major (12 items, both columns full) */
static int item_at(int x, int y)
{
    if (!in_rect(x, y, MENU_X, MENU_Y + 40, MENU_W, MENU_H - 40))
        return -1;
    int col = (x - MENU_X) / (MENU_W / 2);
    int row = (y - MENU_Y - 40) / ((MENU_H - 40) / ITEM_ROWS);
    if (col > 1 || row >= ITEM_ROWS) return -1;
    int it = col * ITEM_ROWS + row;
    return it < ITEMS ? it : -1;
}
static void set_menu(int open)
{
    if (atomic_load(&menu_open) == open) return;
    atomic_store(&menu_open, open);
    if (open) opens++;
    else { closes++; atomic_store(&submenu_open, 0);
           atomic_store(&doc_open, 0);
           atomic_store(&pic_open, 0);
           atomic_store(&mus_open, 0);
           atomic_store(&vid_open, 0);
           atomic_store(&dwn_open, 0);
           atomic_store(&cfg_open, 0);
           atomic_store(&srch_open, 0);
           atomic_store(&hlp_open, 0);
           atomic_store(&run_open, 0);
           atomic_store(&loff_open, 0);
           atomic_store(&shut_open, 0); }
}
static int icon_at(int x, int y)
{
    if (!desk_mode || desk_state != 0 || x < TILE_X0 || y < TILE_Y0)
        return -1;
    int col = (x - TILE_X0) / TILE_STEP_X;
    int row = (y - TILE_Y0) / TILE_STEP_Y;
    if (col >= TILE_COLS || row >= TILE_ROWS ||
        (x - TILE_X0) % TILE_STEP_X >= TILE_W ||
        (y - TILE_Y0) % TILE_STEP_Y >= TILE_H)
        return -1;
    int idx = col * TILE_ROWS + row;
    return idx < desk_rendered() ? idx : -1;
}
static int pinned_at(int x, int y)
{
    if (!pin_mode || pin_state != 0 || x < PIN_X0 ||
        !in_rect(x, y, PIN_X0, PIN_Y, PIN_MAX * PIN_STEP, PIN_H))
        return -1;
    int idx = (x - PIN_X0) / PIN_STEP;
    if ((x - PIN_X0) % PIN_STEP >= PIN_W)
        return -1;
    return idx < pin_rendered() ? idx : -1;
}
static int shell_at(int x, int y)
{
    int slot, idx;
    if (!shell_mode || shell_state != 0 || x < PIN_X0 ||
        !in_rect(x, y, PIN_X0, PIN_Y, PIN_MAX * PIN_STEP, PIN_H))
        return -1;
    if ((x - PIN_X0) % PIN_STEP >= PIN_W)
        return -1;
    slot = (x - PIN_X0) / PIN_STEP;
    idx = slot - shell_slot_offset();
    return idx >= 0 && idx < shell_rendered() ? idx : -1;
}
static int shell_tray_at(int x, int y)
{
    int idx;
    if (!shell_mode || shell_state != 0 ||
        !in_rect(x, y, TRAY_X + 4, TRAY_PANEL_Y + 3,
                 SHELL_TRAY_TILE_MAX * SHELL_TRAY_TILE_STEP,
                 SHELL_TRAY_TILE_H))
        return -1;
    if ((x - TRAY_X - 4) % SHELL_TRAY_TILE_STEP >=
        SHELL_TRAY_TILE_W)
        return -1;
    idx = (x - TRAY_X - 4) / SHELL_TRAY_TILE_STEP;
    return idx < shell_tray_rendered() ? idx : -1;
}
/* returns: -1 rejected OOB, 0 no-op/close-outside, 1 toggled,
 * 2 intent, 3 submenu opened */
static int shell_pointer(int x, int y)
{
    if (x < 0 || x >= W || y < 0 || y >= H) { oob_rejected++; return -1; }
    /* Tray clock click: counted, selects/spawns nothing.
     * Falls through to existing semantics only: menu-open
     * is click-outside close, menu-closed is a no-op
     * (pinned buttons end at x=540, tray starts x=544). */
    if (in_rect(x, y, TRAY_X, H - 40, TRAY_W, 40))
        tray_clicks++;
    if (in_rect(x, y, 0, H - 40, 90, 40)) {
        int opening = !atomic_load(&menu_open);
        set_menu(opening);
        /* Guest Start present: opening the host menu
         * queues the guest Start intent once, routed
         * back through svc86 after the loop. */
        if (opening && shell_mode && shell_state == 0 &&
            shell_guest_start && !intent_shell_start) {
            intent_shell_start = 1;
            intent_count++;
        }
        return 1;
    }
    if (atomic_load(&menu_open)) {
        /* Precedence exact: menu open blocks a pinned-button
         * click -- counted, selects/spawns nothing, menu
         * stays open. Start button above still toggles. */
        if (pinned_at(x, y) >= 0) { pin_blocked++; return 0; }
        if (shell_at(x, y) >= 0) { shell_blocked++; return 0; }
        if (sp_mode && in_rect(x, y, SP_X0, SP_Y, SP_W, SP_H) &&
            (sp_state != 0 || sp_count > 0)) {
            /* Rendered pinned row selects that exact entry;
             * header / refused rows select nothing, spawn
             * nothing, menu stays open for Esc/outside.
             * Empty discovery renders no panel, so its
             * click falls through to click-outside close. */
            int row = (y - SP_Y - SP_HEADER) / SP_ROW_H;
            if (y >= SP_Y + SP_HEADER && row < sp_rendered()) {
                intent_sp = row; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (rec_mode &&
            in_rect(x, y, REC_X0, REC_Y, REC_W, REC_H)) {
            /* Rendered RECENT row selects that exact entry;
             * header / NO RECENT / refused rows select
             * nothing, spawn nothing, menu stays open for
             * Esc/outside. */
            int row = (y - REC_Y - REC_HEADER) / REC_ROW_H;
            if (y >= REC_Y + REC_HEADER && row < rec_rendered()) {
                intent_rec = row; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&doc_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered DOCUMENTS row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = doc_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < doc_rendered() &&
                idx < doc_count) {
                intent_doc = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&pic_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered PICTURES row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = pic_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < pic_rendered() &&
                idx < pic_count) {
                intent_pic = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&mus_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered MUSIC row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = mus_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < mus_rendered() &&
                idx < mus_count) {
                intent_mus = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&vid_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered VIDEOS row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = vid_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < vid_rendered() &&
                idx < vid_count) {
                intent_vid = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&dwn_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered DOWNLOADS row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = dwn_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < dwn_rendered() &&
                idx < dwn_count) {
                intent_dwn = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&srch_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered SEARCH row selects that exact
             * discovered entry; NO RESULTS/refused/blank
             * rows select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = srch_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < srch_rendered() &&
                idx < srch_count) {
                intent_srch = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&hlp_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered HELP row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = hlp_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < hlp_rendered() &&
                idx < hlp_count) {
                intent_hlp = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&run_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered command row confirms that exact
             * scripted command; NO RUN COMMAND/refused/
             * blank rows select nothing, spawn nothing,
             * panel stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            if (y >= SUB_Y + SUB_HEADER && row == 0 &&
                run_state == 0 && run_count > 0) {
                intent_run = 0; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&loff_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered confirm row requests that exact
             * session logoff; REFUSED/blank rows select
             * nothing, spawn nothing, panel stays open for
             * Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            if (y >= SUB_Y + SUB_HEADER && row == 0 &&
                loff_state == 0 && loff_count > 0) {
                intent_loff = 0; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&shut_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered confirm row requests that exact
             * session shutdown; REFUSED/blank rows select
             * nothing, spawn nothing, panel stays open for
             * Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            if (y >= SUB_Y + SUB_HEADER && row == 0 &&
                shut_state == 0 && shut_count > 0) {
                intent_shut = 0; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&cfg_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered SETTINGS row selects that exact
             * discovered entry; empty/refused/blank rows
             * select nothing, spawn nothing, submenu
             * stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = cfg_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < cfg_rendered() &&
                idx < cfg_count) {
                intent_cfg = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        if (atomic_load(&submenu_open) &&
            in_rect(x, y, SUB_X, SUB_Y, SUB_W, SUB_H)) {
            /* Rendered row selects that exact discovered entry;
             * empty/refused/blank rows select nothing, spawn
             * nothing, submenu stays open for Esc/outside. */
            int row = (y - SUB_Y - SUB_HEADER) / SUB_ROW_H;
            int idx = prog_page() * SUB_ROWS + row;
            if (y >= SUB_Y + SUB_HEADER && row < prog_rendered() &&
                idx < prog_count) {
                intent_prog = idx; intent_count++;
                set_menu(0);
                return 2;
            }
            return 0;
        }
        int it = item_at(x, y);
        if (it == 0 && prog_mode) { /* PROGRAMS opens submenu */
            if (!atomic_load(&submenu_open)) {
                atomic_store(&submenu_open, 1);
                atomic_store(&doc_open, 0); /* mutually exclusive */
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                submenu_opens++;
            }
            return 3;
        }
        if (it == 1 && doc_mode) { /* DOCUMENTS opens submenu */
            if (!atomic_load(&doc_open)) {
                atomic_store(&doc_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                doc_opens++;
            }
            return 3;
        }
        if (it == 2 && pic_mode) { /* PICTURES opens submenu */
            if (!atomic_load(&pic_open)) {
                atomic_store(&pic_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                pic_opens++;
            }
            return 3;
        }
        if (it == 3 && mus_mode) { /* MUSIC opens submenu */
            if (!atomic_load(&mus_open)) {
                atomic_store(&mus_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                mus_opens++;
            }
            return 3;
        }
        if (it == 4 && vid_mode) { /* VIDEOS opens submenu */
            if (!atomic_load(&vid_open)) {
                atomic_store(&vid_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                vid_opens++;
            }
            return 3;
        }
        if (it == 5 && dwn_mode) { /* DOWNLOADS opens submenu */
            if (!atomic_load(&dwn_open)) {
                atomic_store(&dwn_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                dwn_opens++;
            }
            return 3;
        }
        if (it == 6 && cfg_mode) { /* SETTINGS opens submenu */
            if (!atomic_load(&cfg_open)) {
                atomic_store(&cfg_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                cfg_opens++;
            }
            return 3;
        }
        if (it == 7 && srch_mode) { /* SEARCH opens submenu */
            if (!atomic_load(&srch_open)) {
                atomic_store(&srch_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                srch_opens++;
            }
            return 3;
        }
        if (it == 8 && hlp_mode) { /* HELP opens submenu */
            if (!atomic_load(&hlp_open)) {
                atomic_store(&hlp_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&run_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                hlp_opens++;
            }
            return 3;
        }
        if (it == 9 && run_mode) { /* RUN opens panel */
            if (!atomic_load(&run_open)) {
                atomic_store(&run_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&loff_open, 0);
                atomic_store(&shut_open, 0);
                run_opens++;
            }
            return 3;
        }
        if (it == 10 && loff_mode) { /* LOG OFF opens panel */
            if (!atomic_load(&loff_open)) {
                atomic_store(&loff_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                loff_opens++;
            }
            return 3;
        }
        if (it == 11 && shut_mode) { /* SHUT DOWN opens panel */
            if (!atomic_load(&shut_open)) {
                atomic_store(&shut_open, 1);
                atomic_store(&submenu_open, 0); /* mutually exclusive */
                atomic_store(&doc_open, 0);
                atomic_store(&pic_open, 0);
                atomic_store(&mus_open, 0);
                atomic_store(&vid_open, 0);
                atomic_store(&dwn_open, 0);
                atomic_store(&cfg_open, 0);
                atomic_store(&srch_open, 0);
                atomic_store(&hlp_open, 0);
                atomic_store(&run_open, 0);
                shut_opens++;
            }
            return 3;
        }
        if (it >= 0) { /* record intent only; never spawn */
            intent_item = it; intent_count++;
            set_menu(0);
            return 2;
        }
        set_menu(0); /* click outside closes */
        return 0;
    }
    /* Desktop icon click, menu closed only (the menu covers
     * the left column while open, as on a real desktop). */
    int ic = icon_at(x, y);
    if (ic >= 0) {
        intent_desk = ic; intent_count++;
        return 2;
    }
    /* Pinned taskbar button click, menu closed only. */
    int pn = pinned_at(x, y);
    if (pn >= 0) {
        intent_pin = pn; intent_count++;
        return 2;
    }
    /* Shell grouped-button / tray-tile click, menu closed
     * only: records the exact guest window/tray id the
     * svc86 click routes to after the loop. */
    int sh = shell_at(x, y);
    if (sh >= 0) {
        intent_shell = sh; intent_count++;
        /* Pressed paint flips host-side at click; the
         * svc86 focus intent queues to the guest arm,
         * which confirms by originating real focus. */
        for (int i = 0; i < shell_group_count; i++) {
            if (i == sh) {
                if (shell_groups[i].focused == 0) {
                    shell_groups[i].focused = 1;
                    strcpy(shell_groups[i].focus_id,
                           shell_groups[i].first_id);
                }
            } else
                shell_groups[i].focused = 0;
        }
        return 2;
    }
    int st = shell_tray_at(x, y);
    if (st >= 0) {
        intent_shell_tray = st; intent_count++;
        return 2;
    }
    return 0;
}
static int shell_key(int key) /* Esc closes */
{
    if (key == 27 && atomic_load(&menu_open)) { set_menu(0); return 1; }
    return 0;
}

/* tiny 3x5 label font: item labels plus the glyphs discovered
 * Programs entry names need (rendered uppercase, display only;
 * the launched name stays exact). Unknown bytes render '?'. */
static const char *glyph(char c)
{
    if (c >= 'a' && c <= 'z') c -= 'a' - 'A';
    switch (c) {
    case 'A': return ".#.#.#####.##.#";
    case 'B': return "##.#.###.#.###.";
    case 'C': return ".###..#..#...##";
    case 'D': return "##.#.##.##.###.";
    case 'E': return "####..##.#..###";
    case 'F': return "####..##.#..#..";
    case 'G': return ".###..#.##.#.#.";
    case 'H': return "#.##.#####.##.#";
    case 'I': return "###.#..#..#.###";
    case 'J': return "..#..#..##.#.#.";
    case 'K': return "#.##.###.#.##.#";
    case 'L': return "#..#..#..#..###";
    case 'M': return "#.########.##.#";
    case 'N': return "#.########.##.#";
    case 'O': return ".#.#.##.##.#.#.";
    case 'P': return "##.#.###.#..#..";
    case 'Q': return ".#.#.##.###..##";
    case 'R': return "##.#.###.#.##.#";
    case 'S': return ".###...#...###.";
    case 'T': return "###.#..#..#..#.";
    case 'U': return "#.##.##.##.####";
    case 'V': return "#.##.##.##.#.#.";
    case 'W': return "#.##.##.#####.#";
    case 'X': return "#.##.#.#.#.##.#";
    case 'Y': return "#.##.#.#..#..#.";
    case 'Z': return "###..#.#.#..###";
    case '0': return "###.#.##.##.###";
    case '1': return ".#.##..#..#.###";
    case '2': return "##...#.#.#..###";
    case '3': return "##...#.#...###.";
    case '4': return "#.##.####..#..#";
    case '5': return "####..##....##.";
    case '6': return ".###..##.#.#.#.";
    case '7': return "###..#.#..#..#.";
    case '8': return ".#.#.#.#.#.#.#.";
    case '9': return ".#.#.#.##..###.";
    case '/': return "..#..#.#.#..#..";
    case '\\': return "#...#..#...#..#";
    case '"': return "#.##.#.........";
    case '$': return ".###...#...###.";
    case '=': return "......###.###..";
    case '.': return "............#..";
    case '-': return "......###......";
    case '_': return "............###";
    case '\'': return ".#..#..........";
    case '>': return "#...#...#.#.#..";
    case '?': return "##...#.#....#..";
    case ':': return "....#.....#....";
    case '+': return "....#.###.#....";
    case '(': return "..#.#..#..#...#";
    case ')': return "#...#..#..#.#..";
    case '&': return ".#.#.#.#.#.#.##";
    case ',': return "..........#.#..";
    case '!': return ".#..#..#.....#.";
    case ' ': return "...............";
    default:  return "##...#.#....#.."; /* '?' */
    }
}

static void rect(unsigned *fb, int x, int y, int w, int h, unsigned c)
{
    for (int j = y; j < y + h && j < H; j++)
        for (int i = x; i < x + w && i < W; i++)
            if (i >= 0 && j >= 0)
                fb[j * W + i] = c;
}

/* One DWM-shaped frame: black desktop, window sliding with seq (so every
 * seq has a distinct checksum), Luna Olive taskbar, green start. */
static void draw_label(unsigned *fb, int x, int y, const char *t, unsigned c)
{
    for (; *t; t++, x += 8) {
        const char *g = glyph(*t);
        for (int j = 0; j < 5; j++)
            for (int i = 0; i < 3; i++)
                if (g[j * 3 + i] == '#')
                    rect(fb, x + i * 2, y + j * 2, 2, 2, c);
    }
}

/* Label clipped to maxchars with a trailing '>' when clipped:
 * the panel never pretends a long name fits whole. */
static void draw_label_clip(unsigned *fb, int x, int y, const char *t,
                            int maxchars, unsigned c)
{
    char buf[64];
    int n = (int)strlen(t);
    if (n <= maxchars) { draw_label(fb, x, y, t, c); return; }
    if (maxchars > (int)sizeof buf - 1) maxchars = (int)sizeof buf - 1;
    memcpy(buf, t, maxchars - 1);
    buf[maxchars - 1] = '>';
    buf[maxchars] = 0;
    draw_label(fb, x, y, buf, c);
}

/* clock_label NULL = clock suppressed (pixel-diff compose
 * only); otherwise the exact per-seq label to render. */
/* suppress mask bits (pixel-diff composes only): passed
 * as a parameter, never a global the writer thread
 * could observe mid-compose and publish a frame the
 * tear check cannot recompose (torn=1 race). */
#define SUPPRESS_DESK 1
#define SUPPRESS_PIN 2
#define SUPPRESS_SP 4
#define SUPPRESS_REC 8
#define SUPPRESS_SHELL 16
#define SUPPRESS_FRAME 32
static void compose(unsigned *fb, unsigned s, int menu, int submenu,
                    int docsubmenu, int picsubmenu, int mussubmenu,
                    int vidsubmenu, int dwnsubmenu,
                    int cfgsubmenu, int srchsubmenu, int hlpsubmenu,
                    int runsubmenu, int loffsubmenu, int shutsubmenu,
                    int suppress,
                    const char *clock_label,
                    unsigned shell_focus_mask)
{
    int wx = 40 + (int)(s % 120);
    rect(fb, 0, 0, W, H, 0x000000);          /* black desktop */
    rect(fb, wx, 40, 400, 300, 0x202830);    /* DWM window surface */
    rect(fb, wx, 40, 400, 28, 0x3a6ea5);     /* title bar */
    rect(fb, wx + 20, 90, 200, 20, 0xffffff);/* content */
    if (desk_mode && !(suppress & SUPPRESS_DESK)) {
        /* Desktop icons, left column on the black desktop.
         * Drawn over the synthetic sliding window so the
         * tiles the scripted click hits are the tiles shown;
         * the start menu still overlays them. Empty = bare
         * black desktop, refused = REFUSED + reason panel. */
        if (desk_state != 0) {
            rect(fb, TILE_X0, TILE_Y0, 176, TILE_H, 0x141c0c);
            rect(fb, TILE_X0, TILE_Y0, 176, 2, 0x6b7c3f);
            rect(fb, TILE_X0, TILE_Y0 + TILE_H - 2, 176, 2, 0x6b7c3f);
            draw_label(fb, TILE_X0 + 8, TILE_Y0 + 10, "REFUSED",
                       0xd8e6c0);
            draw_label_clip(fb, TILE_X0 + 8, TILE_Y0 + 30,
                            desk_reason, 20, 0xd8e6c0);
        } else {
            for (int i = 0; i < desk_rendered(); i++) {
                int tx, ty;
                tile_pos(i, &tx, &ty);
                rect(fb, tx, ty, TILE_W, TILE_H, 0x141c0c);
                rect(fb, tx, ty, TILE_W, 2, 0x6b7c3f);
                rect(fb, tx, ty + TILE_H - 2, TILE_W, 2, 0x6b7c3f);
                rect(fb, tx + 24, ty + 6, 32, 32, 0x3a6ea5);
                rect(fb, tx + 32, ty + 14, 16, 16, 0xd8e6c0);
                draw_label_clip(fb, tx + 4, ty + 46,
                                desk_entries[i], TILE_CLIP, 0xd8e6c0);
            }
        }
    }
    if (frame_mode && !(suppress & SUPPRESS_FRAME)) {
        /* svc87 guest surface pixels, clipped to the
         * desktop area above the taskbar; menu/taskbar
         * still overlay. Refused = REFUSED + reason. */
        if (frame_state != 0) {
            rect(fb, 8, 8, 240, 64, 0x141c0c);
            rect(fb, 8, 8, 240, 2, 0x6b7c3f);
            rect(fb, 8, 70, 240, 2, 0x6b7c3f);
            draw_label(fb, 16, 18, "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, 16, 38, frame_reason, 28,
                            0xd8e6c0);
        } else {
            for (int dy = 0; dy < frame_h; dy++)
                for (int dx = 0; dx < frame_w; dx++) {
                    int x = frame_x + dx, y = frame_y + dy;
                    if (x >= 0 && x < W && y >= 0 &&
                        y < H - 40)
                        fb[y * W + x] = frame_px_color(
                            (long)dy * frame_w + dx);
                }
        }
    }
    if (menu) { /* two-column Olive start menu, dark, no white */
        rect(fb, MENU_X, MENU_Y, MENU_W / 2, MENU_H, 0x2e3a1e);
        rect(fb, MENU_X + MENU_W / 2, MENU_Y, MENU_W / 2, MENU_H, 0x55663a);
        rect(fb, MENU_X, MENU_Y, MENU_W, 40, 0x3f5526); /* header */
        for (int it = 0; it < ITEMS; it++) {
            int col = it / ITEM_ROWS, row = it % ITEM_ROWS;
            int ix = MENU_X + col * (MENU_W / 2);
            int iy = MENU_Y + 40 + row * ((MENU_H - 40) / ITEM_ROWS);
            if (row & 1)
                rect(fb, ix, iy, MENU_W / 2,
                     (MENU_H - 40) / ITEM_ROWS,
                     col ? 0x4c5e33 : 0x27331a);
            draw_label(fb, ix + 16, iy + 23, item_label[it], 0xd8e6c0);
        }
    }
    if (menu && sp_mode && !(suppress & SUPPRESS_SP) &&
        (sp_state != 0 || sp_count > 0)) {
        /* Start Menu pinned panel above the menu, dark
         * Olive. Empty discovery renders no panel at all
         * (suppressed-compose diff exactly 0); refused
         * renders REFUSED + reason. */
        char hdr[48];
        rect(fb, SP_X0, SP_Y, SP_W, SP_H, 0x35451f);
        rect(fb, SP_X0, SP_Y, SP_W, SP_HEADER, 0x3f5526);
        rect(fb, SP_X0, SP_Y, SP_W, 2, 0x6b7c3f);
        rect(fb, SP_X0 + SP_W - 2, SP_Y, 2, SP_H, 0x6b7c3f);
        if (sp_overflow() > 0)
            snprintf(hdr, sizeof hdr, "START PINNED +%d MORE",
                     sp_overflow());
        else
            snprintf(hdr, sizeof hdr, "START PINNED");
        draw_label(fb, SP_X0 + 12, SP_Y + 7, hdr, 0xd8e6c0);
        if (sp_state != 0) {
            draw_label(fb, SP_X0 + 12, SP_Y + SP_HEADER + 7,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SP_X0 + 12,
                            SP_Y + SP_HEADER + SP_ROW_H + 7,
                            sp_reason, SP_CLIP, 0xd8e6c0);
        } else {
            for (int i = 0; i < sp_rendered(); i++) {
                int ry = SP_Y + SP_HEADER + i * SP_ROW_H;
                if (i & 1)
                    rect(fb, SP_X0, ry, SP_W, SP_ROW_H, 0x2e3a1e);
                rect(fb, SP_X0 + 12, ry + 5, 12, 12, 0x3a6ea5);
                draw_label_clip(fb, SP_X0 + 32, ry + 7,
                                sp_entries[i], SP_CLIP, 0xd8e6c0);
            }
        }
    }
    if (menu && rec_mode && !(suppress & SUPPRESS_REC)) {
        /* RECENT panel above the Programs submenu, dark
         * Olive. Empty discovery renders NO RECENT;
         * refused renders REFUSED + reason. */
        char hdr[48];
        rect(fb, REC_X0, REC_Y, REC_W, REC_H, 0x35451f);
        rect(fb, REC_X0, REC_Y, REC_W, REC_HEADER, 0x3f5526);
        rect(fb, REC_X0, REC_Y, REC_W, 2, 0x6b7c3f);
        rect(fb, REC_X0 + REC_W - 2, REC_Y, 2, REC_H, 0x6b7c3f);
        if (rec_overflow() > 0)
            snprintf(hdr, sizeof hdr, "RECENT +%d MORE",
                     rec_overflow());
        else
            snprintf(hdr, sizeof hdr, "RECENT");
        draw_label(fb, REC_X0 + 12, REC_Y + 7, hdr, 0xd8e6c0);
        if (rec_state != 0) {
            draw_label(fb, REC_X0 + 12, REC_Y + REC_HEADER + 7,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, REC_X0 + 12,
                            REC_Y + REC_HEADER + REC_ROW_H + 7,
                            rec_reason, REC_CLIP, 0xd8e6c0);
        } else if (rec_count == 0) {
            draw_label(fb, REC_X0 + 12, REC_Y + REC_HEADER + 7,
                       "NO RECENT", 0xd8e6c0);
        } else {
            for (int i = 0; i < rec_rendered(); i++) {
                int ry = REC_Y + REC_HEADER + i * REC_ROW_H;
                if (i & 1)
                    rect(fb, REC_X0, ry, REC_W, REC_ROW_H,
                         0x2e3a1e);
                rect(fb, REC_X0 + 12, ry + 5, 12, 12, 0x3a6ea5);
                draw_label_clip(fb, REC_X0 + 32, ry + 7,
                                rec_entries[i], REC_CLIP,
                                0xd8e6c0);
            }
        }
    }
    if (menu && submenu) { /* Programs submenu, dark Olive */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "PROGRAMS", 0xd8e6c0);
        if (prog_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            prog_reason, SUB_CLIP, 0xd8e6c0);
        } else if (prog_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO PROGRAMS", 0xd8e6c0);
        } else {
            int base = prog_page() * SUB_ROWS;
            for (int i = 0; i < prog_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                prog_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (prog_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         prog_page() + 1, prog_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && docsubmenu) { /* Documents submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "DOCUMENTS",
                   0xd8e6c0);
        if (doc_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            doc_reason, SUB_CLIP, 0xd8e6c0);
        } else if (doc_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO DOCUMENTS", 0xd8e6c0);
        } else {
            int base = doc_page() * SUB_ROWS;
            for (int i = 0; i < doc_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                doc_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (doc_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         doc_page() + 1, doc_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && picsubmenu) { /* Pictures submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "PICTURES",
                   0xd8e6c0);
        if (pic_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            pic_reason, SUB_CLIP, 0xd8e6c0);
        } else if (pic_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO PICTURES", 0xd8e6c0);
        } else {
            int base = pic_page() * SUB_ROWS;
            for (int i = 0; i < pic_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                pic_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (pic_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         pic_page() + 1, pic_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && mussubmenu) { /* Music submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "MUSIC",
                   0xd8e6c0);
        if (mus_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            mus_reason, SUB_CLIP, 0xd8e6c0);
        } else if (mus_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO MUSIC", 0xd8e6c0);
        } else {
            int base = mus_page() * SUB_ROWS;
            for (int i = 0; i < mus_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                mus_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (mus_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         mus_page() + 1, mus_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && vidsubmenu) { /* Videos submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "VIDEOS",
                   0xd8e6c0);
        if (vid_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            vid_reason, SUB_CLIP, 0xd8e6c0);
        } else if (vid_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO VIDEOS", 0xd8e6c0);
        } else {
            int base = vid_page() * SUB_ROWS;
            for (int i = 0; i < vid_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                vid_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (vid_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         vid_page() + 1, vid_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && dwnsubmenu) { /* Downloads submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "DOWNLOADS",
                   0xd8e6c0);
        if (dwn_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            dwn_reason, SUB_CLIP, 0xd8e6c0);
        } else if (dwn_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO DOWNLOADS", 0xd8e6c0);
        } else {
            int base = dwn_page() * SUB_ROWS;
            for (int i = 0; i < dwn_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                dwn_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (dwn_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         dwn_page() + 1, dwn_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && cfgsubmenu) { /* Settings submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "SETTINGS",
                   0xd8e6c0);
        if (cfg_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            cfg_reason, SUB_CLIP, 0xd8e6c0);
        } else if (cfg_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO SETTINGS", 0xd8e6c0);
        } else {
            int base = cfg_page() * SUB_ROWS;
            for (int i = 0; i < cfg_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                cfg_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (cfg_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         cfg_page() + 1, cfg_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && srchsubmenu) { /* Search submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "SEARCH",
                   0xd8e6c0);
        if (srch_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            srch_reason, SUB_CLIP, 0xd8e6c0);
        } else if (srch_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO RESULTS", 0xd8e6c0);
        } else {
            int base = srch_page() * SUB_ROWS;
            for (int i = 0; i < srch_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                char buf[192];
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                srch_label(base + i, buf, sizeof buf);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                buf, SUB_CLIP, 0xd8e6c0);
            }
            if (srch_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         srch_page() + 1, srch_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && hlpsubmenu) { /* Help submenu, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "HELP",
                   0xd8e6c0);
        if (hlp_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            hlp_reason, SUB_CLIP, 0xd8e6c0);
        } else if (hlp_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO HELP", 0xd8e6c0);
        } else {
            int base = hlp_page() * SUB_ROWS;
            for (int i = 0; i < hlp_rendered(); i++) {
                int ry = SUB_Y + SUB_HEADER + i * SUB_ROW_H;
                if (i & 1)
                    rect(fb, SUB_X, ry, SUB_W, SUB_ROW_H, 0x2e3a1e);
                draw_label_clip(fb, SUB_X + 12, ry + 8,
                                hlp_entries[base + i], SUB_CLIP,
                                0xd8e6c0);
            }
            if (hlp_pages() > 1) {
                char pg[32];
                snprintf(pg, sizeof pg, "PAGE %d/%d",
                         hlp_page() + 1, hlp_pages());
                draw_label(fb, SUB_X + 12, SUB_Y + SUB_H - 16, pg,
                           0xd8e6c0);
            }
        }
    }
    if (menu && runsubmenu) { /* Run panel, dark Olive,
                               * Programs-submenu geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "RUN",
                   0xd8e6c0);
        if (run_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            run_reason, SUB_CLIP, 0xd8e6c0);
        } else if (run_count == 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "NO RUN COMMAND", 0xd8e6c0);
        } else {
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + 8,
                            run_command, SUB_CLIP, 0xd8e6c0);
        }
    }
    if (menu && loffsubmenu) { /* Log Off confirm panel,
                               * dark Olive, Programs geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "LOG OFF",
                   0xd8e6c0);
        if (loff_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            loff_reason, SUB_CLIP, 0xd8e6c0);
        } else {
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + 8,
                            loff_label, SUB_CLIP, 0xd8e6c0);
        }
    }
    if (menu && shutsubmenu) { /* Shut Down confirm panel,
                               * dark Olive, Programs geometry */
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_H, 0x35451f);
        rect(fb, SUB_X, SUB_Y, SUB_W, SUB_HEADER, 0x3f5526);
        rect(fb, SUB_X, SUB_Y, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X, SUB_Y + SUB_H - 2, SUB_W, 2, 0x6b7c3f);
        rect(fb, SUB_X + SUB_W - 2, SUB_Y, 2, SUB_H, 0x6b7c3f);
        draw_label(fb, SUB_X + 12, SUB_Y + 11, "SHUT DOWN",
                   0xd8e6c0);
        if (shut_state != 0) {
            draw_label(fb, SUB_X + 12, SUB_Y + SUB_HEADER + 8,
                       "REFUSED", 0xd8e6c0);
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + SUB_ROW_H + 8,
                            shut_reason, SUB_CLIP, 0xd8e6c0);
        } else {
            draw_label_clip(fb, SUB_X + 12,
                            SUB_Y + SUB_HEADER + 8,
                            shut_label, SUB_CLIP, 0xd8e6c0);
        }
    }
    rect(fb, 0, H - 40, W, 40, 0x6b7c3f);    /* Luna Olive taskbar */
    rect(fb, 0, H - 40, 90, 40, 0x4a8f2a);   /* green start */
    if (pin_mode && !(suppress & SUPPRESS_PIN)) {
        /* Pinned buttons right of start, tray reserved.
         * Empty = bare Olive taskbar, refused = REFUSED +
         * reason panel in the pinned area. */
        if (pin_state != 0) {
            char buf[80];
            rect(fb, PIN_X0, PIN_Y, PIN_MAX * PIN_STEP - 4,
                 PIN_H, 0x2e3a1e);
            rect(fb, PIN_X0, PIN_Y, PIN_MAX * PIN_STEP - 4, 2,
                 0xd8e6c0);
            snprintf(buf, sizeof buf, "REFUSED %s", pin_reason);
            draw_label_clip(fb, PIN_X0 + 8, PIN_Y + 11, buf, 54,
                            0xd8e6c0);
        } else {
            for (int i = 0; i < pin_rendered(); i++) {
                int bx = PIN_X0 + i * PIN_STEP;
                rect(fb, bx, PIN_Y, PIN_W, PIN_H, 0x55663a);
                rect(fb, bx, PIN_Y, PIN_W, 2, 0xd8e6c0);
                rect(fb, bx, PIN_Y + PIN_H - 2, PIN_W, 2,
                     0x2e3a1e);
                rect(fb, bx + 6, PIN_Y + 4, 12, 12, 0x3a6ea5);
                draw_label_clip(fb, bx + 4, PIN_Y + 19,
                                pin_entries[i], PIN_CLIP,
                                0xd8e6c0);
            }
        }
    }
    if (clock_label) {
        /* Tray clock inset panel in the reserved area
         * only; label centered, existing glyph path.
         * Label width = chars*8-2 ("12:00 AM" = 62). */
        int lw = (int)strlen(clock_label) * 8 - 2;
        rect(fb, TRAY_X, TRAY_PANEL_Y, TRAY_PANEL_W,
             TRAY_PANEL_H, 0x55663a);
        rect(fb, TRAY_X, TRAY_PANEL_Y, TRAY_PANEL_W, 2,
             0x2e3a1e); /* inset: dark top, light bottom */
        rect(fb, TRAY_X, TRAY_PANEL_Y + TRAY_PANEL_H - 2,
             TRAY_PANEL_W, 2, 0x8a9a5b);
        draw_label(fb, TRAY_X + (TRAY_PANEL_W - lw) / 2,
                   (shell_mode && !(suppress & SUPPRESS_SHELL) &&
                    shell_tray_rendered() > 0) ? H - 16 : H - 25,
                   clock_label, 0xd8e6c0);
    }
    if (shell_mode && !(suppress & SUPPRESS_SHELL)) {
        /* Guest grouped windows + tray from the svc86
         * snapshot, after pinned buttons / clock panel so
         * existing geometry never moves. Empty = bare
         * taskbar/tray, refused = REFUSED + reason in the
         * remaining button row (status exact even when
         * pinned buttons leave no row width). */
        if (shell_state != 0) {
            int rx = PIN_X0 + shell_slot_offset() * PIN_STEP;
            int rw = PIN_X0 + PIN_MAX * PIN_STEP - 4 - rx;
            if (rw >= 40) {
                char buf[80];
                rect(fb, rx, PIN_Y, rw, PIN_H, 0x2e3a1e);
                rect(fb, rx, PIN_Y, rw, 2, 0xd8e6c0);
                snprintf(buf, sizeof buf, "REFUSED %s",
                         shell_reason);
                draw_label_clip(fb, rx + 8, PIN_Y + 11, buf,
                                (rw - 16) / 8, 0xd8e6c0);
            }
        } else {
            for (int i = 0; i < shell_rendered(); i++) {
                int bx = PIN_X0 +
                         (shell_slot_offset() + i) * PIN_STEP;
                int foc = (shell_focus_mask >> i) & 1;
                rect(fb, bx, PIN_Y, PIN_W, PIN_H,
                     foc ? 0x7a8f4a : 0x4c5e33);
                rect(fb, bx, PIN_Y, PIN_W, 2, 0xd8e6c0);
                rect(fb, bx, PIN_Y + PIN_H - 2, PIN_W, 2,
                     0x2e3a1e);
                rect(fb, bx + 6, PIN_Y + 4, 12, 12,
                     foc ? 0xd8e6c0 : 0x3a6ea5);
                if (shell_groups[i].wins > 1) {
                    char badge[16];
                    snprintf(badge, sizeof badge, "%d",
                             shell_groups[i].wins);
                    draw_label(fb,
                               bx + PIN_W - 4 -
                                   (int)strlen(badge) * 8,
                               PIN_Y + 4, badge, 0xd8e6c0);
                }
                draw_label_clip(fb, bx + 4, PIN_Y + 19,
                                shell_groups[i].group,
                                SHELL_CLIP, 0xd8e6c0);
            }
            for (int i = 0; i < shell_tray_rendered(); i++) {
                int tx = TRAY_X + 4 +
                         i * SHELL_TRAY_TILE_STEP;
                /* Tile glyph from icon-ref truth
                 * (win-<group> initial), tip initial
                 * only when no icon-ref originated. */
                const char *glyph = shell_tray[i].tip;
                if (shell_tray[i].icon[0] &&
                    strcmp(shell_tray[i].icon, "-") != 0)
                    glyph = strncmp(shell_tray[i].icon,
                                    "win-", 4) == 0 &&
                            shell_tray[i].icon[4]
                        ? shell_tray[i].icon + 4
                        : shell_tray[i].icon;
                char initial[2] = { glyph[0] ? glyph[0]
                                        : '?', 0 };
                rect(fb, tx, TRAY_PANEL_Y + 3,
                     SHELL_TRAY_TILE_W, SHELL_TRAY_TILE_H,
                     0x3a6ea5);
                rect(fb, tx, TRAY_PANEL_Y + 3,
                     SHELL_TRAY_TILE_W, 2, 0xd8e6c0);
                draw_label(fb, tx + 4, TRAY_PANEL_Y + 4,
                           initial, 0xd8e6c0);
            }
            /* Lifted markers, first-class paint: guest
             * Start = pressed inset border on the host
             * Start button (center pixel untouched);
             * identity/session/profile = strip above the
             * taskbar, clipped counted by the label path.
             * Never tray tiles. */
            if (shell_guest_start) {
                rect(fb, 2, H - 38, 86, 2, 0xd8e6c0);
                rect(fb, 2, H - 4, 86, 2, 0x2e3a1e);
                rect(fb, 2, H - 38, 2, 36, 0xd8e6c0);
                rect(fb, 86, H - 38, 2, 36, 0x2e3a1e);
            }
            if (shell_sid[0] || shell_profile[0]) {
                char strip[320];
                snprintf(strip, sizeof strip,
                         "SID %s SESSION %d PROFILE %s %s",
                         shell_sid[0] ? shell_sid : "-",
                         shell_session,
                         shell_profile[0]
                             ? shell_profile : "-",
                         shell_binding);
                rect(fb, PIN_X0, H - 56, PIN_MAX * PIN_STEP - 4,
                     14, 0x2e3a1e);
                rect(fb, PIN_X0, H - 56, PIN_MAX * PIN_STEP - 4,
                     2, 0xd8e6c0);
                draw_label_clip(fb, PIN_X0 + 6, H - 54, strip,
                                54, 0xd8e6c0);
            }
        }
    }
}

static uint64_t checksum(const unsigned *fb)
{
    uint64_t h = 1469598103934665603ull;
    for (int i = 0; i < W * H; i++) {
        h ^= fb[i];
        h *= 1099511628211ull;
    }
    return h;
}

static void *writer(void *arg)
{
    (void)arg;
    static unsigned back[W * H];
    for (unsigned s = 1; s <= NFRAMES; s++) {
        /* deterministic scripted input (membrane, not Wayland input):
         * OOB reject, open, second-click close, open, outside close,
         * open, item intent, open, Esc close. Ends closed. */
        switch (s) {
        case 30:  shell_pointer(-5, 999); break;
        case 50:  shell_pointer(45, H - 20); break;
        case 90:  shell_pointer(45, H - 20); break;
        case 130: shell_pointer(45, H - 20); break;
        case 170: shell_pointer(630, 200); break; /* outside: not RECENT panel (x<620,y<120) */
        case 180: shell_pointer(TRAY_X + TRAY_PANEL_W / 2,
                                H - 20); break; /* tray clock: no select/spawn, menu closed */
        case 200: shell_pointer(45, H - 20); break;
        case 205: if (pin_mode && pin_rendered() > 0)
                      /* menu open: pinned click blocked exact */
                      shell_pointer(PIN_X0 + PIN_W / 2, H - 20);
                  if (shell_mode && shell_rendered() > 0)
                      /* menu open: shell group click blocked */
                      shell_pointer(PIN_X0 +
                                        shell_slot_offset() *
                                            PIN_STEP +
                                        PIN_W / 2, H - 20);
                  break;
        case 210: if (prog_mode) /* PROGRAMS item opens submenu */
                      shell_pointer(MENU_X + 40, MENU_Y + 40 + 10);
                  break;
        case 215: if (prog_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label row,
                       * out-of-range clicks below the rendered
                       * rows: neither selects nor spawns. */
                      if (prog_state == 0 && prog_count > 0 &&
                          script_prog_index >= prog_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (prog_state == 0 && prog_count > 0)
                                        ? script_prog_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  } else if (desk_mode || pin_mode || sp_mode || rec_mode ||
                           doc_mode || pic_mode || mus_mode ||
                           vid_mode || dwn_mode || cfg_mode || srch_mode ||
                           hlp_mode || run_mode || loff_mode || shut_mode ||
                           shell_mode)
                      shell_pointer(630, 200); /* close: desktop/pinned next, outside RECENT panel */
                  else
                      shell_pointer(
                          MENU_X + (script_item / ITEM_ROWS) *
                                       (MENU_W / 2) + 40,
                          MENU_Y + 40 + (script_item % ITEM_ROWS) *
                                           ((MENU_H - 40) /
                                            ITEM_ROWS) + 10);
                  break;
        case 220: if (prog_mode && atomic_load(&menu_open))
                      shell_key(27); /* empty/refused/out-of-range */
                  if (desk_mode) {
                      /* Click the rendered tile for the scripted
                       * index (menu closed by now); empty/refused
                       * click the first tile slot / REFUSED
                       * panel, out-of-range clicks empty desktop:
                       * neither selects nor spawns. */
                      if (desk_state == 0 && desk_count > 0 &&
                          script_desk_index < desk_rendered()) {
                          int tx, ty;
                          tile_pos(script_desk_index, &tx, &ty);
                          shell_pointer(tx + TILE_W / 2,
                                        ty + TILE_H / 2);
                      } else if (desk_state == 0 && desk_count > 0)
                          shell_pointer(W - 20, 100);
                      else
                          shell_pointer(TILE_X0 + TILE_W / 2,
                                        TILE_Y0 + TILE_H / 2);
                  }
                  break;
        case 222: if (pin_mode) {
                      /* Click the rendered button for the
                       * scripted index (menu closed by now);
                       * empty/refused click the first pinned
                       * slot, out-of-range/overflowed click
                       * the tray: neither selects nor spawns. */
                      if (pin_state == 0 && pin_count > 0 &&
                          script_pin_index < pin_rendered())
                          shell_pointer(PIN_X0 +
                                            script_pin_index *
                                                PIN_STEP +
                                            PIN_W / 2,
                                        H - 20);
                      else if (pin_state == 0 && pin_count > 0)
                          shell_pointer(600, H - 20);
                      else
                          shell_pointer(PIN_X0 + PIN_W / 2,
                                        H - 20);
                  }
                  break;
        case 223: if (shell_mode) {
                      /* Click the rendered grouped button for
                       * the scripted index (menu closed by
                       * now); empty/refused click the first
                       * shell slot, out-of-range/overflowed
                       * click the tray clock area below the
                       * tiles: neither selects nor routes. */
                      if (shell_state == 0 &&
                          shell_group_count > 0 &&
                          script_shell_index < shell_rendered())
                          shell_pointer(PIN_X0 +
                                            (shell_slot_offset() +
                                             script_shell_index) *
                                                PIN_STEP +
                                            PIN_W / 2,
                                        H - 20);
                      else if (shell_state == 0 &&
                               shell_group_count > 0)
                          shell_pointer(600, H - 20);
                      else
                          shell_pointer(PIN_X0 +
                                            shell_slot_offset() *
                                                PIN_STEP +
                                            PIN_W / 2,
                                        H - 20);
                  }
                  break;
        case 224: if (shell_mode) {
                      /* Click the rendered tray tile for the
                       * scripted index; empty/refused/
                       * out-of-range click the tray clock
                       * area below the tiles: no select. */
                      if (shell_state == 0 &&
                          shell_tray_count > 0 &&
                          script_shell_tray_index <
                              shell_tray_rendered())
                          shell_pointer(TRAY_X + 4 +
                                            script_shell_tray_index *
                                                SHELL_TRAY_TILE_STEP +
                                            SHELL_TRAY_TILE_W / 2,
                                        TRAY_PANEL_Y + 3 +
                                            SHELL_TRAY_TILE_H / 2);
                      else
                          shell_pointer(600, H - 20);
                  }
                  break;
        case 225: shell_pointer(45, H - 20); break;
        /* Documents submenu stays open frames 226-230
         * (like Programs 210-214) so the presenter
         * mailbox cannot coalesce every doc-open frame
         * away before the pixel check samples one. */
        case 226: if (doc_mode) /* DOCUMENTS item opens submenu */
                      shell_pointer(MENU_X + 40,
                                    MENU_Y + 40 +
                                        ((MENU_H - 40) /
                                         ITEM_ROWS) + 10);
                  break;
        case 231: if (doc_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (doc_state == 0 && doc_count > 0 &&
                          script_doc_index >= doc_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (doc_state == 0 && doc_count > 0)
                                        ? script_doc_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Pictures submenu stays open frames 232-236
         * (like Documents 226-230) so the presenter
         * mailbox cannot coalesce every pic-open frame
         * away before the pixel check samples one. */
        case 232: if (pic_mode) {
                      /* A Documents selection just closed the
                       * menu; reopen it so the PICTURES row
                       * click below is a menu-open click,
                       * exactly as without Documents. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + 40,
                                    MENU_Y + 40 +
                                        2 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 237: if (pic_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (pic_state == 0 && pic_count > 0 &&
                          script_pic_index >= pic_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (pic_state == 0 && pic_count > 0)
                                        ? script_pic_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Music submenu stays open frames 238-242
         * (like Pictures 232-236) so the presenter
         * mailbox cannot coalesce every mus-open frame
         * away before the pixel check samples one. */
        case 238: if (mus_mode) {
                      /* A Documents/Pictures selection just
                       * closed the menu; reopen it so the
                       * MUSIC row click below is a menu-open
                       * click, exactly as without them. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + 40,
                                    MENU_Y + 40 +
                                        3 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 243: if (mus_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (mus_state == 0 && mus_count > 0 &&
                          script_mus_index >= mus_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (mus_state == 0 && mus_count > 0)
                                        ? script_mus_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Videos submenu stays open frames 244-248
         * (like Music 238-242) so the presenter
         * mailbox cannot coalesce every vid-open frame
         * away before the pixel check samples one. */
        case 244: if (vid_mode) {
                      /* A Documents/Pictures/Music selection just
                       * closed the menu; reopen it so the
                       * VIDEOS row click below is a menu-open
                       * click, exactly as without them. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + 40,
                                    MENU_Y + 40 +
                                        4 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 249: if (vid_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (vid_state == 0 && vid_count > 0 &&
                          script_vid_index >= vid_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (vid_state == 0 && vid_count > 0)
                                        ? script_vid_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Downloads submenu stays open frames 250-254
         * (like Videos 244-248) so the presenter
         * mailbox cannot coalesce every dwn-open frame
         * away before the pixel check samples one. */
        case 250: if (dwn_mode) {
                      /* A Documents/Pictures/Music/Videos selection just
                       * closed the menu; reopen it so the
                       * DOWNLOADS row click below is a menu-open
                       * click, exactly as without them. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + 40,
                                    MENU_Y + 40 +
                                        5 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 255: if (dwn_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (dwn_state == 0 && dwn_count > 0 &&
                          script_dwn_index >= dwn_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (dwn_state == 0 && dwn_count > 0)
                                        ? script_dwn_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Settings submenu stays open frames 256-260
         * (like Downloads 250-254) so the presenter
         * mailbox cannot coalesce every cfg-open frame
         * away before the pixel check samples one. */
        case 256: if (cfg_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads selection just
                       * closed the menu; reopen it so the
                       * SETTINGS row click below is a menu-open
                       * click, exactly as without them. SETTINGS
                       * is item 6: second column, first row. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + MENU_W / 2 + 40,
                                    MENU_Y + 40 + 10);
                  }
                  break;
        case 261: if (cfg_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (cfg_state == 0 && cfg_count > 0 &&
                          script_cfg_index >= cfg_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (cfg_state == 0 && cfg_count > 0)
                                        ? script_cfg_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Search submenu stays open frames 262-266
         * (like Settings 256-260) so the presenter
         * mailbox cannot coalesce every srch-open frame
         * away before the pixel check samples one. */
        case 262: if (srch_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/Settings selection just
                       * closed the menu; reopen it so the
                       * SEARCH row click below is a menu-open
                       * click, exactly as without them. SEARCH
                       * is item 7: second column, second row. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + MENU_W / 2 + 40,
                                    MENU_Y + 40 +
                                        ((MENU_H - 40) /
                                         ITEM_ROWS) + 10);
                  }
                  break;
        case 267: if (srch_mode) {
                      /* Click the rendered row for the scripted
                       * index; NO RESULTS/refused click its
                       * label row, out-of-range clicks below
                       * the rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (srch_state == 0 && srch_count > 0 &&
                          script_srch_index >= srch_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (srch_state == 0 && srch_count > 0)
                                        ? script_srch_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Help submenu stays open frames 268-272 (like
         * Search 262-266) so the presenter mailbox cannot
         * coalesce every hlp-open frame away before the
         * pixel check samples one. */
        case 268: if (hlp_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/
                       * Settings/Search selection just closed
                       * the menu; reopen it so the HELP row
                       * click below is a menu-open click,
                       * exactly as without them. HELP is
                       * item 8: second column, third row. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + MENU_W / 2 + 40,
                                    MENU_Y + 40 +
                                        2 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 273: if (hlp_mode) {
                      /* Click the rendered row for the scripted
                       * index; empty/refused click its label
                       * row, out-of-range clicks below the
                       * rendered rows: neither selects nor
                       * spawns. A selected row closes the
                       * menu. */
                      if (hlp_state == 0 && hlp_count > 0 &&
                          script_hlp_index >= hlp_count)
                          shell_pointer(SUB_X + 40, SUB_Y + SUB_H - 8);
                      else {
                          int row = (hlp_state == 0 && hlp_count > 0)
                                        ? script_hlp_index % SUB_ROWS
                                        : 0;
                          shell_pointer(SUB_X + 40,
                                        SUB_Y + SUB_HEADER +
                                            row * SUB_ROW_H + 10);
                      }
                  }
                  break;
        /* Run panel stays open frames 274-278 (like Help
         * 268-272) so the presenter mailbox cannot coalesce
         * every run-open frame away before the pixel check
         * samples one. */
        case 274: if (run_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/
                       * Settings/Search/Help selection just closed
                       * the menu; reopen it so the RUN row
                       * click below is a menu-open click,
                       * exactly as without them. RUN is
                       * item 9: second column, fourth row. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + MENU_W / 2 + 40,
                                    MENU_Y + 40 +
                                        3 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 279: if (run_mode) {
                      /* Click the rendered command row to
                       * confirm; NO RUN COMMAND/refused click
                       * its label row: neither selects nor
                       * spawns. A confirmed command closes
                       * the menu. */
                      shell_pointer(SUB_X + 40,
                                    SUB_Y + SUB_HEADER + 10);
                  }
                  break;
        /* Log Off panel stays open frames 280-284 (like Run
         * 274-278) so the presenter mailbox cannot coalesce
         * every loff-open frame away before the pixel check
         * samples one. */
        case 280: if (loff_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/
                       * Settings/Search/Help/Run selection just closed
                       * the menu; reopen it so the LOG OFF row
                       * click below is a menu-open click,
                       * exactly as without them. LOG OFF is
                       * item 10: second column, fifth row. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + MENU_W / 2 + 40,
                                    MENU_Y + 40 +
                                        4 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 285: if (loff_mode) {
                      /* Click the rendered confirm row to
                       * request the logoff; REFUSED clicks
                       * its label row: neither selects nor
                       * spawns. A confirmed logoff closes
                       * the menu. */
                      shell_pointer(SUB_X + 40,
                                    SUB_Y + SUB_HEADER + 10);
                  }
                  break;
        /* Shut Down panel stays open frames 286-290 (like Log Off
         * 280-284) so the presenter mailbox cannot coalesce
         * every shut-open frame away before the pixel check
         * samples one. */
        case 286: if (shut_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/
                       * Settings/Search/Help/Run/LogOff selection
                       * just closed the menu; reopen it so the
                       * SHUT DOWN row click below is a menu-open
                       * click, exactly as without them. SHUT
                       * DOWN is item 11: second column, sixth
                       * row. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      shell_pointer(MENU_X + MENU_W / 2 + 40,
                                    MENU_Y + 40 +
                                        5 * ((MENU_H - 40) /
                                             ITEM_ROWS) + 10);
                  }
                  break;
        case 291: if (shut_mode) {
                      /* Click the rendered confirm row to
                       * request the shutdown; REFUSED clicks
                       * its label row: neither selects nor
                       * spawns, powers nothing off. A
                       * confirmed shutdown closes the menu. */
                      shell_pointer(SUB_X + 40,
                                    SUB_Y + SUB_HEADER + 10);
                  }
                  break;
        case 292: if (rec_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/Settings/Search/Help/Run/LogOff/ShutDown selection
                       * just closed the menu; reopen it so
                       * the Recent click below is a menu-open
                       * click, exactly as without them. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      /* Menu open: click the rendered RECENT
                       * row for the scripted index;
                       * empty/refused click the first row
                       * slot (NO RECENT / REFUSED), out-of-
                       * range/overflowed click the panel
                       * header: neither selects nor spawns,
                       * menu stays open. A selected row
                       * closes the menu. */
                      if (rec_state == 0 && rec_count > 0 &&
                          script_rec_index < rec_rendered())
                          shell_pointer(REC_X0 + 40,
                                        REC_Y + REC_HEADER +
                                            script_rec_index *
                                                REC_ROW_H + 12);
                      else if (rec_state == 0 && rec_count > 0)
                          shell_pointer(REC_X0 + 40, REC_Y + 12);
                      else
                          shell_pointer(REC_X0 + 40,
                                        REC_Y + REC_HEADER + 12);
                  }
                  break;
        case 293: if (sp_mode) {
                      /* A Documents/Pictures/Music/Videos/Downloads/Settings/Search/Help/Run/LogOff/ShutDown/Recent selection
                       * closed the menu; reopen it so the
                       * Start-pinned
                       * click below is a menu-open click,
                       * exactly as without Recent. */
                      if (!atomic_load(&menu_open))
                          shell_pointer(45, H - 20);
                      /* Menu open again: click the rendered
                       * pinned row for the scripted index;
                       * empty/refused click the first row
                       * slot, out-of-range/overflowed click
                       * the panel header: neither selects
                       * nor spawns. */
                      if (sp_state == 0 && sp_count > 0 &&
                          script_sp_index < sp_rendered())
                          shell_pointer(SP_X0 + 40,
                                        SP_Y + SP_HEADER +
                                            script_sp_index *
                                                SP_ROW_H + 12);
                      else if (sp_state == 0 && sp_count > 0)
                          shell_pointer(SP_X0 + 40, SP_Y + 12);
                      else
                          shell_pointer(SP_X0 + 40,
                                        SP_Y + SP_HEADER + 12);
                  }
                  break;
        case 294: shell_key(27); break;
        }
        gen_menu[s] = (unsigned char)atomic_load(&menu_open);
        gen_submenu[s] = (unsigned char)atomic_load(&submenu_open);
        gen_doc[s] = (unsigned char)atomic_load(&doc_open);
        gen_pic[s] = (unsigned char)atomic_load(&pic_open);
        gen_mus[s] = (unsigned char)atomic_load(&mus_open);
        gen_vid[s] = (unsigned char)atomic_load(&vid_open);
        gen_dwn[s] = (unsigned char)atomic_load(&dwn_open);
        gen_cfg[s] = (unsigned char)atomic_load(&cfg_open);
        gen_srch[s] = (unsigned char)atomic_load(&srch_open);
        gen_hlp[s] = (unsigned char)atomic_load(&hlp_open);
        gen_run[s] = (unsigned char)atomic_load(&run_open);
        gen_loff[s] = (unsigned char)atomic_load(&loff_open);
        gen_shut[s] = (unsigned char)atomic_load(&shut_open);
        /* sample the tray clock for this exact seq; the
         * presenter recomposes this recorded label */
        sample_clock(gen_clock[s], sizeof gen_clock[s],
                     &gen_clock_hour[s], &gen_clock_min[s]);
        gen_shell_focus[s] = 0;
        for (int i = 0; i < shell_rendered() && i < 8; i++)
            if (shell_groups[i].focused > 0)
                gen_shell_focus[s] |= (unsigned char)(1u << i);
        compose(back, s, gen_menu[s], gen_submenu[s], gen_doc[s],
                gen_pic[s], gen_mus[s], gen_vid[s], gen_dwn[s],
                gen_cfg[s], gen_srch[s], gen_hlp[s], gen_run[s], gen_loff[s],
                gen_shut[s], 0,
                gen_clock[s], gen_shell_focus[s]);
        atomic_fetch_add_explicit(&seq, 1, memory_order_acq_rel); /* odd */
        memcpy(shared_fb, back, sizeof shared_fb);
        atomic_fetch_add_explicit(&seq, 1, memory_order_release); /* even */
        /* publish at ~120 Hz against a 60 Hz presenter */
        struct timespec ts = {0, 8333333};
        nanosleep(&ts, NULL);
    }
    atomic_store(&writer_done, 1);
    return NULL;
}

/* Seqlock copy-out, same shape as ntview-wl: 1 = whole frame (*gen),
 * 0 = writer overlapped the copy, caller retries on the next tick. */
static int copy_whole(unsigned *dst, unsigned *gen, long *retries)
{
    for (;;) {
        unsigned s1 = atomic_load_explicit(&seq, memory_order_acquire);
        if (s1 & 1) {
            (*retries)++;
            struct timespec ts = {0, 100000};
            nanosleep(&ts, NULL);
            if (atomic_load(&writer_done) &&
                (atomic_load(&seq) & 1))
                return 0;
            continue;
        }
        memcpy(dst, shared_fb, sizeof shared_fb);
        atomic_thread_fence(memory_order_acquire);
        unsigned s2 = atomic_load_explicit(&seq, memory_order_acquire);
        if (s1 == s2) {
            *gen = s1 / 2;
            return 1;
        }
        (*retries)++;
    }
}

static int64_t now_ns(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000ll + ts.tv_nsec;
}

/* Query real discovery: fork/exec helper --list-programs /
 * --list-desktop / --list-pinned / --list-start-pinned /
 * --list-recent / --list-documents / --list-pictures /
 * --list-music / --list-videos / --list-downloads /
 * --list-settings / --list-help
 * (no shell), parse exact
 * status line. Any
 * malformation is a refused list (rendered REFUSED
 * malformed-list), never a guessed or partial list. */
static void load_list(const char *helper, const char *flag,
                      const char *kind, char (*entries)[161],
                      int *count_out, int *skipped_out,
                      int *state_out, char *reason_out)
{
    static char buf[65536];
    char *lines[PROG_MAX + 2];
    int nlines = 0, overflow = 0, status = 0;
    size_t used = 0;
    int fds[2];
    pid_t pid;

    *state_out = 1;
    snprintf(reason_out, 64, "malformed-list");
    if (pipe(fds) != 0)
        return;
    pid = fork();
    if (pid == 0) {
        dup2(fds[1], 1);
        close(fds[0]);
        close(fds[1]);
        execl(helper, helper, flag, (char *)NULL);
        _exit(127);
    }
    close(fds[1]);
    if (pid < 0) { close(fds[0]); return; }
    for (;;) {
        char chunk[4096];
        ssize_t r = read(fds[0], chunk, sizeof chunk);
        if (r < 0) { overflow = 1; break; }
        if (r == 0) break;
        if (used + (size_t)r < sizeof buf) {
            memcpy(buf + used, chunk, (size_t)r);
            used += (size_t)r;
        } else
            overflow = 1; /* keep draining, refuse whole */
    }
    close(fds[0]);
    if (waitpid(pid, &status, 0) < 0 || overflow ||
        !WIFEXITED(status))
        return;
    buf[used] = 0;
    if (used == 0 || buf[used - 1] != '\n')
        return;
    for (char *p = buf; *p; ) {
        char *nl = strchr(p, '\n');
        if (!nl || nlines > PROG_MAX)
            return;
        *nl = 0;
        lines[nlines++] = p;
        p = nl + 1;
    }
    if (nlines < 1)
        return;
    {
        const char *last = lines[nlines - 1];
        int count = -1, skipped = -1, consumed = 0;
        char fmt[96];
        snprintf(fmt, sizeof fmt,
                 "menu-launch status=%s-listed count=%%d "
                 "skipped=%%d spawned=0%%n", kind);
        if (sscanf(last, fmt, &count, &skipped, &consumed) == 2 &&
            consumed == (int)strlen(last)) {
            if (WEXITSTATUS(status) != 0 || count != nlines - 1 ||
                count < 0 || count > PROG_MAX || skipped < 0)
                return;
            for (int i = 0; i < count; i++) {
                size_t n = strlen(lines[i]);
                if (n < 1 || n > 160)
                    return;
                for (size_t j = 0; j < n; j++) {
                    unsigned char ch = (unsigned char)lines[i][j];
                    if (ch < 32 || ch == 127 || ch == '\\' ||
                        ((strcmp(kind, "desktop") == 0 ||
                          strcmp(kind, "pinned") == 0 ||
                          strcmp(kind, "start-pinned") == 0 ||
                          strcmp(kind, "recent") == 0 ||
                          strcmp(kind, "documents") == 0 ||
                          strcmp(kind, "pictures") == 0 ||
                          strcmp(kind, "music") == 0 ||
                          strcmp(kind, "videos") == 0 ||
                          strcmp(kind, "downloads") == 0 ||
                          strcmp(kind, "settings") == 0 ||
                          strcmp(kind, "help") == 0) &&
                         ch == '/'))
                        return;
                }
                memcpy(entries[i], lines[i], n + 1);
            }
            *count_out = count;
            *skipped_out = skipped;
            *state_out = 0;
            reason_out[0] = 0;
            return;
        }
    }
    {
        char pre[80];
        snprintf(pre, sizeof pre,
                 "menu-launch status=%s-refused reason=", kind);
        const char *last = lines[nlines - 1];
        size_t plen = strlen(pre);
        if (nlines == 1 && WEXITSTATUS(status) == 2 &&
            strncmp(last, pre, plen) == 0) {
            const char *r = last + plen;
            size_t n = strcspn(r, " ");
            int ok = n > 0 && n < 64 &&
                     strcmp(r + n, " spawned=0") == 0;
            /* too-many-entries carries limit/discovered/skipped
             * fields before spawned=0; accept that exact shape */
            if (!ok && n > 0 && n < 64) {
                int a, b, c, consumed = 0;
                ok = sscanf(r + n,
                            " limit=%d discovered=%d skipped=%d "
                            "spawned=0%n", &a, &b, &c, &consumed) == 3 &&
                     consumed == (int)strlen(r + n);
            }
            for (size_t i = 0; ok && i < n; i++)
                if (!((r[i] >= 'a' && r[i] <= 'z') ||
                      (r[i] >= '0' && r[i] <= '9') || r[i] == '-'))
                    ok = 0;
            if (ok) {
                memcpy(reason_out, r, n);
                reason_out[n] = 0;
            }
        }
    }
}

/* Query real search discovery: fork/exec helper
 * --list-search '<query>' (argv, no shell, query inert),
 * parse exact status line. Entry lines are
 * '<source><TAB><name>' with source one of the ten
 * profile .lnk sources exact; any malformation is a
 * refused list (REFUSED malformed-list), never a
 * guessed or partial list. */
static void load_search(const char *helper, const char *query)
{
    static char buf[65536];
    char *lines[PROG_MAX + 2];
    int nlines = 0, overflow = 0, status = 0;
    size_t used = 0;
    int fds[2];
    pid_t pid;
    static const char *sources[] = {
        "programs", "desktop", "pinned", "start-pinned",
        "recent", "documents", "pictures", "music",
        "videos", "downloads"
    };

    srch_state = 1;
    snprintf(srch_reason, sizeof srch_reason, "malformed-list");
    if (pipe(fds) != 0)
        return;
    pid = fork();
    if (pid == 0) {
        dup2(fds[1], 1);
        close(fds[0]);
        close(fds[1]);
        execl(helper, helper, "--list-search", query,
              (char *)NULL);
        _exit(127);
    }
    close(fds[1]);
    if (pid < 0) { close(fds[0]); return; }
    for (;;) {
        char chunk[4096];
        ssize_t r = read(fds[0], chunk, sizeof chunk);
        if (r < 0) { overflow = 1; break; }
        if (r == 0) break;
        if (used + (size_t)r < sizeof buf) {
            memcpy(buf + used, chunk, (size_t)r);
            used += (size_t)r;
        } else
            overflow = 1; /* keep draining, refuse whole */
    }
    close(fds[0]);
    if (waitpid(pid, &status, 0) < 0 || overflow ||
        !WIFEXITED(status))
        return;
    buf[used] = 0;
    if (used == 0 || buf[used - 1] != '\n')
        return;
    for (char *q = buf; *q; ) {
        char *nl = strchr(q, '\n');
        if (!nl || nlines > PROG_MAX)
            return;
        *nl = 0;
        lines[nlines++] = q;
        q = nl + 1;
    }
    if (nlines < 1)
        return;
    {
        const char *last = lines[nlines - 1];
        int count = -1, skipped = -1, consumed = 0;
        if (sscanf(last,
                   "menu-launch status=search-listed count=%d "
                   "skipped=%d spawned=0%n",
                   &count, &skipped, &consumed) == 2 &&
            consumed == (int)strlen(last)) {
            if (WEXITSTATUS(status) != 0 || count != nlines - 1 ||
                count < 0 || count > PROG_MAX || skipped < 0)
                return;
            for (int i = 0; i < count; i++) {
                char *tab = strchr(lines[i], '\t');
                const char *name;
                size_t sn, n;
                int src_ok = 0;
                if (!tab)
                    return;
                sn = (size_t)(tab - lines[i]);
                name = tab + 1;
                n = strlen(name);
                for (size_t k = 0;
                     k < sizeof sources / sizeof sources[0]; k++)
                    if (strlen(sources[k]) == sn &&
                        strncmp(lines[i], sources[k], sn) == 0)
                        src_ok = 1;
                if (!src_ok || n < 1 || n > 160)
                    return;
                for (size_t j = 0; j < n; j++) {
                    unsigned char ch = (unsigned char)name[j];
                    if (ch < 32 || ch == 127 || ch == '\\')
                        return;
                }
                /* slash only in a programs relative name */
                if (!(sn == 8 && strncmp(lines[i], "programs", 8) == 0) &&
                    strchr(name, '/'))
                    return;
                memcpy(srch_sources[i], lines[i], sn);
                srch_sources[i][sn] = 0;
                memcpy(srch_entries[i], name, n + 1);
            }
            srch_count = count;
            srch_skipped = skipped;
            srch_state = 0;
            srch_reason[0] = 0;
            return;
        }
    }
    {
        const char *pre = "menu-launch status=search-refused reason=";
        const char *last = lines[nlines - 1];
        size_t plen = strlen(pre);
        if (nlines == 1 && WEXITSTATUS(status) == 2 &&
            strncmp(last, pre, plen) == 0) {
            const char *r = last + plen;
            size_t n = strcspn(r, " ");
            int ok = n > 0 && n < 64 &&
                     strcmp(r + n, " spawned=0") == 0;
            if (!ok && n > 0 && n < 64) {
                int a, b, c, consumed = 0;
                ok = sscanf(r + n,
                            " limit=%d discovered=%d skipped=%d "
                            "spawned=0%n", &a, &b, &c, &consumed) == 3 &&
                     consumed == (int)strlen(r + n);
            }
            for (size_t i = 0; ok && i < n; i++)
                if (!((r[i] >= 'a' && r[i] <= 'z') ||
                      (r[i] >= '0' && r[i] <= '9') || r[i] == '-'))
                    ok = 0;
            if (ok) {
                memcpy(srch_reason, r, n);
                srch_reason[n] = 0;
            }
        }
    }
}

/* Query real run validation: fork/exec helper
 * --list-run '<command>' (argv, no shell, command inert),
 * parse exact status line. count=1 valid, count=0 empty;
 * any malformation is a refused panel (REFUSED
 * malformed-list), never a guessed command. */
static void load_run(const char *helper, const char *command)
{
    static char buf[4096];
    int overflow = 0, status = 0;
    size_t used = 0;
    int fds[2];
    pid_t pid;

    run_state = 1;
    snprintf(run_reason, sizeof run_reason, "malformed-list");
    if (pipe(fds) != 0)
        return;
    pid = fork();
    if (pid == 0) {
        dup2(fds[1], 1);
        close(fds[0]);
        close(fds[1]);
        execl(helper, helper, "--list-run", command,
              (char *)NULL);
        _exit(127);
    }
    close(fds[1]);
    if (pid < 0) { close(fds[0]); return; }
    for (;;) {
        char chunk[1024];
        ssize_t r = read(fds[0], chunk, sizeof chunk);
        if (r < 0) { overflow = 1; break; }
        if (r == 0) break;
        if (used + (size_t)r < sizeof buf) {
            memcpy(buf + used, chunk, (size_t)r);
            used += (size_t)r;
        } else
            overflow = 1; /* keep draining, refuse whole */
    }
    close(fds[0]);
    if (waitpid(pid, &status, 0) < 0 || overflow ||
        !WIFEXITED(status))
        return;
    buf[used] = 0;
    if (used == 0 || buf[used - 1] != '\n' ||
        strchr(buf, '\n') != buf + used - 1)
        return; /* exactly one status line */
    buf[used - 1] = 0;
    {
        int count = -1, consumed = 0;
        if (sscanf(buf,
                   "menu-launch status=run-listed count=%d "
                   "skipped=0 spawned=0%n",
                   &count, &consumed) == 1 &&
            consumed == (int)strlen(buf)) {
            if (WEXITSTATUS(status) != 0 ||
                (count != 0 && count != 1))
                return;
            run_count = count;
            run_state = 0;
            run_reason[0] = 0;
            return;
        }
    }
    {
        const char *pre = "menu-launch status=run-refused reason=";
        size_t plen = strlen(pre);
        if (WEXITSTATUS(status) == 2 &&
            strncmp(buf, pre, plen) == 0) {
            const char *r = buf + plen;
            size_t n = strcspn(r, " ");
            int ok = n > 0 && n < 64 &&
                     strcmp(r + n, " spawned=0") == 0;
            for (size_t i = 0; ok && i < n; i++)
                if (!((r[i] >= 'a' && r[i] <= 'z') ||
                      (r[i] >= '0' && r[i] <= '9') || r[i] == '-'))
                    ok = 0;
            if (ok) {
                memcpy(run_reason, r, n);
                run_reason[n] = 0;
            }
        }
    }
}

/* Query real logoff config validation: fork/exec helper
 * --list-logoff (argv, no shell), parse exact status line.
 * count=1 valid session+user config; any malformation is a
 * refused panel (REFUSED malformed-list), never a guessed
 * logoff. Validation only: no seat contact, spawns nothing. */
static void load_logoff(const char *helper)
{
    static char buf[4096];
    int overflow = 0, status = 0;
    size_t used = 0;
    int fds[2];
    pid_t pid;

    loff_state = 1;
    snprintf(loff_reason, sizeof loff_reason, "malformed-list");
    if (pipe(fds) != 0)
        return;
    pid = fork();
    if (pid == 0) {
        dup2(fds[1], 1);
        close(fds[0]);
        close(fds[1]);
        execl(helper, helper, "--list-logoff", (char *)NULL);
        _exit(127);
    }
    close(fds[1]);
    if (pid < 0) { close(fds[0]); return; }
    for (;;) {
        char chunk[1024];
        ssize_t r = read(fds[0], chunk, sizeof chunk);
        if (r < 0) { overflow = 1; break; }
        if (r == 0) break;
        if (used + (size_t)r < sizeof buf) {
            memcpy(buf + used, chunk, (size_t)r);
            used += (size_t)r;
        } else
            overflow = 1; /* keep draining, refuse whole */
    }
    close(fds[0]);
    if (waitpid(pid, &status, 0) < 0 || overflow ||
        !WIFEXITED(status))
        return;
    buf[used] = 0;
    if (used == 0 || buf[used - 1] != '\n' ||
        strchr(buf, '\n') != buf + used - 1)
        return; /* exactly one status line */
    buf[used - 1] = 0;
    if (strcmp(buf, "menu-launch status=logoff-listed count=1 "
                    "skipped=0 spawned=0") == 0) {
        if (WEXITSTATUS(status) != 0)
            return;
        loff_count = 1;
        loff_state = 0;
        loff_reason[0] = 0;
        return;
    }
    {
        const char *pre = "menu-launch status=logoff-refused reason=";
        size_t plen = strlen(pre);
        if (WEXITSTATUS(status) == 2 &&
            strncmp(buf, pre, plen) == 0) {
            const char *r = buf + plen;
            size_t n = strcspn(r, " ");
            int ok = n > 0 && n < 64 &&
                     strcmp(r + n, " spawned=0") == 0;
            for (size_t i = 0; ok && i < n; i++)
                if (!((r[i] >= 'a' && r[i] <= 'z') ||
                      (r[i] >= '0' && r[i] <= '9') || r[i] == '-'))
                    ok = 0;
            if (ok) {
                memcpy(loff_reason, r, n);
                loff_reason[n] = 0;
            }
        }
    }
}

/* Query real shutdown config validation: fork/exec helper
 * --list-shutdown (argv, no shell), parse exact status line.
 * count=1 valid session+user config; any malformation is a
 * refused panel (REFUSED malformed-list), never a guessed
 * shutdown. Validation only: no seat contact, spawns nothing. */
static void load_shutdown(const char *helper)
{
    static char buf[4096];
    int overflow = 0, status = 0;
    size_t used = 0;
    int fds[2];
    pid_t pid;

    shut_state = 1;
    snprintf(shut_reason, sizeof shut_reason, "malformed-list");
    if (pipe(fds) != 0)
        return;
    pid = fork();
    if (pid == 0) {
        dup2(fds[1], 1);
        close(fds[0]);
        close(fds[1]);
        execl(helper, helper, "--list-shutdown", (char *)NULL);
        _exit(127);
    }
    close(fds[1]);
    if (pid < 0) { close(fds[0]); return; }
    for (;;) {
        char chunk[1024];
        ssize_t r = read(fds[0], chunk, sizeof chunk);
        if (r < 0) { overflow = 1; break; }
        if (r == 0) break;
        if (used + (size_t)r < sizeof buf) {
            memcpy(buf + used, chunk, (size_t)r);
            used += (size_t)r;
        } else
            overflow = 1; /* keep draining, refuse whole */
    }
    close(fds[0]);
    if (waitpid(pid, &status, 0) < 0 || overflow ||
        !WIFEXITED(status))
        return;
    buf[used] = 0;
    if (used == 0 || buf[used - 1] != '\n' ||
        strchr(buf, '\n') != buf + used - 1)
        return; /* exactly one status line */
    buf[used - 1] = 0;
    if (strcmp(buf, "menu-launch status=shutdown-listed count=1 "
                    "skipped=0 spawned=0") == 0) {
        if (WEXITSTATUS(status) != 0)
            return;
        shut_count = 1;
        shut_state = 0;
        shut_reason[0] = 0;
        return;
    }
    {
        const char *pre = "menu-launch status=shutdown-refused reason=";
        size_t plen = strlen(pre);
        if (WEXITSTATUS(status) == 2 &&
            strncmp(buf, pre, plen) == 0) {
            const char *r = buf + plen;
            size_t n = strcspn(r, " ");
            int ok = n > 0 && n < 64 &&
                     strcmp(r + n, " spawned=0") == 0;
            for (size_t i = 0; ok && i < n; i++)
                if (!((r[i] >= 'a' && r[i] <= 'z') ||
                      (r[i] >= '0' && r[i] <= '9') || r[i] == '-'))
                    ok = 0;
            if (ok) {
                memcpy(shut_reason, r, n);
                shut_reason[n] = 0;
            }
        }
    }
}

/* Query svc86 shell-merge guest truth: fork/exec helper
 * --list-shell-taskbar (argv, no shell), parse presenter
 * records exact:
 *   identity|<sid>|<session>  profile|<dir>  start|1
 *   group|<group>|<wins>|<focused>|<first id>|<focused id or ->
 *   tray|<id>|<tip>|<icon-ref|->  pending|...
 *   menu-launch status=shell-taskbar-listed groups=G
 *     wins=N tray=M markers=K pending=P
 *     binding=bound|unbound established=false spawned=0
 * Binding gate (helper, RT_ARMED_* armed record): bound
 * only when identity/session/profile markers matched;
 * mismatch refuses whole before any record, rendered
 * REFUSED + exact reason, old paint never replaced by
 * another session's windows. Unbound paints labelled.
 * Counts cross-checked (group wins sum, focused <= wins,
 * focused id present iff focused > 0, no duplicate
 * group/tray id, markers each at most once and before
 * groups, SID S-1- shaped session>=1, pending count
 * matches ids, bounds group<=32 id<=64 tip<=128,
 * printable, no '|' inside fields); refused shape is one
 * status=shell-taskbar-refused reason=<exact> line rc=2.
 * Any malformation = REFUSED malformed-list, never a
 * guessed or partial taskbar. */
static int shell_field_ok(const char *f, size_t max, int nonempty)
{
    size_t n = strlen(f);
    if (n > max || (nonempty && n == 0))
        return 0;
    for (size_t i = 0; i < n; i++) {
        unsigned char ch = (unsigned char)f[i];
        if (ch < 32 || ch == 127 || ch == '|' || ch == '\'')
            return 0;
    }
    return 1;
}
static int shell_num_ok(const char *f, int *out)
{
    long v = 0;
    if (!*f)
        return 0;
    for (const char *p = f; *p; p++) {
        if (*p < '0' || *p > '9')
            return 0;
        v = v * 10 + (*p - '0');
        if (v > 100000)
            return 0;
    }
    *out = (int)v;
    return 1;
}
static void load_shell(const char *helper)
{
    static char buf[65536];
    char *lines[SHELL_GROUP_MAX + SHELL_TRAY_MAX + 6];
    int nlines = 0, overflow = 0, status = 0;
    size_t used = 0;
    int fds[2];
    pid_t pid;

    shell_state = 1;
    snprintf(shell_reason, sizeof shell_reason, "malformed-list");
    if (pipe(fds) != 0)
        return;
    pid = fork();
    if (pid == 0) {
        dup2(fds[1], 1);
        close(fds[0]);
        close(fds[1]);
        execl(helper, helper, "--list-shell-taskbar", (char *)NULL);
        _exit(127);
    }
    close(fds[1]);
    if (pid < 0) { close(fds[0]); return; }
    for (;;) {
        char chunk[4096];
        ssize_t r = read(fds[0], chunk, sizeof chunk);
        if (r < 0) { overflow = 1; break; }
        if (r == 0) break;
        if (used + (size_t)r < sizeof buf) {
            memcpy(buf + used, chunk, (size_t)r);
            used += (size_t)r;
        } else
            overflow = 1; /* keep draining, refuse whole */
    }
    close(fds[0]);
    if (waitpid(pid, &status, 0) < 0 || overflow ||
        !WIFEXITED(status))
        return;
    buf[used] = 0;
    if (used == 0 || buf[used - 1] != '\n')
        return;
    for (char *q = buf; *q; ) {
        char *nl = strchr(q, '\n');
        if (!nl || nlines > SHELL_GROUP_MAX + SHELL_TRAY_MAX + 4)
            return;
        *nl = 0;
        lines[nlines++] = q;
        q = nl + 1;
    }
    if (nlines < 1)
        return;
    {
        const char *pre =
            "menu-launch status=shell-taskbar-refused reason=";
        size_t plen = strlen(pre);
        const char *last = lines[nlines - 1];
        if (nlines == 1 && WEXITSTATUS(status) == 2 &&
            strncmp(last, pre, plen) == 0) {
            const char *r = last + plen;
            size_t n = strcspn(r, " ");
            int ok = n > 0 && n < 64 &&
                     strcmp(r + n, " spawned=0") == 0;
            for (size_t i = 0; ok && i < n; i++)
                if (!((r[i] >= 'a' && r[i] <= 'z') ||
                      (r[i] >= '0' && r[i] <= '9') || r[i] == '-'))
                    ok = 0;
            if (ok) {
                memcpy(shell_reason, r, n);
                shell_reason[n] = 0;
            }
            return;
        }
    }
    if (WEXITSTATUS(status) != 0)
        return;
    {
        int groups = -1, wins = -1, tray = -1, consumed = 0;
        int markers = -1, pending = -1;
        char binding[8] = "";
        const char *last = lines[nlines - 1];
        if (sscanf(last,
                   "menu-launch status=shell-taskbar-listed "
                   "groups=%d wins=%d tray=%d markers=%d "
                   "pending=%d binding=%7s "
                   "established=false spawned=0%n",
                   &groups, &wins, &tray, &markers, &pending,
                   binding, &consumed) != 6 ||
            (strcmp(binding, "bound") != 0 &&
             strcmp(binding, "unbound") != 0) ||
            (strcmp(binding, "bound") == 0 && markers < 2) ||
            consumed != (int)strlen(last) ||
            groups < 0 || groups > SHELL_GROUP_MAX ||
            wins < 0 || wins > SHELL_GROUP_MAX ||
            tray < 0 || tray > SHELL_TRAY_MAX ||
            markers < 0 || markers > 3 ||
            pending < 0 || pending > 16 ||
            groups + tray + markers + 1 != nlines - 1)
            return;
        int gi = 0, ti = 0, win_sum = 0, seen_tray = 0;
        int seen_group = 0, seen_pending = 0, mi = 0;
        shell_sid[0] = 0;
        shell_session = 0;
        shell_profile[0] = 0;
        shell_guest_start = 0;
        shell_pending_count = 0;
        strcpy(shell_pending_ids, "-");
        for (int i = 0; i < nlines - 1; i++) {
            char *f[7];
            int nf = 0;
            char *q = lines[i];
            for (;;) {
                if (nf > 6)
                    return;
                f[nf++] = q;
                char *bar = strchr(q, '|');
                if (!bar)
                    break;
                *bar = 0;
                q = bar + 1;
            }
            if (strcmp(f[0], "identity") == 0) {
                int sess;
                if (seen_group || seen_tray || seen_pending ||
                    nf != 3 || shell_sid[0] ||
                    !shell_field_ok(f[1], 64, 1) ||
                    strncmp(f[1], "S-1-", 4) != 0 ||
                    !shell_num_ok(f[2], &sess) || sess < 1)
                    return;
                for (const char *q = f[1] + 4; *q; q++)
                    if (!((*q >= '0' && *q <= '9') || *q == '-'))
                        return;
                strcpy(shell_sid, f[1]);
                shell_session = sess;
                mi++;
            } else if (strcmp(f[0], "profile") == 0) {
                if (seen_group || seen_tray || seen_pending ||
                    nf != 2 || shell_profile[0] ||
                    !shell_field_ok(f[1], 128, 1))
                    return;
                strcpy(shell_profile, f[1]);
                mi++;
            } else if (strcmp(f[0], "start") == 0) {
                if (seen_group || seen_tray || seen_pending ||
                    nf != 2 || shell_guest_start ||
                    strcmp(f[1], "1") != 0)
                    return;
                shell_guest_start = 1;
                mi++;
            } else if (strcmp(f[0], "pending") == 0) {
                int pc;
                if (seen_pending || nf != 3 ||
                    !shell_num_ok(f[1], &pc) || pc != pending ||
                    !shell_field_ok(f[2], 1088, 1) ||
                    (pc == 0 ? strcmp(f[2], "-") != 0
                             : strcmp(f[2], "-") == 0))
                    return;
                if (pc > 0) {
                    int commas = 0;
                    for (const char *q = f[2]; *q; q++)
                        if (*q == ',')
                            commas++;
                    if (commas != pc - 1)
                        return;
                }
                shell_pending_count = pc;
                strcpy(shell_pending_ids, f[2]);
                seen_pending = 1;
            } else if (strcmp(f[0], "group") == 0) {
                int gw, gf;
                seen_group = 1;
                if (seen_tray || seen_pending || nf != 6 ||
                    gi >= groups ||
                    !shell_field_ok(f[1], 32, 1) ||
                    !shell_num_ok(f[2], &gw) ||
                    !shell_num_ok(f[3], &gf) ||
                    gw < 1 || gf < 0 || gf > gw ||
                    !shell_field_ok(f[4], 64, 1) ||
                    (gf > 0
                         ? !shell_field_ok(f[5], 64, 1)
                         : strcmp(f[5], "-") != 0))
                    return;
                for (int j = 0; j < gi; j++)
                    if (strcmp(shell_groups[j].group, f[1]) == 0)
                        return;
                strcpy(shell_groups[gi].group, f[1]);
                shell_groups[gi].wins = gw;
                shell_groups[gi].focused = gf;
                strcpy(shell_groups[gi].first_id, f[4]);
                strcpy(shell_groups[gi].focus_id,
                       gf > 0 ? f[5] : "-");
                win_sum += gw;
                gi++;
            } else if (strcmp(f[0], "tray") == 0) {
                seen_tray = 1;
                if (seen_pending || nf != 4 || ti >= tray ||
                    strcmp(f[1], "tray:start") == 0 ||
                    strcmp(f[1], "tray:identity") == 0 ||
                    strcmp(f[1], "tray:profile") == 0 ||
                    !shell_field_ok(f[1], 64, 1) ||
                    !shell_field_ok(f[2], 128, 0) ||
                    !shell_field_ok(f[3], 256, 1) ||
                    f[3][0] == ' ' ||
                    f[3][strlen(f[3]) - 1] == ' ')
                    return;
                for (int j = 0; j < ti; j++)
                    if (strcmp(shell_tray[j].id, f[1]) == 0)
                        return;
                strcpy(shell_tray[ti].id, f[1]);
                strcpy(shell_tray[ti].tip, f[2]);
                strcpy(shell_tray[ti].icon, f[3]);
                ti++;
            } else
                return;
        }
        if (gi != groups || ti != tray || mi != markers ||
            !seen_pending || win_sum != wins)
            return;
        strcpy(shell_binding, binding);
        shell_group_count = groups;
        shell_win_count = wins;
        shell_tray_count = tray;
        shell_state = 0;
        shell_reason[0] = 0;
    }
}

static void load_frame_pixels(const char *path)
{
    static unsigned char *buf = NULL;
    if (!buf) buf = malloc(FRAME_PIXEL_MAX + 1024);
    if (!frame_pixels) frame_pixels = malloc(FRAME_PIXEL_MAX);
    frame_state = 1;
    if (!buf || !frame_pixels) {
        snprintf(frame_reason, sizeof frame_reason,
                 "pixel-alloc-failed");
        return;
    }
    snprintf(frame_reason, sizeof frame_reason,
             "malformed-pixel-file");
    FILE *f = fopen(path, "rb");
    if (!f) {
        snprintf(frame_reason, sizeof frame_reason,
                 "missing-pixel-file");
        return;
    }
    size_t used = fread(buf, 1, FRAME_PIXEL_MAX + 1024, f);
    int extra = fgetc(f);
    fclose(f);
    if (extra != EOF) {
        snprintf(frame_reason, sizeof frame_reason,
                 "torn-pixel-file");
        return;
    }
    unsigned char *nl = memchr(buf, '\n',
                               used < 512 ? used : 512);
    if (!nl)
        return;
    *nl = 0;
    char sumhex[16] = "";
    int consumed = 0;
    strcpy(frame_cursor, "default");
    if ((sscanf((char *)buf,
               "rt-frame-pixels hwnd=%llu rail=%llu "
               "seq=%llu geometry=%d,%d %dx%d format=%d "
               "nonzero=%ld checksum=%8[0-9a-f] "
               "pixel-bytes=%ld cursor=%15s "
               "binding=bound source=%15s "
               "established=false%n",
               &frame_hwnd, &frame_rail, &frame_seq,
               &frame_x, &frame_y, &frame_w, &frame_h,
               &frame_format, &frame_nonzero, sumhex,
               &frame_pixel_bytes, frame_cursor,
               frame_source, &consumed) != 13 &&
         sscanf((char *)buf,
               "rt-frame-pixels hwnd=%llu rail=%llu "
               "seq=%llu geometry=%d,%d %dx%d format=%d "
               "nonzero=%ld checksum=%8[0-9a-f] "
               "pixel-bytes=%ld binding=bound source=%15s "
               "established=false%n",
               &frame_hwnd, &frame_rail, &frame_seq,
               &frame_x, &frame_y, &frame_w, &frame_h,
               &frame_format, &frame_nonzero, sumhex,
               &frame_pixel_bytes, frame_source,
               &consumed) != 12) ||
        !frame_cursor_ok(frame_cursor) ||
        consumed != (int)strlen((char *)buf) ||
        strlen(sumhex) != 8 ||
        (strcmp(frame_source, "seat") != 0 &&
         strcmp(frame_source, "env-fallback") != 0) ||
        frame_hwnd < 1 || frame_rail < 1 || frame_seq < 1 ||
        frame_x < -16384 || frame_x > 16384 ||
        frame_y < -16384 || frame_y > 16384 ||
        frame_w < 1 || frame_w > 8192 ||
        frame_h < 1 || frame_h > 8192 ||
        (frame_format != 1 && frame_format != 2) ||
        frame_pixel_bytes != (long)frame_w * frame_h * 4 ||
        frame_pixel_bytes > FRAME_PIXEL_MAX ||
        frame_nonzero < 0 ||
        frame_nonzero > (long)frame_w * frame_h)
        return;
    frame_checksum = (unsigned)strtoul(sumhex, NULL, 16);
    size_t hdr = (size_t)(nl - buf) + 1;
    if (used != hdr + (size_t)frame_pixel_bytes) {
        snprintf(frame_reason, sizeof frame_reason,
                 "torn-pixel-file");
        return;
    }
    memcpy(frame_pixels, buf + hdr, (size_t)frame_pixel_bytes);
    unsigned h = 0x811c9dc5u;
    long nonzero = 0;
    for (long i = 0; i < frame_pixel_bytes; i++) {
        h ^= frame_pixels[i];
        h *= 0x01000193u;
    }
    for (long i = 0; i < frame_pixel_bytes; i += 4)
        if (frame_pixels[i] || frame_pixels[i + 1] ||
            frame_pixels[i + 2])
            nonzero++;
    if (h != frame_checksum || nonzero != frame_nonzero) {
        snprintf(frame_reason, sizeof frame_reason,
                 "pixel-drift");
        return;
    }
    frame_state = 0;
    frame_reason[0] = 0;
}

/* Bounded live reload: poll the bridge pixel file, repaint
 * on seq change. A refused reload restores the old frame
 * exact (globals + pixels) and counts refused; the old
 * frame is never replaced by fake/zero pixels. */
static void reload_frame_pixels(const char *path, int ticks,
                                int interval_ms)
{
    static unsigned char *keep_pixels = NULL;
    if (!keep_pixels) keep_pixels = malloc(FRAME_PIXEL_MAX);
    if (!keep_pixels || !frame_pixels) return;
    for (int t = 0; t < ticks; t++) {
        if (interval_ms > 0) {
            struct timespec ts = {interval_ms / 1000,
                (long)(interval_ms % 1000) * 1000000L};
            nanosleep(&ts, NULL);
        }
        int k_state = frame_state, k_x = frame_x, k_y = frame_y;
        int k_w = frame_w, k_h = frame_h, k_fmt = frame_format;
        unsigned long long k_hwnd = frame_hwnd, k_rail = frame_rail;
        unsigned long long k_seq = frame_seq;
        long k_nonzero = frame_nonzero, k_bytes = frame_pixel_bytes;
        unsigned k_sum = frame_checksum;
        char k_reason[64], k_source[16], k_cursor[16];
        strcpy(k_reason, frame_reason);
        strcpy(k_source, frame_source);
        strcpy(k_cursor, frame_cursor);
        /* refused frame paints nothing; copy only a
         * painted frame's validated byte count exact */
        long k_copy = (k_state == 0 && k_bytes > 0 &&
                       k_bytes <= FRAME_PIXEL_MAX)
                          ? k_bytes : 0;
        memcpy(keep_pixels, frame_pixels, (size_t)k_copy);
        load_frame_pixels(path);
        frame_reload_checked++;
        if (frame_state != 0) {
            frame_reload_refused++;
            frame_state = k_state; frame_x = k_x; frame_y = k_y;
            frame_w = k_w; frame_h = k_h; frame_format = k_fmt;
            frame_hwnd = k_hwnd; frame_rail = k_rail;
            frame_seq = k_seq; frame_nonzero = k_nonzero;
            frame_pixel_bytes = k_bytes; frame_checksum = k_sum;
            strcpy(frame_reason, k_reason);
            strcpy(frame_source, k_source);
            strcpy(frame_cursor, k_cursor);
            memcpy(frame_pixels, keep_pixels, (size_t)k_copy);
        } else if (k_state != 0 || frame_seq != k_seq ||
                   frame_hwnd != k_hwnd)
            frame_reload_changed++;
    }
}

/* Scripted pointer click -> frame-pointer record file.
 * Inside the painted surface only; surface-local coords.
 * Refused/outside appends nothing, queues nothing. */
static void record_frame_pointer(int cx, int cy, int code,
                                 int leave, const char *path)
{
    /* code -1 = hover move kind=1 code/flags 0;
     * code -2 = button release-all kind=7 x/y/code/
     * flags 0 (pointer/focus-loss reset). */
    pointer_state = 1;
    pointer_code = (leave || code < 0) ? 0 : code;
    pointer_kind = leave ? 5 : code == -2 ? 7 :
                   code < 0 ? 1 : 2;
    if (frame_state != 0) {
        snprintf(pointer_reason, sizeof pointer_reason,
                 "frame-refused");
        return;
    }
    if (cx < frame_x || cx >= frame_x + frame_w ||
        cy < frame_y || cy >= frame_y + frame_h ||
        cy >= H - 40) {
        snprintf(pointer_reason, sizeof pointer_reason,
                 "outside-surface");
        return;
    }
    pointer_x = code == -2 ? 0 : cx - frame_x;
    pointer_y = code == -2 ? 0 : cy - frame_y;
    FILE *f = fopen(path, "a");
    if (!f ||
        fprintf(f, "frame-pointer hwnd=%llu seq=%llu kind=%d "
                   "x=%d y=%d code=%d flags=%d "
                   "established=false\n",
                frame_hwnd, pointer_seq, pointer_kind,
                pointer_x, pointer_y, pointer_code,
                (leave || code < 0) ? 0 : 1) < 0 ||
        fclose(f) != 0) {
        snprintf(pointer_reason, sizeof pointer_reason,
                 "pointer-file-unwritable");
        return;
    }
    pointer_state = 0;
    if (leave)
        strcpy(frame_cursor, "default"); /* leave reset */
    snprintf(pointer_reason, sizeof pointer_reason, "none");
}

/* Scripted key -> frame-key record file. Painted surface
 * only (frame_state 0); bad VK/flags appends nothing.
 * Release-all (2026-12-25 weave): code 0 flags 0 with
 * kind 6 = keyboard focus-loss reset record, bridge
 * routes it seat-exempt, guest KEYUPs pressed VKs.
 * Char-text (2026-12-25 weave): flags -1 sentinel from
 * RT_FRAME_KEY=char:<codepoint> records kind 8 code =
 * Unicode scalar flags 0, bridge routes it, guest
 * KEYEVENTF_UNICODE -> WM_CHAR.
 * Focus-request (2026-12-25 weave): flags -2 sentinel
 * from RT_FRAME_KEY=focus records kind 9 code/flags 0,
 * bridge routes it seat-exempt, guest foregrounds
 * verified, svc86 originates real focus flip.
 * Close-request (2026-12-25 weave): flags -3 sentinel
 * from RT_FRAME_KEY=close records kind 10 code/flags
 * 0, bridge routes it seat-exempt, guest posts
 * WM_CLOSE (app may refuse), svc86 win-remove truth.
 * Resize-request (2026-12-25 weave): flags -4 sentinel
 * from RT_FRAME_KEY=resize:WxH records kind 11
 * x=width y=height code/flags 0, bridge routes it
 * seat-exempt, guest SetWindowPos no-move/no-zorder/
 * no-activate (app may clamp), frame/svc86 geometry
 * truth. */
static void record_frame_key(int x, int y, int code,
                             int flags, const char *path)
{
    key_state = 1;
    key_kind = flags == -8 ? 15 : flags == -7 ? 14 :
        flags == -6 ? 13 : flags == -5 ? 12 :
        flags == -4 ? 11 : flags == -3 ? 10 :
        flags == -2 ? 9 : flags == -1 ? 8 :
        (code == 0 && flags == 0) ? 6 : 4;
    key_x = key_kind == 11 ? x : 0;
    key_y = key_kind == 11 ? y : 0;
    if (frame_state != 0) {
        snprintf(key_reason, sizeof key_reason,
                 "frame-refused");
        return;
    }
    if (key_kind == 11) {
        if (code != 0 || x < 1 || x > 8192 ||
            y < 1 || y > 8192) {
            snprintf(key_reason, sizeof key_reason,
                     "bad-resize");
            return;
        }
        flags = 0;
    } else if (key_kind == 9 || key_kind == 10 ||
               key_kind == 12 || key_kind == 13 ||
               key_kind == 14 || key_kind == 15) {
        if (code != 0) {
            snprintf(key_reason, sizeof key_reason,
                     key_kind == 9 ? "bad-focus" :
                     key_kind == 10 ? "bad-close" :
                     key_kind == 12 ? "bad-maximize" :
                     key_kind == 13 ? "bad-unmaximize" :
                     key_kind == 14 ? "bad-fullscreen"
                                    : "bad-unfullscreen");
            return;
        }
        flags = 0;
    } else if (key_kind == 8) {
        if (code < 0x20 || code > 0x10ffff ||
            code == 0x7f ||
            (code >= 0xd800 && code <= 0xdfff)) {
            snprintf(key_reason, sizeof key_reason,
                     "bad-char");
            return;
        }
        flags = 0;
    } else if (key_kind == 4 &&
        (code < 1 || code > 255 || (flags & ~23) ||
         !(flags & 1) == !(flags & 2) ||
         ((flags & 16) && !(flags & 1)))) {
        snprintf(key_reason, sizeof key_reason, "bad-key");
        return;
    }
    key_code = code;
    key_flags = flags;
    FILE *f = fopen(path, "a");
    if (!f ||
        fprintf(f, "frame-key hwnd=%llu seq=%llu kind=%d "
                   "x=%d y=%d code=%d flags=%d "
                   "established=false\n",
                frame_hwnd, key_seq, key_kind, key_x,
                key_y, code, flags) < 0 ||
        fclose(f) != 0) {
        snprintf(key_reason, sizeof key_reason,
                 "key-file-unwritable");
        return;
    }
    key_state = 0;
    snprintf(key_reason, sizeof key_reason, "none");
}

/* Scripted wheel -> frame-wheel record file. Inside the
 * painted surface only; surface-local coords. Refused/
 * outside/bad-delta appends nothing, queues nothing. */
static void record_frame_wheel(int cx, int cy, int delta,
                               int flags, const char *path)
{
    wheel_state = 1;
    wheel_flags = flags;
    if (frame_state != 0) {
        snprintf(wheel_reason, sizeof wheel_reason,
                 "frame-refused");
        return;
    }
    if (cx < frame_x || cx >= frame_x + frame_w ||
        cy < frame_y || cy >= frame_y + frame_h ||
        cy >= H - 40) {
        snprintf(wheel_reason, sizeof wheel_reason,
                 "outside-surface");
        return;
    }
    if (delta == 0 || delta < -12000 || delta > 12000) {
        snprintf(wheel_reason, sizeof wheel_reason,
                 "bad-wheel");
        return;
    }
    wheel_x = cx - frame_x;
    wheel_y = cy - frame_y;
    wheel_delta = delta;
    wheel_flags = flags;
    FILE *f = fopen(path, "a");
    if (!f ||
        fprintf(f, "frame-wheel hwnd=%llu seq=%llu kind=3 "
                   "x=%d y=%d code=%d flags=%d "
                   "established=false\n",
                frame_hwnd, wheel_seq, wheel_x,
                wheel_y, delta, flags) < 0 ||
        fclose(f) != 0) {
        snprintf(wheel_reason, sizeof wheel_reason,
                 "wheel-file-unwritable");
        return;
    }
    wheel_state = 0;
    snprintf(wheel_reason, sizeof wheel_reason, "none");
}

int main(int argc, char **argv)
{
    const char *out = argc > 1 ? argv[1] : "dwm-top.ppm";
    double hz = 60.0;
    const char *ehz = getenv("RT_PRESENT_HZ");
    if (ehz && atof(ehz) > 0)
        hz = atof(ehz);
    int64_t period = (int64_t)(1e9 / hz);
    const char *eitem = getenv("RT_MENU_INTENT_ITEM");
    if (eitem) {
        script_item = atoi(eitem);
        if (script_item < 0 || script_item >= ITEMS) {
            fprintf(stderr, "RT_MENU_INTENT_ITEM %s out of range 0-%d\n",
                    eitem, ITEMS - 1);
            return 1;
        }
    }

    const char *eclock = getenv("RT_TRAY_CLOCK");
    if (eclock) {
        /* strict scripted override: exactly HH:MM 24-hour,
         * zero-padded; anything else refuses, no guess */
        int ok_clock = strlen(eclock) == 5 &&
                       eclock[0] >= '0' && eclock[0] <= '9' &&
                       eclock[1] >= '0' && eclock[1] <= '9' &&
                       eclock[2] == ':' &&
                       eclock[3] >= '0' && eclock[3] <= '9' &&
                       eclock[4] >= '0' && eclock[4] <= '9';
        if (ok_clock) {
            clock_override_hour =
                (eclock[0] - '0') * 10 + (eclock[1] - '0');
            clock_override_min =
                (eclock[3] - '0') * 10 + (eclock[4] - '0');
            ok_clock = clock_override_hour <= 23 &&
                       clock_override_min <= 59;
        }
        if (!ok_clock) {
            fprintf(stderr, "RT_TRAY_CLOCK %s bad "
                            "(want HH:MM 00:00-23:59); refusing\n",
                    eclock);
            return 1;
        }
        clock_override = 1;
    }
    {
        /* fail closed before presenting if the real time
         * source is broken; never render a guessed time */
        char label[16];
        int hh, mm;
        if (sample_clock(label, sizeof label, &hh, &mm) != 0) {
            fprintf(stderr, "trayclock state=refused "
                            "reason=localtime-failed; refusing\n");
            return 1;
        }
    }

    const char *helper = getenv("RT_MENU_LAUNCH_HELPER");
    const char *eprog = getenv("RT_MENU_PROGRAMS");
    if (eprog) {
        if (strcmp(eprog, "1") != 0) {
            fprintf(stderr, "RT_MENU_PROGRAMS %s not 1\n", eprog);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_MENU_PROGRAMS=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        prog_mode = 1;
        const char *eidx = getenv("RT_MENU_PROGRAM_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_MENU_PROGRAM_INDEX %s bad\n", eidx);
                return 1;
            }
            script_prog_index = (int)v;
        }
        load_list(helper, "--list-programs", "programs",
                  prog_entries, &prog_count, &prog_skipped,
                  &prog_state, prog_reason);
    }
    const char *edesk = getenv("RT_DESKTOP_ICONS");
    if (edesk) {
        if (strcmp(edesk, "1") != 0) {
            fprintf(stderr, "RT_DESKTOP_ICONS %s not 1\n", edesk);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_DESKTOP_ICONS=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        desk_mode = 1;
        const char *eidx = getenv("RT_DESKTOP_ICON_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_DESKTOP_ICON_INDEX %s bad\n", eidx);
                return 1;
            }
            script_desk_index = (int)v;
        }
        load_list(helper, "--list-desktop", "desktop",
                  desk_entries, &desk_count, &desk_skipped,
                  &desk_state, desk_reason);
    }

    const char *epin = getenv("RT_TASKBAR_PINNED");
    if (epin) {
        if (strcmp(epin, "1") != 0) {
            fprintf(stderr, "RT_TASKBAR_PINNED %s not 1\n", epin);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_TASKBAR_PINNED=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        pin_mode = 1;
        const char *eidx = getenv("RT_PINNED_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_PINNED_INDEX %s bad\n", eidx);
                return 1;
            }
            script_pin_index = (int)v;
        }
        load_list(helper, "--list-pinned", "pinned",
                  pin_entries, &pin_count, &pin_skipped,
                  &pin_state, pin_reason);
    }

    const char *esp = getenv("RT_START_PINNED");
    if (esp) {
        if (strcmp(esp, "1") != 0) {
            fprintf(stderr, "RT_START_PINNED %s not 1\n", esp);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_START_PINNED=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        sp_mode = 1;
        const char *eidx = getenv("RT_START_PINNED_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_START_PINNED_INDEX %s bad\n",
                        eidx);
                return 1;
            }
            script_sp_index = (int)v;
        }
        load_list(helper, "--list-start-pinned", "start-pinned",
                  sp_entries, &sp_count, &sp_skipped,
                  &sp_state, sp_reason);
    }

    const char *erec = getenv("RT_RECENT");
    if (erec) {
        if (strcmp(erec, "1") != 0) {
            fprintf(stderr, "RT_RECENT %s not 1\n", erec);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_RECENT=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        rec_mode = 1;
        const char *eidx = getenv("RT_RECENT_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_RECENT_INDEX %s bad\n", eidx);
                return 1;
            }
            script_rec_index = (int)v;
        }
        load_list(helper, "--list-recent", "recent",
                  rec_entries, &rec_count, &rec_skipped,
                  &rec_state, rec_reason);
    }

    const char *edoc = getenv("RT_DOCUMENTS");
    if (edoc) {
        if (strcmp(edoc, "1") != 0) {
            fprintf(stderr, "RT_DOCUMENTS %s not 1\n", edoc);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_DOCUMENTS=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        doc_mode = 1;
        const char *eidx = getenv("RT_DOCUMENTS_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_DOCUMENTS_INDEX %s bad\n", eidx);
                return 1;
            }
            script_doc_index = (int)v;
        }
        load_list(helper, "--list-documents", "documents",
                  doc_entries, &doc_count, &doc_skipped,
                  &doc_state, doc_reason);
    }

    const char *epic = getenv("RT_PICTURES");
    if (epic) {
        if (strcmp(epic, "1") != 0) {
            fprintf(stderr, "RT_PICTURES %s not 1\n", epic);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_PICTURES=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        pic_mode = 1;
        const char *eidx = getenv("RT_PICTURES_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_PICTURES_INDEX %s bad\n", eidx);
                return 1;
            }
            script_pic_index = (int)v;
        }
        load_list(helper, "--list-pictures", "pictures",
                  pic_entries, &pic_count, &pic_skipped,
                  &pic_state, pic_reason);
    }

    const char *emus = getenv("RT_MUSIC");
    if (emus) {
        if (strcmp(emus, "1") != 0) {
            fprintf(stderr, "RT_MUSIC %s not 1\n", emus);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_MUSIC=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        mus_mode = 1;
        const char *eidx = getenv("RT_MUSIC_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_MUSIC_INDEX %s bad\n", eidx);
                return 1;
            }
            script_mus_index = (int)v;
        }
        load_list(helper, "--list-music", "music",
                  mus_entries, &mus_count, &mus_skipped,
                  &mus_state, mus_reason);
    }

    const char *evid = getenv("RT_VIDEOS");
    if (evid) {
        if (strcmp(evid, "1") != 0) {
            fprintf(stderr, "RT_VIDEOS %s not 1\n", evid);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_VIDEOS=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        vid_mode = 1;
        const char *eidx = getenv("RT_VIDEOS_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_VIDEOS_INDEX %s bad\n", eidx);
                return 1;
            }
            script_vid_index = (int)v;
        }
        load_list(helper, "--list-videos", "videos",
                  vid_entries, &vid_count, &vid_skipped,
                  &vid_state, vid_reason);
    }

    const char *edwn = getenv("RT_DOWNLOADS");
    if (edwn) {
        if (strcmp(edwn, "1") != 0) {
            fprintf(stderr, "RT_DOWNLOADS %s not 1\n", edwn);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_DOWNLOADS=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        dwn_mode = 1;
        const char *eidx = getenv("RT_DOWNLOADS_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_DOWNLOADS_INDEX %s bad\n", eidx);
                return 1;
            }
            script_dwn_index = (int)v;
        }
        load_list(helper, "--list-downloads", "downloads",
                  dwn_entries, &dwn_count, &dwn_skipped,
                  &dwn_state, dwn_reason);
    }

    const char *ecfg = getenv("RT_SETTINGS");
    if (ecfg) {
        if (strcmp(ecfg, "1") != 0) {
            fprintf(stderr, "RT_SETTINGS %s not 1\n", ecfg);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_SETTINGS=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        cfg_mode = 1;
        const char *eidx = getenv("RT_SETTINGS_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_SETTINGS_INDEX %s bad\n", eidx);
                return 1;
            }
            script_cfg_index = (int)v;
        }
        load_list(helper, "--list-settings", "settings",
                  cfg_entries, &cfg_count, &cfg_skipped,
                  &cfg_state, cfg_reason);
    }

    const char *esrch = getenv("RT_SEARCH");
    if (esrch) {
        if (strcmp(esrch, "1") != 0) {
            fprintf(stderr, "RT_SEARCH %s not 1\n", esrch);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_SEARCH=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        srch_mode = 1;
        const char *eidx = getenv("RT_SEARCH_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_SEARCH_INDEX %s bad\n", eidx);
                return 1;
            }
            script_srch_index = (int)v;
        }
        /* Scripted query: unset = empty query (NO RESULTS,
         * spawns nothing); an over-long query is handed
         * to the helper truncated never -- it refuses
         * query-too-long exact, so pass it whole via a
         * bounded copy only when it fits, else a sentinel
         * over the 160-byte limit with the same refusal. */
        const char *eq = getenv("RT_SEARCH_QUERY");
        if (eq && strlen(eq) < sizeof srch_query)
            snprintf(srch_query, sizeof srch_query, "%s", eq);
        else if (eq)
            memset(srch_query, 'q', 161), srch_query[161] = 0;
        load_search(helper, srch_query);
    }

    const char *ehlp = getenv("RT_HELP");
    if (ehlp) {
        if (strcmp(ehlp, "1") != 0) {
            fprintf(stderr, "RT_HELP %s not 1\n", ehlp);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_HELP=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        hlp_mode = 1;
        const char *eidx = getenv("RT_HELP_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_HELP_INDEX %s bad\n", eidx);
                return 1;
            }
            script_hlp_index = (int)v;
        }
        load_list(helper, "--list-help", "help",
                  hlp_entries, &hlp_count, &hlp_skipped,
                  &hlp_state, hlp_reason);
    }

    const char *erun = getenv("RT_RUN");
    if (erun) {
        if (strcmp(erun, "1") != 0) {
            fprintf(stderr, "RT_RUN %s not 1\n", erun);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_RUN=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        run_mode = 1;
        /* Scripted command: unset = empty command (NO RUN
         * COMMAND, spawns nothing); an over-long command
         * is handed to the helper truncated never -- it
         * refuses command-too-long exact, so pass it whole
         * via a bounded copy only when it fits, else a
         * sentinel over the 512-byte limit with the same
         * refusal. */
        const char *ecmd = getenv("RT_RUN_COMMAND");
        if (ecmd && strlen(ecmd) < sizeof run_command)
            snprintf(run_command, sizeof run_command, "%s", ecmd);
        else if (ecmd)
            memset(run_command, 'c', 513), run_command[513] = 0;
        load_run(helper, run_command);
    }

    const char *eloff = getenv("RT_LOGOFF");
    if (eloff) {
        if (strcmp(eloff, "1") != 0) {
            fprintf(stderr, "RT_LOGOFF %s not 1\n", eloff);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_LOGOFF=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        loff_mode = 1;
        /* Confirm label from the same env the helper
         * validates exact; a bad config renders REFUSED +
         * reason instead, never this label. */
        const char *euser = getenv("RT_PROFILE_USER");
        const char *esess = getenv("RT_LOGOFF_SESSION");
        snprintf(loff_label, sizeof loff_label,
                 "LOG OFF %s SESSION %s",
                 euser ? euser : "", esess ? esess : "1");
        load_logoff(helper);
    }

    const char *eshut = getenv("RT_SHUTDOWN");
    if (eshut) {
        if (strcmp(eshut, "1") != 0) {
            fprintf(stderr, "RT_SHUTDOWN %s not 1\n", eshut);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_SHUTDOWN=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        shut_mode = 1;
        /* Confirm label from the same env the helper
         * validates exact; a bad config renders REFUSED +
         * reason instead, never this label. */
        const char *euser = getenv("RT_PROFILE_USER");
        const char *esess = getenv("RT_SHUTDOWN_SESSION");
        snprintf(shut_label, sizeof shut_label,
                 "SHUT DOWN %s SESSION %s",
                 euser ? euser : "", esess ? esess : "1");
        load_shutdown(helper);
    }

    const char *eshell = getenv("RT_SHELL_TASKBAR");
    if (eshell) {
        if (strcmp(eshell, "1") != 0) {
            fprintf(stderr, "RT_SHELL_TASKBAR %s not 1\n", eshell);
            return 1;
        }
        if (!helper || !*helper) {
            fprintf(stderr, "RT_SHELL_TASKBAR=1 but "
                            "RT_MENU_LAUNCH_HELPER unset; refusing\n");
            return 1;
        }
        shell_mode = 1;
        const char *eidx = getenv("RT_SHELL_INDEX");
        if (eidx) {
            char *end = NULL;
            long v = strtol(eidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_SHELL_INDEX %s bad\n", eidx);
                return 1;
            }
            script_shell_index = (int)v;
        }
        const char *etidx = getenv("RT_SHELL_TRAY_INDEX");
        if (etidx) {
            char *end = NULL;
            long v = strtol(etidx, &end, 10);
            if (!end || *end || v < 0 || v > 9999) {
                fprintf(stderr, "RT_SHELL_TRAY_INDEX %s bad\n",
                        etidx);
                return 1;
            }
            script_shell_tray_index = (int)v;
        }
        load_shell(helper);
    }

    const char *eframe = getenv("RT_FRAME_PIXELS");
    if (eframe) {
        if (strcmp(eframe, "1") != 0) {
            fprintf(stderr, "RT_FRAME_PIXELS %s not 1\n",
                    eframe);
            return 1;
        }
        const char *epath = getenv("RT_FRAME_PIXEL_FILE");
        if (!epath || !*epath) {
            fprintf(stderr, "RT_FRAME_PIXELS=1 but "
                            "RT_FRAME_PIXEL_FILE unset; "
                            "refusing\n");
            return 1;
        }
        frame_mode = 1;
        load_frame_pixels(epath);
        const char *ert = getenv("RT_FRAME_RELOAD_TICKS");
        if (ert) {
            char *end = NULL, *iend = NULL;
            long ticks = strtol(ert, &end, 10);
            long interval_ms = 0;
            const char *eri =
                getenv("RT_FRAME_RELOAD_INTERVAL_MS");
            if (eri)
                interval_ms = strtol(eri, &iend, 10);
            if (ticks < 1 || ticks > 10000 || interval_ms < 0 ||
                interval_ms > 5000 || !end || *end ||
                (eri && (!iend || *iend))) {
                fprintf(stderr, "RT_FRAME_RELOAD_TICKS/"
                                "INTERVAL_MS bad; refusing\n");
                return 1;
            }
            reload_frame_pixels(epath, (int)ticks,
                                (int)interval_ms);
        }
        const char *eptr = getenv("RT_FRAME_POINTER");
        if (eptr) {
            const char *epfile =
                getenv("RT_FRAME_POINTER_FILE");
            if (!epfile || !*epfile) {
                fprintf(stderr, "RT_FRAME_POINTER set but "
                                "RT_FRAME_POINTER_FILE unset; "
                                "refusing\n");
                return 1;
            }
            int cx = 0, cy = 0, consumed = 0;
            const char *epseq = getenv("RT_FRAME_POINTER_SEQ");
            if (epseq) {
                char *end = NULL;
                long v = strtol(epseq, &end, 10);
                if (!end || *end || v < 1 || v > 999999999) {
                    fprintf(stderr, "RT_FRAME_POINTER_SEQ %s "
                                    "bad; refusing\n", epseq);
                    return 1;
                }
                pointer_seq = (unsigned long long)v;
            }
            int pcode = 0, code_consumed = 0;
            int pshape = sscanf(eptr, "%d,%d%n", &cx, &cy,
                                &consumed) == 2 &&
                (consumed == (int)strlen(eptr) ||
                 !strcmp(eptr + consumed, ",leave") ||
                 !strcmp(eptr + consumed, ",move") ||
                 !strcmp(eptr + consumed,
                         ",release-all") ||
                 (sscanf(eptr + consumed, ",%d%n", &pcode,
                         &code_consumed) == 1 &&
                  eptr[consumed + code_consumed] == '\0' &&
                  pcode >= 0 && pcode <= 4));
            if (!pshape ||
                cx < 0 || cx >= W || cy < 0 || cy >= H) {
                fprintf(stderr, "RT_FRAME_POINTER %s bad "
                                "(want x,y[,code 0..4|,leave|,move"
                                "|,release-all] "
                                "in %dx%d); refusing\n",
                        eptr, W, H);
                return 1;
            }
            pointer_mode = 1;
            record_frame_pointer(cx, cy,
                consumed < (int)strlen(eptr) &&
                !strcmp(eptr + consumed, ",release-all")
                    ? -2 :
                consumed < (int)strlen(eptr) &&
                !strcmp(eptr + consumed, ",move") ? -1 : pcode,
                consumed < (int)strlen(eptr) &&
                !strcmp(eptr + consumed, ",leave"),
                epfile);
        }
        const char *ekey = getenv("RT_FRAME_KEY");
        if (ekey) {
            const char *ekfile =
                getenv("RT_FRAME_KEY_FILE");
            if (!ekfile || !*ekfile) {
                fprintf(stderr, "RT_FRAME_KEY set but "
                                "RT_FRAME_KEY_FILE unset; "
                                "refusing\n");
                return 1;
            }
            int code = 0, flags = 0, consumed = 0;
            int key_w = 0, key_h = 0;
            const char *ekseq = getenv("RT_FRAME_KEY_SEQ");
            if (ekseq) {
                char *end = NULL;
                long v = strtol(ekseq, &end, 10);
                if (!end || *end || v < 1 || v > 999999999) {
                    fprintf(stderr, "RT_FRAME_KEY_SEQ %s "
                                    "bad; refusing\n", ekseq);
                    return 1;
                }
                key_seq = (unsigned long long)v;
            }
            if (strcmp(ekey, "release-all") == 0) {
                code = 0;
                flags = 0;
            } else if (strcmp(ekey, "focus") == 0) {
                code = 0;
                flags = -2;
            } else if (strcmp(ekey, "close") == 0) {
                code = 0;
                flags = -3;
            } else if (strcmp(ekey, "maximize") == 0) {
                code = 0;
                flags = -5;
            } else if (strcmp(ekey, "unmaximize") == 0) {
                code = 0;
                flags = -6;
            } else if (strcmp(ekey, "fullscreen") == 0) {
                code = 0;
                flags = -7;
            } else if (strcmp(ekey, "unfullscreen") == 0) {
                code = 0;
                flags = -8;
            } else if (!strncmp(ekey, "resize:", 7)) {
                /* resize:WxH kind 11 resize-request */
                if (sscanf(ekey + 7, "%dx%d%n", &key_w,
                           &key_h, &consumed) != 2 ||
                    consumed != (int)strlen(ekey) - 7) {
                    fprintf(stderr, "RT_FRAME_KEY %s bad "
                                    "(want resize:WxH); "
                                    "refusing\n", ekey);
                    return 1;
                }
                code = 0;
                flags = -4;
            } else if (!strncmp(ekey, "char:", 5)) {
                /* char:<codepoint> kind 8 char-text */
                if (sscanf(ekey + 5, "%d%n", &code,
                           &consumed) != 1 ||
                    consumed != (int)strlen(ekey) - 5) {
                    fprintf(stderr, "RT_FRAME_KEY %s bad "
                                    "(want char:codepoint); "
                                    "refusing\n", ekey);
                    return 1;
                }
                flags = -1;
            } else if (sscanf(ekey, "%d,%d%n", &code,
                              &flags, &consumed) != 2 ||
                       consumed != (int)strlen(ekey)) {
                fprintf(stderr, "RT_FRAME_KEY %s bad "
                                "(want code,flags or "
                                "release-all, focus, close, "
                                "maximize, unmaximize, "
                                "fullscreen, unfullscreen, "
                                "resize:WxH or "
                                "char:codepoint); "
                                "refusing\n", ekey);
                return 1;
            }
            key_mode = 1;
            record_frame_key(key_w, key_h, code, flags,
                             ekfile);
        }
        const char *ewheel = getenv("RT_FRAME_WHEEL");
        if (ewheel) {
            const char *ewfile =
                getenv("RT_FRAME_WHEEL_FILE");
            if (!ewfile || !*ewfile) {
                fprintf(stderr, "RT_FRAME_WHEEL set but "
                                "RT_FRAME_WHEEL_FILE unset; "
                                "refusing\n");
                return 1;
            }
            int cx = 0, cy = 0, delta = 0, consumed = 0;
            const char *ewseq = getenv("RT_FRAME_WHEEL_SEQ");
            if (ewseq) {
                char *end = NULL;
                long v = strtol(ewseq, &end, 10);
                if (!end || *end || v < 1 || v > 999999999) {
                    fprintf(stderr, "RT_FRAME_WHEEL_SEQ %s "
                                    "bad; refusing\n", ewseq);
                    return 1;
                }
                wheel_seq = (unsigned long long)v;
            }
            int horiz = 0;
            if (sscanf(ewheel, "%d,%d,%d%n", &cx, &cy,
                       &delta, &consumed) != 3 ||
                cx < 0 || cx >= W || cy < 0 || cy >= H ||
                !(consumed == (int)strlen(ewheel) ||
                  (strcmp(ewheel + consumed, ",h") == 0 &&
                   (horiz = 1)))) {
                fprintf(stderr, "RT_FRAME_WHEEL %s bad "
                                "(want x,y,delta[,h] in "
                                "%dx%d); refusing\n",
                        ewheel, W, H);
                return 1;
            }
            wheel_mode = 1;
            record_frame_wheel(cx, cy, delta,
                               horiz ? 8 : 0, ewfile);
        }
    } else if (getenv("RT_FRAME_RELOAD_TICKS") ||
               getenv("RT_FRAME_POINTER") ||
               getenv("RT_FRAME_KEY") ||
               getenv("RT_FRAME_WHEEL")) {
        fprintf(stderr, "RT_FRAME_RELOAD_TICKS/RT_FRAME_POINTER"
                        "/RT_FRAME_KEY/RT_FRAME_WHEEL without "
                        "RT_FRAME_PIXELS=1; refusing\n");
        return 1;
    }

    pthread_t th;
    if (pthread_create(&th, NULL, writer, NULL) != 0) {
        perror("pthread_create");
        return 1;
    }

    static unsigned front[W * H], expect[W * H];
    long presented = 0, torn = 0, retries = 0, coalesced = 0;
    long menu_px = -1, menu_diff_px = -1, restored_diff_px = -1;
    long submenu_px = -1, submenu_diff_px = -1, entry_text_px = -1;
    long icon_px = -1, icon_diff_px = -1, icon_text_px = -1;
    long pinned_px = -1, pinned_diff_px = -1, pinned_text_px = -1;
    long sp_px = -1, sp_diff_px = -1, sp_text_px = -1;
    long sp_restored_diff_px = -1;
    long rec_px = -1, rec_diff_px = -1, rec_text_px = -1;
    long doc_px = -1, doc_diff_px = -1, doc_text_px = -1;
    long pic_px = -1, pic_diff_px = -1, pic_text_px = -1;
    long mus_px = -1, mus_diff_px = -1, mus_text_px = -1;
    long vid_px = -1, vid_diff_px = -1, vid_text_px = -1;
    long dwn_px = -1, dwn_diff_px = -1, dwn_text_px = -1;
    long cfg_px = -1, cfg_diff_px = -1, cfg_text_px = -1;
    long srch_px = -1, srch_diff_px = -1, srch_text_px = -1;
    long hlp_px = -1, hlp_diff_px = -1, hlp_text_px = -1;
    long run_px = -1, run_diff_px = -1, run_text_px = -1;
    long loff_px = -1, loff_diff_px = -1, loff_text_px = -1;
    long shut_px = -1, shut_diff_px = -1, shut_text_px = -1;
    long rec_restored_diff_px = -1;
    long clock_px = -1, clock_diff_px = -1, clock_text_px = -1;
    long shell_px = -1, shell_diff_px = -1, shell_text_px = -1;
    long frame_px = -1, frame_diff_px = -1, frame_exact_px = -1;
    long frame_text_px = -1;
    long shell_restored_diff_px = -1;
    unsigned last_gen = 0;
    int64_t deadline = now_ns() + period;
    int64_t max_late = 0;

    while (!atomic_load(&writer_done) || last_gen < NFRAMES) {
        /* pace: sleep to the absolute refresh deadline, no drift */
        int64_t now = now_ns();
        if (deadline > now) {
            struct timespec ts = {(deadline - now) / 1000000000ll,
                                  (deadline - now) % 1000000000ll};
            nanosleep(&ts, NULL);
        }
        int64_t late = now_ns() - deadline;
        if (late > max_late)
            max_late = late;
        deadline += period;
        if (deadline < now_ns()) /* fell a whole refresh behind: resync */
            deadline = now_ns() + period;

        unsigned gen = 0;
        if (!copy_whole(front, &gen, &retries) || gen == 0)
            continue;
        if (gen == last_gen)
            continue; /* nothing new this refresh */
        if (last_gen && gen > last_gen + 1)
            coalesced += gen - last_gen - 1; /* mailbox skipped these */
        last_gen = gen;
        presented++;

        /* tear check: presented pixels must be exactly one published seq */
        compose(expect, gen, gen_menu[gen], gen_submenu[gen],
                gen_doc[gen], gen_pic[gen], gen_mus[gen],
                gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
        if (checksum(front) != checksum(expect))
            torn++;
        if (gen == NFRAMES && clock_px < 0) {
            /* tray clock panel/label distinct from the same
             * final seq with the clock suppressed; text
             * counted in the label rows only, exact */
            static unsigned noclock[W * H];
            compose(noclock, gen, gen_menu[gen],
                    gen_submenu[gen], gen_doc[gen], gen_pic[gen],
                    gen_mus[gen], gen_vid[gen], gen_dwn[gen],
                    gen_cfg[gen], gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, NULL, gen_shell_focus[gen]);
            clock_px = clock_diff_px = clock_text_px = 0;
            for (int j = H - 40; j < H; j++)
                for (int i = TRAY_X; i < W; i++) {
                    if (front[j * W + i] != noclock[j * W + i]) {
                        clock_diff_px++;
                        if (front[j * W + i])
                            clock_px++;
                        if (j >= ((shell_mode &&
                                   shell_tray_rendered() > 0)
                                      ? H - 16 : H - 25) &&
                            j < ((shell_mode &&
                                  shell_tray_rendered() > 0)
                                     ? H - 6 : H - 15) &&
                            front[j * W + i] == 0xd8e6c0)
                            clock_text_px++;
                    }
                }
        }
        if (frame_mode && gen == NFRAMES && frame_px < 0) {
            /* svc87 pixels distinct from the same final
             * seq suppressed; painted region pixel-read
             * exact against the pulled bytes (shell
             * identity strip overlap excluded exact). */
            static unsigned noframe[W * H];
            compose(noframe, gen, gen_menu[gen],
                    gen_submenu[gen], gen_doc[gen],
                    gen_pic[gen], gen_mus[gen], gen_vid[gen],
                    gen_dwn[gen], gen_cfg[gen], gen_srch[gen],
                    gen_hlp[gen], gen_run[gen], gen_loff[gen],
                    gen_shut[gen], SUPPRESS_FRAME,
                    gen_clock[gen], gen_shell_focus[gen]);
            frame_px = frame_diff_px = frame_exact_px = 0;
            frame_text_px = 0;
            if (frame_state != 0) {
                for (int j = 8; j < 72; j++)
                    for (int i = 8; i < 248; i++) {
                        if (front[j * W + i] !=
                            noframe[j * W + i]) {
                            frame_diff_px++;
                            if (front[j * W + i])
                                frame_px++;
                            if (front[j * W + i] == 0xd8e6c0)
                                frame_text_px++;
                        }
                    }
            } else {
                for (int dy = 0; dy < frame_h; dy++)
                    for (int dx = 0; dx < frame_w; dx++) {
                        int x = frame_x + dx;
                        int y = frame_y + dy;
                        if (x < 0 || x >= W || y < 0 ||
                            y >= H - 40)
                            continue;
                        if (shell_mode &&
                            (shell_sid[0] || shell_profile[0]) &&
                            x >= PIN_X0 &&
                            x < PIN_X0 + PIN_MAX * PIN_STEP - 4 &&
                            y >= H - 56 && y < H - 42)
                            continue;
                        frame_px++;
                        if (front[y * W + x] ==
                            frame_px_color(
                                (long)dy * frame_w + dx))
                            frame_exact_px++;
                        if (front[y * W + x] !=
                            noframe[y * W + x])
                            frame_diff_px++;
                    }
            }
        }
        if (shell_mode && gen == NFRAMES && shell_px < 0) {
            /* grouped buttons + tray tiles (or REFUSED
             * panel) distinct from the same final seq with
             * shell suppressed; empty snapshot must diff
             * exactly 0; outside the button row + tray
             * panel the suppressed compose is restored
             * exact. Clock label row moves with tiles in
             * both composes, so it cancels here. */
            static unsigned noshell[W * H];
            compose(noshell, gen, gen_menu[gen],
                    gen_submenu[gen], gen_doc[gen], gen_pic[gen],
                    gen_mus[gen], gen_vid[gen], gen_dwn[gen],
                    gen_cfg[gen], gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen],
                    SUPPRESS_SHELL, gen_clock[gen], gen_shell_focus[gen]);
            shell_px = shell_diff_px = shell_text_px = 0;
            shell_restored_diff_px = 0;
            for (int j = 0; j < H; j++)
                for (int i = 0; i < W; i++) {
                    int in_shell =
                        (j >= H - 56 && i < TRAY_X) ||
                        (j >= TRAY_PANEL_Y &&
                         j < TRAY_PANEL_Y + TRAY_PANEL_H &&
                         i >= TRAY_X && i < TRAY_X + TRAY_PANEL_W);
                    if (front[j * W + i] == noshell[j * W + i])
                        continue;
                    if (!in_shell) {
                        shell_restored_diff_px++;
                        continue;
                    }
                    shell_diff_px++;
                    if (front[j * W + i])
                        shell_px++;
                    if (front[j * W + i] == 0xd8e6c0)
                        shell_text_px++;
                }
        }
        if (gen_submenu[gen] && submenu_px < 0) {
            /* submenu panel non-black, distinct from same seq
             * menu-only, entry/label text pixels in row area */
            static unsigned nosub[W * H];
            compose(nosub, gen, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    gen_clock[gen], gen_shell_focus[gen]);
            submenu_px = submenu_diff_px = entry_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i]) submenu_px++;
                    if (front[j * W + i] != nosub[j * W + i])
                        submenu_diff_px++;
                    if (j >= SUB_Y + SUB_HEADER &&
                        j < SUB_Y + SUB_HEADER + SUB_ROWS * SUB_ROW_H &&
                        front[j * W + i] == 0xd8e6c0)
                        entry_text_px++;
                }
        }
        if (desk_mode && icon_px < 0 && !gen_menu[gen] &&
            !gen_submenu[gen]) {
            /* icon tiles/labels (or REFUSED panel) distinct
             * from the same seq with icons suppressed; empty
             * discovery must diff exactly 0 */
            static unsigned noicon[W * H];
            compose(noicon, gen, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    SUPPRESS_DESK,
                    gen_clock[gen], gen_shell_focus[gen]);
            icon_px = icon_diff_px = icon_text_px = 0;
            for (int j = 0; j < H - 40; j++)
                for (int i = 0; i < W; i++) {
                    if (front[j * W + i] != noicon[j * W + i]) {
                        icon_diff_px++;
                        if (front[j * W + i])
                            icon_px++;
                        if (front[j * W + i] == 0xd8e6c0)
                            icon_text_px++;
                    }
                }
        }
        if (pin_mode && pinned_px < 0 && !gen_menu[gen] &&
            !gen_submenu[gen]) {
            /* pinned buttons (or REFUSED panel) distinct from
             * the same seq with pinned suppressed; empty
             * discovery must diff exactly 0 */
            static unsigned nopin[W * H];
            compose(nopin, gen, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    SUPPRESS_PIN,
                    gen_clock[gen], gen_shell_focus[gen]);
            pinned_px = pinned_diff_px = pinned_text_px = 0;
            for (int j = H - 40; j < H; j++)
                for (int i = 90; i < W; i++) {
                    if (front[j * W + i] != nopin[j * W + i]) {
                        pinned_diff_px++;
                        if (front[j * W + i])
                            pinned_px++;
                        if (front[j * W + i] == 0xd8e6c0)
                            pinned_text_px++;
                    }
                }
        }
        if (sp_mode && sp_px < 0 && gen_menu[gen]) {
            /* pinned panel (or REFUSED) distinct from the
             * same seq with the panel suppressed; empty
             * discovery must diff exactly 0 */
            static unsigned nosp[W * H];
            compose(nosp, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], SUPPRESS_SP,
                    gen_clock[gen], gen_shell_focus[gen]);
            sp_px = sp_diff_px = sp_text_px = 0;
            for (int j = SP_Y; j < SP_Y + SP_H; j++)
                for (int i = SP_X0; i < SP_X0 + SP_W; i++) {
                    if (front[j * W + i] != nosp[j * W + i]) {
                        sp_diff_px++;
                        if (front[j * W + i])
                            sp_px++;
                        if (front[j * W + i] == 0xd8e6c0)
                            sp_text_px++;
                    }
                }
        }
        if (rec_mode && rec_px < 0 && gen_menu[gen]) {
            /* RECENT panel (rows / NO RECENT / REFUSED)
             * distinct from the same seq with the panel
             * suppressed; empty renders NO RECENT, so its
             * diff is nonzero too */
            static unsigned norec[W * H];
            compose(norec, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], SUPPRESS_REC,
                    gen_clock[gen], gen_shell_focus[gen]);
            rec_px = rec_diff_px = rec_text_px = 0;
            for (int j = REC_Y; j < REC_Y + REC_H; j++)
                for (int i = REC_X0; i < REC_X0 + REC_W; i++) {
                    if (front[j * W + i] != norec[j * W + i]) {
                        rec_diff_px++;
                        if (front[j * W + i])
                            rec_px++;
                        if (front[j * W + i] == 0xd8e6c0)
                            rec_text_px++;
                    }
                }
        }
        if (doc_mode && doc_px < 0 && gen_doc[gen]) {
            /* DOCUMENTS submenu (rows / NO DOCUMENTS /
             * REFUSED) distinct from the same seq with
             * the submenu suppressed; empty renders
             * NO DOCUMENTS, so its diff is nonzero too */
            static unsigned nodoc[W * H];
            compose(nodoc, gen, gen_menu[gen], gen_submenu[gen],
                    0, gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            doc_px = doc_diff_px = doc_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != nodoc[j * W + i]) {
                        doc_diff_px++;
                        if (front[j * W + i])
                            doc_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            doc_text_px++;
                    }
                }
        }
        if (pic_mode && pic_px < 0 && gen_pic[gen]) {
            /* PICTURES submenu (rows / NO PICTURES /
             * REFUSED) distinct from the same seq with
             * the submenu suppressed; empty renders
             * NO PICTURES, so its diff is nonzero too */
            static unsigned nopic[W * H];
            compose(nopic, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], 0, gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            pic_px = pic_diff_px = pic_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != nopic[j * W + i]) {
                        pic_diff_px++;
                        if (front[j * W + i])
                            pic_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            pic_text_px++;
                    }
                }
        }
        if (mus_mode && mus_px < 0 && gen_mus[gen]) {
            /* MUSIC submenu (rows / NO MUSIC /
             * REFUSED) distinct from the same seq with
             * the submenu suppressed; empty renders
             * NO MUSIC, so its diff is nonzero too */
            static unsigned nomus[W * H];
            compose(nomus, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], 0,
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            mus_px = mus_diff_px = mus_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != nomus[j * W + i]) {
                        mus_diff_px++;
                        if (front[j * W + i])
                            mus_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            mus_text_px++;
                    }
                }
        }
        if (vid_mode && vid_px < 0 && gen_vid[gen]) {
            /* VIDEOS submenu (rows / NO VIDEOS /
             * REFUSED) distinct from the same seq with
             * the submenu suppressed; empty renders
             * NO VIDEOS, so its diff is nonzero too */
            static unsigned novid[W * H];
            compose(novid, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen],
                    gen_mus[gen], 0, gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            vid_px = vid_diff_px = vid_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != novid[j * W + i]) {
                        vid_diff_px++;
                        if (front[j * W + i])
                            vid_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            vid_text_px++;
                    }
                }
        }
        if (dwn_mode && dwn_px < 0 && gen_dwn[gen]) {
            /* DOWNLOADS submenu (rows / NO DOWNLOADS /
             * REFUSED) distinct from the same seq with
             * the submenu suppressed; empty renders
             * NO DOWNLOADS, so its diff is nonzero too */
            static unsigned nodwn[W * H];
            compose(nodwn, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen],
                    gen_mus[gen], gen_vid[gen], 0, gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            dwn_px = dwn_diff_px = dwn_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != nodwn[j * W + i]) {
                        dwn_diff_px++;
                        if (front[j * W + i])
                            dwn_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            dwn_text_px++;
                    }
                }
        }
        if (cfg_mode && cfg_px < 0 && gen_cfg[gen]) {
            /* SETTINGS submenu (rows / NO SETTINGS /
             * REFUSED) distinct from the same seq with
             * the submenu suppressed; empty renders
             * NO SETTINGS, so its diff is nonzero too */
            static unsigned nocfg[W * H];
            compose(nocfg, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen],
                    gen_mus[gen], gen_vid[gen], gen_dwn[gen], 0,
                    gen_srch[gen], gen_hlp[gen],
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            cfg_px = cfg_diff_px = cfg_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != nocfg[j * W + i]) {
                        cfg_diff_px++;
                        if (front[j * W + i])
                            cfg_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            cfg_text_px++;
                    }
                }
        }
        if (srch_mode && srch_px < 0 && gen_srch[gen]) {
            /* SEARCH submenu (rows / NO RESULTS / REFUSED)
             * distinct from the same seq with the submenu
             * suppressed; empty renders NO RESULTS, so its
             * diff is nonzero too */
            static unsigned nosrch[W * H];
            compose(nosrch, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen], 0,
                    gen_hlp[gen], gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            srch_px = srch_diff_px = srch_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i]) srch_px++;
                    if (front[j * W + i] != nosrch[j * W + i])
                        srch_diff_px++;
                    if (j >= SUB_Y + SUB_HEADER &&
                        j < SUB_Y + SUB_HEADER +
                                SUB_ROWS * SUB_ROW_H &&
                        front[j * W + i] == 0xd8e6c0)
                        srch_text_px++;
                }
        }
        if (hlp_mode && hlp_px < 0 && gen_hlp[gen]) {
            /* HELP submenu (rows / NO HELP / REFUSED)
             * distinct from the same seq with the submenu
             * suppressed; empty renders NO HELP, so its
             * diff is nonzero too */
            static unsigned nohlp[W * H];
            compose(nohlp, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen],
                    gen_mus[gen], gen_vid[gen], gen_dwn[gen],
                    gen_cfg[gen], gen_srch[gen], 0,
                    gen_run[gen], gen_loff[gen], gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            hlp_px = hlp_diff_px = hlp_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i] != nohlp[j * W + i]) {
                        hlp_diff_px++;
                        if (front[j * W + i])
                            hlp_px++;
                        if (j >= SUB_Y + SUB_HEADER &&
                            j < SUB_Y + SUB_HEADER +
                                    SUB_ROWS * SUB_ROW_H &&
                            front[j * W + i] == 0xd8e6c0)
                            hlp_text_px++;
                    }
                }
        }
        if (run_mode && run_px < 0 && gen_run[gen]) {
            /* RUN panel (command / NO RUN COMMAND / REFUSED)
             * distinct from the same seq with the panel
             * suppressed; empty renders NO RUN COMMAND, so
             * its diff is nonzero too */
            static unsigned norun[W * H];
            compose(norun, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen], 0, gen_loff[gen],
                    gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            run_px = run_diff_px = run_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i]) run_px++;
                    if (front[j * W + i] != norun[j * W + i])
                        run_diff_px++;
                    if (j >= SUB_Y + SUB_HEADER &&
                        j < SUB_Y + SUB_HEADER +
                                SUB_ROWS * SUB_ROW_H &&
                        front[j * W + i] == 0xd8e6c0)
                        run_text_px++;
                }
        }
        if (loff_mode && loff_px < 0 && gen_loff[gen]) {
            /* LOG OFF panel (confirm label / REFUSED)
             * distinct from the same seq with the panel
             * suppressed */
            static unsigned noloff[W * H];
            compose(noloff, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen], gen_run[gen], 0,
                    gen_shut[gen], 0, gen_clock[gen], gen_shell_focus[gen]);
            loff_px = loff_diff_px = loff_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i]) loff_px++;
                    if (front[j * W + i] != noloff[j * W + i])
                        loff_diff_px++;
                    if (j >= SUB_Y + SUB_HEADER &&
                        j < SUB_Y + SUB_HEADER +
                                SUB_ROWS * SUB_ROW_H &&
                        front[j * W + i] == 0xd8e6c0)
                        loff_text_px++;
                }
        }
        if (shut_mode && shut_px < 0 && gen_shut[gen]) {
            /* SHUT DOWN panel (confirm label / REFUSED)
             * distinct from the same seq with the panel
             * suppressed */
            static unsigned noshut[W * H];
            compose(noshut, gen, gen_menu[gen], gen_submenu[gen],
                    gen_doc[gen], gen_pic[gen], gen_mus[gen],
                    gen_vid[gen], gen_dwn[gen], gen_cfg[gen],
                    gen_srch[gen], gen_hlp[gen], gen_run[gen],
                    gen_loff[gen], 0, 0, gen_clock[gen], gen_shell_focus[gen]);
            shut_px = shut_diff_px = shut_text_px = 0;
            for (int j = SUB_Y; j < SUB_Y + SUB_H; j++)
                for (int i = SUB_X; i < SUB_X + SUB_W; i++) {
                    if (front[j * W + i]) shut_px++;
                    if (front[j * W + i] != noshut[j * W + i])
                        shut_diff_px++;
                    if (j >= SUB_Y + SUB_HEADER &&
                        j < SUB_Y + SUB_HEADER +
                                SUB_ROWS * SUB_ROW_H &&
                        front[j * W + i] == 0xd8e6c0)
                        shut_text_px++;
                }
        }
        if (gen_menu[gen] && menu_px < 0) {
            /* menu region non-black + distinct from same seq closed */
            static unsigned closed[W * H];
            compose(closed, gen, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    gen_clock[gen], gen_shell_focus[gen]);
            menu_px = menu_diff_px = 0;
            for (int j = MENU_Y; j < MENU_Y + MENU_H; j++)
                for (int i = MENU_X; i < MENU_X + MENU_W; i++) {
                    if (front[j * W + i]) menu_px++;
                    if (front[j * W + i] != closed[j * W + i])
                        menu_diff_px++;
                }
        }
        if (!gen_menu[gen] && gen > 253 && restored_diff_px < 0) {
            static unsigned closed[W * H];
            compose(closed, gen, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    gen_clock[gen], gen_shell_focus[gen]);
            restored_diff_px = 0;
            for (int j = MENU_Y; j < H; j++)
                for (int i = MENU_X;
                     i < (pin_mode ? W
                                   : MENU_X + MENU_W +
                                         ((prog_mode || doc_mode ||
                                           pic_mode || mus_mode ||
                                           vid_mode || dwn_mode ||
                                           cfg_mode || srch_mode ||
                                           hlp_mode || run_mode ||
                                           loff_mode || shut_mode)
                                              ? SUB_W : 0));
                     i++)
                    if (front[j * W + i] != closed[j * W + i])
                        restored_diff_px++;
            if (rec_mode) {
                /* RECENT panel region restored exact too */
                rec_restored_diff_px = 0;
                for (int j = REC_Y; j < REC_Y + REC_H; j++)
                    for (int i = REC_X0; i < REC_X0 + REC_W; i++)
                        if (front[j * W + i] != closed[j * W + i])
                            rec_restored_diff_px++;
            }
            if (sp_mode) {
                /* pinned panel region restored exact too */
                sp_restored_diff_px = 0;
                for (int j = SP_Y; j < SP_Y + SP_H; j++)
                    for (int i = SP_X0; i < SP_X0 + SP_W; i++)
                        if (front[j * W + i] != closed[j * W + i])
                            sp_restored_diff_px++;
            }
        }
        if (atomic_load(&writer_done) && gen >= NFRAMES)
            break;
    }
    pthread_join(th, NULL);

    FILE *f = fopen(out, "wb");
    if (!f) {
        perror(out);
        return 1;
    }
    fprintf(f, "P6\n%d %d\n255\n", W, H);
    long nz = 0;
    unsigned hist[256] = {0};
    for (int i = 0; i < W * H; i++) {
        unsigned c = front[i];
        fputc(c >> 16, f);
        fputc(c >> 8, f);
        fputc(c, f);
        if (c)
            nz++;
        hist[(c >> 16) & 255]++;
    }
    fclose(f);
    int distinct = 0;
    for (int i = 0; i < 256; i++)
        if (hist[i])
            distinct++;
    printf("presenter hz=%.0f published=%d presented=%ld coalesced=%ld "
           "seqlock_retries=%ld torn=%ld max_late_ms=%.2f\n",
           hz, NFRAMES, presented, coalesced, retries, torn,
           max_late / 1e6);
    /* taskbar sample in the gap between the last pinned
     * button (ends x=540) and the tray clock (x>=544) */
    printf("frame %dx%d nonzero=%ld distinct_red=%d taskbar_px=%06x "
           "start_px=%06x title_px=%06x out=%s\n",
           W, H, nz, distinct, front[(H - 20) * W + 542],
           front[(H - 20) * W + 45], front[50 * W + 200], out);
    printf("startmenu opens=%d closes=%d intent=%s intent_count=%d "
           "oob_rejected=%d menu_px=%ld menu_diff_px=%ld "
           "restored_diff_px=%ld\n",
           opens, closes,
           intent_item >= 0 ? item_label[intent_item] : "none",
           intent_count, oob_rejected, menu_px, menu_diff_px,
           restored_diff_px);
    if (prog_mode)
        printf("programs state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "submenu_opens=%d submenu_px=%ld submenu_diff_px=%ld "
               "entry_text_px=%ld selected='%s'\n",
               prog_state ? "refused" : "listed", prog_count,
               prog_skipped, prog_state ? prog_reason : "none",
               script_prog_index, prog_page() + 1, prog_pages(),
               prog_rendered(), prog_clipped(), submenu_opens,
               submenu_px, submenu_diff_px, entry_text_px,
               intent_prog >= 0 ? prog_entries[intent_prog] : "none");
    if (desk_mode)
        printf("desktop state=%s count=%d skipped=%d reason=%s "
               "index=%d rendered=%d clipped=%d icon_px=%ld "
               "icon_diff_px=%ld icon_text_px=%ld selected='%s'\n",
               desk_state ? "refused" : "listed", desk_count,
               desk_skipped, desk_state ? desk_reason : "none",
               script_desk_index, desk_rendered(), desk_clipped(),
               icon_px, icon_diff_px, icon_text_px,
               intent_desk >= 0 ? desk_entries[intent_desk] : "none");
    if (pin_mode)
        printf("pinned state=%s count=%d skipped=%d reason=%s "
               "index=%d rendered=%d overflow=%d clipped=%d "
               "blocked=%d pinned_px=%ld pinned_diff_px=%ld "
               "pinned_text_px=%ld selected='%s'\n",
               pin_state ? "refused" : "listed", pin_count,
               pin_skipped, pin_state ? pin_reason : "none",
               script_pin_index, pin_rendered(), pin_overflow(),
               pin_clipped(), pin_blocked, pinned_px,
               pinned_diff_px, pinned_text_px,
               intent_pin >= 0 ? pin_entries[intent_pin] : "none");
    if (shell_mode)
        printf("shelltaskbar state=%s groups=%d wins=%d tray=%d "
               "rendered=%d overflow=%d tray_rendered=%d "
               "tray_overflow=%d clipped=%d blocked=%d reason=%s "
               "index=%d tray_index=%d shell_px=%ld "
               "shell_diff_px=%ld shell_text_px=%ld "
               "shell_restored_diff_px=%ld selected_group='%s' "
               "selected_id='%s' tray_selected='%s' "
               "pressed_group='%s' guest_start=%d "
               "identity='%s' session=%d profile='%s' "
               "pending=%d pending_ids='%s' binding=%s "
               "established=false\n",
               shell_state ? "refused" : "listed",
               shell_group_count, shell_win_count,
               shell_tray_count, shell_rendered(),
               shell_overflow(), shell_tray_rendered(),
               shell_tray_overflow(), shell_clipped(),
               shell_blocked,
               shell_state ? shell_reason : "none",
               script_shell_index, script_shell_tray_index,
               shell_px, shell_diff_px, shell_text_px,
               shell_restored_diff_px,
               intent_shell >= 0
                   ? shell_groups[intent_shell].group : "none",
               intent_shell >= 0
                   ? shell_click_id(intent_shell) : "none",
               intent_shell_tray >= 0
                   ? shell_tray[intent_shell_tray].id : "none",
               shell_pressed_group(), shell_guest_start,
               shell_sid[0] ? shell_sid : "none",
               shell_session,
               shell_profile[0] ? shell_profile : "none",
               shell_pending_count, shell_pending_ids,
               shell_binding);
    if (frame_mode)
        printf("framepixels state=%s hwnd=%llu rail=%llu "
               "seq=%llu geometry=%d,%d %dx%d format=%d "
               "nonzero=%ld checksum=%08x pixel_bytes=%ld "
               "cursor=%s binding=bound source=%s "
               "painted_px=%ld "
               "exact_px=%ld diff_px=%ld text_px=%ld "
               "reason=%s established=false "
               "reload_checked=%d reload_changed=%d "
               "reload_refused=%d\n",
               frame_state ? "refused" : "painted",
               frame_hwnd, frame_rail, frame_seq,
               frame_x, frame_y, frame_w, frame_h,
               frame_format, frame_nonzero, frame_checksum,
               frame_pixel_bytes, frame_cursor,
               frame_source[0] ? frame_source : "none",
               frame_px, frame_exact_px, frame_diff_px,
               frame_text_px,
               frame_state ? frame_reason : "none",
               frame_reload_checked, frame_reload_changed,
               frame_reload_refused);
    if (pointer_mode)
        printf("framepointer state=%s hwnd=%llu seq=%llu "
               "kind=%d x=%d y=%d code=%d flags=%d reason=%s "
               "scripted=1 established=false\n",
               pointer_state ? "refused" : "recorded",
               frame_hwnd, pointer_seq, pointer_kind,
               pointer_x, pointer_y, pointer_code,
               pointer_kind == 2 ? 1 : 0, pointer_reason);
    if (key_mode)
        printf("framekey state=%s hwnd=%llu seq=%llu "
               "kind=%d x=%d y=%d code=%d flags=%d "
               "reason=%s scripted=1 "
               "established=false\n",
               key_state ? "refused" : "recorded",
               frame_hwnd, key_seq, key_kind, key_x,
               key_y, key_code, key_flags, key_reason);
    if (wheel_mode)
        printf("framewheel state=%s hwnd=%llu seq=%llu "
               "kind=3 x=%d y=%d code=%d flags=%d reason=%s "
               "scripted=1 established=false\n",
               wheel_state ? "refused" : "recorded",
               frame_hwnd, wheel_seq, wheel_x, wheel_y,
               wheel_delta, wheel_flags, wheel_reason);
    if (sp_mode)
        printf("startpinned state=%s count=%d skipped=%d reason=%s "
               "index=%d rendered=%d overflow=%d clipped=%d "
               "sp_px=%ld sp_diff_px=%ld sp_text_px=%ld "
               "sp_restored_diff_px=%ld selected='%s'\n",
               sp_state ? "refused" : "listed", sp_count,
               sp_skipped, sp_state ? sp_reason : "none",
               script_sp_index, sp_rendered(), sp_overflow(),
               sp_clipped(), sp_px, sp_diff_px, sp_text_px,
               sp_restored_diff_px,
               intent_sp >= 0 ? sp_entries[intent_sp] : "none");
    if (rec_mode)
        printf("recent state=%s count=%d skipped=%d reason=%s "
               "index=%d rendered=%d overflow=%d clipped=%d "
               "rec_px=%ld rec_diff_px=%ld rec_text_px=%ld "
               "rec_restored_diff_px=%ld selected='%s'\n",
               rec_state ? "refused" : "listed", rec_count,
               rec_skipped, rec_state ? rec_reason : "none",
               script_rec_index, rec_rendered(), rec_overflow(),
               rec_clipped(), rec_px, rec_diff_px, rec_text_px,
               rec_restored_diff_px,
               intent_rec >= 0 ? rec_entries[intent_rec] : "none");
    if (doc_mode)
        printf("documents state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "doc_opens=%d doc_px=%ld doc_diff_px=%ld "
               "doc_text_px=%ld selected='%s'\n",
               doc_state ? "refused" : "listed", doc_count,
               doc_skipped, doc_state ? doc_reason : "none",
               script_doc_index, doc_page() + 1, doc_pages(),
               doc_rendered(), doc_clipped(), doc_opens,
               doc_px, doc_diff_px, doc_text_px,
               intent_doc >= 0 ? doc_entries[intent_doc] : "none");
    if (pic_mode)
        printf("pictures state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "pic_opens=%d pic_px=%ld pic_diff_px=%ld "
               "pic_text_px=%ld selected='%s'\n",
               pic_state ? "refused" : "listed", pic_count,
               pic_skipped, pic_state ? pic_reason : "none",
               script_pic_index, pic_page() + 1, pic_pages(),
               pic_rendered(), pic_clipped(), pic_opens,
               pic_px, pic_diff_px, pic_text_px,
               intent_pic >= 0 ? pic_entries[intent_pic] : "none");
    if (mus_mode)
        printf("music state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "mus_opens=%d mus_px=%ld mus_diff_px=%ld "
               "mus_text_px=%ld selected='%s'\n",
               mus_state ? "refused" : "listed", mus_count,
               mus_skipped, mus_state ? mus_reason : "none",
               script_mus_index, mus_page() + 1, mus_pages(),
               mus_rendered(), mus_clipped(), mus_opens,
               mus_px, mus_diff_px, mus_text_px,
               intent_mus >= 0 ? mus_entries[intent_mus] : "none");
    if (vid_mode)
        printf("videos state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "vid_opens=%d vid_px=%ld vid_diff_px=%ld "
               "vid_text_px=%ld selected='%s'\n",
               vid_state ? "refused" : "listed", vid_count,
               vid_skipped, vid_state ? vid_reason : "none",
               script_vid_index, vid_page() + 1, vid_pages(),
               vid_rendered(), vid_clipped(), vid_opens,
               vid_px, vid_diff_px, vid_text_px,
               intent_vid >= 0 ? vid_entries[intent_vid] : "none");
    if (dwn_mode)
        printf("downloads state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "dwn_opens=%d dwn_px=%ld dwn_diff_px=%ld "
               "dwn_text_px=%ld selected='%s'\n",
               dwn_state ? "refused" : "listed", dwn_count,
               dwn_skipped, dwn_state ? dwn_reason : "none",
               script_dwn_index, dwn_page() + 1, dwn_pages(),
               dwn_rendered(), dwn_clipped(), dwn_opens,
               dwn_px, dwn_diff_px, dwn_text_px,
               intent_dwn >= 0 ? dwn_entries[intent_dwn] : "none");
    if (cfg_mode)
        printf("settings state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "cfg_opens=%d cfg_px=%ld cfg_diff_px=%ld "
               "cfg_text_px=%ld selected='%s'\n",
               cfg_state ? "refused" : "listed", cfg_count,
               cfg_skipped, cfg_state ? cfg_reason : "none",
               script_cfg_index, cfg_page() + 1, cfg_pages(),
               cfg_rendered(), cfg_clipped(), cfg_opens,
               cfg_px, cfg_diff_px, cfg_text_px,
               intent_cfg >= 0 ? cfg_entries[intent_cfg] : "none");
    if (srch_mode)
        printf("search state=%s count=%d skipped=%d reason=%s "
               "query='%s' index=%d page=%d pages=%d rendered=%d "
               "clipped=%d srch_opens=%d srch_px=%ld "
               "srch_diff_px=%ld srch_text_px=%ld "
               "selected='%s' selected_source='%s'\n",
               srch_state ? "refused" : "listed", srch_count,
               srch_skipped, srch_state ? srch_reason : "none",
               srch_query, script_srch_index, srch_page() + 1,
               srch_pages(), srch_rendered(), srch_clipped(),
               srch_opens, srch_px, srch_diff_px, srch_text_px,
               intent_srch >= 0 ? srch_entries[intent_srch] : "none",
               intent_srch >= 0 ? srch_sources[intent_srch]
                                : "none");
    if (hlp_mode)
        printf("help state=%s count=%d skipped=%d reason=%s "
               "index=%d page=%d pages=%d rendered=%d clipped=%d "
               "hlp_opens=%d hlp_px=%ld hlp_diff_px=%ld "
               "hlp_text_px=%ld selected='%s'\n",
               hlp_state ? "refused" : "listed", hlp_count,
               hlp_skipped, hlp_state ? hlp_reason : "none",
               script_hlp_index, hlp_page() + 1, hlp_pages(),
               hlp_rendered(), hlp_clipped(), hlp_opens,
               hlp_px, hlp_diff_px, hlp_text_px,
               intent_hlp >= 0 ? hlp_entries[intent_hlp] : "none");
    if (run_mode)
        printf("run state=%s count=%d reason=%s "
               "command='%s' clipped=%d run_opens=%d run_px=%ld "
               "run_diff_px=%ld run_text_px=%ld selected='%s'\n",
               run_state ? "refused" : "listed", run_count,
               run_state ? run_reason : "none",
               run_command, run_clipped(), run_opens,
               run_px, run_diff_px, run_text_px,
               intent_run >= 0 ? run_command : "none");
    if (loff_mode)
        printf("logoff state=%s count=%d reason=%s "
               "label='%s' clipped=%d loff_opens=%d loff_px=%ld "
               "loff_diff_px=%ld loff_text_px=%ld selected='%s'\n",
               loff_state ? "refused" : "listed", loff_count,
               loff_state ? loff_reason : "none",
               loff_label, loff_clipped(), loff_opens,
               loff_px, loff_diff_px, loff_text_px,
               intent_loff >= 0 ? loff_label : "none");
    if (shut_mode)
        printf("shutdown state=%s count=%d reason=%s "
               "label='%s' clipped=%d shut_opens=%d shut_px=%ld "
               "shut_diff_px=%ld shut_text_px=%ld selected='%s'\n",
               shut_state ? "refused" : "listed", shut_count,
               shut_state ? shut_reason : "none",
               shut_label, shut_clipped(), shut_opens,
               shut_px, shut_diff_px, shut_text_px,
               intent_shut >= 0 ? shut_label : "none");
    printf("trayclock state=%s source=%s label='%s' hour24=%d "
           "minute=%d tray_clicks=%d clock_px=%ld "
           "clock_diff_px=%ld clock_text_px=%ld\n",
           atomic_load(&clock_failed) ? "refused" : "ok",
           clock_override ? "override" : "localtime",
           gen_clock[NFRAMES], gen_clock_hour[NFRAMES],
           gen_clock_min[NFRAMES], tray_clicks, clock_px,
           clock_diff_px, clock_text_px);
    int menu_ok;
    if (prog_mode || desk_mode || pin_mode || sp_mode ||
        rec_mode || doc_mode || pic_mode || mus_mode ||
        vid_mode || dwn_mode || cfg_mode || srch_mode ||
        hlp_mode || run_mode || loff_mode || shut_mode ||
        shell_mode) {
        int want_prog = prog_mode && prog_state == 0 &&
                        prog_count > 0 &&
                        script_prog_index < prog_count;
        int want_desk = desk_mode && desk_state == 0 &&
                        desk_count > 0 &&
                        script_desk_index < desk_rendered();
        int want_pin = pin_mode && pin_state == 0 &&
                       pin_count > 0 &&
                       script_pin_index < pin_rendered();
        int want_sp = sp_mode && sp_state == 0 &&
                      sp_count > 0 &&
                      script_sp_index < sp_rendered();
        int want_rec = rec_mode && rec_state == 0 &&
                       rec_count > 0 &&
                       script_rec_index < rec_rendered();
        int want_doc = doc_mode && doc_state == 0 &&
                       doc_count > 0 &&
                       script_doc_index < doc_count;
        int want_pic = pic_mode && pic_state == 0 &&
                       pic_count > 0 &&
                       script_pic_index < pic_count;
        int want_mus = mus_mode && mus_state == 0 &&
                       mus_count > 0 &&
                       script_mus_index < mus_count;
        int want_vid = vid_mode && vid_state == 0 &&
                       vid_count > 0 &&
                       script_vid_index < vid_count;
        int want_dwn = dwn_mode && dwn_state == 0 &&
                       dwn_count > 0 &&
                       script_dwn_index < dwn_count;
        int want_cfg = cfg_mode && cfg_state == 0 &&
                       cfg_count > 0 &&
                       script_cfg_index < cfg_count;
        int want_srch = srch_mode && srch_state == 0 &&
                        srch_count > 0 &&
                        script_srch_index < srch_count;
        int want_hlp = hlp_mode && hlp_state == 0 &&
                       hlp_count > 0 &&
                       script_hlp_index < hlp_count;
        int want_run = run_mode && run_state == 0 &&
                       run_count > 0;
        int want_loff = loff_mode && loff_state == 0 &&
                        loff_count > 0;
        int want_shut = shut_mode && shut_state == 0 &&
                        shut_count > 0;
        int want_shell = shell_mode && shell_state == 0 &&
                         shell_group_count > 0 &&
                         script_shell_index < shell_rendered();
        int want_shell_tray = shell_mode && shell_state == 0 &&
                              shell_tray_count > 0 &&
                              script_shell_tray_index <
                                  shell_tray_rendered();
        /* A selection closes the menu and the next scripted
         * menu-open click reopens it: +1 open/close exactly
         * per such reopen -- a selection counts once iff
         * any later menu-open click exists in scripted
         * order Documents/Pictures/Music/Videos/Downloads/
         * Settings/Search/Help/Run/LogOff/ShutDown/Recent/
         * Start-pinned. */
        int extra_oc =
            ((want_doc && (pic_mode || mus_mode || vid_mode ||
                           dwn_mode || cfg_mode || srch_mode || hlp_mode ||
                           run_mode || loff_mode || shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_pic && (mus_mode || vid_mode || dwn_mode ||
                           cfg_mode || srch_mode || hlp_mode || run_mode ||
                           loff_mode || shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_mus && (vid_mode || dwn_mode || cfg_mode ||
                           srch_mode || hlp_mode || run_mode || loff_mode ||
                           rec_mode || sp_mode)) ? 1 : 0) +
            ((want_vid && (dwn_mode || cfg_mode || srch_mode || hlp_mode ||
                           run_mode || loff_mode || shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_dwn && (cfg_mode || srch_mode || hlp_mode || run_mode ||
                           loff_mode || shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_cfg && (srch_mode || hlp_mode || run_mode || loff_mode ||
                           rec_mode || sp_mode)) ? 1 : 0) +
            ((want_srch && (hlp_mode || run_mode || loff_mode || shut_mode || rec_mode ||
                           sp_mode)) ? 1 : 0) +
            ((want_hlp && (run_mode || loff_mode || shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_run && (loff_mode || shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_loff && (shut_mode || rec_mode || sp_mode)) ? 1 : 0) +
            ((want_shut && (rec_mode || sp_mode)) ? 1 : 0) +
            ((want_rec && sp_mode) ? 1 : 0);
        menu_ok = opens == 4 + extra_oc &&
                  closes == 4 + extra_oc && oob_rejected == 1 &&
                  menu_px > 100000 && menu_diff_px > 50000 &&
                  restored_diff_px == 0 && !atomic_load(&menu_open) &&
                  !atomic_load(&submenu_open) &&
                  !atomic_load(&doc_open) &&
                  !atomic_load(&pic_open) &&
                  !atomic_load(&mus_open) &&
                  !atomic_load(&vid_open) &&
                  !atomic_load(&dwn_open) &&
                  !atomic_load(&cfg_open) &&
                  !atomic_load(&srch_open) &&
                  !atomic_load(&hlp_open) &&
                  !atomic_load(&run_open) &&
                  !atomic_load(&loff_open) &&
                  !atomic_load(&shut_open) && intent_item == -1 &&
                  intent_count == (want_prog ? 1 : 0) +
                                      (want_desk ? 1 : 0) +
                                      (want_pin ? 1 : 0) +
                                      (want_sp ? 1 : 0) +
                                      (want_rec ? 1 : 0) +
                                      (want_doc ? 1 : 0) +
                                      (want_pic ? 1 : 0) +
                                      (want_mus ? 1 : 0) +
                                      (want_vid ? 1 : 0) +
                                      (want_dwn ? 1 : 0) +
                                      (want_cfg ? 1 : 0) +
                                      (want_srch ? 1 : 0) +
                                      (want_hlp ? 1 : 0) +
                                      (want_run ? 1 : 0) +
                                      (want_loff ? 1 : 0) +
                                      (want_shut ? 1 : 0) +
                                      (want_shell ? 1 : 0) +
                                      (want_shell_tray ? 1 : 0) +
                                      (intent_shell_start ? 1 : 0) &&
                  intent_prog == (want_prog ? script_prog_index : -1) &&
                  intent_desk == (want_desk ? script_desk_index : -1) &&
                  intent_pin == (want_pin ? script_pin_index : -1) &&
                  intent_sp == (want_sp ? script_sp_index : -1) &&
                  intent_rec == (want_rec ? script_rec_index : -1) &&
                  intent_doc == (want_doc ? script_doc_index : -1) &&
                  intent_pic == (want_pic ? script_pic_index : -1) &&
                  intent_mus == (want_mus ? script_mus_index : -1) &&
                  intent_vid == (want_vid ? script_vid_index : -1) &&
                  intent_dwn == (want_dwn ? script_dwn_index : -1) &&
                  intent_cfg == (want_cfg ? script_cfg_index : -1) &&
                  intent_srch == (want_srch ? script_srch_index : -1) &&
                  intent_hlp == (want_hlp ? script_hlp_index : -1) &&
                  intent_run == (want_run ? 0 : -1) &&
                  intent_loff == (want_loff ? 0 : -1) &&
                  intent_shut == (want_shut ? 0 : -1) &&
                  intent_shell ==
                      (want_shell ? script_shell_index : -1) &&
                  intent_shell_tray ==
                      (want_shell_tray ? script_shell_tray_index
                                       : -1) &&
                  shell_blocked ==
                      (shell_mode && shell_rendered() > 0 ? 1 : 0) &&
                  pin_blocked ==
                      (pin_mode && pin_rendered() > 0 ? 1 : 0);
        if (prog_mode)
            menu_ok = menu_ok && submenu_opens == 1 &&
                      submenu_px > 50000 && submenu_diff_px > 50000 &&
                      entry_text_px > 0;
        if (desk_mode) {
            if (desk_state != 0)
                menu_ok = menu_ok && icon_diff_px > 0 &&
                          icon_text_px > 0;
            else if (desk_count == 0)
                menu_ok = menu_ok && icon_diff_px == 0 &&
                          icon_text_px == 0;
            else
                menu_ok = menu_ok && icon_px > 0 &&
                          icon_diff_px > 0 && icon_text_px > 0;
        }
        if (sp_mode) {
            menu_ok = menu_ok && sp_restored_diff_px == 0;
            if (sp_state != 0)
                menu_ok = menu_ok && sp_diff_px > 0 &&
                          sp_text_px > 0;
            else if (sp_count == 0)
                menu_ok = menu_ok && sp_diff_px == 0 &&
                          sp_text_px == 0;
            else
                menu_ok = menu_ok && sp_px > 0 &&
                          sp_diff_px > 0 && sp_text_px > 0;
        }
        if (doc_mode) {
            /* empty renders NO DOCUMENTS: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && doc_opens == 1 &&
                      doc_px > 50000 && doc_diff_px > 50000 &&
                      doc_text_px > 0;
        }
        if (pic_mode) {
            /* empty renders NO PICTURES: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && pic_opens == 1 &&
                      pic_px > 50000 && pic_diff_px > 50000 &&
                      pic_text_px > 0;
        }
        if (mus_mode) {
            /* empty renders NO MUSIC: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && mus_opens == 1 &&
                      mus_px > 50000 && mus_diff_px > 50000 &&
                      mus_text_px > 0;
        }
        if (vid_mode) {
            /* empty renders NO VIDEOS: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && vid_opens == 1 &&
                      vid_px > 50000 && vid_diff_px > 50000 &&
                      vid_text_px > 0;
        }
        if (dwn_mode) {
            /* empty renders NO DOWNLOADS: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && dwn_opens == 1 &&
                      dwn_px > 50000 && dwn_diff_px > 50000 &&
                      dwn_text_px > 0;
        }
        if (cfg_mode) {
            /* empty renders NO SETTINGS: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && cfg_opens == 1 &&
                      cfg_px > 50000 && cfg_diff_px > 50000 &&
                      cfg_text_px > 0;
        }
        if (srch_mode) {
            /* empty renders NO RESULTS: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && srch_opens == 1 &&
                      srch_px > 50000 && srch_diff_px > 50000 &&
                      srch_text_px > 0;
        }
        if (hlp_mode) {
            /* empty renders NO HELP: diff/text
             * nonzero, submenu opened exactly once */
            menu_ok = menu_ok && hlp_opens == 1 &&
                      hlp_px > 50000 && hlp_diff_px > 50000 &&
                      hlp_text_px > 0;
        }
        if (run_mode) {
            /* empty renders NO RUN COMMAND: diff/text
             * nonzero, panel opened exactly once */
            menu_ok = menu_ok && run_opens == 1 &&
                      run_px > 50000 && run_diff_px > 50000 &&
                      run_text_px > 0;
        }
        if (loff_mode) {
            /* refused renders REFUSED: diff/text nonzero,
             * panel opened exactly once */
            menu_ok = menu_ok && loff_opens == 1 &&
                      loff_px > 50000 && loff_diff_px > 50000 &&
                      loff_text_px > 0;
        }
        if (shut_mode) {
            /* refused renders REFUSED: diff/text nonzero,
             * panel opened exactly once */
            menu_ok = menu_ok && shut_opens == 1 &&
                      shut_px > 50000 && shut_diff_px > 50000 &&
                      shut_text_px > 0;
        }
        if (rec_mode) {
            /* empty renders NO RECENT: diff/text nonzero,
             * unlike the Start-pinned empty no-panel */
            menu_ok = menu_ok && rec_restored_diff_px == 0 &&
                      rec_px > 0 && rec_diff_px > 0 &&
                      rec_text_px > 0;
        }
        if (pin_mode) {
            if (pin_state != 0)
                menu_ok = menu_ok && pinned_diff_px > 0 &&
                          pinned_text_px > 0;
            else if (pin_count == 0)
                menu_ok = menu_ok && pinned_diff_px == 0 &&
                          pinned_text_px == 0;
            else
                menu_ok = menu_ok && pinned_px > 0 &&
                          pinned_diff_px > 0 &&
                          pinned_text_px > 0;
        }
        if (shell_mode) {
            menu_ok = menu_ok && shell_restored_diff_px == 0;
            if (shell_state != 0) {
                /* REFUSED panel needs row width; pinned
                 * buttons owning the whole row leave the
                 * status line as the exact record. */
                if (shell_slot_offset() < PIN_MAX)
                    menu_ok = menu_ok && shell_diff_px > 0 &&
                              shell_text_px > 0;
            } else if (shell_group_count == 0 &&
                       shell_tray_count == 0)
                menu_ok = menu_ok && shell_diff_px == 0 &&
                          shell_text_px == 0;
            else if (shell_rendered() > 0 ||
                     shell_tray_rendered() > 0)
                menu_ok = menu_ok && shell_px > 0 &&
                          shell_diff_px > 0 &&
                          shell_text_px > 0;
        }
    } else {
        menu_ok = opens == 4 && closes == 4 &&
                  intent_item == script_item &&
                  intent_count == 1 && oob_rejected == 1 &&
                  menu_px > 100000 && menu_diff_px > 50000 &&
                  restored_diff_px == 0 && !atomic_load(&menu_open);
    }
    printf("%s\n", menu_ok ? "PASS start-menu scripted input"
                            : "FAIL start-menu");
    /* Intent -> launch seam: recorded label to the own-code helper
     * (menu-launch.sh), which owns plan validation + seat spawn.
     * Label comes from the constant table, no quoting hazard.
     * Unset helper = intent-only, exactly the previous behavior. */
    int launch_ok = 1;
    /* fork/exec argv launch of one discovered entry: the name
     * is one exact argument, never shell-quoted or evaluated. */
    if (prog_mode && intent_prog < 0) {
        /* Empty/refused/out-of-range: rendered honest state,
         * helper launch never called, nothing spawned. */
        printf("menu-launch launch_skipped reason=%s spawned=0\n",
               prog_state ? "programs-refused"
                          : (prog_count == 0 ? "programs-empty"
                                             : "index-out-of-range"));
    } else if (prog_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--program",
                      prog_entries[intent_prog], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "program='%s'\n",
                   helper_rc, expect, prog_entries[intent_prog]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (desk_mode && intent_desk < 0) {
        printf("menu-launch desktop_launch_skipped reason=%s "
               "spawned=0\n",
               desk_state ? "desktop-refused"
                          : (desk_count == 0 ? "desktop-empty"
                                             : "index-out-of-range"));
    } else if (desk_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--desktop-item",
                      desk_entries[intent_desk], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "desktop='%s'\n",
                   helper_rc, expect, desk_entries[intent_desk]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (pin_mode && intent_pin < 0) {
        printf("menu-launch pinned_launch_skipped reason=%s "
               "spawned=0\n",
               pin_state ? "pinned-refused"
                         : (pin_count == 0 ? "pinned-empty"
                                           : "index-out-of-range"));
    } else if (pin_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--pinned-item",
                      pin_entries[intent_pin], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "pinned='%s'\n",
                   helper_rc, expect, pin_entries[intent_pin]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (sp_mode && intent_sp < 0) {
        printf("menu-launch start_pinned_launch_skipped reason=%s "
               "spawned=0\n",
               sp_state ? "start-pinned-refused"
                        : (sp_count == 0 ? "start-pinned-empty"
                                         : "index-out-of-range"));
    } else if (sp_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--start-pinned-item",
                      sp_entries[intent_sp], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "start-pinned='%s'\n",
                   helper_rc, expect, sp_entries[intent_sp]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (rec_mode && intent_rec < 0) {
        printf("menu-launch recent_launch_skipped reason=%s "
               "spawned=0\n",
               rec_state ? "recent-refused"
                         : (rec_count == 0 ? "recent-empty"
                                           : "index-out-of-range"));
    } else if (rec_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--recent-item",
                      rec_entries[intent_rec], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "recent='%s'\n",
                   helper_rc, expect, rec_entries[intent_rec]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (doc_mode && intent_doc < 0) {
        printf("menu-launch documents_launch_skipped reason=%s "
               "spawned=0\n",
               doc_state ? "documents-refused"
                         : (doc_count == 0 ? "documents-empty"
                                           : "index-out-of-range"));
    } else if (doc_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--documents-item",
                      doc_entries[intent_doc], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "documents='%s'\n",
                   helper_rc, expect, doc_entries[intent_doc]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (pic_mode && intent_pic < 0) {
        printf("menu-launch pictures_launch_skipped reason=%s "
               "spawned=0\n",
               pic_state ? "pictures-refused"
                         : (pic_count == 0 ? "pictures-empty"
                                           : "index-out-of-range"));
    } else if (pic_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--pictures-item",
                      pic_entries[intent_pic], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "pictures='%s'\n",
                   helper_rc, expect, pic_entries[intent_pic]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (mus_mode && intent_mus < 0) {
        printf("menu-launch music_launch_skipped reason=%s "
               "spawned=0\n",
               mus_state ? "music-refused"
                         : (mus_count == 0 ? "music-empty"
                                           : "index-out-of-range"));
    } else if (mus_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--music-item",
                      mus_entries[intent_mus], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "music='%s'\n",
                   helper_rc, expect, mus_entries[intent_mus]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (vid_mode && intent_vid < 0) {
        printf("menu-launch videos_launch_skipped reason=%s "
               "spawned=0\n",
               vid_state ? "videos-refused"
                         : (vid_count == 0 ? "videos-empty"
                                           : "index-out-of-range"));
    } else if (vid_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--videos-item",
                      vid_entries[intent_vid], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "videos='%s'\n",
                   helper_rc, expect, vid_entries[intent_vid]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (dwn_mode && intent_dwn < 0) {
        printf("menu-launch downloads_launch_skipped reason=%s "
               "spawned=0\n",
               dwn_state ? "downloads-refused"
                         : (dwn_count == 0 ? "downloads-empty"
                                           : "index-out-of-range"));
    } else if (dwn_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--downloads-item",
                      dwn_entries[intent_dwn], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "downloads='%s'\n",
                   helper_rc, expect, dwn_entries[intent_dwn]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (cfg_mode && intent_cfg < 0) {
        printf("menu-launch settings_launch_skipped reason=%s "
               "spawned=0\n",
               cfg_state ? "settings-refused"
                         : (cfg_count == 0 ? "settings-empty"
                                           : "index-out-of-range"));
    } else if (cfg_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--settings-item",
                      cfg_entries[intent_cfg], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "settings='%s'\n",
                   helper_rc, expect, cfg_entries[intent_cfg]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (srch_mode && intent_srch < 0) {
        printf("menu-launch search_launch_skipped reason=%s "
               "spawned=0\n",
               srch_state ? "search-refused"
                          : (srch_count == 0 ? "search-empty"
                                             : "index-out-of-range"));
    } else if (srch_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--search-item",
                      srch_query, srch_sources[intent_srch],
                      srch_entries[intent_srch], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "search='%s' source='%s'\n",
                   helper_rc, expect, srch_entries[intent_srch],
                   srch_sources[intent_srch]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (hlp_mode && intent_hlp < 0) {
        printf("menu-launch help_launch_skipped reason=%s "
               "spawned=0\n",
               hlp_state ? "help-refused"
                         : (hlp_count == 0 ? "help-empty"
                                           : "index-out-of-range"));
    } else if (hlp_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--help-item",
                      hlp_entries[intent_hlp], (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "help='%s'\n",
                   helper_rc, expect, hlp_entries[intent_hlp]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (run_mode && intent_run < 0) {
        printf("menu-launch run_launch_skipped reason=%s "
               "spawned=0\n",
               run_state ? "run-refused" : "run-empty");
    } else if (run_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--run-item",
                      run_command, (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "run='%s'\n",
                   helper_rc, expect, run_command);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (loff_mode && intent_loff < 0) {
        printf("menu-launch logoff_launch_skipped reason=%s "
               "spawned=0\n",
               loff_state ? "logoff-refused" : "logoff-empty");
    } else if (loff_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--logoff", (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "logoff='%s'\n",
                   helper_rc, expect, loff_label);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (shut_mode && intent_shut < 0) {
        printf("menu-launch shutdown_launch_skipped reason=%s "
               "spawned=0\n",
               shut_state ? "shutdown-refused" : "shutdown-empty");
    } else if (shut_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--shutdown", (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "shutdown='%s'\n",
                   helper_rc, expect, shut_label);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (shell_mode && intent_shell < 0) {
        printf("menu-launch shell_launch_skipped reason=%s "
               "spawned=0\n",
               shell_state ? "shell-refused"
                           : (shell_group_count == 0
                                  ? "shell-empty"
                                  : "index-out-of-range"));
    } else if (shell_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--shell-window-click",
                      shell_click_id(intent_shell), (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "shell_group='%s' shell_id='%s'\n",
                   helper_rc, expect,
                   shell_groups[intent_shell].group,
                   shell_click_id(intent_shell));
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (shell_mode && intent_shell_tray < 0) {
        printf("menu-launch shell_tray_launch_skipped reason=%s "
               "spawned=0\n",
               shell_state ? "shell-refused"
                           : (shell_tray_count == 0
                                  ? "shell-tray-empty"
                                  : "index-out-of-range"));
    } else if (shell_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--shell-tray-click",
                      shell_tray[intent_shell_tray].id,
                      (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "shell_tray='%s'\n",
                   helper_rc, expect,
                   shell_tray[intent_shell_tray].id);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (shell_mode && !intent_shell_start) {
        printf("menu-launch shell_start_launch_skipped "
               "reason=%s spawned=0\n",
               shell_state ? "shell-refused"
                           : "no-guest-start");
    } else if (shell_mode) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect) {
            printf("menu-launch helper set but "
                   "RT_MENU_LAUNCH_EXPECT_RC unset; refusing\n");
            launch_ok = 0;
        } else {
            pid_t pid = fork();
            int status = 0, helper_rc = -1;
            if (pid == 0) {
                execl(helper, helper, "--shell-tray-click",
                      "tray:start", (char *)NULL);
                _exit(127);
            }
            if (pid > 0 && waitpid(pid, &status, 0) > 0 &&
                WIFEXITED(status))
                helper_rc = WEXITSTATUS(status);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d "
                   "shell_start='tray:start'\n",
                   helper_rc, expect);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    if (!prog_mode && !desk_mode && !pin_mode && !sp_mode &&
        !rec_mode && !doc_mode && !pic_mode && !mus_mode &&
        !vid_mode && !dwn_mode && !cfg_mode && !srch_mode &&
        !hlp_mode && !run_mode && !loff_mode && !shut_mode &&
        !shell_mode &&
        helper && *helper) {
        const char *eexpect = getenv("RT_MENU_LAUNCH_EXPECT_RC");
        if (!eexpect || intent_item < 0) {
            printf("menu-launch helper set but %s; refusing to guess\n",
                   eexpect ? "no intent recorded"
                           : "RT_MENU_LAUNCH_EXPECT_RC unset");
            launch_ok = 0;
        } else {
            char cmd[1024];
            snprintf(cmd, sizeof cmd, "'%s' '%s'", helper,
                     item_label[intent_item]);
            int rc = system(cmd);
            int helper_rc = (rc == -1 || !WIFEXITED(rc))
                                ? -1 : WEXITSTATUS(rc);
            int expect = atoi(eexpect);
            printf("menu-launch helper_rc=%d expect_rc=%d item=%s\n",
                   helper_rc, expect, item_label[intent_item]);
            launch_ok = launch_ok && helper_rc == expect;
        }
    }
    int ok = torn == 0 && presented > 0 && last_gen == NFRAMES && menu_ok &&
             launch_ok &&
             nz > 50000 && distinct > 4 &&
             front[(H - 20) * W + 542] == 0x6b7c3f &&
             front[(H - 20) * W + 45] == 0x4a8f2a &&
             /* tray clock exact: whole panel distinct from
              * suppressed, label text present, scripted tray
              * click counted, time source never failed */
             !atomic_load(&clock_failed) &&
             clock_px == TRAY_PANEL_W * TRAY_PANEL_H -
                             (shell_mode
                                  ? shell_tray_rendered() *
                                        SHELL_TRAY_TILE_W *
                                        SHELL_TRAY_TILE_H
                                  : 0) &&
             clock_diff_px == TRAY_PANEL_W * TRAY_PANEL_H -
                                  (shell_mode
                                       ? shell_tray_rendered() *
                                             SHELL_TRAY_TILE_W *
                                             SHELL_TRAY_TILE_H
                                       : 0) &&
             clock_text_px > 0 && tray_clicks >= 1 &&
             (!frame_mode ||
              (frame_state != 0
                   ? frame_diff_px > 0 && frame_text_px > 0
                   : frame_px == frame_visible_px() &&
                     frame_px > 0 &&
                     frame_exact_px == frame_px));
    printf("%s\n", ok ? "PASS tear-free paced present" : "FAIL");
    return ok ? 0 : 1;
}
