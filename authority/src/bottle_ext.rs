//! Differentiator contracts: forked tenants, capability bottles, launcher
//! jail, shadow translator, signed truth bundle, bottle lockfile.
//! Contract/validation only — none of these are live-proven. No serde.

use crate::bottle::{AuthorityOwner, BlockedReason, SmbDialect};
use std::path::PathBuf;

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}

// ---------- ForkedTenant ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkedTenant {
    pub tenant_id: String,
    pub base_truth_epoch: u64,
    pub memory: TenantMemory,
    pub disk: DiskOverlay,
    pub session: AppSessionSpec,
    pub lifecycle: TenantLifecycle,
    pub authority: ForkAuthority,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TenantMemory {
    SnapshotFork { snapshot_id: String },
    ColdBoot,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskOverlay {
    pub base_lun: PathBuf,
    pub overlay_path: PathBuf,
    pub format: String,
    pub base_read_only: bool,
    pub single_writer: AuthorityOwner,
    pub discard_on_exit: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSessionSpec {
    pub exe_path: String,
    pub working_dir: String,
    pub identity: SessionIdentityMode,
    pub launcher_jail: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionIdentityMode { InheritedFromBaseLogon, EphemeralRestricted }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantLifecycle { SnapshotReady, Running, Frozen, Discarded, Failed }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForkAuthority {
    pub truth_owner: AuthorityOwner,
    pub host_leg_owner: AuthorityOwner,
    pub no_second_authority: bool,
}
impl ForkedTenant {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.tenant_id.trim().is_empty() || self.base_truth_epoch == 0
            || self.session.exe_path.trim().is_empty() {
            return Err(BlockedReason::ForkInvalid);
        }
        if let TenantMemory::SnapshotFork { snapshot_id } = &self.memory {
            if snapshot_id.trim().is_empty() { return Err(BlockedReason::ForkInvalid); }
        }
        if !self.disk.base_read_only { return Err(BlockedReason::ForkBaseWritable); }
        if self.disk.format != "qcow2" || self.disk.base_lun.as_os_str().is_empty()
            || self.disk.overlay_path.as_os_str().is_empty()
            || self.disk.base_lun == self.disk.overlay_path {
            return Err(BlockedReason::ForkInvalid);
        }
        if self.disk.single_writer != AuthorityOwner::Guest
            || self.authority.truth_owner != AuthorityOwner::Guest
            || self.authority.host_leg_owner != AuthorityOwner::HostRuntime
            || !self.authority.no_second_authority {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        Ok(())
    }
    /// Current reality: cold boot research shape, no snapshot fork proven.
    pub fn locked_current() -> Self {
        Self {
            tenant_id: "locked-current".into(), base_truth_epoch: 1,
            memory: TenantMemory::ColdBoot,
            disk: DiskOverlay { base_lun: "guest/base.qcow2".into(),
                overlay_path: "guest/overlay.qcow2".into(), format: "qcow2".into(),
                base_read_only: true, single_writer: AuthorityOwner::Guest,
                discard_on_exit: true },
            session: AppSessionSpec { exe_path: "C:\\app.exe".into(),
                working_dir: "C:\\".into(),
                identity: SessionIdentityMode::EphemeralRestricted, launcher_jail: None },
            lifecycle: TenantLifecycle::SnapshotReady,
            authority: ForkAuthority { truth_owner: AuthorityOwner::Guest,
                host_leg_owner: AuthorityOwner::HostRuntime, no_second_authority: true },
        }
    }
}

// ---------- BottleCapabilityProfile ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BottleCapabilityProfile {
    pub profile_id: String,
    pub token: CapabilityTokenProfile,
    pub fs: Vec<CapRule<FsCapability>>,
    pub registry: Vec<CapRule<RegistryCapability>>,
    pub network: NetworkCapability,
    pub network_allow_all_opt_in: bool,
    pub deny_by_default: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityTokenProfile {
    pub integrity_level: IntegrityLevelName,
    pub system_integrity_research_flag: bool,
    pub privileges_allowed: Vec<String>,
    pub restrict_sids: Vec<String>,
    pub allow_administrator_bypass: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityLevelName { Low, Medium, High, System }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapRule<T> { pub pattern: String, pub capability: T, pub mode: CapMode }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapMode { Allow, Deny }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsCapability { Read, Write, Delete, Execute }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryCapability { Query, Set, CreateKey, Delete, Notify }
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkCapability { None, LoopbackOnly, AllowHosts(Vec<String>), AllowAll }

fn pattern_ok(p: &str) -> bool {
    let p = p.trim();
    !p.is_empty() && p != "*" && p != "**"
}
impl BottleCapabilityProfile {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.profile_id.trim().is_empty() { return Err(BlockedReason::CapabilityInvalid); }
        if !self.deny_by_default { return Err(BlockedReason::CapabilityNotDenyByDefault); }
        if self.token.allow_administrator_bypass {
            return Err(BlockedReason::AdministratorBypassForbidden);
        }
        if self.token.integrity_level == IntegrityLevelName::System
            && !self.token.system_integrity_research_flag {
            return Err(BlockedReason::CapabilityInvalid);
        }
        if self.token.privileges_allowed.iter().any(|p| p.trim().is_empty())
            || self.token.restrict_sids.iter().any(|s| !s.starts_with("S-1-")) {
            return Err(BlockedReason::CapabilityInvalid);
        }
        if self.fs.iter().any(|r| !pattern_ok(&r.pattern))
            || self.registry.iter().any(|r| !pattern_ok(&r.pattern)) {
            return Err(BlockedReason::CapabilityInvalid);
        }
        match &self.network {
            NetworkCapability::AllowAll if !self.network_allow_all_opt_in =>
                return Err(BlockedReason::NetworkAllowAllForbidden),
            NetworkCapability::AllowHosts(hosts)
                if hosts.is_empty() || hosts.iter().any(|h| !pattern_ok(h)) =>
                return Err(BlockedReason::CapabilityInvalid),
            _ => {}
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self { profile_id: "locked-medium".into(),
            token: CapabilityTokenProfile { integrity_level: IntegrityLevelName::Medium,
                system_integrity_research_flag: false, privileges_allowed: vec![],
                restrict_sids: vec![], allow_administrator_bypass: false },
            fs: vec![], registry: vec![], network: NetworkCapability::LoopbackOnly,
            network_allow_all_opt_in: false, deny_by_default: true }
    }
}

// ---------- LauncherJail ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherJail {
    pub jail_id: String,
    pub launcher_tenant: ForkedTenant,
    pub game_host_bottle: String,
    pub exported_paths: Vec<JailExport>,
    pub network_identity: NetworkCapability,
    pub network_allow_all_opt_in: bool,
    pub game_executes_in_guest: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JailExport {
    pub guest_path: String,
    pub host_mount_path: PathBuf,
    pub protocol: SmbDialect,
    pub sid_acl_parity: bool,
    pub authoritative_deny_owner: AuthorityOwner,
}
impl LauncherJail {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.game_executes_in_guest { return Err(BlockedReason::LauncherJailGameInGuest); }
        self.launcher_tenant.validate()?;
        if self.jail_id.trim().is_empty() || self.game_host_bottle.trim().is_empty()
            || self.exported_paths.is_empty() {
            return Err(BlockedReason::LauncherJailInvalid);
        }
        if self.exported_paths.iter().any(|e| !e.sid_acl_parity) {
            return Err(BlockedReason::SidAclParityMissing);
        }
        if self.exported_paths.iter().any(|e| e.guest_path.trim().is_empty()
            || e.host_mount_path.as_os_str().is_empty()
            || e.authoritative_deny_owner != AuthorityOwner::Guest) {
            return Err(BlockedReason::LauncherJailInvalid);
        }
        if self.network_identity == NetworkCapability::AllowAll
            && !self.network_allow_all_opt_in {
            return Err(BlockedReason::NetworkAllowAllForbidden);
        }
        Ok(())
    }
}

// ---------- ShadowTranslator ----------
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowTranslator {
    pub primary: TranslatorBackend,
    pub shadow: TranslatorBackend,
    pub compare: ComparePolicy,
    pub promote: PromotePolicy,
    pub hot_path_primary_only: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslatorBackend {
    WineserverLegacy,
    NkRust { vendor_commit: String },
    Generated { artifact_hash: String, verified_epoch: u64 },
    UnicornSlice { slice_id: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparePolicy {
    pub services: Vec<String>,
    pub max_log_rate: u32,
    pub record_divergences: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PromotePolicy {
    pub require_cycles: u32,
    pub require_fails_zero: bool,
    pub require_agreement_rate: f32,
    pub manual_approval: bool,
}
pub(crate) fn backend_ok(b: &TranslatorBackend) -> bool {
    match b {
        TranslatorBackend::WineserverLegacy => true,
        TranslatorBackend::NkRust { vendor_commit } => hex(vendor_commit, 40),
        TranslatorBackend::Generated { artifact_hash, verified_epoch } =>
            hex(artifact_hash, 64) && *verified_epoch > 0,
        TranslatorBackend::UnicornSlice { slice_id } => !slice_id.trim().is_empty(),
    }
}
impl ShadowTranslator {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !self.hot_path_primary_only { return Err(BlockedReason::ShadowOnHotPath); }
        if self.primary == self.shadow || !backend_ok(&self.primary) || !backend_ok(&self.shadow)
            || self.compare.services.is_empty()
            || self.compare.services.iter().any(|s| !pattern_ok(s))
            || self.compare.max_log_rate == 0 {
            return Err(BlockedReason::ShadowInvalid);
        }
        if self.promote.require_cycles < 5 || !self.promote.require_fails_zero
            || self.promote.require_agreement_rate != 1.0 || !self.promote.manual_approval {
            return Err(BlockedReason::PromoteProofInsufficient);
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self {
            primary: TranslatorBackend::NkRust {
                vendor_commit: "d629c20b38ddab86c138699ca2a3c8fb646415df".into() },
            shadow: TranslatorBackend::WineserverLegacy,
            compare: ComparePolicy { services: vec!["NtAccessCheck".into()],
                max_log_rate: 100, record_divergences: true },
            promote: PromotePolicy { require_cycles: 5, require_fails_zero: true,
                require_agreement_rate: 1.0, manual_approval: true },
            hot_path_primary_only: true }
    }
}

// ---------- SignedTruthBundle ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedTruthBundle {
    pub bundle_id: String,
    pub guest_truth_epoch: u64,
    pub hives: Vec<HiveArtifact>,
    pub profile_paths: Vec<String>,
    pub sid_manifest_hash: String,
    pub acl_manifest_hash: String,
    pub signature: BundleSignature,
    pub conflict_rule: BundleConflictRule,
    pub live_merge_allowed: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiveArtifact { pub kind: HiveArtifactKind, pub sha256: String, pub size_bytes: u64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveArtifactKind { NtuserDat, Software, System }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleSignature { pub key_id: String, pub signature: Vec<u8>, pub signed_epoch: u64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleConflictRule { FailOnConflict, ManualResolve }
impl SignedTruthBundle {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.live_merge_allowed { return Err(BlockedReason::LiveHiveMergeForbidden); }
        if self.signature.signature.is_empty() || self.signature.key_id.trim().is_empty() {
            return Err(BlockedReason::BundleUnsigned);
        }
        if self.bundle_id.trim().is_empty() || self.guest_truth_epoch == 0
            || self.signature.signed_epoch != self.guest_truth_epoch
            || !self.hives.iter().any(|h| h.kind == HiveArtifactKind::NtuserDat)
            || self.hives.iter().any(|h| !hex(&h.sha256, 64) || h.size_bytes == 0)
            || !hex(&self.sid_manifest_hash, 64) || !hex(&self.acl_manifest_hash, 64)
            || self.profile_paths.iter().any(|p| p.trim().is_empty()) {
            return Err(BlockedReason::BundleInvalid);
        }
        Ok(())
    }
    /// Test fixture only — valid shape, not a real signed bundle.
    pub fn fixture_valid_shaped() -> Self {
        Self { bundle_id: "fixture".into(), guest_truth_epoch: 1,
            hives: vec![HiveArtifact { kind: HiveArtifactKind::NtuserDat,
                sha256: "a".repeat(64), size_bytes: 4096 }],
            profile_paths: vec!["C:\\Users\\fixture".into()],
            sid_manifest_hash: "b".repeat(64), acl_manifest_hash: "c".repeat(64),
            signature: BundleSignature { key_id: "fixture-key".into(),
                signature: vec![1, 2, 3], signed_epoch: 1 },
            conflict_rule: BundleConflictRule::FailOnConflict, live_merge_allowed: false }
    }
}

// ---------- BottleLockfile ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BottleLockfile {
    pub schema: u32,
    pub bottle_id: String,
    pub wine: ComponentPin,
    pub dxvk: ComponentPin,
    pub vkd3d: ComponentPin,
    pub nk_vendor: ComponentPin,
    pub guest_image: ComponentPin,
    pub components_sha256: String,
    pub signature: Option<BundleSignature>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentPin {
    pub name: String,
    pub tag_or_commit: String,
    pub sha256: Option<String>,
    pub source: String,
}
fn pin_ok(p: &ComponentPin) -> bool {
    !p.name.trim().is_empty() && !p.tag_or_commit.trim().is_empty()
        && !p.source.trim().is_empty()
        && p.sha256.as_ref().map_or(true, |h| hex(h, 64))
}
impl BottleLockfile {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.schema == 0 || self.bottle_id.trim().is_empty()
            || ![&self.wine, &self.dxvk, &self.vkd3d, &self.nk_vendor, &self.guest_image]
                .iter().all(|p| pin_ok(p))
            || !hex(&self.nk_vendor.tag_or_commit, 40)
            || !hex(&self.components_sha256, 64) {
            return Err(BlockedReason::LockfileInvalid);
        }
        if let Some(sig) = &self.signature {
            if sig.signature.is_empty() || sig.key_id.trim().is_empty() || sig.signed_epoch == 0 {
                return Err(BlockedReason::BundleUnsigned);
            }
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        let pin = |name: &str, tag: &str| ComponentPin { name: name.into(),
            tag_or_commit: tag.into(), sha256: None, source: "locked-current".into() };
        Self { schema: 1, bottle_id: "locked-current".into(),
            wine: pin("wine", "wine-12.0-rc2"), dxvk: pin("dxvk", "unpinned"),
            vkd3d: pin("vkd3d-proton", "unpinned"),
            nk_vendor: pin("jgarzik/nk", "d629c20b38ddab86c138699ca2a3c8fb646415df"),
            guest_image: pin("guest", "unbound"),
            components_sha256: "d".repeat(64), signature: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn fork_locked_ok() { ForkedTenant::locked_current().validate().unwrap(); }
    #[test] fn fork_writable_base_rejected() {
        let mut f = ForkedTenant::locked_current(); f.disk.base_read_only = false;
        assert_eq!(f.validate(), Err(BlockedReason::ForkBaseWritable));
    }
    #[test] fn fork_epoch_and_format_rejected() {
        let mut f = ForkedTenant::locked_current(); f.base_truth_epoch = 0;
        assert_eq!(f.validate(), Err(BlockedReason::ForkInvalid));
        let mut f = ForkedTenant::locked_current(); f.disk.format = "raw".into();
        assert_eq!(f.validate(), Err(BlockedReason::ForkInvalid));
    }
    #[test] fn capability_locked_ok() { BottleCapabilityProfile::locked_current().validate().unwrap(); }
    #[test] fn capability_admin_and_allowall_rejected() {
        let mut c = BottleCapabilityProfile::locked_current();
        c.token.allow_administrator_bypass = true;
        assert_eq!(c.validate(), Err(BlockedReason::AdministratorBypassForbidden));
        let mut c = BottleCapabilityProfile::locked_current();
        c.network = NetworkCapability::AllowAll;
        assert_eq!(c.validate(), Err(BlockedReason::NetworkAllowAllForbidden));
        c.network_allow_all_opt_in = true; c.validate().unwrap();
    }
    #[test] fn capability_system_and_wildcard_rejected() {
        let mut c = BottleCapabilityProfile::locked_current();
        c.token.integrity_level = IntegrityLevelName::System;
        assert_eq!(c.validate(), Err(BlockedReason::CapabilityInvalid));
        let mut c = BottleCapabilityProfile::locked_current();
        c.fs.push(CapRule { pattern: "*".into(), capability: FsCapability::Read, mode: CapMode::Allow });
        assert_eq!(c.validate(), Err(BlockedReason::CapabilityInvalid));
    }
    fn jail() -> LauncherJail {
        LauncherJail { jail_id: "j".into(), launcher_tenant: ForkedTenant::locked_current(),
            game_host_bottle: "game".into(),
            exported_paths: vec![JailExport { guest_path: "C:\\saves".into(),
                host_mount_path: "/mnt/saves".into(), protocol: SmbDialect::Smb3_1_1,
                sid_acl_parity: true, authoritative_deny_owner: AuthorityOwner::Guest }],
            network_identity: NetworkCapability::LoopbackOnly,
            network_allow_all_opt_in: false, game_executes_in_guest: false }
    }
    #[test] fn jail_ok_and_game_in_guest_rejected() {
        jail().validate().unwrap();
        let mut j = jail(); j.game_executes_in_guest = true;
        assert_eq!(j.validate(), Err(BlockedReason::LauncherJailGameInGuest));
    }
    #[test] fn jail_parity_rejected() {
        let mut j = jail(); j.exported_paths[0].sid_acl_parity = false;
        assert_eq!(j.validate(), Err(BlockedReason::SidAclParityMissing));
    }
    #[test] fn shadow_locked_ok() { ShadowTranslator::locked_current().validate().unwrap(); }
    #[test] fn shadow_promote_and_generated_rejected() {
        let mut s = ShadowTranslator::locked_current(); s.promote.require_cycles = 4;
        assert_eq!(s.validate(), Err(BlockedReason::PromoteProofInsufficient));
        let mut s = ShadowTranslator::locked_current();
        s.shadow = TranslatorBackend::Generated { artifact_hash: "a".repeat(64), verified_epoch: 0 };
        assert_eq!(s.validate(), Err(BlockedReason::ShadowInvalid));
    }
    #[test] fn bundle_fixture_ok_unsigned_fails() {
        SignedTruthBundle::fixture_valid_shaped().validate().unwrap();
        let mut b = SignedTruthBundle::fixture_valid_shaped();
        b.signature.signature.clear();
        assert_eq!(b.validate(), Err(BlockedReason::BundleUnsigned));
    }
    #[test] fn bundle_live_merge_and_epoch_rejected() {
        let mut b = SignedTruthBundle::fixture_valid_shaped(); b.live_merge_allowed = true;
        assert_eq!(b.validate(), Err(BlockedReason::LiveHiveMergeForbidden));
        let mut b = SignedTruthBundle::fixture_valid_shaped(); b.signature.signed_epoch = 2;
        assert_eq!(b.validate(), Err(BlockedReason::BundleInvalid));
    }
    #[test] fn lockfile_locked_ok() { BottleLockfile::locked_current().validate().unwrap(); }
    #[test] fn lockfile_bad_nk_pin_rejected() {
        let mut l = BottleLockfile::locked_current();
        l.nk_vendor.tag_or_commit = "abc".into();
        assert_eq!(l.validate(), Err(BlockedReason::LockfileInvalid));
    }
}
