#!/usr/bin/env python3
"""Validate topology.toml + router-allowlist.toml against locked invariants.
Exit 0 ok, 2 refused (invariant broken), 3 unreadable."""
import sys, tomllib, pathlib

def fail(msg): print(f"REFUSED: {msg}", file=sys.stderr); sys.exit(2)

def main():
    topo_path = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "topology.toml")
    router_path = pathlib.Path(sys.argv[2] if len(sys.argv) > 2 else "router-allowlist.toml")
    try:
        t = tomllib.loads(topo_path.read_text())
        r = tomllib.loads(router_path.read_text())
    except Exception as e:
        print(f"UNREADABLE: {e}", file=sys.stderr); sys.exit(3)
    topo, lun, guest, share, wine = (t.get(k, {}) for k in
        ("topology", "lun", "guest", "share", "host_wine"))
    net, registry = guest.get("net", {}), t.get("registry", {})
    if topo.get("host_volume_policy") != "block_server_only":
        fail("host must not mount guest-owned NTFS")
    if topo.get("ntfs_authority") != "guest_exclusive_writer":
        fail("guest must be sole NTFS writer")
    if topo.get("dirty_policy") != "fail_closed":
        fail("dirty/down guest must fail closed")
    if topo.get("guest_kernel") not in ("nk_dropin_win10", "stock_win10"):
        fail("guest_kernel must be nk_dropin_win10 or stock_win10")
    portal = lun.get("host_bind", lun.get("portal", ""))
    if not lun.get("loopback") or not portal.startswith(("127.0.0.1", "localhost", "[::1]")):
        fail(f"LUN host_bind must be loopback (0.0.0.0 = LAN exposure): {portal}")
    # Guest 127.0.0.1 is the guest itself. QEMU user-net: host is 10.0.2.2.
    gp = lun.get("guest_portal", "")
    if gp.startswith(("127.0.0.1", "localhost")):
        fail(f"guest_portal {gp} is guest loopback, cannot reach host target")
    if net.get("mode") == "user":
        if gp != "10.0.2.2:3260": fail(f"user-net guest_portal must be 10.0.2.2:3260: {gp}")
        if net.get("gateway") != "10.0.2.2": fail("user-net gateway must be 10.0.2.2")
    elif net.get("mode") == "tap":
        if not gp or gp == portal: fail("tap guest_portal must be the static tap host IP")
    else:
        fail("guest.net mode must be user or tap")
    if not str(lun.get("target_iqn", "")).startswith("iqn."):
        fail("target_iqn must be an IQN")
    if guest.get("nic_model") not in ("e1000e", "vmxnet3", "e1000"):
        fail("NIC must have inbox Win10 driver (e1000e/vmxnet3), not virtio-net")
    if guest.get("boot_mode") not in ("uefi_iscsi", "boot_disk_chain"):
        fail("boot_mode must be uefi_iscsi or boot_disk_chain")
    # Ivy Bridge host: discrete Vulkan GPU required (HD 4000 iGPU has
    # no Vulkan/DXVK), no VT-d -> VFIO forbidden, guest small/headless.
    host = t.get("host", {})
    if not host.get("discrete_gpu_vulkan"):
        fail("host needs discrete Vulkan GPU for DXVK (Ivy iGPU has none)")
    if not host.get("iommu_vtd") and not host.get("forbid_vfio_passthrough"):
        fail("no VT-d/IOMMU: VFIO/passthrough must be forbidden")
    if int(host.get("ram_mb", 0)) < 16384:
        fail("host RAM below 16GB minimum for game + Win10 guest")
    if not 2 <= int(guest.get("cpus", 0)) <= 4:
        fail("guest cpus outside 2-4 Ivy Bridge budget")
    if not 4096 <= int(guest.get("memory_mb", 0)) <= 6144:
        fail("guest memory_mb outside 4096-6144 Ivy Bridge budget")
    if guest.get("vga") != "std" or guest.get("display") != "none":
        fail("guest must be -vga std -display none (headless, no passthrough)")
    if share.get("protocol") not in ("smb", "virtiofs", "9p"):
        fail("share protocol must be smb/virtiofs/9p")
    if share.get("protocol") != "smb" and share.get("sid_acl_parity"):
        fail("only SMB carries SID/DACL parity; virtiofs/9p are bulk-only")
    mu = str(share.get("mount_user", ""))
    if not mu or mu.lower() in ("administrator", "admin", "system"):
        fail("share mount_user must be a restricted non-admin identity (deny probe)")
    if share.get("token_profile") != mu:
        fail("token_profile must match mount_user SID")
    if registry.get("hive_policy") not in ("wine_prefix_sync", "guest_offline_hive", "rusty_tree_overlay"):
        fail("registry hive_policy must be declared (NTUSER.DAT contention)")
    if registry.get("hive_policy") == "wine_prefix_sync" and not registry.get("ntuser_dat_guest_owner"):
        fail("wine_prefix_sync requires ntuser_dat_guest_owner=true")
    if not share.get("sid_acl_parity") or not share.get("authoritative_deny"):
        fail("share must preserve SID/DACL parity and authoritative deny")
    if not wine.get("wineserver_local_handles") or not wine.get("rusty_tree_backend"):
        fail("host Wine must keep wineserver handles + RustyTree NT semantics")
    router = r.get("router", {})
    if router.get("abi_version") != 1:
        fail("router abi_version must be 1")
    if router.get("fallback") != "wineserver":
        fail("router fallback must be wineserver (explicit, logged)")
    seen = set()
    for route in r.get("route", []):
        key = (route.get("service"), route.get("object_type"))
        if key in seen: fail(f"duplicate route {key}")
        seen.add(key)
        if not route.get("info_class") or not route.get("backend"):
            fail(f"route {key} needs info_class + backend")
    if not seen: fail("router allowlist empty")
    print(f"topology OK: {topo_path} routes={len(seen)} portal={portal} "
          f"nic={guest['nic_model']} share={share['protocol']}")

if __name__ == "__main__":
    main()
