//! kernel/time.rs — the hybrid time manager + the Subsystem contract.
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The Norn brain is the adaptive layer inside the
//! NT subsystem, and the time manager is what lets its subsystems run at
//! different rates without blocking each other. LIMBIC at 5 Hz can't block
//! PFC at 100 Hz. Pure fixed schedule is too rigid (slow systems respond
//! to *events*, not just the clock); pure event-driven is too chaotic for
//! the fast systems. So each subsystem declares a min_interval and an
//! event_mask: it ticks on schedule, and wakes early when an event it
//! cares about arrives.
//!
//! CONCRETE SPEC (user, 2026-12-01):
//! - Subsystem trait: init(ctx), tick(ctx, dt), on_event(ev, ctx),
//!   cleanup(ctx), descriptor(). The contract the kernel knows about.
//! - SubsystemDescriptor { name, min_interval, event_mask, region_id }.
//! - Kernel tick loop advance(dt): (1) process all events due at this
//!   time (priority order), (2) tick any subsystem whose min_interval
//!   has elapsed (or that was woken early by an event in its mask).
//! - PFC: min_interval 0.01, wakes on any spike. LIMBIC: min_interval
//!   0.2, wakes on neuromodulate events. AUTO: min_interval 0.5, wakes
//!   on arousal threshold crossings.
//!
//! NORN TRAIT SPLIT (concrete spec): the current Norn trait is a
//! superset (subsystem responsibilities + user-facing API). It splits
//! into Subsystem (kernel-facing, this file) + NornApi (user-facing).
//! For the Sync/Memory Norns, the existing Norn trait IS the NornApi
//! (their user-facing API is NT syscall handling: pre_dispatch /
//! post_dispatch). The Subsystem impl is a thin wrapper bolted on:
//! input via bus event, output via ctx.post(SpikeMsg), internal logic
//! unchanged. Brain subsystems built later (PFC, LIMBIC) define their
//! own NornApi-style domain methods (allocate / inhibit / commit /
//! read_drive) on top of the same Subsystem contract.
//!
//! Std-only, no dependencies.

use super::context::{KernelContext, NeuronPool};
use super::event_bus::{
    Event, EventBus, EventPayload, SpikeMsg, BROADCAST, PRIORITY_ATTENTION, PRIORITY_INHIBIT,
    PRIORITY_NEUROMOD, PRIORITY_SPIKE,
};

// ------------------------------------------------------------------ priorities / masks

/// An event-mask: a bitmask over priorities. Bit p is set when the
/// subsystem wants to wake early on events of priority p.
/// (Distinct from a single priority value 0..=3: the mask is a SET.)
pub type EventPriority = u8;

/// Mask bit for spike events (priority 0).
pub const MASK_SPIKE: EventPriority = 1 << PRIORITY_SPIKE;
/// Mask bit for neuromodulator events (priority 1).
pub const MASK_NEUROMOD: EventPriority = 1 << PRIORITY_NEUROMOD;
/// Mask bit for attention events (priority 2).
pub const MASK_ATTENTION: EventPriority = 1 << PRIORITY_ATTENTION;
/// Mask bit for inhibit events (priority 3).
pub const MASK_INHIBIT: EventPriority = 1 << PRIORITY_INHIBIT;
/// Mask matching every event type.
pub const MASK_ANY: EventPriority = MASK_SPIKE | MASK_NEUROMOD | MASK_ATTENTION | MASK_INHIBIT;
/// Mask matching no event type (schedule-only ticking).
pub const MASK_NONE: EventPriority = 0;

/// The mask bit for a single priority value.
pub fn mask_for_priority(priority: u8) -> EventPriority {
    1u8 << priority
}

// ------------------------------------------------------------------ region ids

/// Region ids. Brain subsystems live in 0x01..=0x07; the Windows
/// subsystem Norns live in 0x10.. (so a brain event and an NT event
/// can never collide on a region id). 0xFFFF is broadcast (see
/// event_bus::BROADCAST).
pub mod region {
    pub const PFC: u16 = 0x01;
    pub const LIMBIC: u16 = 0x02;
    pub const THAL: u16 = 0x03;
    pub const MOTOR: u16 = 0x04;
    pub const HPC: u16 = 0x05;
    pub const CBLM: u16 = 0x06;
    pub const AUTO: u16 = 0x07;
    pub const CRASH: u16 = 0x08;
    pub const ORACLE: u16 = 0x09;
    pub const SYNC: u16 = 0x10;
    pub const MEM: u16 = 0x11;
    /// Regions at or above this id are user-mode (surface) processes,
    /// not kernel subsystems: the GrendelRenderer, the FireRenderer,
    /// the Dashboard. They subscribe to the bus; they are not part of
    /// the kernel, and they can never post dopamine (see the bus
    /// guard in event_bus.rs).
    pub const USER_REGION_BASE: u16 = 0x8000;
    /// The GrendelRenderer: the user-mode app that spawns grendels
    /// on a norepinephrine spike and kills them. Its kill spikes are
    /// the RPE signal LIMBIC learns from.
    pub const GRENDLE_RENDERER: u16 = 0x8001;
    /// The FireRenderer: the user-mode app that spawns fire on a
    /// fault. It subscribes to CRASH events.
    pub const FIRE_RENDERER: u16 = 0x8002;
}

// ------------------------------------------------------------------ descriptor + trait

/// What the kernel knows about a subsystem. Declared by the subsystem;
/// the kernel never inspects a subsystem's internals.
#[derive(Debug, Clone, Copy)]
pub struct SubsystemDescriptor {
    /// Static name (e.g. "sync", "mem", "limbic").
    pub name: &'static str,
    /// Seconds; the kernel will not tick this subsystem faster than
    /// this, no matter how many events arrive.
    pub min_interval: f64,
    /// Which event priorities wake this subsystem early (before its
    /// min_interval elapses). 0 = schedule-only.
    pub event_mask: EventPriority,
    /// Region id this subsystem owns (for event routing by dst).
    pub region_id: u16,
}

/// The Subsystem contract: the only interface the kernel knows about.
///
/// A subsystem is a loadable unit (a .sys). It is created, initialized
/// with a KernelContext, ticked at its declared rate (and woken early
/// by events in its mask), fed events via on_event, and cleaned up on
/// unload. It NEVER talks to another subsystem directly — it posts
/// events through ctx.post(), and the kernel routes them.
pub trait Subsystem: Send {
    /// One-time setup. Allocate neurons from the pool, wire initial
    /// connections, register state.
    fn init(&mut self, ctx: &mut KernelContext);
    /// Periodic tick. `dt` is the elapsed seconds since this
    /// subsystem's last tick (its real integration step, not the
    /// kernel's advance dt). Integrate dynamics, decay chemicals,
    /// broadcast slow signals.
    fn tick(&mut self, ctx: &mut KernelContext, dt: f64);
    /// Handle one bus event addressed to this subsystem (or broadcast).
    /// No return value — the effect is visible on the next tick.
    /// The full Event is passed (not just the payload) because the
    /// learning rules need the SOURCE region: LIMBIC's RPE fires only
    /// when a kill spike comes from the Grendel Renderer, and PFC's
    /// STDP fires only when a spike lands within 100 ms of a crash.
    /// A subsystem that does not care about src just matches on
    /// `ev.payload`.
    fn on_event(&mut self, ev: &Event, ctx: &mut KernelContext);
    /// Tear down. Release resources, flush state.
    fn cleanup(&mut self, ctx: &mut KernelContext);
    /// The descriptor the kernel schedules by.
    fn descriptor(&self) -> &SubsystemDescriptor;
}

// ------------------------------------------------------------------ kernel

/// Upper bound on events dispatched in one advance() call. A subsystem
/// that posts a due event on every dispatch could otherwise loop
/// forever; the cap keeps advance() bounded and leaves the rest queued
/// for the next advance().
const MAX_DISPATCH_PER_ADVANCE: usize = 10_000;

/// Frame reward (user 2026-12-01, STDP steer): the kernel measures its
/// own frame timing. A frame that arrives within one frame interval of
/// the previous one (gap <= 0.033 s — the 16.6 ms budget, one missed
/// interval tolerated) is on-time: +0.1. A frame that arrives later
/// (gap > 0.033 s) is a dropped frame: -0.05, active punishment.
/// Posted EVERY frame, 60 times/sec, as a broadcast Spike so LIMBIC
/// (small dopamine tick) and PFC (STDP) both see it. REWARD TABLE:
/// on-time +0.1 @ 60 Hz = 6.0 dopamine/s (baseline, keeps the system
/// stable at 60 FPS); dropped -0.05; grendel kill +1.0 @ ~0.1 Hz.
/// The reward is NOT decided by an external trainer: it is computed
/// from the system's own frame timing, and the spike is posted by the
/// kernel, never by the app (the app cannot self-reward).
pub const FRAME_DROP_GAP_S: f64 = 0.033;
/// Weight of an on-time frame spike.
pub const FRAME_ON_TIME_WEIGHT: f32 = 0.1;
/// Weight of a dropped-frame spike (punishment).
pub const FRAME_DROPPED_WEIGHT: f32 = -0.05;
/// Neuron id stamped on frame-delivery spikes (SpikeMsg.src_neuron).
pub const FRAME_DELIVERY_NEURON: u32 = 0xF001;
/// Cap on queued frame deliveries (bounds memory if advance() is
/// never called while frames keep arriving).
const MAX_PENDING_FRAMES: usize = 1024;

/// The brain kernel: the bus, the clock, the chemical fields, the
/// region gains, the shared neuron pool, and the subsystem registry.
///
/// The kernel does NOT own the subsystems. The caller (the dispatch
/// glue) owns them and passes them to advance() in the same order they
/// were registered. This keeps the borrow checker happy: the kernel's
/// state and the subsystems are disjoint borrows.
pub struct Kernel {
    /// Kernel clock in seconds.
    pub time: f64,
    /// The async event bus.
    pub bus: EventBus,
    /// One concentration slot per Chemical (index = Chemical::index()).
    pub neuromod_fields: [f32; 6],
    /// Output gain per region, indexed by region_id.
    pub region_gains: Vec<f32>,
    /// The kernel's shared neuron pool.
    pub neuron_pool: NeuronPool,
    /// Registered subsystem descriptors, in registration order.
    descriptors: Vec<SubsystemDescriptor>,
    /// Last tick time per registered subsystem (same order).
    last_ticks: Vec<f64>,
    /// Frame deliveries recorded since the last advance(): (gap in
    /// seconds since the previous frame, src region that delivered
    /// it). Recorded by note_frame_delivery(), drained by advance().
    pending_frames: Vec<(f64, u16)>,
    /// Kernel time of the last frame delivery advance() processed
    /// (0.0 = no frame ever).
    last_frame_time: f64,
    /// Region that delivered the last frame.
    last_frame_src: u16,
    /// Kernel time of the last stall punishment posted.
    last_stall_penalty: f64,
    /// Frames counted on-time / dropped since this kernel was made.
    pub frames_on_time: u64,
    pub frames_dropped: u64,
}

impl Kernel {
    pub fn new() -> Self {
        Kernel {
            time: 0.0,
            bus: EventBus::new(),
            neuromod_fields: [0.0; 6],
            region_gains: Vec::new(),
            neuron_pool: NeuronPool::new(),
            descriptors: Vec::new(),
            last_ticks: Vec::new(),
            pending_frames: Vec::new(),
            last_frame_time: 0.0,
            last_frame_src: 0,
            last_stall_penalty: 0.0,
            frames_on_time: 0,
            frames_dropped: 0,
        }
    }

    /// Register a subsystem's descriptor. The caller must pass the
    /// subsystems to advance() in this same order.
    pub fn register(&mut self, descriptor: SubsystemDescriptor) {
        self.descriptors.push(descriptor);
        self.last_ticks.push(0.0);
    }

    /// Number of registered subsystems.
    pub fn subsystem_count(&self) -> usize {
        self.descriptors.len()
    }

    /// Post an event to the bus (no return value — the sender does
    /// not wait).
    pub fn post(&mut self, event: Event) -> bool {
        self.bus.post(event)
    }

    /// Record that a frame hit the display. `gap_s` is the seconds
    /// since the previous frame, measured by the caller (the present
    /// path); `src_region` is the region of the app that delivered it
    /// (e.g. GRENDLE_RENDERER for the renderer). The reward spike is
    /// posted by the next advance(), not here — the kernel decides the
    /// reward from the gap; the app only reports the delivery.
    pub fn note_frame_delivery(&mut self, gap_s: f64, src_region: u16) {
        if self.pending_frames.len() >= MAX_PENDING_FRAMES {
            self.pending_frames.remove(0);
        }
        self.pending_frames.push((gap_s, src_region));
    }

    /// Post one frame-delivery spike: +0.1 on-time, -0.05 dropped.
    /// Broadcast, so LIMBIC and PFC both see it. The SpikeMsg's
    /// dst_neuron is LIMBIC (the reward goes through the limbic
    /// system); the Event itself is broadcast.
    fn post_frame_spike(&mut self, now: f64, src: u16, weight: f32) {
        self.bus.post(Event::new(
            now,
            PRIORITY_SPIKE,
            src,
            BROADCAST,
            EventPayload::Spike(SpikeMsg {
                src_neuron: FRAME_DELIVERY_NEURON,
                dst_neuron: region::LIMBIC as u32,
                weight,
                delay_ms: 0.0,
            }),
        ));
    }

    /// Events still queued.
    pub fn pending_count(&self) -> usize {
        self.bus.pending_count()
    }

    /// Advance the kernel clock by `dt` seconds.
    ///
    /// 1. Process all events due at this time, in priority order.
    ///    An event addressed to a region (dst) goes to that
    ///    subsystem's on_event; a broadcast (dst == 0xFFFF) goes to
    ///    every subsystem. A subsystem is marked to wake early when
    ///    the event's priority is in its event_mask. Newly posted due
    ///    events are also processed (same advance call), up to the
    ///    dispatch cap.
    /// 2. Tick every subsystem whose min_interval has elapsed, or
    ///    that was woken early by an event. The dt passed to a
    ///    subsystem's tick is its own elapsed time since its last
    ///    tick (its real integration step).
    ///
    /// `subsystems` must be in registration order and have the same
    /// length as the registered descriptors; entries beyond the
    /// registered count are ignored, missing entries are skipped.
    pub fn advance(&mut self, dt: f64, subsystems: &mut [&mut dyn Subsystem]) {
        self.time += dt;
        let now = self.time;

        // --- phase 0: frame reward. Drain deliveries recorded since
        // the last advance and post one Spike per frame: +0.1 on-time,
        // -0.05 dropped. The kernel measures its own frame timing; no
        // external trainer decides the reward.
        let frames = std::mem::take(&mut self.pending_frames);
        let mut saw_frame = false;
        for (gap, src) in frames {
            saw_frame = true;
            let on_time = gap <= FRAME_DROP_GAP_S;
            if on_time {
                self.frames_on_time += 1;
            } else {
                self.frames_dropped += 1;
            }
            self.last_frame_src = src;
            let weight = if on_time { FRAME_ON_TIME_WEIGHT } else { FRAME_DROPPED_WEIGHT };
            self.post_frame_spike(now, src, weight);
        }
        if saw_frame {
            self.last_frame_time = now;
        } else if self.last_frame_time > 0.0
            && now - self.last_frame_time > FRAME_DROP_GAP_S
            && now - self.last_stall_penalty >= FRAME_DROP_GAP_S
        {
            // Stall: no frame at all for over a frame interval. One
            // punishment per interval, not one per tick.
            self.frames_dropped += 1;
            self.last_stall_penalty = now;
            let src = self.last_frame_src;
            self.post_frame_spike(now, src, FRAME_DROPPED_WEIGHT);
        }

        // --- phase 1: drain + dispatch due events (loop: a dispatch
        // may post new due events, which are also processed) ---
        let n = self.descriptors.len().min(subsystems.len());
        let mut wake = vec![false; n];
        let mut dispatched: usize = 0;
        loop {
            let due = self.bus.drain_due(now);
            if due.is_empty() || dispatched >= MAX_DISPATCH_PER_ADVANCE {
                break;
            }
            for ev in due {
                if dispatched >= MAX_DISPATCH_PER_ADVANCE {
                    break;
                }
                dispatched += 1;
                // Route: broadcast goes everywhere; otherwise to the
                // subsystem that owns the dst region.
                let targets: Vec<usize> = if ev.dst == BROADCAST {
                    (0..n).collect()
                } else {
                    match self.descriptors.iter().position(|d| d.region_id == ev.dst) {
                        Some(i) => vec![i],
                        None => Vec::new(),
                    }
                };
                for &i in &targets {
                    // Wake early when this event's priority is in the
                    // subsystem's mask.
                    if mask_for_priority(ev.priority) & self.descriptors[i].event_mask != 0 {
                        wake[i] = true;
                    }
                    // Build a fresh context for this dispatch (the
                    // bus was already drained, so borrowing it here
                    // cannot conflict with the drain).
                    let mut ctx = KernelContext {
                        bus: &mut self.bus,
                        region_id: self.descriptors[i].region_id,
                        time: now,
                        neuromod_fields: &mut self.neuromod_fields,
                        region_gains: &mut self.region_gains,
                        neuron_pool: &mut self.neuron_pool,
                    };
                    subsystems[i].on_event(&ev, &mut ctx);
                }
            }
        }

        // --- phase 2: tick subsystems whose interval elapsed or that
        // were woken early ---
        for i in 0..n {
            let elapsed = now - self.last_ticks[i];
            if elapsed >= self.descriptors[i].min_interval || wake[i] {
                let dt_sub = if self.last_ticks[i] == 0.0 && now > 0.0 {
                    // First tick: integrate over the elapsed time
                    // since the kernel started (not since t=0
                    // forever — clamp to the advance dt so a late
                    // first registration does not get a huge step).
                    elapsed.min(dt)
                } else {
                    elapsed
                };
                let mut ctx = KernelContext {
                    bus: &mut self.bus,
                    region_id: self.descriptors[i].region_id,
                    time: now,
                    neuromod_fields: &mut self.neuromod_fields,
                    region_gains: &mut self.region_gains,
                    neuron_pool: &mut self.neuron_pool,
                };
                subsystems[i].tick(&mut ctx, dt_sub);
                self.last_ticks[i] = now;
            }
        }
    }
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::event_bus::{
        Chemical, EventPayload, NeuromodMsg, SpikeMsg, PRIORITY_NEUROMOD, PRIORITY_SPIKE,
    };

    /// A counting subsystem for the advance-loop tests. Records how
    /// many times it was ticked and how many events it saw.
    struct CountingSubsystem {
        descriptor: SubsystemDescriptor,
        ticks: usize,
        events_seen: usize,
        last_dt: f64,
    }

    impl CountingSubsystem {
        fn new(name: &'static str, min_interval: f64, event_mask: EventPriority, region_id: u16) -> Self {
            CountingSubsystem {
                descriptor: SubsystemDescriptor { name, min_interval, event_mask, region_id },
                ticks: 0,
                events_seen: 0,
                last_dt: 0.0,
            }
        }
    }

    impl Subsystem for CountingSubsystem {
        fn init(&mut self, _ctx: &mut KernelContext) {}
        fn tick(&mut self, _ctx: &mut KernelContext, dt: f64) {
            self.ticks += 1;
            self.last_dt = dt;
        }
        fn on_event(&mut self, _ev: &Event, _ctx: &mut KernelContext) {
            self.events_seen += 1;
        }
        fn cleanup(&mut self, _ctx: &mut KernelContext) {}
        fn descriptor(&self) -> &SubsystemDescriptor {
            &self.descriptor
        }
    }

    #[test]
    fn advance_ten_seconds_no_subsystems() {
        let mut kernel = Kernel::new();
        let mut subs: [&mut dyn Subsystem; 0] = [];
        // 0.5 is exact in binary floating-point, so 20 x 0.5 == 10.0
        // exactly (0.1 and 0.05 are not exact and accumulate error).
        for _ in 0..20 {
            kernel.advance(0.5, &mut subs);
        }
        assert_eq!(kernel.time, 10.0);
        assert_eq!(kernel.pending_count(), 0);
    }

    #[test]
    fn min_interval_is_respected() {
        let mut kernel = Kernel::new();
        kernel.register(SubsystemDescriptor {
            name: "fast",
            min_interval: 0.25,
            event_mask: MASK_NONE,
            region_id: 0x01,
        });
        kernel.register(SubsystemDescriptor {
            name: "slow",
            min_interval: 0.5,
            event_mask: MASK_NONE,
            region_id: 0x02,
        });
        let mut fast = CountingSubsystem::new("fast", 0.25, MASK_NONE, 0x01);
        let mut slow = CountingSubsystem::new("slow", 0.5, MASK_NONE, 0x02);
        // 2.0s of fake time in exact 0.25s steps (0.25 and 0.5 are
        // exact in binary floating-point, so the tick counts are
        // exact). The subs borrow is scoped so it ends before the
        // asserts read the counters.
        {
            let mut subs: [&mut dyn Subsystem; 2] = [&mut fast, &mut slow];
            for _ in 0..8 {
                kernel.advance(0.25, &mut subs);
            }
        }
        assert_eq!(kernel.time, 2.0);
        // fast (0.25s): ticks at 0.25,0.5,...,2.0 -> 8 ticks.
        // slow (0.5s): ticks at 0.5,1.0,1.5,2.0 -> 4 ticks.
        assert_eq!(fast.ticks, 8);
        assert_eq!(slow.ticks, 4);
    }

    #[test]
    fn event_mask_wakes_early() {
        let mut kernel = Kernel::new();
        kernel.register(SubsystemDescriptor {
            name: "limbic-like",
            min_interval: 0.2,
            event_mask: MASK_NEUROMOD,
            region_id: 0x02,
        });
        let mut limbic = CountingSubsystem::new("limbic-like", 0.2, MASK_NEUROMOD, 0x02);
        // Advance 0.05s: no tick yet (min_interval 0.2 not elapsed).
        // Fresh subs borrow per advance call so asserts can read the
        // counters between calls.
        kernel.advance(0.05, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(limbic.ticks, 0);
        // Post a neuromod event due now: it must wake the subsystem
        // early even though min_interval has not elapsed.
        kernel.post(Event::new(
            kernel.time,
            PRIORITY_NEUROMOD,
            region::PFC,
            region::LIMBIC,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Serotonin,
                concentration: 0.8,
                decay_tau: 2.0,
            }),
        ));
        kernel.advance(0.01, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(limbic.events_seen, 1);
        assert_eq!(limbic.ticks, 1, "neuromod event in mask wakes early");
        // A spike event (not in the mask) must NOT wake it early.
        kernel.post(Event::new(
            kernel.time,
            PRIORITY_SPIKE,
            region::PFC,
            region::LIMBIC,
            EventPayload::Spike(SpikeMsg { src_neuron: 0, dst_neuron: 1, weight: 0.5, delay_ms: 0.0 }),
        ));
        kernel.advance(0.01, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(limbic.events_seen, 2);
        assert_eq!(limbic.ticks, 1, "spike not in mask does not wake early");
    }

    #[test]
    fn broadcast_reaches_all_subsystems() {
        let mut kernel = Kernel::new();
        kernel.register(SubsystemDescriptor { name: "a", min_interval: 100.0, event_mask: MASK_NONE, region_id: 0x01 });
        kernel.register(SubsystemDescriptor { name: "b", min_interval: 100.0, event_mask: MASK_NONE, region_id: 0x02 });
        let mut a = CountingSubsystem::new("a", 100.0, MASK_NONE, 0x01);
        let mut b = CountingSubsystem::new("b", 100.0, MASK_NONE, 0x02);
        kernel.post(Event::broadcast(
            0.0,
            region::PFC,
            EventPayload::Record(crate::kernel::event_bus::RecordMsg { region: 1, channel: 2 }),
        ));
        kernel.advance(0.01, &mut [&mut a as &mut dyn Subsystem, &mut b as &mut dyn Subsystem]);
        assert_eq!(a.events_seen, 1);
        assert_eq!(b.events_seen, 1);
        // Targeted events only reach their region.
        kernel.post(Event::new(
            kernel.time,
            PRIORITY_SPIKE,
            region::PFC,
            0x01,
            EventPayload::Spike(SpikeMsg { src_neuron: 0, dst_neuron: 1, weight: 0.5, delay_ms: 0.0 }),
        ));
        kernel.advance(0.01, &mut [&mut a as &mut dyn Subsystem, &mut b as &mut dyn Subsystem]);
        assert_eq!(a.events_seen, 2);
        assert_eq!(b.events_seen, 1);
    }

    /// Frame reward: on-time frames post a +0.1 spike each, and
    /// LIMBIC turns them into a small dopamine tick.
    #[test]
    fn frame_reward_on_time_posts_plus_point_one() {
        let mut kernel = Kernel::new();
        kernel.register(crate::kernel::limbic::LIMBIC_DESCRIPTOR);
        let mut limbic = crate::kernel::limbic::LimbicSys::new();
        for _ in 0..3 {
            kernel.note_frame_delivery(0.0166, region::GRENDLE_RENDERER);
        }
        kernel.advance(0.05, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(kernel.frames_on_time, 3);
        assert_eq!(kernel.frames_dropped, 0);
        let frame_spikes: Vec<&Event> = kernel
            .bus
            .broadcast_log()
            .iter()
            .filter(|e| {
                matches!(&e.payload, EventPayload::Spike(m) if m.src_neuron == FRAME_DELIVERY_NEURON)
            })
            .collect();
        assert_eq!(frame_spikes.len(), 3);
        assert!(frame_spikes.iter().all(|e| matches!(
            &e.payload,
            EventPayload::Spike(m) if (m.weight - FRAME_ON_TIME_WEIGHT).abs() < 1e-6
        )));
        assert!(limbic.state.reward_phasic > 0.0);
    }

    /// Frame reward: a late frame posts a -0.05 punishment spike,
    /// and LIMBIC's reward dips.
    #[test]
    fn frame_reward_dropped_posts_minus_point_zero_five() {
        let mut kernel = Kernel::new();
        kernel.register(crate::kernel::limbic::LIMBIC_DESCRIPTOR);
        let mut limbic = crate::kernel::limbic::LimbicSys::new();
        limbic.state.reward_phasic = 0.5;
        kernel.note_frame_delivery(0.05, region::GRENDLE_RENDERER);
        kernel.advance(0.05, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(kernel.frames_on_time, 0);
        assert_eq!(kernel.frames_dropped, 1);
        let frame_spikes: Vec<&Event> = kernel
            .bus
            .broadcast_log()
            .iter()
            .filter(|e| {
                matches!(&e.payload, EventPayload::Spike(m) if m.src_neuron == FRAME_DELIVERY_NEURON)
            })
            .collect();
        assert_eq!(frame_spikes.len(), 1);
        assert!(matches!(
            &frame_spikes[0].payload,
            EventPayload::Spike(m) if (m.weight - FRAME_DROPPED_WEIGHT).abs() < 1e-6
        ));
        assert!(limbic.state.reward_phasic < 0.5);
        assert!(limbic.state.reward_phasic > 0.4);
    }

    /// Frame reward: no frame at all for over an interval posts one
    /// stall punishment per interval, not one per tick.
    #[test]
    fn stall_posts_punishment_without_deliveries() {
        let mut kernel = Kernel::new();
        kernel.register(crate::kernel::limbic::LIMBIC_DESCRIPTOR);
        let mut limbic = crate::kernel::limbic::LimbicSys::new();
        kernel.note_frame_delivery(0.0166, region::GRENDLE_RENDERER);
        kernel.advance(0.05, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(kernel.frames_on_time, 1);
        assert_eq!(kernel.frames_dropped, 0);
        // 0.05 s with no frame: a stall punishment.
        kernel.advance(0.05, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(kernel.frames_dropped, 1);
        // 0.01 s later: still inside the penalty interval, no more.
        kernel.advance(0.01, &mut [&mut limbic as &mut dyn Subsystem]);
        assert_eq!(kernel.frames_dropped, 1);
    }

    /// Frame spikes reach PFC inside the crash window and move its
    /// attention weight: three on-time frames = +0.005 each.
    #[test]
    fn frame_spikes_reach_pfc_in_window() {
        let mut kernel = Kernel::new();
        kernel.register(crate::kernel::pfc::PFC_DESCRIPTOR);
        kernel.register(crate::kernel::limbic::LIMBIC_DESCRIPTOR);
        let mut pfc = crate::kernel::pfc::PfcSys::new();
        let mut limbic = crate::kernel::limbic::LimbicSys::new();
        // A crash marker (norepinephrine from CRASH.sys) opens the
        // STDP window.
        kernel.post(Event::new(
            0.0,
            PRIORITY_NEUROMOD,
            region::CRASH,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Norepinephrine,
                concentration: 1.0,
                decay_tau: 5.0,
            }),
        ));
        for _ in 0..3 {
            kernel.note_frame_delivery(0.0166, region::GRENDLE_RENDERER);
        }
        kernel.advance(
            0.05,
            &mut [&mut pfc as &mut dyn Subsystem, &mut limbic as &mut dyn Subsystem],
        );
        let w = pfc.attention_weight(region::GRENDLE_RENDERER);
        assert!((w - 0.315).abs() < 1e-6, "three on-time frames: {}", w);
    }
}
