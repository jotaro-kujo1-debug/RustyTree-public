#!/usr/bin/env python3
"""RustyTree host launch page — stdlib only, loopback only, port 18766.

Plain words: one page, big buttons. Start does seat first, ring check,
then opens the pod GUI. Seat restart is refused while the pod runs.
Every button runs launch.sh beside this file; no second logic path.
"""
import json
import os
import subprocess
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
LAUNCH_SH = HERE / "launch.sh"
PORT = int(os.environ.get("RT_HOST_LAUNCH_PORT", "18766"))

PAGE = """<!doctype html><html><head><meta charset="utf-8">
<title>RustyTree Host Launch</title><style>
body{background:#000;color:#e8e8d8;font-family:sans-serif;font-size:22px;margin:24px}
h1{color:#b7c26a;font-size:34px;margin:0 0 6px}
.sub{color:#9aa27a;font-size:18px;margin-bottom:18px}
.panel{border:2px solid #6b7a3a;border-radius:10px;padding:16px;margin:14px 0;background:#0a0d05}
button{background:#5a6b2f;color:#fff;border:2px solid #b7c26a;border-radius:10px;
 font-size:26px;padding:18px 28px;margin:6px;cursor:pointer;min-width:220px}
button:hover{background:#71863c} button.danger{background:#6b2f2f;border-color:#c26a6a}
a{color:#cfdc8f;font-size:24px} .big{font-size:26px}
pre{background:#050505;border:1px solid #444;padding:12px;white-space:pre-wrap;
 font-size:17px;max-height:320px;overflow:auto}
</style></head><body>
<h1>RustyTree Host Launch</h1>
<div class="sub">Seat first, then pod. The seat is the NK brain answering
over the ring; the pod GUI boots Windows. Seat restart is refused while
the pod runs, because that would fault the guest ring device.</div>
<div class="panel">
<button onclick="act('start')">Start everything</button>
<button onclick="act('status')">Check status</button>
<button class="danger" onclick="act('seat-restart')">Restart seat</button>
</div>
<div class="panel big">
Pod GUI: <a href="http://127.0.0.1:18765/" target="_blank">open (18765)</a><br>
Windows screen: <a href="http://127.0.0.1:8007/" target="_blank">open (8007)</a><br>
RDP: 127.0.0.1:8005 (loopback only)
</div>
<div class="panel"><div class="big">Result</div><pre id="out">-</pre></div>
<script>
async function act(name){
 const r=await fetch('/api/'+name,{method:'POST'});
 const j=await r.json();
 document.getElementById('out').textContent=j.output;
}
act('status');
</script></body></html>"""


def run(action):
    p = subprocess.run(["bash", str(LAUNCH_SH), action],
                       capture_output=True, text=True, timeout=30)
    return {"ok": p.returncode == 0,
            "output": (p.stdout + p.stderr).strip() or "(no output)"}


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/":
            self.send_response(404); self.end_headers(); return
        body = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        action = self.path.removeprefix("/api/")
        if action not in ("start", "status", "seat-restart"):
            self.send_response(404); self.end_headers(); return
        body = json.dumps(run(action)).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    print(f"RustyTree Host Launch: http://127.0.0.1:{PORT}/")
    HTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
