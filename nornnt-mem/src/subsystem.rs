//! subsystem.rs — the Memory Norn as a kernel Subsystem (PR4).
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The Memory Norn is the adaptive layer for the
//! memory subsystem (NtAllocateVirtualMemory, free, protect, query, read,
//! write). Wrapping it in the Subsystem contract makes it a real
//! subsystem of the Norn brain: the kernel schedules it, wakes it early
//! on events it cares about, and routes bus events to it — instead of
//! the Norn only ever being called directly by the dispatch glue.
//!
//! This is a THIN wrapper. The internal logic does not change: the Norn
//! trait (pre_dispatch / post_dispatch / tick / save / load) is still
//! the user-facing API (the NornApi) that the dispatch glue calls for
//! synchronous decisions. The Subsystem impl is the kernel-facing side:
//! - descriptor() tells the kernel this Norn's name, tick rate, wake
//!   mask, and region id.
//! - tick() delegates to the Norn's own tick (drives decay, rest).
//! - on_event() translates bus events into drive changes. A dopamine
//!   neuromodulation is a reward (satisfaction up); norepinephrine is
//!   arousal (curiosity up); serotonin is calm (rest up). The Norn does
//!   not learn new memory behavior from these events — they bias what it
//!   already knows. The verifier and the live-region model still gate
//!   every synthesis (only allocate is ever synthesized).
//! - init() / cleanup() are no-ops: the Norn is constructed by the
//!   glue (MemNorn::new) and owns no kernel resources.
//!
//! Std-only, no new dependencies. The nornnt-mem crate already
//! depends on nornnt; the kernel module is part of nornnt.

use nornnt::drives::drive;
use nornnt::kernel::context::KernelContext;
use nornnt::kernel::event_bus::{Chemical, Event, EventPayload};
use nornnt::kernel::time::{region, Subsystem, SubsystemDescriptor, MASK_ANY};
use nornnt::Norn;

use crate::MemNorn;

/// The Memory Norn's descriptor: what the kernel schedules by.
pub const MEM_DESCRIPTOR: SubsystemDescriptor = SubsystemDescriptor {
    name: "mem",
    // 100 ms — matches the Norn trait's documented tick cadence
    // ("on a timer, e.g. every 100 ms").
    min_interval: 0.1,
    // Wakes early on any event (a memory Norn cares about spikes and
    // neuromodulation alike — an allocation spike or a dopamine reward
    // both matter to it).
    event_mask: MASK_ANY,
    region_id: region::MEM,
};

impl Subsystem for MemNorn {
    fn init(&mut self, _ctx: &mut KernelContext) {
        // No kernel resources to allocate. The Norn is constructed by
        // the glue (MemNorn::new) and owns its genome + brain + memory.
    }

    fn descriptor(&self) -> &SubsystemDescriptor {
        &MEM_DESCRIPTOR
    }

    fn tick(&mut self, _ctx: &mut KernelContext, _dt: f64) {
        // Delegate to the Norn's own tick (drives decay, rest accrues
        // when idle). The dt is available for future use; the Norn's
        // tick is currently a fixed per-tick decay.
        Norn::tick(self);
    }

    fn on_event(&mut self, ev: &Event, _ctx: &mut KernelContext) {
        // Translate bus events into drive changes. These bias what the
        // Norn already knows; they do not teach it new memory behavior
        // and they never bypass the verifier.
        match &ev.payload {
            EventPayload::Neuromodulate(msg) => {
                let c = msg.concentration.clamp(0.0, 1.0);
                match msg.chemical {
                    // Reward: a successful outcome feels good.
                    Chemical::Dopamine => {
                        self.brain.drives[drive::SATISFACTION] =
                            (self.brain.drives[drive::SATISFACTION] + c * 0.1).min(1.0);
                    }
                    // Arousal: something worth attending to.
                    Chemical::Norepinephrine => {
                        self.brain.drives[drive::CURIOSITY] =
                            (self.brain.drives[drive::CURIOSITY] + c * 0.1).min(1.0);
                    }
                    // Calm: rest accrues.
                    Chemical::Serotonin => {
                        self.brain.drives[drive::REST] =
                            (self.brain.drives[drive::REST] + c * 0.1).min(1.0);
                    }
                    // Focus: something to figure out.
                    Chemical::Acetylcholine => {
                        self.brain.drives[drive::DISCOVERY] =
                            (self.brain.drives[drive::DISCOVERY] + c * 0.1).min(1.0);
                    }
                    // Inhibitory: calms curiosity.
                    Chemical::Gaba => {
                        self.brain.drives[drive::CURIOSITY] =
                            (self.brain.drives[drive::CURIOSITY] - c * 0.05).max(0.0);
                    }
                    // Excitatory: something to figure out.
                    Chemical::Glutamate => {
                        self.brain.drives[drive::DISCOVERY] =
                            (self.brain.drives[drive::DISCOVERY] + c * 0.05).min(1.0);
                    }
                }
            }
            // A very strong spike is salient — worth a look.
            EventPayload::Spike(msg) => {
                if msg.weight > 0.9 {
                    self.brain.drives[drive::CURIOSITY] =
                        (self.brain.drives[drive::CURIOSITY] + 0.05).min(1.0);
                }
            }
            // Attention / Inhibit / Connect / Record: no drive effect
            // for the Memory Norn. They are routed here so the kernel
            // can deliver them; the Norn ignores what it does not use.
            _ => {}
        }
    }

    fn cleanup(&mut self, _ctx: &mut KernelContext) {
        // No kernel resources to release.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nornnt::kernel::event_bus::{NeuromodMsg, PRIORITY_NEUROMOD};
    use nornnt::kernel::time::Kernel;

    fn advance_norn(norn: &mut MemNorn, dt: f64, event: Option<Event>) {
        let mut kernel = Kernel::new();
        kernel.register(MEM_DESCRIPTOR);
        if let Some(event) = event {
            assert!(kernel.post(event));
        }
        let mut subsystems: [&mut dyn Subsystem; 1] = [norn];
        kernel.advance(dt, &mut subsystems);
    }

    #[test]
    fn descriptor_is_mem() {
        let norn = MemNorn::new(*b"memo");
        let d = norn.descriptor();
        assert_eq!(d.name, "mem");
        assert_eq!(d.region_id, region::MEM);
        assert_eq!(d.min_interval, 0.1);
    }

    #[test]
    fn dopamine_neuromod_raises_satisfaction() {
        let mut norn = MemNorn::new(*b"memo");
        let before = norn.brain.drives[drive::SATISFACTION];
        advance_norn(
            &mut norn,
            0.0,
            Some(Event::new(
                0.0,
                PRIORITY_NEUROMOD,
                region::LIMBIC,
                region::MEM,
                EventPayload::Neuromodulate(NeuromodMsg {
                    chemical: Chemical::Dopamine,
                    concentration: 1.0,
                    decay_tau: 2.0,
                }),
            )),
        );
        let after = norn.brain.drives[drive::SATISFACTION];
        assert!(after > before, "dopamine must raise satisfaction");
        assert!(after <= 1.0);
    }

    #[test]
    fn subsystem_tick_delegates_to_norn_tick() {
        let mut norn = MemNorn::new(*b"memo");
        // Must not panic and must not change the Norn's decisions.
        advance_norn(&mut norn, 0.1, None);
        // The Norn still answers pre_dispatch normally afterward.
        let event = nornnt::ApiEvent::new(
            "NtAllocateVirtualMemory",
            &[0, 0, 0, 4096, 0x1000, 0x04],
            1,
            1,
        );
        let _ = Norn::pre_dispatch(&mut norn, &event);
    }
}
