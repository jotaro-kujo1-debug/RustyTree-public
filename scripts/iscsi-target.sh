#!/bin/sh
# Loopback iSCSI target via targetcli. Usage: iscsi-target.sh <backing> <iqn> <host_bind>
# host_bind is the HOST bind (127.0.0.1:3260); guest reaches it via
# guest_portal 10.0.2.2:3260 (QEMU user-net). Refuses 0.0.0.0/LAN bind.
set -eu
backing=$1; iqn=$2; portal=$3; host=${portal%%:*}
case "$host" in 127.0.0.1|localhost|'[::1]') ;; *) echo "REFUSED non-loopback host_bind $portal (LAN exposure)" >&2; exit 2;; esac
command -v targetcli >/dev/null || { echo "BLOCKED targetcli not installed" >&2; exit 3; }
[ -f "$backing" ] || { echo "REFUSED backing missing $backing" >&2; exit 2; }
targetcli /backstores/fileio create win10-root "$backing" >/dev/null 2>&1 || true
targetcli /iscsi create "$iqn" >/dev/null 2>&1 || true
targetcli "/iscsi/$iqn/tpg1" set attribute authentication=0 >/dev/null
targetcli "/iscsi/$iqn/tpg1" set attribute generate_node_acls=1 >/dev/null
targetcli "/iscsi/$iqn/tpg1/luns" create /backstores/fileio/win10-root >/dev/null 2>&1 || true
targetcli "/iscsi/$iqn/tpg1/portals" create "$host" 3260 >/dev/null 2>&1 || true
echo "iscsi target up: $iqn @ $portal backing=$backing"
