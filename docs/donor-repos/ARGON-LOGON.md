# Argon logon deep dive — autologon pattern

Sources: argonsys.com/microsoft-cloud/library/deep-dive-logging-on-to-windows/
(Steve Syfuhs ITOps talk), Microsoft credential provider technical
reference, Microsoft autologon support article. Pattern only.

## Logon chain
winlogon.exe coordinates; LogonUI.exe displays credential
providers (password/Hello/PIN/FIDO); credentials pass to
lsass.exe (LsaLogonUser over LPC/ALPC, via USERMGR in modern
builds per TBAL card). Lsass Negotiate auth package: cached
logon checked first (NTLM supports cached, hash compared to
local cache, password not sent to DC), Kerberos online logon
in background (AS_REQ, TGT, NT token creation). Winlogon then
loads profile, creates WinSta0 desktops (Winlogon/Default/
ScreenSaver), runs Userinit value (userinit.exe), which starts
explorer.exe shell.

## Autologon pattern
Two distinct mechanisms, do not conflate:
1. Classic AutoAdminLogon: HKLM\SOFTWARE\Microsoft\Windows NT\
   CurrentVersion\Winlogon AutoAdminLogon=1, DefaultUserName,
   DefaultDomainName, DefaultPassword (plaintext) or LSA secret
   (Sysinternals Autologon). No DefaultPassword/secret =>
   Windows flips AutoAdminLogon 1->0, disabled. Credential
   provider must match expected provider; provider
   GetCredentialCount pbAutoLogonWithDefault / credential
   pbAutoLogon => LogonUI immediately calls GetSerialization.
2. ARSO/TBAL speculative: saved session at shutdown, speculative
   logon + lock at boot, unlock on credential entry (RBMM-TBAL.md).

## NK Tiny10 checklist (exact doors in order)
- Winlogon key values present? AutoAdminLogon still 1 or flipped
  to 0 (missing password/secret proof)?
- DefaultUserName matches existing local user; LSA secret present?
- Credential provider tile default + autoLogon flag path reached
  in LogonUI, or waiting for input (presented teal = waiting)?
- lsass Negotiate/NTLM cached logon result in serial; token
  created? Profile load? Userinit value intact?
- ARSO saved-session state vs classic autologon: which mechanism
  image was configured for (rustytree user)?
Never fabricate credentials, tokens, or logon success.
