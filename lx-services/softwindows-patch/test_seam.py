#!/usr/bin/env python3
from seam import Seam, PAIRS
s = Seam()
# WH/WI pairs exact, NT semantics owners
assert PAIRS["kernel32"] == {"guest":"WIKRNL32","host":"WHKRNL32","owner":"nk-object-registry"}
assert PAIRS["user32"]["guest"]=="WIUSER32" and PAIRS["user32"]["host"]=="WHUSER32"
assert PAIRS["gdi32"]["owner"]=="kwin-qt-present"
assert PAIRS["ntdll"] == {"guest":"WINTDLL","host":"WHNTDLL","owner":"nt-syscall-trap"}
# translator seam: guest stops, host answers, resume eax (matches wabi-twin records)
r=s.call("user32","RtAnswer",19,23);   assert r["ok"] and r["eax"]==1042 and r["resumed"]
r=s.call("kernel32","RtAnswer",6,7);   assert r["ok"] and r["eax"]==2013 and r["owner"]=="nk-object-registry"
r=s.call("gdi32","RtAnswer",52,15);    assert r["ok"] and r["eax"]==3067
r=s.call("ntdll","NtAnswer",1,2);      assert r["ok"] and r["eax"]==4003 and r["owner"]=="nt-syscall-trap"
# fail closed unknown / bad, guest not resumed, no zero placeholder
r=s.call("unknown32","RtAnswer",1,2);  assert not r["ok"] and r["reason"]=="unknown-dll" and not r["resumed"]
r=s.call("user32","",1,2);             assert not r["ok"] and r["reason"]=="bad-call"
r=s.call("user32","RtAnswer","x",2);   assert not r["ok"]
summ=s.summary(); assert summ["calls"]==4 and summ["refused"]==3 and summ["translated"]==4
assert all(rec["binary_patched"] is False for rec in s.records)
print("softwindows-seam PASS=8 FAIL=0")
