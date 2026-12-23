#!/usr/bin/env python3
"""RustyTree unified GUI — stdlib only, loopback only, port 18767.

Plain words: one page for everything. Seat, pod, apps, GPU, files,
status. Black page, Luna Olive, big buttons. Every button shells an
existing launcher or probe; this page adds no second logic path and
never binds anything but 127.0.0.1.
"""
import json
import os
import socket
import subprocess
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
HOST_LAUNCH = REPO / "guest-package" / "host-launch" / "launch.sh"
GPU_PROBE = REPO / "lx-services" / "gpu-probe" / "gpu-probe.sh"
PROFILE = Path(os.environ.get(
    "RT_PROFILE_DIR",
    str(Path.home() / ".local/share/rustytree/root/users/mikal")))
PORT = int(os.environ.get("RT_UNIFIED_GUI_PORT", "18767"))

APPS = [
    ("Notepad", r"C:\Windows\System32\notepad.exe"),
    ("File Explorer", r"C:\Windows\explorer.exe"),
    ("Paint", r"C:\Windows\System32\mspaint.exe"),
    ("WordPad", r"C:\Program Files\Windows NT\Accessories\wordpad.exe"),
    ("Calculator", r"C:\Windows\System32\calc.exe"),
    ("Control Panel", r"C:\Windows\System32\control.exe"),
]

PAGE = """<!doctype html><html><head><meta charset="utf-8">
<title>RustyTree</title><style>
body{background:#000;color:#e8e8d8;font-family:sans-serif;font-size:22px;margin:24px}
h1{color:#b7c26a;font-size:38px;margin:0 0 6px}
.sub{color:#9aa27a;font-size:18px;margin-bottom:18px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(340px,1fr));gap:14px}
.panel{border:2px solid #6b7a3a;border-radius:10px;padding:16px;background:#0a0d05}
.panel h2{color:#cfdc8f;font-size:26px;margin:0 0 4px}
.panel p{color:#b9bfa0;font-size:17px;margin:4px 0 10px}
button{background:#5a6b2f;color:#fff;border:2px solid #b7c26a;border-radius:10px;
 font-size:23px;padding:15px 22px;margin:5px;cursor:pointer;min-width:190px}
button:hover{background:#71863c} button.danger{background:#6b2f2f;border-color:#c26a6a}
a{color:#cfdc8f;font-size:22px}
pre{background:#050505;border:1px solid #444;padding:12px;white-space:pre-wrap;
 font-size:16px;max-height:360px;overflow:auto}
</style></head><body>
<h1>RustyTree</h1>
<div class="sub">Windows programs on Linux, one root. Linux is the host;
the seat answers NT questions; the pod holds the kernel. Everything on
this page is loopback only.</div>
<div class="grid">
<div class="panel"><h2>Seat</h2>
<p>The NK brain answering over the ring. Start it before the pod.
Restart is refused while the pod runs.</p>
<button onclick="act('seat-status')">Seat status</button>
<button class="danger" onclick="act('seat-restart')">Restart seat</button></div>
<div class="panel"><h2>Pod</h2>
<p>Our own guarded pod. Nothing installs over your disk without you
typing FRESH, and a backup runs first.</p>
<button onclick="act('start-all')">Start everything</button><br>
<a href="http://127.0.0.1:18765/" target="_blank">Pod controls (18765)</a><br>
<a href="http://127.0.0.1:8007/" target="_blank">Windows screen (8007)</a><br>
RDP: 127.0.0.1:8005</div>
<div class="panel"><h2>Apps</h2>
<p>Windows apps as their own windows. Launch buttons live in the pod
controls once Windows answers.</p>
<button onclick="act('apps')">List apps</button></div>
<div class="panel"><h2>GPU</h2>
<p>Which graphics card the seat reports. Read-only probe, writes
nothing.</p>
<button onclick="act('gpu')">Check GPU</button></div>
<div class="panel"><h2>Files</h2>
<p>One profile folder, one copy. Documents, Desktop and the rest are
junctions into this same place.</p>
<button onclick="act('files')">List profile</button></div>
<div class="panel"><h2>Status</h2>
<p>Seat, ring, pod and ports in plain words.</p>
<button onclick="act('status')">Check everything</button></div>
</div>
<div class="panel" style="margin-top:14px"><h2>Result</h2>
<pre id="out">-</pre></div>
<script>
async function act(name){
 const r=await fetch('/api/'+name,{method:'POST'});
 const j=await r.json();
 document.getElementById('out').textContent=j.output;
}
act('status');
</script></body></html>"""


def shell(argv, timeout=30):
    try:
        p = subprocess.run(argv, capture_output=True, text=True,
                           timeout=timeout)
        return p.returncode == 0, (p.stdout + p.stderr).strip() or "(no output)"
    except Exception as e:  # plain failure, never a stack page
        return False, f"could not run {argv[0]}: {e}"


def port_open(port):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=0.3):
            return True
    except OSError:
        return False


def act_status():
    ok, out = shell(["bash", str(HOST_LAUNCH), "status"])
    lines = [out, ""]
    for name, port in [("unified GUI", PORT), ("host launch", 18766),
                       ("pod controls", 18765), ("Windows screen", 8007),
                       ("RDP", 8005)]:
        lines.append(f"{name} 127.0.0.1:{port}: "
                     + ("answering" if port_open(port) else "not answering"))
    lines.append(f"profile folder: {PROFILE} — "
                 + ("present" if PROFILE.is_dir() else "not created yet"))
    return ok, "\n".join(lines)


def act_apps():
    lines = ["Apps ready to launch from the pod controls "
             "(Windows must be answering first):", ""]
    lines += [f"  {name}  —  {exe}" for name, exe in APPS]
    bridge = REPO / "bridge" / "target" / "release"
    built = bridge.is_dir() and any(bridge.iterdir())
    lines += ["", "bridge built: " + ("yes" if built else
              "not yet (cargo build --release --manifest-path bridge/Cargo.toml)")]
    return True, "\n".join(lines)


def act_files():
    if not PROFILE.is_dir():
        return True, (f"profile folder not created yet: {PROFILE}\n"
                      "It appears when the pod/seat first runs. "
                      "Nothing is missing; nothing was deleted.")
    lines = [f"One copy, here: {PROFILE}", ""]
    for entry in sorted(PROFILE.iterdir(), key=lambda p: p.name.lower()):
        kind = "folder" if entry.is_dir() else f"{entry.stat().st_size} bytes"
        lines.append(f"  {entry.name}  ({kind})")
    return True, "\n".join(lines)


ACTIONS = {
    "status": act_status,
    "seat-status": lambda: shell(["bash", str(HOST_LAUNCH), "status"]),
    "seat-restart": lambda: shell(["bash", str(HOST_LAUNCH), "seat-restart"]),
    "start-all": lambda: shell(["bash", str(HOST_LAUNCH), "start"], timeout=60),
    "apps": act_apps,
    "gpu": lambda: shell(["bash", str(GPU_PROBE)]),
    "files": act_files,
}


class Handler(BaseHTTPRequestHandler):
    def _send(self, code, body, ctype):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path != "/":
            self._send(404, b"not found", "text/plain")
            return
        self._send(200, PAGE.encode(), "text/html; charset=utf-8")

    def do_POST(self):
        action = self.path.removeprefix("/api/")
        if action not in ACTIONS:
            self._send(404, b'{"ok":false,"output":"unknown button"}',
                       "application/json")
            return
        ok, output = ACTIONS[action]()
        self._send(200, json.dumps({"ok": ok, "output": output}).encode(),
                   "application/json")

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    print(f"RustyTree unified GUI: http://127.0.0.1:{PORT}/ (loopback only)")
    HTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
