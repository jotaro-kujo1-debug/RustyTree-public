//! Donor oracle session contract (original, std-only).
//!
//! An oracle session is a cold-path guest used to answer truth questions
//! (token/session/registry/object/file-security) that the translator cannot
//! answer locally. It is never on the hot path and never owns local handle
//! lifetime. This module models only the guard rails around such a session:
//!
//! * lifecycle: an explicit state machine, no implicit jumps;
//! * display: headless by default, look-in is opt-in, loopback-only,
//!   read-only, consent-gated, and time-boxed;
//! * guest agent: a closed command allowlist, everything else denied,
//!   including shell/exec/write-shaped requests by name;
//! * health: probe outcomes drive a separate health state machine with
//!   miss/recovery thresholds, so one blip neither kills nor revives it;
//! * snapshot/rollback: guarded by quiesce, cleanliness, single-writer,
//!   no in-flight probes, no active look-in, and a known clean snapshot.
//!   Rollback bumps the epoch so any cache filled from pre-rollback guest
//!   state is recognisably stale, and forces a fresh boot + health probe.
//!
//! Nothing here boots a guest, opens a socket, or talks to an agent. It is
//! the decision layer a real runner must consult before doing any of that.
//! Time is a caller-supplied monotonic tick so behaviour is deterministic
//! and testable without a clock.
#![allow(dead_code)]
use std::collections::BTreeSet;
use std::fmt;
use std::net::SocketAddr;

// ---------------------------------------------------------------- errors
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OracleError {
    InvalidConfig(&'static str),
    IllegalTransition { from: Lifecycle, to: Lifecycle },
    NotReady(Lifecycle),
    LookInNotOptedIn,
    LookInNotLoopback(SocketAddr),
    LookInConsentMissing,
    LookInActive,
    UnknownCommand(String),
    ForbiddenCommand(String),
    BadArgument(&'static str),
    UnknownTicket(u64),
    SnapshotBlocked(&'static str),
    UnknownSnapshot(u64),
    SnapshotNotClean(u64),
    GuardAlreadyActive,
    NoGuardActive,
    TickRegressed { last: u64, got: u64 },
    HealthNotUsable(Health),
}
impl fmt::Display for OracleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(m) => write!(f, "invalid oracle config: {m}"),
            Self::IllegalTransition { from, to } => {
                write!(f, "illegal lifecycle transition {from:?} -> {to:?}")
            }
            Self::NotReady(s) => write!(f, "oracle session not ready (state {s:?})"),
            Self::LookInNotOptedIn => write!(f, "look-in was not opted into at config time"),
            Self::LookInNotLoopback(a) => write!(f, "look-in bind {a} is not loopback"),
            Self::LookInConsentMissing => write!(f, "look-in needs explicit consent"),
            Self::LookInActive => write!(f, "look-in is active; close it first"),
            Self::UnknownCommand(c) => write!(f, "guest command not on allowlist: {c}"),
            Self::ForbiddenCommand(c) => write!(f, "guest command forbidden: {c}"),
            Self::BadArgument(m) => write!(f, "bad guest command argument: {m}"),
            Self::UnknownTicket(t) => write!(f, "unknown probe ticket {t}"),
            Self::SnapshotBlocked(m) => write!(f, "snapshot/rollback blocked: {m}"),
            Self::UnknownSnapshot(id) => write!(f, "unknown snapshot {id}"),
            Self::SnapshotNotClean(id) => write!(f, "snapshot {id} is not clean"),
            Self::GuardAlreadyActive => write!(f, "a snapshot/rollback guard is already active"),
            Self::NoGuardActive => write!(f, "no snapshot/rollback guard is active"),
            Self::TickRegressed { last, got } => {
                write!(f, "tick regressed: last {last}, got {got}")
            }
            Self::HealthNotUsable(h) => write!(f, "guest health not usable: {h:?}"),
        }
    }
}
impl std::error::Error for OracleError {}
pub type OracleResult<T> = Result<T, OracleError>;

// ---------------------------------------------------------------- config
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    /// No display surface at all. The default, and the normal mode.
    #[default]
    Headless,
    /// A thin look-in window may be opened, under `LookInConfig` rules.
    LookIn,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookInConfig {
    pub bind: SocketAddr,
    /// Must stay true: look-in observes, it never drives the guest.
    pub read_only: bool,
    /// How long one consent grant lasts, in caller ticks.
    pub ttl_ticks: u64,
}
impl LookInConfig {
    pub fn validate(&self) -> OracleResult<()> {
        if !self.bind.ip().is_loopback() { return Err(OracleError::LookInNotLoopback(self.bind)); }
        if self.bind.port() == 0 { return Err(OracleError::InvalidConfig("look-in port must be explicit")); }
        if !self.read_only { return Err(OracleError::InvalidConfig("look-in must be read-only")); }
        if self.ttl_ticks == 0 { return Err(OracleError::InvalidConfig("look-in ttl must be positive")); }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleConfig {
    pub name: String,
    pub image_id: String,
    pub vcpus: u8,
    pub memory_mib: u32,
    pub display: DisplayMode,
    pub look_in: Option<LookInConfig>,
    /// Host must never rw-mount the guest volume while the guest owns it.
    pub host_mounted_rw: bool,
    /// Exactly one writer to the guest volume, ever.
    pub single_writer: bool,
}
impl Default for OracleConfig {
    fn default() -> Self {
        Self {
            name: "oracle".to_string(),
            image_id: String::new(),
            vcpus: 1,
            memory_mib: 2048,
            display: DisplayMode::Headless,
            look_in: None,
            host_mounted_rw: false,
            single_writer: true,
        }
    }
}
impl OracleConfig {
    pub fn validate(&self) -> OracleResult<()> {
        let name_ok = !self.name.is_empty()
            && self.name.len() <= 64
            && self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !name_ok { return Err(OracleError::InvalidConfig("name must be 1-64 chars of [A-Za-z0-9_-]")); }
        if self.image_id.is_empty() || self.image_id.len() > 256 { return Err(OracleError::InvalidConfig("image_id must be 1-256 chars")); }
        if self.vcpus == 0 || self.vcpus > 8 { return Err(OracleError::InvalidConfig("vcpus must be 1-8")); }
        if !(512..=16384).contains(&self.memory_mib) { return Err(OracleError::InvalidConfig("memory_mib must be 512-16384")); }
        if self.host_mounted_rw { return Err(OracleError::InvalidConfig("host rw-mount of guest volume forbidden")); }
        if !self.single_writer { return Err(OracleError::InvalidConfig("single-writer guard is mandatory")); }
        match (self.display, &self.look_in) {
            (DisplayMode::Headless, Some(_)) => Err(OracleError::InvalidConfig(
                "headless session must not carry look-in config",
            )),
            (DisplayMode::LookIn, None) => Err(OracleError::InvalidConfig(
                "look-in display requires look-in config",
            )),
            (_, Some(cfg)) => cfg.validate(),
            (DisplayMode::Headless, None) => Ok(()),
        }
    }
}

// ------------------------------------------------------------- lifecycle
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle { Created, Starting, Booting, Ready, Snapshotting, RollingBack, Stopping, Stopped, Failed }
impl Lifecycle {
    pub fn can_go_to(self, to: Lifecycle) -> bool {
        use Lifecycle::*;
        matches!(
            (self, to),
            (Created, Starting)
                | (Stopped, Starting)
                | (Failed, Starting)
                | (Starting, Booting)
                | (Starting, Failed)
                | (Booting, Ready)
                | (Booting, Failed)
                | (Ready, Snapshotting)
                | (Snapshotting, Ready)
                | (Snapshotting, Failed)
                | (Ready, RollingBack)
                | (RollingBack, Booting)
                | (RollingBack, Failed)
                | (Ready, Stopping)
                | (Booting, Stopping)
                | (Failed, Stopping)
                | (Stopping, Stopped)
                | (Stopping, Failed)
        )
    }
}

// ---------------------------------------------------------------- health
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health { Unknown, Probing, Healthy, Degraded, Unhealthy, Recovering, Down }
pub const MISSES_TO_DEGRADE: u32 = 2;
pub const MISSES_TO_UNHEALTHY: u32 = 4;
pub const OKS_TO_RECOVER: u32 = 2;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthMonitor {
    state: Health,
    consecutive_misses: u32,
    consecutive_oks: u32,
    probes: u64,
    failures: u64,
    last_latency_ms: Option<u64>,
    latency_budget_ms: u64,
}
impl Default for HealthMonitor {
    fn default() -> Self {
        Self::new(2000)
    }
}
impl HealthMonitor {
    pub fn new(latency_budget_ms: u64) -> Self {
        Self {
            state: Health::Unknown,
            consecutive_misses: 0,
            consecutive_oks: 0,
            probes: 0,
            failures: 0,
            last_latency_ms: None,
            latency_budget_ms,
        }
    }
    pub fn state(&self) -> Health { self.state }
    pub fn probes(&self) -> u64 { self.probes }
    pub fn failures(&self) -> u64 { self.failures }
    pub fn consecutive_misses(&self) -> u32 { self.consecutive_misses }
    /// Usable for truth queries: healthy, or degraded but still answering.
    pub fn usable(&self) -> bool { matches!(self.state, Health::Healthy | Health::Degraded) }
    pub fn begin_probe(&mut self) {
        if self.state == Health::Unknown {
            self.state = Health::Probing;
        }
    }
    /// Record one probe outcome. A slow success counts as a miss for
    /// degradation purposes: answering too late is not answering usefully.
    pub fn record(&mut self, success: bool, latency_ms: u64) {
        self.probes += 1;
        self.last_latency_ms = Some(latency_ms);
        let ok = success && latency_ms <= self.latency_budget_ms;
        if ok {
            self.consecutive_misses = 0;
            self.consecutive_oks += 1;
            self.state = match self.state {
                Health::Unhealthy | Health::Down | Health::Recovering
                    if self.consecutive_oks < OKS_TO_RECOVER =>
                {
                    Health::Recovering
                }
                _ => Health::Healthy,
            };
        } else {
            self.failures += 1;
            self.consecutive_oks = 0;
            self.consecutive_misses += 1;
            self.state = if self.consecutive_misses >= MISSES_TO_UNHEALTHY {
                Health::Unhealthy
            } else if self.consecutive_misses >= MISSES_TO_DEGRADE {
                Health::Degraded
            } else if self.state == Health::Healthy {
                Health::Degraded
            } else {
                Health::Probing
            };
        }
    }
    pub fn mark_down(&mut self) {
        self.state = Health::Down;
        self.consecutive_oks = 0;
    }
    /// Fresh boot / rollback: previous health says nothing about this guest.
    pub fn reset(&mut self) {
        self.state = Health::Unknown;
        self.consecutive_misses = 0;
        self.consecutive_oks = 0;
        self.last_latency_ms = None;
    }
}

// ------------------------------------------------------- guest allowlist
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestCommand {
    Health,
    TokenIdentity,
    SessionInfo,
    RegistryQuery { key: String },
    ObjectQuery { path: String },
    FileSecurityQuery { path: String },
    SnapshotQuiesce,
    SnapshotRelease,
}
/// Names that are recognised only so they can be refused by name, loudly,
/// instead of falling into the generic unknown bucket.
const FORBIDDEN: &[&str] = &["shell","exec","cmd","powershell","process.create",
    "registry.write","registry.delete","file.write","file.delete","driver.install",
    "driver.load","network.connect","service.start","service.stop","token.impersonate"];
fn check_arg(arg: &str) -> OracleResult<()> {
    if arg.is_empty() || arg.len() > 256 { return Err(OracleError::BadArgument("argument must be 1-256 chars")); }
    if arg.contains("..") { return Err(OracleError::BadArgument("parent traversal is not allowed")); }
    if arg
        .chars()
        .any(|c| c.is_control() || matches!(c, ';' | '|' | '&' | '$' | '`' | '<' | '>' | '"'))
    { return Err(OracleError::BadArgument("shell/control characters are not allowed")); }
    Ok(())
}
impl GuestCommand {
    /// Parse a raw agent request against the closed allowlist. There is no
    /// fallthrough: unlisted means denied.
    pub fn parse(name: &str, args: &[&str]) -> OracleResult<Self> {
        if FORBIDDEN.contains(&name) { return Err(OracleError::ForbiddenCommand(name.to_string())); }
        if args.len() > 1 { return Err(OracleError::BadArgument("at most one argument")); }
        for a in args {
            check_arg(a)?;
        }
        let one = |what: &'static str| -> OracleResult<&str> {
            args.first().copied().ok_or(OracleError::BadArgument(what))
        };
        let none = |cmd: GuestCommand| -> OracleResult<GuestCommand> {
            if args.is_empty() {
                Ok(cmd)
            } else {
                Err(OracleError::BadArgument("command takes no argument"))
            }
        };
        match name {
            "health" => none(Self::Health),
            "token.identity" => none(Self::TokenIdentity),
            "session.info" => none(Self::SessionInfo),
            "snapshot.quiesce" => none(Self::SnapshotQuiesce),
            "snapshot.release" => none(Self::SnapshotRelease),
            "registry.query" => {
                let key = one("registry.query needs a key")?;
                if !(key.starts_with("\\Registry\\")
                    || key.starts_with("HKLM\\")
                    || key.starts_with("HKCU\\"))
                { return Err(OracleError::BadArgument("registry key outside allowed roots")); }
                Ok(Self::RegistryQuery { key: key.to_string() })
            }
            "object.query" => {
                let path = one("object.query needs a path")?;
                if !path.starts_with('\\') { return Err(OracleError::BadArgument("object path must be absolute")); }
                Ok(Self::ObjectQuery { path: path.to_string() })
            }
            "file.security.query" => {
                let path = one("file.security.query needs a path")?;
                let drive_ok = path.len() > 3
                    && path.as_bytes()[0].is_ascii_alphabetic()
                    && &path[1..3] == ":\\";
                if !drive_ok { return Err(OracleError::BadArgument("file path must be drive-absolute")); }
                Ok(Self::FileSecurityQuery { path: path.to_string() })
            }
            other => Err(OracleError::UnknownCommand(other.to_string())),
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::Health => "health",
            Self::TokenIdentity => "token.identity",
            Self::SessionInfo => "session.info",
            Self::RegistryQuery { .. } => "registry.query",
            Self::ObjectQuery { .. } => "object.query",
            Self::FileSecurityQuery { .. } => "file.security.query",
            Self::SnapshotQuiesce => "snapshot.quiesce",
            Self::SnapshotRelease => "snapshot.release",
        }
    }
    /// Only quiesce/release change guest state, and only around snapshots.
    pub fn is_mutating(&self) -> bool { matches!(self, Self::SnapshotQuiesce | Self::SnapshotRelease) }
}

// ------------------------------------------------------- snapshot guard
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: u64,
    pub label: String,
    pub taken_tick: u64,
    pub epoch: u64,
    pub clean: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Snapshot,
    Rollback { target: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub tick: u64,
    pub event: &'static str,
}
const AUDIT_CAP: usize = 256;

// ---------------------------------------------------------------- session
#[derive(Debug)]
pub struct OracleSession {
    config: OracleConfig,
    state: Lifecycle,
    health: HealthMonitor,
    last_tick: u64,
    epoch: u64,
    boots: u64,
    dirty: bool,
    quiesced: bool,
    in_flight: BTreeSet<u64>,
    next_ticket: u64,
    next_snapshot_id: u64,
    snapshots: Vec<Snapshot>,
    guard: Option<GuardKind>,
    look_in_until: Option<u64>,
    audit: Vec<AuditEntry>,
}
impl OracleSession {
    pub fn new(config: OracleConfig) -> OracleResult<Self> {
        config.validate()?;
        Ok(Self {
            config,
            state: Lifecycle::Created,
            health: HealthMonitor::default(),
            last_tick: 0,
            epoch: 0,
            boots: 0,
            dirty: false,
            quiesced: false,
            in_flight: BTreeSet::new(),
            next_ticket: 1,
            next_snapshot_id: 1,
            snapshots: Vec::new(),
            guard: None,
            look_in_until: None,
            audit: Vec::new(),
        })
    }
    pub fn state(&self) -> Lifecycle { self.state }
    pub fn health(&self) -> Health { self.health.state() }
    pub fn epoch(&self) -> u64 { self.epoch }
    pub fn boots(&self) -> u64 { self.boots }
    pub fn is_dirty(&self) -> bool { self.dirty }
    pub fn snapshots(&self) -> &[Snapshot] { &self.snapshots }
    pub fn audit(&self) -> &[AuditEntry] { &self.audit }
    pub fn display(&self) -> DisplayMode { self.config.display }
    fn tick(&mut self, tick: u64) -> OracleResult<()> {
        if tick < self.last_tick { return Err(OracleError::TickRegressed { last: self.last_tick, got: tick }); }
        self.last_tick = tick;
        Ok(())
    }
    fn log(&mut self, tick: u64, event: &'static str) {
        if self.audit.len() == AUDIT_CAP {
            self.audit.remove(0);
        }
        self.audit.push(AuditEntry { tick, event });
    }
    fn go(&mut self, tick: u64, to: Lifecycle, event: &'static str) -> OracleResult<()> {
        if !self.state.can_go_to(to) { return Err(OracleError::IllegalTransition { from: self.state, to }); }
        self.state = to;
        self.log(tick, event);
        Ok(())
    }
    // -- lifecycle -------------------------------------------------------
    pub fn start(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.go(tick, Lifecycle::Starting, "start")?;
        self.health.reset();
        self.dirty = false;
        self.quiesced = false;
        Ok(())
    }
    pub fn boot_begun(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.go(tick, Lifecycle::Booting, "booting")
    }
    /// Guest agent answered: session may serve probes, health still must be
    /// proven by an actual probe before truth queries are trusted.
    pub fn agent_ready(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.go(tick, Lifecycle::Ready, "agent-ready")?;
        self.boots += 1;
        self.health.begin_probe();
        Ok(())
    }
    pub fn stop(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        if self.guard.is_some() { return Err(OracleError::SnapshotBlocked("guard active")); }
        if !self.in_flight.is_empty() { return Err(OracleError::SnapshotBlocked("probes in flight")); }
        self.look_in_until = None;
        self.go(tick, Lifecycle::Stopping, "stopping")
    }
    pub fn confirm_stopped(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.go(tick, Lifecycle::Stopped, "stopped")?;
        self.health.mark_down();
        self.quiesced = false;
        Ok(())
    }
    pub fn fail(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.look_in_until = None;
        self.in_flight.clear();
        self.guard = None;
        self.quiesced = false;
        self.go(tick, Lifecycle::Failed, "failed")?;
        self.health.mark_down();
        Ok(())
    }
    // -- look-in ---------------------------------------------------------
    pub fn look_in_active(&self, tick: u64) -> bool { matches!(self.look_in_until, Some(until) if tick < until) }
    pub fn enable_look_in(&mut self, tick: u64, consent: bool) -> OracleResult<u64> {
        self.tick(tick)?;
        let cfg = match (self.config.display, self.config.look_in) {
            (DisplayMode::LookIn, Some(cfg)) => cfg,
            _ => return Err(OracleError::LookInNotOptedIn),
        };
        cfg.validate()?;
        if !consent { return Err(OracleError::LookInConsentMissing); }
        if self.state != Lifecycle::Ready { return Err(OracleError::NotReady(self.state)); }
        let until = tick.saturating_add(cfg.ttl_ticks);
        self.look_in_until = Some(until);
        self.log(tick, "look-in-open");
        Ok(until)
    }
    pub fn close_look_in(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.look_in_until = None;
        self.log(tick, "look-in-close");
        Ok(())
    }
    // -- probes ----------------------------------------------------------
    /// Issue an allowlisted command. Returns a ticket that must be
    /// completed exactly once; in-flight tickets block snapshot/stop.
    pub fn begin_probe(&mut self, tick: u64, cmd: &GuestCommand) -> OracleResult<u64> {
        self.tick(tick)?;
        if self.state != Lifecycle::Ready { return Err(OracleError::NotReady(self.state)); }
        if cmd.is_mutating() {
            return Err(OracleError::BadArgument(
                "quiesce/release go through the snapshot guard, not probes",
            ));
        }
        // Health probes are always allowed in Ready: they are how an
        // unhealthy guest earns its way back. Truth queries are not.
        if !matches!(cmd, GuestCommand::Health) && !self.health.usable() { return Err(OracleError::HealthNotUsable(self.health.state())); }
        self.health.begin_probe();
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.in_flight.insert(ticket);
        self.log(tick, cmd.name());
        Ok(ticket)
    }
    pub fn complete_probe(
        &mut self,
        tick: u64,
        ticket: u64,
        success: bool,
        latency_ms: u64,
    ) -> OracleResult<Health> {
        self.tick(tick)?;
        if !self.in_flight.remove(&ticket) { return Err(OracleError::UnknownTicket(ticket)); }
        self.health.record(success, latency_ms);
        Ok(self.health.state())
    }
    /// Convenience: one health probe, start to finish.
    pub fn probe_health(&mut self, tick: u64, success: bool, latency_ms: u64) -> OracleResult<Health> {
        let t = self.begin_probe(tick, &GuestCommand::Health)?;
        self.complete_probe(tick, t, success, latency_ms)
    }
    // -- snapshot / rollback guard ----------------------------------------
    pub fn mark_dirty(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.dirty = true;
        self.log(tick, "dirty");
        Ok(())
    }
    /// Cleanliness is asserted by the runner after a verified clean
    /// shutdown/check, never assumed. Only meaningful while stopped.
    pub fn mark_clean(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        if self.state != Lifecycle::Stopped { return Err(OracleError::SnapshotBlocked("clean only assertable while stopped")); }
        self.dirty = false;
        self.log(tick, "clean");
        Ok(())
    }
    fn guard_preconditions(&self, tick: u64) -> OracleResult<()> {
        if self.state != Lifecycle::Ready { return Err(OracleError::NotReady(self.state)); }
        if self.guard.is_some() { return Err(OracleError::GuardAlreadyActive); }
        if !self.in_flight.is_empty() { return Err(OracleError::SnapshotBlocked("probes in flight")); }
        if self.look_in_active(tick) { return Err(OracleError::LookInActive); }
        Ok(())
    }
    /// Begin a snapshot: quiesces the guest agent first. The caller runs
    /// the real snapshot, then calls `complete_snapshot` or `abort_guard`.
    pub fn begin_snapshot(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.guard_preconditions(tick)?;
        if self.dirty { return Err(OracleError::SnapshotBlocked("volume dirty")); }
        if !self.health.usable() { return Err(OracleError::HealthNotUsable(self.health.state())); }
        self.go(tick, Lifecycle::Snapshotting, "snapshot-begin")?;
        self.quiesced = true;
        self.guard = Some(GuardKind::Snapshot);
        Ok(())
    }
    pub fn complete_snapshot(&mut self, tick: u64, label: &str) -> OracleResult<Snapshot> {
        self.tick(tick)?;
        if self.guard != Some(GuardKind::Snapshot) { return Err(OracleError::NoGuardActive); }
        if label.is_empty() || label.len() > 64 { return Err(OracleError::BadArgument("snapshot label must be 1-64 chars")); }
        let snap = Snapshot {
            id: self.next_snapshot_id,
            label: label.to_string(),
            taken_tick: tick,
            epoch: self.epoch,
            clean: !self.dirty,
        };
        self.next_snapshot_id += 1;
        self.snapshots.push(snap.clone());
        self.guard = None;
        self.quiesced = false;
        self.go(tick, Lifecycle::Ready, "snapshot-complete")?;
        Ok(snap)
    }
    /// Begin rollback to a known clean snapshot. Allowed from a dirty
    /// volume (that is often the point), never under look-in or probes.
    pub fn begin_rollback(&mut self, tick: u64, snapshot_id: u64) -> OracleResult<()> {
        self.tick(tick)?;
        self.guard_preconditions(tick)?;
        let snap = self
            .snapshots
            .iter()
            .find(|s| s.id == snapshot_id)
            .ok_or(OracleError::UnknownSnapshot(snapshot_id))?;
        if !snap.clean { return Err(OracleError::SnapshotNotClean(snapshot_id)); }
        self.go(tick, Lifecycle::RollingBack, "rollback-begin")?;
        self.quiesced = true;
        self.guard = Some(GuardKind::Rollback { target: snapshot_id });
        Ok(())
    }
    /// Rollback finished: epoch bumps (old caches are stale), health is
    /// unknown again, and the guest must boot and re-prove itself.
    pub fn complete_rollback(&mut self, tick: u64) -> OracleResult<u64> {
        self.tick(tick)?;
        match self.guard {
            Some(GuardKind::Rollback { .. }) => {}
            _ => return Err(OracleError::NoGuardActive),
        }
        self.guard = None;
        self.quiesced = false;
        self.dirty = false;
        self.epoch += 1;
        self.health.reset();
        self.go(tick, Lifecycle::Booting, "rollback-complete")?;
        Ok(self.epoch)
    }
    /// Abandon an in-progress snapshot/rollback guard without recording a
    /// snapshot or bumping the epoch. Guest returns to Ready unquiesced.
    pub fn abort_guard(&mut self, tick: u64) -> OracleResult<()> {
        self.tick(tick)?;
        match self.guard.take() {
            Some(GuardKind::Snapshot) => {
                self.quiesced = false;
                self.go(tick, Lifecycle::Ready, "snapshot-abort")
            }
            Some(GuardKind::Rollback { .. }) => {
                // RollingBack has no edge back to Ready: a half-rolled-back
                // guest is not trustworthy, so it must fail and restart.
                self.quiesced = false;
                self.go(tick, Lifecycle::Failed, "rollback-abort")?;
                self.health.mark_down();
                Ok(())
            }
            None => Err(OracleError::NoGuardActive),
        }
    }
}

// ------------------------------------------------------------------ tests
#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};
    fn cfg() -> OracleConfig {
        OracleConfig { image_id: "tiny10-oracle".into(), ..Default::default() }
    }
    fn ready_session() -> OracleSession {
        let mut s = OracleSession::new(cfg()).unwrap();
        s.start(1).unwrap();
        s.boot_begun(2).unwrap();
        s.agent_ready(3).unwrap();
        assert_eq!(s.probe_health(4, true, 10).unwrap(), Health::Healthy);
        s
    }
    fn look_in_cfg(bind: SocketAddr) -> OracleConfig {
        OracleConfig {
            display: DisplayMode::LookIn,
            look_in: Some(LookInConfig { bind, read_only: true, ttl_ticks: 10 }),
            ..cfg()
        }
    }
    #[test]
    fn headless_is_the_default_and_look_in_needs_opt_in() {
        let mut s = ready_session();
        assert_eq!(s.display(), DisplayMode::Headless);
        assert_eq!(s.enable_look_in(5, true), Err(OracleError::LookInNotOptedIn));
        // Headless carrying look-in config is a config error, not a mode.
        let bad = OracleConfig {
            look_in: Some(LookInConfig {
                bind: SocketAddr::from(([127, 0, 0, 1], 5900)),
                read_only: true,
                ttl_ticks: 5,
            }),
            ..cfg()
        };
        assert!(OracleSession::new(bad).is_err());
    }
    #[test]
    fn look_in_is_loopback_only_consent_gated_and_time_boxed() {
        for ip in [[0, 0, 0, 0], [192, 168, 1, 5], [10, 0, 0, 2]] {
            let bad = look_in_cfg(SocketAddr::from((ip, 5900)));
            assert!(matches!(
                OracleSession::new(bad),
                Err(OracleError::LookInNotLoopback(_))
            ));
        }
        let mut s = OracleSession::new(look_in_cfg(SocketAddr::from(([127, 0, 0, 1], 5900)))).unwrap();
        s.start(1).unwrap();
        s.boot_begun(2).unwrap();
        s.agent_ready(3).unwrap();
        assert_eq!(s.enable_look_in(4, false), Err(OracleError::LookInConsentMissing));
        let until = s.enable_look_in(4, true).unwrap();
        assert_eq!(until, 14);
        assert!(s.look_in_active(13));
        assert!(!s.look_in_active(14));
    }
    #[test]
    fn config_fails_closed_on_writer_and_mount() {
        assert!(OracleSession::new(OracleConfig { host_mounted_rw: true, ..cfg() }).is_err());
        assert!(OracleSession::new(OracleConfig { single_writer: false, ..cfg() }).is_err());
        assert!(OracleSession::new(OracleConfig { vcpus: 0, ..cfg() }).is_err());
        assert!(OracleSession::new(OracleConfig { image_id: String::new(), ..cfg() }).is_err());
    }
    #[test]
    fn allowlist_admits_queries_and_refuses_everything_else() {
        assert!(GuestCommand::parse("health", &[]).is_ok());
        assert!(GuestCommand::parse("token.identity", &[]).is_ok());
        assert!(GuestCommand::parse("registry.query", &["HKLM\\SOFTWARE\\X"]).is_ok());
        assert!(GuestCommand::parse("object.query", &["\\Sessions\\1"]).is_ok());
        assert!(GuestCommand::parse("file.security.query", &["C:\\Users\\a"]).is_ok());
        for name in ["shell", "exec", "powershell", "registry.write", "driver.install"] {
            assert!(matches!(
                GuestCommand::parse(name, &[]),
                Err(OracleError::ForbiddenCommand(_))
            ));
        }
        assert!(matches!(
            GuestCommand::parse("whatever", &[]),
            Err(OracleError::UnknownCommand(_))
        ));
        // Argument-level attacks stay denied even on allowed commands.
        assert!(GuestCommand::parse("registry.query", &["HKLM\\X; rm"]).is_err());
        assert!(GuestCommand::parse("file.security.query", &["C:\\..\\secret"]).is_err());
        assert!(GuestCommand::parse("registry.query", &["HKXX\\X"]).is_err());
        assert!(GuestCommand::parse("health", &["extra"]).is_err());
    }
    #[test]
    fn health_degrades_recovers_and_slow_counts_as_miss() {
        let mut s = ready_session();
        assert_eq!(s.probe_health(5, false, 10).unwrap(), Health::Degraded);
        assert_eq!(s.probe_health(6, false, 10).unwrap(), Health::Degraded);
        s.probe_health(7, false, 10).unwrap();
        assert_eq!(s.probe_health(8, false, 10).unwrap(), Health::Unhealthy);
        // Truth queries are refused while unhealthy; health probes are not.
        assert!(matches!(
            s.begin_probe(9, &GuestCommand::TokenIdentity),
            Err(OracleError::HealthNotUsable(Health::Unhealthy))
        ));
        assert_eq!(s.probe_health(9, true, 10).unwrap(), Health::Recovering);
        assert_eq!(s.probe_health(10, true, 10).unwrap(), Health::Healthy);
        // Over-budget latency is a miss even when the agent answered.
        assert_eq!(s.probe_health(11, true, 99_999).unwrap(), Health::Degraded);
    }
    #[test]
    fn illegal_transitions_and_tick_regression_are_refused() {
        let mut s = OracleSession::new(cfg()).unwrap();
        assert!(matches!(
            s.agent_ready(1),
            Err(OracleError::IllegalTransition { .. })
        ));
        s.start(10).unwrap();
        assert!(matches!(s.boot_begun(9), Err(OracleError::TickRegressed { .. })));
        assert!(s.begin_probe(11, &GuestCommand::Health).is_err());
    }
    #[test]
    fn snapshot_guard_blocks_dirty_inflight_and_look_in() {
        let mut s = ready_session();
        let t = s.begin_probe(5, &GuestCommand::TokenIdentity).unwrap();
        assert!(s.begin_snapshot(6).is_err());
        s.complete_probe(6, t, true, 5).unwrap();
        s.mark_dirty(7).unwrap();
        assert!(matches!(s.begin_snapshot(8), Err(OracleError::SnapshotBlocked(_))));
        let mut s2 = OracleSession::new(look_in_cfg(SocketAddr::from((
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            5901,
        ))))
        .unwrap();
        s2.start(1).unwrap();
        s2.boot_begun(2).unwrap();
        s2.agent_ready(3).unwrap();
        s2.probe_health(4, true, 10).unwrap();
        s2.enable_look_in(5, true).unwrap();
        assert_eq!(s2.begin_snapshot(6), Err(OracleError::LookInActive));
        s2.close_look_in(6).unwrap();
        s2.begin_snapshot(7).unwrap();
        assert_eq!(s2.begin_snapshot(8), Err(OracleError::NotReady(Lifecycle::Snapshotting)));
        s2.abort_guard(8).unwrap();
        assert_eq!(s2.state(), Lifecycle::Ready);
        assert!(s2.snapshots().is_empty());
    }
    #[test]
    fn rollback_needs_known_clean_snapshot_and_bumps_epoch() {
        let mut s = ready_session();
        assert_eq!(s.begin_rollback(5, 99), Err(OracleError::UnknownSnapshot(99)));
        s.begin_snapshot(5).unwrap();
        let snap = s.complete_snapshot(6, "base").unwrap();
        assert!(snap.clean);
        s.mark_dirty(7).unwrap();
        // Dirty is exactly when rollback should be allowed.
        s.begin_rollback(8, snap.id).unwrap();
        assert_eq!(s.complete_rollback(9).unwrap(), 1);
        assert_eq!(s.state(), Lifecycle::Booting);
        assert_eq!(s.health(), Health::Unknown);
        assert!(!s.is_dirty());
    }
    #[test]
    fn aborted_rollback_fails_the_session() {
        let mut s = ready_session();
        s.begin_snapshot(5).unwrap();
        let snap = s.complete_snapshot(6, "base").unwrap();
        s.begin_rollback(7, snap.id).unwrap();
        s.abort_guard(8).unwrap();
        assert_eq!(s.state(), Lifecycle::Failed);
        assert_eq!(s.health(), Health::Down);
        // Failed sessions may restart, but only through the front door.
        s.start(9).unwrap();
        s.boot_begun(10).unwrap();
        s.agent_ready(11).unwrap();
        assert_eq!(s.probe_health(12, true, 10).unwrap(), Health::Healthy);
    }
    #[test]
    fn stop_requires_no_inflight_and_closes_look_in() {
        let mut s = ready_session();
        let t = s.begin_probe(5, &GuestCommand::SessionInfo).unwrap();
        assert!(s.stop(6).is_err());
        s.complete_probe(6, t, true, 5).unwrap();
        assert_eq!(s.complete_probe(6, t, true, 5), Err(OracleError::UnknownTicket(t)));
        s.stop(7).unwrap();
        s.confirm_stopped(8).unwrap();
        assert_eq!(s.health(), Health::Down);
    }
    /// Five full cycles on one session: boot, prove health, truth query,
    /// snapshot, rollback, re-boot, re-prove, stop. Epoch and snapshot ids
    /// must advance monotonically and health must be re-earned each cycle.
    #[test]
    fn five_cycle_lifecycle_snapshot_rollback() {
        let mut s = OracleSession::new(cfg()).unwrap();
        let mut tick = 0u64;
        let mut next = move || {
            tick += 1;
            tick
        };
        for cycle in 0..5u64 {
            s.start(next()).unwrap();
            s.boot_begun(next()).unwrap();
            s.agent_ready(next()).unwrap();
            assert_eq!(s.health(), Health::Probing);
            let t = next();
            assert_eq!(s.probe_health(t, true, 10).unwrap(), Health::Healthy);
            let cmd = GuestCommand::parse("registry.query", &["HKCU\\Software\\Probe"]).unwrap();
            let ticket = s.begin_probe(next(), &cmd).unwrap();
            s.complete_probe(next(), ticket, true, 5).unwrap();
            s.begin_snapshot(next()).unwrap();
            let snap = s.complete_snapshot(next(), "cycle").unwrap();
            assert_eq!(snap.id, cycle + 1);
            assert_eq!(snap.epoch, cycle);
            assert!(snap.clean);
            s.begin_rollback(next(), snap.id).unwrap();
            assert_eq!(s.complete_rollback(next()).unwrap(), cycle + 1);
            assert_eq!(s.health(), Health::Unknown);
            s.agent_ready(next()).unwrap();
            let t = next();
            assert_eq!(s.probe_health(t, true, 10).unwrap(), Health::Healthy);
            s.stop(next()).unwrap();
            s.confirm_stopped(next()).unwrap();
            assert_eq!(s.state(), Lifecycle::Stopped);
        }
        assert_eq!(s.epoch(), 5);
        assert_eq!(s.boots(), 10);
        assert_eq!(s.snapshots().len(), 5);
        assert!(s.audit().len() <= AUDIT_CAP);
    }
}
