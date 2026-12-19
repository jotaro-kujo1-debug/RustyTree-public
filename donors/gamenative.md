# GameNative — pattern donor, noted for later (not current work)

Repo: https://github.com/utkarshdalal/GameNative @ 23668e6 (sparse read 2026-12-19)
Licence: GPL-3.0 (root LICENSE). Winlator-derived (`com.winlator.*` packages in-tree).
Status: pattern_only, parked. No code copied. Current work stays installer EXE proof.

## Worthy pieces

1. **Bionic container variant** — `Container.BIONIC` is the default variant in
   `ContainerUtils.setContainerDefaults`: Wine built for Android bionic instead of
   glibc rootfs + PRoot, so no libc mismatch with the Android GPU driver and no
   per-syscall ptrace tax. Glibc variant keeps PRoot (`proot -0 -r {rootfs} -b /dev
   -b /proc -b /sys ... box64 {guest_exe}`); bionic variant
   (`BionicProgramLauncherComponent`) direct-execs with modified library paths,
   FEXCore for x86-64, wowbox64/libwow64fex for 32-bit, SysV shm bridged to ashmem.
   RustyTree mapping: arch-arm64 / Android leg only; on x86_64 Linux this is the
   existing container-oci shape (fam25-28), no new seam.

2. **Proton arm64ec pinning + per-GPU defaults** — default Wine
   `proton-11.0-3-arm64ec-4`; wrapper/DXVK chosen by GPU family
   (Turnip v27.0.0-R4 capable, Gen8 V41 8 Elite, T26 8 Elite Gen5, A12 fix,
   Adreno 710/720/732 forced to system driver because bundled Turnip has no
   device-table entries; DXVK sarek on 6xx, gplasync elsewhere, async cache).
   Mapping: BestConfig-style device table for the graphics gates; config data,
   not a runtime seam. User's phone config (Wrapper/Turnip_Gen8_V25, Gamescope,
   Zink, proton-11.0-2-arm64ec-13, bionic, 1280x720) is this table in action.

3. **Display server selection** — `Container.defaultDisplayServer(isAdreno, sdk)`
   picks Gamescope vs X server per GPU/Android version; OpenGL via Zink
   (renders into X) vs Kopper (presents through compositor, frame limiting/gen).
   Mapping: display config enum for shell gate; existing boundary.

4. **Wine desktop Start/taskbar shell** — stock Wine virtual desktop has no
   Start/taskbar. The shell in screenshots comes from the bionic Proton layers:
   Wine's own explorer.exe redrawn (XP Luna style in The412Banner winlator-contents
   layers: taskbar, start menu, winexp.msstyles, uxtheme/comctl32/win32u frame
   painting), plus GameNative/Winlator explorer desktop sizing tweaks in
   GameNative/proton-wine. Mapping: shell novelty piece for later — explorer
   patch set downstream like our Wine patch set, LGPL notices, no new seam.
   Not current work; installer first.

5. **Container lifecycle discipline** — stop() kills main PID, `wineserver -k`
   to flush registry hives, then sweeps subprocesses. Mapping: already our
   pod stop_order (fam28); hive-flush-before-kill is the detail worth keeping.

## Android restrictions (why it works with dev options off)

- No root, no kernel patch: everything runs as the app UID inside the Android
  app sandbox (SELinux untrusted_app, private data dir). Permissions are the
  app's granted permissions; the "container" is files + env + translation,
  not namespaces/cgroups (Android gives apps neither).
- Exec wall: Android 10+ (targetSdk 29+) SELinux W^X denies execve() of files
  in writable app data (`app_data_file`). Executables shipped in the APK as
  `lib*.so` land in read-only nativeLibraryDir (`apk_data_file`) where exec is
  allowed. Bionic Wine + loader pieces ride that path; downloaded layers
  (.wcp) are unpacked data whose PE DLLs are mapped, not execve'd as ELF.
  PRoot glibc path uses its loader in nativeLibraryDir and maps guest ELF in
  userspace (mmap execute is allowed; execve transition is what's denied).
- Child processes: fork/exec of native children is allowed; they inherit the
  app UID/sandbox. Android 12+ phantom-process killer monitors forked
  children: default max 32 phantom processes system-wide, kills excess /
  high-CPU background children. "Disable child process restrictions" in
  Developer options turns that monitoring off — with dev options off the
  limit stands, so Wine's process tree (wineserver, services, explorer,
  game, helpers) must stay under it and foreground. That is the real
  constraint, not a permission prompt.
- Permissions monitoring: storage/media access goes through granted app
  permissions / SAF; guest paths are bind-mapped into app-private storage.
  No permission the app doesn't hold can be granted to the guest.

## Not adopted

- Storefront clients (Steam/Epic/GOG/Amazon login+download), input overlay,
  neural upscaling: product layer, not translator.
- Any daemon/IPC beyond existing wineserver + display boundaries: new seam, no.
