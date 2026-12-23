# RustyTree host one-click launch

Plain words: one button starts things in the right order.

1. **Seat first** — `lx-direct seat` on the ring file
   (`~/.local/share/rustytree/root/session/lx-ring.bin`). The seat is
   the NK brain answering registry/event questions over the ring.
2. **Ring check** — file present, at least 69,632 bytes. Pod start
   extends it to 1M for the ivshmem device, content preserved.
3. **Pod GUI** — opens `pod/rustytree-pod/gui/launch.sh`
   (http://127.0.0.1:18765/). Press Start there to boot Windows; the
   disk guard stays in the loop.

**Seat restart is refused while the pod runs.** Restarting truncates
the ring file under QEMU's mapping and faults the guest device. Stop
the pod first.

## Use

```bash
bash guest-package/host-launch/launch.sh          # seat + ring + pod GUI
bash guest-package/host-launch/launch.sh status
python3 guest-package/host-launch/server.py       # page at 127.0.0.1:18766
```

Loopback only, nothing binds 0.0.0.0. Glue only: reuses the existing
seat binary and pod GUI launch; edits neither `pod/` nor `lx-direct/`.

Membrane: tested in container (syntax, status, seat start + ring,
restart refusal, page serve). PC proof pending: real pod boot with
seat answering a guest.
