# userspace-ntos desktop boot attempt 2026-12-20

Label: membrane, NOT READY. No PC instruction. Container only, TCG (no /dev/kvm).

## What ran (Mikal explicit yes)
- Incremental pull: e70f0142a -> b56165b75 (42 commits), rust-micro f0a3f4f.
- Pinned LiberNT release fetched+verified by upstream script (231M archive,
  nt10.0-043-2555-g8e478a22a1e), source-built ntdll export gate:
  1991 required names, 0 missing.
- Pinned ReactOS compile inputs (6 files, ref 6d8a5fa) fetched sparse;
  upstream CI does same, README omits it.
- Build PASS: disk.img 1120 MiB, framebuffer 1024x768, persistence tail 96 MiB.
  Image carries mesa_gallium.dll + vulkan_lvp.dll (Lavapipe) already.
- Boot: BOOT_TIMEOUT_SECONDS=1800, QEMU 8.2.2 TCG 4 vCPU 3072M, monitor
  screendump every 30s (55 frames).

## Result
- RC=124 timeout at 1800s host. Guest census t_ms=1998889, events=71119,
  still progressing, 0 provider-bugcheck.
- 136 PASS / 2 FAIL executive checks in log. FAIL:
  exec_mounted_volume_canonical_font_read,
  exec_mounted_volume_section_page_after_file_close.
- Pixel proof: wallpaper + cursor + "LiberNT is starting up..." painted
  (docs/proof/userspace-ntos-starting.png, sha256
  8834b997967299a1e4d0f775684a12afb3e4c33434022215163f50f212ca86e6).
- NOT proven: Explorer seal, icons/taskbar/Start interaction, reboot
  persistence, Wine arm in same root. Upstream KVM seal ~510s guest;
  TCG here is far slower per guest second. KVM host is the unblocker,
  not more TCG time alone (3600s bound exists, untested).

## Main-root verdict
Not main root yet. Gate unchanged: Explorer/icons/taskbar/Start +
reboot persistence + Wine plugged same prefix/session/profile/registry +
Vulkan/LiberNT/shell/menu acceptance same run windowed. Any leg missing
= NOT READY, no test instruction.

Next wire: KVM-capable run (CI native-kvm-smoke shape or PC later with
Mikal go), interaction script Start/search/cmd, two-boot same disk.
