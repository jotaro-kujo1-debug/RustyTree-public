# softwindows-patch — own wrapper/shim/overlay layer

Own code beside a closed SoftWindows install. Original binary
untouched, hash-verified, fail closed missing/mismatch. Overlay
config/env is our layer only. No binary patching, no closed files
in repo. Provide your own legally obtained files.

Fedora note: default install root `/opt/SoftWindows2`; point
`install_root` at your own install, set `binary_sha256` to your
binary hash, run `python3 patch_layer.py config.json` for launch
plan JSON. Test: `python3 test_patch_layer.py` PASS=3.
