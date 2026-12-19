//! Linux-boss NK-userspace contract.
//!
//! The realization, stated plainly: Linux is the boss of the machine —
//! CPU scheduling, memory/paging, interrupts/timers, devices. NK runs
//! as userspace modules owning NT semantics only (token, session,
//! registry, object, access). Wine/wineserver run host execution and
//! final deny. Ring0 foreign routines run in Unicorn slices only.
//! Guest truth is an optional cold seed, never hot path.
//!
//! No panic silencing: a fault surfaces fail-closed, it is never
//! swallowed to make Windows code "just boot". No kernel module on
//! the host. No second authority. Contract/validation only — boots
//! nothing, proves nothing live. No serde: staticlib stays lean.

use crate::bottle::{BlockedReason, NtSyncPolicy};
use crate::system::SystemBlocker;

/// Who owns a responsibility. Exactly one owner per responsibility;
/// a second owner for the same job is a second authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BossOwner {
    /// Host Linux kernel: scheduling, MM/paging, IRQ/timers, devices.
    LinuxKernel,
    /// NK modules in userspace: NT semantics tables/policy.
    NkUserspaceModules,
    /// Rust translator: typed NT semantics at the Wine boundary.
    RustTranslator,
    /// Wineserver: handles, lifetime, final deny.
    Wineserver,
    /// Wine host runtime: native execution, DXVK, native windows.
    WineHostRuntime,
    /// Guest truth (SAM/LSA/hives/NTFS): cold seed only.
    GuestTruthColdSeed,
    /// Unicorn slice: isolated foreign ring0 routine, no ownership.
    UnicornSlice,
}

/// NT semantic domains the userspace side must own, all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NtSemanticDomain {
    Token,
    Session,
    Registry,
    Object,
    Access,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtSemanticOwnership {
    pub domain: NtSemanticDomain,
    pub owner: BossOwner,
}

/// What happens when NK/userspace code faults. Silencing is named
/// here only so validation can refuse it by type-checked value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicPolicy {
    /// Fault surfaces, bottle fails closed, state is not faked.
    FailClosedSurfaceFault,
    /// Forbidden: swallow the fault and keep going.
    Silenced,
}

/// How foreign ring0 code may execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring0Execution {
    /// Isolated Unicorn slice, fault = no write-back.
    UnicornSliceOnly,
    /// No ring0 execution at all.
    None,
    /// Forbidden: native ring0 on the host.
    NativeRing0,
}

/// Role of the headless guest in this shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestTruthRole {
    /// Optional cold seed of identity/hive truth at session boundary.
    ColdSeedOptional,
    /// No guest at all; translator stands alone.
    Absent,
    /// Forbidden: guest consulted on the hot path.
    RequiredHotPath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxBossSystem {
    // Linux is boss of the machine.
    pub cpu_scheduling: BossOwner,
    pub memory_paging: BossOwner,
    pub interrupts_timers: BossOwner,
    pub devices: BossOwner,
    // NK userspace modules + Rust translator own NT semantics.
    pub nt_semantics: Vec<NtSemanticOwnership>,
    // Wine executes on host; wineserver keeps final deny.
    pub host_execution: BossOwner,
    pub final_deny: BossOwner,
    pub panic_policy: PanicPolicy,
    pub kernel_module_on_host: bool,
    pub second_authority: bool,
    pub hot_path_calls_oracle: bool,
    pub ring0_execution: Ring0Execution,
    pub guest_truth: GuestTruthRole,
    pub ntsync_policy: NtSyncPolicy,
    /// Live-proven only when Wine is seen holding /dev/ntsync.
    pub ntsync_selection_proven: bool,
    /// Live-proven only when guest NIC starts and SMB answers.
    pub guest_nic_smb_verified: bool,
}

impl LinuxBossSystem {
    pub fn validate(&self) -> Result<(), BlockedReason> {
        // Scheduling/MM/IRQ/devices: Linux, nobody else.
        for owner in [
            self.cpu_scheduling,
            self.memory_paging,
            self.interrupts_timers,
            self.devices,
        ] {
            if owner != BossOwner::LinuxKernel {
                return Err(BlockedReason::LinuxBossInvalid);
            }
        }
        // Every NT semantic domain present exactly once, owned by
        // NK userspace modules or the Rust translator — never Linux,
        // never guest hot path, never wineserver semantics.
        for domain in [
            NtSemanticDomain::Token,
            NtSemanticDomain::Session,
            NtSemanticDomain::Registry,
            NtSemanticDomain::Object,
            NtSemanticDomain::Access,
        ] {
            let owners: Vec<BossOwner> = self
                .nt_semantics
                .iter()
                .filter(|o| o.domain == domain)
                .map(|o| o.owner)
                .collect();
            if owners.len() != 1
                || !matches!(
                    owners[0],
                    BossOwner::NkUserspaceModules | BossOwner::RustTranslator
                )
            {
                return Err(BlockedReason::LinuxBossInvalid);
            }
        }
        if self.nt_semantics.len() != 5 {
            return Err(BlockedReason::LinuxBossInvalid);
        }
        if self.host_execution != BossOwner::WineHostRuntime {
            return Err(BlockedReason::LinuxBossInvalid);
        }
        if self.final_deny != BossOwner::Wineserver {
            return Err(BlockedReason::LinuxBossInvalid);
        }
        // Panics surface fail-closed. Silencing is forbidden, full stop.
        if self.panic_policy != PanicPolicy::FailClosedSurfaceFault {
            return Err(BlockedReason::LinuxBossInvalid);
        }
        if self.kernel_module_on_host {
            return Err(BlockedReason::LinuxBossInvalid);
        }
        if self.second_authority {
            return Err(BlockedReason::SecondAuthoritySplit);
        }
        if self.hot_path_calls_oracle {
            return Err(BlockedReason::OracleHotPathIpc);
        }
        if self.ring0_execution == Ring0Execution::NativeRing0 {
            return Err(BlockedReason::LinuxBossInvalid);
        }
        if self.guest_truth == GuestTruthRole::RequiredHotPath {
            return Err(BlockedReason::OracleHotPathIpc);
        }
        Ok(())
    }

    /// Honest current blockers. A valid contract with blockers is
    /// still not truth-leg ready.
    pub fn blockers(&self) -> Vec<SystemBlocker> {
        let mut out = Vec::new();
        if !self.guest_nic_smb_verified {
            out.push(SystemBlocker::GuestNicMissing);
            out.push(SystemBlocker::SmbServerUnverified);
            out.push(SystemBlocker::GuestTruthUnbound);
        }
        if !self.ntsync_selection_proven {
            out.push(SystemBlocker::NtSyncSelectionUnproven);
        }
        out
    }

    pub fn truth_leg_ready(&self) -> bool {
        self.validate().is_ok() && self.blockers().is_empty()
    }

    /// Current reality: ownership split as designed, guest NIC/SMB
    /// unverified (e1000e driver image stripped, problem 39),
    /// NTsync selection unproven. Valid contract, not ready.
    pub fn locked_current() -> Self {
        Self {
            cpu_scheduling: BossOwner::LinuxKernel,
            memory_paging: BossOwner::LinuxKernel,
            interrupts_timers: BossOwner::LinuxKernel,
            devices: BossOwner::LinuxKernel,
            nt_semantics: [
                NtSemanticDomain::Token,
                NtSemanticDomain::Session,
                NtSemanticDomain::Registry,
                NtSemanticDomain::Object,
                NtSemanticDomain::Access,
            ]
            .into_iter()
            .map(|domain| NtSemanticOwnership {
                domain,
                owner: BossOwner::RustTranslator,
            })
            .collect(),
            host_execution: BossOwner::WineHostRuntime,
            final_deny: BossOwner::Wineserver,
            panic_policy: PanicPolicy::FailClosedSurfaceFault,
            kernel_module_on_host: false,
            second_authority: false,
            hot_path_calls_oracle: false,
            ring0_execution: Ring0Execution::UnicornSliceOnly,
            guest_truth: GuestTruthRole::ColdSeedOptional,
            ntsync_policy: NtSyncPolicy::PreferWithFallbackLog,
            ntsync_selection_proven: false,
            guest_nic_smb_verified: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_current_valid_but_not_ready() {
        let s = LinuxBossSystem::locked_current();
        assert_eq!(s.validate(), Ok(()));
        assert!(!s.truth_leg_ready());
        let b = s.blockers();
        assert!(b.contains(&SystemBlocker::GuestNicMissing));
        assert!(b.contains(&SystemBlocker::SmbServerUnverified));
        assert!(b.contains(&SystemBlocker::NtSyncSelectionUnproven));
    }

    #[test]
    fn linux_must_own_scheduling_and_mm() {
        let mut s = LinuxBossSystem::locked_current();
        s.cpu_scheduling = BossOwner::NkUserspaceModules;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        let mut s = LinuxBossSystem::locked_current();
        s.memory_paging = BossOwner::GuestTruthColdSeed;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        let mut s = LinuxBossSystem::locked_current();
        s.interrupts_timers = BossOwner::WineHostRuntime;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        let mut s = LinuxBossSystem::locked_current();
        s.devices = BossOwner::UnicornSlice;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
    }

    #[test]
    fn nt_semantics_userspace_owned_all_domains() {
        // NK modules owning some domains is equally valid.
        let mut s = LinuxBossSystem::locked_current();
        s.nt_semantics[0].owner = BossOwner::NkUserspaceModules;
        s.nt_semantics[3].owner = BossOwner::NkUserspaceModules;
        assert_eq!(s.validate(), Ok(()));
        // Linux owning token semantics is the wrong split.
        s.nt_semantics[0].owner = BossOwner::LinuxKernel;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        // Missing a domain fails.
        let mut s = LinuxBossSystem::locked_current();
        s.nt_semantics.retain(|o| o.domain != NtSemanticDomain::Access);
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        // Duplicate domain = second authority over that domain.
        let mut s = LinuxBossSystem::locked_current();
        s.nt_semantics.push(NtSemanticOwnership {
            domain: NtSemanticDomain::Token,
            owner: BossOwner::NkUserspaceModules,
        });
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
    }

    #[test]
    fn panic_silencing_forbidden() {
        let mut s = LinuxBossSystem::locked_current();
        s.panic_policy = PanicPolicy::Silenced;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
    }

    #[test]
    fn no_kernel_module_no_native_ring0() {
        let mut s = LinuxBossSystem::locked_current();
        s.kernel_module_on_host = true;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        let mut s = LinuxBossSystem::locked_current();
        s.ring0_execution = Ring0Execution::NativeRing0;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        let mut s = LinuxBossSystem::locked_current();
        s.ring0_execution = Ring0Execution::None;
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn no_second_authority_no_hot_oracle() {
        let mut s = LinuxBossSystem::locked_current();
        s.second_authority = true;
        assert_eq!(s.validate(), Err(BlockedReason::SecondAuthoritySplit));
        let mut s = LinuxBossSystem::locked_current();
        s.hot_path_calls_oracle = true;
        assert_eq!(s.validate(), Err(BlockedReason::OracleHotPathIpc));
        let mut s = LinuxBossSystem::locked_current();
        s.guest_truth = GuestTruthRole::RequiredHotPath;
        assert_eq!(s.validate(), Err(BlockedReason::OracleHotPathIpc));
        let mut s = LinuxBossSystem::locked_current();
        s.guest_truth = GuestTruthRole::Absent;
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn wineserver_final_deny_wine_executes() {
        let mut s = LinuxBossSystem::locked_current();
        s.final_deny = BossOwner::RustTranslator;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
        let mut s = LinuxBossSystem::locked_current();
        s.host_execution = BossOwner::GuestTruthColdSeed;
        assert_eq!(s.validate(), Err(BlockedReason::LinuxBossInvalid));
    }

    #[test]
    fn ready_only_when_blockers_clear() {
        let mut s = LinuxBossSystem::locked_current();
        s.guest_nic_smb_verified = true;
        assert!(!s.truth_leg_ready(), "NTsync still unproven");
        s.ntsync_selection_proven = true;
        assert!(s.blockers().is_empty());
        assert!(s.truth_leg_ready());
    }
}
