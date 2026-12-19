#!/usr/bin/env python3
"""Launch one persistent NK guest using the upstream NK boot/UEFI machinery.

This is an orchestration shim, not a second boot implementation: ESP building,
firmware selection, CPU policy and QEMU device arguments come from upstream
tools/boot_test.py. The Rust nanokrnl puppeteer owns this process and the
COM2 socket.
"""
import argparse
import ctypes
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

_LIBC = ctypes.CDLL(None, use_errno=True)
_PR_SET_PDEATHSIG = 1


def die_with_parent():
    _LIBC.prctl(_PR_SET_PDEATHSIG, signal.SIGKILL)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--nk-source", required=True)
    parser.add_argument("--run-dir", required=True)
    parser.add_argument("--scenario", default="x86_64-serial")
    args = parser.parse_args()

    # If nanokrnl exits unexpectedly, kill this supervisor. QEMU is separately
    # armed with the same parent-death behavior below.
    die_with_parent()
    nk_root = Path(args.nk_source).expanduser().resolve()
    tools = nk_root / "tools"
    if not (tools / "boot_test.py").is_file():
        raise SystemExit(f"NK source has no tools/boot_test.py: {nk_root}")
    sys.path.insert(0, str(tools))
    import boot_test

    scenarios = boot_test.load_scenarios()
    if args.scenario not in scenarios:
        raise SystemExit(f"unknown NK scenario {args.scenario!r}")
    sc = scenarios[args.scenario]
    if sc.get("arch") != "x86_64" or not sc.get("serial2"):
        raise SystemExit("puppeteer requires an x86_64 scenario with serial2=true")

    directory = Path(args.run_dir).expanduser().resolve()
    directory.mkdir(parents=True, exist_ok=False)
    for firmware in boot_test.FIRMWARE["x86_64"]:
        if not Path(firmware).is_file():
            raise SystemExit(f"OVMF firmware missing: {firmware}")

    missing = boot_test.mkesp.build(
        "x86_64",
        directory / "esp.img",
        cmdline=boot_test.kernel_cmdline(sc),
        registry=sc.get("registry", ()),
        kernel_variant=sc.get("kernel", "default"),
    )
    if missing:
        print("NK optional ESP inputs missing: " + ", ".join(missing), file=sys.stderr)
    shutil.copyfile(boot_test.FIRMWARE["x86_64"][1], directory / "vars.fd")

    command = boot_test.qemu_command(
        "x86_64",
        boot_test.smp_of(sc),
        False,
        disk=sc.get("disk"),
        usb=sc.get("usb"),
        usb_kbd=bool(sc.get("usb_kbd", False)),
        serial2=True,
        hotplug=bool(sc.get("hotplug", False)),
        nic=sc.get("nic"),
        memory=sc.get("memory"),
        no_i8042=bool(sc.get("no_i8042", False)),
        vga=sc.get("vga"),
        tcg_no_smap=bool(sc.get("tcg_no_smap", False)),
        iommu=sc.get("iommu", False),
    )
    serial_log = (directory / "serial.log").open("wb")
    qemu_error = (directory / "qemu.err").open("wb")
    proc = subprocess.Popen(
        command,
        cwd=directory,
        stdin=subprocess.DEVNULL,
        stdout=serial_log,
        stderr=qemu_error,
        start_new_session=True,
        preexec_fn=boot_test.die_with_parent,
    )
    (directory / "qemu.pid").write_text(str(proc.pid) + "\n")
    serial_log.flush()
    qemu_error.flush()
    print(f"READY\t{directory / 'ser2.sock'}\t{directory / 'qmp.sock'}", flush=True)

    def stop(signum, _frame):
        if proc.poll() is None:
            try:
                os.killpg(proc.pid, signal.SIGTERM)
                proc.wait(timeout=5)
            except (ProcessLookupError, subprocess.TimeoutExpired):
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGHUP, stop)
    try:
        return proc.wait()
    finally:
        if proc.poll() is None:
            stop(signal.SIGTERM, None)
        serial_log.close()
        qemu_error.close()


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(130)
