#!/usr/bin/env python3
"""Wine donor seam tests. Donor records exact from Wine DLLs on disk;
container Wine proof leg runs own mingw probe when wine64+mingw are
present, labelled SKIP otherwise (Actions may lack Wine)."""
import os, shutil, subprocess, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from wine_donor import WineSeam, donor_records, DONORS

PASS = FAIL = SKIP = 0
def check(name, cond):
    global PASS, FAIL
    if cond: PASS += 1; print("PASS", name)
    else: FAIL += 1; print("FAIL", name)

recs = donor_records()
check("donors-3", sorted(recs) == ["gdi32", "kernel32", "user32"])
for dll in ("user32", "kernel32", "gdi32"):
    r = recs[dll]
    check(dll + "-record", r["ok"] and r["machine"] == "0x8664"
          and r["exports"] > 100 and r["probe_present"]
          and r["probe"] == DONORS[dll]["probe"])
    print(" donor", dll, "exports", r["exports"], "probe", r["probe"])

s = WineSeam()
u = s.call("user32", "RtAnswer", 19, 23)
k = s.call("kernel32", "RtAnswer", 6, 7)
g = s.call("gdi32", "RtAnswer", 52, 15)
check("user32-seam", u["ok"] and u["eax"] == 1042 and u["resumed"]
      and u["donor"] == "wine-user32" and u["fn"] == "CreateWindowExW"
      and u["owner"] == "win32k-window" and not u["binary_patched"])
check("kernel32-seam", k["ok"] and k["eax"] == 2013
      and k["donor"] == "wine-kernel32" and k["fn"] == "CreateFileW"
      and k["owner"] == "nk-object-registry")
check("gdi32-seam", g["ok"] and g["eax"] == 3067
      and g["donor"] == "wine-gdi32" and g["fn"] == "BitBlt"
      and g["owner"] == "kwin-qt-present")
real = s.call("user32", "GetMessageW", 1, 2)
check("real-export", real["ok"] and real["fn"] == "GetMessageW")
bad_fn = s.call("user32", "RtNoSuchExport", 1, 2)
check("unknown-export-refused", not bad_fn["ok"] and not bad_fn["resumed"]
      and bad_fn["reason"] == "unknown-export")
bad_dll = s.call("ntdll", "NtAnswer", 1, 2)
check("no-wine-donor-refused", not bad_dll["ok"] and not bad_dll["resumed"]
      and bad_dll["reason"] == "no-wine-donor")
check("summary", s.summary()["calls"] == 4 and s.summary()["refused"] == 2)

# container Wine proof: own probe PE, Wine user/kernel/gdi live
wine64 = "/usr/lib/wine/wine64"
mingw = shutil.which("x86_64-w64-mingw32-gcc")
if os.path.isfile(wine64) and mingw:
    src = r'''
#include <windows.h>
#include <stdio.h>
int main(void){
 DWORD tick=GetTickCount(); DWORD pid=GetCurrentProcessId();
 HMODULE u=LoadLibraryA("user32.dll"), k=LoadLibraryA("kernel32.dll"),
         g=LoadLibraryA("gdi32.dll");
 void *cw=GetProcAddress(u,"CreateWindowExW"),
      *cf=GetProcAddress(k,"CreateFileW"), *bb=GetProcAddress(g,"BitBlt");
 HDC dc=CreateCompatibleDC(NULL); int del=dc?DeleteDC(dc):0;
 int cx=GetSystemMetrics(SM_CXSCREEN);
 printf("tick>0=%d pid=%lu cw=%p cf=%p bb=%p dc=%p del=%d cx=%d\n",
        tick>0,pid,cw,cf,bb,(void*)dc,del,cx);
 return (tick&&pid&&u&&k&&g&&cw&&cf&&bb&&dc&&del)?0:1;
}
'''
    work = tempfile.mkdtemp(prefix="rt-wine-donor-",
                             dir=os.path.expanduser("~/workspace"))
    try:
        with open(os.path.join(work, "probe.c"), "w") as f: f.write(src)
        exe = os.path.join(work, "probe.exe")
        subprocess.run([mingw, "-O2", "-o", exe,
                        os.path.join(work, "probe.c"),
                        "-luser32", "-lgdi32"], check=True)
        env = dict(os.environ, WINEPREFIX=os.path.join(work, "prefix"),
                   WINEDEBUG="-all")
        out = subprocess.run([wine64, exe], env=env, timeout=120,
                             capture_output=True, text=True)
        print(" wine-proof:", out.stdout.strip(), "rc", out.returncode)
        check("wine-proof", out.returncode == 0
              and "tick>0=1" in out.stdout and "del=1" in out.stdout)
    finally:
        shutil.rmtree(work, ignore_errors=True)
else:
    SKIP += 1
    print("SKIP wine-proof (wine64/mingw absent)")

print(f"PASS={PASS} FAIL={FAIL} SKIP={SKIP}")
sys.exit(1 if FAIL else 0)
