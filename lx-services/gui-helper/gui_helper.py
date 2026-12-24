#!/usr/bin/env python3
"""RustyTree GUI helper: installs + Windows-feel buttons, no terminal needed.

Relevance: removes terminal friction from the runnable Wine + WinApps +
guest conglomerate. Glue as-is, buggy acceptable.

Safe defaults: nothing runs on launch. Every action first builds an exact
command (pure functions below, unit-tested), shows it in the GUI log, and
only runs when the user clicks the button. Test mode (on by default, or
--dry-run) logs the command and runs nothing. No sudo, no deletion, no
password handling, nothing bound to any network address.

Tkinter is imported lazily so the command-building core tests anywhere.
Fedora package if the window will not open: python3-tkinter.
"""
import argparse
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

MUSE_URL = "https://muse.ai"
GUEST_NAME = "Mikals"
SNAPSHOT_NAME = "pre-winapps-patch-20261223"
APPS_DIR = Path.home() / ".local" / "share" / "applications"
SHARED_FOLDERS = ["Desktop", "Documents", "Downloads", "Pictures"]
BROWSERS = ["brave", "brave-browser", "chromium", "chromium-browser",
            "google-chrome", "google-chrome-stable"]


# ---------- pure command construction (no execution here) ----------

def linux_home_to_guest(path, home=None):
    """Map a file under the Linux home to the guest's \\\\tsclient\\home view.

    WinApps/FreeRDP shares the Linux home into the guest, so
    ~/Downloads/setup.exe is \\\\tsclient\\home\\Downloads\\setup.exe there.
    Raises ValueError for anything outside home (fail closed, exact reason).
    """
    home = Path(home) if home else Path.home()
    p = Path(path).expanduser()
    try:
        rel = p.resolve().relative_to(home.resolve())
    except ValueError:
        raise ValueError(
            f"{p} is outside your home folder. Move it into Downloads "
            "first so the guest can see it.")
    return "\\\\tsclient\\home\\" + "\\".join(rel.parts)


def build_install_command(path, target, home=None):
    """Exact argv to install/run an .exe/.msi. target: 'guest' or 'wine'."""
    p = Path(path).expanduser()
    suffix = p.suffix.lower()
    if suffix not in (".exe", ".msi"):
        raise ValueError(f"Only .exe and .msi installers are handled, not {suffix or 'no extension'}.")
    if target == "guest":
        guest_path = linux_home_to_guest(p, home=home)
        # winapps manual "<windows path>" runs it in the guest over RAIL.
        return ["winapps", "manual", guest_path]
    if target == "wine":
        if suffix == ".msi":
            return ["wine", "msiexec", "/i", str(p)]
        return ["wine", str(p)]
    raise ValueError(f"Unknown install target: {target!r} (want 'guest' or 'wine')")


def build_open_winapps_command():
    """Open the Windows desktop through WinApps (known-good on Mikal's PC)."""
    return ["winapps", "windows"]


def build_muse_command(which=shutil.which):
    """Open Muse as an app-style browser window, xdg-open fallback."""
    for browser in BROWSERS:
        exe = which(browser)
        if exe:
            return [exe, f"--app={MUSE_URL}"]
    return ["xdg-open", MUSE_URL]


def build_folder_command(name, home=None):
    if name not in SHARED_FOLDERS:
        raise ValueError(f"Unknown shared folder: {name!r}")
    home = Path(home) if home else Path.home()
    return ["xdg-open", str(home / name)]


def build_guest_status_commands(guest=GUEST_NAME):
    """Read-only status only: state + snapshots. Nothing changes the guest."""
    return [
        ["virsh", "-c", "qemu:///system", "domstate", guest],
        ["virsh", "-c", "qemu:///system", "snapshot-list", guest],
    ]


def format_command(argv):
    return shlex.join(argv)


# ---------- WinApps launcher scan / show-hide (reversible) ----------

def parse_desktop_file(path):
    """Return {'name':..., 'hidden':bool} from a .desktop file."""
    name = Path(path).stem
    hidden = False
    try:
        for line in Path(path).read_text(errors="replace").splitlines():
            if line.startswith("Name=") and line[5:].strip():
                name = line[5:].strip()
            elif line.strip().lower() == "nodisplay=true":
                hidden = True
    except OSError:
        pass
    return {"name": name, "hidden": hidden}


def scan_winapps_launchers(apps_dir=None):
    """Exact list of winapps-*.desktop launchers, sorted by display name."""
    apps_dir = Path(apps_dir) if apps_dir else APPS_DIR
    found = []
    if apps_dir.is_dir():
        for f in sorted(apps_dir.glob("winapps-*.desktop")):
            info = parse_desktop_file(f)
            found.append({"path": f, "file": f.name,
                          "name": info["name"], "hidden": info["hidden"]})
    return sorted(found, key=lambda a: a["name"].lower())


def set_launcher_hidden(path, hidden):
    """Set NoDisplay=true/false in place. Backup first, never delete.

    Returns the backup path. Reversible: call again with hidden=False.
    """
    path = Path(path)
    text = path.read_text(errors="replace")
    backup = path.with_suffix(path.suffix + ".gui-helper.bak")
    if not backup.exists():
        backup.write_text(text)
    lines = [l for l in text.splitlines()
             if not l.strip().lower().startswith("nodisplay=")]
    if hidden:
        # NoDisplay belongs in [Desktop Entry]; appending at end of that
        # section is fine for these generated launchers (single section).
        lines.append("NoDisplay=true")
    path.write_text("\n".join(lines) + "\n")
    return backup


# ---------- execution (only ever called from a button click) ----------

def run_command(argv, dry_run, log):
    log("$ " + format_command(argv))
    if dry_run:
        log("  (test mode: not run. Untick Test mode, then click again.)")
        return None
    try:
        return subprocess.Popen(argv)
    except OSError as e:
        log(f"  could not start: {e}")
        return None


def run_capture(argv, dry_run, log):
    log("$ " + format_command(argv))
    if dry_run:
        log("  (test mode: not run.)")
        return ""
    try:
        out = subprocess.run(argv, capture_output=True, text=True, timeout=30)
        text = (out.stdout + out.stderr).strip()
        log(text if text else f"  (exit {out.returncode}, no output)")
        return text
    except (OSError, subprocess.TimeoutExpired) as e:
        log(f"  could not run: {e}")
        return ""


# ---------- GUI ----------

def main(argv=None):
    parser = argparse.ArgumentParser(description="RustyTree GUI helper")
    parser.add_argument("--dry-run", action="store_true",
                        help="force test mode: log commands, run nothing")
    args = parser.parse_args(argv)
    try:
        import tkinter as tk
        from tkinter import filedialog
    except ImportError:
        print("Tkinter is missing. On Fedora install it with: "
              "sudo dnf install python3-tkinter", file=sys.stderr)
        return 2

    BLACK, OLIVE, OLIVE_DARK, CREAM = "#000000", "#6b8e23", "#556b2f", "#f5f5dc"
    root = tk.Tk()
    root.title("RustyTree Helper")
    root.configure(bg=BLACK)
    root.geometry("760x720")
    root.minsize(640, 560)

    test_mode = tk.BooleanVar(value=True)
    install_target = tk.StringVar(value="guest")
    picked = {"path": None}
    launchers = []

    log_box = tk.Text(root, height=10, bg="#111111", fg=CREAM,
                      font=("TkFixedFont", 10), wrap="word")

    def log(msg):
        log_box.insert("end", str(msg) + "\n")
        log_box.see("end")

    def dry():
        return args.dry_run or test_mode.get()

    def big_button(parent, text, command, bg=OLIVE):
        return tk.Button(parent, text=text, command=command, bg=bg, fg="white",
                         activebackground=OLIVE_DARK, activeforeground="white",
                         font=("TkDefaultFont", 13, "bold"), height=2,
                         relief="raised", bd=3)

    tk.Label(root, text="RustyTree Helper", bg=BLACK, fg=CREAM,
             font=("TkDefaultFont", 20, "bold")).pack(pady=(12, 2))
    tk.Label(root, text="Windows stuff on Linux, buttons instead of terminal.",
             bg=BLACK, fg="#bbbbbb").pack(pady=(0, 8))

    top = tk.Frame(root, bg=BLACK)
    top.pack(fill="x", padx=16)
    big_button(top, "Open Muse",
               lambda: run_command(build_muse_command(), dry(), log)
               ).pack(side="left", expand=True, fill="x", padx=(0, 6))
    big_button(top, "Open Windows (WinApps)",
               lambda: run_command(build_open_winapps_command(), dry(), log)
               ).pack(side="left", expand=True, fill="x", padx=(6, 0))

    # --- install ---
    inst = tk.LabelFrame(root, text="Install a Windows program (.exe / .msi)",
                         bg=BLACK, fg=CREAM, font=("TkDefaultFont", 12, "bold"))
    inst.pack(fill="x", padx=16, pady=10)
    picked_label = tk.Label(inst, text="No installer picked yet.",
                            bg=BLACK, fg="#bbbbbb", wraplength=680, justify="left")
    picked_label.pack(anchor="w", padx=8, pady=4)

    def pick_installer():
        path = filedialog.askopenfilename(
            title="Pick an .exe or .msi installer",
            initialdir=str(Path.home() / "Downloads"),
            filetypes=[("Windows installers", "*.exe *.msi"), ("All files", "*.*")])
        if path:
            picked["path"] = path
            picked_label.config(text=path)
            show_install_command()

    def show_install_command():
        if not picked["path"]:
            log("Pick an installer first.")
            return None
        try:
            cmd = build_install_command(picked["path"], install_target.get())
        except ValueError as e:
            log(str(e))
            return None
        log("Install command: " + format_command(cmd))
        return cmd

    def run_install():
        cmd = show_install_command()
        if cmd:
            run_command(cmd, dry(), log)

    row = tk.Frame(inst, bg=BLACK)
    row.pack(fill="x", padx=8, pady=4)
    big_button(row, "Pick installer…", pick_installer).pack(
        side="left", expand=True, fill="x", padx=(0, 6))
    big_button(row, "Run installer", run_install).pack(
        side="left", expand=True, fill="x", padx=(6, 0))
    for value, label in [("guest", "In Windows guest (WinApps)"),
                         ("wine", "Locally with Wine")]:
        tk.Radiobutton(inst, text=label, value=value, variable=install_target,
                       bg=BLACK, fg=CREAM, selectcolor=OLIVE_DARK,
                       activebackground=BLACK, activeforeground=CREAM,
                       command=show_install_command).pack(anchor="w", padx=12)

    # --- show / hide apps ---
    apps_frame = tk.LabelFrame(root, text="Show / hide Windows apps in the menu",
                               bg=BLACK, fg=CREAM,
                               font=("TkDefaultFont", 12, "bold"))
    apps_frame.pack(fill="both", expand=True, padx=16, pady=4)
    app_list = tk.Listbox(apps_frame, selectmode="extended", bg="#111111",
                          fg=CREAM, selectbackground=OLIVE,
                          font=("TkDefaultFont", 11), height=7)
    app_list.pack(fill="both", expand=True, padx=8, pady=4)

    def refresh_apps():
        nonlocal launchers
        launchers = scan_winapps_launchers()
        app_list.delete(0, "end")
        for a in launchers:
            app_list.insert("end", f"{'[hidden] ' if a['hidden'] else ''}"
                                   f"{a['name']}  ({a['file']})")
        log(f"Found {len(launchers)} WinApps launchers in {APPS_DIR}.")

    def toggle_selected(hidden):
        sel = app_list.curselection()
        if not sel:
            log("Select one or more apps in the list first.")
            return
        for i in sel:
            a = launchers[i]
            if dry():
                log(f"(test mode) would set NoDisplay={str(hidden).lower()} "
                    f"in {a['path']} (backup kept, nothing deleted)")
            else:
                backup = set_launcher_hidden(a["path"], hidden)
                log(f"{'Hid' if hidden else 'Showed'} {a['name']} "
                    f"({a['file']}); backup: {backup.name}")
        if not dry():
            refresh_apps()

    row2 = tk.Frame(apps_frame, bg=BLACK)
    row2.pack(fill="x", padx=8, pady=4)
    for text, cmd in [("Refresh list", refresh_apps),
                      ("Hide selected", lambda: toggle_selected(True)),
                      ("Show selected", lambda: toggle_selected(False))]:
        big_button(row2, text, cmd).pack(side="left", expand=True, fill="x", padx=3)

    # --- folders + guest status ---
    row3 = tk.Frame(root, bg=BLACK)
    row3.pack(fill="x", padx=16, pady=6)
    for name in SHARED_FOLDERS:
        big_button(row3, name,
                   lambda n=name: run_command(build_folder_command(n), dry(), log)
                   ).pack(side="left", expand=True, fill="x", padx=3)

    def guest_status():
        for cmd in build_guest_status_commands():
            run_capture(cmd, dry(), log)
        log(f"Rollback snapshot: {SNAPSHOT_NAME} "
            "(disk-only; reverting is a disk-state revert, not a live restore).")

    big_button(root, "Guest status (read-only)", guest_status).pack(
        fill="x", padx=16, pady=2)
    tk.Checkbutton(root, text="Test mode: show commands, run nothing",
                   variable=test_mode, bg=BLACK, fg=CREAM,
                   selectcolor=OLIVE_DARK, activebackground=BLACK,
                   activeforeground=CREAM,
                   font=("TkDefaultFont", 12, "bold")).pack(anchor="w", padx=16)
    log_box.pack(fill="both", expand=True, padx=16, pady=(4, 12))
    log("Ready. Nothing runs until you click a button.")
    log(f"Snapshot on record: {SNAPSHOT_NAME}.")
    refresh_apps()
    root.mainloop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
