# Parked from active wiring — userspace-only criterion

2026-12-25, Mikal approved after the argued keep/toss review:
drop these from ACTIVE wiring, park the code, delete nothing.
Heartbeat/weave beats stop spending effort here. Reopening any
line needs Mikal's explicit word.

Criterion, his words in substance: no waiting for a whole fresh
kernel to be built, no fresh kernel, no kernel module unless
confident it will not crash his PC — go for userspace work we
are confident in. A VM done right already proved itself on his
screen (GTX 1060 in guest, per-app windows on Olive), so the
non-VM purist road is the longest road for the least payoff.

## Parked from wiring (code stays in tree, labelled parked)

- NekoNT arms (per-app non-VM runtime arm and its wiring beats)
- Fresh NK kernel (jgarzik-nk as kernel, nk-stack boot/logon
  kernel path, stub WSL kernel, userspace-ntos)
- Kernel modules (barrer kernel-module and any new host/guest
  kernel-module work; existing signed/manager drivers untouched)
- Wabi / SoftWindows (wabi-twin, softwindows-patch, wabi-elf
  binaries stay out of public sync)
- Competing shell faces (openshell-wine face, extra shell
  presenters; XPlasma Olive is the one face, RetroBar/Open-Shell
  in guest is truth source, not a second visible bar)
- Duplicated donor suites (accel suites duplicated in tree,
  vendor-frankenstein duplicate, duplicated NK lib copies)

## Active wiring (userspace, confident)

Seat svc86–90 arbitration, LSW avgpu/linkproto, WingOS adopt,
guest agent, input kinds, NK userspace arms, .NET/PowerShell
bridges, catalog/clipboard, UE-V capture/apply, nested-WSL,
RetroBar seam, provider adapter
(`lx-services/provider-adapter/`): real provider records into
seat truth, one guest one owner, Olive buttons/pressed focus
from that truth, avgpu mirror frames.

Membrane discipline unchanged: established=false until real
EXE, real window, real input, non-black frame pixel-read on
his PC with his exact yes. Not driver-ready, not fully built.
