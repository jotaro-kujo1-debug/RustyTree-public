# RustyTree Pod — our own pod, designed here

Plain version, repeatable: this is a box we wrote ourselves. Inside the box
is QEMU running Windows. No WinBoat, no WinPodX, no WinApps, no GUI that
recreates things behind your back. Every setting is a line in a file in this
folder. Changing a setting means editing that file and seeing the diff
before anything applies.

Why it exists: on 2026-12-21 a recreated WinBoat container replaced an
installed `data.img` (RetroBar, full setup) with a fresh 32G install. This
pod is shaped so that failure cannot happen silently:

- The disk file is never truncated, resized, or recreated by any script here.
- A fresh install over an existing disk is refused unless you type the
  confirmation yourself, and a backup is taken first automatically.
- Ports are fixed numbers in the compose file, loopback only. No random
  host ports, ever.
- Config changes are file diffs. Nothing recreates the container on its own.

## The pieces, line by line

- `compose.yaml` — the whole pod definition: image, storage folder, ports,
  devices, environment. This is the only place settings live.
- `Containerfile` — builds our image from Debian slim plus QEMU, OVMF
  firmware, noVNC/websockify. We authored it; every package in it is named.
  First build on the PC: pin the base digest afterwards with
  `podman images --digests` and record it here.
- `entrypoint.sh` — runs inside the container. Re-checks the storage guard,
  then launches `qemu-system-x86_64` with fixed, readable arguments.
  Boot order is hard disk first. The install ISO is only attached in
  explicit fresh mode.
- `pod.sh` — host-side control: `check`, `up`, `down`, `status`, `logs`,
  `backup`, `restore`. Plain output, bounded waits, no retry loops.
- `test-guard.sh` — proves the guard rules on a dummy disk before any real
  disk is trusted to it.
- `guest/junctions.cmd` / `guest/unjunctions.cmd` — run inside the guest:
  point Documents/Desktop/etc. at the one real profile on the Linux side
  (and undo it). See "One-root profile" below.
- `test-junctions.sh` — proves the junction wiring shape and logic mirror
  before any real profile is trusted to it.
- `gui/` — buttons instead of terminals: black Luna Olive page at
  `http://127.0.0.1:18765/`, launch with `bash pod/rustytree-pod/gui/launch.sh`
  or the KDE `.desktop` launcher in that folder. Same `pod.sh`, same guard.

What this pod is NOT: no unattended-install magic, no guest agent, no GPU
Venus wiring in v1. Installing Windows is you, the ISO, and the noVNC
screen — visible the whole way. GPU is a later, separate, reviewed diff.

## Storage

Default: `~/.local/share/rustytree-pod/storage/` on the host, mounted at
`/storage` in the container. Override with `RT_POD_STORAGE` in the
environment — the path is printed by every `pod.sh` command so there is
never a question about which disk is live.

Inside storage:
- `data.img` — the Windows disk, raw format, fixed size from compose
  (`RT_POD_DISK_SIZE`, default `64G`). Changing size is a reviewed diff
  plus a manual `qemu-img resize` you run yourself; scripts never resize.
- `windows.vars` — UEFI variables, copied from OVMF template on first boot.
- `windows.boot` — marker file written by `pod.sh check` once an installed
  disk is seen. Its presence means "this disk has a Windows on it."
- `backups/<date>/` — backup sets: `data.img`, `windows.*`, `SHA256SUMS`.

Install-state guard (`pod.sh check`, also enforced in `entrypoint.sh`):
- No `data.img` and no `--fresh`: refuse to start. Nothing is created.
- `data.img` exists and looks installed (size over threshold or
  `windows.boot` present): normal boot from disk. Fresh mode refused
  unless `--fresh` plus typed confirmation, and backup runs first.
- `data.img` exists but tiny/empty: refuse, say exactly what was found.

## Ports (fixed, loopback only)

- RDP: `127.0.0.1:8005` → guest 3389
- noVNC screen: `127.0.0.1:8007` → container 8006 (websockify → QEMU VNC)
- No agent port in v1. The profile SMB share below is guest-only NAT
  inside QEMU user networking — it binds nothing on the host or LAN,
  and nothing anywhere in this pod binds `0.0.0.0`.

The numbers are in `compose.yaml`. If they ever change, the diff shows it.

## One-root profile (files by junction)

Plain version: there is ONE real profile, on the Linux side, at
`~/.local/share/rustytree/root/users/mikal` (override `RT_PROFILE_DIR`,
printed by `pod.sh check`/`status`/`up`; `up` creates it). The pod mounts
it at `/profile` and QEMU shares it to the guest only, over user-net SMB,
as `\\10.0.2.4\qemu`. That address exists only inside the guest's NAT
network — `smbd` (the one reason `samba` is in the Containerfile) is
spawned by QEMU for the guest and never listens on the host or LAN.
`RT_POD_PROFILE_SMB: "0"` in compose turns the share off.

Inside the guest, run `guest/junctions.cmd` once as your normal user.
Documents, Desktop, Pictures, Music, Videos, Downloads, and Saved Games
become junctions — signs pointing at `\\10.0.2.4\qemu\<name>`. No sync,
because there is no second copy to sync: guest apps and Linux apps open
the same files. This is the mutant shape: **files by junction, registry
by doorbell seat later, windows by RAIL now and stub composition later.**

Safety rules the script follows:

- Nothing is ever deleted. A real folder in the way is renamed to
  `<name>.pre-junction-<date>` and left next to the junction for you to
  merge by hand.
- Idempotent: run it again and already-junctioned folders are skipped.
- If the share is unreachable it refuses and changes nothing.
- `guest/unjunctions.cmd` reverses it: removes the junction sign only
  (plain `rmdir`, never recursive), renames the pre-junction folder back
  if one exists, and does not touch the Linux-side files.

Not junctioned, on purpose: `NTUSER.DAT` and the registry hives stay
guest-local. Windows locks hive files while running, so they cannot live
behind a folder sign. Registry gets shared through the doorbell seat
(one registry held outside, stub asks, seat answers), not this lane.

Proof level: wiring and logic are tested here (`test-junctions.sh`,
membrane). The guest script actually junctioning a live profile is a PC
run and has not happened yet.

## Seat

The pod is the kernel/wineserver seat shape: the rt-google-glue seat socket
directory is shared in at `/run/rt-seat` (host:
`~/.local/share/rustytree/root/session` by default, override
`RT_SEAT_DIR`), and `RT_SEAT_SOCK=/run/rt-seat/seat.sock` is set in the
container environment. v1 does not require a guest agent to use it; the
wire is there for the session side first.

## Host-as-LXSS ring (ivshmem)

The guest sees the host seat's ring as a PCI shared-memory device:
QEMU `-device ivshmem-plain` backed by
`memory-backend-file,share=on` on the session ring file
(`$RT_SEAT_DIR/lx-ring.bin`, container `/run/rt-seat/lx-ring.bin`).
Ring v2 (lx-direct) is 69,632 bytes at offset 0; the backing file is
1M because an ivshmem BAR size must be a power of two. No socket, no
port, nothing binds. Gate: `RT_POD_LX_RING` in compose.yaml, default
`"1"`; set `"0"` to remove the device.

Order matters. The host seat creates/truncates the file at ring size
with a live header, so start the seat first, then the pod (pod.sh
extends the file to 1M, content preserved):

```bash
# host, from repo root: seat serves the same file the guest BAR maps
cargo run --release --manifest-path lx-direct/Cargo.toml -- seat ~/.local/share/rustytree/root/session/lx-ring.bin
bash pod/rustytree-pod/pod.sh up
```

Do not restart the seat while the pod runs: truncating the backing
file under QEMU's mapping would fault the guest device. If no seat is
running, the ring file is zeros and the guest stub fails closed
(seat not ready) — the device alone grants nothing.

Doorbell gate: `RT_POD_LX_DOORBELL`, **default off** = ivshmem-plain
+ polling (the proven shape). Set `RT_POD_LX_DOORBELL=1` before
`pod.sh up` to ask for `ivshmem-doorbell,vectors=2` (0 dispatch,
1 reverse) through the ivshmem-server Unix socket
`/run/rt-seat/lx-ivshmem.sock`. If that socket is absent, or vectors
is not 1-64, the entrypoint **fails closed to plain + polling** and
says so — never a half-configured device. No sidecar runs by
default; the server/seat side is `pod/lx-doorbell/`. `pod.sh check`
reports seat-first state (live pid / seat.sock / ring header /
not detected) and the doorbell gate in plain words.

Membrane honesty: this wiring is static-tested here; QEMU ivshmem
boot with a live guest is a PC run, not proven yet. The guest stub
today is user-mode and maps a ring file; mapping the ivshmem BAR from
inside Windows needs the kernel driver form, which is named later
work, not built. Until then the stub exe runs against a ring file
copy, and the BAR is present for the driver to claim.

## Commands

```bash
bash pod/rustytree-pod/pod.sh check     # what disk, what state, guard verdict
bash pod/rustytree-pod/pod.sh backup    # dated backup + sha256 verify
bash pod/rustytree-pod/pod.sh up        # start (guard runs first)
bash pod/rustytree-pod/pod.sh status    # container + ports + disk state
bash pod/rustytree-pod/pod.sh logs      # last 50 lines
bash pod/rustytree-pod/pod.sh down      # stop, disk untouched
bash pod/rustytree-pod/pod.sh restore backups/<date>   # verified restore
bash pod/rustytree-pod/pod.sh up --fresh   # explicit fresh install only
```

SSD rule: `up` never reinstalls, never recreates the disk, and only
recreates the container if the compose file changed since last start —
and `pod.sh` says so before doing it. Backup before any config change
that recreates.
