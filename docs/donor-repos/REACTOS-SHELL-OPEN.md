# ReactOS shell-open chain — winlogon -> userinit -> explorer

Pattern only. ReactOS GPL: no code copied into RustyTree/NK/Wine.
Relevance: NK Tiny10 logon gate — autologon submit proven attempted
(logon9), downstream token/profile/TermSrvApi unproven, no
userinit/explorer yet. ReactOS shows the minimal NT chain that must
complete; it does NOT show the Win10 chain (see differences).

## How ReactOS opens its shell (NT5.2 / GINA shape)

1. winlogon.exe (`base/system/winlogon/`) loads msgina.dll in-process.
   No separate LogonUI process, no credential providers, no dwm,
   no TermService/WinStation session creation, no UserManager.
2. SAS/autologon: msgina `GetRegistrySettings` reads
   HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon
   AutoAdminLogon/DefaultUserName/DefaultDomainName, password from
   registry or LSA secret (`GetLsaDefaultPassword`).
3. msgina `DoLoginTasks` -> `ConnectToLsa` (LsaRegisterLogonProcess)
   -> `MyLogonUser` -> LsaLogonUser (MSV1_0 interactive) -> user
   primary token in GINA context. Authentication failure stops here;
   no token, no shell. This is the exact downstream question in NK.
4. winlogon `sas.c` HandleLogon: LoadUserProfileW(UserToken),
   CreateUserEnvironment, AllowAccessOnSession (winsta+desktop ACL
   for the logon SID), then `WlxActivateUserShell`.
   Profile load failure / desktop ACL failure = no shell, even with
   a valid token.
5. msgina `WlxActivateUserShell` reads Winlogon\Userinit
   (default `%SystemRoot%\system32\userinit.exe`, comma list),
   expands env, `WlxStartApplication` ->
   CreateProcessAsUserW(UserToken, ..., lpDesktop=WinSta0\Default,
   CREATE_UNICODE_ENVIRONMENT, pEnvironment).
   Token + desktop name + environment are the three inputs; plain
   CreateProcess would run userinit as SYSTEM.
6. userinit.exe (`base/system/userinit/userinit.c`) wWinMain:
   SetUserSettings (colors/wallpaper/UpdatePerUserSystemParameters),
   NotifyLogon (CMP_Report_LogOn), StartShell.
7. userinit `StartShell`: SafeBoot alternate shell check, then
   GetShell(HKCU Winlogon\Shell) -> try; GetShell(HKLM) -> try;
   fallback `%SystemRoot%\explorer.exe` (cmd.exe if CONSOLE boot).
   `StartProcess` = CreateProcessW, inherits userinit's user token,
   SW_SHOWNORMAL. Explorer opens because userinit already runs as
   the user on the right desktop — explorer itself does no logon.
8. Registry defaults (hivesft.inf): Shell=`%SystemRoot%\explorer.exe`,
   Userinit=`%SystemRoot%\system32\userinit.exe`,
   AutoAdminLogon=1, DefaultUserName=Administrator (install-time).

## Why ReactOS shell opens and NK Tiny10 does not (yet)

ReactOS chain has 4 failure points: LsaLogonUser, LoadUserProfile,
desktop ACL, CreateProcessAsUser(userinit). Win10/NK chain inserts
before/around those: LogonUI credential provider serialization,
winlogon<->LogonUI ALPC, UserManager (UMgrLogonUser), ProfSvc,
TermService WinStation session creation (TermSrvApi port never
created in NK), dwm session teardown (fixed logon8), sihost.
NK logon9 proved submit reaches DefaultPassword read + user SID
access-check; unproven: LsaLogonUser result/token creation,
profile hive load (winlogon user-SID profile key miss 0xc0000034),
TermSrvApi session gate. ReactOS order says check token first,
profile second, session/desktop third — TermService is Win10-only
insertion, not in the minimal chain.

## Applicable to RustyTree

- Diagnostic checklist for NK next boot, in ReactOS order:
  (1) lsass LsaLogonUser status + token object creation for user SID;
  (2) LoadUserProfile/ProfSvc result, NTUSER.DAT hive load;
  (3) winsta/desktop ACL grant to logon SID;
  (4) CreateProcessAsUser userinit spawn (ps-spawn userinit = proof).
  First missing step is the gate; do not skip to explorer.
- Membrane: same order — genuine userinit only opens explorer if it
  runs with real user token + loaded HKCU + WinSta0\Default desktop.
  Shell registry value alone proves nothing (NK served-door already
  returned explorer.exe; no process followed).
- Norns cache the chain shape/knowledge, never logon authority,
  token, or session state.

## Reject

GINA/msgina replacement, ReactOS winlogon ordering (it starts
lsass/services; Win10 wininit does), GPL code copy, fabricated
token/profile/session success, bypassing LsaLogonUser to spawn
explorer directly as SYSTEM and calling it logon.

## Sources

- https://doxygen.reactos.org/d5/d1d/sas_8c_source.html
- https://doxygen.reactos.org/dc/d1e/msgina_8c.html
- https://doxygen.reactos.org/dd/d92/userinit_8c.html
- https://learn.microsoft.com/en-us/windows/win32/api/winwlx/nf-winwlx-wlxloggedoutsas
- Local: REACTOS-LIBERNT-NEKONT-LOGON.md, NK logon8/logon9 RESULT.md
