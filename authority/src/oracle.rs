//! Symbiotic hands-on oracle contract. Translator first: the oracle is a
//! supporting cold-path/lifecycle/probe layer around guest truth. It never
//! owns NT truth and is never consulted on the hot path.
//!
//! Authority split: guest owns NTFS/SAM/LSA/profile/hives/SIDs/DACLs/SMB
//! server; wineserver owns local handles/object lifetime/access-check flow/
//! final deny; Rust translator owns allowlisted NT semantics + local cache;
//! host owns block serving + QEMU orchestration; oracle owns lifecycle,
//! health, probe orchestration, cache epoch/snapshots, thin look-in.
//!
//! Current blockers encoded honestly, not faked: guest NIC driver
//! missing/stripped => LanmanServer/srv2/srvnet + SMB unverified (share
//! blocked); NK SMP 0xA race => single-vCPU only until verified; dirty /
//! single-writer guard fails closed. Contract only; nothing here boots a
//! guest or proves SMB/SMP live.

/// Single oracle path: session/lifecycle/health live in donor_oracle,
/// re-exported here. Root src/oracle.rs is transport only (unix/vsock/
/// tcp framing for reg.rs); brain/hub/bottle oracle flags are policy
/// checks, not second oracles. Do not add another oracle module.
#[cfg(feature = "group-system")]
pub use crate::donor_oracle::{
    GuestCommand, Health, HealthMonitor, Lifecycle, OracleConfig, OracleError,
    OracleSession,
};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TruthOwner {
    Host,
    Wineserver,
    RustTranslator,
    Guest,
    Oracle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned<T> {
    pub value: T,
    pub truth: TruthOwner,
}

impl<T> Owned<T> {
    pub fn new(value: T, truth: TruthOwner) -> Self {
        Self { value, truth }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedReason {
    HostBackingMounted,
    IscsiPortalLoopback,
    GuestNicMissing,
    SmbServerUnverified,
    NkSmpRace,
    DirtyVolume,
    GuestDown,
    ShareIdentityNotRestricted,
    SidAclParityMissing,
    OracleAuthorityViolation,
    HotPathOracleCall,
    LookinNotLoopback,
    TeardownIncomplete,
    ColdPathCacheMiss,
    NtSyncDeviceMissing,
    PassthroughForbidden,
    IllegalTransition,
}

/// Top-level oracle. Translator first; oracle/iSCSI/SMB support it.
#[derive(Debug, Clone)]
pub struct RustyTreeOracle {
    pub translator: TranslatorLink,
    pub lifecycle: OracleLifecycle,
    pub iscsi: IscsiLun,
    pub guest: GuestBoot,
    pub smb: SmbShare,
    pub lookin: ThinLookin,
    pub guard: DirtySingleWriterGuard,
    pub health: HealthReadyMarker,
    pub probes: ProbeSuite,
    pub teardown: TeardownPlan,
}

/// Narrow allowlist link from wineserver/ntdll into Rust NT modules.
/// Hot-path authority: wineserver + Rust translator. Never oracle.
#[derive(Debug, Clone)]
pub struct TranslatorLink {
    pub wine_tag: String,
    pub wine_commit: String,
    pub router_abi_version: u32,
    pub allowlist: Vec<RouteRule>,
    pub hot_path_authority: TruthOwner,
    pub consult: OracleConsultPolicy,
}

#[derive(Debug, Clone)]
pub struct RouteRule {
    pub service: String,
    pub object_type: String,
    pub info_class: String,
    pub backend: RouteBackend,
    pub fallback: RouteFallback,
    pub hot_path: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteBackend {
    NkObject,
    NkToken,
    NkAccessCheck,
    NkRegistry,
    Wineserver,
    UnicornSlice { slice_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteFallback {
    /// Fail closed.
    None,
    WineserverExplicit,
}

/// Oracle is consulted only at cold boundaries, never per syscall.
#[derive(Debug, Clone)]
pub struct OracleConsultPolicy {
    /// Invariant: must be false.
    pub hot_path_calls_oracle: bool,
    pub cold_triggers: Vec<ColdTrigger>,
    pub cache: TruthCachePolicy,
    pub fail_closed_on_stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColdTrigger {
    SessionStart,
    ProfileLoad,
    RegistryHiveSnapshot,
    NewAclObject,
    EpochExpiry,
    ProbeStart,
}

#[derive(Debug, Clone)]
pub struct TruthCachePolicy {
    pub max_stale: Duration,
    pub epoch_required: bool,
    /// Rust translator cache, seeded from guest truth.
    pub entries_owned_by: TruthOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OracleState {
    Stopped,
    Starting,
    Ready,
    Degraded,
    Dirty,
    Blocked,
    Stopping,
    Failed,
}

#[derive(Debug, Clone)]
pub struct OracleLifecycle {
    pub state: OracleState,
    /// Cache generation published by the oracle at cold boundaries.
    pub epoch: u64,
    pub blocked_reason: Option<BlockedReason>,
}

impl OracleLifecycle {
    /// Fail-closed state machine. Illegal transitions are rejected and
    /// leave the state unchanged. Dirty/Blocked never grant share access;
    /// share access is gated separately by `validate_pre_share`.
    pub fn transition(
        &mut self,
        next: OracleState,
        reason: Option<BlockedReason>,
    ) -> Result<(), BlockedReason> {
        use OracleState::*;
        let allowed = matches!(
            (self.state, next),
            (Stopped, Starting)
                | (Stopped, Blocked)
                | (Starting, Ready)
                | (Starting, Degraded)
                | (Starting, Dirty)
                | (Starting, Blocked)
                | (Starting, Failed)
                | (Ready, Degraded)
                | (Ready, Dirty)
                | (Ready, Blocked)
                | (Ready, Stopping)
                | (Ready, Failed)
                | (Degraded, Ready)
                | (Degraded, Dirty)
                | (Degraded, Blocked)
                | (Degraded, Stopping)
                | (Degraded, Failed)
                | (Dirty, Stopping)
                | (Dirty, Blocked)
                | (Dirty, Failed)
                | (Blocked, Stopping)
                | (Blocked, Failed)
                | (Stopping, Stopped)
                | (Stopping, Failed)
                | (Failed, Stopped)
                | (Failed, Blocked)
        ) || self.state == next;
        if !allowed {
            return Err(BlockedReason::IllegalTransition);
        }
        self.state = next;
        self.blocked_reason = reason;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct IscsiLun {
    /// Host owns block serving; never rw-mounts the backing disk.
    pub backing_disk: Owned<PathBuf>,
    pub target_iqn: String,
    /// Host bind (loopback-only portal shape).
    pub host_bind: SocketAddr,
    /// Address the guest uses to reach the portal; must not be loopback.
    pub guest_portal: Owned<SocketAddr>,
    pub auth: IscsiAuth,
    /// Guest is the exclusive NTFS writer.
    pub guest_exclusive_writer: Owned<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IscsiAuth {
    LoopbackNone,
    Chap { secret_ref: String },
}

#[derive(Debug, Clone)]
pub struct GuestBoot {
    pub machine: String,
    pub cpu: String,
    pub memory_mb: u32,
    pub cpus: u32,
    /// Inbox Win10 NIC model required; no VirtIO injection assumed.
    pub nic_model: String,
    pub serial_log: PathBuf,
    pub qmp_socket: PathBuf,
    pub display: DisplayMode,
    pub smp: SmpReadiness,
    pub passthrough: PassthroughPolicy,
    pub guest_truth: TruthOwner,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayMode {
    Headless,
    ThinLookinActive { bind: SocketAddr, ttl: Duration },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmpReadiness {
    /// NK SMP 0xA race: boot allowed at cpus=1 only.
    SingleVcpuOnly { reason: BlockedReason },
    MultiVcpuVerified { cycles_passed: u32 },
    Blocked { reason: BlockedReason },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassthroughPolicy {
    ForbiddenNoIommu,
    AllowedOnlyWithVerifiedIommu,
}

#[derive(Debug, Clone)]
pub struct SmbShare {
    /// Guest export root, e.g. `C:\Users`.
    pub export_root: Owned<String>,
    pub host_mount: PathBuf,
    /// Guest identity; must be restricted, never Administrator.
    pub mount_user: Owned<String>,
    /// Secret reference only (`credref:`/`env:`/`vault:`), never plaintext.
    pub credentials_ref: String,
    pub cifsacl: bool,
    pub nounix: bool,
    pub sid_acl_parity: bool,
    pub authoritative_deny: bool,
    pub readiness: SmbServerReadiness,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmbServerReadiness {
    Verified { srv2: bool, srvnet: bool, lanman_server: bool },
    /// Guest NIC/LanmanServer unverified: share blocked, never faked.
    Blocked { reason: BlockedReason },
}

/// Default headless. On-demand localhost look-in only; not WinPodX.
#[derive(Debug, Clone)]
pub struct ThinLookin {
    pub default_headless: bool,
    pub active_request: Option<LookinRequest>,
    /// Must be loopback.
    pub bind: SocketAddr,
    pub max_concurrent: u8,
    pub no_rail: bool,
    pub no_desktop_projection: bool,
    pub no_persistent_daemon: bool,
}

#[derive(Debug, Clone)]
pub struct LookinRequest {
    pub mode: LookinMode,
    pub ttl: Duration,
    pub auth_token_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookinMode {
    QmpScreendump,
    SerialTail,
    LocalhostVnc,
}

#[derive(Debug, Clone)]
pub struct DirtySingleWriterGuard {
    pub backing_disk: PathBuf,
    pub host_mount_policy: HostMountPolicy,
    pub guest_exclusive_writer: Owned<bool>,
    pub dirty_check: DirtyCheck,
    pub refuse_on_dirty: bool,
    pub refuse_when_guest_down: bool,
    pub fail_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostMountPolicy {
    /// Host must never rw-mount the backing disk.
    BlockServerOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirtyCheck {
    NtfsInfoMetadataOnly,
    NtfsFixDryRun,
    GuestMarkerAndDirtyFlag,
    Unavailable { reason: BlockedReason },
}

#[derive(Debug, Clone)]
pub struct HealthReadyMarker {
    /// Guest writes the marker; oracle only observes it.
    pub marker_path: Owned<String>,
    pub observed: Option<ReadyMarker>,
    pub max_age: Duration,
    pub qmp_liveness: QmpLiveness,
    pub smb_liveness: Option<SmbLiveness>,
    pub last_epoch: u64,
}

#[derive(Debug, Clone)]
pub struct ReadyMarker {
    pub session: u32,
    pub token: String,
    pub dirty: bool,
    pub boot_id: String,
    pub epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QmpLiveness {
    Alive,
    Dead { reason: BlockedReason },
    Unavailable { reason: BlockedReason },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmbLiveness {
    Verified,
    Blocked { reason: BlockedReason },
}

#[derive(Debug, Clone)]
pub struct ProbeSuite {
    pub leg_a: ProbeLeg,
    pub leg_b: ProbeLeg,
    pub leg_c: ProbeLeg,
    pub required_cycles: u32,
    pub require_fails_zero: bool,
}

#[derive(Debug, Clone)]
pub struct ProbeLeg {
    pub kind: ProbeLegKind,
    pub status: ProbeLegStatus,
    pub cycles_required: u32,
    pub cycles_passed: u32,
    pub fails: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeLegKind {
    LegALunBoot,
    LegBSmbParityDeny,
    LegCHardKillDirty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeLegStatus {
    NotRun,
    Running,
    Passed,
    Failed { reason: String },
    Blocked { reason: BlockedReason },
}

#[derive(Debug, Clone)]
pub struct TeardownPlan {
    pub steps: Vec<TeardownStep>,
    pub lazy_unmount_fallback: bool,
    pub verify_no_host_mount: bool,
    pub verify_no_iscsi_session: bool,
    pub verify_no_qemu_proc: bool,
    pub verify_dirty_or_clean: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeardownStep {
    UnmountShare,
    KillQemu,
    StopIscsi,
    CheckDirty,
    VerifyCleanup,
}

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

impl RustyTreeOracle {
    /// Locked current shape: translator hot path oracle-free, SMB blocked
    /// (guest NIC/LanmanServer unverified), single-vCPU only (NK SMP race),
    /// headless with loopback thin look-in, fail-closed dirty guard.
    pub fn locked() -> Self {
        let leg = |kind| ProbeLeg {
            kind,
            status: ProbeLegStatus::NotRun,
            cycles_required: 5,
            cycles_passed: 0,
            fails: 0,
        };
        Self {
            translator: TranslatorLink {
                wine_tag: "wine-12.0-rc2".into(),
                wine_commit: String::new(),
                router_abi_version: 1,
                allowlist: Vec::new(),
                hot_path_authority: TruthOwner::Wineserver,
                consult: OracleConsultPolicy {
                    hot_path_calls_oracle: false,
                    cold_triggers: vec![
                        ColdTrigger::SessionStart,
                        ColdTrigger::ProfileLoad,
                        ColdTrigger::EpochExpiry,
                        ColdTrigger::ProbeStart,
                    ],
                    cache: TruthCachePolicy {
                        max_stale: Duration::from_secs(300),
                        epoch_required: true,
                        entries_owned_by: TruthOwner::RustTranslator,
                    },
                    fail_closed_on_stale: true,
                },
            },
            lifecycle: OracleLifecycle {
                state: OracleState::Stopped,
                epoch: 0,
                blocked_reason: None,
            },
            iscsi: IscsiLun {
                backing_disk: Owned::new(
                    PathBuf::from("win10-root.img"),
                    TruthOwner::Host,
                ),
                target_iqn: "iqn.2026-12.tree.rustytree:win10-root".into(),
                host_bind: loopback(3260),
                guest_portal: Owned::new(
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)), 3260),
                    TruthOwner::Host,
                ),
                auth: IscsiAuth::LoopbackNone,
                guest_exclusive_writer: Owned::new(true, TruthOwner::Guest),
            },
            guest: GuestBoot {
                machine: "q35,accel=kvm".into(),
                cpu: "host".into(),
                memory_mb: 4096,
                cpus: 1,
                nic_model: "e1000".into(),
                serial_log: PathBuf::from("oracle-serial.log"),
                qmp_socket: PathBuf::from("/run/rustytree/qemu.qmp"),
                display: DisplayMode::Headless,
                smp: SmpReadiness::SingleVcpuOnly {
                    reason: BlockedReason::NkSmpRace,
                },
                passthrough: PassthroughPolicy::ForbiddenNoIommu,
                guest_truth: TruthOwner::Guest,
            },
            smb: SmbShare {
                export_root: Owned::new("C:\\Users".into(), TruthOwner::Guest),
                host_mount: PathBuf::from("/run/rustytree/share"),
                mount_user: Owned::new("nkprobe".into(), TruthOwner::Guest),
                credentials_ref: "credref:rustytree/smb-nkprobe".into(),
                cifsacl: true,
                nounix: true,
                sid_acl_parity: true,
                authoritative_deny: true,
                readiness: SmbServerReadiness::Blocked {
                    reason: BlockedReason::GuestNicMissing,
                },
            },
            lookin: ThinLookin {
                default_headless: true,
                active_request: None,
                bind: loopback(5900),
                max_concurrent: 1,
                no_rail: true,
                no_desktop_projection: true,
                no_persistent_daemon: true,
            },
            guard: DirtySingleWriterGuard {
                backing_disk: PathBuf::from("win10-root.img"),
                host_mount_policy: HostMountPolicy::BlockServerOnly,
                guest_exclusive_writer: Owned::new(true, TruthOwner::Guest),
                dirty_check: DirtyCheck::GuestMarkerAndDirtyFlag,
                refuse_on_dirty: true,
                refuse_when_guest_down: true,
                fail_closed: true,
            },
            health: HealthReadyMarker {
                marker_path: Owned::new(
                    "C:\\ProgramData\\rustytree-ready.json".into(),
                    TruthOwner::Guest,
                ),
                observed: None,
                max_age: Duration::from_secs(120),
                qmp_liveness: QmpLiveness::Unavailable {
                    reason: BlockedReason::GuestDown,
                },
                smb_liveness: Some(SmbLiveness::Blocked {
                    reason: BlockedReason::SmbServerUnverified,
                }),
                last_epoch: 0,
            },
            probes: ProbeSuite {
                leg_a: leg(ProbeLegKind::LegALunBoot),
                leg_b: ProbeLeg {
                    status: ProbeLegStatus::Blocked {
                        reason: BlockedReason::GuestNicMissing,
                    },
                    ..leg(ProbeLegKind::LegBSmbParityDeny)
                },
                leg_c: leg(ProbeLegKind::LegCHardKillDirty),
                required_cycles: 5,
                require_fails_zero: true,
            },
            teardown: TeardownPlan {
                steps: vec![
                    TeardownStep::UnmountShare,
                    TeardownStep::KillQemu,
                    TeardownStep::StopIscsi,
                    TeardownStep::CheckDirty,
                    TeardownStep::VerifyCleanup,
                ],
                lazy_unmount_fallback: true,
                verify_no_host_mount: true,
                verify_no_iscsi_session: true,
                verify_no_qemu_proc: true,
                verify_dirty_or_clean: true,
            },
        }
    }

    /// Invariants before guest boot. SMB blocked does not block boot;
    /// it blocks share access and leg B only.
    pub fn validate_pre_boot(&self) -> Result<(), BlockedReason> {
        if self.translator.consult.hot_path_calls_oracle {
            return Err(BlockedReason::HotPathOracleCall);
        }
        if !matches!(
            self.translator.hot_path_authority,
            TruthOwner::Wineserver | TruthOwner::RustTranslator
        ) {
            return Err(BlockedReason::OracleAuthorityViolation);
        }
        if self.iscsi.guest_portal.value.ip().is_loopback() {
            return Err(BlockedReason::IscsiPortalLoopback);
        }
        if !self.iscsi.host_bind.ip().is_loopback() {
            return Err(BlockedReason::OracleAuthorityViolation);
        }
        if self.guard.host_mount_policy != HostMountPolicy::BlockServerOnly
            || !self.guard.guest_exclusive_writer.value
            || !self.iscsi.guest_exclusive_writer.value
        {
            return Err(BlockedReason::HostBackingMounted);
        }
        if !self.guard.fail_closed
            || !self.guard.refuse_on_dirty
            || !self.guard.refuse_when_guest_down
        {
            return Err(BlockedReason::DirtyVolume);
        }
        match &self.guest.smp {
            SmpReadiness::Blocked { reason } => return Err(*reason),
            SmpReadiness::SingleVcpuOnly { reason } => {
                if self.guest.cpus != 1 {
                    return Err(*reason);
                }
            }
            SmpReadiness::MultiVcpuVerified { cycles_passed } => {
                if *cycles_passed < 5 {
                    return Err(BlockedReason::NkSmpRace);
                }
            }
        }
        if !self.lookin.bind.ip().is_loopback() {
            return Err(BlockedReason::LookinNotLoopback);
        }
        if !self.lookin.default_headless
            || !self.lookin.no_rail
            || !self.lookin.no_desktop_projection
            || !self.lookin.no_persistent_daemon
            || self.lookin.max_concurrent != 1
        {
            return Err(BlockedReason::OracleAuthorityViolation);
        }
        if let DisplayMode::ThinLookinActive { bind, .. } = &self.guest.display {
            if !bind.ip().is_loopback() {
                return Err(BlockedReason::LookinNotLoopback);
            }
        }
        Ok(())
    }

    /// Invariants before any share access. Fail closed on every gap:
    /// guest down, dirty marker, session 0, SMB unverified, parity
    /// missing, or unrestricted mount identity.
    pub fn validate_pre_share(&self) -> Result<(), BlockedReason> {
        self.validate_pre_boot()?;
        if !matches!(
            self.lifecycle.state,
            OracleState::Ready | OracleState::Degraded
        ) {
            return Err(BlockedReason::GuestDown);
        }
        let marker = self
            .health
            .observed
            .as_ref()
            .ok_or(BlockedReason::GuestDown)?;
        if marker.dirty {
            return Err(BlockedReason::DirtyVolume);
        }
        if marker.session == 0 || marker.token.is_empty() {
            return Err(BlockedReason::GuestDown);
        }
        match &self.smb.readiness {
            SmbServerReadiness::Verified {
                srv2,
                srvnet,
                lanman_server,
            } => {
                if !(*srv2 && *srvnet && *lanman_server) {
                    return Err(BlockedReason::SmbServerUnverified);
                }
            }
            SmbServerReadiness::Blocked { reason } => return Err(*reason),
        }
        if !self.smb.sid_acl_parity
            || !self.smb.authoritative_deny
            || !self.smb.cifsacl
            || !self.smb.nounix
        {
            return Err(BlockedReason::SidAclParityMissing);
        }
        if self
            .smb
            .mount_user
            .value
            .eq_ignore_ascii_case("Administrator")
        {
            return Err(BlockedReason::ShareIdentityNotRestricted);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_marker(dirty: bool) -> ReadyMarker {
        ReadyMarker {
            session: 1,
            token: "Administrator".into(),
            dirty,
            boot_id: "boot-1".into(),
            epoch: 1,
        }
    }

    fn share_ready_oracle() -> RustyTreeOracle {
        let mut o = RustyTreeOracle::locked();
        o.lifecycle.state = OracleState::Ready;
        o.health.observed = Some(ready_marker(false));
        o.smb.readiness = SmbServerReadiness::Verified {
            srv2: true,
            srvnet: true,
            lanman_server: true,
        };
        o
    }

    #[test]
    fn locked_shape_boots_single_vcpu_but_share_blocked() {
        let o = RustyTreeOracle::locked();
        assert_eq!(o.validate_pre_boot(), Ok(()));
        // Guest NIC/LanmanServer unverified: share blocked, never faked.
        assert_eq!(
            o.validate_pre_share(),
            Err(BlockedReason::GuestDown) // lifecycle still Stopped first
        );
        let mut o = o;
        o.lifecycle.state = OracleState::Ready;
        o.health.observed = Some(ready_marker(false));
        assert_eq!(
            o.validate_pre_share(),
            Err(BlockedReason::GuestNicMissing)
        );
    }

    #[test]
    fn hot_path_oracle_call_rejected() {
        let mut o = RustyTreeOracle::locked();
        o.translator.consult.hot_path_calls_oracle = true;
        assert_eq!(
            o.validate_pre_boot(),
            Err(BlockedReason::HotPathOracleCall)
        );
    }

    #[test]
    fn smb_blocked_pre_share() {
        let mut o = share_ready_oracle();
        o.smb.readiness = SmbServerReadiness::Blocked {
            reason: BlockedReason::SmbServerUnverified,
        };
        assert_eq!(
            o.validate_pre_share(),
            Err(BlockedReason::SmbServerUnverified)
        );
    }

    #[test]
    fn administrator_mount_user_rejected() {
        let mut o = share_ready_oracle();
        o.smb.mount_user.value = "Administrator".into();
        assert_eq!(
            o.validate_pre_share(),
            Err(BlockedReason::ShareIdentityNotRestricted)
        );
    }

    #[test]
    fn dirty_marker_rejected() {
        let mut o = share_ready_oracle();
        o.health.observed = Some(ready_marker(true));
        assert_eq!(o.validate_pre_share(), Err(BlockedReason::DirtyVolume));
    }

    #[test]
    fn loopback_guest_portal_rejected() {
        let mut o = RustyTreeOracle::locked();
        o.iscsi.guest_portal.value = loopback(3260);
        assert_eq!(
            o.validate_pre_boot(),
            Err(BlockedReason::IscsiPortalLoopback)
        );
    }

    #[test]
    fn smp_multi_vcpu_blocked_single_allowed() {
        let mut o = RustyTreeOracle::locked();
        assert_eq!(o.guest.cpus, 1);
        assert_eq!(o.validate_pre_boot(), Ok(()));
        o.guest.cpus = 2;
        assert_eq!(o.validate_pre_boot(), Err(BlockedReason::NkSmpRace));
    }

    #[test]
    fn lifecycle_illegal_transition_rejected() {
        let mut lc = OracleLifecycle {
            state: OracleState::Stopped,
            epoch: 0,
            blocked_reason: None,
        };
        assert_eq!(
            lc.transition(OracleState::Ready, None),
            Err(BlockedReason::IllegalTransition)
        );
        assert_eq!(lc.state, OracleState::Stopped);
        assert_eq!(lc.transition(OracleState::Starting, None), Ok(()));
        assert_eq!(lc.transition(OracleState::Ready, None), Ok(()));
        assert_eq!(
            lc.transition(OracleState::Dirty, Some(BlockedReason::DirtyVolume)),
            Ok(())
        );
        // Dirty cannot jump straight back to Ready; replay via restart only.
        assert_eq!(
            lc.transition(OracleState::Ready, None),
            Err(BlockedReason::IllegalTransition)
        );
    }

    #[test]
    fn thin_lookin_non_loopback_rejected() {
        let mut o = RustyTreeOracle::locked();
        o.lookin.bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 5)), 5900);
        assert_eq!(
            o.validate_pre_boot(),
            Err(BlockedReason::LookinNotLoopback)
        );
    }

    #[test]
    fn share_ready_shape_passes() {
        let o = share_ready_oracle();
        assert_eq!(o.validate_pre_share(), Ok(()));
    }
}
