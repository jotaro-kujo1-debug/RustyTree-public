#!/usr/bin/env python3
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import explorer_split as es
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print("FAIL", name)
def raises(fn):
    try: fn(); return False
    except ValueError: return True

# toggle contract: off by default, default-on/fullscreen refused
c = es.config()
ck("default-off", c["virtual_desktop"] is False
   and c["virtual_desktop_default"] is False)
ck("toggle-on", es.config(virtual_desktop=True)["virtual_desktop"] is True)
ck("default-on-refused", raises(lambda: es.config(virtual_desktop_default=True)))
ck("fullscreen-refused", raises(lambda: es.config(fullscreen=True)))
ck("icons-kde", c["icons_owner"] == "kde" and c["boss"] == "kwin")
ck("established-false", c["established"] is False)

# launch shape: only toggled on, windowed, never screen-sized
ck("argv-off-refused", raises(lambda: es.explorer_argv(c)))
a = es.explorer_argv(es.config(virtual_desktop=True))
ck("argv-shape", a[:2] == ["wine", "explorer"]
   and a[2] == "/desktop=rustytree-shell,1600x900"
   and a[3] == "explorer.exe")
ck("argv-fullscreen-refused", raises(lambda: es.explorer_argv(
    es.config(virtual_desktop=True), width=1920, height=900)))
ck("argv-tall-refused", raises(lambda: es.explorer_argv(
    es.config(virtual_desktop=True), width=800, height=1080)))
ck("argv-wrong-exe", raises(lambda: es.explorer_argv(
    es.config(virtual_desktop=True), exe="RetroBar.exe")))

# region model
pieces = es.layout()
by = {p["id"]: p for p in pieces}
ck("kinds", [p["kind"] for p in pieces]
   == ["taskbar", "tray", "start-popup", "icons"])
ck("taskbar-bottom", by["taskbar"]["crop"] == (0, 860, 1380, 40)
   and by["taskbar"]["place"][1] == 1040)
ck("tray-partition", by["tray"]["crop"] == (1380, 860, 220, 40)
   and by["tray"]["place"] == (1700, 1040, 220, 40))
ck("popup-above-strip", by["start-popup"]["crop"] == (0, 300, 420, 560)
   and by["start-popup"]["place"] == (0, 480, 420, 560))
ck("icons-no-crop", by["icons"]["crop"] is None
   and by["icons"]["boss"] == "kde" and by["icons"]["drag"] == "kde")
ck("layout-fullscreen-refused",
   raises(lambda: es.layout(desktop=(1920, 900))))
ck("layout-bad-menu", raises(lambda: es.layout(menu=(420, 900))))
dup = [dict(p) for p in pieces]; dup[1] = dict(dup[0])
ck("duplicate-refused", raises(lambda: es.validate_pieces(dup)))
ov = [dict(p) for p in pieces]
ov[1] = dict(ov[1], crop=(100, 860, 220, 40))
ck("overlap-refused", raises(lambda: es.validate_pieces(ov)))
oob = [dict(p) for p in pieces]
oob[0] = dict(oob[0], crop=(0, 880, 1380, 40))
ck("oob-refused", raises(lambda: es.validate_pieces(oob)))
ic = [dict(p) for p in pieces]
ic[3] = dict(ic[3], crop=(0, 0, 100, 100))
ck("icons-crop-refused", raises(lambda: es.validate_pieces(ic)))

# demand paging: only clicked piece resident
pg = es.Pager(pieces)
ck("none-resident", pg.resident == set())
ck("page-in-taskbar", "page-in taskbar" in pg.page_in("taskbar")
   and pg.resident == {"taskbar"})
ck("untouched-not-drawn", "start-popup" not in pg.resident
   and "tray" not in pg.resident)
ck("page-in-icons-kde", "route=kde-icons" in pg.page_in("icons")
   and "icons" not in pg.resident)
ck("page-in-unknown", raises(lambda: pg.page_in("nope")))
ck("page-out", pg.page_out("taskbar") == "page-out taskbar"
   and pg.resident == set())

# click mapping back into Explorer, stale refused whole
r = pg.click("taskbar", 10, 20, pg.generation)
ck("click-map", r.startswith("click taskbar explorer=")
   and "route=explorer-input" in r and "taskbar" in pg.resident)
# placed taskbar width 1700 -> crop width 1380; x=850 maps to 690
ck("click-scale", "explorer=690,880" in pg.click(
    "taskbar", 850, 20, pg.generation))
ck("click-tray-map", "explorer=1490,880" in pg.click(
    "tray", 110, 20, pg.generation))
ck("click-popup-map", "explorer=210,580" in pg.click(
    "start-popup", 210, 280, pg.generation))
ck("click-stale-gen", pg.click("taskbar", 1, 1, 99).startswith(
    "refused stale-generation"))
ck("click-unknown", pg.click("nope", 1, 1, pg.generation).startswith(
    "refused unknown-piece"))
ck("click-oob", pg.click("taskbar", 99999, 1, pg.generation).startswith(
    "refused click-out-of-piece"))
ck("click-icons-refused", pg.click("icons", 1, 1, pg.generation)
   == "refused icons-are-kde drag=kde")
g = pg.relayout(es.layout())
ck("relayout-bumps-gen", g == 2 and pg.resident == set())
ck("old-gen-now-stale", pg.click("taskbar", 1, 1, 1).startswith(
    "refused stale-generation"))

# records + glued plasma-shell/weston-nest routing as-is
recs = es.piece_records(pg)
ck("records", recs[-1] == "established=false"
   and any(r.startswith("piece|taskbar|taskbar|0,860,1380,40|kwin|")
           for r in recs)
   and any(r == "piece|icons|icons|none|kde|0" for r in recs))
st = ("guest|awake\nwin|linux:1|dolphin|Home|1|none\n"
      "win|hwnd:9|notepad|Untitled|0|none\nestablished=false\n")
ck("glue-linux-focused-toggle", es.shell_click(st, "linux:1")
   == "task minimize linux:1 route=kwin-minimize toggle=1")
ck("glue-guest-click", es.shell_click(st, "hwnd:9")
   == "click hwnd:9 route=guest-focus")
ck("glue-stale", es.shell_click(st, "linux:zzz").startswith(
    "refused stale-window"))
ck("glue-start", "tray-click|tray:start" in es.shell_click(st, "start"))
ck("glue-start-asleep", "power-on-available" in es.shell_click(
    "guest|asleep\nestablished=false\n", "start"))
ck("glue-dup-state-refused", raises(lambda: es.shell_click(
    "win|linux:1|a|A|0|none\nwin|linux:1|a|A|0|none\n", "linux:1")))

print(f"explorer-split PASS={P} FAIL={F}")
sys.exit(1 if F else 0)
