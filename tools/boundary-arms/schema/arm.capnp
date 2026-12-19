# Canonical boundary-arm definition. ONE source; codegen.py emits
# Rust core, CXX-Qt, PyO3, napi-rs/TS, Python and JS from this file.
# No hand-written glue per language.
@0x9a3f_0000_0000_0001;

enum Door {
  registryQuery @0;
  winlogonShell @1;
  winlogonUserinit @2;
  helpPaneClsid @3;
}

struct Arm {
  seq @0 :UInt64;
  epoch @1 :UInt64;
  door @2 :Door;
  name @3 :Text;
  payload @4 :Data;
  sha256 @5 :Data;   # 32 bytes, over door|name|payload, fail-closed
}
