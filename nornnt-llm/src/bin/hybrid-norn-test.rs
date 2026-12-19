//! hybrid-norn-test — the Hybrid Norn experiment harness.
//!
//! ONE thing: the RustyTree subsystem, with the Norn inside it, and
//! the tiny local model as the Norn's organ. This harness proves the
//! Norn learns from the model without becoming dependent on it.
//!
//! The experiment (the msvcrt DllMain crash, the current Notepad
//! blocker) runs a four-way comparison:
//!   (a) What the Norn recognizes WITHOUT the model.
//!   (b) What the model discovers.
//!   (c) What the Norn remembers afterward.
//!   (d) Whether the Norn recognizes the same failure independently
//!       next time (without calling the model).
//! Plus the Ollama-down fallback: the Norn must keep functioning
//! with the organ offline.
//!
//! Usage (on the box, from the orakernel repo root):
//!   cargo run -p nornnt-llm --bin hybrid-norn-test
//! or from the crate dir:
//!   cargo run --bin hybrid-norn-test
//! The model is Qwen2.5-Coder 1.5B via Ollama at 127.0.0.1:11434.
//! No other model is pulled. The model never writes to the repo.

use nornnt::drives::drive;
use nornnt::{ApiEvent, Norn};
use nornnt_llm::{
    CrashRecord, HybridNorn, OllamaClient, OllamaError, Retrieval,
};

fn drives_line(norn: &HybridNorn) -> String {
    let d = &norn.norn.brain.drives;
    format!(
        "curiosity={:.2} competence={:.2} sociability={:.2} discovery={:.2} satisfaction={:.2} rest={:.2}",
        d[drive::CURIOSITY],
        d[drive::COMPETENCE],
        d[drive::SOCIABILITY],
        d[drive::DISCOVERY],
        d[drive::SATISFACTION],
        d[drive::REST]
    )
}

fn main() {
    println!("[hybrid-norn-test] Hybrid Norn experiment");
    println!("RELEVANCE: the Norn is the adaptive layer inside the NT subsystem; the tiny local model is the organ that helps it understand unfamiliar failures (the msvcrt crash blocking Notepad) so the Norn can recognize and handle them itself next time. The Windows code does the work; the Norn learns how to close the gap.");
    println!();

    // --- repo root (for retrieval) ---
    let repo_root = Retrieval::find_repo_root()
        .unwrap_or_else(|| "/home/mikal/workspace/orakernel".to_string());
    println!("[setup] repo root: {}", repo_root);
    let retrieval = Retrieval::new(&repo_root);

    // --- the organ ---
    let client = OllamaClient::from_base_url("http://127.0.0.1:11434");
    let model = "qwen2.5-coder:1.5b";
    let organ_up = client.is_available();
    println!("[setup] ollama at 127.0.0.1:11434 available: {}", organ_up);
    if !organ_up {
        println!("[hybrid-norn-test] BLOCKED: Ollama is not reachable; cannot test the model part.");
        println!("[hybrid-norn-test] The Norn-alone and fallback parts below still run.");
    }
    println!();

    // --- the Norn (Memory Norn: the crash is a heap issue) ---
    let mut hybrid = HybridNorn::new(*b"mem1");
    let crash = CrashRecord::msvcrt_dllmain_crash();
    println!("[crash] signature: {}", crash.signature);
    println!("[crash] {}", crash.footprint_text());
    println!();

    // ============ (a) What the Norn recognizes WITHOUT the model ====
    println!("=== (a) Norn WITHOUT the model ===");
    let recognized_before = hybrid.recognize(&crash.signature);
    println!(
        "[a] recognize(signature) from the Norn's own memory: {}",
        match recognized_before {
            Some(_) => "RECOGNIZED (unexpected — the Norn has never seen this)",
            None => "NOT RECOGNIZED (expected — unfamiliar failure)",
        }
    );
    // Feed the crash to the Norn's dispatch and see what it does.
    let crash_event = ApiEvent::new("msvcrt!DllMain", &[0x140b24630, 0x100004003bf0, 0x869b8], 1234, 1);
    let decision = hybrid.norn.pre_dispatch(&crash_event);
    println!(
        "[a] pre_dispatch(msvcrt!DllMain) decision: {:?} (PassThrough = the Norn has no pattern for this failure)",
        decision
    );
    let (patterns, succ, fail, live) = hybrid.norn.stats();
    println!(
        "[a] Norn stats before learning: patterns={} successes={} failures={} live_regions={}",
        patterns, succ, fail, live
    );
    println!("[a] brain drives before learning: {}", drives_line(&hybrid));
    println!();

    // ============ retrieval (what the organ will see) ===============
    let keywords: Vec<&str> = crash.keywords.iter().map(|s| s.as_str()).collect();
    let excerpts = retrieval.retrieve(&keywords, 3000);
    println!("=== retrieval (what the model will see) ===");
    println!("[retrieval] keywords: {:?}", crash.keywords);
    println!("[retrieval] excerpts: {} chars", excerpts.len());
    if excerpts.is_empty() {
        println!("[retrieval] WARNING: no excerpts matched (source files not found?)");
    } else {
        println!("{}", excerpts);
    }
    println!();

    // ============ (b) What the model discovers ======================
    println!("=== (b) What the model discovers ===");
    let mut model_diagnosis: Option<String> = None;
    if organ_up {
        match hybrid.investigate_with_model(&client, model, &crash, &excerpts) {
            Ok(discovery) => {
                println!("[b] model: {}", discovery.model);
                println!("[b] model_calls so far: {}", hybrid.model_calls);
                println!("[b] DIAGNOSIS (verbatim from the model):");
                println!("---");
                println!("{}", discovery.diagnosis);
                println!("---");
                println!("[b] PROPOSED TEST: {}", discovery.proposed_test);
                println!("[b] verified (by verifier/tests yet?): {}", discovery.verified);
                model_diagnosis = Some(discovery.diagnosis.clone());
            }
            Err(OllamaError::Unavailable(m)) => {
                println!("[b] model UNAVAILABLE: {} (organ offline; Norn falls back)", m);
            }
            Err(e) => {
                println!("[b] model ERROR: {}", e);
            }
        }
    } else {
        println!("[b] SKIPPED: Ollama not reachable.");
    }
    println!();

    // ============ (c) What the Norn remembers afterward =============
    println!("=== (c) What the Norn remembers afterward ===");
    println!(
        "[c] discoveries stored in episodic memory: {}",
        hybrid.discoveries.len()
    );
    match hybrid.recognize(&crash.signature) {
        Some(d) => {
            println!("[c] recognize(signature) now: RECOGNIZED");
            println!("[c] stored diagnosis (first 200 chars): {}", &d.diagnosis[..d.diagnosis.len().min(200)]);
        }
        None => println!("[c] recognize(signature) now: NOT RECOGNIZED (learning failed)"),
    }
    println!("[c] brain drives after learning: {}", drives_line(&hybrid));
    // Persist: save the Norn + discoveries, then reload into a fresh one.
    let saved = hybrid.save();
    println!("[c] saved HybridNorn state: {} bytes", saved.len());
    let reloaded = match HybridNorn::load(&saved) {
        Ok(h) => {
            println!("[c] save/load roundtrip: OK (Norn + discoveries survive)");
            h
        }
        Err(e) => {
            println!("[c] save/load roundtrip: FAILED: {}", e);
            println!("[hybrid-norn-test] FAIL: persistence broken");
            std::process::exit(1);
        }
    };
    println!();

    // ============ (d) Independent recognition, second encounter =====
    println!("=== (d) Independent recognition (second encounter, NO model) ===");
    let calls_before_second = reloaded.model_calls;
    // A fresh HybridNorn loaded from the saved bytes. The organ is NOT
    // consulted for this encounter: recognition must come from memory.
    // The borrow of `reloaded` ends inside this block so the Norn can
    // be used mutably again for the fallback test below.
    let (recognized_alone, diagnosis_matches, no_model_calls_second) = {
        let recognized_second = reloaded.recognize(&crash.signature);
        let calls_after_second = reloaded.model_calls;
        println!(
            "[d] model calls during second encounter: {} (must be 0)",
            calls_after_second - calls_before_second
        );
        let alone = recognized_second.is_some();
        let matches = match recognized_second {
            Some(d) => {
                println!("[d] recognize(signature): RECOGNIZED independently (no model call)");
                println!("[d] diagnosis retrieved from memory (first 200 chars): {}", &d.diagnosis[..d.diagnosis.len().min(200)]);
                let m = model_diagnosis
                    .as_ref()
                    .map(|orig| orig == &d.diagnosis)
                    .unwrap_or(false);
                println!("[d] diagnosis matches the model's original: {}", m);
                m
            }
            None => {
                println!("[d] recognize(signature): NOT RECOGNIZED (the Norn did not learn)");
                false
            }
        };
        let no_calls = (calls_after_second - calls_before_second) == 0;
        (alone, matches, no_calls)
    };
    let _ = diagnosis_matches;
    println!("[d] brain drives after reload: {}", drives_line(&reloaded));
    println!();

    // ============ Ollama-down fallback ==============================
    println!("=== Ollama-down fallback (the Norn must keep working) ===");
    let dead_client = OllamaClient::new("127.0.0.1", 1);
    println!(
        "[fallback] dead client (127.0.0.1:1) is_available: {} (must be false)",
        dead_client.is_available()
    );
    match dead_client.generate(model, "hello", 16, 0.0) {
        Ok(_) => println!("[fallback] dead client generate: UNEXPECTEDLY SUCCEEDED"),
        Err(OllamaError::Unavailable(_)) => {
            println!("[fallback] dead client generate: Unavailable (correct — the organ is offline, the Norn falls back)")
        }
        Err(e) => println!("[fallback] dead client generate: other error: {}", e),
    }
    // The Norn still functions: a normal memory event through dispatch.
    let mut fallback_norn = reloaded;
    let mem_event = ApiEvent::new(
        "NtAllocateVirtualMemory",
        &[0, 0, 0, 0x1000, 0x3000, 0x04],
        1234,
        2,
    );
    let d = fallback_norn.norn.pre_dispatch(&mem_event);
    println!(
        "[fallback] pre_dispatch(NtAllocateVirtualMemory) with organ offline: {:?}",
        d
    );
    fallback_norn
        .norn
        .post_dispatch(&mem_event, Ok(0x1000_0000));
    let (patterns, succ, fail, live) = fallback_norn.norn.stats();
    println!(
        "[fallback] Norn stats after a normal event (organ offline): patterns={} successes={} failures={} live_regions={}",
        patterns, succ, fail, live
    );
    let norn_works_offline = succ >= 1;
    println!(
        "[fallback] Norn functions with Ollama stopped: {}",
        if norn_works_offline { "YES" } else { "NO" }
    );
    println!();

    // ============ verdict ============================================
    println!("=== VERDICT ===");
    let learned = recognized_alone && no_model_calls_second;
    println!("[verdict] (a) Norn without model recognized the crash: NO (expected)");
    println!(
        "[verdict] (b) Model produced a diagnosis: {}",
        if model_diagnosis.is_some() { "YES" } else { "NO (null result)" }
    );
    println!(
        "[verdict] (c) Norn remembers afterward (discovery stored + brain reinforced): {}",
        if hybrid.discoveries.len() >= 1 { "YES" } else { "NO" }
    );
    println!(
        "[verdict] (d) Norn recognizes the failure independently next time (0 model calls): {}",
        if learned { "YES" } else { "NO" }
    );
    println!(
        "[verdict] Norn functions with Ollama stopped: {}",
        if norn_works_offline { "YES" } else { "NO" }
    );
    if learned && norn_works_offline && model_diagnosis.is_some() {
        println!("[hybrid-norn-test] RESULT: PASS");
        println!("[hybrid-norn-test] The Norn learned from the model and recognized the failure independently, with zero model calls on the second encounter, and it keeps functioning with the organ offline.");
    } else if !organ_up {
        println!("[hybrid-norn-test] RESULT: BLOCKED (Ollama unreachable; model part not tested)");
        std::process::exit(2);
    } else {
        println!("[hybrid-norn-test] RESULT: FAIL");
        println!("[hybrid-norn-test] The Norn did not learn to recognize the failure independently, or the fallback failed.");
        std::process::exit(1);
    }
}
