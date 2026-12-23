# One-root fresh PC fix (2026-12-20, membrane, NOT READY)

Mikal PC test: `bash scripts/rustytree-one-root.sh shell 60`
-> no window. Log: no seed sysroot at container path, layout
only, pyparsing traceback, shell-host run.

## Root causes, all fixed in glue (donor code unchanged)

1. Seed default was container scratch path. Fresh PC clone had
   no sysroot -> empty drive_c -> snap fail, silent.
   Fix: seed search (scratch, repo .libernt-work, root/bin),
   bootstrap when absent: donor build.sh fetches pinned
   LiberNT image into root/bin/.cache (incremental, kept),
   makes sysroot, Open-Shell 4.4.198 SHA-pinned + advapi32
   forwarder shim ensured every seed, spliced into already-
   seeded roots without truncating hardlinked seed inode.
   7z precheck before 230MB download, exact dnf line.
2. Viewer never built: ntlayer execs ./ntview-wl beside
   itself; root/bin rebuild built ntlayer only -> shell ran,
   no KDE Wayland window. Fix: build_viewer every rebuild,
   stamp match requires viewer, loud FAIL gates in run_app
   (no system32 / no viewer = named exit, never silent).
3. pyparsing traceback wall: direct-build precheck
   (pyparsing + vk.xml + base_generator.py), one clean line
   + `sudo dnf install python3-pyparsing vulkan-headers`,
   static ntlayer+viewer still build. Stamp rebuilds direct
   when deps appear later.
4. Partial first-run OpenShell state (MenuStyle seeded,
   skin/items not) -> menu hwnd=0, StartMenuDLL segv.
   Fix shell-host: full-seed when SkinC1 absent.
5. avgpu pieces (present_probe/avgpu_umd/nekovk) absent
   fresh root: splice missing-only from NEKONT_BIN sysroot
   when present, named WARN otherwise. avgpu_umd source is
   not in repo (scratch only) — fresh-PC Vulkan leg blocker.
6. dxgi modes: sway headless custom mode switch proven
   (800x600 current_mode, restored 1600x900); modes list
   empty headless, enumeration leg still open.

userspace-ntos dropped per Mikal 2026-12-20: weave others
only. Bitmap 98% fine (98.676% passes).

## Fresh-home container proof (exact PC clone shape)

Fresh HOME, no seed: bootstrap fetched LiberNT, seeded,
built ntlayer+viewer, rc=0. Shell: menu hwnd 0x200fc,
rect 348x309. Acceptance fresh root:
- LiberNT Notepad PASS, Shell PASS, StartMenu PASS
  (menu-region 2782 colors, frame 6250 colors)
- Vulkan avgpu FAIL fresh root (probe/umd splice present,
  QueryAdapterInfo type=1 never reached; named, not faked)
- Screenshots: docs/proof/one-root-fresh-menu.png,
  docs/proof/one-root-fresh-acceptance.png

WineTest hangs reproduce bounded 45s: user32:win 19 tests
5 failures then popup-owner assertion hang; shell32:
shlfileop COM class {f8383852-...} not registered +
win32k segv loop, no score. LiberNT semantics, next wire.

## PC commands (after pull)

    sudo dnf install p7zip p7zip-plugins mingw64-gcc mingw64-binutils python3-pyparsing vulkan-headers wayland-devel wayland-protocols-devel
    cd ~/RustyTree && git pull
    bash scripts/rustytree-one-root.sh shell 60
