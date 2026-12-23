#!/usr/bin/env python3
import struct
import sys
import os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gpu_service as g

PASS = FAIL = 0
def check(name, cond):
    global PASS, FAIL
    if cond:
        PASS += 1; print("PASS", name)
    else:
        FAIL += 1; print("FAIL", name)

req = struct.pack("<I", g.VERSION)

# Dummy in container: no env identity -> Lavapipe shape from AVGPU doc
st, payload = g.dispatch(g.SVC_GPU_QUERY_ADAPTER, req, env={})
a = g.decode_adapter(payload)
check("dummy status ok", st == 0)
check("dummy 1414:008c", (a["vendor"], a["device"]) == (0x1414, 0x008C))
check("dummy flag set, venus clear", a["flags"] & g.FLAG_DUMMY and not a["flags"] & g.FLAG_VENUS)
check("dummy wddm 1.2 luid NTLY", a["wddm"] == (1, 2) and a["luid_lo"] == 0x4E544C59)
check("adapter payload fits ring slot", len(payload) <= g.DATA_MAX)
check("driver name avgpu_umd.dll", a["driver"] == "avgpu_umd.dll")

st, payload = g.dispatch(g.SVC_GPU_GET_CAPSETS, req, env={})
check("dummy capsets virgl2 only", g.decode_capsets(payload) == [(2, 1)])

# GTX 1060 shape: device id from host env, venus capset advertised
env = {"RT_GPU_DEVICE_ID": "1c02"}
st, payload = g.dispatch(g.SVC_GPU_QUERY_ADAPTER, req, env=env)
a = g.decode_adapter(payload)
check("gtx vendor 10de device from env", (a["vendor"], a["device"]) == (0x10DE, 0x1C02))
check("gtx name shape", a["name"] == "NVIDIA GeForce GTX 1060")
check("gtx venus+host-identity flags", a["flags"] & g.FLAG_VENUS and a["flags"] & g.FLAG_HOST_PCI_IDENTITY)
check("gtx wddm 3.1", a["wddm"] == (3, 1))
st, payload = g.dispatch(g.SVC_GPU_GET_CAPSETS, req, env=env)
check("gtx capsets include VENUS=4", (g.CAPSET_VENUS, 1) in g.decode_capsets(payload))
check("venus capset id is 4", g.CAPSET_VENUS == 4)

# Fail closed: no guessed device id, bad env, unknown svc, bad version, oversize
check("missing device id -> dummy not guess",
      g.decode_adapter(g.dispatch(6, req, env={})[1])["vendor"] == 0x1414)
check("bad device id -> dummy",
      g.decode_adapter(g.dispatch(6, req, env={"RT_GPU_DEVICE_ID": "zz"})[1])["vendor"] == 0x1414)
check("unknown service NOT_IMPLEMENTED", g.dispatch(99, req, env={})[0] == g.STATUS_NOT_IMPLEMENTED)
check("bad version invalid", g.dispatch(6, struct.pack("<I", 99), env={})[0] == g.STATUS_INVALID_PARAMETER)
check("oversize invalid", g.dispatch(6, b"x" * 241, env={})[0] == g.STATUS_INVALID_PARAMETER)
check("empty request invalid", g.dispatch(6, b"", env={})[0] == g.STATUS_INVALID_PARAMETER)

print(f"PASS={PASS} FAIL={FAIL}")
sys.exit(1 if FAIL else 0)
