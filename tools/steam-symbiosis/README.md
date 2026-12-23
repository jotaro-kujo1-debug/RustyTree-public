# Steam library symbiosis

One Steam library, shared by Windows and Linux, without either side
corrupting it. This is the filesystem-membrane idea applied to the one
folder both OSes actually fight over: game files stored once, each OS
seeing them through its own table, neither writing names the other
calls corruption.

## The shape

```
shared NTFS volume (mounted on Linux: ntfs3 + windows_names)
└── SteamLibrary/
    └── steamapps/
        ├── common/            <- game files, ONE copy, both OSes
        ├── appmanifest_*.acf  <- shared
        ├── compatdata/        <- bind mount from native Linux fs (Proton prefixes)
        └── shadercache/       <- bind mount from native Linux fs

native Linux fs (ext4/btrfs/...)
└── steam-proton/
    ├── compatdata/            <- real Proton prefixes live here
    └── shadercache/
```

Why the split: Proton prefixes contain names Windows forbids
(`dosdevices/c:`) plus POSIX symlinks and permission bits NTFS cannot
represent. Left on NTFS, `chkdsk` reports the volume as corrupted.
Game files themselves are the same Windows build on both sides
(Proton runs the Windows build), so those share cleanly.

Rules that keep it corruption-free:

1. `compatdata/` and `shadercache/` never live on NTFS.
2. Mount NTFS on Linux with `ntfs3` + `windows_names`, so Linux
   refuses to create any name Windows would reject.
3. Windows Fast Startup and hibernation OFF — both leave the volume
   dirty; Linux then mounts read-only or risks writing to a volume
   Windows still has cached.
4. On Linux, force Proton (Windows build) per game. A native-Linux
   build downloaded over the shared files breaks the Windows install,
   and each OS then re-downloads over the other forever.
5. One Steam client writing at a time. Host Steam + guest/VM Steam on
   the same library simultaneously counts as two writers.

Alternative considered: Btrfs + WinBtrfs (Windows driver for the Linux
filesystem). Eliminates the name problems, but heavy Steam download
writes have hung WinBtrfs in the field. NTFS-shared with the Proton
dirs moved off is the safer symbiosis; the checker warns if it finds
the library on a native Linux fs instead.

## Use

Audit an existing library (read-only, exit 1 on problems):

```bash
python3 steam_symbiosis.py check --library /mnt/steam-shared/SteamLibrary
python3 steam_symbiosis.py check --library /mnt/steam-shared/SteamLibrary --json
```

Generate the config bundle (systemd bind-mount units, fstab line,
Windows Fast-Startup-off PowerShell, JSON plan with apply order):

```bash
python3 steam_symbiosis.py generate \
  --library /mnt/steam-shared/SteamLibrary \
  --compat-root ~/.local/share/rustytree/steam-proton \
  --ntfs-uuid <from blkid> \
  --mount-point /mnt/steam-shared \
  --out ./steam-symbiosis-bundle
```

The tool never mounts anything, never writes to the library, and never
runs the PowerShell it emits. Applying the bundle is a deliberate human
step — see `plan.json` in the output for the order. Generation refuses
(fail-closed) if `compat-root` is inside the library or on the same
device as it, because then Proton prefixes would still land on NTFS.

## Tests

```bash
python3 -m unittest test_steam_symbiosis -v
```
