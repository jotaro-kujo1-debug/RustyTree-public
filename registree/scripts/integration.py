#!/usr/bin/env python3
"""Registree membrane integration proof.

Starts the Go broker and the Rust NT-answerer, holds a window-create
request until the answerer replies, runs the Node control client, then
restarts the broker and verifies the journal replays the same truth.
Membrane only: no guest, no HWND, no pixels. established=false.
"""
import json
import socket
import subprocess
import sys
import tempfile
import time
import os

BROKER = sys.argv[1]
WORKER = sys.argv[2]
CLIENT = sys.argv[3]
ADDR = ("127.0.0.1", 47611)


def connect():
    s = socket.create_connection(ADDR, timeout=10)
    return s, s.makefile("r", encoding="utf-8")


def send(s, frame):
    s.sendall((json.dumps(frame) + "\n").encode())


def recv(f):
    line = f.readline()
    assert line, "broker closed connection"
    return json.loads(line)


def wait_listen(proc):
    for _ in range(100):
        if proc.poll() is not None:
            raise SystemExit(f"broker exited early rc={proc.returncode}")
        try:
            socket.create_connection(ADDR, timeout=0.2).close()
            return
        except OSError:
            time.sleep(0.1)
    raise SystemExit("broker never listened")


def main():
    tmp = tempfile.mkdtemp(prefix="registree-")
    journal = os.path.join(tmp, "journal.jsonl")
    broker = subprocess.Popen(
        [BROKER, "-addr", f"{ADDR[0]}:{ADDR[1]}", "-journal", journal, "-session", "mikal"]
    )
    worker = None
    try:
        wait_listen(broker)
        worker = subprocess.Popen([WORKER, f"{ADDR[0]}:{ADDR[1]}", "rust-worker"])
        time.sleep(0.5)

        host, hf = connect()
        send(host, {"type": "hello", "id": "h1", "role": "host", "seat": "fedora"})
        welcome = recv(hf)
        assert welcome["type"] == "welcome" and welcome["ok"], welcome

        send(host, {"type": "window_create_request", "id": "r1", "window": "w1",
                    "class": "Notepad", "title": "Untitled", "app": "notepad.exe"})
        ans = recv(hf)
        assert ans["ok"] and ans["window"] == "w1", ans
        assert ans["fields"]["answerer"] == "rust-worker", ans
        print("window_create held and answered:", json.dumps(ans))

        out = subprocess.run(
            ["node", CLIENT, f"{ADDR[0]}:{ADDR[1]}", "phone", "notepad.exe"],
            capture_output=True, text=True, timeout=30,
        )
        print(out.stdout)
        assert out.returncode == 0, out.stderr
        assert "launch_token" in out.stdout, out.stdout
        host.close()
    finally:
        if worker:
            worker.terminate()
        broker.terminate()
        broker.wait(timeout=10)

    # Restart: journal replay must rebuild the same truth.
    broker = subprocess.Popen(
        [BROKER, "-addr", f"{ADDR[0]}:{ADDR[1]}", "-journal", journal, "-session", "mikal"]
    )
    try:
        wait_listen(broker)
        s, f = connect()
        send(s, {"type": "hello", "id": "x1", "role": "phone", "seat": "phone"})
        recv(f)
        send(s, {"type": "state_query", "id": "x2"})
        state = recv(f)["state"]
        print("replayed state:", json.dumps(state))
        assert state["windows"]["w1"]["class"] == "Notepad", state
        assert "fedora" in state["seats"] and "phone" in state["seats"], state
        assert state["seq"] >= 5 and state["head"], state
        s.close()
    finally:
        broker.terminate()
        broker.wait(timeout=10)

    size = os.path.getsize(journal)
    print(f"journal bytes={size} path={journal}")
    print("REGISTREE MEMBRANE INTEGRATION PASS")


if __name__ == "__main__":
    main()
