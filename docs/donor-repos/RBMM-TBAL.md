# rbmm TBAL donor evaluation — login / sihost pattern

Source: github.com/rbmm/tbal (8 stars, no license, README article
+ screenshots, updated 2025-01-09). Pattern only, no code copied.
TBAL = Trust Boot Auto Logon, i.e. Winlogon Automatic Restart
Sign-On (ARSO) speculative autologon.

## Mechanism (from README)
- If a user was active at shutdown/reboot, session data is saved;
  next boot, while LogonUI shows on Winlogon desktop, winlogon
  speculatively logs that user on the Default desktop
  (userinit -> explorer already running, session != 0), then locks.
- Entering same user credentials = unlock of ready session
  (instant); different user = full logon, speculative session
  remains hanging (memory + secrets).
- Chain: winlogon -> UMgrLogonUser (usermgrcli) -> RPC/ALPC to
  USERMGR.DLL in svchost -> LsaLogonUser -> msv1_0
  LsaApLogonUserEx2 (NTLM session, S-1-5-64-10 in token).
- Registry: SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon
  autologon values; CleanupAutoLogonCredentials removes them;
  msv1_0 MsvpGetTbalCredentials /
  MsvpGetTbalPrimaryCredentialsFromSecret; lsass
  LsapArsoNotifyUserLogon / UpdateARSOSid / g_ArsoSid.
- Screenshots name: DefaultPassword, ForceAutoLockOnLogon,
  AllowCustomSSPsAPs, MspProvisionTbal, STATUS_INSUFFICIENT_LOGON_INFO.

## Fit for RustyTree
- NK autologon door: check whether Tiny10 image state is ARSO
  speculative (explorer already in locked session, unlock path)
  vs classic AutoAdminLogon; absence of saved session data /
  ARSO secret / ForceAutoLock explains LogonUI presenting with
  no userinit/explorer. Inspect Winlogon key + ARSO values in
  image hive read-only before assuming credential failure.
- Membrane sihost/UserManager: winlogon->UMgrLogonUser->USERMGR
  chain is the same UserManager path already proven RUNNING;
  sihost lifetime services publish per logon session, so locked
  speculative session vs unlock changes which session sihost
  binds. Check session id in QS probes.
- Norn learning: speculative session = prefetch pattern; Norns
  may pre-warm membrane doors for predicted user/app, but
  authority/identity only on unlock/logon proof (door_identity).
- Reject: utilman replacement, lsass hooking, credential
  unprotect code — research technique, not product path; no
  license. Never fabricate autologon credentials/secrets.
