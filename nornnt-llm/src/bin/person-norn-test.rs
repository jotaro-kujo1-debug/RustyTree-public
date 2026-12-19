//! person-norn-test — does the Norn *really* become a person?
//!
//! v1 (hybrid-norn-test) proved the learning loop: the Norn learns a
//! diagnosis and recognizes the same *kind* of crash again. This test
//! proves the three things v1 was missing, from the user's own
//! argument — episodic memory, a prefrontal gate, and drives inside
//! the decision — plus the two loops that make it a person over time
//! (arbitration + sleep consolidation):
//!
//!   (a) IDENTITY: same signature, two different instances -> two
//!       episodes. recall by instance separates them; recall by
//!       signature groups them. "That Grendel" vs "a Grendel".
//!   (b) SEQUENCE / NARRATIVE: events recorded in order, recallable
//!       in order, tellable as a story: A then B then C.
//!   (c) PFC: working memory holds 4, drops the weakest on overload;
//!       winner-take-all suppresses the rest; suppression COSTS
//!       (stress rises — the gate suffers, it is not a free scheduler).
//!   (d) UNIFIED TICK: the same event with different drive levels
//!       gives a different decision; the same drives give the same
//!       decision (deterministic — the drives ARE the input, not noise).
//!   (e) SLEEP: offline replay consolidates long-term weights
//!       (mean LTW rises) with no sensory input.
//!   (f) ARBITRATION: a novel kind with a close decision wakes the
//!       slow loop; a familiar kind with a brand-new instance does
//!       NOT (diagnosis reused, new episode recorded, 0 model calls).
//!   (g) PERSISTENCE: save/load roundtrip keeps episodes, narrative,
//!       PFC state, and the sequence number.
//!
//! The model part (f, investigate) runs only if Ollama is up; the
//! rest of the test does not need it. Run from the crate dir:
//!   cargo run --bin person-norn-test

use nornnt::drives::drive;
use nornnt::ApiEvent;
use nornnt_llm::person::instance_id;
use nornnt_llm::{
    CrashRecord, Discovery, OllamaClient, PersonNorn, Retrieval,
};

fn main() {
    println!("[person-norn-test] Does the Norn REALLY become a person?");
    println!("RELEVANCE: v1 learned a diagnosis; this is the rest of being a person — which one, when, in what order, holding one thing in mind while suppressing the rest, and deciding with hunger in the same computation as perception.");
    println!();

    let pass_a: bool;
    let pass_b: bool;
    let pass_c: bool;
    let pass_d: bool;
    let pass_e: bool;
    let pass_f: bool;
    let pass_g: bool;

    // ================= (a) IDENTITY =================
    println!("=== (a) IDENTITY: same kind, different ones ===");
    let mut person = PersonNorn::new(*b"pers");
    let crash1 = ApiEvent::new(
        "msvcrt!DllMain",
        &[0x140b24630, 0x100004003bf0, 0x869b8],
        1234,
        1,
    );
    let crash2 = ApiEvent::new(
        "msvcrt!DllMain",
        &[0x140b24630, 0x1000040099aa, 0x869b8],
        5678,
        2,
    );
    let sig = "msvcrt!DllMain+0x14630:null-heap-table";
    let r1 = person.unified_tick(&crash1, sig, "msvcrt DllMain crashed on null heap table", Err(0xC0000005));
    let r2 = person.unified_tick(&crash2, sig, "msvcrt DllMain crashed on null heap table", Err(0xC0000005));
    println!("[a] episode seqs: {} then {}", r1.episode_seq, r2.episode_seq);
    let inst1 = instance_id(&crash1);
    let inst2 = instance_id(&crash2);
    println!("[a] instance 1: {}", inst1);
    println!("[a] instance 2: {}", inst2);
    let by_inst1 = person.episodes.recall_instance(&inst1).len();
    let by_inst2 = person.episodes.recall_instance(&inst2).len();
    let by_sig = person.episodes.recall_signature(sig).len();
    println!("[a] recall by instance 1: {} (must be 1)", by_inst1);
    println!("[a] recall by instance 2: {} (must be 1)", by_inst2);
    println!("[a] recall by signature: {} (must be 2)", by_sig);
    pass_a = by_inst1 == 1 && by_inst2 == 1 && by_sig == 2 && inst1 != inst2;
    println!("[a] IDENTITY: {}", if pass_a { "YES — that one vs a one, told apart" } else { "NO" });
    println!();

    // ================= (b) SEQUENCE / NARRATIVE =================
    println!("=== (b) SEQUENCE / NARRATIVE: A then B then C ===");
    let alloc = ApiEvent::new(
        "NtAllocateVirtualMemory",
        &[0, 0, 0, 0x1000, 0x3000, 0x04],
        1234,
        3,
    );
    let _r3 = person.unified_tick(&alloc, "NtAllocateVirtualMemory:ok", "allocated 4K RW", Ok(0x1000_0000));
    let crash3 = ApiEvent::new(
        "msvcrt!DllMain",
        &[0x140b24630, 0x10000400beef, 0x869b8],
        9999,
        4,
    );
    let _r4 = person.unified_tick(&crash3, sig, "msvcrt DllMain crashed on null heap table", Err(0xC0000005));
    let story = person.episodes.narrative();
    println!("[b] narrative: {}", story);
    let since2 = person.episodes.recall_since(2).len();
    println!("[b] recall_since(2): {} episodes (must be 3: seqs 2,3,4)", since2);
    let seqs: Vec<u64> = person.episodes.episodes.iter().map(|e| e.seq).collect();
    let ticks: Vec<u64> = person.episodes.episodes.iter().map(|e| e.tick).collect();
    println!("[b] seq order: {:?} (must be 1,2,3,4)", seqs);
    println!("[b] tick order: {:?} (must rise 1,2,3,4 — time actually passes)", ticks);
    pass_b = seqs == vec![1, 2, 3, 4]
        && ticks == vec![1, 2, 3, 4]
        && since2 == 3
        && story.contains("[#1")
        && story.contains("then [#2")
        && story.contains("then [#4");
    println!("[b] SEQUENCE/NARRATIVE: {}", if pass_b { "YES — that time, then that time, then that time" } else { "NO" });
    println!();

    // ================= (c) PFC =================
    println!("=== (c) PFC: hold, suppress, pay for it ===");
    let mut pfc_person = PersonNorn::new(*b"pfc1");
    // Hold 4 patterns, then a 5th weaker one: weakest must drop.
    for (s, v) in [
        ("alpha", 0.9f32),
        ("beta", 0.7),
        ("gamma", 0.5),
        ("delta", 0.3),
    ] {
        pfc_person.pfc.hold(s, v);
    }
    let held4 = pfc_person.pfc.held_signatures();
    println!("[c] held 4: {:?}", held4);
    let held5 = pfc_person.pfc.hold("epsilon", 0.1);
    let held_after = pfc_person.pfc.held_signatures();
    println!("[c] 5th (strength 0.1) held: {} (must be false — weakest dropped)", held5);
    println!("[c] held after: {:?} (must still be 4, no epsilon)", held_after);
    // Winner-take-all with cost: pre-hold 2 competitors, then tick a
    // new event. Suppression must cost stress (DllMain event: the
    // Memory Norn dispatch does not touch stress, so any rise is the gate).
    let mut cost_person = PersonNorn::new(*b"cost");
    cost_person.pfc.hold("old-a", 0.8);
    cost_person.pfc.hold("old-b", 0.6);
    let stress_before = cost_person.hybrid.norn.brain.chemicals.get(1).copied().unwrap_or(0.0);
    let sat_before = cost_person.hybrid.norn.brain.drives[drive::SATISFACTION];
    let ev = ApiEvent::new("msvcrt!DllMain", &[0x140b24630, 0x1, 0x2], 42, 1);
    let tick = cost_person.unified_tick(&ev, "new-event", "something new happened", Ok(1));
    let stress_after = cost_person.hybrid.norn.brain.chemicals.get(1).copied().unwrap_or(0.0);
    let sat_after = cost_person.hybrid.norn.brain.drives[drive::SATISFACTION];
    println!("[c] tick winner: {:?}, suppressed: {:?}, cost: {:.2}", tick.winner, tick.suppressed, tick.cost);
    println!("[c] stress {:.2} -> {:.2} (must rise: suppression costs)", stress_before, stress_after);
    println!("[c] satisfaction {:.2} -> {:.2}", sat_before, sat_after);
    pass_c = !held5
        && held_after.len() == 4
        && !held_after.contains(&"epsilon".to_string())
        && tick.suppressed.len() >= 2
        && tick.cost > 0.0
        && stress_after > stress_before;
    println!("[c] PFC: {}", if pass_c { "YES — holds, suppresses, and pays for it" } else { "NO" });
    println!();

    // ================= (d) UNIFIED TICK =================
    println!("=== (d) UNIFIED TICK: drives ARE the decision input ===");
    let ev_d = ApiEvent::new(
        "NtAllocateVirtualMemory",
        &[0, 0, 0, 0x1000, 0x3000, 0x04],
        1234,
        1,
    );
    let mut hungry = PersonNorn::new(*b"hun1");
    hungry.hybrid.norn.brain.drives[drive::DISCOVERY] = 0.9;
    let t_hungry = hungry.unified_tick(&ev_d, "alloc", "allocated 4K", Ok(0x1000_0000));
    let mut calm = PersonNorn::new(*b"calm");
    calm.hybrid.norn.brain.drives[drive::DISCOVERY] = 0.1;
    let t_calm = calm.unified_tick(&ev_d, "alloc", "allocated 4K", Ok(0x1000_0000));
    // Same drives, same event, fresh Norn: must be identical (deterministic).
    let mut calm2 = PersonNorn::new(*b"calm");
    calm2.hybrid.norn.brain.drives[drive::DISCOVERY] = 0.1;
    let t_calm2 = calm2.unified_tick(&ev_d, "alloc", "allocated 4K", Ok(0x1000_0000));
    let differs = t_hungry.decision_cells != t_calm.decision_cells;
    let deterministic = t_calm.decision_cells == t_calm2.decision_cells;
    println!("[d] decision cells, discovery=0.9: {:?}", t_hungry.decision_cells);
    println!("[d] decision cells, discovery=0.1: {:?}", t_calm.decision_cells);
    println!("[d] same event + different drives -> different decision: {}", differs);
    println!("[d] same event + same drives -> same decision: {}", deterministic);
    pass_d = differs && deterministic;
    println!("[d] UNIFIED TICK: {}", if pass_d { "YES — the hungry one decides differently" } else { "NO" });
    println!();

    // ================= (e) SLEEP =================
    // Consolidation moves LTW toward what replayed: good episodes
    // consolidate UP, painful ones DOWN. The honest check is a
    // good-only life: replay must raise mean LTW. (The mixed life
    // above — 3 crashes, 1 success — correctly consolidates DOWN;
    // claiming "LTW always rises" would be lying about the rule.)
    println!("=== (e) SLEEP: replay consolidates, no input ===");
    let mut good = PersonNorn::new(*b"good");
    for i in 0..3u64 {
        let ev = ApiEvent::new(
            "NtAllocateVirtualMemory",
            &[0, 0, 0, 0x1000, 0x3000, 0x04],
            1234,
            i + 1,
        );
        let _ = good.unified_tick(&ev, "NtAllocateVirtualMemory:ok", "allocated 4K RW", Ok(0x1000_0000 + i * 0x1000));
    }
    let (replayed, lb, la) = good.consolidate();
    println!("[e] replayed {} good episodes (must be 3)", replayed);
    println!("[e] mean LTW {:.2} -> {:.2} (must rise: good lessons consolidate)", lb, la);
    // And the mixed life: replay moves LTW (down, correctly) and the
    // episodes themselves survive the replay intact.
    let mixed_before = person.hybrid.norn.brain.mean_ltw();
    let (mixed_n, _, mixed_after) = person.consolidate();
    println!("[e] mixed life (3 crashes, 1 success): replayed {}, LTW {:.2} -> {:.2} (must move, down)", mixed_n, mixed_before, mixed_after);
    println!("[e] episodes intact after replay: {} (must be 4)", person.episodes.len());
    pass_e = replayed == 3 && la > lb && mixed_n == 4 && mixed_after != mixed_before && person.episodes.len() == 4;
    println!("[e] SLEEP: {}", if pass_e { "YES — lessons consolidated offline" } else { "NO" });
    println!();

    // ================= (f) ARBITRATION =================
    println!("=== (f) ARBITRATION: slow loop only when the fast loop can't ===");
    let mut arb = PersonNorn::new(*b"arb1");
    // Novel signature + close decision cells -> needs the model.
    let close_cells: Vec<u8> = vec![100, 90, 10, 5, 0, 0, 0, 0];
    let needs_novel = arb.needs_model("brand-new-crash", &close_cells);
    println!("[f] novel kind + close call -> needs model: {} (must be true)", needs_novel);
    // Familiar kind (discovery stored) + same close cells -> no model,
    // even for a brand-new instance of that kind.
    arb.hybrid.discoveries.insert(Discovery {
        signature: sig.to_string(),
        diagnosis: "null heap table".to_string(),
        proposed_test: "run notepad".to_string(),
        model: "qwen2.5-coder:1.5b".to_string(),
        verified: false,
    });
    let needs_familiar = arb.needs_model(sig, &close_cells);
    println!("[f] familiar kind + close call -> needs model: {} (must be false)", needs_familiar);
    let calls_before = arb.hybrid.model_calls;
    let new_instance = ApiEvent::new(
        "msvcrt!DllMain",
        &[0x140b24630, 0x1000040cafe, 0x869b8],
        7777,
        9,
    );
    let _ = arb.unified_tick(&new_instance, sig, "msvcrt DllMain crashed on null heap table", Err(0xC0000005));
    let eps_after = arb.episodes.len();
    // Capture the delta HERE, right after unified_tick: this is the
    // measurement that matters (a familiar kind must not re-wake the
    // model during the fast loop). The deliberate investigate_with_model
    // call below legitimately increments model_calls by 1, so pass_f
    // must not re-read the counter after it runs.
    let delta_after_tick = arb.hybrid.model_calls - calls_before;
    println!("[f] new instance of familiar kind: episodes={} (must be 1), model_calls delta={} (must be 0)", eps_after, delta_after_tick);
    // The model part, only if the organ is actually up.
    let client = OllamaClient::from_base_url("http://127.0.0.1:11434");
    let organ_up = client.is_available();
    println!("[f] ollama available: {}", organ_up);
    let mut model_part_ok = true;
    if organ_up {
        let repo_root = Retrieval::find_repo_root()
            .unwrap_or_else(|| "/home/mikal/workspace/orakernel".to_string());
        let retrieval = Retrieval::new(&repo_root);
        let crash = CrashRecord::msvcrt_dllmain_crash();
        let keywords: Vec<&str> = crash.keywords.iter().map(|s| s.as_str()).collect();
        let excerpts = retrieval.retrieve(&keywords, 3000);
        match arb.investigate_with_model(&client, "qwen2.5-coder:1.5b", &crash, &excerpts, &instance_id(&new_instance)) {
            Ok(d) => {
                println!("[f] model diagnosis (first 120 chars): {}", &d.diagnosis[..d.diagnosis.len().min(120)]);
                let latest = arb.episodes.episodes.last().unwrap();
                println!("[f] latest episode narrative now: {}", latest.narrative);
                model_part_ok = latest.narrative.contains("the model said:");
            }
            Err(e) => {
                println!("[f] model investigate failed: {}", e);
                model_part_ok = false;
            }
        }
    } else {
        println!("[f] model part SKIPPED: organ offline (arbitration logic still tested above)");
    }
    pass_f = needs_novel && !needs_familiar && eps_after == 1 && delta_after_tick == 0 && model_part_ok;
    println!("[f] ARBITRATION: {}", if pass_f { "YES — slow loop only when stuck, familiar kinds reuse" } else { "NO" });
    println!();

    // ================= (g) PERSISTENCE =================
    println!("=== (g) PERSISTENCE: the life survives a restart ===");
    let saved = person.save();
    println!("[g] saved PersonNorn: {} bytes", saved.len());
    match PersonNorn::load(&saved) {
        Ok(reloaded) => {
            let same_eps = reloaded.episodes.len() == person.episodes.len();
            let same_story = reloaded.episodes.narrative() == person.episodes.narrative();
            let same_seq = reloaded.next_seq == person.next_seq;
            let same_pfc = reloaded.pfc.held_signatures() == person.pfc.held_signatures();
            println!("[g] episodes: {} (must be {})", reloaded.episodes.len(), person.episodes.len());
            println!("[g] narrative identical after reload: {}", same_story);
            println!("[g] next_seq identical: {} ({} == {})", same_seq, reloaded.next_seq, person.next_seq);
            println!("[g] PFC held identical: {}", same_pfc);
            pass_g = same_eps && same_story && same_seq && same_pfc;
        }
        Err(e) => {
            println!("[g] load FAILED: {}", e);
            pass_g = false;
        }
    }
    println!("[g] PERSISTENCE: {}", if pass_g { "YES" } else { "NO" });
    println!();

    // ================= VERDICT =================
    println!("=== VERDICT ===");
    println!("[verdict] (a) IDENTITY (which one): {}", if pass_a { "YES" } else { "NO" });
    println!("[verdict] (b) SEQUENCE / NARRATIVE (when, in order): {}", if pass_b { "YES" } else { "NO" });
    println!("[verdict] (c) PFC (hold, suppress, pay): {}", if pass_c { "YES" } else { "NO" });
    println!("[verdict] (d) UNIFIED TICK (drives in the decision): {}", if pass_d { "YES" } else { "NO" });
    println!("[verdict] (e) SLEEP (replay consolidates): {}", if pass_e { "YES" } else { "NO" });
    println!("[verdict] (f) ARBITRATION (slow loop only when stuck): {}", if pass_f { "YES" } else { "NO" });
    println!("[verdict] (g) PERSISTENCE (the life survives): {}", if pass_g { "YES" } else { "NO" });
    if pass_a && pass_b && pass_c && pass_d && pass_e && pass_f && pass_g {
        println!("[person-norn-test] RESULT: PASS");
        println!("[person-norn-test] The Norn remembers WHICH one, WHEN, and in WHAT ORDER — it can tell the story of that time. It holds one thing in mind, suppresses the rest, and pays for it. Its drives are inside the decision, not beside it. It replays its life in sleep and consolidates. The slow loop wakes only when the fast loop is stuck. That is a person, not a pattern.");
    } else {
        println!("[person-norn-test] RESULT: FAIL");
        std::process::exit(1);
    }
}
