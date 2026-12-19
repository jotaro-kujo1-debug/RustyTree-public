# ReactOS / LiberNT / NekoNT — services/logon/UserManager patterns

Pattern only. ReactOS/LiberNT GPL, NekoNT GPL-3.0 (LiberNT parts own
headers): no code copied into RustyTree/NK/Wine private core.
Genuine Windows DLLs/services stay genuine; heart/NK truth, membrane
native. Sources: local INVENTORY.md/donors.json/HYBRID_ADR.md,
RBMM-TBAL.md, ARGON-LOGON.md; web 2026-12-14 ReactOS architecture,
LiberNT (ReactOS fork, Win11 target, smss/winlogon/services/explorer
equivalents), Microsoft services fundamentals.

## What donors actually have (and don't)
- ReactOS: NT5.2-target full OS: smss, winlogon+msgina (pre-Vista
  GINA, not LogonUI/credential providers), lsass, services.exe SCM,
  userinit, explorer. Winlogon starts services/lsass in ReactOS
  (pre-Vista shape); modern Windows: wininit starts services+lsass
  (session0), smss session1 starts csrss+winlogon. Do NOT copy
  ReactOS ordering into NK Tiny10 — genuine wininit/winlogon own it.
- LiberNT: ReactOS fork aiming Win11; same process-name architecture,
  modern hardware/drivers. No evidence of genuine UserManager/
  sihost/PSM (Win10 brokered WinRT) implementation. Pattern value:
  service DB/start ordering, SCM<->service pipe handshake, eventlog
  as SCM-hosted service, lsass-hosted SamSs/Netlogon, dependency
  groups, failure/restart actions — shapes only.
- NekoNT: Linux userspace SUD NT layer, LiberNT-derived DLL stand-ins,
  shared session, HWND->Wayland. No genuine services/logon/UserManager.
  Pattern value: one shared session authority in membrane, door
  answering in userspace, never duplicate session/logon state.

## Applicable patterns -> current blockers
1. NK Please-wait (eventlog 220 misses, lsapolicylookup 20,
   epmapper 64, svchost crashes): SCM-hosted EventLog + lsass-hosted
   SamSs shape says ports are created by their host process early;
   missing port = host died/starved/not-yet-started, not client bug.
   Diagnose host pid lifetime first (EventLog svchost, lsass thread
   creating lsapolicylookup), dependency order RpcSs->SamSs/UserManager,
   service start timeout vs TCG wall clock. No fabricated port.
2. Membrane UserManager 80070520 NO_SUCH_LOGON_SESSION: logon session
   (LUID, token AuthenticationId) != terminal session (1). ReactOS/
   LiberNT have no UserManager; modern chain winlogon->UMgrLogonUser
   ->USERMGR svchost->LsaLogonUser (RBMM-TBAL). Membrane must register
   a real logon session with UserManager (UMgrInformUserLogon with
   impersonation token SeTcb/SeImpersonate, already proven hr paths)
   before ef7f HamConnect; session=1 alone insufficient. Never
   fabricate ARSO/credentials/token.
3. Services: SCM is sole broker (clients never talk direct);
   dependency groups + DependOnService + start type in SYSTEM hive
   truth; shared svchost -k group = one crash kills group (netsvcs
   churn). Isolate crash pid/service, don't restart-loop blindly.
4. Session authority single-owner (NekoNT shared session): membrane
   session/logon state owned once (UserManager/wineserver), sihost/
   Explorer consume; NK/heart own theirs; Norns cache knowledge of
   chain, never logon authority.

## Reject
GINA/msgina, ReactOS winlogon ordering, LiberNT DLL replacement of
genuine, GPL code copy, fabricated logon/session/token success.
