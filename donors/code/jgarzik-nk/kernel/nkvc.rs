//! RustyTree NKVC supervisor channel over a direct COM2 UART.
//!
//! Opt-in only (`nkvc=com2` on the kernel command line): when enabled,
//! COM2 (0x2F8) is reserved as the supervisor channel and genuine
//! `serial.sys` must not claim it.
//!
//! Two frame families share the UART:
//! - Telemetry NK -> host: 66-byte NKVC v1 observation frames
//!   (boot/process_spawn/process_exit). Observation only.
//! - Escalation ack: host sends a 112-byte `NKAR` query echoing the
//!   escalation binding (launch_id, epoch, dependency hash,
//!   request_seq); a dedicated low-priority kernel thread validates
//!   it and replies a 128-byte `NKAA` ack carrying NK-owned truth
//!   (telemetry seq, spawn/exit counts, session images NK itself has
//!   alive, uptime). A v1 query is always answered-unserved. A v2
//!   query names a door (request byte 58) NK serves from its own
//!   replayed registry truth -- Winlogon Shell/Userinit, HelpPane
//!   CLSID server registration -- and the 264-byte v2 ack carries
//!   the actual value payload plus SHA-256 over the canonical
//!   answer. Status served is set only when that lookup found a
//!   real value; a missing key/value answers unserved. Serving a
//!   registry door is not serving the program's pixels: the host
//!   consumes the payload as its heart-truth gate and labels its
//!   own membrane serve accordingly.
//!
//! - SPCall forwarding (`spcall=heart` cmdline, requires nkvc=com2):
//!   a class-134 caller thread blocks in the syscall while NK sends
//!   the opaque Warbird input blob to the host as an `NKSP` frame;
//!   the host forwards it to the genuine heart guest agent, which
//!   runs NtQuerySystemInformation(134) against genuine ClipSp and
//!   returns status + OutputData in an `NKSH` frame. NK copies the
//!   genuine reply back to the caller. No policy value is parsed,
//!   cached, or fabricated in NK; heart owns truth. Callers are
//!   serialized (one outstanding SPCall) and a reply that never
//!   arrives fails honestly after a bounded wait, header preserved.
//!
//! - Designed arm exit/enter (`arm_exit`): the general form of the
//!   SPCall forward. An NK subsystem that needs truth from outside
//!   (Wine membrane / genuine heart) calls `arm_exit(kind, ..)` and
//!   blocks expecting the VM exit; the host dispatches by kind to a
//!   registered handler and replies; NK wakes the caller on a kernel
//!   event (the designed VM enter) and the caller resumes with the
//!   reply, never knowing more than the semantics it asked for.
//!   Kind 1 is SPCall (wire `NKSP`/`NKSH`, boot-proven logon20/21).
//!   Unknown kinds fail closed in NK and on the host: a new kind is
//!   added only together with its host handler and its gate. One
//!   outstanding arm at a time (serialized); every exit/enter is
//!   counted and telemetered (code 4, latency in 100 ns units).
//!
//! The host resyncs on frame magic and sequence gaps make dropped
//! telemetry visible. Emission never blocks a caller beyond one
//! bounded UART write, and a contended emitter drops the telemetry
//! frame (visible as a sequence gap) instead of spinning in
//! process-exit context. Ack requests are validated fail-closed
//! (magic/version/bounds/charset/checksum, monotonic request_seq
//! with idempotent replay of the identical request); anything else
//! is dropped without a reply.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use nk_bootinfo::{BootInfo, Serial};

use crate::arch::Uart;

const COM2_BASE: u16 = 0x2F8;

/// Observation domains (host `DOMAIN_BY_ID`).
pub(crate) const DOMAIN_EXECUTIVE: u16 = 1;

/// Executive observation codes.
pub(crate) const CODE_BOOT: u32 = 1;
pub(crate) const CODE_PROCESS_SPAWN: u32 = 2;
pub(crate) const CODE_PROCESS_EXIT: u32 = 3;
/// Designed arm exit/enter completed (reply or timeout): status is
/// the reply status (`STATUS_TIMEOUT` 0x102 on timeout), value is
/// the exit->enter latency in 100 ns units.
pub(crate) const CODE_ARM_ENTER: u32 = 4;
/// Truth snapshot frame emitted on COM2: value is the snapshot
/// seq. Emission only -- receipt/application is the booter's
/// gate to prove, never asserted here.
pub(crate) const CODE_SNAPSHOT: u32 = 5;

/// Arm kinds for [`arm_exit`]. A kind exists only with its host
/// handler and gate; unknown kinds fail closed on both sides.
pub(crate) const ARM_KIND_SPCALL: u16 = 1;
/// Arm kind 5 (midway): inbound direction -- the membrane asks,
/// NK answers from its own truth (query-system-info policy,
/// access check against the real token, token identity facts).
/// Handler is `nk_midway::Handler` (`lib/midway`) behind kernel
/// glue in `crate::midway`, matching the booter
/// `midway_codec.py` RTM5 frame. The ack server resyncs on the
/// RTM5 magic and dispatches whole frames there; unarmed (no
/// `midway_epoch`/`midway_dep` host binding) or untrusted frames
/// are dropped with no reply. No boot has answered a kind 5
/// request yet, so `heart_backed` stays false until one does.
pub(crate) const ARM_KIND_MIDWAY: u16 = 5;
/// RTM5 inbound frame: header 63 + integrity 32 + payload
/// (payload length u32 at offset 59, capped by the handler).
const MIDWAY_MAGIC: &[u8; 4] = b"RTM5";
const MIDWAY_HEADER: usize = 63;
const MIDWAY_INTEGRITY: usize = 32;
const MIDWAY_MAX_FRAME: usize = MIDWAY_HEADER + MIDWAY_INTEGRITY + nk_midway::MAX_PAYLOAD;

const REQUEST_MAGIC: &[u8; 4] = b"NKAR";
const SPCALL_REQ_MAGIC: &[u8; 4] = b"NKSP";
const SPCALL_REPLY_MAGIC: &[u8; 4] = b"NKSH";
/// NKSP header: magic, version u16, kind u16, seq u64, input_len u32,
/// output_capacity u32, spcall_version u32, fnv1a(header[..28]) u32,
/// then the opaque input blob.
const SPCALL_REQ_HEADER: usize = 32;
/// NKSH header: magic, version u16, kind u16, seq u64, status u32,
/// output_size u32, return_length u32, payload_len u32,
/// fnv1a(header[..32]) u32, then the genuine OutputData payload.
const SPCALL_REPLY_HEADER: usize = 36;
const SPCALL_MAX_BLOB: usize = 4096;
const ACK_MAGIC: &[u8; 4] = b"NKAA";
const REQUEST_LEN: usize = 112;
const ACK_LEN: usize = 128;
const ACK_V2_LEN: usize = 264;
const ANSWER_PAYLOAD_MAX: usize = 96;
const STATUS_ANSWERED_UNSERVED: u8 = 0;
const STATUS_SERVED: u8 = 1;
/// v2 doors served from NK registry truth.
const DOOR_WINLOGON_SHELL: u8 = 1;
const DOOR_WINLOGON_USERINIT: u8 = 2;
const DOOR_HELPPANE_CLSID_SERVER: u8 = 3;

static UART: nk_kcore::BootOnce<Option<Uart>> = nk_kcore::BootOnce::new();
static SEQ: AtomicU64 = AtomicU64::new(0);
static EMITTING: AtomicBool = AtomicBool::new(false);
static SPAWNS: AtomicU32 = AtomicU32::new(0);
static EXITS: AtomicU32 = AtomicU32::new(0);
/// Alive counts for session images: logonui, dwm, userinit, explorer.
static SESSION_ALIVE: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
const SESSION_IMAGES: [&str; 4] = ["logonui.exe", "dwm.exe", "userinit.exe", "explorer.exe"];
static LAST_REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);
static SPCALL_ENABLED: AtomicBool = AtomicBool::new(false);
static SPCALL_LOCK: AtomicBool = AtomicBool::new(false);
static SPCALL_SEQ: AtomicU64 = AtomicU64::new(0);
static SPCALL_REPLY_SEQ: AtomicU64 = AtomicU64::new(0);
static SPCALL_REPLY_STATUS: AtomicU32 = AtomicU32::new(0);
static SPCALL_REPLY_OUT_SIZE: AtomicU32 = AtomicU32::new(0);
static SPCALL_REPLY_RET_LEN: AtomicU32 = AtomicU32::new(0);
static SPCALL_REPLY_PAYLOAD_LEN: AtomicU32 = AtomicU32::new(0);
/// Genuine OutputData from the heart, written only by the ack-server
/// thread before it publishes SPCALL_REPLY_SEQ (Release), read only by
/// the single serialized SPCall caller after observing that seq
/// (Acquire). The lock guarantees one reader/writer pair at a time.
// ATOMIC(stat): SPCall reply mailbox, seq-published, single outstanding call
static SPCALL_REPLY_PAYLOAD: SpCallPayload =
    SpCallPayload(core::cell::UnsafeCell::new([0; SPCALL_MAX_BLOB]));
struct SpCallPayload(core::cell::UnsafeCell<[u8; SPCALL_MAX_BLOB]>);
// SAFETY: access is serialized by SPCALL_LOCK + seq publication above;
// no two threads touch the payload concurrently.
unsafe impl Sync for SpCallPayload {}
static LAST_REQUEST_HASH: AtomicU32 = AtomicU32::new(0);
/// Designed-enter wake: the ack server sets this when a validated
/// arm reply lands in the mailbox; the blocked `arm_exit` caller
/// waits on it instead of polling.
static ARM_REPLY_EVENT: crate::kcore::StaticEvent = crate::kcore::StaticEvent::new();
static ARM_EXITS: AtomicU64 = AtomicU64::new(0);
static ARM_ENTERS: AtomicU64 = AtomicU64::new(0);
static ARM_TIMEOUTS: AtomicU64 = AtomicU64::new(0);
static ARM_LAST_LATENCY_100NS: AtomicU64 = AtomicU64::new(0);
static ARM_MAX_LATENCY_100NS: AtomicU64 = AtomicU64::new(0);

fn arm_reply_event() -> core::pin::Pin<&'static crate::kcore::Event> {
    ARM_REPLY_EVENT.get_or_init(crate::kcore::EventKind::Synchronization, false)
}

/// Enable the channel iff the command line carries `nkvc=com2` and
/// the diagnostic console is not itself on COM2. Emits the boot
/// frame (seq 1) so the host can prove the channel before any
/// process exists, then starts the ack server thread.
pub(crate) fn init(info: &BootInfo) {
    let want = info
        .cmdline()
        .split_ascii_whitespace()
        .any(|w| w == "nkvc=com2");
    SPCALL_ENABLED.store(
        info.cmdline()
            .split_ascii_whitespace()
            .any(|w| w == "spcall=heart"),
        Ordering::Relaxed,
    );
    if !want {
        UART.init(None);
        return;
    }
    if info.serial.kind == Serial::PORT_16550 && info.serial.base == u64::from(COM2_BASE) {
        kprintln!("nkvc: console is on COM2, supervisor channel refused");
        UART.init(None);
        return;
    }
    // SAFETY: COM2 is the architecturally fixed ISA 16550 base; the
    // constructor scratch-probes presence before initializing, and
    // opting in reserves the port from genuine serial.sys.
    let uart = unsafe { Uart::new_at(COM2_BASE) };
    let present = uart.is_some();
    if !present {
        kprintln!("nkvc: no 16550 at COM2 (0x2f8), channel disabled");
    }
    UART.init(uart);
    if present {
        emit(DOMAIN_EXECUTIVE, CODE_BOOT, 0, 0, 0, u64::from(COM2_BASE));
        // Normal priority, mostly asleep: a low-priority thread
        // starved under TCG session load and the 16-byte RX FIFO
        // overran before it drained a query (2026-12-14 session
        // ack probe: query resent, never answered).
        if let Err(why) = crate::kcore::thread::create(
            ack_server,
            0,
            crate::kcore::thread::NORMAL_PRIORITY,
            crate::kcore::thread::ANYWHERE,
        ) {
            kprintln!("nkvc: ack server thread failed: {why}");
        }
    }
}

/// True when the supervisor channel owns COM2. PnP must not start
/// genuine Serial/serenum on it: their ISR steals ack-query RX
/// bytes (telemetry TX still worked, masking the theft; session
/// ack probe 2026-12-14). Reservation is by instance: the second
/// ACPI serial port is COM2 on this machine shape.
pub(crate) fn reserves_instance(instance: &str) -> bool {
    matches!(UART.try_get(), Some(Some(_))) && instance.eq_ignore_ascii_case(r"ACPI\PNP0501\2")
}

fn session_index(image: &[u8]) -> Option<usize> {
    let base = image
        .rsplit(|&b| b == b'\\' || b == b'/')
        .next()
        .unwrap_or(image);
    SESSION_IMAGES.iter().position(|name| {
        name.len() == base.len()
            && name
                .bytes()
                .zip(base.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

/// Record a real process spawn for ack session truth. Called at
/// the same site that emits the spawn telemetry frame; counts the
/// spawn even if the telemetry frame itself is dropped.
pub(crate) fn note_spawn(image: &str) {
    SPAWNS.fetch_add(1, Ordering::Relaxed);
    if let Some(i) = session_index(image.as_bytes()) {
        SESSION_ALIVE[i].fetch_add(1, Ordering::Relaxed);
    }
}

/// Record a real process exit (image file name bytes, NUL-padded).
pub(crate) fn note_exit(image: &[u8]) {
    EXITS.fetch_add(1, Ordering::Relaxed);
    let end = image.iter().position(|&b| b == 0).unwrap_or(image.len());
    if let Some(i) = session_index(&image[..end]) {
        let _ = SESSION_ALIVE[i].try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            Some(n.saturating_sub(1))
        });
    }
}

fn session_mask() -> u32 {
    let mut mask = 0u32;
    for (i, alive) in SESSION_ALIVE.iter().enumerate() {
        if alive.load(Ordering::Relaxed) > 0 {
            mask |= 1 << i;
        }
    }
    mask
}

fn fnv1a(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in data {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Write one raw frame (truth snapshot `RTSN`) on the supervisor
/// channel under the emitter lock. False when the channel is
/// down; the caller then refuses honestly and retries later.
pub(crate) fn emit_raw(frame: &[u8]) -> bool {
    let Some(Some(uart)) = UART.try_get() else {
        return false;
    };
    while EMITTING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        crate::kcore::wait::delay(-10_000); // 1 ms
    }
    write_locked(uart, frame);
    EMITTING.store(false, Ordering::Release);
    true
}

fn write_locked(uart: &Uart, frame: &[u8]) {
    for &b in frame {
        uart.put(b);
    }
}

/// Emit one observation frame. Real values only: `pid`/`tid` are the
/// subject process/thread (0 for kernel context), `status` the real
/// NTSTATUS where one exists, `value` a measured quantity.
pub(crate) fn emit(domain: u16, code: u32, pid: u32, tid: u32, status: u32, value: u64) {
    let Some(Some(uart)) = UART.try_get() else {
        return;
    };
    let seq = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    if EMITTING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return; // dropped; host sees the sequence gap
    }
    let mut f = [0u8; 66];
    f[0..4].copy_from_slice(b"NKVC");
    f[4..6].copy_from_slice(&1u16.to_le_bytes()); // version
    f[6..8].copy_from_slice(&1u16.to_le_bytes()); // channel telemetry
    f[8..10].copy_from_slice(&1u16.to_le_bytes()); // type observation
    f[12..20].copy_from_slice(&seq.to_le_bytes());
    f[20..24].copy_from_slice(&42u32.to_le_bytes()); // payload len
    // interrupt_time is in 100ns units.
    let ts_ns = crate::kcore::time::interrupt_time().saturating_mul(100);
    f[24..32].copy_from_slice(&ts_ns.to_le_bytes());
    f[32..36].copy_from_slice(&pid.to_le_bytes());
    f[36..40].copy_from_slice(&tid.to_le_bytes());
    f[40..42].copy_from_slice(&domain.to_le_bytes());
    f[42..46].copy_from_slice(&code.to_le_bytes());
    f[46..50].copy_from_slice(&status.to_le_bytes());
    f[50..58].copy_from_slice(&value.to_le_bytes());
    // duration_ns 0 at f[58..66]: not measured, not invented.
    write_locked(uart, &f);
    EMITTING.store(false, Ordering::Release);
}

/// Serve one v2 door from NK's own registry: the named value's
/// (type, data) exactly as the replayed hive holds it. `None`
/// when the key/value is absent, not a string type, empty, or
/// longer than the wire payload -- the ack then answers unserved,
/// never a fabricated value.
fn serve_door(door: u8) -> Option<(u32, alloc::vec::Vec<u8>)> {
    const WINLOGON: &str = r"Machine\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
    let (paths, name): (&[&str], &str) = match door {
        DOOR_WINLOGON_SHELL => (&[WINLOGON], "Shell"),
        DOOR_WINLOGON_USERINIT => (&[WINLOGON], "Userinit"),
        DOOR_HELPPANE_CLSID_SERVER => (
            &[
                // InprocServer32 / LocalServer32 subkeys, default value.
                r"Machine\SOFTWARE\Classes\CLSID\{8cec58e7-07a1-11d9-b15e-000d56bfe6ee}\InprocServer32",
                r"Machine\SOFTWARE\Classes\CLSID\{8cec58e7-07a1-11d9-b15e-000d56bfe6ee}\LocalServer32",
            ],
            "",
        ),
        _ => return None,
    };
    for path in paths {
        for (value_name, kind, data) in crate::registry::values(path) {
            // REG_SZ / REG_EXPAND_SZ only; the payload is the
            // string truth the host consumes.
            if value_name.eq_ignore_ascii_case(name)
                && matches!(kind, 1 | 2)
                && !data.is_empty()
                && data.len() <= ANSWER_PAYLOAD_MAX
            {
                return Some((kind, data));
            }
        }
    }
    None
}

/// Validate one NKAR request frame; on success return the NKAA ack
/// frame (v1 128 bytes, v2 264) and its length. Fail-closed: any
/// malformation, stale/replayed-with-different-binding
/// request_seq, or bad checksum = no reply.
fn answer_request(frame: &[u8; REQUEST_LEN]) -> Option<([u8; ACK_V2_LEN], usize)> {
    if &frame[0..4] != REQUEST_MAGIC {
        return None;
    }
    let version = u16::from_le_bytes(frame[4..6].try_into().ok()?);
    let kind = u16::from_le_bytes(frame[6..8].try_into().ok()?);
    let request_seq = u64::from_le_bytes(frame[8..16].try_into().ok()?);
    let epoch = u64::from_le_bytes(frame[16..24].try_into().ok()?);
    let dep = &frame[24..56];
    let launch_len = usize::from(frame[56]);
    let why_code = frame[57];
    if !matches!(version, 1 | 2) || kind != 1 || request_seq == 0 || epoch == 0 {
        return None;
    }
    if !(1..=32).contains(&launch_len) || !(1..=5).contains(&why_code) {
        return None;
    }
    let door = frame[58];
    let door_ok = if version == 1 {
        door == 0
    } else {
        matches!(
            door,
            DOOR_WINLOGON_SHELL | DOOR_WINLOGON_USERINIT | DOOR_HELPPANE_CLSID_SERVER
        )
    };
    if !door_ok || frame[59] != 0 || frame[100..REQUEST_LEN] != [0; 12] {
        return None;
    }
    if dep.iter().all(|&b| b == 0) {
        return None;
    }
    let launch = &frame[60..60 + launch_len];
    if frame[60 + launch_len..92].iter().any(|&b| b != 0) {
        return None;
    }
    let launch_ok = launch
        .iter()
        .enumerate()
        .all(|(i, &b)| b.is_ascii_alphanumeric() || (i > 0 && matches!(b, b'.' | b'_' | b'-')));
    if !launch_ok {
        return None;
    }
    let checksum = u32::from_le_bytes(frame[96..100].try_into().ok()?);
    if checksum != fnv1a(&frame[..96]) {
        return None;
    }
    // Monotonic request_seq; identical replay re-acks (the first
    // ack may have been lost on the wire), different binding with
    // an old seq is dropped.
    let hash = fnv1a(&frame[..96]);
    let last = LAST_REQUEST_SEQ.load(Ordering::Relaxed);
    if request_seq < last
        || (request_seq == last && LAST_REQUEST_HASH.load(Ordering::Relaxed) != hash)
    {
        return None;
    }
    LAST_REQUEST_SEQ.store(request_seq, Ordering::Relaxed);
    LAST_REQUEST_HASH.store(hash, Ordering::Relaxed);

    let mask = session_mask();
    let session_complete = u8::from(mask & 0b1100 == 0b1100);
    // v2: actually serve the named door from registry truth.
    let answer = if version == 2 { serve_door(door) } else { None };
    let mut ack = [0u8; ACK_V2_LEN];
    ack[0..4].copy_from_slice(ACK_MAGIC);
    ack[4..6].copy_from_slice(&version.to_le_bytes());
    ack[6..8].copy_from_slice(&2u16.to_le_bytes()); // type ack
    ack[8..16].copy_from_slice(&request_seq.to_le_bytes());
    ack[16..24].copy_from_slice(&epoch.to_le_bytes());
    ack[24..56].copy_from_slice(dep);
    ack[56] = frame[56];
    ack[57] = if answer.is_some() {
        STATUS_SERVED
    } else {
        STATUS_ANSWERED_UNSERVED
    };
    ack[58] = session_complete;
    ack[59] = door;
    ack[60..60 + launch_len].copy_from_slice(launch);
    ack[92..100].copy_from_slice(&SEQ.load(Ordering::Relaxed).to_le_bytes());
    ack[100..104].copy_from_slice(&SPAWNS.load(Ordering::Relaxed).to_le_bytes());
    ack[104..108].copy_from_slice(&EXITS.load(Ordering::Relaxed).to_le_bytes());
    ack[108..112].copy_from_slice(&mask.to_le_bytes());
    ack[112..120].copy_from_slice(&crate::kcore::time::interrupt_time().to_le_bytes());
    if version == 1 {
        let sum = fnv1a(&ack[..120]);
        ack[120..124].copy_from_slice(&sum.to_le_bytes());
        return Some((ack, ACK_LEN));
    }
    if let Some((kind, data)) = answer {
        // Canonical answer hash: door || type_le || len_le || data.
        let mut hasher = nk_security::ci::Sha256::new();
        hasher.update(&[door]);
        hasher.update(&kind.to_le_bytes());
        hasher.update(&(data.len() as u32).to_le_bytes());
        hasher.update(&data);
        ack[120..152].copy_from_slice(&hasher.finalize());
        ack[152..156].copy_from_slice(&kind.to_le_bytes());
        ack[156..160].copy_from_slice(&(data.len() as u32).to_le_bytes());
        ack[160..160 + data.len()].copy_from_slice(&data);
    }
    let sum = fnv1a(&ack[..256]);
    ack[256..260].copy_from_slice(&sum.to_le_bytes());
    Some((ack, ACK_V2_LEN))
}

/// Record one validated NKSH reply into the mailbox and publish it.
fn accept_spcall_reply(frame: &[u8]) {
    if frame.len() < SPCALL_REPLY_HEADER || &frame[0..4] != SPCALL_REPLY_MAGIC {
        return;
    }
    let version = u16::from_le_bytes(frame[4..6].try_into().unwrap_or([0; 2]));
    let kind = u16::from_le_bytes(frame[6..8].try_into().unwrap_or([0; 2]));
    let seq = u64::from_le_bytes(frame[8..16].try_into().unwrap_or([0; 8]));
    let status = u32::from_le_bytes(frame[16..20].try_into().unwrap_or([0; 4]));
    let out_size = u32::from_le_bytes(frame[20..24].try_into().unwrap_or([0; 4]));
    let ret_len = u32::from_le_bytes(frame[24..28].try_into().unwrap_or([0; 4]));
    let payload_len = u32::from_le_bytes(frame[28..32].try_into().unwrap_or([0; 4])) as usize;
    let checksum = u32::from_le_bytes(frame[32..36].try_into().unwrap_or([0; 4]));
    if version != 1
        || kind != 2
        || seq == 0
        || payload_len > SPCALL_MAX_BLOB
        || frame.len() != SPCALL_REPLY_HEADER + payload_len
        || checksum != fnv1a(&frame[..32])
    {
        return;
    }
    // SAFETY: serialized mailbox, see SPCALL_REPLY_PAYLOAD.
    unsafe {
        (&mut (*SPCALL_REPLY_PAYLOAD.0.get()))[..payload_len]
            .copy_from_slice(&frame[SPCALL_REPLY_HEADER..]);
    }
    SPCALL_REPLY_STATUS.store(status, Ordering::Relaxed);
    SPCALL_REPLY_OUT_SIZE.store(out_size, Ordering::Relaxed);
    SPCALL_REPLY_RET_LEN.store(ret_len, Ordering::Relaxed);
    SPCALL_REPLY_PAYLOAD_LEN.store(payload_len as u32, Ordering::Relaxed);
    SPCALL_REPLY_SEQ.store(seq, Ordering::Release);
    // Designed VM enter: wake the blocked arm_exit caller now,
    // not at its next poll tick.
    arm_reply_event().set();
}

/// Reply carried back through the designed VM enter: exactly the
/// status/sizes/payload the outside handler produced.
pub(crate) struct ArmReply {
    pub status: u32,
    pub output_size: u32,
    pub return_length: u32,
    pub payload: alloc::vec::Vec<u8>,
}

/// Designed VM exit/enter: send one arm of `kind` to the host and
/// block expecting the exit; the host dispatches to its registered
/// handler (Wine membrane / genuine heart), replies, and this
/// caller resumes on the enter wake with the reply. The caller
/// sees only the semantics it asked for -- no socket, no VM, no
/// fabricated answer. Unknown kind, disabled gate, down channel,
/// or timeout all return None and the caller fails honestly.
///
/// `aux` is kind-specific (SPCall: the caller's Version field).
/// `timeout_100ns` bounds the whole exit; the heart may still be
/// booting when the first caller asks, so SPCall passes 900 s.
/// One outstanding arm at a time: callers serialize on the lock,
/// which also makes the reply mailbox single-reader.
pub(crate) fn arm_exit(
    kind: u16,
    payload: &[u8],
    reply_capacity: u32,
    aux: u32,
    timeout_100ns: i64,
) -> Option<ArmReply> {
    // Kind gate: a kind exists only with its host handler.
    let enabled = match kind {
        ARM_KIND_SPCALL => SPCALL_ENABLED.load(Ordering::Relaxed),
        // Kind 5 is inbound-only (membrane asks, NK answers via
        // `nk_midway::Handler`); it never exits through here.
        ARM_KIND_MIDWAY => false,
        _ => false,
    };
    if !enabled
        || payload.is_empty()
        || payload.len() > SPCALL_MAX_BLOB
        || reply_capacity == 0
        || reply_capacity as usize > SPCALL_MAX_BLOB
        || timeout_100ns <= 0
    {
        return None;
    }
    let Some(Some(uart)) = UART.try_get() else {
        return None;
    };
    let uart = *uart;
    // Serialize callers: one outstanding arm on the wire.
    while SPCALL_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        crate::kcore::wait::delay(-10_000); // 1 ms
    }
    let started = crate::kcore::time::interrupt_time();
    let seq = SPCALL_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    ARM_EXITS.fetch_add(1, Ordering::Relaxed);
    let mut frame = alloc::vec![0u8; SPCALL_REQ_HEADER + payload.len()];
    frame[0..4].copy_from_slice(SPCALL_REQ_MAGIC);
    frame[4..6].copy_from_slice(&1u16.to_le_bytes());
    frame[6..8].copy_from_slice(&kind.to_le_bytes());
    frame[8..16].copy_from_slice(&seq.to_le_bytes());
    frame[16..20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    frame[20..24].copy_from_slice(&reply_capacity.to_le_bytes());
    frame[24..28].copy_from_slice(&aux.to_le_bytes());
    let sum = fnv1a(&frame[..28]);
    frame[28..32].copy_from_slice(&sum.to_le_bytes());
    frame[SPCALL_REQ_HEADER..].copy_from_slice(payload);
    // Clear any stale enter wake before the exit frame goes out;
    // the real reply cannot arrive before the host sees it.
    arm_reply_event().reset();
    while EMITTING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        crate::kcore::wait::delay(-10_000);
    }
    write_locked(&uart, &frame);
    EMITTING.store(false, Ordering::Release);
    // Designed enter: block on the reply event, not a poll tick.
    // A wake whose seq is not ours (late reply to a timed-out arm)
    // re-waits for the remainder; only our seq completes the arm.
    let deadline = started.saturating_add(timeout_100ns as u64);
    let mut reply = None;
    loop {
        if SPCALL_REPLY_SEQ.load(Ordering::Acquire) == seq {
            let payload_len = SPCALL_REPLY_PAYLOAD_LEN.load(Ordering::Relaxed) as usize;
            // SAFETY: serialized mailbox, see SPCALL_REPLY_PAYLOAD.
            let payload = unsafe {
                (&(*SPCALL_REPLY_PAYLOAD.0.get()))[..payload_len.min(SPCALL_MAX_BLOB)].to_vec()
            };
            reply = Some(ArmReply {
                status: SPCALL_REPLY_STATUS.load(Ordering::Relaxed),
                output_size: SPCALL_REPLY_OUT_SIZE.load(Ordering::Relaxed),
                return_length: SPCALL_REPLY_RET_LEN.load(Ordering::Relaxed),
                payload,
            });
            break;
        }
        let now = crate::kcore::time::interrupt_time();
        if now >= deadline {
            break;
        }
        let remaining = (deadline - now).min(i64::MAX as u64) as i64;
        // Relative timeout in 100 ns units (negative = relative).
        let _ = arm_reply_event().wait(Some(-remaining));
    }
    let latency = crate::kcore::time::interrupt_time().saturating_sub(started);
    ARM_LAST_LATENCY_100NS.store(latency, Ordering::Relaxed);
    let _ = ARM_MAX_LATENCY_100NS.try_update(Ordering::Relaxed, Ordering::Relaxed, |m| {
        Some(m.max(latency))
    });
    let status = match &reply {
        Some(r) => {
            ARM_ENTERS.fetch_add(1, Ordering::Relaxed);
            r.status
        }
        None => {
            ARM_TIMEOUTS.fetch_add(1, Ordering::Relaxed);
            0x102 // STATUS_TIMEOUT, recorded not fabricated as an answer
        }
    };
    SPCALL_LOCK.store(false, Ordering::Release);
    // Observable exit/enter for the host supervisor; dropped under
    // emitter contention shows as a telemetry sequence gap.
    emit(
        DOMAIN_EXECUTIVE,
        CODE_ARM_ENTER,
        crate::process::process::current_pid() as u32,
        0,
        status,
        latency,
    );
    reply
}

/// Arm exit/enter counters: (exits, enters, timeouts,
/// last_latency_100ns, max_latency_100ns). Read by the next
/// supervisor-query door; telemetry code 4 carries per-arm data
/// today.
#[allow(dead_code)]
pub(crate) fn arm_stats() -> (u64, u64, u64, u64, u64) {
    (
        ARM_EXITS.load(Ordering::Relaxed),
        ARM_ENTERS.load(Ordering::Relaxed),
        ARM_TIMEOUTS.load(Ordering::Relaxed),
        ARM_LAST_LATENCY_100NS.load(Ordering::Relaxed),
        ARM_MAX_LATENCY_100NS.load(Ordering::Relaxed),
    )
}

/// Forward one opaque class-134 SPCall blob to the genuine heart:
/// arm kind 1 through the designed exit/enter. Returns (status,
/// output_size, return_length, output payload) exactly as the
/// heart kernel produced them, or None when forwarding is not
/// enabled, the channel is down, or no reply arrives in 900 s
/// (the heart may still be booting when wininit/lsass first ask;
/// the host bridge queues until the genuine agent answers). The
/// caller must then fail honestly; no policy is fabricated here.
pub(crate) fn forward_spcall(
    input: &[u8],
    output_capacity: u32,
    spcall_version: u32,
) -> Option<(u32, u32, u32, alloc::vec::Vec<u8>)> {
    let reply = arm_exit(
        ARM_KIND_SPCALL,
        input,
        output_capacity,
        spcall_version,
        9_000_000_000, // 900 s in 100 ns units
    )?;
    Some((
        reply.status,
        reply.output_size,
        reply.return_length,
        reply.payload,
    ))
}

/// Ack server thread: poll COM2 RX, resync on NKAR/NKSH/RTM5
/// magic, answer valid escalation queries, record SPCall
/// replies, and dispatch inbound kind 5 midway frames to
/// `crate::midway` (reply written back on the same channel;
/// dropped frames get no reply). Bounded work per wake; sleeps
/// 2 ms between polls so boot/session threads are never starved.
fn ack_server(_: usize) {
    let Some(Some(uart)) = UART.try_get() else {
        return;
    };
    let uart = *uart;
    // Longest inbound frame: RTM5 header + integrity + max payload.
    let mut frame = alloc::vec![0u8; MIDWAY_MAX_FRAME];
    let mut filled = 0usize;
    let mut want = 0usize; // 0 = still resyncing on magic
    loop {
        let mut progressed = false;
        while let Some(byte) = uart.try_get() {
            progressed = true;
            if want == 0 {
                frame[filled] = byte;
                filled += 1;
                while filled > 0
                    && frame[..filled] != REQUEST_MAGIC[..filled]
                    && frame[..filled] != SPCALL_REPLY_MAGIC[..filled]
                    && frame[..filled] != MIDWAY_MAGIC[..filled]
                {
                    frame.copy_within(1..filled, 0);
                    filled -= 1;
                }
                if filled == 4 {
                    want = if &frame[..4] == REQUEST_MAGIC {
                        REQUEST_LEN
                    } else if &frame[..4] == MIDWAY_MAGIC {
                        MIDWAY_HEADER
                    } else {
                        SPCALL_REPLY_HEADER
                    };
                }
                continue;
            }
            frame[filled] = byte;
            filled += 1;
            if filled == SPCALL_REPLY_HEADER && &frame[..4] == SPCALL_REPLY_MAGIC {
                let payload_len =
                    u32::from_le_bytes(frame[28..32].try_into().unwrap_or([0; 4])) as usize;
                if payload_len > SPCALL_MAX_BLOB {
                    filled = 0;
                    want = 0;
                    continue;
                }
                want = SPCALL_REPLY_HEADER + payload_len;
            }
            if filled == MIDWAY_HEADER && &frame[..4] == MIDWAY_MAGIC {
                let payload_len =
                    u32::from_le_bytes(frame[59..63].try_into().unwrap_or([0; 4])) as usize;
                if payload_len > nk_midway::MAX_PAYLOAD {
                    filled = 0;
                    want = 0;
                    continue;
                }
                want = MIDWAY_HEADER + MIDWAY_INTEGRITY + payload_len;
            }
            if filled == want {
                if &frame[..4] == REQUEST_MAGIC {
                    let mut req = [0u8; REQUEST_LEN];
                    req.copy_from_slice(&frame[..REQUEST_LEN]);
                    if let Some((ack, ack_len)) = answer_request(&req) {
                        while EMITTING
                            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                            .is_err()
                        {
                            crate::kcore::wait::delay(-10_000); // 1 ms
                        }
                        write_locked(&uart, &ack[..ack_len]);
                        EMITTING.store(false, Ordering::Release);
                    }
                } else if &frame[..4] == MIDWAY_MAGIC {
                    if let Some(reply) = crate::midway::handle_frame(&frame[..want]) {
                        while EMITTING
                            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                            .is_err()
                        {
                            crate::kcore::wait::delay(-10_000); // 1 ms
                        }
                        write_locked(&uart, &reply);
                        EMITTING.store(false, Ordering::Release);
                    }
                } else {
                    accept_spcall_reply(&frame[..want]);
                }
                filled = 0;
                want = 0;
            }
        }
        // Truth snapshot emission runs here, in clean thread
        // context, rate-limited inside poll_emit.
        crate::snapshot::poll_emit();
        if !progressed {
            crate::kcore::wait::delay(-20_000); // 2 ms
        }
    }
}
