//! Registry authority contract, translator-first.
//!
//! Hive/profile truth is the guest's (`NTUSER.DAT`, `SOFTWARE`, `SYSTEM`,
//! SAM/LSA) when verified, seeded cold-path only. If the guest hive is
//! absent or unverified the state is `Unbound` and profile-hive authority
//! fails closed. `user.reg` in a test prefix is a local artifact only:
//! never source of truth, never fallback owner, never binding proof.
//! Wineserver owns live handles/lifetime/SD storage/final deny; the Rust
//! translator owns allowlisted registry semantics only, never hive truth.

use crate::access_check::SecurityDescriptorView;

/// Who owns hive truth. Deliberately only two variants: wineserver and
/// `user.reg` cannot be named here, so they cannot become truth owners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveTruthOwner {
    Guest,
    Unbound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveTruthState {
    GuestBound { epoch: u64 },
    Unbound { reason: HiveUnboundReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveUnboundReason {
    GuestNicMissing,
    SmbServerUnverified,
    NtuserDatAbsent,
    VolumeDirtyOrDown,
    ColdSeedNotLoaded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HiveRoot {
    RegistryMachine,
    RegistryUser { sid: String },
    RegistryUsersDefault,
    RegistryCurrentConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveFileKind {
    NtuserDat,
    Software,
    System,
    Sam,
    Security,
    Default,
}

impl HiveFileKind {
    pub fn is_profile_hive(&self) -> bool {
        matches!(self, HiveFileKind::NtuserDat)
    }
    pub fn is_machine_hive(&self) -> bool {
        matches!(
            self,
            HiveFileKind::Software
                | HiveFileKind::System
                | HiveFileKind::Sam
                | HiveFileKind::Security
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiveIdentity {
    pub root: HiveRoot,
    pub file_kind: HiveFileKind,
    pub truth_owner: HiveTruthOwner,
    pub truth_state: HiveTruthState,
}

impl HiveIdentity {
    pub fn guest_bound(root: HiveRoot, file_kind: HiveFileKind, epoch: u64) -> Self {
        Self {
            root,
            file_kind,
            truth_owner: HiveTruthOwner::Guest,
            truth_state: HiveTruthState::GuestBound { epoch },
        }
    }
    pub fn unbound(root: HiveRoot, file_kind: HiveFileKind, reason: HiveUnboundReason) -> Self {
        Self {
            root,
            file_kind,
            truth_owner: HiveTruthOwner::Unbound,
            truth_state: HiveTruthState::Unbound { reason },
        }
    }
    pub fn validate(&self) -> Result<(), RegistryAuthorityError> {
        match self.truth_state {
            HiveTruthState::GuestBound { epoch } => {
                if self.truth_owner != HiveTruthOwner::Guest {
                    return Err(RegistryAuthorityError::TruthOwnerMismatch);
                }
                if epoch == 0 {
                    return Err(RegistryAuthorityError::EpochRequired);
                }
            }
            HiveTruthState::Unbound { .. } => {
                if self.truth_owner != HiveTruthOwner::Unbound {
                    return Err(RegistryAuthorityError::TruthOwnerMismatch);
                }
            }
        }
        Ok(())
    }
    /// A local prefix artifact can never be promoted to hive identity.
    pub fn from_local_artifact(
        _artifact: &LocalPrefixArtifact,
    ) -> Result<Self, RegistryAuthorityError> {
        Err(RegistryAuthorityError::ArtifactNotTruth)
    }
}

/// Test-prefix artifact, e.g. `user.reg` from the profile save probe.
/// Exists so the rejection is explicit and tested, not implied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPrefixArtifact {
    pub file_name: String,
}

impl LocalPrefixArtifact {
    pub fn claim_truth_owner(&self) -> Result<HiveTruthOwner, RegistryAuthorityError> {
        Err(RegistryAuthorityError::ArtifactNotTruth)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionBoundary {
    pub guest_logged_off: bool,
    pub volume_clean: bool,
    pub epoch: u64,
}

impl SessionBoundary {
    pub fn validate(&self) -> Result<(), RegistryAuthorityError> {
        if !self.guest_logged_off {
            return Err(RegistryAuthorityError::GuestStillLoggedOn);
        }
        if !self.volume_clean {
            return Err(RegistryAuthorityError::Unbound(
                HiveUnboundReason::VolumeDirtyOrDown,
            ));
        }
        if self.epoch == 0 {
            return Err(RegistryAuthorityError::EpochRequired);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveSyncPolicy {
    /// Guest hive not verified: profile-hive authority blocked/unbound.
    /// Local prefix artifacts are never promoted to truth or fallback.
    BlockedUnbound { reason: HiveUnboundReason },
    /// Cold-path seed from guest hive at a session boundary, only once
    /// guest export is verified.
    ColdSeedOnly {
        boundary: SessionBoundary,
        epoch: u64,
    },
}

impl HiveSyncPolicy {
    pub fn from_state(state: HiveTruthState) -> Self {
        match state {
            HiveTruthState::GuestBound { epoch } => Self::ColdSeedOnly {
                boundary: SessionBoundary {
                    guest_logged_off: true,
                    volume_clean: true,
                    epoch,
                },
                epoch,
            },
            HiveTruthState::Unbound { reason } => Self::BlockedUnbound { reason },
        }
    }
    pub fn validate(&self) -> Result<(), RegistryAuthorityError> {
        if let Self::ColdSeedOnly { boundary, epoch } = self {
            boundary.validate()?;
            if boundary.epoch != *epoch {
                return Err(RegistryAuthorityError::EpochRequired);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOrigin {
    HotPath,
    ColdSeed,
}

/// Oracle/guest seeding is cold-path only; never per-access hot path.
pub fn validate_seed_origin(
    origin: CallOrigin,
    policy: &HiveSyncPolicy,
) -> Result<(), RegistryAuthorityError> {
    if origin == CallOrigin::HotPath {
        return Err(RegistryAuthorityError::HotPathOracleSeed);
    }
    policy.validate()?;
    match policy {
        HiveSyncPolicy::ColdSeedOnly { .. } => Ok(()),
        HiveSyncPolicy::BlockedUnbound { reason } => Err(RegistryAuthorityError::Unbound(*reason)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryKeyPath {
    pub components: Vec<String>,
}

impl RegistryKeyPath {
    pub fn parse(path: &str) -> Result<Self, RegistryAuthorityError> {
        let trimmed = path.trim_matches('\\');
        if trimmed.is_empty() {
            return Err(RegistryAuthorityError::InvalidPath);
        }
        let mut components = Vec::new();
        for part in trimmed.split('\\') {
            if part.is_empty() || part == "." || part == ".." {
                return Err(RegistryAuthorityError::InvalidPath);
            }
            components.push(part.to_string());
        }
        Ok(Self { components })
    }
    fn starts_with_ci(&self, prefix: &[&str]) -> bool {
        self.components.len() >= prefix.len()
            && self
                .components
                .iter()
                .zip(prefix.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
    /// Proven allowlist subtree: `\Registry\Machine\Software\NKTest\...`
    pub fn is_nktest(&self) -> bool {
        self.starts_with_ci(&["Registry", "Machine", "Software", "NKTest"])
    }
    pub fn is_profile_hive_path(&self) -> bool {
        self.starts_with_ci(&["Registry", "User"])
            || self.starts_with_ci(&["Registry", "Users"])
            || self.starts_with_ci(&["HKEY_CURRENT_USER"])
            || self.starts_with_ci(&["HKCU"])
    }
    pub fn is_machine_hive_path(&self) -> bool {
        self.starts_with_ci(&["Registry", "Machine"])
            || self.starts_with_ci(&["HKEY_LOCAL_MACHINE"])
            || self.starts_with_ci(&["HKLM"])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryValueType {
    None,
    Sz,
    ExpandSz,
    Binary,
    Dword,
    DwordBigEndian,
    Link,
    MultiSz,
    Qword,
    Unknown(u32),
}

impl RegistryValueType {
    pub fn from_raw(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::Sz,
            2 => Self::ExpandSz,
            3 => Self::Binary,
            4 => Self::Dword,
            5 => Self::DwordBigEndian,
            6 => Self::Link,
            7 => Self::MultiSz,
            11 => Self::Qword,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryValue {
    pub name: String,
    pub value_type: RegistryValueType,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolatilePolicy {
    NonVolatile,
    Volatile,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPolicy {
    NotLink,
    SymbolicLink,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wow64Policy {
    NativeView,
    Wow64_32Key,
    Wow64_64Key,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationPolicy {
    None,
    NotifyChangeKey,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionPolicy {
    None,
    Transacted,
}

/// Honest support gate: unimplemented semantics return NotSupported,
/// never a zero-filled placeholder success.
pub fn check_semantics_supported(
    volatile: VolatilePolicy,
    link: LinkPolicy,
    wow64: Wow64Policy,
    notification: NotificationPolicy,
    transaction: TransactionPolicy,
) -> Result<(), RegistryAuthorityError> {
    if volatile == VolatilePolicy::Volatile
        || link == LinkPolicy::SymbolicLink
        || wow64 != Wow64Policy::NativeView
        || notification == NotificationPolicy::NotifyChangeKey
        || transaction == TransactionPolicy::Transacted
    {
        return Err(RegistryAuthorityError::NotSupported);
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct RegistryKeySnapshot {
    pub path: RegistryKeyPath,
    pub class_name: Option<String>,
    /// `None` means unknown; never zero-filled.
    pub last_write_time: Option<u64>,
    pub volatile: VolatilePolicy,
    pub link: LinkPolicy,
    pub wow64: Wow64Policy,
    pub security_descriptor: Option<SecurityDescriptorView>,
    pub values: Vec<RegistryValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryService {
    CreateKey,
    OpenKey,
    QueryKey,
    SetValue,
    QueryValue,
    EnumerateKey,
    EnumerateValue,
    DeleteKey,
    DeleteValue,
    QuerySecurity,
    SetSecurity,
    NotifyChangeKey,
    TransactedCreate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownRoutePolicy {
    WineserverLegacy,
    FailClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryRoute {
    /// Allowlisted translator semantics; wineserver still owns handles
    /// and final deny.
    Translator,
    WineserverLegacy,
    BlockedUnbound {
        reason: HiveUnboundReason,
    },
    FailClosed {
        error: RegistryAuthorityError,
    },
}

#[derive(Debug, Clone)]
pub struct RegistryAuthority {
    pub profile_hive: HiveIdentity,
    pub machine_hive: HiveIdentity,
    pub unknown_route_policy: UnknownRoutePolicy,
}

impl RegistryAuthority {
    /// Current reality: guest profile/machine hives unverified (NIC/SMB
    /// blocked, no NTUSER.DAT in test prefix) => Unbound, fail closed.
    pub fn locked_current() -> Self {
        Self {
            profile_hive: HiveIdentity::unbound(
                HiveRoot::RegistryUser { sid: String::new() },
                HiveFileKind::NtuserDat,
                HiveUnboundReason::NtuserDatAbsent,
            ),
            machine_hive: HiveIdentity::unbound(
                HiveRoot::RegistryMachine,
                HiveFileKind::Software,
                HiveUnboundReason::ColdSeedNotLoaded,
            ),
            unknown_route_policy: UnknownRoutePolicy::WineserverLegacy,
        }
    }

    pub fn profile_sync_policy(&self) -> HiveSyncPolicy {
        HiveSyncPolicy::from_state(self.profile_hive.truth_state)
    }

    pub fn validate_profile_authority(&self) -> Result<u64, RegistryAuthorityError> {
        self.profile_hive.validate()?;
        match self.profile_hive.truth_state {
            HiveTruthState::GuestBound { epoch } => Ok(epoch),
            HiveTruthState::Unbound { reason } => Err(RegistryAuthorityError::Unbound(reason)),
        }
    }

    pub fn validate_machine_authority(&self) -> Result<u64, RegistryAuthorityError> {
        self.machine_hive.validate()?;
        match self.machine_hive.truth_state {
            HiveTruthState::GuestBound { epoch } => Ok(epoch),
            HiveTruthState::Unbound { reason } => Err(RegistryAuthorityError::Unbound(reason)),
        }
    }

    pub fn route(&self, path: &RegistryKeyPath, service: RegistryService) -> RegistryRoute {
        if matches!(
            service,
            RegistryService::NotifyChangeKey | RegistryService::TransactedCreate
        ) {
            return RegistryRoute::FailClosed {
                error: RegistryAuthorityError::NotSupported,
            };
        }
        if path.is_nktest() {
            return RegistryRoute::Translator;
        }
        if path.is_profile_hive_path() {
            return match self.profile_hive.truth_state {
                HiveTruthState::GuestBound { epoch } if epoch > 0 => RegistryRoute::Translator,
                HiveTruthState::GuestBound { .. } => RegistryRoute::FailClosed {
                    error: RegistryAuthorityError::EpochRequired,
                },
                HiveTruthState::Unbound { reason } => RegistryRoute::BlockedUnbound { reason },
            };
        }
        if path.is_machine_hive_path() {
            // Machine hive semantics only from a verified cold seed.
            return match self.machine_hive.truth_state {
                HiveTruthState::GuestBound { epoch } if epoch > 0 => RegistryRoute::Translator,
                HiveTruthState::GuestBound { .. } => RegistryRoute::FailClosed {
                    error: RegistryAuthorityError::EpochRequired,
                },
                HiveTruthState::Unbound { reason } => RegistryRoute::BlockedUnbound { reason },
            };
        }
        match self.unknown_route_policy {
            UnknownRoutePolicy::WineserverLegacy => RegistryRoute::WineserverLegacy,
            UnknownRoutePolicy::FailClosed => RegistryRoute::FailClosed {
                error: RegistryAuthorityError::NotSupported,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryAuthorityError {
    Unbound(HiveUnboundReason),
    ArtifactNotTruth,
    TruthOwnerMismatch,
    EpochRequired,
    GuestStillLoggedOn,
    HotPathOracleSeed,
    InvalidPath,
    NotSupported,
}

impl RegistryAuthorityError {
    pub fn ntstatus(&self) -> u32 {
        match self {
            // Fail closed, honestly: authority not bound / not supported.
            Self::Unbound(_) | Self::NotSupported | Self::HotPathOracleSeed => 0xC000_00BB,
            Self::ArtifactNotTruth
            | Self::TruthOwnerMismatch
            | Self::EpochRequired
            | Self::GuestStillLoggedOn
            | Self::InvalidPath => 0xC000_000D,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound_authority() -> RegistryAuthority {
        RegistryAuthority {
            profile_hive: HiveIdentity::guest_bound(
                HiveRoot::RegistryUser {
                    sid: "S-1-5-21-0-0-0-1000".into(),
                },
                HiveFileKind::NtuserDat,
                7,
            ),
            machine_hive: HiveIdentity::guest_bound(
                HiveRoot::RegistryMachine,
                HiveFileKind::Software,
                7,
            ),
            unknown_route_policy: UnknownRoutePolicy::WineserverLegacy,
        }
    }

    #[test]
    fn unbound_ntuser_absent_blocks_profile_authority() {
        let auth = RegistryAuthority::locked_current();
        assert_eq!(
            auth.validate_profile_authority(),
            Err(RegistryAuthorityError::Unbound(
                HiveUnboundReason::NtuserDatAbsent
            ))
        );
        let path = RegistryKeyPath::parse(r"\Registry\User\S-1-5-21-0-0-0-1000\Software").unwrap();
        assert_eq!(
            auth.route(&path, RegistryService::OpenKey),
            RegistryRoute::BlockedUnbound {
                reason: HiveUnboundReason::NtuserDatAbsent
            }
        );
    }

    #[test]
    fn guest_bound_cold_seed_allowed() {
        let auth = bound_authority();
        assert_eq!(auth.validate_profile_authority(), Ok(7));
        let policy = auth.profile_sync_policy();
        assert!(matches!(
            policy,
            HiveSyncPolicy::ColdSeedOnly { epoch: 7, .. }
        ));
        assert_eq!(validate_seed_origin(CallOrigin::ColdSeed, &policy), Ok(()));
        let path = RegistryKeyPath::parse(r"\Registry\User\S-1-5-21-0-0-0-1000\Software").unwrap();
        assert_eq!(
            auth.route(&path, RegistryService::QueryValue),
            RegistryRoute::Translator
        );
    }

    #[test]
    fn user_reg_artifact_rejected_as_truth() {
        let artifact = LocalPrefixArtifact {
            file_name: "user.reg".into(),
        };
        assert_eq!(
            artifact.claim_truth_owner(),
            Err(RegistryAuthorityError::ArtifactNotTruth)
        );
        assert_eq!(
            HiveIdentity::from_local_artifact(&artifact),
            Err(RegistryAuthorityError::ArtifactNotTruth)
        );
    }

    #[test]
    fn wineserver_cannot_be_hive_truth_owner() {
        // Type-level: HiveTruthOwner has only Guest/Unbound. Validation
        // also rejects mismatched owner/state pairs.
        let mut hive =
            HiveIdentity::guest_bound(HiveRoot::RegistryMachine, HiveFileKind::Software, 1);
        hive.truth_owner = HiveTruthOwner::Unbound;
        assert_eq!(
            hive.validate(),
            Err(RegistryAuthorityError::TruthOwnerMismatch)
        );
    }

    #[test]
    fn sync_policy_from_state_both_branches() {
        assert_eq!(
            HiveSyncPolicy::from_state(HiveTruthState::Unbound {
                reason: HiveUnboundReason::SmbServerUnverified
            }),
            HiveSyncPolicy::BlockedUnbound {
                reason: HiveUnboundReason::SmbServerUnverified
            }
        );
        match HiveSyncPolicy::from_state(HiveTruthState::GuestBound { epoch: 3 }) {
            HiveSyncPolicy::ColdSeedOnly { boundary, epoch } => {
                assert_eq!(epoch, 3);
                assert!(boundary.guest_logged_off && boundary.volume_clean);
                assert_eq!(boundary.epoch, 3);
            }
            other => panic!("wrong policy {other:?}"),
        }
    }

    #[test]
    fn nktest_route_allowed_even_when_hives_unbound() {
        let auth = RegistryAuthority::locked_current();
        let path = RegistryKeyPath::parse(r"\Registry\Machine\Software\NKTest\Sub\Deep").unwrap();
        assert_eq!(
            auth.route(&path, RegistryService::SetValue),
            RegistryRoute::Translator
        );
    }

    #[test]
    fn unknown_route_legacy_or_fail_closed_per_policy() {
        let path = RegistryKeyPath::parse(r"\Registry\A\B").unwrap();
        let mut auth = RegistryAuthority::locked_current();
        assert_eq!(
            auth.route(&path, RegistryService::OpenKey),
            RegistryRoute::WineserverLegacy
        );
        auth.unknown_route_policy = UnknownRoutePolicy::FailClosed;
        assert_eq!(
            auth.route(&path, RegistryService::OpenKey),
            RegistryRoute::FailClosed {
                error: RegistryAuthorityError::NotSupported
            }
        );
    }

    #[test]
    fn hot_path_oracle_seed_rejected() {
        let policy = HiveSyncPolicy::from_state(HiveTruthState::GuestBound { epoch: 1 });
        assert_eq!(
            validate_seed_origin(CallOrigin::HotPath, &policy),
            Err(RegistryAuthorityError::HotPathOracleSeed)
        );
    }

    #[test]
    fn dirty_volume_is_unbound() {
        let boundary = SessionBoundary {
            guest_logged_off: true,
            volume_clean: false,
            epoch: 1,
        };
        assert_eq!(
            boundary.validate(),
            Err(RegistryAuthorityError::Unbound(
                HiveUnboundReason::VolumeDirtyOrDown
            ))
        );
        let auth = RegistryAuthority {
            profile_hive: HiveIdentity::unbound(
                HiveRoot::RegistryUser {
                    sid: "S-1-5-21-0-0-0-1000".into(),
                },
                HiveFileKind::NtuserDat,
                HiveUnboundReason::VolumeDirtyOrDown,
            ),
            ..RegistryAuthority::locked_current()
        };
        assert!(auth.validate_profile_authority().is_err());
    }

    #[test]
    fn machine_hive_cold_seed_only() {
        let path = RegistryKeyPath::parse(r"\Registry\Machine\Software\Vendor").unwrap();
        assert_eq!(
            RegistryAuthority::locked_current().route(&path, RegistryService::OpenKey),
            RegistryRoute::BlockedUnbound {
                reason: HiveUnboundReason::ColdSeedNotLoaded
            }
        );
        assert_eq!(
            bound_authority().route(&path, RegistryService::OpenKey),
            RegistryRoute::Translator
        );
    }

    #[test]
    fn unimplemented_semantics_honest_not_supported() {
        assert_eq!(
            check_semantics_supported(
                VolatilePolicy::NonVolatile,
                LinkPolicy::SymbolicLink,
                Wow64Policy::NativeView,
                NotificationPolicy::None,
                TransactionPolicy::None,
            ),
            Err(RegistryAuthorityError::NotSupported)
        );
        let auth = bound_authority();
        let path = RegistryKeyPath::parse(r"\Registry\Machine\Software\NKTest").unwrap();
        assert_eq!(
            auth.route(&path, RegistryService::NotifyChangeKey),
            RegistryRoute::FailClosed {
                error: RegistryAuthorityError::NotSupported
            }
        );
    }

    #[test]
    fn invalid_paths_rejected() {
        assert!(RegistryKeyPath::parse(r"\Registry\Machine\Software\NKTest\..\Evil").is_err());
        assert!(RegistryKeyPath::parse("").is_err());
    }
}
