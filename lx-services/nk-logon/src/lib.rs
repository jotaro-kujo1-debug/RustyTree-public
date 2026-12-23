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
    pub values: Vec<RegValue>,
    /// Values that must be absent/deleted in the target hive.
    pub deletions: Vec<&'static str>,
    /// Ordered steps, host-side done vs guest-side owed, labeled.
    pub steps: Vec<String>,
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
}
