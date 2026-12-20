//! Win32k crossing, slice 1: Wine win32u -> NK-hosted genuine win32k.
//!
//! Shape (Mikal order 2026-12-19, stitch not Wine-WPF patching):
//! RetroBar/WPF unchanged -> user32 -> Wine win32u NtUser/NtGdi
//! dispatch -> per-entry redirect for an allowlist only -> NKVC
//! Graphics channel -> agent inside NK Session 1 -> genuine
//! win32k.sys shadow SSDT (1316 entries, hosted by NK
//! kernel/syscall/shadow.rs) -> answer back. Everything not on the
//! allowlist stays in Wine; wineserver keeps final deny.
//!
//! Service numbers are Windows 10 19045 x86-64, verified against
//! jgarzik/nk kernel/syscall/w32_services.tsv (checked against
//! win32u.dll + win32k.sys W32pArgumentTable by their svctable.py)
//! and against genuine win32u stubs already recorded in
//! src/win32k.rs. They are NOT hardcoded blindly forever: the guest
//! agent must report its live shadow table identity at handshake
//! (see docs/STITCH-WIN32K.md); mismatch fails closed.
//!
//! First crossing subset is deliberately tiny and read-only:
//! NtUserEnumDisplayMonitors. It needs no HWND identity, no message
//! queue, no KeUserModeCallback, no surface pixels, no GDI handles,
//! so it proves transport + genuine-win32k answer before the hard
//! problems (docs/STITCH-WIN32K.md) are taken on.

use std::collections::HashMap;

use crate::nk_adapter::{ChannelFrame, ChannelId};
use crate::pal::{DisplayMonitor, OpRoute, PalError, WeaverTable};

/// Allowlisted win32k services for slice 1. (number, name, stack_args)
pub const CROSSING_ALLOWLIST: &[(u32, &str, u32)] = &[
    (0x104a, "NtUserEnumDisplayMonitors", 0),
    (0x1074, "NtUserCreateWindowEx", 0),
    (0x109a, "NtUserDestroyWindow", 0),
    (0x100f, "NtUserPostMessage", 0),
    (0x1006, "NtUserGetMessage", 0),
    (0x1001, "NtUserPeekMessage", 0),
    (0x1007, "NtUserMessageCall", 3),
];
pub const SVC_ENUM_DISPLAY_MONITORS: u32 = 0x104a;
pub const SVC_CREATE_WINDOW_EX: u32 = 0x1074;
pub const SVC_DESTROY_WINDOW: u32 = 0x109a;
pub const SVC_POST_MESSAGE: u32 = 0x100f;
pub const SVC_GET_MESSAGE: u32 = 0x1006;
pub const SVC_PEEK_MESSAGE: u32 = 0x1001;
/// SendMessage path. Verified 0x1007 in jgarzik/nk
/// w32_services.tsv (NtUserMessageCall, 3 stack args).
pub const SVC_MESSAGE_CALL: u32 = 0x1007;
/// Callback witness message (WM_USER+8) and wndproc return
/// magic ("RTCB"). Guest wndproc sees the message through
/// genuine win32k KeUserModeCallback and returns the magic;
/// anything else fails closed host-side.
pub const CB_MESSAGE: u32 = 0x0408;
pub const CB_CORRELATION: u64 = 8;
pub const CB_RESULT_MAGIC: u64 = 0x5254_4342;

pub fn crossing_allowed(service: u32) -> bool {
    CROSSING_ALLOWLIST.iter().any(|(n, _, _)| *n == service)
}

/// Payload kinds on ChannelId::Graphics.
pub const MSG_WIN32K_REQUEST: u16 = 0x100;
pub const MSG_WIN32K_RESPONSE: u16 = 0x101;

/// Request payload: service u32, session_id u32, arg_count u32,
/// then arg_count * u64 scalar args. Pointer args are never sent
/// raw; each service defines its marshalled form. Slice 1 service
/// takes no pointer args host->guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Win32kRequest {
    pub service: u32,
    pub session_id: u32,
    pub args: Vec<u64>,
}

/// Response payload: service u32, status i32 (NTSTATUS or BOOL/HWND
/// low bits per service contract), value_count u32, values u64[].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Win32kResponse {
    pub service: u32,
    pub status: i32,
    pub values: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossingError {
    /// Service not on allowlist: caller must stay in Wine.
    NotAllowlisted,
    /// Session 0 never crosses; fail closed, no fallback.
    SessionZero,
    Malformed,
    /// Dual-run dirty vs clean divergence: fail closed, no answer.
    Divergence,
    /// Clean route selected but local PAL answer unavailable
    /// (e.g. headless): fail closed, never invent geometry.
    CleanUnavailable,
}

impl Win32kRequest {
    pub fn new(service: u32, session_id: u32, args: Vec<u64>) -> Result<Self, CrossingError> {
        if session_id == 0 {
            return Err(CrossingError::SessionZero);
        }
        if !crossing_allowed(service) {
            return Err(CrossingError::NotAllowlisted);
        }
        Ok(Self { service, session_id, args })
    }

    pub fn encode_frame(&self, sequence: u64) -> ChannelFrame {
        let mut payload = Vec::with_capacity(12 + self.args.len() * 8);
        payload.extend_from_slice(&self.service.to_le_bytes());
        payload.extend_from_slice(&self.session_id.to_le_bytes());
        payload.extend_from_slice(&(self.args.len() as u32).to_le_bytes());
        for a in &self.args {
            payload.extend_from_slice(&a.to_le_bytes());
        }
        ChannelFrame {
            channel: ChannelId::Graphics,
            message_type: MSG_WIN32K_REQUEST,
            sequence,
            payload,
        }
    }

    pub fn decode_frame(frame: &ChannelFrame) -> Result<Self, CrossingError> {
        if frame.channel != ChannelId::Graphics || frame.message_type != MSG_WIN32K_REQUEST {
            return Err(CrossingError::Malformed);
        }
        let p = &frame.payload;
        if p.len() < 12 {
            return Err(CrossingError::Malformed);
        }
        let service = u32::from_le_bytes(p[0..4].try_into().unwrap());
        let session_id = u32::from_le_bytes(p[4..8].try_into().unwrap());
        let count = u32::from_le_bytes(p[8..12].try_into().unwrap()) as usize;
        if p.len() != 12 + count * 8 {
            return Err(CrossingError::Malformed);
        }
        let args = (0..count)
            .map(|i| u64::from_le_bytes(p[12 + i * 8..20 + i * 8].try_into().unwrap()))
            .collect();
        Self::new(service, session_id, args)
    }
}

impl Win32kResponse {
    pub fn encode_frame(&self, sequence: u64) -> ChannelFrame {
        let mut payload = Vec::with_capacity(12 + self.values.len() * 8);
        payload.extend_from_slice(&self.service.to_le_bytes());
        payload.extend_from_slice(&self.status.to_le_bytes());
        payload.extend_from_slice(&(self.values.len() as u32).to_le_bytes());
        for v in &self.values {
            payload.extend_from_slice(&v.to_le_bytes());
        }
        ChannelFrame {
            channel: ChannelId::Graphics,
            message_type: MSG_WIN32K_RESPONSE,
            sequence,
            payload,
        }
    }

    pub fn decode_frame(frame: &ChannelFrame) -> Result<Self, CrossingError> {
        if frame.channel != ChannelId::Graphics || frame.message_type != MSG_WIN32K_RESPONSE {
            return Err(CrossingError::Malformed);
        }
        let p = &frame.payload;
        if p.len() < 12 {
            return Err(CrossingError::Malformed);
        }
        let service = u32::from_le_bytes(p[0..4].try_into().unwrap());
        let status = i32::from_le_bytes(p[4..8].try_into().unwrap());
        let count = u32::from_le_bytes(p[8..12].try_into().unwrap()) as usize;
        if p.len() != 12 + count * 8 {
            return Err(CrossingError::Malformed);
        }
        let values = (0..count)
            .map(|i| u64::from_le_bytes(p[12 + i * 8..20 + i * 8].try_into().unwrap()))
            .collect();
        Ok(Self { service, status, values })
    }
}

/// One monitor as marshalled from NtUserEnumDisplayMonitors:
/// values = [count, left, top, right, bottom, primary] per monitor
/// after the count. Rect is signed; carried as i64 bit pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
    pub primary: bool,
}

pub fn monitors_from_response(resp: &Win32kResponse) -> Result<Vec<MonitorRect>, CrossingError> {
    if resp.service != 0x104a || resp.values.is_empty() {
        return Err(CrossingError::Malformed);
    }
    let count = resp.values[0] as usize;
    if resp.values.len() != 1 + count * 5 {
        return Err(CrossingError::Malformed);
    }
    Ok((0..count)
        .map(|i| {
            let b = 1 + i * 5;
            MonitorRect {
                left: resp.values[b] as i64,
                top: resp.values[b + 1] as i64,
                right: resp.values[b + 2] as i64,
                bottom: resp.values[b + 3] as i64,
                primary: resp.values[b + 4] != 0,
            }
        })
        .collect())
}


/// Which thread answered EnumDisplayMonitors (slice 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorSource {
    /// Dirty: guest crossing answer only.
    Dirty,
    /// Clean: local PAL answer only.
    Clean,
    /// DualRun: both answered, values matched.
    DualRunMatch,
}

impl From<DisplayMonitor> for MonitorRect {
    fn from(m: DisplayMonitor) -> Self {
        Self {
            left: m.left,
            top: m.top,
            right: m.right,
            bottom: m.bottom,
            primary: m.primary,
        }
    }
}

/// EnumDisplayMonitors through the Norns weaver (slice 5, first
/// real dual-run). Route comes from WeaverTable for 0x104a:
/// Dirty serves the guest crossing response and ignores the
/// clean result entirely; Clean serves the local PAL answer;
/// DualRun requires both, compares value equality, and fails
/// closed on divergence or clean unavailability. Kill switch
/// (WeaverTable::kill_switch) routes back to Dirty.
pub fn enum_display_monitors_routed(
    weaver: &mut WeaverTable,
    dirty: &Win32kResponse,
    clean: Result<Vec<DisplayMonitor>, PalError>,
) -> Result<(Vec<MonitorRect>, MonitorSource), CrossingError> {
    match weaver.route_for(0x104a) {
        OpRoute::Dirty => {
            let monitors = monitors_from_response(dirty)?;
            weaver.record_dirty_served();
            Ok((monitors, MonitorSource::Dirty))
        }
        OpRoute::Clean => {
            let monitors: Vec<MonitorRect> = clean
                .map_err(|_| CrossingError::CleanUnavailable)?
                .into_iter()
                .map(MonitorRect::from)
                .collect();
            if monitors.is_empty() {
                return Err(CrossingError::CleanUnavailable);
            }
            weaver.record_clean_served();
            Ok((monitors, MonitorSource::Clean))
        }
        OpRoute::DualRun => {
            let dirty_monitors = monitors_from_response(dirty)?;
            let clean_monitors: Vec<MonitorRect> = clean
                .map_err(|_| CrossingError::CleanUnavailable)?
                .into_iter()
                .map(MonitorRect::from)
                .collect();
            weaver
                .dual_run_check(&dirty_monitors, &clean_monitors)
                .map_err(|_| CrossingError::Divergence)?;
            weaver.record_dual_served();
            Ok((dirty_monitors, MonitorSource::DualRunMatch))
        }
    }
}


/// Marshal monitors into a 0x104a response (inverse of
/// monitors_from_response).
pub fn monitors_to_response(monitors: &[MonitorRect]) -> Win32kResponse {
    let mut values = vec![monitors.len() as u64];
    for m in monitors {
        values.extend_from_slice(&[
            m.left as u64,
            m.top as u64,
            m.right as u64,
            m.bottom as u64,
            m.primary as u64,
        ]);
    }
    Win32kResponse { service: 0x104a, status: 1, values }
}

/// Rust bridge endpoint (slice 6): serve EnumDisplayMonitors
/// on the same NKVC wire the Wine win32u redirect speaks
/// (RUSTYTREE_WIN32K_CROSSING_SOCK), with the answer routed
/// through the WeaverTable. Clean route = local PAL answer,
/// no guest needed. DualRun needs the dirty guest response
/// supplied and fails closed on divergence. Anything invalid
/// (bad frame, session 0, non-allowlisted, clean unavailable,
/// divergence) returns None: no reply, caller fails closed.
pub fn handle_bridge_request(
    bytes: &[u8],
    weaver: &mut WeaverTable,
    dirty: Option<&Win32kResponse>,
    clean: Result<Vec<DisplayMonitor>, PalError>,
) -> Option<Vec<u8>> {
    let frame = ChannelFrame::decode(bytes).ok()?;
    let req = Win32kRequest::decode_frame(&frame).ok()?;
    if req.service != 0x104a {
        return None;
    }
    let (monitors, _source) = match weaver.route_for(0x104a) {
        OpRoute::Dirty => enum_display_monitors_routed(weaver, dirty?, clean).ok()?,
        OpRoute::Clean => {
            // Dirty placeholder is ignored on the clean route.
            let placeholder = Win32kResponse { service: 0x104a, status: 0, values: vec![0] };
            enum_display_monitors_routed(weaver, &placeholder, clean).ok()?
        }
        OpRoute::DualRun => enum_display_monitors_routed(weaver, dirty?, clean).ok()?,
    };
    monitors_to_response(&monitors)
        .encode_frame(frame.sequence)
        .encode()
        .ok()
}

/// Opaque host HWND token: id + generation. Guest HWND raw
/// value never becomes host identity; stale token (after drop,
/// generation bumped) fails closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HwndToken { pub id: u64, pub generation: u64 }

/// HWND identity across the membrane. Wine HWNDs and guest win32k
/// HWNDs are different namespaces; neither side ever sees the
/// other's raw value as its own. Bind on CreateWindowEx answer,
/// drop on DestroyWindow, unknown/stale fails closed.
#[derive(Debug, Default)]
pub struct HwndMap {
    wine_to_guest: HashMap<u64, u64>,
    guest_to_wine: HashMap<u64, u64>,
    tokens: HashMap<u64, (u64, u64)>, // id -> (guest_hwnd, generation)
    next_id: u64,
}

impl HwndMap {
    pub fn bind(&mut self, wine_hwnd: u64, guest_hwnd: u64) {
        self.wine_to_guest.insert(wine_hwnd, guest_hwnd);
        self.guest_to_wine.insert(guest_hwnd, wine_hwnd);
    }
    pub fn guest(&self, wine_hwnd: u64) -> Option<u64> {
        self.wine_to_guest.get(&wine_hwnd).copied()
    }
    pub fn wine(&self, guest_hwnd: u64) -> Option<u64> {
        self.guest_to_wine.get(&guest_hwnd).copied()
    }
    pub fn unbind_wine(&mut self, wine_hwnd: u64) {
        if let Some(g) = self.wine_to_guest.remove(&wine_hwnd) {
            self.guest_to_wine.remove(&g);
        }
    }
    /// Bind a guest HWND from a CreateWindowEx answer, issuing
    /// an opaque token. Zero HWND fails closed.
    pub fn bind_guest(&mut self, guest_hwnd: u64) -> Result<HwndToken, CrossingError> {
        if guest_hwnd == 0 { return Err(CrossingError::Malformed); }
        self.next_id += 1;
        let token = HwndToken { id: self.next_id, generation: 1 };
        self.tokens.insert(token.id, (guest_hwnd, token.generation));
        Ok(token)
    }
    pub fn resolve(&self, token: HwndToken) -> Option<u64> {
        match self.tokens.get(&token.id) {
            Some(&(g, gen)) if gen == token.generation => Some(g),
            _ => None,
        }
    }
    /// Drop on DestroyWindow: generation bump makes the old
    /// token stale even if the id slot is inspected again.
    pub fn drop_token(&mut self, token: HwndToken) -> bool {
        match self.tokens.get_mut(&token.id) {
            Some((g, gen)) if *gen == token.generation => {
                *g = 0; *gen += 1; true
            }
            _ => false,
        }
    }
    pub fn len(&self) -> usize { self.wine_to_guest.len() }
    pub fn live_tokens(&self) -> usize {
        self.tokens.values().filter(|(g, _)| *g != 0).count()
    }
    pub fn is_empty(&self) -> bool {
        self.wine_to_guest.is_empty() && self.live_tokens() == 0
    }
}

/// CreateWindowEx answer contract: values=[guest_hwnd,
/// is_window, x, y, width, height]. Binds token in map.
pub fn create_window_from_response(
    resp: &Win32kResponse, map: &mut HwndMap,
) -> Result<HwndToken, CrossingError> {
    if resp.service != SVC_CREATE_WINDOW_EX || resp.values.len() != 6
        || resp.values[1] == 0 {
        return Err(CrossingError::Malformed);
    }
    map.bind_guest(resp.values[0])
}

/// DestroyWindow answer contract: values=[guest_hwnd,
/// destroyed, is_window_after]. Must match token's guest HWND,
/// destroyed!=0, is_window_after==0; then token dropped.
pub fn destroy_window_from_response(
    resp: &Win32kResponse, token: HwndToken, map: &mut HwndMap,
) -> Result<(), CrossingError> {
    if resp.service != SVC_DESTROY_WINDOW || resp.values.len() != 3
        || resp.values[1] == 0 || resp.values[2] != 0 {
        return Err(CrossingError::Malformed);
    }
    if map.resolve(token) != Some(resp.values[0]) {
        return Err(CrossingError::Malformed);
    }
    if map.drop_token(token) { Ok(()) } else { Err(CrossingError::Malformed) }
}

/// Bridge endpoint for window services: create request binds
/// token (returned to caller via map state + reply values
/// [token_id, generation, guest_hwnd, is_window, x, y, w, h]);
/// destroy request args=[token_id, generation] drops it and
/// replies destroy frame. Invalid/session0/stale: no reply.
pub fn handle_window_bridge_request(
    bytes: &[u8], map: &mut HwndMap,
    create: Option<&Win32kResponse>,
    destroy: Option<&Win32kResponse>,
) -> Option<Vec<u8>> {
    let frame = ChannelFrame::decode(bytes).ok()?;
    let req = Win32kRequest::decode_frame(&frame).ok()?;
    match req.service {
        SVC_CREATE_WINDOW_EX => {
            let resp = create?;
            let token = create_window_from_response(resp, map).ok()?;
            let mut values = vec![token.id, token.generation];
            values.extend_from_slice(&resp.values);
            Win32kResponse { service: SVC_CREATE_WINDOW_EX, status: 1, values }
                .encode_frame(frame.sequence).encode().ok()
        }
        SVC_DESTROY_WINDOW => {
            if req.args.len() != 2 { return None; }
            let token = HwndToken { id: req.args[0], generation: req.args[1] };
            let resp = destroy?;
            destroy_window_from_response(resp, token, map).ok()?;
            resp.encode_frame(frame.sequence).encode().ok()
        }
        _ => None,
    }
}

/// Message queue ownership (stitch next slice): guest thread
/// owns the queue, broker owns synchronization + identity.
/// Host never sees guest queue pointer; QueueToken{id,
/// generation} + owner thread id + correlation id per posted
/// message. Stale generation / wrong owner / reused
/// correlation fails closed. Destroying the window drops the
/// queue and bumps generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueueToken { pub id: u64, pub generation: u64 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedMessage {
    pub hwnd_token: HwndToken,
    pub message: u32,
    pub wparam: u64,
    pub lparam: u64,
    pub correlation: u64,
}

#[derive(Debug, Default)]
pub struct MessageQueueTable {
    queues: HashMap<u64, (u64, u64, Vec<QueuedMessage>, u64)>,
    // id -> (owner_thread, generation, fifo, next_correlation)
    next_id: u64,
    pub posted: u64,
    pub delivered: u64,
    pub rejected: u64,
}

impl MessageQueueTable {
    pub fn bind_queue(&mut self, owner_thread: u64) -> Result<QueueToken, CrossingError> {
        if owner_thread == 0 { self.rejected += 1; return Err(CrossingError::Malformed); }
        self.next_id += 1;
        let token = QueueToken { id: self.next_id, generation: 1 };
        self.queues.insert(token.id, (owner_thread, 1, Vec::new(), 1));
        Ok(token)
    }
    fn live(&mut self, token: QueueToken, owner_thread: u64)
        -> Option<&mut (u64, u64, Vec<QueuedMessage>, u64)> {
        match self.queues.get_mut(&token.id) {
            Some(q) if q.1 == token.generation && q.0 == owner_thread => Some(q),
            _ => None,
        }
    }
    /// Post: correlation is broker-issued monotonic per queue,
    /// never caller-chosen, so a replayed correlation cannot
    /// alias a live message.
    pub fn post(&mut self, token: QueueToken, owner_thread: u64,
                hwnd_token: HwndToken, message: u32,
                wparam: u64, lparam: u64) -> Result<u64, CrossingError> {
        let q = match self.live(token, owner_thread) {
            Some(q) => q,
            None => { self.rejected += 1; return Err(CrossingError::Malformed); }
        };
        let correlation = q.3; q.3 += 1;
        q.2.push(QueuedMessage { hwnd_token, message, wparam, lparam, correlation });
        self.posted += 1;
        Ok(correlation)
    }
    /// Get: FIFO pop, only by owning thread with live token.
    pub fn get(&mut self, token: QueueToken, owner_thread: u64)
        -> Result<Option<QueuedMessage>, CrossingError> {
        let q = match self.live(token, owner_thread) {
            Some(q) => q,
            None => { self.rejected += 1; return Err(CrossingError::Malformed); }
        };
        if q.2.is_empty() { return Ok(None); }
        let m = q.2.remove(0);
        self.delivered += 1;
        Ok(Some(m))
    }
    pub fn peek(&mut self, token: QueueToken, owner_thread: u64)
        -> Result<Option<QueuedMessage>, CrossingError> {
        let q = match self.live(token, owner_thread) {
            Some(q) => q,
            None => { self.rejected += 1; return Err(CrossingError::Malformed); }
        };
        Ok(q.2.first().copied())
    }
    pub fn drop_queue(&mut self, token: QueueToken, owner_thread: u64) -> bool {
        match self.live(token, owner_thread) {
            Some(q) => { q.1 += 1; q.2.clear(); true }
            None => { self.rejected += 1; false }
        }
    }
    pub fn depth(&self, token: QueueToken) -> Option<usize> {
        self.queues.get(&token.id)
            .filter(|q| q.1 == token.generation).map(|q| q.2.len())
    }
}

/// Guest queue answer contract: values=[guest_hwnd, posted,
/// got, message, wparam, lparam, correlation]. Posted and got
/// must be nonzero and message/correlation must match what
/// the host asked the guest to post (WM_USER+7, correlation
/// carried in wparam by nkagent).
pub fn queue_from_response(resp: &Win32kResponse, expect_hwnd: u64,
                           expect_message: u64, expect_correlation: u64)
    -> Result<QueuedMessage, CrossingError> {
    if resp.service != SVC_GET_MESSAGE || resp.values.len() != 7
        || resp.values[0] != expect_hwnd || resp.values[1] == 0
        || resp.values[2] == 0 || resp.values[3] != expect_message
        || resp.values[6] != expect_correlation {
        return Err(CrossingError::Malformed);
    }
    Ok(QueuedMessage {
        hwnd_token: HwndToken { id: 0, generation: 0 },
        message: resp.values[3] as u32,
        wparam: resp.values[4],
        lparam: resp.values[5],
        correlation: resp.values[6],
    })
}

/// Persistent HWND identity host<->guest: a guest window that
/// stays alive across crossing operations (create -> queue ->
/// callback -> destroy), bound to a host (Wine) HWND under an
/// opaque token. Neither raw HWND is identity on the other
/// side. Drop bumps generation; stale token, duplicate live
/// guest HWND, and zero HWNDs fail closed.
#[derive(Debug, Default)]
pub struct PersistentHwndMap {
    entries: HashMap<u64, (u64, u64, u64, bool)>,
    // token id -> (wine_hwnd, guest_hwnd, generation, alive)
    next_id: u64,
    pub bound: u64,
    pub dropped: u64,
    pub rejected: u64,
}

impl PersistentHwndMap {
    pub fn bind_persistent(&mut self, wine_hwnd: u64, guest_hwnd: u64)
        -> Result<HwndToken, CrossingError> {
        if wine_hwnd == 0 || guest_hwnd == 0
            || self.entries.values().any(|e| e.3 && (e.0 == wine_hwnd || e.1 == guest_hwnd)) {
            self.rejected += 1;
            return Err(CrossingError::Malformed);
        }
        self.next_id += 1;
        let token = HwndToken { id: self.next_id, generation: 1 };
        self.entries.insert(token.id, (wine_hwnd, guest_hwnd, 1, true));
        self.bound += 1;
        Ok(token)
    }
    fn live(&self, token: HwndToken) -> Option<&(u64, u64, u64, bool)> {
        self.entries.get(&token.id)
            .filter(|e| e.3 && e.2 == token.generation)
    }
    pub fn guest_of(&self, token: HwndToken) -> Option<u64> {
        self.live(token).map(|e| e.1)
    }
    pub fn wine_of(&self, token: HwndToken) -> Option<u64> {
        self.live(token).map(|e| e.0)
    }
    pub fn token_for_guest(&self, guest_hwnd: u64) -> Option<HwndToken> {
        self.entries.iter()
            .find(|(_, e)| e.3 && e.1 == guest_hwnd)
            .map(|(id, e)| HwndToken { id: *id, generation: e.2 })
    }
    pub fn drop_persistent(&mut self, token: HwndToken) -> bool {
        match self.entries.get_mut(&token.id) {
            Some(e) if e.3 && e.2 == token.generation => {
                e.3 = false; e.2 += 1; self.dropped += 1; true
            }
            _ => { self.rejected += 1; false }
        }
    }
    pub fn live_count(&self) -> usize {
        self.entries.values().filter(|e| e.3).count()
    }
}

/// KeUserModeCallback reverse channel start: host issues a
/// callback expectation for a persistent window token (guest
/// win32k will call back into the guest wndproc; later slice
/// forwards to host WndProc). Correlation is broker-issued
/// monotonic, never caller-chosen. Completion must present
/// the live token+generation, the issued correlation, and
/// the wndproc result magic. Replay, wrong token, stale
/// generation, wrong magic: rejected, counted, fail closed.
#[derive(Debug, Default)]
pub struct CallbackChannel {
    pending: HashMap<u64, (HwndToken, u32)>, // correlation -> (token, message)
    next_correlation: u64,
    pub issued: u64,
    pub completed: u64,
    pub rejected: u64,
}

impl CallbackChannel {
    pub fn issue(&mut self, map: &PersistentHwndMap, token: HwndToken,
                 message: u32) -> Result<u64, CrossingError> {
        if map.guest_of(token).is_none() || message == 0 {
            self.rejected += 1;
            return Err(CrossingError::Malformed);
        }
        self.next_correlation += 1;
        let correlation = self.next_correlation;
        self.pending.insert(correlation, (token, message));
        self.issued += 1;
        Ok(correlation)
    }
    pub fn complete(&mut self, map: &PersistentHwndMap, correlation: u64,
                    token: HwndToken, message: u32, result: u64)
        -> Result<(), CrossingError> {
        let ok = map.guest_of(token).is_some()
            && result == CB_RESULT_MAGIC
            && matches!(self.pending.get(&correlation),
                        Some(&(t, m)) if t == token && m == message);
        if !ok {
            self.rejected += 1;
            return Err(CrossingError::Malformed);
        }
        self.pending.remove(&correlation);
        self.completed += 1;
        Ok(())
    }
    pub fn pending_count(&self) -> usize { self.pending.len() }
}

/// Guest callback answer contract (NtUserMessageCall 0x1007):
/// values=[guest_hwnd, wndproc_seen, message, correlation,
/// result, is_window_after]. Window must still be alive after
/// the callback (persistent), wndproc must have seen exactly
/// the issued message/correlation and returned the magic.
pub fn callback_from_response(resp: &Win32kResponse, expect_hwnd: u64,
                              expect_message: u64, expect_correlation: u64)
    -> Result<u64, CrossingError> {
    if resp.service != SVC_MESSAGE_CALL || resp.values.len() != 6
        || resp.values[0] != expect_hwnd || resp.values[1] == 0
        || resp.values[2] != expect_message
        || resp.values[3] != expect_correlation
        || resp.values[4] != CB_RESULT_MAGIC
        || resp.values[5] == 0 {
        return Err(CrossingError::Malformed);
    }
    Ok(resp.values[4])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nk_adapter::{ChannelTransport, UnixDatagramTransport};

    #[test]
    fn allowlist_is_tiny_and_session_zero_fails_closed() {
        assert!(crossing_allowed(0x104a)); // NtUserEnumDisplayMonitors
        assert!(crossing_allowed(0x1074)); // NtUserCreateWindowEx
        assert!(crossing_allowed(0x109a)); // NtUserDestroyWindow
        assert!(crossing_allowed(0x100f)); // NtUserPostMessage
        assert!(crossing_allowed(0x1006)); // NtUserGetMessage
        assert!(crossing_allowed(0x1001)); // NtUserPeekMessage
        assert!(!crossing_allowed(0x1015)); // NtUserCallMsgFilter, not Create
        assert_eq!(
            Win32kRequest::new(0x104a, 0, vec![]),
            Err(CrossingError::SessionZero)
        );
        assert_eq!(
            Win32kRequest::new(0x1015, 1, vec![]),
            Err(CrossingError::NotAllowlisted)
        );
        assert_eq!(
            Win32kRequest::new(0x1074, 0, vec![]),
            Err(CrossingError::SessionZero)
        );
    }

    #[test]
    fn enum_monitors_roundtrip_over_unix_datagram() {
        // Host side = Wine win32u redirect. Guest side here is a
        // test responder standing in for the NK Session 1 agent;
        // the real agent answers from genuine win32k (next slice).
        let (host, guest) = UnixDatagramTransport::pair().unwrap();
        let req = Win32kRequest::new(0x104a, 1, vec![]).unwrap();
        host.send_frame(&req.encode_frame(7).encode().unwrap()).unwrap();

        let bytes = guest.try_receive_frame().unwrap().expect("request frame");
        let frame = ChannelFrame::decode(&bytes).unwrap();
        let got = Win32kRequest::decode_frame(&frame).unwrap();
        assert_eq!(got, req);

        let resp = Win32kResponse {
            service: 0x104a,
            status: 1,
            values: vec![1, 0, 0, 1920, 1080, 1],
        };
        guest
            .send_frame(&resp.encode_frame(frame.sequence).encode().unwrap())
            .unwrap();

        let bytes = host.try_receive_frame().unwrap().expect("response frame");
        let frame = ChannelFrame::decode(&bytes).unwrap();
        assert_eq!(frame.sequence, 7);
        let resp = Win32kResponse::decode_frame(&frame).unwrap();
        let monitors = monitors_from_response(&resp).unwrap();
        assert_eq!(monitors.len(), 1);
        assert_eq!(monitors[0].right, 1920);
        assert_eq!(monitors[0].bottom, 1080);
        assert!(monitors[0].primary);
    }

    fn dirty_resp(right: u64, bottom: u64) -> Win32kResponse {
        Win32kResponse {
            service: 0x104a,
            status: 1,
            values: vec![1, 0, 0, right, bottom, 1],
        }
    }

    fn clean_monitor(right: i64, bottom: i64) -> Vec<DisplayMonitor> {
        vec![DisplayMonitor { left: 0, top: 0, right, bottom, primary: true }]
    }

    #[test]
    fn dual_run_match_serves_and_counts() {
        let mut weaver = WeaverTable::default();
        weaver.set_route(0x104a, OpRoute::DualRun);
        let (monitors, source) = enum_display_monitors_routed(
            &mut weaver,
            &dirty_resp(1920, 1080),
            Ok(clean_monitor(1920, 1080)),
        )
        .unwrap();
        assert_eq!(source, MonitorSource::DualRunMatch);
        assert_eq!(monitors.len(), 1);
        assert_eq!(weaver.dual_run_matches(), 1);
        assert_eq!(weaver.dual_served(), 1);
        assert_eq!(weaver.divergences(), 0);
    }

    #[test]
    fn dual_run_divergence_fails_closed() {
        let mut weaver = WeaverTable::default();
        weaver.set_route(0x104a, OpRoute::DualRun);
        // Guest says 1920x1080, clean PAL says 1280x720: no answer.
        assert_eq!(
            enum_display_monitors_routed(
                &mut weaver,
                &dirty_resp(1920, 1080),
                Ok(clean_monitor(1280, 720)),
            ),
            Err(CrossingError::Divergence)
        );
        assert_eq!(weaver.divergences(), 1);
        assert_eq!(weaver.dual_served(), 0);
        // Clean unavailable in dual-run also fails closed.
        assert_eq!(
            enum_display_monitors_routed(
                &mut weaver,
                &dirty_resp(1920, 1080),
                Err(PalError::NotImplemented("headless")),
            ),
            Err(CrossingError::CleanUnavailable)
        );
    }

    #[test]
    fn kill_switch_back_to_dirty_and_clean_route() {
        let mut weaver = WeaverTable::default();
        weaver.set_route(0x104a, OpRoute::DualRun);
        assert!(enum_display_monitors_routed(
            &mut weaver,
            &dirty_resp(1920, 1080),
            Ok(clean_monitor(1280, 720)),
        )
        .is_err());
        // Kill switch: dirty answer serves even though clean
        // disagrees / is unavailable.
        weaver.kill_switch(0x104a);
        let (monitors, source) = enum_display_monitors_routed(
            &mut weaver,
            &dirty_resp(1920, 1080),
            Err(PalError::NotImplemented("headless")),
        )
        .unwrap();
        assert_eq!(source, MonitorSource::Dirty);
        assert_eq!(monitors[0].right, 1920);
        assert_eq!(weaver.dirty_served(), 1);

        // Clean route serves local answer only.
        weaver.set_route(0x104a, OpRoute::Clean);
        let (monitors, source) = enum_display_monitors_routed(
            &mut weaver,
            &dirty_resp(800, 600),
            Ok(clean_monitor(1920, 1080)),
        )
        .unwrap();
        assert_eq!(source, MonitorSource::Clean);
        assert_eq!(monitors[0].right, 1920);
        assert_eq!(weaver.clean_served(), 1);
        // Clean route with no local answer fails closed.
        assert_eq!(
            enum_display_monitors_routed(
                &mut weaver,
                &dirty_resp(1920, 1080),
                Err(PalError::NotImplemented("headless")),
            ),
            Err(CrossingError::CleanUnavailable)
        );
    }


    #[test]
    fn clean_bridge_endpoint_serves_pal_answer() {
        // Wine win32u redirect wire shape: NKVC request frame.
        let req = Win32kRequest::new(0x104a, 1, vec![]).unwrap();
        let bytes = req.encode_frame(42).encode().unwrap();
        let mut weaver = WeaverTable::default();
        weaver.set_route(0x104a, OpRoute::Clean);
        let reply = handle_bridge_request(&bytes, &mut weaver, None, Ok(clean_monitor(1920, 1080)))
            .expect("clean reply");
        let frame = ChannelFrame::decode(&reply).unwrap();
        assert_eq!(frame.sequence, 42);
        let resp = Win32kResponse::decode_frame(&frame).unwrap();
        let monitors = monitors_from_response(&resp).unwrap();
        assert_eq!((monitors[0].right, monitors[0].bottom), (1920, 1080));
        assert_eq!(weaver.clean_served(), 1);
        // Clean unavailable: no reply, caller fails closed.
        assert!(handle_bridge_request(
            &bytes,
            &mut weaver,
            None,
            Err(PalError::NotImplemented("headless")),
        )
        .is_none());
        // Session 0 request: no reply.
        let mut bad = req.encode_frame(1).encode().unwrap();
        bad[28] = 0; // session_id low byte in payload
        assert!(handle_bridge_request(&bad, &mut weaver, None, Ok(clean_monitor(1920, 1080))).is_none());
        // DualRun through bridge: divergence no reply, match replies.
        weaver.set_route(0x104a, OpRoute::DualRun);
        assert!(handle_bridge_request(
            &bytes,
            &mut weaver,
            Some(&dirty_resp(800, 600)),
            Ok(clean_monitor(1920, 1080)),
        )
        .is_none());
        assert!(handle_bridge_request(
            &bytes,
            &mut weaver,
            Some(&dirty_resp(1920, 1080)),
            Ok(clean_monitor(1920, 1080)),
        )
        .is_some());
    }

    #[test]
    fn create_destroy_window_token_lifecycle() {
        let create = Win32kResponse { service: 0x1074, status: 1,
            values: vec![0x5041a, 1, 10, 10, 320, 200] };
        let destroy = Win32kResponse { service: 0x109a, status: 1,
            values: vec![0x5041a, 1, 0] };
        let mut map = HwndMap::default();
        // Bridge create: token issued, guest hwnd bound.
        let req = Win32kRequest::new(0x1074, 1, vec![]).unwrap();
        let reply = handle_window_bridge_request(
            &req.encode_frame(3).encode().unwrap(), &mut map,
            Some(&create), Some(&destroy)).expect("create reply");
        let frame = ChannelFrame::decode(&reply).unwrap();
        let resp = Win32kResponse::decode_frame(&frame).unwrap();
        let token = HwndToken { id: resp.values[0], generation: resp.values[1] };
        assert_eq!(resp.values[2], 0x5041a);
        assert_eq!(map.resolve(token), Some(0x5041a));
        assert_eq!(map.live_tokens(), 1);
        // Wrong generation destroy: no reply, token still live.
        let bad = Win32kRequest::new(0x109a, 1, vec![token.id, token.generation + 9]).unwrap();
        assert!(handle_window_bridge_request(
            &bad.encode_frame(4).encode().unwrap(), &mut map,
            Some(&create), Some(&destroy)).is_none());
        assert_eq!(map.resolve(token), Some(0x5041a));
        // Real destroy: dropped, stale token fails closed.
        let req = Win32kRequest::new(0x109a, 1, vec![token.id, token.generation]).unwrap();
        let reply = handle_window_bridge_request(
            &req.encode_frame(5).encode().unwrap(), &mut map,
            Some(&create), Some(&destroy)).expect("destroy reply");
        let resp = Win32kResponse::decode_frame(
            &ChannelFrame::decode(&reply).unwrap()).unwrap();
        assert_eq!(resp.values, vec![0x5041a, 1, 0]);
        assert_eq!(map.resolve(token), None);
        assert_eq!(map.live_tokens(), 0);
        // Double destroy / zero hwnd fail closed.
        assert!(handle_window_bridge_request(
            &req.encode_frame(6).encode().unwrap(), &mut map,
            Some(&create), Some(&destroy)).is_none());
        let zero = Win32kResponse { service: 0x1074, status: 0,
            values: vec![0, 0, 0, 0, 0, 0] };
        assert!(create_window_from_response(&zero, &mut map).is_err());
    }

    #[test]
    fn hwnd_map_binds_and_drops() {
        let mut m = HwndMap::default();
        m.bind(0x10062, 0x5041a);
        assert_eq!(m.guest(0x10062), Some(0x5041a));
        assert_eq!(m.wine(0x5041a), Some(0x10062));
        m.unbind_wine(0x10062);
        assert_eq!(m.guest(0x10062), None);
        assert!(m.is_empty());
    }

    #[test]
    fn queue_ownership_token_correlation_lifecycle() {
        let mut qt = MessageQueueTable::default();
        let hw = HwndToken { id: 1, generation: 1 };
        assert!(qt.bind_queue(0).is_err());
        let tok = qt.bind_queue(4242).unwrap();
        let c1 = qt.post(tok, 4242, hw, 0x407, 11, 22).unwrap();
        let c2 = qt.post(tok, 4242, hw, 0x408, 33, 44).unwrap();
        assert!(c2 > c1);
        assert_eq!(qt.depth(tok), Some(2));
        // Wrong owner cannot post or get.
        assert!(qt.post(tok, 9999, hw, 0x407, 0, 0).is_err());
        assert!(qt.get(tok, 9999).is_err());
        // Peek does not consume; get is FIFO with correlation.
        assert_eq!(qt.peek(tok, 4242).unwrap().unwrap().correlation, c1);
        let m = qt.get(tok, 4242).unwrap().unwrap();
        assert_eq!((m.message, m.wparam, m.lparam, m.correlation), (0x407, 11, 22, c1));
        assert_eq!(qt.get(tok, 4242).unwrap().unwrap().correlation, c2);
        assert_eq!(qt.get(tok, 4242).unwrap(), None);
        assert_eq!((qt.posted, qt.delivered), (2, 2));
        // Drop bumps generation: stale token fails closed.
        assert!(qt.drop_queue(tok, 4242));
        assert!(qt.post(tok, 4242, hw, 0x407, 0, 0).is_err());
        assert!(qt.get(tok, 4242).is_err());
        assert_eq!(qt.depth(tok), None);
        assert!(qt.rejected >= 4);
    }

    #[test]
    fn queue_guest_response_contract() {
        let resp = Win32kResponse { service: 0x1006, status: 1,
            values: vec![0x10016, 1, 1, 0x407, 7, 0, 7] };
        let m = queue_from_response(&resp, 0x10016, 0x407, 7).unwrap();
        assert_eq!((m.message, m.correlation), (0x407, 7));
        // Wrong hwnd / correlation / not-got fail closed.
        assert!(queue_from_response(&resp, 0x999, 0x407, 7).is_err());
        assert!(queue_from_response(&resp, 0x10016, 0x407, 8).is_err());
        let bad = Win32kResponse { service: 0x1006, status: 0,
            values: vec![0x10016, 1, 0, 0x407, 7, 0, 7] };
        assert!(queue_from_response(&bad, 0x10016, 0x407, 7).is_err());
    }

    #[test]
    fn persistent_hwnd_and_callback_channel_lifecycle() {
        assert!(crossing_allowed(0x1007)); // NtUserMessageCall
        let mut map = PersistentHwndMap::default();
        assert!(map.bind_persistent(0, 0x10016).is_err());
        let tok = map.bind_persistent(0x20062, 0x10016).unwrap();
        // Duplicate live guest/wine HWND fails closed.
        assert!(map.bind_persistent(0x20063, 0x10016).is_err());
        assert!(map.bind_persistent(0x20062, 0x10017).is_err());
        assert_eq!(map.guest_of(tok), Some(0x10016));
        assert_eq!(map.wine_of(tok), Some(0x20062));
        assert_eq!(map.token_for_guest(0x10016), Some(tok));
        assert_eq!(map.live_count(), 1);

        let mut cb = CallbackChannel::default();
        let corr = cb.issue(&map, tok, CB_MESSAGE).unwrap();
        assert_eq!(cb.pending_count(), 1);
        // Wrong magic / wrong message / replay all fail closed.
        assert!(cb.complete(&map, corr, tok, CB_MESSAGE, 0).is_err());
        assert!(cb.complete(&map, corr, tok, 0x407, CB_RESULT_MAGIC).is_err());
        assert_eq!(cb.pending_count(), 1);
        cb.complete(&map, corr, tok, CB_MESSAGE, CB_RESULT_MAGIC).unwrap();
        assert!(cb.complete(&map, corr, tok, CB_MESSAGE, CB_RESULT_MAGIC).is_err());
        assert_eq!((cb.issued, cb.completed), (1, 1));
        assert!(cb.rejected >= 3);

        // Drop: stale token cannot resolve, issue, or complete.
        let corr2 = cb.issue(&map, tok, CB_MESSAGE).unwrap();
        assert!(map.drop_persistent(tok));
        assert_eq!(map.guest_of(tok), None);
        assert_eq!(map.live_count(), 0);
        assert!(cb.issue(&map, tok, CB_MESSAGE).is_err());
        assert!(cb.complete(&map, corr2, tok, CB_MESSAGE, CB_RESULT_MAGIC).is_err());
        assert!(!map.drop_persistent(tok));
        assert_eq!((map.bound, map.dropped), (1, 1));
    }

    #[test]
    fn callback_guest_response_contract() {
        let resp = Win32kResponse { service: 0x1007, status: 1,
            values: vec![0x10016, 1, 0x408, 8, CB_RESULT_MAGIC, 1] };
        assert_eq!(callback_from_response(&resp, 0x10016, 0x408, 8).unwrap(),
                   CB_RESULT_MAGIC);
        // Dead window after callback / unseen wndproc / wrong
        // correlation fail closed: persistent means still alive.
        for bad_vals in [
            vec![0x10016, 1, 0x408, 8, CB_RESULT_MAGIC, 0],
            vec![0x10016, 0, 0x408, 8, CB_RESULT_MAGIC, 1],
            vec![0x10016, 1, 0x408, 9, CB_RESULT_MAGIC, 1],
            vec![0x10016, 1, 0x408, 8, 0, 1],
        ] {
            let bad = Win32kResponse { service: 0x1007, status: 1, values: bad_vals };
            assert!(callback_from_response(&bad, 0x10016, 0x408, 8).is_err());
        }
    }
}
