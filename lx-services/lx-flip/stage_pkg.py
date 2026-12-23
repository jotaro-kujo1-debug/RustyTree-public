#!/usr/bin/env python3
# stage_pkg.py - assemble rt_lxcore driver package staging dir.
# Own code, container only. Gate step (3) preparation: the
# TESTSIGNING guest install becomes one copy-box (copy the
# staging dir into the guest, run install.ps1 elevated) when
# Mikal gives exact go-ahead. Nothing here touches a guest,
# loads a driver, or commits binaries: staging is /tmp only.
#
# Members: rt_lxcore.inf/.sys/.cat, rt_testsign.cer (public
# DER cert only, private key NEVER packaged), rt_lxprobe.exe
# (gate step (4) device/IOCTL/ring probe, container-built,
# never run in a guest), rt_lxagent.exe (gate step (4)
# agent-mailbox register/get-pending/complete/unregister
# speaker, container-built, never run in a guest),
# install.ps1, verify.ps1,
# rollback.ps1, MANIFEST.txt (SHA-256 per file).
# Fail closed: any missing input, missing osslsigncode, or
# catalog verify failure aborts before MANIFEST is written.
import hashlib
import os
import shutil
import subprocess
import sys

STAGE = "/tmp/rt_lxcore-pkg"
MEMBERS = ["rt_lxcore.inf", "rt_lxcore.sys", "rt_lxcore.cat",
           "rt_testsign.cer", "rt_lxprobe.exe", "rt_lxagent.exe",
           "install.ps1",
           "verify.ps1", "rollback.ps1"]


def fail(msg):
    sys.stderr.write("FAIL stage_pkg: %s\n" % msg)
    return 1


def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.stderr.write("FAIL: %s\n%s%s"
                         % (" ".join(cmd), r.stdout, r.stderr))
    return r.returncode == 0


def main(argv):
    stage = argv[1] if len(argv) > 1 else STAGE
    here = os.path.dirname(os.path.abspath(__file__))
    sources = {
        "rt_lxcore.inf": os.path.join(here, "rt_lxcore.inf"),
        "rt_lxcore.sys": "/tmp/rt_lxcore.sys",
        "rt_lxcore.cat": "/tmp/rt_lxcore.cat",
        "rt_lxprobe.exe": "/tmp/rt_lxprobe.exe",
        "rt_lxagent.exe": "/tmp/rt_lxagent.exe",
        "install.ps1": os.path.join(here, "install.ps1"),
        "verify.ps1": os.path.join(here, "verify.ps1"),
        "rollback.ps1": os.path.join(here, "rollback.ps1"),
    }
    cert_pem = "/tmp/rt_testsign.crt"
    for name, path in sorted(sources.items()):
        if not os.path.isfile(path):
            return fail("missing input %s (%s); run build.sh first"
                        % (name, path))
    if not os.path.isfile(cert_pem):
        return fail("missing test cert %s; run make_cat.py first"
                    % cert_pem)
    if shutil.which("osslsigncode") is None:
        return fail("osslsigncode absent; cannot verify catalog")
    # Catalog must verify against the test cert, and the .sys
    # must verify as a catalog member, before staging.
    if not run(["osslsigncode", "verify", "-CAfile", cert_pem,
                "-in", sources["rt_lxcore.cat"]]):
        return fail("osslsigncode verify of catalog failed")
    if not run(["osslsigncode", "verify", "-CAfile", cert_pem,
                "-catalog", sources["rt_lxcore.cat"],
                "-in", sources["rt_lxcore.sys"]]):
        return fail("osslsigncode verify -catalog of .sys failed")
    # Public cert only, DER form for Import-Certificate.
    try:
        from cryptography import x509
        from cryptography.hazmat.primitives.serialization import (
            Encoding)
        cert = x509.load_pem_x509_certificate(
            open(cert_pem, "rb").read())
        cer_der = cert.public_bytes(Encoding.DER)
    except Exception as e:  # fail closed, exact reason
        return fail("cannot load/convert test cert: %r" % (e,))
    if b"PRIVATE KEY" in cer_der:
        return fail("converted cert contains private key material")
    # Fresh staging dir. Guard: only ever wipe under /tmp.
    stage_abs = os.path.abspath(stage)
    if not stage_abs.startswith("/tmp/"):
        return fail("staging dir must be under /tmp: %s" % stage_abs)
    if os.path.isdir(stage_abs):
        shutil.rmtree(stage_abs)
    os.makedirs(stage_abs)
    for name, path in sources.items():
        shutil.copyfile(path, os.path.join(stage_abs, name))
    with open(os.path.join(stage_abs, "rt_testsign.cer"), "wb") as f:
        f.write(cer_der)
    lines = ["# rt_lxcore package manifest (SHA-256)",
             "# container-staged only; guest install NOT run; "
             "driver NOT ready to test until gate steps (3)-(4)"]
    for name in MEMBERS:
        data = open(os.path.join(stage_abs, name), "rb").read()
        digest = hashlib.sha256(data).hexdigest()
        lines.append("%s  %s" % (digest, name))
        print("staged %s %d bytes sha256 %s"
              % (name, len(data), digest))
    with open(os.path.join(stage_abs, "MANIFEST.txt"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print("stage_pkg: %s complete (%d members + MANIFEST.txt, "
          "/tmp only, guest install not run, driver not loaded)"
          % (stage_abs, len(MEMBERS)))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
