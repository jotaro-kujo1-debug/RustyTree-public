//! rt-supervisor: live stdin/stdout front-end for the program
//! strings Supervisor state machine (src/supervisor.rs).
//!
//! One process = one session supervisor (crash-loop bound and
//! journal persist across launch attempts). The Python
//! membraned handler is the caller: it sends launch/knock and
//! executes the returned effect (serve membrane-local, project,
//! escalate NK, fallback). This process owns lifecycle only;
//! classification semantics are supervisor::classify (mirror of
//! strings_path.py), knowledge is epoch+dependency-hash gated,
//! NK/heart remains authority and is never written here.
//!
//! Line protocol (values are single tokens, no spaces):
//!   init epoch=N dep=HEX in_nk=0|1 session_complete=0|1 max_crashes=N
//!   launch program=NAME epoch=N dep=HEX classification=TOKEN launch_id=ID?
//!          consent=0|1 semantic_bail=0|1 timing_ms=N|- timing_budget_ms=N
//!   knock epoch=N dep=HEX key=N classification=TOKEN launch_id=ID?
//!   ready key=N
//!   nk_ack launch_id=ID epoch=N dep=HEX request_seq=N served=0|1
//!          door=N answer_hash=HEX|- answer_len=N answer_type=N
//!          answer_hex=HEX|- session_complete=0|1 nk_seq=N
//!          spawns=N exits=N mask=N
//!          (proof-carrying NK answer; served=1 is the only
//!          heart_backed path, answered-unserved ends attempt.
//!          Also submits the NK-emitted arm to the arm journal:
//!          served payload hash is revalidated fail-closed
//!          before the supervisor transition, membrane ACKs the
//!          arm, unserved arms are NACKed terminal.)
//!   arm_complete launch_id=ID epoch=N request_seq=N
//!          (membrane consumed the served payload: ACK ->
//!          PROCESSING -> COMPLETED; only then arm_heart_backed)
//!   arm_nack launch_id=ID epoch=N request_seq=N
//!          (membrane refused / did not consume the arm)
//!   nk_refused
//!   nk_obs seq=N event=TOKEN pid=N tid=N status=N value=N gap=0|1
//!          (NKVC telemetry, observation only: journaled, state
//!          unchanged, never an ack / heart_backed)
//!   crash
//!   exit code=N
//!   safe_word_stop
//!   reset consent=0|1
//!   state
//! Response, one line per command:
//!   ok=1 effect=ServeMembrane state=ServingMembrane
//!        mode=membrane_native_string why=native_string seq=N
//!   ok=0 refusal=REASON state=Idle mode=none why=REASON seq=N

use std::collections::HashMap;
use std::io::{BufRead, Write};

use orakernel::arm_codec::{ArmFrame, ArmJournal, ArmKey, ArmStatus, EvidenceLevel, Nucleus};
use orakernel::supervisor::{
    Effect, Event, Knowledge, LaunchRequest, NkAckProof, NkObservation, Supervisor,
};

fn parse_kv(parts: &[&str]) -> HashMap<String, String> {
    parts
        .iter()
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn get<'a>(kv: &'a HashMap<String, String>, key: &str) -> Result<&'a str, String> {
    kv.get(key)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("missing_{key}"))
}

fn get_u64(kv: &HashMap<String, String>, key: &str) -> Result<u64, String> {
    get(kv, key)?.parse().map_err(|_| format!("bad_{key}"))
}

fn get_bool(kv: &HashMap<String, String>, key: &str) -> Result<bool, String> {
    match get(kv, key)? {
        "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        _ => Err(format!("bad_{key}")),
    }
}

fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::HoldSplash => "HoldSplash",
        Effect::ServeMembrane => "ServeMembrane",
        Effect::ProjectWindow => "ProjectWindow",
        Effect::EscalateNk => "EscalateNk",
        Effect::ShowFallbackNeverBlank => "ShowFallbackNeverBlank",
        Effect::StopProgramCloseDoors => "StopProgramCloseDoors",
        Effect::Coalesced => "Coalesced",
        Effect::None => "None",
    }
}

fn arm_fields(journal: &ArmJournal, last: &Option<ArmKey>) -> String {
    let status = last
        .as_ref()
        .and_then(|k| journal.status(k))
        .map(|st| format!("{st:?}"))
        .unwrap_or_else(|| "none".into());
    let heart = last
        .as_ref()
        .map(|k| journal.heart_backed(k) as u8)
        .unwrap_or(0);
    format!(
        "arm_entries={} arm_status={} arm_heart_backed={} arm_chain={}",
        journal.entries().len(),
        status,
        heart,
        journal.verify_chain() as u8
    )
}

fn respond(
    sup: &Supervisor,
    journal: &ArmJournal,
    last_arm: &Option<ArmKey>,
    result: Result<Effect, String>,
) -> String {
    let mode = sup.mode_label().map(|m| m.as_str()).unwrap_or("none");
    let seq = sup.journal().last().map(|e| e.seq).unwrap_or(0);
    // State Debug may contain spaces/braces; squash to one token.
    let state: String = format!("{:?}", sup.state())
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    match result {
        Ok(effect) => {
            let why = sup
                .journal()
                .last()
                .map(|e| e.why.clone())
                .unwrap_or_else(|| "none".into());
            format!(
                "ok=1 effect={} state={} mode={} why={} seq={} \
                 nk_obs={} nk_last_seq={} nk_gaps={} nk_boot={} nk_acks={} {}",
                effect_name(effect),
                state,
                mode,
                why,
                seq,
                sup.nk_observations(),
                sup.nk_last_seq().unwrap_or(0),
                sup.nk_gaps(),
                sup.nk_boot_seen() as u8,
                sup.nk_acks(),
                arm_fields(journal, last_arm)
            )
        }
        Err(reason) => format!(
            "ok=0 refusal={} state={} mode={} why={} seq={} \
             nk_obs={} nk_last_seq={} nk_gaps={} nk_boot={} nk_acks={} {}",
            reason,
            state,
            mode,
            reason,
            seq,
            sup.nk_observations(),
            sup.nk_last_seq().unwrap_or(0),
            sup.nk_gaps(),
            sup.nk_boot_seen() as u8,
            sup.nk_acks(),
            arm_fields(journal, last_arm)
        ),
    }
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    if s == "-" || s.is_empty() {
        return Ok(Vec::new());
    }
    if s.len() % 2 != 0 {
        return Err("bad_answer_hex".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| "bad_answer_hex".to_string()))
        .collect()
}

/// Build the NK-emitted arm for an nk_ack command. Served arms
/// carry door+payload+hash and must validate (canonical NKAA v2
/// hash recomputes) or the whole ack is refused fail-closed;
/// answered-unserved is a knowledge arm with no door/payload.
fn arm_frame_from_ack(kv: &HashMap<String, String>) -> Result<ArmFrame, String> {
    let served = get_bool(kv, "served")?;
    let payload = decode_hex(kv.get("answer_hex").map(|s| s.as_str()).unwrap_or("-"))?;
    let answer_len: usize = kv
        .get("answer_len")
        .map(|v| v.parse().map_err(|_| "bad_answer_len".to_string()))
        .transpose()?
        .unwrap_or(0);
    if served && payload.len() != answer_len {
        return Err("arm_payload_len_mismatch".into());
    }
    let frame = ArmFrame {
        launch_id: kv.get("launch_id").cloned().unwrap_or_default(),
        epoch: get_u64(kv, "epoch")?,
        dep_hash: get(kv, "dep")?.to_string(),
        request_seq: get_u64(kv, "request_seq")?,
        door: if served {
            kv.get("door")
                .map(|v| v.parse().map_err(|_| "bad_door".to_string()))
                .transpose()?
                .unwrap_or(0)
        } else {
            0
        },
        origin: Nucleus::NkMic,
        evidence: if served {
            EvidenceLevel::Served
        } else {
            EvidenceLevel::Knowledge
        },
        payload: if served { payload } else { Vec::new() },
        answer_type: kv
            .get("answer_type")
            .map(|v| v.parse().map_err(|_| "bad_answer_type".to_string()))
            .transpose()?
            .unwrap_or(0),
        answer_hash: if served {
            kv.get("answer_hash").filter(|v| v.as_str() != "-").cloned()
        } else {
            None
        },
    };
    frame.validate().map_err(|e| format!("arm_invalid_{e:?}"))?;
    Ok(frame)
}

fn arm_key_from_kv(kv: &HashMap<String, String>) -> Result<ArmKey, String> {
    Ok(ArmKey {
        launch_id: get(kv, "launch_id")?.to_string(),
        epoch: get_u64(kv, "epoch")?,
        request_seq: get_u64(kv, "request_seq")?,
    })
}

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut sup: Option<Supervisor> = None;
    let mut journal = ArmJournal::new();
    let mut last_arm: Option<ArmKey> = None;
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        let cmd = parts[0];
        let kv = parse_kv(&parts[1..]);
        let out = if cmd == "init" {
            match (|| -> Result<Supervisor, String> {
                Ok(Supervisor::new(
                    Knowledge {
                        epoch: get_u64(&kv, "epoch")?,
                        dependency_hash: get(&kv, "dep")?.to_string(),
                        in_nk_graph: get_bool(&kv, "in_nk")?,
                        nk_session_complete: get_bool(&kv, "session_complete")?,
                    },
                    get_u64(&kv, "max_crashes")? as u32,
                ))
            })() {
                Ok(s) => {
                    sup = Some(s);
                    respond(sup.as_ref().unwrap(), &journal, &last_arm, Ok(Effect::None))
                }
                Err(e) => format!("ok=0 refusal={e} state=Uninit mode=none why={e} seq=0"),
            }
        } else if let Some(s) = sup.as_mut() {
            let event: Result<Option<Event>, String> = (|| {
                Ok(Some(match cmd {
                    "launch" => Event::Launch(LaunchRequest {
                        launch_id: kv.get("launch_id").cloned().unwrap_or_default(),
                        program: get(&kv, "program")?.to_string(),
                        epoch: get_u64(&kv, "epoch")?,
                        dependency_hash: get(&kv, "dep")?.to_string(),
                        classification: get(&kv, "classification")?.to_string(),
                        semantic_bail: get_bool(&kv, "semantic_bail")?,
                        timing_ms: match get(&kv, "timing_ms")? {
                            "-" => None,
                            v => Some(v.parse().map_err(|_| "bad_timing_ms".to_string())?),
                        },
                        timing_budget_ms: get_u64(&kv, "timing_budget_ms")?,
                        consent: get_bool(&kv, "consent")?,
                    }),
                    "knock" => Event::Knock {
                        epoch: get_u64(&kv, "epoch")?,
                        dependency_hash: get(&kv, "dep")?.to_string(),
                        idempotency_key: get_u64(&kv, "key")?,
                        classification: kv
                            .get("classification")
                            .cloned()
                            .unwrap_or_else(|| "unknown".into()),
                        launch_id: kv.get("launch_id").cloned().unwrap_or_default(),
                    },
                    "ready" => Event::Ready {
                        idempotency_key: get_u64(&kv, "key")?,
                    },
                    "nk_ack" => Event::NkAck(NkAckProof {
                        launch_id: kv.get("launch_id").cloned().unwrap_or_default(),
                        epoch: get_u64(&kv, "epoch")?,
                        dependency_hash: get(&kv, "dep")?.to_string(),
                        request_seq: get_u64(&kv, "request_seq")?,
                        served_by_nk: get_bool(&kv, "served")?,
                        door: kv
                            .get("door")
                            .map(|v| v.parse().map_err(|_| "bad_door".to_string()))
                            .transpose()?
                            .unwrap_or(0),
                        answer_hash: kv
                            .get("answer_hash")
                            .filter(|v| v.as_str() != "-")
                            .cloned()
                            .unwrap_or_default(),
                        answer_len: kv
                            .get("answer_len")
                            .map(|v| v.parse().map_err(|_| "bad_answer_len".to_string()))
                            .transpose()?
                            .unwrap_or(0),
                        session_complete: get_bool(&kv, "session_complete")?,
                        nk_telemetry_seq: get_u64(&kv, "nk_seq")?,
                        nk_spawns: get_u64(&kv, "spawns")?,
                        nk_exits: get_u64(&kv, "exits")?,
                        session_mask: get_u64(&kv, "mask")?,
                    }),
                    "nk_refused" => Event::NkRefused,
                    "nk_obs" => Event::NkObservation(NkObservation {
                        seq: get_u64(&kv, "seq")?,
                        event: get(&kv, "event")?.to_string(),
                        pid: get_u64(&kv, "pid")?,
                        tid: get_u64(&kv, "tid")?,
                        status: get(&kv, "status")?
                            .parse()
                            .map_err(|_| "bad_status".to_string())?,
                        value: get_u64(&kv, "value")?,
                        gap_before: get_bool(&kv, "gap")?,
                    }),
                    "crash" => Event::Crash,
                    "exit" => Event::Exit {
                        code: get(&kv, "code")?
                            .parse()
                            .map_err(|_| "bad_code".to_string())?,
                    },
                    "safe_word_stop" => Event::SafeWordStop,
                    "reset" => Event::Reset {
                        consent: get_bool(&kv, "consent")?,
                    },
                    "state" => return Ok(None),
                    _ => return Err(format!("unknown_command_{cmd}")),
                }))
            })();
            if cmd == "arm_complete" || cmd == "arm_nack" {
                let r = (|| -> Result<Effect, String> {
                    let key = arm_key_from_kv(&kv)?;
                    last_arm = Some(key.clone());
                    match (cmd, journal.status(&key)) {
                        ("arm_complete", Some(ArmStatus::Completed)) => {}
                        ("arm_complete", Some(ArmStatus::Acked)) => {
                            journal
                                .begin_processing(&key, Nucleus::MembraneMac)
                                .map_err(|e| format!("arm_journal_{e:?}"))?;
                            journal
                                .complete(&key, Nucleus::MembraneMac)
                                .map_err(|e| format!("arm_journal_{e:?}"))?;
                        }
                        ("arm_complete", Some(ArmStatus::Processing)) => {
                            journal
                                .complete(&key, Nucleus::MembraneMac)
                                .map_err(|e| format!("arm_journal_{e:?}"))?;
                        }
                        ("arm_nack", Some(ArmStatus::Nacked)) => {}
                        ("arm_nack", Some(_)) => {
                            journal
                                .nack(&key, Nucleus::MembraneMac)
                                .map_err(|e| format!("arm_journal_{e:?}"))?;
                        }
                        _ => return Err("arm_unknown_or_illegal".into()),
                    }
                    Ok(Effect::None)
                })();
                respond(s, &journal, &last_arm, r)
            } else {
                match event {
                    Ok(Some(ev)) => {
                        // nk_ack: build+validate the NK arm first;
                        // a served ack whose payload/hash does not
                        // recompute is refused before any transition.
                        let arm = if cmd == "nk_ack" {
                            arm_frame_from_ack(&kv).map(Some)
                        } else {
                            Ok(None)
                        };
                        let r = match arm {
                            Err(e) => Err(e),
                            Ok(arm) => {
                                let r = s.apply(ev).map_err(|r| r.reason);
                                match (r, arm) {
                                    (Ok(effect), Some(frame)) => {
                                        let key = frame.key();
                                        last_arm = Some(key.clone());
                                        let served = frame.evidence == EvidenceLevel::Served;
                                        let jr = journal
                                            .submit(frame)
                                            .and_then(|_| journal.ack(&key, Nucleus::MembraneMac))
                                            .and_then(|_| {
                                                if served {
                                                    Ok(
                                                orakernel::arm_codec::JournalOutcome::Recorded,
                                            )
                                                } else {
                                                    journal.nack(&key, Nucleus::MembraneMac)
                                                }
                                            });
                                        match jr {
                                            Ok(_) => Ok(effect),
                                            Err(e) => Err(format!("arm_journal_{e:?}")),
                                        }
                                    }
                                    (r, _) => r,
                                }
                            }
                        };
                        respond(s, &journal, &last_arm, r)
                    }
                    Ok(None) => respond(s, &journal, &last_arm, Ok(Effect::None)),
                    Err(e) => respond(s, &journal, &last_arm, Err(e)),
                }
            }
        } else {
            "ok=0 refusal=not_initialized state=Uninit mode=none why=not_initialized seq=0"
                .to_string()
        };
        if writeln!(stdout, "{out}").is_err() || stdout.flush().is_err() {
            break;
        }
    }
}
