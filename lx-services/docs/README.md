# RustyTree operator guide — plain words

This is the guide for the person running RustyTree on their own PC.
Every technical word is explained the first time it appears.
If a word here is not explained, that is a bug in this guide.

## The one-sentence version

Windows runs in a box we control, Linux stays boss underneath, and
when Windows needs an answer — a registry value, a file, a window,
the graphics card — it asks Linux directly over a shared strip of
memory instead of pretending to be a whole separate computer.

## The pieces, in plain words

- **Pod** — a container (a sealed box for programs) that runs QEMU.
  QEMU is the program that pretends to be a PC. Windows runs inside
  that pretend PC. Our pod is written by us, in `pod/rustytree-pod/`.
  Every setting is a line in a file you can read. Nothing recreates
  itself behind your back.
- **Seat** — a normal Linux program (`lx-direct seat`) that holds
  the real answers: the registry (Windows' settings database), the
  event table (named signals programs wait on), the session (who is
  logged in). Windows asks, the seat answers. The seat is the brain.
- **Ring** — a shared strip of memory both sides can see. Windows
  writes a question in a slot, Linux writes the answer in another
  slot. No network, no copying through cables. One round trip was
  measured at about 1.4 microseconds on the host — a microsecond is
  a millionth of a second.
- **LXCore** — the part of Windows that normally lets Linux programs
  run inside Windows. We flipped it: Windows inside our pod thinks
  the Linux host outside is its LXCore. It asks the host questions
  the way it would ask its own subsystem, and Linux — which actually
  knows everything, because it owns the machine — answers.
- **Guest driver** (`RustyTreeLX.sys`) — a small program that loads
  inside Windows (the guest) and carries questions from Windows
  programs to the ring. A `.sys` file is a Windows kernel driver:
  code that runs with full power inside Windows. Ours only forwards
  questions and reports honestly when there is no ring.
- **Junctions** — folder shortcuts inside Windows that point
  Documents, Desktop, Pictures and the rest at the one real profile
  folder on the Linux side. One copy of your files, seen from both
  sides. Nothing is deleted; old folders are renamed, and there is
  an undo script.
- **Guard** — a check in the pod start script that refuses to
  install Windows over a disk that already has Windows on it.
  A fresh install needs you to type FRESH yourself, and a backup
  runs first automatically.
- **Membrane** — our word for "proven in the test container, not
  yet proven on the real PC." Membrane proof is real code running
  real tests, but it is not the same as it working on your machine.
  Anything labeled membrane still owes a PC test.
- **Fail closed** — when something is wrong or unknown, the answer
  is "no," plainly, instead of a guess. A refused question is safe.
  A faked answer breaks things later in ways nobody can trace.

## What you see on screen

- Host launch page: `http://127.0.0.1:18766/` — one button starts
  the seat first, checks the ring, then opens the pod page.
  `127.0.0.1` means "this computer only." Nothing here is reachable
  from your network. Nothing binds `0.0.0.0` (that would mean
  "every network," and it is banned on your PC).
- Pod page: `http://127.0.0.1:18765/` — black page, Luna Olive
  buttons: Check, Start, Stop, Backup, Restore, Logs, Fresh
  install, plus Windows app buttons once Windows answers.
- Windows screen: `http://127.0.0.1:8007/` — the pretend PC's
  monitor in your browser.
- Remote Desktop (RDP, Windows' own remote screen protocol):
  `127.0.0.1:8005` — how single Windows apps appear as their own
  windows on your Linux desktop for now.

Old numbers 8765 and 9527 belong to dead experiments. If anything
tells you to use them, it is stale.

## The rules that protect you

1. The disk file is never truncated, resized, or recreated by any
   script. Fresh install over an existing disk is refused unless
   you type FRESH, and a backup runs first.
2. Start the seat before the pod. Never restart the seat while the
   pod runs — the ring file would change under Windows' feet and
   fault the pretend device. The launch page refuses this for you.
3. Unknown questions get refused, not guessed. Anti-cheat kernel
   drivers are blocked by design — they must not work here, and
   nothing fakes answers for them.
4. Your profile is one copy. Junctions point at it; they never
   delete. The undo script puts the old folders back.
5. Everything is loopback only (`127.0.0.1`). If a page or tool
   wants a network address, stop and ask.

## Where things live

| Thing | Place |
|---|---|
| Seat + ring code | `lx-direct/` |
| Service prototypes | `lx-services/` (this folder is `lx-services/docs/`) |
| Pod (QEMU box) | `pod/rustytree-pod/` |
| Pod page | `pod/rustytree-pod/gui/` |
| One-button launch | `guest-package/host-launch/` |
| Guest driver package | `guest-package/RustyTree-Guest.zip` |
| Windows disk | `~/.local/share/rustytree-pod/storage/data.img` |
| Ring file | `~/.local/share/rustytree/root/session/lx-ring.bin` |
| Your one profile | `~/.local/share/rustytree/root/users/mikal` |

## The other two pages

- [SERVICE-MAP.md](SERVICE-MAP.md) — every question number Windows
  can ask the seat, what each one does, and which are live versus
  still prototypes.
- [ERRORS-AND-TEST-ORDER.md](ERRORS-AND-TEST-ORDER.md) — what each
  error code means in plain words, and the exact order to test on
  the PC, safest first.
