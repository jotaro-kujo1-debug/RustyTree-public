# RustyTree Pod GUI — buttons, not terminals

Black page, Luna Olive, big text, big buttons. Loopback only:
`http://127.0.0.1:18765/` (fixed port, no LAN, no login beyond loopback).

Launch, one command:

```bash
bash pod/rustytree-pod/gui/launch.sh
```

Or install the KDE launcher once, then click it like any app:

```bash
cp pod/rustytree-pod/gui/rustytree-pod.desktop ~/.local/share/applications/
```

Buttons: Check, Start, Stop, Backup, Restore, Logs, plus Fresh install.
Every button runs `pod.sh`; the guard rules are unchanged. Fresh install
over an existing disk is refused unless FRESH is typed in the page, and a
backup runs first automatically. Refusals show as plain sentences.

Status panel shows disk state, marker, container state, screen link
(`http://127.0.0.1:8007/`), RDP port 8005, and last backup.

Proof: `bash pod/rustytree-pod/gui/test-gui.sh` (dummy storage, membrane).
