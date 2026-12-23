import subprocess, os, re, glob
root=os.path.expanduser("~/workspace/.rt-one-root-test/drive_c/Windows/system32")
def exports(p):
    try: out=subprocess.check_output(["x86_64-w64-mingw32-objdump","-p",p],text=True,stderr=subprocess.DEVNULL)
    except: return set()
    s=set(); f=False
    for line in out.splitlines():
        if "[Ordinal/Name Pointer] Table" in line: f=True; continue
        if f:
            m=re.match(r"\s*\[\s*\d+\]\s+(\S+)",line)
            if m: s.add(m.group(1))
            elif line.strip()=="" : pass
    return s
def imports(p):
    out=subprocess.check_output(["x86_64-w64-mingw32-objdump","-p",p],text=True,stderr=subprocess.DEVNULL)
    res={}; cur=None
    for line in out.splitlines():
        m=re.search(r"DLL Name:\s*(\S+)",line)
        if m: cur=m.group(1).lower(); res.setdefault(cur,[]); continue
        m=re.match(r"\s*[0-9a-f]+\s+\d+\s+(\S+)\s*$",line)
        if m and cur: res[cur].append(m.group(1))
    return res
cache={}
for exe in sorted(glob.glob(os.path.expanduser("~/workspace/.rt-one-root-test/drive_c/RustyTree/tests/*_test.exe"))):
    print("==",os.path.basename(exe))
    for dll,names in imports(exe).items():
        path=os.path.join(root,dll)
        if not os.path.exists(path):
            # try case-insensitive
            cand=[f for f in os.listdir(root) if f.lower()==dll]
            if not cand: print("  MISSING DLL",dll,len(names)); continue
            path=os.path.join(root,cand[0])
        if dll not in cache: cache[dll]=exports(path)
        miss=[n for n in names if n not in cache[dll] and not n.startswith("Ordinal")]
        if miss: print(f"  {dll}: {len(miss)} missing: {miss[:30]}")
