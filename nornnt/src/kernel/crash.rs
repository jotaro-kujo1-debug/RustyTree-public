//! crash.rs — CRASH.sys, the crash handler as a subsystem (PR7).
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. A compatibility layer that cannot notice its
//! own failures cannot learn from them. CRASH.sys is the brain noticing
//! a fault the instant it happens and turning it into the signals the
//! rest of the brain learns from — the same way a bugcheck turns a
//! kernel fault into a visible, diagnosable event.
//!
//! CRASH.sys is ADDITIVE: a new subsystem the kernel loads. No existing
//! subsystem's logic changes. It is a kernel subsystem, not a renderer:
//! it never touches the framebuffer. It posts events on the bus; the
//! user-mode renderers (GrendelRenderer, FireRenderer) subscribe to
//! those and decide what to show. The brain doesn't know or care what
//! the surface looks like.
//!
//! THE GRENDELS ARE THE BSOD. THE NOREPINEPHRINE SPIKE IS THE
//! BUGCHECK. When a fault happens, CRASH.sys posts three things:
//! (1) a fire event — a spike to the FireRenderer, which spawns fire
//! on a fault; (2) a grendel event — a Record to the GrendelRenderer,
//! marking that a grendel was recorded (the full Grendel record — api,
//! expected vs actual, args, history — lives in src/norn_trace.rs on
//! the glue side; the kernel only signals that one exists, and the bus
//! broadcast_log is the introspection path a subscriber reads);
//! (3) a full-panic norepinephrine release — LIMBIC sees it, arousal
//! goes to 1.0, the HPA arms, cortisol starts climbing. THE BRAIN IS
//! GENUINELY STRESSED BY ITS OWN CRASHES. The Grendels are the
//! externalization of that stress.
//!
//! A fault is a Spike with weight < 0.0 (negative = fault). CRASH.sys
//! wakes the instant one is posted: min_interval = 0, event_mask =
//! SPIKE. Its tick is a no-op — it has no state to integrate, it only
//! reacts. What posts a fault spike: any subsystem that hits a fault
//! (a failed validation, a crashed handler) posts a negative spike
//! addressed to CRASH. A dropped frame is NOT a crash: the frame
//! punishment spike (-0.05) is addressed to LIMBIC, never to CRASH.
//!
//! No loop risk: the fire spike has positive weight (a trigger, not a
//! fault), the grendel event is a Record, and the norepinephrine is a
//! Neuromodulate — none of them is a negative spike to CRASH, so
//! CRASH never retriggers itself. (CRASH does receive its own norepi
//! broadcast via routing, but its on_event only acts on negative
//! spikes, so it ignores it.)
//!
//! Std-only, no new dependencies.

use crate::kernel::context::KernelContext;
use crate::kernel::event_bus::{
    Chemical, Event, EventPayload, NeuromodMsg, RecordMsg, SpikeMsg, PRIORITY_SPIKE,
};
use crate::kernel::time::{region, Subsystem, SubsystemDescriptor, MASK_SPIKE};

/// Channel of the grendel Record CRASH.sys posts: "a grendel was
/// recorded for this fault". The full record lives in norn_trace.rs.
pub const GRENDLE_CHANNEL: u16 = 0;

/// The crash handler subsystem. Its only state is how many faults it
/// has seen and when the last one was (for the verifier / dashboard).
pub struct CrashSys {
    pub faults_seen: u64,
    pub last_fault_time: f64,
}

/// The CRASH descriptor: what the kernel schedules by.
pub const CRASH_DESCRIPTOR: SubsystemDescriptor = SubsystemDescriptor {
    name: "crash",
    // Zero: wakes the instant a fault spike is posted. It is ticked
    // on every advance, but its tick is a no-op — it only reacts.
    min_interval: 0.0,
    event_mask: MASK_SPIKE,
    region_id: region::CRASH,
};

impl CrashSys {
    pub fn new() -> Self {
        CrashSys { faults_seen: 0, last_fault_time: 0.0 }
    }
}

impl Default for CrashSys {
    fn default() -> Self {
        Self::new()
    }
}

impl Subsystem for CrashSys {
    fn init(&mut self, _ctx: &mut KernelContext) {
        // No kernel resources to allocate.
    }

    fn descriptor(&self) -> &SubsystemDescriptor {
        &CRASH_DESCRIPTOR
    }

    fn tick(&mut self, _ctx: &mut KernelContext, _dt: f64) {
        // No state to integrate. CRASH.sys only reacts, in on_event.
    }

    fn on_event(&mut self, ev: &Event, ctx: &mut KernelContext) {
        // Only a negative spike is a fault. Everything else — strong
        // positive spikes, neuromodulation, attention — is ignored.
        let weight = match &ev.payload {
            EventPayload::Spike(msg) => msg.weight,
            _ => return,
        };
        if weight >= 0.0 {
            return;
        }
        self.faults_seen += 1;
        self.last_fault_time = ctx.time;

        // (1) Fire: a spike to the FireRenderer — it spawns fire on
        // a fault. Positive weight: a trigger, not a fault, so it
        // cannot retrigger CRASH.sys.
        ctx.post(Event::new(
            ctx.time,
            PRIORITY_SPIKE,
            region::CRASH,
            region::FIRE_RENDERER,
            EventPayload::Spike(SpikeMsg {
                src_neuron: 0,
                dst_neuron: 0,
                weight: 1.0,
                delay_ms: 0.0,
            }),
        ));

        // (2) Grendel: a Record to the GrendelRenderer — a grendel was
        // recorded for this fault. The full Grendel record (api,
        // expected vs actual, args, history) is materialized on the
        // glue side in src/norn_trace.rs; this event is the signal,
        // readable via the bus broadcast_log.
        ctx.post(Event::new(
            ctx.time,
            PRIORITY_SPIKE,
            region::CRASH,
            region::GRENDLE_RENDERER,
            EventPayload::Record(RecordMsg { region: region::CRASH, channel: GRENDLE_CHANNEL }),
        ));

        // (3) Full panic: norepinephrine 1.0, broadcast. LIMBIC sees
        // it → arousal to 1.0, HPA arms, cortisol climbs. The brain
        // is genuinely stressed by its own crash.
        ctx.post(Event::broadcast(
            ctx.time,
            region::CRASH,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Norepinephrine,
                concentration: 1.0,
                decay_tau: 5.0,
            }),
        ));
    }

    fn cleanup(&mut self, _ctx: &mut KernelContext) {
        // No kernel resources to release.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::event_bus::BROADCAST;
    use crate::kernel::event_bus::PRIORITY_SPIKE;
    use crate::kernel::time::Kernel;

    fn ctx_for_test<'a>(
        bus: &'a mut crate::kernel::event_bus::EventBus,
        fields: &'a mut [f32; 6],
        gains: &'a mut Vec<f32>,
        pool: &'a mut crate::kernel::context::NeuronPool,
    ) -> KernelContext<'a> {
        KernelContext {
            bus,
            region_id: region::CRASH,
            time: 0.0,
            neuromod_fields: fields,
            region_gains: gains,
            neuron_pool: pool,
        }
    }

    fn fault_event(weight: f32) -> Event {
        Event::new(
            0.0,
            PRIORITY_SPIKE,
            region::SYNC,
            region::CRASH,
            EventPayload::Spike(SpikeMsg {
                src_neuron: 0,
                dst_neuron: 0,
                weight,
                delay_ms: 0.0,
            }),
        )
    }

    #[test]
    fn descriptor_is_crash() {
        let crash = CrashSys::new();
        let d = crash.descriptor();
        assert_eq!(d.name, "crash");
        assert_eq!(d.region_id, region::CRASH);
        assert_eq!(d.min_interval, 0.0);
        assert_eq!(d.event_mask, MASK_SPIKE);
    }

    #[test]
    fn fault_spike_posts_three_events() {
        let mut crash = CrashSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        crash.on_event(&fault_event(-1.0), &mut ctx);
        assert_eq!(crash.faults_seen, 1);
        assert_eq!(bus.pending_count(), 3);
        let due = bus.drain_due(0.0);
        assert_eq!(due.len(), 3);
        // Drain order is (fire_time, priority, src, dst): the grendel
        // Record (dst 0x8001) comes before the fire spike (dst 0x8002);
        // the norepi broadcast (priority 1) comes last.
        // (1) grendel Record to the GrendelRenderer.
        assert_eq!(due[0].dst, region::GRENDLE_RENDERER);
        assert!(matches!(
            due[0].payload,
            EventPayload::Record(RecordMsg { channel: GRENDLE_CHANNEL, .. })
        ));
        // (2) fire spike to the FireRenderer.
        assert_eq!(due[1].dst, region::FIRE_RENDERER);
        assert!(matches!(due[1].payload, EventPayload::Spike(_)));
        // (3) full-panic norepinephrine broadcast.
        assert_eq!(due[2].dst, BROADCAST);
        assert!(matches!(
            due[2].payload,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Norepinephrine,
                concentration: 1.0,
                ..
            })
        ));
    }

    #[test]
    fn positive_spike_and_neuromod_are_ignored() {
        let mut crash = CrashSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        // Scope each ctx so the bus can be read between calls (the
        // ctx holds a mutable borrow of the bus while it lives).
        {
            let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
            crash.on_event(&fault_event(1.0), &mut ctx);
        }
        assert_eq!(crash.faults_seen, 0);
        assert_eq!(bus.pending_count(), 0);
        let ev = Event::new(
            0.0,
            crate::kernel::event_bus::PRIORITY_NEUROMOD,
            region::LIMBIC,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Dopamine,
                concentration: 1.0,
                decay_tau: 2.0,
            }),
        );
        {
            let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
            crash.on_event(&ev, &mut ctx);
        }
        assert_eq!(crash.faults_seen, 0);
        assert_eq!(bus.pending_count(), 0);
    }

    #[test]
    fn crash_stresses_limbic_through_the_kernel() {
        // End to end: a fault spike into CRASH.sys, delivered by
        // Kernel::advance, stresses LIMBIC (arousal to 1.0) in the
        // same advance call — the norepi broadcast is drained and
        // routed before the tick phase.
        let mut kernel = Kernel::new();
        kernel.register(CRASH_DESCRIPTOR);
        kernel.register(crate::kernel::limbic::LIMBIC_DESCRIPTOR);
        let mut crash = CrashSys::new();
        let mut limbic = crate::kernel::limbic::LimbicSys::new();
        kernel.post(Event::new(
            0.0,
            PRIORITY_SPIKE,
            region::SYNC,
            region::CRASH,
            EventPayload::Spike(SpikeMsg {
                src_neuron: 0,
                dst_neuron: 0,
                weight: -1.0,
                delay_ms: 0.0,
            }),
        ));
        {
            let subs: &mut [&mut dyn Subsystem] =
                &mut [&mut crash as &mut dyn Subsystem, &mut limbic as &mut dyn Subsystem];
            kernel.advance(0.2, subs);
        }
        assert_eq!(crash.faults_seen, 1);
        // Arousal spiked to 1.0 on the norepi broadcast, then the tick
        // phase decayed it one 0.2s step toward the (zero) NE field
        // with tau_down 3s: 1.0 * exp(-0.2/3) ~= 0.9355. The spike
        // landed; the decay is the design working.
        assert!(
            limbic.state.arousal > 0.9 && limbic.state.arousal < 1.0,
            "arousal after one tick: {}",
            limbic.state.arousal
        );
        assert!(!limbic.state.hpa_armed, "one panic must not arm the HPA");
        // The grendel Record is in the broadcast log — the
        // introspection path a subscriber reads.
        assert!(kernel
            .bus
            .broadcast_log()
            .iter()
            .any(|e| matches!(
                e.payload,
                EventPayload::Record(RecordMsg { channel: GRENDLE_CHANNEL, .. })
            )));
    }
}
