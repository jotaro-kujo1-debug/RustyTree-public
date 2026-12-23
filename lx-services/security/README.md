# lx-security — seat security prototype (membrane)

Glue shape for the LXCore seat, built from existing pieces:
- `authority` Token: session 1, integrity RID 16384, session 0 denied
  (0xC0000022), epoch carried.
- `authority::donor_token`: fail-closed validator, session-0 fallback
  rejected unless policy explicitly lifts it.
- nk-security in rt-google-glue seat: SeAccessCheck grant/deny is the
  NT-side answerer; this crate is the seat-door check in front of it.

What it does, plain words:
- Session token: caller presents session id, integrity, epoch, expiry,
  and a secret. Wrong secret, expired, session 0, or stale epoch =
  denied. Secret compare is constant-time. No crypto claimed: secret
  generation/storage is the caller's job (seat session dir, 0600).
- Per-service allowlist: default deny. Only named services pass
  (registry, event, object, alpc, nt-version). Create-process and
  driver-load are NOT allowed by default.
- Anti-cheat kernel drivers: block list service. Known anti-cheat
  driver/service names are denied plainly, by design — they must not
  work here. No bypass, no fake answers.
- Audit log: every decision one plain line, allow and deny both.

Fail-closed defaults everywhere: unknown service, unknown driver
shape, missing token all deny.

Membrane: not wired into lx-direct seat dispatch yet; that wire is
one check call per ring request. No network, no bind, nothing 0.0.0.0.
