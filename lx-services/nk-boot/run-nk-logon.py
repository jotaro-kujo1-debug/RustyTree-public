#!/usr/bin/env python3
"""NK interactive-logon attempt: longer QEMU TCG run with monitor socket,
periodic screendump PPM + pixel check, sendkey Enter / ctrl-alt-delete
after LogonUI spawns (per serial log). Glue only; donor NK as-is.
Evidence (serial, PPMs, events) goes to NK_LOGON_EVIDENCE, never committed.
Fresh qcow2 overlay over tiny10.qcow2 (original never written)."""
import os, socket, subprocess, sys, time
from pathlib import Path

WORK = Path(os.environ.get("NK_BOOT_WORK", Path.home() / "workspace/nk-boot-work"))
EV = Path(os.environ.get("NK_LOGON_EVIDENCE", WORK / "logon-attempt"))
TIMEOUT = int(os.environ.get("NK_LOGON_TIMEOUT", "1500"))
EV.mkdir(parents=True, exist_ok=True)
SERIAL = EV / "serial.log"
MON = EV / "monitor.sock"
for p in (MON,):
    p.unlink(missing_ok=True)
subprocess.run(["cp", "-f", "/usr/share/OVMF/OVMF_VARS_4M.fd", str(EV / "vars.fd")], check=True)
subprocess.run(["qemu-img", "create", "-f", "qcow2", "-F", "qcow2", "-b",
                str(Path.home() / "workspace/tiny10-vm/tiny10.qcow2"),
                str(EV / "overlay.qcow2")], check=True, capture_output=True)

cmd = ["qemu-system-x86_64", "-machine", "q35", "-cpu", "max,-smap",
       "-m", "2048M", "-smp", "2",
       "-drive", "if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd",
       "-drive", f"if=pflash,format=raw,file={EV}/vars.fd",
       "-drive", f"if=none,id=esp,format=raw,file={WORK}/esp-bundle.img",
       "-device", "virtio-blk-pci,drive=esp,bootindex=0",
       "-drive", f"if=none,id=win10,format=qcow2,file={EV}/overlay.qcow2",
       "-device", "ide-hd,drive=win10,bus=ide.0",
       "-vga", "std", "-display", "none", "-no-reboot",
       "-device", "qemu-xhci,id=xhci",
       "-device", "usb-kbd,bus=xhci.0,port=1,id=kbd0",
       "-device", "usb-tablet,bus=xhci.0,port=2,id=tab0",
       "-nic", "none",
       "-monitor", f"unix:{MON},server,nowait",
       "-serial", f"file:{SERIAL}"]
events = open(EV / "events.log", "w")
t0 = time.time()
def log(msg):
    line = f"[{time.time()-t0:7.1f}s] {msg}"
    print(line, flush=True); events.write(line + "\n"); events.flush()

proc = subprocess.Popen(cmd, stdout=open(EV / "qemu-stdout.log", "wb"),
                        stderr=subprocess.STDOUT)
log(f"qemu pid={proc.pid} timeout={TIMEOUT}s cmd={' '.join(cmd)}")

def mon(command):
    s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(str(MON))
    s.recv(4096); s.sendall((command + "\n").encode()); time.sleep(0.3)
    try: out = s.recv(65536).decode(errors="replace")
    except socket.timeout: out = "(no reply)"
    s.close(); return out.strip().splitlines()[-1:] or [""]

def pixel_check(ppm):
    data = ppm.read_bytes()
    # P6 header: magic, dims, maxval, single whitespace
    parts, idx = [], 0
    while len(parts) < 4:
        while data[idx:idx+1].isspace(): idx += 1
        if data[idx:idx+1] == b"#":
            while data[idx:idx+1] != b"\n": idx += 1
            continue
        j = idx
        while not data[j:j+1].isspace(): j += 1
        parts.append(data[idx:j]); idx = j
    idx += 1
    w, h = int(parts[1]), int(parts[2]); px = data[idx:idx + w * h * 3]
    nonzero = sum(1 for b in px if b)
    colors = {px[i:i+3] for i in range(0, len(px) - 2, 997 * 3)}
    mean = sum(px[::997]) / max(1, len(px[::997]))
    return f"{ppm.name}: {w}x{h} bytes={len(data)} nonzero={nonzero}/{len(px)} sampled_distinct_colors={len(colors)} sampled_mean={mean:.1f}"

def dump(tag):
    ppm = EV / f"screen-{tag}.ppm"
    mon(f"screendump {ppm}"); time.sleep(1)
    log(pixel_check(ppm) if ppm.exists() else f"{ppm.name}: MISSING")

def serial_text():
    return SERIAL.read_bytes().decode(errors="replace") if SERIAL.exists() else ""

# input plan, seconds after LogonUI spawn first seen in serial
plan = [(30, "dump", "logonui+30"), (45, "key", "ret"), (75, "dump", "after-enter"),
        (90, "key", "ctrl-alt-delete"), (120, "dump", "after-cad"),
        (135, "key", "ret"), (165, "dump", "after-enter2"),
        (180, "key", "spc"), (210, "dump", "after-space"),
        (240, "key", "ret"), (300, "dump", "logonui+300")]
logonui_at = None; done = set(); next_periodic = 60; shell_at = None
while time.time() - t0 < TIMEOUT:
    if proc.poll() is not None:
        log(f"qemu exited rc={proc.returncode}"); break
    el = time.time() - t0
    txt = serial_text()
    if logonui_at is None and "LogonUI" in txt:
        logonui_at = el; log("LogonUI seen in serial")
    if shell_at is None and any(k in txt for k in ("explorer.exe", "userinit", "cmd.exe\"")):
        # cmd.exe appears in cmdline dumps; require ps-spawn context
        for line in txt.splitlines():
            if "ps-spawn" in line and any(k in line for k in ("explorer", "userinit", "cmd.exe")):
                shell_at = el; log(f"SHELL SPAWN: {line.strip()}"); break
    if el >= next_periodic:
        dump(f"t{int(el)}"); next_periodic += 120
        spawns = [l.strip() for l in txt.splitlines() if "ps-spawn" in l]
        log(f"ps-spawn count={len(spawns)} last={spawns[-1] if spawns else '-'}")
    if logonui_at is not None:
        for i, (off, kind, arg) in enumerate(plan):
            if i not in done and el - logonui_at >= off:
                done.add(i)
                if kind == "key":
                    log(f"sendkey {arg}: {mon('sendkey ' + arg)}")
                else:
                    dump(arg)
    if shell_at is not None and el - shell_at > 120:
        log("shell observed +120s, stopping"); break
    time.sleep(5)
else:
    log(f"timeout {TIMEOUT}s reached")

dump("final")
txt = serial_text()
spawns = [l.strip() for l in txt.splitlines() if "ps-spawn" in l]
log(f"FINAL ps-spawn count={len(spawns)}")
for s in spawns: log("  " + s)
log(f"bugcheck_lines={sum(1 for l in txt.splitlines() if 'bugcheck' in l.lower() and 'NK-EXPORT' not in l)}")
if proc.poll() is None:
    mon("quit"); time.sleep(3)
    if proc.poll() is None: proc.terminate()
log(f"qemu final rc={proc.wait(timeout=30)}")
events.close()
