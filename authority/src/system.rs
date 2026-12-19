//! RustyTreeSystem: every piece composed into one validated contract.
//!
//! Bottle (split execution) + forked tenant + launcher jail + capability
//! profile + shadow translator + signed bundle (optional) + lockfile +
//! shared truth hub + conformance loop + immutable base + sealed LUN
//! (optional) + credential vault + trace + driver loop (optional) +
//! Creatures brain + guest agent. Cross-validated: ids, epochs, pins,
//! and authority boundaries must agree across pieces, not just inside
//! each one. Contract/validation only — boots nothing, proves nothing
//! live. No serde: staticlib stays lean.

use crate::bottle::{
    AntiCheatPolicy, AuthorityOwner, BlockedReason, DisplayMode, GuestSmbReadiness,
    GuestTruthState, GuestUnboundReason, NtSyncPolicy, SplitExecutionBottle,
};
use crate::bottle_ext::{
    BottleCapabilityProfile, BottleLockfile, ForkedTenant, LauncherJail, NetworkCapability,
    ShadowTranslator, SignedTruthBundle, TenantMemory, TranslatorBackend,
};
use crate::brain::CreaturesOracleBrain;
use crate::hub::{
    CrossBoundaryTrace, DifferentialConformanceLoop, ImmutableGuestBase,
    LauncherCredentialVault, LegacyDriverGenerationLoop, SealedLun, SharedTruthHub,
};
use std::path::PathBuf;

// ---------- GuestAgent ----------

/// Operator hand inside the headless tenant. Operates lifecycle, health,
/// exports, credential injection, probes, snapshot/discard over a scoped
/// RPC allowlist. Never NT authority, never allow/deny: guest kernel /
/// SAM / NTFS own truth, wineserver/translator own host decisions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestAgent {
    pub agent_id: String,
    pub tenant_id: String,
    pub jail_id: Option<String>,
    pub transport: GuestAgentTransport,
    pub commands: Vec<GuestAgentCommand>,
    pub authority: GuestAgentAuthority,
    /// Contract only until a live agent answers probes in the guest.
    pub live_verified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestAgentTransport {
    Vsock,
    Serial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestAgentCommand {
    LifecycleStart,
    LifecycleStop,
    HealthReport,
    ReadyMarker,
    ExportMount,
    ExportUnmount,
    CredentialInjectScoped,
    RunProbe,
    SnapshotTake,
    ForkDiscard,
    TraceEmit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestAgentAuthority {
    pub owner: AuthorityOwner, // Oracle-side operator, not Guest truth
    pub can_emit_allow_deny: bool, // must be false
    pub can_override_invariants: bool, // must be false
    pub scoped_commands_only: bool, // must be true
    pub hot_path: bool,        // must be false
}

impl GuestAgent {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        if self.agent_id.trim().is_empty() || self.tenant_id.trim().is_empty() {
            return Err(BlockedReason::GuestAgentInvalid);
        }
        if let Some(j) = &self.jail_id {
            if j.trim().is_empty() {
                return Err(BlockedReason::GuestAgentInvalid);
            }
        }
        let a = &self.authority;
        if a.owner == AuthorityOwner::Guest
            || a.owner == AuthorityOwner::Wineserver
            || a.can_emit_allow_deny
            || a.can_override_invariants
            || !a.scoped_commands_only
            || a.hot_path
        {
            return Err(BlockedReason::GuestAgentInvalid);
        }
        // Allowlist must cover the operator surface, no duplicates.
        const REQUIRED: [GuestAgentCommand; 6] = [
            GuestAgentCommand::LifecycleStart,
            GuestAgentCommand::HealthReport,
            GuestAgentCommand::ReadyMarker,
            GuestAgentCommand::CredentialInjectScoped,
            GuestAgentCommand::RunProbe,
            GuestAgentCommand::SnapshotTake,
        ];
        if REQUIRED.iter().any(|r| !self.commands.contains(r)) {
            return Err(BlockedReason::GuestAgentInvalid);
        }
        let mut seen = Vec::new();
        for c in &self.commands {
            if seen.contains(c) {
                return Err(BlockedReason::GuestAgentInvalid);
            }
            seen.push(*c);
        }
        Ok(())
    }

    pub fn locked_current() -> Self {
        Self {
            agent_id: "guest-agent".into(),
            tenant_id: "locked-current".into(),
            jail_id: None,
            transport: GuestAgentTransport::Vsock,
            commands: vec![
                GuestAgentCommand::LifecycleStart,
                GuestAgentCommand::LifecycleStop,
                GuestAgentCommand::HealthReport,
                GuestAgentCommand::ReadyMarker,
                GuestAgentCommand::ExportMount,
                GuestAgentCommand::ExportUnmount,
                GuestAgentCommand::CredentialInjectScoped,
                GuestAgentCommand::RunProbe,
                GuestAgentCommand::SnapshotTake,
                GuestAgentCommand::ForkDiscard,
                GuestAgentCommand::TraceEmit,
            ],
            authority: GuestAgentAuthority {
                owner: AuthorityOwner::Oracle,
                can_emit_allow_deny: false,
                can_override_invariants: false,
                scoped_commands_only: true,
                hot_path: false,
            },
            live_verified: false,
        }
    }
}

// ---------- System blockers ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemBlocker {
    GuestNicMissing,
    SmbServerUnverified,
    GuestTruthUnbound,
    NtSyncSelectionUnproven,
    ForkColdBootOnly,
    GuestAgentContractOnly,
    SignedBundleAbsent,
    SealedLunAbsent,
}

// ---------- RustyTreeSystem ----------

#[derive(Debug, Clone, PartialEq)]
pub struct RustyTreeSystem {
    pub bottle: SplitExecutionBottle,
    pub fork: ForkedTenant,
    pub launcher_jail: LauncherJail,
    pub capability: BottleCapabilityProfile,
    pub shadow: ShadowTranslator,
    pub bundle: Option<SignedTruthBundle>,
    pub lockfile: BottleLockfile,
    pub hub: SharedTruthHub,
    pub conformance: DifferentialConformanceLoop,
    pub immutable_base: ImmutableGuestBase,
    pub sealed_lun: Option<SealedLun>,
    pub credential_vault: LauncherCredentialVault,
    pub trace: CrossBoundaryTrace,
    pub driver_loop: Option<LegacyDriverGenerationLoop>,
    pub brain: CreaturesOracleBrain,
    pub guest_agent: GuestAgent,
    /// noVNC is optional thin look-in only, never required, never the
    /// game display path. Must be true.
    pub lookin_optional: bool,
    /// user.reg is a local prefix artifact, never truth. Must be false.
    pub user_reg_is_truth: bool,
}

impl RustyTreeSystem {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        // Each piece valid on its own first.
        self.bottle.validate()?;
        self.fork.validate()?;
        self.launcher_jail.validate()?;
        self.capability.validate()?;
        self.shadow.validate()?;
        if let Some(b) = &self.bundle {
            b.validate()?;
        }
        self.lockfile.validate()?;
        self.hub.validate()?;
        self.conformance.validate()?;
        self.immutable_base.validate()?;
        if let Some(s) = &self.sealed_lun {
            s.validate()?;
        }
        self.credential_vault.validate()?;
        self.trace.validate()?;
        if let Some(d) = &self.driver_loop {
            d.validate()?;
        }
        self.brain
            .validate()
            .map_err(|_| BlockedReason::InvariantViolation)?;
        self.guest_agent.validate()?;

        // System invariants.
        if !self.lookin_optional || self.user_reg_is_truth {
            return Err(BlockedReason::SystemInvalid);
        }
        if self.bottle.config.anti_cheat_policy != AntiCheatPolicy::BlockedBareMetalOnly
            || !self.bottle.invariants.no_anticheat_bypass
            || !self.bottle.invariants.no_user_reg_as_truth
        {
            return Err(BlockedReason::InvariantViolation);
        }
        // Game display is host native windows; look-in is not the path.
        if self.bottle.config.display_mode != DisplayMode::NativeHostWindows
            || self.bottle.config.game_display_owner != AuthorityOwner::HostRuntime
            || self.bottle.lookin.game_display_path
            || self.bottle.lookin.rail_or_desktop_projection
            || self.bottle.lookin.persistent_daemon
        {
            return Err(BlockedReason::SystemInvalid);
        }
        // Brain: cold-path advisory only, never authority.
        let ba = &self.brain.authority;
        if ba.owner != AuthorityOwner::Oracle
            || !ba.cold_path_only
            || ba.can_emit_allow_deny
            || ba.can_override_invariants
            || !ba.advisory_only
        {
            return Err(BlockedReason::InvariantViolation);
        }

        // Hub contains this bottle, with this capability profile.
        let hub_bottle = self
            .hub
            .bottles
            .iter()
            .find(|b| b.bottle_id == self.bottle.id)
            .ok_or(BlockedReason::SystemInvalid)?;
        if hub_bottle.capability_profile_id != self.capability.profile_id
            || hub_bottle.execution != AuthorityOwner::HostRuntime
        {
            return Err(BlockedReason::SystemInvalid);
        }
        // Lockfile and jail name the same bottle.
        if self.lockfile.bottle_id != self.bottle.id
            || self.launcher_jail.game_host_bottle != self.bottle.id
        {
            return Err(BlockedReason::SystemInvalid);
        }
        // Jail tenant is this fork; fork session names this jail.
        if self.launcher_jail.launcher_tenant.tenant_id != self.fork.tenant_id
            || self.fork.session.launcher_jail.as_deref()
                != Some(self.launcher_jail.jail_id.as_str())
        {
            return Err(BlockedReason::SystemInvalid);
        }
        // Guest agent operates this fork/jail, nothing else.
        if self.guest_agent.tenant_id != self.fork.tenant_id
            || self.guest_agent.jail_id.as_deref() != Some(self.launcher_jail.jail_id.as_str())
        {
            return Err(BlockedReason::GuestAgentInvalid);
        }
        // Credential vault serves this launcher jail.
        if self.credential_vault.launcher_id != self.launcher_jail.jail_id {
            return Err(BlockedReason::SystemInvalid);
        }

        // Epoch agreement when guest truth is bound.
        match self.bottle.guest_truth_leg.truth_state {
            GuestTruthState::Bound { epoch } => {
                if epoch == 0
                    || self.fork.base_truth_epoch != epoch
                    || self.conformance.artifacts.signed_epoch != epoch
                {
                    return Err(BlockedReason::SystemInvalid);
                }
                if let Some(b) = &self.bundle {
                    if b.guest_truth_epoch != epoch {
                        return Err(BlockedReason::SystemInvalid);
                    }
                }
                // Bound truth requires verified SMB on both bottle and hub.
                if !matches!(
                    self.bottle.guest_truth_leg.smb_readiness,
                    GuestSmbReadiness::Verified { srv2: true, srvnet: true, lanman_server: true }
                ) || !matches!(
                    self.hub.guest_truth.readiness,
                    GuestSmbReadiness::Verified { srv2: true, srvnet: true, lanman_server: true }
                ) {
                    return Err(BlockedReason::SmbServerUnverified);
                }
            }
            GuestTruthState::Unbound { .. } => {
                // No signed bundle may claim truth that is not bound.
                if self.bundle.is_some() {
                    return Err(BlockedReason::SystemInvalid);
                }
            }
        }

        // Shadow services are a subset of conformance subjects.
        for svc in &self.shadow.compare.services {
            if !self.conformance.subjects.iter().any(|s| &s.service == svc) {
                return Err(BlockedReason::SystemInvalid);
            }
        }
        // Lockfile NK pin matches the shadow NkRust vendor commit.
        let nk_vendor = [&self.shadow.primary, &self.shadow.shadow]
            .iter()
            .find_map(|b| match b {
                TranslatorBackend::NkRust { vendor_commit } => Some(vendor_commit.as_str()),
                _ => None,
            })
            .ok_or(BlockedReason::SystemInvalid)?;
        if self.lockfile.nk_vendor.tag_or_commit != nk_vendor {
            return Err(BlockedReason::SystemInvalid);
        }
        // Conformance promotion target agrees with shadow primary vendor.
        if let TranslatorBackend::NkRust { vendor_commit } =
            &self.conformance.promotion.target_backend
        {
            if vendor_commit != nk_vendor {
                return Err(BlockedReason::SystemInvalid);
            }
        }
        Ok(())
    }

    pub fn share_access_ready(&self) -> bool {
        self.validate().is_ok() && self.bottle.share_access_ready() && self.hub.share_access_ready()
    }

    /// Honest blocker list for the truth leg. Empty only when guest
    /// truth is bound, SMB verified, NTsync proven, fork is a snapshot
    /// fork, and the guest agent is live-verified.
    pub fn blockers(&self) -> Vec<SystemBlocker> {
        let mut out = Vec::new();
        match self.bottle.guest_truth_leg.truth_state {
            GuestTruthState::Unbound { reason } => {
                out.push(SystemBlocker::GuestTruthUnbound);
                if reason == GuestUnboundReason::GuestNicMissing {
                    out.push(SystemBlocker::GuestNicMissing);
                }
            }
            GuestTruthState::Bound { .. } => {}
        }
        if !matches!(
            self.bottle.guest_truth_leg.smb_readiness,
            GuestSmbReadiness::Verified { srv2: true, srvnet: true, lanman_server: true }
        ) || !matches!(
            self.hub.guest_truth.readiness,
            GuestSmbReadiness::Verified { srv2: true, srvnet: true, lanman_server: true }
        ) {
            out.push(SystemBlocker::SmbServerUnverified);
        }
        if self.bottle.host_game_leg.ntsync != NtSyncPolicy::Required {
            out.push(SystemBlocker::NtSyncSelectionUnproven);
        }
        if matches!(self.fork.memory, TenantMemory::ColdBoot) {
            out.push(SystemBlocker::ForkColdBootOnly);
        }
        if !self.guest_agent.live_verified {
            out.push(SystemBlocker::GuestAgentContractOnly);
        }
        if self.bundle.is_none() {
            out.push(SystemBlocker::SignedBundleAbsent);
        }
        if self.sealed_lun.is_none() {
            out.push(SystemBlocker::SealedLunAbsent);
        }
        out
    }

    pub fn system_ready_for_truth_leg(&self) -> bool {
        self.share_access_ready() && self.blockers().is_empty()
    }

    /// Current reality, unified: guest Unbound (NIC missing, SMB
    /// unverified), NTsync selection unproven, fork ColdBoot, brain
    /// advisory, guest agent contract only. Validates as a contract;
    /// share access and truth leg are not ready.
    pub fn locked_current() -> Self {
        let bottle = SplitExecutionBottle::locked_current();
        let capability = BottleCapabilityProfile::locked_current();
        let mut fork = ForkedTenant::locked_current();
        fork.session.launcher_jail = Some("launcher-jail".into());
        let launcher_jail = LauncherJail {
            jail_id: "launcher-jail".into(),
            launcher_tenant: fork.clone(),
            game_host_bottle: bottle.id.clone(),
            exported_paths: vec![crate::bottle_ext::JailExport {
                guest_path: r"C:\Users\Administrator\AppData\Local\Launcher".into(),
                host_mount_path: PathBuf::from("mounts/launcher"),
                protocol: crate::bottle::SmbDialect::Smb3_0,
                sid_acl_parity: true,
                authoritative_deny_owner: AuthorityOwner::Guest,
            }],
            network_identity: NetworkCapability::LoopbackOnly,
            network_allow_all_opt_in: false,
            game_executes_in_guest: false,
        };
        let mut lockfile = BottleLockfile::locked_current();
        lockfile.bottle_id = bottle.id.clone();
        let mut hub = SharedTruthHub::locked_current();
        hub.bottles[0].bottle_id = bottle.id.clone();
        hub.bottles[0].capability_profile_id = capability.profile_id.clone();
        let mut credential_vault = LauncherCredentialVault::locked_current();
        credential_vault.launcher_id = launcher_jail.jail_id.clone();
        let mut guest_agent = GuestAgent::locked_current();
        guest_agent.tenant_id = fork.tenant_id.clone();
        guest_agent.jail_id = Some(launcher_jail.jail_id.clone());
        Self {
            bottle,
            fork,
            launcher_jail,
            capability,
            shadow: ShadowTranslator::locked_current(),
            bundle: None,
            lockfile,
            hub,
            conformance: DifferentialConformanceLoop::locked_current(),
            immutable_base: ImmutableGuestBase::locked_current(),
            sealed_lun: None,
            credential_vault,
            trace: CrossBoundaryTrace::locked_current(),
            driver_loop: None,
            brain: CreaturesOracleBrain::locked_current(),
            guest_agent,
            lookin_optional: true,
            user_reg_is_truth: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked() -> RustyTreeSystem {
        RustyTreeSystem::locked_current()
    }

    #[test]
    fn locked_current_valid_but_not_ready() {
        let s = locked();
        assert_eq!(s.validate(), Ok(()));
        assert!(!s.share_access_ready());
        assert!(!s.system_ready_for_truth_leg());
        let b = s.blockers();
        assert!(b.contains(&SystemBlocker::GuestNicMissing));
        assert!(b.contains(&SystemBlocker::SmbServerUnverified));
        assert!(b.contains(&SystemBlocker::NtSyncSelectionUnproven));
        assert!(b.contains(&SystemBlocker::ForkColdBootOnly));
        assert!(b.contains(&SystemBlocker::GuestAgentContractOnly));
    }

    #[test]
    fn hub_must_contain_bottle() {
        let mut s = locked();
        s.hub.bottles[0].bottle_id = "other".into();
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn capability_id_must_match_hub() {
        let mut s = locked();
        s.capability.profile_id = "other".into();
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn jail_tenant_must_match_fork() {
        let mut s = locked();
        s.launcher_jail.launcher_tenant.tenant_id = "other".into();
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn fork_session_must_name_jail() {
        let mut s = locked();
        s.fork.session.launcher_jail = None;
        // Jail tenant copy still names the jail; fork itself must too.
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn shadow_service_must_be_conformance_subject() {
        let mut s = locked();
        s.shadow.compare.services = vec!["NtCreateFile".into()];
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn lockfile_nk_pin_must_match_shadow() {
        let mut s = locked();
        s.lockfile.nk_vendor.tag_or_commit = "e".repeat(40);
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn lockfile_bottle_must_match() {
        let mut s = locked();
        s.lockfile.bottle_id = "other".into();
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn brain_authority_creep_rejected() {
        let mut s = locked();
        s.brain.authority.can_emit_allow_deny = true;
        assert!(s.validate().is_err());
        let mut s = locked();
        s.brain.authority.cold_path_only = false;
        assert!(s.validate().is_err());
    }

    #[test]
    fn guest_agent_authority_creep_rejected() {
        let mut s = locked();
        s.guest_agent.authority.can_emit_allow_deny = true;
        assert_eq!(s.validate(), Err(BlockedReason::GuestAgentInvalid));
        let mut s = locked();
        s.guest_agent.authority.hot_path = true;
        assert_eq!(s.validate(), Err(BlockedReason::GuestAgentInvalid));
        let mut s = locked();
        s.guest_agent.tenant_id = "other".into();
        assert_eq!(s.validate(), Err(BlockedReason::GuestAgentInvalid));
    }

    #[test]
    fn guest_agent_missing_command_rejected() {
        let mut s = locked();
        s.guest_agent
            .commands
            .retain(|c| *c != GuestAgentCommand::RunProbe);
        assert_eq!(s.validate(), Err(BlockedReason::GuestAgentInvalid));
    }

    #[test]
    fn lookin_required_or_user_reg_truth_rejected() {
        let mut s = locked();
        s.lookin_optional = false;
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
        let mut s = locked();
        s.user_reg_is_truth = true;
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn bundle_while_unbound_rejected() {
        let mut s = locked();
        s.bundle = Some(SignedTruthBundle::fixture_valid_shaped());
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn bound_epoch_mismatch_rejected() {
        let mut s = locked();
        let verified = GuestSmbReadiness::Verified {
            srv2: true,
            srvnet: true,
            lanman_server: true,
        };
        s.bottle.guest_truth_leg.truth_state = GuestTruthState::Bound { epoch: 7 };
        s.bottle.guest_truth_leg.smb_readiness = verified;
        s.hub.guest_truth.readiness = verified;
        // Fork epoch 1, conformance signed_epoch 1, bound epoch 7.
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }

    #[test]
    fn bound_aligned_epochs_validate_and_share_ready() {
        let mut s = locked();
        let verified = GuestSmbReadiness::Verified {
            srv2: true,
            srvnet: true,
            lanman_server: true,
        };
        s.bottle.guest_truth_leg.truth_state = GuestTruthState::Bound { epoch: 1 };
        s.bottle.guest_truth_leg.smb_readiness = verified;
        s.hub.guest_truth.readiness = verified;
        assert_eq!(s.validate(), Ok(()));
        assert!(s.share_access_ready());
        // Still not truth-leg ready: NTsync/fork/agent blockers remain.
        assert!(!s.system_ready_for_truth_leg());
    }

    #[test]
    fn vault_must_serve_jail() {
        let mut s = locked();
        s.credential_vault.launcher_id = "other".into();
        assert_eq!(s.validate(), Err(BlockedReason::SystemInvalid));
    }
}
