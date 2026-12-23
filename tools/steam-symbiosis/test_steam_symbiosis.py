#!/usr/bin/env python3
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import steam_symbiosis as ss


def make_library(root, compat="plain", illegal=False, hiberfil=False):
    """Build a fake shared library under root; returns library path."""
    lib = os.path.join(root, "SteamLibrary")
    steamapps = os.path.join(lib, "steamapps")
    os.makedirs(os.path.join(steamapps, "common", "Some Game"))
    with open(os.path.join(steamapps, "appmanifest_123.acf"), "w") as f:
        f.write('"AppState" { "appid" "123" }')
    native = os.path.join(root, "native-proton")
    for name in ss.PROTON_DIRS:
        target = os.path.join(steamapps, name)
        if compat == "symlink":
            real = os.path.join(native, name)
            os.makedirs(real)
            os.symlink(real, target)
        elif compat == "plain":
            os.makedirs(target)
        # compat == "missing": create nothing
    if illegal:
        os.makedirs(os.path.join(steamapps, "common", "bad:name"))
    if hiberfil:
        with open(os.path.join(root, "hiberfil.sys"), "w") as f:
            f.write("x")
    return lib


def mounts_for(root, lib_fstype="ntfs3", lib_opts="rw,windows_names", native_fstype="ext4"):
    return ss.parse_proc_mounts(
        f"/dev/sda1 {root} {lib_fstype} {lib_opts} 0 0\n"
        f"/dev/sdb1 {root}/native-proton {native_fstype} rw 0 0\n"
        "/dev/sdc1 / ext4 rw 0 0\n"
    )


def status_of(rep, name):
    return next(c["status"] for c in rep.checks if c["name"] == name)


class TestNames(unittest.TestCase):
    def test_windows_name_problem(self):
        self.assertIsNone(ss.windows_name_problem("Half-Life 2"))
        self.assertIn("forbidden", ss.windows_name_problem("c:"))
        self.assertIn("reserved", ss.windows_name_problem("CON.txt"))
        self.assertIn("trailing", ss.windows_name_problem("save."))
        self.assertIn("trailing", ss.windows_name_problem("save "))

    def test_case_collisions(self):
        self.assertEqual(
            ss.case_collisions(["SteamApps", "steamapps", "common"]),
            [["SteamApps", "steamapps"]],
        )
        self.assertEqual(ss.case_collisions(["a", "b"]), [])


class TestMounts(unittest.TestCase):
    def test_parse_and_longest_prefix(self):
        mounts = ss.parse_proc_mounts(
            "/dev/a /mnt ntfs3 rw 0 0\n"
            "/dev/b /mnt/games\\040drive ntfs3 rw,windows_names 0 0\n"
        )
        m = ss.mount_for_path("/mnt/games drive/SteamLibrary", mounts)
        self.assertEqual(m["device"], "/dev/b")
        self.assertIn("windows_names", m["options"])
        self.assertIsNone(ss.mount_for_path("/elsewhere", mounts))


class TestCheck(unittest.TestCase):
    def test_plain_compatdata_on_ntfs_fails(self):
        with tempfile.TemporaryDirectory() as root:
            lib = make_library(root, compat="plain")
            rep = ss.check_library(lib, mounts=mounts_for(root), windows_root=root)
            self.assertFalse(rep.ok)
            self.assertEqual(status_of(rep, "compatdata"), "fail")
            self.assertEqual(status_of(rep, "shadercache"), "fail")
            self.assertEqual(status_of(rep, "shared-volume"), "ok")
            self.assertEqual(status_of(rep, "windows_names"), "ok")
            self.assertEqual(status_of(rep, "fast-startup"), "ok")

    def test_symlinked_compatdata_to_native_passes(self):
        with tempfile.TemporaryDirectory() as root:
            lib = make_library(root, compat="symlink")
            rep = ss.check_library(lib, mounts=mounts_for(root), windows_root=root)
            self.assertTrue(rep.ok, rep.render())
            self.assertEqual(status_of(rep, "compatdata"), "ok")
            self.assertEqual(status_of(rep, "installed-games"), "ok")

    def test_hiberfil_means_fast_startup_fail(self):
        with tempfile.TemporaryDirectory() as root:
            lib = make_library(root, compat="symlink", hiberfil=True)
            rep = ss.check_library(lib, mounts=mounts_for(root), windows_root=root)
            self.assertEqual(status_of(rep, "fast-startup"), "fail")
            self.assertFalse(rep.ok)

    def test_illegal_names_and_missing_windows_names(self):
        with tempfile.TemporaryDirectory() as root:
            lib = make_library(root, compat="symlink", illegal=True)
            rep = ss.check_library(
                lib, mounts=mounts_for(root, lib_opts="rw"), windows_root=root
            )
            self.assertEqual(status_of(rep, "windows-illegal-names"), "fail")
            self.assertEqual(status_of(rep, "windows_names"), "warn")

    def test_readonly_volume_fails(self):
        with tempfile.TemporaryDirectory() as root:
            lib = make_library(root, compat="symlink")
            rep = ss.check_library(
                lib,
                mounts=mounts_for(root, lib_opts="ro,windows_names"),
                windows_root=root,
            )
            self.assertEqual(status_of(rep, "volume-writable"), "fail")

    def test_not_a_library(self):
        with tempfile.TemporaryDirectory() as root:
            rep = ss.check_library(root, mounts=[])
            self.assertFalse(rep.ok)
            self.assertEqual(status_of(rep, "library"), "fail")


class TestGenerate(unittest.TestCase):
    def test_bundle_contents(self):
        files = ss.generate(
            "/mnt/steam-shared/SteamLibrary",
            "/home/mikal/.local/share/rustytree/steam-proton",
            ntfs_uuid="3A4B5C6D7E8F9012",
            uid=1000,
            gid=1000,
            mount_point="/mnt/steam-shared",
        )
        units = [n for n in files if n.endswith(".mount")]
        self.assertEqual(len(units), 2)
        joined = "\n".join(files[u] for u in units)
        self.assertIn("Options=bind", joined)
        self.assertIn(
            "Where=/mnt/steam-shared/SteamLibrary/steamapps/compatdata", joined
        )
        self.assertIn(
            "What=/home/mikal/.local/share/rustytree/steam-proton/shadercache",
            joined,
        )
        self.assertIn("UUID=3A4B5C6D7E8F9012 /mnt/steam-shared ntfs3", files["fstab.steam-shared"])
        self.assertIn("windows_names", files["fstab.steam-shared"])
        ps = files["windows-fast-startup-off.ps1"]
        self.assertIn("HiberbootEnabled", ps)
        self.assertIn("powercfg /h off", ps)
        plan = json.loads(files["plan.json"])
        self.assertEqual(plan["proton_dirs_off_ntfs"], ["compatdata", "shadercache"])

    def test_no_uuid_gives_commented_template(self):
        files = ss.generate("/mnt/x/SteamLibrary", "/home/u/proton")
        self.assertIn("# UUID=XXXXXXXX", files["fstab.steam-shared"])

    def test_refuses_compat_inside_library(self):
        with self.assertRaises(ValueError):
            ss.generate("/mnt/x/SteamLibrary", "/mnt/x/SteamLibrary/proton")

    def test_refuses_bad_uuid_and_relative(self):
        with self.assertRaises(ValueError):
            ss.generate("/mnt/x/SteamLibrary", "/home/u/proton", ntfs_uuid="nope!")
        with self.assertRaises(ValueError):
            ss.generate("relative/SteamLibrary", "/home/u/proton")

    def test_systemd_escape(self):
        self.assertEqual(
            ss.systemd_escape_path("/mnt/steam-shared/SteamLibrary/steamapps/compatdata"),
            "mnt-steam\\x2dshared-SteamLibrary-steamapps-compatdata",
        )
        self.assertEqual(ss.systemd_escape_path("/"), "-")


class TestCli(unittest.TestCase):
    def test_check_and_generate_round_trip(self):
        with tempfile.TemporaryDirectory() as root:
            lib = make_library(root, compat="symlink")
            mounts_file = os.path.join(root, "mounts")
            with open(mounts_file, "w") as f:
                f.write(
                    f"/dev/a {root} ntfs3 rw,windows_names 0 0\n"
                    f"/dev/b {root}/native-proton ext4 rw 0 0\n"
                )
            rc = ss.main(
                ["check", "--library", lib, "--windows-root", root,
                 "--proc-mounts", mounts_file, "--json"]
            )
            self.assertEqual(rc, 0)
            out = os.path.join(root, "bundle")
            rc = ss.main(
                ["generate", "--library", lib,
                 "--compat-root", os.path.join(root, "native-proton"),
                 "--out", out, "--allow-same-device"]
            )
            self.assertEqual(rc, 0)
            self.assertTrue(os.path.exists(os.path.join(out, "plan.json")))
            self.assertEqual(
                len([n for n in os.listdir(out) if n.endswith(".mount")]), 2
            )


if __name__ == "__main__":
    unittest.main()
