//! Arm kind 5 midway: kernel glue (inbound assist transport).
//!
//! The membrane (Wine ntdll, via the Linux booter) asks NK
//! authority questions it must not fake -- query-system-info
//! policy, NtAccessCheck against the real token, token identity
//! facts -- as `RTM5` frames on the COM2 supervisor channel
//! (nkvc ack server resyncs on the magic and hands whole frames
//! here). `nk_midway::Handler` decodes strictly and answers from
//! NK truth; this module owns the two bindings the handler
//! deliberately does not:
//!
//! - Host binding: `midway_epoch=<n> midway_dep=<64 hex>` on the
//!   kernel command line, same discipline as snapshot emission.
//!   NK invents neither value; absent/malformed binding leaves
//!   the handler unarmed and every RTM5 frame is dropped with no
//!   reply. If a snapshot binding is also present it must name
//!   the same epoch/dependency -- two bindings disagreeing about
//!   the epoch is a launcher bug, and kind 5 fails closed rather
//!   than answering under a binding the snapshot never carried.
//! - Principal resolution: a session user program (`userinit.exe`
//!   / `explorer.exe` preferred, else any session>0 non-SYSTEM
//!   program spawn observed in process creation) primary token
//!   is the midway principal. Routing/visibility only: binding
//!   selects whose live NK token answers, it never alters the
//!   token, identity, or verdict. A request's
//!   `principal_ref` resolves only if it equals
//!   `nk_midway::principal_ref(epoch, session_id, user_sid)`
//!   recomputed from that token. Session 0 and a SYSTEM shell
//!   never resolve. No token, handle, or pointer crosses; the
//!   handler receives a clone of NK's own token.
//!
//! Fail closed everywhere: unarmed, no shell yet, shell exited,
//! ref mismatch, wrong epoch -- unknown principal, answered
//! `STATUS_ACCESS_DENIED` with no facts by the handler, or no
//! reply at all for untrusted frames. Nothing here caches an
//! identity/permission answer; every frame re-resolves against
//! the live shell token, so logoff/respawn changes the answer.
//!
//! Status 2026-12-16: transport + glue built offline. No NK boot
//! has answered a kind 5 request over COM2 yet; `heart_backed`
//! stays false until a real assist boot does and the booter gate
//! accepts the reply.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nk_bootinfo::BootInfo;
use nk_midway::{Handler, HostBinding, PrincipalResolver};
use nk_security::token::Token;

static ARMED: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static SESSION_PID: AtomicU64 = AtomicU64::new(0);
static PROGRAM_PID: AtomicU64 = AtomicU64::new(0);
static BINDS: AtomicU64 = AtomicU64::new(0);
static RESOLVES_OK: AtomicU64 = AtomicU64::new(0);
static RESOLVES_DENIED: AtomicU64 = AtomicU64::new(0);
static HANDLER: crate::kcore::spinlock::SpinLock<Option<Handler>> =
    crate::kcore::spinlock::SpinLock::new(crate::kcore::spinlock::Rank::TableLeaf, None);
/// Host binding dependency hash as words, so `handle_frame` can
/// build a local handler WITHOUT holding the HANDLER spinlock
/// (TableLeaf rank 40) across principal resolution: the resolver
/// takes process/token table locks of the same rank, and nesting
/// rank 40 in rank 40 is a lock-order bugcheck (proven live
/// 2026-12-16 dropin14/15, token_identity probe).
static DEP_WORDS: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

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

/// Parse the host binding from the command line. Both fields or
/// none; a snapshot binding naming a different epoch/dependency
/// disables kind 5 (fail closed, logged).
pub(crate) fn init(info: &BootInfo) {
    let mut epoch = None;
    let mut dep = None;
    let mut snap_epoch = None;
    let mut snap_dep = None;
    let mut malformed = false;
    for word in info.cmdline().split_ascii_whitespace() {
        if let Some(value) = word.strip_prefix("midway_epoch=") {
            epoch = value.parse::<u64>().ok().filter(|v| *v > 0);
            malformed |= epoch.is_none();
        } else if let Some(value) = word.strip_prefix("midway_dep=") {
            dep = parse_hex_hash(value).filter(|h| h.iter().any(|&b| b != 0));
            malformed |= dep.is_none();
        } else if let Some(value) = word.strip_prefix("snapshot_epoch=") {
            snap_epoch = value.parse::<u64>().ok().filter(|v| *v > 0);
        } else if let Some(value) = word.strip_prefix("snapshot_dep=") {
            snap_dep = parse_hex_hash(value).filter(|h| h.iter().any(|&b| b != 0));
        }
    }
    match (epoch, dep) {
        (Some(epoch), Some(dependency_sha256)) if !malformed => {
            if snap_epoch.is_some_and(|e| e != epoch)
                || snap_dep.is_some_and(|d| d != dependency_sha256)
            {
                kprintln!(
                    "midway: snapshot binding disagrees with midway binding, kind 5 disabled"
                );
                return;
            }
            for (word, chunk) in DEP_WORDS.iter().zip(dependency_sha256.chunks_exact(8)) {
                word.store(
                    u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8])),
                    Ordering::Release,
                );
            }
            *HANDLER.lock() = Some(Handler::new(HostBinding {
                epoch,
                dependency_sha256,
            }));
            EPOCH.store(epoch, Ordering::Release);
            ARMED.store(true, Ordering::Release);
            kprintln!(
                "midway: kind 5 armed epoch={epoch} (heart_backed=false until booter gate accepts a live assist)"
            );
        }
        (None, None) if !malformed => {}
        _ => {
            kprintln!("midway: host binding incomplete/malformed, kind 5 disabled");
        }
    }
}

fn image_basename(image: &str) -> &str {
    image.rsplit(['\\', '/']).next().unwrap_or(image)
}

/// Process-spawn hook (process creation): record a session user
/// program whose primary token is the midway principal.
/// `userinit.exe`/`explorer.exe` take the session slot; any other
/// session>0 non-SYSTEM program takes the program slot, so assist
/// does not wait on the desktop shell. Cheap no-op unless kind 5
/// is armed. A respawn replaces the pid; the old principal stops
/// resolving immediately. Visible hook: every bind is logged and
/// counted; token truth is read live at resolve time, unchanged.
pub(crate) fn note_process_spawn(pid: u64, image: &str) {
    if !ARMED.load(Ordering::Relaxed) {
        return;
    }
    let base = image_basename(image);
    let session_program = base.eq_ignore_ascii_case("explorer.exe")
        || base.eq_ignore_ascii_case("userinit.exe");
    if !session_program && !is_session_user_program(pid) {
        return;
    }
    let slot = if session_program { &SESSION_PID } else { &PROGRAM_PID };
    slot.store(pid, Ordering::Release);
    let binds = BINDS.fetch_add(1, Ordering::Relaxed) + 1;
    // Expose the epoch-bound principal_ref + session so the host
    // endpoint/Wine binding can name this principal. Hash only:
    // no token, handle, SID, or pointer crosses; NK re-resolves
    // against the live token on every frame, truth unchanged.
    let (session_id, principal_ref) = principal_ref_for(pid);
    kprintln!(
        "midway: principal bind pid={pid} image={base} slot={} binds={binds} session={session_id} principal_ref={principal_ref} (routing only, NK token truth unchanged)",
        if session_program { "session" } else { "program" }
    );
}

/// (session_id, principal_ref hex) for the bound pid's live
/// token, or (0, "unresolved") if it cannot be read right now.
fn principal_ref_for(pid: u64) -> (u32, alloc::string::String) {
    use core::fmt::Write as _;
    let unresolved = || (0, alloc::string::String::from("unresolved"));
    let Ok(proc_) = crate::process::cid::lookup_process(pid) else {
        return unresolved();
    };
    let Some(session_id) = proc_.session_id_opt().filter(|id| *id > 0) else {
        return unresolved();
    };
    let Some(token) = proc_.primary_token() else {
        return unresolved();
    };
    let token = token.token();
    if token.session_id != session_id {
        return unresolved();
    }
    let epoch = EPOCH.load(Ordering::Acquire);
    if epoch == 0 {
        return unresolved();
    }
    let expected =
        nk_midway::principal_ref(epoch, session_id, token.user.sid.as_bytes());
    let mut hex = alloc::string::String::with_capacity(64);
    for b in expected {
        let _ = write!(hex, "{b:02x}");
    }
    (session_id, hex)
}

/// True when `pid` is a live session>0 process whose primary
/// token is a non-SYSTEM user token in that same session.
fn is_session_user_program(pid: u64) -> bool {
    let Ok(proc_) = crate::process::cid::lookup_process(pid) else {
        return false;
    };
    let Some(session_id) = proc_.session_id_opt().filter(|id| *id > 0) else {
        return false;
    };
    let Some(token) = proc_.primary_token() else {
        return false;
    };
    let token = token.token();
    token.session_id == session_id
        && token.user.sid.as_bytes() != [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]
}

/// Resolves `principal_ref` against the live shell token.
struct ProgramResolver;

impl PrincipalResolver for ProgramResolver {
    fn resolve(&self, principal_ref: &[u8; 32], epoch: u64) -> Option<Token> {
        // Session slot wins; program slot is the shell-free path.
        let pid = match SESSION_PID.load(Ordering::Acquire) {
            0 => PROGRAM_PID.load(Ordering::Acquire),
            p => p,
        };
        if pid == 0 {
            RESOLVES_DENIED.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let shell = crate::process::cid::lookup_process(pid).ok()?;
        let session_id = shell.session_id_opt().filter(|id| *id > 0)?;
        let token = shell.primary_token()?;
        let token = token.token();
        let sid = token.user.sid.as_bytes();
        // S-1-5-18 (SYSTEM) shell is not a user session principal.
        if sid == [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0] {
            return None;
        }
        if token.session_id != session_id {
            return None;
        }
        let expected = nk_midway::principal_ref(epoch, session_id, sid);
        // Constant-time compare: the ref is a bearer name for the
        // principal; do not leak match length through timing.
        let mut diff = 0u8;
        for (a, b) in expected.iter().zip(principal_ref.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            RESOLVES_DENIED.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        RESOLVES_OK.fetch_add(1, Ordering::Relaxed);
        Some(token.clone())
    }
}

/// Handle one inbound RTM5 frame from the nkvc ack server.
/// `None` = drop with no reply (unarmed, or the handler judged
/// the frame untrusted). Runs on the ack-server thread.
pub(crate) fn handle_frame(frame: &[u8]) -> Option<alloc::vec::Vec<u8>> {
    if !ARMED.load(Ordering::Acquire) {
        return None;
    }
    // Local handler, no HANDLER lock held across resolution:
    // resolver takes same-rank (TableLeaf 40) process/token
    // table locks; nesting them under HANDLER bugchecks.
    let mut dependency_sha256 = [0u8; 32];
    for (chunk, word) in dependency_sha256
        .chunks_exact_mut(8)
        .zip(DEP_WORDS.iter())
    {
        chunk.copy_from_slice(&word.load(Ordering::Acquire).to_le_bytes());
    }
    let mut local = Handler::new(HostBinding {
        epoch: EPOCH.load(Ordering::Acquire),
        dependency_sha256,
    });
    let reply = local.handle(frame, &ProgramResolver);
    // Merge counters under the lock, briefly, nothing nested.
    if let Some(global) = HANDLER.lock().as_mut() {
        let delta = local.counters;
        for (g, d) in [
            (&mut global.counters.query_policy, delta.query_policy),
            (&mut global.counters.access_check, delta.access_check),
            (
                &mut global.counters.token_identity,
                delta.token_identity,
            ),
        ] {
            g.hits += d.hits;
            g.answered += d.answered;
            g.refused += d.refused;
            g.failures += d.failures;
            if d.last_status.is_some() {
                g.last_status = d.last_status;
            }
        }
        global.counters.dropped += delta.dropped;
    }
    reply
}

/// Kind 5 counters for supervisor reporting; `None` when unarmed.
#[allow(dead_code)]
pub(crate) fn counters() -> Option<nk_midway::Counters> {
    HANDLER.lock().as_ref().map(|h| h.counters)
}

/// Visible-hook counters: binds / resolves ok / resolves denied.
#[allow(dead_code)]
pub(crate) fn principal_counters() -> (u64, u64, u64) {
    (
        BINDS.load(Ordering::Relaxed),
        RESOLVES_OK.load(Ordering::Relaxed),
        RESOLVES_DENIED.load(Ordering::Relaxed),
    )
}
