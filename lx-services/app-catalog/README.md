# app-catalog — unified icons/catalog (svc88, membrane)

Relevance: seat ring owns shared truth both sides paint into; same
icon/profile/saves both sides is core to one root/session/shell/
profile. Host RetroBar-Wine twin (PC-proven running 2026-12-23
~20:45 PST), guest native apps, and Plasma Start/tasks widgets
paint ONE app list instead of three invented ones.

Record, next free seat id after svc87 frame/input:

    app|<id>|<name>|<icon-ref>|<icon-sha256|->|<host|guest|host+guest>|
        <preferred>|<profile-ref>|<save-ref>|<start 0/1>

- `catalog.py`: validate/parse/roundtrip, merge host+guest with
  dedupe (sides union, right-click `choices` side preserved),
  conflicting name/icon/profile/save for one id refuses whole,
  `-` icon hash yields to a real sha256, two real hashes differ
  refuses. `from_desktop` (host .desktop), `from_guest_start`
  (svc86 `tray-add|app:<id>|<name>` + `icon:<id>` markers;
  identity/profile/Start markers skipped), `menu_entries`,
  `launch_route` intent only.
- Glue: `plasma_shell.parse_state` accepts `app|` lines (duplicate
  id refused); `shell_bridge.build_state(..., catalog_records=)`
  validates+dedupes catalog into `shell-state.txt` atomically
  (bad catalog refuses whole publish, old bar untouched); sink
  `launch <id> [side=host|guest]` re-validates against state,
  stale/unavailable-side/guest-asleep refused fail closed.

Tests (container): `python3 test_catalog.py` PASS=28 FAIL=0;
plasma-shell PASS=43, shell_bridge PASS=18, openshell-wine
PASS=21, all FAIL=0.

Limits, exact: membrane only, established=false always. No seat
transport run for svc88 yet, no guest agent originating catalog
records, no icon files hashed from a real prefix/guest, no
RetroBar/Open-Shell face painting this list on PC, no launch
executed. No PC/VM/guest touched.

Next seam: launch split consuming catalog (instant host-local/
managed vs warm guest-native/game, right-click side choice already
carried), then overlay watcher/profile swap-back. Guest agent
originating svc88 + host face painting it need Mikal exact yes
for any PC/guest run.
