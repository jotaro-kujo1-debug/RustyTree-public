//! kernel/event_bus.rs — the brain's async event bus.
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The Norn brain is the adaptive layer inside the
//! NT subsystem, and the event bus is the substrate that lets the Norn's
//! subsystems (PFC, LIMBIC, Sync, Memory) communicate. A real NT syscall
//! is blocking, but a brain can't work that way — LIMBIC at 5 Hz can't
//! block PFC at 100 Hz waiting for a dopamine concentration to integrate.
//! So the "syscall" is a post to a priority queue. Subsystems get NO
//! return values. They post events and read state on their next tick.
//! The "return" is: the effect is visible on the target region's next
//! tick — exactly how neurons work (no ACK when a synapse fires, just
//! the postsynaptic potential on the next integration step).
//!
//! CONCRETE SPEC (user, 2026-12-01): Event { fire_time, priority
//! (0=spike, 1=neuromod, 2=attention, 3=inhibit), src, dst (0xFFFF =
//! broadcast), payload }. EventBus { queue: BinaryHeap<Reverse<Event>>
//! (min-heap on fire_time), broadcast_log: Vec<Event> }. post(),
//! drain_due(now), pending_count().
//!
//! Std-only, no dependencies. Ordering ignores the payload: two events
//! due at the same time with the same priority are ordered by
//! (fire_time, priority, src, dst); the payload does not affect
//! delivery order.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::cmp::Reverse;

use super::time::region;

// ------------------------------------------------------------------ priorities

/// Priority 0 — spike (urgent). A spike fires now and must be handled
/// before anything slower.
pub const PRIORITY_SPIKE: u8 = 0;
/// Priority 1 — neuromodulator (slow). Hormonal / chemical signals.
pub const PRIORITY_NEUROMOD: u8 = 1;
/// Priority 2 — attention. Gain / routing signals.
pub const PRIORITY_ATTENTION: u8 = 2;
/// Priority 3 — inhibit. Suppression signals (slowest).
pub const PRIORITY_INHIBIT: u8 = 3;

/// Broadcast destination: an event addressed to every subsystem.
pub const BROADCAST: u16 = 0xFFFF;

// ------------------------------------------------------------------ chemicals

/// Neuromodulator chemicals. One slot per chemical in the kernel's
/// neuromodulator fields ([f32; 6]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chemical {
    Dopamine = 0,
    Serotonin = 1,
    Acetylcholine = 2,
    Norepinephrine = 3,
    Gaba = 4,
    Glutamate = 5,
}

impl Chemical {
    /// Index into the kernel's neuromodulator fields ([f32; 6]).
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Plasticity rule for a Connect event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlasticityRule {
    Static,
    Stdp,
    Homeostatic,
    None,
}

// ------------------------------------------------------------------ messages

/// A spike from one neuron to another.
#[derive(Debug, Clone, PartialEq)]
pub struct SpikeMsg {
    pub src_neuron: u32,
    pub dst_neuron: u32,
    pub weight: f32,
    pub delay_ms: f32,
}

/// A neuromodulator release into a region.
#[derive(Debug, Clone, PartialEq)]
pub struct NeuromodMsg {
    pub chemical: Chemical,
    /// Concentration 0..=1.
    pub concentration: f32,
    /// Decay time constant in seconds.
    pub decay_tau: f32,
}

/// An attention / gain signal for a region.
#[derive(Debug, Clone, PartialEq)]
pub struct AttentionMsg {
    pub target_region: u16,
    /// Gain 0..=2 (multiplicative on the region's output).
    pub gain: f32,
}

/// An inhibitory signal for a region.
#[derive(Debug, Clone, PartialEq)]
pub struct InhibitMsg {
    pub target_region: u16,
    /// Strength 0..=1.
    pub strength: f32,
}

/// A request to connect two regions with a plasticity rule.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectMsg {
    pub from: u16,
    pub to: u16,
    pub rule: PlasticityRule,
    pub base_weight: f32,
}

/// A record of activity in a region/channel (for the verifier and
/// for subsystems that learn from recorded activity).
#[derive(Debug, Clone, PartialEq)]
pub struct RecordMsg {
    pub region: u16,
    pub channel: u16,
}

/// The payload of an event on the bus.
#[derive(Debug, Clone, PartialEq)]
pub enum EventPayload {
    Spike(SpikeMsg),
    Neuromodulate(NeuromodMsg),
    Attention(AttentionMsg),
    Inhibit(InhibitMsg),
    Connect(ConnectMsg),
    Record(RecordMsg),
}

impl EventPayload {
    /// The priority this payload type normally travels at.
    pub fn default_priority(&self) -> u8 {
        match self {
            EventPayload::Spike(_) => PRIORITY_SPIKE,
            EventPayload::Neuromodulate(_) => PRIORITY_NEUROMOD,
            EventPayload::Attention(_) => PRIORITY_ATTENTION,
            EventPayload::Inhibit(_) => PRIORITY_INHIBIT,
            EventPayload::Connect(_) => PRIORITY_SPIKE,
            EventPayload::Record(_) => PRIORITY_ATTENTION,
        }
    }
}

// ------------------------------------------------------------------ event

/// One event on the bus.
///
/// Ordering (for the min-heap) is by (fire_time, priority, src, dst).
/// The payload does NOT affect ordering: two events due at the same
/// time with the same priority are delivered in src/dst order.
/// `fire_time` uses total_cmp, so NaN sorts deterministically (NaN is
/// greater than every finite value); a NaN fire_time never fires before
/// a finite one.
#[derive(Debug, Clone)]
pub struct Event {
    /// Absolute time this event fires (seconds, kernel clock).
    pub fire_time: f64,
    /// Priority 0..=3 (0 = spike/urgent, 3 = inhibit/slowest).
    pub priority: u8,
    /// Region id of the sender.
    pub src: u16,
    /// Region id of the target; 0xFFFF = broadcast to all subsystems.
    pub dst: u16,
    pub payload: EventPayload,
}

impl Event {
    pub fn new(fire_time: f64, priority: u8, src: u16, dst: u16, payload: EventPayload) -> Self {
        Event { fire_time, priority, src, dst, payload }
    }

    /// Convenience: a broadcast event at `now` with the payload's
    /// default priority.
    pub fn broadcast(now: f64, src: u16, payload: EventPayload) -> Self {
        let priority = payload.default_priority();
        Event::new(now, priority, src, BROADCAST, payload)
    }
}

impl PartialEq for Event {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Event {}

impl PartialOrd for Event {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Event {
    fn cmp(&self, other: &Self) -> Ordering {
        self.fire_time
            .total_cmp(&other.fire_time)
            .then_with(|| self.priority.cmp(&other.priority))
            .then_with(|| self.src.cmp(&other.src))
            .then_with(|| self.dst.cmp(&other.dst))
    }
}

// ------------------------------------------------------------------ bus

/// The brain's async event bus.
///
/// A min-heap on fire_time (via BinaryHeap<Reverse<Event>>): the
/// earliest event is always on top, and among events due at the same
/// time the lowest priority number (most urgent) comes first.
/// `broadcast_log` records every event `drain_due` delivers, in
/// delivery order — the introspection log the verifier reads.
#[derive(Debug)]
pub struct EventBus {
    queue: BinaryHeap<Reverse<Event>>,
    broadcast_log: Vec<Event>,
    /// Events refused by the reward boundary (dopamine posted by a
    /// region other than LIMBIC). Counted so the verifier can see attempts.
    dropped_unauthorized: usize,
}

impl EventBus {
    pub fn new() -> Self {
        EventBus {
            queue: BinaryHeap::new(),
            broadcast_log: Vec::new(),
            dropped_unauthorized: 0,
        }
    }

    /// Post an event. No return value for the sender — the sender
    /// does not wait; the event fires when the kernel's advance loop
    /// drains it. Returns true when the event was accepted.
    ///
    /// REWARD BOUNDARY: only LIMBIC may post dopamine. Subsystem
    /// contexts stamp the source from the scheduler-owned region id,
    /// so a subsystem cannot impersonate LIMBIC in its event.
    /// Unauthorized events are dropped, counted, and reported false.
    pub fn post(&mut self, event: Event) -> bool {
        if matches!(&event.payload,
            EventPayload::Neuromodulate(m) if m.chemical == Chemical::Dopamine)
            && event.src != region::LIMBIC
        {
            self.dropped_unauthorized += 1;
            return false;
        }
        self.queue.push(Reverse(event));
        true
    }

    /// Events refused by the reward boundary since this bus was made.
    pub fn dropped_unauthorized(&self) -> usize {
        self.dropped_unauthorized
    }

    /// Drain all events due at or before `now`, in priority order
    /// (earliest fire_time first, then lowest priority number).
    /// Every drained event is appended to `broadcast_log`.
    pub fn drain_due(&mut self, now: f64) -> Vec<Event> {
        let mut out = Vec::new();
        while let Some(Reverse(ev)) = self.queue.peek() {
            if ev.fire_time > now {
                break;
            }
            let Reverse(ev) = self.queue.pop().unwrap();
            self.broadcast_log.push(ev.clone());
            out.push(ev);
        }
        out
    }

    /// Number of events still queued (not yet due or not yet drained).
    pub fn pending_count(&self) -> usize {
        self.queue.len()
    }

    /// The introspection log: every event drain_due has delivered, in
    /// delivery order. The verifier reads this.
    pub fn broadcast_log(&self) -> &[Event] {
        &self.broadcast_log
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spike_event(fire_time: f64, priority: u8, src: u16, dst: u16) -> Event {
        Event::new(
            fire_time,
            priority,
            src,
            dst,
            EventPayload::Spike(SpikeMsg { src_neuron: 1, dst_neuron: 2, weight: 0.5, delay_ms: 1.0 }),
        )
    }

    /// REWARD BOUNDARY: only LIMBIC may post dopamine.
    #[test]
    fn user_mode_dopamine_post_is_dropped_and_counted() {
        let mut bus = EventBus::new();
        let dopamine = Event::new(
            0.0,
            PRIORITY_NEUROMOD,
            super::super::time::region::GRENDLE_RENDERER,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Dopamine,
                concentration: 1.0,
                decay_tau: 2.0,
            }),
        );
        assert!(!bus.post(dopamine));
        assert_eq!(bus.pending_count(), 0);
        assert_eq!(bus.dropped_unauthorized(), 1);
        // A kill spike from the same region is fine — spikes are how
        // the renderer reports what it did. Only dopamine is gated.
        assert!(bus.post(spike_event(0.0, PRIORITY_SPIKE, 0x8001, 0x02)));
        assert_eq!(bus.pending_count(), 1);
        assert_eq!(bus.dropped_unauthorized(), 1);
        // Dopamine from any other region, including a kernel region,
        // is refused.
        let pfc_dopamine = Event::new(
            0.0,
            PRIORITY_NEUROMOD,
            super::super::time::region::PFC,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Dopamine,
                concentration: 1.0,
                decay_tau: 2.0,
            }),
        );
        assert!(!bus.post(pfc_dopamine));
        assert_eq!(bus.dropped_unauthorized(), 2);
        // LIMBIC dopamine passes.
        let limbic_dopamine = Event::new(
            0.0,
            PRIORITY_NEUROMOD,
            super::super::time::region::LIMBIC,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Dopamine,
                concentration: 1.0,
                decay_tau: 2.0,
            }),
        );
        assert!(bus.post(limbic_dopamine));
        assert_eq!(bus.pending_count(), 2);
    }

    #[test]
    fn post_and_drain_due_in_fire_time_order() {
        let mut bus = EventBus::new();
        bus.post(spike_event(2.0, PRIORITY_SPIKE, 1, 2));
        bus.post(spike_event(0.5, PRIORITY_SPIKE, 1, 2));
        bus.post(spike_event(1.0, PRIORITY_SPIKE, 1, 2));
        assert_eq!(bus.pending_count(), 3);
        let due = bus.drain_due(1.0);
        assert_eq!(due.len(), 2);
        assert_eq!(due[0].fire_time, 0.5);
        assert_eq!(due[1].fire_time, 1.0);
        assert_eq!(bus.pending_count(), 1);
        // Future event is not drained early.
        let due2 = bus.drain_due(1.5);
        assert_eq!(due2.len(), 0);
        let due3 = bus.drain_due(2.0);
        assert_eq!(due3.len(), 1);
        assert_eq!(bus.pending_count(), 0);
    }

    #[test]
    fn same_fire_time_lowest_priority_first() {
        let mut bus = EventBus::new();
        bus.post(spike_event(1.0, PRIORITY_INHIBIT, 1, 2));
        bus.post(spike_event(1.0, PRIORITY_SPIKE, 1, 2));
        bus.post(spike_event(1.0, PRIORITY_NEUROMOD, 1, 2));
        let due = bus.drain_due(1.0);
        assert_eq!(due.len(), 3);
        assert_eq!(due[0].priority, PRIORITY_SPIKE);
        assert_eq!(due[1].priority, PRIORITY_NEUROMOD);
        assert_eq!(due[2].priority, PRIORITY_INHIBIT);
    }

    #[test]
    fn drain_due_logs_to_broadcast_log() {
        let mut bus = EventBus::new();
        bus.post(spike_event(0.0, PRIORITY_SPIKE, 1, BROADCAST));
        bus.post(spike_event(0.0, PRIORITY_SPIKE, 1, 2));
        let due = bus.drain_due(0.0);
        assert_eq!(due.len(), 2);
        assert_eq!(bus.broadcast_log().len(), 2);
    }

    #[test]
    fn event_ordering_ignores_payload() {
        let a = spike_event(1.0, PRIORITY_SPIKE, 1, 2);
        let b = Event::new(
            1.0,
            PRIORITY_SPIKE,
            1,
            2,
            EventPayload::Record(RecordMsg { region: 3, channel: 4 }),
        );
        assert_eq!(a.cmp(&b), Ordering::Equal);
    }
}
