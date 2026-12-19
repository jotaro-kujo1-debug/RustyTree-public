//! Per-executable runtime learning records.
//!
//! The profile is an append-only JSONL trace for humans and later builds.
//! Norn state is stored separately and restored for the same executable.
//! Runtime handles and pointers are observations only; they are never replayed.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::sud::{NtArgs, NtSyscall};

const EVENT_CAPACITY: usize = 8192;
const PROFILE_SCHEMA: u32 = 1;
const NORN_MAGIC: &[u8; 8] = b"ORKNORN1";

#[derive(Clone, Copy)]
struct Text {
    bytes: [u8; 128],
    len: usize,
}

impl Text {
    fn new(value: &str) -> Self {
        let mut bytes = [0; 128];
        let len = value.len().min(bytes.len());
        bytes[..len].copy_from_slice(&value.as_bytes()[..len]);
        Self { bytes, len }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[derive(Clone, Copy)]
enum Event {
    Syscall {
        number: u64,
        syscall: NtSyscall,
        args: [u64; 4],
        result: u64,
        mitigation_policy: Option<[u32; 2]>,
        dllmain_base: u64,
    },
    WindowCreate {
        hwnd: u64,
        style: u32,
        ex_style: u32,
        rect: [i32; 4],
        visible: bool,
        class_name: Text,
        title: Text,
    },
    WindowAction {
        action: &'static str,
        hwnd: u64,
        backend: Text,
        rect: [i32; 4],
        succeeded: bool,
    },
    WindowPresent {
        hwnd: u64,
        backend: Text,
        width: i32,
        height: i32,
        succeeded: bool,
    },
    DllMain {
        module: Text,
        base: u64,
        entry: u64,
        result: u32,
    },
    Outcome {
        outcome: Text,
        detail: Text,
    },
}

#[derive(Clone, Copy)]
struct SequencedEvent {
    sequence: u64,
    event: Event,
}

struct LearningState {
    app_id: String,
    run_id: u128,
    caller_id: u32,
    preferred_backend: Option<&'static str>,
    profile_path: PathBuf,
    norn_path: PathBuf,
    oracle_path: PathBuf,
    oracle_values: Mutex<HashMap<(String, String), String>>,
    events: Mutex<Vec<SequencedEvent>>,
    sequence: AtomicU64,
    dropped: AtomicU64,
    finished: AtomicBool,
    write_error_reported: AtomicBool,
}

static STATE: OnceLock<LearningState> = OnceLock::new();
static ACTIVE_DLLMAIN_BASE: AtomicU64 = AtomicU64::new(0);

/// Initialize the profile before SUD is armed. The file identity uses the
/// executable contents, so replacing an EXE starts a distinct learning record.
pub fn initialize(executable: &Path) -> Result<(), String> {
    let executable = executable
        .canonicalize()
        .map_err(|e| format!("learning: canonicalize {}: {}", executable.display(), e))?;
    let (app_id, size) = fingerprint(&executable)?;
    let root = profile_root()?;
    fs::create_dir_all(&root).map_err(|e| format!("learning: create {}: {}", root.display(), e))?;

    let profile_path = root.join(format!("{}.jsonl", app_id));
    let norn_path = root.join(format!("{}.norn", app_id));
    let oracle_path = root.join(format!("{}.oracle", app_id));
    let oracle_values = read_oracle_values(&oracle_path)?;
    let (prior_runs, preferred_backend) = match fs::read_to_string(&profile_path) {
        Ok(contents) => (
            contents
                .lines()
                .filter(|line| line.contains("\"type\":\"run_start\""))
                .count(),
            preferred_backend_from_profile(&contents),
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (0, None),
        Err(e) => return Err(format!("learning: read {}: {}", profile_path.display(), e)),
    };
    let run_id = now_ms();
    let executable_str = executable.to_string_lossy().into_owned();
    let header = format!(
        "{{\"type\":\"run_start\",\"schema\":{},\"app_id\":\"{}\",\"run_id\":{},\"exe\":\"{}\",\"exe_size\":{},\"prior_runs\":{}}}",
        PROFILE_SCHEMA,
        app_id,
        run_id,
        json_escape(&executable_str),
        size,
        prior_runs
    );
    append_line(&profile_path, &header)
        .map_err(|e| format!("learning: write {}: {}", profile_path.display(), e))?;

    STATE
        .set(LearningState {
            app_id: app_id.clone(),
            run_id,
            caller_id: u32::from_str_radix(&app_id[..8], 16).unwrap_or(1).max(1),
            preferred_backend,
            profile_path: profile_path.clone(),
            norn_path,
            oracle_path,
            oracle_values: Mutex::new(oracle_values),
            events: Mutex::new(Vec::with_capacity(EVENT_CAPACITY)),
            sequence: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            write_error_reported: AtomicBool::new(false),
        })
        .map_err(|_| "learning: profile already initialized for this process".to_string())?;

    eprintln!(
        "nanokrnl: learning profile {} ({} prior run(s))",
        profile_path.display(),
        prior_runs
    );
    if let Some(backend) = preferred_backend {
        eprintln!(
            "nanokrnl: learned host-window backend preference={}",
            backend
        );
    }

    thread::Builder::new()
        .name("orakernel-learning-writer".into())
        .spawn(writer_thread)
        .map_err(|e| format!("learning: start profile writer: {}", e))?;
    Ok(())
}

const ORACLE_CACHE_LIMIT: u64 = 16 * 1024 * 1024;
const ORACLE_VALUE_LIMIT: usize = 64 * 1024;

fn oracle_key(path: &str, name: &str) -> (String, String) {
    (path.to_lowercase(), name.to_lowercase())
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 {
        return None;
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digit = |byte: u8| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            };
            Some((digit(pair[0])? << 4) | digit(pair[1])?)
        })
        .collect()
}

fn read_oracle_values(path: &Path) -> Result<HashMap<(String, String), String>, String> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => {
            return Err(format!(
                "learning: read oracle cache {}: {}",
                path.display(),
                error
            ))
        }
    };
    if contents.len() as u64 > ORACLE_CACHE_LIMIT {
        return Err(format!(
            "learning: oracle cache {} exceeds 16 MiB",
            path.display()
        ));
    }
    let mut values = HashMap::new();
    for line in contents.lines() {
        let mut fields = line.split('\t');
        let (Some(path_hex), Some(name_hex), Some(value_hex), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(format!(
                "learning: malformed oracle cache record in {}",
                path.display()
            ));
        };
        let decode_field = |field: &str| {
            decode_hex(field)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| {
                    format!(
                        "learning: invalid oracle cache encoding in {}",
                        path.display()
                    )
                })
        };
        let key = oracle_key(&decode_field(path_hex)?, &decode_field(name_hex)?);
        let value = decode_field(value_hex)?;
        values.insert(key, value);
    }
    Ok(values)
}

/// Return an oracle registry value learned during an earlier run of this EXE.
pub fn learned_oracle_value(path: &str, name: &str) -> Option<String> {
    let state = STATE.get()?;
    state
        .oracle_values
        .lock()
        .ok()?
        .get(&oracle_key(path, name))
        .cloned()
}

/// Persist a successful oracle response as per-EXE learned registry knowledge.
pub fn record_oracle_value(path: &str, name: &str, value: &str) -> Result<(), String> {
    if path.len() > 4096 || name.len() > 4096 || value.len() > ORACLE_VALUE_LIMIT {
        return Err("learning: oracle registry value exceeds cache limits".to_string());
    }
    let state = STATE
        .get()
        .ok_or_else(|| "learning: oracle profile is not initialized".to_string())?;
    let key = oracle_key(path, name);
    let mut values = state
        .oracle_values
        .lock()
        .map_err(|_| "learning: oracle cache lock poisoned".to_string())?;
    if values.contains_key(&key) {
        return Ok(());
    }
    let line = format!(
        "{}\t{}\t{}\n",
        encode_hex(path.as_bytes()),
        encode_hex(name.as_bytes()),
        encode_hex(value.as_bytes())
    );
    let current_len = fs::metadata(&state.oracle_path)
        .map(|meta| meta.len())
        .or_else(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Ok(0)
            } else {
                Err(error)
            }
        })
        .map_err(|error| {
            format!(
                "learning: inspect oracle cache {}: {}",
                state.oracle_path.display(),
                error
            )
        })?;
    if current_len + line.len() as u64 > ORACLE_CACHE_LIMIT {
        return Err(format!(
            "learning: oracle cache {} reached its 16 MiB limit",
            state.oracle_path.display()
        ));
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&state.oracle_path)
        .map_err(|error| {
            format!(
                "learning: open oracle cache {}: {}",
                state.oracle_path.display(),
                error
            )
        })?;
    file.write_all(line.as_bytes()).map_err(|error| {
        format!(
            "learning: write oracle cache {}: {}",
            state.oracle_path.display(),
            error
        )
    })?;
    values.insert(key, value.to_string());
    Ok(())
}

/// Stable identity for this executable's learned patterns. Falls back to
/// the live thread id when no per-EXE profile is active.
pub fn caller_id(thread_id: u64) -> u32 {
    STATE
        .get()
        .map(|state| state.caller_id)
        .unwrap_or(thread_id as u32)
}

/// Previously successful host display backend for this executable, if any.
pub fn preferred_backend() -> Option<&'static str> {
    STATE.get().and_then(|state| state.preferred_backend)
}

fn preferred_backend_from_profile(contents: &str) -> Option<&'static str> {
    for line in contents.lines().rev() {
        let is_success = line.contains("\"succeeded\":true");
        let is_present = line.contains("\"type\":\"window_present\"");
        let is_show =
            line.contains("\"type\":\"window_action\"") && line.contains("\"action\":\"show\"");
        if !is_success || (!is_present && !is_show) {
            continue;
        }
        if line.contains("\"backend\":\"wayland\"") {
            return Some("wayland");
        }
        if line.contains("\"backend\":\"x11\"") {
            return Some("x11");
        }
    }
    None
}

fn profile_root() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("NANOKRNL_LEARN_DIR") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("XDG_STATE_HOME") {
        return Ok(PathBuf::from(path).join("orakernel/learned"));
    }
    let home = std::env::var_os("HOME")
        .ok_or_else(|| "learning: HOME and XDG_STATE_HOME are unset".to_string())?;
    Ok(PathBuf::from(home).join(".local/state/orakernel/learned"))
}

fn fingerprint(path: &Path) -> Result<(String, u64), String> {
    let mut file = File::open(path)
        .map_err(|e| format!("learning: open executable {}: {}", path.display(), e))?;
    let mut hash = 0xcbf29ce484222325u64;
    let mut size = 0u64;
    let mut buf = [0u8; 65536];
    loop {
        let count = file
            .read(&mut buf)
            .map_err(|e| format!("learning: read executable {}: {}", path.display(), e))?;
        if count == 0 {
            break;
        }
        size = size.saturating_add(count as u64);
        for byte in &buf[..count] {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    Ok((format!("{:016x}", hash), size))
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_data()
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

fn json_text(value: &Text) -> String {
    json_escape(&String::from_utf8_lossy(value.as_bytes()))
}

fn enqueue(event: Event) {
    let Some(state) = STATE.get() else {
        return;
    };
    if state.finished.load(Ordering::Relaxed) {
        return;
    }
    let sequence = state.sequence.fetch_add(1, Ordering::Relaxed);
    match state.events.try_lock() {
        Ok(mut events) if events.len() < EVENT_CAPACITY => {
            events.push(SequencedEvent { sequence, event });
        }
        _ => {
            state.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Record a trapped NT call without allocating or blocking in SIGSYS.
pub fn record_syscall(number: u64, args: NtArgs, result: u64) {
    let mitigation_policy = mitigation_policy_from_args(number, args);
    enqueue(Event::Syscall {
        number,
        syscall: NtSyscall::from_number(number),
        args: [args.arg1, args.arg2, args.arg3, args.arg4],
        result,
        mitigation_policy,
        dllmain_base: ACTIVE_DLLMAIN_BASE.load(Ordering::Relaxed),
    });
}

fn mitigation_policy_from_args(number: u64, args: NtArgs) -> Option<[u32; 2]> {
    if matches!(
        NtSyscall::from_number(number),
        NtSyscall::NtQueryInformationProcess
    ) && args.arg2 == 52
        && args.arg3 != 0
        && args.arg4 >= 8
    {
        let info = args.arg3 as *const u32;
        Some(unsafe {
            [
                std::ptr::read_unaligned(info),
                std::ptr::read_unaligned(info.add(1)),
            ]
        })
    } else {
        None
    }
}

pub fn record_window_create(
    hwnd: u64,
    class_name: &str,
    title: &str,
    style: u32,
    ex_style: u32,
    rect: [i32; 4],
    visible: bool,
) {
    enqueue(Event::WindowCreate {
        hwnd,
        style,
        ex_style,
        rect,
        visible,
        class_name: Text::new(class_name),
        title: Text::new(title),
    });
}

pub fn record_window_action(
    action: &'static str,
    hwnd: u64,
    backend: &str,
    rect: [i32; 4],
    succeeded: bool,
) {
    enqueue(Event::WindowAction {
        action,
        hwnd,
        backend: Text::new(backend),
        rect,
        succeeded,
    });
}

pub fn record_window_present(hwnd: u64, backend: &str, width: i32, height: i32, succeeded: bool) {
    enqueue(Event::WindowPresent {
        hwnd,
        backend: Text::new(backend),
        width,
        height,
        succeeded,
    });
}

pub fn begin_dllmain(base: u64) {
    ACTIVE_DLLMAIN_BASE.store(base, Ordering::Relaxed);
}

pub fn record_dllmain(module: &str, base: u64, entry: u64, result: u32) {
    let _ = ACTIVE_DLLMAIN_BASE.compare_exchange(base, 0, Ordering::Relaxed, Ordering::Relaxed);
    enqueue(Event::DllMain {
        module: Text::new(module),
        base,
        entry,
        result,
    });
}

/// Finish a run at a safe host-code point, flush observations and persist
/// learned Norn state. It never writes generated source or replays raw handles.
pub fn finish(outcome: &str, detail: &str) {
    let Some(state) = STATE.get() else {
        return;
    };
    if state.finished.swap(true, Ordering::Relaxed) {
        return;
    }
    let sequence = state.sequence.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut events) = state.events.lock() {
        events.push(SequencedEvent {
            sequence,
            event: Event::Outcome {
                outcome: Text::new(outcome),
                detail: Text::new(detail),
            },
        });
    } else {
        state.dropped.fetch_add(1, Ordering::Relaxed);
    }
    flush_events(state);
    persist_norn_state(state);
    let dropped = state.dropped.load(Ordering::Relaxed);
    let line = format!(
        "{{\"type\":\"run_end\",\"app_id\":\"{}\",\"run_id\":{},\"outcome\":\"{}\",\"detail\":\"{}\",\"events\":{},\"dropped\":{}}}",
        state.app_id,
        state.run_id,
        json_escape(outcome),
        json_escape(detail),
        state.sequence.load(Ordering::Relaxed),
        dropped
    );
    if let Err(e) = append_line(&state.profile_path, &line) {
        eprintln!(
            "nanokrnl: learning profile final write failed ({}): {}",
            state.profile_path.display(),
            e
        );
    } else {
        eprintln!(
            "nanokrnl: learned {} observation(s), {} dropped; profile {}",
            state.sequence.load(Ordering::Relaxed),
            dropped,
            state.profile_path.display()
        );
    }
}

fn writer_thread() {
    let mut last_norn_save = Instant::now();
    loop {
        thread::sleep(Duration::from_millis(250));
        let Some(state) = STATE.get() else {
            return;
        };
        flush_events(state);
        if last_norn_save.elapsed() >= Duration::from_secs(2) {
            persist_norn_state(state);
            last_norn_save = Instant::now();
        }
        if state.finished.load(Ordering::Relaxed) {
            return;
        }
    }
}

fn flush_events(state: &LearningState) {
    let mut batch = Vec::new();
    if let Ok(mut events) = state.events.lock() {
        batch.extend(events.drain(..));
    }
    if batch.is_empty() {
        return;
    }
    batch.sort_by_key(|event| event.sequence);
    let mut output = String::new();
    for event in batch {
        output.push_str(&event_to_json(event));
        output.push('\n');
    }
    let result = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&state.profile_path)
        .and_then(|mut file| {
            file.write_all(output.as_bytes())?;
            file.sync_data()
        });
    if let Err(error) = result {
        if !state.write_error_reported.swap(true, Ordering::Relaxed) {
            eprintln!(
                "nanokrnl: learning observations could not be persisted to {}: {}",
                state.profile_path.display(),
                error
            );
        }
    }
}

fn event_to_json(event: SequencedEvent) -> String {
    let seq = event.sequence;
    match event.event {
        Event::Syscall {
            number,
            syscall,
            args,
            result,
            mitigation_policy,
            dllmain_base,
        } => {
            let mitigation = mitigation_policy.map_or_else(String::new, |[policy, flags]| {
                format!(
                    ",\"mitigation_policy\":{{\"policy\":{},\"flags\":{}}}",
                    policy, flags
                )
            });
            let dllmain = if dllmain_base == 0 {
                String::new()
            } else {
                format!(",\"dllmain_base\":\"0x{:x}\"", dllmain_base)
            };
            format!(
                "{{\"type\":\"syscall\",\"seq\":{},\"ssn\":{},\"call\":\"{:?}\",\"args\":[{},{},{},{}],\"result\":\"0x{:016x}\"{}{}}}",
                seq, number, syscall, args[0], args[1], args[2], args[3], result, mitigation, dllmain
            )
        }
        Event::WindowCreate {
            hwnd,
            style,
            ex_style,
            rect,
            visible,
            class_name,
            title,
        } => format!(
            "{{\"type\":\"window_create\",\"seq\":{},\"hwnd\":\"0x{:x}\",\"class\":\"{}\",\"title\":\"{}\",\"style\":{},\"ex_style\":{},\"rect\":[{},{},{},{}],\"visible\":{}}}",
            seq,
            hwnd,
            json_text(&class_name),
            json_text(&title),
            style,
            ex_style,
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            visible
        ),
        Event::WindowAction {
            action,
            hwnd,
            backend,
            rect,
            succeeded,
        } => format!(
            "{{\"type\":\"window_action\",\"seq\":{},\"action\":\"{}\",\"hwnd\":\"0x{:x}\",\"backend\":\"{}\",\"rect\":[{},{},{},{}],\"succeeded\":{}}}",
            seq,
            action,
            hwnd,
            json_text(&backend),
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            succeeded
        ),
        Event::WindowPresent {
            hwnd,
            backend,
            width,
            height,
            succeeded,
        } => format!(
            "{{\"type\":\"window_present\",\"seq\":{},\"hwnd\":\"0x{:x}\",\"backend\":\"{}\",\"width\":{},\"height\":{},\"succeeded\":{}}}",
            seq,
            hwnd,
            json_text(&backend),
            width,
            height,
            succeeded
        ),
        Event::DllMain {
            module,
            base,
            entry,
            result,
        } => format!(
            "{{\"type\":\"dllmain\",\"seq\":{},\"module\":\"{}\",\"base\":\"0x{:x}\",\"entry\":\"0x{:x}\",\"result\":\"0x{:08x}\"}}",
            seq,
            json_text(&module),
            base,
            entry,
            result
        ),
        Event::Outcome { outcome, detail } => format!(
            "{{\"type\":\"outcome\",\"seq\":{},\"outcome\":\"{}\",\"detail\":\"{}\"}}",
            seq,
            json_text(&outcome),
            json_text(&detail)
        ),
    }
}

fn persist_norn_state(state: &LearningState) {
    let Some((sync, mem)) = crate::norn::try_save() else {
        return;
    };
    if sync.is_empty() || mem.is_empty() {
        return;
    }
    let mut bytes = Vec::with_capacity(24 + sync.len() + mem.len());
    bytes.extend_from_slice(NORN_MAGIC);
    bytes.extend_from_slice(&(sync.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(mem.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&sync);
    bytes.extend_from_slice(&mem);

    let temp_path = state
        .norn_path
        .with_extension(format!("{}.tmp", state.run_id));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = File::create(&temp_path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temp_path, &state.norn_path)?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        if !state.write_error_reported.swap(true, Ordering::Relaxed) {
            eprintln!(
                "nanokrnl: learned Norn state could not be saved to {}: {}",
                state.norn_path.display(),
                error
            );
        }
    }
}

/// Load persisted Sync/Memory Norn state for the currently selected EXE.
pub fn load_norn_state() -> Result<Option<(Vec<u8>, Vec<u8>)>, String> {
    let Some(state) = STATE.get() else {
        return Ok(None);
    };
    let bytes = match fs::read(&state.norn_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "learning: read Norn state {}: {}",
                state.norn_path.display(),
                error
            ))
        }
    };
    if bytes.len() < 24 || &bytes[..8] != NORN_MAGIC {
        return Err(format!(
            "learning: invalid Norn state header in {}",
            state.norn_path.display()
        ));
    }
    let sync_len = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    let mem_len = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    let sync_end = 24usize
        .checked_add(sync_len)
        .ok_or_else(|| "learning: Norn state length overflow".to_string())?;
    let mem_end = sync_end
        .checked_add(mem_len)
        .ok_or_else(|| "learning: Norn state length overflow".to_string())?;
    if mem_end != bytes.len() {
        return Err(format!(
            "learning: malformed Norn state lengths in {}",
            state.norn_path.display()
        ));
    }
    Ok(Some((
        bytes[24..sync_end].to_vec(),
        bytes[sync_end..mem_end].to_vec(),
    )))
}

#[cfg(test)]
mod tests {
    use super::{
        begin_dllmain, event_to_json, mitigation_policy_from_args, preferred_backend_from_profile,
        record_dllmain, Event, NtSyscall, SequencedEvent, ACTIVE_DLLMAIN_BASE,
    };
    use crate::sud::NtArgs;

    #[test]
    fn learns_only_a_backend_that_presented_content() {
        let profile = concat!(
            "{\"type\":\"window_action\",\"action\":\"show\",\"backend\":\"wayland\",\"succeeded\":true}\n",
            "{\"type\":\"window_present\",\"backend\":\"wayland\",\"succeeded\":false}\n",
            "{\"type\":\"window_present\",\"backend\":\"x11\",\"succeeded\":true}\n",
        );
        assert_eq!(preferred_backend_from_profile(profile), Some("x11"));
    }

    #[test]
    fn falls_back_to_a_successful_surface_when_no_present_was_recorded() {
        let profile =
            "{\"type\":\"window_action\",\"action\":\"show\",\"backend\":\"wayland\",\"succeeded\":true}\n";
        assert_eq!(preferred_backend_from_profile(profile), Some("wayland"));
    }

    #[test]
    fn records_process_mitigation_policy_in_syscall_profile() {
        let line = event_to_json(SequencedEvent {
            sequence: 48,
            event: Event::Syscall {
                number: 25,
                syscall: NtSyscall::NtQueryInformationProcess,
                args: [u64::MAX, 52, 0x1000, 8],
                result: 0,
                mitigation_policy: Some([6, 0]),
                dllmain_base: 0,
            },
        });
        assert!(line.contains("\"mitigation_policy\":{\"policy\":6,\"flags\":0}"));
    }

    #[test]
    fn associates_syscalls_with_the_active_dllmain() {
        let line = event_to_json(SequencedEvent {
            sequence: 49,
            event: Event::Syscall {
                number: 25,
                syscall: NtSyscall::NtQueryInformationProcess,
                args: [u64::MAX, 52, 0x1000, 8],
                result: 0,
                mitigation_policy: Some([11, 0]),
                dllmain_base: 0x1410e0000,
            },
        });
        assert!(line.contains("\"dllmain_base\":\"0x1410e0000\""));
    }

    #[test]
    fn records_dllmain_entry_and_result() {
        let line = event_to_json(SequencedEvent {
            sequence: 50,
            event: Event::DllMain {
                module: super::Text::new("gdi32.dll"),
                base: 0x1410e0000,
                entry: 0x1410e4900,
                result: 0,
            },
        });
        assert!(line.contains("\"entry\":\"0x1410e4900\""));
        assert!(line.contains("\"result\":\"0x00000000\""));
    }

    #[test]
    fn clears_the_dllmain_context_after_return() {
        let base = 0x1410e0000;
        begin_dllmain(base);
        assert_eq!(
            ACTIVE_DLLMAIN_BASE.load(std::sync::atomic::Ordering::Relaxed),
            base
        );
        record_dllmain("gdi32.dll", base, 0x1410e4900, 0);
        assert_eq!(
            ACTIVE_DLLMAIN_BASE.load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn captures_policy_and_flags_from_query_buffer() {
        let mut info = [6, 0x1234_5678];
        let args = NtArgs {
            arg1: u64::MAX,
            arg2: 52,
            arg3: info.as_mut_ptr() as u64,
            arg4: 8,
            rsp: 0,
        };
        assert_eq!(
            mitigation_policy_from_args(25, args),
            Some([6, 0x1234_5678])
        );
    }
}
