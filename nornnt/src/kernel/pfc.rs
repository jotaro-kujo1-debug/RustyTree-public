//! pfc.rs — PFC.sys, the prefrontal subsystem: attention gating by STDP (PR8).
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The brain has to decide what gets the display
//! FIRST — a grendel kill that needs rendering now, or background work
//! that can wait. PFC.sys is the gate that learns that decision from
//! experience instead of having it hardcoded.
//!
//! PFC.sys is ADDITIVE: a new subsystem the kernel loads. No existing
//! subsystem's logic changes. It is a kernel subsystem, not a renderer:
//! it never touches the framebuffer. It writes attention GAINS (via
//! ctx.set_region_gain), and the kernel routes output by those gains.
//!
//! THE STDP WINDOW — THE WHOLE TRICK (user 2026-12-01). "Faster" does
//! NOT mean the renderer changes its own code. It means PFC learns to
//! gate it differently. PFC.sys on_event: a Spike from a region is
//! STDP — was it within 100 ms of the last crash event?
//! - Inside the window (ctx.time - last_crash_time < 0.1) AND the
//!   weight is positive (LTP): attention_weights[src] += 0.05 * weight.
//! - Inside the window AND the weight is negative (LTD, e.g. a dropped
//!   frame): attention_weights[src] += 0.01 * weight — depression is
//!   SLOWER than potentiation (asymmetric: the system recovers from
//!   dropped frames faster than it learns from them; a few dropped
//!   frames don't undo 20 crashes of training; sustained drops slowly
//!   erode the weight).
//! - Outside the window: no association. A late KILL (weight > 0.9)
//!   erodes LEARNED weight only, by 0.01, never below the 0.3
//!   background — the first slow kills teach nothing, good or bad, so
//!   a single chance fast kill can still seed learning. A late frame
//!   tick teaches nothing at all.
//!
//! The attention weight IS the NtAttention gain on the region: it
//! starts at 0.3 (background) and rises to 0.9 (prioritized) over
//! ~15-20 crash events. The renderer's internal tick rate doesn't
//! change — but PFC now routes its output to the display FIRST, before
//! other subsystems get a turn, so the frame hits the framebuffer
//! earlier in the kernel's tick cycle.
//!
//! THE LEARNING CURVE (user 2026-12-01, reproduced by the
//! `learning_curve` test with the user's own kill-time schedule):
//! crashes 1-5 kill in ~320 ms — window closed, no association,
//! attention still 0.3. Crash 8: a kill lands at 95 ms by chance,
//! STDP fires, attention += 0.05. Then kills get faster as attention
//! rises, more land in the window, and the loop self-reinforces until
//! attention saturates at 0.9. The first few crashes are "wasted" —
//! too slow for the window. Once one kill lands in the window by
//! chance, positive feedback kicks in. Exactly how real motor learning
//! works.
//!
//! WHAT COUNTS AS A CRASH: a norepinephrine release from CRASH.sys
//! (the bugcheck signal). PFC records its time; the STDP window opens
//! for 100 ms after it.
//!
//! WHAT COUNTS AS A KILL vs A FRAME TICK: the renderer broadcasts its
//! kill spike (src = GRENDLE_RENDERER, weight 1.0) so LIMBIC (RPE) and
//! PFC (STDP) both see it. Frame ticks are small (|weight| <= 0.1):
//! +0.1 on-time, -0.05 dropped, posted by the kernel's frame reward
//! in advance(). A spike with |weight| > 0.9 is kill-class; anything
//! smaller is a frame tick. (Same threshold LIMBIC uses.)
//!
//! SAME MECHANISM, DIFFERENT REWARD SOURCE (user 2026-12-01): this is
//! the same STDP/RPE rule as a food reward, pointed at a different
//! target — not "where is the food" but "how do I allocate my own
//! attention". Not smarter. More autonomous: the challenge is
//! self-generated (CRASH.sys makes the grendels), the reward emerges
//! from the system's own operation, and there is NO external trainer
//! in the loop. Nothing in this file decides when to reward the Norn.
//!
//! Std-only, no new dependencies.

use std::collections::HashMap;

use crate::kernel::context::KernelContext;
use crate::kernel::event_bus::{Chemical, Event, EventPayload};
use crate::kernel::time::{region, Subsystem, SubsystemDescriptor, MASK_ANY};

/// STDP window: a spike only associates with a crash if it lands
/// within 100 ms of it.
pub const STDP_WINDOW_S: f64 = 0.1;
/// LTP rate: potentiation per unit of positive weight, in-window.
pub const LTP_RATE: f32 = 0.05;
/// LTD rate: depression per unit of negative weight, in-window.
/// Smaller than LTP_RATE (asymmetric — depression is slower).
pub const LTD_RATE: f32 = 0.01;
/// A late kill erodes learned weight by this much (never below
/// background).
pub const LATE_KILL_DEPRESSION: f32 = 0.01;
/// Background attention: the gain of a region PFC has learned
/// nothing about.
pub const ATTENTION_DEFAULT: f32 = 0.3;
/// Prioritized attention: the gain cap.
pub const ATTENTION_MAX: f32 = 0.9;
/// A spike with |weight| above this is kill-class; at or below it,
/// a frame tick.
pub const KILL_WEIGHT_THRESHOLD: f32 = 0.9;

/// The prefrontal subsystem: attention weights per region, learned
/// by spike-timing-dependent plasticity against crash events.
pub struct PfcSys {
    /// Attention weight (NtAttention gain) per region id. Absent =
    /// ATTENTION_DEFAULT (background).
    attention_weights: HashMap<u16, f32>,
    /// Kernel time of the last crash marker (norepinephrine from
    /// CRASH.sys). NEG_INFINITY until the first crash.
    last_crash_time: f64,
}

/// The PFC descriptor: what the kernel schedules by.
pub const PFC_DESCRIPTOR: SubsystemDescriptor = SubsystemDescriptor {
    name: "pfc",
    // 10 ms — PFC ticks at 100 Hz and wakes on any spike.
    min_interval: 0.01,
    event_mask: MASK_ANY,
    region_id: region::PFC,
};

impl PfcSys {
    pub fn new() -> Self {
        PfcSys { attention_weights: HashMap::new(), last_crash_time: f64::NEG_INFINITY }
    }

    /// Current attention weight (NtAttention gain) for a region.
    /// 0.3 (background) when PFC has learned nothing about it.
    pub fn attention_weight(&self, region_id: u16) -> f32 {
        self.attention_weights.get(&region_id).copied().unwrap_or(ATTENTION_DEFAULT)
    }

    /// Kernel time of the last crash marker.
    pub fn last_crash_time(&self) -> f64 {
        self.last_crash_time
    }

    fn set_weight(&mut self, region_id: u16, weight: f32, ctx: &mut KernelContext) {
        let clamped = weight.clamp(0.0, ATTENTION_MAX);
        self.attention_weights.insert(region_id, clamped);
        // The weight IS the gain: write it where the kernel routes by.
        ctx.set_region_gain(region_id, clamped);
    }

    /// The STDP rule for one spike from `src` with `weight`, at the
    /// current kernel time.
    fn apply_stdp(&mut self, src: u16, weight: f32, ctx: &mut KernelContext) {
        let dt_crash = ctx.time - self.last_crash_time;
        let w = self.attention_weight(src);
        if dt_crash < STDP_WINDOW_S {
            // Inside the window: temporal coincidence — associate.
            if weight > 0.0 {
                // LTP: strengthen fast.
                self.set_weight(src, w + LTP_RATE * weight, ctx);
            } else if weight < 0.0 {
                // LTD: weaken slowly (asymmetric — depression is
                // slower than potentiation). weight is negative, so
                // this subtracts.
                self.set_weight(src, w + LTD_RATE * weight, ctx);
            }
        } else {
            // Window closed: no association. A late KILL erodes
            // LEARNED weight only, never the background — the first
            // slow kills teach nothing, good or bad.
            if weight > KILL_WEIGHT_THRESHOLD && w > ATTENTION_DEFAULT {
                self.set_weight(
                    src,
                    (w - LATE_KILL_DEPRESSION).max(ATTENTION_DEFAULT),
                    ctx,
                );
            }
            // A late frame tick teaches nothing at all.
        }
    }
}

impl Default for PfcSys {
    fn default() -> Self {
        Self::new()
    }
}

impl Subsystem for PfcSys {
    fn init(&mut self, _ctx: &mut KernelContext) {
        // No kernel resources to allocate.
    }

    fn descriptor(&self) -> &SubsystemDescriptor {
        &PFC_DESCRIPTOR
    }

    fn tick(&mut self, ctx: &mut KernelContext, _dt: f64) {
        // Re-assert the learned gains: the weights are the routing
        // state, and the tick makes them visible to the kernel even
        // when no spike has arrived recently.
        let weights: Vec<(u16, f32)> =
            self.attention_weights.iter().map(|(&r, &w)| (r, w)).collect();
        for (region_id, weight) in weights {
            ctx.set_region_gain(region_id, weight);
        }
    }

    fn on_event(&mut self, ev: &Event, ctx: &mut KernelContext) {
        match &ev.payload {
            EventPayload::Neuromodulate(msg) => {
                // Crash marker: a norepinephrine release from CRASH.sys
                // is the bugcheck. The STDP window opens now.
                if ev.src == region::CRASH && msg.chemical == Chemical::Norepinephrine {
                    self.last_crash_time = ctx.time;
                }
            }
            EventPayload::Spike(msg) => {
                self.apply_stdp(ev.src, msg.weight, ctx);
            }
            // Attention / Inhibit / Connect / Record: PFC is the
            // attention system, but these carry no timing information
            // for STDP, so they don't move weights here.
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
    use crate::kernel::event_bus::{
        NeuromodMsg, SpikeMsg, PRIORITY_NEUROMOD, PRIORITY_SPIKE, BROADCAST,
    };

    fn ctx_at<'a>(
        bus: &'a mut crate::kernel::event_bus::EventBus,
        fields: &'a mut [f32; 6],
        gains: &'a mut Vec<f32>,
        pool: &'a mut crate::kernel::context::NeuronPool,
        time: f64,
    ) -> KernelContext<'a> {
        KernelContext {
            bus,
            region_id: region::PFC,
            time,
            neuromod_fields: fields,
            region_gains: gains,
            neuron_pool: pool,
        }
    }

    fn crash_marker(at: f64) -> Event {
        Event::new(
            at,
            PRIORITY_NEUROMOD,
            region::CRASH,
            BROADCAST,
            EventPayload::Neuromodulate(NeuromodMsg {
                chemical: Chemical::Norepinephrine,
                concentration: 1.0,
                decay_tau: 5.0,
            }),
        )
    }

    fn spike_at(at: f64, src: u16, weight: f32) -> Event {
        Event::new(
            at,
            PRIORITY_SPIKE,
            src,
            BROADCAST,
            EventPayload::Spike(SpikeMsg {
                src_neuron: 0,
                dst_neuron: 0,
                weight,
                delay_ms: 0.0,
            }),
        )
    }

    /// Run one crash + one kill through PFC at the given times.
    fn crash_then_kill(
        pfc: &mut PfcSys,
        bus: &mut crate::kernel::event_bus::EventBus,
        fields: &mut [f32; 6],
        gains: &mut Vec<f32>,
        pool: &mut crate::kernel::context::NeuronPool,
        crash_at: f64,
        kill_at: f64,
        kill_weight: f32,
    ) {
        {
            let mut ctx = ctx_at(bus, fields, gains, pool, crash_at);
            let ev = crash_marker(crash_at);
            pfc.on_event(&ev, &mut ctx);
        }
        {
            let mut ctx = ctx_at(bus, fields, gains, pool, kill_at);
            let ev = spike_at(kill_at, region::GRENDLE_RENDERER, kill_weight);
            pfc.on_event(&ev, &mut ctx);
        }
    }

    #[test]
    fn descriptor_is_pfc() {
        let pfc = PfcSys::new();
        let d = pfc.descriptor();
        assert_eq!(d.name, "pfc");
        assert_eq!(d.region_id, region::PFC);
        assert_eq!(d.min_interval, 0.01);
        assert_eq!(d.event_mask, MASK_ANY);
    }

    #[test]
    fn kill_inside_window_strengthens() {
        let mut pfc = PfcSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        crash_then_kill(&mut pfc, &mut bus, &mut fields, &mut gains, &mut pool, 0.0, 0.05, 1.0);
        assert!((pfc.attention_weight(region::GRENDLE_RENDERER) - 0.35).abs() < 1e-6);
        // The gain was written where the kernel routes by.
        assert!((gains[region::GRENDLE_RENDERER as usize] - 0.35).abs() < 1e-6);
    }

    #[test]
    fn kill_outside_window_teaches_nothing_at_background() {
        let mut pfc = PfcSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        // Five slow kills: attention stays at background 0.3.
        for i in 0..5 {
            let t = i as f64 * 1.0;
            crash_then_kill(&mut pfc, &mut bus, &mut fields, &mut gains, &mut pool, t, t + 0.32, 1.0);
        }
        assert!((pfc.attention_weight(region::GRENDLE_RENDERER) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn no_crash_no_association() {
        let mut pfc = PfcSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        {
            let mut ctx = ctx_at(&mut bus, &mut fields, &mut gains, &mut pool, 1.0);
            let ev = spike_at(1.0, region::GRENDLE_RENDERER, 1.0);
            pfc.on_event(&ev, &mut ctx);
        }
        assert!((pfc.attention_weight(region::GRENDLE_RENDERER) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn late_kill_erodes_learned_weight_only() {
        let mut pfc = PfcSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        crash_then_kill(&mut pfc, &mut bus, &mut fields, &mut gains, &mut pool, 0.0, 0.05, 1.0);
        assert!((pfc.attention_weight(region::GRENDLE_RENDERER) - 0.35).abs() < 1e-6);
        // A late kill erodes the learned 0.05, down to background.
        crash_then_kill(&mut pfc, &mut bus, &mut fields, &mut gains, &mut pool, 1.0, 1.32, 1.0);
        assert!((pfc.attention_weight(region::GRENDLE_RENDERER) - 0.34).abs() < 1e-6);
    }

    #[test]
    fn frame_asymmetry_drops_erode_slower_than_frames_build() {
        let mut pfc = PfcSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        // Twenty on-time frames inside the window: +0.005 each.
        // All twenty land within 76 ms of the crash, inside the
        // 100 ms window.
        {
            let mut ctx = ctx_at(&mut bus, &mut fields, &mut gains, &mut pool, 0.0);
            let ev = crash_marker(0.0);
            pfc.on_event(&ev, &mut ctx);
        }
        for i in 0..20 {
            let t = i as f64 * 0.004;
            {
                let mut ctx = ctx_at(&mut bus, &mut fields, &mut gains, &mut pool, t);
                let ev = spike_at(t, region::GRENDLE_RENDERER, 0.1);
                pfc.on_event(&ev, &mut ctx);
            }
        }
        let after_frames = pfc.attention_weight(region::GRENDLE_RENDERER);
        assert!((after_frames - 0.4).abs() < 1e-6, "after 20 frames: {}", after_frames);
        // Twenty dropped frames inside the window: -0.0005 each —
        // 10x slower than the build. A few drops don't undo training.
        {
            let mut ctx = ctx_at(&mut bus, &mut fields, &mut gains, &mut pool, 1.0);
            let ev = crash_marker(1.0);
            pfc.on_event(&ev, &mut ctx);
        }
        for i in 0..20 {
            let t = 1.0 + i as f64 * 0.004;
            {
                let mut ctx = ctx_at(&mut bus, &mut fields, &mut gains, &mut pool, t);
                let ev = spike_at(t, region::GRENDLE_RENDERER, -0.05);
                pfc.on_event(&ev, &mut ctx);
            }
        }
        let after_drops = pfc.attention_weight(region::GRENDLE_RENDERER);
        assert!((after_drops - 0.39).abs() < 1e-6, "after 20 drops: {}", after_drops);
    }

    #[test]
    fn learning_curve() {
        // SYNTHETIC — a model of the mechanism with the user's own
        // kill-time schedule, not measured renderer behavior. It shows
        // the loop working: slow kills teach nothing, one chance fast
        // kill seeds it, then it self-reinforces toward 0.9.
        // Kill time (ms) after each crash, crashes 1..25.
        let kill_ms: [f64; 25] = [
            320.0, 320.0, 320.0, 320.0, 320.0, 300.0, 280.0, 95.0, 280.0, 240.0, 190.0,
            150.0, 110.0, 95.0, 90.0, 85.0, 80.0, 80.0, 75.0, 70.0, 70.0, 65.0, 60.0, 60.0,
            55.0,
        ];
        let mut pfc = PfcSys::new();
        let mut bus = crate::kernel::event_bus::EventBus::new();
        let mut fields = [0.0f32; 6];
        let mut gains = Vec::new();
        let mut pool = crate::kernel::context::NeuronPool::new();
        for (i, &ms) in kill_ms.iter().enumerate() {
            let crash_at = i as f64 * 1.0;
            let kill_at = crash_at + ms / 1000.0;
            crash_then_kill(
                &mut pfc,
                &mut bus,
                &mut fields,
                &mut gains,
                &mut pool,
                crash_at,
                kill_at,
                1.0,
            );
            if i == 4 {
                assert!(
                    (pfc.attention_weight(region::GRENDLE_RENDERER) - 0.3).abs() < 1e-6,
                    "crash 5: slow kills teach nothing"
                );
            }
            if i == 7 {
                assert!(
                    (pfc.attention_weight(region::GRENDLE_RENDERER) - 0.35).abs() < 1e-6,
                    "crash 8: the chance fast kill seeds +0.05"
                );
            }
        }
        let final_w = pfc.attention_weight(region::GRENDLE_RENDERER);
        assert!(final_w >= 0.85, "crash 25: attention should be >= 0.85, got {}", final_w);
        assert!(final_w <= 0.9, "capped at 0.9, got {}", final_w);
    }
}
