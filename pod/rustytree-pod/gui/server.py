#!/usr/bin/env python3
"""RustyTree Pod GUI — stdlib only, loopback only, fixed port 18765.

Plain words: buttons in Brave instead of terminal commands. Every button
runs pod.sh, the same script the terminal uses. The guard rules do not
change: a fresh install over an existing disk is refused unless FRESH is
typed, and a backup runs first automatically.
"""
import datetime
import json
import os
import shlex
import subprocess
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
POD_SH = HERE.parent / "pod.sh"
# Bridge CLI (bridge/ workspace): apps list + per-app launch.
# Env override, else the release build in the repo. Absent binary =
# apps panel says so plainly; pod buttons keep working.
BRIDGE_BIN = Path(os.environ.get(
    "RT_BRIDGE_BIN",
    str(HERE.parents[2] / "bridge/target/release/rt-bridge")))
PORT = int(os.environ.get("RT_POD_GUI_PORT", "18765"))
def _default_storage() -> Path:
    # Env wins; else existing ~/POD/data.img (user's copied WinBoat
    # image) used in place; else default dir. Mirrors pod.sh.
    env = os.environ.get("RT_POD_STORAGE")
    if env:
        return Path(env)
    pod = Path.home() / "POD"
    if (pod / "data.img").is_file():
        return pod
    return Path.home() / ".local/share/rustytree-pod/storage"


STORAGE = _default_storage()

# --- VMware + WinApps (shipped shape, PC-proven Dec 21) ---
# VMware hosts Windows, WinApps paints each app as its own KDE window.
# vmrun is called list-form only, never through a shell. The WinApps
# password is never read into a variable, logged, or shown: the
# RDP_PASS line is skipped entirely on read and passed through
# untouched on scale write.
WINAPPS_CONF = Path.home() / ".config/winapps/winapps.conf"
WINAPPS_DESKTOP_DIR = Path.home() / ".local/share/applications"
VALID_SCALES = (100, 125, 150, 175, 200, 225, 250, 300)


def vmware_vmx():
    """Env RT_VMWARE_VMX wins; else first ~/vmware/*/*.vmx."""
    env = os.environ.get("RT_VMWARE_VMX")
    if env:
        return Path(env)
    found = sorted(Path.home().glob("vmware/*/*.vmx"))
    return found[0] if found else None


def run_vmrun(args, timeout=30):
    try:
        r = subprocess.run(["vmrun", "-T", "ws"] + args,
                           capture_output=True, text=True,
                           timeout=timeout, stdin=subprocess.DEVNULL)
        out = (r.stdout + r.stderr).strip()
        return {"ok": r.returncode == 0, "output": out or "(no output)"}
    except FileNotFoundError:
        return {"ok": False, "output": "vmrun not found. Is VMware Workstation installed?"}
    except subprocess.TimeoutExpired:
        return {"ok": False, "output": "REFUSED: vmrun timed out."}


def vm_running_list():
    r = run_vmrun(["list"], timeout=20)
    if not r["ok"]:
        return None, r["output"]
    lines = [ln.strip() for ln in r["output"].splitlines() if ln.strip()]
    # First line is "Total running VMs: N"; the rest are VMX paths.
    return [ln for ln in lines if ln.endswith(".vmx")], None


def vmware_status():
    vmx = vmware_vmx()
    running, err = vm_running_list()
    st = {"vmx": str(vmx) if vmx else None,
          "running_vms": running or [],
          "running": bool(vmx and running and str(vmx) in running),
          "guest_ip": None, "error": err}
    if st["running"]:
        r = run_vmrun(["getGuestIPAddress", str(vmx)], timeout=20)
        if r["ok"]:
            for ln in r["output"].splitlines():
                ln = ln.strip()
                if ln and ln[0].isdigit() and "." in ln:
                    st["guest_ip"] = ln
                    break
    return st


def vmware_action(action):
    vmx = vmware_vmx()
    if vmx is None:
        return {"ok": False, "output":
                "No VMware VM found. Set RT_VMWARE_VMX or put the VM "
                "under ~/vmware/<name>/<name>.vmx."}
    if action == "vm-start":
        return run_vmrun(["start", str(vmx), "nogui"], timeout=180)
    if action == "vm-stop":
        # soft = guest shutdown via Tools, never a hard power cut.
        return run_vmrun(["stop", str(vmx), "soft"], timeout=300)
    if action == "vm-snapshot":
        name = "rustytree-" + datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        r = run_vmrun(["snapshot", str(vmx), name], timeout=600)
        if r["ok"]:
            r["output"] = f"Snapshot taken: {name}\n" + r["output"]
        return r
    if action == "vm-ip":
        return run_vmrun(["getGuestIPAddress", str(vmx)], timeout=60)
    return {"ok": False, "output": "REFUSED: unknown VMware button."}


# --- avgpu seat GPU identity (service 30, proven shape Dec 22) ---
# Guest view: Linux host owns the GTX 1060, avgpu shape driver.
# Identity only today; DX split across seat later. This panel never
# touches any password and never binds anything: the GUI stays
# loopback, and the proof button only reports status + instructions.
SEAT_DIR = HERE.parents[2] / "lx-services/vmci-seat"


def avgpu_status():
    seat_bin = SEAT_DIR / "target/debug/seat-listen-tcp"
    seat_src = SEAT_DIR / "src/bin/seat-listen-tcp.rs"
    answerer = HERE.parents[2] / "guest/vmci-answerer/vmci-answerer.exe"
    return {
        "ok": True,
        "adapter": "NVIDIA GeForce GTX 1060",
        "vendor": "0x10de", "device": "0x1c02", "vram_mb": 3072,
        "wddm": "3.1", "driver": "avgpu_umd.dll",
        "service": 30,
        "seat_binary_built": seat_bin.is_file(),
        "seat_source_present": seat_src.is_file(),
        "answerer_exe_built": answerer.is_file(),
    }


def avgpu_proof():
    st = avgpu_status()
    lines = [
        "avgpu seat proof (identity only, DX split later):",
        f"adapter: {st['adapter']} vendor={st['vendor']} "
        f"device={st['device']} vram={st['vram_mb']}MB "
        f"wddm={st['wddm']} driver={st['driver']}",
        f"seat-listen-tcp source present: {st['seat_source_present']}",
        f"seat-listen-tcp binary built: {st['seat_binary_built']}",
        f"guest answerer exe built: {st['answerer_exe_built']}",
        "",
        "Fedora terminal:",
        "cd ~/RustyTree && git pull && bash guest/vmci-answerer/build.sh "
        "&& cd lx-services/vmci-seat && "
        "~/.cargo/bin/cargo run --bin seat-listen-tcp",
        "",
        "Guest PowerShell (allow in simplewall if prompted):",
        r"\\tsclient\home\RustyTree\guest\vmci-answerer\vmci-answerer.exe "
        "--connect-tcp 192.168.75.1:27351",
        "",
        "Expect host line: gpu adapter: NVIDIA GeForce GTX 1060 ... "
        "then SEAT PROVEN (TCP NAT).",
    ]
    return {"ok": True, "output": "\n".join(lines)}



# --- seat last proof (heart proof Dec 22 01:15 PST, spawn 02:01) ---
# Real guest answered over NAT TCP: ping, registry, windows, spawn.
# This panel reports that recorded proof + built status; it does not
# bind, connect, or claim a live guest. Loopback GUI only.
def seat_status():
    return {
        "ok": True,
        "proven": True,
        "transport": "TCP NAT 192.168.75.1:27351 (VMCI host routing unavailable)",
        "when": "2026-12-22 01:15 PST, spawn 02:01 PST",
        "ping": "echo: rustytree",
        "registry": "CurrentBuild: 26300",
        "windows": ["RetroBar Taskbar", "Administrator: Windows PowerShell",
                    "simplewall 3.8.7", "Program Manager"],
        "spawn": "spawned pid: 5916, *RustyTreeLX - Notepad in window list",
        "seat_binary_built": (SEAT_DIR / "target/debug/seat-listen-tcp").is_file(),
        "answerer_exe_built": (HERE.parents[2] / "guest/vmci-answerer/vmci-answerer.exe").is_file(),
    }

def winapps_scale_read():
    if not WINAPPS_CONF.is_file():
        return None
    for line in WINAPPS_CONF.read_text(errors="replace").splitlines():
        if line.strip().startswith("RDP_PASS"):
            continue  # password: never read, never shown
        if line.strip().startswith("RDP_SCALE"):
            val = line.split("=", 1)[1].strip().strip('"').strip("'")
            return int(val) if val.isdigit() else None
    return None


def winapps_scale_write(scale):
    if scale not in VALID_SCALES:
        return {"ok": False, "output":
                f"REFUSED: scale must be one of {list(VALID_SCALES)}."}
    if not WINAPPS_CONF.is_file():
        return {"ok": False, "output":
                "No WinApps config yet (~/.config/winapps/winapps.conf)."}
    out, done = [], False
    for line in WINAPPS_CONF.read_text(errors="replace").splitlines():
        if line.strip().startswith("RDP_PASS"):
            out.append(line)  # untouched, value never parsed or shown
        elif line.strip().startswith("RDP_SCALE"):
            out.append(f'RDP_SCALE="{scale}"')
            done = True
        else:
            out.append(line)
    if not done:
        out.append(f'RDP_SCALE="{scale}"')
    tmp = WINAPPS_CONF.with_suffix(".conf.tmp")
    tmp.write_text("\n".join(out) + "\n")
    tmp.chmod(0o600)
    tmp.replace(WINAPPS_CONF)
    WINAPPS_CONF.chmod(0o600)
    return {"ok": True, "output":
            f"WinApps scale set to {scale}%. Applies next app launch."}


def winapps_apps():
    apps = []
    if WINAPPS_DESKTOP_DIR.is_dir():
        for f in sorted(WINAPPS_DESKTOP_DIR.glob("winapps-*.desktop")):
            name, exec_cmd = None, None
            for line in f.read_text(errors="replace").splitlines():
                if name is None and line.startswith("Name="):
                    name = line[5:].strip()
                elif exec_cmd is None and line.startswith("Exec="):
                    exec_cmd = line[5:].strip()
            if name and exec_cmd:
                apps.append({"name": name, "exec": exec_cmd,
                             "file": f.name})
    return {"ok": True, "apps": apps, "scale": winapps_scale_read()}


def winapps_launch(fname):
    # Only a file that is really in the winapps-*.desktop set may run.
    known = {a["file"]: a for a in winapps_apps()["apps"]}
    if fname not in known:
        return {"ok": False, "output": "REFUSED: pick a WinApps app button."}
    argv = [a for a in shlex.split(known[fname]["exec"])
            if not (len(a) == 2 and a.startswith("%"))]
    if not argv:
        return {"ok": False, "output": "REFUSED: empty Exec line."}
    try:
        subprocess.Popen(argv, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL,
                         stderr=subprocess.DEVNULL,
                         start_new_session=True)
    except Exception as e:
        return {"ok": False, "output": f"Launch failed: {e}"}
    return {"ok": True, "output": f"Launching {known[fname]['name']}..."}

PAGE = """<!doctype html><html><head><meta charset="utf-8">
<title>RustyTree Pod</title><style>
body{background:#000;color:#e8e8d8;font-family:sans-serif;font-size:10px;margin:16px}
h1{color:#b7c26a;font-size:14px;margin:0 0 6px}
.sub{color:#9aa27a;font-size:11px;margin-bottom:18px}
.panel{border:2px solid #6b7a3a;border-radius:10px;padding:16px;margin:14px 0;background:#0a0d05}
button{background:#5a6b2f;color:#fff;border:2px solid #b7c26a;border-radius:10px;
 font-size:13px;padding:10px 18px;margin:6px;cursor:pointer;min-width:120px}
button:hover{background:#71863c} button.danger{background:#6b2f2f;border-color:#c26a6a}
a{color:#cfdc8f;font-size:13px} .big{font-size:14px}
pre{background:#050505;border:1px solid #444;padding:12px;white-space:pre-wrap;
 font-size:10px;max-height:320px;overflow:auto}
input{font-size:13px;padding:10px;background:#111;color:#fff;border:2px solid #6b7a3a;border-radius:8px}
</style></head><body>
<h1>RustyTree Pod</h1>
<div class="sub">Our pod. Buttons, not terminals. Nothing installs over your disk without you typing FRESH, and a backup runs first.</div>
<div class="panel big" id="status">Loading status...</div>
<div class="panel">
<button onclick="act('check')">Check</button>
<button onclick="act('up')">Start</button>
<button onclick="act('down')">Stop</button>
<button onclick="act('backup')">Backup</button>
<button onclick="act('logs')">Logs</button>
<div style="margin-top:8px">Screen bar:
<button onclick="bar('top')">Top</button><button onclick="bar('bottom')">Bottom</button><button onclick="bar('left')">Left</button><button onclick="bar('right')">Right</button>
<span style="font-size:11px;color:#9aa27a">applies on next Start</span></div>
</div>
<div class="panel">
<div class="big">VMware Windows</div>
<div id="vmware">Loading VMware status...</div>
<button onclick="vmAct('vm-start')">Start VM</button>
<button onclick="vmAct('vm-stop')">Stop VM (clean)</button>
<button onclick="vmAct('vm-snapshot')">Snapshot</button>
<button onclick="vmAct('vm-ip')">Guest IP</button>
</div>
<div class="panel">
<div class="big">WinApps apps (each opens as its own KDE window)</div>
<div id="winapps">Loading WinApps apps...</div>
<div style="margin-top:8px">App scale:
<select id="scale" style="font-size:13px;padding:8px"></select>
<button onclick="setScale()">Save scale</button>
<span style="font-size:11px;color:#9aa27a">100 = native size, applies next launch</span></div>
</div>
<div class="panel">
<div class="big">avgpu GPU (Linux owns the GTX 1060 in guest view)</div>
<div id="avgpu">Loading avgpu status...</div>
<button onclick="post({action:'avgpu-proof'})">avgpu seat proof</button>
<span style="font-size:11px;color:#9aa27a">identity service 30; DX split across seat later</span>
</div>
<div class="panel">
<div class="big">Seat proof (guest NT kernel answering host)</div>
<div id="seat">Loading seat status...</div>
<button onclick="post({action:'seat-proof'})">How to re-run seat proof</button>
<span style="font-size:11px;color:#9aa27a">last real guest proof, not a live claim</span>
</div>
<div class="panel">
<div class="big">Windows apps (pod bridge, each opens as its own window)</div>
<div id="apps">Loading apps...</div>
</div>
<div class="panel">
<div class="big">Restore a backup</div>
<select id="backups" style="font-size:10px;padding:10px"></select>
<button onclick="restore()">Restore</button>
</div>
<div class="panel">
<div class="big">Fresh install (destroys current install, backup first)</div>
<p>Type FRESH to allow it. Anything else is refused and nothing changes.</p>
<input id="confirm" placeholder="type FRESH here">
<button class="danger" onclick="fresh()">Fresh install</button>
</div>
<div class="panel"><div class="big">Result</div><pre id="out">-</pre></div>
<script>
async function refresh(){
 const s=await (await fetch('/api/status')).json();
 document.getElementById('status').innerHTML =
  'Disk: <b>'+s.disk_state+'</b> &nbsp; Marker: <b>'+s.marker+'</b><br>'+
  'Container: <b>'+s.container+'</b><br>'+
  'Screen: <a href="http://127.0.0.1:8007/" target="_blank">open Windows screen (8007)</a><br>'+
  'RDP port: 127.0.0.1:8005<br>Last backup: <b>'+(s.last_backup||'none')+'</b><br>'+
  '<span style="font-size:10px;color:#9aa27a">Storage: '+s.storage+'</span>';
 const sel=document.getElementById('backups'); sel.innerHTML='';
 (s.backups||[]).forEach(b=>{const o=document.createElement('option');o.value=b;o.textContent=b;sel.appendChild(o);});
}
async function post(body){
 const r=await (await fetch('/api/action',{method:'POST',
  headers:{'Content-Type':'application/json'},body:JSON.stringify(body)})).json();
 document.getElementById('out').textContent=r.output; refresh();
}
async function refreshApps(){
 const r=await (await fetch('/api/apps')).json();
 const box=document.getElementById('apps'); box.innerHTML='';
 if(!r.ok){box.textContent=r.output;return;}
 r.apps.forEach(name=>{
  const b=document.createElement('button'); b.textContent=name;
  b.onclick=()=>post({action:'launch',app:name}); box.appendChild(b);});
}
async function refreshVm(){
 const s=await (await fetch('/api/vmware')).json();
 document.getElementById('vmware').innerHTML=
  'VM: <b>'+(s.vmx||'none found')+'</b><br>Running: <b>'+(s.running?'yes':'no')+
  '</b> &nbsp; Guest IP: <b>'+(s.guest_ip||'-')+'</b>'+
  (s.error?'<br>'+s.error:'');
}
async function refreshWinApps(){
 const r=await (await fetch('/api/winapps')).json();
 const box=document.getElementById('winapps'); box.innerHTML='';
 if(!r.apps.length) box.textContent='No WinApps apps found (~/.local/share/applications/winapps-*.desktop).';
 r.apps.forEach(a=>{
  const b=document.createElement('button'); b.textContent=a.name;
  b.onclick=()=>post({action:'winapps-launch',file:a.file}); box.appendChild(b);});
 const sel=document.getElementById('scale'); sel.innerHTML='';
 [100,125,150,175,200,225,250,300].forEach(v=>{
  const o=document.createElement('option');o.value=v;o.textContent=v+'%';
  if(v===r.scale)o.selected=true; sel.appendChild(o);});
}
async function refreshAvgpu(){
 const s=await (await fetch('/api/avgpu')).json();
 document.getElementById('avgpu').innerHTML=
  'Adapter: <b>'+s.adapter+'</b> vendor '+s.vendor+' device '+s.device+
  '<br>VRAM: <b>'+s.vram_mb+'MB</b> &nbsp; WDDM: <b>'+s.wddm+
  '</b> &nbsp; Driver: <b>'+s.driver+'</b>'+
  '<br>Seat binary built: <b>'+(s.seat_binary_built?'yes':'no')+
  '</b> &nbsp; Guest answerer built: <b>'+(s.answerer_exe_built?'yes':'no')+'</b>';
}

async function refreshSeat(){
 const s=await (await fetch('/api/seat')).json();
 document.getElementById('seat').innerHTML=
  'Proven: <b>'+(s.proven?'yes':'no')+'</b> &nbsp; '+s.when+
  '<br>Transport: <b>'+s.transport+'</b>'+
  '<br>Ping: <b>'+s.ping+'</b> &nbsp; Registry: <b>'+s.registry+'</b>'+
  '<br>Windows seen: <b>'+s.windows.join(', ')+'</b>'+
  '<br>Spawn: <b>'+s.spawn+'</b>'+
  '<br>Seat binary built: <b>'+(s.seat_binary_built?'yes':'no')+
  '</b> &nbsp; Guest answerer built: <b>'+(s.answerer_exe_built?'yes':'no')+'</b>';
}
const vmAct=a=>post({action:a}).then(refreshVm);
const setScale=()=>post({action:'winapps-scale',
 scale:parseInt(document.getElementById('scale').value)});
const bar=b=>post({action:'bar',bar:b});
const act=a=>post({action:a});
const restore=()=>post({action:'restore',backup:document.getElementById('backups').value});
const fresh=()=>post({action:'fresh',confirm:document.getElementById('confirm').value});
refresh(); refreshApps(); refreshVm(); refreshWinApps(); refreshAvgpu(); refreshSeat();
</script></body></html>"""


def disk_state():
    img = STORAGE / "data.img"
    if not img.exists():
        return "absent", "absent"
    marker = "present" if (STORAGE / "windows.boot").exists() else "absent"
    min_bytes = int(os.environ.get("RT_POD_MIN_INSTALLED_BYTES", "1073741824"))
    installed = marker == "present" or img.stat().st_size >= min_bytes
    return ("installed" if installed else "empty"), marker


def status():
    state, marker = disk_state()
    container = "unknown"
    try:
        r = subprocess.run(
            ["podman", "inspect", "-f", "{{.State.Status}}", "rustytree-pod"],
            capture_output=True, text=True, timeout=10)
        container = r.stdout.strip() or "not created"
    except Exception:
        container = "podman not reachable"
    backups = []
    bdir = STORAGE / "backups"
    if bdir.is_dir():
        backups = sorted(p.name for p in bdir.iterdir() if p.is_dir())
    return {
        "disk_state": state, "marker": marker, "container": container,
        "storage": str(STORAGE), "backups": backups,
        "last_backup": backups[-1] if backups else None,
        "ports": {"rdp": "127.0.0.1:8005", "screen": "http://127.0.0.1:8007/"},
    }


def run_pod(args, confirm=None):
    env = dict(os.environ)
    if confirm is not None:
        env["RT_POD_CONFIRM"] = confirm
    try:
        r = subprocess.run(["bash", str(POD_SH)] + args, capture_output=True,
                           text=True, timeout=600, env=env)
        out = (r.stdout + r.stderr).strip()
        return {"ok": r.returncode == 0, "output": out or "(no output)"}
    except subprocess.TimeoutExpired:
        return {"ok": False, "output": "REFUSED: command timed out; nothing else was started."}


def run_bridge(args):
    if not BRIDGE_BIN.is_file():
        return {"ok": False, "output":
                "Bridge not built yet. Build it once: "
                "cargo build --release --manifest-path bridge/Cargo.toml"}
    try:
        r = subprocess.run([str(BRIDGE_BIN)] + args, capture_output=True,
                           text=True, timeout=60)
        out = (r.stdout + r.stderr).strip()
        return {"ok": r.returncode == 0, "output": out or "(no output)"}
    except subprocess.TimeoutExpired:
        return {"ok": False, "output": "REFUSED: bridge timed out."}


def apps_list():
    r = run_bridge(["apps"])
    if not r["ok"]:
        return r
    names = [line.split("|")[0].strip()
             for line in r["output"].splitlines() if "|" in line]
    return {"ok": True, "apps": names, "output": r["output"]}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send_body(self, body, ctype="application/json"):
        data = body.encode() if isinstance(body, str) else body
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/":
            self.send_body(PAGE, "text/html; charset=utf-8")
        elif self.path == "/api/status":
            self.send_body(json.dumps(status()))
        elif self.path == "/api/apps":
            self.send_body(json.dumps(apps_list()))
        elif self.path == "/api/vmware":
            self.send_body(json.dumps(vmware_status()))
        elif self.path == "/api/winapps":
            self.send_body(json.dumps(winapps_apps()))
        elif self.path == "/api/seat":
            self.send_body(json.dumps(seat_status()))
        elif self.path == "/api/avgpu":
            self.send_body(json.dumps(avgpu_status()))
        else:
            self.send_response(404); self.end_headers()

    def do_POST(self):
        if self.path != "/api/action":
            self.send_response(404); self.end_headers(); return
        length = int(self.headers.get("Content-Length", "0"))
        try:
            req = json.loads(self.rfile.read(length) or b"{}")
        except Exception:
            req = {}
        action = req.get("action", "")
        if action == "bar":
            b = str(req.get("bar", ""))
            if b in ("top", "bottom", "left", "right"):
                (STORAGE / "bar.txt").write_text(b)
                result = {"ok": True, "output": f"Screen bar set to {b}. Applies on next Start (Stop, then Start)."}
            else:
                result = {"ok": False, "output": "REFUSED: bar must be top, bottom, left, or right."}
            self.send_body(json.dumps(result)); return
        if action in ("vm-start", "vm-stop", "vm-snapshot", "vm-ip"):
            result = vmware_action(action)
        elif action == "seat-proof":
            st = seat_status()
            result = {"ok": True, "output":
                      "Last proof " + st["when"] + "\n" + st["ping"] +
                      "\n" + st["registry"] + "\n" + st["spawn"] +
                      "\n\nRe-run Fedora: cd ~/RustyTree && git pull && "
                      "bash guest/vmci-answerer/build.sh && cd "
                      "lx-services/vmci-seat && ~/.cargo/bin/cargo run "
                      "--bin seat-listen-tcp -- 192.168.75.1:27351 "
                      "--spawn notepad.exe\nGuest PowerShell: "
                      r"\\tsclient\home\RustyTree\guest\vmci-answerer\vmci-answerer.exe"
                      " --connect-tcp 192.168.75.1:27351"}
        elif action == "avgpu-proof":
            result = avgpu_proof()
        elif action == "winapps-launch":
            result = winapps_launch(str(req.get("file", "")))
        elif action == "winapps-scale":
            try:
                scale = int(req.get("scale"))
            except (TypeError, ValueError):
                scale = -1
            result = winapps_scale_write(scale)
        elif action in ("check", "up", "down", "backup", "logs"):
            result = run_pod([action])
        elif action == "launch":
            app = str(req.get("app", "")).strip()
            if not app or "/" in app or ".." in app:
                result = {"ok": False, "output": "REFUSED: pick an app button."}
            else:
                result = run_bridge(["launch", app])
        elif action == "restore":
            backup = str(req.get("backup", "")).strip()
            if not backup or "/" in backup or ".." in backup:
                result = {"ok": False,
                          "output": "REFUSED: pick a backup from the list first."}
            else:
                result = run_pod(["restore", backup])
        elif action == "fresh":
            confirm = str(req.get("confirm", ""))
            if confirm != "FRESH":
                result = {"ok": False, "output":
                          "REFUSED: fresh install needs FRESH typed exactly. "
                          "Nothing changed, your disk is untouched."}
            else:
                result = run_pod(["up", "--fresh"], confirm=confirm)
        else:
            result = {"ok": False, "output": "REFUSED: unknown button."}
        self.send_body(json.dumps(result))


if __name__ == "__main__":
    print(f"RustyTree Pod GUI: http://127.0.0.1:{PORT}/  (loopback only)")
    HTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
