#!/usr/bin/env python3
"""Headless-kernel-role stand-in (membrane, own code).

Labelled stand-in only: this is NOT NK and NOT Windows. It plays the role
Mikal named 2026-12-23: the headless kernel does some of the work too,
symbiosis — Windows still hosts the program kind of, Linux answers some,
and registry/object/security/win32k truth lives kernel-side.

State (registry values, objects, security grants, win32k windows, data
request counter) persists to a JSON state file in the work dir, so killing
and restarting this process resumes the same truth (reconnect/resume).
Wire shape reused from rt-remote: RTR1 | opcode u16 | seq u32 | len u32.
CALL=6 CALL_RESULT=7 ERROR=8. Loopback only.
"""
import json, os, socket, struct, sys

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

class KernelRole:
    def __init__(self, state_path):
        self.state_path = state_path
        if os.path.exists(state_path):
            with open(state_path) as f:
                self.st = json.load(f)
        else:
            self.st = {"registry": {}, "objects": {}, "security": {},
                       "windows": {}, "next_hwnd": 0x30001, "data_requests": 0}
            self.save()

    def save(self):
        tmp = self.state_path + ".tmp"
        with open(tmp, "w") as f:
            json.dump(self.st, f, sort_keys=True)
        os.replace(tmp, self.state_path)

    def handle(self, payload):
        """Return (opcode, body). Data calls count; kernel-counters is a
        meta query and is deliberately not counted, so callers can prove a
        Linux/stub-local answer never hit the kernel role."""
        parts = payload.split(" ", 2)
        cmd = parts[0]
        if cmd == "kernel-counters":
            return 7, (f"kernel-counters data_requests={self.st['data_requests']} "
                       f"registry_keys={len(self.st['registry'])} "
                       f"objects={len(self.st['objects'])} "
                       f"windows={len(self.st['windows'])}")
        known = {"reg-set", "reg-get", "object-create", "object-query",
                 "security-grant", "security-check", "win32k-create-window"}
        if cmd not in known:
            return 8, "error unknown-kernel-call"
        self.st["data_requests"] += 1
        if cmd == "reg-set" and len(parts) == 3:
            self.st["registry"][parts[1]] = parts[2]
            self.save()
            return 7, f"reg-set {parts[1]}={parts[2]}"
        if cmd == "reg-get" and len(parts) == 2:
            if parts[1] in self.st["registry"]:
                return 7, f"reg-get {parts[1]}={self.st['registry'][parts[1]]}"
            self.save()
            return 8, "error reg-not-found 0xc0000034"
        if cmd == "object-create" and len(parts) == 2:
            self.st["objects"][parts[1]] = "present"
            self.save()
            return 7, f"object-create {parts[1]} present"
        if cmd == "object-query" and len(parts) == 2:
            self.save()
            if parts[1] in self.st["objects"]:
                return 7, f"object-query {parts[1]} present"
            return 8, "error object-not-found 0xc0000034"
        if cmd == "security-grant" and len(parts) == 3:
            self.st["security"][parts[1]] = parts[2]
            self.save()
            return 7, f"security-grant {parts[1]}={parts[2]}"
        if cmd == "security-check" and len(parts) == 3:
            self.save()
            if self.st["security"].get(parts[1]) == parts[2]:
                return 7, f"security-check {parts[1]} {parts[2]} granted"
            return 8, "error security-denied 0xc0000022"
        if cmd == "win32k-create-window" and len(parts) == 2:
            hwnd = self.st["next_hwnd"]
            self.st["next_hwnd"] += 1
            self.st["windows"][parts[1]] = hwnd
            self.save()
            return 7, f"win32k-create-window {parts[1]} hwnd=0x{hwnd:x}"
        self.save()
        return 8, "error bad-kernel-call"

def main():
    port, state_path = int(sys.argv[1]), sys.argv[2]
    role = KernelRole(state_path)
    ls = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    ls.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    ls.bind(("127.0.0.1", port))
    ls.listen(4)
    print(f"kernel-role-listening port={port} stand-in-not-nk-not-windows", flush=True)
    while True:
        conn, _ = ls.accept()
        try:
            while True:
                hdr = recvn(conn, 14)
                if hdr[:4] != b"RTR1":
                    conn.sendall(frame(8, 0, "error bad-magic"))
                    break
                op, seq, ln = struct.unpack_from("<HII", hdr, 4)
                if ln > 65536:
                    conn.sendall(frame(8, seq, "error oversize"))
                    break
                body = recvn(conn, ln).decode() if ln else ""
                if op != 6:
                    conn.sendall(frame(8, seq, "error unknown-opcode"))
                    continue
                rop, rbody = role.handle(body)
                conn.sendall(frame(rop, seq, rbody))
        except (EOFError, ConnectionError, OSError):
            pass
        finally:
            conn.close()

if __name__ == "__main__":
    main()
