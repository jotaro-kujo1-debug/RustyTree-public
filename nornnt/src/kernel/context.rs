//! kernel/context.rs — what a subsystem sees.
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The Norn brain is the adaptive layer inside the
//! NT subsystem, and the KernelContext is the narrow window each subsystem
//! gets into the kernel. A subsystem never touches another subsystem's
//! state directly; it posts events, reads the chemical fields, reads a
//! region's gain, and uses the shared neuron pool — all through this
//! context. `ctx.post(ev)` is THE ONLY WAY to talk to another region.
//! The kernel stamps each post with the subsystem's registered region id.
//!
//! CONCRETE SPEC (user, 2026-12-01): KernelContext { bus, time,
//! neuromod_fields [f32; 6] (one slot per Chemical), region_gains
//! Vec<f32> (indexed by region_id), neuron_pool }. post(ev) is the only
//! way to talk to another region. read_neuromod(chem),
//! region_gain(region).
//!
//! Std-only, no dependencies.

use super::event_bus::{Chemical, Event, EventBus};

/// The kernel's shared neuron pool.
///
/// Minimal for Step 1: a flat array of activations (0.0..=1.0), one
/// per neuron. Subsystems allocate a contiguous block and then read /
/// stimulate individual neurons. This is NOT the per-Norn BrainState
/// (each Norn has its own brain with cells + dendrites + SVRules);
/// it is the shared pool the kernel's own subsystems (PFC, LIMBIC,
/// THAL, ...) allocate from. Full LIF / Hodgkin-Huxley neuron models
/// are a later refinement — the pool interface (allocate / read /
/// stimulate) does not change when the model behind it does.
#[derive(Debug, Clone)]
pub struct NeuronPool {
    activations: Vec<f32>,
}

impl NeuronPool {
    pub fn new() -> Self {
        NeuronPool { activations: Vec::new() }
    }

    /// Allocate `n` neurons, returning the base index of the block.
    pub fn allocate(&mut self, n: usize) -> u32 {
        let base = self.activations.len() as u32;
        self.activations.resize(base as usize + n, 0.0);
        base
    }

    /// Read one neuron's activation (0.0 outside the pool).
    pub fn read(&self, idx: u32) -> f32 {
        self.activations.get(idx as usize).copied().unwrap_or(0.0)
    }

    /// Stimulate one neuron (clamped to 0.0..=1.0).
    pub fn stimulate(&mut self, idx: u32, value: f32) {
        if let Some(a) = self.activations.get_mut(idx as usize) {
            *a = value.clamp(0.0, 1.0);
        }
    }

    /// Mean activation over the whole pool (0.0 when empty).
    pub fn mean(&self) -> f32 {
        if self.activations.is_empty() {
            return 0.0;
        }
        self.activations.iter().sum::<f32>() / self.activations.len() as f32
    }

    pub fn len(&self) -> usize {
        self.activations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.activations.is_empty()
    }
}

impl Default for NeuronPool {
    fn default() -> Self {
        Self::new()
    }
}

/// What a subsystem sees of the kernel.
///
/// A subsystem gets this context on init, on every tick, and on every
/// event. It does NOT get the kernel itself, and it does NOT get any
/// other subsystem. Everything it can do goes through here:
/// - `post(ev)` — send an event to another region (the ONLY way to
///   talk to another region).
/// - `read_neuromod(chem)` — read the current concentration of a
///   chemical in the shared fields.
/// - `region_gain(region)` — read a region's output gain.
/// - `neuron_pool` — allocate / read / stimulate shared neurons.
/// - `time` — the kernel clock (seconds).
pub struct KernelContext<'a> {
    /// The event bus. `post` is the only way to reach another region.
    pub(crate) bus: &'a mut EventBus,
    /// Identity assigned by the kernel, never supplied by a subsystem.
    pub(crate) region_id: u16,
    /// Kernel clock in seconds.
    pub time: f64,
    /// One concentration slot per Chemical (index = Chemical::index()).
    pub neuromod_fields: &'a mut [f32; 6],
    /// Output gain per region, indexed by region_id. Missing entries
    /// read as 1.0 (no gain change).
    pub region_gains: &'a mut Vec<f32>,
    /// The kernel's shared neuron pool.
    pub neuron_pool: &'a mut NeuronPool,
}

impl<'a> KernelContext<'a> {
    /// Post an event to the bus. The kernel supplies the source region;
    /// the event's caller-provided `src` is ignored.
    pub fn post(&mut self, mut event: Event) -> bool {
        event.src = self.region_id;
        self.bus.post(event)
    }

    /// Read the current concentration of a chemical (0.0..=1.0).
    pub fn read_neuromod(&self, chem: Chemical) -> f32 {
        self.neuromod_fields[chem.index()]
    }

    /// Read a region's output gain (1.0 when the region has no entry).
    pub fn region_gain(&self, region: u16) -> f32 {
        self.region_gains.get(region as usize).copied().unwrap_or(1.0)
    }

    /// Set a region's output gain.
    pub fn set_region_gain(&mut self, region: u16, gain: f32) {
        let idx = region as usize;
        if self.region_gains.len() <= idx {
            self.region_gains.resize(idx + 1, 1.0);
        }
        self.region_gains[idx] = gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::event_bus::{
        EventPayload, NeuromodMsg, SpikeMsg, BROADCAST, PRIORITY_NEUROMOD,
        PRIORITY_SPIKE,
    };
    use crate::kernel::time::region;

    #[test]
    fn context_post_reaches_bus() {
        let mut bus = EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = vec![1.0f32; 4];
        let mut pool = NeuronPool::new();
        let mut ctx = KernelContext {
            bus: &mut bus,
            region_id: region::PFC,
            time: 1.5,
            neuromod_fields: &mut fields,
            region_gains: &mut gains,
            neuron_pool: &mut pool,
        };
        ctx.post(Event::new(
            1.5,
            PRIORITY_SPIKE,
            1,
            BROADCAST,
            EventPayload::Spike(SpikeMsg { src_neuron: 0, dst_neuron: 1, weight: 1.0, delay_ms: 0.0 }),
        ));
        assert_eq!(ctx.bus.pending_count(), 1);
        assert_eq!(ctx.time, 1.5);
    }

    #[test]
    fn read_neuromod_and_region_gain() {
        let mut bus = EventBus::new();
        let mut fields = [0.0f32; 6];
        fields[Chemical::Dopamine.index()] = 0.7;
        let mut gains = vec![1.0f32; 4];
        let mut pool = NeuronPool::new();
        let ctx = KernelContext {
            bus: &mut bus,
            region_id: region::PFC,
            time: 0.0,
            neuromod_fields: &mut fields,
            region_gains: &mut gains,
            neuron_pool: &mut pool,
        };
        assert_eq!(ctx.read_neuromod(Chemical::Dopamine), 0.7);
        assert_eq!(ctx.read_neuromod(Chemical::Serotonin), 0.0);
        assert_eq!(ctx.region_gain(2), 1.0);
        assert_eq!(ctx.region_gain(99), 1.0);
    }

    #[test]
    fn subsystem_cannot_spoof_limbic_dopamine_source() {
        let mut bus = EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = NeuronPool::new();
        let mut ctx = KernelContext {
            bus: &mut bus,
            region_id: region::GRENDLE_RENDERER,
            time: 0.0,
            neuromod_fields: &mut fields,
            region_gains: &mut gains,
            neuron_pool: &mut pool,
        };
        let event = Event::new(
            0.0,
            PRIORITY_NEUROMOD,
            region::LIMBIC,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Dopamine,
                concentration: 1.0,
                decay_tau: 2.0,
            }),
        );

        assert!(!ctx.post(event));
        assert_eq!(ctx.bus.pending_count(), 0);
        assert_eq!(ctx.bus.dropped_unauthorized(), 1);
    }

    #[test]
    fn neuron_pool_allocate_read_stimulate() {
        let mut pool = NeuronPool::new();
        let base = pool.allocate(4);
        assert_eq!(base, 0);
        assert_eq!(pool.len(), 4);
        assert_eq!(pool.read(0), 0.0);
        pool.stimulate(1, 0.8);
        assert_eq!(pool.read(1), 0.8);
        pool.stimulate(1, 5.0);
        assert_eq!(pool.read(1), 1.0);
        assert_eq!(pool.read(999), 0.0);
        assert_eq!(pool.mean(), 0.25);
    }
}
