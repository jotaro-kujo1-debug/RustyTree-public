#!/usr/bin/env python3
# check_pkg.py - assert staged rt_lxcore package is complete
# and fail-closed. Own code, container only: staging dir
# exact member set, MANIFEST.txt SHA-256 match per member,
# no private key material anywhere in package, packaged
# .cer is the cert embedded in the catalog, staged INF/SYS/
# CAT byte-identical to build outputs, guest scripts carry
# the required fail-closed checks/markers and no placeholder.
# Tamper case: flipped .sys byte must be detected.
# Membrane proof only: guest install/PnP/BAR2 not run.
import hashlib
import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_cat  # parse() DER walker, main() guarded

STAGE = "/tmp/rt_lxcore-pkg"
MEMBERS = ["rt_lxcore.inf", "rt_lxcore.sys", "rt_lxcore.cat",
           "rt_testsign.cer", "rt_lxprobe.exe", "rt_lxagent.exe",
           "install.ps1",
           "verify.ps1", "rollback.ps1"]
CHECKS = []


def check(name, ok):
    CHECKS.append((name, bool(ok)))
    if not ok:
        print("FAIL %s" % name)


def manifest_failures(stage):
    """Return list of manifest problems; empty = hashes match."""
    problems = []
    path = os.path.join(stage, "MANIFEST.txt")
    if not os.path.isfile(path):
        return ["MANIFEST.txt missing"]
    entries = {}
    for line in open(path).read().splitlines():
        parts = line.split("  ")
        if len(parts) == 2 and len(parts[0]) == 64:
            entries[parts[1]] = parts[0]
    for name in MEMBERS:
        member = os.path.join(stage, name)
        if name not in entries:
            problems.append("%s not in manifest" % name)
        elif not os.path.isfile(member):
            problems.append("%s missing" % name)
        elif hashlib.sha256(open(member, "rb").read()).hexdigest() \
                != entries[name]:
            problems.append("%s hash mismatch" % name)
    extra = set(entries) - set(MEMBERS)
    if extra:
        problems.append("manifest extra entries %s" % sorted(extra))
    return problems


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    check("staging dir exists", os.path.isdir(STAGE))
    if not os.path.isdir(STAGE):
        print("check_pkg: 0/1 PASS (staging absent)")
        return 1
    present = sorted(os.listdir(STAGE))
    check("exact member set + MANIFEST.txt",
          present == sorted(MEMBERS + ["MANIFEST.txt"]))
    problems = manifest_failures(STAGE)
    for name in MEMBERS:
        check("manifest sha256 %s" % name,
              not any(name in p for p in problems))
    check("manifest no extra entries",
          not any("extra" in p for p in problems))
    # No private key material: extensions + content scan.
    check("no .key/.pfx/.p12 member",
          not any(n.endswith((".key", ".pfx", ".p12"))
                  for n in present))
    blob = b"".join(open(os.path.join(STAGE, n), "rb").read()
                    for n in present)
    check("no PRIVATE KEY bytes in package",
          b"PRIVATE KEY" not in blob)
    # Packaged cert: DER x509, codeSigning, == catalog signer.
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes
    cer = open(os.path.join(STAGE, "rt_testsign.cer"), "rb").read()
    try:
        cert = x509.load_der_x509_certificate(cer)
        cer_ok = True
    except Exception:
        cert, cer_ok = None, False
    check("rt_testsign.cer parses as DER x509", cer_ok)
    check("cert subject RustyTree Test Signing",
          cer_ok and "RustyTree Test Signing"
          in cert.subject.rfc4514_string())
    eku_ok = False
    if cer_ok:
        try:
            eku = cert.extensions.get_extension_for_class(
                x509.ExtendedKeyUsage).value
            eku_ok = x509.OID_CODE_SIGNING in list(eku)
        except Exception:
            eku_ok = False
    check("cert EKU codeSigning", eku_ok)
    cat = open(os.path.join(STAGE, "rt_lxcore.cat"), "rb").read()
    root, end = check_cat.parse(cat)
    signed = root.children[1].children[0]
    embedded = [x509.load_der_x509_certificate(c.raw)
                for c in signed.children[3].children]
    check("package cert == catalog embedded cert",
          cer_ok and any(
              c.fingerprint(hashes.SHA256())
              == cert.fingerprint(hashes.SHA256())
              for c in embedded))
    # Staged payloads byte-identical to build outputs.
    check("staged inf == repo inf",
          open(os.path.join(STAGE, "rt_lxcore.inf"), "rb").read()
          == open(os.path.join(here, "rt_lxcore.inf"), "rb").read())
    check("staged sys == /tmp build sys",
          open(os.path.join(STAGE, "rt_lxcore.sys"), "rb").read()
          == open("/tmp/rt_lxcore.sys", "rb").read())
    check("staged cat == /tmp build cat",
          cat == open("/tmp/rt_lxcore.cat", "rb").read())
    check("staged probe exe == /tmp build probe exe",
          open(os.path.join(STAGE, "rt_lxprobe.exe"), "rb").read()
          == open("/tmp/rt_lxprobe.exe", "rb").read())
    agent = open(os.path.join(STAGE, "rt_lxagent.exe"), "rb").read()
    check("staged agent exe == /tmp build agent exe",
          agent == open("/tmp/rt_lxagent.exe", "rb").read())
    pe_off = int.from_bytes(agent[0x3c:0x40], "little") \
        if len(agent) > 0x40 else -1
    check("staged agent exe is PE (MZ + PE signature)",
          agent[:2] == b"MZ" and 0 <= pe_off < len(agent) - 4
          and agent[pe_off:pe_off + 4] == b"PE\x00\x00")
    # Guest scripts: required fail-closed checks + markers.
    scripts = {n: open(os.path.join(STAGE, n)).read()
               for n in ("install.ps1", "verify.ps1",
                         "rollback.ps1")}
    required = {
        "install.ps1": [
            "WindowsBuiltInRole]::Administrator",
            "Get-FileHash", "Confirm-SecureBootUEFI",
            "Secure Boot is ON", "Import-Certificate",
            "LocalMachine\\$store", "'Root'", "'TrustedPublisher'",
            "bcdedit.exe /set testsigning on",
            "pnputil.exe /add-driver", "/install",
            "LASTEXITCODE", "RT_LXCORE_INSTALL_FAIL",
            "RT_LXCORE_INSTALL_OK", "RT_LXCORE_REBOOT_REQUIRED"],
        "verify.ps1": [
            "pnputil.exe /enum-drivers", "VEN_1AF4&DEV_1110",
            "Get-PnpDevice", "Get-Service -Name 'rt_lxcore'",
            "CreateFileW", "\\\\.\\lxcore",
            "RT_LXCORE_DEVICE_OPEN_OK", "rt_lxprobe.exe",
            "RT_LXPROBE_OK", "RT_LXCORE_PROBE_EXIT",
            "rt_lxagent.exe", "--max-requests",
            "--max-idle-polls", "RT_LXCORE_AGENT_EXIT",
            "RT_LXCORE_AGENT_MAILBOX", "agent-exit-ok",
            "agent-mailbox-line-ok",
            "RT_LXCORE_VERIFY_FAIL",
            "RT_LXCORE_VERIFY_OK"],
        "rollback.ps1": [
            "WindowsBuiltInRole]::Administrator",
            "pnputil.exe /delete-driver", "/uninstall", "/force",
            "Thumbprint", "Remove-Item",
            "bcdedit.exe /set testsigning off",
            "RT_LXCORE_ROLLBACK_FAIL", "RT_LXCORE_ROLLBACK_OK"],
    }
    for name, needles in required.items():
        for needle in needles:
            check("%s contains %s" % (name, needle),
                  needle in scripts[name])
        check("%s no placeholder" % name,
              not any(w in scripts[name]
                      for w in ("TODO", "TBD", "PLACEHOLDER",
                                "FIXME")))
        check("%s staged == repo" % name,
              scripts[name] == open(os.path.join(here, name)).read())
    # Tamper: flipped .sys byte in a copy must be detected.
    tamper = "/tmp/rt_lxcore-pkg-tamper"
    if os.path.isdir(tamper):
        shutil.rmtree(tamper)
    shutil.copytree(STAGE, tamper)
    sys_path = os.path.join(tamper, "rt_lxcore.sys")
    data = bytearray(open(sys_path, "rb").read())
    data[0] ^= 0xFF
    open(sys_path, "wb").write(bytes(data))
    check("tampered sys detected by manifest",
          any("rt_lxcore.sys" in p
              for p in manifest_failures(tamper)))
    shutil.rmtree(tamper)
    passed = sum(1 for _n, ok in CHECKS if ok)
    print("check_pkg: %d/%d PASS" % (passed, len(CHECKS)))
    return 0 if passed == len(CHECKS) else 1


if __name__ == "__main__":
    raise SystemExit(main())
