#!/usr/bin/env bash
# RustyTree Pod entrypoint — runs inside the container.
# Guard first, QEMU second. This script never truncates, resizes, or
# recreates an existing data.img. Fresh disk creation happens only when
# RT_POD_FRESH=1 AND no installed disk is present.
set -euo pipefail

STORAGE=/storage
IMG="$STORAGE/data.img"
VARS="$STORAGE/windows.vars"
BOOT_MARKER="$STORAGE/windows.boot"
DISK_SIZE="${RT_POD_DISK_SIZE:-64G}"
RAM="${RT_POD_RAM:-8G}"
CPUS="${RT_POD_CPUS:-8}"
FRESH="${RT_POD_FRESH:-0}"
PROFILE_SMB="${RT_POD_PROFILE_SMB:-1}"
LX_RING="${RT_POD_LX_RING:-1}"
LX_DOORBELL="${RT_POD_LX_DOORBELL:-0}"
LX_DOORBELL_VECTORS="${RT_POD_LX_DOORBELL_VECTORS:-2}"
LX_IVSHMEM_SOCK="${RT_POD_LX_IVSHMEM_SOCK:-/run/rt-seat/lx-ivshmem.sock}"
# lx-direct ring v2 size: header 4096 + 4 queues x 64 slots x 256 bytes
# = 69632 bytes (lx-direct/src/lib.rs SHM_SIZE). ivshmem BAR size must be
# a power of two, so the backing file is 1M and the ring sits at offset 0;
# bytes past 69632 are unused. share=on: guest writes land in the host
# file the seat process maps. This is shared memory, not a network bind.
LX_RING_FILE="/run/rt-seat/lx-ring.bin"
LX_RING_BYTES=69632
IVSHMEM_BYTES=1048576
MIN_INSTALLED_BYTES="${RT_POD_MIN_INSTALLED_BYTES:-1073741824}" # 1G

say() { printf '[rustytree-pod] %s\n' "$*"; }
die() { say "REFUSED: $*"; exit 1; }

mkdir -p "$STORAGE"

installed=0
if [ -f "$IMG" ]; then
  size=$(stat -c %s "$IMG")
  if [ -f "$BOOT_MARKER" ] || [ "$size" -ge "$MIN_INSTALLED_BYTES" ]; then
    installed=1
  fi
  say "data.img present: $size bytes, installed=$installed"
else
  say "data.img absent"
fi

if [ "$installed" = 1 ] && [ "$FRESH" = 1 ]; then
  die "fresh mode requested over an installed disk. pod.sh backup + typed confirmation required on the host; entrypoint will not do this."
fi

if [ ! -f "$IMG" ]; then
  if [ "$FRESH" != 1 ]; then
    die "no data.img and fresh mode is off. Nothing created. Run: pod.sh up --fresh"
  fi
  say "fresh mode: creating $IMG ($DISK_SIZE, raw, sparse)"
  qemu-img create -f raw "$IMG" "$DISK_SIZE" >/dev/null
fi

if [ ! -f "$VARS" ]; then
  cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VARS"
  say "UEFI vars initialized from OVMF template"
fi

# Install ISO only in fresh mode, only if the user placed one in storage.
ISO_ARGS=()
BOOT_ORDER="order=c,menu=on"
if [ "$FRESH" = 1 ] && [ -f "$STORAGE/install.iso" ]; then
  ISO_ARGS=(-drive "file=$STORAGE/install.iso,media=cdrom,readonly=on")
  BOOT_ORDER="order=d,menu=on"
  say "fresh mode: install.iso attached, booting DVD first"
fi

# One-root profile share: QEMU user-net SMB serves /profile to the guest
# only, as \\10.0.2.4\qemu (NAT address inside the guest network).
# Nothing binds on the host or LAN; smbd is spawned by QEMU per-guest.
# RT_POD_PROFILE_SMB=0 removes the smb= arg entirely.
NETDEV="user,id=net0,hostfwd=tcp::3389-:3389"
if [ "$PROFILE_SMB" = 1 ]; then
  mkdir -p /profile
  NETDEV="$NETDEV,smb=/profile"
  say "profile share ON: guest \\\\10.0.2.4\\qemu -> /profile (one-root profile)"
else
  say "profile share OFF (RT_POD_PROFILE_SMB=$PROFILE_SMB)"
fi

# Host-as-LXSS ivshmem ring. Extend-only: if the host seat already created
# the file at ring size (69632), growing it to 1M preserves the header and
# slots. Never shrink, never truncate content. If no seat is running the
# file is zeros and the guest stub fails closed (seat not ready).
LX_ARGS=()
if [ "$LX_RING" = 1 ]; then
  mkdir -p /run/rt-seat
  if [ ! -f "$LX_RING_FILE" ]; then
    truncate -s "$IVSHMEM_BYTES" "$LX_RING_FILE"
    say "lx ring file created: $LX_RING_FILE ($IVSHMEM_BYTES bytes, ring v2 at offset 0, first $LX_RING_BYTES used)"
  else
    ring_size=$(stat -c %s "$LX_RING_FILE")
    if [ "$ring_size" -lt "$IVSHMEM_BYTES" ]; then
      truncate -s "$IVSHMEM_BYTES" "$LX_RING_FILE"
      say "lx ring file extended: $ring_size -> $IVSHMEM_BYTES bytes (content preserved)"
    else
      say "lx ring file present: $ring_size bytes"
    fi
  fi
  # Doorbell gate: default OFF = plain + polling (proven shape).
  # ON + server socket present = ivshmem-doorbell. ON + socket absent
  # or bad vectors = FAIL CLOSED to plain + polling, loud, never half.
  doorbell_ok=0
  if [ "$LX_DOORBELL" = 1 ]; then
    case "$LX_DOORBELL_VECTORS" in
      ''|*[!0-9]*) say "lx doorbell REFUSED: vectors '$LX_DOORBELL_VECTORS' not a number; falling back to plain + polling" ;;
      *) if [ "$LX_DOORBELL_VECTORS" -ge 1 ] && [ "$LX_DOORBELL_VECTORS" -le 64 ]; then
           if [ -S "$LX_IVSHMEM_SOCK" ]; then doorbell_ok=1
           else say "lx doorbell REFUSED: server socket $LX_IVSHMEM_SOCK absent (seat/server first); falling back to plain + polling"; fi
         else say "lx doorbell REFUSED: vectors $LX_DOORBELL_VECTORS outside 1-64; falling back to plain + polling"; fi ;;
    esac
  fi
  if [ "$doorbell_ok" = 1 ]; then
    LX_ARGS=(
      -chardev "socket,path=$LX_IVSHMEM_SOCK,id=lxdb"
      -device "ivshmem-doorbell,chardev=lxdb,vectors=$LX_DOORBELL_VECTORS"
    )
    say "lx ring ON: ivshmem-doorbell vectors=$LX_DOORBELL_VECTORS via $LX_IVSHMEM_SOCK (polling fallback stays truth)"
  else
    LX_ARGS=(
      -object "memory-backend-file,id=lxring,share=on,mem-path=$LX_RING_FILE,size=$IVSHMEM_BYTES"
      -device "ivshmem-plain,memdev=lxring"
    )
    say "lx ring ON: ivshmem-plain BAR -> $LX_RING_FILE (host seat serves same file; doorbell off, polling)"
  fi
else
  say "lx ring OFF (RT_POD_LX_RING=$LX_RING)"
fi

# noVNC control bar position: RT_POD_BAR top|bottom|left|right (default
# bottom). Upstream noVNC keys this off anchor classes noVNC_top/bottom/
# right + crosscenter; Debian build may predate top/bottom, so set the
# class in vnc.html AND append upstream-shaped CSS. Both, belt+braces.
BAR="${RT_POD_BAR:-bottom}"
case "$BAR" in top|bottom|left|right) ;; *) BAR=bottom ;; esac
for HTML in /usr/share/novnc/vnc.html /usr/share/novnc/vnc_lite.html; do
  [ -f "$HTML" ] && sed -i "s/id=\"noVNC_control_bar_anchor\" class=\"[^\"]*\"/id=\"noVNC_control_bar_anchor\" class=\"noVNC_$BAR noVNC_crosscenter\"/" "$HTML"
done
CSS=$(find /usr/share/novnc -name base.css 2>/dev/null | head -1)
if [ -n "$CSS" ] && ! grep -q 'RustyTree bar' "$CSS"; then
  cat >> "$CSS" <<'BARCSS'
/* RustyTree bar: upstream top/bottom/left/right anchor rules */
#noVNC_control_bar_anchor{position:fixed!important;z-index:10!important}
#noVNC_control_bar_anchor.noVNC_bottom{top:auto!important;bottom:0!important;left:0!important;width:100%!important}
#noVNC_control_bar_anchor.noVNC_top{top:0!important;bottom:auto!important;left:0!important;width:100%!important}
#noVNC_control_bar_anchor.noVNC_right{left:auto!important;right:0!important}
.noVNC_bottom #noVNC_control_bar{left:auto!important;top:55px;border-radius:12px 12px 0 0}
.noVNC_top #noVNC_control_bar{left:auto!important;top:-55px;border-radius:0 0 12px 12px}
:is(.noVNC_top,.noVNC_bottom) #noVNC_control_bar.noVNC_open{left:auto!important;top:0!important}
.noVNC_bottom.noVNC_crosscenter,.noVNC_top.noVNC_crosscenter{display:flex!important;flex-direction:row!important;justify-content:center!important;width:100%!important;height:auto!important}
.noVNC_bottom.noVNC_crosscenter{top:auto!important;bottom:0!important}
:is(.noVNC_top,.noVNC_bottom) #noVNC_control_bar_handle{transform:translateX(35px)!important;top:-15px!important;left:0!important;width:50px!important;height:calc(100% + 30px)!important}
BARCSS
fi
# Upstream ui.js restores saved controlbar_pos, else defaults LEFT,
# overriding anchor class. GUI/default choice must win on load; drag
# still moves it live after load.
UIJS=$(find /usr/share/novnc -name ui.js 2>/dev/null | head -1)
[ -n "$UIJS" ] && sed -i "s/const pos = WebUtil.readSetting('controlbar_pos');/const pos = '$BAR';/" "$UIJS"
say "noVNC bar: $BAR"
# noVNC: websockify serves the page on 8006, proxies QEMU VNC on 5900.
websockify --web=/usr/share/novnc 8006 localhost:5900 &
say "noVNC on container port 8006 (host 127.0.0.1:8007)"
say "seat socket path: ${RT_SEAT_SOCK:-unset}"
# Venus/Venera: own entrypoint, QEMU flags direct (no dockur display.sh
# fight). RT_POD_VENUS=1 + render node present = virtio-vga-gl venus.
# Absent node = loud fallback to plain virtio-vga + VNC, never half.
VGA_ARGS=(-device virtio-vga -display vnc=:0)
if [ "${RT_POD_VENUS:-0}" = 1 ]; then
  if [ -e "${RT_POD_RENDERNODE:-/dev/dri/renderD128}" ]; then
    VGA_ARGS=(-device "virtio-vga-gl,hostmem=4G,blob=true,venus=true"
              -display "egl-headless,rendernode=${RT_POD_RENDERNODE:-/dev/dri/renderD128}"
              -vnc :0)
    say "venus ON: virtio-vga-gl blob+venus hostmem=4G rendernode=${RT_POD_RENDERNODE:-/dev/dri/renderD128}"
  else
    say "venus REFUSED: render node absent in container; plain virtio-vga fallback"
  fi
fi
say "starting QEMU: RAM=$RAM CPUS=$CPUS disk=$IMG"

qemu-system-x86_64 \
  -monitor unix:/tmp/rt-monitor.sock,server,nowait \
  -machine q35,accel=kvm \
  -cpu host,hv_relaxed,hv_spinlocks=0x1fff \
  -smp "$CPUS" \
  -m "$RAM" \
  -drive "if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd" \
  -drive "if=pflash,format=raw,file=$VARS" \
  -drive "file=$IMG,format=raw,if=virtio,cache=writeback,discard=unmap" \
  "${ISO_ARGS[@]}" \
  "${LX_ARGS[@]}" \
  -boot "$BOOT_ORDER" \
  "${VGA_ARGS[@]}" \
  -device virtio-net-pci,netdev=net0 \
  -netdev "$NETDEV" \
  -device qemu-xhci \
  -device usb-tablet \
  -rtc base=localtime \
  -name rustytree-pod &

QEMU_PID=$!
# Graceful stop: compose down SIGTERM -> ACPI powerdown, never hard kill
# (hard kill = Windows automatic repair next boot).
trap 'say "stop signal: ACPI powerdown to guest"; python3 -c "import socket; s=socket.socket(socket.AF_UNIX); s.connect(\"/tmp/rt-monitor.sock\"); s.sendall(b\"system_powerdown\\n\")" 2>/dev/null || kill -TERM $QEMU_PID' TERM INT
wait $QEMU_PID
