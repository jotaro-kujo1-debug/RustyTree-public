//! nk-logon — NK logon arm: Winlogon autologon, plan + applier.
//!
//! Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
//! root/session/shell/profile. NK carried Tiny10 to a rendered
//! LogonUI frame, then winlogon died on a NOACCESS-class error in
//! the credential path and the interactive session ended
//! (lx-services/nk-boot/LOGON-ATTEMPT.md). An autologon arm routes
//! around the credential UI into the one session, which moves
//! RustyTree toward Windows apps running native on Linux. This is
//! an arm off NK; NK upstream is untouched.
//!
//! What it emits, exact (Microsoft Learn, MSGina.dll Features,
//! "Automatic Logon"; support article 324737):
//!   HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon
//!     AutoAdminLogon    REG_SZ "1"
//!     DefaultUserName   REG_SZ <user>
//!     DefaultDomainName REG_SZ <domain or local computer name>
//!     AutoLogonCount    REG_DWORD <n>   (only when a count is set)
//!     ForceAutoLogon    REG_SZ "1"      (only on explicit opt-in)
//!   and NO DefaultPassword value in the Winlogon key: the password
//!   lives as the LSA secret named `DefaultPassword`, stored by
//!   the guest-side applier via LsaStorePrivateData (the Sysinternals
//!   Autologon pattern). Microsoft: "If you store the password
//!   using the LsaStorePrivateData function, then do not provide a
//!   DefaultPassword entry in the Winlogon key."
//!
//! Password discipline: this crate never accepts, stores, renders,
//! or logs a plaintext password. The only credential input is a
//! *reference* (`lsa:DefaultPassword`) asserting the secret will
//! be provisioned guest-side by whoever holds the password. A
//! plaintext password offered anywhere is refused, un-echoed.
//! Missing user, missing domain, or missing secret reference
//! fails closed — no plan, no hive bytes.
//!
//! AutoLogonCount handling (Microsoft): absent = autologon every
//! logoff/restart; present and non-zero = that many autologons,
//! decremented per restart; at zero Windows deletes
//! AutoLogonCount (and DefaultPassword if used) and sets
//! AutoAdminLogon to 0. So count 0 is refused here: it is the
//! exhausted state, not a setting. Omit the count for unlimited.
//!
//! ForceAutoLogon: re-logons immediately after every logoff. It
//! can trap the user in a logon loop and fights administrative
//! access, so it is off unless explicitly requested, and the
//! plan labels it when present. IgnoreShiftOverride is never
//! emitted: the Shift-key bypass stays as the escape hatch.
//!
//! Target seam, exact: these values belong in the SOFTWARE hive
//! (path inside that hive: `Microsoft\Windows NT\CurrentVersion\
//! Winlogon`). NK's boot `\NK\OVERLAY` manifest applies to
//! `\Registry\Machine\System` only (donor fixtures/
//! registry-overlay.txt), so it CANNOT carry Winlogon values;
//! asking for that target is refused with that reason. The
//! applier here writes a real REGF v1.5 SOFTWARE-hive fragment
//! (vendored nk-registry `save::save`, same writer nk-stack's
//! provision-regf uses) and reads every value back before
//! returning bytes. Merging that fragment into the guest's real
//! SOFTWARE hive, and storing the LSA secret, are guest-side
//! steps (seat/agent or offline hive edit) — named in the plan,
//! not faked here. Stage order: provision SOFTWARE fragment +
//! LSA secret BEFORE first winlogon start; rope-launch stages run
//! after logon, so this arm sits before the rope, not in it.
//!
//! Single-session guard: target session must be >= 1 (session 0
//! is services-only; no session-0 fallback, ever). If any
//! interactive session already exists — the target itself or a
//! second one — the plan is refused: one root/session/shell/
//! profile means autologon creates THE session or none.
//!
//! Membrane label: container-proven plan/manifest/REGF bytes and
//! refusals only. NK guest autologon is unproven until an overlay
//! boot with a provisioned SOFTWARE hive + LSA secret reaches
//! userinit/explorer. Nothing here touches a PC or VM.

use std::fmt;
use std::fs;
use std::path::Path;

/// Winlogon key as Windows names it (for humans / plan output).
pub const WINLOGON_KEY_HKLM: &str =
    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
/// Winlogon key path inside the SOFTWARE hive (fragment root).
pub const WINLOGON_KEY_IN_SOFTWARE_HIVE: &str =
    r"Microsoft\Windows NT\CurrentVersion\Winlogon";
/// The one LSA secret name Winlogon reads the autologon password
/// from (LsaStorePrivateData key name; SECURITY\Policy\Secrets\
/// DefaultPassword). Any other name is not autologon.
pub const LSA_SECRET_NAME: &str = "DefaultPassword";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    MissingUser,
    BadUser(String),
    MissingDomain,
    BadDomain(String),
    /// No secret reference supplied: autologon without a
    /// credential source would flip AutoAdminLogon back to 0
    /// (Microsoft 324737) — refuse instead of emitting a plan
    /// that cannot log on.
    MissingSecretSource,
    BadSecretRef(String),
    /// A plaintext password was offered. The value is never
    /// stored in this error, so it cannot leak into logs.
    PlaintextPasswordRefused,
    BadCount(u32),
    BadSession(u32),
    /// Interactive session(s) already exist; autologon would
    /// create a duplicate/second session.
    SessionAlreadyExists { existing: Vec<u32>, target: u32 },
    /// `\NK\OVERLAY` is SYSTEM-hive only; Winlogon is SOFTWARE.
    OverlayTargetRefused,
    Hive(String),
    Io(String),
    /// Malformed seat wire payload (svc82). Never carries a
    /// password value.
    Wire(String),
    /// Expected identity binding (SID + profile) for the
    /// one armed session is malformed or half-supplied.
    BadIdentity(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::MissingUser => write!(f, "no user: DefaultUserName is required (fail closed)"),
            Error::BadUser(u) => write!(f, "bad user name {u:?} (fail closed)"),
            Error::MissingDomain => write!(
                f,
                "no domain: DefaultDomainName is required (domain FQDN, or the local computer name for a local account) (fail closed)"
            ),
            Error::BadDomain(d) => write!(f, "bad domain {d:?} (fail closed)"),
            Error::MissingSecretSource => write!(
                f,
                "no secret source: pass --secret-ref lsa:{LSA_SECRET_NAME} asserting the guest-side applier will store the password via LsaStorePrivateData; without it Windows flips AutoAdminLogon to 0 (fail closed)"
            ),
            Error::BadSecretRef(r) => write!(
                f,
                "bad secret reference {r:?}: the only accepted reference is lsa:{LSA_SECRET_NAME} (fail closed)"
            ),
            Error::PlaintextPasswordRefused => write!(
                f,
                "plaintext password refused and not recorded: this arm never accepts a password; provision the LSA secret {LSA_SECRET_NAME} guest-side via LsaStorePrivateData and pass --secret-ref lsa:{LSA_SECRET_NAME}"
            ),
            Error::BadCount(n) => write!(
                f,
                "AutoLogonCount {n} refused: 0 is the exhausted state (Windows deletes the count and sets AutoAdminLogon=0); omit the count for unlimited autologon"
            ),
            Error::BadSession(s) => write!(
                f,
                "bad target session {s}: interactive logon is session >= 1; session 0 is services-only and there is no session-0 fallback (fail closed)"
            ),
            Error::SessionAlreadyExists { existing, target } => write!(
                f,
                "interactive session(s) {existing:?} already exist; refusing autologon into session {target}: one root/session/shell/profile, no duplicate or second session (fail closed)"
            ),
            Error::OverlayTargetRefused => write!(
                f,
                "target nk-overlay refused: NK boot \\NK\\OVERLAY applies to \\Registry\\Machine\\System only and cannot carry Winlogon values, which live in the SOFTWARE hive ({WINLOGON_KEY_HKLM})"
            ),
            Error::Hive(m) => write!(f, "hive: {m}"),
            Error::Io(m) => write!(f, "io: {m}"),
            Error::Wire(m) => write!(f, "wire: {m} (fail closed)"),
            Error::BadIdentity(m) => write!(f, "bad identity binding: {m} (fail closed)"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Where the plan's registry values are to land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// SOFTWARE hive fragment (REGF) merged guest-side before
    /// first winlogon start. The only target that can work.
    SoftwareHive,
    /// NK boot overlay manifest. Always refused (SYSTEM-only),
    /// kept as an explicit value so the refusal is testable and
    /// the reason is printed instead of silently mis-targeting.
    NkOverlay,
}

/// Inputs to the arm. Note what is NOT here: no password field.
/// The type makes plaintext unrepresentable in the library API;
/// the CLI additionally refuses a `--password` flag un-echoed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogonConfig {
    pub user: String,
    /// Domain FQDN, or local computer name for a local account.
    pub domain: String,
    /// Must be exactly `lsa:DefaultPassword`.
    pub secret_ref: String,
    /// None = unlimited (value omitted). Some(0) refused.
    pub auto_logon_count: Option<u32>,
    /// Explicit opt-in only; default false.
    pub force_auto_logon: bool,
    /// Interactive session autologon creates. Must be >= 1.
    pub target_session: u32,
    /// Interactive sessions already present at apply time.
    /// Must be empty.
    pub existing_sessions: Vec<u32>,
    pub target: Target,
    /// Expected guest identity binding for the one armed
    /// session: account SID + profile directory the guest
    /// shell agent must report in its svc86 identity/profile
    /// markers before its records may paint into the host
    /// bar. Both empty = legacy unbound arm (binding check
    /// then refuses whole: armed-record-incomplete); one
    /// without the other is refused in plan().
    pub sid: String,
    pub profile: String,
}

impl Default for LogonConfig {
    fn default() -> Self {
        LogonConfig {
            user: String::new(),
            domain: String::new(),
            secret_ref: String::new(),
            auto_logon_count: None,
            force_auto_logon: false,
            target_session: 1,
            existing_sessions: Vec::new(),
            target: Target::SoftwareHive,
            sid: String::new(),
            profile: String::new(),
        }
    }
}

/// One registry value in the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegValue {
    pub name: &'static str,
    /// "REG_SZ" or "REG_DWORD".
    pub kind: &'static str,
    /// Rendered data (never a password).
    pub data: String,
}

/// A validated autologon plan: exact values, exact deletions,
/// exact guest-side steps still owed. Rendering it can never
/// contain a password because none was ever accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogonPlan {
    pub user: String,
    pub domain: String,
    pub target_session: u32,
    /// Expected identity binding carried through the plan
    /// (empty = unbound legacy arm).
    pub sid: String,
    pub profile: String,
    pub values: Vec<RegValue>,
    /// Values that must be absent/deleted in the target hive.
    pub deletions: Vec<&'static str>,
    /// Ordered steps, host-side done vs guest-side owed, labeled.
    pub steps: Vec<String>,
}

/// SID shape exact: S-1-<digits>(-<digits>)+, no spaces.
/// Shared shape with the svc86 tray:identity marker tip
/// "sid=<SID> session=<n>" the guest shell agent originates.
pub fn valid_sid(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("S-1-") else { return false };
    let groups: Vec<&str> = rest.split('-').collect();
    groups.len() >= 2 && groups.iter().all(|g| {
        !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit())
    })
}
/// Profile directory shape: printable ASCII, no svc86
/// record separator, fits the 128-byte marker tip cap.
pub fn valid_profile(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128
        && s.bytes().all(|b| (0x20..=0x7e).contains(&b) && b != b'|')
        && s.trim() == s
}
fn check_name(what: &str, s: &str) -> std::result::Result<(), String> {
    if s.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if s.trim() != s {
        return Err(format!("{what} has leading/trailing whitespace"));
    }
    // Backslash is the domain\user separator and a key-path
    // separator; control chars and quotes break manifest lines.
    if s.chars().any(|c| c == '\\' || c == '"' || c.is_control()) {
        return Err(format!("{what} contains a forbidden character"));
    }
    Ok(())
}

/// Validate config and build the plan. Fail closed on every
/// missing/ambiguous input; no partial plan is ever returned.
pub fn plan(cfg: &LogonConfig) -> Result<LogonPlan> {
    if cfg.target == Target::NkOverlay {
        return Err(Error::OverlayTargetRefused);
    }
    if cfg.user.is_empty() {
        return Err(Error::MissingUser);
    }
    check_name("user", &cfg.user).map_err(|_| Error::BadUser(cfg.user.clone()))?;
    if cfg.domain.is_empty() {
        return Err(Error::MissingDomain);
    }
    check_name("domain", &cfg.domain).map_err(|_| Error::BadDomain(cfg.domain.clone()))?;
    if cfg.secret_ref.is_empty() {
        return Err(Error::MissingSecretSource);
    }
    if cfg.secret_ref != format!("lsa:{LSA_SECRET_NAME}") {
        return Err(Error::BadSecretRef(cfg.secret_ref.clone()));
    }
    if let Some(0) = cfg.auto_logon_count {
        return Err(Error::BadCount(0));
    }
    if cfg.target_session == 0 {
        return Err(Error::BadSession(0));
    }
    // Identity binding: both or neither, shapes exact.
    match (cfg.sid.is_empty(), cfg.profile.is_empty()) {
        (true, true) => {}
        (false, false) => {
            if !valid_sid(&cfg.sid) {
                return Err(Error::BadIdentity(format!(
                    "sid {:?} is not S-1-<digits>-<digits>...", cfg.sid)));
            }
            if !valid_profile(&cfg.profile) {
                return Err(Error::BadIdentity(format!(
                    "profile {:?} is not a printable profile directory", cfg.profile)));
            }
        }
        _ => return Err(Error::BadIdentity(
            "sid and profile must be supplied together".into())),
    }
    if !cfg.existing_sessions.is_empty() {
        return Err(Error::SessionAlreadyExists {
            existing: cfg.existing_sessions.clone(),
            target: cfg.target_session,
        });
    }

    let mut values = vec![
        RegValue { name: "AutoAdminLogon", kind: "REG_SZ", data: "1".into() },
        RegValue { name: "DefaultUserName", kind: "REG_SZ", data: cfg.user.clone() },
        RegValue { name: "DefaultDomainName", kind: "REG_SZ", data: cfg.domain.clone() },
    ];
    if let Some(n) = cfg.auto_logon_count {
        values.push(RegValue {
            name: "AutoLogonCount",
            kind: "REG_DWORD",
            data: n.to_string(),
        });
    }
    if cfg.force_auto_logon {
        values.push(RegValue { name: "ForceAutoLogon", kind: "REG_SZ", data: "1".into() });
    }

    let mut steps = vec![
        format!(
            "host: write SOFTWARE-hive fragment with {} value(s) under {WINLOGON_KEY_IN_SOFTWARE_HIVE} (this crate, REGF read-back verified)",
            values.len()
        ),
        format!(
            "guest-side owed: merge fragment into the guest SOFTWARE hive before first winlogon start (seat/agent or offline hive edit); \\NK\\OVERLAY cannot carry it (SYSTEM hive only)"
        ),
        format!(
            "guest-side owed: store the account password as LSA secret {LSA_SECRET_NAME} via LsaStorePrivateData (admin, in guest); never as a Winlogon DefaultPassword value"
        ),
        "guest-side owed: delete any existing Winlogon DefaultPassword value and confirm no LegalNoticeCaption/LegalNoticeText policy blocks autologon".into(),
        format!(
            "boot: winlogon autologons {}@{} into interactive session {} (the one session; session 0 stays services-only)",
            cfg.user, cfg.domain, cfg.target_session
        ),
    ];
    if cfg.force_auto_logon {
        steps.push(
            "WARNING ForceAutoLogon=1: every logoff immediately re-logons; Shift-key bypass remains the escape hatch (IgnoreShiftOverride is never set)".into(),
        );
    }
    match cfg.auto_logon_count {
        Some(n) => steps.push(format!(
            "AutoLogonCount={n}: Windows decrements per restart; at 0 it deletes the count and sets AutoAdminLogon=0"
        )),
        None => steps.push(
            "AutoLogonCount omitted: autologon on every logoff/restart until AutoAdminLogon is turned off".into(),
        ),
    }

    Ok(LogonPlan {
        user: cfg.user.clone(),
        domain: cfg.domain.clone(),
        target_session: cfg.target_session,
        sid: cfg.sid.clone(),
        profile: cfg.profile.clone(),
        values,
        deletions: vec!["DefaultPassword"],
        steps,
    })
}

impl LogonPlan {
    /// Human plan text. Contains no password by construction.
    pub fn render(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "nk-logon plan (membrane; guest autologon unproven until overlay boot)\nkey: {WINLOGON_KEY_HKLM}\n"
        ));
        for v in &self.values {
            s.push_str(&format!("  {} {} {:?}\n", v.name, v.kind, v.data));
        }
        for d in &self.deletions {
            s.push_str(&format!("  {d} DELETE (must be absent; password is LSA secret {LSA_SECRET_NAME} only)\n"));
        }
        s.push_str(&format!("session: {} (interactive; no session-0 fallback)\n", self.target_session));
        if !self.sid.is_empty() {
            s.push_str(&format!("identity-binding: sid={} profile={} (svc86 markers must match this armed record or refuse whole)\n", self.sid, self.profile));
        }
        for (i, step) in self.steps.iter().enumerate() {
            s.push_str(&format!("step {}: {step}\n", i + 1));
        }
        s
    }

    /// Manifest in nk-stack provision-regf key=value format, so
    /// the existing provisioner can build the same fragment:
    /// `nk-stack provision-regf <manifest> <out.hiv>`.
    /// Paths are SOFTWARE-hive-relative.
    pub fn manifest(&self) -> String {
        let mut s = String::new();
        s.push_str("# nk-logon autologon values, SOFTWARE-hive-relative.\n");
        s.push_str("# No DefaultPassword line ever: password is LSA secret DefaultPassword, guest-side.\n");
        for v in &self.values {
            let typed = if v.kind == "REG_DWORD" {
                format!("dword:{}", v.data)
            } else {
                format!("sz:{}", v.data)
            };
            s.push_str(&format!("{WINLOGON_KEY_IN_SOFTWARE_HIVE}\\{} = {typed}\n", v.name));
        }
        s
    }
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn sz_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Applier: build the SOFTWARE-hive REGF fragment bytes for a
/// validated plan with the vendored nk-registry writer (same
/// `save::save` nk-stack provision-regf uses), then read every
/// value back through the donor REGF reader and confirm
/// DefaultPassword is absent. Bytes are returned only if the
/// read-back matches the plan exactly.
pub fn apply_to_hive_fragment(p: &LogonPlan) -> Result<Vec<u8>> {
    use rt_nk_registry::{regf::Regf, save, Hive};

    let mut hive = Hive::new();
    let root = hive.root().map_err(|e| Error::Hive(format!("hive root: {e:?}")))?;
    let mut key = root;
    for comp in WINLOGON_KEY_IN_SOFTWARE_HIVE.split('\\') {
        key = hive
            .create(key, &utf16(comp))
            .map_err(|e| Error::Hive(format!("create key {comp:?}: {e:?}")))?
            .0;
    }
    for v in &p.values {
        let (kind, data): (u32, Vec<u8>) = if v.kind == "REG_DWORD" {
            let n: u32 = v
                .data
                .parse()
                .map_err(|_| Error::Hive(format!("{} not a dword: {:?}", v.name, v.data)))?;
            (4, n.to_le_bytes().to_vec())
        } else {
            (1, sz_bytes(&v.data))
        };
        hive.set_value(key, &utf16(v.name), kind, &data)
            .map_err(|e| Error::Hive(format!("set {}: {e:?}", v.name)))?;
    }
    let bytes = save::save(&hive, root, 1).map_err(|e| Error::Hive(format!("REGF save: {e:?}")))?;
    if bytes.len() < 4 || &bytes[0..4] != b"regf" {
        return Err(Error::Hive("writer output missing regf signature".into()));
    }
    // Read-back verification: plan values exact, password absent.
    let regf = Regf::parse(&bytes).map_err(|e| Error::Hive(format!("REGF re-parse: {e:?}")))?;
    let path: Vec<&str> = WINLOGON_KEY_IN_SOFTWARE_HIVE.split('\\').collect();
    let mut buf = vec![0u8; 4096];
    for v in &p.values {
        let n = regf
            .read_value(&path, v.name, &mut buf)
            .map_err(|e| Error::Hive(format!("read-back {}: {e:?}", v.name)))?;
        let want: Vec<u8> = if v.kind == "REG_DWORD" {
            v.data.parse::<u32>().unwrap().to_le_bytes().to_vec()
        } else {
            sz_bytes(&v.data)
        };
        if buf[..n] != want[..] {
            return Err(Error::Hive(format!("read-back mismatch for {}", v.name)));
        }
    }
    if regf.read_value(&path, "DefaultPassword", &mut buf).is_ok() {
        return Err(Error::Hive(
            "DefaultPassword present in fragment; refusing to emit a plaintext-password hive".into(),
        ));
    }
    Ok(bytes)
}

/// Write fragment bytes to `out`, refusing `.reg` names (text,
/// not REGF) and refusing to overwrite — same guards as
/// nk-stack write_regf_file.
pub fn write_hive_fragment(p: &LogonPlan, out: &Path) -> Result<usize> {
    if out
        .extension()
        .map(|e| e.eq_ignore_ascii_case("reg"))
        .unwrap_or(false)
    {
        return Err(Error::Hive(format!(
            "refusing to write REGF bytes to {}: .reg means registry TEXT; name it .hiv",
            out.display()
        )));
    }
    let bytes = apply_to_hive_fragment(p)?;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| Error::Io(format!("create {}: {e}", out.display())))?;
    use std::io::Write;
    f.write_all(&bytes)
        .map_err(|e| Error::Io(format!("write {}: {e}", out.display())))?;
    Ok(bytes.len())
}

// ---- NK arm logon call (seat service 82, membrane) ----
// Request payload: version u32 LE =1, then key=value lines
// carrying the LogonConfig exactly (user, domain, secret-ref,
// count, force, target-session, existing-sessions, target).
// There is no password field: a `password=` / `defaultpassword=`
// line on the wire is refused un-echoed, unknown/duplicate/
// missing keys fail closed. The stub NK answerer reuses plan()
// above for every semantic rule (single-session guard, target,
// secret reference, count, session) — no divergent copy — then
// runs ordered steps validate -> fragment -> merge-software-hive
// -> lsa-secret-ref -> delete-defaultpassword -> session-arm,
// partial failure unwinding completed steps in reverse.
// Membrane stub NK side in-process: fragment bytes are real REGF
// (apply_to_hive_fragment read-back), but merging into a guest
// SOFTWARE hive, storing the LSA secret, and autologon itself
// are NOT done here and never claimed.
pub const LOGON_ARM_VERSION: u32 = 1;
pub const LOGON_ARM_MAX: usize = 4096;
pub const LOGON_ARM_STEPS: usize = 6;

pub fn encode_arm_request(cfg: &LogonConfig) -> Option<Vec<u8>> {
    // No field may inject extra wire lines.
    for f in [&cfg.user, &cfg.domain, &cfg.secret_ref,
              &cfg.sid, &cfg.profile] {
        if f.contains(['\n', '\r']) { return None; }
    }
    if cfg.sid.is_empty() != cfg.profile.is_empty() { return None; }
    let existing = cfg.existing_sessions.iter()
        .map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    let mut text = format!(
        "user={}\ndomain={}\nsecret-ref={}\ncount={}\nforce={}\ntarget-session={}\nexisting-sessions={}\ntarget={}\n",
        cfg.user, cfg.domain, cfg.secret_ref,
        cfg.auto_logon_count.map(|n| n.to_string()).unwrap_or_else(|| "omit".into()),
        cfg.force_auto_logon as u32, cfg.target_session, existing,
        match cfg.target { Target::SoftwareHive => "software-hive", Target::NkOverlay => "nk-overlay" },
    );
    // Optional identity binding keys: emitted only when
    // supplied, so legacy unbound payloads stay byte-exact.
    if !cfg.sid.is_empty() {
        text.push_str(&format!("sid={}\nprofile={}\n", cfg.sid, cfg.profile));
    }
    if text.len() + 4 > LOGON_ARM_MAX { return None; }
    let mut v = LOGON_ARM_VERSION.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    Some(v)
}

pub fn decode_arm_request(payload: &[u8]) -> Result<LogonConfig> {
    if payload.len() < 5 || payload.len() > LOGON_ARM_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap()) != LOGON_ARM_VERSION
    { return Err(Error::Wire("bad version or length".into())); }
    let text = std::str::from_utf8(&payload[4..])
        .map_err(|_| Error::Wire("payload not utf8".into()))?;
    let mut seen: Vec<&str> = Vec::new();
    let mut get: std::collections::HashMap<&str, &str> = Default::default();
    for line in text.lines() {
        let (k, v) = line.split_once('=')
            .ok_or_else(|| Error::Wire("line without key=value".into()))?;
        // Plaintext on the wire: refused, value never stored in
        // the error, so it cannot leak into logs or replies.
        if k.eq_ignore_ascii_case("password")
            || k.eq_ignore_ascii_case("defaultpassword")
        { return Err(Error::PlaintextPasswordRefused); }
        const KEYS: [&str; 10] = ["user", "domain", "secret-ref", "count",
            "force", "target-session", "existing-sessions", "target",
            "sid", "profile"];
        if !KEYS.contains(&k) {
            return Err(Error::Wire(format!("unknown key {k:?}")));
        }
        if seen.contains(&k) {
            return Err(Error::Wire(format!("duplicate key {k:?}")));
        }
        seen.push(k);
        get.insert(k, v);
    }
    // 8 required keys; sid+profile optional as a pair.
    let required = ["user", "domain", "secret-ref", "count",
        "force", "target-session", "existing-sessions", "target"];
    if required.iter().any(|k| !seen.contains(k))
        || seen.contains(&"sid") != seen.contains(&"profile")
    {
        return Err(Error::Wire("missing key(s)".into()));
    }
    let num = |k: &str| get[k].parse::<u32>()
        .map_err(|_| Error::Wire(format!("bad number for {k}")));
    let existing_sessions = if get["existing-sessions"].is_empty() {
        Vec::new()
    } else {
        get["existing-sessions"].split(',')
            .map(|n| n.parse::<u32>()
                .map_err(|_| Error::Wire("bad existing-sessions".into())))
            .collect::<Result<Vec<u32>>>()?
    };
    Ok(LogonConfig {
        user: get["user"].into(),
        domain: get["domain"].into(),
        secret_ref: get["secret-ref"].into(),
        auto_logon_count: if get["count"] == "omit" { None } else { Some(num("count")?) },
        force_auto_logon: match get["force"] {
            "0" => false, "1" => true,
            _ => return Err(Error::Wire("force must be 0 or 1".into())),
        },
        target_session: num("target-session")?,
        existing_sessions,
        target: match get["target"] {
            "software-hive" => Target::SoftwareHive,
            "nk-overlay" => Target::NkOverlay,
            _ => return Err(Error::Wire("bad target".into())),
        },
        sid: get.get("sid").copied().unwrap_or("").into(),
        profile: get.get("profile").copied().unwrap_or("").into(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogonArmStep { pub name: &'static str, pub ok: bool }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogonArmResult {
    pub steps: Vec<LogonArmStep>,
    pub unwound: Vec<&'static str>,
    pub established: bool,
    /// plan() refusal reason when validate fails (no password).
    pub refusal: Option<String>,
    pub fragment_bytes: usize,
    pub plan_render: String,
}
impl LogonArmResult {
    pub fn render(&self) -> String {
        let mut s = String::new();
        for st in &self.steps {
            s.push_str(&format!("logon-arm step {} {}\n",
                st.name, if st.ok { "ok" } else { "FAILED" }));
        }
        if let Some(r) = &self.refusal {
            s.push_str(&format!("logon-arm refusal {r}\n"));
        }
        if self.fragment_bytes > 0 {
            s.push_str(&format!("logon-arm fragment-bytes {}\n", self.fragment_bytes));
        }
        for u in &self.unwound {
            s.push_str(&format!("logon-arm unwind {u}\n"));
        }
        if !self.plan_render.is_empty() {
            s.push_str(&self.plan_render);
        }
        s.push_str(&format!(
            "logon-arm established={} (membrane stub NK; autologon not applied in NK guest, LSA secret not stored)\n",
            self.established));
        s
    }
}

const LOGON_STEPS: [(&str, &str); LOGON_ARM_STEPS] = [
    ("validate", ""),
    ("fragment", "discard-fragment"),
    ("merge-software-hive", "remove-winlogon-values"),
    ("lsa-secret-ref", "clear-secret-ref"),
    ("delete-defaultpassword", "restore-prior-defaultpassword-state"),
    ("session-arm", "disarm-session"),
];

/// Stub NK answerer state, persistent across calls so a second
/// arm (duplicate/second session) is refused by the same
/// single-session guard plan() applies to existing sessions.
#[derive(Default)]
pub struct StubNkLogonArm {
    pub armed_session: Option<u32>,
    /// User the armed session belongs to (logoff is
    /// session+user bound; a logoff naming anyone else is
    /// refused, never applied to the armed session).
    pub armed_user: Option<String>,
    /// Expected identity binding of the armed session
    /// (svc86 markers must match; None = legacy unbound
    /// arm, binding refuses armed-record-incomplete).
    pub armed_sid: Option<String>,
    pub armed_profile: Option<String>,
    /// ForceAutoLogon was armed: a logoff immediately
    /// re-logons (rendered as a warning on the logoff
    /// result, exactly as the plan labels it).
    pub armed_force_auto: bool,
    pub applied_values: Vec<(String, String)>,
    pub secret_ref: Option<String>,
    pub fragment_bytes: usize,
    pub defaultpassword_deleted: bool,
    /// Test-only fault injection: step name that fails.
    pub fail_at: Option<&'static str>,
    pub calls: usize,
}

impl StubNkLogonArm {
    pub fn apply(&mut self, payload: &[u8]) -> Result<LogonArmResult> {
        self.calls += 1;
        let mut cfg = decode_arm_request(payload)?;
        // The stub's already-armed session is an existing
        // interactive session for plan()'s guard.
        if let Some(s) = self.armed_session {
            if !cfg.existing_sessions.contains(&s) {
                cfg.existing_sessions.push(s);
            }
        }
        let mut res = LogonArmResult {
            steps: vec![], unwound: vec![], established: false,
            refusal: None, fragment_bytes: 0, plan_render: String::new(),
        };
        let plan = match plan(&cfg) {
            Ok(p) => {
                res.steps.push(LogonArmStep { name: "validate", ok: true });
                res.plan_render = p.render();
                p
            }
            Err(e) => {
                res.steps.push(LogonArmStep { name: "validate", ok: false });
                res.refusal = Some(e.to_string());
                return Ok(res);
            }
        };
        for (name, _undo) in LOGON_STEPS.iter().skip(1) {
            let failed = self.fail_at == Some(name) || match *name {
                "fragment" => match apply_to_hive_fragment(&plan) {
                    Ok(b) => { self.fragment_bytes = b.len(); res.fragment_bytes = b.len(); false }
                    Err(_) => true,
                },
                "merge-software-hive" => {
                    // Winlogon values persist across logoff and
                    // re-merging is the normal lifecycle: same
                    // values idempotent, a new user overwrites
                    // DefaultUserName exactly as re-provisioning
                    // autologon on Windows does. Duplicate arm
                    // while a session is armed is already
                    // refused at validate (single-session
                    // guard), so merge never widens anything.
                    self.applied_values = plan.values.iter()
                        .map(|v| (v.name.to_string(), v.data.clone())).collect();
                    false
                }
                // Reference only: the secret itself is stored
                // guest-side via LsaStorePrivateData, never here.
                // Same lifecycle as merge: persists across
                // logoff, re-arm overwrites the reference.
                "lsa-secret-ref" => {
                    self.secret_ref = Some(cfg.secret_ref.clone());
                    false
                }
                "delete-defaultpassword" => { self.defaultpassword_deleted = true; false }
                _ => { // session-arm
                    if self.armed_session.is_none() {
                        self.armed_session = Some(cfg.target_session);
                        self.armed_user = Some(cfg.user.clone());
                        self.armed_sid = if cfg.sid.is_empty() { None }
                            else { Some(cfg.sid.clone()) };
                        self.armed_profile = if cfg.profile.is_empty() { None }
                            else { Some(cfg.profile.clone()) };
                        self.armed_force_auto = cfg.force_auto_logon;
                        false
                    } else { true }
                }
            };
            if failed {
                // A step that recorded state before failing (only
                // fragment can) is unwound too; clear in reverse
                // order of completion.
                res.steps.push(LogonArmStep { name, ok: false });
                for (n, undo) in LOGON_STEPS.iter().rev() {
                    let done = *n == *name && *name == "fragment"
                        && self.fragment_bytes > 0
                        || res.steps.iter().any(|s| s.name == *n && s.ok);
                    if done && !undo.is_empty() {
                        match *n {
                            "fragment" => { self.fragment_bytes = 0; res.fragment_bytes = 0; }
                            "merge-software-hive" => self.applied_values.clear(),
                            "lsa-secret-ref" => self.secret_ref = None,
                            "delete-defaultpassword" => self.defaultpassword_deleted = false,
                            _ => {
                                self.armed_session = None;
                                self.armed_user = None;
                                self.armed_sid = None;
                                self.armed_profile = None;
                                self.armed_force_auto = false;
                            }
                        }
                        res.unwound.push(undo);
                    }
                }
                return Ok(res);
            }
            res.steps.push(LogonArmStep { name, ok: true });
        }
        res.established = true;
        Ok(res)
    }
}


// ---- NK arm logoff call (seat service 83, membrane) ----
// Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
// root/session/shell/profile. A real Windows Start Menu Log
// Off ends the user's session through the logon authority
// (winlogon), it does not spawn a program; wiring the shell's
// LOG OFF row to this arm instead of a dead intent-only row
// moves RustyTree toward one real session lifecycle on Linux.
// Arm off NK; NK upstream untouched.
//
// Request payload: version u32 LE =1, then key=value lines
// session/user/force exactly. Session-bound and user-bound:
// the request must name the one armed interactive session
// (>= 1, no session-0 fallback, ever) and the user that
// session was armed for; no armed session, a different
// session, or a different user refuses whole and changes
// nothing. There is no password field: a `password=` /
// `defaultpassword=` line on the wire is refused un-echoed,
// unknown/duplicate/missing keys fail closed, exactly as
// svc82. `force` is ExitWindowsEx EWX_FORCE shape: opt-in
// only, labeled on the result; it never widens who may log
// off. Ordered steps validate -> logoff-session ->
// disarm-session. A successful stub logoff disarms the
// session (the next logon arm may create the session again);
// the Winlogon autologon values and the LSA-secret reference
// persist across logoff, exactly as on Windows, and when
// ForceAutoLogon was armed the result warns that logoff
// immediately re-logons. Membrane stub NK side in-process:
// no NK guest session is ended here and `established` stays
// false even when the stub accepts -- the honest signal is
// `logged_off` (stub accepted + disarmed), never a claim a
// real session ended.
pub const LOGOFF_ARM_VERSION: u32 = 1;
pub const LOGOFF_ARM_MAX: usize = 4096;
pub const LOGOFF_ARM_STEPS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoffConfig {
    /// Interactive session to end. Must be >= 1 and must be
    /// the armed session; session 0 is services-only.
    pub session: u32,
    /// User the session belongs to; must match the armed user.
    pub user: String,
    /// EWX_FORCE shape: explicit opt-in only, default false.
    pub force: bool,
}

pub fn encode_logoff_request(cfg: &LogoffConfig) -> Option<Vec<u8>> {
    if cfg.user.contains(['\n', '\r']) { return None; }
    let text = format!(
        "session={}\nuser={}\nforce={}\n",
        cfg.session, cfg.user, cfg.force as u32,
    );
    if text.len() + 4 > LOGOFF_ARM_MAX { return None; }
    let mut v = LOGOFF_ARM_VERSION.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    Some(v)
}

pub fn decode_logoff_request(payload: &[u8]) -> Result<LogoffConfig> {
    if payload.len() < 5 || payload.len() > LOGOFF_ARM_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap()) != LOGOFF_ARM_VERSION
    { return Err(Error::Wire("bad version or length".into())); }
    let text = std::str::from_utf8(&payload[4..])
        .map_err(|_| Error::Wire("payload not utf8".into()))?;
    let mut seen: Vec<&str> = Vec::new();
    let mut get: std::collections::HashMap<&str, &str> = Default::default();
    for line in text.lines() {
        let (k, v) = line.split_once('=')
            .ok_or_else(|| Error::Wire("line without key=value".into()))?;
        if k.eq_ignore_ascii_case("password")
            || k.eq_ignore_ascii_case("defaultpassword")
        { return Err(Error::PlaintextPasswordRefused); }
        const KEYS: [&str; 3] = ["session", "user", "force"];
        if !KEYS.contains(&k) {
            return Err(Error::Wire(format!("unknown key {k:?}")));
        }
        if seen.contains(&k) {
            return Err(Error::Wire(format!("duplicate key {k:?}")));
        }
        seen.push(k);
        get.insert(k, v);
    }
    if seen.len() != 3 {
        return Err(Error::Wire("missing key(s)".into()));
    }
    Ok(LogoffConfig {
        session: get["session"].parse::<u32>()
            .map_err(|_| Error::Wire("bad number for session".into()))?,
        user: get["user"].into(),
        force: match get["force"] {
            "0" => false, "1" => true,
            _ => return Err(Error::Wire("force must be 0 or 1".into())),
        },
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoffResult {
    pub steps: Vec<LogonArmStep>,
    /// Stub accepted the logoff and disarmed the session.
    /// NOT proof a real NK guest session ended.
    pub logged_off: bool,
    /// Always false in the membrane: no NK guest session was
    /// logged off by this stub, ever claimed otherwise.
    pub established: bool,
    pub refusal: Option<String>,
    pub session: u32,
    pub user: String,
    pub force: bool,
    /// ForceAutoLogon was armed for the ended session.
    pub force_auto_relogon: bool,
}
impl LogoffResult {
    pub fn render(&self) -> String {
        let mut s = String::new();
        for st in &self.steps {
            s.push_str(&format!("logoff step {} {}\n",
                st.name, if st.ok { "ok" } else { "FAILED" }));
        }
        if let Some(r) = &self.refusal {
            s.push_str(&format!("logoff refusal {r}\n"));
        }
        if self.logged_off {
            s.push_str(&format!(
                "logoff session={} user={} force={} logged_off=true\n",
                self.session, self.user, self.force as u32));
            if self.force_auto_relogon {
                s.push_str("WARNING ForceAutoLogon=1 was armed: this logoff immediately re-logons; Shift-key bypass remains the escape hatch\n");
            }
        }
        s.push_str(&format!(
            "logoff established={} (membrane stub NK; no NK guest session was logged off)\n",
            self.established));
        s
    }
}

impl StubNkLogonArm {
    /// Logoff verb on the same stub state svc82 arms: ends
    /// the one armed session iff the request names that exact
    /// session and user. Every refusal changes nothing.
    pub fn logoff(&mut self, payload: &[u8]) -> Result<LogoffResult> {
        self.calls += 1;
        let cfg = decode_logoff_request(payload)?;
        let mut res = LogoffResult {
            steps: vec![], logged_off: false, established: false,
            refusal: None, session: cfg.session,
            user: cfg.user.clone(), force: cfg.force,
            force_auto_relogon: false,
        };
        let refuse = |res: &mut LogoffResult, why: String| {
            res.steps.push(LogonArmStep { name: "validate", ok: false });
            res.refusal = Some(why);
        };
        if cfg.session == 0 {
            refuse(&mut res, Error::BadSession(0).to_string());
            return Ok(res);
        }
        if cfg.user.is_empty() {
            refuse(&mut res, Error::MissingUser.to_string());
            return Ok(res);
        }
        if check_name("user", &cfg.user).is_err() {
            refuse(&mut res, Error::BadUser(cfg.user.clone()).to_string());
            return Ok(res);
        }
        match self.armed_session {
            None => {
                refuse(&mut res, format!(
                    "no interactive session is armed; refusing logoff of session {}: there is no session to end and no session-0 fallback (fail closed)",
                    cfg.session));
                return Ok(res);
            }
            Some(armed) if armed != cfg.session => {
                refuse(&mut res, format!(
                    "armed interactive session is {armed}, logoff names session {}; refusing: one root/session/shell/profile, logoff ends the armed session or none (fail closed)",
                    cfg.session));
                return Ok(res);
            }
            _ => {}
        }
        if self.armed_user.as_deref() != Some(cfg.user.as_str()) {
            refuse(&mut res, format!(
                "session {} belongs to a different user; refusing logoff for {:?} (fail closed)",
                cfg.session, cfg.user));
            return Ok(res);
        }
        res.steps.push(LogonArmStep { name: "validate", ok: true });
        res.force_auto_relogon = self.armed_force_auto;
        // logoff-session: the stub session ends. Winlogon
        // autologon values + LSA-secret reference persist
        // across logoff, exactly as on Windows.
        res.steps.push(LogonArmStep { name: "logoff-session", ok: true });
        self.armed_session = None;
        self.armed_user = None;
        self.armed_sid = None;
        self.armed_profile = None;
        self.armed_force_auto = false;
        res.steps.push(LogonArmStep { name: "disarm-session", ok: true });
        res.logged_off = true;
        Ok(res)
    }
}

// ---- NK arm shutdown call (seat service 84, membrane) ----
// Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
// root/session/shell/profile. A real Windows Start Menu Shut
// Down ends the session through the logon authority
// (winlogon), it does not spawn a program and it is not a
// host poweroff; wiring the shell's SHUT DOWN row to this
// arm instead of a dead intent-only row completes the menu's
// session lifecycle (logon arm svc82, logoff svc83, shutdown
// svc84) and moves RustyTree toward one real session
// lifecycle on Linux. Arm off NK; NK upstream untouched.
//
// Request payload: version u32 LE =1, then key=value lines
// session/user/force exactly. Session-bound and user-bound:
// the request must name the one armed interactive session
// (>= 1, no session-0 fallback, ever) and the user that
// session was armed for; no armed session, a different
// session, or a different user refuses whole and changes
// nothing. There is no password field: a `password=` /
// `defaultpassword=` line on the wire is refused un-echoed,
// unknown/duplicate/missing keys fail closed, exactly as
// svc82. `force` is ExitWindowsEx EWX_FORCE shape: opt-in
// only, labeled on the result; it never widens who may log
// off. Ordered steps validate -> shutdown-session ->
// disarm-session. A successful stub shutdown disarms the
// session (the next logon arm -- the next boot -- may create
// the session again); the Winlogon autologon values and the
// LSA-secret reference persist across shutdown, exactly as
// on Windows, and when ForceAutoLogon was armed the result
// warns the autologon values persist into the next boot.
// Membrane stub NK side in-process: no NK guest session is
// ended here, nothing is powered off, and `established`
// stays false even when the stub accepts -- the honest
// signal is `shut_down` (stub accepted + disarmed), never a
// claim a real session ended or a machine shut down.
pub const SHUTDOWN_ARM_VERSION: u32 = 1;
pub const SHUTDOWN_ARM_MAX: usize = 4096;
pub const SHUTDOWN_ARM_STEPS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownConfig {
    /// Interactive session to end. Must be >= 1 and must be
    /// the armed session; session 0 is services-only.
    pub session: u32,
    /// User the session belongs to; must match the armed user.
    pub user: String,
    /// EWX_FORCE shape (ExitWindowsEx EWX_SHUTDOWN |
    /// EWX_FORCE): explicit opt-in only, default false.
    pub force: bool,
}

pub fn encode_shutdown_request(cfg: &ShutdownConfig) -> Option<Vec<u8>> {
    if cfg.user.contains(['\n', '\r']) { return None; }
    let text = format!(
        "session={}\nuser={}\nforce={}\n",
        cfg.session, cfg.user, cfg.force as u32,
    );
    if text.len() + 4 > SHUTDOWN_ARM_MAX { return None; }
    let mut v = SHUTDOWN_ARM_VERSION.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    Some(v)
}

pub fn decode_shutdown_request(payload: &[u8]) -> Result<ShutdownConfig> {
    if payload.len() < 5 || payload.len() > SHUTDOWN_ARM_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap()) != SHUTDOWN_ARM_VERSION
    { return Err(Error::Wire("bad version or length".into())); }
    let text = std::str::from_utf8(&payload[4..])
        .map_err(|_| Error::Wire("payload not utf8".into()))?;
    let mut seen: Vec<&str> = Vec::new();
    let mut get: std::collections::HashMap<&str, &str> = Default::default();
    for line in text.lines() {
        let (k, v) = line.split_once('=')
            .ok_or_else(|| Error::Wire("line without key=value".into()))?;
        if k.eq_ignore_ascii_case("password")
            || k.eq_ignore_ascii_case("defaultpassword")
        { return Err(Error::PlaintextPasswordRefused); }
        const KEYS: [&str; 3] = ["session", "user", "force"];
        if !KEYS.contains(&k) {
            return Err(Error::Wire(format!("unknown key {k:?}")));
        }
        if seen.contains(&k) {
            return Err(Error::Wire(format!("duplicate key {k:?}")));
        }
        seen.push(k);
        get.insert(k, v);
    }
    if seen.len() != 3 {
        return Err(Error::Wire("missing key(s)".into()));
    }
    Ok(ShutdownConfig {
        session: get["session"].parse::<u32>()
            .map_err(|_| Error::Wire("bad number for session".into()))?,
        user: get["user"].into(),
        force: match get["force"] {
            "0" => false, "1" => true,
            _ => return Err(Error::Wire("force must be 0 or 1".into())),
        },
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownResult {
    pub steps: Vec<LogonArmStep>,
    /// Stub accepted the shutdown and disarmed the session.
    /// NOT proof a real NK guest session ended.
    pub shut_down: bool,
    /// Always false in the membrane: no NK guest session was
    /// shut down by this stub, nothing powered off, ever claimed otherwise.
    pub established: bool,
    pub refusal: Option<String>,
    pub session: u32,
    pub user: String,
    pub force: bool,
    /// ForceAutoLogon was armed for the ended session:
    /// autologon values persist into the next boot.
    pub force_auto_armed: bool,
}
impl ShutdownResult {
    pub fn render(&self) -> String {
        let mut s = String::new();
        for st in &self.steps {
            s.push_str(&format!("shutdown step {} {}\n",
                st.name, if st.ok { "ok" } else { "FAILED" }));
        }
        if let Some(r) = &self.refusal {
            s.push_str(&format!("shutdown refusal {r}\n"));
        }
        if self.shut_down {
            s.push_str(&format!(
                "shutdown session={} user={} force={} shut_down=true\n",
                self.session, self.user, self.force as u32));
            if self.force_auto_armed {
                s.push_str("WARNING ForceAutoLogon=1 was armed: autologon values persist across shutdown; next boot autologons, Shift-key bypass remains the escape hatch\n");
            }
        }
        s.push_str(&format!(
            "shutdown established={} (membrane stub NK; no NK guest session was shut down and nothing was powered off)\n",
            self.established));
        s
    }
}

impl StubNkLogonArm {
    /// Shutdown verb on the same stub state svc82 arms: ends
    /// the one armed session iff the request names that exact
    /// session and user. Every refusal changes nothing, and
    /// acceptance powers nothing off.
    pub fn shutdown(&mut self, payload: &[u8]) -> Result<ShutdownResult> {
        self.calls += 1;
        let cfg = decode_shutdown_request(payload)?;
        let mut res = ShutdownResult {
            steps: vec![], shut_down: false, established: false,
            refusal: None, session: cfg.session,
            user: cfg.user.clone(), force: cfg.force,
            force_auto_armed: false,
        };
        let refuse = |res: &mut ShutdownResult, why: String| {
            res.steps.push(LogonArmStep { name: "validate", ok: false });
            res.refusal = Some(why);
        };
        if cfg.session == 0 {
            refuse(&mut res, Error::BadSession(0).to_string());
            return Ok(res);
        }
        if cfg.user.is_empty() {
            refuse(&mut res, Error::MissingUser.to_string());
            return Ok(res);
        }
        if check_name("user", &cfg.user).is_err() {
            refuse(&mut res, Error::BadUser(cfg.user.clone()).to_string());
            return Ok(res);
        }
        match self.armed_session {
            None => {
                refuse(&mut res, format!(
                    "no interactive session is armed; refusing shutdown of session {}: there is no session to end and no session-0 fallback (fail closed)",
                    cfg.session));
                return Ok(res);
            }
            Some(armed) if armed != cfg.session => {
                refuse(&mut res, format!(
                    "armed interactive session is {armed}, shutdown names session {}; refusing: one root/session/shell/profile, shutdown ends the armed session or none (fail closed)",
                    cfg.session));
                return Ok(res);
            }
            _ => {}
        }
        if self.armed_user.as_deref() != Some(cfg.user.as_str()) {
            refuse(&mut res, format!(
                "session {} belongs to a different user; refusing shutdown for {:?} (fail closed)",
                cfg.session, cfg.user));
            return Ok(res);
        }
        res.steps.push(LogonArmStep { name: "validate", ok: true });
        res.force_auto_armed = self.armed_force_auto;
        // shutdown-session: the stub session ends; nothing
        // is powered off. Winlogon autologon values +
        // LSA-secret reference persist across shutdown,
        // exactly as on Windows.
        res.steps.push(LogonArmStep { name: "shutdown-session", ok: true });
        self.armed_session = None;
        self.armed_user = None;
        self.armed_sid = None;
        self.armed_profile = None;
        self.armed_force_auto = false;
        res.steps.push(LogonArmStep { name: "disarm-session", ok: true });
        res.shut_down = true;
        Ok(res)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> LogonConfig {
        LogonConfig {
            user: "mikal".into(),
            domain: "RUSTYTREE".into(),
            secret_ref: "lsa:DefaultPassword".into(),
            ..Default::default()
        }
    }

    #[test]
    fn plan_renders_exact_keys_no_password() {
        let p = plan(&good()).unwrap();
        let names: Vec<&str> = p.values.iter().map(|v| v.name).collect();
        assert_eq!(names, ["AutoAdminLogon", "DefaultUserName", "DefaultDomainName"]);
        assert_eq!(p.values[0].kind, "REG_SZ");
        assert_eq!(p.values[0].data, "1");
        assert_eq!(p.deletions, ["DefaultPassword"]);
        let text = p.render();
        assert!(text.contains(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"));
        assert!(text.contains("DefaultPassword DELETE"));
        assert!(!text.contains("ForceAutoLogon REG_SZ"));
        let m = p.manifest();
        assert!(m.contains(r"Microsoft\Windows NT\CurrentVersion\Winlogon\AutoAdminLogon = sz:1"));
        assert!(!m.contains("DefaultPassword ="));
    }

    #[test]
    fn count_and_force_only_when_asked() {
        let mut c = good();
        c.auto_logon_count = Some(3);
        c.force_auto_logon = true;
        let p = plan(&c).unwrap();
        let count = p.values.iter().find(|v| v.name == "AutoLogonCount").unwrap();
        assert_eq!((count.kind, count.data.as_str()), ("REG_DWORD", "3"));
        assert!(p.values.iter().any(|v| v.name == "ForceAutoLogon" && v.data == "1"));
        assert!(p.manifest().contains("AutoLogonCount = dword:3"));
        assert!(p.render().contains("WARNING ForceAutoLogon"));
    }

    #[test]
    fn missing_user_domain_secret_fail_closed() {
        let mut c = good();
        c.user = String::new();
        assert_eq!(plan(&c), Err(Error::MissingUser));
        let mut c = good();
        c.domain = String::new();
        assert_eq!(plan(&c), Err(Error::MissingDomain));
        let mut c = good();
        c.secret_ref = String::new();
        assert_eq!(plan(&c), Err(Error::MissingSecretSource));
        let mut c = good();
        c.secret_ref = "lsa:SomethingElse".into();
        assert!(matches!(plan(&c), Err(Error::BadSecretRef(_))));
        let mut c = good();
        c.user = r"DOMAIN\mikal".into();
        assert!(matches!(plan(&c), Err(Error::BadUser(_))));
    }

    #[test]
    fn count_zero_and_session_zero_refused() {
        let mut c = good();
        c.auto_logon_count = Some(0);
        assert_eq!(plan(&c), Err(Error::BadCount(0)));
        let mut c = good();
        c.target_session = 0;
        assert_eq!(plan(&c), Err(Error::BadSession(0)));
    }

    #[test]
    fn duplicate_or_second_session_refused() {
        let mut c = good();
        c.existing_sessions = vec![1];
        assert!(matches!(plan(&c), Err(Error::SessionAlreadyExists { .. })));
        let mut c = good();
        c.existing_sessions = vec![2];
        assert!(matches!(plan(&c), Err(Error::SessionAlreadyExists { .. })));
    }

    #[test]
    fn nk_overlay_target_refused_software_only() {
        let mut c = good();
        c.target = Target::NkOverlay;
        assert_eq!(plan(&c), Err(Error::OverlayTargetRefused));
    }

    #[test]
    fn hive_fragment_real_regf_readback_no_password() {
        let mut c = good();
        c.auto_logon_count = Some(2);
        let p = plan(&c).unwrap();
        let bytes = apply_to_hive_fragment(&p).unwrap();
        assert_eq!(&bytes[0..4], b"regf");
        // Independent read through donor reader.
        let regf = rt_nk_registry::regf::Regf::parse(&bytes).unwrap();
        let path: Vec<&str> = WINLOGON_KEY_IN_SOFTWARE_HIVE.split('\\').collect();
        let mut buf = vec![0u8; 4096];
        let n = regf.read_value(&path, "DefaultUserName", &mut buf).unwrap();
        assert_eq!(&buf[..n], &sz_bytes("mikal")[..]);
        let n = regf.read_value(&path, "AutoLogonCount", &mut buf).unwrap();
        assert_eq!(&buf[..n], &2u32.to_le_bytes()[..]);
        assert!(regf.read_value(&path, "DefaultPassword", &mut buf).is_err());
    }
    #[test]
    fn arm_wire_roundtrip_plaintext_refused_un_echoed() {
        let cfg = good();
        let payload = encode_arm_request(&cfg).unwrap();
        assert_eq!(decode_arm_request(&payload).unwrap(), cfg);
        let text = String::from_utf8(payload[4..].to_vec()).unwrap();
        assert!(text.contains("secret-ref=lsa:DefaultPassword"));
        // Plaintext field on the wire: refused, value not in error.
        let mut evil = LOGON_ARM_VERSION.to_le_bytes().to_vec();
        evil.extend_from_slice(text.replace(
            "secret-ref=lsa:DefaultPassword",
            "password=hunter2").as_bytes());
        let err = decode_arm_request(&evil).unwrap_err();
        assert_eq!(err, Error::PlaintextPasswordRefused);
        assert!(!err.to_string().contains("hunter2"));
        // Unknown / duplicate keys fail closed.
        let mut unk = payload.clone();
        unk.extend_from_slice(b"bogus=1\n");
        assert!(matches!(decode_arm_request(&unk), Err(Error::Wire(_))));
        let mut dup = payload.clone();
        dup.extend_from_slice(b"user=other\n");
        assert!(matches!(decode_arm_request(&dup), Err(Error::Wire(_))));
    }

    #[test]
    fn arm_stub_success_then_second_session_refused() {
        let payload = encode_arm_request(&good()).unwrap();
        let mut arm = StubNkLogonArm::default();
        let r = arm.apply(&payload).unwrap();
        assert!(r.established);
        assert_eq!(r.steps.len(), LOGON_ARM_STEPS);
        assert!(r.steps.iter().all(|s| s.ok));
        assert!(r.fragment_bytes >= 4096, "real REGF fragment: {}", r.fragment_bytes);
        assert_eq!(arm.armed_session, Some(1));
        assert_eq!(arm.secret_ref.as_deref(), Some("lsa:DefaultPassword"));
        assert!(arm.defaultpassword_deleted);
        assert!(r.render().contains("logon-arm established=true (membrane stub NK"));
        // Second arm over same stub: single-session guard refuses.
        let r2 = arm.apply(&payload).unwrap();
        assert!(!r2.established);
        assert_eq!(r2.steps.len(), 1);
        assert!(r2.refusal.as_deref().unwrap().contains("already exist"));
        // Payload naming an existing second session also refused.
        let mut c = good();
        c.existing_sessions = vec![2];
        let r3 = StubNkLogonArm::default()
            .apply(&encode_arm_request(&c).unwrap()).unwrap();
        assert!(!r3.established);
    }

    #[test]
    fn arm_bad_target_refused_and_unwind_reverse() {
        let mut c = good();
        c.target = Target::NkOverlay;
        let r = StubNkLogonArm::default()
            .apply(&encode_arm_request(&c).unwrap()).unwrap();
        assert!(!r.established);
        assert!(r.refusal.as_deref().unwrap().contains("nk-overlay refused"));
        // Fault at last step: completed steps unwind in exact
        // reverse order and stub state is cleared for a retry.
        let payload = encode_arm_request(&good()).unwrap();
        let mut arm = StubNkLogonArm { fail_at: Some("session-arm"), ..Default::default() };
        let r = arm.apply(&payload).unwrap();
        assert!(!r.established);
        assert_eq!(r.unwound, ["restore-prior-defaultpassword-state",
            "clear-secret-ref", "remove-winlogon-values", "discard-fragment"]);
        assert!(arm.armed_session.is_none() && arm.applied_values.is_empty()
            && arm.secret_ref.is_none() && arm.fragment_bytes == 0
            && !arm.defaultpassword_deleted);
        arm.fail_at = None;
        assert!(arm.apply(&payload).unwrap().established);
    }
    fn armed() -> StubNkLogonArm {
        let mut arm = StubNkLogonArm::default();
        let r = arm.apply(&encode_arm_request(&good()).unwrap()).unwrap();
        assert!(r.established);
        arm
    }
    fn logoff_cfg() -> LogoffConfig {
        LogoffConfig { session: 1, user: "mikal".into(), force: false }
    }

    #[test]
    fn logoff_wire_roundtrip_plaintext_refused_un_echoed() {
        let cfg = logoff_cfg();
        let payload = encode_logoff_request(&cfg).unwrap();
        assert_eq!(decode_logoff_request(&payload).unwrap(), cfg);
        let text = String::from_utf8(payload[4..].to_vec()).unwrap();
        assert_eq!(text, "session=1\nuser=mikal\nforce=0\n");
        let mut evil = LOGOFF_ARM_VERSION.to_le_bytes().to_vec();
        evil.extend_from_slice(text.replace(
            "user=mikal", "password=hunter2").as_bytes());
        let err = decode_logoff_request(&evil).unwrap_err();
        assert_eq!(err, Error::PlaintextPasswordRefused);
        assert!(!err.to_string().contains("hunter2"));
        let mut unk = payload.clone();
        unk.extend_from_slice(b"bogus=1\n");
        assert!(matches!(decode_logoff_request(&unk), Err(Error::Wire(_))));
        let mut dup = payload.clone();
        dup.extend_from_slice(b"session=1\n");
        assert!(matches!(decode_logoff_request(&dup), Err(Error::Wire(_))));
    }

    #[test]
    fn logoff_ends_armed_session_then_rearm_and_second_logoff_refused() {
        let mut arm = armed();
        assert_eq!(arm.armed_user.as_deref(), Some("mikal"));
        let r = arm.logoff(&encode_logoff_request(&logoff_cfg()).unwrap()).unwrap();
        assert!(r.logged_off);
        // Membrane honesty: stub acceptance is not established.
        assert!(!r.established);
        assert_eq!(r.steps.len(), LOGOFF_ARM_STEPS);
        assert!(r.steps.iter().all(|s| s.ok));
        assert!(r.render().contains("logoff established=false (membrane stub NK"));
        assert!(r.render().contains("logged_off=true"));
        assert!(arm.armed_session.is_none() && arm.armed_user.is_none());
        // Autologon values + secret reference persist (Windows).
        assert!(!arm.applied_values.is_empty());
        assert_eq!(arm.secret_ref.as_deref(), Some("lsa:DefaultPassword"));
        // Second logoff: nothing armed, refused, nothing changes.
        let r2 = arm.logoff(&encode_logoff_request(&logoff_cfg()).unwrap()).unwrap();
        assert!(!r2.logged_off && !r2.established);
        assert!(r2.refusal.as_deref().unwrap().contains("no interactive session is armed"));
        // Next logon arm creates the session again (values +
        // secret reference persisted, re-merge idempotent),
        // and it can be logged off again: full lifecycle.
        let r3 = arm.apply(&encode_arm_request(&good()).unwrap()).unwrap();
        assert!(r3.established, "{}", r3.render());
        assert_eq!(arm.armed_session, Some(1));
        let r4 = arm.logoff(&encode_logoff_request(&logoff_cfg()).unwrap()).unwrap();
        assert!(r4.logged_off);
        assert!(arm.armed_session.is_none());
        // Re-provisioning for a different user after logoff
        // overwrites DefaultUserName and arms that user.
        let mut c2 = good();
        c2.user = "other".into();
        assert!(arm.apply(&encode_arm_request(&c2).unwrap()).unwrap().established);
        assert_eq!(arm.armed_user.as_deref(), Some("other"));
        assert!(arm.applied_values.iter()
            .any(|(n, v)| n == "DefaultUserName" && v == "other"));
        let r5 = arm.logoff(&encode_logoff_request(
            &LogoffConfig { user: "other".into(), ..logoff_cfg() })
            .unwrap()).unwrap();
        assert!(r5.logged_off);
    }

    #[test]
    fn logoff_wrong_session_user_and_session_zero_refused_unchanged() {
        let mut arm = armed();
        for (cfg, want) in [
            (LogoffConfig { session: 0, ..logoff_cfg() }, "session 0"),
            (LogoffConfig { session: 2, ..logoff_cfg() }, "armed interactive session is 1"),
            (LogoffConfig { user: "other".into(), ..logoff_cfg() }, "different user"),
            (LogoffConfig { user: String::new(), ..logoff_cfg() }, "no user"),
        ] {
            let r = arm.logoff(&encode_logoff_request(&cfg).unwrap()).unwrap();
            assert!(!r.logged_off, "{cfg:?}");
            assert!(r.refusal.as_deref().unwrap().contains(want),
                "{cfg:?} -> {:?}", r.refusal);
            // Refusal changes nothing: session still armed.
            assert_eq!(arm.armed_session, Some(1));
            assert_eq!(arm.armed_user.as_deref(), Some("mikal"));
        }
        // Force is labeled, never widens who may log off.
        let r = arm.logoff(&encode_logoff_request(
            &LogoffConfig { force: true, ..logoff_cfg() }).unwrap()).unwrap();
        assert!(r.logged_off && r.force);
        assert!(r.render().contains("force=1"));
    }

    #[test]
    fn logoff_force_auto_warns_relogon() {
        let mut c = good();
        c.force_auto_logon = true;
        let mut arm = StubNkLogonArm::default();
        assert!(arm.apply(&encode_arm_request(&c).unwrap()).unwrap().established);
        let r = arm.logoff(&encode_logoff_request(&logoff_cfg()).unwrap()).unwrap();
        assert!(r.logged_off && r.force_auto_relogon);
        assert!(r.render().contains("WARNING ForceAutoLogon=1 was armed"));
    }
    fn shutdown_cfg() -> ShutdownConfig {
        ShutdownConfig { session: 1, user: "mikal".into(), force: false }
    }

    #[test]
    fn shutdown_wire_roundtrip_plaintext_refused_un_echoed() {
        let cfg = shutdown_cfg();
        let payload = encode_shutdown_request(&cfg).unwrap();
        assert_eq!(decode_shutdown_request(&payload).unwrap(), cfg);
        let text = String::from_utf8(payload[4..].to_vec()).unwrap();
        assert_eq!(text, "session=1\nuser=mikal\nforce=0\n");
        let mut evil = SHUTDOWN_ARM_VERSION.to_le_bytes().to_vec();
        evil.extend_from_slice(text.replace(
            "user=mikal", "password=hunter2").as_bytes());
        let err = decode_shutdown_request(&evil).unwrap_err();
        assert_eq!(err, Error::PlaintextPasswordRefused);
        assert!(!err.to_string().contains("hunter2"));
        let mut unk = payload.clone();
        unk.extend_from_slice(b"bogus=1\n");
        assert!(matches!(decode_shutdown_request(&unk), Err(Error::Wire(_))));
        let mut dup = payload.clone();
        dup.extend_from_slice(b"session=1\n");
        assert!(matches!(decode_shutdown_request(&dup), Err(Error::Wire(_))));
    }

    #[test]
    fn shutdown_ends_armed_session_then_rearm_and_second_shutdown_refused() {
        let mut arm = armed();
        assert_eq!(arm.armed_user.as_deref(), Some("mikal"));
        let r = arm.shutdown(&encode_shutdown_request(&shutdown_cfg()).unwrap()).unwrap();
        assert!(r.shut_down);
        // Membrane honesty: stub acceptance is not established.
        assert!(!r.established);
        assert_eq!(r.steps.len(), SHUTDOWN_ARM_STEPS);
        assert!(r.steps.iter().all(|s| s.ok));
        assert!(r.render().contains("shutdown established=false (membrane stub NK"));
        assert!(r.render().contains("shut_down=true"));
        assert!(arm.armed_session.is_none() && arm.armed_user.is_none());
        // Autologon values + secret reference persist (Windows).
        assert!(!arm.applied_values.is_empty());
        assert_eq!(arm.secret_ref.as_deref(), Some("lsa:DefaultPassword"));
        // Second shutdown: nothing armed, refused, nothing changes.
        let r2 = arm.shutdown(&encode_shutdown_request(&shutdown_cfg()).unwrap()).unwrap();
        assert!(!r2.shut_down && !r2.established);
        assert!(r2.refusal.as_deref().unwrap().contains("no interactive session is armed"));
        // Next logon arm (next boot) creates the session
        // again (values + secret reference persisted,
        // re-merge idempotent), and it can be shut down
        // again: full lifecycle.
        let r3 = arm.apply(&encode_arm_request(&good()).unwrap()).unwrap();
        assert!(r3.established, "{}", r3.render());
        assert_eq!(arm.armed_session, Some(1));
        let r4 = arm.shutdown(&encode_shutdown_request(&shutdown_cfg()).unwrap()).unwrap();
        assert!(r4.shut_down);
        assert!(arm.armed_session.is_none());
        // Re-provisioning for a different user after shutdown
        // overwrites DefaultUserName and arms that user.
        let mut c2 = good();
        c2.user = "other".into();
        assert!(arm.apply(&encode_arm_request(&c2).unwrap()).unwrap().established);
        assert_eq!(arm.armed_user.as_deref(), Some("other"));
        assert!(arm.applied_values.iter()
            .any(|(n, v)| n == "DefaultUserName" && v == "other"));
        let r5 = arm.shutdown(&encode_shutdown_request(
            &ShutdownConfig { user: "other".into(), ..shutdown_cfg() })
            .unwrap()).unwrap();
        assert!(r5.shut_down);
    }

    #[test]
    fn shutdown_wrong_session_user_and_session_zero_refused_unchanged() {
        let mut arm = armed();
        for (cfg, want) in [
            (ShutdownConfig { session: 0, ..shutdown_cfg() }, "session 0"),
            (ShutdownConfig { session: 2, ..shutdown_cfg() }, "armed interactive session is 1"),
            (ShutdownConfig { user: "other".into(), ..shutdown_cfg() }, "different user"),
            (ShutdownConfig { user: String::new(), ..shutdown_cfg() }, "no user"),
        ] {
            let r = arm.shutdown(&encode_shutdown_request(&cfg).unwrap()).unwrap();
            assert!(!r.shut_down, "{cfg:?}");
            assert!(r.refusal.as_deref().unwrap().contains(want),
                "{cfg:?} -> {:?}", r.refusal);
            // Refusal changes nothing: session still armed.
            assert_eq!(arm.armed_session, Some(1));
            assert_eq!(arm.armed_user.as_deref(), Some("mikal"));
        }
        // Force is labeled, never widens who may shut down.
        let r = arm.shutdown(&encode_shutdown_request(
            &ShutdownConfig { force: true, ..shutdown_cfg() }).unwrap()).unwrap();
        assert!(r.shut_down && r.force);
        assert!(r.render().contains("force=1"));
    }

    #[test]
    fn shutdown_force_auto_warns_next_boot_autologon() {
        let mut c = good();
        c.force_auto_logon = true;
        let mut arm = StubNkLogonArm::default();
        assert!(arm.apply(&encode_arm_request(&c).unwrap()).unwrap().established);
        let r = arm.shutdown(&encode_shutdown_request(&shutdown_cfg()).unwrap()).unwrap();
        assert!(r.shut_down && r.force_auto_armed);
        assert!(r.render().contains("WARNING ForceAutoLogon=1 was armed"));
        assert!(r.render().contains("nothing was powered off"));
    }

    #[test]
    fn identity_binding_arm_record() {
        // SID+profile ride the arm as a pair; legacy payload
        // without them stays byte-exact and arms unbound.
        let mut cfg = good();
        cfg.sid = "S-1-5-21-111-222-333-1001".into();
        cfg.profile = r"C:\Users\mikal".into();
        let p = plan(&cfg).unwrap();
        assert!(p.render().contains("identity-binding: sid=S-1-5-21-111-222-333-1001"));
        let payload = encode_arm_request(&cfg).unwrap();
        assert_eq!(decode_arm_request(&payload).unwrap(), cfg);
        let mut arm = StubNkLogonArm::default();
        assert!(arm.apply(&payload).unwrap().established);
        assert_eq!(arm.armed_sid.as_deref(), Some(cfg.sid.as_str()));
        assert_eq!(arm.armed_profile.as_deref(), Some(cfg.profile.as_str()));
        // Half-supplied / malformed binding refuses in plan.
        let mut bad = good(); bad.sid = cfg.sid.clone();
        assert!(matches!(plan(&bad), Err(Error::BadIdentity(_))));
        assert!(encode_arm_request(&bad).is_none());
        let mut bad = good();
        bad.sid = "S-1-5".into(); bad.profile = cfg.profile.clone();
        assert!(matches!(plan(&bad), Err(Error::BadIdentity(_))));
        // Legacy unbound: no sid/profile lines on the wire.
        let payload = encode_arm_request(&good()).unwrap();
        assert!(!String::from_utf8_lossy(&payload).contains("sid="));
        let mut arm = StubNkLogonArm::default();
        assert!(arm.apply(&payload).unwrap().established);
        assert!(arm.armed_sid.is_none() && arm.armed_profile.is_none());
    }
}
