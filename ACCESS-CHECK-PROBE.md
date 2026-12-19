# Access-check probe design (translator-first)

Status: contract evaluator implemented in `authority/src/access_check.rs`
(15 unit tests). Live Wine wiring NOT done and not claimed.

## Wine 12.0-rc2 shape found

`dlls/ntdll/unix/security.c`:
- `NtAccessCheck` forwards to wineserver `access_check` request
  (token handle, desired access, generic mapping, SD bytes; reply
  carries privileges, access_status, access_granted).
- `NtAccessCheckAndAuditAlarm` is a FIXME stub returning
  `STATUS_NOT_IMPLEMENTED`.
- `NtAccessCheckByTypeAndAuditAlarm` likewise stub.

Blocker for live hook: wineserver must export a token snapshot
(user/group SIDs with attributes incl. deny-only, privileges
present/enabled, integrity, restricted SIDs) to the translator, and
apply the translator result as final status. Until that export exists,
routing AndAuditAlarm to Rust from ntdll alone would split authority.

## Ownership

- Wineserver: handle validation, token/SD storage, final deny/status.
- Rust translator: DACL/SACL walk, MIC, privilege overrides, result.
- Guest/oracle: cold-path seed only; never hot-path, never NT truth
  for the live check. Translator never emits STATUS_INVALID_HANDLE.

## Probe legs (5 cycles, fails=0, once wired)

1. Allow ACE -> Allow/Success, granted exact.
2. Deny ACE (incl. deny-only group) -> Deny, deny source translator.
3. Null DACL allow; empty DACL deny.
4. MIC no-write-up: write denied, read allowed. No-read-up: read denied.
5. ACCESS_SYSTEM_SECURITY without SeSecurity -> STATUS_PRIVILEGE_NOT_HELD.
6. SeBackup override read; owner implicit READ_CONTROL/WRITE_DAC.
7. Bogus handle -> wineserver STATUS_INVALID_HANDLE, translator
   call count 0 for that leg.
8. Translator vs wineserver final: zero mismatches, zero authority
   leaks, handle-count baseline unchanged per cycle.
9. Audit requested + matching SACL ACE -> required=true,
   performed=false, AuditSinkUnavailable, structured event in
   manifest. No fake audit success.

Restricted tokens: honest STATUS_NOT_SUPPORTED until dual-check
intersection is implemented and probed.
