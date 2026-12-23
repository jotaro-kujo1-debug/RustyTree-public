# nk-logon — NK logon arm (Winlogon autologon)

Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
root/session/shell/profile. NK reached a rendered LogonUI frame,
then winlogon died on a NOACCESS-class error in the credential
path and the interactive session ended
(`lx-services/nk-boot/LOGON-ATTEMPT.md`). This arm routes around
the credential UI into the one session. Arm off NK; NK upstream
untouched; glue only.

## What it does

Plan + applier for the exact Winlogon autologon set
(Microsoft Learn "MSGina.dll Features", Automatic Logon;
support article 324737):

```text
HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon
  AutoAdminLogon    REG_SZ "1"
  DefaultUserName   REG_SZ <user>
  DefaultDomainName REG_SZ <domain or local computer name>
  AutoLogonCount    REG_DWORD <n>   only with --count
  ForceAutoLogon    REG_SZ "1"      only with --force
  DefaultPassword   DELETE / must be absent
```

The password is never accepted, stored, rendered, or logged by
this crate. The only credential input is the reference
`--secret-ref lsa:DefaultPassword`, asserting the guest-side
applier stores the password as the LSA secret `DefaultPassword`
via `LsaStorePrivateData` (Sysinternals Autologon pattern).
Microsoft: with the LSA secret, do not provide a Winlogon
`DefaultPassword` entry. A `--password` flag is refused without
echoing its value. Missing user/domain/secret reference fails
closed.

`AutoLogonCount`: omitted = every logoff/restart; `n >= 1` =
that many, decremented per restart, at 0 Windows deletes the
count and sets `AutoAdminLogon=0`; `--count 0` is refused.
`ForceAutoLogon` (immediate re-logon after logoff) is opt-in
only and labeled with a warning; `IgnoreShiftOverride` is
never set, so the Shift-key bypass stays as the escape hatch.

Single-session guard: target session must be >= 1 (no session-0
fallback). Any already-existing interactive session — duplicate
or second — refuses the plan.

## Seam, exact

Values live in the **SOFTWARE hive** (fragment path
`Microsoft\Windows NT\CurrentVersion\Winlogon`). NK's boot
`\NK\OVERLAY` manifest applies to `\Registry\Machine\System`
only (donor `fixtures/registry-overlay.txt`) and cannot carry
them; `--target nk-overlay` is refused with that reason.

The applier writes a real REGF v1.5 SOFTWARE-hive fragment with
the vendored nk-registry writer (`save::save`, same as nk-stack
`provision-regf`) and reads every value back, confirming
`DefaultPassword` absent, before returning bytes. It also emits
a manifest in nk-stack `provision-regf` key=value format.
Stage order: fragment merge + LSA secret happen guest-side
before first winlogon start. The rope now asks for this arm
pre-launch over seat svc82 (membrane loopback, stub NK
answerer in this crate reusing plan() validation, ordered
validate/fragment/merge/lsa-secret-ref/delete-defaultpassword/
session-arm, reverse unwind); that asks, it does not apply —
guest merge before first winlogon start is still owed.

## Logoff verb (seat svc83)

Relevance, plain: a real Windows Start Menu Log Off ends the
user's session through the logon authority (winlogon), it
does not spawn a program; wiring the shell's LOG OFF row to
this arm instead of a dead intent-only row moves RustyTree
toward one real session lifecycle on Linux. The logoff verb
(`LogoffConfig` / `encode_logoff_request` /
`StubNkLogonArm::logoff`, seat svc83 in vmci-seat, same stub
state svc82 arms) is session+user bound: it must name the
one armed interactive session (>= 1, no session-0 fallback)
and the user that session was armed for; no armed session,
wrong session, or wrong user refuses whole and changes
nothing. `force` is ExitWindowsEx EWX_FORCE shape, opt-in
only, labeled, never widens who may log off. Ordered steps
validate -> logoff-session -> disarm-session; a successful
stub logoff disarms the session so the next logon arm may
create it again (Winlogon autologon values + LSA-secret
reference persist across logoff, re-merge idempotent, exactly
as on Windows; armed ForceAutoLogon warns the logoff
immediately re-logons). No password field exists; one on the
wire is refused un-echoed. `established` stays false even
when the stub accepts -- `logged_off` is the stub signal,
no NK guest session is ended here. CLI `nk-logon logoff
--session <n> --user <u> [--force]` validates/renders the
request only (sends nothing); the seat call is vmci-seat's
`seat-session logoff`, driven by dwm-top menu-launch.sh
--logoff (RT_LOGOFF=1 confirm panel).

## Shutdown verb (seat svc84)

Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
root/session/shell/profile. A real Windows Start Menu Shut
Down ends the session through the logon authority
(winlogon), it does not spawn a program and it is not a
host poweroff; wiring the shell's SHUT DOWN row to this arm
instead of a dead intent-only row completes the menu's
session lifecycle (logon arm svc82, logoff svc83, shutdown
svc84) and moves RustyTree toward one real session
lifecycle on Linux. The shutdown verb (`ShutdownConfig` /
`encode_shutdown_request` / `StubNkLogonArm::shutdown`,
seat svc84 in vmci-seat, same stub state svc82 arms)
mirrors logoff exactly: session+user bound to the one armed
interactive session (>= 1, no session-0 fallback) and its
user; no armed session, wrong session, or wrong user
refuses whole and changes nothing. `force` is
ExitWindowsEx EWX_SHUTDOWN|EWX_FORCE shape, opt-in only,
labeled, never widens who may shut down. Ordered steps
validate -> shutdown-session -> disarm-session; a
successful stub shutdown disarms the session so the next
logon arm (next boot) may create it again (Winlogon
autologon values + LSA-secret reference persist across
shutdown, exactly as on Windows; armed ForceAutoLogon
warns the autologon values persist into the next boot).
Logoff and shutdown are lifecycle-exclusive: whichever
runs first disarms, the second refuses no-session-armed.
No password field exists; one on the wire is refused
un-echoed. `established` stays false even when the stub
accepts -- `shut_down` is the stub signal, no NK guest
session is shut down here and nothing is powered off.
CLI `nk-logon shutdown --session <n> --user <u> [--force]`
validates/renders the request only (sends nothing, powers
nothing off); the seat call is vmci-seat's `seat-session
shutdown`, driven by dwm-top menu-launch.sh --shutdown
(RT_SHUTDOWN=1 confirm panel). Without RT_SHUTDOWN=1 the
SHUT DOWN row keeps intent-only behavior, never spawns
even if conf-mapped.

## Run

```text
cargo run --offline -- plan --user mikal --domain RUSTYTREE \
  --secret-ref lsa:DefaultPassword \
  --manifest-out /tmp/nk-logon.manifest \
  --hive-out /tmp/nk-logon-software-fragment.hiv
```

## Honest state: membrane, container only

Proven 2026-12-23: `cargo test --offline` 23/23 (18 unit + 5
CLI, incl. svc82 wire round-trip, plaintext field refused
un-echoed, stub arm success/second-session refusal, bad
target refusal, reverse unwind: exact keys, count/force opt-in, missing user/domain/secret
fail-closed, count 0 / session 0 refused, duplicate/second
session refused, nk-overlay target refused, REGF fragment
read-back with no DefaultPassword, plaintext `--password`
rejected and never echoed; logoff verb: wire round-trip +
plaintext refused, arm -> logoff -> re-arm -> logoff
lifecycle with established=false throughout, wrong
session/user/session-0 refusals changing nothing, force
labeled, ForceAutoLogon relogon warning, CLI logoff request
validation; shutdown verb: wire round-trip + plaintext
refused, arm -> shutdown -> re-arm -> shutdown lifecycle
with established=false throughout and nothing powered off,
wrong session/user/session-0 refusals changing nothing,
force labeled, ForceAutoLogon next-boot warning, CLI
shutdown request validation). Real CLI run wrote an 8192-byte
REGF fragment; the emitted manifest fed through the existing
`nk-stack provision-regf` also wrote 8192 bytes of verified
REGF.

NOT proven: NK guest autologon (needs an overlay boot with the
fragment merged into a real SOFTWARE hive + LSA secret stored,
reaching userinit/explorer), LSA secret storage under NK,
NK guest logoff/shutdown (guest C answerer now speaks
svc83/svc84 in the same recorded svc82 state, membrane
harness + cross-impl E2E established=false; winlogon
session teardown unproven, guest run unproven),
anything on a PC/VM. Mikal is the bare-metal tester. No driver
is ready to test from this lane; RustyTree is not fully built.

Sources (searched 2026-12-23, tvly absent in container,
browser.search, Microsoft primary first):
- https://learn.microsoft.com/en-us/windows/win32/secauthn/msgina-dll-features?redirectedfrom=MSDN
  — AutoAdminLogon/AutoLogonCount/DefaultUserName/
  DefaultDomainName, LSA-secret vs plaintext DefaultPassword,
  count decrement/exhaustion. Confidence high.
- https://support.microsoft.com/nb-no/kb/324737
  — no DefaultPassword flips AutoAdminLogon to 0; Sysinternals
  Autologon stores LSA secret; logon banner blocks autologon.
  Confidence high.
- LSA secret name `DefaultPassword`: corroborated by Microsoft
  Scripting Blog LSA-secrets listing
  (https://devblogs.microsoft.com/scripting/use-powershell-to-decrypt-lsa-secrets-from-the-registry/).
  Confidence high.
- AutoLogonCount REG_DWORD / ForceAutoLogon REG_SZ types:
  secondary sources only (Microsoft table implies REG_SZ);
  REG_DWORD for the count matches setup/netplwiz practice.
  Confidence medium — verify against a real hive at guest
  proof time. Unresolved: whether NK's lsass/winlogon reads
  the LSA secret at all (guest boot decides).
