#!/usr/bin/env python3
"""Linux-side client + symbiosis proof.

One session to the resource-face stub. Calls route three ways:
stub-local (transplanted resources, no kernel wire), linux (stub callbacks
"linux:..." and this side answers real file/time/process truth, kernel
role never hit), headless-kernel (stub forwards to kernel_role.py stand-in
owning persistent registry/object/security/win32k truth). Unknown refused.
Kernel role killed mid-session: kernel calls fail closed exact, linux and
stub-local still work; role restarted on same state file: registry value
resumes, same client<->stub session throughout."""
import os, re, socket, struct, subprocess, sys, time
sys.path.insert(0, ".")
from transplant import inventory

PASS = FAIL = 0
def check(name, cond, detail=""):
    global PASS, FAIL
    if cond:
        PASS += 1; print(f"PASS {name} {detail}")
    else:
        FAIL += 1; print(f"FAIL {name} {detail}")

def frame(op, seq, payload):
    p = payload.encode()
    return b"RTR1" + struct.pack("<HII", op, seq, len(p)) + p

def recvn(s, n):
    buf = b""
    while len(buf) < n:
        chunk = s.recv(n - len(buf))
        if not chunk:
            raise EOFError("closed")
        buf += chunk
    return buf

linux_callbacks = 0
def linux_answer(payload):
    """Real Linux-side answers for stub callbacks. File reads confined to
    the work dir passed by build.sh (RT_RESOURCE_STUB_WORK)."""
    global linux_callbacks
    linux_callbacks += 1
    work = os.environ.get("RT_RESOURCE_STUB_WORK", "")
    if payload.startswith("linux:file-read "):
        path = payload[len("linux:file-read "):]
        if work and os.path.commonpath([os.path.abspath(work), os.path.abspath(path)]) != os.path.abspath(work):
            return 8, "error linux-file-outside-work"
        try:
            with open(path) as f:
                return 7, "file-read content=" + f.read().strip()
        except OSError as e:
            return 8, f"error linux-file {e.errno}"
    if payload == "linux:time-now":
        return 7, f"time-now unix={int(time.time())}"
    if payload == "linux:process-info":
        return 7, f"process-info pid={os.getpid()} uid={os.getuid()}"
    return 8, "error unknown-linux-call"

def call(s, seq, payload):
    s.sendall(frame(6, seq, payload))
    while True:
        hdr = recvn(s, 14)
        assert hdr[:4] == b"RTR1", hdr
        op, rseq, ln = struct.unpack_from("<HII", hdr, 4)
        body = recvn(s, ln).decode() if ln else ""
        if op == 6 and body.startswith("linux:"):
            rop, rbody = linux_answer(body)
            s.sendall(frame(rop, rseq, rbody))
            continue
        return op, rseq, body

def counters(s, seq):
    op, _, body = call(s, seq, "counters")
    assert op == 7, body
    return {k: int(v) for k, v in re.findall(r"(\S+)=(\d+)", body)}, body

def start_kernel(port, state):
    p = subprocess.Popen([sys.executable, "kernel_role.py", str(port), state],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    for _ in range(100):
        try:
            socket.create_connection(("127.0.0.1", port), timeout=1).close()
            return p
        except OSError:
            time.sleep(0.1)
    raise RuntimeError("kernel role never listened")

def main():
    donor_path, stub_path = sys.argv[1], sys.argv[2]
    port, kport = int(sys.argv[3]), int(sys.argv[4])
    work = os.environ["RT_RESOURCE_STUB_WORK"]
    donor = open(donor_path, "rb").read()
    stub = open(stub_path, "rb").read()
    _, dleaves = inventory(donor)
    _, sleaves = inventory(stub)
    types = sorted({str(x["type"]) for x in dleaves})
    print(f"donor_leaves={len(dleaves)} stub_leaves={len(sleaves)} types={','.join(types)}")
    check("inventory_equal", dleaves == sleaves, f"leaves={len(dleaves)}")
    check("rich_types", {"3", "4", "5", "6", "10", "14", "16", "24"} <= set(types),
          "icon/menu/dialog/string/rcdata/group-icon/version/manifest")
    ver = [x for x in sleaves if x["type"] == 16]
    check("version_leaf", len(ver) == 1 and ver[0]["size"] > 100,
          f"size={ver[0]['size'] if ver else 0}")
    check("version_strings_in_stub", "DonorShapeApp exact".encode("utf-16le") in stub
          and "1.2.3.4".encode("utf-16le") in stub)
    check("manifest_in_stub", b"RustyTree.DonorShapeApp" in stub)
    check("rcdata_in_stub", b"rt-resource-stub rcdata payload exact" in stub)
    check("stub_waits_code", b"stub-listening" in stub and b"donor-shape-app" not in stub)

    linux_file = os.path.join(work, "linux-side.txt")
    with open(linux_file, "w") as f:
        f.write("linux-file-truth-exact\n")
    state = os.path.join(work, "kernel-role-state.json")
    if os.path.exists(state):
        os.remove(state)
    kernel = start_kernel(kport, state)
    proc = subprocess.Popen(["wine", stub_path, str(port), str(kport)],
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    seq = 0
    def C(payload):
        nonlocal seq
        seq += 1
        return call(s, seq, payload)
    try:
        s = None
        for _ in range(100):
            try:
                s = socket.create_connection(("127.0.0.1", port), timeout=2); break
            except OSError:
                time.sleep(0.2)
        assert s, "stub never listened"

        op, _, body = C("ping")
        check("route_stub_ping", (op, body) == (7, "route=stub-local pong-stub"), body)
        op, _, body = C("add 19 23")
        check("route_stub_add", (op, body) == (7, "route=stub-local sum=42"), body)
        op, _, body = C("version-resource")
        check("route_stub_version", op == 7 and body.startswith("route=stub-local version-resource")
              and "icon-group=present" in body and "string-block=present" in body
              and "size=0" not in body, body)
        op, _, body = C("icon-resource")
        check("route_stub_icon", op == 7 and body.startswith("route=stub-local icon-resource size=")
              and not body.endswith("size=0"), body)
        seq += 1
        c0, cbody = counters(s, seq)
        check("stub_local_no_kernel_wire", c0["kernel_wire_frames"] == 0
              and c0["headless-kernel"] == 0 and c0["linux"] == 0, cbody)

        op, _, body = C(r"reg-set HKCU\Software\RustyTree\Symbiosis symbiosis-exact")
        check("route_kernel_reg_set", op == 7 and body ==
              r"route=headless-kernel reg-set HKCU\Software\RustyTree\Symbiosis=symbiosis-exact", body)
        op, _, body = C(r"reg-get HKCU\Software\RustyTree\Symbiosis")
        check("route_kernel_reg_get_via_stub", op == 7 and body ==
              r"route=headless-kernel reg-get HKCU\Software\RustyTree\Symbiosis=symbiosis-exact", body)
        op, _, body = C(r"reg-get HKCU\Software\RustyTree\Missing")
        check("route_kernel_reg_missing", (op, body) ==
              (8, "route=headless-kernel error reg-not-found 0xc0000034"), body)
        op, _, body = C(r"object-create \BaseNamedObjects\RtSymbiosis")
        check("route_kernel_object", op == 7 and "object-create" in body and "present" in body, body)
        op, _, body = C(r"security-grant RtSymbiosis KEY_ALL_ACCESS")
        check("route_kernel_security_grant", op == 7 and "security-grant" in body, body)
        op, _, body = C(r"security-check RtSymbiosis KEY_ALL_ACCESS")
        check("route_kernel_security_check", op == 7 and body.endswith("granted"), body)
        op, _, body = C(r"security-check RtSymbiosis KEY_WRITE")
        check("route_kernel_security_denied", (op, body) ==
              (8, "route=headless-kernel error security-denied 0xc0000022"), body)
        op, _, body = C("win32k-create-window DonorShapeApp")
        check("route_kernel_win32k", op == 7 and
              body == "route=headless-kernel win32k-create-window DonorShapeApp hwnd=0x30001", body)

        op, _, body = C("kernel-counters")
        m = re.search(r"data_requests=(\d+)", body)
        k_before = int(m.group(1)) if m else -1
        check("kernel_counters_before_linux", op == 7 and k_before == 8, body)

        op, _, body = C(f"file-read {linux_file}")
        check("route_linux_file", (op, body) ==
              (7, "route=linux file-read content=linux-file-truth-exact"), body)
        op, _, body = C("time-now")
        check("route_linux_time", op == 7 and re.fullmatch(r"route=linux time-now unix=\d+", body) is not None, body)
        op, _, body = C("process-info")
        check("route_linux_process", (op, body) ==
              (7, f"route=linux process-info pid={os.getpid()} uid={os.getuid()}"), body)
        check("linux_callbacks_count", linux_callbacks == 3, f"callbacks={linux_callbacks}")
        op, _, body = C("kernel-counters")
        m = re.search(r"data_requests=(\d+)", body)
        check("linux_did_not_hit_kernel", op == 7 and m and int(m.group(1)) == k_before, body)

        op, _, body = C("frobnicate")
        check("route_refused_unknown", (op, body) == (8, "route=refused error unknown-call"), body)
        seq += 1
        s.sendall(frame(99, seq, "ping"))
        hdr = recvn(s, 14); op, rseq, ln = struct.unpack_from("<HII", hdr, 4)
        body = recvn(s, ln).decode()
        check("route_refused_opcode", (op, body) == (8, "route=refused error unknown-opcode"), body)

        # Kernel role down: fail closed exact, other routes still work,
        # same session.
        kernel.kill(); kernel.wait(timeout=10)
        op, _, body = C(r"reg-get HKCU\Software\RustyTree\Symbiosis")
        check("kernel_down_fail_closed", (op, body) ==
              (8, "route=headless-kernel error kernel-down fail-closed"), body)
        op, _, body = C("version-resource")
        check("kernel_down_stub_still_works", op == 7 and body.startswith("route=stub-local"), body)
        op, _, body = C(f"file-read {linux_file}")
        check("kernel_down_linux_still_works", (op, body) ==
              (7, "route=linux file-read content=linux-file-truth-exact"), body)

        # Reconnect/resume: same state file, value survives role restart.
        kernel = start_kernel(kport, state)
        op, _, body = C(r"reg-get HKCU\Software\RustyTree\Symbiosis")
        check("kernel_reconnect_resume_state", op == 7 and body ==
              r"route=headless-kernel reg-get HKCU\Software\RustyTree\Symbiosis=symbiosis-exact", body)
        op, _, body = C("win32k-create-window SecondWindow")
        check("kernel_resume_hwnd_counter", op == 7 and body.endswith("hwnd=0x30002"), body)

        seq += 1
        cf, cbody = counters(s, seq)
        check("counters_per_route", cf["linux"] == 4 and cf["headless-kernel"] == 12
              and cf["refused"] == 3 and cf["kernel_wire_frames"] >= 13, cbody)
        print(f"counters_final {cbody} linux_callbacks={linux_callbacks}")

        op, _, body = C("quit")
        check("route_stub_quit", (op, body) == (7, "route=stub-local bye-stub"), body)
        s.close()
        out, _ = proc.communicate(timeout=30)
        check("stub_exit_clean", proc.returncode == 0 and "stub-done" in out,
              f"rc={proc.returncode} {out.strip().splitlines()[-1] if out.strip() else ''}")
    finally:
        if proc.poll() is None:
            proc.kill()
        if kernel.poll() is None:
            kernel.kill()
    print(f"PASS={PASS} FAIL={FAIL}")
    return 1 if FAIL else 0

if __name__ == "__main__":
    sys.exit(main())
