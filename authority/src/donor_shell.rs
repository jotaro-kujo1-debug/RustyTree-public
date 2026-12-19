//! Donor-pattern guest-shell provisioning: config validator + compose
//! renderer for a loopback-only Windows guest shell.
//!
//! Original Rust written for RustyTree. No donor code is copied; only
//! well-known *patterns* are adapted, each credited to its source:
//! - dockur/windows (MIT) — provision a Windows guest from a declarative
//!   compose file with CPU/RAM/storage knobs and a published display
//!   port; here the published ports bind loopback only, never the LAN.
//! - WinBoat (MIT) — per-app window mirroring from a Windows guest onto
//!   the Linux desktop plus a guest agent the host polls for health;
//!   here [`WindowMirror`] descriptors + a bearer-required loopback
//!   [`HealthEndpoint`] descriptor.
//! - WSLg (MIT) — guest windows as first-class host Wayland surfaces
//!   with per-window DPI scaling and an explicit clipboard policy.
//! - accel-lsw (Apache-2.0) — a local guest shell kept alive by a
//!   supervisor health check with a restart policy, sized to its host.
//! - neptune (no license stated) — pattern only, no code/text taken:
//!   refuse provisioning when a capability is not proven on the host
//!   instead of silently degrading to a lesser mode.
//! - microsoft/WSL relay (unverified) — pattern only, treated as
//!   unverified: a host/guest relay endpoint descriptor naming its
//!   bind, path, and authentication requirement up front for audit.
//!
//! Relevance: the translator route still needs an oracle guest shell
//! for module-truth checks, and it must never be LAN-reachable, never
//! boot with default credentials, and never claim GPU acceleration
//! (Venus/VirGL) unproven on the host. Std-only core, not yet wired
//! into `lib.rs`. Honesty rules: a non-loopback bind, a default/weak
//! credential, and an unproven GPU mode are refused loudly, never
//! rewritten or silently downgraded; the rendered compose file never
//! contains the guest password or a bearer token (env references only).

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::fmt;
use std::net::IpAddr;

pub const MIN_CPU_CORES: u32 = 1;
pub const MAX_CPU_CORES: u32 = 16;
pub const MIN_RAM_MIB: u32 = 2_048;
pub const MAX_RAM_MIB: u32 = 65_536;
pub const RAM_STEP_MIB: u32 = 256;
pub const MIN_RAM_PER_CORE_MIB: u32 = 512;
pub const MIN_STORAGE_GIB: u32 = 20;
pub const MAX_STORAGE_GIB: u32 = 1_024;
pub const MIN_PORT: u16 = 1_024;
pub const MAX_MIRRORS: usize = 32;
pub const MIN_WINDOW_PX: u32 = 320;
pub const MAX_WINDOW_WIDTH_PX: u32 = 7_680;
pub const MAX_WINDOW_HEIGHT_PX: u32 = 4_320;
pub const ALLOWED_DPI_PERCENT: [u16; 10] = [50, 75, 100, 125, 150, 175, 200, 250, 300, 400];
pub const MIN_PASSWORD_LEN: usize = 12;
pub const GUEST_DISPLAY_PORT: u16 = 3_389;
pub const GUEST_AGENT_PORT: u16 = 8_765;

/// Documented guest-image defaults / equally common passwords (lowercased).
const DEFAULT_PASSWORDS: [&str; 22] = [
    "", "password", "password123", "passw0rd", "p@ssw0rd", "admin", "administrator",
    "changeme", "letmein", "guest", "user", "windows", "dockur", "winboat", "123456",
    "12345678", "123456789012", "qwerty", "qwerty123456", "default", "secret", "welcome12345",
];
/// Built-in/default accounts whose use signals an unprovisioned image.
const RESERVED_USERNAMES: [&str; 8] = [
    "administrator", "admin", "guest", "root", "system", "defaultuser0", "user", "windows",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellError {
    /// Not a loopback IP literal (LAN, wildcard, public, or a hostname
    /// whose resolution cannot be proven loopback at validate time).
    NonLoopbackBind { field: &'static str, host: String },
    InvalidPort { field: &'static str, port: u16 },
    PortCollision { port: u16 },
    DefaultCredential { reason: String },
    WeakPassword { reason: String },
    InvalidUsername { username: String },
    InvalidName { field: &'static str, value: String },
    InvalidImage { image: String, reason: String },
    CpuOutOfBounds { cores: u32 },
    RamOutOfBounds { ram_mib: u32, reason: String },
    StorageOutOfBounds { storage_gib: u32 },
    ExceedsHost { field: &'static str, asked: u32, host: u32 },
    InvalidHostCaps { reason: String },
    InvalidKeepAlive { reason: String },
    /// GPU mode not proven on this host; never downgraded to software.
    UnsupportedGpu { mode: GpuMode },
    InvalidMirror { app_id: String, reason: String },
    DuplicateMirrorApp { app_id: String },
    DuplicateSurface { surface_id: u64 },
    TooManyMirrors { count: usize },
    ClipboardAckRequired { app_id: String },
    BearerRequired,
    InvalidHealthEndpoint { reason: String },
    HealthPortMismatch { health_port: u16, agent_port: u16 },
    InvalidSharedDir { path: String, reason: String },
    UnknownValue { field: &'static str, value: String },
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use ShellError::*;
        let msg = match self {
            NonLoopbackBind { field, host } => format!("{field} bind {host:?} refused: guest shell binds loopback only, never LAN"),
            InvalidPort { field, port } => format!("{field} port {port} refused: must be >= {MIN_PORT}"),
            PortCollision { port } => format!("display and agent ports collide on {port}"),
            DefaultCredential { reason } => format!("default credential refused: {reason}"),
            WeakPassword { reason } => format!("weak password refused: {reason}"),
            InvalidUsername { username } => format!("invalid guest username {username:?}"),
            InvalidName { field, value } => format!("invalid {field} {value:?}: expected a lowercase slug"),
            InvalidImage { image, reason } => format!("invalid guest image {image:?}: {reason}"),
            CpuOutOfBounds { cores } => format!("cpu cores {cores} out of bounds {MIN_CPU_CORES}..={MAX_CPU_CORES}"),
            RamOutOfBounds { ram_mib, reason } => format!("ram {ram_mib} MiB refused: {reason}"),
            StorageOutOfBounds { storage_gib } => format!("storage {storage_gib} GiB out of bounds {MIN_STORAGE_GIB}..={MAX_STORAGE_GIB}"),
            ExceedsHost { field, asked, host } => format!("{field} asks {asked} but host offers {host}"),
            InvalidHostCaps { reason } => format!("invalid host caps: {reason}"),
            InvalidKeepAlive { reason } => format!("invalid keep-alive setting: {reason}"),
            UnsupportedGpu { mode } => format!("gpu mode {} refused: not proven on this host, no silent downgrade", mode.as_str()),
            InvalidMirror { app_id, reason } => format!("invalid window mirror {app_id:?}: {reason}"),
            DuplicateMirrorApp { app_id } => format!("duplicate window mirror app id {app_id:?}"),
            DuplicateSurface { surface_id } => format!("duplicate Wayland surface id {surface_id}"),
            TooManyMirrors { count } => format!("{count} window mirrors exceeds max {MAX_MIRRORS}"),
            ClipboardAckRequired { app_id } => format!("mirror {app_id:?} wants bidirectional clipboard without explicit acknowledgement"),
            BearerRequired => "guest agent health endpoint must require a bearer token".to_string(),
            InvalidHealthEndpoint { reason } => format!("invalid health endpoint: {reason}"),
            HealthPortMismatch { health_port, agent_port } => format!("health endpoint port {health_port} does not match agent port {agent_port}"),
            InvalidSharedDir { path, reason } => format!("invalid shared dir {path:?}: {reason}"),
            UnknownValue { field, value } => format!("unknown {field} value {value:?}"),
        };
        write!(f, "{msg}")
    }
}
impl std::error::Error for ShellError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuMode { None, Venus, Virgl }
impl GpuMode {
    pub fn as_str(self) -> &'static str {
        match self { GpuMode::None => "none", GpuMode::Venus => "venus", GpuMode::Virgl => "virgl" }
    }
    pub fn parse(value: &str) -> Result<Self, ShellError> {
        match value {
            "none" => Ok(GpuMode::None), "venus" => Ok(GpuMode::Venus), "virgl" => Ok(GpuMode::Virgl),
            other => Err(ShellError::UnknownValue { field: "gpu mode", value: other.to_string() }),
        }
    }
    pub fn needs_dri_device(self) -> bool { !matches!(self, GpuMode::None) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardPolicy { Disabled, HostToGuest, GuestToHost, Bidirectional }
impl ClipboardPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            ClipboardPolicy::Disabled => "disabled", ClipboardPolicy::HostToGuest => "host-to-guest",
            ClipboardPolicy::GuestToHost => "guest-to-host", ClipboardPolicy::Bidirectional => "bidirectional",
        }
    }
    pub fn parse(value: &str) -> Result<Self, ShellError> {
        match value {
            "disabled" => Ok(ClipboardPolicy::Disabled),
            "host-to-guest" => Ok(ClipboardPolicy::HostToGuest),
            "guest-to-host" => Ok(ClipboardPolicy::GuestToHost),
            "bidirectional" => Ok(ClipboardPolicy::Bidirectional),
            other => Err(ShellError::UnknownValue { field: "clipboard policy", value: other.to_string() }),
        }
    }
}
/// Clipboard sharing is opt-in, never the default.
impl Default for ClipboardPolicy { fn default() -> Self { ClipboardPolicy::Disabled } }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeepAliveAction {
    /// Report unhealthy; a human decides what happens next.
    NotifyOnly,
    /// Restart the guest shell when health checks keep failing.
    RestartGuest,
}
impl KeepAliveAction {
    pub fn as_str(self) -> &'static str {
        match self { KeepAliveAction::NotifyOnly => "notify-only", KeepAliveAction::RestartGuest => "restart-guest" }
    }
}

/// What has actually been proven on this machine. The GPU flags are set
/// only after a real accelerated frame on this host; until then a
/// Venus/VirGL request is refused, not faked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostCaps {
    pub cpu_cores: u32, pub ram_mib: u32, pub storage_free_gib: u32,
    pub venus_proven: bool, pub virgl_proven: bool,
}
impl HostCaps {
    /// Conservative caps for a modest host, no GPU mode proven.
    pub fn modest() -> Self {
        HostCaps { cpu_cores: 4, ram_mib: 16_384, storage_free_gib: 128, venus_proven: false, virgl_proven: false }
    }
    fn validate(&self) -> Result<(), ShellError> {
        let bad = |reason: String| ShellError::InvalidHostCaps { reason };
        if self.cpu_cores == 0 { return Err(bad("host cpu_cores is 0".to_string())); }
        if self.ram_mib < MIN_RAM_MIB { return Err(bad(format!("host ram {} MiB below guest minimum", self.ram_mib))); }
        if self.storage_free_gib < MIN_STORAGE_GIB {
            return Err(bad(format!("host free storage {} GiB below guest minimum", self.storage_free_gib)));
        }
        Ok(())
    }
    fn gpu_proven(&self, mode: GpuMode) -> bool {
        match mode { GpuMode::None => true, GpuMode::Venus => self.venus_proven, GpuMode::Virgl => self.virgl_proven }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    pub enabled: bool, pub interval_secs: u32, pub max_missed: u32, pub action: KeepAliveAction,
}
impl KeepAlive {
    pub fn off() -> Self { KeepAlive { enabled: false, interval_secs: 0, max_missed: 0, action: KeepAliveAction::NotifyOnly } }
    pub fn on(interval_secs: u32, max_missed: u32, action: KeepAliveAction) -> Self {
        KeepAlive { enabled: true, interval_secs, max_missed, action }
    }
    fn validate(&self) -> Result<(), ShellError> {
        if !self.enabled { return Ok(()); }
        let bad = |reason: String| ShellError::InvalidKeepAlive { reason };
        if !(5..=300).contains(&self.interval_secs) { return Err(bad(format!("interval {}s outside 5..=300", self.interval_secs))); }
        if !(1..=10).contains(&self.max_missed) { return Err(bad(format!("max_missed {} outside 1..=10", self.max_missed))); }
        Ok(())
    }
    fn restart_policy(&self) -> &'static str {
        match (self.enabled, self.action) { (true, KeepAliveAction::RestartGuest) => "unless-stopped", _ => "no" }
    }
}
impl Default for KeepAlive { fn default() -> Self { KeepAlive::off() } }

/// Per-app window mirror descriptor (WinBoat / WSLg pattern).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowMirror {
    pub app_id: String,             // stable slug naming the guest app
    pub title: String,              // human title on the host surface
    pub wayland_surface_id: u64,    // host surface; 0 (null) is refused
    pub width_px: u32, pub height_px: u32,
    pub dpi_percent: u16,           // 100 = 1.0x, 125 = 1.25x
    pub clipboard: ClipboardPolicy,
}
impl WindowMirror {
    pub fn validate(&self) -> Result<(), ShellError> {
        let bad = |reason: String| ShellError::InvalidMirror { app_id: self.app_id.clone(), reason };
        if !is_slug(&self.app_id) { return Err(bad("app_id must be a lowercase slug".to_string())); }
        if self.title.is_empty() || self.title.chars().count() > 80 { return Err(bad("title must be 1..=80 characters".to_string())); }
        if self.title.chars().any(|c| c.is_control()) { return Err(bad("title contains control characters".to_string())); }
        if self.wayland_surface_id == 0 { return Err(bad("wayland_surface_id 0 is the null surface".to_string())); }
        if !(MIN_WINDOW_PX..=MAX_WINDOW_WIDTH_PX).contains(&self.width_px) {
            return Err(bad(format!("width {}px outside {MIN_WINDOW_PX}..={MAX_WINDOW_WIDTH_PX}", self.width_px)));
        }
        if !(MIN_WINDOW_PX..=MAX_WINDOW_HEIGHT_PX).contains(&self.height_px) {
            return Err(bad(format!("height {}px outside {MIN_WINDOW_PX}..={MAX_WINDOW_HEIGHT_PX}", self.height_px)));
        }
        if !ALLOWED_DPI_PERCENT.contains(&self.dpi_percent) {
            return Err(bad(format!("dpi {}% not in allowed set {ALLOWED_DPI_PERCENT:?}", self.dpi_percent)));
        }
        Ok(())
    }
    /// Logical (host-side) size after DPI scaling, never below 1px.
    pub fn logical_size(&self) -> (u32, u32) {
        let scale = |px: u32| ((px as u64 * 100) / self.dpi_percent.max(1) as u64).max(1) as u32;
        (scale(self.width_px), scale(self.height_px))
    }
    fn label_value(&self) -> String {
        format!("surface={};dpi={};clipboard={};size={}x{}", self.wayland_surface_id,
                self.dpi_percent, self.clipboard.as_str(), self.width_px, self.height_px)
    }
}

/// Guest agent health endpoint descriptor (WinBoat / WSL relay pattern).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthEndpoint {
    pub bind_host: String,   // loopback IP literal only; hostnames refused
    pub port: u16, pub path: String,
    /// Must be true: even on loopback, any local process could otherwise
    /// drive the guest through an unauthenticated agent endpoint.
    pub bearer_required: bool,
    /// Env var carrying the bearer token; the value never lives here or
    /// in the rendered compose file.
    pub bearer_env: String,
}
impl HealthEndpoint {
    pub fn validate(&self) -> Result<(), ShellError> {
        require_loopback("health endpoint", &self.bind_host)?;
        if self.port < MIN_PORT { return Err(ShellError::InvalidPort { field: "health endpoint", port: self.port }); }
        if !self.bearer_required { return Err(ShellError::BearerRequired); }
        let bad = |reason: String| ShellError::InvalidHealthEndpoint { reason };
        if !is_env_name(&self.bearer_env) { return Err(bad(format!("bearer_env {:?} is not an env var name", self.bearer_env))); }
        if !self.path.starts_with('/') || self.path.len() > 128
            || self.path.contains(['?', '#', ' ', '\t', '\n'])
            || self.path.split('/').any(|seg| seg == "..")
        {
            return Err(bad(format!("path {:?} must be a plain absolute path", self.path)));
        }
        Ok(())
    }
    pub fn url(&self) -> String {
        format!("http://{}:{}/{}", host_for_bind(&self.bind_host), self.port, self.path.trim_start_matches('/'))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDir { pub host_path: String, pub read_only: bool } // read-only unless asked
impl SharedDir {
    fn validate(&self) -> Result<(), ShellError> {
        let bad = |reason: &str| ShellError::InvalidSharedDir { path: self.host_path.clone(), reason: reason.to_string() };
        if !self.host_path.starts_with('/') { return Err(bad("host path must be absolute")); }
        if self.host_path == "/" { return Err(bad("refusing to share the host root")); }
        if self.host_path.contains([':', '\n', '\r']) { return Err(bad("host path contains a compose separator or newline")); }
        if self.host_path.split('/').any(|seg| seg == "..") { return Err(bad("host path contains a .. component")); }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestShellConfig {
    pub name: String, pub image: String, pub username: String,
    /// Validated here, never rendered (compose uses `${GUEST_PASSWORD:?..}`).
    pub password: String,
    pub bind_host: String, // loopback IP literal for display/agent ports
    pub display_port: u16, pub agent_port: u16,
    pub cpu_cores: u32, pub ram_mib: u32, pub storage_gib: u32,
    pub volume_name: String, pub keep_alive: KeepAlive, pub gpu: GpuMode,
    pub mirrors: Vec<WindowMirror>, pub health: HealthEndpoint,
    /// Explicit acknowledgement required for any bidirectional clipboard.
    pub clipboard_bidirectional_ack: bool,
    pub shared_dir: Option<SharedDir>,
}
impl GuestShellConfig {
    /// Loopback-only baseline. The password is deliberately empty: the
    /// baseline does not validate until a real credential is set, so
    /// there is no default to forget to change.
    pub fn baseline(name: &str, image: &str) -> Self {
        GuestShellConfig {
            name: name.to_string(), image: image.to_string(),
            username: "shelluser".to_string(), password: String::new(),
            bind_host: "127.0.0.1".to_string(), display_port: 13_389, agent_port: 18_765,
            cpu_cores: 2, ram_mib: 4_096, storage_gib: 64,
            volume_name: format!("{name}-storage"),
            keep_alive: KeepAlive::on(30, 3, KeepAliveAction::RestartGuest),
            gpu: GpuMode::None, mirrors: Vec::new(),
            health: HealthEndpoint { bind_host: "127.0.0.1".to_string(), port: 18_765,
                path: "/health".to_string(), bearer_required: true, bearer_env: "GUEST_AGENT_TOKEN".to_string() },
            clipboard_bidirectional_ack: false, shared_dir: None,
        }
    }

    pub fn validate(&self, host: &HostCaps) -> Result<ValidatedShell, ShellError> {
        host.validate()?;
        let mut warnings: Vec<String> = Vec::new();
        if !is_slug(&self.name) { return Err(ShellError::InvalidName { field: "name", value: self.name.clone() }); }
        if !is_slug(&self.volume_name) { return Err(ShellError::InvalidName { field: "volume_name", value: self.volume_name.clone() }); }
        validate_image(&self.image)?;
        validate_credentials(&self.username, &self.password)?;
        require_loopback("guest shell", &self.bind_host)?;
        for (field, port) in [("display", self.display_port), ("agent", self.agent_port)] {
            if port < MIN_PORT { return Err(ShellError::InvalidPort { field, port }); }
        }
        if self.display_port == self.agent_port { return Err(ShellError::PortCollision { port: self.display_port }); }
        if !(MIN_CPU_CORES..=MAX_CPU_CORES).contains(&self.cpu_cores) {
            return Err(ShellError::CpuOutOfBounds { cores: self.cpu_cores });
        }
        if self.cpu_cores > host.cpu_cores {
            return Err(ShellError::ExceedsHost { field: "cpu_cores", asked: self.cpu_cores, host: host.cpu_cores });
        }
        let ram_bad = |reason: String| ShellError::RamOutOfBounds { ram_mib: self.ram_mib, reason };
        if !(MIN_RAM_MIB..=MAX_RAM_MIB).contains(&self.ram_mib) {
            return Err(ram_bad(format!("outside {MIN_RAM_MIB}..={MAX_RAM_MIB} MiB")));
        }
        if self.ram_mib % RAM_STEP_MIB != 0 { return Err(ram_bad(format!("not a multiple of {RAM_STEP_MIB} MiB"))); }
        if self.ram_mib < self.cpu_cores * MIN_RAM_PER_CORE_MIB {
            return Err(ram_bad(format!("below {MIN_RAM_PER_CORE_MIB} MiB per core for {} cores", self.cpu_cores)));
        }
        if self.ram_mib > host.ram_mib {
            return Err(ShellError::ExceedsHost { field: "ram_mib", asked: self.ram_mib, host: host.ram_mib });
        }
        if !(MIN_STORAGE_GIB..=MAX_STORAGE_GIB).contains(&self.storage_gib) {
            return Err(ShellError::StorageOutOfBounds { storage_gib: self.storage_gib });
        }
        if self.storage_gib > host.storage_free_gib {
            return Err(ShellError::ExceedsHost { field: "storage_gib", asked: self.storage_gib, host: host.storage_free_gib });
        }
        self.keep_alive.validate()?;
        if !self.keep_alive.enabled { warnings.push("keep-alive is off; a hung guest will not be detected".to_string()); }
        if !host.gpu_proven(self.gpu) { return Err(ShellError::UnsupportedGpu { mode: self.gpu }); }
        if self.gpu == GpuMode::None { warnings.push("gpu mode none: software rendering only".to_string()); }
        if self.mirrors.len() > MAX_MIRRORS { return Err(ShellError::TooManyMirrors { count: self.mirrors.len() }); }
        let mut apps: BTreeSet<&str> = BTreeSet::new();
        let mut surfaces: BTreeSet<u64> = BTreeSet::new();
        for mirror in &self.mirrors {
            mirror.validate()?;
            if !apps.insert(mirror.app_id.as_str()) { return Err(ShellError::DuplicateMirrorApp { app_id: mirror.app_id.clone() }); }
            if !surfaces.insert(mirror.wayland_surface_id) { return Err(ShellError::DuplicateSurface { surface_id: mirror.wayland_surface_id }); }
            if mirror.clipboard == ClipboardPolicy::Bidirectional {
                if !self.clipboard_bidirectional_ack { return Err(ShellError::ClipboardAckRequired { app_id: mirror.app_id.clone() }); }
                warnings.push(format!("mirror {} shares the clipboard both ways", mirror.app_id));
            }
        }
        self.health.validate()?;
        if self.health.port != self.agent_port {
            return Err(ShellError::HealthPortMismatch { health_port: self.health.port, agent_port: self.agent_port });
        }
        if self.health.bind_host != self.bind_host {
            warnings.push("health endpoint binds a different loopback address than the shell".to_string());
        }
        if let Some(shared) = &self.shared_dir {
            shared.validate()?;
            if !shared.read_only { warnings.push(format!("shared dir {} is writable from the guest", shared.host_path)); }
        }
        Ok(ValidatedShell { config: self.clone(), warnings })
    }
}

/// Secret-free summary safe to log or report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSummary {
    pub name: String, pub bind_host: String, pub display_port: u16, pub agent_port: u16,
    pub cpu_cores: u32, pub ram_mib: u32, pub storage_gib: u32, pub gpu: GpuMode,
    pub mirror_count: usize, pub health_url: String, pub warning_count: usize,
}

/// The only thing the renderer accepts: a config that passed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedShell { config: GuestShellConfig, warnings: Vec<String> }
impl ValidatedShell {
    pub fn config(&self) -> &GuestShellConfig { &self.config }
    pub fn warnings(&self) -> &[String] { &self.warnings }
    pub fn summary(&self) -> ShellSummary {
        let c = &self.config;
        ShellSummary { name: c.name.clone(), bind_host: c.bind_host.clone(),
            display_port: c.display_port, agent_port: c.agent_port, cpu_cores: c.cpu_cores,
            ram_mib: c.ram_mib, storage_gib: c.storage_gib, gpu: c.gpu,
            mirror_count: c.mirrors.len(), health_url: c.health.url(), warning_count: self.warnings.len() }
    }
    /// Deterministic compose rendering: ports publish on the validated
    /// loopback bind only; password and bearer token are env references.
    pub fn render_compose(&self) -> String {
        let c = &self.config;
        let mut l: Vec<String> = vec![
            "# Generated by RustyTree donor_shell. Loopback-only; do not widen binds.".into(),
            "services:".into(), "  guest-shell:".into(),
            format!("    image: {}", yaml_quote(&c.image)),
            format!("    container_name: {}", yaml_quote(&c.name)),
            format!("    restart: {}", yaml_quote(c.keep_alive.restart_policy())),
            "    environment:".into(),
            format!("      GUEST_USERNAME: {}", yaml_quote(&c.username)),
            "      GUEST_PASSWORD: \"${GUEST_PASSWORD:?set GUEST_PASSWORD before starting}\"".into(),
            format!("      GUEST_CPU_CORES: {}", yaml_quote(&c.cpu_cores.to_string())),
            format!("      GUEST_RAM_MIB: {}", yaml_quote(&c.ram_mib.to_string())),
            format!("      GUEST_STORAGE_GIB: {}", yaml_quote(&c.storage_gib.to_string())),
            format!("      GUEST_GPU_MODE: {}", yaml_quote(c.gpu.as_str())),
            format!("      GUEST_KEEP_ALIVE: {}", yaml_quote(if c.keep_alive.enabled { c.keep_alive.action.as_str() } else { "off" })),
            format!("      {env}: \"${{{env}:?set {env} before starting}}\"", env = c.health.bearer_env),
            "    ports:".into(),
            format!("      - {}", yaml_quote(&format!("{}:{}:{}", host_for_bind(&c.bind_host), c.display_port, GUEST_DISPLAY_PORT))),
            format!("      - {}", yaml_quote(&format!("{}:{}:{}", host_for_bind(&c.bind_host), c.agent_port, GUEST_AGENT_PORT))),
            "    volumes:".into(),
            format!("      - {}", yaml_quote(&format!("{}:/storage", c.volume_name))),
        ];
        if let Some(shared) = &c.shared_dir {
            let mode = if shared.read_only { ":ro" } else { "" };
            l.push(format!("      - {}", yaml_quote(&format!("{}:/shared{}", shared.host_path, mode))));
        }
        if c.gpu.needs_dri_device() {
            l.push("    devices:".into());
            l.push("      - \"/dev/dri:/dev/dri\"".into());
        }
        l.push("    security_opt:".into());
        l.push("      - \"no-new-privileges:true\"".into());
        if c.keep_alive.enabled {
            l.push("    healthcheck:".into());
            l.push(format!("      test: [\"CMD-SHELL\", \"curl -fsS -H \\\"Authorization: Bearer $${env}\\\" {url}\"]",
                           env = c.health.bearer_env, url = c.health.url()));
            l.push(format!("      interval: {}s", c.keep_alive.interval_secs));
            l.push("      timeout: 5s".into());
            l.push(format!("      retries: {}", c.keep_alive.max_missed));
        }
        if !c.mirrors.is_empty() {
            l.push("    labels:".into());
            for m in &c.mirrors {
                l.push(format!("      rustytree.mirror.{}: {}", m.app_id, yaml_quote(&m.label_value())));
            }
        }
        l.push("volumes:".into());
        l.push(format!("  {}:", c.volume_name));
        l.join("\n") + "\n"
    }
}

/// Loopback IP literals only (127.0.0.0/8 or ::1); wildcards, LAN/public
/// addresses, and hostnames are all refused.
fn require_loopback(field: &'static str, host: &str) -> Result<IpAddr, ShellError> {
    match host.parse::<IpAddr>() {
        Ok(ip) if ip.is_loopback() => Ok(ip),
        _ => Err(ShellError::NonLoopbackBind { field, host: host.to_string() }),
    }
}
fn is_slug(value: &str) -> bool {
    !value.is_empty() && value.len() <= 48 && !value.ends_with('-')
        && value.chars().next().map(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).unwrap_or(false)
        && value.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}
fn is_env_name(value: &str) -> bool {
    (3..=64).contains(&value.len())
        && value.chars().next().map(|c| c.is_ascii_uppercase() || c == '_').unwrap_or(false)
        && value.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}
fn validate_image(image: &str) -> Result<(), ShellError> {
    let bad = |reason: &str| ShellError::InvalidImage { image: image.to_string(), reason: reason.to_string() };
    if image.is_empty() || image.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad("image is empty or contains whitespace"));
    }
    if let Some((_, digest)) = image.split_once("@sha256:") {
        if digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()) { return Ok(()); }
        return Err(bad("sha256 digest must be 64 hex characters"));
    }
    // Tag must sit in the last path segment, so a registry port
    // (localhost:5000/img) is not mistaken for a tag.
    match image.rsplit('/').next().unwrap_or(image).rsplit_once(':') {
        None => Err(bad("image must carry an explicit tag or digest")),
        Some((_, "latest")) => Err(bad("tag latest is not a pinned guest image")),
        Some((name, tag)) if !name.is_empty() && !tag.is_empty() => Ok(()),
        Some(_) => Err(bad("image name or tag is empty")),
    }
}
fn validate_credentials(username: &str, password: &str) -> Result<(), ShellError> {
    let lower_user = username.to_ascii_lowercase();
    if RESERVED_USERNAMES.contains(&lower_user.as_str()) {
        return Err(ShellError::DefaultCredential { reason: format!("username {username:?} is a reserved/default account") });
    }
    if !(3..=20).contains(&username.len())
        || !username.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
        || !username.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ShellError::InvalidUsername { username: username.to_string() });
    }
    let lower_pass = password.to_ascii_lowercase();
    if DEFAULT_PASSWORDS.contains(&lower_pass.as_str()) {
        return Err(ShellError::DefaultCredential { reason: "password is empty or a known default".to_string() });
    }
    let weak = |reason: String| ShellError::WeakPassword { reason };
    if password.chars().count() < MIN_PASSWORD_LEN { return Err(weak(format!("shorter than {MIN_PASSWORD_LEN} characters"))); }
    if lower_pass.contains(&lower_user) { return Err(weak("password contains the username".to_string())); }
    let classes = [password.chars().any(|c| c.is_ascii_lowercase()), password.chars().any(|c| c.is_ascii_uppercase()),
                   password.chars().any(|c| c.is_ascii_digit()), password.chars().any(|c| !c.is_ascii_alphanumeric())]
        .iter().filter(|p| **p).count();
    if classes < 3 { return Err(weak("needs at least 3 of lower/upper/digit/symbol".to_string())); }
    let mut chars = password.chars();
    if let Some(first) = chars.next() {
        if chars.all(|c| c == first) { return Err(weak("password is a single repeated character".to_string())); }
    }
    Ok(())
}
fn host_for_bind(host: &str) -> String { if host.contains(':') { format!("[{host}]") } else { host.to_string() } }
fn yaml_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c { '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
                  '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"), other => out.push(other) }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn host() -> HostCaps { HostCaps { cpu_cores: 8, ram_mib: 32_768, storage_free_gib: 256, venus_proven: false, virgl_proven: false } }
    fn mirror(app_id: &str, surface: u64) -> WindowMirror {
        WindowMirror { app_id: app_id.to_string(), title: format!("{app_id} window"), wayland_surface_id: surface,
                       width_px: 1_920, height_px: 1_080, dpi_percent: 125, clipboard: ClipboardPolicy::Disabled }
    }
    fn valid() -> GuestShellConfig {
        let mut cfg = GuestShellConfig::baseline("oracle-shell", "guest/windows:2026.12");
        cfg.password = "Tr7!wqZ9#mKp2x".to_string();
        cfg.cpu_cores = 4; cfg.ram_mib = 8_192;
        cfg.mirrors = vec![mirror("notepad", 41), mirror("wordpad", 42)];
        cfg
    }
    fn err(cfg: &GuestShellConfig) -> ShellError { cfg.validate(&host()).unwrap_err() }
    fn ok(cfg: &GuestShellConfig) -> ValidatedShell { cfg.validate(&host()).unwrap() }
    fn render(cfg: &GuestShellConfig) -> String { ok(cfg).render_compose() }

    #[test] fn valid_config_validates() {
        let v = ok(&valid());
        assert_eq!(v.summary().mirror_count, 2);
        assert_eq!(v.summary().health_url, "http://127.0.0.1:18765/health");
    }
    #[test] fn baseline_without_password_is_refused() {
        let cfg = GuestShellConfig::baseline("oracle-shell", "guest/windows:2026.12");
        assert!(matches!(err(&cfg), ShellError::DefaultCredential { .. }));
    }
    #[test] fn lan_bind_refused() {
        let mut cfg = valid(); cfg.bind_host = "192.168.1.50".into();
        assert!(matches!(err(&cfg), ShellError::NonLoopbackBind { .. }));
    }
    #[test] fn wildcard_bind_refused() {
        for bind in ["0.0.0.0", "::"] {
            let mut cfg = valid(); cfg.bind_host = bind.into();
            assert!(matches!(err(&cfg), ShellError::NonLoopbackBind { .. }), "bind {bind} must be refused");
        }
    }
    #[test] fn public_bind_refused() {
        let mut cfg = valid(); cfg.bind_host = "203.0.113.9".into();
        assert!(matches!(err(&cfg), ShellError::NonLoopbackBind { .. }));
    }
    #[test] fn hostname_bind_refused_as_unprovable() {
        let mut cfg = valid(); cfg.bind_host = "localhost".into();
        assert!(matches!(err(&cfg), ShellError::NonLoopbackBind { .. }));
    }
    #[test] fn loopback_slash8_and_v6_allowed() {
        let mut cfg = valid(); cfg.bind_host = "127.0.0.2".into(); cfg.health.bind_host = "127.0.0.2".into();
        assert!(cfg.validate(&host()).is_ok());
        let mut cfg = valid(); cfg.bind_host = "::1".into(); cfg.health.bind_host = "::1".into();
        let r = render(&cfg);
        assert!(r.contains("\"[::1]:13389:3389\"") && r.contains("http://[::1]:18765/health"));
    }
    #[test] fn every_default_password_refused() {
        for pw in DEFAULT_PASSWORDS {
            let mut cfg = valid(); cfg.password = pw.into();
            assert!(matches!(err(&cfg), ShellError::DefaultCredential { .. }), "default {pw:?} must be refused");
        }
    }
    #[test] fn short_password_refused() {
        let mut cfg = valid(); cfg.password = "Tr7!wqZ9".into();
        assert!(matches!(err(&cfg), ShellError::WeakPassword { .. }));
    }
    #[test] fn password_containing_username_refused() {
        let mut cfg = valid(); cfg.password = "xShelluser!98765".into();
        assert!(matches!(err(&cfg), ShellError::WeakPassword { .. }));
    }
    #[test] fn single_class_password_refused() {
        let mut cfg = valid(); cfg.password = "abcdefghijklmno".into();
        assert!(matches!(err(&cfg), ShellError::WeakPassword { .. }));
    }
    #[test] fn reserved_username_refused() {
        for user in RESERVED_USERNAMES {
            let mut cfg = valid(); cfg.username = user.into();
            assert!(matches!(err(&cfg), ShellError::DefaultCredential { .. }), "reserved {user} must be refused");
        }
    }
    #[test] fn malformed_username_refused() {
        let mut cfg = valid(); cfg.username = "9bad name!".into();
        assert!(matches!(err(&cfg), ShellError::InvalidUsername { .. }));
    }
    #[test] fn cpu_bounds_enforced() {
        let mut cfg = valid(); cfg.cpu_cores = 0;
        assert!(matches!(err(&cfg), ShellError::CpuOutOfBounds { .. }));
        cfg.cpu_cores = MAX_CPU_CORES + 1;
        assert!(matches!(err(&cfg), ShellError::CpuOutOfBounds { .. }));
    }
    #[test] fn cpu_above_host_refused() {
        let mut cfg = valid(); cfg.cpu_cores = 8;
        let mut small = host(); small.cpu_cores = 4;
        assert!(matches!(cfg.validate(&small), Err(ShellError::ExceedsHost { field: "cpu_cores", .. })));
    }
    #[test] fn ram_bounds_and_step_enforced() {
        let mut cfg = valid();
        for ram in [1_024, 8_193, MAX_RAM_MIB + RAM_STEP_MIB] {
            cfg.ram_mib = ram;
            assert!(matches!(err(&cfg), ShellError::RamOutOfBounds { .. }), "ram {ram} must be refused");
        }
    }
    #[test] fn ram_per_core_floor_enforced() {
        let mut cfg = valid(); cfg.cpu_cores = 8; cfg.ram_mib = 2_048;
        assert!(matches!(err(&cfg), ShellError::RamOutOfBounds { .. }));
    }
    #[test] fn ram_above_host_refused() {
        let mut cfg = valid(); cfg.ram_mib = 16_384;
        let mut small = host(); small.ram_mib = 8_192;
        assert!(matches!(cfg.validate(&small), Err(ShellError::ExceedsHost { field: "ram_mib", .. })));
    }
    #[test] fn storage_bounds_and_host_enforced() {
        let mut cfg = valid(); cfg.storage_gib = MIN_STORAGE_GIB - 1;
        assert!(matches!(err(&cfg), ShellError::StorageOutOfBounds { .. }));
        cfg.storage_gib = 512;
        assert!(matches!(err(&cfg), ShellError::ExceedsHost { field: "storage_gib", .. }));
    }
    #[test] fn privileged_and_colliding_ports_refused() {
        let mut cfg = valid(); cfg.display_port = 443;
        assert!(matches!(err(&cfg), ShellError::InvalidPort { .. }));
        let mut cfg = valid(); cfg.agent_port = cfg.display_port; cfg.health.port = cfg.agent_port;
        assert!(matches!(err(&cfg), ShellError::PortCollision { .. }));
    }
    #[test] fn unpinned_image_refused_digest_allowed() {
        let mut cfg = valid();
        for img in ["guest/windows", "guest/windows:latest", "guest/windows@sha256:short"] {
            cfg.image = img.into();
            assert!(matches!(err(&cfg), ShellError::InvalidImage { .. }), "image {img} must be refused");
        }
        cfg.image = format!("guest/windows@sha256:{}", "a".repeat(64));
        assert!(cfg.validate(&host()).is_ok());
    }
    #[test] fn registry_port_in_image_is_not_a_tag() {
        let mut cfg = valid(); cfg.image = "localhost:5000/guest/windows".into();
        assert!(matches!(err(&cfg), ShellError::InvalidImage { .. }));
        cfg.image = "localhost:5000/guest/windows:2026.12".into();
        assert!(cfg.validate(&host()).is_ok());
    }
    #[test] fn bad_name_and_volume_refused() {
        let mut cfg = valid(); cfg.name = "Oracle Shell".into();
        assert!(matches!(err(&cfg), ShellError::InvalidName { field: "name", .. }));
        let mut cfg = valid(); cfg.volume_name = "../escape".into();
        assert!(matches!(err(&cfg), ShellError::InvalidName { field: "volume_name", .. }));
    }
    #[test] fn keep_alive_bounds_enforced() {
        for ka in [KeepAlive::on(1, 3, KeepAliveAction::RestartGuest),
                   KeepAlive::on(30, 0, KeepAliveAction::RestartGuest),
                   KeepAlive::on(301, 3, KeepAliveAction::NotifyOnly)] {
            let mut cfg = valid(); cfg.keep_alive = ka;
            assert!(matches!(err(&cfg), ShellError::InvalidKeepAlive { .. }));
        }
    }
    #[test] fn keep_alive_on_renders_healthcheck_and_restart() {
        let r = render(&valid());
        assert!(r.contains("restart: \"unless-stopped\"") && r.contains("healthcheck:"));
        assert!(r.contains("Authorization: Bearer $$GUEST_AGENT_TOKEN"));
        assert!(r.contains("interval: 30s") && r.contains("retries: 3"));
    }
    #[test] fn keep_alive_off_renders_no_healthcheck_and_warns() {
        let mut cfg = valid(); cfg.keep_alive = KeepAlive::off();
        let v = ok(&cfg);
        assert!(v.render_compose().contains("restart: \"no\""));
        assert!(!v.render_compose().contains("healthcheck:"));
        assert!(v.warnings().iter().any(|w| w.contains("keep-alive is off")));
    }
    #[test] fn notify_only_keep_alive_does_not_restart() {
        let mut cfg = valid(); cfg.keep_alive = KeepAlive::on(15, 2, KeepAliveAction::NotifyOnly);
        let r = render(&cfg);
        assert!(r.contains("restart: \"no\"") && r.contains("healthcheck:"));
        assert!(r.contains("GUEST_KEEP_ALIVE: \"notify-only\""));
    }
    #[test] fn venus_unproven_refused_without_downgrade() {
        let mut cfg = valid(); cfg.gpu = GpuMode::Venus;
        assert_eq!(err(&cfg), ShellError::UnsupportedGpu { mode: GpuMode::Venus });
        assert!(err(&cfg).to_string().contains("no silent downgrade"));
    }
    #[test] fn virgl_unproven_refused_without_downgrade() {
        let mut cfg = valid(); cfg.gpu = GpuMode::Virgl;
        assert_eq!(err(&cfg), ShellError::UnsupportedGpu { mode: GpuMode::Virgl });
    }
    #[test] fn proven_gpu_renders_device_and_mode() {
        let mut cfg = valid(); cfg.gpu = GpuMode::Venus;
        let mut proven = host(); proven.venus_proven = true;
        let r = cfg.validate(&proven).unwrap().render_compose();
        assert!(r.contains("GUEST_GPU_MODE: \"venus\"") && r.contains("\"/dev/dri:/dev/dri\""));
        cfg.gpu = GpuMode::Virgl; // Venus proof does not spill over to VirGL.
        assert!(matches!(cfg.validate(&proven), Err(ShellError::UnsupportedGpu { .. })));
    }
    #[test] fn gpu_none_warns_software_rendering() {
        let v = ok(&valid());
        assert!(v.warnings().iter().any(|w| w.contains("software rendering")));
        assert!(!v.render_compose().contains("/dev/dri"));
    }
    #[test] fn gpu_and_clipboard_parse_round_trip() {
        for mode in [GpuMode::None, GpuMode::Venus, GpuMode::Virgl] {
            assert_eq!(GpuMode::parse(mode.as_str()).unwrap(), mode);
        }
        assert!(GpuMode::parse("cuda").is_err());
        for p in [ClipboardPolicy::Disabled, ClipboardPolicy::HostToGuest,
                  ClipboardPolicy::GuestToHost, ClipboardPolicy::Bidirectional] {
            assert_eq!(ClipboardPolicy::parse(p.as_str()).unwrap(), p);
        }
        assert!(ClipboardPolicy::parse("sometimes").is_err());
        assert_eq!(ClipboardPolicy::default(), ClipboardPolicy::Disabled);
    }
    #[test] fn mirror_null_surface_refused() {
        let mut cfg = valid(); cfg.mirrors[0].wayland_surface_id = 0;
        assert!(matches!(err(&cfg), ShellError::InvalidMirror { .. }));
    }
    #[test] fn mirror_dpi_allowlist_enforced() {
        for dpi in ALLOWED_DPI_PERCENT {
            let mut m = mirror("notepad", 7); m.dpi_percent = dpi;
            assert!(m.validate().is_ok(), "dpi {dpi} must be allowed");
        }
        let mut m = mirror("notepad", 7); m.dpi_percent = 110;
        assert!(m.validate().is_err());
    }
    #[test] fn mirror_size_bounds_enforced() {
        let mut m = mirror("notepad", 7); m.width_px = MIN_WINDOW_PX - 1;
        assert!(m.validate().is_err());
        m.width_px = MAX_WINDOW_WIDTH_PX + 1; assert!(m.validate().is_err());
        m.width_px = 1_920; m.height_px = MAX_WINDOW_HEIGHT_PX + 1;
        assert!(m.validate().is_err());
    }
    #[test] fn mirror_logical_size_scales_by_dpi() {
        let mut m = mirror("notepad", 7); m.dpi_percent = 100;
        assert_eq!(m.logical_size(), (1_920, 1_080));
        m.dpi_percent = 200; assert_eq!(m.logical_size(), (960, 540));
        m.dpi_percent = 50; assert_eq!(m.logical_size(), (3_840, 2_160));
    }
    #[test] fn mirror_title_control_chars_refused() {
        let mut m = mirror("notepad", 7); m.title = "bad\ntitle".into();
        assert!(m.validate().is_err());
        m.title = String::new(); assert!(m.validate().is_err());
    }
    #[test] fn duplicate_mirror_app_and_surface_refused() {
        let mut cfg = valid(); cfg.mirrors.push(mirror("notepad", 99));
        assert!(matches!(err(&cfg), ShellError::DuplicateMirrorApp { .. }));
        let mut cfg = valid(); cfg.mirrors.push(mirror("calc", 41));
        assert!(matches!(err(&cfg), ShellError::DuplicateSurface { surface_id: 41 }));
    }
    #[test] fn too_many_mirrors_refused() {
        let mut cfg = valid();
        cfg.mirrors = (0..=MAX_MIRRORS as u64).map(|i| mirror(&format!("app-{i}"), 1_000 + i)).collect();
        assert!(matches!(err(&cfg), ShellError::TooManyMirrors { .. }));
    }
    #[test] fn bidirectional_clipboard_needs_ack() {
        let mut cfg = valid(); cfg.mirrors[0].clipboard = ClipboardPolicy::Bidirectional;
        assert!(matches!(err(&cfg), ShellError::ClipboardAckRequired { .. }));
        cfg.clipboard_bidirectional_ack = true;
        let v = ok(&cfg);
        assert!(v.warnings().iter().any(|w| w.contains("shares the clipboard both ways")));
        assert!(v.render_compose().contains("clipboard=bidirectional"));
    }
    #[test] fn one_way_clipboard_needs_no_ack() {
        let mut cfg = valid();
        cfg.mirrors[0].clipboard = ClipboardPolicy::HostToGuest;
        cfg.mirrors[1].clipboard = ClipboardPolicy::GuestToHost;
        assert!(cfg.validate(&host()).is_ok());
    }
    #[test] fn health_non_loopback_refused() {
        let mut cfg = valid(); cfg.health.bind_host = "10.0.0.5".into();
        assert!(matches!(err(&cfg), ShellError::NonLoopbackBind { field: "health endpoint", .. }));
    }
    #[test] fn health_without_bearer_refused() {
        let mut cfg = valid(); cfg.health.bearer_required = false;
        assert_eq!(err(&cfg), ShellError::BearerRequired);
    }
    #[test] fn health_bad_env_and_path_refused() {
        let mut cfg = valid(); cfg.health.bearer_env = "guest-token".into();
        assert!(matches!(err(&cfg), ShellError::InvalidHealthEndpoint { .. }));
        for path in ["health", "/health?debug=1", "/../etc", "/health check"] {
            let mut cfg = valid(); cfg.health.path = path.into();
            assert!(matches!(err(&cfg), ShellError::InvalidHealthEndpoint { .. }), "path {path:?} must be refused");
        }
    }
    #[test] fn health_port_must_match_agent_port() {
        let mut cfg = valid(); cfg.health.port = cfg.agent_port + 1;
        assert!(matches!(err(&cfg), ShellError::HealthPortMismatch { .. }));
    }
    #[test] fn compose_publishes_loopback_only() {
        let r = render(&valid());
        assert!(r.contains("\"127.0.0.1:13389:3389\"") && r.contains("\"127.0.0.1:18765:8765\""));
        assert!(!r.contains("0.0.0.0") && !r.contains("192.168."));
    }
    #[test] fn compose_never_embeds_secrets() {
        let cfg = valid(); let r = render(&cfg);
        assert!(!r.contains(&cfg.password));
        assert!(r.contains("${GUEST_PASSWORD:?") && r.contains("${GUEST_AGENT_TOKEN:?"));
    }
    #[test] fn compose_renders_resources_and_mirrors() {
        let r = render(&valid());
        assert!(r.contains("GUEST_CPU_CORES: \"4\"") && r.contains("GUEST_RAM_MIB: \"8192\""));
        assert!(r.contains("GUEST_STORAGE_GIB: \"64\"") && r.contains("\"oracle-shell-storage:/storage\""));
        assert!(r.contains("rustytree.mirror.notepad: \"surface=41;dpi=125;clipboard=disabled;size=1920x1080\""));
        assert!(r.contains("no-new-privileges:true"));
    }
    #[test] fn shared_dir_rules_enforced() {
        for path in ["/", "/home/user/../etc", "relative/share"] {
            let mut cfg = valid();
            cfg.shared_dir = Some(SharedDir { host_path: path.into(), read_only: true });
            assert!(matches!(err(&cfg), ShellError::InvalidSharedDir { .. }), "path {path} must be refused");
        }
    }
    #[test] fn shared_dir_read_only_renders_ro_writable_warns() {
        let mut cfg = valid();
        cfg.shared_dir = Some(SharedDir { host_path: "/home/user/saves".into(), read_only: true });
        assert!(render(&cfg).contains("\"/home/user/saves:/shared:ro\""));
        cfg.shared_dir = Some(SharedDir { host_path: "/home/user/saves".into(), read_only: false });
        let v = ok(&cfg);
        assert!(v.render_compose().contains("\"/home/user/saves:/shared\""));
        assert!(v.warnings().iter().any(|w| w.contains("writable")));
    }
    #[test] fn summary_is_secret_free() {
        let cfg = valid(); let s = ok(&cfg).summary();
        assert!(!format!("{s:?}").contains(&cfg.password));
        assert_eq!(s.gpu, GpuMode::None); assert_eq!(s.display_port, 13_389);
    }
    #[test] fn invalid_host_caps_refused() {
        let mut caps = host(); caps.cpu_cores = 0;
        assert!(matches!(valid().validate(&caps), Err(ShellError::InvalidHostCaps { .. })));
        let mut caps = host(); caps.storage_free_gib = 4;
        assert!(matches!(valid().validate(&caps), Err(ShellError::InvalidHostCaps { .. })));
    }
    #[test] fn error_messages_name_the_refusal() {
        let mut cfg = valid(); cfg.bind_host = "172.16.0.9".into();
        let msg = err(&cfg).to_string();
        assert!(msg.contains("loopback only") && msg.contains("never LAN"));
    }
    #[test] fn five_cycle_validate_render_is_deterministic() {
        let cfg = valid(); let caps = host();
        let first = cfg.validate(&caps).unwrap();
        let (first_render, first_summary) = (first.render_compose(), first.summary());
        for cycle in 0..5 {
            let v = cfg.validate(&caps).unwrap_or_else(|e| panic!("cycle {cycle} failed validation: {e}"));
            assert_eq!(v.render_compose(), first_render, "cycle {cycle} render drifted");
            assert_eq!(v.summary(), first_summary, "cycle {cycle} summary drifted");
            assert_eq!(v.warnings(), first.warnings(), "cycle {cycle} warnings drifted");
            assert!(!v.render_compose().contains(&cfg.password));
            assert!(v.render_compose().contains("\"127.0.0.1:13389:3389\""));
        }
    }
    #[test] fn five_cycle_refusals_are_stable() {
        let mut lan = valid(); lan.bind_host = "192.168.0.20".into();
        let mut venus = valid(); venus.gpu = GpuMode::Venus;
        let mut defaulted = valid(); defaulted.password = "password".into();
        for _ in 0..5 {
            assert!(matches!(err(&lan), ShellError::NonLoopbackBind { .. }));
            assert!(matches!(err(&venus), ShellError::UnsupportedGpu { .. }));
            assert!(matches!(err(&defaulted), ShellError::DefaultCredential { .. }));
        }
    }
}
