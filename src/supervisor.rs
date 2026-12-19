//! Program supervisor: session/program lifecycle state machine
//! for strings execution (program-first, 2026-12-14: explorer.exe
//! is unnecessary for processes, KDE is the shell, tray/sihost
//! optional later; strings hook membrane/Wine + NK together).
//!
//! Pattern only (no code copied): Win4Wine shell-as-session
//! supervisor -- holds splash until ready, crash-loop fallback
//! never blank, fallback explicit + mode-labelled
//! (donor-repos/WIN4WINE-SHELL.md). Latch constraint:
//! KVM-POSTWRITE card -- a doorbell latch coalesces, only the
//! last write is visible, the knock is a hint not a queue; so
//! duplicate knocks/readies here coalesce by idempotency key
//! instead of queueing duplicate serves.
//!
//! Authority split (no duplicate authority): this is a PURE
//! state machine. It owns lifecycle transitions, the crash-loop
//! bound, safe-word stop, and mode labels. It does NOT own
//! classification truth, serving, or the heart: route semantics
//! mirror `strings_path.py:classify_route` (norn-fix) exactly,
//! Norn cache is knowledge-not-authority, NK/heart is authority
//! and is never written by this module. The Python membraned
//! handler remains the live serve path today; the integration
//! point is its classify/knock decision (run_strings_live.py
//! handler, membraned.py knock gate): replace the ad-hoc route
//! check with `Supervisor::apply` and execute the returned
//! `Effect`. Until that wiring exists this module is unit-proven
//! only -- no live NK, no live program claim rests on it.
//!
//! Mapping to strings_path.py (mirror, do not fork):
//! - `Route::NativeString`  <-> "native_string"
//! - `Route::Projection`    <-> "projection"
//! - `Route::FallbackNkHeart` <-> "fallback_nk_heart"
//! - stale epoch / dependency mismatch reasons are the exact
//!   `serve_or_fallback` strings; never-guess set and session
//!   process set are copied name-for-name; gate order inside
//!   classification is serve_or_fallback -> never_guess ->
//!   session -> semantic bail -> timing bail, as in Python.
//! Boss gate wraps classification: safety (safe-word, hard
//! refuse) > consent > heart truth (epoch/hash, never-guess) >
//! budget (timing, crash bound). A lower gate never overrides
//! a higher refusal.
//!
//! Splash rule: `Running` is reached only on `Ready` (first
//! real frame / ready signal from the caller). Serving and
//! projecting states carry `Effect::HoldSplash`; crash-loop
//! fallback carries `Effect::ShowFallbackNeverBlank`. The
//! supervisor never fabricates readiness or pixels: `Ready`
//! is a caller-supplied fact. An NK ack is a proof-carrying
//! fact: it must echo the escalation's exact launch/epoch/dep
//! binding and carry NK-owned session truth. Answered-but-
//! unserved ends the attempt unserved; `heart_backed` is set
//! only when NK reports it served the escalation itself.
//! NKVC observations (COM2 boot/spawn/exit telemetry) are
//! journaled as knowledge only: they never ack an escalation,
//! never set `heart_backed`, and never complete the NK session
//! (frames carry pid/status, no image name, so userinit/
//! explorer cannot be proven from them).

/// Route classification, mirroring strings_path.py.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    NativeString,
    Projection,
    FallbackNkHeart,
}

impl Route {
    pub fn as_str(self) -> &'static str {
        match self {
            Route::NativeString => "native_string",
            Route::Projection => "projection",
            Route::FallbackNkHeart => "fallback_nk_heart",
        }
    }
}

/// Mode label shown to the user/log. Never blank, never
/// upgraded: membrane serving is labelled membrane even when
/// the knowledge came from the heart record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeLabel {
    MembraneNativeString,
    ProjectionHeartWindow,
    FallbackNkHeart,
    CrashLoopFallback,
    StoppedSafeWord,
}

impl ModeLabel {
    pub fn as_str(self) -> &'static str {
        match self {
            ModeLabel::MembraneNativeString => "membrane_native_string",
            ModeLabel::ProjectionHeartWindow => "projection_heart_window",
            ModeLabel::FallbackNkHeart => "fallback_nk_heart",
            ModeLabel::CrashLoopFallback => "crash_loop_fallback",
            ModeLabel::StoppedSafeWord => "stopped_safe_word",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Classifying { route: Route },
    Knocking { route: Route },
    ServingMembrane,
    Projecting,
    EscalatingNk,
    Running { mode: ModeLabel, heart_backed: bool },
    Exited { code: i32 },
    CrashLoopFallback,
    Stopped,
}

/// Cached Norn knowledge header. Knowledge, not authority:
/// epoch + dependency hash must match the live request or the
/// serve is refused and the route falls back to NK/heart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Knowledge {
    pub epoch: u64,
    pub dependency_hash: String,
    pub in_nk_graph: bool,
    pub nk_session_complete: bool,
}

#[derive(Clone, Debug)]
pub struct LaunchRequest {
    /// Knock v2 binding id set in the app env at launch
    /// (RUSTYTREE_LAUNCH_ID); empty = legacy unbound launch.
    pub launch_id: String,
    pub program: String,
    pub epoch: u64,
    pub dependency_hash: String,
    /// Door classification name, e.g. "identity"; "unknown" for
    /// an ordinary user-mode program door.
    pub classification: String,
    pub semantic_bail: bool,
    pub timing_ms: Option<u64>,
    pub timing_budget_ms: u64,
    pub consent: bool,
}

/// One NKVC observation frame (host-decoded nkvc.jsonl record).
/// Observation only, no authority: see module docs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NkObservation {
    pub seq: u64,
    /// "boot" | "process_spawn" | "process_exit" | other token.
    pub event: String,
    pub pid: u64,
    pub tid: u64,
    pub status: i64,
    pub value: u64,
    pub gap_before: bool,
}

/// NK escalation ack proof (nk_ack.py NKAA frame, host-validated
/// checksum/binding before it reaches here; re-checked against
/// the supervisor's own escalation state). `served_by_nk` is the
/// only path to heart_backed; an answered-unserved ack proves the
/// NK endpoint answered with its own session truth, nothing more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NkAckProof {
    pub launch_id: String,
    pub epoch: u64,
    pub dependency_hash: String,
    pub request_seq: u64,
    pub served_by_nk: bool,
    /// v2 served door id (0 = none). Served requires a named
    /// door plus a nonempty answer payload whose SHA-256 the
    /// host recomputed; a bare served bit is refused.
    pub door: u64,
    pub answer_hash: String,
    pub answer_len: u64,
    pub session_complete: bool,
    pub nk_telemetry_seq: u64,
    pub nk_spawns: u64,
    pub nk_exits: u64,
    /// NK-alive session mask: logonui=1 dwm=2 userinit=4 explorer=8.
    pub session_mask: u64,
}

#[derive(Clone, Debug)]
pub enum Event {
    Launch(LaunchRequest),
    /// Membrane thread knocked; carries the epoch/hash it
    /// believes current. Mismatch = stale, serve refused.
    Knock { epoch: u64, dependency_hash: String, idempotency_key: u64,
            classification: String,
            /// Knock v2 launch binding carried by the caller;
            /// empty = legacy v1 knock (no binding claimed).
            launch_id: String },
    /// Caller fact: first real frame / ready signal observed.
    Ready { idempotency_key: u64 },
    /// NK/heart answered the escalation (proof-carrying).
    NkAck(NkAckProof),
    /// Caller fact: escalation could not be answered (no live
    /// NK endpoint / NK refused). Nothing was served; the
    /// attempt ends unserved and a corrected relaunch is a new
    /// launch, never a serve from stale knowledge.
    NkRefused,
    /// NKVC telemetry arrived. Journaled, state unchanged,
    /// effect None (Coalesced on duplicate/replayed seq).
    NkObservation(NkObservation),
    Crash,
    Exit { code: i32 },
    /// Safe-word stop: immediate, from any state, doors close.
    SafeWordStop,
    /// Explicit reset out of Stopped/CrashLoopFallback.
    /// Requires fresh consent; silence is not yes.
    Reset { consent: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    HoldSplash,
    ServeMembrane,
    ProjectWindow,
    EscalateNk,
    ShowFallbackNeverBlank,
    StopProgramCloseDoors,
    /// Duplicate latch write coalesced; no second serve.
    Coalesced,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct JournalEntry {
    pub seq: u64,
    pub from: State,
    pub to: State,
    pub event: &'static str,
    pub mode: Option<ModeLabel>,
    pub why: String,
}

/// Session processes whose truth is the NK/heart session
/// itself (strings_path.SESSION_PROCESSES, name-for-name).
const SESSION_PROCESSES: &[&str] = &[
    "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe",
    "logonui.exe", "dwm.exe", "lsass.exe", "services.exe",
    "svchost.exe", "userinit.exe", "explorer.exe", "sihost.exe",
];

/// Never-guess doors (strings_path.NEVER_GUESS, name-for-name):
/// cached knowledge never answers these; NK/heart decides.
const NEVER_GUESS: &[&str] = &[
    "state_changing_never_guess", "identity", "permission",
    "consent", "secrets", "irreversible", "license",
    "system_configuration", "remote_trust", "money_value",
    "safety_health", "network_anti_cheat", "kernel_driver_load",
    "activation_tamper",
];

/// Hard-refuse subset (safety gate, above heart fallback):
/// deliberately blocked, not escalated for a workaround.
/// Network anti-cheat must not work on RustyTree; a Windows
/// kernel driver is never loaded into the Linux host;
/// activation is never tampered with.
const HARD_REFUSE: &[&str] = &[
    "network_anti_cheat", "kernel_driver_load", "activation_tamper",
];

fn image_name(program: &str) -> String {
    program
        .replace('\\', "/")
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_lowercase()
}

/// Pure mirror of strings_path.classify_route's route+why,
/// given the knowledge header. Boss safety/consent gates are
/// applied by the supervisor before this is consulted for a
/// launch; hard-refuse is checked here too so a direct caller
/// cannot route around it.
pub fn classify(knowledge: &Knowledge, req: &LaunchRequest) -> (Route, String) {
    if HARD_REFUSE.contains(&req.classification.as_str()) {
        return (Route::FallbackNkHeart,
                format!("hard_refuse_{}", req.classification));
    }
    if knowledge.epoch != req.epoch {
        return (Route::FallbackNkHeart,
                "stale_epoch_fallback_nk_heart".into());
    }
    if knowledge.dependency_hash != req.dependency_hash {
        return (Route::FallbackNkHeart,
                "dependency_mismatch_fallback_nk_heart".into());
    }
    if NEVER_GUESS.contains(&req.classification.as_str()) {
        return (Route::FallbackNkHeart,
                format!("never_guess_{}", req.classification));
    }
    let name = image_name(&req.program);
    if SESSION_PROCESSES.contains(&name.as_str()) {
        let suffix = if knowledge.nk_session_complete {
            ""
        } else {
            "_nk_session_incomplete_no_userinit_explorer"
        };
        return (Route::Projection,
                format!("session_process_heart_owned{suffix}"));
    }
    if req.semantic_bail {
        return (Route::Projection, "semantic_bail_trace".into());
    }
    if let Some(ms) = req.timing_ms {
        if ms > req.timing_budget_ms {
            return (Route::Projection,
                    format!("timing_bail_{ms}ms_over_{}ms",
                            req.timing_budget_ms));
        }
    }
    let suffix = if knowledge.in_nk_graph {
        ""
    } else {
        "_nk_unobserved_grendel"
    };
    (Route::NativeString,
     format!("user_mode_current_knowledge_no_session_or_kernel_door{suffix}"))
}

pub struct Supervisor {
    state: State,
    knowledge: Knowledge,
    max_crashes: u32,
    crash_count: u32,
    journal: Vec<JournalEntry>,
    last_latch_key: Option<u64>,
    coalesced: u64,
    escalation_why: Option<String>,
    /// Knock epoch/dep of the live escalation; an NK ack must
    /// echo these exactly or it is not this escalation's answer.
    escalation_epoch: Option<u64>,
    escalation_dep: Option<String>,
    nk_acks: u64,
    launch_id: Option<String>,
    nk_observations: u64,
    nk_last_seq: Option<u64>,
    nk_gaps: u64,
    nk_boot_seen: bool,
    nk_spawns: u64,
    nk_exits: u64,
}

impl Supervisor {
    pub fn new(knowledge: Knowledge, max_crashes: u32) -> Self {
        Supervisor {
            state: State::Idle,
            knowledge,
            max_crashes: max_crashes.max(1),
            crash_count: 0,
            journal: Vec::new(),
            last_latch_key: None,
            coalesced: 0,
            escalation_why: None,
            escalation_epoch: None,
            escalation_dep: None,
            nk_acks: 0,
            launch_id: None,
            nk_observations: 0,
            nk_last_seq: None,
            nk_gaps: 0,
            nk_boot_seen: false,
            nk_spawns: 0,
            nk_exits: 0,
        }
    }

    pub fn state(&self) -> State { self.state }
    pub fn journal(&self) -> &[JournalEntry] { &self.journal }
    pub fn crash_count(&self) -> u32 { self.crash_count }
    pub fn coalesced(&self) -> u64 { self.coalesced }
    pub fn nk_observations(&self) -> u64 { self.nk_observations }
    pub fn nk_last_seq(&self) -> Option<u64> { self.nk_last_seq }
    pub fn nk_gaps(&self) -> u64 { self.nk_gaps }
    pub fn nk_boot_seen(&self) -> bool { self.nk_boot_seen }
    pub fn nk_acks(&self) -> u64 { self.nk_acks }
    pub fn nk_spawns(&self) -> u64 { self.nk_spawns }
    pub fn nk_exits(&self) -> u64 { self.nk_exits }

    pub fn mode_label(&self) -> Option<ModeLabel> {
        match self.state {
            State::ServingMembrane => Some(ModeLabel::MembraneNativeString),
            State::Projecting => Some(ModeLabel::ProjectionHeartWindow),
            State::EscalatingNk => Some(ModeLabel::FallbackNkHeart),
            State::Running { mode, .. } => Some(mode),
            State::CrashLoopFallback => Some(ModeLabel::CrashLoopFallback),
            State::Stopped => Some(ModeLabel::StoppedSafeWord),
            _ => None,
        }
    }

    fn transition(&mut self, to: State, event: &'static str, why: String) {
        let from = self.state;
        self.state = to;
        let seq = self.journal.len() as u64 + 1;
        let mode = self.mode_label();
        self.journal.push(JournalEntry { seq, from, to, event, mode, why });
    }

    fn refuse(reason: &str) -> Result<Effect, Refusal> {
        Err(Refusal { reason: reason.into() })
    }

    /// Latch coalescing: a repeated knock/ready with the same
    /// idempotency key is the same doorbell write, not a new
    /// request. Returns true when coalesced.
    fn latch(&mut self, key: u64) -> bool {
        if self.last_latch_key == Some(key) {
            self.coalesced += 1;
            true
        } else {
            self.last_latch_key = Some(key);
            false
        }
    }

    pub fn apply(&mut self, event: Event) -> Result<Effect, Refusal> {
        // NKVC observation: inbound telemetry, not a door.
        // Accepted in any state (incl. Stopped: doors stay
        // closed, effect None), journaled, state unchanged.
        // It is never an NkAck and never heart_backed.
        if let Event::NkObservation(obs) = event {
            if let Some(last) = self.nk_last_seq {
                if obs.seq <= last {
                    self.coalesced += 1;
                    return Ok(Effect::Coalesced);
                }
            }
            let gap = obs.gap_before
                || matches!(self.nk_last_seq,
                            Some(last) if obs.seq > last + 1);
            if gap {
                self.nk_gaps += 1;
            }
            self.nk_last_seq = Some(obs.seq);
            self.nk_observations += 1;
            match obs.event.as_str() {
                "boot" => self.nk_boot_seen = true,
                "process_spawn" => self.nk_spawns += 1,
                "process_exit" => self.nk_exits += 1,
                _ => {}
            }
            let state = self.state;
            let why = format!(
                "nkvc_observation_only_no_authority_seq{}_event{}_pid{}_status{}{}",
                obs.seq, obs.event, obs.pid, obs.status,
                if gap { "_gap_before" } else { "" });
            self.transition(state, "nk_observation", why);
            return Ok(Effect::None);
        }
        // Safety gate first: safe-word stop wins from any state.
        if let Event::SafeWordStop = event {
            if self.state == State::Stopped {
                return Ok(Effect::Coalesced);
            }
            self.transition(State::Stopped, "safe_word_stop",
                            "safe_word_stop_doors_closed".into());
            return Ok(Effect::StopProgramCloseDoors);
        }
        if self.state == State::Stopped {
            return match event {
                Event::Reset { consent: true } => {
                    self.crash_count = 0;
                    self.last_latch_key = None;
                    self.transition(State::Idle, "reset",
                                    "fresh_consent_reset".into());
                    Ok(Effect::None)
                }
                Event::Reset { consent: false } =>
                    Self::refuse("reset_requires_fresh_consent"),
                _ => Self::refuse("stopped_safe_word_no_doors"),
            };
        }

        match (self.state, event) {
            (State::Idle, Event::Launch(req))
            | (State::Exited { .. }, Event::Launch(req)) => {
                // Safety > consent > heart truth > budget.
                if HARD_REFUSE.contains(&req.classification.as_str()) {
                    return Self::refuse(&format!(
                        "hard_refuse_{}", req.classification));
                }
                if !req.consent {
                    return Self::refuse("consent_not_given");
                }
                self.launch_id = if req.launch_id.is_empty() {
                    None
                } else {
                    Some(req.launch_id.clone())
                };
                let (route, why) = classify(&self.knowledge, &req);
                self.transition(State::Classifying { route },
                                "launch", why);
                Ok(Effect::HoldSplash)
            }
            (State::Classifying { route }, Event::Knock {
                epoch, dependency_hash, idempotency_key,
                classification, launch_id }) => {
                if self.latch(idempotency_key) {
                    return Ok(Effect::Coalesced);
                }
                self.escalation_epoch = Some(epoch);
                self.escalation_dep = Some(dependency_hash.clone());
                self.transition(State::Knocking { route }, "knock",
                                "membrane_knock".into());
                // Knock classification binding: a never-guess door
                // arriving at knock time escalates even if launch
                // classified unknown. No serve bypass.
                if NEVER_GUESS.contains(&classification.as_str()) {
                    let why = format!("never_guess_{classification}");
                    self.escalation_why = Some(why.clone());
                    self.transition(State::EscalatingNk, "knock_never_guess", why);
                    return Ok(Effect::EscalateNk);
                }
                // Knock v2 launch binding: if the launch was
                // bound, the knock must carry the same id; a
                // mismatched/unbound knock is another launch's
                // doorbell, escalate unserved. Legacy launches
                // (no id) keep v1 behavior, claiming nothing.
                if let Some(expected) = &self.launch_id {
                    if &launch_id != expected {
                        let why = "launch_mismatch_fallback_nk_heart";
                        self.escalation_why = Some(why.into());
                        self.transition(State::EscalatingNk,
                                        "knock_launch_mismatch",
                                        why.into());
                        return Ok(Effect::EscalateNk);
                    }
                }
                // Heart-truth gate re-checked at the knock: a
                // stale knock is refused service and escalated,
                // never served from cached knowledge.
                if epoch != self.knowledge.epoch
                    || dependency_hash != self.knowledge.dependency_hash
                {
                    let why = if epoch != self.knowledge.epoch {
                        "stale_epoch_fallback_nk_heart"
                    } else {
                        "dependency_mismatch_fallback_nk_heart"
                    };
                    self.escalation_why = Some(why.into());
                    self.transition(State::EscalatingNk, "knock_stale",
                                    why.into());
                    return Ok(Effect::EscalateNk);
                }
                match route {
                    Route::NativeString => {
                        self.transition(State::ServingMembrane,
                                        "serve", "native_string".into());
                        Ok(Effect::ServeMembrane)
                    }
                    Route::Projection => {
                        self.transition(State::Projecting,
                                        "project", "projection".into());
                        Ok(Effect::ProjectWindow)
                    }
                    Route::FallbackNkHeart => {
                        self.escalation_why = self.journal.last()
                            .map(|e| e.why.clone());
                        self.transition(State::EscalatingNk,
                                        "escalate",
                                        "fallback_nk_heart".into());
                        Ok(Effect::EscalateNk)
                    }
                }
            }
            (State::ServingMembrane, Event::Ready { idempotency_key }) => {
                if self.latch(idempotency_key) {
                    return Ok(Effect::Coalesced);
                }
                self.transition(State::Running {
                    mode: ModeLabel::MembraneNativeString,
                    heart_backed: false,
                }, "ready", "first_frame_membrane_only".into());
                Ok(Effect::None)
            }
            (State::Projecting, Event::Ready { idempotency_key }) => {
                if self.latch(idempotency_key) {
                    return Ok(Effect::Coalesced);
                }
                self.transition(State::Running {
                    mode: ModeLabel::ProjectionHeartWindow,
                    heart_backed: false,
                }, "ready", "projection_frame".into());
                Ok(Effect::None)
            }
            (State::EscalatingNk, Event::NkAck(proof)) => {
                // Binding echo must match this escalation exactly:
                // launch (when bound), knock epoch, knock dep.
                // A mismatched ack is another escalation's answer
                // or a forgery; refused, state unchanged.
                if proof.request_seq == 0
                    || self.escalation_epoch != Some(proof.epoch)
                    || self.escalation_dep.as_deref()
                        != Some(proof.dependency_hash.as_str())
                    || matches!(&self.launch_id,
                                Some(expected) if &proof.launch_id != expected)
                {
                    return Self::refuse("nk_ack_binding_mismatch");
                }
                // NK must not claim a session its own mask denies.
                if proof.session_complete && proof.session_mask & 0b1100 != 0b1100 {
                    return Self::refuse("nk_ack_session_mask_contradiction");
                }
                // Served is a door answer, not a bit: named door,
                // nonempty payload, 64-hex nonzero answer hash.
                if proof.served_by_nk
                    && (proof.door == 0
                        || proof.answer_len == 0
                        || proof.answer_hash.len() != 64
                        || !proof.answer_hash.bytes()
                            .all(|b| b.is_ascii_hexdigit())
                        || proof.answer_hash.bytes().all(|b| b == b'0'))
                {
                    return Self::refuse(
                        "nk_ack_served_without_door_payload");
                }
                self.nk_acks += 1;
                let why = format!(
                    "nk_ack_req{}_nkseq{}_spawns{}_exits{}_mask{}_session_complete{}",
                    proof.request_seq, proof.nk_telemetry_seq,
                    proof.nk_spawns, proof.nk_exits,
                    proof.session_mask, proof.session_complete as u8);
                self.escalation_why = None;
                self.escalation_epoch = None;
                self.escalation_dep = None;
                if proof.served_by_nk {
                    // Only NK-served reaches Running heart-backed.
                    self.transition(State::Running {
                        mode: ModeLabel::FallbackNkHeart,
                        heart_backed: true,
                    }, "nk_ack", format!("{why}_served_by_nk_door{}_answer{}", proof.door, &proof.answer_hash[..8]));
                    Ok(Effect::None)
                } else {
                    // Answered unserved: NK endpoint live, session
                    // truth recorded, nothing served, attempt ends
                    // and a corrected relaunch is a new launch.
                    self.launch_id = None;
                    self.last_latch_key = None;
                    self.transition(State::Idle, "nk_ack",
                                    format!("{why}_answered_unserved"));
                    Ok(Effect::ShowFallbackNeverBlank)
                }
            }
            (State::EscalatingNk, Event::NkRefused) => {
                // Never-guess escalation must not be abandoned
                // without NK ack; only stale-knowledge attempts
                // may end unserved and relaunch corrected.
                match self.escalation_why.as_deref() {
                    Some("stale_epoch_fallback_nk_heart")
                    | Some("dependency_mismatch_fallback_nk_heart")
                    | Some("launch_mismatch_fallback_nk_heart") => {}
                    _ => return Self::refuse(
                        "nk_refused_requires_nk_ack_for_this_escalation"),
                }
                self.escalation_why = None;
                self.escalation_epoch = None;
                self.escalation_dep = None;
                self.launch_id = None;
                self.last_latch_key = None;
                self.transition(State::Idle, "nk_refused",
                                "nk_unavailable_nothing_served".into());
                Ok(Effect::ShowFallbackNeverBlank)
            }
            (State::Classifying { .. }, Event::Exit { code })
            | (State::Running { .. }, Event::Exit { code })
            | (State::ServingMembrane, Event::Exit { code })
            | (State::Projecting, Event::Exit { code })
            | (State::EscalatingNk, Event::Exit { code }) => {
                self.last_latch_key = None;
                self.transition(State::Exited { code }, "exit",
                                format!("exit_code_{code}"));
                Ok(Effect::None)
            }
            (State::Running { .. }, Event::Crash)
            | (State::ServingMembrane, Event::Crash)
            | (State::Projecting, Event::Crash)
            | (State::EscalatingNk, Event::Crash) => {
                self.crash_count += 1;
                self.last_latch_key = None;
                if self.crash_count >= self.max_crashes {
                    // Budget exhausted: labelled fallback, never
                    // a blank screen, no silent relaunch loop.
                    self.transition(State::CrashLoopFallback, "crash",
                                    format!("crash_loop_bound_{}_reached",
                                            self.max_crashes));
                    Ok(Effect::ShowFallbackNeverBlank)
                } else {
                    self.transition(State::Idle, "crash",
                                    format!("crash_{}_of_{}_relaunch_allowed",
                                            self.crash_count,
                                            self.max_crashes));
                    Ok(Effect::HoldSplash)
                }
            }
            (State::CrashLoopFallback, Event::Reset { consent }) => {
                if !consent {
                    return Self::refuse("reset_requires_fresh_consent");
                }
                self.crash_count = 0;
                self.transition(State::Idle, "reset",
                                "fresh_consent_reset".into());
                Ok(Effect::None)
            }
            (State::CrashLoopFallback, Event::Launch(_)) =>
                Self::refuse("crash_loop_fallback_reset_required"),
            (state, _) => Self::refuse(&format!(
                "invalid_transition_from_{state:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knowledge() -> Knowledge {
        Knowledge {
            epoch: 1,
            dependency_hash: "dep-hash".into(),
            in_nk_graph: false,
            nk_session_complete: false,
        }
    }

    fn req(program: &str) -> LaunchRequest {
        LaunchRequest {
            launch_id: String::new(),
            program: program.into(),
            epoch: 1,
            dependency_hash: "dep-hash".into(),
            classification: "unknown".into(),
            semantic_bail: false,
            timing_ms: None,
            timing_budget_ms: 5000,
            consent: true,
        }
    }

    fn knock(key: u64) -> Event {
        Event::Knock { epoch: 1, dependency_hash: "dep-hash".into(),
                       idempotency_key: key,
                       classification: "unknown".into(),
                       launch_id: String::new() }
    }

    #[test]
    fn native_string_full_path_membrane_labelled() {
        let mut s = Supervisor::new(knowledge(), 3);
        assert_eq!(s.apply(Event::Launch(req("charmap.exe"))),
                   Ok(Effect::HoldSplash));
        assert_eq!(s.state(),
                   State::Classifying { route: Route::NativeString });
        assert_eq!(s.apply(knock(1)), Ok(Effect::ServeMembrane));
        assert_eq!(s.mode_label(), Some(ModeLabel::MembraneNativeString));
        assert_eq!(s.apply(Event::Ready { idempotency_key: 2 }),
                   Ok(Effect::None));
        // Membrane run is never labelled heart-backed.
        assert_eq!(s.state(), State::Running {
            mode: ModeLabel::MembraneNativeString, heart_backed: false });
        assert_eq!(s.apply(Event::Exit { code: 0 }), Ok(Effect::None));
        assert_eq!(s.state(), State::Exited { code: 0 });
    }

    #[test]
    fn session_process_projects_not_native() {
        for prog in ["explorer.exe", "LogonUI.exe",
                     "C:\\Windows\\explorer.exe"] {
            let (route, why) = classify(&knowledge(), &req(prog));
            assert_eq!(route, Route::Projection, "{prog}");
            assert!(why.contains("nk_session_incomplete"), "{why}");
        }
    }

    #[test]
    fn stale_epoch_and_hash_fall_back_exact_reasons() {
        let mut r = req("charmap.exe");
        r.epoch = 2;
        assert_eq!(classify(&knowledge(), &r),
                   (Route::FallbackNkHeart,
                    "stale_epoch_fallback_nk_heart".into()));
        let mut r = req("charmap.exe");
        r.dependency_hash = "other".into();
        assert_eq!(classify(&knowledge(), &r).1,
                   "dependency_mismatch_fallback_nk_heart");
    }

    #[test]
    fn stale_knock_refused_serve_escalates() {
        // Mirrors the live negative knock: stale epoch refused,
        // stub not served.
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        let fx = s.apply(Event::Knock {
            epoch: 2, dependency_hash: "dep-hash".into(),
            idempotency_key: 1,
            classification: "unknown".into(), launch_id: String::new() }).unwrap();
        assert_eq!(fx, Effect::EscalateNk);
        assert_eq!(s.state(), State::EscalatingNk);
        assert_eq!(s.mode_label(), Some(ModeLabel::FallbackNkHeart));
    }

    #[test]
    fn never_guess_falls_back_hard_refuse_refused() {
        let mut r = req("charmap.exe");
        r.classification = "identity".into();
        assert_eq!(classify(&knowledge(), &r),
                   (Route::FallbackNkHeart, "never_guess_identity".into()));
        // Safety gate: hard-refuse is refused at launch, not
        // escalated looking for a workaround.
        let mut s = Supervisor::new(knowledge(), 3);
        let mut r = req("game.exe");
        r.classification = "network_anti_cheat".into();
        assert_eq!(s.apply(Event::Launch(r)).unwrap_err().reason,
                   "hard_refuse_network_anti_cheat");
        assert_eq!(s.state(), State::Idle);
    }

    #[test]
    fn consent_gate_before_heart_truth() {
        let mut s = Supervisor::new(knowledge(), 3);
        let mut r = req("charmap.exe");
        r.consent = false;
        r.epoch = 99; // stale too; consent refusal wins (boss order)
        assert_eq!(s.apply(Event::Launch(r)).unwrap_err().reason,
                   "consent_not_given");
    }

    #[test]
    fn semantic_and_timing_bail_project() {
        let mut r = req("charmap.exe");
        r.semantic_bail = true;
        assert_eq!(classify(&knowledge(), &r).0, Route::Projection);
        let mut r = req("charmap.exe");
        r.timing_ms = Some(6000);
        let (route, why) = classify(&knowledge(), &r);
        assert_eq!(route, Route::Projection);
        assert_eq!(why, "timing_bail_6000ms_over_5000ms");
    }

    #[test]
    fn nk_unobserved_grendel_named() {
        let (_, why) = classify(&knowledge(), &req("charmap.exe"));
        assert!(why.ends_with("_nk_unobserved_grendel"), "{why}");
        let mut k = knowledge();
        k.in_nk_graph = true;
        let (_, why) = classify(&k, &req("charmap.exe"));
        assert!(!why.contains("grendel"), "{why}");
    }

    #[test]
    fn crash_loop_bound_never_blank_then_reset() {
        let mut s = Supervisor::new(knowledge(), 3);
        for i in 0..3 {
            s.apply(Event::Launch(req("charmap.exe"))).unwrap();
            s.apply(knock(10 + i)).unwrap();
            let fx = s.apply(Event::Crash).unwrap();
            if i < 2 {
                assert_eq!(fx, Effect::HoldSplash);
                assert_eq!(s.state(), State::Idle);
            } else {
                assert_eq!(fx, Effect::ShowFallbackNeverBlank);
                assert_eq!(s.state(), State::CrashLoopFallback);
                assert_eq!(s.mode_label(),
                           Some(ModeLabel::CrashLoopFallback));
            }
        }
        assert_eq!(s.crash_count(), 3);
        assert!(s.apply(Event::Launch(req("charmap.exe"))).is_err());
        assert!(s.apply(Event::Reset { consent: false }).is_err());
        assert_eq!(s.apply(Event::Reset { consent: true }),
                   Ok(Effect::None));
        assert_eq!(s.crash_count(), 0);
        assert_eq!(s.state(), State::Idle);
    }

    #[test]
    fn safe_word_stop_any_state_doors_closed() {
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        s.apply(knock(1)).unwrap();
        s.apply(Event::Ready { idempotency_key: 2 }).unwrap();
        assert_eq!(s.apply(Event::SafeWordStop),
                   Ok(Effect::StopProgramCloseDoors));
        assert_eq!(s.mode_label(), Some(ModeLabel::StoppedSafeWord));
        assert!(s.apply(Event::Launch(req("charmap.exe"))).is_err());
        assert!(s.apply(Event::Reset { consent: false }).is_err());
        assert_eq!(s.apply(Event::Reset { consent: true }),
                   Ok(Effect::None));
        assert_eq!(s.state(), State::Idle);
    }

    #[test]
    fn latch_coalesces_duplicate_knock_and_ready() {
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        assert_eq!(s.apply(knock(7)), Ok(Effect::ServeMembrane));
        // Same latch key again in ServingMembrane: invalid
        // transition, not a second serve. Ready with the knock's
        // key coalesces instead of double-transitioning.
        assert_eq!(s.apply(Event::Ready { idempotency_key: 7 }),
                   Ok(Effect::Coalesced));
        assert_eq!(s.state(), State::ServingMembrane);
        assert_eq!(s.coalesced(), 1);
        assert_eq!(s.apply(Event::Ready { idempotency_key: 8 }),
                   Ok(Effect::None));
        assert!(matches!(s.state(), State::Running { .. }));
    }

    #[test]
    fn escalation_running_only_on_nk_ack() {
        let mut s = Supervisor::new(knowledge(), 3);
        let mut r = req("charmap.exe");
        r.classification = "secrets".into();
        s.apply(Event::Launch(r)).unwrap();
        assert_eq!(s.apply(knock(1)), Ok(Effect::EscalateNk));
        // Ready alone cannot fake an NK answer.
        assert!(s.apply(Event::Ready { idempotency_key: 2 }).is_err());
        assert_eq!(s.apply(Event::NkAck(NkAckProof {
            launch_id: String::new(), epoch: 1,
            dependency_hash: "dep-hash".into(), request_seq: 1,
            served_by_nk: true, door: 1,
            answer_hash: "a".repeat(64), answer_len: 26,
            session_complete: true,
            nk_telemetry_seq: 74, nk_spawns: 50, nk_exits: 23,
            session_mask: 0b1111 })),
            Ok(Effect::None));
        assert_eq!(s.state(), State::Running {
            mode: ModeLabel::FallbackNkHeart, heart_backed: true });
        assert_eq!(s.nk_acks(), 1);
    }

    #[test]
    fn nk_ack_answered_unserved_ends_attempt_not_heart_backed() {
        // Live NK shape: stale knock escalates, NK answers with
        // its own session truth (logonui+dwm alive, no userinit/
        // explorer, served=false). Attempt ends unserved; a
        // corrected relaunch serves membrane-labelled.
        let mut s = Supervisor::new(knowledge(), 3);
        let mut r = req("charmap.exe");
        r.launch_id = "launch-abc".into();
        s.apply(Event::Launch(r)).unwrap();
        assert_eq!(s.apply(Event::Knock {
            epoch: 2, dependency_hash: "dep-hash".into(),
            idempotency_key: 1, classification: "unknown".into(),
            launch_id: "launch-abc".into() }),
            Ok(Effect::EscalateNk));
        // Wrong epoch echo: not this escalation's answer.
        let mut proof = NkAckProof {
            launch_id: "launch-abc".into(), epoch: 1,
            dependency_hash: "dep-hash".into(), request_seq: 1,
            served_by_nk: false, door: 0,
            answer_hash: String::new(), answer_len: 0,
            session_complete: false,
            nk_telemetry_seq: 3, nk_spawns: 1, nk_exits: 1,
            session_mask: 0b0011 };
        assert!(s.apply(Event::NkAck(proof.clone())).is_err());
        assert_eq!(s.state(), State::EscalatingNk);
        proof.epoch = 2;
        assert_eq!(s.apply(Event::NkAck(proof)),
                   Ok(Effect::ShowFallbackNeverBlank));
        assert_eq!(s.state(), State::Idle);
        assert!(s.journal().last().unwrap().why
            .contains("answered_unserved"));
        let mut r = req("charmap.exe");
        r.launch_id = "launch-abc".into();
        s.apply(Event::Launch(r)).unwrap();
        assert_eq!(s.apply(Event::Knock {
            epoch: 1, dependency_hash: "dep-hash".into(),
            idempotency_key: 2, classification: "unknown".into(),
            launch_id: "launch-abc".into() }),
            Ok(Effect::ServeMembrane));
    }

    #[test]
    fn nk_ack_served_bit_without_door_payload_refused() {
        let mut s = Supervisor::new(knowledge(), 3);
        let mut r = req("charmap.exe");
        r.classification = "secrets".into();
        s.apply(Event::Launch(r)).unwrap();
        assert_eq!(s.apply(knock(1)), Ok(Effect::EscalateNk));
        assert!(s.apply(Event::NkAck(NkAckProof {
            launch_id: String::new(), epoch: 1,
            dependency_hash: "dep-hash".into(), request_seq: 1,
            served_by_nk: true, door: 0,
            answer_hash: String::new(), answer_len: 0,
            session_complete: false,
            nk_telemetry_seq: 74, nk_spawns: 50, nk_exits: 23,
            session_mask: 0b0011 })).is_err());
        assert_eq!(s.state(), State::EscalatingNk);
        assert_eq!(s.nk_acks(), 0);
    }

    #[test]
    fn nk_refused_ends_attempt_unserved_relaunch_allowed() {
        // Live shape: stale knock escalates, no NK endpoint
        // answers, nothing served; corrected relaunch is new.
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        let fx = s.apply(Event::Knock {
            epoch: 2, dependency_hash: "dep-hash".into(),
            idempotency_key: 1,
            classification: "unknown".into(), launch_id: String::new() }).unwrap();
        assert_eq!(fx, Effect::EscalateNk);
        assert_eq!(s.apply(Event::NkRefused),
                   Ok(Effect::ShowFallbackNeverBlank));
        assert_eq!(s.state(), State::Idle);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        assert_eq!(s.apply(knock(2)), Ok(Effect::ServeMembrane));
    }

    #[test]
    fn knock_never_guess_escalates_and_cannot_be_abandoned() {
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        let fx = s.apply(Event::Knock {
            epoch: 1, dependency_hash: "dep-hash".into(),
            idempotency_key: 1,
            classification: "identity".into(), launch_id: String::new() }).unwrap();
        assert_eq!(fx, Effect::EscalateNk);
        assert!(s.apply(Event::NkRefused).is_err());
        assert_eq!(s.state(), State::EscalatingNk);
    }

    #[test]
    fn journal_is_append_only_monotonic() {
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        s.apply(knock(1)).unwrap();
        s.apply(Event::Ready { idempotency_key: 2 }).unwrap();
        s.apply(Event::Exit { code: 0 }).unwrap();
        let seqs: Vec<u64> = s.journal().iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
        assert_eq!(s.journal()[0].event, "launch");
        assert_eq!(s.journal()[4].event, "exit");
    }

    fn obs(seq: u64, event: &str) -> Event {
        Event::NkObservation(NkObservation {
            seq, event: event.into(), pid: 264, tid: 268,
            status: 0, value: 0, gap_before: false })
    }

    #[test]
    fn nkvc_observations_journaled_state_unchanged() {
        // Real channel-proof shape: boot, spawn, exit seq 1-3.
        let mut s = Supervisor::new(knowledge(), 3);
        for (seq, ev) in [(1, "boot"), (2, "process_spawn"),
                          (3, "process_exit")] {
            assert_eq!(s.apply(obs(seq, ev)), Ok(Effect::None));
            assert_eq!(s.state(), State::Idle);
        }
        assert_eq!(s.nk_observations(), 3);
        assert_eq!(s.nk_last_seq(), Some(3));
        assert_eq!(s.nk_gaps(), 0);
        assert!(s.nk_boot_seen());
        assert_eq!((s.nk_spawns(), s.nk_exits()), (1, 1));
        assert_eq!(s.journal().len(), 3);
        assert!(s.journal()[0].why
            .contains("nkvc_observation_only_no_authority"));
        // Program path still opens membrane-labelled after.
        s.apply(Event::Launch(req("charmap.exe"))).unwrap();
        assert_eq!(s.apply(knock(1)), Ok(Effect::ServeMembrane));
        s.apply(Event::Ready { idempotency_key: 2 }).unwrap();
        assert_eq!(s.state(), State::Running {
            mode: ModeLabel::MembraneNativeString,
            heart_backed: false });
    }

    #[test]
    fn nkvc_gap_duplicate_and_no_ack() {
        let mut s = Supervisor::new(knowledge(), 3);
        s.apply(obs(1, "boot")).unwrap();
        // Duplicate/replayed seq coalesces, not double-counted.
        assert_eq!(s.apply(obs(1, "boot")), Ok(Effect::Coalesced));
        assert_eq!(s.nk_observations(), 1);
        // Seq jump = visible gap, still observation only.
        s.apply(obs(5, "process_spawn")).unwrap();
        assert_eq!(s.nk_gaps(), 1);
        // Observation never acks an escalation.
        let mut r = req("charmap.exe");
        r.classification = "secrets".into();
        s.apply(Event::Launch(r)).unwrap();
        assert_eq!(s.apply(knock(1)), Ok(Effect::EscalateNk));
        assert_eq!(s.apply(obs(6, "process_spawn")), Ok(Effect::None));
        assert_eq!(s.state(), State::EscalatingNk);
        assert!(s.apply(Event::Ready { idempotency_key: 2 }).is_err());
        // Stopped: telemetry journaled, doors stay closed.
        s.apply(Event::SafeWordStop).unwrap();
        assert_eq!(s.apply(obs(7, "process_exit")), Ok(Effect::None));
        assert_eq!(s.state(), State::Stopped);
        assert!(s.apply(Event::Launch(req("charmap.exe"))).is_err());
    }

    #[test]
    fn invalid_transitions_refused_not_faked() {
        let mut s = Supervisor::new(knowledge(), 3);
        assert!(s.apply(knock(1)).is_err());
        assert!(s.apply(Event::Ready { idempotency_key: 1 }).is_err());
        assert!(s.apply(Event::Crash).is_err());
        assert_eq!(s.state(), State::Idle);
        assert!(s.journal().is_empty());
    }

    #[test]
    fn knock_v2_launch_binding_mismatch_escalates_unserved() {
        let mut s = Supervisor::new(knowledge(), 3);
        let mut r = req("charmap.exe");
        r.launch_id = "launch-abc".into();
        s.apply(Event::Launch(r)).unwrap();
        // Unbound (v1) knock against a bound launch: escalate.
        assert_eq!(s.apply(knock(1)), Ok(Effect::EscalateNk));
        assert_eq!(s.journal().last().unwrap().why,
                   "launch_mismatch_fallback_nk_heart");
        // Abandonable like stale: nothing served, relaunch.
        assert_eq!(s.apply(Event::NkRefused),
                   Ok(Effect::ShowFallbackNeverBlank));
        let mut r = req("charmap.exe");
        r.launch_id = "launch-abc".into();
        s.apply(Event::Launch(r)).unwrap();
        assert_eq!(s.apply(Event::Knock {
            epoch: 1, dependency_hash: "dep-hash".into(),
            idempotency_key: 2, classification: "unknown".into(),
            launch_id: "launch-abc".into() }),
            Ok(Effect::ServeMembrane));
    }
}
