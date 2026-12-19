//! NK truth snapshot emission (booter rung 2, NK side).
//!
//! Wire format is owned by the Linux booter codec
//! (`boundary-arms/booter-v0/snapshot_codec.py` in the RustyTree
//! tree): an `RTSN` frame, header `<4sHHQQ32sI` (magic, version,
//! flags, epoch, seq, dependency SHA-256, payload length), a
//! SHA-256 integrity digest over header+payload, then the payload
//! (origin, session, user SID, profile path, shell, desktop name,
//! actctx redirections, registry doors, service endpoints,
//! environment; strings are u16 byte-length-prefixed UTF-16LE).
//! This crate is the encoder half only. It mirrors the booter
//! validator rule for rule so NK cannot emit a frame the booter
//! would refuse, and it hard-codes `origin = NK`: there is no
//! synthetic-origin path in kernel code.
//!
//! Anti-fabrication contract:
//!
//! - Every payload field is either a fact NK observed itself
//!   (shell process token/session, registry hive values, a
//!   successful WinSxS DLL open by the shell process after csrss
//!   installed its process activation context, an ALPC endpoint
//!   present in the object namespace) or a host binding supplied
//!   explicitly at launch (epoch, dependency hash, membrane
//!   desktop name -- things NK does not own and must not invent).
//! - [`Collector`] records observations; [`Collector::assemble`]
//!   returns the full list of missing/conflicting facts instead
//!   of a partial snapshot. No zero-filled placeholders: epoch,
//!   seq and session must be positive, hashes non-zero, the
//!   actctx table non-empty.
//! - Encoding a snapshot is not proof it was received or
//!   applied. `heart_backed` is derived by the booter gate from
//!   origin plus live arm-channel provenance; nothing here can
//!   assert it. Until a real boot emits a frame the gate
//!   accepts, the honest label stays `heart_backed=false`.

#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

pub const MAGIC: &[u8; 4] = b"RTSN";
pub const VERSION: u16 = 1;
/// Payload origin byte for a snapshot emitted by NK itself. The
/// booter codec also defines 0 = synthetic test; kernel code has
/// no way to emit that.
pub const ORIGIN_NK: u8 = 1;
pub const MAX_PAYLOAD: usize = 65536;
pub const MAX_ENTRIES: usize = 256;
/// Header bytes before the integrity digest:
/// magic(4) version(2) flags(2) epoch(8) seq(8) dependency(32)
/// payload_len(4).
pub const HEADER_LEN: usize = 60;
pub const INTEGRITY_LEN: usize = 32;

/// Arm kinds the booter codec accepts for service endpoints:
/// 1 SPCall (proven), 2 ProfSvc (designed), 3 DDI assist
/// (proposed), 4 truth pull (proposed). A service with no
/// assigned kind is omitted, never assigned one here.
pub const ARM_KINDS: [u32; 4] = [1, 2, 3, 4];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActCtxRedirection {
    pub assembly: String,
    pub version: [u16; 4],
    pub public_key_token: String,
    pub dll_name: String,
    pub winsxs_relative_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryDoor {
    pub key_path: String,
    pub value_name: String,
    pub value: String,
    pub dependency_sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceEndpoint {
    pub name: String,
    pub arm_kind: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvEntry {
    pub name: String,
    pub value: String,
}

/// Host-supplied binding: values NK does not own. The host
/// launcher chooses the epoch (monotonic across boots), the
/// membrane dependency hash, and the membrane desktop name, and
/// passes them on the kernel command line. Absent or zero
/// binding = no emission, never an invented default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostBinding {
    pub epoch: u64,
    pub dependency_sha256: [u8; 32],
    pub desktop_name: String,
}

/// Session facts the kernel glue gathers from NK state at
/// emission time. Each field is `None`/empty when NK could not
/// read the genuine source; assembly then refuses and names it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionFacts {
    pub session_id: Option<u32>,
    pub user_sid: Option<Vec<u8>>,
    pub profile_path: Option<String>,
    pub shell: Option<String>,
    pub registry_doors: Vec<RegistryDoor>,
    pub services: Vec<ServiceEndpoint>,
    pub environment: Vec<EnvEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub epoch: u64,
    pub seq: u64,
    pub dependency_sha256: [u8; 32],
    pub session_id: u32,
    pub user_sid: Vec<u8>,
    pub profile_path: String,
    pub shell: String,
    pub desktop_name: String,
    pub actctx: Vec<ActCtxRedirection>,
    pub registry_doors: Vec<RegistryDoor>,
    pub services: Vec<ServiceEndpoint>,
    pub environment: Vec<EnvEntry>,
}

/// Why a snapshot was not emitted. Every variant is a refusal,
/// never a repair: the caller logs it and stays membrane-only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Named facts NK has not observed (yet).
    Missing(Vec<&'static str>),
    /// Observed facts contradict each other (e.g. the shell
    /// bound two versions of one assembly DLL).
    Conflict(&'static str),
    /// A gathered value failed codec validation.
    Invalid(&'static str),
}

fn is_zero_hash(hash: &[u8; 32]) -> bool {
    hash.iter().all(|&b| b == 0)
}

fn check_string(value: &str, field: &'static str) -> Result<(), Refusal> {
    if value.is_empty() || value.contains('\0') {
        return Err(Refusal::Invalid(field));
    }
    Ok(())
}

fn validate_sid(sid: &[u8]) -> Result<(), Refusal> {
    if sid.len() < 8 || sid[0] != 1 || sid.len() != 8 + 4 * usize::from(sid[1]) {
        return Err(Refusal::Invalid("user_sid"));
    }
    Ok(())
}

fn validate_actctx(entry: &ActCtxRedirection) -> Result<(), Refusal> {
    check_string(&entry.assembly, "actctx.assembly")?;
    let assembly_ok = entry
        .assembly
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
        && entry
            .assembly
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !assembly_ok {
        return Err(Refusal::Invalid("actctx.assembly"));
    }
    if entry.version == [0, 0, 0, 0] {
        return Err(Refusal::Invalid("actctx.version"));
    }
    if entry.public_key_token.len() != 16
        || !entry
            .public_key_token
            .chars()
            .all(|c| c.is_ascii_hexdigit())
    {
        return Err(Refusal::Invalid("actctx.public_key_token"));
    }
    check_string(&entry.dll_name, "actctx.dll_name")?;
    if entry.dll_name.contains('\\')
        || entry.dll_name.contains('/')
        || !entry.dll_name.to_ascii_lowercase().ends_with(".dll")
    {
        return Err(Refusal::Invalid("actctx.dll_name"));
    }
    let path = &entry.winsxs_relative_path;
    check_string(path, "actctx.winsxs_relative_path")?;
    let parts: Vec<&str> = path.split('\\').collect();
    if parts.len() != 3
        || !parts[0].eq_ignore_ascii_case("winsxs")
        || parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == "..")
        || path.contains(':')
        || path.contains('/')
    {
        return Err(Refusal::Invalid("actctx.winsxs_relative_path"));
    }
    if !parts[2].eq_ignore_ascii_case(&entry.dll_name) {
        return Err(Refusal::Invalid("actctx.path_basename"));
    }
    let folder = parts[1].to_ascii_lowercase();
    let version_str = alloc::format!(
        "{}.{}.{}.{}",
        entry.version[0],
        entry.version[1],
        entry.version[2],
        entry.version[3]
    );
    if !folder.contains(&entry.public_key_token.to_ascii_lowercase())
        || !folder.contains(&version_str)
        || !folder.contains(&entry.assembly.to_ascii_lowercase())
    {
        return Err(Refusal::Invalid("actctx.folder_coherence"));
    }
    Ok(())
}

/// Mirror of the booter codec's `validate_snapshot`. The encoder
/// runs it before writing any byte, so an invalid snapshot is
/// refused in NK instead of on the wire.
pub fn validate(snap: &Snapshot) -> Result<(), Refusal> {
    if snap.epoch == 0 {
        return Err(Refusal::Invalid("epoch"));
    }
    if snap.seq == 0 {
        return Err(Refusal::Invalid("seq"));
    }
    if snap.session_id == 0 {
        return Err(Refusal::Invalid("session_id"));
    }
    if is_zero_hash(&snap.dependency_sha256) {
        return Err(Refusal::Invalid("dependency_sha256"));
    }
    validate_sid(&snap.user_sid)?;
    check_string(&snap.profile_path, "profile_path")?;
    let profile = snap.profile_path.as_bytes();
    if profile.len() < 3
        || !profile[0].is_ascii_alphabetic()
        || profile[1] != b':'
        || profile[2] != b'\\'
        || snap.profile_path.split('\\').any(|p| p == "..")
    {
        return Err(Refusal::Invalid("profile_path"));
    }
    check_string(&snap.shell, "shell")?;
    if snap.shell.split('\\').any(|p| p == "..") {
        return Err(Refusal::Invalid("shell"));
    }
    check_string(&snap.desktop_name, "desktop_name")?;
    if !snap
        .desktop_name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(Refusal::Invalid("desktop_name"));
    }
    if snap.actctx.is_empty() {
        return Err(Refusal::Missing(alloc::vec!["actctx"]));
    }
    for entries in [
        snap.actctx.len(),
        snap.registry_doors.len(),
        snap.services.len(),
        snap.environment.len(),
    ] {
        if entries > MAX_ENTRIES {
            return Err(Refusal::Invalid("entry_count"));
        }
    }
    let mut seen: Vec<(String, String)> = Vec::new();
    for entry in &snap.actctx {
        validate_actctx(entry)?;
        let key = (
            entry.assembly.to_ascii_lowercase(),
            entry.dll_name.to_ascii_lowercase(),
        );
        if seen.contains(&key) {
            return Err(Refusal::Conflict("duplicate actctx redirection"));
        }
        seen.push(key);
    }
    let mut seen: Vec<(String, String)> = Vec::new();
    for door in &snap.registry_doors {
        check_string(&door.key_path, "registry.key_path")?;
        let upper = door.key_path.to_ascii_uppercase();
        if !["HKLM\\", "HKCU\\", "HKU\\", "HKCR\\"]
            .iter()
            .any(|hive| upper.starts_with(hive))
        {
            return Err(Refusal::Invalid("registry.key_path"));
        }
        check_string(&door.value_name, "registry.value_name")?;
        check_string(&door.value, "registry.value")?;
        if is_zero_hash(&door.dependency_sha256) {
            return Err(Refusal::Invalid("registry.dependency_sha256"));
        }
        let key = (
            door.key_path.to_ascii_lowercase(),
            door.value_name.to_ascii_lowercase(),
        );
        if seen.contains(&key) {
            return Err(Refusal::Conflict("duplicate registry door"));
        }
        seen.push(key);
    }
    let mut seen: Vec<String> = Vec::new();
    for svc in &snap.services {
        check_string(&svc.name, "service.name")?;
        if !svc
            .name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        {
            return Err(Refusal::Invalid("service.name"));
        }
        if !ARM_KINDS.contains(&svc.arm_kind) {
            return Err(Refusal::Invalid("service.arm_kind"));
        }
        let key = svc.name.to_ascii_lowercase();
        if seen.contains(&key) {
            return Err(Refusal::Conflict("duplicate service"));
        }
        seen.push(key);
    }
    let mut seen: Vec<String> = Vec::new();
    for env in &snap.environment {
        let name_ok = env
            .name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && env
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !name_ok {
            return Err(Refusal::Invalid("environment.name"));
        }
        check_string(&env.value, "environment.value")?;
        let key = env.name.to_ascii_lowercase();
        if seen.contains(&key) {
            return Err(Refusal::Conflict("duplicate environment entry"));
        }
        seen.push(key);
    }
    Ok(())
}

fn enc_str(out: &mut Vec<u8>, value: &str) -> Result<(), Refusal> {
    let units: Vec<u16> = value.encode_utf16().collect();
    let byte_len = units.len() * 2;
    if byte_len > usize::from(u16::MAX) {
        return Err(Refusal::Invalid("string_too_long"));
    }
    out.extend_from_slice(&(byte_len as u16).to_le_bytes());
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(())
}

fn enc_count(out: &mut Vec<u8>, count: usize) {
    out.extend_from_slice(&(count as u16).to_le_bytes());
}

/// Encode one validated snapshot as an `RTSN` frame byte-identical
/// to the booter codec's `encode_snapshot` for the same fields
/// (origin NK). Refuses instead of emitting an invalid frame.
pub fn encode(snap: &Snapshot) -> Result<Vec<u8>, Refusal> {
    validate(snap)?;
    let mut payload = Vec::new();
    payload.push(ORIGIN_NK);
    payload.extend_from_slice(&snap.session_id.to_le_bytes());
    if snap.user_sid.len() > usize::from(u16::MAX) {
        return Err(Refusal::Invalid("user_sid"));
    }
    payload.extend_from_slice(&(snap.user_sid.len() as u16).to_le_bytes());
    payload.extend_from_slice(&snap.user_sid);
    enc_str(&mut payload, &snap.profile_path)?;
    enc_str(&mut payload, &snap.shell)?;
    enc_str(&mut payload, &snap.desktop_name)?;

    enc_count(&mut payload, snap.actctx.len());
    for entry in &snap.actctx {
        enc_str(&mut payload, &entry.assembly)?;
        for component in entry.version {
            payload.extend_from_slice(&component.to_le_bytes());
        }
        enc_str(&mut payload, &entry.public_key_token)?;
        enc_str(&mut payload, &entry.dll_name)?;
        enc_str(&mut payload, &entry.winsxs_relative_path)?;
    }

    enc_count(&mut payload, snap.registry_doors.len());
    for door in &snap.registry_doors {
        enc_str(&mut payload, &door.key_path)?;
        enc_str(&mut payload, &door.value_name)?;
        enc_str(&mut payload, &door.value)?;
        payload.extend_from_slice(&door.dependency_sha256);
    }

    enc_count(&mut payload, snap.services.len());
    for svc in &snap.services {
        enc_str(&mut payload, &svc.name)?;
        payload.extend_from_slice(&svc.arm_kind.to_le_bytes());
    }

    enc_count(&mut payload, snap.environment.len());
    for env in &snap.environment {
        enc_str(&mut payload, &env.name)?;
        enc_str(&mut payload, &env.value)?;
    }

    if payload.len() > MAX_PAYLOAD {
        return Err(Refusal::Invalid("payload_too_large"));
    }
    let mut frame = Vec::new();
    frame.extend_from_slice(MAGIC);
    frame.extend_from_slice(&VERSION.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes()); // flags, reserved
    frame.extend_from_slice(&snap.epoch.to_le_bytes());
    frame.extend_from_slice(&snap.seq.to_le_bytes());
    frame.extend_from_slice(&snap.dependency_sha256);
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut hasher = Sha256::new();
    hasher.update(&frame);
    hasher.update(&payload);
    frame.extend_from_slice(&hasher.finalize());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Parse a WinSxS DLL path NK observed being opened, e.g.
/// `\??\C:\Windows\WinSxS\amd64_microsoft.windows.common-controls_6595b64144ccf1df_6.0.19041.1110_none_60b5254171f9507e\comctl32.dll`
/// (the logon34 Explorer binding). The folder name is the
/// csrss/sxs-resolved truth: architecture, assembly, public key
/// token, version, language, hash. Returns `None` for anything
/// that is not exactly that shape -- a System32 open, a manifest
/// probe, or a folder this parser cannot read coherently is not
/// a redirection fact.
pub fn parse_winsxs_path(path: &str) -> Option<ActCtxRedirection> {
    let parts: Vec<&str> = path.split('\\').collect();
    // Find the WinSxS component with exactly <folder>\<dll> after it.
    let idx = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("winsxs"))?;
    if parts.len() != idx + 3 {
        return None;
    }
    let folder = parts[idx + 1];
    let dll_name = parts[idx + 2];
    if !dll_name.to_ascii_lowercase().ends_with(".dll") {
        return None;
    }
    // arch_assembly_token_version_lang_hash; assembly itself
    // contains no underscore in SxS folder naming.
    let fields: Vec<&str> = folder.split('_').collect();
    if fields.len() < 6 {
        return None;
    }
    let assembly = fields[1];
    let token = fields[2];
    let version_parts: Vec<&str> = fields[3].split('.').collect();
    if version_parts.len() != 4 {
        return None;
    }
    let mut version = [0u16; 4];
    for (slot, part) in version.iter_mut().zip(version_parts.iter()) {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    let entry = ActCtxRedirection {
        assembly: String::from(assembly),
        version,
        public_key_token: String::from(token),
        dll_name: String::from(dll_name),
        winsxs_relative_path: alloc::format!("WinSxS\\{folder}\\{dll_name}"),
    };
    validate_actctx(&entry).ok()?;
    Some(entry)
}

/// Observed-facts collector. The kernel glue feeds it genuine
/// events; it never invents a field. Session-ready means: the
/// shell process spawned, csrss installed a process activation
/// context into it (PEB write), and the shell then successfully
/// opened at least one WinSxS DLL under that context -- the
/// logon34 evidence shape, recorded instead of only traced.
#[derive(Clone, Debug, Default)]
pub struct Collector {
    shell_pid: Option<u64>,
    actctx_installed_pid: Option<u64>,
    actctx: Vec<ActCtxRedirection>,
    conflict: Option<&'static str>,
}

impl Collector {
    pub const fn new() -> Self {
        Self {
            shell_pid: None,
            actctx_installed_pid: None,
            actctx: Vec::new(),
            conflict: None,
        }
    }

    /// Record the session shell process spawn (`explorer.exe`).
    /// A respawn replaces the previous shell and drops its
    /// actctx observations: they were that process's bindings,
    /// not the new one's.
    pub fn note_shell_spawn(&mut self, pid: u64) {
        if self.shell_pid != Some(pid) {
            self.shell_pid = Some(pid);
            self.actctx_installed_pid = None;
            self.actctx.clear();
            self.conflict = None;
        }
    }

    pub fn shell_pid(&self) -> Option<u64> {
        self.shell_pid
    }

    /// Record csrss writing `PEB.ActivationContextData` into a
    /// target process. Only the shell's install counts toward
    /// session readiness.
    pub fn note_actctx_install(&mut self, target_pid: u64) {
        if self.shell_pid == Some(target_pid) {
            self.actctx_installed_pid = Some(target_pid);
        }
    }

    /// Record a successful file open. Only opens by the shell
    /// process, after its actctx install, of a parseable WinSxS
    /// DLL path become redirection facts. A second, different
    /// version of one assembly DLL bound by the same shell is a
    /// conflict: assembly refuses rather than picking one.
    pub fn note_file_open(&mut self, pid: u64, path: &str, success: bool) {
        if !success || self.shell_pid != Some(pid) || self.actctx_installed_pid != Some(pid) {
            return;
        }
        let Some(entry) = parse_winsxs_path(path) else {
            return;
        };
        for existing in &self.actctx {
            if existing.assembly.eq_ignore_ascii_case(&entry.assembly)
                && existing.dll_name.eq_ignore_ascii_case(&entry.dll_name)
            {
                if existing != &entry {
                    self.conflict = Some("shell bound two versions of one assembly dll");
                }
                return;
            }
        }
        if self.actctx.len() < MAX_ENTRIES {
            self.actctx.push(entry);
        }
    }

    /// Assemble a snapshot from the host binding, the observed
    /// actctx facts, and session facts gathered by the kernel
    /// glue. Returns every missing fact by name; a partial
    /// snapshot is never produced.
    pub fn assemble(
        &self,
        binding: &HostBinding,
        seq: u64,
        facts: SessionFacts,
    ) -> Result<Snapshot, Refusal> {
        if let Some(conflict) = self.conflict {
            return Err(Refusal::Conflict(conflict));
        }
        let mut missing: Vec<&'static str> = Vec::new();
        if binding.epoch == 0 {
            missing.push("host_binding.epoch");
        }
        if is_zero_hash(&binding.dependency_sha256) {
            missing.push("host_binding.dependency_sha256");
        }
        if binding.desktop_name.is_empty() {
            missing.push("host_binding.desktop_name");
        }
        if seq == 0 {
            missing.push("seq");
        }
        if self.shell_pid.is_none() {
            missing.push("shell_process");
        }
        if self.actctx_installed_pid.is_none() {
            missing.push("actctx_install");
        }
        if self.actctx.is_empty() {
            missing.push("actctx_redirections");
        }
        if facts.session_id.is_none() {
            missing.push("session_id");
        }
        if facts.user_sid.is_none() {
            missing.push("user_sid");
        }
        if facts.profile_path.is_none() {
            missing.push("profile_path");
        }
        if facts.shell.is_none() {
            missing.push("shell");
        }
        if !missing.is_empty() {
            return Err(Refusal::Missing(missing));
        }
        let snap = Snapshot {
            epoch: binding.epoch,
            seq,
            dependency_sha256: binding.dependency_sha256,
            session_id: facts.session_id.unwrap_or(0),
            user_sid: facts.user_sid.unwrap_or_default(),
            profile_path: facts.profile_path.unwrap_or_default(),
            shell: facts.shell.unwrap_or_default(),
            desktop_name: binding.desktop_name.clone(),
            actctx: self.actctx.clone(),
            registry_doors: facts.registry_doors,
            services: facts.services,
            environment: facts.environment,
        };
        validate(&snap)?;
        Ok(snap)
    }
}

/// Minimal SHA-256 (FIPS 180-4) for the frame integrity digest
/// and registry-door dependency hashes. Known-answer tested
/// below; the booter recomputes the same digest with hashlib.
pub struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    block_len: usize,
    total_len: u64,
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            block: [0; 64],
            block_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.block_len > 0 {
            let take = (64 - self.block_len).min(data.len());
            self.block[self.block_len..self.block_len + take].copy_from_slice(&data[..take]);
            self.block_len += take;
            data = &data[take..];
            if self.block_len == 64 {
                let block = self.block;
                self.compress(&block);
                self.block_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.block[..data.len()].copy_from_slice(data);
            self.block_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.block_len != 56 {
            self.update(&[0]);
        }
        // Length append must not count toward total_len; write the
        // final block directly instead of via update().
        self.block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.block;
        self.compress(&block);
        let mut out = [0u8; 32];
        for (slot, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state.iter()) {
            slot.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| alloc::format!("{b:02x}")).collect()
    }

    #[test]
    fn sha256_known_answers() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56-byte message: padding spills into a second block.
        assert_eq!(
            hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Streaming in odd chunks equals one shot.
        let mut hasher = Sha256::new();
        for chunk in [
            &b"a"[..],
            b"bcdbcdecdefdefgefghfghighijhijk",
            b"ijkljklmklmnlmnomnopnopq",
        ] {
            hasher.update(chunk);
        }
        assert_eq!(
            hex(&hasher.finalize()),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    const COMCTL32_PATH: &str = r"\??\C:\Windows\WinSxS\amd64_microsoft.windows.common-controls_6595b64144ccf1df_6.0.19041.1110_none_60b5254171f9507e\comctl32.dll";

    #[test]
    fn parses_logon34_comctl32_binding() {
        let entry = parse_winsxs_path(COMCTL32_PATH).expect("parse");
        assert_eq!(entry.assembly, "microsoft.windows.common-controls");
        assert_eq!(entry.version, [6, 0, 19041, 1110]);
        assert_eq!(entry.public_key_token, "6595b64144ccf1df");
        assert_eq!(entry.dll_name, "comctl32.dll");
        assert_eq!(
            entry.winsxs_relative_path,
            r"WinSxS\amd64_microsoft.windows.common-controls_6595b64144ccf1df_6.0.19041.1110_none_60b5254171f9507e\comctl32.dll"
        );
    }

    #[test]
    fn rejects_non_redirection_paths() {
        // System32 v5.82 open: not a WinSxS redirection fact.
        assert_eq!(
            parse_winsxs_path(r"\??\C:\Windows\System32\comctl32.dll"),
            None
        );
        // Manifest probe inside WinSxS: not a DLL.
        assert_eq!(
            parse_winsxs_path(
                r"C:\Windows\WinSxS\Manifests\amd64_microsoft.windows.common-controls_6595b64144ccf1df_6.0.19041.1110_none_60b5254171f9507e.manifest"
            ),
            None
        );
        // Trailing component below the DLL.
        assert_eq!(
            parse_winsxs_path(&alloc::format!("{COMCTL32_PATH}\\extra")),
            None
        );
        // Incoherent folder (bad token).
        assert_eq!(
            parse_winsxs_path(
                r"C:\Windows\WinSxS\amd64_microsoft.windows.common-controls_xyz_6.0.19041.1110_none_60b5254171f9507e\comctl32.dll"
            ),
            None
        );
    }

    fn binding() -> HostBinding {
        HostBinding {
            epoch: 7,
            dependency_sha256: sha256(b"test-dependency"),
            desktop_name: String::from("RustyTree"),
        }
    }

    fn facts() -> SessionFacts {
        // S-1-5-21-1000 shape only, for codec tests; not a claim
        // about any real user.
        let mut sid = vec![1u8, 2, 0, 0, 0, 0, 0, 5];
        sid.extend_from_slice(&21u32.to_le_bytes());
        sid.extend_from_slice(&1000u32.to_le_bytes());
        SessionFacts {
            session_id: Some(1),
            user_sid: Some(sid),
            profile_path: Some(String::from(r"C:\Users\rustytree")),
            shell: Some(String::from("explorer.exe")),
            registry_doors: vec![],
            services: vec![],
            environment: vec![],
        }
    }

    fn ready_collector() -> Collector {
        let mut collector = Collector::new();
        collector.note_shell_spawn(3144);
        collector.note_actctx_install(3144);
        collector.note_file_open(3144, COMCTL32_PATH, true);
        collector
    }

    #[test]
    fn collector_requires_install_before_open() {
        let mut collector = Collector::new();
        collector.note_shell_spawn(3144);
        // Open before csrss installed the process actctx: the
        // binding was not under the generated context, refuse.
        collector.note_file_open(3144, COMCTL32_PATH, true);
        let refusal = collector.assemble(&binding(), 1, facts()).unwrap_err();
        assert_eq!(
            refusal,
            Refusal::Missing(vec!["actctx_install", "actctx_redirections"])
        );
        // Another process's open is not the shell's binding.
        collector.note_actctx_install(3144);
        collector.note_file_open(999, COMCTL32_PATH, true);
        assert!(collector.assemble(&binding(), 1, facts()).is_err());
        // Failed open is not a binding.
        collector.note_file_open(3144, COMCTL32_PATH, false);
        assert!(collector.assemble(&binding(), 1, facts()).is_err());
        collector.note_file_open(3144, COMCTL32_PATH, true);
        assert!(collector.assemble(&binding(), 1, facts()).is_ok());
    }

    #[test]
    fn collector_conflict_and_respawn() {
        let mut collector = ready_collector();
        let v5 = r"C:\Windows\WinSxS\amd64_microsoft.windows.common-controls_6595b64144ccf1df_5.82.19041.1110_none_792d1c772443f647\comctl32.dll";
        collector.note_file_open(3144, v5, true);
        assert!(matches!(
            collector.assemble(&binding(), 1, facts()),
            Err(Refusal::Conflict(_))
        ));
        // Shell respawn drops the old process's observations.
        collector.note_shell_spawn(4000);
        assert_eq!(
            collector.assemble(&binding(), 1, facts()).unwrap_err(),
            Refusal::Missing(vec!["actctx_install", "actctx_redirections"])
        );
    }

    #[test]
    fn assemble_names_every_missing_fact() {
        let collector = Collector::new();
        let empty_binding = HostBinding {
            epoch: 0,
            dependency_sha256: [0; 32],
            desktop_name: String::new(),
        };
        let refusal = collector
            .assemble(&empty_binding, 0, SessionFacts::default())
            .unwrap_err();
        assert_eq!(
            refusal,
            Refusal::Missing(vec![
                "host_binding.epoch",
                "host_binding.dependency_sha256",
                "host_binding.desktop_name",
                "seq",
                "shell_process",
                "actctx_install",
                "actctx_redirections",
                "session_id",
                "user_sid",
                "profile_path",
                "shell",
            ])
        );
    }

    #[test]
    fn encode_frame_shape_and_origin() {
        let snap = ready_collector()
            .assemble(&binding(), 1, facts())
            .expect("assemble");
        let frame = encode(&snap).expect("encode");
        assert_eq!(&frame[0..4], b"RTSN");
        assert_eq!(u16::from_le_bytes(frame[4..6].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(frame[6..8].try_into().unwrap()), 0);
        assert_eq!(u64::from_le_bytes(frame[8..16].try_into().unwrap()), 7);
        assert_eq!(u64::from_le_bytes(frame[16..24].try_into().unwrap()), 1);
        let payload_len = u32::from_le_bytes(frame[56..60].try_into().unwrap()) as usize;
        assert_eq!(frame.len(), HEADER_LEN + INTEGRITY_LEN + payload_len);
        // Integrity is sha256(header || payload), as the booter
        // codec recomputes it.
        let mut hasher = Sha256::new();
        hasher.update(&frame[..HEADER_LEN]);
        hasher.update(&frame[HEADER_LEN + INTEGRITY_LEN..]);
        assert_eq!(
            &frame[HEADER_LEN..HEADER_LEN + INTEGRITY_LEN],
            &hasher.finalize()
        );
        // Payload origin byte is NK (1), never synthetic (0).
        assert_eq!(frame[HEADER_LEN + INTEGRITY_LEN], ORIGIN_NK);
    }

    #[test]
    fn encode_refuses_placeholders() {
        let mut snap = ready_collector()
            .assemble(&binding(), 1, facts())
            .expect("assemble");
        snap.epoch = 0;
        assert_eq!(encode(&snap), Err(Refusal::Invalid("epoch")));
        snap.epoch = 7;
        snap.dependency_sha256 = [0; 32];
        assert_eq!(encode(&snap), Err(Refusal::Invalid("dependency_sha256")));
        snap.dependency_sha256 = sha256(b"test-dependency");
        snap.actctx.clear();
        assert_eq!(encode(&snap), Err(Refusal::Missing(vec!["actctx"])));
        snap.actctx = ready_collector().actctx;
        snap.session_id = 0;
        assert_eq!(encode(&snap), Err(Refusal::Invalid("session_id")));
    }
}
