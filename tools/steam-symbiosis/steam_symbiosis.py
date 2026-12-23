#!/usr/bin/env python3
"""Steam library symbiosis: one NTFS library, Windows + Linux, no corruption.

The shape (see README.md):
  * Game files live ONCE in a shared NTFS Steam library. Windows Steam runs
    them natively; Linux Steam runs the same Windows build through Proton.
  * Proton's per-game prefixes (steamapps/compatdata) and shadercache NEVER
    live on NTFS. They contain names Windows forbids (dosdevices/c:) and
    POSIX symlinks/permissions NTFS cannot represent; chkdsk reads that as
    volume corruption. They live on a native Linux filesystem and are
    bind-mounted (or symlinked) over the library folders.
  * The NTFS volume is mounted on Linux with ntfs3 + windows_names, so
    Linux refuses to create any name Windows would reject.
  * Windows Fast Startup / hibernation must be OFF: both leave the NTFS
    volume dirty, and Linux then mounts it read-only (or worse, writes to a
    volume Windows still has cached).

This tool only *checks* and *generates config text*. It never mounts,
never writes to the library, never touches the registry, and never runs
the PowerShell it emits. Applying the generated units/scripts is a human
step, on purpose: a wrong bind mount over a live library is how saves die.

Subcommands:
  check     audit a library path, exit 0 ok / 1 problems found
  generate  write systemd bind-mount units + fstab line + Windows
            Fast-Startup-off PowerShell + a JSON plan into --out DIR
"""
import argparse
import json
import os
import re
import sys

# Filesystem types that mean "this is the shared NTFS volume".
NTFS_FSTYPES = {"ntfs", "ntfs3", "fuseblk", "ntfs-3g"}
# Native Linux filesystems safe for compatdata/shadercache.
NATIVE_FSTYPES = {"ext4", "ext3", "ext2", "btrfs", "xfs", "f2fs", "zfs"}
# Names Windows forbids outright (plus trailing dot/space, checked apart).
WINDOWS_FORBIDDEN_CHARS = set(':*?"<>|')
WINDOWS_RESERVED = (
    {"con", "prn", "aux", "nul"}
    | {f"com{i}" for i in range(1, 10)}
    | {f"lpt{i}" for i in range(1, 10)}
)
# Proton dirs that must not sit on NTFS.
PROTON_DIRS = ("compatdata", "shadercache")


# ---------------------------------------------------------------- mounts
def parse_proc_mounts(text):
    """Parse /proc/mounts content -> [{device, mountpoint, fstype, options}]."""
    mounts = []
    for line in text.splitlines():
        parts = line.split()
        if len(parts) < 4:
            continue
        device, mountpoint, fstype, options = parts[:4]
        # /proc/mounts octal-escapes space/tab/newline/backslash.
        mountpoint = (
            mountpoint.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\012", "\n")
            .replace("\\134", "\\")
        )
        mounts.append(
            {
                "device": device,
                "mountpoint": mountpoint,
                "fstype": fstype,
                "options": options.split(","),
            }
        )
    return mounts


def mount_for_path(path, mounts):
    """Longest-prefix mount covering path, or None."""
    path = os.path.abspath(path)
    best = None
    for m in mounts:
        mp = m["mountpoint"]
        if path == mp or path.startswith(mp.rstrip("/") + "/"):
            if best is None or len(mp) > len(best["mountpoint"]):
                best = m
    return best


def read_mounts(proc_mounts_path="/proc/mounts"):
    try:
        with open(proc_mounts_path, encoding="utf-8", errors="replace") as f:
            return parse_proc_mounts(f.read())
    except OSError:
        return []


# ---------------------------------------------------------------- names
def windows_name_problem(name):
    """Return why Windows would reject this name, or None if it is fine."""
    if not name or name in (".", ".."):
        return "empty/dot name"
    bad = sorted(set(name) & WINDOWS_FORBIDDEN_CHARS)
    if bad:
        return f"forbidden character(s) {''.join(bad)!r}"
    if name != name.rstrip(". "):
        return "trailing dot or space"
    stem = name.split(".")[0].lower()
    if stem in WINDOWS_RESERVED:
        return f"reserved device name {stem!r}"
    return None


def case_collisions(names):
    """Groups of names that collide on a case-insensitive filesystem."""
    by_lower = {}
    for n in names:
        by_lower.setdefault(n.lower(), []).append(n)
    return [sorted(v) for v in by_lower.values() if len(v) > 1]


# ---------------------------------------------------------------- check
class Report:
    def __init__(self):
        self.checks = []  # {name, status: ok|warn|fail|unknown, detail}

    def add(self, name, status, detail):
        self.checks.append({"name": name, "status": status, "detail": detail})

    @property
    def ok(self):
        return all(c["status"] != "fail" for c in self.checks)

    def to_dict(self):
        return {"ok": self.ok, "checks": self.checks}

    def render(self):
        mark = {"ok": "OK  ", "warn": "WARN", "fail": "FAIL", "unknown": "?   "}
        lines = [f"[{mark[c['status']]}] {c['name']}: {c['detail']}" for c in self.checks]
        lines.append("RESULT: " + ("symbiosis-safe" if self.ok else "problems found"))
        return "\n".join(lines)


def _proton_dir_status(path, library_mount, mounts):
    """Classify one Proton dir: bind/symlink to native fs, or plain on NTFS."""
    if os.path.islink(path):
        target = os.path.realpath(path)
        m = mount_for_path(target, mounts)
        if m and m["fstype"] in NATIVE_FSTYPES:
            return "ok", f"symlink -> {target} on {m['fstype']}"
        if m and m["fstype"] in NTFS_FSTYPES:
            return "fail", f"symlink -> {target} still on NTFS ({m['fstype']})"
        return "unknown", f"symlink -> {target}, filesystem unknown"
    if not os.path.isdir(path):
        return "warn", "missing (Steam will create it on the shared volume)"
    m = mount_for_path(path, mounts)
    if m and library_mount and m["mountpoint"] != library_mount["mountpoint"]:
        if m["fstype"] in NATIVE_FSTYPES:
            return "ok", f"bind-mounted from {m['mountpoint']} ({m['fstype']})"
        return "fail", f"mounted from {m['mountpoint']} ({m['fstype']}), not native Linux fs"
    return "fail", "plain directory on the shared volume; Proton prefixes will corrupt NTFS names"


def check_library(library, mounts=None, windows_root=None):
    """Audit a shared Steam library. Read-only. Returns a Report."""
    if mounts is None:
        mounts = read_mounts()
    rep = Report()
    library = os.path.abspath(library)
    steamapps = os.path.join(library, "steamapps")

    if not os.path.isdir(steamapps):
        rep.add("library", "fail", f"{steamapps} does not exist; not a Steam library root")
        return rep
    rep.add("library", "ok", f"{library} has steamapps/")

    # Case collisions at library + steamapps level (SteamApps vs steamapps).
    for label, d in (("library", library), ("steamapps", steamapps)):
        try:
            names = os.listdir(d)
        except OSError as e:
            rep.add(f"case-collisions-{label}", "unknown", str(e))
            continue
        collisions = case_collisions(names)
        if collisions:
            rep.add(
                f"case-collisions-{label}",
                "fail",
                "; ".join("/".join(c) for c in collisions),
            )
        else:
            rep.add(f"case-collisions-{label}", "ok", "none")

    # Shared volume filesystem + mount options.
    lib_mount = mount_for_path(library, mounts)
    if lib_mount is None:
        rep.add("shared-volume", "unknown", "no mount entry covers the library path")
    elif lib_mount["fstype"] in NTFS_FSTYPES:
        rep.add(
            "shared-volume",
            "ok",
            f"NTFS ({lib_mount['fstype']}) at {lib_mount['mountpoint']}",
        )
        opts = set(lib_mount["options"])
        if "windows_names" in opts:
            rep.add("windows_names", "ok", "mount refuses Windows-illegal names")
        else:
            rep.add(
                "windows_names",
                "warn",
                "not in mount options; Linux can create names Windows calls corruption",
            )
        if "ro" in opts:
            rep.add(
                "volume-writable",
                "fail",
                "mounted read-only (dirty NTFS? Fast Startup/hibernation left it dirty)",
            )
        else:
            rep.add("volume-writable", "ok", "mounted read-write")
    elif lib_mount["fstype"] in NATIVE_FSTYPES:
        rep.add(
            "shared-volume",
            "warn",
            f"{lib_mount['fstype']} at {lib_mount['mountpoint']}: Windows needs a "
            "third-party driver (e.g. WinBtrfs) and heavy Steam writes have hung it; "
            "NTFS-shared is the safer symbiosis",
        )
    else:
        rep.add(
            "shared-volume",
            "warn",
            f"{lib_mount['fstype']} at {lib_mount['mountpoint']}: not NTFS, "
            "check symlink/permission support before sharing",
        )

    # Proton dirs must be off the shared volume.
    for name in PROTON_DIRS:
        status, detail = _proton_dir_status(
            os.path.join(steamapps, name), lib_mount, mounts
        )
        rep.add(name, status, detail)

    # Windows-illegal names already present in the shared tree (shallow scan:
    # steamapps + common + one level into each game; Proton dirs excluded,
    # they are supposed to be bind/symlink targets elsewhere).
    illegal = []
    scan_roots = [steamapps, os.path.join(steamapps, "common")]
    for root in scan_roots:
        if not os.path.isdir(root):
            continue
        for entry in sorted(os.listdir(root)):
            if root == steamapps and entry in PROTON_DIRS:
                continue
            problem = windows_name_problem(entry)
            if problem:
                illegal.append(f"{os.path.join(root, entry)} ({problem})")
    if illegal:
        rep.add("windows-illegal-names", "fail", "; ".join(illegal[:10]))
    else:
        rep.add("windows-illegal-names", "ok", "none in steamapps/common top levels")

    # Installed games (appmanifest count) -- informational.
    manifests = [
        n
        for n in os.listdir(steamapps)
        if re.fullmatch(r"appmanifest_\d+\.acf", n)
    ]
    rep.add("installed-games", "ok", f"{len(manifests)} appmanifest(s) in shared library")

    # Fast Startup / hibernation evidence: hiberfil.sys on the Windows volume.
    root = windows_root or (lib_mount["mountpoint"] if lib_mount else None)
    if root and os.path.isdir(root):
        if os.path.exists(os.path.join(root, "hiberfil.sys")):
            rep.add(
                "fast-startup",
                "fail",
                f"hiberfil.sys present at {root}: hibernation/Fast Startup is on; "
                "the NTFS volume will be left dirty for Linux. Run the generated "
                "PowerShell (admin) on Windows, then fully shut down once.",
            )
        else:
            rep.add(
                "fast-startup",
                "ok",
                f"no hiberfil.sys at {root} (hibernation off; still verify "
                "HiberbootEnabled=0 on Windows)",
            )
    else:
        rep.add(
            "fast-startup",
            "unknown",
            "no Windows volume root to inspect; verify on Windows: "
            "HiberbootEnabled=0 and `powercfg /h off`",
        )
    return rep


# ---------------------------------------------------------------- generate
def systemd_escape_path(path):
    """systemd unit name for a mount path (subset of systemd-escape --path)."""
    path = os.path.abspath(path)
    if path == "/":
        return "-"
    out = []
    for ch in path.strip("/"):
        if ch == "/":
            out.append("-")
        elif ch == "-":
            out.append("\\x2d")
        elif ch == ".":
            out.append("\\x2e")
        elif ch.isalnum() or ch in "_:":
            out.append(ch)
        else:
            out.append("".join(f"\\x{b:02x}" for b in ch.encode("utf-8")))
    return "".join(out)


def _reject_unsafe_path(label, path):
    if any(c in path for c in "\n\r\0"):
        raise ValueError(f"{label} path contains newline/NUL: {path!r}")
    if not os.path.isabs(path):
        raise ValueError(f"{label} path must be absolute: {path!r}")


def generate(library, compat_root, ntfs_uuid=None, uid=1000, gid=1000,
             mount_point=None, allow_same_device=False):
    """Return {filename: content} config bundle. Pure text, writes nothing.

    library:     shared NTFS Steam library root as Linux sees it
                 (e.g. /mnt/games/SteamLibrary)
    compat_root: native-Linux dir holding compatdata/ + shadercache/
                 (e.g. /home/mikal/.local/share/rustytree/steam-proton)
    ntfs_uuid:   NTFS volume UUID for the fstab line; omit to get a
                 commented template line instead of a live one
    mount_point: where the NTFS volume mounts (default: library's parent
                 chain is unknown, so default to /mnt/steam-shared)
    """
    # Validate the raw inputs first: abspath() would silently absolutize a
    # relative path against whatever cwd the generator happens to run in,
    # and the emitted units would point at the wrong place forever.
    for label, p in (("library", library), ("compat_root", compat_root),
                     ("mount_point", mount_point or "/mnt/steam-shared")):
        _reject_unsafe_path(label, p)
    library = os.path.abspath(library)
    compat_root = os.path.abspath(compat_root)
    mount_point = os.path.abspath(mount_point) if mount_point else "/mnt/steam-shared"
    if compat_root == library or compat_root.startswith(library.rstrip("/") + "/"):
        raise ValueError(
            "compat_root is inside the shared library; Proton prefixes would "
            "still land on NTFS. Put compat_root on a native Linux filesystem."
        )
    if not allow_same_device and os.path.isdir(library) and os.path.isdir(compat_root):
        if os.stat(library).st_dev == os.stat(compat_root).st_dev:
            raise ValueError(
                "library and compat_root are on the same device; compatdata "
                "must live on a different (native Linux) filesystem. "
                "Pass --allow-same-device only if you know they differ."
            )
    if ntfs_uuid is not None and not re.fullmatch(r"[0-9A-Fa-f-]{8,}", ntfs_uuid):
        raise ValueError(f"ntfs_uuid does not look like a UUID: {ntfs_uuid!r}")

    files = {}
    steamapps = os.path.join(library, "steamapps")
    for name in PROTON_DIRS:
        where = os.path.join(steamapps, name)
        what = os.path.join(compat_root, name)
        unit = systemd_escape_path(where) + ".mount"
        files[unit] = (
            f"# RustyTree Steam symbiosis: keep Proton {name} off NTFS.\n"
            f"# Bind-mount the native-Linux copy over the shared library folder.\n"
            "[Unit]\n"
            f"Description=RustyTree Steam {name} bind (off NTFS)\n"
            f"RequiresMountsFor={mount_point}\n"
            "After=local-fs.target\n"
            "\n[Mount]\n"
            f"What={what}\n"
            f"Where={where}\n"
            "Type=none\n"
            "Options=bind\n"
            "\n[Install]\n"
            "WantedBy=local-fs.target\n"
        )

    mount_opts = f"windows_names,uid={uid},gid={gid},umask=022,nofail"
    if ntfs_uuid:
        fstab_line = f"UUID={ntfs_uuid} {mount_point} ntfs3 {mount_opts} 0 0"
    else:
        fstab_line = (
            f"# TODO fill in the NTFS volume UUID (blkid):\n"
            f"# UUID=XXXXXXXX {mount_point} ntfs3 {mount_opts} 0 0"
        )
    files["fstab.steam-shared"] = (
        "# RustyTree Steam symbiosis: shared NTFS volume.\n"
        "# windows_names = Linux refuses names Windows calls corruption.\n"
        "# nofail = boot survives the drive being absent.\n"
        f"{fstab_line}\n"
    )

    files["windows-fast-startup-off.ps1"] = (
        "# RustyTree Steam symbiosis -- run in an ADMIN PowerShell on Windows.\n"
        "# Fast Startup + hibernation leave NTFS dirty; Linux then mounts the\n"
        "# shared library read-only or risks writing to a cached volume.\n"
        "$ErrorActionPreference = 'Stop'\n"
        "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\"
        "Session Manager\\Power' -Name HiberbootEnabled -Value 0\n"
        "powercfg /h off\n"
        "Write-Host 'Fast Startup + hibernation off. Fully shut down once "
        "(not restart-into-Linux) before first shared-library use.'\n"
    )

    plan = {
        "shape": "one NTFS Steam library; Proton prefixes bind-mounted from native Linux fs",
        "library_linux_path": library,
        "compat_root_linux_path": compat_root,
        "ntfs_mount_point": mount_point,
        "ntfs_uuid": ntfs_uuid,
        "proton_dirs_off_ntfs": list(PROTON_DIRS),
        "rules": [
            "compatdata/ and shadercache/ never live on NTFS (dosdevices/c: names)",
            "mount NTFS with ntfs3 + windows_names",
            "Windows Fast Startup and hibernation OFF",
            "install the Windows build on Linux too (force Proton per game); "
            "a native-Linux build downloaded over the shared files breaks Windows",
            "one Steam client writing at a time; never run both OSes' Steam on "
            "the library simultaneously (VM + host counts)",
        ],
        "apply_order": [
            "1. On Windows: run windows-fast-startup-off.ps1 (admin), full shutdown",
            "2. On Linux: add fstab.steam-shared line to /etc/fstab, mount the volume",
            "3. mkdir -p compat_root/{compatdata,shadercache} and the library's "
            "steamapps/{compatdata,shadercache} mount points",
            "4. Install the .mount units, systemctl daemon-reload, enable --now them",
            "5. Run: steam_symbiosis.py check --library <library>  (expect all OK)",
            "6. Add the library in Steam on both OSes",
        ],
    }
    files["plan.json"] = json.dumps(plan, indent=2) + "\n"
    return files


# ---------------------------------------------------------------- cli
def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)

    c = sub.add_parser("check", help="audit a shared Steam library (read-only)")
    c.add_argument("--library", required=True)
    c.add_argument("--windows-root", default=None,
                   help="Windows volume root to check for hiberfil.sys")
    c.add_argument("--proc-mounts", default="/proc/mounts")
    c.add_argument("--json", action="store_true")

    g = sub.add_parser("generate", help="write config bundle into --out DIR")
    g.add_argument("--library", required=True)
    g.add_argument("--compat-root", required=True)
    g.add_argument("--out", required=True)
    g.add_argument("--ntfs-uuid", default=None)
    g.add_argument("--mount-point", default=None)
    g.add_argument("--uid", type=int, default=os.getuid() if hasattr(os, "getuid") else 1000)
    g.add_argument("--gid", type=int, default=os.getgid() if hasattr(os, "getgid") else 1000)
    g.add_argument("--allow-same-device", action="store_true")

    args = ap.parse_args(argv)
    if args.cmd == "check":
        rep = check_library(
            args.library,
            mounts=read_mounts(args.proc_mounts),
            windows_root=args.windows_root,
        )
        print(json.dumps(rep.to_dict(), indent=2) if args.json else rep.render())
        return 0 if rep.ok else 1

    try:
        files = generate(
            args.library,
            args.compat_root,
            ntfs_uuid=args.ntfs_uuid,
            uid=args.uid,
            gid=args.gid,
            mount_point=args.mount_point,
            allow_same_device=args.allow_same_device,
        )
    except ValueError as e:
        print(f"refusing to generate: {e}", file=sys.stderr)
        return 2
    os.makedirs(args.out, exist_ok=True)
    for name, content in sorted(files.items()):
        dest = os.path.join(args.out, name)
        with open(dest, "w", encoding="utf-8") as f:
            f.write(content)
        print(dest)
    return 0


if __name__ == "__main__":
    sys.exit(main())
