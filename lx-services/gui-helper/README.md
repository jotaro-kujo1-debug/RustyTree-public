# gui-helper

Relevance, plain words: games already run nice; terminal friction is the
difference. This removes terminal friction from the runnable Wine +
WinApps + guest conglomerate. Glue as-is, buggy acceptable, no donor code
to polish — Python standard library Tkinter only, no new dependency.

Black/Olive Luna-ish window, big buttons, windowed. Nothing runs on
launch. Every button first builds an exact command, shows it in the log
at the bottom, and runs only on click. **Test mode is on by default**:
commands are shown, nothing runs. Untick it when you want the click to
actually do the thing. No sudo, no deletion, no passwords, nothing
network-bound.

Buttons:

- **Open Muse** — `brave --app=https://muse.ai` (app-style window;
  falls back to Chromium, then `xdg-open`). No credentials handled here;
  sign-in stays in Brave.
- **Open Windows (WinApps)** — `winapps windows`.
- **Install a Windows program** — pick an `.exe`/`.msi`, choose
  *In Windows guest (WinApps)* or *Locally with Wine*, see the exact
  command, then **Run installer**. Guest installs map a file under your
  home folder to `\\tsclient\home\...` and run
  `winapps manual "\\tsclient\home\Downloads\setup.exe"`. A file outside
  your home folder is refused with the reason — move it to Downloads.
  Wine runs `wine setup.exe` or `wine msiexec /i setup.msi`.
- **Show / hide Windows apps** — exact list scanned from
  `~/.local/share/applications/winapps-*.desktop`. Hide sets
  `NoDisplay=true`, Show removes it. A `.gui-helper.bak` backup is kept
  beside each changed launcher. Nothing is ever deleted, so this is
  fully reversible. This is the app-list trim: hide the junk, keep the
  apps you want.
- **Desktop / Documents / Downloads / Pictures** — opens the shared
  folder in the file manager.
- **Guest status (read-only)** — `virsh domstate Mikals` +
  `virsh snapshot-list Mikals`, output in the log. Names the rollback
  snapshot `pre-winapps-patch-20261223` (disk-only; reverting is a
  disk-state revert, not a live-session restore).

## Run it on Fedora

Fedora Konsole copy box (only needed if the window will not open —
installs the Tkinter piece; skip if it opens):

```bash
sudo dnf install python3-tkinter
```

Fedora Konsole copy box (run the helper; adjust the path if your clone
lives elsewhere):

```bash
python3 ~/RustyTree/lx-services/gui-helper/gui_helper.py
```

Test mode forced from the start:

```bash
python3 ~/RustyTree/lx-services/gui-helper/gui_helper.py --dry-run
```

## Put it in the menu / on the desktop

Fedora Konsole copy box (installs both launchers for your user only):

```bash
cp ~/RustyTree/lx-services/gui-helper/rustytree-gui-helper.desktop ~/RustyTree/lx-services/gui-helper/muse.desktop ~/.local/share/applications/
```

Then "RustyTree Helper" and "Muse" appear in the application menu.
Right-click either in the menu to pin it / add it to the desktop or
taskbar, same as any app. The helper launcher assumes the clone is at
`~/RustyTree`; edit its `Exec=` line if yours is elsewhere. The Muse
launcher assumes `brave` is on PATH (`TryExec=brave` hides it if not).

## Muse as a Brave PWA + autostart (your choice, nothing auto-installed)

1. Click **Open Muse** (or open https://muse.ai in Brave).
2. In Brave: menu (☰) → **Save and share** → **Install page as app…**
   (wording varies by Brave version; may be under **More tools** →
   **Create shortcut…** with "Open as window" ticked).
3. Name it Muse, confirm. It gets its own window and taskbar entry.
4. Pin it: right-click its taskbar icon → **Pin to taskbar** (KDE:
   right-click → **Pin to Task Manager**).
5. Autostart only if you want it: KDE **System Settings** →
   **Autostart** → **Add…** → pick the Muse app/launcher. Remove it
   there any time; nothing here turns autostart on for you.

## Tests

```bash
cd lx-services/gui-helper && python3 -m unittest test_gui_helper -v
python3 -m py_compile gui_helper.py test_gui_helper.py
```

Unit tests cover install command construction (guest mapping, outside-
home refusal, Wine exe/msi), Open Muse browser fallback, launcher scan,
NoDisplay hide/show round-trip with backup on temp files, read-only
guest-status commands, and dry-run executing nothing.

## Limits, exact

Built and unit-tested in the container, where Tkinter is **not**
installed — so the non-GUI core is proven, the window itself is not
PC-proven until Mikal runs it on Fedora. Guest MSI install goes through
`winapps manual` on the `.msi` path, which is unproven in the guest;
guest `.exe` installers are the known shape. Not driver-ready. Not
fully built.
