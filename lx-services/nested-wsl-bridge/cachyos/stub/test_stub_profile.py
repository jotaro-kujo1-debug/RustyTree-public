#!/usr/bin/env python3
import importlib.util, os, socket, struct, subprocess, sys, threading
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", ".."))
from nested_wsl_bridge import HDR, MAGIC, VER, MAX_PAYLOAD, encode, decode
PASS = FAIL = 0
def check(name, cond):
    global PASS, FAIL
    if cond: PASS += 1
    else: FAIL += 1; print("FAIL", name)
def read(f): return open(os.path.join(HERE, f)).read()

# --- config completeness: keep present =y, cut absent, all justified ---
frag = read("stub-kernel.config")
keep = ["HYPERV","HYPERVISOR_GUEST","SCSI","HYPERV_UTILS","HYPERV_BALLOON",
        "HYPERV_STORAGE","HYPERV_NET","PCI","ACPI","VSOCKETS",
        "HYPERV_VSOCKETS","VIRTIO","VIRTIO_FS","FUSE_FS","NET_9P",
        "9P_FS","DXGKRNL","BINFMT_MISC","EXT4_FS","OVERLAY_FS",
        "PROC_FS","SYSFS","DEVTMPFS","TMPFS","UNIX","NET","INET",
        "CGROUPS","NAMESPACES","SERIAL_8250_CONSOLE","INPUT"]
cut = ["SOUND","SND","DRM","USB_SUPPORT","BLUETOOTH","WLAN",
       "MEDIA_SUPPORT","HYPERV_KEYBOARD","INPUT_KEYBOARD",
       "INPUT_MOUSE","INPUT_MISC","ATA","BLK_DEV_NVME","XFS_FS",
       "BTRFS_FS","F2FS_FS","NFS_FS","CIFS","TUN","BRIDGE",
       "VLAN_8021Q","KVM","VIRTUALIZATION","WIREGUARD"]
import re
lines = [l for l in frag.splitlines()
         if re.match(r"^(CONFIG_\w+=|# CONFIG_\w+ is not set)", l)]
for s in keep:
    check("keep "+s, any(l.startswith(f"CONFIG_{s}=y") for l in lines))
for s in cut:
    check("cut "+s, any(l.startswith(f"# CONFIG_{s} is not set") for l in lines)
          and not any(l.startswith(f"CONFIG_{s}=") for l in lines))
check("ntsync keep-if-present", "CONFIG_NTSYNC=y" in frag and "keep-if-present" in frag)
flines = frag.splitlines()
check("every symbol justified", all(
    ("# keep" in flines[flines.index(l)-1] or "# cut" in flines[flines.index(l)-1])
    for l in lines))
check("never standalone", "Never standalone" in frag)
check("established=false in frag", "established=false" in frag)

# --- build script dry-run ---
out = subprocess.run(["bash", os.path.join(HERE, "build-stub-kernel.sh"), "--dry-run"],
                     capture_output=True, text=True)
check("dry-run exit0", out.returncode == 0)
check("dry-run established=false", "established=false" in out.stdout)
check("dry-run msft base + both frags",
      "Microsoft/config-wsl" in out.stdout and "rustytree-wsl.config" in out.stdout
      and "stub-kernel.config" in out.stdout)
check("dry-run no wslconfig write", "no .wslconfig write" in out.stdout)
check("boot snippet command", "stub-init-bridge.py" in read("stub-boot.conf.snippet"))

# --- init bridge loopback: local <-> bridge <-> vsock stub peer ---
spec = importlib.util.spec_from_file_location(
    "sib", os.path.join(HERE, "stub-init-bridge.py"))
sib = importlib.util.module_from_spec(spec); spec.loader.exec_module(sib)

def run_bridge(local_send, peer_reply):
    """Returns (reply_bytes_or_None, peer_received_bytes, bridge)."""
    local_a, local_b = socket.socketpair()
    vsock_a, vsock_b = socket.socketpair()
    bridge = sib.StubInitBridge(session=7, vsock_sock=vsock_a)
    peer_got = []
    def peer():
        vsock_b.settimeout(2)
        try:
            raw = sib.read_frame(vsock_b); peer_got.append(raw)
            if peer_reply: vsock_b.sendall(peer_reply)
        except Exception: pass
    t = threading.Thread(target=peer, daemon=True); t.start()
    result = {}
    def fwd():
        try: result["kinds"] = bridge.forward_one(local_b)
        except Exception as e: result["err"] = e
    ft = threading.Thread(target=fwd, daemon=True); ft.start()
    local_a.sendall(local_send)
    reply = None
    local_a.settimeout(2)
    try: reply = sib.read_frame(local_a)
    except Exception: pass
    ft.join(3); t.join(3)
    for s in (local_a, local_b, vsock_a, vsock_b): s.close()
    return reply, peer_got[0] if peer_got else b"", bridge, result

# .NET sandwich registry ask kind4 -> answer kind5, byte-exact both ways
ask = encode(4, 7, 1, b"HKCU\\Software\\RustyTree")
ans = encode(5, 7, 1, b"value")
reply, peer_got, bridge, res = run_bridge(ask, ans)
check("kind4 forwarded byte-exact", peer_got == ask)
check("kind5 reply byte-exact", reply == ans)
check("forwarded count", bridge.forwarded == 1 and bridge.refused == 0)

# every kind 1-9 forwards
allk = True
for k in range(1, 10):
    r, got, b, _ = run_bridge(encode(k, 7, 3, b"x"), encode(k, 7, 3, b"y"))
    allk = allk and got == encode(k, 7, 3, b"x") and b.forwarded == 1
check("kinds 1-9 forward", allk)

# session drift refused, nothing reaches peer
reply, peer_got, bridge, res = run_bridge(encode(4, 99, 1, b"x"), None)
check("drift refused no-forward", peer_got == b"" and bridge.refused == 1 and reply is None)

# torn (bad checksum) refused, nothing forwarded
bad = bytearray(encode(4, 7, 1, b"x")); bad[-1] ^= 0xFF
reply, peer_got, bridge, res = run_bridge(bytes(bad), None)
check("checksum refused no-forward", peer_got == b"" and bridge.refused == 1)

# oversize refused from header alone
head = HDR.pack(MAGIC, VER, 4, 7, 1, MAX_PAYLOAD + 1)
reply, peer_got, bridge, res = run_bridge(head, None)
check("oversize refused no-forward", peer_got == b"" and "err" in res)

# reply session drift refused, local gets nothing
reply, peer_got, bridge, res = run_bridge(encode(4, 7, 1, b"x"), encode(5, 99, 1, b"y"))
check("reply drift refused", reply is None and bridge.refused == 1 and bridge.forwarded == 0)

# clean exit when no vsock server (boot must not wedge)
check("clean exit no server", sib.main(retries=1, delay=0) == 0)
check("readme established=false", "established=false" in read("README.md"))


# --- build lane: branch match, config-only, dispatch-only workflow ---
check("dry-run branch 6.18 matches guest", "linux-msft-wsl-6.18.y" in out.stdout)
check("script config-only mode", "--config-only" in read("build-stub-kernel.sh"))
check("script cut-violation report", "CUT-VIOLATION" in read("build-stub-kernel.sh"))
wf = open(os.path.join(HERE, "..", "..", "..", "..", ".github",
                       "workflows", "stub-wsl-kernel.yml")).read()
check("workflow dispatch only", "workflow_dispatch:" in wf
      and "push:" not in wf)
check("workflow artifact bzImage-stub", "bzImage-stub" in wf)
check("readme guest steps + rollback", "wsl --shutdown" in read("README.md")
      and "rollback" in read("README.md").lower())
check("readme blocker exact", "execution-risk" in read("README.md"))

print(f"stub-profile PASS={PASS} FAIL={FAIL}")
sys.exit(1 if FAIL else 0)
