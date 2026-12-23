#!/usr/bin/env python3
"""Seat-side routing prototype: candidate services go to the guest
NT adapter when present; absent/timeout/unknown fails closed.

Mirrors rt-google-glue dispatch shape (service arg -> OK source=...
/ ERR ...). The real seat is rt-google-glue/src/main.rs dispatch();
this prototype proves the routing contract in container (membrane)
before the wire is added there. Loopback only.
"""
import socket, sys

CANDIDATES = {"reg-create", "reg-set", "reg-query",
              "event-create", "event-signal", "event-wait"}

class Adapter:
    def __init__(self, host="127.0.0.1", port=9527, timeout=0.2):
        self.host, self.port, self.timeout = host, port, timeout
        self.sock = None
    def ask(self, line):
        try:
            if self.sock is None:
                self.sock = socket.create_connection(
                    (self.host, self.port), timeout=self.timeout)
                self.sock.settimeout(2.0)
                self.buf = b""
            self.sock.sendall((line + "\n").encode())
            while b"\n" not in self.buf:
                chunk = self.sock.recv(4096)
                if not chunk:
                    raise ConnectionError("adapter closed")
                self.buf += chunk
            reply, self.buf = self.buf.split(b"\n", 1)
            return reply.decode()
        except OSError as e:
            self.sock = None
            return f"ERR adapter-unavailable {e.__class__.__name__}"

def dispatch(adapter, service, arg=""):
    if service in CANDIDATES:
        if adapter is None:
            return "ERR fail-closed adapter-absent"
        return adapter.ask(f"{service} {arg}".strip())
    return f"ERR unknown-service {service}"

if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 9527
    a = Adapter(port=port)
    fails = 0
    def check(name, got, want_sub):
        global fails
        ok = want_sub in got
        print(f"{'PASS' if ok else 'FAIL'} {name}: {got}")
        if not ok: fails += 1

    r = dispatch(a, "reg-create", r"Software\RustyTree\Test")
    check("reg-create", r, "OK source=guest:nt-adapter result=handle=")
    h = r.rsplit("handle=", 1)[1].strip()
    check("reg-set", dispatch(a, "reg-set", f"{h} Greeting=OliverTree"),
          "result=status=0")
    check("reg-query", dispatch(a, "reg-query", f"{h} Greeting"),
          "result=value=OliverTree")
    r = dispatch(a, "event-create")
    check("event-create", r, "result=handle=")
    e = r.rsplit("handle=", 1)[1].strip()
    check("event-wait-timeout", dispatch(a, "event-wait", f"{e} 50"),
          "result=wait=258")
    check("event-signal", dispatch(a, "event-signal", e), "result=status=0")
    check("event-wait-signaled", dispatch(a, "event-wait", f"{e} 50"),
          "result=wait=0")
    check("unknown-service", dispatch(a, "NtApphelpCacheControl"),
          "ERR unknown-service")
    check("absent-fail-closed", dispatch(None, "reg-create", r"Software\X"),
          "ERR fail-closed")
    dead = Adapter(port=port + 1, timeout=0.2)
    check("dead-adapter-fail-closed", dispatch(dead, "event-create"),
          "ERR adapter-unavailable")
    print(f"SEAT-ROUTE: {'PASS' if fails == 0 else 'FAIL'} ({10 - fails}/10)")
    sys.exit(1 if fails else 0)
