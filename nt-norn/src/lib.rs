//! Norn learning layer above the NanoKernel / pod seam.
//!
//! Design lifted from the Google AI Mode "MORE" rounds relayed
//! 2026-12-21 (nt-norn brain.rs: biochemistry, drives, dendrite
//! weights, speak/feedback), re-implemented own Rust, std only,
//! deterministic RNG (no rand/serde/eframe). Credit:
//! donors/google-ai-inverted-virt.md. No jealous Clippy --
//! explicitly rejected by Mikal 2026-12-21.
//!
//! Relevance: this sits ABOVE NK, never inside it. Inputs are
//! real pod telemetry shapes already in this repo: frame
//! sequence/FPS from the pod-weave SharedFrameHeader, vsock
//! round-trip latency, HWND count, guest RSS. Output is an
//! Action the manager layer may act on (push GPU path, shrink
//! balloon, probe vsock, heal, sleep) -- the brain itself
//! touches no hardware, no upstream LiberNT/NekoNT, no RAIL.
//!
//! Learning rule woven with nornnt/src/brain.rs (same overlap,
//! one shape): dendrite short-term weight (stw) moves with
//! reinforcement scaled by susceptibility, decays toward the
//! long-term weight (ltw) every tick, and ltw consolidates
//! slowly toward stw so repeated lessons stick and one-offs
//! fade. Chemicals decay toward baseline every tick.

pub mod commands;
pub mod genetics;
pub mod healer;
pub mod storage;
pub mod telemetry;
pub mod vsock_probe;

/// Telemetry snapshot from the pod seam. All fields are plain
/// measurements the caller already has; nothing is simulated
/// inside the brain.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// Frames per second derived from SharedFrameHeader
    /// sequence delta (pod-weave). 0 = no frames flowing.
    pub fps: f32,
    /// Guest-agent vsock round-trip latency, microseconds.
    pub vsock_latency_us: u32,
    /// Visible top-level HWNDs in the guest/session.
    pub hwnd_count: u32,
    /// Guest/pod resident memory, MiB.
    pub guest_rss_mb: u32,
    /// Frames dropped since last snapshot.
    pub dropped_frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Chemical {
    Pain = 0,
    Reward = 1,
    Adrenaline = 2,
    Fatigue = 3,
    Curiosity = 4,
}
pub const CHEMICALS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Drive {
    /// Keep the session comfortable: frames flowing, low pain.
    Comfort = 0,
    /// Keep it fast: GPU path, low latency.
    Performance = 1,
    /// Keep memory lean.
    Frugality = 2,
    /// Poke at new things (new windows, probes).
    Exploration = 3,
    /// Rest when tired / idle.
    Rest = 4,
}
pub const DRIVES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Action {
    Idle = 0,
    /// Say something is wrong (pain above threshold).
    Complain = 1,
    /// Ask manager for the fast GPU path (avgpu/direct).
    PushGpu = 2,
    /// Ask manager to shrink guest memory balloon.
    ShrinkMemory = 3,
    /// Probe the vsock guest channel.
    ProbeVsock = 4,
    /// Ask manager to heal a subsystem (audio etc).
    Heal = 5,
    /// Consolidate / sleep cycle.
    Sleep = 6,
}
pub const ACTIONS: usize = 7;

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::Idle => "idle",
            Action::Complain => "complain",
            Action::PushGpu => "push-gpu",
            Action::ShrinkMemory => "shrink-memory",
            Action::ProbeVsock => "probe-vsock",
            Action::Heal => "heal",
            Action::Sleep => "sleep",
        }
    }
    fn from_index(i: usize) -> Action {
        match i {
            1 => Action::Complain,
            2 => Action::PushGpu,
            3 => Action::ShrinkMemory,
            4 => Action::ProbeVsock,
            5 => Action::Heal,
            6 => Action::Sleep,
            _ => Action::Idle,
        }
    }
}

/// One drive -> action connection. Same stw/ltw shape as
/// nornnt's Dendrite, float weights for the manager layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dendrite {
    pub drive: Drive,
    pub action: Action,
    /// How much reinforcement moves this synapse, 0..=1.
    pub susceptibility: f32,
    /// Short-term weight, decays toward ltw.
    pub stw: f32,
    /// Long-term weight, consolidates toward stw.
    pub ltw: f32,
}

impl Dendrite {
    fn new(drive: Drive, action: Action, weight: f32) -> Self {
        Dendrite { drive, action, susceptibility: 0.5, stw: weight, ltw: weight }
    }
    fn reinforce(&mut self, amount: f32) {
        // amount in -1..=1; stw moves now, ltw follows slowly.
        self.stw = (self.stw + self.susceptibility * amount).clamp(-2.0, 2.0);
        self.ltw = (self.ltw + 0.1 * (self.stw - self.ltw)).clamp(-2.0, 2.0);
    }
    fn decay(&mut self) {
        self.stw += 0.05 * (self.ltw - self.stw);
    }
}

/// Deterministic xorshift64* -- same seed, same brain, every
/// run. No rand dependency, no entropy source.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0,1).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Raw state, for storage save/load (exact continuation).
    pub fn state(&self) -> u64 {
        self.0
    }
    pub fn from_state(state: u64) -> Self {
        Rng(if state == 0 { 0x9E37_79B9_7F4A_7C15 } else { state })
    }
}

pub struct Brain {
    pub chemicals: [f32; CHEMICALS],
    pub drives: [f32; DRIVES],
    pub dendrites: Vec<Dendrite>,
    pub last_action: Action,
    pub tick_count: u64,
    rng: Rng,
    last_hwnd_count: u32,
}

impl Brain {
    pub fn new(seed: u64) -> Self {
        // Wiring: which drive pulls toward which action, and
        // how hard at birth. Learning moves these weights.
        let wiring: &[(Drive, Action, f32)] = &[
            (Drive::Comfort, Action::Idle, 0.6),
            (Drive::Comfort, Action::Complain, 0.4),
            (Drive::Comfort, Action::Heal, 0.5),
            (Drive::Performance, Action::PushGpu, 0.8),
            (Drive::Performance, Action::ProbeVsock, 0.4),
            (Drive::Frugality, Action::ShrinkMemory, 0.8),
            (Drive::Exploration, Action::ProbeVsock, 0.5),
            (Drive::Exploration, Action::PushGpu, 0.2),
            (Drive::Rest, Action::Sleep, 0.9),
            (Drive::Rest, Action::Idle, 0.3),
        ];
        Brain {
            chemicals: [0.0; CHEMICALS],
            drives: [0.0; DRIVES],
            dendrites: wiring.iter().map(|&(d, a, w)| Dendrite::new(d, a, w)).collect(),
            last_action: Action::Idle,
            tick_count: 0,
            rng: Rng::new(seed),
            last_hwnd_count: 0,
        }
    }

    pub fn chemical(&self, c: Chemical) -> f32 {
        self.chemicals[c as usize]
    }
    fn add(&mut self, c: Chemical, amount: f32) {
        let v = &mut self.chemicals[c as usize];
        *v = (*v + amount).clamp(0.0, 1.0);
    }

    /// Fold one telemetry snapshot into chemistry. Bad pod
    /// health is pain; healthy flow is a little reward; new
    /// windows are curiosity. Thresholds are manager policy,
    /// stated plainly here, not hidden constants elsewhere.
    pub fn inject_telemetry(&mut self, t: &Telemetry) {
        if t.fps < 5.0 {
            self.add(Chemical::Pain, 0.45);
            self.add(Chemical::Adrenaline, 0.3);
        } else if t.fps < 24.0 {
            self.add(Chemical::Pain, 0.2);
        } else if t.fps >= 50.0 {
            self.add(Chemical::Reward, 0.15);
        }
        if t.vsock_latency_us > 20_000 {
            self.add(Chemical::Pain, 0.3);
            self.add(Chemical::Adrenaline, 0.2);
        } else if t.vsock_latency_us > 5_000 {
            self.add(Chemical::Pain, 0.12);
        }
        if t.dropped_frames > 0 {
            self.add(Chemical::Pain, (t.dropped_frames as f32 * 0.02).min(0.3));
        }
        if t.guest_rss_mb > 4096 {
            self.add(Chemical::Fatigue, 0.25);
        }
        if t.hwnd_count != self.last_hwnd_count {
            self.add(Chemical::Curiosity, 0.25);
            self.last_hwnd_count = t.hwnd_count;
        }
        if t.hwnd_count == 0 {
            self.add(Chemical::Fatigue, 0.1);
        }
    }

    fn compute_drives(&mut self) {
        let pain = self.chemical(Chemical::Pain);
        let reward = self.chemical(Chemical::Reward);
        let adrenaline = self.chemical(Chemical::Adrenaline);
        let fatigue = self.chemical(Chemical::Fatigue);
        let curiosity = self.chemical(Chemical::Curiosity);
        self.drives[Drive::Comfort as usize] = (pain * 1.2 - reward * 0.3).clamp(0.0, 1.0);
        self.drives[Drive::Performance as usize] = (pain * 0.6 + adrenaline * 0.7).clamp(0.0, 1.0);
        self.drives[Drive::Frugality as usize] = (fatigue * 0.9).clamp(0.0, 1.0);
        self.drives[Drive::Exploration as usize] = (curiosity * 0.9).clamp(0.0, 1.0);
        self.drives[Drive::Rest as usize] = (fatigue * 0.8 - adrenaline * 0.4).clamp(0.0, 1.0);
    }

    /// One brain tick: decay chemistry and synapses, recompute
    /// drives, score every action through the dendrites plus
    /// a small deterministic jitter, take the argmax. Pain
    /// above 0.7 complains outright -- a hurt session says so
    /// before it optimizes anything.
    pub fn tick(&mut self) -> Action {
        self.tick_count += 1;
        for c in self.chemicals.iter_mut() {
            *c *= 0.92; // decay toward baseline 0
        }
        for d in self.dendrites.iter_mut() {
            d.decay();
        }
        self.compute_drives();

        let action = if self.chemical(Chemical::Pain) > 0.7 {
            Action::Complain
        } else {
            let mut scores = [0.0f32; ACTIONS];
            for d in &self.dendrites {
                scores[d.action as usize] += self.drives[d.drive as usize] * d.stw;
            }
            // Idle floor so a quiet healthy brain rests instead
            // of twitching; jitter breaks ties deterministically.
            scores[Action::Idle as usize] += 0.05;
            let mut best = 0usize;
            let mut best_score = f32::MIN;
            for (i, s) in scores.iter().enumerate() {
                let jitter = self.rng.next_f32() * 0.01;
                if s + jitter > best_score {
                    best_score = s + jitter;
                    best = i;
                }
            }
            Action::from_index(best)
        };
        self.last_action = action;
        action
    }

    /// Plain-words line for the manager UI / log. No persona,
    /// no jealous paperclip.
    pub fn speak(&self) -> &'static str {
        if self.chemical(Chemical::Pain) > 0.7 {
            "ow -- frames or vsock are hurting, check the pod"
        } else if self.chemical(Chemical::Pain) > 0.35 {
            "something feels slow in there"
        } else if self.chemical(Chemical::Fatigue) > 0.6 {
            "memory is heavy, want me to shrink it down?"
        } else if self.chemical(Chemical::Reward) > 0.3 {
            "smooth -- frames are flowing"
        } else if self.chemical(Chemical::Curiosity) > 0.3 {
            "new window, looking at it"
        } else {
            "all quiet"
        }
    }

    /// Reinforcement for the last action taken. Positive =
    /// reward (that helped), negative = punish (that hurt).
    /// Only dendrites feeding the last action move.
    pub fn feedback(&mut self, amount: f32) {
        let amount = amount.clamp(-1.0, 1.0);
        if amount > 0.0 {
            self.add(Chemical::Reward, amount * 0.4);
            self.add(Chemical::Pain, -amount * 0.3);
        } else {
            self.add(Chemical::Pain, -amount * 0.4);
        }
        let last = self.last_action;
        for d in self.dendrites.iter_mut() {
            if d.action == last {
                d.reinforce(amount);
            }
        }
    }

    pub fn reward(&mut self) {
        self.feedback(1.0);
    }
    pub fn punish(&mut self) {
        self.feedback(-1.0);
    }

    /// User yes/no feedback, the copy-box shape.
    pub fn receive_user_feedback(&mut self, yes: bool) {
        if yes {
            self.reward();
        } else {
            self.punish();
        }
    }

    /// Total short-term weight feeding an action (test/inspect).
    pub fn action_weight(&self, action: Action) -> f32 {
        self.dendrites.iter().filter(|d| d.action == action).map(|d| d.stw).sum()
    }

    /// RNG state for storage; restore continues the exact
    /// deterministic sequence.
    pub fn rng_state(&self) -> u64 {
        self.rng.state()
    }
    pub fn set_rng_state(&mut self, state: u64) {
        self.rng = Rng::from_state(state);
    }
    pub fn set_last_hwnd_count(&mut self, n: u32) {
        self.last_hwnd_count = n;
    }
    pub fn last_hwnd_count(&self) -> u32 {
        self.last_hwnd_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad_pod() -> Telemetry {
        Telemetry { fps: 1.0, vsock_latency_us: 60_000, hwnd_count: 1, guest_rss_mb: 2048, dropped_frames: 20 }
    }
    fn good_pod() -> Telemetry {
        Telemetry { fps: 60.0, vsock_latency_us: 800, hwnd_count: 3, guest_rss_mb: 1024, dropped_frames: 0 }
    }

    #[test]
    fn pain_telemetry_complains() {
        let mut b = Brain::new(42);
        b.inject_telemetry(&bad_pod());
        assert!(b.chemical(Chemical::Pain) > 0.7, "pain={}", b.chemical(Chemical::Pain));
        assert_eq!(b.tick(), Action::Complain);
        assert!(b.speak().starts_with("ow"));
    }

    #[test]
    fn good_telemetry_no_pain() {
        let mut b = Brain::new(42);
        b.inject_telemetry(&good_pod());
        assert_eq!(b.chemical(Chemical::Pain), 0.0);
        assert_ne!(b.tick(), Action::Complain);
    }

    #[test]
    fn reward_strengthens_last_action() {
        let mut b = Brain::new(7);
        // Drive performance so PushGpu is chosen, then reward it.
        b.inject_telemetry(&Telemetry { fps: 10.0, vsock_latency_us: 9_000, hwnd_count: 1, guest_rss_mb: 1024, dropped_frames: 0 });
        let a = b.tick();
        let before = b.action_weight(a);
        b.reward();
        let after = b.action_weight(a);
        assert!(after > before, "reward must strengthen: {before} -> {after}");
        // And punishing the same action weakens it back down.
        b.punish();
        b.punish();
        assert!(b.action_weight(a) < after);
    }

    #[test]
    fn chemicals_and_stw_decay() {
        let mut b = Brain::new(9);
        b.inject_telemetry(&bad_pod());
        let pain0 = b.chemical(Chemical::Pain);
        b.tick(); // complain
        b.reward(); // stw jumps above ltw
        let stw_gap = |b: &Brain| -> f32 {
            b.dendrites.iter().map(|d| (d.stw - d.ltw).abs()).sum()
        };
        let gap0 = stw_gap(&b);
        for _ in 0..40 {
            b.tick();
        }
        assert!(b.chemical(Chemical::Pain) < pain0 * 0.1, "pain must decay");
        assert!(stw_gap(&b) < gap0 * 0.5, "stw must decay toward ltw");
    }

    #[test]
    fn deterministic_same_seed_same_actions() {
        let run = || {
            let mut b = Brain::new(1234);
            let mut out = Vec::new();
            for i in 0..20 {
                let t = if i % 3 == 0 { bad_pod() } else { good_pod() };
                b.inject_telemetry(&t);
                out.push(b.tick());
                if i % 4 == 0 {
                    b.receive_user_feedback(i % 8 == 0);
                }
            }
            out
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn fatigue_pulls_toward_shrink_or_sleep() {
        let mut b = Brain::new(5);
        for _ in 0..4 {
            b.inject_telemetry(&Telemetry { fps: 60.0, vsock_latency_us: 500, hwnd_count: 0, guest_rss_mb: 8192, dropped_frames: 0 });
        }
        let a = b.tick();
        assert!(matches!(a, Action::ShrinkMemory | Action::Sleep), "got {a:?}");
    }
}
