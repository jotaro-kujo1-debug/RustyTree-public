#!/usr/bin/env python3
"""Patch NK tools/fatdisk.py: stage nkagent as nkgui/wininit.

Agent answers 0x104a in Session 1 then chains nkgui-real.exe;
Session 0 agent is wininit keepalive only. Adds ::nk dir for
crossing frame. Fails closed if staging shape changed.
"""
import pathlib
import sys

p = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/nk/tools/fatdisk.py")
s = p.read_text()
old = (
    '            nkgui = mkesp.ROOT / "target" / "x86_64-unknown-uefi" / "release" / "nkgui.efi"\n'
    '            copies.append((nkgui, "::Windows/System32/nkgui.exe"))\n'
    '            copies.append((nkgui, "::Windows/System32/wininit.exe"))'
)
new = (
    '            nkgui = mkesp.ROOT / "target" / "x86_64-unknown-uefi" / "release" / "nkgui.efi"\n'
    '            agent = Path(os.environ["NKAGENT_EFI"])\n'
    '            copies.append((nkgui, "::Windows/System32/nkgui.exe"))\n'
    '            copies.append((nkgui, "::Windows/System32/wininit.exe"))\n'
    '            copies.append((agent, "::Windows/System32/nkagent.exe"))\n'
    '            copies.append((nkgui, "::Windows/System32/nkgui-real.exe"))\n'
    '            dirs.append("::nk")'
)
assert old in s, "fatdisk staging shape changed"
p.write_text(s.replace(old, new))
reg = p.parent.parent / "fixtures/registry-win32-gui.txt"
r = reg.read_text()
old_r = 'value CmdLine sz "C:\\\\Windows\\\\System32\\\\nkgui.exe --session1"'
assert old_r in r, "CmdLine shape changed"
reg.write_text(r.replace(old_r, 'value CmdLine sz "C:\\\\Windows\\\\System32\\\\nkagent.exe"'))
print("fatdisk patched: nkagent staged via CmdLine, nkgui genuine")

bt = p.parent / "boot_test.py"
b = bt.read_text()
assert "        if not disk_wrong:\n            data.unlink(missing_ok=True)" in b
bt.write_text(b.replace("        if not disk_wrong:\n            data.unlink(missing_ok=True)",
                        "        if not disk_wrong and not KEEP:\n            data.unlink(missing_ok=True)"))
print("boot_test patched: KEEP keeps data.img evidence")
