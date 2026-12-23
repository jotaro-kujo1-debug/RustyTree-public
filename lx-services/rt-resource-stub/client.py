#!/usr/bin/env python3
"""Linux-side client: inventory compare donor vs stub, version-string check,
then CALL frames to the waiting stub over loopback TCP."""
import socket, struct, subprocess, sys, time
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

def call(s, seq, payload):
    s.sendall(frame(6, seq, payload))
    hdr = recvn(s, 14)
    assert hdr[:4] == b"RTR1", hdr
    op, rseq, ln = struct.unpack_from("<HII", hdr, 4)
    body = recvn(s, ln).decode() if ln else ""
    return op, rseq, body

def main():
    donor_path, stub_path, port = sys.argv[1], sys.argv[2], int(sys.argv[3])
    donor = open(donor_path, "rb").read()
    stub = open(stub_path, "rb").read()
    _, dleaves = inventory(donor)
    _, sleaves = inventory(stub)
    types = sorted({str(x["type"]) for x in dleaves})
    print(f"donor_leaves={len(dleaves)} stub_leaves={len(sleaves)} types={','.join(types)}")
    for x in dleaves:
        print(f"leaf type={x['type']} id={x['id']} lang={x['lang']} size={x['size']} sha256={x['sha256'][:16]}")
    check("inventory_equal", dleaves == sleaves, f"leaves={len(dleaves)}")
    check("rich_types", {"3", "4", "5", "6", "10", "14", "16", "24"} <= set(types),
          "icon/menu/dialog/string/rcdata/group-icon/version/manifest")
    ver = [x for x in sleaves if x["type"] == 16]
    check("version_leaf", len(ver) == 1 and ver[0]["size"] > 100, f"size={ver[0]['size'] if ver else 0}")
    check("version_strings_in_stub", "DonorShapeApp exact".encode("utf-16le") in stub
          and "1.2.3.4".encode("utf-16le") in stub)
    check("manifest_in_stub", b"RustyTree.DonorShapeApp" in stub)
    check("rcdata_in_stub", b"rt-resource-stub rcdata payload exact" in stub)
    check("stub_waits_code", b"stub-listening" in stub and b"donor-shape-app" not in stub)

    proc = subprocess.Popen(["wine", stub_path, str(port)],
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        s = None
        for _ in range(100):
            try:
                s = socket.create_connection(("127.0.0.1", port), timeout=2); break
            except OSError:
                time.sleep(0.2)
        assert s, "stub never listened"
        op, seq, body = call(s, 1, "ping")
        check("call_ping", (op, seq, body) == (7, 1, "pong-stub"), body)
        op, seq, body = call(s, 2, "add 19 23")
        check("call_add", (op, seq, body) == (7, 2, "sum=42"), body)
        op, seq, body = call(s, 3, "version-resource")
        check("call_version_resource", op == 7 and "icon-group=present" in body
              and "string-block=present" in body and "size=0" not in body, body)
        op, seq, body = call(s, 4, "frobnicate")
        check("call_unknown_refused", (op, body) == (8, "error unknown-call"), body)
        s.sendall(frame(99, 5, "ping"))
        hdr = recvn(s, 14); op, rseq, ln = struct.unpack_from("<HII", hdr, 4)
        body = recvn(s, ln).decode()
        check("unknown_opcode_refused", (op, body) == (8, "error unknown-opcode"), body)
        op, seq, body = call(s, 6, "quit")
        check("call_quit", (op, body) == (7, "bye-stub"), body)
        s.close()
        out, _ = proc.communicate(timeout=30)
        check("stub_exit_clean", proc.returncode == 0 and "stub-done" in out,
              f"rc={proc.returncode}")
    finally:
        if proc.poll() is None:
            proc.kill()
    print(f"PASS={PASS} FAIL={FAIL}")
    return 1 if FAIL else 0

if __name__ == "__main__":
    sys.exit(main())
