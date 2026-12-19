# ntlinux chart → RustyTree actual execution pipeline

Donor: nikitasadoviy-wq/ntlinux @ aed600f, GPL-3.0, pattern only,
no code copied. ntlinux = ntinspect static PE/.sys analysis; it
explicitly does not execute drivers. RustyTree keeps that fence and
adds the execution half ntlinux does not have: classify → doors →
membrane/heart → genuine pixels/input. No driver execution, ever,
on host. Kernel-driver classification core stays private.

## Pipeline chart

| # | ntlinux stage (static) | RustyTree stage (actual) | Mechanism | Verified evidence |
|---|---|---|---|---|
| 1 | PE parse MZ/PE/COFF | same, parse-only | `pe_evidence.parse_pe_evidence`, `executed=False` enforced | genuine charmap 198656 B sha256 fbeabc298ecdea38… valid, executed False |
| 2 | sections | sections + MUI satellite truth | ntdll/resource.c MUI fallback 695ebae | unmerged genuine charmap/fontview/cleanmgr/dxdiag/winver real pixels |
| 3 | imports/IAT | imports → door discovery | `discover_doors`: refuse / forward_heart_truth / unknown_wake_heart / membrane_candidate; strings hint-only | charmap 251 APIs: 19 membrane, 5 heart-truth, 227 unknown-wake-heart |
| 4 | exports | provided doors | exports = doors module provides | ndis.sys 276 exports parsed, never loaded |
| 5 | relocations | loader relocs membrane | Wine PE loader native x86_64 | genuine DLLs run native CPU, no emulation of app code |
| 6 | strings | hint only, never classify | `hint_only=True` enforced validate | charmap 1678 strings, 0 doors from strings |
| 7 | driver profile (.sys, native subsystem, kernel imports, DriverEntry) | classification gate | `classify_evidence`: kernel_driver → blocked_private_review, heart not woken | ndis.sys 244006 B subsystem1 ntoskrnl import → blocked_private_review, executed False |
| 8 | NT ABI / imported NT APIs | NT door categories | api_category: com_heart, registry_heart, sync, window_ui… never-guess security/license/kernel refuse | sihost.exe 127 APIs: com_heart → user_mode_heart_truth |
| 9 | .pdata runtime functions | unwind/exception truth | runtime_functions parsed | sihost 511, charmap 199, ndis 572 |
| 10 | Capstone CALL/IAT analysis | bounded CALL scan E8 + FF/2 IAT | calls mapped runtime function + imported API | charmap 1891 calls, sihost 1584, ndis 399 |
| 11 | dependency closure (their pipeline) | BFS closure, missing named not invented, cycles recorded, depth20/fanout40 refuse | `dependency_closure` | charmap closure missing named ADVAPI32/KERNEL32/… until membrane serves them |
| 12 | — (ntlinux stops: analysis only) | **classification decision** | user_mode_membrane / user_mode_heart_truth / never_guess blocked / network_anti_cheat blocked / kernel_driver blocked_private_review | anti-cheat + license + kernel doors refused, no fake signals |
| 13 | — | **heart truth capture** | Tiny10 epoch manifest, registry_truth read-only, shadow verify, manifest serve membrane-local, re-pause warm | epoch 64e3f1214145da82 boot boot-18f0f903325bd870-914-1 LTSC19044; HelpPane/AAM/shell/UserManager truth served, winroot digest unchanged, audit clean |
| 14 | — | **membrane execution** | Wine fork genuine DLLs, combase AF_UNIX membraned knock, app thread blocks, heart wakes, TruthAtEpoch, stub serve, retry registry once | charmap knock 2354 ms blocked 1-color → wake → glyph grid 4691 colors/245305 nonblack, input clickid103 alive |
| 15 | — | **brokered WinRT doors** | RoRegisterActivationFactories → COM local-server class object; client RoGetActivationFactory ActivationType=1 | UserManager service RUNNING, client statics hr=0 QI hr=0 (client12); sihost still failfast 80270234 slot6 hr80a20105 |
| 16 | — | **present / pixels** | avgpu D3D11→Vulkan/Wayland; GDI winewayland sway grim pixel-read | EventViewer homepage 6816 colors, perfmon home.htm 714903 px/9089 colors, netplwiz 182958 px, charmap 245663 nonblack |
| 17 | — | **input** | input-helper BM_CLICK/clickid/keyboard/lvinfo | charmap/EventViewer/perfmon/netplwiz input delivered alive |
| 18 | — | **Norn control plane** | truth log/replay/verifier/simulator/planner/executor, pacer outside brain inside, VMRuntime facade, recorder crystallization | `norn_control.py` + 7/7 tests; sim/manual evidence refused at real gate |

## Execution decision flow

```
PE bytes (user-provided, hash recorded)
  -> parse-only evidence (executed=False)
  -> classify
       kernel_driver / anti_cheat / never_guess -> BLOCKED, no load, no stub, no fake
       user_mode_membrane -> membrane candidate doors
       user_mode_heart_truth -> wake heart, TruthAtEpoch, serve membrane-local, re-pause
       unknown -> block synchronously, wake heart, never guess
  -> dependency closure (missing named, cycles recorded)
  -> membrane Wine genuine DLLs native CPU, main Linux shell Wayland
  -> present pixels + input proof, mode label membrane-only vs heart-backed
```

## Exact current blockers (not chart success)

- Calculator: AAM ActivateApplication not reached; sihost failfast
  80270234 after UserManager statics slot6 hr=80a20105; present_count=0.
- Explorer shell: genuine rt-explorer alive 15 s, no windows,
  distinct=1 nonblack=0; taskbar/start/icons not reached.
- OSK: tabskb service query S_OK+null-out E_FAIL; 654-color error
  dialog; keyboard pixels/input not reached.
- Vsock/KVM/ntsync: no devices container; TCP/SLIRP fallback only.
