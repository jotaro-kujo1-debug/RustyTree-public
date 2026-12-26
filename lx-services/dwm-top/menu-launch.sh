#!/bin/sh
# menu-launch: start-menu item intent -> fenced launch path.
# One path, called by the dwm-top harness (scripted intent) and by
# run-dwm.sh --menu-item. Own code; donor/presenter untouched.
#
# Usage: menu-launch.sh <ITEM LABEL> [-- args...]
#   ITEM LABEL is one of the dwm_top.c menu labels (case-insensitive):
#   PROGRAMS DOCUMENTS PICTURES MUSIC VIDEOS DOWNLOADS SETTINGS SEARCH HELP RUN LOG OFF SHUT DOWN
#        menu-launch.sh --list-programs
#        menu-launch.sh --program '<relative name>' [-- args...]
#        menu-launch.sh --list-desktop
#        menu-launch.sh --desktop-item '<name>' [-- args...]
#        menu-launch.sh --list-pinned
#        menu-launch.sh --pinned-item '<name>' [-- args...]
#        menu-launch.sh --list-start-pinned
#        menu-launch.sh --start-pinned-item '<name>' [-- args...]
#        menu-launch.sh --list-recent
#        menu-launch.sh --recent-item '<name>' [-- args...]
#        menu-launch.sh --list-documents
#        menu-launch.sh --documents-item '<name>' [-- args...]
#        menu-launch.sh --list-pictures
#        menu-launch.sh --pictures-item '<name>' [-- args...]
#        menu-launch.sh --list-music
#        menu-launch.sh --music-item '<name>' [-- args...]
#        menu-launch.sh --list-videos
#        menu-launch.sh --videos-item '<name>' [-- args...]
#        menu-launch.sh --list-downloads
#        menu-launch.sh --downloads-item '<name>' [-- args...]
#        menu-launch.sh --list-settings
#        menu-launch.sh --settings-item '<name>' [-- args...]
#        menu-launch.sh --list-help
#        menu-launch.sh --help-item '<name>' [-- args...]
#        menu-launch.sh --list-search '<query>'
#        menu-launch.sh --search-item '<query>' '<source>' '<name>' [-- args...]
#        menu-launch.sh --list-run '<command>'
#        menu-launch.sh --run-item '<command>' [-- args...]
#        menu-launch.sh --list-logoff
#        menu-launch.sh --logoff
#        menu-launch.sh --list-shutdown
#        menu-launch.sh --shutdown
#        menu-launch.sh --list-shell-taskbar
#        menu-launch.sh --shell-window-click '<window id>'
#        menu-launch.sh --shell-tray-click '<tray id>'
#   (Programs/Desktop/Pinned/Start-pinned/Recent/Documents/Pictures/Music/Videos/Downloads/Settings/Help/Search/Run/Logoff/Shutdown
#   discovery,
#   below;
#   no menu-apps.conf
#   mapping needed or consulted.)
#
# Flow, fail closed at every gate, nothing spawned unless all pass:
#   unknown label            -> status=unknown-item          exit 2
#   LOG OFF / SHUT DOWN      -> status=intent-only           exit 0
#   no app mapped for item   -> status=intent-only           exit 0
#   bad mapping value        -> status=bad-mapping           exit 2
#   bad/missing .lnk shortcut-> status=lnk-refused           exit 2
#   profile+CLI args oversize-> status=args-refused          exit 2
#   cwd oversize / seat cwd  -> status=cwd-refused           exit 2/6
#   no launch-plan for exe   -> status=no-plan               exit 3
#   plan present, no nk-stack-> status=no-validator          exit 4
#   malformed launch-plan    -> status=malformed-plan        exit 4
#   seat unreachable         -> status=no-seat               exit 6
#   shim tags refused        -> status=shim-tags-refused     exit 4
#   seat default-deny        -> status=denied-not-allowlisted exit 5
#   seat other refusal       -> status=seat-refused          exit 6
#   spawned, reaped          -> status=launched pid=N exit_code=N exit 0
#   spawned, drain failed    -> status=launched-unreaped     exit 7
#
# App mapping (which item names a launchable app) is profile config,
# never hardcoded invention: $RT_MENU_APPS, else
# $RT_STATE_DIR/menu-apps.conf, else ./menu-apps.conf beside this
# script. Lines (# comments, no inline comments):
#   LABEL=exe-basename                  bare, as before
#   LABEL=exe-basename arg "arg with spaces" /flag=value
# First token is the exe basename; the rest are profile child
# args, whitespace-split, parsed here, never eval'd. Double
# quotes group (and may join unquoted text: a"b c"d = ab cd);
# inside quotes \" and \\ are escapes, any other backslash is
# literal; outside quotes backslash and single quotes are always
# literal (C:\paths survive). Fail closed, nothing spawned:
# unterminated quote, empty arg ("" -- the seat drops empty argv
# fields, so it cannot be carried exactly), control chars / NUL
# in the mapping, >16 profile args, or an arg >120 bytes (seat
# svc5 argv limits) are all status=bad-mapping. No file = no
# item launches; the menu stays intent-only, as before.
# LOG OFF / SHUT DOWN never spawn even if mapped, args or not.
# CLI args after `--` APPEND after the profile args (profile =
# shortcut target, CLI = extra). Combined argv must still fit
# the seat: <=16 args, each <=120 bytes, no empty/control-char
# arg, and exe+env-block+args within the 240-byte ring slot;
# overflow is status=args-refused, nothing spawned, never
# truncated or dropped to fit. (Shim tags alone over the slot
# keep the existing shim-tags-refused refusal.)
#
# Working directory ("Start in"): a separate directive line
#   LABEL.cwd=C:\Windows\System32
#   LABEL.cwd="C:\Users\Public\My Docs"
# First matching directive wins, same as the mapping line.
# The value is ONE token under the same quoting rules as args
# (quote it when it carries spaces; unquoted spaces = more
# than one token = bad-mapping). It must be an absolute guest
# path (drive-letter shape, <=160 bytes, no control chars);
# relative/UNC/host paths are status=bad-mapping. Forwarded
# menu-launch -> lx-direct --cwd -> seat svc5 cwd field; the
# seat resolves it inside its create root and the real child
# starts there. Nonexistent / a file / escaping the root is
# status=cwd-refused (seat STATUS_OBJECT_PATH_NOT_FOUND),
# nothing spawned. A cwd that pushes exe+cwd(+env) over the
# 240-byte ring slot is status=cwd-refused, never truncated.
# No directive = empty cwd = create root, exactly as before.
# A cwd directive alone (no exe mapping) launches nothing;
# LOG OFF / SHUT DOWN with a cwd directive never spawn.
#
# Shortcut mapping: the first token may name a real Windows
# Shell Link instead of an exe basename:
#   LABEL="C:\Users\Public\Start Menu\Programs\My App.lnk"
# A real Start Menu is .lnk shortcuts, so target, arguments,
# "Start in" working directory, and "Run:" window state are
# read from the shortcut itself (MS-SHLLINK, parsed by
# lx-direct lnk-parse), not re-typed into this conf. The .lnk
# guest path resolves inside the same create root the seat
# launches from ($RT_LX_CREATE_ROOT, canonical, symlink and
# .. escape refused; no root recorded = lnk-refused, never a
# second root invented here). Target must be an absolute
# guest .exe path (<=160 bytes); it is forwarded to the seat
# as-is (seat allowlist-by-basename + root confinement still
# decide), and the launch-plan is still recorded for the
# target basename. Relative/UNC/network/IDList-only targets,
# bad CLSID, truncated/oversize/control-char strings, and a
# ShowCommand outside 1/3/7 refuse whole (status=lnk-refused,
# nothing spawned). Precedence, explicit conf wins: conf args
# after the .lnk token replace the shortcut arguments (absent
# = shortcut arguments, split with the same quoting rules as
# conf args); a LABEL.cwd directive replaces the shortcut
# working directory (absent = shortcut "Start in", validated
# and seat-resolved exactly like the directive). CLI args
# still append after the profile args. "Run:" is forwarded
# as RT_SHOW=normal|minimized|maximized in the svc5 env block
# for the guest agent to apply as wShowWindow (membrane:
# child env exact, no window state applied here); a show
# entry that pushes the payload over the ring slot refuses
# lnk-refused, never dropped. LOG OFF / SHUT DOWN mapped to a
# shortcut never spawn, as with exe mappings.
#
# Programs discovery: a real Windows Start Menu Programs list
# is discovered from the profile's Start Menu\Programs
# folders, not hand-mapped in menu-apps.conf.
#   --list-programs prints one discovered entry per line
#   (relative display name, basename minus .lnk, subfolders
#   as Accessories/Name), deterministic ASCII case-insensitive
#   sort, then one summary line:
#     menu-launch status=programs-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --program '<relative name>' launches that discovered
#   shortcut through the exact same .lnk path as a conf-mapped
#   shortcut above (target/args/"Start in"/"Run:" from the
#   shortcut, launch-plan + seat default-deny unchanged, CLI
#   args append after shortcut args; no conf args/cwd exist
#   here, so nothing overrides the shortcut). Name matching
#   is ASCII case-insensitive, backslashes normalize to /,
#   and a trailing .lnk is optional.
# Sources, inside $RT_LX_CREATE_ROOT only (no root =
# status=programs-refused reason=no-create-root, exit 2),
# merged with shadowing by relative path (ASCII
# case-insensitive compare, Windows semantics; the winning
# entry keeps its own display casing):
#   1. per-user (only when $RT_PROFILE_USER is set):
#      Users\<user>\AppData\Roaming\Microsoft\Windows\
#        Start Menu\Programs
#   2. all-users: ProgramData\Microsoft\Windows\
#        Start Menu\Programs
#   3. public: Users\Public\Start Menu\Programs
# $RT_PROFILE_USER must be one path component (1..64 bytes,
# no / \ : * ? " < > | or control chars, not . or .., no
# trailing dot/space, not a reserved device name); set-but-
# bad refuses whole (programs-refused reason=bad-profile-
# user), unset = all-users/public only. A missing source
# folder contributes nothing. Recursive subfolders to depth
# 4; .lnk only (extension case-insensitive); other files
# ignored. Fail closed, never silent: symlinked .lnk files
# and symlinked directories below a source root are never
# followed, control-char/backslash names, relative names
# over 160 bytes, guest .lnk paths over 160 bytes, and
# subtrees past depth 4 are excluded and counted in
# skipped=M (a source root itself resolving outside the
# create root also counts once and contributes nothing);
# more than 256 candidate shortcuts (pre-merge) refuses
# whole with no entries printed (programs-refused
# reason=too-many-entries). A --program name that is empty,
# absolute, drive-shaped, or carries .. / . / empty
# components or control chars refuses
# status=bad-program-name; a clean name with no discovered
# entry (including one excluded above) refuses
# status=unknown-program; both exit 2, nothing spawned.
# LOG OFF / SHUT DOWN and conf-mapped items are unchanged.
# Presenter submenu: dwm_top (RT_MENU_PROGRAMS=1) renders
# this list in a submenu panel and launches the selected
# rendered row via --program (fork/exec argv, no shell).
#
# Desktop discovery: a real Windows desktop shows the
# profile's Desktop shortcuts, per-user merged over Public,
# as icons in a left column; activating one launches it.
#   --list-desktop prints one discovered entry per line
#   (display name, basename minus .lnk; Desktop is flat, so
#   no subfolder paths), same deterministic ASCII
#   case-insensitive sort, then:
#     menu-launch status=desktop-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --desktop-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --program above (target/args/"Start in"/"Run:" from the
#   shortcut, launch-plan + seat svc5 default-deny
#   unchanged, CLI args append after shortcut args; no
#   conf consulted). Name matching is ASCII
#   case-insensitive and a trailing .lnk is optional; a
#   name carrying a path separator is bad-desktop-name
#   (Desktop entries are flat).
# Sources, inside $RT_LX_CREATE_ROOT only (no root =
# status=desktop-refused reason=no-create-root, exit 2),
# merged with shadowing by name (ASCII case-insensitive,
# winning entry keeps its casing):
#   1. per-user (only when $RT_PROFILE_USER is set, same
#      validation as Programs; set-but-bad refuses whole
#      desktop-refused reason=bad-profile-user):
#      Users\<user>\Desktop
#   2. public: Users\Public\Desktop
# Flat only, matching Windows: .lnk files directly in a
# Desktop folder (extension case-insensitive); other files
# ignored; a subfolder (which Windows would show as a
# folder icon, out of scope here) is never descended and
# counts once in skipped=M, so .lnks inside it are neither
# listed nor launchable. A missing source folder
# contributes nothing. Same fail-closed exclusions as
# Programs, counted in skipped=M, never silent: symlinked
# .lnk/subfolder never followed, control-char/backslash
# names, names or guest .lnk paths over 160 bytes, a
# source root resolving outside the create root (counts
# once, contributes nothing). More than 256 candidate
# shortcuts (pre-merge) refuses whole with no entries
# printed (desktop-refused reason=too-many-entries),
# never truncated. An empty/absolute/drive/dotdot/control/
# separator desktop name refuses status=bad-desktop-name;
# a clean name with no discovered entry (including one
# excluded above) refuses status=unknown-desktop-item;
# both exit 2, nothing spawned.
# Presenter icons: dwm_top (RT_DESKTOP_ICONS=1) renders
# this list as icon tiles in a left column on the black
# desktop and launches the clicked icon via --desktop-item
# (fork/exec argv, no shell).
#
# Taskbar pinned discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; the
# shell has Start Menu Programs and Desktop icons from the
# real profile, but a real Windows taskbar also shows the
# profile's pinned shortcuts and clicking one launches it,
# so wiring pinned discovery+render+launch through the
# same fenced path moves RustyTree toward Windows apps
# native on Linux.
#   --list-pinned prints one discovered entry per line
#   (display name, basename minus .lnk; pinned is flat),
#   same deterministic ASCII case-insensitive sort, then:
#     menu-launch status=pinned-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --pinned-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --desktop-item/--program (target/args/"Start in"/
#   "Run:" from the shortcut, launch-plan + seat svc5
#   default-deny unchanged, CLI args append after shortcut
#   args; no menu-apps.conf consulted). Name matching is
#   ASCII case-insensitive, trailing .lnk optional; a name
#   carrying a path separator is bad-pinned-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=pinned-refused reason=no-create-root, exit 2),
# single per-user source, no all-users/Public pinned
# folder exists on Windows:
#   Users\<user>\AppData\Roaming\Microsoft\Internet
#     Explorer\Quick Launch\User Pinned\TaskBar
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop; set-but-bad refuses whole
# pinned-refused reason=bad-profile-user; unset = no
# source, empty list). Flat only .lnk directly in that
# folder (extension case-insensitive); other files
# ignored; a subfolder is never descended and counts once
# in skipped=M; a missing folder contributes nothing.
# Same fail-closed exclusions as Desktop, counted in
# skipped=M, never silent: symlinked .lnk/subfolder never
# followed, control-char/backslash names, names or guest
# .lnk paths over 160 bytes, a source root resolving
# outside the create root (counts once, contributes
# nothing). More than 256 candidate shortcuts refuses
# whole with no entries printed (pinned-refused
# reason=too-many-entries), never truncated. An empty/
# absolute/drive/dotdot/control/separator pinned name
# refuses status=bad-pinned-name; a clean name with no
# discovered entry (including one excluded above) refuses
# status=unknown-pinned-item; both exit 2, nothing
# spawned.
# Presenter buttons: dwm_top (RT_TASKBAR_PINNED=1) renders
# this list as pinned buttons on the Olive taskbar right
# of the start button and launches the clicked button via
# --pinned-item (fork/exec argv, no shell).
#
# Start Menu pinned discovery: relevance -- UE-V + NK arms
# + Wine Mono + fences, one root/session/shell/profile;
# the shell shows Programs, Desktop icons, and taskbar
# pinned apps from the real profile, but a real Windows
# Start Menu also shows the profile's pinned shortcuts at
# its top and selecting one launches it, so wiring
# Start-pinned discovery+render+launch through the same
# fenced path moves RustyTree toward Windows apps native
# on Linux.
#   --list-start-pinned prints one discovered entry per
#   line (display name, basename minus .lnk; flat), same
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=start-pinned-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --start-pinned-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --pinned-item/--desktop-item/--program (target/args/
#   "Start in"/"Run:" from the shortcut, launch-plan +
#   seat svc5 default-deny unchanged, CLI args append
#   after shortcut args; no menu-apps.conf consulted).
#   Name matching is ASCII case-insensitive, trailing
#   .lnk optional; a name carrying a path separator is
#   bad-start-pinned-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=start-pinned-refused reason=no-create-root,
# exit 2), single per-user source, no all-users/Public
# pinned folder exists on Windows:
#   Users\<user>\AppData\Roaming\Microsoft\Internet
#     Explorer\Quick Launch\User Pinned\StartMenu
# the documented Windows shell folder for Start Menu
# pinned shortcuts, sibling of the TaskBar folder above
# under User Pinned. Only when $RT_PROFILE_USER is set
# (same validation as Programs/Desktop/Pinned; set-but-
# bad refuses whole start-pinned-refused
# reason=bad-profile-user; unset = no source, empty
# list). Flat only .lnk directly in that folder
# (extension case-insensitive); other files ignored; a
# subfolder is never descended and counts once in
# skipped=M; a missing folder contributes nothing. Same
# fail-closed exclusions as Pinned, counted in
# skipped=M, never silent: symlinked .lnk/subfolder
# never followed, control-char/backslash names, names
# or guest .lnk paths over 160 bytes, a source root
# resolving outside the create root (counts once,
# contributes nothing). More than 256 candidate
# shortcuts refuses whole with no entries printed
# (start-pinned-refused reason=too-many-entries), never
# truncated. An empty/absolute/drive/dotdot/control/
# separator name refuses status=bad-start-pinned-name;
# a clean name with no discovered entry (including one
# excluded above) refuses
# status=unknown-start-pinned-item; both exit 2, nothing
# spawned.
# Presenter panel: dwm_top (RT_START_PINNED=1) renders
# this list as pinned rows in a panel above the Olive
# start menu and launches the selected row via
# --start-pinned-item (fork/exec argv, no shell).
#
# Recent items discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu shows Recent items from the
# profile's Recent folder, and without it the shell
# cannot reopen recently used apps/documents like
# Windows, so wiring discovery+render+launch through
# the same fenced path moves RustyTree toward Windows
# apps native on Linux.
#   --list-recent prints one discovered entry per line
#   (display name, basename minus .lnk; flat), most
#   recent first as Windows shows them: ordered by the
#   .lnk file mtime descending, deterministic ASCII
#   case-insensitive name tiebreak (then exact display),
#   then:
#     menu-launch status=recent-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --recent-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --start-pinned-item/--pinned-item/--desktop-item/
#   --program (target/args/"Start in"/"Run:" from the
#   shortcut, launch-plan + seat svc5 default-deny
#   unchanged, CLI args append after shortcut args; no
#   menu-apps.conf consulted). Name matching is ASCII
#   case-insensitive, trailing .lnk optional; a name
#   carrying a path separator is bad-recent-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=recent-refused reason=no-create-root, exit 2),
# single per-user source, no all-users/Public Recent
# folder exists on Windows:
#   Users\<user>\AppData\Roaming\Microsoft\Windows\
#     Recent
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop/Pinned/Start-pinned; set-but-bad
# refuses whole recent-refused
# reason=bad-profile-user; unset = no source, empty
# list). Flat only .lnk directly in that folder
# (extension case-insensitive); other files ignored; a
# subfolder is never descended and counts once in
# skipped=M; a missing folder contributes nothing.
# Same fail-closed exclusions as Start-pinned, counted
# in skipped=M, never silent: symlinked .lnk/subfolder
# never followed, control-char/backslash names, names
# or guest .lnk paths over 160 bytes, a source root
# resolving outside the create root (counts once,
# contributes nothing), and a .lnk whose mtime cannot
# be read (recent order would be a guess). More than
# 256 candidate shortcuts refuses whole with no
# entries printed (recent-refused
# reason=too-many-entries), never truncated. An empty/
# absolute/drive/dotdot/control/separator name refuses
# status=bad-recent-name; a clean name with no
# discovered entry (including one excluded above)
# refuses status=unknown-recent-item; both exit 2,
# nothing spawned. Case-variant duplicates of one name
# (impossible on a Windows profile, possible on the
# host filesystem) keep the most recent shortcut.
# Presenter panel: dwm_top (RT_RECENT=1) renders this
# list as RECENT rows in a panel above the Programs
# submenu beside the Start-pinned panel (empty renders
# NO RECENT) and launches the selected row via
# --recent-item (fork/exec argv, no shell).
#
# Documents discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Documents entry opens the
# user's Documents, and without it the shell cannot
# reach profile documents like Windows, so wiring
# discovery+render+select through the same fenced path
# moves RustyTree toward Windows apps native on Linux.
#   --list-documents prints one discovered entry per
#   line (display name, basename minus .lnk; flat),
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=documents-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --documents-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --recent-item/--start-pinned-item/--pinned-item/
#   --desktop-item/--program (target/args/"Start in"/
#   "Run:" from the shortcut, launch-plan + seat svc5
#   default-deny unchanged, CLI args append after
#   shortcut args; no menu-apps.conf consulted, never a
#   direct exec of the target). Name matching is ASCII
#   case-insensitive, trailing .lnk optional; a name
#   carrying a path separator is bad-documents-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=documents-refused reason=no-create-root, exit
# 2), single per-user source, no Public Documents
# source merged here:
#   Users\<user>\Documents
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop/Pinned/Start-pinned/Recent; set-but-
# bad refuses whole documents-refused
# reason=bad-profile-user; unset = no source, empty
# list). LIMIT exact: flat .lnk shortcuts only. There
# is no fenced file-association opener yet, so regular
# documents (.txt/.docx/...) are never opened or faked;
# each non-.lnk regular file, non-regular entry, and
# symlink in Documents counts once in skipped=M, a
# subfolder is never descended and counts once in
# skipped=M (so .lnks inside it are neither listed nor
# launchable), and a missing folder contributes
# nothing. Same fail-closed exclusions as Recent,
# counted in skipped=M, never silent: symlinked
# .lnk/subfolder never followed, control-char/backslash
# names, names or guest .lnk paths over 160 bytes, a
# source root resolving outside the create root (counts
# once, contributes nothing). More than 256 candidate
# shortcuts refuses whole with no entries printed
# (documents-refused reason=too-many-entries), never
# truncated. An empty/absolute/drive/dotdot/control/
# separator name refuses status=bad-documents-name; a
# clean name with no discovered entry (including a
# regular document or excluded entry) refuses
# status=unknown-documents-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_DOCUMENTS=1) renders
# this list in a DOCUMENTS submenu panel beside the
# Olive start menu when the DOCUMENTS row is clicked
# (empty renders NO DOCUMENTS) and launches the
# selected row via --documents-item (fork/exec argv,
# no shell).
#
# Pictures discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Pictures entry opens the
# user's Pictures, and without it the shell cannot
# reach profile pictures like Windows, so wiring
# discovery+render+select through the same fenced path
# moves RustyTree toward Windows apps native on Linux.
#   --list-pictures prints one discovered entry per
#   line (display name, basename minus .lnk; flat),
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=pictures-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --pictures-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --documents-item/--recent-item/--start-pinned-item/
#   --pinned-item/--desktop-item/--program (target/args/
#   "Start in"/"Run:" from the shortcut, launch-plan +
#   seat svc5 default-deny unchanged, CLI args append
#   after shortcut args; no menu-apps.conf consulted,
#   never a direct exec of the target). Name matching
#   is ASCII case-insensitive, trailing .lnk optional;
#   a name carrying a path separator is
#   bad-pictures-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=pictures-refused reason=no-create-root, exit
# 2), single per-user source, no Public Pictures
# source merged here:
#   Users\<user>\Pictures
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop/Pinned/Start-pinned/Recent/
# Documents; set-but-bad refuses whole
# pictures-refused reason=bad-profile-user; unset = no
# source, empty list). LIMIT exact: flat .lnk
# shortcuts only. There is no fenced file-association
# opener yet, so regular picture files (.jpg/.png/...)
# are never opened or faked; each non-.lnk regular
# file, non-regular entry, and symlink in Pictures
# counts once in skipped=M, a subfolder is never
# descended and counts once in skipped=M (so .lnks
# inside it are neither listed nor launchable), and a
# missing folder contributes nothing. Same fail-closed
# exclusions as Documents, counted in skipped=M, never
# silent: symlinked .lnk/subfolder never followed,
# control-char/backslash names, names or guest .lnk
# paths over 160 bytes, a source root resolving
# outside the create root (counts once, contributes
# nothing). More than 256 candidate shortcuts refuses
# whole with no entries printed (pictures-refused
# reason=too-many-entries), never truncated. An empty/
# absolute/drive/dotdot/control/separator name refuses
# status=bad-pictures-name; a clean name with no
# discovered entry (including a regular picture file
# or excluded entry) refuses
# status=unknown-pictures-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_PICTURES=1) renders
# this list in a PICTURES submenu panel beside the
# Olive start menu when the PICTURES row is clicked
# (empty renders NO PICTURES) and launches the
# selected row via --pictures-item (fork/exec argv,
# no shell).
#
# Music discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Music entry opens the
# user's Music, and without it the shell cannot
# reach profile music like Windows, so wiring
# discovery+render+select through the same fenced path
# moves RustyTree toward Windows apps native on Linux.
#   --list-music prints one discovered entry per
#   line (display name, basename minus .lnk; flat),
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=music-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --music-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --pictures-item/--documents-item/--recent-item/--start-pinned-item/
#   --pinned-item/--desktop-item/--program (target/args/
#   "Start in"/"Run:" from the shortcut, launch-plan +
#   seat svc5 default-deny unchanged, CLI args append
#   after shortcut args; no menu-apps.conf consulted,
#   never a direct exec of the target). Name matching
#   is ASCII case-insensitive, trailing .lnk optional;
#   a name carrying a path separator is
#   bad-music-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=music-refused reason=no-create-root, exit
# 2), single per-user source, no Public Music
# source merged here:
#   Users\<user>\Music
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop/Pinned/Start-pinned/Recent/
# Documents/Pictures; set-but-bad refuses whole
# music-refused reason=bad-profile-user; unset = no
# source, empty list). LIMIT exact: flat .lnk
# shortcuts only. There is no fenced file-association
# opener yet, so regular music files (.mp3/.flac/...)
# are never opened or faked; each non-.lnk regular
# file, non-regular entry, and symlink in Music
# counts once in skipped=M, a subfolder is never
# descended and counts once in skipped=M (so .lnks
# inside it are neither listed nor launchable), and a
# missing folder contributes nothing. Same fail-closed
# exclusions as Documents, counted in skipped=M, never
# silent: symlinked .lnk/subfolder never followed,
# control-char/backslash names, names or guest .lnk
# paths over 160 bytes, a source root resolving
# outside the create root (counts once, contributes
# nothing). More than 256 candidate shortcuts refuses
# whole with no entries printed (music-refused
# reason=too-many-entries), never truncated. An empty/
# absolute/drive/dotdot/control/separator name refuses
# status=bad-music-name; a clean name with no
# discovered entry (including a regular music file
# or excluded entry) refuses
# status=unknown-music-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_MUSIC=1) renders
# this list in a MUSIC submenu panel beside the
# Olive start menu when the MUSIC row is clicked
# (empty renders NO MUSIC) and launches the
# selected row via --music-item (fork/exec argv,
# no shell).
#
# Videos discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Videos entry opens the
# user's Videos, and without it the shell cannot
# reach profile videos like Windows, so wiring
# discovery+render+select through the same fenced path
# moves RustyTree toward Windows apps native on Linux.
#   --list-videos prints one discovered entry per
#   line (display name, basename minus .lnk; flat),
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=videos-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --videos-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --music-item/--pictures-item/--documents-item/--recent-item/--start-pinned-item/
#   --pinned-item/--desktop-item/--program (target/args/
#   "Start in"/"Run:" from the shortcut, launch-plan +
#   seat svc5 default-deny unchanged, CLI args append
#   after shortcut args; no menu-apps.conf consulted,
#   never a direct exec of the target). Name matching
#   is ASCII case-insensitive, trailing .lnk optional;
#   a name carrying a path separator is
#   bad-videos-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=videos-refused reason=no-create-root, exit
# 2), single per-user source, no Public Videos
# source merged here:
#   Users\<user>\Videos
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop/Pinned/Start-pinned/Recent/
# Documents/Pictures/Music; set-but-bad refuses whole
# videos-refused reason=bad-profile-user; unset = no
# source, empty list). LIMIT exact: flat .lnk
# shortcuts only. There is no fenced file-association
# opener yet, so regular video files (.mp4/.mkv/...)
# are never opened or faked; each non-.lnk regular
# file, non-regular entry, and symlink in Videos
# counts once in skipped=M, a subfolder is never
# descended and counts once in skipped=M (so .lnks
# inside it are neither listed nor launchable), and a
# missing folder contributes nothing. Same fail-closed
# exclusions as Documents, counted in skipped=M, never
# silent: symlinked .lnk/subfolder never followed,
# control-char/backslash names, names or guest .lnk
# paths over 160 bytes, a source root resolving
# outside the create root (counts once, contributes
# nothing). More than 256 candidate shortcuts refuses
# whole with no entries printed (videos-refused
# reason=too-many-entries), never truncated. An empty/
# absolute/drive/dotdot/control/separator name refuses
# status=bad-videos-name; a clean name with no
# discovered entry (including a regular video file
# or excluded entry) refuses
# status=unknown-videos-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_VIDEOS=1) renders
# this list in a VIDEOS submenu panel beside the
# Olive start menu when the VIDEOS row is clicked
# (empty renders NO VIDEOS) and launches the
# selected row via --videos-item (fork/exec argv,
# no shell).
#
# Downloads discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Downloads entry opens the
# user's Downloads, and without it the shell cannot
# reach profile downloads like Windows, so wiring
# discovery+render+select through the same fenced path
# moves RustyTree toward Windows apps native on Linux.
#   --list-downloads prints one discovered entry per
#   line (display name, basename minus .lnk; flat),
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=downloads-listed count=N skipped=M spawned=0
#   Listing spawns nothing and parses no shortcut.
#   --downloads-item '<name>' launches that discovered
#   shortcut through the exact same fenced .lnk path as
#   --videos-item/--music-item/--pictures-item/--documents-item/--recent-item/--start-pinned-item/
#   --pinned-item/--desktop-item/--program (target/args/
#   "Start in"/"Run:" from the shortcut, launch-plan +
#   seat svc5 default-deny unchanged, CLI args append
#   after shortcut args; no menu-apps.conf consulted,
#   never a direct exec of the target). Name matching
#   is ASCII case-insensitive, trailing .lnk optional;
#   a name carrying a path separator is
#   bad-downloads-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=downloads-refused reason=no-create-root, exit
# 2), single per-user source, no Public Downloads
# source merged here:
#   Users\<user>\Downloads
# only when $RT_PROFILE_USER is set (same validation as
# Programs/Desktop/Pinned/Start-pinned/Recent/
# Documents/Pictures/Music/Videos; set-but-bad refuses whole
# downloads-refused reason=bad-profile-user; unset = no
# source, empty list). LIMIT exact: flat .lnk
# shortcuts only. There is no fenced file-association
# opener yet, so regular downloaded files (.zip/.pdf/...)
# are never opened or faked; each non-.lnk regular
# file, non-regular entry, and symlink in Downloads
# counts once in skipped=M, a subfolder is never
# descended and counts once in skipped=M (so .lnks
# inside it are neither listed nor launchable), and a
# missing folder contributes nothing. Same fail-closed
# exclusions as Documents, counted in skipped=M, never
# silent: symlinked .lnk/subfolder never followed,
# control-char/backslash names, names or guest .lnk
# paths over 160 bytes, a source root resolving
# outside the create root (counts once, contributes
# nothing). More than 256 candidate shortcuts refuses
# whole with no entries printed (downloads-refused
# reason=too-many-entries), never truncated. An empty/
# absolute/drive/dotdot/control/separator name refuses
# status=bad-downloads-name; a clean name with no
# discovered entry (including a regular downloaded file
# or excluded entry) refuses
# status=unknown-downloads-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_DOWNLOADS=1) renders
# this list in a DOWNLOADS submenu panel beside the
# Olive start menu when the DOWNLOADS row is clicked
# (empty renders NO DOWNLOADS) and launches the
# selected row via --downloads-item (fork/exec argv,
# no shell).
#
# Settings discovery: relevance -- UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Settings entry opens Control
# Panel applets, and without it the shell cannot reach
# system settings like Windows, so wiring Settings
# discovery+render+select through the same fenced path
# moves RustyTree toward running Windows apps natively
# on Linux.
#   --list-settings prints one discovered entry per
#   line (display name, applet basename minus .cpl;
#   flat), deterministic ASCII case-insensitive sort,
#   then:
#     menu-launch status=settings-listed count=N skipped=M spawned=0
#   Listing spawns nothing and loads no applet.
#   --settings-item '<name>' launches that discovered
#   applet exactly as Windows does (Microsoft Learn,
#   rundll32 Control Panel commands): exe rundll32.exe
#   with argv "shell32.dll,Control_RunDLL" then the
#   applet filename "<name>.cpl" (exact discovered
#   casing), through launch-plan (recorded for
#   rundll32.exe) + seat svc5 default-deny unchanged;
#   CLI args append after the applet filename (e.g. an
#   "@1" applet index / tab selector, caller's exact
#   argv, never invented here); no menu-apps.conf
#   consulted, never a direct exec of the .cpl. Name
#   matching is ASCII case-insensitive, trailing .cpl
#   optional; a name carrying a path separator is
#   bad-settings-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=settings-refused reason=no-create-root, exit
# 2), single system source, no profile source (Control
# Panel applets are system-wide; $RT_PROFILE_USER is
# neither needed nor consulted):
#   Windows\System32\*.cpl (flat)
# LIMIT exact: only .cpl files flat in System32 are
# discovered. Applets registered only in the registry
# (HKLM/HKCU Software\Microsoft\Windows\
# CurrentVersion\Control Panel\CPLs, per Microsoft
# Learn) or as Control Panel namespace .exe items are
# NOT merged -- this helper has no registry reader, so
# they are neither listed nor faked. Non-applet
# System32 files (.exe/.dll/...) and subfolders are
# system structure, ignored and not counted; a .cpl
# in a subfolder is not discovered. Fail-closed
# exclusions counted in skipped=M, never silent:
# symlinked .cpl never followed, non-regular .cpl,
# control-char/backslash names, display names over
# 116 bytes (applet filename must fit the 120-byte
# seat argv limit), a System32 root resolving outside
# the create root (counts once, contributes nothing);
# a missing System32 contributes nothing. More than
# 256 candidate applets refuses whole with no entries
# printed (settings-refused
# reason=too-many-entries), never truncated. An
# empty/absolute/drive/dotdot/control/separator name
# refuses status=bad-settings-name; a clean name with
# no discovered entry (including an excluded applet
# or a non-applet System32 file) refuses
# status=unknown-settings-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_SETTINGS=1) renders
# this list in a SETTINGS submenu panel beside the
# Olive start menu when the SETTINGS row is clicked
# (empty renders NO SETTINGS) and launches the
# selected row via --settings-item (fork/exec argv,
# no shell). Without RT_SETTINGS=1 the SETTINGS row
# keeps its conf-mapped intent behavior unchanged.
#
# Help discovery: relevance -- UE-V + NK arms + Wine
# Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu Help entry opens Help
# topics, and without it the shell cannot reach guest
# help like Windows, so wiring Help discovery+render+
# select through the same fenced path moves RustyTree
# toward running Windows apps natively on Linux.
#   --list-help prints one discovered entry per line
#   (display name, topic basename minus .chm; flat),
#   deterministic ASCII case-insensitive sort, then:
#     menu-launch status=help-listed count=N skipped=M spawned=0
#   Listing spawns nothing and loads no topic.
#   --help-item '<name>' launches that discovered
#   topic exactly as the Windows .chm association
#   does: exe hh.exe (the guest HTML Help executable)
#   with argv "C:\Windows\Help\<name>.chm" (exact
#   discovered casing, one argv field), through
#   launch-plan (recorded for hh.exe) + seat svc5
#   default-deny unchanged; CLI args append after the
#   topic path (caller's exact argv, never invented
#   here); no menu-apps.conf consulted, never a direct
#   exec of the .chm, never a host binary. Name
#   matching is ASCII case-insensitive, trailing .chm
#   optional; a name carrying a path separator is
#   bad-help-name.
# Source, inside $RT_LX_CREATE_ROOT only (no root =
# status=help-refused reason=no-create-root, exit 2),
# single system source, no profile source (Help
# topics are system-wide; $RT_PROFILE_USER is neither
# needed nor consulted):
#   Windows\Help\*.chm (flat)
# LIMIT exact: only .chm files flat in Windows\Help
# are discovered. Help topics elsewhere (app folders,
# Windows\Help subfolders, other formats .hlp/.mht/
# .url) are NOT merged -- this helper has no registry
# or association reader beyond the hh.exe .chm shape
# above, so they are neither listed nor faked.
# Non-topic Help files and subfolders are system
# structure, ignored and not counted; a .chm in a
# subfolder is not discovered. Fail-closed exclusions
# counted in skipped=M, never silent: symlinked .chm
# never followed, non-regular .chm, control-char/
# backslash names, display names over 100 bytes (the
# guest topic path must fit the 120-byte seat argv
# limit), a Help root resolving outside the create
# root (counts once, contributes nothing); a missing
# Help folder contributes nothing. More than 256
# candidate topics refuses whole with no entries
# printed (help-refused reason=too-many-entries),
# never truncated. An empty/absolute/drive/dotdot/
# control/separator name refuses
# status=bad-help-name; a clean name with no
# discovered entry (including an excluded topic or a
# non-topic Help file) refuses
# status=unknown-help-item; both exit 2, nothing
# spawned.
# Presenter submenu: dwm_top (RT_HELP=1) renders this
# list in a HELP submenu panel beside the Olive start
# menu when the HELP row is clicked (empty renders
# NO HELP) and launches the selected row via
# --help-item (fork/exec argv, no shell). Without
# RT_HELP=1 the HELP row keeps its conf-mapped intent
# behavior unchanged.
#
# Launch-plan: same lookup as run-dwm.sh ($RT_LAUNCH_PLAN explicit,
# else $RT_STATE_DIR/launch-plan.json, else
# /var/lib/nk-stack/launch-plan.json), but stricter than run-dwm.
# One state dir holds one primary plan, but a shell launches
# more than one exe (e.g. a shortcut target and rundll32.exe
# for Settings): when the primary plan is recorded for a
# different exe (or none is recorded) and a per-exe plan
# $RT_STATE_DIR/launch-plan-<exe>.json exists (record with
# `nk-stack launch-plan <exe>` in a scratch state dir, then
# copy its launch-plan.json to that name), that plan is
# validated and used instead, same fail-closed rules. A
# malformed primary plan still refuses whole (never falls
# back past it), and an explicit $RT_LAUNCH_PLAN is exact,
# no fallback:
# a menu launch requires a plan recorded FOR this exe by
# `nk-stack launch-plan <exe>` and validated by nk-stack
# (launch --dry-run; malformed = refuse). No plan / other-exe plan
# = no-plan, nothing spawned. Shim env tags (__COMPAT_LAYER +
# RT_SHIM_*, incl. RT_SHIM_VERSION_LIE) are read from nk-stack
# --print-env and forwarded into the seat child environment via
# the svc5 env block (lx-direct create-process --env); unknown/
# malformed tags, or tags that do not fit the ring slot, refuse
# the launch (status=shim-tags-refused), nothing spawned. A plan
# with no tags forwards nothing and the seat strips inherited
# shim vars, so the child env is clean, never empty-string fakes.
# In-process shim application is still not done -- named limit,
# not faked.
#
# Spawn: seat create-process svc5 via lx-direct client
# ($RT_SEAT_SHM shm path; $LX_DIRECT_BIN, else
# ../../lx-direct/target/{release,debug}/lx-direct, else PATH).
# Seat default-deny: root + allowlist configured on the seat
# (RT_LX_CREATE_ROOT / RT_LX_CREATE_ALLOW) decide; this helper
# cannot widen them. Guest exe shape C:\Windows\System32\<exe>,
# same as nk-stack/run-dwm argv. Real pid from the seat, then
# Search (RT_SEARCH=1 + RT_SEARCH_QUERY in the presenter,
# helper required): relevance -- UE-V + NK arms + Wine Mono +
# fences, one root/session/shell/profile; a real Windows
# Start Menu Search finds installed/profile apps by name
# and launches them, and without it the shell cannot find
# apps like Windows, so wiring search discovery+render+
# select moves RustyTree toward running Windows apps
# natively on Linux. The presenter queries real search
# discovery (helper --list-search '<query>', fork/exec
# argv, no shell; the scripted query is RT_SEARCH_QUERY,
# quotes/$() in it are inert) before the present loop.
# Clicking the SEARCH row (menu item 7, second column
# second row; the menu is two columns of six rows, both
# full, indices unchanged) opens a SEARCH submenu panel
# beside the Olive start menu in the same geometry as
# the Programs/Documents/Pictures/Music/Videos/Downloads/
# Settings submenus (all eight mutually exclusive;
# Start-pinned and Recent geometry never move), 10 rows
# per page, page follows the scripted RT_SEARCH_INDEX,
# rendered rows are '<SOURCE>: <name>' clipped over 26
# chars with a '>' marker counted, the full name still
# launches. Clicking a rendered row records that exact
# entry and, after the loop, launches it via helper
# --search-item '<query>' '<source>' '<name>' (fork/exec
# argv) through the same fenced lnk-parse/launch-plan/
# seat svc5 default-deny path as that source's own item
# mode, never a direct exec. No matches (including an
# empty/whitespace-only query) renders NO RESULTS;
# refused/malformed renders REFUSED + reason; either, or
# a scripted index with no rendered row, selects nothing
# and spawns nothing. Without RT_SEARCH=1 the SEARCH row
# keeps its conf-mapped intent behavior unchanged. May
# combine with every other mode (all selections launch;
# a Search selection closes the menu, so the scripted
# Recent / Start-pinned clicks reopen it first, and a
# Documents/Pictures/Music/Videos/Downloads/Settings
# selection reopens it for the Search click -- opens/
# closes each +1 exactly per such reopen). LOG OFF/SHUT
# DOWN unchanged.
#
# Search discovery semantics exact: --list-search
# '<query>' trims leading/trailing spaces, then matches
# ASCII case-insensitively as a substring of the display
# name (Programs display includes its subfolder prefix,
# so a folder name matches its entries; non-ASCII bytes
# match exact). Sources, in this exact order, are every
# already-wired profile .lnk discovery source, reused
# as-is: programs, desktop, pinned, start-pinned,
# recent, documents, pictures, music, videos, downloads
# (each with its own merging/shadowing/order/exclusions;
# skipped=M is the exact sum over all ten). LIMIT exact:
# Settings .cpl applets and Help .chm topics are system
# sources, not profile shortcuts, and are not merged
# into search; regular
# files have no fenced association opener and stay
# counted skipped by their source, never opened or
# faked. No dedup across sources: the same name in two
# sources is two distinct shortcuts, printed as
# '<source><TAB><name>' lines in source order, then
# status=search-listed count=N skipped=M spawned=0.
# Empty/whitespace-only query short-circuits before any
# discovery: count=0 skipped=0, spawns nothing. Control
# chars or a query over 160 bytes refuse whole
# (search-refused bad-query / query-too-long); a source
# refusing (no-create-root, bad-profile-user, or over
# 256 candidates in one source) refuses the whole
# search under that reason, never a partial list; over
# 256 matches total refuses whole too-many-entries with
# the exact match count, never truncated.
# --search-item re-validates query/source/name exact:
# the name must still be discovered in that source AND
# still match the query, else unknown-search-item rc=2
# nothing spawned; bad source/query/name refuse rc=2
# exact; CLI args append after the shortcut arguments.
#
# Run (RT_RUN=1 + RT_RUN_COMMAND in the presenter, helper
# required): relevance -- UE-V + NK arms + Wine Mono +
# fences, one root/session/shell/profile; a real Windows
# Start Menu Run entry lets the user type a program/command
# and launch it, and without it the shell cannot launch
# anything not already a discovered shortcut, so wiring RUN
# through the same fenced launch-plan/seat default-deny
# path moves RustyTree toward running Windows apps native
# on Linux. The presenter queries helper --list-run
# '<command>' (fork/exec argv, no shell; scripted command
# RT_RUN_COMMAND, unset = empty) before the present loop:
# validation only, spawns nothing, prints
# status=run-listed count=1 (valid) or count=0 (empty/
# whitespace-only) skipped=0 spawned=0, or
# status=run-refused reason=<exact> spawned=0 exit 2.
# Clicking the RUN row (menu item 9, second column fourth
# row; menu two columns of six rows full, indices
# unchanged) opens a RUN panel in the Programs/Documents/
# Pictures/Music/Videos/Downloads/Settings/Search/Help
# geometry (all ten mutually exclusive) rendering the scripted
# command text clipped over 26 chars with a '>' marker
# counted, the full command still launches; empty renders
# NO RUN COMMAND, refused/malformed renders REFUSED +
# reason; either selects/spawns nothing. Clicking the
# rendered command row confirms and, after the loop,
# launches it via helper --run-item '<command>' (fork/exec
# argv, quotes/$() inert). Without RT_RUN=1 the RUN row
# keeps its conf-mapped intent behavior unchanged. May
# combine with every other mode (all selections launch; a
# Run selection closes the menu, so the scripted Recent /
# Start-pinned clicks reopen it first, and a Documents/
# Pictures/Music/Videos/Downloads/Settings/Search/Help
# selection reopens it for the Run click -- opens/closes
# each +1 exactly per such reopen; a Help selection
# likewise reopens it for the Run click). LOG OFF/
# SHUT DOWN unchanged, never spawn.
#
# Run command semantics exact, fail closed: the command is
# tokenized with the same quoting rules as conf args above
# (whitespace split, double quotes group and may join
# unquoted text, \" and \\ escapes inside quotes, any
# other backslash literal, single quotes always literal;
# no eval, no shell, never PATH-searched, host binaries
# never spawned). First token is the program and MUST be
# an absolute guest .exe path (drive-letter shape
# C:\... or C:/..., <=160 bytes), forwarded to the seat
# as-is exactly like a .lnk target path: the launch-plan
# is recorded for its basename and seat svc5
# allowlist-by-basename + create-root confinement decide,
# never bypassed. Remaining tokens are child args
# (<=16, each 1..120 bytes; CLI args after -- append,
# combined seat/payload limits in the shared path below
# refuse whole, never truncated). No cwd directive exists
# here: cwd is the create root, exactly as a bare mapping.
# Refusals, exact reason, nothing spawned, exit 2:
# missing-command / unexpected-args (argv shape),
# empty-command (--run-item only; --list-run lists
# count=0), control-char (any control byte incl. tab --
# spaces are the only separator), command-too-long
# (>512 bytes whole command), unterminated-quote,
# empty-arg (""), too-many-args (>16 child args),
# arg-too-long (>120 bytes), unc-path (\\server\... or
# //server/...), not-absolute (bare name, relative,
# drive-relative C:foo, rooted \..., host /... path),
# exe-path-too-long (>160 bytes), not-exe-path (basename
# not *.exe, .lnk included), bad-exe-path (empty / . /
# .. component, < > | ? * or extra : in the path,
# basename ending dot/space). A .lnk typed in Run is
# refused, not parsed: shortcuts launch from their own
# discovered rows. No launch-plan for the basename is
# status=no-plan exit 3 and seat default-deny is
# status=denied-not-allowlisted exit 5, exactly as every
# other fenced launch; the fence actually decides.
#
# Shell taskbar (RT_SHELL_TASKBAR=1 in the presenter, helper
# required): relevance -- one Olive taskbar both sides use;
# guest window/tray truth already crosses the seat as svc86
# shell-merge records, and the host presenter must render
# that merged truth (grouped windows + tray) instead of
# paint boxes carrying no truth, so the shell is one
# root/session/shell/profile. --list-shell-taskbar asks the
# seat for the svc86 snapshot verb via the seat-session
# client ($SEAT_SESSION_BIN, else
# ../vmci-seat/target/{release,debug}/seat-session, else
# PATH) at $RT_NK_SEAT_TCP, strictly validates the summary
# plus every svc86 line (taskbar grouped line, win/tray
# records, counts, established=false membrane label) and
# cross-checks the grouped/tray reconstruction against the
# taskbar line exact -- any mismatch refuses whole, never a
# partial or guessed taskbar. Focus/taskbar sync both
# sides (2026-12-23): relevance plain -- the seat ring
# owns shared shell truth both sides paint into, so the
# reserved svc86 markers lift out of the tray into
# first-class identity/session/profile/Start records
# (never tray tiles), the snapshot focus-pending line
# (host clicks queued back to the guest arm) validates
# exact, and no KDE flash/marker fallback. It prints
# presenter records, markers first, then groups, real
# tray icons, pending:
#   identity|<sid>|<session>  profile|<dir>  start|1
#   group|<group>|<wins>|<focused wins>|<first id>|<focused id or ->
#   tray|<id>|<tip>|<icon-ref|->  (visible real tray
#   only, markers + hidden/overflow excluded: snapshot
#   tip suffixes ' hidden=1' / ' icon=<ref>' are guest
#   hidden/icon truth 2026-12-24, hidden icon stays in
#   seat state and its click still routes; marker icon
#   or bad ref refuses whole)
#   pending|<count>|<kind:id,... or ->
# then status=shell-taskbar-listed groups=G wins=N tray=M
# markers=K pending=P established=false spawned=0,
# exit 0. Marker tips malformed (identity not
# sid=S-1-... session=<n>=1, empty profile, start tip
# not Start) refuse whole as malformed-snapshot. No seat-session
# client or no $RT_NK_SEAT_TCP, a refused snapshot, or a
# malformed/lying reply = status=shell-taskbar-refused
# reason=no-seat|seat-refused|malformed-snapshot spawned=0
# exit 2, no records printed. --shell-window-click '<id>' /
# --shell-tray-click '<id>' route one grouped-button / tray
# click back over svc86 (click|<id> / tray-click|<id>):
# accepted = status=shell-window-clicked id='<id>'
# route=guest-focus rail_surface=N focus_pending=P
# established=false spawned=0 (tray: shell-tray-clicked
# route=guest-tray pending=P; tray:start queues the
# guest Start intent),
# exit 0; semantic refusal (stale-window/stale-tray/...) =
# status=shell-click-refused reason=<exact> id='<id>'
# spawned=0 exit 2; bad id shape (empty, over 64 bytes,
# control char, '|' or quote) = shell-click-refused
# reason=bad-id exit 2, nothing sent; no seat = status=
# no-seat ... spawned=0 exit 6, like logoff/shutdown.
# One-user session binding gate (2026-12-23): relevance
# plain -- seat ring owns shared truth both sides paint
# into; presenter must not paint another user/session's
# windows, and the armed record it checks against comes
# from seat truth, not a driftable copy. The svc86
# snapshot carries the seat-side armed-record fetch: a
# `shell binding state=...` line from the seat's own
# svc82 state (vmci-seat SnapshotBinding, guest C mirror
# byte-exact). state=armed: markers bind against the
# seat tuple (binding=bound, no env needed); an
# RT_ARMED_SID/RT_ARMED_SESSION/RT_ARMED_PROFILE env
# copy, if set, must equal the seat tuple exact or
# refuse whole reason=armed-record-drift.
# state=armed-record-incomplete refuses whole
# armed-record-incomplete. state=unarmed: env copy set
# = armed-record-drift, none set = binding=unbound
# honest label, established=false, paint as before (not
# bound truth, never faked). No binding line (recorded/
# legacy snapshot only): env copy is the labelled
# fallback, same checks as before. Partial/malformed
# env = armed-record-incomplete; missing/mismatched
# markers = missing-identity-marker|sid-mismatch|
# session-mismatch|missing-profile-marker|
# profile-mismatch (vmci-seat shell_session_binding
# tokens), refuse whole rc=2 no records. Clicks consult
# the same gate first (self --list-shell-taskbar)
# always: refused gate = click refused same reason,
# unsent (no-seat keeps the click no-seat rc=6 shape).
# Membrane exact: stub/recorded svc86 agent, established=
# false always, no real ManagedShell agent or guest window
# touched, spawns nothing in every outcome.
#
# Log Off (RT_LOGOFF=1 in the presenter, helper required):
# relevance -- UE-V + NK arms + Wine Mono + fences, one
# root/session/shell/profile; a real Windows Start Menu Log
# Off ends the user's session through the logon authority
# (winlogon), it does not spawn a program, so wiring LOG OFF
# to the nk-logon arm instead of a dead intent-only row moves
# RustyTree toward one real session lifecycle on Linux. The
# presenter queries helper --list-logoff (fork/exec argv, no
# shell) before the present loop: config validation only,
# spawns nothing, prints status=logoff-listed count=1
# skipped=0 spawned=0, or status=logoff-refused
# reason=<exact> spawned=0 exit 2. Clicking the LOG OFF row
# (menu item 10, second column fifth row; indices unchanged)
# opens a LOG OFF confirm panel in the Programs/Documents/
# Pictures/Music/Videos/Downloads/Settings/Search/Help/Run
# geometry (all eleven mutually exclusive) rendering
# 'LOG OFF <user> SESSION <n>' clipped over 26 chars with a
# '>' marker counted, the full request still sent; refused/
# malformed renders REFUSED + reason and selects/spawns
# nothing. Clicking the rendered confirm row requests the
# logoff via helper --logoff (fork/exec argv) after the loop.
# Without RT_LOGOFF=1 the LOG OFF row keeps its intent-only
# behavior unchanged (never spawns even if conf-mapped).
# SHUT DOWN has its own opt-in below (RT_SHUTDOWN=1); without
# it the SHUT DOWN row likewise keeps intent-only behavior,
# never spawns even if conf-mapped.
#
# Logoff semantics exact, fail closed, spawns nothing on the
# host in every outcome: the request is session+user bound --
# user from $RT_PROFILE_USER (required; unset/empty =
# logoff-refused reason=no-profile-user, set-but-bad --
# over 64 bytes, control char, backslash, quote, leading/
# trailing space -- = bad-profile-user), session from
# $RT_LOGOFF_SESSION (default 1; non-numeric/over 9999 =
# bad-session, 0 = session-zero: session 0 is services-only,
# no session-0 fallback, ever), force from $RT_LOGOFF_FORCE
# (unset/0 = 0, 1 = 1, anything else = bad-force; force is
# ExitWindowsEx EWX_FORCE shape, opt-in only, never widens
# who may log off). No menu-apps.conf mapping is consulted;
# --logoff takes no arguments (any = logoff-refused
# reason=unexpected-args exit 2). Confirm sends the request
# to the logon authority over seat svc83 via the seat-session
# client ($SEAT_SESSION_BIN, else
# ../vmci-seat/target/{release,debug}/seat-session, else
# PATH) at $RT_NK_SEAT_TCP: the answerer (nk-logon stub arm,
# same state svc82 armed) accepts only the exact armed
# session+user. Accepted = status=logoff-requested
# session=N user='<u>' force=F established=0 spawned=0 exit
# 0 -- established stays 0, membrane exact: the stub accepted
# and disarmed, no NK guest session was shut down and
# nothing was powered off. Answerer
# refusal = status=logoff-refused reason=no-session-armed /
# wrong-session / wrong-user / session-zero / no-user /
# bad-user / seat-refused, exit 2, session still up, nothing
# spawned. No seat address, no client, unreachable seat, or
# a malformed reply = status=no-seat exit 6, nothing spawned,
# never a fake logoff. The guest C answerer now speaks
# svc83 in the same recorded svc82 state (membrane,
# established=false, guest run unproven).
#
# Shut Down (RT_SHUTDOWN=1 in the presenter, helper required):
# relevance -- UE-V + NK arms + Wine Mono + fences, one
# root/session/shell/profile; a real Windows Start Menu Shut
# Down ends the session through the logon authority
# (winlogon), it does not spawn a program and it is not a
# host poweroff, so wiring SHUT DOWN to the nk-logon arm
# instead of a dead intent-only row completes the menu's
# session lifecycle (logon arm svc82, logoff svc83, shutdown
# svc84) and moves RustyTree toward one real session
# lifecycle on Linux. The
# presenter queries helper --list-shutdown (fork/exec argv, no
# shell) before the present loop: config validation only,
# spawns nothing, prints status=shutdown-listed count=1
# skipped=0 spawned=0, or status=shutdown-refused
# reason=<exact> spawned=0 exit 2. Clicking the SHUT DOWN row
# (menu item 11, second column sixth row; indices unchanged)
# opens a SHUT DOWN confirm panel in the Programs/Documents/
# Pictures/Music/Videos/Downloads/Settings/Search/Help/Run/
# LogOff geometry (all twelve mutually exclusive) rendering
# 'SHUT DOWN <user> SESSION <n>' clipped over 26 chars with a
# '>' marker counted, the full request still sent; refused/
# malformed renders REFUSED + reason and selects/spawns
# nothing. Clicking the rendered confirm row requests the
# shutdown via helper --shutdown (fork/exec argv) after the loop.
# Without RT_SHUTDOWN=1 the SHUT DOWN row keeps its
# intent-only behavior unchanged, never spawns even if
# conf-mapped, in every mode. LOG OFF and SHUT DOWN are
# lifecycle-exclusive: whichever confirm runs first disarms
# the session, the second refuses no-session-armed.
#
# Shutdown semantics exact, fail closed, spawns nothing on the
# host in every outcome: the request is session+user bound --
# user from $RT_PROFILE_USER (required; unset/empty =
# shutdown-refused reason=no-profile-user, set-but-bad --
# over 64 bytes, control char, backslash, quote, leading/
# trailing space -- = bad-profile-user), session from
# $RT_SHUTDOWN_SESSION (default 1; non-numeric/over 9999 =
# bad-session, 0 = session-zero: session 0 is services-only,
# no session-0 fallback, ever), force from $RT_SHUTDOWN_FORCE
# (unset/0 = 0, 1 = 1, anything else = bad-force; force is
# ExitWindowsEx EWX_SHUTDOWN|EWX_FORCE shape, opt-in only,
# never widens who may shut down). No menu-apps.conf mapping is consulted;
# --shutdown takes no arguments (any = shutdown-refused
# reason=unexpected-args exit 2). Confirm sends the request
# to the logon authority over seat svc84 via the seat-session
# client ($SEAT_SESSION_BIN, else
# ../vmci-seat/target/{release,debug}/seat-session, else
# PATH) at $RT_NK_SEAT_TCP: the answerer (nk-logon stub arm,
# same state svc82 armed) accepts only the exact armed
# session+user. Accepted = status=shutdown-requested
# session=N user='<u>' force=F established=0 spawned=0 exit
# 0 -- established stays 0, membrane exact: the stub accepted
# and disarmed, no NK guest session was shut down and
# nothing was powered off. Answerer
# refusal = status=shutdown-refused reason=no-session-armed /
# wrong-session / wrong-user / session-zero / no-user /
# bad-user / seat-refused, exit 2, session still up, nothing
# spawned. No seat address, no client, unreachable seat, or
# a malformed reply = status=no-seat exit 6, nothing spawned,
# never a fake shutdown, and nothing is powered off in
# any outcome. The guest C answerer now speaks svc84 in
# the same recorded svc82 state (membrane,
# established=false, guest run unproven, powers nothing
# off).
#
# stdio-drain (svc40 poll + svc43 wait) records the real exit
# code and proves reaping.
# Membrane: container/scripted input, not PC, not fully built.
set -u
cd "$(dirname "$0")"

blen() { printf '%s' "$1" | wc -c | tr -d ' '; }
find_lx_direct() {
  if [ -n "${LX_DIRECT_BIN:-}" ]; then printf '%s' "$LX_DIRECT_BIN"; return; fi
  for cand in ../../lx-direct/target/release/lx-direct ../../lx-direct/target/debug/lx-direct; do
    if [ -x "$cand" ]; then printf '%s' "$cand"; return; fi
  done
  command -v lx-direct 2>/dev/null || true
}
has_control() {
  case "$1" in *'
'*) return 0 ;; esac
  printf '%s' "$1" | LC_ALL=C grep -q '[[:cntrl:]]'
}
lower_ascii() { printf '%s' "$1" | tr 'A-Z' 'a-z'; }

# Programs discovery (header). Records are tab-joined
# lower-rel / priority / display-rel / guest-lnk-path /
# mtime lines (mtime only read for Recent, else 0);
# display names carry no tab/control/backslash (excluded in
# the walk), so the join is exact.
PROG_TAB=$(printf '\t')
PROG_RECORDS=""; PROG_SKIPPED=0; PROG_CANDIDATES=0
PROG_ENTRIES=""; PROG_COUNT=0; PROG_ROOT_P=""
walk_programs() {
  # $1 canonical host dir, $2 rel prefix ("" or "A/B/"),
  # $3 depth below source root, $4 priority, $5 guest prefix.
  # Positional params are per-call; p/name are reassigned each
  # iteration, so recursion clobbering them is harmless.
  for p in "$1"/* "$1"/.[!.]* "$1"/..?*; do
    [ -e "$p" ] || [ -L "$p" ] || continue
    name=${p##*/}
    if [ -L "$p" ]; then
      # Symlinked .lnk / directory: never followed out of (or
      # within) the root; counted, never silent.
      if [ "$DISC_KIND" = settings ]; then
        # Settings: only a symlinked applet counts; other
        # System32 symlinks are system structure, ignored.
        case "$name" in
          *.[Cc][Pp][Ll]) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;;
        esac
      elif [ "$DISC_KIND" = help ]; then
        # Help: only a symlinked topic counts; other
        # Help symlinks are system structure, ignored.
        case "$name" in
          *.[Cc][Hh][Mm]) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;;
        esac
      elif [ "$DISC_KIND" = documents ] || [ "$DISC_KIND" = pictures ] || [ "$DISC_KIND" = music ] || [ "$DISC_KIND" = videos ] || [ "$DISC_KIND" = downloads ]; then
        # Documents/Pictures/Music/Videos/Downloads: any symlink is an
        # unopenable entry, counted, never followed
        # (header limit).
        PROG_SKIPPED=$((PROG_SKIPPED+1))
      else
        case "$name" in
          *.[Ll][Nn][Kk]) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;;
          *) [ -d "$p" ] && PROG_SKIPPED=$((PROG_SKIPPED+1)) ;;
        esac
      fi
      continue
    fi
    if [ -d "$p" ]; then
      # Settings/Help: System32/Help subfolders are system
      # structure, ignored and not counted; a .cpl/.chm
      # inside one is not discovered (flat, header limit).
      if [ "$DISC_KIND" = settings ] || [ "$DISC_KIND" = help ]; then continue; fi
      # Desktop is flat: a subfolder is a folder icon (out
      # of scope), never descended, counted once in skipped.
      if [ "$DISC_KIND" = desktop ] || [ "$DISC_KIND" = pinned ] || [ "$DISC_KIND" = start-pinned ] || [ "$DISC_KIND" = recent ] || [ "$DISC_KIND" = documents ] || [ "$DISC_KIND" = pictures ] || [ "$DISC_KIND" = music ] || [ "$DISC_KIND" = videos ] || [ "$DISC_KIND" = downloads ]; then
        PROG_SKIPPED=$((PROG_SKIPPED+1)); continue
      fi
      if has_control "$name"; then PROG_SKIPPED=$((PROG_SKIPPED+1)); continue; fi
      case "$name" in *\\*) PROG_SKIPPED=$((PROG_SKIPPED+1)); continue ;; esac
      if [ $(($3 + 1)) -gt 4 ]; then PROG_SKIPPED=$((PROG_SKIPPED+1)); continue; fi
      walk_programs "$p" "$2$name/" $(($3 + 1)) "$4" "$5"
      continue
    fi
    if [ ! -f "$p" ]; then
      if [ "$DISC_KIND" = documents ] || [ "$DISC_KIND" = pictures ] || [ "$DISC_KIND" = music ] || [ "$DISC_KIND" = videos ] || [ "$DISC_KIND" = downloads ]; then
        PROG_SKIPPED=$((PROG_SKIPPED+1))
      elif [ "$DISC_KIND" = settings ]; then
        case "$name" in *.[Cc][Pp][Ll]) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;; esac
      elif [ "$DISC_KIND" = help ]; then
        case "$name" in *.[Cc][Hh][Mm]) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;; esac
      else
        case "$name" in *.[Ll][Nn][Kk]) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;; esac
      fi
      continue
    fi
    ext_ok=0
    if [ "$DISC_KIND" = settings ]; then
      case "$name" in *.[Cc][Pp][Ll]) ext_ok=1 ;; esac
    elif [ "$DISC_KIND" = help ]; then
      case "$name" in *.[Cc][Hh][Mm]) ext_ok=1 ;; esac
    else
      case "$name" in *.[Ll][Nn][Kk]) ext_ok=1 ;; esac
    fi
    if [ "$ext_ok" = 0 ]; then
        # Documents/Pictures/Music/Videos/Downloads: a regular
        # document/picture/music/video/downloaded file has no fenced association
        # opener yet; counted in skipped, never opened
        # or faked (header limit). Other kinds ignore
        # non-shortcut files as before.
        { [ "$DISC_KIND" = documents ] || [ "$DISC_KIND" = pictures ] || [ "$DISC_KIND" = music ] || [ "$DISC_KIND" = videos ] || [ "$DISC_KIND" = downloads ]; } && PROG_SKIPPED=$((PROG_SKIPPED+1))
        continue
    fi
    base=${name%????}
    rel=$2$base
    if [ -z "$base" ] || has_control "$rel"; then
      PROG_SKIPPED=$((PROG_SKIPPED+1)); continue
    fi
    case "$rel" in *\\*) PROG_SKIPPED=$((PROG_SKIPPED+1)); continue ;; esac
    if [ "$(blen "$rel")" -gt 160 ]; then PROG_SKIPPED=$((PROG_SKIPPED+1)); continue; fi
    if [ "$DISC_KIND" = settings ]; then
      # Applet filename is one seat argv field (<=120
      # bytes), so a display name over 116 is excluded
      # counted, never truncated to fit. The record's
      # guest field carries the exact applet filename.
      if [ "$(blen "$rel")" -gt 116 ]; then PROG_SKIPPED=$((PROG_SKIPPED+1)); continue; fi
      guest=$name
    elif [ "$DISC_KIND" = help ]; then
      # Guest topic path C:\Windows\Help\<name>.chm is
      # one seat argv field (<=120 bytes), so a display
      # name over 100 is excluded counted, never
      # truncated to fit. The record's guest field
      # carries the exact topic filename.
      if [ "$(blen "$rel")" -gt 100 ]; then PROG_SKIPPED=$((PROG_SKIPPED+1)); continue; fi
      guest=$name
    else
      guest="$5\\$(printf '%s' "$2$name" | tr '/' '\\')"
      if [ "$(blen "$guest")" -gt 160 ]; then PROG_SKIPPED=$((PROG_SKIPPED+1)); continue; fi
    fi
    # Recent order is .lnk mtime descending (header); an
    # unreadable/non-numeric mtime excludes the entry
    # counted in skipped, never a guessed position.
    mtime=0
    if [ "$DISC_KIND" = recent ]; then
      mtime=$(stat -c %Y "$p" 2>/dev/null)
      case "$mtime" in
        ""|*[!0-9-]*) PROG_SKIPPED=$((PROG_SKIPPED+1)); continue ;;
      esac
    fi
    PROG_CANDIDATES=$((PROG_CANDIDATES+1))
    PROG_RECORDS="$PROG_RECORDS$(lower_ascii "$rel")$PROG_TAB$4$PROG_TAB$rel$PROG_TAB$guest$PROG_TAB$mtime
"
  done
}
scan_programs_source() {
  # $1 host path, $2 guest prefix, $3 priority. Missing folder
  # contributes nothing; a source resolving outside the
  # create root counts once in skipped and contributes
  # nothing; a non-directory in its place counts once too.
  if [ -e "$1" ] || [ -L "$1" ]; then
    if [ ! -d "$1" ]; then PROG_SKIPPED=$((PROG_SKIPPED+1)); return; fi
    canon=$(cd "$1" 2>/dev/null && pwd -P)
    case "$canon" in
      "$PROG_ROOT_P"|"$PROG_ROOT_P"/*) walk_programs "$canon" "" 0 "$3" "$2" ;;
      *) PROG_SKIPPED=$((PROG_SKIPPED+1)) ;;
    esac
  fi
}
DISC_KIND=programs
DISC_REFUSED_KIND=""
discover_entries() {
  # Reset per call so Search can reuse this discovery for
  # each profile source in turn; single-source modes call
  # it once, exactly as before. DISC_REFUSED_KIND lets
  # Search refuse whole under search-refused while keeping
  # the exact reason (no-create-root/bad-profile-user/
  # too-many-entries) of the source that refused.
  PROG_RECORDS=""; PROG_SKIPPED=0; PROG_CANDIDATES=0
  PROG_ENTRIES=""; PROG_COUNT=0
  if [ -z "${RT_LX_CREATE_ROOT:-}" ]; then
    echo "menu-launch status=${DISC_REFUSED_KIND:-$DISC_KIND}-refused reason=no-create-root spawned=0"; exit 2
  fi
  PROG_ROOT_P=$(cd "$RT_LX_CREATE_ROOT" 2>/dev/null && pwd -P)
  if [ -z "$PROG_ROOT_P" ]; then
    echo "menu-launch status=${DISC_REFUSED_KIND:-$DISC_KIND}-refused reason=no-create-root spawned=0"; exit 2
  fi
  if [ "$DISC_KIND" = settings ]; then
    scan_programs_source \
      "$PROG_ROOT_P/Windows/System32" \
      'C:\Windows\System32' 1
  elif [ "$DISC_KIND" = help ]; then
    scan_programs_source \
      "$PROG_ROOT_P/Windows/Help" \
      'C:\Windows\Help' 1
  elif [ "${RT_PROFILE_USER+x}" = x ]; then
    u=$RT_PROFILE_USER
    bad_user=0
    if [ -z "$u" ] || [ "$(blen "$u")" -gt 64 ] || has_control "$u"; then bad_user=1; fi
    case "$u" in
      ""|"."|".."|*/*|*\\*|*:*|*\**|*\?*|*'"'*|*'<'*|*'>'*|*'|'*|*'.'|*' '|' '*|'.'*)
        bad_user=1 ;;
    esac
    upper_u=$(printf '%s' "$u" | tr 'a-z' 'A-Z')
    case "${upper_u%%.*}" in
      CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9]) bad_user=1 ;;
    esac
    if [ "$bad_user" = 1 ]; then
      echo "menu-launch status=${DISC_REFUSED_KIND:-$DISC_KIND}-refused reason=bad-profile-user spawned=0"; exit 2
    fi
    if [ "$DISC_KIND" = desktop ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/Desktop" \
        "C:\\Users\\$u\\Desktop" 1
    elif [ "$DISC_KIND" = pinned ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/AppData/Roaming/Microsoft/Internet Explorer/Quick Launch/User Pinned/TaskBar" \
        "C:\\Users\\$u\\AppData\\Roaming\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar" 1
    elif [ "$DISC_KIND" = start-pinned ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/AppData/Roaming/Microsoft/Internet Explorer/Quick Launch/User Pinned/StartMenu" \
        "C:\\Users\\$u\\AppData\\Roaming\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\StartMenu" 1
    elif [ "$DISC_KIND" = recent ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/AppData/Roaming/Microsoft/Windows/Recent" \
        "C:\\Users\\$u\\AppData\\Roaming\\Microsoft\\Windows\\Recent" 1
    elif [ "$DISC_KIND" = documents ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/Documents" \
        "C:\\Users\\$u\\Documents" 1
    elif [ "$DISC_KIND" = pictures ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/Pictures" \
        "C:\\Users\\$u\\Pictures" 1
    elif [ "$DISC_KIND" = music ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/Music" \
        "C:\\Users\\$u\\Music" 1
    elif [ "$DISC_KIND" = videos ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/Videos" \
        "C:\\Users\\$u\\Videos" 1
    elif [ "$DISC_KIND" = downloads ]; then
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/Downloads" \
        "C:\\Users\\$u\\Downloads" 1
    else
      scan_programs_source \
        "$PROG_ROOT_P/Users/$u/AppData/Roaming/Microsoft/Windows/Start Menu/Programs" \
        "C:\\Users\\$u\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs" 1
    fi
  fi
  if [ "$DISC_KIND" = desktop ]; then
    scan_programs_source \
      "$PROG_ROOT_P/Users/Public/Desktop" \
      'C:\Users\Public\Desktop' 2
  elif [ "$DISC_KIND" = pinned ] || [ "$DISC_KIND" = start-pinned ] || [ "$DISC_KIND" = recent ] || [ "$DISC_KIND" = documents ] || [ "$DISC_KIND" = pictures ] || [ "$DISC_KIND" = music ] || [ "$DISC_KIND" = videos ] || [ "$DISC_KIND" = downloads ] || [ "$DISC_KIND" = settings ] || [ "$DISC_KIND" = help ]; then
    : # per-user/system only; no all-users/Public pinned/recent/documents/pictures/music/videos/downloads/settings/help source
  else
    scan_programs_source \
      "$PROG_ROOT_P/ProgramData/Microsoft/Windows/Start Menu/Programs" \
      'C:\ProgramData\Microsoft\Windows\Start Menu\Programs' 2
    scan_programs_source \
      "$PROG_ROOT_P/Users/Public/Start Menu/Programs" \
      'C:\Users\Public\Start Menu\Programs' 3
  fi
  if [ "$PROG_CANDIDATES" -gt 256 ]; then
    echo "menu-launch status=${DISC_REFUSED_KIND:-$DISC_KIND}-refused reason=too-many-entries limit=256 discovered=$PROG_CANDIDATES skipped=$PROG_SKIPPED spawned=0"
    exit 2
  fi
  if [ -n "$PROG_RECORDS" ]; then
    # Sort by lower-rel, then priority (shadowing), then exact
    # display; keep the first record per lower-rel. Recent
    # instead sorts mtime descending (most recent first, as
    # Windows shows it), lower-rel then exact display as the
    # deterministic tiebreak; the dedup then keeps the most
    # recent of any case-variant duplicate name.
    if [ "$DISC_KIND" = recent ]; then
      PROG_ENTRIES=$(printf '%s' "$PROG_RECORDS" \
        | LC_ALL=C sort -t "$PROG_TAB" -k5,5nr -k1,1 -k3,3 \
        | awk -F "$PROG_TAB" '!seen[$1]++')
    else
      PROG_ENTRIES=$(printf '%s' "$PROG_RECORDS" \
        | LC_ALL=C sort -t "$PROG_TAB" -k1,1 -k2,2n -k3,3 \
        | awk -F "$PROG_TAB" '!seen[$1]++')
    fi
    PROG_COUNT=$(printf '%s\n' "$PROG_ENTRIES" | grep -c '')
  fi
}

# Search query validation exact (header): trim spaces;
# empty after trim is the empty query (listed count=0 for
# --list-search, refused for --search-item); control
# chars / over 160 bytes refuse whole. Sets SEARCH_QUERY
# (trimmed) and SEARCH_QUERY_LOWER.
SEARCH_QUERY=""; SEARCH_QUERY_LOWER=""
validate_search_query() {
  SEARCH_QUERY=$1
  while case "$SEARCH_QUERY" in ' '*) true ;; *) false ;; esac; do
    SEARCH_QUERY=${SEARCH_QUERY# }
  done
  while case "$SEARCH_QUERY" in *' ') true ;; *) false ;; esac; do
    SEARCH_QUERY=${SEARCH_QUERY% }
  done
  if has_control "$SEARCH_QUERY"; then
    echo "menu-launch status=search-refused reason=bad-query spawned=0"; exit 2
  fi
  if [ "$(blen "$SEARCH_QUERY")" -gt 160 ]; then
    echo "menu-launch status=search-refused reason=query-too-long spawned=0"; exit 2
  fi
  SEARCH_QUERY_LOWER=$(lower_ascii "$SEARCH_QUERY")
}

MODE=item
PROG_FIELD=""
SEARCH_MODE=0
RUN_SET=0
RUN_COMMAND=""
case "${1:-}" in
--list-programs|--list-desktop|--list-pinned|--list-start-pinned|--list-recent|--list-documents|--list-pictures|--list-music|--list-videos|--list-downloads|--list-settings|--list-help)
  [ "$1" = --list-desktop ] && DISC_KIND=desktop
  [ "$1" = --list-pinned ] && DISC_KIND=pinned
  [ "$1" = --list-start-pinned ] && DISC_KIND=start-pinned
  [ "$1" = --list-recent ] && DISC_KIND=recent
  [ "$1" = --list-documents ] && DISC_KIND=documents
  [ "$1" = --list-pictures ] && DISC_KIND=pictures
  [ "$1" = --list-music ] && DISC_KIND=music
  [ "$1" = --list-videos ] && DISC_KIND=videos
  [ "$1" = --list-downloads ] && DISC_KIND=downloads
  [ "$1" = --list-settings ] && DISC_KIND=settings
  [ "$1" = --list-help ] && DISC_KIND=help
  if [ $# -ne 1 ]; then
    echo "menu-launch status=$DISC_KIND-refused reason=unexpected-args spawned=0"; exit 2
  fi
  discover_entries
  if [ -n "$PROG_ENTRIES" ]; then printf '%s\n' "$PROG_ENTRIES" | cut -f3; fi
  echo "menu-launch status=$DISC_KIND-listed count=$PROG_COUNT skipped=$PROG_SKIPPED spawned=0"
  exit 0 ;;
--list-search)
  if [ $# -ne 2 ]; then
    echo "menu-launch status=search-refused reason=missing-query spawned=0"; exit 2
  fi
  validate_search_query "$2"
  if [ -z "$SEARCH_QUERY" ]; then
    echo "menu-launch status=search-listed count=0 skipped=0 spawned=0"
    exit 0
  fi
  SEARCH_ENTRIES=""; SEARCH_COUNT=0; SEARCH_SKIPPED=0
  DISC_REFUSED_KIND=search
  for src in programs desktop pinned start-pinned recent documents pictures music videos downloads; do
    DISC_KIND=$src
    discover_entries
    SEARCH_SKIPPED=$((SEARCH_SKIPPED + PROG_SKIPPED))
    if [ -n "$PROG_ENTRIES" ]; then
      # $1 of each record is the ASCII-lowered display;
      # substring test exact, query via ENVIRON so
      # backslash/quote/$() bytes are inert data.
      hits=$(printf '%s\n' "$PROG_ENTRIES" \
        | RT_SEARCH_Q="$SEARCH_QUERY_LOWER" awk -F "$PROG_TAB" \
            'index($1, ENVIRON["RT_SEARCH_Q"]) { print $3 }')
      if [ -n "$hits" ]; then
        n=$(printf '%s\n' "$hits" | grep -c '')
        SEARCH_COUNT=$((SEARCH_COUNT + n))
        SEARCH_ENTRIES="$SEARCH_ENTRIES$(printf '%s\n' "$hits" \
          | awk -v src="$src" '{ print src "\t" $0 }')
"
      fi
    fi
  done
  if [ "$SEARCH_COUNT" -gt 256 ]; then
    echo "menu-launch status=search-refused reason=too-many-entries limit=256 discovered=$SEARCH_COUNT skipped=$SEARCH_SKIPPED spawned=0"
    exit 2
  fi
  if [ -n "$SEARCH_ENTRIES" ]; then printf '%s' "$SEARCH_ENTRIES"; fi
  echo "menu-launch status=search-listed count=$SEARCH_COUNT skipped=$SEARCH_SKIPPED spawned=0"
  exit 0 ;;
--program|--desktop-item|--pinned-item|--start-pinned-item|--recent-item|--documents-item|--pictures-item|--music-item|--videos-item|--downloads-item|--settings-item|--help-item|--search-item)
  MODE=program
  [ "$1" = --desktop-item ] && DISC_KIND=desktop
  [ "$1" = --pinned-item ] && DISC_KIND=pinned
  [ "$1" = --start-pinned-item ] && DISC_KIND=start-pinned
  [ "$1" = --recent-item ] && DISC_KIND=recent
  [ "$1" = --documents-item ] && DISC_KIND=documents
  [ "$1" = --pictures-item ] && DISC_KIND=pictures
  [ "$1" = --music-item ] && DISC_KIND=music
  [ "$1" = --videos-item ] && DISC_KIND=videos
  [ "$1" = --downloads-item ] && DISC_KIND=downloads
  [ "$1" = --settings-item ] && DISC_KIND=settings
  [ "$1" = --help-item ] && DISC_KIND=help
  if [ "$1" = --search-item ]; then
    # --search-item '<query>' '<source>' '<name>' [-- args]
    # Query/source validated exact here; the name then goes
    # through the same validation/discovery/match below as
    # that source's own item mode, plus the query-match
    # re-check after the match.
    SEARCH_MODE=1
    if [ $# -lt 4 ]; then
      echo "menu-launch status=search-refused reason=missing-search-args spawned=0"; exit 2
    fi
    validate_search_query "$2"
    if [ -z "$SEARCH_QUERY" ]; then
      echo "menu-launch status=search-refused reason=empty-query spawned=0"; exit 2
    fi
    case "$3" in
      programs|desktop|pinned|start-pinned|recent|documents|pictures|music|videos|downloads)
        DISC_KIND=$3 ;;
      *)
        echo "menu-launch status=search-refused reason=bad-search-source spawned=0"; exit 2 ;;
    esac
    SEARCH_SOURCE=$3
    # Drop the flag+query+source, keep '<name>' [-- args]
    # in the exact shape the shared path below expects.
    shift 3
    set -- --search-item "$@"
  fi
  if [ $# -lt 2 ]; then
    if [ "$DISC_KIND" = desktop ]; then
      echo "menu-launch status=desktop-refused reason=missing-desktop-name spawned=0"
    elif [ "$DISC_KIND" = pinned ]; then
      echo "menu-launch status=pinned-refused reason=missing-pinned-name spawned=0"
    elif [ "$DISC_KIND" = start-pinned ]; then
      echo "menu-launch status=start-pinned-refused reason=missing-start-pinned-name spawned=0"
    elif [ "$DISC_KIND" = recent ]; then
      echo "menu-launch status=recent-refused reason=missing-recent-name spawned=0"
    elif [ "$DISC_KIND" = documents ]; then
      echo "menu-launch status=documents-refused reason=missing-documents-name spawned=0"
    elif [ "$DISC_KIND" = pictures ]; then
      echo "menu-launch status=pictures-refused reason=missing-pictures-name spawned=0"
    elif [ "$DISC_KIND" = music ]; then
      echo "menu-launch status=music-refused reason=missing-music-name spawned=0"
    elif [ "$DISC_KIND" = videos ]; then
      echo "menu-launch status=videos-refused reason=missing-videos-name spawned=0"
    elif [ "$DISC_KIND" = downloads ]; then
      echo "menu-launch status=downloads-refused reason=missing-downloads-name spawned=0"
    elif [ "$DISC_KIND" = settings ]; then
      echo "menu-launch status=settings-refused reason=missing-settings-name spawned=0"
    elif [ "$DISC_KIND" = help ]; then
      echo "menu-launch status=help-refused reason=missing-help-name spawned=0"
    else
      echo "menu-launch status=programs-refused reason=missing-program-name spawned=0"
    fi
    exit 2
  fi
  PROG_INPUT=$2; shift 2
  if [ $# -gt 0 ]; then
    if [ "$1" = "--" ]; then shift; else
      echo "menu-launch status=$DISC_KIND-refused reason=unexpected-args spawned=0"; exit 2
    fi
  fi
  # Remaining "$@" are child args, appended after the
  # shortcut arguments by the shared launch path below.
  PROG_REL=$(printf '%s' "$PROG_INPUT" | tr '\\' '/')
  if [ "$DISC_KIND" = settings ]; then
    case "$PROG_REL" in *.[Cc][Pp][Ll]) PROG_REL=${PROG_REL%????} ;; esac
  elif [ "$DISC_KIND" = help ]; then
    case "$PROG_REL" in *.[Cc][Hh][Mm]) PROG_REL=${PROG_REL%????} ;; esac
  else
    case "$PROG_REL" in *.[Ll][Nn][Kk]) PROG_REL=${PROG_REL%????} ;; esac
  fi
  prog_bad=""
  if has_control "$PROG_INPUT"; then prog_bad=control-char
  elif [ -z "$PROG_REL" ]; then prog_bad=empty
  elif [ "$(blen "$PROG_REL")" -gt 160 ]; then prog_bad=too-long
  else
    case "$PROG_REL" in
      /*|[A-Za-z]:*) prog_bad=absolute ;;
      *:*|*'./'*|*' /'*|*'.'|*' ') prog_bad=bad-component ;;
      *//*|*/) prog_bad=empty-component ;;
    esac
    case "/$PROG_REL/" in
      */../*) prog_bad=escapes-root ;;
      */./*) [ -z "$prog_bad" ] && prog_bad=bad-component ;;
    esac
    if [ -z "$prog_bad" ]; then
      slashes=$(printf '%s' "$PROG_REL" | tr -cd '/' | wc -c | tr -d ' ')
      if [ "$DISC_KIND" = desktop ] || [ "$DISC_KIND" = pinned ] || [ "$DISC_KIND" = start-pinned ] || [ "$DISC_KIND" = recent ] || [ "$DISC_KIND" = documents ] || [ "$DISC_KIND" = pictures ] || [ "$DISC_KIND" = music ] || [ "$DISC_KIND" = videos ] || [ "$DISC_KIND" = downloads ] || [ "$DISC_KIND" = settings ] || [ "$DISC_KIND" = help ]; then
        # Flat: any separator is a path, not a desktop/pinned/recent/documents/pictures/music/videos/downloads/settings/help name.
        [ "$slashes" -gt 0 ] && prog_bad=bad-component
      else
        [ "$slashes" -gt 4 ] && prog_bad=too-deep
      fi
    fi
  fi
  if [ -n "$prog_bad" ]; then
    if [ "$SEARCH_MODE" = 1 ]; then
      echo "menu-launch status=bad-search-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = desktop ]; then
      echo "menu-launch status=bad-desktop-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = pinned ]; then
      echo "menu-launch status=bad-pinned-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = start-pinned ]; then
      echo "menu-launch status=bad-start-pinned-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = recent ]; then
      echo "menu-launch status=bad-recent-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = documents ]; then
      echo "menu-launch status=bad-documents-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = pictures ]; then
      echo "menu-launch status=bad-pictures-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = music ]; then
      echo "menu-launch status=bad-music-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = videos ]; then
      echo "menu-launch status=bad-videos-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = downloads ]; then
      echo "menu-launch status=bad-downloads-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = settings ]; then
      echo "menu-launch status=bad-settings-name reason=$prog_bad spawned=0"
    elif [ "$DISC_KIND" = help ]; then
      echo "menu-launch status=bad-help-name reason=$prog_bad spawned=0"
    else
      echo "menu-launch status=bad-program-name reason=$prog_bad spawned=0"
    fi
    exit 2
  fi
  discover_entries
  MATCH=$(printf '%s\n' "$PROG_ENTRIES" \
    | awk -F "$PROG_TAB" -v want="$(lower_ascii "$PROG_REL")" \
        '$1 == want { print; exit }')
  if [ "$SEARCH_MODE" = 1 ] && [ -n "$MATCH" ]; then
    # Still discovered in that source is not enough: the
    # exact display must still match the query, else the
    # selection is not a search result and spawns nothing.
    match_lower=$(printf '%s' "$MATCH" | cut -f1)
    case "$match_lower" in
      *"$SEARCH_QUERY_LOWER"*) ;;
      *) MATCH="" ;;
    esac
  fi
  if [ -z "$MATCH" ]; then
    if [ "$SEARCH_MODE" = 1 ]; then
      echo "menu-launch status=unknown-search-item search='$PROG_REL' source='$SEARCH_SOURCE' spawned=0"
    elif [ "$DISC_KIND" = desktop ]; then
      echo "menu-launch status=unknown-desktop-item desktop='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = pinned ]; then
      echo "menu-launch status=unknown-pinned-item pinned='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = start-pinned ]; then
      echo "menu-launch status=unknown-start-pinned-item start-pinned='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = recent ]; then
      echo "menu-launch status=unknown-recent-item recent='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = documents ]; then
      echo "menu-launch status=unknown-documents-item documents='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = pictures ]; then
      echo "menu-launch status=unknown-pictures-item pictures='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = music ]; then
      echo "menu-launch status=unknown-music-item music='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = videos ]; then
      echo "menu-launch status=unknown-videos-item videos='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = downloads ]; then
      echo "menu-launch status=unknown-downloads-item downloads='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = settings ]; then
      echo "menu-launch status=unknown-settings-item settings='$PROG_REL' spawned=0"
    elif [ "$DISC_KIND" = help ]; then
      echo "menu-launch status=unknown-help-item help='$PROG_REL' spawned=0"
    else
      echo "menu-launch status=unknown-program program='$PROG_REL' spawned=0"
    fi
    exit 2
  fi
  PROG_DISPLAY=$(printf '%s' "$MATCH" | cut -f3)
  EXE=$(printf '%s' "$MATCH" | cut -f4)
  if [ "$SEARCH_MODE" = 1 ]; then
    PROG_FIELD=" search='$PROG_DISPLAY' source='$SEARCH_SOURCE'"
    NORM=SEARCH
  elif [ "$DISC_KIND" = desktop ]; then
    PROG_FIELD=" desktop='$PROG_DISPLAY'"
    NORM=DESKTOP
  elif [ "$DISC_KIND" = pinned ]; then
    PROG_FIELD=" pinned='$PROG_DISPLAY'"
    NORM=PINNED
  elif [ "$DISC_KIND" = start-pinned ]; then
    PROG_FIELD=" start-pinned='$PROG_DISPLAY'"
    NORM=START-PINNED
  elif [ "$DISC_KIND" = recent ]; then
    PROG_FIELD=" recent='$PROG_DISPLAY'"
    NORM=RECENT
  elif [ "$DISC_KIND" = documents ]; then
    PROG_FIELD=" documents='$PROG_DISPLAY'"
    NORM=DOCUMENTS
  elif [ "$DISC_KIND" = pictures ]; then
    PROG_FIELD=" pictures='$PROG_DISPLAY'"
    NORM=PICTURES
  elif [ "$DISC_KIND" = music ]; then
    PROG_FIELD=" music='$PROG_DISPLAY'"
    NORM=MUSIC
  elif [ "$DISC_KIND" = videos ]; then
    PROG_FIELD=" videos='$PROG_DISPLAY'"
    NORM=VIDEOS
  elif [ "$DISC_KIND" = downloads ]; then
    PROG_FIELD=" downloads='$PROG_DISPLAY'"
    NORM=DOWNLOADS
  elif [ "$DISC_KIND" = settings ]; then
    PROG_FIELD=" settings='$PROG_DISPLAY'"
    NORM=SETTINGS
  elif [ "$DISC_KIND" = help ]; then
    PROG_FIELD=" help='$PROG_DISPLAY'"
    NORM=HELP
  else
    PROG_FIELD=" program='$PROG_DISPLAY'"
    NORM=PROGRAMS
  fi
  RAW_CWD=""
  if [ "$DISC_KIND" = settings ]; then
    # $EXE currently carries the exact discovered applet
    # filename (record guest field). Windows launch shape
    # (header): rundll32.exe shell32.dll,Control_RunDLL
    # <applet>.cpl -- two exact argv fields, CLI args
    # append after them in the shared path below.
    PROFILE_ARGS="shell32.dll,Control_RunDLL
$EXE"
    PROFILE_N=2
    EXE=rundll32.exe
  elif [ "$DISC_KIND" = help ]; then
    # $EXE currently carries the exact discovered topic
    # filename (record guest field). Windows .chm
    # association shape (header): hh.exe with the guest
    # topic path as one exact argv field, CLI args
    # append after it in the shared path below.
    PROFILE_ARGS="C:\\Windows\\Help\\$EXE"
    PROFILE_N=1
    EXE=hh.exe
  else
    PROFILE_ARGS=""; PROFILE_N=0
  fi
  ;;
--list-run)
  if [ $# -lt 2 ]; then
    echo "menu-launch status=run-refused reason=missing-command spawned=0"; exit 2
  fi
  if [ $# -gt 2 ]; then
    echo "menu-launch status=run-refused reason=unexpected-args spawned=0"; exit 2
  fi
  MODE=list-run
  RUN_COMMAND=$2
  set --
  ;;
--run-item)
  if [ $# -lt 2 ]; then
    echo "menu-launch status=run-refused reason=missing-command spawned=0"; exit 2
  fi
  MODE=run
  RUN_COMMAND=$2; shift 2
  if [ $# -gt 0 ]; then
    if [ "$1" = "--" ]; then shift; else
      echo "menu-launch status=run-refused reason=unexpected-args spawned=0"; exit 2
    fi
  fi
  # Remaining "$@" are child args, appended after the
  # command arguments by the shared launch path below.
  ;;
--list-shell-taskbar)
  if [ $# -gt 1 ]; then
    echo "menu-launch status=shell-taskbar-refused reason=unexpected-args spawned=0"; exit 2
  fi
  MODE=list-shell-taskbar
  set --
  ;;
--shell-window-click|--shell-tray-click)
  if [ $# -ne 2 ]; then
    echo "menu-launch status=shell-click-refused reason=missing-id spawned=0"; exit 2
  fi
  if [ "$1" = --shell-window-click ]; then MODE=shell-window-click; else MODE=shell-tray-click; fi
  SHELL_ID=$2
  set --
  ;;
--list-logoff)
  if [ $# -gt 1 ]; then
    echo "menu-launch status=logoff-refused reason=unexpected-args spawned=0"; exit 2
  fi
  MODE=list-logoff
  set --
  ;;
--logoff)
  if [ $# -gt 1 ]; then
    echo "menu-launch status=logoff-refused reason=unexpected-args spawned=0"; exit 2
  fi
  MODE=logoff
  set --
  ;;
--list-shutdown)
  if [ $# -gt 1 ]; then
    echo "menu-launch status=shutdown-refused reason=unexpected-args spawned=0"; exit 2
  fi
  MODE=list-shutdown
  set --
  ;;
--shutdown)
  if [ $# -gt 1 ]; then
    echo "menu-launch status=shutdown-refused reason=unexpected-args spawned=0"; exit 2
  fi
  MODE=shutdown
  set --
  ;;
*)
  LABEL=${1:-}
  if [ $# -gt 0 ]; then shift; fi
  if [ "${1:-}" = "--" ]; then shift; fi
  # Remaining "$@" are child args, passed through seat svc5.
  # Normalize: uppercase, squeeze whitespace, trim.
  NORM=$(printf '%s' "$LABEL" | tr 'a-z' 'A-Z' | tr -s ' \t' ' ' | sed 's/^ //; s/ $//')
  case "$NORM" in
    PROGRAMS|DOCUMENTS|PICTURES|MUSIC|VIDEOS|DOWNLOADS|SETTINGS|SEARCH|HELP|RUN|"LOG OFF"|"SHUT DOWN") ;;
    *) echo "menu-launch status=unknown-item item='$LABEL' spawned=0"; exit 2 ;;
  esac
  case "$NORM" in
    "LOG OFF"|"SHUT DOWN")
      echo "menu-launch status=intent-only item='$NORM' reason=non-launch-item spawned=0"
      exit 0 ;;
  esac
  ;;
esac

if [ "$MODE" = item ]; then
APPS=""
if [ -n "${RT_MENU_APPS:-}" ]; then
  APPS=$RT_MENU_APPS
elif [ -n "${RT_STATE_DIR:-}" ] && [ -f "$RT_STATE_DIR/menu-apps.conf" ]; then
  APPS=$RT_STATE_DIR/menu-apps.conf
elif [ -f ./menu-apps.conf ]; then
  APPS=./menu-apps.conf
fi
RAW=""
RAW_CWD=""
if [ -n "$APPS" ]; then
  [ -f "$APPS" ] || { echo "menu-launch status=bad-mapping item='$NORM' reason=apps-file-missing spawned=0"; exit 2; }
  # A NUL anywhere in the profile file is malformed config;
  # refuse whole rather than parse around it.
  if ! tr -d '\000' < "$APPS" | cmp -s - "$APPS"; then
    echo "menu-launch status=bad-mapping item='$NORM' reason=nul-in-mapping spawned=0"; exit 2
  fi
  # Split on the FIRST = only: profile args may carry = themselves.
  # First matching line wins. $2 is a marker prefix printed
  # before the value so a present-but-empty directive is
  # distinguishable from an absent one after $(...) trimming.
  lookup() {
    awk -v want="$1" -v mark="${2:-}" '
      /^[[:space:]]*#/ { next }
      {
        eq = index($0, "="); if (!eq) next
        k = substr($0, 1, eq - 1)
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", k); k = toupper(k)
        if (k == want) {
          v = substr($0, eq + 1)
          gsub(/^[ \t]+|[ \t]+$/, "", v); print mark v; exit
        }
      }' "$APPS"
  }
  RAW=$(lookup "$NORM")
  RAW_CWD=$(lookup "$NORM.CWD" "cwd:")
fi
if [ -z "$RAW" ]; then
  echo "menu-launch status=intent-only item='$NORM' reason=no-app-mapped spawned=0"
  exit 0
fi
# Control chars (tab is the separator, allowed) never reach argv.
if printf '%s' "$RAW" | tr -d '\t' | LC_ALL=C grep -q '[[:cntrl:]]'; then
  echo "menu-launch status=bad-mapping item='$NORM' reason=control-char spawned=0"; exit 2
fi
fi
# Tokenize exe + profile args (rules in header), no eval. Output:
# exe, then one arg per line (args carry no newline: control
# chars refused above). LC_ALL=C so length() counts bytes, the
# unit of the seat limits. Exit codes name the refusal. The
# same tokenizer parses the LABEL.cwd directive (one token).
tokenize() {
RT_RAW=$1 RT_TOK_MODE=${2:-} LC_ALL=C awk '
  BEGIN {
    s = ENVIRON["RT_RAW"]; n = length(s); i = 1; ntok = 0
    args_mode = (ENVIRON["RT_TOK_MODE"] == "args")
    while (i <= n) {
      while (i <= n && (substr(s,i,1) == " " || substr(s,i,1) == "\t")) i++
      if (i > n) break
      tok = ""
      while (i <= n) {
        c = substr(s, i, 1)
        if (c == " " || c == "\t") break
        if (c == "\"") {
          i++; closed = 0
          while (i <= n) {
            c = substr(s, i, 1)
            if (c == "\\" && i < n) {
              d = substr(s, i + 1, 1)
              if (d == "\"" || d == "\\") { tok = tok d; i += 2; continue }
            }
            if (c == "\"") { closed = 1; i++; break }
            tok = tok c; i++
          }
          if (!closed) exit 10
        } else { tok = tok c; i++ }
      }
      ntok++
      if (tok == "") exit 11
      # Default: token 1 is the exe/.lnk, the rest are args.
      # Args mode (shortcut COMMAND_LINE_ARGUMENTS): every
      # token is an arg under the same seat limits.
      if (args_mode) {
        if (ntok > 16) exit 12
        if (length(tok) > 120) exit 13
      } else if (ntok > 1) {
        if (ntok - 1 > 16) exit 12
        if (length(tok) > 120) exit 13
      }
      print tok
    }
  }'
}
# Run command validation exact (header): same tokenize()
# quoting rules as conf args, no second parser. Sets
# RUN_GUEST_EXE / RUN_EXE / PROFILE_ARGS / PROFILE_N on
# success, RUN_REASON on refusal; RUN_EMPTY=1 for an
# empty/whitespace-only command. Spawns nothing.
RUN_EMPTY=0; RUN_REASON=""; RUN_GUEST_EXE=""; RUN_EXE=""
validate_run_command() {
  RUN_EMPTY=0; RUN_REASON=""; RUN_GUEST_EXE=""; RUN_EXE=""
  PROFILE_ARGS=""; PROFILE_N=0
  if has_control "$RUN_COMMAND"; then RUN_REASON=control-char; return 1; fi
  if [ "$(blen "$RUN_COMMAND")" -gt 512 ]; then
    RUN_REASON=command-too-long; return 1
  fi
  PARSED=$(tokenize "$RUN_COMMAND"); rc=$?
  if [ $rc -ne 0 ]; then
    case $rc in
      10) RUN_REASON=unterminated-quote ;;
      11) RUN_REASON=empty-arg ;;
      12) RUN_REASON=too-many-args ;;
      13) RUN_REASON=arg-too-long ;;
      *)  RUN_REASON=unparseable ;;
    esac
    return 1
  fi
  if [ -z "$PARSED" ]; then RUN_EMPTY=1; return 1; fi
  RUN_GUEST_EXE=$(printf '%s\n' "$PARSED" | head -1)
  PROFILE_ARGS=$(printf '%s\n' "$PARSED" | tail -n +2)
  [ -n "$PROFILE_ARGS" ] && \
    PROFILE_N=$(printf '%s\n' "$PROFILE_ARGS" | grep -c '')
  case "$RUN_GUEST_EXE" in
    '\\'*|//*) RUN_REASON=unc-path; return 1 ;;
  esac
  case "$RUN_GUEST_EXE" in
    [A-Za-z]:\\*|[A-Za-z]:/*) ;;
    *) RUN_REASON=not-absolute; return 1 ;;
  esac
  if [ "$(blen "$RUN_GUEST_EXE")" -gt 160 ]; then
    RUN_REASON=exe-path-too-long; return 1
  fi
  RUN_EXE=${RUN_GUEST_EXE##*\\}
  RUN_EXE=${RUN_EXE##*/}
  case "$RUN_EXE" in
    *.[Ee][Xx][Ee]) ;;
    *) RUN_REASON=not-exe-path; return 1 ;;
  esac
  # Components exact: no empty / . / .. component, no
  # Windows-invalid filename chars or extra colon, no
  # basename trailing dot/space (the .exe check above
  # already excludes a trailing dot/space after .exe).
  run_rest=${RUN_GUEST_EXE#??}
  case "$run_rest" in
    *'<'*|*'>'*|*'|'*|*'?'*|*'*'*|*:*)
      RUN_REASON=bad-exe-path; return 1 ;;
  esac
  run_norm=$(printf '%s' "$run_rest" | tr '\\' '/')
  run_norm=${run_norm#/}
  case "/$run_norm/" in
    */../*|*/./*|*//*) RUN_REASON=bad-exe-path; return 1 ;;
  esac
  case "$RUN_EXE" in
    .*|' '*|*' ') RUN_REASON=bad-exe-path; return 1 ;;
  esac
  return 0
}
if [ "$MODE" = list-run ]; then
  if validate_run_command; then
    echo "menu-launch status=run-listed count=1 skipped=0 spawned=0"
    exit 0
  fi
  if [ "$RUN_EMPTY" = 1 ]; then
    echo "menu-launch status=run-listed count=0 skipped=0 spawned=0"
    exit 0
  fi
  echo "menu-launch status=run-refused reason=$RUN_REASON spawned=0"
  exit 2
fi
# Logoff config validation exact (header): session+user
# bound, spawns nothing. Sets LOFF_USER / LOFF_SESSION /
# LOFF_FORCE on success, LOFF_REASON on refusal.
LOFF_USER=""; LOFF_SESSION=1; LOFF_FORCE=0; LOFF_REASON=""
validate_logoff_config() {
  LOFF_USER=""; LOFF_SESSION=1; LOFF_FORCE=0; LOFF_REASON=""
  LOFF_USER=${RT_PROFILE_USER:-}
  if [ -z "$LOFF_USER" ]; then LOFF_REASON=no-profile-user; return 1; fi
  if [ "$(blen "$LOFF_USER")" -gt 64 ] || has_control "$LOFF_USER"; then
    LOFF_REASON=bad-profile-user; return 1
  fi
  case "$LOFF_USER" in
    *\\*|*'"'*|' '*|*' ') LOFF_REASON=bad-profile-user; return 1 ;;
  esac
  case "${RT_LOGOFF_SESSION:-1}" in
    ''|*[!0-9]*) LOFF_REASON=bad-session; return 1 ;;
  esac
  # Leading zeros are still the same session number; bound
  # the digit count first so arithmetic cannot overflow.
  if [ "$(blen "${RT_LOGOFF_SESSION:-1}")" -gt 4 ]; then
    LOFF_REASON=bad-session; return 1
  fi
  LOFF_SESSION=$(printf '%s' "${RT_LOGOFF_SESSION:-1}" | sed 's/^0*//')
  [ -n "$LOFF_SESSION" ] || LOFF_SESSION=0
  if [ "$LOFF_SESSION" = 0 ]; then LOFF_REASON=session-zero; return 1; fi
  if [ "$LOFF_SESSION" -gt 9999 ]; then LOFF_REASON=bad-session; return 1; fi
  case "${RT_LOGOFF_FORCE:-0}" in
    0) LOFF_FORCE=0 ;;
    1) LOFF_FORCE=1 ;;
    *) LOFF_REASON=bad-force; return 1 ;;
  esac
  return 0
}
# Shutdown config validation exact (header): session+user
# bound, spawns nothing. Sets SHUT_USER / SHUT_SESSION /
# SHUT_FORCE on success, SHUT_REASON on refusal.
SHUT_USER=""; SHUT_SESSION=1; SHUT_FORCE=0; SHUT_REASON=""
validate_shutdown_config() {
  SHUT_USER=""; SHUT_SESSION=1; SHUT_FORCE=0; SHUT_REASON=""
  SHUT_USER=${RT_PROFILE_USER:-}
  if [ -z "$SHUT_USER" ]; then SHUT_REASON=no-profile-user; return 1; fi
  if [ "$(blen "$SHUT_USER")" -gt 64 ] || has_control "$SHUT_USER"; then
    SHUT_REASON=bad-profile-user; return 1
  fi
  case "$SHUT_USER" in
    *\\*|*'"'*|' '*|*' ') SHUT_REASON=bad-profile-user; return 1 ;;
  esac
  case "${RT_SHUTDOWN_SESSION:-1}" in
    ''|*[!0-9]*) SHUT_REASON=bad-session; return 1 ;;
  esac
  # Leading zeros are still the same session number; bound
  # the digit count first so arithmetic cannot overflow.
  if [ "$(blen "${RT_SHUTDOWN_SESSION:-1}")" -gt 4 ]; then
    SHUT_REASON=bad-session; return 1
  fi
  SHUT_SESSION=$(printf '%s' "${RT_SHUTDOWN_SESSION:-1}" | sed 's/^0*//')
  [ -n "$SHUT_SESSION" ] || SHUT_SESSION=0
  if [ "$SHUT_SESSION" = 0 ]; then SHUT_REASON=session-zero; return 1; fi
  if [ "$SHUT_SESSION" -gt 9999 ]; then SHUT_REASON=bad-session; return 1; fi
  case "${RT_SHUTDOWN_FORCE:-0}" in
    0) SHUT_FORCE=0 ;;
    1) SHUT_FORCE=1 ;;
    *) SHUT_REASON=bad-force; return 1 ;;
  esac
  return 0
}
find_seat_session() {
  if [ -n "${SEAT_SESSION_BIN:-}" ]; then printf '%s' "$SEAT_SESSION_BIN"; return; fi
  for cand in ../vmci-seat/target/release/seat-session ../vmci-seat/target/debug/seat-session; do
    if [ -x "$cand" ]; then printf '%s' "$cand"; return; fi
  done
  command -v seat-session 2>/dev/null || true
}
if [ "$MODE" = list-shell-taskbar ]; then
  SEAT_SESSION=$(find_seat_session)
  if [ -z "$SEAT_SESSION" ] || [ -z "${RT_NK_SEAT_TCP:-}" ]; then
    echo "menu-launch status=shell-taskbar-refused reason=no-seat spawned=0"
    exit 2
  fi
  OUT=$("$SEAT_SESSION" shell "$RT_NK_SEAT_TCP" --record snapshot 2>&1); rc=$?
  SUMMARY=$(printf '%s\n' "$OUT" | head -1)
  case "$SUMMARY" in
    "seat-session svc86 verb=snapshot accepted=1 established=0 wins="*" tray="*" reason=none")
      [ $rc = 0 ] || { echo "menu-launch status=shell-taskbar-refused reason=malformed-snapshot spawned=0"; exit 2; } ;;
    "seat-session svc86 verb=snapshot accepted=0 established=0 "*)
      echo "menu-launch status=shell-taskbar-refused reason=seat-refused spawned=0"; exit 2 ;;
    *)
      echo "menu-launch status=shell-taskbar-refused reason=malformed-snapshot spawned=0"; exit 2 ;;
  esac
  SWINS=$(printf '%s' "$SUMMARY" | sed -n 's/.* wins=\([0-9][0-9]*\) tray=.*/\1/p')
  STRAY=$(printf '%s' "$SUMMARY" | sed -n 's/.* tray=\([0-9][0-9]*\) reason=none/\1/p')
  # Strict transform + reconstruction cross-check (header):
  # every svc86 line shape exact, win/tray counts match the
  # summary and the counts line, grouped/tray reconstruction
  # equals the taskbar line byte-exact, established=false
  # membrane label present. Any failure prints nothing.
  RECORDS=$(printf '%s\n' "$OUT" | LC_ALL=C awk -v swins="$SWINS" -v stray="$STRAY" '
    function bad() { exit 1 }
    NR == 1 { next }
    {
      if (substr($0, 1, 7) != "svc86: ") bad()
      line = substr($0, 8)
      if (line == "shell verb=snapshot") { if (stage != 0) bad(); stage = 1; next }
      if (substr(line, 1, 15) == "taskbar groups=") {
        if (stage != 1) bad(); stage = 2
        rest = substr(line, 16)
        ti = index(rest, " tray=[")
        if (ti == 0) bad()
        groups_seg = substr(rest, 1, ti - 1)
        rest2 = substr(rest, ti + 7)
        wi = index(rest2, "] wins=")
        if (wi == 0) bad()
        tray_seg = substr(rest2, 1, wi - 1)
        wins_seg = substr(rest2, wi + 7)
        if (wins_seg !~ /^[0-9]+$/) bad()
        if (wins_seg + 0 != swins) bad()
        next
      }
      if (substr(line, 1, 4) == "win ") {
        if (stage != 2) bad()
        rest = substr(line, 5)
        sp = index(rest, " group=")
        if (sp == 0) bad()
        id = substr(rest, 1, sp - 1)
        rest = substr(rest, sp + 7)
        # Optional suffixes (2026-12-24 popup/owned +
        # modal/geometry): [ owner=<id> kind=owned|popup]
        # [ modal=1] [ geom=x,y,w,h], exact order, modal
        # only owned, geom bounds as svc86. Torn/malformed
        # refuses whole snapshot, never fake placement.
        wkind = "top"; wowner = "-"; wmodal = 0
        wgrab = 0; wmin = 0; wmax = 0; whidden = 0
        wflash = 0; wfs = 0; wtooltip = ""
        # Task-button tooltip suffix last (2026-12-24):
        # tooltip=<full title> seat hover truth, top
        # only (checked below), validate + strip so
        # the presenter never refuses a true snapshot.
        if (match(rest, / tooltip=/)) {
          wtooltip = substr(rest, RSTART + 9)
          rest = substr(rest, 1, RSTART - 1)
          if (wtooltip == "" || length(wtooltip) > 128 || wtooltip == "-" || wtooltip ~ /^[ ]/ || wtooltip ~ /[ ]$/ || wtooltip ~ /[|]/) bad()
        }
        if (match(rest, / hidden=1$/)) {
          whidden = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        # Guest fullscreen truth fs=1 after flash=1
        # (2026-12-25 weave): validate + strip so the
        # presenter never refuses a true snapshot;
        # malformed fs= leaves rest unmatched below
        # and refuses whole exact.
        if (match(rest, / fs=1$/)) {
          wfs = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        if (match(rest, / flash=1$/)) {
          wflash = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        if (match(rest, / max=1$/)) {
          wmax = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        if (match(rest, / min=1$/)) {
          wmin = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        if (match(rest, / grab=1$/)) {
          wgrab = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        if (match(rest, / geom=-?[0-9]+,-?[0-9]+,[0-9]+,[0-9]+$/)) {
          suffix = substr(rest, RSTART + 6)
          rest = substr(rest, 1, RSTART - 1)
          ngeom = split(suffix, gparts, ",")
          if (ngeom != 4) bad()
          if (gparts[1] + 0 < -100000 || gparts[1] + 0 > 100000) bad()
          if (gparts[2] + 0 < -100000 || gparts[2] + 0 > 100000) bad()
          if (gparts[3] + 0 < 1 || gparts[3] + 0 > 16384) bad()
          if (gparts[4] + 0 < 1 || gparts[4] + 0 > 16384) bad()
        }
        if (match(rest, / modal=1$/)) {
          wmodal = 1
          rest = substr(rest, 1, RSTART - 1)
        }
        if (match(rest, / owner=[^ ]+ kind=(owned|popup)$/)) {
          suffix = substr(rest, RSTART)
          rest = substr(rest, 1, RSTART - 1)
          # split " " is whitespace-run: no empty first
          # field, sparts[1]=owner=.. sparts[2]=kind=..
          split(suffix, sparts, " ")
          wowner = substr(sparts[1], 7)
          wkind = substr(sparts[2], 6)
          if (wowner == "" || length(wowner) > 64) bad()
        }
        if (wmodal && wkind != "owned") bad()
        if (wgrab && wkind != "popup") bad()
        if (whidden && wkind == "top") bad()
        if (wmax && wkind != "top") bad()
        if (wflash && wkind != "top") bad()
        if (wfs && (wkind != "top" || wmin)) bad()
        if (wtooltip != "" && wkind != "top") bad()
        if (!match(rest, / focused=[01] surface=[0-9]+$/)) bad()
        foc = substr(rest, RSTART + 9, 1)
        rest = substr(rest, 1, RSTART - 1)
        ti = index(rest, " title=")
        if (ti == 0) bad()
        grp = substr(rest, 1, ti - 1)
        if (id == "" || length(id) > 64 || grp == "" || length(grp) > 32) bad()
        if (id ~ /[|]/ || grp ~ /[|]/) bad()
        if (id in seenwin) bad()
        if (wkind != "top" && wowner == id) bad()
        seenwin[id] = 1
        wgrp[id] = grp; wkindof[id] = wkind
        wownerof[id] = wowner; wfoc[id] = foc
        wgrabof[id] = wgrab; wminof[id] = wmin
        whiddenof[id] = whidden
        nw++; worder[nw] = id
        next
      }
      if (substr(line, 1, 5) == "tray ") {
        if (stage != 2) bad()
        rest = substr(line, 6)
        sp = index(rest, " tip=")
        if (sp == 0) bad()
        id = substr(rest, 1, sp - 1)
        tip = substr(rest, sp + 5)
        thid = 0; ticon = "-"
        if (match(tip, / icon=[^ ]+$/)) {
          ticon = substr(tip, RSTART + 6)
          tip = substr(tip, 1, RSTART - 1)
          if (length(ticon) > 256 || ticon == "-") bad()
          if (id == "tray:start" || id == "tray:identity" || id == "tray:profile") bad()
        }
        if (match(tip, / hidden=1$/)) {
          thid = 1
          tip = substr(tip, 1, RSTART - 1)
        }
        if (id == "" || length(id) > 64 || length(tip) > 128) bad()
        if (id ~ /[|]/ || tip ~ /[|]/ || ticon ~ /[|]/) bad()
        if (id in seentray) bad()
        seentray[id] = 1
        nt++
        torder[nt] = id; ttip[id] = tip; thidden[id] = thid
        ticonof[id] = ticon
        next
      }
      if (substr(line, 1, 8) == "pinned [") {
        # Pinned truth line (2026-12-24): order-sorted
        # id@order list after tray lines; validate
        # grammar/order-unique/sorted exact, output
        # pinned|<id>|<order> lines in END.
        if (stage != 2) bad()
        if (seenpinned) bad(); seenpinned = 1
        if (substr(line, length(line)) != "]") bad()
        seg = substr(line, 9, length(line) - 9)
        lastord = -1
        if (seg != "") {
          npin = split(seg, parr2, ",")
          if (npin > 64) bad()
          for (k = 1; k <= npin; k++) {
            at = index(parr2[k], "@")
            if (at == 0) bad()
            pid = substr(parr2[k], 1, at - 1)
            pord = substr(parr2[k], at + 1)
            if (pid !~ /^[a-z0-9][a-z0-9._-]*$/) bad()
            if (length(pid) > 64) bad()
            if (pord !~ /^[0-9]+$/) bad()
            if (length(pord) > 1 && substr(pord, 1, 1) == "0") bad()
            if (pord + 0 >= 64 || pord + 0 <= lastord) bad()
            if (pid in seenpin) bad()
            seenpin[pid] = 1
            lastord = pord + 0
            pinorder[pid] = pord + 0
            pinlist[k] = pid
          }
        } else npin = 0
        next
      }
      if (substr(line, 1, 8) == "toasts [") {
        # Toast truth segment (2026-12-24 guest toast
        # origination): stack-order toast:<slug>@<owner>
        # after pinned; per-toast title lines follow
        # exact, mismatch refuses whole in END check.
        if (stage != 2) bad()
        if (seentoasts) bad(); seentoasts = 1
        if (substr(line, length(line)) != "]") bad()
        seg = substr(line, 9, length(line) - 9)
        ntoast = 0
        if (seg != "") {
          ntoast = split(seg, tarr, ",")
          if (ntoast > 8) bad()
          for (k = 1; k <= ntoast; k++) {
            at = index(tarr[k], "@")
            if (at == 0) bad()
            tid = substr(tarr[k], 1, at - 1)
            town = substr(tarr[k], at + 1)
            if (tid !~ /^toast:[a-z0-9][a-z0-9._-]*$/) bad()
            if (length(tid) > 64) bad()
            if (town !~ /^(linux|hwnd):[^@,]+$/) bad()
            if (length(town) > 64) bad()
            if (tid in seentoast) bad()
            seentoast[tid] = 1
            toastlist[k] = tid; toastown[k] = town
          }
        }
        next
      }
      if (substr(line, 1, 12) == "toast toast:") {
        if (stage != 2 || !seentoasts) bad()
        rest = substr(line, 7)
        sp = index(rest, " owner=")
        if (sp == 0) bad()
        tid = substr(rest, 1, sp - 1)
        rest = substr(rest, sp + 7)
        sp = index(rest, " title=")
        if (sp == 0) bad()
        town = substr(rest, 1, sp - 1)
        ttitle = substr(rest, sp + 7)
        if (tid !~ /^toast:[a-z0-9][a-z0-9._-]*$/) bad()
        if (length(ttitle) < 1 || length(ttitle) > 128) bad()
        if (ttitle ~ /^[ ]/ || ttitle ~ /[ ]$/) bad()
        if (ttitle ~ /[|]/) bad()
        ntline++
        if (ntline > ntoast) bad()
        if (toastlist[ntline] != tid) bad()
        if (toastown[ntline] != town) bad()
        if (substr(town, 1, 5) == "hwnd:" && !(town in seenwin)) bad()
        toasttitle[ntline] = ttitle
        next
      }
      if (substr(line, 1, 7) == "jumps [") {
        # Jump List segment (2026-12-24): key list
        # app:section:order after toast lines;
        # per-jump pipe lines follow exact, mismatch
        # refuses whole in END check. Absent = legacy.
        if (stage != 2) bad()
        if (seenjumps) bad(); seenjumps = 1
        if (substr(line, length(line)) != "]") bad()
        seg = substr(line, 8, length(line) - 8)
        njump = 0
        if (seg != "") {
          njump = split(seg, jarr, ",")
          if (njump > 64) bad()
          for (k = 1; k <= njump; k++) {
            if (jarr[k] !~ /^[a-z0-9][a-z0-9._-]*:(pinned|recent|custom|task):[0-9]+$/) bad()
            split(jarr[k], jf, ":")
            if (length(jf[1]) > 64) bad()
            if (length(jf[3]) > 1 && substr(jf[3], 1, 1) == "0") bad()
            if (jf[3] + 0 >= 16) bad()
            if (jarr[k] in seenjump) bad()
            seenjump[jarr[k]] = 1
            jumplist[k] = jarr[k]
          }
        }
        next
      }
      if (substr(line, 1, 5) == "jump ") {
        if (stage != 2 || !seenjumps) bad()
        rest = substr(line, 6)
        nf2 = split(rest, jf, "|")
        if (nf2 != 5) bad()
        if (jf[1] !~ /^[a-z0-9][a-z0-9._-]*$/) bad()
        if (length(jf[1]) > 64) bad()
        if (jf[2] != "pinned" && jf[2] != "recent" && jf[2] != "custom" && jf[2] != "task") bad()
        if (jf[3] !~ /^[0-9]+$/) bad()
        if (length(jf[3]) > 1 && substr(jf[3], 1, 1) == "0") bad()
        if (jf[3] + 0 >= 16) bad()
        if (length(jf[4]) < 1 || length(jf[4]) > 128) bad()
        if (jf[4] ~ /^[ ]/ || jf[4] ~ /[ ]$/) bad()
        if (length(jf[5]) < 1 || length(jf[5]) > 256) bad()
        if (jf[5] ~ /^[ ]/ || jf[5] ~ /[ ]$/) bad()
        njline++
        if (njline > njump) bad()
        if (jumplist[njline] != jf[1] ":" jf[2] ":" jf[3]) bad()
        jumplabel[njline] = jf[4]
        next
      }
      if (substr(line, 1, 14) == "focus-pending ") {
        if (stage != 2) bad(); stage = 25
        if (!match(line, /^focus-pending count=[0-9]+ ids=\[.*\]$/)) bad()
        rest = substr(line, 15)
        sp = index(rest, " ids=[")
        pcount = substr(rest, 7, sp - 7) + 0
        pids = substr(rest, sp + 6, length(rest) - sp - 6)
        if (pcount > 16) bad()
        if (pcount == 0) { if (pids != "") bad() }
        else {
          np = split(pids, parr, ",")
          if (np != pcount) bad()
          for (k = 1; k <= np; k++) {
            if (parr[k] in seenpend) bad()
            seenpend[parr[k]] = 1
            if (substr(parr[k], 1, 6) == "focus:") {
              if (!(substr(parr[k], 7) in seenwin)) bad()
            } else if (substr(parr[k], 1, 8) == "dismiss:") {
              if (!(substr(parr[k], 9) in seenwin)) bad()
            } else if (substr(parr[k], 1, 8) == "restore:") {
              if (!(substr(parr[k], 9) in seenwin)) bad()
            } else if (substr(parr[k], 1, 9) == "minimize:") {
              if (!(substr(parr[k], 10) in seenwin)) bad()
            } else if (substr(parr[k], 1, 6) == "close:") {
              if (!(substr(parr[k], 7) in seenwin)) bad()
            } else if (substr(parr[k], 1, 5) == "tray:") {
              tid = substr(parr[k], 6)
              if (!(tid in seentray)) bad()
              if (tid == "tray:start" || tid == "tray:identity" || tid == "tray:profile") bad()
            } else if (substr(parr[k], 1, 4) == "pin:") {
              if (substr(parr[k], 5) in seenpin) bad()
            } else if (substr(parr[k], 1, 6) == "unpin:") {
              if (!(substr(parr[k], 7) in seenpin)) bad()
            } else if (substr(parr[k], 1, 5) == "jump:") {
              if (!(substr(parr[k], 6) in seenjump)) bad()
            } else if (parr[k] != "start:tray:start") bad()
            else if (!("tray:start" in seentray)) bad()
          }
        }
        next
      }
      if (substr(line, 1, 14) == "shell binding ") {
        # Seat-side armed-record fetch line, exact shapes
        # only (header); malformed refuses whole snapshot.
        if (stage != 25) bad(); stage = 26
        if (line == "shell binding state=unarmed established=false") {
          seatbind = "seat-armed-state|unarmed"
        } else if (match(line, /^shell binding state=armed-record-incomplete session=[0-9]+ established=false$/)) {
          bsess = substr(line, 53)
          sub(/ established=false$/, "", bsess)
          if (bsess + 0 < 1 || (length(bsess) > 1 && substr(bsess, 1, 1) == "0")) bad()
          seatbind = "seat-armed-state|armed-record-incomplete|" bsess
        } else if (substr(line, 1, 26) == "shell binding state=armed ") {
          rest = substr(line, 27)
          if (substr(rest, length(rest) - 17) != " established=false") bad()
          rest = substr(rest, 1, length(rest) - 18)
          if (substr(rest, 1, 4) != "sid=") bad()
          rest = substr(rest, 5)
          sp = index(rest, " session=")
          if (sp == 0) bad()
          bsid = substr(rest, 1, sp - 1)
          rest = substr(rest, sp + 9)
          sp = index(rest, " profile=")
          if (sp == 0) bad()
          bsess = substr(rest, 1, sp - 1)
          bprof = substr(rest, sp + 9)
          if (bsid !~ /^S-1-[0-9]+(-[0-9]+)+$/) bad()
          if (bsess !~ /^[0-9]+$/ || bsess + 0 < 1) bad()
          if (length(bsess) > 1 && substr(bsess, 1, 1) == "0") bad()
          if (bprof == "" || length(bprof) > 128) bad()
          if (bprof ~ /[|]/) bad()
          if (substr(bprof, 1, 1) == " " || substr(bprof, length(bprof), 1) == " ") bad()
          seatbind = "seat-armed|" bsid "|" bsess "|" bprof
        } else bad()
        next
      }
      if (substr(line, 1, 15) == "shell envelope ") {
        # Envelope truth line(s): host then guest,
        # canonical nonzero epoch/lsn exact (seat
        # env grammar); absent = legacy snapshot.
        if (stage != 25 && stage != 26 && stage != 27) bad()
        stage = 27
        if (!match(line, /^shell envelope (host|guest) epoch=[0-9]+ lsn=[0-9]+ established=false$/)) bad()
        split(line, eparts, " ")
        eorigin = eparts[3]
        sub(/^epoch=/, "", eparts[4])
        sub(/^lsn=/, "", eparts[5])
        if (eparts[4] + 0 < 1 || eparts[5] + 0 < 1) bad()
        if (length(eparts[4]) > 1 && substr(eparts[4], 1, 1) == "0") bad()
        if (length(eparts[5]) > 1 && substr(eparts[5], 1, 1) == "0") bad()
        if (eorigin in seenenv) bad()
        if (eorigin == "host" && ("guest" in seenenv)) bad()
        seenenv[eorigin] = 1
        next
      }
      if (substr(line, 1, 11) == "shell wins=") {
        if (stage != 25 && stage != 26 && stage != 27) bad(); stage = 3
        if (!match(line, /^shell wins=[0-9]+ tray=[0-9]+ refused=[0-9]+ gen=[0-9]+$/)) bad()
        split(line, parts, " ")
        sub(/^wins=/, "", parts[2]); sub(/^tray=/, "", parts[3])
        if (parts[2] + 0 != swins || parts[3] + 0 != stray) bad()
        next
      }
      if (line == "shell established=false (membrane records only; guest shell agent may originate records, no established guest session, no PC/VM)") {
        if (stage != 3) bad(); stage = 4; next
      }
      bad()
    }
    END {
      if (stage != 4) exit 1
      if (nw != swins || nt != stray) exit 1
      # hidden=1 derived exact vs minimized owner chain.
      for (wi = 1; wi <= nw; wi++) {
        id = worder[wi]; derived = 0; cur = wownerof[id]
        for (hops = 0; hops < 128 && cur != "-"; hops++) {
          if (!(cur in wkindof)) break
          if (wminof[cur]) { derived = 1; break }
          if (wkindof[cur] == "top") break
          cur = wownerof[cur]
        }
        if (derived != whiddenof[id]) exit 1
      }
      if (nw > 128 || nt > 64) exit 1
      # Groups are taskbar buttons: top windows only, in
      # id-sorted win-line order. Focused owned/popup
      # presses its owner (owner group/id), never itself.
      for (wi = 1; wi <= nw; wi++) {
        id = worder[wi]
        if (wkindof[id] != "top") continue
        grp = wgrp[id]
        if (!(grp in gcount)) { ng++; gorder[ng] = grp; gfirst[grp] = id; gfocus[grp] = "-"; gfoc[grp] = 0 }
        gcount[grp]++
        gids[grp] = gids[grp] (gcount[grp] > 1 ? "," : "") id
      }
      for (wi = 1; wi <= nw; wi++) {
        id = worder[wi]
        if (wfoc[id] != "1") continue
        if (whiddenof[id] || wminof[id]) continue
        if (wkindof[id] == "top") {
          gfoc[wgrp[id]]++; gfocus[wgrp[id]] = id
        } else if (wownerof[id] in wgrp) {
          og = wgrp[wownerof[id]]
          if (og in gcount) { gfoc[og]++; gfocus[og] = wownerof[id] }
        }
      }
      # Reconstruction must equal the taskbar line exact:
      # groups in first-seen (id-sorted win line) order is
      # NOT the taskbar order, so rebuild sorted by group
      # name byte order like the answerer BTreeMap.
      for (i = 1; i <= ng; i++) for (j = i + 1; j <= ng; j++)
        if (gorder[j] < gorder[i]) { t = gorder[i]; gorder[i] = gorder[j]; gorder[j] = t }
      recon = ""
      for (i = 1; i <= ng; i++)
        recon = recon (i > 1 ? " " : "") gorder[i] ":[" gids[gorder[i]] "]"
      if (recon != groups_seg) exit 1
      trecon = ""
      for (i = 1; i <= nt; i++) trecon = trecon (i > 1 ? "," : "") torder[i]
      if (trecon != tray_seg) exit 1
      # Markers lift out of the tray, validated exact;
      # malformed marker tip refuses whole snapshot.
      markers = 0; realtray = 0
      if ("tray:identity" in ttip) {
        tip = ttip["tray:identity"]
        if (substr(tip, 1, 4) != "sid=") exit 1
        rest = substr(tip, 5)
        sp = index(rest, " session=")
        if (sp == 0) exit 1
        sid = substr(rest, 1, sp - 1)
        sess = substr(rest, sp + 9)
        if (sid !~ /^S-1-[0-9-]+$/) exit 1
        if (sess !~ /^[0-9]+$/ || sess + 0 < 1) exit 1
        printf "identity|%s|%s\n", sid, sess
        markers++
      }
      if ("tray:profile" in ttip) {
        if (ttip["tray:profile"] == "") exit 1
        printf "profile|%s\n", ttip["tray:profile"]
        markers++
      }
      if ("tray:start" in ttip) {
        if (ttip["tray:start"] != "Start") exit 1
        printf "start|1\n"
        markers++
      }
      for (i = 1; i <= ng; i++) {
        g = gorder[i]
        printf "group|%s|%d|%d|%s|%s\n", g, gcount[g], gfoc[g], gfirst[g], gfocus[g]
      }
      for (i = 1; i <= nt; i++) {
        if (torder[i] == "tray:start" || torder[i] == "tray:identity" || torder[i] == "tray:profile") continue
        if (thidden[torder[i]]) continue
        realtray++
        printf "tray|%s|%s|%s\n", torder[i], ttip[torder[i]], ticonof[torder[i]]
      }
      for (k = 1; k <= npin; k++)
        printf "pinned|%s|%d\n", pinlist[k], pinorder[pinlist[k]]
      if (seentoasts && ntline != ntoast) exit 1
      for (k = 1; k <= ntoast; k++)
        printf "toast|%s|%s|%s\n", toastlist[k], toastown[k], toasttitle[k]
      if (seenjumps && njline != njump) exit 1
      for (k = 1; k <= njump; k++) {
        split(jumplist[k], jf, ":")
        printf "jump|%s|%s|%s|%s\n", jf[1], jf[2], jf[3], jumplabel[k]
      }
      printf "pending|%d|%s\n", pcount, (pcount ? pids : "-")
      if (seatbind != "") printf "%s\n", seatbind
      printf "groups=%d wins=%d tray=%d markers=%d pending=%d pinned=%d\n", ng, nw, realtray, markers, pcount, npin
    }'); arc=$?
  if [ $arc -ne 0 ]; then
    echo "menu-launch status=shell-taskbar-refused reason=malformed-snapshot spawned=0"
    exit 2
  fi
  COUNTS=$(printf '%s\n' "$RECORDS" | tail -1)
  BODY=$(printf '%s\n' "$RECORDS" | sed '$d')
  # Session binding gate (header): seat-fetched armed
  # record is authority; env copy must match it exact or
  # refuse armed-record-drift. No seat line = labelled
  # env fallback (recorded/legacy snapshot only).
  BINDING=unbound
  bind_refuse() {
    echo "menu-launch status=shell-taskbar-refused reason=$1 spawned=0"
    exit 2
  }
  SEATBIND=$(printf '%s\n' "$BODY" | sed -n 's/^seat-armed-state|//p' | head -1)
  SEATARM=$(printf '%s\n' "$BODY" | sed -n 's/^seat-armed|//p' | head -1)
  BODY=$(printf '%s\n' "$BODY" | awk '!/^seat-armed/')
  ENVARM=""
  if [ -n "${RT_ARMED_SID:-}${RT_ARMED_SESSION:-}${RT_ARMED_PROFILE:-}" ]; then
    [ -n "${RT_ARMED_SID:-}" ] && [ -n "${RT_ARMED_SESSION:-}" ] \
      && [ -n "${RT_ARMED_PROFILE:-}" ] \
      || bind_refuse armed-record-incomplete
    case "$RT_ARMED_SID" in
      S-1-*[!0-9-]*|S-1-|S-1--*|*-) bind_refuse armed-record-incomplete ;;
      S-1-*-*) ;;
      *) bind_refuse armed-record-incomplete ;;
    esac
    case "$RT_ARMED_SESSION" in
      *[!0-9]*|0|0*) bind_refuse armed-record-incomplete ;;
    esac
    case "$RT_ARMED_PROFILE" in
      *'|'*|' '*|*' ') bind_refuse armed-record-incomplete ;;
    esac
    [ "$(blen "$RT_ARMED_PROFILE")" -le 128 ] \
      || bind_refuse armed-record-incomplete
    has_control "$RT_ARMED_PROFILE" \
      && bind_refuse armed-record-incomplete
    ENVARM="$RT_ARMED_SID|$RT_ARMED_SESSION|$RT_ARMED_PROFILE"
  fi
  bind_markers() { # $1 sid $2 session $3 profile
    IDENT=$(printf '%s\n' "$BODY" | sed -n 's/^identity|//p' | head -1)
    [ -n "$IDENT" ] || bind_refuse missing-identity-marker
    [ "${IDENT%|*}" = "$1" ] || bind_refuse sid-mismatch
    [ "${IDENT##*|}" = "$2" ] || bind_refuse session-mismatch
    PROF=$(printf '%s\n' "$BODY" | sed -n 's/^profile|//p' | head -1)
    [ -n "$PROF" ] || bind_refuse missing-profile-marker
    [ "$PROF" = "$3" ] || bind_refuse profile-mismatch
    BINDING=bound
  }
  case "$SEATBIND" in
    unarmed)
      [ -z "$ENVARM" ] || bind_refuse armed-record-drift ;;
    armed-record-incomplete*)
      bind_refuse armed-record-incomplete ;;
    "")
      if [ -n "$SEATARM" ]; then
        [ -z "$ENVARM" ] || [ "$ENVARM" = "$SEATARM" ] \
          || bind_refuse armed-record-drift
        bind_markers "${SEATARM%%|*}" \
          "$(printf '%s' "$SEATARM" | cut -d'|' -f2)" \
          "${SEATARM#*|*|}"
      elif [ -n "$ENVARM" ]; then
        bind_markers "$RT_ARMED_SID" "$RT_ARMED_SESSION" \
          "$RT_ARMED_PROFILE"
      fi ;;
    *) bind_refuse malformed-snapshot ;;
  esac
  if [ -n "$BODY" ]; then printf '%s\n' "$BODY"; fi
  echo "menu-launch status=shell-taskbar-listed $COUNTS binding=$BINDING established=false spawned=0"
  exit 0
fi
if [ "$MODE" = shell-window-click ] || [ "$MODE" = shell-tray-click ]; then
  if [ -z "$SHELL_ID" ] || [ "$(blen "$SHELL_ID")" -gt 64 ] || has_control "$SHELL_ID"; then
    echo "menu-launch status=shell-click-refused reason=bad-id spawned=0"; exit 2
  fi
  case "$SHELL_ID" in *'|'*|*"'"*)
    echo "menu-launch status=shell-click-refused reason=bad-id spawned=0"; exit 2 ;;
  esac
  if [ "$MODE" = shell-window-click ]; then
    SHELL_VERB=click; SHELL_ROUTE=guest-focus
  else
    SHELL_VERB=tray-click; SHELL_ROUTE=guest-tray
  fi
  # Binding gate before routing a click (header): seat
  # armed truth binds snapshot markers first, always --
  # a seat-armed mismatch refuses whole unsent with the
  # gate's exact reason even with no env copy. no-seat
  # falls through to the click no-seat rc=6 shape below.
  GATE=$(sh "$0" --list-shell-taskbar 2>&1); grc=$?
  if [ $grc -ne 0 ]; then
    greason=$(printf '%s\n' "$GATE" | tail -1 \
      | sed -n 's/.*status=shell-taskbar-refused reason=\([a-z-]*\).*/\1/p')
    [ -n "$greason" ] || greason=malformed-snapshot
    if [ "$greason" != no-seat ]; then
      echo "menu-launch status=shell-click-refused reason=$greason id='$SHELL_ID' spawned=0"
      exit 2
    fi
  fi
  SEAT_SESSION=$(find_seat_session)
  if [ -z "$SEAT_SESSION" ] || [ -z "${RT_NK_SEAT_TCP:-}" ]; then
    echo "menu-launch status=no-seat id='$SHELL_ID' spawned=0"
    exit 6
  fi
  OUT=$("$SEAT_SESSION" shell "$RT_NK_SEAT_TCP" --record "$SHELL_VERB|$SHELL_ID" 2>&1); rc=$?
  printf '%s\n' "$OUT" | sed 's/^/  /'
  SUMMARY=$(printf '%s\n' "$OUT" | head -1)
  case "$SUMMARY" in
    "seat-session svc86 verb=$SHELL_VERB accepted=1 established=0 wins="*" tray="*" reason=none")
      [ $rc = 0 ] || { echo "menu-launch status=no-seat id='$SHELL_ID' spawned=0"; exit 6; }
      if [ "$MODE" = shell-window-click ]; then
        SURF=$(printf '%s\n' "$OUT" | RT_SHELL_ID="$SHELL_ID" LC_ALL=C awk '
          BEGIN { pre = "svc86: click " ENVIRON["RT_SHELL_ID"] " route=guest-focus"
                  tpre = "svc86: click " ENVIRON["RT_SHELL_ID"] " route=guest-minimize-toggle" }
          substr($0, 1, length(tpre)) == tpre {
            # Task-button toggle: focused top click
            # queued minimize kind 5, minimize-pending.
            rest = substr($0, length(tpre) + 1)
            if (substr(rest, 1, 7) != " group=") next
            if (match($0, / rail_surface=[0-9]+ minimize-pending=[0-9]+$/)) {
              s = substr($0, RSTART + 14)
              sub(/ minimize-pending=/, " ", s)
              print "guest-minimize-toggle", "-", s, "-"
            }
            next
          }
          substr($0, 1, length(pre)) == pre {
            route = "guest-focus"; modal = "-"
            rest = substr($0, length(pre) + 1)
            if (substr(rest, 1, 7) == "-modal ") {
              route = "guest-focus-modal"
              rest = substr(rest, 8)
              if (substr(rest, 1, 6) != "modal=") next
              rest = substr(rest, 7)
              sp = index(rest, " group=")
              if (sp == 0) next
              modal = substr(rest, 1, sp - 1)
              rest = substr(rest, sp)
            }
            if (substr(rest, 1, 7) != " group=") next
            if (match($0, / rail_surface=[0-9]+ focus-pending=[0-9]+( restore=\[[^]]+\])?$/)) {
              s = substr($0, RSTART + 14); sub(/ focus-pending=/, " ", s)
              restore = "-"
              if (match(s, / restore=\[[^]]+\]$/)) {
                restore = substr(s, RSTART + 10)
                sub(/\]$/, "", restore)
                s = substr(s, 1, RSTART - 1)
              }
              print route, modal, s, restore
            }
          }' | head -1)
        [ -n "$SURF" ] || { echo "menu-launch status=no-seat id='$SHELL_ID' spawned=0"; exit 6; }
        set -- $SURF
        if [ "$1" = guest-minimize-toggle ]; then
          echo "menu-launch status=shell-window-clicked id='$SHELL_ID' route=$1 modal=$2 rail_surface=$3 minimize_pending=$4 restore=$5 established=false spawned=0"
        else
          echo "menu-launch status=shell-window-clicked id='$SHELL_ID' route=$1 modal=$2 rail_surface=$3 focus_pending=$4 restore=$5 established=false spawned=0"
        fi
      else
        PEND=$(printf '%s\n' "$OUT" | grep -xE "svc86: tray-click $SHELL_ID route=guest-tray pending=[0-9]+" | sed 's/.*pending=//' | head -1)
        [ -n "$PEND" ] || { echo "menu-launch status=no-seat id='$SHELL_ID' spawned=0"; exit 6; }
        echo "menu-launch status=shell-tray-clicked id='$SHELL_ID' route=guest-tray pending=$PEND established=false spawned=0"
      fi
      exit 0 ;;
    "seat-session svc86 verb=$SHELL_VERB accepted=0 established=0 wins="*" tray="*" reason="*)
      [ $rc = 2 ] || { echo "menu-launch status=no-seat id='$SHELL_ID' spawned=0"; exit 6; }
      reason=$(printf '%s' "$SUMMARY" | sed -n 's/.* reason=\([a-z-]*\)$/\1/p')
      case "$reason" in
        stale-window|stale-tray|marker-tray|duplicate-window|duplicate-tray|unknown-record|rail-surface-zero|bad-surface|bad-focused|empty-id|empty-group|field-too-long|too-many-windows|too-many-tray|intent-queue-full|modal-cycle|bad-modal|bad-geometry|bad-grab|bad-minimized|bad-dismiss|not-grabbed|bad-tray-owner|bad-tray-hidden|bad-tray-icon|bad-tray-px|bad-tray-tooltip|seat-refused) ;;
        *) reason=seat-refused ;;
      esac
      echo "menu-launch status=shell-click-refused reason=$reason id='$SHELL_ID' spawned=0"
      exit 2 ;;
    *)
      echo "menu-launch status=no-seat id='$SHELL_ID' spawned=0"
      exit 6 ;;
  esac
fi
if [ "$MODE" = list-logoff ]; then
  if validate_logoff_config; then
    echo "menu-launch status=logoff-listed count=1 skipped=0 spawned=0"
    exit 0
  fi
  echo "menu-launch status=logoff-refused reason=$LOFF_REASON spawned=0"
  exit 2
fi
if [ "$MODE" = logoff ]; then
  if ! validate_logoff_config; then
    echo "menu-launch status=logoff-refused reason=$LOFF_REASON spawned=0"
    exit 2
  fi
  SEAT_SESSION=$(find_seat_session)
  if [ -z "$SEAT_SESSION" ] || [ -z "${RT_NK_SEAT_TCP:-}" ]; then
    echo "menu-launch status=no-seat item='LOG OFF' session=$LOFF_SESSION user='$LOFF_USER' force=$LOFF_FORCE spawned=0"
    exit 6
  fi
  if [ "$LOFF_FORCE" = 1 ]; then
    OUT=$("$SEAT_SESSION" logoff "$RT_NK_SEAT_TCP" \
      --session "$LOFF_SESSION" --user "$LOFF_USER" --force 2>&1); rc=$?
  else
    OUT=$("$SEAT_SESSION" logoff "$RT_NK_SEAT_TCP" \
      --session "$LOFF_SESSION" --user "$LOFF_USER" 2>&1); rc=$?
  fi
  printf '%s\n' "$OUT" | sed 's/^/  /'
  # Exact summary line from the client, never guessed: the
  # session/user/force it reports must be the ones requested.
  SUMMARY=$(printf '%s\n' "$OUT" | head -1)
  case "$SUMMARY" in
    "seat-session svc83 logged_off=1 established=0 "*" session=$LOFF_SESSION user=$LOFF_USER force=$LOFF_FORCE reason=none")
      [ $rc = 0 ] || { echo "menu-launch status=no-seat item='LOG OFF' session=$LOFF_SESSION user='$LOFF_USER' force=$LOFF_FORCE spawned=0"; exit 6; }
      echo "menu-launch status=logoff-requested session=$LOFF_SESSION user='$LOFF_USER' force=$LOFF_FORCE established=0 spawned=0"
      exit 0 ;;
    "seat-session svc83 logged_off=0 established=0 "*" session=$LOFF_SESSION user=$LOFF_USER force=$LOFF_FORCE reason="*)
      [ $rc = 2 ] || { echo "menu-launch status=no-seat item='LOG OFF' session=$LOFF_SESSION user='$LOFF_USER' force=$LOFF_FORCE spawned=0"; exit 6; }
      reason=$(printf '%s' "$SUMMARY" | sed -n 's/.* reason=\([a-z-]*\)$/\1/p')
      case "$reason" in
        no-session-armed|wrong-session|wrong-user|session-zero|no-user|bad-user|seat-refused) ;;
        *) reason=seat-refused ;;
      esac
      echo "menu-launch status=logoff-refused reason=$reason session=$LOFF_SESSION user='$LOFF_USER' force=$LOFF_FORCE spawned=0"
      exit 2 ;;
    *)
      echo "menu-launch status=no-seat item='LOG OFF' session=$LOFF_SESSION user='$LOFF_USER' force=$LOFF_FORCE spawned=0"
      exit 6 ;;
  esac
fi
if [ "$MODE" = list-shutdown ]; then
  if validate_shutdown_config; then
    echo "menu-launch status=shutdown-listed count=1 skipped=0 spawned=0"
    exit 0
  fi
  echo "menu-launch status=shutdown-refused reason=$SHUT_REASON spawned=0"
  exit 2
fi
if [ "$MODE" = shutdown ]; then
  if ! validate_shutdown_config; then
    echo "menu-launch status=shutdown-refused reason=$SHUT_REASON spawned=0"
    exit 2
  fi
  SEAT_SESSION=$(find_seat_session)
  if [ -z "$SEAT_SESSION" ] || [ -z "${RT_NK_SEAT_TCP:-}" ]; then
    echo "menu-launch status=no-seat item='SHUT DOWN' session=$SHUT_SESSION user='$SHUT_USER' force=$SHUT_FORCE spawned=0"
    exit 6
  fi
  if [ "$SHUT_FORCE" = 1 ]; then
    OUT=$("$SEAT_SESSION" shutdown "$RT_NK_SEAT_TCP" \
      --session "$SHUT_SESSION" --user "$SHUT_USER" --force 2>&1); rc=$?
  else
    OUT=$("$SEAT_SESSION" shutdown "$RT_NK_SEAT_TCP" \
      --session "$SHUT_SESSION" --user "$SHUT_USER" 2>&1); rc=$?
  fi
  printf '%s\n' "$OUT" | sed 's/^/  /'
  # Exact summary line from the client, never guessed: the
  # session/user/force it reports must be the ones requested.
  SUMMARY=$(printf '%s\n' "$OUT" | head -1)
  case "$SUMMARY" in
    "seat-session svc84 shut_down=1 established=0 "*" session=$SHUT_SESSION user=$SHUT_USER force=$SHUT_FORCE reason=none")
      [ $rc = 0 ] || { echo "menu-launch status=no-seat item='SHUT DOWN' session=$SHUT_SESSION user='$SHUT_USER' force=$SHUT_FORCE spawned=0"; exit 6; }
      echo "menu-launch status=shutdown-requested session=$SHUT_SESSION user='$SHUT_USER' force=$SHUT_FORCE established=0 spawned=0"
      exit 0 ;;
    "seat-session svc84 shut_down=0 established=0 "*" session=$SHUT_SESSION user=$SHUT_USER force=$SHUT_FORCE reason="*)
      [ $rc = 2 ] || { echo "menu-launch status=no-seat item='SHUT DOWN' session=$SHUT_SESSION user='$SHUT_USER' force=$SHUT_FORCE spawned=0"; exit 6; }
      reason=$(printf '%s' "$SUMMARY" | sed -n 's/.* reason=\([a-z-]*\)$/\1/p')
      case "$reason" in
        no-session-armed|wrong-session|wrong-user|session-zero|no-user|bad-user|seat-refused) ;;
        *) reason=seat-refused ;;
      esac
      echo "menu-launch status=shutdown-refused reason=$reason session=$SHUT_SESSION user='$SHUT_USER' force=$SHUT_FORCE spawned=0"
      exit 2 ;;
    *)
      echo "menu-launch status=no-seat item='SHUT DOWN' session=$SHUT_SESSION user='$SHUT_USER' force=$SHUT_FORCE spawned=0"
      exit 6 ;;
  esac
fi
if [ "$MODE" = run ]; then
  if ! validate_run_command; then
    [ "$RUN_EMPTY" = 1 ] && RUN_REASON=empty-command
    echo "menu-launch status=run-refused reason=$RUN_REASON spawned=0"
    exit 2
  fi
  # Absolute guest .exe path forwarded as-is like a .lnk
  # target (header): plan + allowlist by basename, seat
  # root confinement decides. No conf/cwd consulted.
  RUN_SET=1
  NORM=RUN
  EXE=$RUN_EXE
  GUEST_EXE=$RUN_GUEST_EXE
  PROG_FIELD=" run='$RUN_GUEST_EXE'"
  RAW_CWD=""
fi
if [ "$MODE" = item ]; then
PARSED=$(tokenize "$RAW")
rc=$?
if [ $rc -ne 0 ]; then
  case $rc in
    10) reason=unterminated-quote ;;
    11) reason=empty-arg ;;
    12) reason=too-many-args ;;
    13) reason=arg-too-long ;;
    *)  reason=unparseable ;;
  esac
  echo "menu-launch status=bad-mapping item='$NORM' reason=$reason spawned=0"; exit 2
fi
EXE=$(printf '%s\n' "$PARSED" | head -1)
PROFILE_ARGS=$(printf '%s\n' "$PARSED" | tail -n +2)
PROFILE_N=0
[ -n "$PROFILE_ARGS" ] && PROFILE_N=$(printf '%s\n' "$PROFILE_ARGS" | grep -c '')
fi

# Shortcut mapping / discovered program (header): EXE names a
# *.lnk guest path (conf token, or the discovered shortcut);
# read target / args / "Start in" / "Run:" from the shortcut
# in the create root. Sets EXE to the target basename (plan +
# allowlist
# shape unchanged), GUEST_EXE to the full target guest path.
LNK_SET=0
SHOW=""
LNK_CWD=""
case "$EXE" in
*.[Ll][Nn][Kk])
  LNK_SET=1
  LNK_GUEST=$EXE
  case "$LNK_GUEST" in
    [A-Za-z]:\\*|[A-Za-z]:/*) ;;
    *)
      echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=lnk-not-absolute spawned=0"; exit 2 ;;
  esac
  if [ "$(blen "$LNK_GUEST")" -gt 160 ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=lnk-path-too-long spawned=0"; exit 2
  fi
  if [ -z "${RT_LX_CREATE_ROOT:-}" ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=no-create-root spawned=0"; exit 2
  fi
  ROOT_P=$(cd "$RT_LX_CREATE_ROOT" 2>/dev/null && pwd -P)
  if [ -z "$ROOT_P" ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=no-create-root spawned=0"; exit 2
  fi
  LNK_REL=$(printf '%s' "$LNK_GUEST" | sed 's/^[A-Za-z]://; s|\\|/|g; s|^/*||')
  case "/$LNK_REL/" in
    */../*)
      echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=lnk-escapes-root spawned=0"; exit 2 ;;
  esac
  LNK_HOST=$ROOT_P/$LNK_REL
  if [ -L "$LNK_HOST" ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=lnk-symlink spawned=0"; exit 2
  fi
  if [ ! -f "$LNK_HOST" ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=lnk-not-found spawned=0"; exit 2
  fi
  LNK_DIR_P=$(cd "$(dirname "$LNK_HOST")" 2>/dev/null && pwd -P)
  case "$LNK_DIR_P" in
    "$ROOT_P"|"$ROOT_P"/*) ;;
    *)
      echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=lnk-escapes-root spawned=0"; exit 2 ;;
  esac
  if [ "$(wc -c < "$LNK_HOST" | tr -d ' ')" -gt 1048576 ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=too-large spawned=0"; exit 2
  fi
  LX_DIRECT=$(find_lx_direct)
  if [ -z "$LX_DIRECT" ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=no-parser spawned=0"; exit 6
  fi
  LNK_OUT=$("$LX_DIRECT" lnk-parse "$LNK_HOST" 2>&1)
  rc=$?
  if [ $rc -ne 0 ]; then
    reason=$(printf '%s' "$LNK_OUT" | sed -n 's/.*reason=\([a-z-]*\).*/\1/p' | head -1)
    [ -n "$reason" ] || reason=unparseable
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=$reason spawned=0"; exit 2
  fi
  lnk_field() { printf '%s\n' "$LNK_OUT" | sed -n "s/^$1=//p" | head -1; }
  TARGET=$(lnk_field target)
  SHOW=$(lnk_field show)
  LNK_ARGS=$(lnk_field args)
  LNK_CWD=$(lnk_field working_dir)
  case "$SHOW" in
    normal|minimized|maximized) ;;
    *)
      echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=bad-show-command spawned=0"; exit 2 ;;
  esac
  case "$TARGET" in
    [A-Za-z]:\\*|[A-Za-z]:/*) ;;
    *)
      echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=target-not-absolute spawned=0"; exit 2 ;;
  esac
  if [ "$(blen "$TARGET")" -gt 160 ]; then
    echo "menu-launch status=lnk-refused item='$NORM' lnk='$LNK_GUEST' reason=target-too-long spawned=0"; exit 2
  fi
  GUEST_EXE=$TARGET
  EXE=${TARGET##*\\}
  EXE=${EXE##*/}
  # Args precedence: explicit conf args win; absent, the
  # shortcut arguments split under the same quoting rules.
  if [ "$PROFILE_N" = 0 ] && [ -n "$LNK_ARGS" ]; then
    PARSED=$(tokenize "$LNK_ARGS" args)
    rc=$?
    if [ $rc -ne 0 ]; then
      case $rc in
        10) reason=lnk-args-unterminated-quote ;;
        11) reason=lnk-args-empty-arg ;;
        12) reason=lnk-args-too-many-args ;;
        13) reason=lnk-args-arg-too-long ;;
        *)  reason=lnk-args-unparseable ;;
      esac
      echo "menu-launch status=lnk-refused item='$NORM' exe=$EXE reason=$reason spawned=0"; exit 2
    fi
    PROFILE_ARGS=$PARSED
    PROFILE_N=0
    [ -n "$PROFILE_ARGS" ] && PROFILE_N=$(printf '%s\n' "$PROFILE_ARGS" | grep -c '')
  fi
  ;;
*)
  # Run keeps its typed absolute guest path exact (header);
  # every other bare basename resolves under System32.
  [ "$RUN_SET" = 1 ] || GUEST_EXE="C:\\Windows\\System32\\$EXE"
  ;;
esac
case "$EXE" in
  *[/\\\ ]*|.*|"")
    echo "menu-launch status=bad-mapping item='$NORM' exe='$EXE' spawned=0"; exit 2 ;;
esac
case "$EXE" in
  *.exe|*.EXE) ;;
  *) echo "menu-launch status=bad-mapping item='$NORM' exe='$EXE' reason=not-exe-basename spawned=0"; exit 2 ;;
esac

# "Start in" directive (header): one token, absolute guest
# path, <=160 bytes. Shape refused here as bad-mapping;
# existence inside the seat root is the seat's call
# (cwd-refused). Absent directive = empty cwd = create root.
CWD=""
CWD_SET=0
if [ -n "$RAW_CWD" ]; then
  CWD_RAW=${RAW_CWD#cwd:}
  if printf '%s' "$CWD_RAW" | tr -d '\t' | LC_ALL=C grep -q '[[:cntrl:]]'; then
    echo "menu-launch status=bad-mapping item='$NORM' exe=$EXE reason=cwd-control-char spawned=0"; exit 2
  fi
  CWD_PARSED=$(tokenize "$CWD_RAW")
  rc=$?
  if [ $rc -ne 0 ]; then
    case $rc in
      10) reason=cwd-unterminated-quote ;;
      11) reason=cwd-empty ;;
      *)  reason=cwd-not-single-path ;;
    esac
    echo "menu-launch status=bad-mapping item='$NORM' exe=$EXE reason=$reason spawned=0"; exit 2
  fi
  if [ -z "$CWD_PARSED" ]; then
    echo "menu-launch status=bad-mapping item='$NORM' exe=$EXE reason=cwd-empty spawned=0"; exit 2
  fi
  case "$CWD_PARSED" in
    *'
'*)
      echo "menu-launch status=bad-mapping item='$NORM' exe=$EXE reason=cwd-not-single-path spawned=0"; exit 2 ;;
  esac
  CWD=$CWD_PARSED
  if [ "$(blen "$CWD")" -gt 160 ]; then
    echo "menu-launch status=bad-mapping item='$NORM' exe=$EXE reason=cwd-too-long spawned=0"; exit 2
  fi
  case "$CWD" in
    [A-Za-z]:\\*|[A-Za-z]:/*) ;;
    *)
      echo "menu-launch status=bad-mapping item='$NORM' exe=$EXE reason=cwd-not-absolute spawned=0"; exit 2 ;;
  esac
  CWD_SET=1
fi
# Shortcut "Start in" applies only when no LABEL.cwd directive
# was given (explicit conf wins, header). Same shape rules as
# the directive; existence inside the root is the seat's call.
if [ "$CWD_SET" = 0 ] && [ -n "$LNK_CWD" ]; then
  if [ "$(blen "$LNK_CWD")" -gt 160 ]; then
    echo "menu-launch status=lnk-refused item='$NORM' exe=$EXE reason=lnk-working-dir-too-long spawned=0"; exit 2
  fi
  case "$LNK_CWD" in
    [A-Za-z]:\\*|[A-Za-z]:/*) ;;
    *)
      echo "menu-launch status=lnk-refused item='$NORM' exe=$EXE reason=lnk-working-dir-not-absolute spawned=0"; exit 2 ;;
  esac
  CWD=$LNK_CWD
  CWD_SET=1
fi

# CLI args append after profile args; combined argv must fit the
# seat exactly (<=16, each 1..120 bytes, no control chars).
if [ $((PROFILE_N + $#)) -gt 16 ]; then
  echo "menu-launch status=args-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N cli_args=$# reason=too-many-args spawned=0"; exit 2
fi
for a in "$@"; do
  if [ -z "$a" ]; then
    echo "menu-launch status=args-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N reason=empty-arg spawned=0"; exit 2
  fi
  if printf '%s' "$a" | LC_ALL=C grep -q '[[:cntrl:]]'; then
    echo "menu-launch status=args-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N reason=control-char spawned=0"; exit 2
  fi
  if [ "$(blen "$a")" -gt 120 ]; then
    echo "menu-launch status=args-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N reason=arg-too-long spawned=0"; exit 2
  fi
done
# Merge: profile args first, CLI args after. IFS=newline split of
# PROFILE_ARGS is exact (no empty args, no newlines inside);
# set -f keeps glob chars in args literal.
if [ -n "$PROFILE_ARGS" ]; then
  OLDIFS=$IFS; IFS='
'
  set -f
  # shellcheck disable=SC2086
  set -- $PROFILE_ARGS "$@"
  set +f
  IFS=$OLDIFS
fi

# --- launch-plan: required, recorded for this exe, validated ----
PLAN=""
if [ -n "${RT_LAUNCH_PLAN:-}" ]; then
  [ -f "$RT_LAUNCH_PLAN" ] || {
    echo "menu-launch status=no-plan item='$NORM' exe=$EXE reason=explicit-plan-missing spawned=0"
    exit 3; }
  PLAN=$RT_LAUNCH_PLAN
elif [ -n "${RT_STATE_DIR:-}" ] && [ -f "$RT_STATE_DIR/launch-plan.json" ]; then
  PLAN=$RT_STATE_DIR/launch-plan.json
elif [ -f /var/lib/nk-stack/launch-plan.json ]; then
  PLAN=/var/lib/nk-stack/launch-plan.json
fi
[ -n "$PLAN" ] || {
  echo "menu-launch status=no-plan item='$NORM' exe=$EXE spawned=0"; exit 3; }

NK_STACK=${NK_STACK_BIN:-}
if [ -z "$NK_STACK" ]; then
  for cand in ../nk-stack/target/release/nk-stack ../nk-stack/target/debug/nk-stack; do
    if [ -x "$cand" ]; then NK_STACK=$cand; break; fi
  done
fi
if [ -z "$NK_STACK" ] && command -v nk-stack >/dev/null 2>&1; then
  NK_STACK=nk-stack
fi
[ -n "$NK_STACK" ] || {
  echo "menu-launch status=no-validator item='$NORM' exe=$EXE plan=$PLAN spawned=0"; exit 4; }

PLAN_TRIED_PER_EXE=0
while :; do
REPORT=$("$NK_STACK" launch "$EXE" --dry-run --plan "$PLAN" 2>&1)
rc=$?
if [ $rc -ne 0 ]; then
  echo "menu-launch status=malformed-plan item='$NORM' exe=$EXE plan=$PLAN spawned=0"
  printf '%s\n' "$REPORT" | sed 's/^/  nk-stack: /' >&2
  exit 4
fi
case "$REPORT" in
  *"launch-plan: applies to "*)
    break ;;
  *"launch-plan: recorded for "*|*"launch-plan: none recorded"*)
    # Per-exe fallback (header): primary plan is for a
    # different exe; a launch-plan-<exe>.json in the state
    # dir is validated the same way. Explicit plan exact.
    if [ "$PLAN_TRIED_PER_EXE" = 0 ] && [ -z "${RT_LAUNCH_PLAN:-}" ] \
       && [ -n "${RT_STATE_DIR:-}" ] \
       && [ -f "$RT_STATE_DIR/launch-plan-$EXE.json" ]; then
      PLAN_TRIED_PER_EXE=1
      PLAN=$RT_STATE_DIR/launch-plan-$EXE.json
      continue
    fi
    echo "menu-launch status=no-plan item='$NORM' exe=$EXE plan=$PLAN reason=plan-not-for-exe spawned=0"
    exit 3 ;;
  *)
    echo "menu-launch status=malformed-plan item='$NORM' exe=$EXE plan=$PLAN reason=unrecognized-validator-report spawned=0"
    exit 4 ;;
esac
done
# Shim tags from the validated plan, forwarded into the seat
# child env. nk-stack --print-env emits shell-quoted
# export KEY='VAL' lines; parse them, never eval. A line that is
# not exactly that shape, or a key outside the __COMPAT_LAYER /
# RT_SHIM_* contract, refuses the launch here; lx-direct and the
# seat validate again (unknown/malformed/oversize = no spawn).
ENV_LINES=$("$NK_STACK" launch "$EXE" --plan "$PLAN" --print-env 2>/dev/null)
rc=$?
if [ $rc -ne 0 ]; then
  echo "menu-launch status=malformed-plan item='$NORM' exe=$EXE plan=$PLAN reason=print-env-failed spawned=0"
  exit 4
fi
# Build --env KEY=VAL pairs in "$@"-safe form via a temp arg list:
# ENV_ARGS is newline-joined KEY=VAL (values carry no newline:
# plan validation rejects control chars), split with IFS below.
ENV_ARGS=""
SHIM_TAGS=0
if [ -n "$ENV_LINES" ]; then
  OLDIFS=$IFS; IFS='
'
  set -f
  for line in $ENV_LINES; do
    case "$line" in
      "export __COMPAT_LAYER='"*|"export RT_SHIM_"*"='"*) ;;
      *)
        echo "menu-launch status=shim-tags-refused item='$NORM' exe=$EXE reason=bad-env-line spawned=0"
        exit 4 ;;
    esac
    kv=${line#export }
    key=${kv%%=*}
    val=${kv#*=\'}
    val=${val%\'}
    # Undo nk-stack single-quote escaping ('\'' -> ').
    val=$(printf '%s' "$val" | sed "s/'\\\\''/'/g")
    case "$key" in
      __COMPAT_LAYER|RT_SHIM_*) ;;
      *)
        echo "menu-launch status=shim-tags-refused item='$NORM' exe=$EXE reason=unknown-tag-$key spawned=0"
        exit 4 ;;
    esac
    if [ -z "$val" ]; then
      echo "menu-launch status=shim-tags-refused item='$NORM' exe=$EXE reason=empty-tag-$key spawned=0"
      exit 4
    fi
    ENV_ARGS="$ENV_ARGS
$key=$val"
    SHIM_TAGS=$((SHIM_TAGS+1))
  done
  set +f
  IFS=$OLDIFS
fi

# --- seat create-process svc5, default-deny on the seat ---------
LX_DIRECT=$(find_lx_direct)
if [ -z "$LX_DIRECT" ] || [ -z "${RT_SEAT_SHM:-}" ]; then
  echo "menu-launch status=no-seat item='$NORM' exe=$EXE shim_tags=$SHIM_TAGS spawned=0"
  exit 6
fi

# Ring-slot fit, exact: guest exe + NUL + cwd (empty unless a
# LABEL.cwd directive or shortcut "Start in" set it), env
# block (begin marker 7B + per-entry NUL+KEY=VAL + NUL + end
# marker 1B; entries are the shim tags plus RT_SHOW for a
# shortcut mapping), per-arg NUL+arg, against DATA_MAX=240
# (lx-direct lib.rs). The marginal block that pushes it over
# names the refusal: cwd (exe+cwd, or exe+cwd+env where
# exe+env alone fit) = cwd-refused, the RT_SHOW entry =
# lnk-refused, args = args-refused; shim tags alone over keep
# the existing shim-tags-refused path below, unchanged. Never
# truncated, never dropped to fit.
PAYLOAD_BASE=$(( $(blen "$GUEST_EXE") + 1 ))
PAYLOAD_CWD=$((PAYLOAD_BASE + $(blen "$CWD")))
SHOW_BYTES=0
[ "$LNK_SET" = 1 ] && SHOW_BYTES=$((1 + 8 + $(blen "$SHOW")))
ENV_BYTES=0
if [ "$SHIM_TAGS" -gt 0 ] || [ "$LNK_SET" = 1 ]; then
  ENV_BYTES=$((1 + 7 + 1 + 1 + SHOW_BYTES))
  OLDIFS=$IFS; IFS='
'
  set -f
  for kv in $ENV_ARGS; do
    [ -n "$kv" ] && ENV_BYTES=$((ENV_BYTES + 1 + $(blen "$kv")))
  done
  set +f
  IFS=$OLDIFS
fi
PAYLOAD_NOARGS=$((PAYLOAD_CWD + ENV_BYTES))
PAYLOAD=$PAYLOAD_NOARGS
for a in "$@"; do PAYLOAD=$((PAYLOAD + 1 + $(blen "$a"))); done
if [ "$PAYLOAD" -gt 240 ]; then
  if [ "$PAYLOAD_CWD" -gt 240 ]; then
    echo "menu-launch status=cwd-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N shim_tags=$SHIM_TAGS reason=payload-$PAYLOAD_CWD-over-ring-max-240 spawned=0"
    exit 2
  fi
  if [ "$PAYLOAD_NOARGS" -gt 240 ] && [ "$CWD_SET" = 1 ] \
     && [ $((PAYLOAD_BASE + ENV_BYTES)) -le 240 ]; then
    echo "menu-launch status=cwd-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N shim_tags=$SHIM_TAGS reason=payload-$PAYLOAD_NOARGS-over-ring-max-240 spawned=0"
    exit 2
  fi
  SHOW_MARGINAL=$SHOW_BYTES
  [ "$SHIM_TAGS" = 0 ] && SHOW_MARGINAL=$((SHOW_MARGINAL + 10))
  if [ "$PAYLOAD_NOARGS" -gt 240 ] && [ "$LNK_SET" = 1 ] \
     && [ $((PAYLOAD_NOARGS - SHOW_MARGINAL)) -le 240 ]; then
    echo "menu-launch status=lnk-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N shim_tags=$SHIM_TAGS reason=payload-$PAYLOAD_NOARGS-over-ring-max-240 spawned=0"
    exit 2
  fi
  if [ "$PAYLOAD_NOARGS" -le 240 ]; then
    echo "menu-launch status=args-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N shim_tags=$SHIM_TAGS reason=payload-$PAYLOAD-over-ring-max-240 spawned=0"
    exit 2
  fi
fi

# Forward tags: --env KEY=VAL ... -- <child args>. No tags and
# no shortcut = no --env pairs; the seat strips inherited shim
# vars and RT_SHOW either way. A shortcut always forwards its
# "Run:" state as RT_SHOW, normal included, so the child env
# proves the exact value.
set -- -- "$@"
if [ "$LNK_SET" = 1 ]; then
  set -- --env "RT_SHOW=$SHOW" "$@"
fi
if [ -n "$ENV_ARGS" ]; then
  OLDIFS=$IFS; IFS='
'
  set -f
  for kv in $ENV_ARGS; do
    [ -n "$kv" ] && set -- --env "$kv" "$@"
  done
  set +f
  IFS=$OLDIFS
fi
if [ "$CWD_SET" = 1 ]; then
  set -- --cwd "$CWD" "$@"
  OUT=$("$LX_DIRECT" client "$RT_SEAT_SHM" create-process "$GUEST_EXE" "$@" 2>&1)
else
  OUT=$("$LX_DIRECT" client "$RT_SEAT_SHM" create-process "$GUEST_EXE" - "$@" 2>&1)
fi
case "$OUT" in
  refused=env*)
    if [ "$SHIM_TAGS" = 0 ] && [ "$LNK_SET" = 1 ]; then
      echo "menu-launch status=lnk-refused item='$NORM' exe=$EXE shim_tags=$SHIM_TAGS spawned=0"
    else
      echo "menu-launch status=shim-tags-refused item='$NORM' exe=$EXE shim_tags=$SHIM_TAGS spawned=0"
    fi
    printf '%s\n' "$OUT" | sed 's/^/  lx-direct: /' >&2
    exit 4 ;;
  refused=cwd*)
    echo "menu-launch status=cwd-refused item='$NORM' exe=$EXE shim_tags=$SHIM_TAGS spawned=0"
    printf '%s\n' "$OUT" | sed 's/^/  lx-direct: /' >&2
    exit 2 ;;
  refused=payload*)
    echo "menu-launch status=args-refused item='$NORM' exe=$EXE profile_args=$PROFILE_N shim_tags=$SHIM_TAGS spawned=0"
    printf '%s\n' "$OUT" | sed 's/^/  lx-direct: /' >&2
    exit 2 ;;
esac
SEAT_STATUS=$(printf '%s' "$OUT" | sed -n 's/^status=\(-\?[0-9]*\).*/\1/p' | head -1)
if [ -z "$SEAT_STATUS" ]; then
  echo "menu-launch status=no-seat item='$NORM' exe=$EXE shim_tags=$SHIM_TAGS spawned=0"
  printf '%s\n' "$OUT" | sed 's/^/  lx-direct: /' >&2
  exit 6
fi
# STATUS_INVALID_PARAMETER 0xC000000D as signed i32: with tags
# sent, the seat refused the env block (unknown/malformed/
# other-exe tags); nothing spawned either way.
if [ "$SEAT_STATUS" = "-1073741811" ] && [ "$SHIM_TAGS" -gt 0 ]; then
  echo "menu-launch status=shim-tags-refused item='$NORM' exe=$EXE seat_status=$SEAT_STATUS shim_tags=$SHIM_TAGS spawned=0"
  exit 4
fi
if [ "$SEAT_STATUS" = "-1073741811" ] && [ "$LNK_SET" = 1 ]; then
  echo "menu-launch status=lnk-refused item='$NORM' exe=$EXE seat_status=$SEAT_STATUS shim_tags=$SHIM_TAGS spawned=0"
  exit 4
fi
# STATUS_OBJECT_PATH_NOT_FOUND 0xC000003A as signed i32: the
# seat could not resolve the "Start in" cwd to a directory
# inside its create root (nonexistent / a file / escaping);
# nothing spawned. Distinct from a missing exe (NOT_FOUND).
if [ "$SEAT_STATUS" = "-1073741766" ] && [ "$CWD_SET" = 1 ]; then
  echo "menu-launch status=cwd-refused item='$NORM' exe=$EXE seat_status=$SEAT_STATUS shim_tags=$SHIM_TAGS spawned=0"
  exit 6
fi
# STATUS_ACCESS_DENIED 0xC0000022 as signed i32.
if [ "$SEAT_STATUS" = "-1073741790" ]; then
  echo "menu-launch status=denied-not-allowlisted item='$NORM' exe=$EXE seat_status=$SEAT_STATUS shim_tags=$SHIM_TAGS spawned=0"
  exit 5
fi
PID=$(printf '%s' "$OUT" | sed -n 's/.*payload=pid=\([0-9][0-9]*\).*/\1/p' | head -1)
if [ "$SEAT_STATUS" != "0" ] || [ -z "$PID" ]; then
  echo "menu-launch status=seat-refused item='$NORM' exe=$EXE seat_status=$SEAT_STATUS shim_tags=$SHIM_TAGS spawned=0"
  exit 6
fi

# Final status lines below use printf, never echo: a Run
# guest path carries backslashes (\rt-... is not a CR).
DRAIN=$("$LX_DIRECT" client "$RT_SEAT_SHM" stdio-drain "$PID" 2>&1)
rc=$?
EXIT_CODE=$(printf '%s' "$DRAIN" | sed -n 's/.*exit_code=\(-\?[0-9]*\).*/\1/p' | head -1)
REAPED=$(printf '%s' "$DRAIN" | sed -n 's/.*reaped=\([0-9]\).*/\1/p' | head -1)
printf '%s\n' "$DRAIN" | sed 's/^/  /'
if [ $rc -ne 0 ] || [ -z "$EXIT_CODE" ] || [ "$REAPED" != "1" ]; then
  printf '%s\n' "menu-launch status=launched-unreaped$PROG_FIELD profile_args=$PROFILE_N cwd_set=$CWD_SET lnk_set=$LNK_SET show=${SHOW:-none} item='$NORM' exe=$EXE pid=$PID shim_tags=$SHIM_TAGS spawned=1"
  exit 7
fi
printf '%s\n' "menu-launch status=launched$PROG_FIELD profile_args=$PROFILE_N cwd_set=$CWD_SET lnk_set=$LNK_SET show=${SHOW:-none} item='$NORM' exe=$EXE pid=$PID exit_code=$EXIT_CODE reaped=1 shim_tags=$SHIM_TAGS spawned=1"
exit 0
