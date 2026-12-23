//! Seat security: session token, per-service allowlist, anti-cheat
//! kernel-driver block list, plain-words audit log. Fail-closed.
//!
//! Glue: authority Token (session 1, integrity 16384, session 0 ->
//! 0xC0000022), donor_token fail-closed validator, nk-security
//! SeAccessCheck behind this door. Membrane prototype, no network.

pub const STATUS_OK: u32 = 0;
pub const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
pub const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
pub const INTEGRITY_MEDIUM: u32 = 8192;
pub const INTEGRITY_HIGH: u32 = 16384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionToken {
    pub session_id: u32,
    pub integrity_rid: u32,
    pub epoch: u64,
    pub expires_unix: u64,
    pub secret: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deny {
    SessionZero,
    Expired,
    StaleEpoch,
    BadSecret,
    LowIntegrity,
    ServiceNotAllowed,
    AntiCheatDriver,
    UnknownDriverShape,
}

impl Deny {
    pub fn plain(self) -> &'static str {
        match self {
            Deny::SessionZero => "session 0 is not a user session",
            Deny::Expired => "session token expired",
            Deny::StaleEpoch => "session token from an old seat epoch",
            Deny::BadSecret => "session secret does not match",
            Deny::LowIntegrity => "integrity level too low for this service",
            Deny::ServiceNotAllowed => "service is not on the allowlist",
            Deny::AntiCheatDriver => "anti-cheat kernel drivers do not run here, by design",
            Deny::UnknownDriverShape => "driver request shape not understood, denied",
        }
    }
    pub fn status(self) -> u32 { STATUS_ACCESS_DENIED }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() { return false; }
    let mut diff = 0u8;
    for i in 0..a.len() { diff |= a[i] ^ b[i]; }
    diff == 0
}

/// Services the seat answers by default. Everything else denies,
/// including create-process and driver-load until explicitly added.
pub const DEFAULT_ALLOW: &[&str] = &[
    "registry-query", "registry-set", "event-signal", "event-wait",
    "object-query", "alpc-call", "nt-version",
];

/// Known anti-cheat kernel driver / service names (lowercase, no .sys).
/// Deliberately blocked, plainly. Extend by adding names, never by
/// faking answers for them.
pub const ANTICHEAT_DRIVERS: &[&str] = &[
    "easyanticheat", "easyanticheat_eos", "bedaisy", "battleye",
    "vgk", "vgc", "ricochet", "gameguard", "npggnt64", "xigncode",
    "x3", "mhyprot2", "ace-base", "anticheatexpert", "tenprotect",
    "faceit", "esea", "punkbuster", "pb", "denuvo", "vmprotect",
];

#[derive(Debug, Default)]
pub struct AuditLog { pub lines: Vec<String> }
impl AuditLog {
    pub fn record(&mut self, allow: bool, what: &str, why: &str) {
        self.lines.push(format!(
            "{} {}: {}", if allow { "ALLOW" } else { "DENY" }, what, why));
    }
    pub fn plain(&self) -> String { self.lines.join("\n") }
}

#[derive(Debug, Clone)]
pub struct SeatSecurity {
    pub epoch: u64,
    pub secret: Vec<u8>,
    pub allow: Vec<String>,
    pub min_integrity: u32,
}

impl SeatSecurity {
    pub fn new(epoch: u64, secret: Vec<u8>) -> Self {
        Self { epoch, secret,
               allow: DEFAULT_ALLOW.iter().map(|s| s.to_string()).collect(),
               min_integrity: INTEGRITY_MEDIUM }
    }

    pub fn check_token(&self, t: &SessionToken, now_unix: u64) -> Result<(), Deny> {
        if t.session_id == 0 { return Err(Deny::SessionZero); }
        if t.epoch != self.epoch { return Err(Deny::StaleEpoch); }
        if now_unix >= t.expires_unix { return Err(Deny::Expired); }
        if t.integrity_rid < self.min_integrity { return Err(Deny::LowIntegrity); }
        if !ct_eq(&t.secret, &self.secret) { return Err(Deny::BadSecret); }
        Ok(())
    }

    /// One door check per ring request. Audits allow and deny.
    pub fn check_service(&self, t: &SessionToken, service: &str,
                         now_unix: u64, audit: &mut AuditLog) -> Result<(), Deny> {
        let r = self.check_token(t, now_unix).and_then(|()| {
            if self.allow.iter().any(|s| s == service) { Ok(()) }
            else { Err(Deny::ServiceNotAllowed) }
        });
        match &r {
            Ok(()) => audit.record(true, service, "session token ok, service allowed"),
            Err(d) => audit.record(false, service, d.plain()),
        }
        r
    }

    /// Driver-load requests: anti-cheat names deny plainly; anything
    /// else also denies until a driver allowlist exists (fail-closed).
    pub fn check_driver_load(&self, t: &SessionToken, driver: &str,
                             now_unix: u64, audit: &mut AuditLog) -> Result<(), Deny> {
        let name = driver.trim().to_ascii_lowercase();
        let stem = name.strip_suffix(".sys").unwrap_or(&name);
        let r = self.check_token(t, now_unix).and_then(|()| {
            if stem.is_empty() || stem.contains(['/', '\\', ' ']) {
                Err(Deny::UnknownDriverShape)
            } else if ANTICHEAT_DRIVERS.contains(&stem) {
                Err(Deny::AntiCheatDriver)
            } else {
                // No driver allowlist yet: fail closed, named honestly.
                Err(Deny::ServiceNotAllowed)
            }
        });
        match &r {
            Ok(()) => audit.record(true, driver, "driver allowed"),
            Err(d) => audit.record(false, driver, d.plain()),
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sec() -> SeatSecurity { SeatSecurity::new(7, b"s3cret-seat".to_vec()) }
    fn tok() -> SessionToken { SessionToken { session_id: 1,
        integrity_rid: INTEGRITY_HIGH, epoch: 7, expires_unix: 2000,
        secret: b"s3cret-seat".to_vec() } }

    #[test] fn good_token_allowed_service_passes() {
        let mut a = AuditLog::default();
        assert!(sec().check_service(&tok(), "registry-query", 1000, &mut a).is_ok());
        assert!(a.plain().starts_with("ALLOW registry-query"));
    }
    #[test] fn session_zero_denied() {
        let mut t = tok(); t.session_id = 0; let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&t, "registry-query", 1000, &mut a),
                   Err(Deny::SessionZero));
    }
    #[test] fn expired_denied() {
        let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&tok(), "event-wait", 2000, &mut a),
                   Err(Deny::Expired));
    }
    #[test] fn stale_epoch_denied() {
        let mut t = tok(); t.epoch = 6; let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&t, "event-wait", 1000, &mut a),
                   Err(Deny::StaleEpoch));
    }
    #[test] fn bad_secret_denied() {
        let mut t = tok(); t.secret = b"wrong".to_vec();
        let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&t, "event-wait", 1000, &mut a),
                   Err(Deny::BadSecret));
    }
    #[test] fn empty_secret_denied() {
        let mut t = tok(); t.secret = vec![]; let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&t, "event-wait", 1000, &mut a),
                   Err(Deny::BadSecret));
    }
    #[test] fn low_integrity_denied() {
        let mut t = tok(); t.integrity_rid = 4096;
        let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&t, "registry-set", 1000, &mut a),
                   Err(Deny::LowIntegrity));
    }
    #[test] fn unknown_service_default_deny() {
        let mut a = AuditLog::default();
        assert_eq!(sec().check_service(&tok(), "create-process", 1000, &mut a),
                   Err(Deny::ServiceNotAllowed));
        assert!(a.plain().contains("DENY create-process"));
    }
    #[test] fn anticheat_drivers_blocked_plain() {
        for d in ["EasyAntiCheat.sys", "BEDaisy.sys", "vgk.sys", "GameGuard"] {
            let mut a = AuditLog::default();
            assert_eq!(sec().check_driver_load(&tok(), d, 1000, &mut a),
                       Err(Deny::AntiCheatDriver), "{d}");
            assert!(a.plain().contains("by design"), "{d}");
        }
    }
    #[test] fn unknown_driver_fail_closed() {
        let mut a = AuditLog::default();
        assert_eq!(sec().check_driver_load(&tok(), "somedriver.sys", 1000, &mut a),
                   Err(Deny::ServiceNotAllowed));
    }
    #[test] fn weird_driver_shape_denied() {
        let mut a = AuditLog::default();
        assert_eq!(sec().check_driver_load(&tok(), "../evil.sys", 1000, &mut a),
                   Err(Deny::UnknownDriverShape));
    }
    #[test] fn audit_records_both() {
        let mut a = AuditLog::default(); let s = sec();
        let _ = s.check_service(&tok(), "nt-version", 1000, &mut a);
        let _ = s.check_service(&tok(), "driver-load", 1000, &mut a);
        assert_eq!(a.lines.len(), 2);
        assert!(a.lines[0].starts_with("ALLOW"));
        assert!(a.lines[1].starts_with("DENY"));
    }
}
