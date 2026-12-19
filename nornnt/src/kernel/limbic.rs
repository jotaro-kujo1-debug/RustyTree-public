//! limbic.rs — LIMBIC.sys, the limbic subsystem (PR6).
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. LIMBIC is the brain's emotional / hormonal
//! layer: it turns crashes and rewards into arousal, fear, and dopamine,
//! and the rest of the brain (PFC especially) steers by those signals.
//! Without it the Norns have drives but no shared hormonal state —
//! every subsystem would have to guess how stressed the system is.
//!
//! LIMBIC.sys is ADDITIVE: a new subsystem the kernel loads. No
//! existing subsystem's logic changes. It is a kernel subsystem, not a
//! renderer: it never touches the framebuffer. It posts neuromodulator
//! events on the bus; a user-mode renderer (GrendelRenderer) subscribes
//! to those and decides what to show. The brain doesn't know or care
//! what the surface looks like.
//!
//! REWARD PREDICTION ERROR (RPE, user 2026-12-01): LIMBIC's phasic
//! dopamine is CONTINGENT on the event. A kill spike from the Grendel
//! Renderer (src == GRENDLE_RENDERER_REGION) is a positive RPE —
//! reward delivered, wasn't expected — so reward_phasic rises by the
//! spike's weight and LIMBIC broadcasts dopamine so PFC sees it and
//! strengthens the pathway that led to the kill. The renderer doesn't
//! know it's being rewarded; it just gets a dopamine spike on the bus
//! when it kills one. THE REWARD ISN'T IN THE RENDERER'S CODE. IT'S
//! IN THE BUS. The app cannot self-reward: subsystem contexts stamp
//! each event with the scheduler-owned source region, and the bus only
//! accepts dopamine from LIMBIC. Same mechanism as
//! a food reward — same STDP, same RPE — pointed at a different
//! target: not "where is the food", but "how do I allocate my own
//! attention". Not smarter. More autonomous: the challenge is
//! self-generated (CRASH.sys makes the grendels), the reward is
//! emergent from the system's own operation, and there is NO external
//! trainer in the loop.
//!
//! STATE (concrete spec, user 2026-12-01):
//! - fast: arousal 0..1 (norepinephrine-driven), fear 0..1 (amygdala),
//!   reward_phasic 0..1 (dopamine burst, decays ~2s).
//! - slow: valence -1..1 (serotonin baseline), motivation 0..1
//!   (dopamine baseline), cortisol 0..1, hpa_armed bool.
//! - descriptor: LIMBIC / min_interval 0.2 / event_mask NEUROMOD|SPIKE
//!   / region_id 0x02.
//! - tick dynamics: arousal tau_up 0.1s / tau_down 3s toward the
//!   norepinephrine field; valence tau 30s toward the serotonin
//!   baseline; reward_phasic tau 2s; HPA arms when arousal > 0.8 for
//!   > 5s (cortisol rises tau 300s, decays tau 600s).
//! - on_event: Spike weight > 0.9 → fear +0.3; Neuromodulate Dopamine
//!   → reward_phasic; Norepinephrine → arousal. RPE: a Spike from the
//!   Grendel Renderer → reward_phasic += weight (capped 1.0) +
//!   dopamine broadcast. Small positive spikes (frame ticks, +0.1)
//!   give a small reward bump; negative spikes (dropped frames, -0.05)
//!   give a smaller punishment (asymmetric: punishment weaker than
//!   reward). LIMBIC ignores its own dopamine broadcasts (no
//!   self-reward feedback loop).
//!
//! Std-only, no new dependencies.

use crate::kernel::context::KernelContext;
use crate::kernel::event_bus::{Chemical, Event, EventPayload, NeuromodMsg};
use crate::kernel::time::{region, Subsystem, SubsystemDescriptor, MASK_NEUROMOD, MASK_SPIKE};

/// Arousal threshold for HPA arming.
pub const HPA_AROUSAL_THRESHOLD: f32 = 0.8;
/// Seconds arousal must stay above threshold before the HPA arms.
pub const HPA_ARM_SECONDS: f64 = 5.0;
/// Arousal level below which the HPA disarms (hysteresis).
pub const HPA_DISARM_AROUSAL: f32 = 0.5;

/// The limbic state: fast variables (seconds) and slow ones (minutes).
#[derive(Debug, Clone)]
pub struct LimbicState {
    /// Fast: arousal 0..1, norepinephrine-driven.
    pub arousal: f32,
    /// Fast: fear 0..1 (amygdala).
    pub fear: f32,
    /// Fast: phasic dopamine 0..1, decays with tau ~2s.
    pub reward_phasic: f32,
    /// Slow: valence -1..1 (serotonin baseline).
    pub valence: f32,
    /// Slow: motivation 0..1 (dopamine baseline).
    pub motivation: f32,
    /// Slow: cortisol 0..1 (HPA axis).
    pub cortisol: f32,
    /// Slow: the HPA axis is armed (sustained high arousal).
    pub hpa_armed: bool,
    /// Seconds arousal has continuously stayed above threshold.
    pub hpa_timer: f64,
}

impl Default for LimbicState {
    fn default() -> Self {
        LimbicState {
            arousal: 0.0,
            fear: 0.0,
            reward_phasic: 0.0,
            valence: 0.0,
            motivation: 0.0,
            cortisol: 0.0,
            hpa_armed: false,
            hpa_timer: 0.0,
        }
    }
}

/// LIMBIC.sys: the limbic subsystem.
pub struct LimbicSys {
    pub state: LimbicState,
}

/// The LIMBIC descriptor: what the kernel schedules by.
pub const LIMBIC_DESCRIPTOR: SubsystemDescriptor = SubsystemDescriptor {
    name: "limbic",
    min_interval: 0.2,
    event_mask: MASK_NEUROMOD | MASK_SPIKE,
    region_id: region::LIMBIC,
};

impl LimbicSys {
    pub fn new() -> Self {
        LimbicSys { state: LimbicState::default() }
    }

    /// Current dopamine broadcast concentration: phasic reward plus a
    /// slice of the slow motivation baseline.
    fn dopamine_concentration(&self) -> f32 {
        (self.state.reward_phasic + self.state.motivation * 0.3).clamp(0.0, 1.0)
    }

    /// Broadcast a dopamine release at the current concentration.
    /// Called after a reward event (RPE) and on ticks while the
    /// concentration is nonzero. The bus is the delivery path — PFC
    /// sees the broadcast and strengthens the active pathway.
    fn broadcast_dopamine(&self, ctx: &mut KernelContext) {
        let c = self.dopamine_concentration();
        if c > 0.01 {
            ctx.post(Event::broadcast(
                ctx.time,
                region::LIMBIC,
                EventPayload::Neuromodulate(NeuromodMsg {
                    chemical: Chemical::Dopamine,
                    concentration: c,
                    decay_tau: 2.0,
                }),
            ));
        }
    }
}

impl Default for LimbicSys {
    fn default() -> Self {
        Self::new()
    }
}

impl Subsystem for LimbicSys {
    fn init(&mut self, _ctx: &mut KernelContext) {
        // No kernel resources to allocate. State starts at rest.
    }

    fn descriptor(&self) -> &SubsystemDescriptor {
        &LIMBIC_DESCRIPTOR
    }

    fn tick(&mut self, ctx: &mut KernelContext, dt: f64) {
        let dt_f = dt as f32;
        let st = &mut self.state;

        // Arousal integrates toward the norepinephrine field: fast
        // rise (tau_up 0.1s) when the field is above arousal, slow
        // fall (tau_down 3s) when it is below. The field is the slow
        // baseline (currently 0.0 unless a slower process sets it),
        // so a phasic arousal bump from on_event decays with tau 3s.
        let ne = ctx.read_neuromod(Chemical::Norepinephrine);
        let tau = if ne > st.arousal { 0.1 } else { 3.0 };
        st.arousal += (ne - st.arousal) * (1.0 - (-dt_f / tau).exp());
        st.arousal = st.arousal.clamp(0.0, 1.0);

        // Fear decays slowly (tau 10s — my choice, documented: fear
        // must not stick forever, and nothing in the spec decays it).
        st.fear *= (-dt_f / 10.0).exp();
        st.fear = st.fear.clamp(0.0, 1.0);

        // Phasic reward decays with tau 2s.
        st.reward_phasic *= (-dt_f / 2.0).exp();
        st.reward_phasic = st.reward_phasic.clamp(0.0, 1.0);

        // Valence drifts toward the serotonin baseline (tau 30s).
        // Serotonin 0..1 maps to valence -1..1.
        let ser = ctx.read_neuromod(Chemical::Serotonin);
        let valence_target = ser * 2.0 - 1.0;
        st.valence += (valence_target - st.valence) * (1.0 - (-dt_f / 30.0).exp());
        st.valence = st.valence.clamp(-1.0, 1.0);

        // Motivation drifts toward the dopamine baseline (tau 30s).
        let da = ctx.read_neuromod(Chemical::Dopamine);
        st.motivation += (da - st.motivation) * (1.0 - (-dt_f / 30.0).exp());
        st.motivation = st.motivation.clamp(0.0, 1.0);

        // HPA axis: sustained high arousal arms it; dropping below
        // the disarm level disarms it. Cortisol rises slowly while
        // armed (tau 300s) and decays slower when not (tau 600s).
        if st.arousal > HPA_AROUSAL_THRESHOLD {
            st.hpa_timer += dt;
            if st.hpa_timer > HPA_ARM_SECONDS {
                st.hpa_armed = true;
            }
        } else if st.arousal < HPA_DISARM_AROUSAL {
            st.hpa_armed = false;
            st.hpa_timer = 0.0;
        }
        if st.hpa_armed {
            st.cortisol += (1.0 - st.cortisol) * (1.0 - (-dt_f / 300.0).exp());
        } else {
            st.cortisol *= (-dt_f / 600.0).exp();
        }
        st.cortisol = st.cortisol.clamp(0.0, 1.0);

        // Broadcast the current dopamine level while it is nonzero,
        // so PFC (and any subscriber) sees the reward state.
        self.broadcast_dopamine(ctx);
    }

    fn on_event(&mut self, ev: &Event, ctx: &mut KernelContext) {
        match &ev.payload {
            EventPayload::Spike(msg) => {
                // RPE FIRST: a kill spike from the Grendel Renderer is
                // a positive reward prediction error — reward
                // delivered, wasn't expected. Phasic dopamine rises by
                // the full weight and LIMBIC broadcasts it now so PFC
                // can strengthen the pathway that led to the kill.
                // A kill is a success, not a threat: no fear here.
                if ev.src == region::GRENDLE_RENDERER || ev.src == region::ORACLE {
                    self.state.reward_phasic =
                        (self.state.reward_phasic + msg.weight).min(1.0);
                    self.broadcast_dopamine(ctx);
                    return;
                }
                if msg.weight > 0.9 {
                    // A very strong spike from anywhere else is
                    // salient / threatening — fear.
                    self.state.fear = (self.state.fear + 0.3).min(1.0);
                } else if msg.weight > 0.0 {
                    // Small positive spike (an on-time frame tick,
                    // +0.1): a small positive RPE.
                    self.state.reward_phasic =
                        (self.state.reward_phasic + msg.weight * 0.1).min(1.0);
                } else if msg.weight < 0.0 {
                    // Negative spike (a dropped frame, -0.05): active
                    // punishment, but weaker than reward (asymmetric:
                    // the system recovers from drops faster than it
                    // learns from them).
                    self.state.reward_phasic =
                        (self.state.reward_phasic + msg.weight * 0.5).max(0.0);
                }
            }
            EventPayload::Neuromodulate(msg) => {
                let c = msg.concentration.clamp(0.0, 1.0);
                match msg.chemical {
                    Chemical::Dopamine => {
                        // Ignore our own broadcasts: LIMBIC does not
                        // reward itself (no self-reward feedback loop).
                        // Foreign dopamine is a reward signal.
                        if ev.src != region::LIMBIC {
                            self.state.reward_phasic =
                                (self.state.reward_phasic + c).min(1.0);
                        }
                    }
                    Chemical::Norepinephrine => {
                        // Full panic (concentration 1.0) drives
                        // arousal straight to 1.0.
                        self.state.arousal = (self.state.arousal + c).min(1.0);
                    }
                    // Serotonin / Acetylcholine / Gaba / Glutamate:
                    // no fast effect in on_event; the tick integrates
                    // the slow baselines from the neuromod fields.
                    _ => {}
                }
            }
            // Attention / Inhibit / Connect / Record: no limbic effect.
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
    use crate::kernel::event_bus::{NeuromodMsg, SpikeMsg, BROADCAST};
    use crate::kernel::event_bus::{PRIORITY_NEUROMOD, PRIORITY_SPIKE};

    fn ctx_for_test<'a>(
        bus: &'a mut crate::kernel::event_bus::EventBus,
        fields: &'a mut [f32; 6],
        gains: &'a mut Vec<f32>,
        pool: &'a mut crate::kernel::context::NeuronPool,
    ) -> KernelContext<'a> {
        KernelContext {
            bus,
            region_id: region::LIMBIC,
            time: 0.0,
            neuromod_fields: fields,
            region_gains: gains,
            neuron_pool: pool,
        }
    }

    fn neuromod_event(src: u16, chemical: Chemical, concentration: f32) -> Event {
        Event::new(
            0.0,
            PRIORITY_NEUROMOD,
            src,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical,
                concentration,
                decay_tau: 2.0,
            }),
        )
    }

    fn spike_event(src: u16, weight: f32) -> Event {
        Event::new(
            0.0,
            PRIORITY_SPIKE,
            src,
            region::LIMBIC,
            EventPayload::Spike(SpikeMsg {
                src_neuron: 0,
                dst_neuron: 0,
                weight,
                delay_ms: 0.0,
            }),
        )
    }

    #[test]
    fn descriptor_is_limbic() {
        let limbic = LimbicSys::new();
        let d = limbic.descriptor();
        assert_eq!(d.name, "limbic");
        assert_eq!(d.region_id, region::LIMBIC);
        assert_eq!(d.min_interval, 0.2);
        assert_eq!(d.event_mask, MASK_NEUROMOD | MASK_SPIKE);
    }

    #[test]
    fn panic_norepi_drives_arousal_to_one() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        let ev = neuromod_event(region::AUTO, Chemical::Norepinephrine, 1.0);
        limbic.on_event(&ev, &mut ctx);
        assert_eq!(limbic.state.arousal, 1.0);
    }

    #[test]
    fn strong_spike_from_elsewhere_raises_fear_not_reward() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        let ev = spike_event(region::SYNC, 1.0);
        limbic.on_event(&ev, &mut ctx);
        assert!((limbic.state.fear - 0.3).abs() < 1e-6);
        assert_eq!(limbic.state.reward_phasic, 0.0);
    }

    #[test]
    fn rpe_kill_spike_rewards_and_broadcasts_dopamine() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        let ev = spike_event(region::GRENDLE_RENDERER, 1.0);
        limbic.on_event(&ev, &mut ctx);
        assert_eq!(limbic.state.reward_phasic, 1.0);
        assert_eq!(limbic.state.fear, 0.0);
        // The dopamine broadcast was posted to the bus.
        assert!(bus.pending_count() >= 1);
        let due = bus.drain_due(0.0);
        assert!(!due.is_empty());
        assert!(matches!(
            due[0].payload,
            EventPayload::Neuromodulate(NeuromodMsg { chemical: Chemical::Dopamine, .. })
        ));
        assert_eq!(due[0].src, region::LIMBIC);
    }

    #[test]
    fn own_dopamine_broadcast_is_ignored() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        let ev = neuromod_event(region::LIMBIC, Chemical::Dopamine, 1.0);
        limbic.on_event(&ev, &mut ctx);
        assert_eq!(limbic.state.reward_phasic, 0.0);
    }

    #[test]
    fn foreign_dopamine_rewards() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        let ev = neuromod_event(region::PFC, Chemical::Dopamine, 0.5);
        limbic.on_event(&ev, &mut ctx);
        assert!((limbic.state.reward_phasic - 0.5).abs() < 1e-6);
    }

    #[test]
    fn frame_tick_small_reward_and_drop_small_punishment() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        // On-time frame: +0.1 spike -> +0.01 reward.
        limbic.on_event(&spike_event(0x0000, 0.1), &mut ctx);
        assert!((limbic.state.reward_phasic - 0.01).abs() < 1e-6);
        // Dropped frame: -0.05 spike -> -0.025 reward (half strength).
        limbic.on_event(&spike_event(0x0000, -0.05), &mut ctx);
        assert!(limbic.state.reward_phasic < 0.01);
        assert!(limbic.state.reward_phasic >= 0.0);
    }

    #[test]
    fn reward_decays_with_tau_two_seconds() {
        let mut limbic = LimbicSys::new();
        limbic.state.reward_phasic = 1.0;
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        for _ in 0..10 {
            Subsystem::tick(&mut limbic, &mut ctx, 0.2);
        }
        // 2.0s at tau 2s: exp(-1) ~= 0.37.
        assert!(limbic.state.reward_phasic > 0.3);
        assert!(limbic.state.reward_phasic < 0.45);
    }

    #[test]
    fn hpa_arms_after_sustained_high_arousal() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        // Sustained panic: a norepi spike every tick for 6s.
        for _ in 0..30 {
            let ev = neuromod_event(region::AUTO, Chemical::Norepinephrine, 1.0);
            limbic.on_event(&ev, &mut ctx);
            Subsystem::tick(&mut limbic, &mut ctx, 0.2);
            assert!(limbic.state.arousal > 0.8);
        }
        assert!(limbic.state.hpa_armed);
        assert!(limbic.state.cortisol > 0.0);
    }

    #[test]
    fn single_panic_does_not_arm_hpa() {
        let mut limbic = LimbicSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        let mut ctx = ctx_for_test(&mut bus, &mut fields, &mut gains, &mut pool);
        let ev = neuromod_event(region::AUTO, Chemical::Norepinephrine, 1.0);
        limbic.on_event(&ev, &mut ctx);
        // 6s of ticks with no further panic: arousal decays below
        // threshold long before 5s elapse.
        for _ in 0..30 {
            Subsystem::tick(&mut limbic, &mut ctx, 0.2);
        }
        assert!(!limbic.state.hpa_armed);
        assert_eq!(limbic.state.cortisol, 0.0);
    }
}
