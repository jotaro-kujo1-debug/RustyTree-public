//! Ivy Bridge host capability policy (original, std-only).
//!
//! Scope: decide, from observed host capabilities and a guest request,
//! whether a small headless guest may run beside host-side rendering on
//! an Ivy Bridge class machine, and which TLB / control-flow assumptions
//! the rest of the runtime is allowed to make.
//!
//! Facts this policy encodes for the class (e.g. i7-3770K, 4C/8T):
//! * VT-x, EPT and unrestricted guest are present and are required.
//! * VT-d is absent on the K SKU / consumer boards. Absence is normal
//!   and is NOT a refusal of the host; it only refuses device
//!   passthrough (VFIO / hostdev / IOMMU-backed assignment).
//! * The integrated HD 4000 has no Vulkan, so rendering that needs
//!   Vulkan (DXVK-class work) requires a discrete Vulkan GPU. An
//!   integrated-only or discrete-without-Vulkan host is refused.
//! * PCID is present, INVPCID is not. PCID tagging is fine to use;
//!   selective invalidation is not available, so flushes fall back to
//!   a CR3 reload (or per-page INVLPG by the caller). Neither PCID nor
//!   INVPCID absence refuses the host.
//! * CET (IBT / shadow stack) does not exist on Ivy Bridge. This
//!   policy never assumes it: it never requires CET, never asks for
//!   `endbr64` landing pads, and never plans shadow-stack state, even
//!   if a future host reports CET bits. A request that *requires* CET
//!   is refused rather than silently assumed satisfiable.
//! * SMAP and AVX2 are also absent on Ivy Bridge; neither is required.
//!   AVX and SMEP are present and AVX is required as the host baseline.
//!
//! The evaluator is pure: same caps + same request, same verdict,
//! every time. It keeps no state and touches no hardware.

use std::fmt;

/// Guest vCPU bounds on this host class. Below 2 the guest starves;
/// above 4 it crowds out the host renderer / Wine side on 4C/8T.
pub const GUEST_VCPUS_MIN: u32 = 2;
pub const GUEST_VCPUS_MAX: u32 = 4;

/// Guest RAM bounds in MiB. 4 GiB floor for a usable guest, 6 GiB
/// ceiling so the host keeps the majority of a 16 GiB machine.
pub const GUEST_RAM_MIB_MIN: u64 = 4096;
pub const GUEST_RAM_MIB_MAX: u64 = 6144;

/// Minimum host RAM for guest + host rendering to coexist.
pub const HOST_RAM_MIB_MIN: u64 = 16384;

/// RAM that must remain for the host after the guest allocation.
pub const HOST_RAM_RESERVE_MIB_MIN: u64 = 8192;

/// Minimum host hardware threads (4C/8T class; 4 is the hard floor).
pub const HOST_THREADS_MIN: u32 = 4;

/// What graphics the host actually offers the Vulkan path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuKind {
    /// Integrated graphics only (HD 4000 class): no Vulkan.
    IntegratedOnly,
    /// A discrete card is present but exposes no Vulkan device.
    DiscreteNoVulkan,
    /// A discrete card with a working Vulkan device.
    DiscreteVulkan,
}

/// Observed host capabilities. Booleans are observations, not wishes:
/// callers fill these from CPUID / platform probing, never from the
/// plan they hope to get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostCaps {
    pub vmx: bool,
    pub ept: bool,
    pub unrestricted_guest: bool,
    /// VT-d / IOMMU. Expected `false` on Ivy Bridge K parts.
    pub vt_d: bool,
    /// PCID tagging. Present on Ivy Bridge.
    pub pcid: bool,
    /// INVPCID instruction. Absent on Ivy Bridge (Haswell-era add).
    pub invpcid: bool,
    /// CET indirect branch tracking. Absent on Ivy Bridge; recorded
    /// only so the policy can prove it does not depend on it.
    pub cet_ibt: bool,
    /// CET shadow stack. Absent on Ivy Bridge; same note as above.
    pub cet_shadow_stack: bool,
    pub smep: bool,
    /// Absent on Ivy Bridge; not required.
    pub smap: bool,
    pub avx: bool,
    /// Absent on Ivy Bridge; not required.
    pub avx2: bool,
    pub host_threads: u32,
    pub host_ram_mib: u64,
    pub gpu: GpuKind,
}

/// What the caller wants to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestRequest {
    pub vcpus: u32,
    pub ram_mib: u64,
    /// VFIO / hostdev / any IOMMU-backed device assignment.
    pub wants_passthrough: bool,
    /// Caller insists on CET enforcement (IBT and/or shadow stack).
    pub requires_cet: bool,
}

impl GuestRequest {
    /// The ordinary shape: small headless guest, no passthrough,
    /// no CET demand.
    pub fn plain(vcpus: u32, ram_mib: u64) -> Self {
        Self {
            vcpus,
            ram_mib,
            wants_passthrough: false,
            requires_cet: false,
        }
    }
}

/// How TLB invalidation may be done on this host. Derived from the
/// PCID / INVPCID pair; every combination is workable, none refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlbStrategy {
    /// PCID + INVPCID: tagged entries, selective invalidation.
    PcidWithInvpcid,
    /// PCID without INVPCID (the Ivy Bridge case): tagging is usable,
    /// but a flush is a CR3 reload; there is no selective INVPCID.
    /// Callers must not emit INVPCID on this path.
    PcidCr3Reload,
    /// INVPCID without PCID tagging: instruction usable for flushes,
    /// entries are untagged.
    InvpcidNoPcid,
    /// Neither: plain CR3-reload full flush.
    FullCr3Flush,
}

impl TlbStrategy {
    pub fn from_caps(caps: &HostCaps) -> Self {
        match (caps.pcid, caps.invpcid) {
            (true, true) => TlbStrategy::PcidWithInvpcid,
            (true, false) => TlbStrategy::PcidCr3Reload,
            (false, true) => TlbStrategy::InvpcidNoPcid,
            (false, false) => TlbStrategy::FullCr3Flush,
        }
    }

    /// Whether PCID tags may be written into CR3.
    pub fn pcid_tagging(self) -> bool {
        matches!(
            self,
            TlbStrategy::PcidWithInvpcid | TlbStrategy::PcidCr3Reload
        )
    }

    /// Whether the INVPCID instruction may be emitted at all.
    pub fn may_emit_invpcid(self) -> bool {
        matches!(
            self,
            TlbStrategy::PcidWithInvpcid | TlbStrategy::InvpcidNoPcid
        )
    }
}

/// Control-flow integrity stance. On Ivy Bridge there is no CET, and
/// this policy does not pretend otherwise on any host: every field is
/// `false`, always, by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CetPolicy {
    pub cet_required: bool,
    pub cet_enable: bool,
    pub endbr_required: bool,
    pub shadow_stack_required: bool,
}

impl CetPolicy {
    /// The only stance this policy ever takes: assume no CET.
    pub fn assume_none() -> Self {
        Self {
            cet_required: false,
            cet_enable: false,
            endbr_required: false,
            shadow_stack_required: false,
        }
    }
}

/// An accepted plan. Carries the derived assumptions so downstream
/// code reads them from here instead of re-deriving (and possibly
/// over-assuming) them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub guest_vcpus: u32,
    pub guest_ram_mib: u64,
    /// Host threads left over for host-side work.
    pub host_threads_reserved: u32,
    /// Host RAM left over after the guest allocation, in MiB.
    pub host_ram_reserve_mib: u64,
    pub tlb: TlbStrategy,
    pub cet: CetPolicy,
    /// Always `false` when VT-d is absent; passthrough is never
    /// granted by this policy on the Ivy Bridge class.
    pub passthrough_allowed: bool,
    /// Rendering goes to the discrete Vulkan GPU, never the iGPU.
    pub gpu: GpuKind,
}

/// Why a host/request pair was refused. Each variant is a distinct,
/// testable reason; there is no generic "unsupported" bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// VT-x, EPT, or unrestricted guest missing.
    MissingVirtualization,
    /// AVX missing; host baseline cannot run.
    MissingAvx,
    /// No discrete Vulkan GPU (integrated-only or no Vulkan device).
    DiscreteVulkanRequired,
    /// Passthrough requested but the host has no VT-d. Note this
    /// refuses the *request*, not the host: the same host without
    /// passthrough is accepted.
    PassthroughWithoutVtD,
    /// Caller requires CET, which this policy never assumes.
    CetRequiredNotAssumed,
    /// Guest vCPUs outside `GUEST_VCPUS_MIN..=GUEST_VCPUS_MAX`.
    GuestVcpusOutOfBounds { requested: u32 },
    /// Guest RAM outside `GUEST_RAM_MIB_MIN..=GUEST_RAM_MIB_MAX`.
    GuestRamOutOfBounds { requested_mib: u64 },
    /// Guest would take more than half the host threads.
    GuestVcpusStarveHost { requested: u32, host_threads: u32 },
    /// Guest RAM would breach the host reserve.
    GuestRamBreachesReserve { requested_mib: u64, host_ram_mib: u64 },
    /// Host below the floor for guest + host rendering together.
    HostTooSmall { host_threads: u32, host_ram_mib: u64 },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::MissingVirtualization => {
                write!(f, "VT-x + EPT + unrestricted guest are required")
            }
            Refusal::MissingAvx => write!(f, "AVX is required (host baseline)"),
            Refusal::DiscreteVulkanRequired => write!(
                f,
                "discrete Vulkan GPU required; integrated graphics has no Vulkan"
            ),
            Refusal::PassthroughWithoutVtD => write!(
                f,
                "device passthrough refused: no VT-d on this host class"
            ),
            Refusal::CetRequiredNotAssumed => write!(
                f,
                "CET is not assumed on Ivy Bridge; a CET requirement cannot be met"
            ),
            Refusal::GuestVcpusOutOfBounds { requested } => write!(
                f,
                "guest vCPUs {requested} outside {GUEST_VCPUS_MIN}-{GUEST_VCPUS_MAX}"
            ),
            Refusal::GuestRamOutOfBounds { requested_mib } => write!(
                f,
                "guest RAM {requested_mib} MiB outside \
                 {GUEST_RAM_MIB_MIN}-{GUEST_RAM_MIB_MAX} MiB"
            ),
            Refusal::GuestVcpusStarveHost {
                requested,
                host_threads,
            } => write!(
                f,
                "guest vCPUs {requested} would starve host with {host_threads} threads"
            ),
            Refusal::GuestRamBreachesReserve {
                requested_mib,
                host_ram_mib,
            } => write!(
                f,
                "guest RAM {requested_mib} MiB breaches host reserve \
                 on {host_ram_mib} MiB host"
            ),
            Refusal::HostTooSmall {
                host_threads,
                host_ram_mib,
            } => write!(
                f,
                "host too small: {host_threads} threads, {host_ram_mib} MiB RAM"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Reference caps for the Ivy Bridge class host this policy targets:
/// i7-3770K shape (4C/8T, 16 GiB), discrete Vulkan GPU fitted.
/// Note the deliberate absences: no VT-d, no INVPCID, no CET, no
/// SMAP, no AVX2 — and PCID present.
pub fn ivy_bridge_reference_caps() -> HostCaps {
    HostCaps {
        vmx: true,
        ept: true,
        unrestricted_guest: true,
        vt_d: false,
        pcid: true,
        invpcid: false,
        cet_ibt: false,
        cet_shadow_stack: false,
        smep: true,
        smap: false,
        avx: true,
        avx2: false,
        host_threads: 8,
        host_ram_mib: 16384,
        gpu: GpuKind::DiscreteVulkan,
    }
}

/// Evaluate a guest request against observed host caps.
///
/// Order is deliberate: hard virtualization floor first, then the
/// request-shape refusals (passthrough without VT-d, CET demand),
/// then GPU, then sizing bounds, then host-starvation checks. A
/// missing VT-d, INVPCID, CET, SMAP, or AVX2 bit never refuses the
/// host by itself.
pub fn evaluate(caps: &HostCaps, req: &GuestRequest) -> Result<Plan, Refusal> {
    if !(caps.vmx && caps.ept && caps.unrestricted_guest) {
        return Err(Refusal::MissingVirtualization);
    }
    if !caps.avx {
        return Err(Refusal::MissingAvx);
    }
    if caps.host_threads < HOST_THREADS_MIN || caps.host_ram_mib < HOST_RAM_MIB_MIN {
        return Err(Refusal::HostTooSmall {
            host_threads: caps.host_threads,
            host_ram_mib: caps.host_ram_mib,
        });
    }
    // No VT-d refuses passthrough only; the host itself stands.
    if req.wants_passthrough && !caps.vt_d {
        return Err(Refusal::PassthroughWithoutVtD);
    }
    // CET is never assumed, present or not. A demand for it cannot
    // be satisfied by this policy.
    if req.requires_cet {
        return Err(Refusal::CetRequiredNotAssumed);
    }
    if caps.gpu != GpuKind::DiscreteVulkan {
        return Err(Refusal::DiscreteVulkanRequired);
    }
    if req.vcpus < GUEST_VCPUS_MIN || req.vcpus > GUEST_VCPUS_MAX {
        return Err(Refusal::GuestVcpusOutOfBounds {
            requested: req.vcpus,
        });
    }
    if req.ram_mib < GUEST_RAM_MIB_MIN || req.ram_mib > GUEST_RAM_MIB_MAX {
        return Err(Refusal::GuestRamOutOfBounds {
            requested_mib: req.ram_mib,
        });
    }
    // Guest may take at most half the host threads.
    if req.vcpus.saturating_mul(2) > caps.host_threads {
        return Err(Refusal::GuestVcpusStarveHost {
            requested: req.vcpus,
            host_threads: caps.host_threads,
        });
    }
    let host_ram_reserve_mib = caps.host_ram_mib.saturating_sub(req.ram_mib);
    if host_ram_reserve_mib < HOST_RAM_RESERVE_MIB_MIN {
        return Err(Refusal::GuestRamBreachesReserve {
            requested_mib: req.ram_mib,
            host_ram_mib: caps.host_ram_mib,
        });
    }

    Ok(Plan {
        guest_vcpus: req.vcpus,
        guest_ram_mib: req.ram_mib,
        host_threads_reserved: caps.host_threads - req.vcpus,
        host_ram_reserve_mib,
        tlb: TlbStrategy::from_caps(caps),
        cet: CetPolicy::assume_none(),
        // Even if a stray VT-d bit appears, this policy grants no
        // passthrough on the Ivy Bridge class; that is a different
        // host class with a different policy.
        passthrough_allowed: false,
        gpu: caps.gpu,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every test runs its assertions for 5 cycles and requires the
    /// verdict to be identical each cycle: the evaluator is pure and
    /// must not drift, cache, or depend on call count.
    const CYCLES: u32 = 5;

    #[test]
    fn reference_host_accepted_without_vtd_invpcid_cet() {
        let caps = ivy_bridge_reference_caps();
        assert!(!caps.vt_d && !caps.invpcid);
        assert!(!caps.cet_ibt && !caps.cet_shadow_stack);
        assert!(!caps.smap && !caps.avx2);
        assert!(caps.pcid);
        let req = GuestRequest::plain(2, 4096);
        let mut first = None;
        for _ in 0..CYCLES {
            let plan = evaluate(&caps, &req).expect("reference host must pass");
            assert_eq!(plan.guest_vcpus, 2);
            assert_eq!(plan.guest_ram_mib, 4096);
            assert_eq!(plan.host_threads_reserved, 6);
            assert_eq!(plan.host_ram_reserve_mib, 16384 - 4096);
            assert!(!plan.passthrough_allowed);
            assert_eq!(plan.gpu, GpuKind::DiscreteVulkan);
            match first {
                None => first = Some(plan),
                Some(p) => assert_eq!(plan, p),
            }
        }
    }

    #[test]
    fn passthrough_refused_without_vtd_host_itself_ok() {
        let caps = ivy_bridge_reference_caps();
        for _ in 0..CYCLES {
            // Same host, no passthrough: accepted.
            assert!(evaluate(&caps, &GuestRequest::plain(2, 4096)).is_ok());
            // Same host, passthrough wanted: refused for VT-d only.
            let mut req = GuestRequest::plain(2, 4096);
            req.wants_passthrough = true;
            assert_eq!(
                evaluate(&caps, &req),
                Err(Refusal::PassthroughWithoutVtD)
            );
        }
    }

    #[test]
    fn discrete_vulkan_gpu_required() {
        for _ in 0..CYCLES {
            for gpu in [GpuKind::IntegratedOnly, GpuKind::DiscreteNoVulkan] {
                let mut caps = ivy_bridge_reference_caps();
                caps.gpu = gpu;
                assert_eq!(
                    evaluate(&caps, &GuestRequest::plain(2, 4096)),
                    Err(Refusal::DiscreteVulkanRequired),
                    "gpu {gpu:?} must be refused"
                );
            }
            let caps = ivy_bridge_reference_caps();
            assert_eq!(caps.gpu, GpuKind::DiscreteVulkan);
            assert!(evaluate(&caps, &GuestRequest::plain(2, 4096)).is_ok());
        }
    }

    #[test]
    fn guest_cpu_ram_bounds_inclusive_edges() {
        let caps = ivy_bridge_reference_caps();
        for _ in 0..CYCLES {
            // Inclusive corners pass.
            for (vcpus, ram) in [
                (GUEST_VCPUS_MIN, GUEST_RAM_MIB_MIN),
                (GUEST_VCPUS_MAX, GUEST_RAM_MIB_MAX),
                (GUEST_VCPUS_MIN, GUEST_RAM_MIB_MAX),
                (GUEST_VCPUS_MAX, GUEST_RAM_MIB_MIN),
            ] {
                let plan = evaluate(&caps, &GuestRequest::plain(vcpus, ram))
                    .expect("bound corner must pass");
                assert_eq!(plan.guest_vcpus, vcpus);
                assert_eq!(plan.guest_ram_mib, ram);
            }
            // One step outside each bound is refused, by name.
            assert_eq!(
                evaluate(&caps, &GuestRequest::plain(GUEST_VCPUS_MIN - 1, 4096)),
                Err(Refusal::GuestVcpusOutOfBounds {
                    requested: GUEST_VCPUS_MIN - 1
                })
            );
            assert_eq!(
                evaluate(&caps, &GuestRequest::plain(GUEST_VCPUS_MAX + 1, 4096)),
                Err(Refusal::GuestVcpusOutOfBounds {
                    requested: GUEST_VCPUS_MAX + 1
                })
            );
            assert_eq!(
                evaluate(&caps, &GuestRequest::plain(2, GUEST_RAM_MIB_MIN - 1)),
                Err(Refusal::GuestRamOutOfBounds {
                    requested_mib: GUEST_RAM_MIB_MIN - 1
                })
            );
            assert_eq!(
                evaluate(&caps, &GuestRequest::plain(2, GUEST_RAM_MIB_MAX + 1)),
                Err(Refusal::GuestRamOutOfBounds {
                    requested_mib: GUEST_RAM_MIB_MAX + 1
                })
            );
            // Degenerate requests are out of bounds, not panics.
            assert!(evaluate(&caps, &GuestRequest::plain(0, 0)).is_err());
            assert!(evaluate(&caps, &GuestRequest::plain(u32::MAX, u64::MAX)).is_err());
        }
    }

    #[test]
    fn guest_must_not_starve_host() {
        for _ in 0..CYCLES {
            // 4-thread host: 4 vCPUs is inside the guest bound but
            // takes every host thread, so it is refused; 2 passes.
            let mut caps = ivy_bridge_reference_caps();
            caps.host_threads = 4;
            assert_eq!(
                evaluate(&caps, &GuestRequest::plain(4, 4096)),
                Err(Refusal::GuestVcpusStarveHost {
                    requested: 4,
                    host_threads: 4
                })
            );
            assert!(evaluate(&caps, &GuestRequest::plain(2, 4096)).is_ok());

            // Max guest on the reference host still leaves a host
            // reserve above the floor; verify the plan arithmetic.
            // (The reserve refusal in `evaluate` is defense in depth:
            // the host floor plus guest ceiling already imply it.)
            let caps = ivy_bridge_reference_caps();
            let plan = evaluate(&caps, &GuestRequest::plain(4, GUEST_RAM_MIB_MAX))
                .expect("max guest on reference host must pass");
            assert_eq!(plan.host_ram_reserve_mib, 16384 - GUEST_RAM_MIB_MAX);
            assert!(plan.host_ram_reserve_mib >= HOST_RAM_RESERVE_MIB_MIN);
            assert_eq!(plan.host_threads_reserved, 4);
        }
    }

    #[test]
    fn pcid_ok_invpcid_absent_falls_back_to_cr3_reload() {
        for _ in 0..CYCLES {
            // The Ivy Bridge pair: PCID yes, INVPCID no.
            let caps = ivy_bridge_reference_caps();
            assert!(caps.pcid && !caps.invpcid);
            let plan = evaluate(&caps, &GuestRequest::plain(2, 4096)).unwrap();
            assert_eq!(plan.tlb, TlbStrategy::PcidCr3Reload);
            assert!(plan.tlb.pcid_tagging());
            assert!(!plan.tlb.may_emit_invpcid());

            // Every other PCID/INVPCID combination also works and
            // maps to its strategy; none refuses the host.
            let cases = [
                (true, true, TlbStrategy::PcidWithInvpcid, true, true),
                (false, true, TlbStrategy::InvpcidNoPcid, false, true),
                (false, false, TlbStrategy::FullCr3Flush, false, false),
            ];
            for (pcid, invpcid, want, tagging, emit) in cases {
                let mut caps = ivy_bridge_reference_caps();
                caps.pcid = pcid;
                caps.invpcid = invpcid;
                let plan = evaluate(&caps, &GuestRequest::plain(2, 4096))
                    .expect("PCID/INVPCID absence must not refuse host");
                assert_eq!(plan.tlb, want);
                assert_eq!(plan.tlb.pcid_tagging(), tagging);
                assert_eq!(plan.tlb.may_emit_invpcid(), emit);
            }
        }
    }

    #[test]
    fn no_cet_assumption_ever() {
        for _ in 0..CYCLES {
            // CET absent (Ivy): plan assumes none of it.
            let caps = ivy_bridge_reference_caps();
            let plan = evaluate(&caps, &GuestRequest::plain(2, 4096)).unwrap();
            assert_eq!(plan.cet, CetPolicy::assume_none());
            assert!(!plan.cet.cet_required);
            assert!(!plan.cet.cet_enable);
            assert!(!plan.cet.endbr_required);
            assert!(!plan.cet.shadow_stack_required);

            // CET bits present (a later host): still not assumed,
            // not enabled, no endbr / shadow-stack requirement.
            let mut caps = ivy_bridge_reference_caps();
            caps.cet_ibt = true;
            caps.cet_shadow_stack = true;
            let plan = evaluate(&caps, &GuestRequest::plain(2, 4096)).unwrap();
            assert_eq!(plan.cet, CetPolicy::assume_none());

            // A request that requires CET is refused on both.
            let mut req = GuestRequest::plain(2, 4096);
            req.requires_cet = true;
            assert_eq!(
                evaluate(&ivy_bridge_reference_caps(), &req),
                Err(Refusal::CetRequiredNotAssumed)
            );
            assert_eq!(
                evaluate(&caps, &req),
                Err(Refusal::CetRequiredNotAssumed)
            );
        }
    }

    #[test]
    fn virtualization_and_avx_floor_missing_ivy_bits_allowed() {
        for _ in 0..CYCLES {
            let req = GuestRequest::plain(2, 4096);
            for flip in 0..3 {
                let mut caps = ivy_bridge_reference_caps();
                match flip {
                    0 => caps.vmx = false,
                    1 => caps.ept = false,
                    _ => caps.unrestricted_guest = false,
                }
                assert_eq!(
                    evaluate(&caps, &req),
                    Err(Refusal::MissingVirtualization)
                );
            }
            let mut caps = ivy_bridge_reference_caps();
            caps.avx = false;
            assert_eq!(evaluate(&caps, &req), Err(Refusal::MissingAvx));

            // SMAP / AVX2 / SMEP absence does not refuse the host.
            let mut caps = ivy_bridge_reference_caps();
            caps.smap = false;
            caps.avx2 = false;
            caps.smep = false;
            assert!(evaluate(&caps, &req).is_ok());
        }
    }

    #[test]
    fn host_too_small_refused() {
        for _ in 0..CYCLES {
            let req = GuestRequest::plain(2, 4096);
            let mut caps = ivy_bridge_reference_caps();
            caps.host_ram_mib = HOST_RAM_MIB_MIN - 1;
            assert!(matches!(
                evaluate(&caps, &req),
                Err(Refusal::HostTooSmall { .. })
            ));
            let mut caps = ivy_bridge_reference_caps();
            caps.host_threads = HOST_THREADS_MIN - 1;
            assert!(matches!(
                evaluate(&caps, &req),
                Err(Refusal::HostTooSmall { .. })
            ));
            // Exactly at the floor passes (with a 2-vCPU guest).
            let mut caps = ivy_bridge_reference_caps();
            caps.host_threads = HOST_THREADS_MIN;
            caps.host_ram_mib = HOST_RAM_MIB_MIN;
            assert!(evaluate(&caps, &req).is_ok());
        }
    }

    #[test]
    fn refusal_messages_name_the_reason() {
        for _ in 0..CYCLES {
            let cases: [(Refusal, &str); 5] = [
                (Refusal::PassthroughWithoutVtD, "VT-d"),
                (Refusal::DiscreteVulkanRequired, "Vulkan"),
                (Refusal::CetRequiredNotAssumed, "CET"),
                (
                    Refusal::GuestVcpusOutOfBounds { requested: 9 },
                    "vCPUs 9",
                ),
                (
                    Refusal::GuestRamOutOfBounds { requested_mib: 99 },
                    "99 MiB",
                ),
            ];
            for (refusal, needle) in cases {
                let msg = refusal.to_string();
                assert!(msg.contains(needle), "{msg:?} must contain {needle:?}");
            }
        }
    }
}
