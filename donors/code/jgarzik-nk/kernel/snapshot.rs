//! NK truth snapshot emission (booter rung 2, kernel glue).
//!
//! When the host launcher supplies the full binding on the kernel
//! command line (`snapshot_epoch=<n> snapshot_dep=<64 hex>
//! snapshot_desktop=<name>`, plus `nkvc=com2` for transport), NK
//! records genuine session observations and, once session-ready,
//! emits one `RTSN` frame (see `nk_snapshot`) over the COM2
//! supervisor channel for the Linux booter to validate.
//!
//! Facts and their sources -- nothing else is emitted:
//!
//! - shell process: `explorer.exe` spawn observed in process
//!   creation; user SID and session id read from that process's
//!   primary token / EPROCESS at emission time. Session 0 and a
//!   SYSTEM shell are refused: that is not a user session.
//! - actctx redirections: csrss writing `PEB+0x2f8`
//!   (`ActivationContextData`) into the shell, then the shell
//!   successfully opening a WinSxS DLL under that context
//!   (logon34 evidence shape). Other processes' bindings, failed
//!   opens, and pre-install opens do not count.
//! - profile path / shell / SystemRoot: registry hive values
//!   (`ProfileList\<SID>\ProfileImagePath`, Winlogon `Shell`,
//!   CurrentVersion `SystemRoot`) read at emission time.
//!   Expand-string values containing `%VAR%` are refused rather
//!   than expanded by guesswork.
//! - service endpoints: ALPC ports present in the object
//!   namespace at emission time, only where an arm kind is
//!   assigned (`IUserProfile2` -> kind 2). `TermSrvApi` exists
//!   in NK but has no assigned kind, so it is omitted and the
//!   omission logged, never assigned a kind here.
//! - epoch / dependency hash / desktop name: host binding from
//!   the command line. NK does not own these and invents no
//!   default; absent or malformed binding disables emission.
//!
//! Emission runs on the nkvc ack-server thread (clean context),
//! never inside a syscall. A refusal logs the missing facts and
//! retries at a bounded rate; a partial snapshot is never sent.
//! Sending a frame is not proof of receipt or application:
//! `heart_backed` stays false until the booter gate accepts a
//! frame received over the live arm channel in a real boot.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nk_bootinfo::BootInfo;
use nk_snapshot::{
    Collector, EnvEntry, HostBinding, Refusal, RegistryDoor, ServiceEndpoint, SessionFacts,
};

static ENABLED: AtomicBool = AtomicBool::new(false);
static SHELL_PID: AtomicU64 = AtomicU64::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);

struct State {
    binding: Option<HostBinding>,
    collector: Collector,
    seq: u64,
    last_payload_hash: Option<[u8; 32]>,
    last_refusal: alloc::string::String,
    last_attempt_100ns: u64,
    emitted: u64,
    refusals: u64,
}

static STATE: crate::kcore::spinlock::SpinLock<State> = crate::kcore::spinlock::SpinLock::new(
    crate::kcore::spinlock::Rank::TableLeaf,
    State {
        binding: None,
        collector: Collector::new(),
        seq: 0,
        last_payload_hash: None,
        last_refusal: alloc::string::String::new(),
        last_attempt_100ns: 0,
        emitted: 0,
        refusals: 0,
    },
);

fn parse_hex_hash(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        let hi = char::from(pair[0]).to_digit(16)?;
        let lo = char::from(pair[1]).to_digit(16)?;
        *slot = u8::try_from(hi * 16 + lo).ok()?;
    }
    Some(out)
}

/// Parse the host binding from the command line. All three
/// fields or none: a partial/malformed binding is logged and
/// emission stays disabled (fail closed, no defaults).
pub(crate) fn init(info: &BootInfo) {
    let mut epoch = None;
    let mut dep = None;
    let mut desktop = None;
    let mut malformed = false;
    for word in info.cmdline().split_ascii_whitespace() {
        if let Some(value) = word.strip_prefix("snapshot_epoch=") {
            epoch = value.parse::<u64>().ok().filter(|v| *v > 0);
            malformed |= epoch.is_none();
        } else if let Some(value) = word.strip_prefix("snapshot_dep=") {
            dep = parse_hex_hash(value).filter(|h| h.iter().any(|&b| b != 0));
            malformed |= dep.is_none();
        } else if let Some(value) = word.strip_prefix("snapshot_desktop=") {
            desktop = (!value.is_empty()).then(|| alloc::string::String::from(value));
            malformed |= desktop.is_none();
        }
    }
    match (epoch, dep, desktop) {
        (Some(epoch), Some(dependency_sha256), Some(desktop_name)) if !malformed => {
            STATE.lock().binding = Some(HostBinding {
                epoch,
                dependency_sha256,
                desktop_name,
            });
            ENABLED.store(true, Ordering::Release);
            kprintln!(
                "snapshot: emission armed epoch={epoch} (heart_backed=false until booter gate accepts)"
            );
        }
        (None, None, None) if !malformed => {}
        _ => {
            kprintln!("snapshot: host binding incomplete/malformed, emission disabled");
        }
    }
}

fn image_basename(image: &str) -> &str {
    image.rsplit(['\\', '/']).next().unwrap_or(image)
}

/// Process-spawn hook (process creation): record the session
/// shell. Cheap no-op unless emission is armed.
pub(crate) fn note_process_spawn(pid: u64, image: &str) {
    if !ENABLED.load(Ordering::Relaxed)
        || !image_basename(image).eq_ignore_ascii_case("explorer.exe")
    {
        return;
    }
    SHELL_PID.store(pid, Ordering::Relaxed);
    STATE.lock().collector.note_shell_spawn(pid);
    PENDING.store(true, Ordering::Relaxed);
}

/// Cross-process PEB write hook: csrss installing the process
/// activation context (`PEB+0x2f8`) into the shell.
pub(crate) fn note_peb_write(caller_pid: u64, target_pid: u64, peb_offset: u64) {
    if !ENABLED.load(Ordering::Relaxed)
        || peb_offset != 0x2f8
        || caller_pid == target_pid
        || SHELL_PID.load(Ordering::Relaxed) != target_pid
    {
        return;
    }
    STATE.lock().collector.note_actctx_install(target_pid);
    PENDING.store(true, Ordering::Relaxed);
}

/// File-open hook (`NtCreateFile`): the shell successfully
/// opening a WinSxS DLL is the binding fact. Name conversion
/// happens only for the shell process while armed.
pub(crate) fn note_file_open(pid: u64, name: &[u16], status: u32) {
    if !ENABLED.load(Ordering::Relaxed) || status != 0 || SHELL_PID.load(Ordering::Relaxed) != pid {
        return;
    }
    let path = alloc::string::String::from_utf16_lossy(name);
    if !path.to_ascii_lowercase().contains("winsxs") {
        return;
    }
    STATE.lock().collector.note_file_open(pid, &path, true);
    PENDING.store(true, Ordering::Relaxed);
}

/// Decode a registry string value exactly as the hive holds it.
/// Refuses non-string types, odd/empty data, interior NULs, and
/// `%VAR%` expansion placeholders (NK will not guess the
/// expansion the genuine caller would have used).
fn reg_string(path: &str, name: &str) -> Option<alloc::string::String> {
    for (value_name, kind, data) in crate::registry::values(path) {
        if !value_name.eq_ignore_ascii_case(name) || !matches!(kind, 1 | 2) {
            continue;
        }
        if data.is_empty() || data.len() % 2 != 0 {
            return None;
        }
        let units: alloc::vec::Vec<u16> = data
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = alloc::string::String::from_utf16(&units).ok()?;
        let text = text.trim_end_matches('\0');
        if text.is_empty() || text.contains('\0') || text.contains('%') {
            return None;
        }
        return Some(alloc::string::String::from(text));
    }
    None
}

fn endpoint_exists(path: &str) -> bool {
    let wide: alloc::vec::Vec<u16> = path.encode_utf16().collect();
    matches!(crate::object::lookup(None, &wide), Ok((_, rest)) if rest.is_empty())
}

/// Gather session facts from NK state. Every field that cannot
/// be read from its genuine source stays `None`/absent and
/// assembly refuses naming it.
fn gather_facts(shell_pid: u64) -> SessionFacts {
    let mut facts = SessionFacts::default();
    let Ok(shell) = crate::process::cid::lookup_process(shell_pid) else {
        return facts;
    };
    facts.session_id = shell.session_id_opt().filter(|id| *id > 0);
    if let Some(token) = shell.primary_token() {
        let sid = token.token().user.sid.as_bytes();
        // S-1-5-18 (SYSTEM) shell is not a user session.
        if sid != [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0] {
            facts.user_sid = Some(sid.to_vec());
        }
    }
    const WINLOGON: &str = r"Machine\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
    if let Some(shell_value) = reg_string(WINLOGON, "Shell") {
        // Door dependency hash binds the exact key/value served:
        // sha256(key_path || 0 || value_name || 0 || value).
        let key_path = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
        let mut hasher = nk_snapshot::Sha256::new();
        hasher.update(key_path.as_bytes());
        hasher.update(&[0]);
        hasher.update(b"Shell");
        hasher.update(&[0]);
        hasher.update(shell_value.as_bytes());
        facts.registry_doors.push(RegistryDoor {
            key_path: alloc::string::String::from(key_path),
            value_name: alloc::string::String::from("Shell"),
            value: shell_value.clone(),
            dependency_sha256: hasher.finalize(),
        });
        facts.shell = Some(shell_value);
    }
    if let Some(sid) = &facts.user_sid {
        if let Some(sid_text) = nk_security::sddl::sid_string(sid) {
            let profile_key = alloc::format!(
                r"Machine\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid_text}"
            );
            facts.profile_path = reg_string(&profile_key, "ProfileImagePath");
        }
    }
    if let Some(profile) = &facts.profile_path {
        facts.environment.push(EnvEntry {
            name: alloc::string::String::from("USERPROFILE"),
            value: profile.clone(),
        });
    }
    if let Some(system_root) = reg_string(
        r"Machine\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "SystemRoot",
    ) {
        facts.environment.push(EnvEntry {
            name: alloc::string::String::from("SystemRoot"),
            value: system_root,
        });
    }
    // Only endpoints with an assigned arm kind are emitted.
    if endpoint_exists(r"\RPC Control\IUserProfile2") {
        facts.services.push(ServiceEndpoint {
            name: alloc::string::String::from("IUserProfile2"),
            arm_kind: 2,
        });
    }
    facts
}

fn refusal_text(refusal: &Refusal) -> alloc::string::String {
    match refusal {
        Refusal::Missing(missing) => alloc::format!("missing={}", missing.join(",")),
        Refusal::Conflict(why) => alloc::format!("conflict={why}"),
        Refusal::Invalid(field) => alloc::format!("invalid={field}"),
    }
}

/// Emission poll, called from the nkvc ack-server thread.
/// Attempts at most once per 5 s while pending; identical facts
/// are not re-sent (payload-hash dedup), changed facts get the
/// next seq in the same epoch.
pub(crate) fn poll_emit() {
    if !ENABLED.load(Ordering::Relaxed) || !PENDING.load(Ordering::Relaxed) {
        return;
    }
    let now = crate::kcore::time::interrupt_time();
    let (binding, collector, next_seq) = {
        let mut state = STATE.lock();
        if now.saturating_sub(state.last_attempt_100ns) < 50_000_000 {
            return; // 5 s between attempts
        }
        state.last_attempt_100ns = now;
        let Some(binding) = state.binding.clone() else {
            return;
        };
        (binding, state.collector.clone(), state.seq + 1)
    };
    let Some(shell_pid) = collector.shell_pid() else {
        record_refusal(&Refusal::Missing(alloc::vec!["shell_process"]));
        return;
    };
    let facts = gather_facts(shell_pid);
    let snap = match collector.assemble(&binding, next_seq, facts) {
        Ok(snap) => snap,
        Err(refusal) => {
            record_refusal(&refusal);
            return;
        }
    };
    let frame = match nk_snapshot::encode(&snap) {
        Ok(frame) => frame,
        Err(refusal) => {
            record_refusal(&refusal);
            return;
        }
    };
    let payload_hash =
        nk_snapshot::sha256(&frame[nk_snapshot::HEADER_LEN + nk_snapshot::INTEGRITY_LEN..]);
    {
        let state = STATE.lock();
        if state.last_payload_hash == Some(payload_hash) {
            PENDING.store(false, Ordering::Relaxed);
            return;
        }
    }
    if !crate::nkvc::emit_raw(&frame) {
        record_refusal(&Refusal::Missing(alloc::vec!["nkvc_transport"]));
        return;
    }
    let mut state = STATE.lock();
    state.seq = next_seq;
    state.last_payload_hash = Some(payload_hash);
    state.emitted += 1;
    state.last_refusal.clear();
    PENDING.store(false, Ordering::Relaxed);
    kprintln!(
        "snapshot: emitted epoch={} seq={} bytes={} actctx={} (receipt/application not proven, heart_backed=false)",
        snap.epoch,
        snap.seq,
        frame.len(),
        snap.actctx.len()
    );
    crate::nkvc::emit(
        crate::nkvc::DOMAIN_EXECUTIVE,
        crate::nkvc::CODE_SNAPSHOT,
        u32::try_from(shell_pid).unwrap_or(u32::MAX),
        0,
        0,
        snap.seq,
    );
}

fn record_refusal(refusal: &Refusal) {
    let text = refusal_text(refusal);
    let mut state = STATE.lock();
    state.refusals += 1;
    if state.last_refusal != text {
        kprintln!("snapshot: refused {text} (no partial snapshot sent)");
        state.last_refusal = text;
    }
}
