#!/usr/bin/env python3
"""Open-Shell / RetroBar under Wine behind Plasma Start widget.

Relevance: one shell, real menu/bar behavior not widget pretending.
Mikal 2026-12-23 ~20:36 "openshell stubs route on wine may be
better", ~20:39 "retrobar under wine could replace this", stub
widget lol. PC proof: Start widget click opens Olive Power on
Windows popup, placeholder face only.

Membrane, established=false. No Wine/Open-Shell/RetroBar run here,
no PC/VM touch, no donor binaries in repo. Glue as-is shapes:
dedicated Wine prefix, stub shell-folder entries, seat click
record -> menu-open intent, fail closed guest asleep.
"""
import os

PREFIX = "~/.local/share/rustytree/wineprefix-shell"
STATE = "~/.local/share/rustytree/shell-state.txt"
CLICKS = "~/.local/share/rustytree/clicks.log"

# Current Open-Shell exe is StartMenu.exe (older ClassicStartMenu.exe).
OPENSHELL_EXES = ("StartMenu.exe", "ClassicStartMenu.exe")
RETROBAR_EXE = "RetroBar.exe"

def parse_guest(state_text):
    """guest|awake/asleep from shell-state.txt. Unknown/missing/
    duplicate guest lines refuse whole (fail closed)."""
    seen = []
    for raw in state_text.splitlines():
        line = raw.strip()
        if line.startswith("guest|"):
            seen.append(line)
    if len(seen) != 1:
        raise ValueError("refused guest-state %d lines" % len(seen))
    if seen[0] == "guest|awake":
        return True
    if seen[0] == "guest|asleep":
        return False
    raise ValueError("refused guest-state %r" % seen[0])

def power_entry(guest_awake):
    """State-aware power button, same both sides, clean shutdown
    only, never hard-kill as normal shutdown."""
    if guest_awake:
        return {"id": "power", "title": "Shut down Windows",
                "route": "seat svc84 shutdown-clean"}
    return {"id": "power", "title": "Power on Windows",
            "route": "power-on-available"}

def stub_entries(guest_awake, linux_programs, winapps_shortcuts):
    """Stub COM/shell-folder menu entries: Linux Programs direct,
    WinApps shortcuts guest, power state-aware. Names bounded,
    duplicates/empty/control refused whole."""
    entries, seen = [], set()
    for side, names in (("linux", linux_programs),
                        ("winapps", winapps_shortcuts)):
        if len(names) > 128:
            raise ValueError("refused too-many %s" % side)
        for name in names:
            if (not name or len(name) > 128 or name != name.strip()
                    or any(ord(c) < 32 for c in name)
                    or "|" in name):
                raise ValueError("refused bad-entry %r" % name)
            key = (side, name.lower())
            if key in seen:
                raise ValueError("refused duplicate %s %s" % key)
            seen.add(key)
            entries.append({
                "id": "%s:%s" % (side, name), "title": name,
                "folder": "Programs",
                "route": ("linux-direct" if side == "linux"
                          else "winapps-guest")})
    entries.append(power_entry(guest_awake))
    return entries

def launcher_argv(face, exe_path, prefix=PREFIX):
    """Host launcher shape. face=openshell|retrobar. Dedicated
    prefix env, wine exe, no shell string. Bad face/exe refused."""
    base = os.path.basename(exe_path or "")
    if face == "openshell" and base not in OPENSHELL_EXES:
        raise ValueError("refused openshell exe %r" % base)
    if face == "retrobar" and base != RETROBAR_EXE:
        raise ValueError("refused retrobar exe %r" % base)
    if face not in ("openshell", "retrobar"):
        raise ValueError("refused face %r" % face)
    if not exe_path or any(ord(c) < 32 for c in exe_path):
        raise ValueError("refused exe path")
    return {"env": {"WINEPREFIX": os.path.expanduser(prefix),
                    "WINEDEBUG": "-all"},
            "argv": ["wine", exe_path]}

def install_argv(setup_exe, prefix=PREFIX):
    """Open-Shell quiet StartMenu-only install shape into prefix.
    ADDLOCAL=StartMenu per upstream discussion. Not run here."""
    if os.path.basename(setup_exe or "") == "":
        raise ValueError("refused setup exe")
    return {"env": {"WINEPREFIX": os.path.expanduser(prefix)},
            "argv": ["wine", setup_exe, "/qn", "ADDLOCAL=StartMenu",
                     "NOSTART=1"]}

def click_intent(state_text, click_record):
    """Plasma Start click record (clicks.log) -> menu-open intent.
    Awake: open host menu + guest intent. Asleep: fail closed
    power-on-available, menu face still host-side, no guest call.
    Unknown records refused, widget route claim never trusted."""
    awake = parse_guest(state_text)
    rec = (click_record or "").strip()
    if not rec.startswith("start"):
        return ["refused unknown-click %s" % rec]
    if awake:
        return ["menu-open host-wine", "svc86 tray-click|tray:start",
                "power-entry Shut down Windows"]
    return ["menu-open host-wine", "power-on-available",
            "power-entry Power on Windows"]

def start_hook_argv(exe_path, prefix=PREFIX, action="toggle"):
    """RetroBar start intent -> Open-Shell menu in SAME prefix.
    Windows chain: RetroBar start simulates WinKey; Open-Shell
    DLL injected in explorer Shell_TrayWnd thread hooks WinKey
    (Controls>Windows Key opens Open-Shell). Wine chain breaks:
    no real explorer tray/start button for hook to land on, KDE
    owns Super. Glue bypasses WinKey: second StartMenu.exe
    instance -toggle/-open via single-instance mutex."""
    if action not in ("toggle", "open"):
        raise ValueError("refused start action %r" % action)
    base = launcher_argv("openshell", exe_path, prefix)
    base["argv"] = base["argv"] + ["-" + action]
    return base

def start_hook_intent(record, exe_path, prefix=PREFIX, resident=False):
    """retrobar-start record -> ordered steps. Resident first:
    plain StartMenu.exe launch installs hook/mutex, then toggle.
    Unknown record refused whole, never WinKey simulation."""
    rec = (record or "").strip()
    if rec not in ("retrobar-start", "start", "tray-click|tray:start"):
        return ["refused unknown-start-record %s" % rec]
    steps = []
    if not resident:
        steps.append({"step": "ensure-resident",
                      **launcher_argv("openshell", exe_path, prefix)})
    steps.append({"step": "toggle-menu",
                  **start_hook_argv(exe_path, prefix, "toggle")})
    steps.append("established=false")
    return steps

SHELL_CLASSES = ("Progman", "Shell_TrayWnd", "WorkerW",
                 "Shell_SecondaryTrayWnd")

def is_wine_desktop_shell(win):
    """Weird generic button = Wine desktop/explorer shell window.
    Closing it kills desktop icons (Mikal PC 2026-12-23). Filter
    from RetroBar task list, NEVER close/hide the window itself."""
    cls = (win.get("class") or "").strip()
    title = (win.get("title") or "").strip()
    proc = os.path.basename(win.get("process") or "").lower()
    if cls in SHELL_CLASSES:
        return True
    return proc == "explorer.exe" and title == ""

def filter_task_windows(windows):
    """Drop shell windows from task buttons, keep real apps.
    Returns (kept, filtered) so caller logs, never closes."""
    kept, filtered = [], []
    for w in windows:
        (filtered if is_wine_desktop_shell(w) else kept).append(w)
    return kept, filtered

def retrobar_no_tear_settings():
    """Tearing in our Wine face setup: RetroBar Advanced >
    Use software rendering, settings.json UseSoftwareRendering
    true in %LOCALAPPDATA%\\RetroBar\\settings.json, restart
    RetroBar (WPF init). Workaround in our setup, labelled."""
    return {"UseSoftwareRendering": True,
            "settings_path": "%LOCALAPPDATA%\\RetroBar\\settings.json",
            "restart_required": True}

def face_verdict():
    """Evidence verdict, see README sources. Open-Shell native C++
    Win32/COM, StartMenu-only install, Wine explorer startmenu
    IShellFolder exists. RetroBar WPF net6/net10-windows needs
    .NET Desktop Runtime in prefix, Wine Mono WPF incomplete,
    ManagedShell expects real Explorer tray/AppBar. Menu face:
    Open-Shell wins. Bar face: RetroBar guest truth, host twin
    only if WPF-in-prefix proves on PC."""
    return {"menu_face": "openshell-wine",
            "bar_face": "retrobar-wine-pc-running-start-hook-pending",
            "retrobar_host_twin": "pc-running-2026-12-23-start-dead-tearing"}

if __name__ == "__main__":
    import sys
    state = open(os.path.expanduser(STATE)).read() \
        if os.path.exists(os.path.expanduser(STATE)) else "guest|asleep\n"
    rec = sys.argv[1] if len(sys.argv) > 1 else "start"
    for line in click_intent(state, rec):
        print(line)
    print("established=false")
