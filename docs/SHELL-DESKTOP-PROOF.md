# Wine shell desktop proof — translator-on-Wine 12.0-rc2

Label: translator-on-Wine, Neko local, **not heart-backed**, no VM runtime, no new seam.

## What painted (one frame, together)

`docs/proof/shell-desktop-wine12.png` (1280x720, 3063 colors, taskbar strip 794 colors):
- Explorer desktop (blue) with taskbar at bottom: **Start** button + running
  `C:\windows\system32\cm...` task button.
- `cmd.exe` window inside the shell desktop: banner
  `Microsoft Windows 10.0.19045` and prompt `Z:\home\hatch>` with cursor.

`docs/proof/shell-startmenu-wine12.png` (3347 colors): Start clicked (xdotool
30,705), menu opens with `Run...` / `Exit desktop`. Thin menu is honest stock
Wine on a fresh prefix (no installed-program shortcuts yet) — not the
GameNative/Proton explorer redraw, which stays parked pattern donor family29.

## How

Magic desktop name `shell` enables the explorer shell
(`programs/explorer/desktop.c:get_default_enable_shell`, default off except
`shell`; appbar + systray init in `manage_desktop`). Stock virtual desktop
has no Start/taskbar; `/desktop=shell,1280x720` does.

Reproduce: `scripts/shell-desktop-proof.sh`
(Xvfb :98, fresh-ish prefix-shell, wineboot, explorer shell + cmd, ffmpeg
x11grab, xdotool Start click, om_probe in same prefix).

## Session-1 token, same prefix/run

om_probe exit 0, `om_probe fails=0`, combined gate 5 cycles:
`combined cycle=N session=1 rid=<4096..12288> cfails=0`,
`combined cycles=5 combined_fails=0`.
First run in the fresh prefix had `om_probe fails=1` only from missing
`C:\NKNTFSSD.bin` NTFS-SD fixture; copied fixture in, rerun fails=0.
Banner+prompt paint and session=1 token are therefore proven together in
one prefix/run, translator-on-Wine label above.

## Not claimed

- Not genuine Windows explorer, not GameNative shell, no Programs menu yet.
- Not heart-backed / guest session_complete. VM remains oracle/test only.
