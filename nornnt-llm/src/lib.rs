//! nornnt-llm — the Norn's cognitive organ.
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The Norn is the adaptive layer inside the NT
//! subsystem, and the tiny local model is the organ that helps it
//! understand unfamiliar failures (like the msvcrt crash blocking
//! Notepad) so the Norn can recognize and handle them itself next time.
//! The Windows code does the work; the Norn learns how to close the gap.
//!
//! IDENTITY (user order): NORNNT IS RUSTYTREE. One project, one
//! subsystem. This crate is a helper inside the orakernel/RustyTree
//! codebase — a helper the Norn uses, part of the subsystem. It is NOT
//! a separate runtime, NOT a separate AI management layer, NOT a
//! separate "NornNT project." The model is an ORGAN of a Norn, and the
//! Norn is an adaptive component WITHIN the RustyTree subsystem.
//!
//! DESIGN (five principles, user/ChatGPT 2026-12-01):
//! 1. ONE SHARED MODEL, MULTIPLE NORN MINDS. One Ollama client, loaded
//!    once. Each Norn gets its own identity, memory, context, requests.
//! 2. DON'T CONTAMINATE THE NANOKERNEL. The core is deliberately
//!    std-only. Model communication lives OUTSIDE that core, behind an
//!    optional interface, in THIS crate. The Norns keep functioning
//!    with Ollama stopped: the client returns "unavailable" and the
//!    Norn falls back to its own brain. The nornnt / nornnt-sync /
//!    nornnt-mem crates and src/ NEVER depend on this crate.
//! 3. LET THEM SEE ACTUAL SOURCE CODE — VIA RETRIEVAL, NOT DUMPS.
//!    A small keyword retrieval step selects the excerpts relevant to
//!    the current Grendel/failure. Never dump 22,000 lines into a
//!    1.5B model's context. Each prompt is: the failure footprint +
//!    the retrieved excerpts + one question.
//! 4. LET THE NORN LEARN WHAT THE MODEL DISCOVERS. The model's
//!    explanation is stored as a learned association in the Norn's
//!    persistent memory (the DiscoveryStore, persisted alongside the
//!    Norn's own save() bytes, and the Norn's brain reinforced for
//!    the discovery), so next time the Norn recognizes the pattern
//!    WITHOUT the model. The LLM provides interpretation; the Norn
//!    accumulates experience.
//! 5. VERIFICATION IS FINAL AUTHORITY. Model suggestions are
//!    hypotheses only. The existing verifier determines whether an
//!    adaptation is permissible; actual regression tests determine
//!    whether it works. The model NEVER gets authority to modify
//!    RustyTree. It investigates, explains, proposes. The verifier
//!    and tests decide.
//!
//! This crate is std-only (no external dependencies): the HTTP client
//! is a minimal TcpStream POST, and JSON is hand-rolled, matching the
//! orakernel convention.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use nornnt::drives::drive;
use nornnt::Norn;
use nornnt_mem::MemNorn;

pub mod person;

pub use person::PersonNorn;

// ==================================================================
// Ollama client (std-only HTTP)
// ==================================================================

/// Errors from the Ollama client. `Unavailable` is the important one:
/// it means "the organ is offline" and the Norn must fall back to its
/// own brain. It is not a fatal error.
#[derive(Debug, Clone)]
pub enum OllamaError {
    /// Could not reach the server at all (connection refused, timeout,
    /// DNS failure). The Norn falls back to its own brain.
    Unavailable(String),
    /// The server answered with a non-200 status.
    Http(String),
    /// The response was not JSON we could read.
    Parse(String),
}

impl std::fmt::Display for OllamaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OllamaError::Unavailable(m) => write!(f, "ollama unavailable: {}", m),
            OllamaError::Http(m) => write!(f, "ollama http error: {}", m),
            OllamaError::Parse(m) => write!(f, "ollama parse error: {}", m),
        }
    }
}

impl std::error::Error for OllamaError {}

/// A minimal client for a local Ollama server. One instance is shared
/// by all Norns (principle 1: one shared model, multiple Norn minds).
/// The client is stateless apart from host/port; each Norn builds its
/// own prompt and keeps its own memory.
#[derive(Debug, Clone)]
pub struct OllamaClient {
    pub host: String,
    pub port: u16,
}

impl OllamaClient {
    /// `base_url` like "http://127.0.0.1:11434".
    pub fn from_base_url(base_url: &str) -> Self {
        let stripped = base_url
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_end_matches('/');
        let (host, port) = match stripped.rsplit_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>().unwrap_or(11434),
            ),
            None => (stripped.to_string(), 11434),
        };
        OllamaClient { host, port }
    }

    pub fn new(host: &str, port: u16) -> Self {
        OllamaClient {
            host: host.to_string(),
            port,
        }
    }

    /// True if something answers a TCP connect on host:port. Cheap
    /// (2s timeout). The Norn checks this before deciding whether to
    /// wake the organ at all.
    pub fn is_available(&self) -> bool {
        let addr = format!("{}:{}", self.host, self.port);
        let Ok(mut addrs) = addr.to_socket_addrs() else {
            return false;
        };
        let Some(sock) = addrs.next() else {
            return false;
        };
        TcpStream::connect_timeout(&sock, Duration::from_secs(2)).is_ok()
    }

    /// One non-streaming completion from `model`. Returns the generated
    /// text (the "response" field). Temperature and max_tokens keep the
    /// 1.5B model focused and the output short (3 GB VRAM).
    pub fn generate(
        &self,
        model: &str,
        prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, OllamaError> {
        let body = format!(
            "{{\"model\":\"{}\",\"prompt\":\"{}\",\"stream\":false,\"options\":{{\"temperature\":{},\"num_predict\":{}}}}}",
            json_escape(model),
            json_escape(prompt),
            temperature,
            max_tokens
        );
        let request = format!(
            "POST /api/generate HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.host,
            self.port,
            body.len(),
            body
        );
        let addr = format!("{}:{}", self.host, self.port);
        let mut addrs = addr
            .to_socket_addrs()
            .map_err(|e| OllamaError::Unavailable(format!("dns: {}", e)))?;
        let sock = addrs
            .next()
            .ok_or_else(|| OllamaError::Unavailable("no address".to_string()))?;
        let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(10))
            .map_err(|e| OllamaError::Unavailable(format!("connect: {}", e)))?;
        // First call loads the model into VRAM; give it a long leash.
        let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
        stream
            .write_all(request.as_bytes())
            .map_err(|e| OllamaError::Unavailable(format!("write: {}", e)))?;
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|e| OllamaError::Unavailable(format!("read: {}", e)))?;
        let text = String::from_utf8_lossy(&raw);
        // Split headers/body at the first blank line.
        let body_text = match text.split_once("\r\n\r\n") {
            Some((_, b)) => b,
            None => text.as_ref(),
        };
        // The status line is in the headers; a non-200 is an Http error.
        let status_line = text.lines().next().unwrap_or("");
        if !status_line.contains(" 200") {
            return Err(OllamaError::Http(format!(
                "status: {} | body: {}",
                status_line,
                &body_text[..body_text.len().min(300)]
            )));
        }
        extract_json_string(body_text, "response")
            .ok_or_else(|| OllamaError::Parse("no \"response\" string in body".to_string()))
    }
}

/// Escape a string for inclusion in a JSON string literal.
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Extract a string field from a flat JSON object body. Finds
/// `"field":` then parses the following JSON string, handling the
/// standard escapes (\" \\ \/ \b \f \n \r \t \uXXXX). Returns None
/// when the field is absent or malformed.
pub fn extract_json_string(body: &str, field: &str) -> Option<String> {
    let needle = format!("\"{}\":", field);
    let start = body.find(&needle)? + needle.len();
    let rest = &body[start..];
    // Skip whitespace.
    let rest = rest.trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                let e = chars.next()?;
                match e {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000C}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let h: String = chars.by_ref().take(4).collect();
                        if h.len() == 4 {
                            if let Ok(n) = u32::from_str_radix(&h, 16) {
                                if let Some(ch) = char::from_u32(n) {
                                    out.push(ch);
                                }
                            }
                        }
                    }
                    other => out.push(other),
                }
            }
            c => out.push(c),
        }
    }
    None
}

// ==================================================================
// Retrieval — actual source code, not dumps
// ==================================================================

/// Source files the organ may be shown, relative to the orakernel
/// repo root. These are the files relevant to a subsystem failure:
/// the dispatch, the heap/TEB/PEB setup, the PE loader, the DllMain
/// path, and the genuine-DLL shims.
pub const RETRIEVAL_FILES: &[&str] = &[
    "src/heap.rs",
    "src/teb.rs",
    "src/dllmain.rs",
    "src/pe.rs",
    "src/sud.rs",
    "src/ntshim_impl.rs",
    "src/lib.rs",
    "src/norn.rs",
    "ourdlls/ntdll/src/lib.rs",
    "ourdlls/kernelbase/src/lib.rs",
];

/// Keyword retrieval over the subsystem source. Given keywords from a
/// failure (API name + symptom words), it returns the matching lines
/// with a little context, deduplicated, capped at `max_chars` so the
/// prompt stays small for a 3 GB GPU. Never dumps whole files.
pub struct Retrieval {
    /// The orakernel repo root (the directory containing src/).
    pub repo_root: String,
}

impl Retrieval {
    pub fn new(repo_root: &str) -> Self {
        Retrieval {
            repo_root: repo_root.to_string(),
        }
    }

    /// Find the repo root by probing for src/heap.rs. Tries the
    /// current directory, its parent, and the known box path, in
    /// order. Returns None when nothing matches (excerpts will be
    /// empty, but the experiment can still run).
    pub fn find_repo_root() -> Option<String> {
        if let Ok(v) = std::env::var("ORAKERNEL_ROOT") {
            let p = format!("{}/src/heap.rs", v.trim_end_matches('/'));
            if std::path::Path::new(&p).exists() {
                return Some(v);
            }
        }
        for cand in [".", "..", "/home/mikal/workspace/orakernel"] {
            let p = format!("{}/src/heap.rs", cand.trim_end_matches('/'));
            if std::path::Path::new(&p).exists() {
                if cand == "." {
                    if let Ok(cwd) = std::env::current_dir() {
                        return Some(cwd.to_string_lossy().to_string());
                    }
                }
                return Some(cand.to_string());
            }
        }
        None
    }

    /// Retrieve excerpts for `keywords` (case-insensitive substring
    /// match). Each hit contributes the matching line plus 2 lines of
    /// context on either side. Output is capped at `max_chars`.
    pub fn retrieve(&self, keywords: &[&str], max_chars: usize) -> String {
        let lowered: Vec<String> = keywords.iter().map(|k| k.to_lowercase()).collect();
        let mut out = String::new();
        let mut hits = 0usize;
        for rel in RETRIEVAL_FILES {
            if out.len() >= max_chars {
                break;
            }
            let path = format!("{}/{}", self.repo_root.trim_end_matches('/'), rel);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let lines: Vec<&str> = text.lines().collect();
            // Ranges (start, end) to include, deduplicated.
            let mut ranges: Vec<(usize, usize)> = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let ll = line.to_lowercase();
                if lowered.iter().any(|k| !k.is_empty() && ll.contains(k.as_str())) {
                    let start = i.saturating_sub(2);
                    let end = (i + 3).min(lines.len());
                    ranges.push((start, end));
                }
            }
            // Merge overlapping ranges.
            ranges.sort();
            let mut merged: Vec<(usize, usize)> = Vec::new();
            for r in ranges {
                if let Some(last) = merged.last_mut() {
                    if r.0 <= last.1 {
                        last.1 = last.1.max(r.1);
                        continue;
                    }
                }
                merged.push(r);
            }
            for (start, end) in merged {
                if out.len() >= max_chars {
                    break;
                }
                out.push_str(&format!("--- {}:{}-{} ---\n", rel, start + 1, end));
                for l in &lines[start..end] {
                    if out.len() >= max_chars {
                        break;
                    }
                    out.push_str(l);
                    out.push('\n');
                }
                hits += 1;
            }
        }
        if out.len() > max_chars {
            out.truncate(max_chars);
            out.push_str("\n...[truncated]...");
        }
        let _ = hits;
        out
    }
}

// ==================================================================
// Crash record (Grendel footprint, local mirror)
// ==================================================================

/// A failure the Norn encounters, in the Grendel's footprint shape.
/// This mirrors `norn_trace::Grendel` (which lives in the orakernel
/// binary crate and cannot be a dependency here) so the organ can
/// work with the same information: the API/syscall, expected vs
/// actual behavior, args, history, the Linux operation underneath,
/// source locations, and the reproduction test.
#[derive(Debug, Clone)]
pub struct CrashRecord {
    /// Stable key for the discovery store, e.g.
    /// "msvcrt!DllMain+0x14630:null-heap-table".
    pub signature: String,
    /// The Windows API / NT syscall / DLL entry involved.
    pub api_name: String,
    /// What real Windows 10 returns (the reference).
    pub expected_status: u32,
    pub expected_value: u64,
    /// What RustyTree returned (the actual).
    pub actual_status: u32,
    pub actual_value: u64,
    /// The arguments that identify the pattern.
    pub args: Vec<u64>,
    /// Execution history (human-readable lines).
    pub history: Vec<String>,
    /// The Linux operation underneath (what RustyTree used).
    pub linux_op: String,
    /// Source code / implementation locations (file + function).
    pub source_locations: Vec<String>,
    /// The reproduction test (how to reproduce).
    pub repro_test: String,
    /// Keywords for retrieval (API name + symptom words).
    pub keywords: Vec<String>,
}

impl CrashRecord {
    /// The current Notepad blocker: the msvcrt DllMain crash.
    /// Notepad load, exit 139, SIGSEGV at 0x140b24630 in msvcrt
    /// DllMain (RVA 0x14630). A CRT heap structure's table pointer
    /// is NULL — likely locale/per-thread-data init incomplete.
    /// Root cause NOT pinned (the Notepad lane is still working on
    /// it); this record is the failure as observed, not a diagnosis.
    pub fn msvcrt_dllmain_crash() -> Self {
        CrashRecord {
            signature: "msvcrt!DllMain+0x14630:null-heap-table".to_string(),
            api_name: "msvcrt!DllMain".to_string(),
            expected_status: 0,
            expected_value: 1, // DllMain should return TRUE (1).
            actual_status: 0xC0000005, // STATUS_ACCESS_VIOLATION (SIGSEGV).
            actual_value: 0x140b24630,
            args: vec![0x140b24630, 0x100004003bf0, 0x869b8],
            history: vec![
                "nanokrnl --image notepad.exe".to_string(),
                "user32, gdi32full, gdi32 DllMains returned 0x1".to_string(),
                "msvcrt DllMain entered at 0x140b24630 (RVA 0x14630)".to_string(),
                "cmpl $0x0,(%rcx,%rax,1) with rax=0".to_string(),
                "rax=0: NULL table base from [rbx+0x38], rbx=0x100004003bf0 (heap ptr)".to_string(),
                "rcx=0x869b8: count from [rsi+0xc], rsi=0x140b96998 (msvcrt.data)".to_string(),
                "exit 139 (SIGSEGV)".to_string(),
            ],
            linux_op: "n/a (DllMain crash inside genuine msvcrt.dll, not a syscall)".to_string(),
            source_locations: vec![
                "src/heap.rs:heap setup".to_string(),
                "src/teb.rs:PEB/TEB init".to_string(),
                "src/dllmain.rs:DllMain dispatch".to_string(),
                "src/pe.rs:PE loader".to_string(),
            ],
            repro_test: "./target/debug/nanokrnl --image notepad.exe (expect exit 139)".to_string(),
            keywords: vec![
                "heap".to_string(),
                "DllMain".to_string(),
                "locale".to_string(),
                "PEB".to_string(),
                "TEB".to_string(),
                "RtlCreateHeap".to_string(),
                "per-thread".to_string(),
                "CRT".to_string(),
            ],
        }
    }

    /// Render the footprint as the prompt's context block.
    pub fn footprint_text(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("API: {}\n", self.api_name));
        s.push_str(&format!(
            "Expected (real Windows 10): status 0x{:08X}, value {}\n",
            self.expected_status, self.expected_value
        ));
        s.push_str(&format!(
            "Actual (RustyTree): status 0x{:08X}, value 0x{:X}\n",
            self.actual_status, self.actual_value
        ));
        s.push_str("History:\n");
        for h in &self.history {
            s.push_str(&format!("  - {}\n", h));
        }
        s.push_str(&format!("Linux op underneath: {}\n", self.linux_op));
        s.push_str("Source locations:\n");
        for l in &self.source_locations {
            s.push_str(&format!("  - {}\n", l));
        }
        s.push_str(&format!("Repro test: {}\n", self.repro_test));
        s
    }
}

// ==================================================================
// Discovery — the Norn's episodic memory
// ==================================================================

/// One learned association: a failure signature -> the model's
/// explanation + the proposed test. This is the Norn's episodic
/// memory (persistent experience): specific experiences, code
/// discoveries, and outcomes. It is stored alongside the Norn's own
/// save() bytes and restored with them, so the Norn remembers what
/// the model taught it across restarts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    /// The failure signature this discovery is about.
    pub signature: String,
    /// The model's diagnosis (what it thinks the cause is).
    pub diagnosis: String,
    /// The reproducible test the model proposed.
    pub proposed_test: String,
    /// Which model produced it (e.g. "qwen2.5-coder:1.5b").
    pub model: String,
    /// Whether the diagnosis has been verified by a test/verifier.
    /// Starts false: a model suggestion is a hypothesis until
    /// verification says otherwise (principle 5).
    pub verified: bool,
}

/// The episodic memory: signature -> Discovery. Persisted alongside
/// the Norn's save() bytes (see HybridNorn::save/load).
#[derive(Debug, Clone, Default)]
pub struct DiscoveryStore {
    pub map: HashMap<String, Discovery>,
}

impl DiscoveryStore {
    pub fn new() -> Self {
        DiscoveryStore {
            map: HashMap::new(),
        }
    }

    pub fn insert(&mut self, d: Discovery) {
        self.map.insert(d.signature.clone(), d);
    }

    pub fn get(&self, signature: &str) -> Option<&Discovery> {
        self.map.get(signature)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Serialize (hand-rolled, matching the Norn convention).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.map.len() as u32).to_le_bytes());
        let mut keys: Vec<&String> = self.map.keys().collect();
        keys.sort();
        for k in keys {
            let d = &self.map[k];
            for s in [&d.signature, &d.diagnosis, &d.proposed_test, &d.model] {
                out.extend_from_slice(&(s.len() as u32).to_le_bytes());
                out.extend_from_slice(s.as_bytes());
            }
            out.push(if d.verified { 1 } else { 0 });
        }
        out
    }

    /// Deserialize. Returns Err on truncation/malformation.
    pub fn from_bytes(buf: &[u8]) -> Result<Self, String> {
        let mut pos = 0usize;
        let read_u32 = |buf: &[u8], pos: &mut usize| -> Result<u32, String> {
            if *pos + 4 > buf.len() {
                return Err("truncated".to_string());
            }
            let v = u32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap());
            *pos += 4;
            Ok(v)
        };
        let read_str = |buf: &[u8], pos: &mut usize| -> Result<String, String> {
            let n = read_u32(buf, pos)? as usize;
            if *pos + n > buf.len() {
                return Err("truncated".to_string());
            }
            let s = String::from_utf8_lossy(&buf[*pos..*pos + n]).to_string();
            *pos += n;
            Ok(s)
        };
        let count = read_u32(buf, &mut pos)? as usize;
        let mut store = DiscoveryStore::new();
        for _ in 0..count {
            let signature = read_str(buf, &mut pos)?;
            let diagnosis = read_str(buf, &mut pos)?;
            let proposed_test = read_str(buf, &mut pos)?;
            let model = read_str(buf, &mut pos)?;
            if pos >= buf.len() {
                return Err("truncated".to_string());
            }
            let verified = buf[pos] != 0;
            pos += 1;
            store.map.insert(
                signature.clone(),
                Discovery {
                    signature,
                    diagnosis,
                    proposed_test,
                    model,
                    verified,
                },
            );
        }
        Ok(store)
    }
}

// ==================================================================
// HybridNorn — the Norn + its cognitive organ + its episodic memory
// ==================================================================

/// A Norn with its cognitive organ attached. This is ONE thing: the
/// subsystem (RustyTree) contains the Norn (an adaptive component),
/// and the Norn has a tiny local model as an organ it consults on
/// unfamiliar failures. The organ is a helper, not a system.
///
/// The HybridNorn owns:
/// - `norn`: the Memory Norn (the brain: drives, neural decisions,
///   pattern memory). Always active.
/// - `discoveries`: the episodic memory (what the model taught it).
/// - `model_calls`: how many times the organ was woken (for the
///   experiment: proof that the second encounter needed zero calls).
///
/// The organ (OllamaClient) is passed in per-investigation, never
/// stored: the HybridNorn must keep functioning with Ollama stopped,
/// and the Norn crates never depend on the client.
pub struct HybridNorn {
    pub norn: MemNorn,
    pub discoveries: DiscoveryStore,
    pub model_calls: u64,
}

impl HybridNorn {
    pub fn new(moniker: [u8; 4]) -> Self {
        HybridNorn {
            norn: MemNorn::new(moniker),
            discoveries: DiscoveryStore::new(),
            model_calls: 0,
        }
    }

    /// Try to recognize a failure from the Norn's own memory. No
    /// model call. Returns the stored discovery when this Norn has
    /// already learned this signature (from a previous investigation).
    /// This is the "independent recognition" the experiment measures.
    pub fn recognize(&self, signature: &str) -> Option<&Discovery> {
        self.discoveries.get(signature)
    }

    /// Investigate an unfamiliar failure with the cognitive organ.
    /// Builds a focused prompt (failure footprint + retrieved
    /// excerpts + one question), calls the model once, stores the
    /// discovery in the Norn's episodic memory, and reinforces the
    /// Norn's brain for the discovery (the Norn learned something).
    /// Returns the discovery, or an OllamaError when the organ is
    /// offline (the caller then falls back to the Norn alone).
    pub fn investigate_with_model(
        &mut self,
        client: &OllamaClient,
        model: &str,
        crash: &CrashRecord,
        excerpts: &str,
    ) -> Result<Discovery, OllamaError> {
        let prompt = format!(
            "You are a Windows NT compatibility investigator inside RustyTree, a Linux-hosted Windows-compatible runtime. A Windows application crashed. Diagnose the most likely cause and propose one reproducible test.\n\nFAILURE (what the Norn observed):\n{}\n\nRELEVANT SOURCE (from the RustyTree NT subsystem):\n{}\n\nQUESTION: What is the most likely cause of this crash, and what is one reproducible test to confirm it? Answer in 3-5 short sentences, then give the test as a single command on its own line starting with \"TEST:\".",
            crash.footprint_text(),
            if excerpts.is_empty() {
                "(no source excerpts matched retrieval)".to_string()
            } else {
                excerpts.to_string()
            }
        );
        let text = client.generate(model, &prompt, 512, 0.2)?;
        self.model_calls += 1;
        // Split the model's answer into a diagnosis and a proposed test.
        let (diagnosis, proposed_test) = split_diagnosis_test(&text);
        let discovery = Discovery {
            signature: crash.signature.clone(),
            diagnosis,
            proposed_test,
            model: model.to_string(),
            verified: false, // hypothesis until verification (principle 5).
        };
        // The Norn learns: store the discovery in episodic memory and
        // reinforce the brain (a useful discovery is a reward: the
        // Norn's curiosity is satisfied and its discovery drive rises).
        self.discoveries.insert(discovery.clone());
        self.norn.brain.reinforce(1.0);
        self.norn.brain.drives[drive::DISCOVERY] =
            (self.norn.brain.drives[drive::DISCOVERY] + 0.3).min(1.0);
        self.norn.brain.drives[drive::CURIOSITY] =
            (self.norn.brain.drives[drive::CURIOSITY] + 0.1).min(1.0);
        Ok(discovery)
    }

    /// Persist the Norn + its episodic memory + the call count.
    /// The Norn's own save() bytes carry its brain and pattern
    /// memory; the discoveries ride alongside them.
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let norn_bytes = self.norn.save();
        out.extend_from_slice(&(norn_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&norn_bytes);
        let disc_bytes = self.discoveries.to_bytes();
        out.extend_from_slice(&(disc_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&disc_bytes);
        out.extend_from_slice(&self.model_calls.to_le_bytes());
        out
    }

    /// Restore. Returns Err when the bytes are truncated/malformed.
    pub fn load(buf: &[u8]) -> Result<Self, String> {
        let mut pos = 0usize;
        let read_u32 = |buf: &[u8], pos: &mut usize| -> Result<u32, String> {
            if *pos + 4 > buf.len() {
                return Err("truncated".to_string());
            }
            let v = u32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap());
            *pos += 4;
            Ok(v)
        };
        let norn_len = read_u32(buf, &mut pos)? as usize;
        if pos + norn_len > buf.len() {
            return Err("truncated".to_string());
        }
        let norn = MemNorn::load(&buf[pos..pos + norn_len])
            .map_err(|e| format!("norn load: {}", e))?;
        pos += norn_len;
        let disc_len = read_u32(buf, &mut pos)? as usize;
        if pos + disc_len > buf.len() {
            return Err("truncated".to_string());
        }
        let discoveries = DiscoveryStore::from_bytes(&buf[pos..pos + disc_len])?;
        pos += disc_len;
        if pos + 8 > buf.len() {
            return Err("truncated".to_string());
        }
        let model_calls = u64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap());
        Ok(HybridNorn {
            norn,
            discoveries,
            model_calls,
        })
    }
}

/// Split a model answer into (diagnosis, proposed_test). The test is
/// the line starting with "TEST:" when present; otherwise the whole
/// answer is the diagnosis and the test is empty.
pub fn split_diagnosis_test(text: &str) -> (String, String) {
    let mut diagnosis_lines: Vec<&str> = Vec::new();
    let mut test = String::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("TEST:") {
            test = rest.trim().to_string();
        } else {
            diagnosis_lines.push(line);
        }
    }
    let diagnosis = diagnosis_lines.join("\n").trim().to_string();
    (diagnosis, test)
}
