# LiberNT shell-open chain — winlogon -> userinit -> explorer

Pattern only. LiberNT GPL-3.0 (ReactOS-inherited files GPL-2.0+):
no code copied into RustyTree/NK/Wine. Checked 2026-12-14 against
github.com/MjRi999/LiberNT branch main-nt10 (tree listing + code
search counts/paths only; GitHub API rate-limited mid-check, so
file contents were not audited line-by-line).

## Verdict: same GINA core as ReactOS, modern skin on top

LiberNT targets Win11 (24H2) and adds dwm/, logonui/, explorer11/
directories ReactOS lacks, but the logon mechanism underneath is
still the ReactOS NT5.2 GINA chain:

- `dll/win32/msgina/msgina.c` present; `WlxActivateUserShell`
  found in msgina.c + `base/system/winlogon/sas.c` — the exact
  ReactOS HandleLogon -> WlxActivateUserShell path.
- `ICredentialProvider` code search: 0 hits. No credential
  providers.
- `UMgrLogonUser`: 0 hits. No UserManager.
- `TermSrvApi`: 0 hits. No TermService/WinStation session gate.
- `logonui.exe` string: only `base/system/logonui/logonui.rc`
  and taskmgr11 data — no evidence winlogon spawns a LogonUI
  process for credential collection. logonui/ (NT5design.c,
  NT6design.c) reads as a UI/design component, not the Win10
  LogonUI ALPC credential host. Unverified beyond search counts.
- `base/system/userinit/userinit.c` and `base/shell/explorer/`
  plus `base/shell/explorer11/` both present: userinit reads
  Shell (HKCU -> HKLM -> fallback) and spawns explorer, same as
  ReactOS card. Which explorer the Shell value names by default
  was not verified (rate limit).

## Chain (inherited, see REACTOS-SHELL-OPEN.md for detail)

winlogon loads msgina in-process -> AutoAdminLogon/DefaultUserName/
password (registry or LSA secret) -> LsaLogonUser -> user token ->
LoadUserProfileW + CreateUserEnvironment + winsta/desktop ACL ->
WlxActivateUserShell -> CreateProcessAsUserW(userinit,
WinSta0\Default) -> userinit StartShell -> explorer.

4 failure points: LsaLogonUser, profile load, desktop ACL,
CreateProcessAsUser(userinit). LiberNT adds none of the Win10
insertions (LogonUI ALPC, UserManager, ProfSvc, TermService, dwm
session teardown) to the logon path, even though a dwm/ exists.

## Why this matters for NK

- LiberNT does NOT show how genuine Win10 gets past the current
  NK gate. NK logon9 already proved the part LiberNT/ReactOS
  share (autologon values read, submit attempted); the unproven
  part is downstream Win10-only machinery LiberNT doesn't have.
- It confirms the minimal-chain order as diagnostic checklist:
  token creation first, profile hive second, desktop/session
  third, userinit spawn fourth. TermSrvApi stays secondary —
  two independent NT reimplementations open a shell without it.
- Do not import LiberNT ordering or its logonui/dwm/explorer11
  shapes as Win10 truth; genuine Tiny10 winlogon/LogonUI own the
  chain in NK. Pattern value is only the failure-point order.

## Reject

GINA/msgina replacement, LiberNT DLL/shell replacement of genuine,
GPL code copy, treating explorer11/logonui presence as proof of a
Win10-style credential chain, fabricated token/profile/session.

## Sources

- https://github.com/MjRi999/LiberNT (main-nt10 tree + code search,
  2026-12-14; counts quoted above)
- https://www.phoronix.com/news/LiberNT
- Local: REACTOS-SHELL-OPEN.md, REACTOS-LIBERNT-NEKONT-LOGON.md,
  NK logon8/logon9 RESULT.md
