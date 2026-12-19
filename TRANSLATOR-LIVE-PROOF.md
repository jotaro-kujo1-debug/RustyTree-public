# Translator live proof — Wine 10.16 + authority arm in ntdll

Date: 2026-12-18. Neko local mode only. No guest, no ISO, no MS binaries.
Route (Mikal): single out parts NK does -> modules -> test modules vs
Tiny10 truth -> reap rewards. Authority modules = token/session/registry
(NK big three). Tiny10 truth values: session 1, integrity 16384,
TOKEN_USER required 44 (NK heart-backed verdict, Actions run 50267125663).

## Build
- Wine 10.16 tarball 32MB sha256 c5ed2742bff208c63b005bcfb91a2fc6cc49af6c6695bc8c0cf0fe6f4da60446
- configure --enable-win64, no X/freetype/sound/vulkan/wayland; mingw PE
- authority staticlib release 31MB archive; cargo test 10 passed
- patch: patches/wine-10.16-arm.patch (41 lines)
  - dlls/ntdll/unix/security.c NtQueryInformationToken default case
    (STATUS_NOT_IMPLEMENTED wake only) calls rustytree_arm_token_identity
  - dlls/ntdll/Makefile.in UNIX_LIBS += librustytree_authority.a -ldl -lm
  - authority/include/rustytree_arm.h copied into dlls/ntdll/unix/
- subset build -j2: 9m30s; ntdll.so 11MB with rustytree_arm_* symbols
- missing-piece iterations: nls (segfault without), rundll32/newdev,
  coml2/apisetschema, shell32 set; 46+ PE dlls built

## Live run (fresh prefix, headless, WINEDEBUG=-all)
token_probe.exe (authority/token_probe.c) exit 0:
  TokenSessionId status=0x00000000 session=1 ret=4        (Wine server)
  TokenIntegrityLevel status=0x00000000 rid=12288 ret=28  (Wine hardcoded semi-stub)
  rustytree-arm: wake=1 class=17 arm_status=0x00000000 session=1 integrity=16384 required=44
  TokenOrigin status=0xc0000002 ret=0                     (honest NOT_IMPLEMENTED)
  RustyTree token probe done

cmd exit 0:
  RustyTree
  Microsoft Windows 10.0.19045
whoami exit 0: HTCH-RUNTIME\root

## Honest labels
- Arm consulted inside live Wine ntdll.so and answered NK-truth numbers.
- Unknown token class still returns STATUS_NOT_IMPLEMENTED; arm does not
  invent semantics for TokenOrigin.
- TokenIntegrityLevel still Wine's hardcoded 12288 (half-working path,
  left alone per wake rule). Replacing it is a later module decision.
- Not NK heart-backed, not guest-backed. Neko local authority only.
- Next module test vs Tiny10 truth: registry arm in NtCreateKeyTransacted
  (STATUS_NOT_IMPLEMENTED in 10.16 registry.c) or access-check class.
