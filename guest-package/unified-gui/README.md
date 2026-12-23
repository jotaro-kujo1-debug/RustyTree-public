# RustyTree unified GUI

One page for everything: seat, pod, apps, GPU, files, status.
Black page, Luna Olive, big buttons, plain words.

Open it:

```bash
bash guest-package/unified-gui/launch.sh
```

That opens `http://127.0.0.1:18767/` in Brave. Loopback only —
nothing on this page is reachable from the network.

KDE menu icon:

```bash
cp guest-package/unified-gui/rustytree.desktop ~/.local/share/applications/
```

What the buttons do — every one shells an existing launcher or
probe; this page adds no second logic path:

- **Seat status / Restart seat** — `guest-package/host-launch/launch.sh`.
  Restart is refused while the pod runs, because truncating the ring
  under QEMU would fault the guest device.
- **Start everything** — seat first, ring check, then pod controls.
  Windows itself boots from the pod controls Start button, so the
  disk guard stays in the loop.
- **Pod controls / Windows screen** — links to 18765 and 8007.
  RDP is 127.0.0.1:8005.
- **List apps** — the app set and whether the bridge is built.
  Launch buttons live in the pod controls once Windows answers.
- **Check GPU** — `lx-services/gpu-probe/gpu-probe.sh`, read-only.
- **List profile** — the one profile folder
  (`~/.local/share/rustytree/root/users/mikal`, override
  `RT_PROFILE_DIR`). One copy; junctions point into it.
- **Check everything** — seat, ring, pod, ports, profile, plain words.

Honest limits: membrane. Page serving and buttons are tested in the
container; Brave, KDE icon click, and a real Windows boot behind the
buttons are PC proof, still owed.
