#!/usr/bin/env python3
"""CachyOS WSL autostart bridge client. AF_VSOCK CID2:40001 ping via
nested_wsl_bridge. Bounded retry, clean exit if no guest forwarder.
established=false until real guest+WSL run proves it."""
import os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
from nested_wsl_bridge import WslVsockClient

def main(retries=3, delay=2.0):
    for i in range(retries):
        try:
            c = WslVsockClient(session=1).connect()
            print("bridge ping reply:", c.interop_call(b"ping"), "established=false")
            return 0
        except Exception as e:
            print(f"bridge attempt {i+1}/{retries} failed: {e} established=false")
            if i + 1 < retries: time.sleep(delay)
    return 0  # autostart must not wedge distro boot

if __name__ == "__main__":
    sys.exit(main())
