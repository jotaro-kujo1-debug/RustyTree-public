//! SplitExecutionBottle: Bottles orchestrates, authority stays split.
//!
//! Bottles (or any prefix manager) owns lifecycle/config only. Host leg
//! runs the game natively (Wine/DXVK/NTsync, native windows). Guest leg
//! is the headless truth tenant (NTFS/SAM/LSA/profile/hives/SMB deny).
//! Translator leg is allowlisted NT semantics, hot-path local, oracle
//! cold-seed only. No user.reg truth, no desktop projection, no
//! anti-cheat bypass. Contract/validation only: boots nothing, proves
//! nothing live. No serde: staticlib stays lean.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitExecutionBottle {
    pub id: String,
    pub config: BottleConfig,
    pub host_game_leg: HostGameLeg,
    pub guest_truth_leg: GuestTruthLeg,
    pub translator_leg: TranslatorLeg,
    pub fs_bridge: SharedFsBridge,
    pub lookin: NoVncLookin,
    pub snapshots: SnapshotPolicy,
    pub invariants: SplitInvariants,
}

impl SplitExecutionBottle {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.id.trim().is_empty() {
            return Err(BlockedReason::EmptyBottleId);
        }
        self.invariants.validate()?;
        self.config.validate()?;
        self.host_game_leg.validate()?;
        self.guest_truth_leg.validate()?;
        self.translator_leg.validate()?;
        self.fs_bridge.validate()?;
        self.lookin.validate()?;
        self.snapshots.validate()?;
        Ok(())
    }

    /// Share/profile access is ready only when guest truth is bound and
    /// SMB server readiness is verified. Unbound is a valid contract
    /// state; it just grants nothing.
    pub fn share_access_ready(&self) -> bool {
        matches!(self.guest_truth_leg.truth_state, GuestTruthState::Bound { epoch } if epoch > 0)
            && matches!(
                self.guest_truth_leg.smb_readiness,
                GuestSmbReadiness::Verified { srv2: true, srvnet: true, lanman_server: true }
            )
    }

    /// Current reality: Wine 12.0-rc2 host leg, NTsync selection
    /// unproven (prefer + fallback log), guest truth Unbound (NIC
    /// driver missing in stripped image, SMB unverified), single vCPU
    /// (NK SMP race), process rewind research-only.
    pub fn locked_current() -> Self {
        Self {
            id: "rustytree-locked-current".into(),
            config: BottleConfig {
                runner_manifest_version: 1,
                display_mode: DisplayMode::NativeHostWindows,
                game_display_owner: AuthorityOwner::HostRuntime,
                anti_cheat_policy: AntiCheatPolicy::BlockedBareMetalOnly,
            },
            host_game_leg: HostGameLeg {
                wine_tag: "wine-12.0-rc2".into(),
                wine_prefix: PathBuf::from("prefix-rc2"),
                arch: "win64".into(),
                dxvk_version: "dxvk".into(),
                vkd3d_version: "vkd3d-proton".into(),
                ntsync: NtSyncPolicy::PreferWithFallbackLog,
                dll_overrides: vec!["d3d11=n,b".into(), "dxgi=n,b".into()],
                env: Vec::new(),
                authority: AuthorityOwner::HostRuntime,
            },
            guest_truth_leg: GuestTruthLeg {
                kernel: GuestKernel::NkDropInWin10,
                vm: VmSpec {
                    qemu_bin: "qemu-system-x86_64".into(),
                    machine: "q35,accel=kvm".into(),
                    cpu: "host".into(),
                    memory_mb: 4096,
                    smp: VmSmp::SingleVcpuOnly,
                    nic_model: "e1000e".into(),
                    display: VmDisplay::HeadlessLoopbackVnc,
                    passthrough: PassthroughMode::ForbiddenNoIommu,
                    qmp_socket: PathBuf::from("/run/rustytree/qemu.qmp"),
                },
                lun: IscsiLunSpec {
                    backing_disk: PathBuf::from("win10-root.img"),
                    target_iqn: "iqn.2026-12.tree.rustytree:win10-root".into(),
                    host_bind: "127.0.0.1:3260".parse().unwrap(),
                    guest_portal: "10.0.2.2:3260".parse().unwrap(),
                    exclusive_writer: AuthorityOwner::Guest,
                },
                truth_owner: AuthorityOwner::Guest,
                truth_state: GuestTruthState::Unbound { reason: GuestUnboundReason::GuestNicMissing },
                single_writer_guard: SingleWriterGuard {
                    host_mount_policy: HostMountPolicy::BlockServerOnly,
                    refuse_on_dirty: true,
                    refuse_when_guest_down: true,
                    fail_closed: true,
                },
                smb_readiness: GuestSmbReadiness::Blocked {
                    reason: GuestUnboundReason::SmbServerUnverified,
                },
            },
            translator_leg: TranslatorLeg {
                router_abi: 1,
                allowlist: vec![
                    RouteRule {
                        service: "NtQueryObject".into(),
                        object_type: "Event".into(),
                        info_class: "ObjectBasicInformation".into(),
                        fallback: RouteFallback::WineserverLegacy,
                    },
                    RouteRule {
                        service: "NtAccessCheckAndAuditAlarm".into(),
                        object_type: "Token".into(),
                        info_class: "AccessCheck".into(),
                        fallback: RouteFallback::FailClosed,
                    },
                ],
                hot_path_authority: AuthorityOwner::Wineserver,
                hot_path_calls_oracle: false,
                cold_seed: ColdSeedPolicy {
                    seed_source: AuthorityOwner::Oracle,
                    max_stale: Duration::from_secs(300),
                    hard_miss_policy: HardMissPolicy::FailClosed,
                },
            },
            fs_bridge: SharedFsBridge {
                identity_transport: IdentityTransport::SmbCifsAcl { dialect_min: SmbDialect::Smb3_0 },
                bulk_transport: None,
                sid_acl_parity: true,
                authoritative_deny_owner: AuthorityOwner::Guest,
                host_unix_flattening: false,
            },
            lookin: NoVncLookin {
                enabled_on_demand: true,
                bind: "127.0.0.1:6080".parse().unwrap(),
                port: 6080,
                auth_token_ref: "credref:lookin".into(),
                ttl: Duration::from_secs(900),
                max_concurrent: 1,
                persistent_daemon: false,
                game_display_path: false,
                rail_or_desktop_projection: false,
            },
            snapshots: SnapshotPolicy {
                qemu_vm_snapshot: true,
                process_rewind: ProcessRewindState::ResearchOnly { proof_required: true },
            },
            invariants: SplitInvariants::all_required(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityOwner {
    BottlesHost,
    HostRuntime,
    Wineserver,
    RustTranslator,
    Guest,
    Oracle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BottleConfig {
    pub runner_manifest_version: u32,
    pub display_mode: DisplayMode,
    pub game_display_owner: AuthorityOwner,
    pub anti_cheat_policy: AntiCheatPolicy,
}

impl BottleConfig {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.runner_manifest_version == 0 {
            return Err(BlockedReason::InvalidManifestVersion);
        }
        if self.game_display_owner != AuthorityOwner::HostRuntime {
            return Err(BlockedReason::GameDisplayNotHostRuntime);
        }
        if self.display_mode != DisplayMode::NativeHostWindows {
            return Err(BlockedReason::GameDisplayNotNative);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    NativeHostWindows,
    LookinOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntiCheatPolicy {
    BlockedBareMetalOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostGameLeg {
    pub wine_tag: String,
    pub wine_prefix: PathBuf,
    pub arch: String,
    pub dxvk_version: String,
    pub vkd3d_version: String,
    pub ntsync: NtSyncPolicy,
    pub dll_overrides: Vec<String>,
    pub env: Vec<(String, String)>,
    pub authority: AuthorityOwner,
}

impl HostGameLeg {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.authority != AuthorityOwner::HostRuntime {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        if self.wine_tag.trim().is_empty() || self.arch.trim().is_empty() {
            return Err(BlockedReason::InvalidHostLeg);
        }
        // Narrow check only: mscoree override breaks .NET hosting shape.
        if self
            .dll_overrides
            .iter()
            .any(|d| d.to_ascii_lowercase().contains("mscoree"))
        {
            return Err(BlockedReason::UnsafeDllOverride);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NtSyncPolicy {
    Required,
    PreferWithFallbackLog,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestTruthLeg {
    pub kernel: GuestKernel,
    pub vm: VmSpec,
    pub lun: IscsiLunSpec,
    pub truth_owner: AuthorityOwner,
    pub truth_state: GuestTruthState,
    pub single_writer_guard: SingleWriterGuard,
    pub smb_readiness: GuestSmbReadiness,
}

impl GuestTruthLeg {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.truth_owner != AuthorityOwner::Guest {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        self.vm.validate()?;
        self.lun.validate()?;
        let g = &self.single_writer_guard;
        if g.host_mount_policy != HostMountPolicy::BlockServerOnly
            || !g.refuse_on_dirty
            || !g.refuse_when_guest_down
            || !g.fail_closed
        {
            return Err(BlockedReason::HostBackingMounted);
        }
        match (&self.truth_state, &self.smb_readiness) {
            (GuestTruthState::Bound { epoch }, GuestSmbReadiness::Verified { srv2, srvnet, lanman_server }) => {
                if *epoch == 0 || !(*srv2 && *srvnet && *lanman_server) {
                    return Err(BlockedReason::SmbServerUnverified);
                }
            }
            (GuestTruthState::Bound { .. }, GuestSmbReadiness::Blocked { .. }) => {
                return Err(BlockedReason::GuestTruthUnbound);
            }
            (_, GuestSmbReadiness::Verified { srv2, srvnet, lanman_server }) => {
                if !(*srv2 && *srvnet && *lanman_server) {
                    return Err(BlockedReason::SmbServerUnverified);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestKernel {
    NkDropInWin10,
    StockWin10,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmSpec {
    pub qemu_bin: String,
    pub machine: String,
    pub cpu: String,
    pub memory_mb: u32,
    pub smp: VmSmp,
    pub nic_model: String,
    pub display: VmDisplay,
    pub passthrough: PassthroughMode,
    pub qmp_socket: PathBuf,
}

impl VmSpec {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !self.machine.contains("accel=kvm") || self.cpu != "host" {
            return Err(BlockedReason::InvalidVmSpec);
        }
        if !(4096..=6144).contains(&self.memory_mb) {
            return Err(BlockedReason::InvalidVmSpec);
        }
        // Inbox Win10 NICs only; no virtio injection into guest truth leg.
        if !matches!(self.nic_model.as_str(), "e1000e" | "e1000" | "vmxnet3") {
            return Err(BlockedReason::InvalidVmSpec);
        }
        if self.qmp_socket.as_os_str().is_empty() {
            return Err(BlockedReason::InvalidVmSpec);
        }
        match self.smp {
            VmSmp::SingleVcpuOnly => Ok(()),
            VmSmp::MultiVcpu { verified: true, cycles_passed } if cycles_passed >= 5 => Ok(()),
            VmSmp::MultiVcpu { .. } => Err(BlockedReason::NkSmpRaceUnverified),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmSmp {
    SingleVcpuOnly,
    MultiVcpu { verified: bool, cycles_passed: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmDisplay {
    HeadlessLoopbackVnc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassthroughMode {
    ForbiddenNoIommu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IscsiLunSpec {
    pub backing_disk: PathBuf,
    pub target_iqn: String,
    pub host_bind: SocketAddr,
    pub guest_portal: SocketAddr,
    pub exclusive_writer: AuthorityOwner,
}

impl IscsiLunSpec {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.exclusive_writer != AuthorityOwner::Guest {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        if !self.host_bind.ip().is_loopback() {
            return Err(BlockedReason::HostBindNonLoopback);
        }
        if self.guest_portal.ip().is_loopback() {
            return Err(BlockedReason::GuestPortalLoopback);
        }
        if self.backing_disk.as_os_str().is_empty() || !self.target_iqn.starts_with("iqn.") {
            return Err(BlockedReason::InvalidLunSpec);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SingleWriterGuard {
    pub host_mount_policy: HostMountPolicy,
    pub refuse_on_dirty: bool,
    pub refuse_when_guest_down: bool,
    pub fail_closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostMountPolicy {
    BlockServerOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestTruthState {
    Bound { epoch: u64 },
    Unbound { reason: GuestUnboundReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestUnboundReason {
    GuestNicMissing,
    SmbServerUnverified,
    NtuserDatAbsent,
    VolumeDirtyOrDown,
    GuestNotBooted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestSmbReadiness {
    Verified { srv2: bool, srvnet: bool, lanman_server: bool },
    Blocked { reason: GuestUnboundReason },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslatorLeg {
    pub router_abi: u32,
    pub allowlist: Vec<RouteRule>,
    pub hot_path_authority: AuthorityOwner,
    pub hot_path_calls_oracle: bool,
    pub cold_seed: ColdSeedPolicy,
}

impl TranslatorLeg {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.router_abi == 0 || self.allowlist.is_empty() {
            return Err(BlockedReason::WildcardRoutingForbidden);
        }
        if self.hot_path_calls_oracle {
            return Err(BlockedReason::OracleHotPathIpc);
        }
        if !matches!(
            self.hot_path_authority,
            AuthorityOwner::Wineserver | AuthorityOwner::RustTranslator
        ) {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        if self.allowlist.iter().any(|r| {
            r.service.trim().is_empty()
                || r.info_class.trim().is_empty()
                || r.service.contains('*')
                || r.info_class.contains('*')
                || r.object_type.contains('*')
        }) {
            return Err(BlockedReason::WildcardRoutingForbidden);
        }
        if !matches!(
            self.cold_seed.seed_source,
            AuthorityOwner::Oracle | AuthorityOwner::Guest
        ) {
            return Err(BlockedReason::ColdSeedSourceInvalid);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRule {
    pub service: String,
    pub object_type: String,
    pub info_class: String,
    pub fallback: RouteFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteFallback {
    WineserverLegacy,
    FailClosed,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdSeedPolicy {
    pub seed_source: AuthorityOwner,
    pub max_stale: Duration,
    pub hard_miss_policy: HardMissPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardMissPolicy {
    FailClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedFsBridge {
    pub identity_transport: IdentityTransport,
    pub bulk_transport: Option<BulkTransport>,
    pub sid_acl_parity: bool,
    pub authoritative_deny_owner: AuthorityOwner,
    pub host_unix_flattening: bool,
}

impl SharedFsBridge {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.host_unix_flattening {
            return Err(BlockedReason::UnixModeFlatteningForbidden);
        }
        if !self.sid_acl_parity {
            return Err(BlockedReason::SidAclParityMissing);
        }
        if self.authoritative_deny_owner != AuthorityOwner::Guest {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityTransport {
    SmbCifsAcl { dialect_min: SmbDialect },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmbDialect {
    Smb3_0,
    Smb3_1_1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkTransport {
    VirtioFs,
    NineP,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoVncLookin {
    pub enabled_on_demand: bool,
    pub bind: SocketAddr,
    pub port: u16,
    pub auth_token_ref: String,
    pub ttl: Duration,
    pub max_concurrent: u8,
    pub persistent_daemon: bool,
    pub game_display_path: bool,
    pub rail_or_desktop_projection: bool,
}

impl NoVncLookin {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !self.bind.ip().is_loopback() {
            return Err(BlockedReason::LookinNonLoopback);
        }
        if self.persistent_daemon {
            return Err(BlockedReason::PersistentLookinDaemonForbidden);
        }
        if self.game_display_path {
            return Err(BlockedReason::VncAsGameDisplayForbidden);
        }
        if self.rail_or_desktop_projection {
            return Err(BlockedReason::DesktopProjectionForbidden);
        }
        if self.max_concurrent != 1 {
            return Err(BlockedReason::LookinConcurrencyInvalid);
        }
        if self.ttl.is_zero() || self.auth_token_ref.trim().is_empty() {
            return Err(BlockedReason::LookinTtlInvalid);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotPolicy {
    pub qemu_vm_snapshot: bool,
    pub process_rewind: ProcessRewindState,
}

impl SnapshotPolicy {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        match self.process_rewind {
            ProcessRewindState::Verified { cycles_passed } if cycles_passed < 5 => {
                Err(BlockedReason::ProcessRewindUnproven)
            }
            ProcessRewindState::ResearchOnly { proof_required: false } => {
                Err(BlockedReason::ProcessRewindUnproven)
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRewindState {
    Unsupported,
    ResearchOnly { proof_required: bool },
    Verified { cycles_passed: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitInvariants {
    pub single_ntfs_writer: bool,
    pub guest_owns_windows_truth: bool,
    pub host_never_rw_mounts_ntfs: bool,
    pub wineserver_owns_final_deny: bool,
    pub no_second_authority_split: bool,
    pub no_user_reg_as_truth: bool,
    pub no_oracle_hot_path_ipc: bool,
    pub no_cached_hard_miss_authority: bool,
    pub no_anticheat_bypass: bool,
}

impl SplitInvariants {
    pub fn all_required() -> Self {
        Self {
            single_ntfs_writer: true,
            guest_owns_windows_truth: true,
            host_never_rw_mounts_ntfs: true,
            wineserver_owns_final_deny: true,
            no_second_authority_split: true,
            no_user_reg_as_truth: true,
            no_oracle_hot_path_ipc: true,
            no_cached_hard_miss_authority: true,
            no_anticheat_bypass: true,
        }
    }

    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !self.single_ntfs_writer
            || !self.guest_owns_windows_truth
            || !self.host_never_rw_mounts_ntfs
            || !self.wineserver_owns_final_deny
            || !self.no_second_authority_split
            || !self.no_user_reg_as_truth
            || !self.no_oracle_hot_path_ipc
            || !self.no_cached_hard_miss_authority
            || !self.no_anticheat_bypass
        {
            return Err(BlockedReason::InvariantViolation);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedReason {
    EmptyBottleId,
    InvalidManifestVersion,
    GameDisplayNotHostRuntime,
    GameDisplayNotNative,
    InvalidHostLeg,
    UnsafeDllOverride,
    SecondAuthoritySplit,
    HostBackingMounted,
    HostBindNonLoopback,
    GuestPortalLoopback,
    InvalidLunSpec,
    InvalidVmSpec,
    NkSmpRaceUnverified,
    SmbServerUnverified,
    GuestTruthUnbound,
    OracleHotPathIpc,
    WildcardRoutingForbidden,
    ColdSeedSourceInvalid,
    UnixModeFlatteningForbidden,
    SidAclParityMissing,
    LookinNonLoopback,
    PersistentLookinDaemonForbidden,
    VncAsGameDisplayForbidden,
    DesktopProjectionForbidden,
    LookinConcurrencyInvalid,
    LookinTtlInvalid,
    ProcessRewindUnproven,
    InvariantViolation,
    ForkBaseWritable,
    ForkInvalid,
    CapabilityNotDenyByDefault,
    AdministratorBypassForbidden,
    NetworkAllowAllForbidden,
    CapabilityInvalid,
    LauncherJailGameInGuest,
    LauncherJailInvalid,
    ShadowOnHotPath,
    PromoteProofInsufficient,
    ShadowInvalid,
    LiveHiveMergeForbidden,
    BundleUnsigned,
    BundleInvalid,
    LockfileInvalid,
    HubInvalid,
    ConformanceInvalid,
    MutableBasePersistentState,
    ImmutableBaseInvalid,
    HostPlaintextAccessForbidden,
    SealedLunInvalid,
    CredentialVaultInvalid,
    TraceInvalid,
    DriverLoopInvalid,
    SingleWriterViolation,
    SystemInvalid,
    GuestAgentInvalid,
    LinuxBossInvalid,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked() -> SplitExecutionBottle {
        SplitExecutionBottle::locked_current()
    }

    #[test]
    fn locked_current_valid_but_share_not_ready() {
        let b = locked();
        assert_eq!(b.validate(), Ok(()));
        assert!(!b.share_access_ready());
        assert_eq!(b.host_game_leg.wine_tag, "wine-12.0-rc2");
        assert_eq!(b.host_game_leg.ntsync, NtSyncPolicy::PreferWithFallbackLog);
        assert_eq!(b.guest_truth_leg.vm.smp, VmSmp::SingleVcpuOnly);
        assert_eq!(
            b.config.anti_cheat_policy,
            AntiCheatPolicy::BlockedBareMetalOnly
        );
    }

    #[test]
    fn bound_verified_guest_grants_share_ready() {
        let mut b = locked();
        b.guest_truth_leg.truth_state = GuestTruthState::Bound { epoch: 1 };
        b.guest_truth_leg.smb_readiness = GuestSmbReadiness::Verified {
            srv2: true,
            srvnet: true,
            lanman_server: true,
        };
        assert_eq!(b.validate(), Ok(()));
        assert!(b.share_access_ready());
    }

    #[test]
    fn game_display_must_be_host_native() {
        let mut b = locked();
        b.config.game_display_owner = AuthorityOwner::Oracle;
        assert_eq!(b.validate(), Err(BlockedReason::GameDisplayNotHostRuntime));
        let mut b = locked();
        b.config.display_mode = DisplayMode::LookinOnly;
        assert_eq!(b.validate(), Err(BlockedReason::GameDisplayNotNative));
    }

    #[test]
    fn truth_owner_must_be_guest() {
        let mut b = locked();
        b.guest_truth_leg.truth_owner = AuthorityOwner::Wineserver;
        assert_eq!(b.validate(), Err(BlockedReason::SecondAuthoritySplit));
    }

    #[test]
    fn portal_and_bind_rules() {
        let mut b = locked();
        b.guest_truth_leg.lun.guest_portal = "127.0.0.1:3260".parse().unwrap();
        assert_eq!(b.validate(), Err(BlockedReason::GuestPortalLoopback));
        let mut b = locked();
        b.guest_truth_leg.lun.host_bind = "192.168.0.5:3260".parse().unwrap();
        assert_eq!(b.validate(), Err(BlockedReason::HostBindNonLoopback));
        let mut b = locked();
        b.guest_truth_leg.lun.exclusive_writer = AuthorityOwner::HostRuntime;
        assert_eq!(b.validate(), Err(BlockedReason::SecondAuthoritySplit));
    }

    #[test]
    fn smb_partial_or_bound_blocked_rejected() {
        let mut b = locked();
        b.guest_truth_leg.smb_readiness = GuestSmbReadiness::Verified {
            srv2: true,
            srvnet: false,
            lanman_server: true,
        };
        assert_eq!(b.validate(), Err(BlockedReason::SmbServerUnverified));
        let mut b = locked();
        b.guest_truth_leg.truth_state = GuestTruthState::Bound { epoch: 1 };
        assert_eq!(b.validate(), Err(BlockedReason::GuestTruthUnbound));
    }

    #[test]
    fn translator_no_wildcard_no_oracle_hot_path() {
        let mut b = locked();
        b.translator_leg.allowlist[0].service = "*".into();
        assert_eq!(b.validate(), Err(BlockedReason::WildcardRoutingForbidden));
        let mut b = locked();
        b.translator_leg.hot_path_calls_oracle = true;
        assert_eq!(b.validate(), Err(BlockedReason::OracleHotPathIpc));
        let mut b = locked();
        b.translator_leg.cold_seed.seed_source = AuthorityOwner::BottlesHost;
        assert_eq!(b.validate(), Err(BlockedReason::ColdSeedSourceInvalid));
    }

    #[test]
    fn fs_bridge_parity_guest_deny_no_flattening() {
        let mut b = locked();
        b.fs_bridge.sid_acl_parity = false;
        assert_eq!(b.validate(), Err(BlockedReason::SidAclParityMissing));
        let mut b = locked();
        b.fs_bridge.host_unix_flattening = true;
        assert_eq!(
            b.validate(),
            Err(BlockedReason::UnixModeFlatteningForbidden)
        );
        let mut b = locked();
        b.fs_bridge.authoritative_deny_owner = AuthorityOwner::Wineserver;
        assert_eq!(b.validate(), Err(BlockedReason::SecondAuthoritySplit));
        // Bulk transport alongside SMB identity is fine.
        let mut b = locked();
        b.fs_bridge.bulk_transport = Some(BulkTransport::VirtioFs);
        assert_eq!(b.validate(), Ok(()));
    }

    #[test]
    fn lookin_loopback_single_ttl_no_projection() {
        let mut b = locked();
        b.lookin.bind = "192.168.0.5:6080".parse().unwrap();
        assert_eq!(b.validate(), Err(BlockedReason::LookinNonLoopback));
        let mut b = locked();
        b.lookin.max_concurrent = 2;
        assert_eq!(b.validate(), Err(BlockedReason::LookinConcurrencyInvalid));
        let mut b = locked();
        b.lookin.ttl = Duration::ZERO;
        assert_eq!(b.validate(), Err(BlockedReason::LookinTtlInvalid));
        let mut b = locked();
        b.lookin.persistent_daemon = true;
        assert_eq!(
            b.validate(),
            Err(BlockedReason::PersistentLookinDaemonForbidden)
        );
        let mut b = locked();
        b.lookin.game_display_path = true;
        assert_eq!(b.validate(), Err(BlockedReason::VncAsGameDisplayForbidden));
        let mut b = locked();
        b.lookin.rail_or_desktop_projection = true;
        assert_eq!(b.validate(), Err(BlockedReason::DesktopProjectionForbidden));
    }

    #[test]
    fn invariants_all_required() {
        let mut b = locked();
        b.invariants.no_user_reg_as_truth = false;
        assert_eq!(b.validate(), Err(BlockedReason::InvariantViolation));
        let mut b = locked();
        b.invariants.no_anticheat_bypass = false;
        assert_eq!(b.validate(), Err(BlockedReason::InvariantViolation));
    }

    #[test]
    fn process_rewind_needs_proof() {
        let mut b = locked();
        b.snapshots.process_rewind = ProcessRewindState::Verified { cycles_passed: 4 };
        assert_eq!(b.validate(), Err(BlockedReason::ProcessRewindUnproven));
        let mut b = locked();
        b.snapshots.process_rewind = ProcessRewindState::Verified { cycles_passed: 5 };
        assert_eq!(b.validate(), Ok(()));
    }

    #[test]
    fn unsafe_dll_override_and_smp_race() {
        let mut b = locked();
        b.host_game_leg.dll_overrides.push("mscoree=n".into());
        assert_eq!(b.validate(), Err(BlockedReason::UnsafeDllOverride));
        let mut b = locked();
        b.guest_truth_leg.vm.smp = VmSmp::MultiVcpu { verified: false, cycles_passed: 9 };
        assert_eq!(b.validate(), Err(BlockedReason::NkSmpRaceUnverified));
        let mut b = locked();
        b.guest_truth_leg.vm.smp = VmSmp::MultiVcpu { verified: true, cycles_passed: 5 };
        assert_eq!(b.validate(), Ok(()));
    }
}
