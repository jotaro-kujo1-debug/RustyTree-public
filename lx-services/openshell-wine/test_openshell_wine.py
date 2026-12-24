#!/usr/bin/env python3
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import openshell_wine as ow
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print("FAIL", name)
def raises(fn):
    try: fn(); return False
    except ValueError: return True

ck("awake", ow.parse_guest("guest|awake\nestablished=false\n") is True)
ck("asleep", ow.parse_guest("guest|asleep\n") is False)
ck("missing-guest-refused", raises(lambda: ow.parse_guest("win|x\n")))
ck("dup-guest-refused", raises(lambda: ow.parse_guest("guest|awake\nguest|asleep\n")))
ck("bad-guest-refused", raises(lambda: ow.parse_guest("guest|maybe\n")))
e = ow.stub_entries(False, ["Dolphin", "Brave"], ["Notepad"])
ck("entries", [x["id"] for x in e] ==
   ["linux:Dolphin", "linux:Brave", "winapps:Notepad", "power"])
ck("power-asleep", e[-1]["title"] == "Power on Windows"
   and e[-1]["route"] == "power-on-available")
e2 = ow.stub_entries(True, [], [])
ck("power-awake", e2[-1]["title"] == "Shut down Windows"
   and "shutdown-clean" in e2[-1]["route"])
ck("dup-entry-refused", raises(lambda: ow.stub_entries(True, ["A", "a"], [])))
ck("bad-entry-refused", raises(lambda: ow.stub_entries(True, ["a|b"], [])))
ck("empty-entry-refused", raises(lambda: ow.stub_entries(True, [""], [])))
a = ow.launcher_argv("openshell", "C:/Program Files/Open-Shell/StartMenu.exe")
ck("openshell-argv", a["argv"][0] == "wine"
   and a["env"]["WINEPREFIX"].endswith("wineprefix-shell"))
ck("classic-exe-ok", ow.launcher_argv(
    "openshell", "x/ClassicStartMenu.exe")["argv"][0] == "wine")
ck("retrobar-argv", ow.launcher_argv(
    "retrobar", "x/RetroBar.exe")["argv"][1].endswith("RetroBar.exe"))
ck("wrong-exe-refused", raises(lambda: ow.launcher_argv("openshell", "x/evil.exe")))
ck("bad-face-refused", raises(lambda: ow.launcher_argv("kde", "x/StartMenu.exe")))
i = ow.install_argv("OpenShellSetup.exe")
ck("install-shape", "ADDLOCAL=StartMenu" in i["argv"] and "/qn" in i["argv"])
ck("click-awake", ow.click_intent("guest|awake\n", "start route=x") ==
   ["menu-open host-wine", "svc86 tray-click|tray:start",
    "power-entry Shut down Windows"])
ck("click-asleep-failclosed", ow.click_intent("guest|asleep\n", "start") ==
   ["menu-open host-wine", "power-on-available",
    "power-entry Power on Windows"])
ck("click-unknown-refused",
   ow.click_intent("guest|awake\n", "click linux:1")[0].startswith("refused"))
v = ow.face_verdict()
ck("verdict", v["menu_face"] == "openshell-wine"
   and "pc-running" in v["retrobar_host_twin"])
h = ow.start_hook_argv("C:/Program Files/Open-Shell/StartMenu.exe")
ck("hook-toggle", h["argv"][-1] == "-toggle" and h["argv"][0] == "wine")
ck("hook-open", ow.start_hook_argv("x/StartMenu.exe", action="open")["argv"][-1] == "-open")
ck("hook-bad-action", raises(lambda: ow.start_hook_argv("x/StartMenu.exe", action="kill")))
ck("hook-wrong-exe", raises(lambda: ow.start_hook_argv("x/RetroBar.exe")))
st = ow.start_hook_intent("retrobar-start", "x/StartMenu.exe")
ck("hook-resident-first", st[0]["step"] == "ensure-resident"
   and st[1]["step"] == "toggle-menu" and st[1]["argv"][-1] == "-toggle")
st2 = ow.start_hook_intent("retrobar-start", "x/StartMenu.exe", resident=True)
ck("hook-resident-skip", st2[0]["step"] == "toggle-menu")
ck("hook-unknown-refused",
   ow.start_hook_intent("click linux:1", "x/StartMenu.exe")[0].startswith("refused"))
wins = [{"class": "Progman", "title": "", "process": "explorer.exe"},
        {"class": "Shell_TrayWnd", "title": "", "process": "explorer.exe"},
        {"class": "", "title": "", "process": "explorer.exe"},
        {"class": "Notepad", "title": "Untitled", "process": "notepad.exe"}]
kept, filt = ow.filter_task_windows(wins)
ck("shell-filtered", len(filt) == 3 and kept[0]["title"] == "Untitled")
ck("shell-never-close", ow.is_wine_desktop_shell(wins[0]) is True)
nt = ow.retrobar_no_tear_settings()
ck("no-tear", nt["UseSoftwareRendering"] is True and nt["restart_required"])
print("openshell-wine PASS=%d FAIL=%d" % (P, F))
sys.exit(1 if F else 0)
