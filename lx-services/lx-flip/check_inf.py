#!/usr/bin/env python3
"""Mechanical INF checker for rt_lxcore.inf. Own code.

Membrane only: parses text, asserts cross-references. It is not
InfVerif, not signing, and proves no guest PnP start.
"""
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
checks = 0
failures = []


def check(cond, label):
    global checks
    checks += 1
    if not cond:
        failures.append(label)


def main():
    inf = (HERE / "rt_lxcore.inf").read_text(encoding="utf-8")
    drv = (HERE / "rt_lxcore_drv.c").read_text(encoding="utf-8")

    # Parse sections: name -> list of (key, value) / bare lines.
    sections = {}
    current = None
    for raw in inf.splitlines():
        line = raw.split(";", 1)[0].strip()
        if not line:
            continue
        m = re.match(r"^\[(.+)\]$", line)
        if m:
            current = m.group(1).strip()
            sections.setdefault(current.lower(), [])
            continue
        if current is None:
            failures.append(f"entry outside section: {line}")
            continue
        if "=" in line:
            k, v = line.split("=", 1)
            sections[current.lower()].append((k.strip(), v.strip()))
        else:
            sections[current.lower()].append((line, ""))

    def entries(name):
        return dict((k.lower(), v) for k, v in sections.get(name.lower(), []))

    def has(name):
        return name.lower() in sections

    ver = entries("Version")
    check(has("Version"), "Version section exists")
    check(ver.get("signature") == '"$WINDOWS NT$"'.lower() or
          ver.get("signature") == '"$WINDOWS NT$"', "Signature $WINDOWS NT$")
    check(ver.get("class") == "System", "Class System")
    check(ver.get("classguid", "").lower() ==
          "{4d36e97d-e325-11ce-bfc1-08002be10318}", "System class GUID exact")
    check("provider" in ver, "Provider present")
    check(ver.get("catalogfile") == "rt_lxcore.cat", "CatalogFile rt_lxcore.cat")
    check(re.fullmatch(r"\d{2}/\d{2}/\d{4},\d+\.\d+\.\d+\.\d+",
                       ver.get("driverver", "")) is not None,
          "DriverVer date,version shape")

    # Hardware match: exactly the sourced ivshmem ID, no SUBSYS guess.
    models = sections.get("rustytree.ntamd64", [])
    hwids = [v for _k, v in models]
    check(any("PCI\\VEN_1AF4&DEV_1110" in v for v in hwids),
          "Models matches PCI VEN_1AF4 DEV_1110")
    check(not any("SUBSYS" in v.upper() for v in hwids),
          "no unsourced SUBSYS variant")
    check(has("Manufacturer"), "Manufacturer section exists")
    mfg_vals = [v for _k, v in sections.get("manufacturer", [])]
    check(any(v.startswith("RustyTree") and "NTamd64" in v for v in mfg_vals),
          "Manufacturer -> RustyTree NTamd64 models")

    # Referenced install/services/copy sections all exist.
    check(has("RtLxcore_Inst.NT"), "DDInstall section exists")
    check(has("RtLxcore_Inst.NT.Services"), "DDInstall.Services exists")
    check(has("RtLxcore.CopyFiles"), "CopyFiles section exists")
    check(has("RtLxcore.Service"), "service-install section exists")
    check(has("SourceDisksNames"), "SourceDisksNames exists")
    check(has("SourceDisksFiles"), "SourceDisksFiles exists")
    check(has("DestinationDirs"), "DestinationDirs exists")
    check(has("Strings"), "Strings exists")

    copy_src = [k for k, _v in sections.get("rtlxcore.copyfiles", [])]
    check(copy_src == ["rt_lxcore.sys"], "CopyFiles lists rt_lxcore.sys only")
    sdf = entries("SourceDisksFiles")
    check(all(f.lower() in sdf for f in copy_src),
          "every CopyFiles source in SourceDisksFiles")
    check(sdf.get("rt_lxcore.sys") == "1", "rt_lxcore.sys on disk 1")
    check("1" in entries("SourceDisksNames"), "disk 1 named")
    dest = entries("DestinationDirs")
    check(dest.get("rtlxcore.copyfiles") == "12",
          "CopyFiles dest dirid 12 (system32 drivers)")

    # AddService: function driver flag 2, service == binary stem.
    svc_lines = [v for k, v in sections.get("rtlxcore_inst.nt.services", [])
                 if k.lower() == "addservice"]
    check(len(svc_lines) == 1, "exactly one AddService (one function driver)")
    parts = [p.strip() for p in svc_lines[0].split(",")] if svc_lines else []
    check(len(parts) == 3 and parts[0] == "rt_lxcore",
          "AddService service name rt_lxcore")
    check(len(parts) == 3 and int(parts[1], 0) == 0x2,
          "AddService flag SPSVCINST_ASSOCSERVICE (2)")
    check(len(parts) == 3 and has(parts[2]),
          "AddService references existing section")
    svc = entries("RtLxcore.Service")
    check(svc.get("servicetype") == "1", "ServiceType 1 kernel driver")
    check(svc.get("starttype") == "3", "StartType 3 demand (PnP) start")
    check(svc.get("errorcontrol") == "1", "ErrorControl 1 normal")
    check(svc.get("servicebinary") == r"%12%\rt_lxcore.sys",
          "ServiceBinary %12% rt_lxcore.sys")
    check(parts and svc.get("servicebinary", "").endswith(parts[0] + ".sys"),
          "service name == binary stem")

    # Match driver code as-is: PnP AddDevice, control device,
    # no parameters read, no interface GUID to reference.
    check("DriverExtension->AddDevice" in drv, "code sets AddDevice")
    check("IRP_MN_START_DEVICE" in drv, "code handles START_DEVICE")
    check(r"\Device\lxcore" in drv, "code control device lxcore")
    check("(void)reg_path" in drv, "code reads no parameters -> no AddReg")
    check(all(k.lower() != "addreg"
              for rows in sections.values() for k, _v in rows),
          "INF has no AddReg directive")
    check("IoRegisterDeviceInterface" not in drv,
          "code has no device interface GUID")
    guids = re.findall(r"\{[0-9a-fA-F-]{36}\}", inf)
    check(guids == ["{4d36e97d-e325-11ce-bfc1-08002be10318}"],
          "only GUID in INF is sourced System class GUID")

    # Strings tokens used are all defined.
    strings = entries("Strings")
    tokens = set(re.findall(r"%([A-Za-z][A-Za-z0-9_]*)%", inf))
    check(all(t.lower() in strings for t in tokens),
          f"all %tokens% defined in Strings ({sorted(tokens)})")

    check(not re.search(r"\b(TODO|FIXME|XXX|PLACEHOLDER)\b", inf),
          "no placeholder tokens")
    check("generated and test-signed in the container only" in inf
          and "ready to test" in inf,
          "catalog/not-ready membrane label present")

    if failures:
        for f in failures:
            print(f"FAIL: {f}")
        print(f"check_inf: {checks - len(failures)}/{checks} PASS")
        return 1
    print(f"check_inf: {checks}/{checks} PASS "
          "(INF text only; catalog container-only, no guest PnP start)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
