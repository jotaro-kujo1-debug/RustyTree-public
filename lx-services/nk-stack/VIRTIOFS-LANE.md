# virtio-fs + Mono guest path — lane proof (2026-12-22, membrane)

Relevance: the virtio-fs share ties the host-provisioned Wine Mono
prefix into the NK guest as `Z:` so .NET apps run inside the fenced
root (SDD-NK-UEV-WINE-001 Phase 2/3). Mikal approved this lane
directly 2026-12-22 17:11 PST.

## Proven in container

- `virtiofsd 1.10.0` extracted at
  `~/workspace/nk-tools/rootfs/usr/libexec/virtiofsd` spawns with
  `--sandbox=chroot --cache=auto` against `~/workspace/nk-share`,
  creates its vhost-user socket, SIGTERM exits 0. Wired through
  nk-stack config `[virtiofs] binary/shared_dir/socket` and the new
  `nk-stack virtiofs-smoke` command (spawn, wait socket, terminate,
  socket removed; missing binary fails closed).
- QEMU 8.2.2 accepts `-device vhost-user-fs-pci,chardev=char0,tag=hostshare`
  with `-object memory-backend-memfd,id=mem,size=2048M,share=on
  -numa node,memdev=mem` (shared backend is required; `qemu_argv`
  now emits it). Daemon log: `Client connected, servicing requests`
  then clean `Client disconnected, shutting down`.
- `lx-services/nk-boot/run-nk-win10.sh` with `NK_VIRTIOFS_SOCK` set
  boots NK with the share attached: 3,354 serial lines in 25s TCG
  before timeout kill, no device-config error. Unset = old shape.
- Guest REGF RuntimePath: `provision-regf` manifest
  `Software\Wine\Mono\RuntimePath = sz:Z:\wineprefix\share\wine\mono\wine-mono-9.0.0`
  writes 8,192-byte REGF hive; new `nk-stack read-regf` reads it
  back through the in-tree nk-registry reader
  (`Regf::parse`/`read_value`): exact string, 92 bytes UTF-16LE+NUL.
  Byte-exact round-trip also unit-tested.
- nk-stack tests 22/22 (was 19; +3: shared-memory argv, smoke
  fail-closed, REGF RuntimePath round-trip).

## Still unproven

- Guest-side virtio-fs mount (`Z:` inside NK): needs the guest
  virtio-win/WinFsp driver stack running, which needs a guest
  shell. NK logon blocker stands: credential path
  "Invalid access to memory location" dialog ends the session, no
  explorer/cmd. Exact stage reached with share attached: kernel
  booting, services spawning (serial), no logon.
- .NET app running inside NK from the share: blocked on the same
  logon stage. Host-side Mono launch + mediator-hive RuntimePath
  already proven by rope-launch (`8eaeb82`).
- Nothing PC-proven; Mikal is bare-metal tester.
