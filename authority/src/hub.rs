//! Remaining differentiator contracts: shared truth hub, differential
//! conformance loop, immutable guest base, sealed LUN, launcher credential
//! vault, cross-boundary trace, legacy driver generation loop.
//! Contract/validation only — none live-proven. No serde, no secrets.

use crate::bottle::{AuthorityOwner, BlockedReason, GuestSmbReadiness, GuestUnboundReason};
use crate::bottle_ext::{backend_ok, TranslatorBackend};
use std::collections::HashSet;
use std::path::PathBuf;

fn hex(s: &str, n: usize) -> bool { s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit()) }
fn nonempty(s: &str) -> bool { !s.trim().is_empty() }
fn no_wildcard(s: &str) -> bool { nonempty(s) && !s.contains('*') }

// ---------- 1. SharedTruthHub ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedTruthHub {
    pub hub_id: String,
    pub guest_truth: SharedGuestTruth,
    pub bottles: Vec<HubBottleRef>,
    pub multiplexing: HubMultiplexing,
    pub invariants: HubInvariants,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedGuestTruth {
    pub vm_id: String,
    pub truth_owner: AuthorityOwner,
    pub single_writer: bool,
    pub exports: Vec<HubExport>,
    pub readiness: GuestSmbReadiness,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubExport {
    pub share_name: String,
    pub guest_path: String,
    pub purpose: HubExportPurpose,
    pub sid_acl_parity: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubExportPurpose { Profile, Saves, LauncherData, SharedDocs }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubBottleRef {
    pub bottle_id: String,
    pub host_prefix: PathBuf,
    pub capability_profile_id: String,
    pub uses_exports: Vec<String>,
    pub execution: AuthorityOwner,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HubMultiplexing {
    pub concurrent_bottles_max: u32,
    pub per_bottle_isolation: BottleIsolation,
    pub deny_cross_bottle_profile_reads: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottleIsolation { SeparatePrefixOnly, SeparatePrefixAndCapability }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HubInvariants {
    pub guest_sole_ntfs_writer: bool,
    pub no_host_ntfs_mount: bool,
    pub wineserver_final_deny: bool,
    pub oracle_hot_path_off: bool,
}
impl HubInvariants {
    pub fn all_required() -> Self {
        Self { guest_sole_ntfs_writer: true, no_host_ntfs_mount: true,
               wineserver_final_deny: true, oracle_hot_path_off: true }
    }
}
impl SharedTruthHub {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        let g = &self.guest_truth;
        if !nonempty(&self.hub_id) || !nonempty(&g.vm_id) || g.exports.is_empty()
            || self.bottles.is_empty() {
            return Err(BlockedReason::HubInvalid);
        }
        if g.truth_owner != AuthorityOwner::Guest {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        if !g.single_writer { return Err(BlockedReason::SingleWriterViolation); }
        let inv = &self.invariants;
        if !inv.guest_sole_ntfs_writer || !inv.no_host_ntfs_mount
            || !inv.wineserver_final_deny || !inv.oracle_hot_path_off {
            return Err(BlockedReason::InvariantViolation);
        }
        if g.exports.iter().any(|e| !e.sid_acl_parity) {
            return Err(BlockedReason::SidAclParityMissing);
        }
        let shares: HashSet<&str> = g.exports.iter().map(|e| e.share_name.as_str()).collect();
        if shares.len() != g.exports.len()
            || g.exports.iter().any(|e| !nonempty(&e.share_name) || !nonempty(&e.guest_path)) {
            return Err(BlockedReason::HubInvalid);
        }
        let mut ids = HashSet::new();
        for b in &self.bottles {
            if !nonempty(&b.bottle_id) || !ids.insert(b.bottle_id.as_str())
                || b.host_prefix.as_os_str().is_empty()
                || !nonempty(&b.capability_profile_id)
                || b.uses_exports.is_empty()
                || b.uses_exports.iter().any(|u| !shares.contains(u.as_str())) {
                return Err(BlockedReason::HubInvalid);
            }
            if b.execution != AuthorityOwner::HostRuntime {
                return Err(BlockedReason::SecondAuthoritySplit);
            }
        }
        let m = &self.multiplexing;
        if m.concurrent_bottles_max == 0
            || (m.concurrent_bottles_max as usize) < self.bottles.len()
            || !m.deny_cross_bottle_profile_reads {
            return Err(BlockedReason::HubInvalid);
        }
        if let GuestSmbReadiness::Verified { srv2, srvnet, lanman_server } = g.readiness {
            if !(srv2 && srvnet && lanman_server) {
                return Err(BlockedReason::SmbServerUnverified);
            }
        }
        Ok(())
    }
    /// True only when SMB readiness is fully Verified. Blocked validates
    /// as a contract but share access is not ready.
    pub fn share_access_ready(&self) -> bool {
        self.validate().is_ok() && matches!(self.guest_truth.readiness,
            GuestSmbReadiness::Verified { srv2: true, srvnet: true, lanman_server: true })
    }
    pub fn locked_current() -> Self {
        Self {
            hub_id: "rustytree-hub".into(),
            guest_truth: SharedGuestTruth {
                vm_id: "nk-guest".into(),
                truth_owner: AuthorityOwner::Guest,
                single_writer: true,
                exports: vec![
                    HubExport { share_name: "profile".into(),
                        guest_path: r"C:\Users\Administrator".into(),
                        purpose: HubExportPurpose::Profile, sid_acl_parity: true },
                    HubExport { share_name: "saves".into(),
                        guest_path: r"C:\Users\Administrator\Saved Games".into(),
                        purpose: HubExportPurpose::Saves, sid_acl_parity: true },
                ],
                readiness: GuestSmbReadiness::Blocked {
                    reason: GuestUnboundReason::SmbServerUnverified },
            },
            bottles: vec![HubBottleRef {
                bottle_id: "default".into(),
                host_prefix: PathBuf::from("prefixes/default"),
                capability_profile_id: "medium-loopback".into(),
                uses_exports: vec!["profile".into(), "saves".into()],
                execution: AuthorityOwner::HostRuntime,
            }],
            multiplexing: HubMultiplexing {
                concurrent_bottles_max: 4,
                per_bottle_isolation: BottleIsolation::SeparatePrefixAndCapability,
                deny_cross_bottle_profile_reads: true,
            },
            invariants: HubInvariants::all_required(),
        }
    }
}

// ---------- 2. DifferentialConformanceLoop ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DifferentialConformanceLoop {
    pub loop_id: String,
    pub subjects: Vec<ConformanceSubject>,
    pub oracle: AuthorityOwner,
    pub compare: ConformanceCompare,
    pub promotion: ConformancePromotion,
    pub artifacts: ConformanceArtifacts,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformanceSubject {
    pub service: String,
    pub object_type: String,
    pub info_class: String,
    pub cases: Vec<ConformanceCase>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformanceCase {
    pub case_id: String,
    pub input_digest: String,
    pub expectations_from_oracle: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConformanceCompare {
    pub max_divergences_allowed: u32,
    pub record_full_trace: bool,
    pub runs_on_hot_path: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformancePromotion {
    pub require_cycles: u32,
    pub require_fails_zero: bool,
    pub manual_approval: bool,
    pub target_backend: TranslatorBackend,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformanceArtifacts {
    pub regression_tests: Vec<PathBuf>,
    pub patch_candidate: Option<PathBuf>,
    pub signed_epoch: u64,
}
impl DifferentialConformanceLoop {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.oracle != AuthorityOwner::Guest {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        if self.compare.runs_on_hot_path { return Err(BlockedReason::OracleHotPathIpc); }
        if !nonempty(&self.loop_id) || self.subjects.is_empty()
            || self.compare.max_divergences_allowed != 0
            || self.artifacts.signed_epoch == 0
            || self.artifacts.regression_tests.is_empty()
            || self.artifacts.regression_tests.iter().any(|p| p.as_os_str().is_empty()) {
            return Err(BlockedReason::ConformanceInvalid);
        }
        for s in &self.subjects {
            if !no_wildcard(&s.service) || !no_wildcard(&s.object_type)
                || !no_wildcard(&s.info_class) || s.cases.is_empty()
                || s.cases.iter().any(|c| !nonempty(&c.case_id)
                    || !hex(&c.input_digest, 64) || !c.expectations_from_oracle) {
                return Err(BlockedReason::ConformanceInvalid);
            }
        }
        let p = &self.promotion;
        if p.require_cycles < 5 || !p.require_fails_zero || !p.manual_approval
            || !backend_ok(&p.target_backend) {
            return Err(BlockedReason::PromoteProofInsufficient);
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self {
            loop_id: "nt-conformance".into(),
            subjects: vec![ConformanceSubject {
                service: "NtAccessCheck".into(), object_type: "Token".into(),
                info_class: "AccessCheck".into(),
                cases: vec![ConformanceCase { case_id: "deny-write".into(),
                    input_digest: "a".repeat(64), expectations_from_oracle: true }],
            }],
            oracle: AuthorityOwner::Guest,
            compare: ConformanceCompare { max_divergences_allowed: 0,
                record_full_trace: true, runs_on_hot_path: false },
            promotion: ConformancePromotion { require_cycles: 5,
                require_fails_zero: true, manual_approval: true,
                target_backend: TranslatorBackend::NkRust {
                    vendor_commit: "d629c20b38ddab86c138699ca2a3c8fb646415df".into() } },
            artifacts: ConformanceArtifacts {
                regression_tests: vec![PathBuf::from("nk-om/access_probe.c")],
                patch_candidate: None, signed_epoch: 1 },
        }
    }
}

// ---------- 3. ImmutableGuestBase ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImmutableGuestBase {
    pub base_image: PathBuf,
    pub base_sha256: String,
    pub base_read_only: bool,
    pub overlay: BootOverlayPolicy,
    pub persistent_exports_only: bool,
    pub rollback_on_bad_boot: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootOverlayPolicy {
    PerBootCowQcow2 { discard_on_exit: bool },
    SnapshotPool { reusable_clean_snapshot: String },
}
impl ImmutableGuestBase {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !self.base_read_only { return Err(BlockedReason::ForkBaseWritable); }
        if !self.persistent_exports_only {
            return Err(BlockedReason::MutableBasePersistentState);
        }
        if self.base_image.as_os_str().is_empty() || !hex(&self.base_sha256, 64) {
            return Err(BlockedReason::ImmutableBaseInvalid);
        }
        match &self.overlay {
            BootOverlayPolicy::PerBootCowQcow2 { discard_on_exit } =>
                if !discard_on_exit { return Err(BlockedReason::ImmutableBaseInvalid); },
            BootOverlayPolicy::SnapshotPool { reusable_clean_snapshot } =>
                if !nonempty(reusable_clean_snapshot) {
                    return Err(BlockedReason::ImmutableBaseInvalid);
                },
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self { base_image: PathBuf::from("images/nk-win10-base.qcow2"),
            base_sha256: "b".repeat(64), base_read_only: true,
            overlay: BootOverlayPolicy::PerBootCowQcow2 { discard_on_exit: true },
            persistent_exports_only: true, rollback_on_bad_boot: true }
    }
}

// ---------- 4. SealedLun ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedLun {
    pub backing_disk: PathBuf,
    pub encryption: LunEncryption,
    pub key_custody: KeyCustody,
    /// Required explicit opt-in when custody is HostKeyringUnlockAtBoot.
    pub host_keyring_convenience_opt_in: bool,
    pub host_plaintext_access: bool,
    pub single_writer: AuthorityOwner,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LunEncryption { Luks2, BitLocker, LvmCrypt }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCustody {
    HostKeyringUnlockAtBoot,
    VtpmSealed,
    VirtioKeyGuestOnly,
}
impl SealedLun {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.host_plaintext_access {
            return Err(BlockedReason::HostPlaintextAccessForbidden);
        }
        if self.single_writer != AuthorityOwner::Guest {
            return Err(BlockedReason::SingleWriterViolation);
        }
        if self.backing_disk.as_os_str().is_empty() {
            return Err(BlockedReason::SealedLunInvalid);
        }
        if self.key_custody == KeyCustody::HostKeyringUnlockAtBoot
            && !self.host_keyring_convenience_opt_in {
            return Err(BlockedReason::SealedLunInvalid);
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self { backing_disk: PathBuf::from("images/win10-root.sealed"),
            encryption: LunEncryption::Luks2, key_custody: KeyCustody::VtpmSealed,
            host_keyring_convenience_opt_in: false,
            host_plaintext_access: false, single_writer: AuthorityOwner::Guest }
    }
}

// ---------- 5. LauncherCredentialVault ----------
/// References only — this struct has no plaintext secret field by design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherCredentialVault {
    pub launcher_id: String,
    /// Must be a `keyring:` reference, never a secret value.
    pub credential_ref: String,
    pub injection: CredentialInjection,
    pub stored_in_prefix: bool,
    pub stored_in_repo: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialInjection { ScopedRpc, GuestAgent }
impl LauncherCredentialVault {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !nonempty(&self.launcher_id)
            || !self.credential_ref.starts_with("keyring:")
            || self.credential_ref.len() <= "keyring:".len()
            || self.stored_in_prefix || self.stored_in_repo {
            return Err(BlockedReason::CredentialVaultInvalid);
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self { launcher_id: "launcher".into(),
            credential_ref: "keyring:rustytree/launcher".into(),
            injection: CredentialInjection::ScopedRpc,
            stored_in_prefix: false, stored_in_repo: false }
    }
}

// ---------- 6. CrossBoundaryTrace ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossBoundaryTrace {
    /// 32 lowercase hex chars (W3C trace-id shape).
    pub trace_id: String,
    pub spans: Vec<TraceSpanKind>,
    pub export: TraceExport,
    pub contains_secrets: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceSpanKind { HostWineCall, AllowlistRouter, RustTranslator, Smb, GuestNt }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceExport { Perfetto, OpenTelemetry }
impl CrossBoundaryTrace {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        const REQUIRED: [TraceSpanKind; 5] = [
            TraceSpanKind::HostWineCall, TraceSpanKind::AllowlistRouter,
            TraceSpanKind::RustTranslator, TraceSpanKind::Smb, TraceSpanKind::GuestNt];
        if !hex(&self.trace_id, 32) || self.trace_id != self.trace_id.to_lowercase()
            || self.contains_secrets
            || REQUIRED.iter().any(|r| !self.spans.contains(r)) {
            return Err(BlockedReason::TraceInvalid);
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self { trace_id: "0123456789abcdef0123456789abcdef".into(),
            spans: vec![TraceSpanKind::HostWineCall, TraceSpanKind::AllowlistRouter,
                TraceSpanKind::RustTranslator, TraceSpanKind::Smb, TraceSpanKind::GuestNt],
            export: TraceExport::Perfetto, contains_secrets: false }
    }
}

// ---------- 7. LegacyDriverGenerationLoop ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyDriverGenerationLoop {
    pub device_id: String,
    pub capture_sources: Vec<CaptureSource>,
    pub generated_module: PathBuf,
    pub verification: DriverVerification,
    pub clean_room: bool,
    pub anti_cheat_target: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSource { GuestHardwareTrace, AcpiTrace, UsbTrace }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriverVerification {
    pub guest_probe_cycles: u32,
    pub require_fails_zero: bool,
    pub manual_approval: bool,
}
impl LegacyDriverGenerationLoop {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if !nonempty(&self.device_id) || self.capture_sources.is_empty()
            || self.generated_module.as_os_str().is_empty()
            || self.generated_module.extension().map_or(true, |e| e != "rs")
            || !self.clean_room || self.anti_cheat_target {
            return Err(BlockedReason::DriverLoopInvalid);
        }
        let v = &self.verification;
        if v.guest_probe_cycles < 5 || !v.require_fails_zero || !v.manual_approval {
            return Err(BlockedReason::PromoteProofInsufficient);
        }
        Ok(())
    }
    pub fn locked_current() -> Self {
        Self { device_id: "legacy-device".into(),
            capture_sources: vec![CaptureSource::GuestHardwareTrace, CaptureSource::AcpiTrace],
            generated_module: PathBuf::from("drivers/legacy_device.rs"),
            verification: DriverVerification { guest_probe_cycles: 5,
                require_fails_zero: true, manual_approval: true },
            clean_room: true, anti_cheat_target: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn hub_locked_valid_share_not_ready() {
        let h = SharedTruthHub::locked_current();
        assert_eq!(h.validate(), Ok(()));
        assert!(!h.share_access_ready());
        assert_eq!(h.multiplexing.per_bottle_isolation,
                   BottleIsolation::SeparatePrefixAndCapability);
    }
    #[test] fn hub_verified_share_ready() {
        let mut h = SharedTruthHub::locked_current();
        h.guest_truth.readiness = GuestSmbReadiness::Verified {
            srv2: true, srvnet: true, lanman_server: true };
        assert!(h.share_access_ready());
        h.guest_truth.readiness = GuestSmbReadiness::Verified {
            srv2: true, srvnet: false, lanman_server: true };
        assert_eq!(h.validate(), Err(BlockedReason::SmbServerUnverified));
    }
    #[test] fn hub_rejects_dup_bottle_unknown_export_cross_reads() {
        let mut h = SharedTruthHub::locked_current();
        h.bottles.push(h.bottles[0].clone());
        assert_eq!(h.validate(), Err(BlockedReason::HubInvalid));
        let mut h = SharedTruthHub::locked_current();
        h.bottles[0].uses_exports = vec!["nope".into()];
        assert_eq!(h.validate(), Err(BlockedReason::HubInvalid));
        let mut h = SharedTruthHub::locked_current();
        h.multiplexing.deny_cross_bottle_profile_reads = false;
        assert_eq!(h.validate(), Err(BlockedReason::HubInvalid));
        let mut h = SharedTruthHub::locked_current();
        h.multiplexing.concurrent_bottles_max = 0;
        assert_eq!(h.validate(), Err(BlockedReason::HubInvalid));
    }
    #[test] fn hub_rejects_second_authority_and_flattening() {
        let mut h = SharedTruthHub::locked_current();
        h.bottles[0].execution = AuthorityOwner::Guest;
        assert_eq!(h.validate(), Err(BlockedReason::SecondAuthoritySplit));
        let mut h = SharedTruthHub::locked_current();
        h.guest_truth.exports[0].sid_acl_parity = false;
        assert_eq!(h.validate(), Err(BlockedReason::SidAclParityMissing));
        let mut h = SharedTruthHub::locked_current();
        h.invariants.oracle_hot_path_off = false;
        assert_eq!(h.validate(), Err(BlockedReason::InvariantViolation));
    }
    #[test] fn conformance_locked_valid() {
        assert_eq!(DifferentialConformanceLoop::locked_current().validate(), Ok(()));
    }
    #[test] fn conformance_rejects_hot_path_wildcard_nonoracle() {
        let mut c = DifferentialConformanceLoop::locked_current();
        c.compare.runs_on_hot_path = true;
        assert_eq!(c.validate(), Err(BlockedReason::OracleHotPathIpc));
        let mut c = DifferentialConformanceLoop::locked_current();
        c.subjects[0].service = "*".into();
        assert_eq!(c.validate(), Err(BlockedReason::ConformanceInvalid));
        let mut c = DifferentialConformanceLoop::locked_current();
        c.subjects[0].cases[0].expectations_from_oracle = false;
        assert_eq!(c.validate(), Err(BlockedReason::ConformanceInvalid));
        let mut c = DifferentialConformanceLoop::locked_current();
        c.subjects[0].cases[0].input_digest = "zz".into();
        assert_eq!(c.validate(), Err(BlockedReason::ConformanceInvalid));
    }
    #[test] fn conformance_promotion_gate() {
        let mut c = DifferentialConformanceLoop::locked_current();
        c.promotion.require_cycles = 4;
        assert_eq!(c.validate(), Err(BlockedReason::PromoteProofInsufficient));
        let mut c = DifferentialConformanceLoop::locked_current();
        c.compare.max_divergences_allowed = 1;
        assert_eq!(c.validate(), Err(BlockedReason::ConformanceInvalid));
        let mut c = DifferentialConformanceLoop::locked_current();
        c.promotion.target_backend = TranslatorBackend::Generated {
            artifact_hash: "a".repeat(64), verified_epoch: 0 };
        assert_eq!(c.validate(), Err(BlockedReason::PromoteProofInsufficient));
    }
    #[test] fn immutable_base_rules() {
        assert_eq!(ImmutableGuestBase::locked_current().validate(), Ok(()));
        let mut b = ImmutableGuestBase::locked_current();
        b.base_read_only = false;
        assert_eq!(b.validate(), Err(BlockedReason::ForkBaseWritable));
        let mut b = ImmutableGuestBase::locked_current();
        b.persistent_exports_only = false;
        assert_eq!(b.validate(), Err(BlockedReason::MutableBasePersistentState));
        let mut b = ImmutableGuestBase::locked_current();
        b.overlay = BootOverlayPolicy::PerBootCowQcow2 { discard_on_exit: false };
        assert_eq!(b.validate(), Err(BlockedReason::ImmutableBaseInvalid));
        let mut b = ImmutableGuestBase::locked_current();
        b.overlay = BootOverlayPolicy::SnapshotPool {
            reusable_clean_snapshot: "clean-1".into() };
        assert_eq!(b.validate(), Ok(()));
    }
    #[test] fn sealed_lun_rules() {
        assert_eq!(SealedLun::locked_current().validate(), Ok(()));
        let mut s = SealedLun::locked_current();
        s.host_plaintext_access = true;
        assert_eq!(s.validate(), Err(BlockedReason::HostPlaintextAccessForbidden));
        let mut s = SealedLun::locked_current();
        s.key_custody = KeyCustody::HostKeyringUnlockAtBoot;
        assert_eq!(s.validate(), Err(BlockedReason::SealedLunInvalid));
        s.host_keyring_convenience_opt_in = true;
        assert_eq!(s.validate(), Ok(()));
        let mut s = SealedLun::locked_current();
        s.single_writer = AuthorityOwner::HostRuntime;
        assert_eq!(s.validate(), Err(BlockedReason::SingleWriterViolation));
    }
    #[test] fn credential_vault_ref_only() {
        assert_eq!(LauncherCredentialVault::locked_current().validate(), Ok(()));
        let mut v = LauncherCredentialVault::locked_current();
        v.credential_ref = "hunter2".into();
        assert_eq!(v.validate(), Err(BlockedReason::CredentialVaultInvalid));
        let mut v = LauncherCredentialVault::locked_current();
        v.stored_in_prefix = true;
        assert_eq!(v.validate(), Err(BlockedReason::CredentialVaultInvalid));
        let mut v = LauncherCredentialVault::locked_current();
        v.stored_in_repo = true;
        assert_eq!(v.validate(), Err(BlockedReason::CredentialVaultInvalid));
    }
    #[test] fn trace_rules() {
        assert_eq!(CrossBoundaryTrace::locked_current().validate(), Ok(()));
        let mut t = CrossBoundaryTrace::locked_current();
        t.spans.retain(|s| *s != TraceSpanKind::GuestNt);
        assert_eq!(t.validate(), Err(BlockedReason::TraceInvalid));
        let mut t = CrossBoundaryTrace::locked_current();
        t.contains_secrets = true;
        assert_eq!(t.validate(), Err(BlockedReason::TraceInvalid));
        let mut t = CrossBoundaryTrace::locked_current();
        t.trace_id = "XYZ".into();
        assert_eq!(t.validate(), Err(BlockedReason::TraceInvalid));
    }
    #[test] fn driver_loop_rules() {
        assert_eq!(LegacyDriverGenerationLoop::locked_current().validate(), Ok(()));
        let mut d = LegacyDriverGenerationLoop::locked_current();
        d.anti_cheat_target = true;
        assert_eq!(d.validate(), Err(BlockedReason::DriverLoopInvalid));
        let mut d = LegacyDriverGenerationLoop::locked_current();
        d.clean_room = false;
        assert_eq!(d.validate(), Err(BlockedReason::DriverLoopInvalid));
        let mut d = LegacyDriverGenerationLoop::locked_current();
        d.verification.guest_probe_cycles = 3;
        assert_eq!(d.validate(), Err(BlockedReason::PromoteProofInsufficient));
        let mut d = LegacyDriverGenerationLoop::locked_current();
        d.generated_module = PathBuf::from("drivers/legacy.c");
        assert_eq!(d.validate(), Err(BlockedReason::DriverLoopInvalid));
    }
    #[test] fn all_locked_current_validate() {
        assert!(SharedTruthHub::locked_current().validate().is_ok());
        assert!(DifferentialConformanceLoop::locked_current().validate().is_ok());
        assert!(ImmutableGuestBase::locked_current().validate().is_ok());
        assert!(SealedLun::locked_current().validate().is_ok());
        assert!(LauncherCredentialVault::locked_current().validate().is_ok());
        assert!(CrossBoundaryTrace::locked_current().validate().is_ok());
        assert!(LegacyDriverGenerationLoop::locked_current().validate().is_ok());
    }
    #[test] fn hub_concurrent_max_below_bottles_rejected() {
        let mut h = SharedTruthHub::locked_current();
        let mut b = h.bottles[0].clone(); b.bottle_id = "second".into();
        h.bottles.push(b);
        h.multiplexing.concurrent_bottles_max = 1;
        assert_eq!(h.validate(), Err(BlockedReason::HubInvalid));
        h.multiplexing.concurrent_bottles_max = 2;
        assert_eq!(h.validate(), Ok(()));
    }
}
