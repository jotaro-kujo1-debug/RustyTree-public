//! Input/window policy model for the RustyTree authority translator.
//! Original, std-only, no compositor contact. Answers three questions:
//! which Wayland surface maps to an HWND ([`WindowRegistry`]), how logical
//! Windows coordinates scale to physical ones ([`DpiScale`],
//! [`dpi_decision`]), and what may cross the clipboard boundary
//! ([`ClipboardState`], [`ClipboardPolicy`]). Deterministic, testable
//! without a display server.
#![allow(dead_code)]
use std::collections::BTreeMap;
use std::fmt;
/// Errors returned by the input/window policy model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    NullHwnd, DuplicateHwnd(u64), UnknownHwnd(u64), UnknownParent(u64), InvalidParentage, InvalidGeometry,
    NotFocusable(u64), ClipboardTooLarge { bytes: usize, max: usize }, FormatNotAllowed(ClipboardFormat),
    DuplicateFormat(ClipboardFormat), EmptyClipboardSet, CrossSessionClipboard,
    DelayedRenderRequired(ClipboardFormat), InvalidTextEncoding, }
impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InputError::NullHwnd => write!(f, "null HWND"),
            InputError::DuplicateHwnd(h) => write!(f, "HWND {h:#x} already registered"),
            InputError::UnknownHwnd(h) => write!(f, "HWND {h:#x} not registered"),
            InputError::UnknownParent(h) => write!(f, "parent HWND {h:#x} not registered"),
            InputError::InvalidParentage => write!(f, "window kind/parent mismatch"),
            InputError::InvalidGeometry => write!(f, "invalid window geometry"),
            InputError::NotFocusable(h) => write!(f, "HWND {h:#x} cannot take focus"),
            InputError::ClipboardTooLarge { bytes, max } => {
                write!(f, "clipboard payload {bytes} bytes exceeds cap {max}") }
            InputError::FormatNotAllowed(x) => write!(f, "clipboard format {x:?} denied"),
            InputError::DuplicateFormat(x) => write!(f, "clipboard format {x:?} offered twice"),
            InputError::EmptyClipboardSet => write!(f, "clipboard set had no entries"),
            InputError::CrossSessionClipboard => write!(f, "clipboard owned by another session"),
            InputError::DelayedRenderRequired(x) => {
                write!(f, "clipboard format {x:?} needs delayed rendering") }
            InputError::InvalidTextEncoding => write!(f, "invalid text encoding"), } } }
impl std::error::Error for InputError {}
/// A Windows window handle. Zero is null and never registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hwnd(pub u64);
impl Hwnd {
    pub const NULL: Hwnd = Hwnd(0);
    pub fn new(raw: u64) -> Option<Hwnd> {
        if raw == 0 {
            None
        } else {
            Some(Hwnd(raw)) } }
    pub fn is_null(self) -> bool {
        self.0 == 0 } }
/// Wayland surface id allocated by the registry; never reused, so a stale
/// id can never accidentally name a newer window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point {
    pub x: i32, pub y: i32, }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    pub width: i32, pub height: i32, }
impl Size {
    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0 } }
/// Axis-aligned rectangle: origin plus size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32, pub y: i32, pub width: i32, pub height: i32, }
impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect { x, y, width, height } }
    pub fn size(self) -> Size {
        Size { width: self.width, height: self.height } }
    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0 }
    /// Half-open containment (right/bottom edges excluded), matching both
    /// Win32 hit-testing and Wayland surface-local coordinates.
    pub fn contains(self, p: Point) -> bool {
        let (x, y) = (p.x as i64, p.y as i64);
        x >= self.x as i64
            && x < self.x as i64 + self.width as i64
            && y >= self.y as i64
            && y < self.y as i64 + self.height as i64 }
    pub fn area(self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.width as i64 * self.height as i64 } }
    pub fn intersect(self, other: Rect) -> Option<Rect> {
        let x0 = self.x.max(other.x) as i64;
        let y0 = self.y.max(other.y) as i64;
        let x1 = (self.x as i64 + self.width as i64).min(other.x as i64 + other.width as i64);
        let y1 = (self.y as i64 + self.height as i64).min(other.y as i64 + other.height as i64);
        if x1 <= x0 || y1 <= y0 {
            None
        } else {
            Some(Rect::new(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)) } } }

// --- DPI scaling ----------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    Nearest, Floor, Ceil, Trunc, }
fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t; }
    a.max(1) }
/// Rational DPI scale vs the 96-DPI Windows baseline, stored reduced
/// (150% is 3/2) so equality is meaningful. Range 50%..=400%, clamped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DpiScale {
    num: u32, den: u32, }
impl DpiScale {
    pub const BASE_DPI: u32 = 96;
    pub const MIN_PERCENT: u32 = 50;
    pub const MAX_PERCENT: u32 = 400;
    pub fn identity() -> DpiScale {
        DpiScale { num: 1, den: 1 } }
    fn reduced(num: u32, den: u32) -> DpiScale {
        let g = gcd(num, den);
        DpiScale { num: num / g, den: den / g } }
    pub fn from_percent(percent: u32) -> DpiScale {
        Self::reduced(percent.clamp(Self::MIN_PERCENT, Self::MAX_PERCENT), 100) }
    pub fn from_dpi(dpi: u32) -> DpiScale {
        let lo = Self::BASE_DPI * Self::MIN_PERCENT / 100;
        let hi = Self::BASE_DPI * Self::MAX_PERCENT / 100;
        Self::reduced(dpi.clamp(lo, hi), Self::BASE_DPI) }
    pub fn numerator(self) -> u32 {
        self.num }
    pub fn denominator(self) -> u32 {
        self.den }
    pub fn is_identity(self) -> bool {
        self.num == self.den }
    pub fn percent(self) -> u32 {
        (self.num * 100 + self.den / 2) / self.den }
    pub fn dpi(self) -> u32 {
        (self.num * Self::BASE_DPI + self.den / 2) / self.den }
    fn apply(self, value: i32, num: u32, den: u32, rounding: Rounding) -> i32 {
        let (n, d) = (value as i64 * num as i64, den as i64);
        let out = match rounding {
            Rounding::Trunc => n / d, Rounding::Floor => n.div_euclid(d), Rounding::Ceil => -(-n).div_euclid(d),
            Rounding::Nearest => {
                if n >= 0 {
                    (n + d / 2) / d
                } else {
                    -((-n + d / 2) / d) } } };
        out.clamp(i32::MIN as i64, i32::MAX as i64) as i32 }
    /// Logical -> physical.
    pub fn scale(self, v: i32, r: Rounding) -> i32 {
        self.apply(v, self.num, self.den, r) }
    /// Physical -> logical.
    pub fn unscale(self, v: i32, r: Rounding) -> i32 {
        self.apply(v, self.den, self.num, r) }
    pub fn scale_point(self, p: Point, r: Rounding) -> Point {
        Point { x: self.scale(p.x, r), y: self.scale(p.y, r) } }
    /// A non-empty logical size never scales to empty (min 1px/dimension).
    pub fn scale_size(self, s: Size, r: Rounding) -> Size {
        let (w, h) = (self.scale(s.width, r), self.scale(s.height, r));
        Size { width: if s.width > 0 { w.max(1) } else { w }, height: if s.height > 0 { h.max(1) } else { h } } }
    pub fn scale_rect(self, rect: Rect, r: Rounding) -> Rect {
        let o = self.scale_point(Point { x: rect.x, y: rect.y }, r);
        let s = self.scale_size(rect.size(), r);
        Rect::new(o.x, o.y, s.width, s.height) } }
impl Default for DpiScale {
    fn default() -> Self {
        DpiScale::identity() } }
impl PartialOrd for DpiScale {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other)) } }
impl Ord for DpiScale {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.num as u64 * other.den as u64).cmp(&(other.num as u64 * self.den as u64)) } }
/// Windows DPI awareness modes, oldest to newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiAwareness {
    Unaware, System, PerMonitorV1, PerMonitorV2, }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DpiDecision {
    /// Scale the app should render at.
    pub effective: DpiScale,
    /// Compositor must stretch the surface instead of native rendering.
    pub virtualized: bool,
    /// App should be notified (WM_DPICHANGED equivalent).
    pub notify: bool, }
/// Decide rendering scale. `system_dpi` is the sign-in primary-monitor
/// DPI; `monitor_dpi` is the DPI of the monitor the window sits on.
pub fn dpi_decision(awareness: DpiAwareness, system_dpi: u32, monitor_dpi: u32) -> DpiDecision {
    match awareness {
        DpiAwareness::Unaware => DpiDecision {
            effective: DpiScale::identity(), virtualized: monitor_dpi != DpiScale::BASE_DPI, notify: false, },
        DpiAwareness::System => DpiDecision {
            effective: DpiScale::from_dpi(system_dpi), virtualized: monitor_dpi != system_dpi, notify: false, },
        DpiAwareness::PerMonitorV1 | DpiAwareness::PerMonitorV2 => {
            DpiDecision { effective: DpiScale::from_dpi(monitor_dpi), virtualized: false, notify: true } } } }

// --- HWND <-> Wayland surface mapping -------------------------------------
/// Window role: determines surface type and focus/hit eligibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    /// xdg_toplevel surface.
    TopLevel,
    /// Menu/tooltip/dropdown: xdg_popup anchored to its owner.
    Popup,
    /// Child control; shares the parent's surface, own routing entry.
    Child,
    /// Message-only: no content, never focusable, never hit.
    MessageOnly, }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowState {
    pub visible: bool, pub minimized: bool, pub maximized: bool, pub fullscreen: bool, }
impl WindowState {
    pub fn shown() -> WindowState {
        WindowState { visible: true, ..Default::default() } }
    pub fn accepts_input(self) -> bool {
        self.visible && !self.minimized } }
/// One HWND -> surface association.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceMapping {
    pub hwnd: Hwnd, pub surface: SurfaceId, pub kind: WindowKind, pub parent: Option<Hwnd>,
    /// Bumped per registration; `(hwnd, generation)` detects a destroyed
    /// window whose HWND value was recycled for a different window.
    pub generation: u64, pub state: WindowState,
    /// Geometry in logical (Windows) coordinates.
    pub rect: Rect, pub dpi: DpiScale, }
impl SurfaceMapping {
    pub fn physical_rect(&self) -> Rect {
        self.dpi.scale_rect(self.rect, Rounding::Nearest) } }
/// Live HWND <-> surface mappings plus focus/capture/z-order policy.
/// Single-threaded model; the runtime serializes access.
#[derive(Debug, Default)]
pub struct WindowRegistry {
    map: BTreeMap<u64, SurfaceMapping>, z_order: Vec<u64>, // bottom-to-top
    next_surface: u64, next_generation: u64, focus: Option<Hwnd>, capture: Option<Hwnd>, }
impl WindowRegistry {
    pub fn new() -> WindowRegistry {
        WindowRegistry { next_surface: 1, next_generation: 1, ..Default::default() } }
    pub fn len(&self) -> usize {
        self.map.len() }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty() }
    pub fn get(&self, hwnd: Hwnd) -> Option<&SurfaceMapping> {
        self.map.get(&hwnd.0) }
    pub fn surface_for(&self, hwnd: Hwnd) -> Option<SurfaceId> {
        self.map.get(&hwnd.0).map(|m| m.surface) }
    pub fn hwnd_for_surface(&self, surface: SurfaceId) -> Option<Hwnd> {
        self.map.values().find(|m| m.surface == surface).map(|m| m.hwnd) }
    pub fn is_current(&self, hwnd: Hwnd, generation: u64) -> bool {
        self.map.get(&hwnd.0).map(|m| m.generation == generation).unwrap_or(false) }
    /// Register a window, allocate its surface id. Top-level/message-only
    /// windows have no parent; children require one; popups may name an
    /// owner. Geometry must be non-empty except message-only windows.
    pub fn register( &mut self, hwnd: Hwnd, kind: WindowKind, parent: Option<Hwnd>, rect: Rect, dpi: DpiScale,
    ) -> Result<SurfaceId, InputError> {
        if hwnd.is_null() {
            return Err(InputError::NullHwnd); }
        if self.map.contains_key(&hwnd.0) {
            return Err(InputError::DuplicateHwnd(hwnd.0)); }
        match kind {
            WindowKind::TopLevel | WindowKind::MessageOnly if parent.is_some() => {
                return Err(InputError::InvalidParentage); }
            WindowKind::Child if parent.is_none() => return Err(InputError::InvalidParentage), _ => {} }
        if let Some(p) = parent {
            if p == hwnd {
                return Err(InputError::InvalidParentage); }
            if !self.map.contains_key(&p.0) {
                return Err(InputError::UnknownParent(p.0)); } }
        if kind != WindowKind::MessageOnly && rect.is_empty() {
            return Err(InputError::InvalidGeometry); }
        let surface = SurfaceId(self.next_surface);
        self.next_surface += 1;
        let generation = self.next_generation;
        self.next_generation += 1;
        self.map.insert( hwnd.0,
            SurfaceMapping { hwnd, surface, kind, parent, generation, state: WindowState::default(), rect, dpi }, );
        self.z_order.push(hwnd.0);
        Ok(surface) }
    /// Unregister a window and all descendants. Focus/capture pointing
    /// into the removed subtree are cleared. Returns the root mapping.
    pub fn unregister(&mut self, hwnd: Hwnd) -> Result<SurfaceMapping, InputError> {
        if !self.map.contains_key(&hwnd.0) {
            return Err(InputError::UnknownHwnd(hwnd.0)); }
        let mut doomed: Vec<u64> = vec![hwnd.0];
        let mut i = 0;
        while i < doomed.len() {
            let cur = doomed[i];
            for m in self.map.values() {
                if m.parent.map(|p| p.0) == Some(cur) && !doomed.contains(&m.hwnd.0) {
                    doomed.push(m.hwnd.0); } }
            i += 1; }
        let root = self.map.remove(&hwnd.0).expect("checked above");
        for raw in &doomed[1..] {
            self.map.remove(raw); }
        self.z_order.retain(|raw| !doomed.contains(raw));
        if self.focus.map(|h| doomed.contains(&h.0)).unwrap_or(false) {
            self.focus = None; }
        if self.capture.map(|h| doomed.contains(&h.0)).unwrap_or(false) {
            self.capture = None; }
        Ok(root) }
    pub fn set_state(&mut self, hwnd: Hwnd, state: WindowState) -> Result<(), InputError> {
        let m = self.map.get_mut(&hwnd.0).ok_or(InputError::UnknownHwnd(hwnd.0))?;
        m.state = state;
        if !state.accepts_input() {
            if self.focus == Some(hwnd) {
                self.focus = None; }
            if self.capture == Some(hwnd) {
                self.capture = None; } }
        Ok(()) }
    /// Move/resize (logical). Sizes clamp to 1..=16384 per dimension;
    /// message-only windows may stay empty.
    pub fn set_rect(&mut self, hwnd: Hwnd, rect: Rect) -> Result<Rect, InputError> {
        let m = self.map.get_mut(&hwnd.0).ok_or(InputError::UnknownHwnd(hwnd.0))?;
        let clamped = if m.kind == WindowKind::MessageOnly {
            rect
        } else {
            Rect::new(rect.x, rect.y, rect.width.clamp(1, 16384), rect.height.clamp(1, 16384)) };
        m.rect = clamped;
        Ok(clamped) }
    pub fn set_dpi(&mut self, hwnd: Hwnd, dpi: DpiScale) -> Result<(), InputError> {
        let m = self.map.get_mut(&hwnd.0).ok_or(InputError::UnknownHwnd(hwnd.0))?;
        m.dpi = dpi;
        Ok(()) }
    pub fn bring_to_front(&mut self, hwnd: Hwnd) -> Result<(), InputError> {
        if !self.map.contains_key(&hwnd.0) {
            return Err(InputError::UnknownHwnd(hwnd.0)); }
        self.z_order.retain(|raw| *raw != hwnd.0);
        self.z_order.push(hwnd.0);
        Ok(()) }
    /// Topmost window at a logical point. Invisible, minimized, and
    /// message-only windows are transparent to hit-testing.
    pub fn hit_test(&self, point: Point) -> Option<Hwnd> {
        for raw in self.z_order.iter().rev() {
            if let Some(m) = self.map.get(raw) {
                if m.kind != WindowKind::MessageOnly && m.state.accepts_input() && m.rect.contains(point) {
                    return Some(m.hwnd); } } }
        None }
    pub fn focused(&self) -> Option<Hwnd> {
        self.focus }
    pub fn captured(&self) -> Option<Hwnd> {
        self.capture }
    fn check_input_target(&self, h: Hwnd) -> Result<WindowKind, InputError> {
        let m = self.map.get(&h.0).ok_or(InputError::UnknownHwnd(h.0))?;
        if m.kind == WindowKind::MessageOnly || !m.state.accepts_input() {
            return Err(InputError::NotFocusable(h.0)); }
        Ok(m.kind) }
    /// Give keyboard focus (or clear with `None`). Only visible,
    /// non-minimized, non-message-only windows qualify; focusing a
    /// top-level window also raises it.
    pub fn set_focus(&mut self, hwnd: Option<Hwnd>) -> Result<(), InputError> {
        let Some(h) = hwnd else {
            self.focus = None;
            return Ok(()); };
        let kind = self.check_input_target(h)?;
        self.focus = Some(h);
        if kind == WindowKind::TopLevel {
            let _ = self.bring_to_front(h); }
        Ok(()) }
    pub fn set_capture(&mut self, hwnd: Option<Hwnd>) -> Result<(), InputError> {
        let Some(h) = hwnd else {
            self.capture = None;
            return Ok(()); };
        self.check_input_target(h)?;
        self.capture = Some(h);
        Ok(()) }
    /// Pointer routing: capture window wins, else hit-test winner.
    pub fn route_pointer(&self, point: Point) -> Option<Hwnd> {
        if let Some(h) = self.capture {
            if self.map.contains_key(&h.0) {
                return Some(h); } }
        self.hit_test(point) }
    /// Keyboard routing: focus window, if it still accepts input.
    pub fn route_keyboard(&self) -> Option<Hwnd> {
        let m = self.map.get(&self.focus?.0)?;
        if m.state.accepts_input() && m.kind != WindowKind::MessageOnly {
            Some(m.hwnd)
        } else {
            None } } }

// --- Keyboard / pointer policy --------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModifierState {
    pub shift: bool, pub ctrl: bool, pub alt: bool, pub win: bool, }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyClass {
    Printable, Function, Navigation, Modifier, Other, }
pub fn classify_vk(vk: u32) -> KeyClass {
    match vk {
        0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 => KeyClass::Modifier, 0x70..=0x87 => KeyClass::Function,
        0x21..=0x28 | 0x2D | 0x2E | 0x09 | 0x0D | 0x1B => KeyClass::Navigation,
        0x20 | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDE => KeyClass::Printable,
        _ => KeyClass::Other, } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutDecision {
    /// Deliver to the focused window.
    Deliver,
    /// Host/compositor owns this combination; do not deliver.
    HostReserved,
    /// Secure-attention combination; never synthesized or delivered.
    NeverDeliver, }
pub fn shortcut_decision(vk: u32, mods: ModifierState) -> ShortcutDecision {
    if mods.ctrl && mods.alt && vk == 0x2E {
        return ShortcutDecision::NeverDeliver;
    } // Del
    if mods.alt && vk == 0x09 {
        return ShortcutDecision::HostReserved;
    } // Alt+Tab
    if mods.win && vk == 0x4C {
        return ShortcutDecision::HostReserved;
    } // Win+L
    ShortcutDecision::Deliver }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse, Touch, Pen, }
/// Clamp pen/touch pressure to the 0..=1024 range Windows uses.
pub fn clamp_pressure(raw: i32) -> u32 {
    raw.clamp(0, 1024) as u32 }
/// Accumulates high-resolution wheel deltas (120 = one notch); fractional
/// notches accumulate instead of being dropped per event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WheelAccumulator {
    remainder: i32, pub lines_per_notch: i32, }
impl WheelAccumulator {
    pub const DELTA_PER_NOTCH: i32 = 120;
    pub fn new(lines_per_notch: i32) -> WheelAccumulator {
        WheelAccumulator { remainder: 0, lines_per_notch: lines_per_notch.clamp(1, 100) } }
    /// Feed one delta; returns whole lines to scroll (may be 0).
    pub fn add(&mut self, delta: i32) -> i32 {
        let total = self.remainder + delta;
        let notches = total / Self::DELTA_PER_NOTCH;
        self.remainder = total % Self::DELTA_PER_NOTCH;
        notches * self.lines_per_notch }
    pub fn remainder(&self) -> i32 {
        self.remainder }
    pub fn reset(&mut self) {
        self.remainder = 0; } }
impl Default for WheelAccumulator {
    fn default() -> Self {
        WheelAccumulator::new(3) } }

// --- Clipboard policy ------------------------------------------------------
/// Formats carried across the Windows/Wayland clipboard boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClipboardFormat {
    UnicodeText,  // CF_UNICODETEXT
    AnsiText,     // CF_TEXT, opaque codepage bytes
    Bitmap,       // CF_BITMAP/CF_DIB, transcoded to PNG for Wayland
    FileList,     // CF_HDROP, carried as a URI list
    Html,         // "HTML Format"
    Rtf,          // "Rich Text Format"
    Private(u32), // app-private registered format id
}
impl ClipboardFormat {
    /// Wayland MIME type offered to other clients; private formats are
    /// never offered outside the session.
    pub fn mime_type(self) -> Option<&'static str> {
        match self {
            ClipboardFormat::UnicodeText => Some("text/plain;charset=utf-8"),
            ClipboardFormat::AnsiText => Some("text/plain"), ClipboardFormat::Bitmap => Some("image/png"),
            ClipboardFormat::FileList => Some("text/uri-list"), ClipboardFormat::Html => Some("text/html"),
            ClipboardFormat::Rtf => Some("text/rtf"), ClipboardFormat::Private(_) => None, } }
    pub fn from_mime(mime: &str) -> Option<ClipboardFormat> {
        match mime {
            "text/plain;charset=utf-8" | "UTF8_STRING" => Some(ClipboardFormat::UnicodeText),
            "text/plain" | "STRING" | "TEXT" => Some(ClipboardFormat::AnsiText),
            "image/png" | "image/bmp" => Some(ClipboardFormat::Bitmap),
            "text/uri-list" => Some(ClipboardFormat::FileList), "text/html" => Some(ClipboardFormat::Html),
            "text/rtf" | "application/rtf" => Some(ClipboardFormat::Rtf), _ => None, } } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    Clipboard, // Ctrl+C / Ctrl+V
    Primary,   // select / middle-click paste
}
/// Rules for what may be placed on, and read from, the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardPolicy {
    pub max_bytes: usize, // cap on total payload across formats in one set
    pub allow_primary_selection: bool, pub allow_file_list: bool, pub allow_bitmap: bool, pub allow_private: bool,
    pub clear_on_lock: bool, pub session_isolated: bool, // readable only from the setting session
}
impl Default for ClipboardPolicy {
    fn default() -> Self {
        ClipboardPolicy {
            max_bytes: 16 * 1024 * 1024, allow_primary_selection: false, allow_file_list: true, allow_bitmap: true,
            allow_private: false, clear_on_lock: true, session_isolated: true, } } }
impl ClipboardPolicy {
    pub fn format_allowed(&self, format: ClipboardFormat) -> bool {
        match format {
            ClipboardFormat::Bitmap => self.allow_bitmap, ClipboardFormat::FileList => self.allow_file_list,
            ClipboardFormat::Private(_) => self.allow_private, _ => true, } }
    pub fn selection_allowed(&self, kind: SelectionKind) -> bool {
        match kind {
            SelectionKind::Clipboard => true, SelectionKind::Primary => self.allow_primary_selection, } }
    /// Best format to request from an offer list; policy-denied formats
    /// are never chosen.
    pub fn negotiate(&self, offered: &[ClipboardFormat]) -> Option<ClipboardFormat> {
        const PREF: [ClipboardFormat; 6] = [
            ClipboardFormat::UnicodeText, ClipboardFormat::Html, ClipboardFormat::Rtf, ClipboardFormat::AnsiText,
            ClipboardFormat::Bitmap, ClipboardFormat::FileList, ];
        PREF.iter().copied().find(|f| offered.contains(f) && self.format_allowed(*f)) } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardOwner {
    pub hwnd: Hwnd, pub session_id: u32, }
/// One format's payload. `delayed` is a promise: owner renders on demand
/// (WM_RENDERFORMAT) only when a reader actually asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub format: ClipboardFormat, pub bytes: Vec<u8>, pub delayed: bool, }
impl ClipboardEntry {
    pub fn ready(format: ClipboardFormat, bytes: Vec<u8>) -> ClipboardEntry {
        ClipboardEntry { format, bytes, delayed: false } }
    pub fn delayed(format: ClipboardFormat) -> ClipboardEntry {
        ClipboardEntry { format, bytes: Vec::new(), delayed: true } } }
/// Clipboard contents, ownership, and a sequence number that only moves
/// on successful set/clear (GetClipboardSequenceNumber equivalent).
#[derive(Debug, Default)]
pub struct ClipboardState {
    sequence: u64, owner: Option<ClipboardOwner>, entries: Vec<ClipboardEntry>, }
impl ClipboardState {
    pub fn new() -> ClipboardState {
        ClipboardState::default() }
    pub fn sequence(&self) -> u64 {
        self.sequence }
    pub fn owner(&self) -> Option<ClipboardOwner> {
        self.owner }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() }
    pub fn formats(&self) -> Vec<ClipboardFormat> {
        self.entries.iter().map(|e| e.format).collect() }
    pub fn has_format(&self, format: ClipboardFormat) -> bool {
        self.entries.iter().any(|e| e.format == format) }
    /// Replace contents. On any policy violation, previous contents and
    /// sequence are left untouched.
    pub fn set( &mut self, owner: ClipboardOwner, entries: Vec<ClipboardEntry>, policy: &ClipboardPolicy,
    ) -> Result<u64, InputError> {
        if owner.hwnd.is_null() {
            return Err(InputError::NullHwnd); }
        if entries.is_empty() {
            return Err(InputError::EmptyClipboardSet); }
        let mut total: usize = 0;
        for (i, e) in entries.iter().enumerate() {
            if !policy.format_allowed(e.format) {
                return Err(InputError::FormatNotAllowed(e.format)); }
            if entries[..i].iter().any(|p| p.format == e.format) {
                return Err(InputError::DuplicateFormat(e.format)); }
            total = total.saturating_add(e.bytes.len()); }
        if total > policy.max_bytes {
            return Err(InputError::ClipboardTooLarge { bytes: total, max: policy.max_bytes }); }
        self.owner = Some(owner);
        self.entries = entries;
        self.sequence += 1;
        Ok(self.sequence) }
    /// Read one format: `Ok(None)` if absent,
    /// [`InputError::DelayedRenderRequired`] if promised but unrendered.
    pub fn get( &self, format: ClipboardFormat, requester_session: u32, policy: &ClipboardPolicy,
    ) -> Result<Option<&[u8]>, InputError> {
        if policy.session_isolated {
            if let Some(o) = self.owner {
                if o.session_id != requester_session {
                    return Err(InputError::CrossSessionClipboard); } } }
        match self.entries.iter().find(|e| e.format == format) {
            None => Ok(None), Some(e) if e.delayed => Err(InputError::DelayedRenderRequired(format)),
            Some(e) => Ok(Some(&e.bytes)), } }
    /// Owner fulfills a delayed-render promise; only the owning session
    /// may render, and the size cap still applies.
    pub fn fulfill_delayed( &mut self, format: ClipboardFormat, bytes: Vec<u8>, owner_session: u32,
        policy: &ClipboardPolicy, ) -> Result<(), InputError> {
        match self.owner {
            Some(o) if o.session_id == owner_session => {}
            _ => return Err(InputError::CrossSessionClipboard), }
        if bytes.len() > policy.max_bytes {
            return Err(InputError::ClipboardTooLarge { bytes: bytes.len(), max: policy.max_bytes }); }
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.format == format && e.delayed)
            .ok_or(InputError::DelayedRenderRequired(format))?;
        entry.bytes = bytes;
        entry.delayed = false;
        Ok(()) }
    pub fn clear(&mut self) -> u64 {
        self.owner = None;
        self.entries.clear();
        self.sequence += 1;
        self.sequence }
    /// Session-lock hook. Returns true when contents were dropped.
    pub fn on_session_lock(&mut self, policy: &ClipboardPolicy) -> bool {
        if policy.clear_on_lock && !self.entries.is_empty() {
            self.clear();
            true
        } else {
            false } } }

// --- Clipboard text conversion ---------------------------------------------
/// Windows clipboard text (CRLF, NUL-terminated) -> Unix text (LF).
pub fn windows_to_unix_text(input: &str) -> String {
    let trimmed = input.trim_end_matches('\0');
    let mut out = String::with_capacity(trimmed.len());
    let mut chars = trimmed.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next(); }
            out.push('\n');
        } else {
            out.push(c); } }
    out }
/// Unix text -> Windows clipboard text: LF becomes CRLF (existing CRLF
/// not doubled), NUL terminator appended.
pub fn unix_to_windows_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    let mut prev = '\0';
    for c in input.chars() {
        if c == '\n' && prev != '\r' {
            out.push('\r'); }
        out.push(c);
        prev = c; }
    out.push('\0');
    out }
/// Encode as CF_UNICODETEXT bytes: UTF-16LE plus NUL terminator.
pub fn encode_utf16le(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((text.len() + 1) * 2);
    for unit in text.encode_utf16().chain(std::iter::once(0)) {
        out.extend_from_slice(&unit.to_le_bytes()); }
    out }
/// Decode CF_UNICODETEXT bytes, stopping at the first NUL. Odd lengths
/// and lone surrogates are errors, never lossy guesses.
pub fn decode_utf16le(bytes: &[u8]) -> Result<String, InputError> {
    if bytes.len() % 2 != 0 {
        return Err(InputError::InvalidTextEncoding); }
    let units: Vec<u16> =
        bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
    char::decode_utf16(units).collect::<Result<String, _>>().map_err(|_| InputError::InvalidTextEncoding) }

// --- Tests (each scenario runs 5 deterministic cycles) ---------------------

#[cfg(test)]
mod tests {
    use super::*;
    fn shown_registry() -> (WindowRegistry, Hwnd, Hwnd) {
        let mut reg = WindowRegistry::new();
        let (main, child) = (Hwnd(0x1001), Hwnd(0x1002));
        reg.register(main, WindowKind::TopLevel, None, Rect::new(0, 0, 800, 600), DpiScale::identity()).unwrap();
        reg.register(child, WindowKind::Child, Some(main), Rect::new(10, 10, 200, 100), DpiScale::identity()).unwrap();
        reg.set_state(main, WindowState::shown()).unwrap();
        reg.set_state(child, WindowState::shown()).unwrap();
        (reg, main, child) }
    fn owner(session: u32) -> ClipboardOwner {
        ClipboardOwner { hwnd: Hwnd(0x1001), session_id: session } }

    #[test]
    fn mapping_lifecycle_and_generation() {
        for _ in 0..5 {
            let (mut reg, main, child) = shown_registry();
            let surf = reg.surface_for(main).unwrap();
            assert_eq!(reg.hwnd_for_surface(surf), Some(main));
            let gen = reg.get(main).unwrap().generation;
            assert!(reg.is_current(main, gen) && reg.len() == 2);
            assert_eq!(reg.unregister(main).unwrap().surface, surf); // cascades
            assert!(reg.is_empty() && reg.get(child).is_none());
            assert!(!reg.is_current(main, gen));
            let surf2 = reg
                .register(main, WindowKind::TopLevel, None, Rect::new(0, 0, 640, 480), DpiScale::identity())
                .unwrap();
            assert_ne!(surf2, surf);
            assert_ne!(reg.get(main).unwrap().generation, gen);
            assert_eq!(reg.unregister(Hwnd(0x9999)), Err(InputError::UnknownHwnd(0x9999))); } }

    #[test]
    fn registration_validation() {
        for _ in 0..5 {
            let mut reg = WindowRegistry::new();
            let (r, id) = (Rect::new(0, 0, 100, 100), DpiScale::identity());
            assert_eq!(reg.register(Hwnd::NULL, WindowKind::TopLevel, None, r, id), Err(InputError::NullHwnd));
            assert_eq!(reg.register(Hwnd(1), WindowKind::Child, None, r, id), Err(InputError::InvalidParentage));
            assert_eq!( reg.register(Hwnd(1), WindowKind::Child, Some(Hwnd(77)), r, id),
                Err(InputError::UnknownParent(77)) );
            assert_eq!( reg.register(Hwnd(1), WindowKind::TopLevel, None, Rect::new(0, 0, 0, 100), id),
                Err(InputError::InvalidGeometry) );
            reg.register(Hwnd(2), WindowKind::MessageOnly, None, Rect::default(), id).unwrap();
            reg.register(Hwnd(1), WindowKind::TopLevel, None, r, id).unwrap();
            assert_eq!(reg.register(Hwnd(1), WindowKind::TopLevel, None, r, id), Err(InputError::DuplicateHwnd(1)));
            assert_eq!( reg.register(Hwnd(3), WindowKind::TopLevel, Some(Hwnd(1)), r, id),
                Err(InputError::InvalidParentage) ); } }

    #[test]
    fn focus_capture_and_routing() {
        for _ in 0..5 {
            let (mut reg, main, child) = shown_registry();
            let msg = Hwnd(0x2000);
            reg.register(msg, WindowKind::MessageOnly, None, Rect::default(), DpiScale::identity()).unwrap();
            assert_eq!(reg.set_focus(Some(msg)), Err(InputError::NotFocusable(0x2000)));
            reg.set_focus(Some(child)).unwrap();
            assert_eq!(reg.route_keyboard(), Some(child));
            reg.set_capture(Some(main)).unwrap(); // capture beats hit-test
            assert_eq!(reg.route_pointer(Point { x: 50, y: 50 }), Some(main));
            assert_eq!(reg.route_pointer(Point { x: 5000, y: 5000 }), Some(main));
            reg.set_capture(None).unwrap();
            assert_eq!(reg.route_pointer(Point { x: 50, y: 50 }), Some(child));
            reg.set_capture(Some(child)).unwrap();
            let mut st = WindowState::shown();
            st.minimized = true; // minimizing drops focus and capture
            reg.set_state(child, st).unwrap();
            assert_eq!((reg.focused(), reg.captured(), reg.route_keyboard()), (None, None, None));
            assert_eq!(reg.set_focus(Some(child)), Err(InputError::NotFocusable(0x1002))); } }

    #[test]
    fn hit_test_z_order_and_rect() {
        for _ in 0..5 {
            let mut reg = WindowRegistry::new();
            let (a, b) = (Hwnd(10), Hwnd(20));
            for h in [a, b] {
                reg.register(h, WindowKind::TopLevel, None, Rect::new(0, 0, 400, 400), DpiScale::identity()).unwrap();
                reg.set_state(h, WindowState::shown()).unwrap(); }
            assert_eq!(reg.hit_test(Point { x: 5, y: 5 }), Some(b)); // later on top
            reg.bring_to_front(a).unwrap();
            assert_eq!(reg.hit_test(Point { x: 399, y: 399 }), Some(a));
            assert_eq!(reg.hit_test(Point { x: 400, y: 5 }), None); // half-open
            reg.set_state(a, WindowState::default()).unwrap(); // hidden: b exposed
            assert_eq!(reg.hit_test(Point { x: 5, y: 5 }), Some(b));
            let r = Rect::new(10, 20, 100, 50);
            assert!(r.contains(Point { x: 109, y: 69 }) && !r.contains(Point { x: 110, y: 20 }));
            assert_eq!(r.area(), 5000);
            assert_eq!(r.intersect(Rect::new(60, 0, 100, 40)), Some(Rect::new(60, 20, 50, 20)));
            assert_eq!(r.intersect(Rect::new(500, 500, 10, 10)), None); } }

    #[test]
    fn dpi_scale_conversions() {
        for _ in 0..5 {
            let s150 = DpiScale::from_percent(150);
            assert_eq!((s150.numerator(), s150.denominator()), (3, 2));
            assert_eq!((s150.percent(), s150.dpi()), (150, 144));
            assert_eq!(DpiScale::from_dpi(144), s150);
            assert_eq!(s150.scale(100, Rounding::Nearest), 150);
            assert_eq!(s150.unscale(150, Rounding::Nearest), 100);
            let s125 = DpiScale::from_percent(125); // 10 -> 12.5
            assert_eq!(s125.scale(10, Rounding::Nearest), 13);
            assert_eq!(s125.scale(10, Rounding::Floor), 12);
            assert_eq!(s125.scale(10, Rounding::Ceil), 13);
            assert_eq!(s125.scale(-10, Rounding::Floor), -13);
            assert_eq!(s125.scale(-10, Rounding::Trunc), -12);
            assert_eq!(DpiScale::from_percent(10).percent(), 50); // clamped
            assert_eq!(DpiScale::from_percent(999).percent(), 400);
            assert!(DpiScale::from_dpi(96).is_identity() && s125 < s150);
            assert_eq!( DpiScale::from_percent(50).scale_size(Size { width: 1, height: 1 }, Rounding::Floor),
                Size { width: 1, height: 1 }
            ); // never scales to empty
            assert_eq!(s150.scale_rect(Rect::new(10, 10, 100, 50), Rounding::Nearest), Rect::new(15, 15, 150, 75)); }
    }

    #[test]
    fn dpi_awareness_and_physical_rect() {
        for _ in 0..5 {
            let unaware = dpi_decision(DpiAwareness::Unaware, 96, 144);
            assert!(unaware.effective.is_identity() && unaware.virtualized && !unaware.notify);
            assert!(!dpi_decision(DpiAwareness::Unaware, 96, 96).virtualized);
            let system = dpi_decision(DpiAwareness::System, 120, 144);
            assert_eq!(system.effective, DpiScale::from_percent(125));
            assert!(system.virtualized && !dpi_decision(DpiAwareness::System, 120, 120).virtualized);
            for mode in [DpiAwareness::PerMonitorV1, DpiAwareness::PerMonitorV2] {
                let d = dpi_decision(mode, 96, 168);
                assert_eq!(d.effective, DpiScale::from_percent(175));
                assert!(!d.virtualized && d.notify); }
            let (mut reg, main, _) = shown_registry();
            reg.set_dpi(main, DpiScale::from_percent(200)).unwrap();
            assert_eq!(reg.set_rect(main, Rect::new(5, 5, 0, 99999)).unwrap(), Rect::new(5, 5, 1, 16384)); // clamped
            reg.set_rect(main, Rect::new(10, 10, 400, 300)).unwrap();
            assert_eq!(reg.get(main).unwrap().physical_rect(), Rect::new(20, 20, 800, 600)); } }

    #[test]
    fn wheel_and_keyboard_policy() {
        for _ in 0..5 {
            let mut wheel = WheelAccumulator::default();
            assert_eq!(wheel.add(60), 0); // half-notch accumulates
            assert_eq!(wheel.add(60), 3);
            assert_eq!(wheel.add(240), 6);
            assert_eq!(wheel.add(-120), -3);
            assert_eq!(wheel.add(90), 0);
            assert_eq!(wheel.add(-90), 0); // reversal eats remainder
            assert_eq!(wheel.remainder(), 0);
            assert_eq!(classify_vk(0x41), KeyClass::Printable);
            assert_eq!(classify_vk(0x70), KeyClass::Function);
            assert_eq!(classify_vk(0x25), KeyClass::Navigation);
            assert_eq!(classify_vk(0x11), KeyClass::Modifier);
            assert_eq!(classify_vk(0xFF), KeyClass::Other);
            let none = ModifierState::default();
            let alt = ModifierState { alt: true, ..none };
            let ctrl_alt = ModifierState { ctrl: true, alt: true, ..none };
            let win = ModifierState { win: true, ..none };
            assert_eq!(shortcut_decision(0x09, alt), ShortcutDecision::HostReserved);
            assert_eq!(shortcut_decision(0x2E, ctrl_alt), ShortcutDecision::NeverDeliver);
            assert_eq!(shortcut_decision(0x4C, win), ShortcutDecision::HostReserved);
            assert_eq!(shortcut_decision(0x73, alt), ShortcutDecision::Deliver); // Alt+F4
            assert_eq!((clamp_pressure(-5), clamp_pressure(512), clamp_pressure(99999)), (0, 512, 1024)); } }

    #[test]
    fn clipboard_set_get_sequence() {
        for _ in 0..5 {
            let policy = ClipboardPolicy::default();
            let mut clip = ClipboardState::new();
            assert_eq!(clip.sequence(), 0);
            let seq = clip
                .set( owner(1), vec![
                        ClipboardEntry::ready(ClipboardFormat::UnicodeText, encode_utf16le("hello")),
                        ClipboardEntry::ready(ClipboardFormat::AnsiText, b"hello\0".to_vec()), ], &policy, )
                .unwrap();
            assert_eq!(seq, 1);
            assert_eq!(clip.owner(), Some(owner(1)));
            assert!(clip.has_format(ClipboardFormat::UnicodeText));
            assert!(!clip.has_format(ClipboardFormat::Bitmap));
            let bytes = clip.get(ClipboardFormat::UnicodeText, 1, &policy).unwrap().unwrap();
            assert_eq!(decode_utf16le(bytes).unwrap(), "hello");
            assert_eq!(clip.get(ClipboardFormat::Html, 1, &policy), Ok(None));
            assert_eq!(clip.set(owner(1), vec![], &policy), Err(InputError::EmptyClipboardSet)); // failure: untouched
            assert_eq!(clip.sequence(), 1);
            assert_eq!(clip.clear(), 2);
            assert!(clip.is_empty() && clip.owner().is_none()); } }

    #[test]
    fn clipboard_policy_limits() {
        for _ in 0..5 {
            let policy = ClipboardPolicy { max_bytes: 8, allow_bitmap: false, ..Default::default() };
            let mut clip = ClipboardState::new();
            assert_eq!(
                clip.set(owner(1), vec![ClipboardEntry::ready(ClipboardFormat::UnicodeText, vec![0u8; 9])], &policy),
                Err(InputError::ClipboardTooLarge { bytes: 9, max: 8 }) );
            assert_eq!( clip.set(owner(1), vec![ClipboardEntry::ready(ClipboardFormat::Bitmap, vec![1, 2])], &policy),
                Err(InputError::FormatNotAllowed(ClipboardFormat::Bitmap)) );
            assert_eq!(
                clip.set(owner(1), vec![ClipboardEntry::ready(ClipboardFormat::Private(7), vec![1])], &policy),
                Err(InputError::FormatNotAllowed(ClipboardFormat::Private(7))) );
            assert_eq!( clip.set( owner(1), vec![
                        ClipboardEntry::ready(ClipboardFormat::AnsiText, vec![1]),
                        ClipboardEntry::ready(ClipboardFormat::AnsiText, vec![2])
                    ], &policy
                ), Err(InputError::DuplicateFormat(ClipboardFormat::AnsiText)) );
            assert_eq!(clip.sequence(), 0); } }

    #[test]
    fn clipboard_isolation_lock_and_delayed() {
        for _ in 0..5 {
            let policy = ClipboardPolicy::default();
            let mut clip = ClipboardState::new();
            clip.set(owner(1), vec![ClipboardEntry::ready(ClipboardFormat::AnsiText, b"secret\0".to_vec())], &policy)
                .unwrap();
            assert_eq!(clip.get(ClipboardFormat::AnsiText, 2, &policy), Err(InputError::CrossSessionClipboard));
            let open = ClipboardPolicy { session_isolated: false, ..policy };
            assert!(clip.get(ClipboardFormat::AnsiText, 2, &open).is_ok());
            assert!(clip.on_session_lock(&policy) && clip.is_empty());
            clip.set(owner(3), vec![ClipboardEntry::delayed(ClipboardFormat::Bitmap)], &policy).unwrap();
            assert_eq!( clip.get(ClipboardFormat::Bitmap, 3, &policy),
                Err(InputError::DelayedRenderRequired(ClipboardFormat::Bitmap)) );
            assert_eq!( clip.fulfill_delayed(ClipboardFormat::Bitmap, vec![9], 4, &policy),
                Err(InputError::CrossSessionClipboard)
            ); // owner session only
            clip.fulfill_delayed(ClipboardFormat::Bitmap, vec![9, 8, 7], 3, &policy).unwrap();
            assert_eq!(clip.get(ClipboardFormat::Bitmap, 3, &policy), Ok(Some(&[9u8, 8, 7][..])));
            let keep = ClipboardPolicy { clear_on_lock: false, ..policy };
            assert!(!clip.on_session_lock(&keep) && !clip.is_empty()); } }

    #[test]
    fn clipboard_mime_and_negotiation() {
        for _ in 0..5 {
            let policy = ClipboardPolicy::default();
            assert_eq!(ClipboardFormat::UnicodeText.mime_type(), Some("text/plain;charset=utf-8"));
            assert_eq!(ClipboardFormat::Private(1).mime_type(), None);
            assert_eq!(ClipboardFormat::from_mime("UTF8_STRING"), Some(ClipboardFormat::UnicodeText));
            assert_eq!(ClipboardFormat::from_mime("application/x-nope"), None);
            for f in [
                ClipboardFormat::UnicodeText, ClipboardFormat::AnsiText, ClipboardFormat::Bitmap,
                ClipboardFormat::FileList, ClipboardFormat::Html, ClipboardFormat::Rtf, ] {
                assert_eq!(ClipboardFormat::from_mime(f.mime_type().unwrap()), Some(f)); }
            assert_eq!( policy.negotiate(&[ClipboardFormat::AnsiText, ClipboardFormat::UnicodeText]),
                Some(ClipboardFormat::UnicodeText) );
            assert_eq!(policy.negotiate(&[]), None);
            let no_files = ClipboardPolicy { allow_file_list: false, ..policy };
            assert_eq!(no_files.negotiate(&[ClipboardFormat::FileList]), None);
            assert!(policy.selection_allowed(SelectionKind::Clipboard));
            assert!(!policy.selection_allowed(SelectionKind::Primary)); // opt-in
            let primary = ClipboardPolicy { allow_primary_selection: true, ..policy };
            assert!(primary.selection_allowed(SelectionKind::Primary)); } }

    #[test]
    fn clipboard_text_conversion() {
        for _ in 0..5 {
            assert_eq!(windows_to_unix_text("a\r\nb\r\n\0"), "a\nb\n");
            assert_eq!(windows_to_unix_text("a\rb"), "a\nb");
            assert_eq!(unix_to_windows_text("a\nb\n"), "a\r\nb\r\n\0");
            assert_eq!(unix_to_windows_text("a\r\nb"), "a\r\nb\0"); // not doubled
            let original = "line1\nline2\n";
            assert_eq!(windows_to_unix_text(&unix_to_windows_text(original)), original);
            assert_eq!(decode_utf16le(&encode_utf16le("héllo 🌳")).unwrap(), "héllo 🌳");
            let mut extra = encode_utf16le("ab");
            extra.extend_from_slice(&encode_utf16le("cd")); // stops at NUL
            assert_eq!(decode_utf16le(&extra).unwrap(), "ab");
            assert_eq!(decode_utf16le(&[0x61]), Err(InputError::InvalidTextEncoding));
            assert_eq!( decode_utf16le(&[0x00, 0xD8]), // lone surrogate
                Err(InputError::InvalidTextEncoding) ); } } }
