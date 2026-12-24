#!/usr/bin/env python3
"""Unit tests for gui_helper core. No GUI, no execution of real commands."""
import tempfile
import unittest
from pathlib import Path

import gui_helper as g


class InstallCommandTests(unittest.TestCase):
    def test_guest_exe_maps_home_to_tsclient(self):
        with tempfile.TemporaryDirectory() as home:
            p = Path(home) / "Downloads" / "setup.exe"
            p.parent.mkdir()
            p.touch()
            cmd = g.build_install_command(str(p), "guest", home=home)
            self.assertEqual(
                cmd, ["winapps", "manual", "\\\\tsclient\\home\\Downloads\\setup.exe"])

    def test_guest_outside_home_refused(self):
        with tempfile.TemporaryDirectory() as home:
            with self.assertRaises(ValueError):
                g.build_install_command("/tmp/setup.exe", "guest", home=home)

    def test_wine_exe_and_msi(self):
        self.assertEqual(g.build_install_command("/tmp/a.exe", "wine"),
                         ["wine", "/tmp/a.exe"])
        self.assertEqual(g.build_install_command("/tmp/a.msi", "wine"),
                         ["wine", "msiexec", "/i", "/tmp/a.msi"])

    def test_bad_extension_and_target_refused(self):
        with self.assertRaises(ValueError):
            g.build_install_command("/tmp/a.zip", "wine")
        with self.assertRaises(ValueError):
            g.build_install_command("/tmp/a.exe", "moon")

    def test_no_sudo_anywhere(self):
        cmds = [
            g.build_install_command("/tmp/a.exe", "wine"),
            g.build_open_winapps_command(),
            g.build_muse_command(which=lambda b: None),
            g.build_folder_command("Desktop", home="/home/x"),
        ] + g.build_guest_status_commands()
        for cmd in cmds:
            self.assertNotIn("sudo", cmd)


class MuseCommandTests(unittest.TestCase):
    def test_brave_app_window_preferred(self):
        which = lambda b: "/usr/bin/brave" if b == "brave" else None
        self.assertEqual(g.build_muse_command(which=which),
                         ["/usr/bin/brave", "--app=https://muse.ai"])

    def test_chromium_fallback_then_xdg_open(self):
        which = lambda b: "/usr/bin/chromium" if b == "chromium" else None
        self.assertEqual(g.build_muse_command(which=which)[0], "/usr/bin/chromium")
        self.assertEqual(g.build_muse_command(which=lambda b: None),
                         ["xdg-open", "https://muse.ai"])


class LauncherTests(unittest.TestCase):
    def _write(self, d, fname, name, hidden=False):
        p = Path(d) / fname
        p.write_text("[Desktop Entry]\nType=Application\n"
                     f"Name={name}\nExec=winapps x\n"
                     + ("NoDisplay=true\n" if hidden else ""))
        return p

    def test_scan_exact_list(self):
        with tempfile.TemporaryDirectory() as d:
            self._write(d, "winapps-word.desktop", "Word")
            self._write(d, "winapps-junk.desktop", "Junk App", hidden=True)
            self._write(d, "other.desktop", "Not WinApps")
            apps = g.scan_winapps_launchers(d)
            self.assertEqual([(a["name"], a["hidden"]) for a in apps],
                             [("Junk App", True), ("Word", False)])

    def test_scan_missing_dir_is_empty(self):
        self.assertEqual(g.scan_winapps_launchers("/nonexistent-xyz"), [])

    def test_hide_show_roundtrip_with_backup(self):
        with tempfile.TemporaryDirectory() as d:
            p = self._write(d, "winapps-word.desktop", "Word")
            original = p.read_text()
            backup = g.set_launcher_hidden(p, True)
            self.assertTrue(backup.exists())
            self.assertEqual(backup.read_text(), original)
            self.assertIn("NoDisplay=true", p.read_text())
            self.assertTrue(g.parse_desktop_file(p)["hidden"])
            g.set_launcher_hidden(p, False)
            self.assertNotIn("NoDisplay", p.read_text())
            self.assertFalse(g.parse_desktop_file(p)["hidden"])
            self.assertTrue(p.exists())  # never deleted


class StatusAndFolderTests(unittest.TestCase):
    def test_guest_status_is_read_only(self):
        cmds = g.build_guest_status_commands("Mikals")
        self.assertEqual(cmds[0],
                         ["virsh", "-c", "qemu:///system", "domstate", "Mikals"])
        self.assertEqual(cmds[1][3], "snapshot-list")
        for cmd in cmds:
            for verb in ("start", "destroy", "snapshot-create", "snapshot-revert"):
                self.assertNotIn(verb, cmd)

    def test_folder_command_and_refusal(self):
        self.assertEqual(g.build_folder_command("Downloads", home="/home/x"),
                         ["xdg-open", "/home/x/Downloads"])
        with self.assertRaises(ValueError):
            g.build_folder_command("etc", home="/home/x")

    def test_dry_run_executes_nothing(self):
        lines = []
        result = g.run_command(["false"], dry_run=True, log=lines.append)
        self.assertIsNone(result)
        self.assertIn("test mode", lines[-1])


if __name__ == "__main__":
    unittest.main(verbosity=2)
