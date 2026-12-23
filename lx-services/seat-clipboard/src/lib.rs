//! seat-clipboard — seat clipboard membrane: format
//! advertisement + delayed render, session-bound, fail-closed.
//!
//! Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
//! root/session/shell/profile. Windows apps on Linux need one
//! clipboard shared with the one session/profile; format
//! advertisement + delayed render over the seat is how guest
//! and host agree what can be pasted without copying data up
//! front, moving RustyTree toward running Windows apps
//! native-like on Linux. This is the sync job
//! donors/sync-suites.md names as best next wiring thread
//! (seat clipboard agent membrane); it rides the existing
//! shell-merge / drawbridge records and the svc82-84 session
//! binding shape. Arm off NK; NK upstream untouched.
//!
//! Exact semantics (membrane):
//! - Session-bound: every request names session + user.
//!   Session 0 is refused (services-only, no session-0
//!   fallback, ever), empty/bad user refused. The first
//!   `arm` wins and binds the clipboard to that one
//!   session+user; re-arm by the same owner is idempotent
//!   ok, arm by a different session or user is refused and
//!   changes nothing (mirrors nk-logon svc82-84 binding).
//!   Owner transfer / disarm on logoff is the svc85 seam,
//!   not faked here: a new session gets a new membrane.
//! - Advertisement is formats only, no data (delayed render,
//!   Windows WM_RENDERFORMAT shape): the owner advertises an
//!   allow-listed format set; unknown token, duplicate,
//!   empty, or over-cap advertisement is refused whole and
//!   the generation does not move. Each successful
//!   advertisement replaces the set and increments the
//!   generation counter (first advertisement = generation
//!   1; generation 0 = nothing ever advertised).
//! - Delayed render is two-step: `request_render` (same
//!   session+user, one advertised format, current
//!   generation) issues a single-use ticket; `supply_render`
//!   records the owner's bytes for that ticket, up to
//!   MAX_RENDER_BYTES. Stale generation, unadvertised
//!   format, render before any advertisement, a second
//!   outstanding request, wrong/used ticket, empty bytes,
//!   and oversize bytes are all refused fail-closed.
//!   Oversize/empty supply consumes the ticket (re-request
//!   to retry); re-advertise or clear invalidates any
//!   outstanding ticket and drops recorded payloads, so a
//!   payload can never be picked up for a stale generation.
//! - Clear: owner clears the advertised set, generation
//!   increments, renders are refused until re-advertise.
//! - Wire codec mirrors svc82-84: version u32 LE = 1, then
//!   key=value lines, strict key set per verb. Malformed,
//!   oversize, unknown/duplicate/missing key, or bad hex is
//!   refused un-echoed (no input content in the error) with
//!   no state change; the svc85 seat wiring maps that to
//!   STATUS_INVALID_PARAMETER + empty reply, same as
//!   svc83/84.
//!
//! Membrane label, exact: recorded payloads are membrane
//! records only. NO real Wayland/X11/Windows clipboard is
//! read or written, no guest agent runs, nothing touches a
//! PC/VM, `established` is always false. svc85 seat wiring
//! in vmci-seat answers with this state and the guest C
//! answerer speaks the same svc85 wire (2026-12-23). Next
//! CF_HDROP canonical payload (2026-12-23): UTF-8 absolute
//! paths, one per LF-terminated line (see parse_file_list);
//! guest DROPFILES and host text/uri-list convert at the
//! edges, paths carried verbatim, no drive<->POSIX mapping
//! claimed. Shared-root mapping + host->guest
//! write done 2026-12-23 (membrane); next virtual-file
//! FileContents streaming on demand.

use std::fmt;

/// Standard clipboard format ids (WinUser.h). Registered
/// formats (PNG, FileContents) have no fixed id; Windows
/// assigns ids >= 0xC000 at RegisterClipboardFormat time, so
/// this membrane carries them by name only.
pub const CF_TEXT: u32 = 1;
pub const CF_DIB: u32 = 8;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_HDROP: u32 = 15;

/// Render payload cap: 1 MiB. Clipboard payloads past this
/// belong in the virtual-file FileContents stream seam, not
/// in a single delayed-render record.
pub const MAX_RENDER_BYTES: usize = 1024 * 1024;
/// Advertisement cap: at most this many formats per set.
pub const MAX_FORMATS: usize = 8;
/// CF_HDROP canonical file-list caps: at most this many
/// paths, each at most this many UTF-8 bytes. The seat
/// frame cap (66560, hex supply) binds first on the wire.
pub const MAX_FILE_LIST_PATHS: usize = 256;
pub const MAX_FILE_LIST_PATH_BYTES: usize = 4096;

pub const WIRE_VERSION: u32 = 1;
/// Wire cap: hex-encoded supply payload (2x render cap) plus
/// key=value overhead.
pub const WIRE_MAX: usize = 2 * MAX_RENDER_BYTES + 4096;

/// Allow-listed clipboard formats. Anything not listed here
/// cannot be advertised, by construction in the typed API
/// and by token refusal on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// CF_TEXT (1): ANSI text.
    Text,
    /// CF_DIB (8): device-independent bitmap.
    Dib,
    /// CF_UNICODETEXT (13): UTF-16LE text.
    UnicodeText,
    /// CF_HDROP (15): file list. Seat payload is the
    /// canonical form (parse_file_list), never raw
    /// DROPFILES bytes: edges convert.
    Hdrop,
    /// Registered format "PNG".
    Png,
    /// Registered format "FileContents" (virtual-file stream
    /// seam; membrane records bytes only, streams nothing).
    FileContents,
}

impl Format {
    /// Fixed Win32 id, or None for registered formats.
    pub fn id(self) -> Option<u32> {
        match self {
            Format::Text => Some(CF_TEXT),
            Format::Dib => Some(CF_DIB),
            Format::UnicodeText => Some(CF_UNICODETEXT),
            Format::Hdrop => Some(CF_HDROP),
            Format::Png | Format::FileContents => None,
        }
    }

    /// Windows format name.
    pub fn name(self) -> &'static str {
        match self {
            Format::Text => "CF_TEXT",
            Format::Dib => "CF_DIB",
            Format::UnicodeText => "CF_UNICODETEXT",
            Format::Hdrop => "CF_HDROP",
            Format::Png => "PNG",
            Format::FileContents => "FileContents",
        }
    }

    /// Wire token (lowercase, no spaces).
    pub fn token(self) -> &'static str {
        match self {
            Format::Text => "cf-text",
            Format::Dib => "cf-dib",
            Format::UnicodeText => "cf-unicodetext",
            Format::Hdrop => "cf-hdrop",
            Format::Png => "png",
            Format::FileContents => "filecontents",
        }
    }

    /// Allow-list lookup by wire token. None = unknown,
    /// refused fail-closed by callers.
    pub fn from_token(token: &str) -> Option<Format> {
        [
            Format::Text,
            Format::Dib,
            Format::UnicodeText,
            Format::Hdrop,
            Format::Png,
            Format::FileContents,
        ]
        .into_iter()
        .find(|f| f.token() == token)
    }

    /// Allow-list lookup by fixed Win32 id. Registered-format
    /// ids are runtime-assigned, so they never match here.
    pub fn from_id(id: u32) -> Option<Format> {
        [
            Format::Text,
            Format::Dib,
            Format::UnicodeText,
            Format::Hdrop,
        ]
        .into_iter()
        .find(|f| f.id() == Some(id))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadSession(u32),
    MissingUser,
    BadUser,
    /// No owner armed yet; there is no clipboard to use and
    /// no session-0 fallback.
    NotArmed,
    /// A different session is the armed owner.
    WrongSession { armed: u32, named: u32 },
    /// The armed session belongs to a different user. Names
    /// are not echoed.
    WrongUser,
    /// Different owner tried to arm over the armed owner.
    OwnerAlreadyArmed { armed_session: u32 },
    EmptyAdvertisement,
    DuplicateFormat(Format),
    TooManyFormats { named: usize, cap: usize },
    /// Unknown format token/id: not on the allow-list. The
    /// offending input is not echoed.
    UnknownFormat,
    NothingAdvertised,
    FormatNotAdvertised(Format),
    StaleGeneration { current: u64, named: u64 },
    RenderAlreadyPending,
    /// No outstanding ticket with that id (never issued,
    /// already supplied, or invalidated by advertise/clear).
    NoSuchTicket,
    EmptyPayload,
    OversizePayload { len: usize, cap: usize },
    /// CF_HDROP supply is not the canonical seat file list
    /// (UTF-8 absolute paths, one per LF-terminated line).
    /// Ticket consumed, like empty/oversize. Input un-echoed.
    BadFileList,
    /// Malformed wire payload. Never carries input content.
    Wire(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadSession(s) => write!(
                f,
                "bad session {s}: clipboard is bound to the one interactive session >= 1; session 0 is services-only and there is no session-0 fallback (fail closed)"
            ),
            Error::MissingUser => {
                write!(f, "no user: every clipboard request names session+user (fail closed)")
            }
            Error::BadUser => write!(f, "bad user name (fail closed)"),
            Error::NotArmed => write!(
                f,
                "no clipboard owner is armed; refusing: arm binds the one session+user first, no fallback (fail closed)"
            ),
            Error::WrongSession { armed, named } => write!(
                f,
                "armed clipboard session is {armed}, request names session {named}; refusing: one root/session/shell/profile (fail closed)"
            ),
            Error::WrongUser => write!(
                f,
                "armed clipboard session belongs to a different user; refusing (fail closed)"
            ),
            Error::OwnerAlreadyArmed { armed_session } => write!(
                f,
                "clipboard already armed for session {armed_session}; refusing arm by a different owner: first arm wins, owner transfer is the svc85 seam (fail closed)"
            ),
            Error::EmptyAdvertisement => write!(
                f,
                "empty format advertisement refused: advertise at least one allow-listed format, or clear (fail closed)"
            ),
            Error::DuplicateFormat(fmt) => write!(
                f,
                "duplicate format {} in advertisement refused whole (fail closed)",
                fmt.name()
            ),
            Error::TooManyFormats { named, cap } => write!(
                f,
                "advertisement names {named} formats, cap is {cap}; refused whole (fail closed)"
            ),
            Error::UnknownFormat => write!(
                f,
                "unknown clipboard format refused: allow-list is CF_TEXT/CF_DIB/CF_UNICODETEXT/CF_HDROP/PNG/FileContents (fail closed)"
            ),
            Error::NothingAdvertised => write!(
                f,
                "nothing advertised: delayed render needs a format advertisement first (fail closed)"
            ),
            Error::FormatNotAdvertised(fmt) => write!(
                f,
                "format {} is not in the current advertisement; refusing render (fail closed)",
                fmt.name()
            ),
            Error::StaleGeneration { current, named } => write!(
                f,
                "stale generation {named}, current generation is {current}; refusing render against a superseded advertisement (fail closed)"
            ),
            Error::RenderAlreadyPending => write!(
                f,
                "a delayed-render request is already outstanding; supply it or clear/re-advertise first (fail closed)"
            ),
            Error::NoSuchTicket => write!(
                f,
                "no outstanding render ticket with that id (never issued, already supplied, or invalidated); refusing (fail closed)"
            ),
            Error::EmptyPayload => write!(
                f,
                "empty render payload refused whole (fail closed)"
            ),
            Error::OversizePayload { len, cap } => write!(
                f,
                "render payload {len} bytes over cap {cap}; refused whole (fail closed)"
            ),
            Error::BadFileList => write!(
                f,
                "bad CF_HDROP file-list payload refused whole: canonical seat form is UTF-8 absolute paths, one per LF-terminated line (fail closed)"
            ),
            Error::Wire(m) => write!(f, "wire: {m} (fail closed)"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Single-use delayed-render ticket, bound to one format at
/// one generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderTicket {
    pub id: u64,
    pub generation: u64,
    pub format: Format,
}

/// A recorded membrane payload: bytes the owner supplied for
/// one format at one generation. Record only — never written
/// to any real clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPayload {
    pub generation: u64,
    pub format: Format,
    pub bytes: Vec<u8>,
}

/// The seat clipboard membrane state. One instance = one
/// armed session+user clipboard.
#[derive(Debug, Default)]
pub struct SeatClipboard {
    owner: Option<(u32, String)>,
    generation: u64,
    formats: Vec<Format>,
    pending: Option<RenderTicket>,
    rendered: Vec<RenderedPayload>,
    next_ticket: u64,
    pub calls: usize,
}

fn check_user(user: &str) -> Result<()> {
    if user.is_empty() {
        return Err(Error::MissingUser);
    }
    // Same shape as nk-logon check_name: no leading/trailing
    // whitespace, no backslash/quote/control (wire safety).
    if user.trim() != user
        || user.chars().any(|c| c == '\\' || c == '"' || c.is_control())
    {
        return Err(Error::BadUser);
    }
    Ok(())
}

impl SeatClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn owner(&self) -> Option<(u32, &str)> {
        self.owner.as_ref().map(|(s, u)| (*s, u.as_str()))
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn formats(&self) -> &[Format] {
        &self.formats
    }

    /// Recorded payload for a format at the current
    /// generation, if the owner has supplied one.
    pub fn rendered(&self, format: Format) -> Option<&RenderedPayload> {
        self.rendered
            .iter()
            .find(|p| p.format == format && p.generation == self.generation)
    }

    /// The one outstanding delayed-render ticket, if any.
    /// Read-only snapshot for bridge arms (host Wayland
    /// data-control) that answer the ticket from the other
    /// side of the seat; supplying still goes through
    /// `supply_render` semantics exactly.
    pub fn pending_ticket(&self) -> Option<RenderTicket> {
        self.pending
    }

    /// Always false in the membrane: no real clipboard, guest
    /// agent, or PC/VM is touched by this crate, ever.
    pub fn established(&self) -> bool {
        false
    }

    /// Bind check shared by every verb: session >= 1, user
    /// present/well-formed, owner armed, exact session+user
    /// match. Every refusal changes nothing.
    fn check_binding(&self, session: u32, user: &str) -> Result<()> {
        if session == 0 {
            return Err(Error::BadSession(0));
        }
        check_user(user)?;
        match &self.owner {
            None => Err(Error::NotArmed),
            Some((armed_session, armed_user)) => {
                if *armed_session != session {
                    Err(Error::WrongSession {
                        armed: *armed_session,
                        named: session,
                    })
                } else if armed_user != user {
                    Err(Error::WrongUser)
                } else {
                    Ok(())
                }
            }
        }
    }

    /// Arm the clipboard for one session+user. First arm
    /// wins; re-arm by the same owner is idempotent ok;
    /// a different session or user is refused whole.
    pub fn arm(&mut self, session: u32, user: &str) -> Result<()> {
        self.calls += 1;
        if session == 0 {
            return Err(Error::BadSession(0));
        }
        check_user(user)?;
        match &self.owner {
            None => {
                self.owner = Some((session, user.to_string()));
                Ok(())
            }
            Some((armed_session, armed_user)) => {
                if *armed_session == session && armed_user == user {
                    Ok(())
                } else {
                    Err(Error::OwnerAlreadyArmed {
                        armed_session: *armed_session,
                    })
                }
            }
        }
    }

    /// Advertise formats only (no data). Replaces the set,
    /// increments generation, invalidates any outstanding
    /// ticket, drops recorded payloads. Refusals change
    /// nothing, generation included.
    pub fn advertise(
        &mut self,
        session: u32,
        user: &str,
        formats: &[Format],
    ) -> Result<u64> {
        self.calls += 1;
        self.check_binding(session, user)?;
        if formats.is_empty() {
            return Err(Error::EmptyAdvertisement);
        }
        if formats.len() > MAX_FORMATS {
            return Err(Error::TooManyFormats {
                named: formats.len(),
                cap: MAX_FORMATS,
            });
        }
        for (i, fmt) in formats.iter().enumerate() {
            if formats[..i].contains(fmt) {
                return Err(Error::DuplicateFormat(*fmt));
            }
        }
        self.formats = formats.to_vec();
        self.generation += 1;
        self.pending = None;
        self.rendered.clear();
        Ok(self.generation)
    }

    /// Advertise by wire tokens; unknown token refused whole
    /// (un-echoed) before any state change.
    pub fn advertise_tokens(
        &mut self,
        session: u32,
        user: &str,
        tokens: &[&str],
    ) -> Result<u64> {
        let mut formats = Vec::with_capacity(tokens.len());
        for t in tokens {
            formats.push(Format::from_token(t).ok_or(Error::UnknownFormat)?);
        }
        self.advertise(session, user, &formats)
    }

    /// Clear the advertised set. Generation increments,
    /// outstanding ticket invalidated, recorded payloads
    /// dropped; renders refused until re-advertise.
    pub fn clear(&mut self, session: u32, user: &str) -> Result<u64> {
        self.calls += 1;
        self.check_binding(session, user)?;
        self.formats.clear();
        self.generation += 1;
        self.pending = None;
        self.rendered.clear();
        Ok(self.generation)
    }

    /// Delayed-render request: one advertised format at the
    /// current generation, same session+user. Issues the one
    /// outstanding single-use ticket.
    pub fn request_render(
        &mut self,
        session: u32,
        user: &str,
        format: Format,
        generation: u64,
    ) -> Result<RenderTicket> {
        self.calls += 1;
        self.check_binding(session, user)?;
        if self.formats.is_empty() {
            return Err(Error::NothingAdvertised);
        }
        if generation != self.generation {
            return Err(Error::StaleGeneration {
                current: self.generation,
                named: generation,
            });
        }
        if !self.formats.contains(&format) {
            return Err(Error::FormatNotAdvertised(format));
        }
        if self.pending.is_some() {
            return Err(Error::RenderAlreadyPending);
        }
        self.next_ticket += 1;
        let ticket = RenderTicket {
            id: self.next_ticket,
            generation: self.generation,
            format,
        };
        self.pending = Some(ticket);
        Ok(ticket)
    }

    /// Owner supplies bytes for the outstanding ticket.
    /// Records the membrane payload; returns a copy. Empty
    /// or oversize bytes refused whole and consume the
    /// ticket. Wrong/used/invalidated ticket refused.
    pub fn supply_render(
        &mut self,
        session: u32,
        user: &str,
        ticket_id: u64,
        bytes: &[u8],
    ) -> Result<RenderedPayload> {
        self.calls += 1;
        self.check_binding(session, user)?;
        let ticket = match self.pending {
            Some(t) if t.id == ticket_id => t,
            _ => return Err(Error::NoSuchTicket),
        };
        // Ticket is consumed by any supply attempt that names
        // it, success or refusal: no retry on the same ticket.
        self.pending = None;
        if bytes.is_empty() {
            return Err(Error::EmptyPayload);
        }
        if bytes.len() > MAX_RENDER_BYTES {
            return Err(Error::OversizePayload {
                len: bytes.len(),
                cap: MAX_RENDER_BYTES,
            });
        }
        if ticket.format == Format::Hdrop && parse_file_list(bytes).is_err() {
            return Err(Error::BadFileList);
        }
        let payload = RenderedPayload {
            generation: ticket.generation,
            format: ticket.format,
            bytes: bytes.to_vec(),
        };
        self.rendered
            .retain(|p| !(p.format == payload.format && p.generation == payload.generation));
        self.rendered.push(payload.clone());
        Ok(payload)
    }

    /// Host-origin supply without a delayed-render ticket
    /// (host->guest write seam): the host advertised the
    /// format set and now supplies bytes for one advertised
    /// format at the current generation, for the guest
    /// agent to write into the real Windows clipboard.
    /// A ticket would be answered by the guest listener
    /// rendering the guest clipboard, so host supply must
    /// not ride one. Refused whole, nothing recorded:
    /// wrong binding, nothing advertised, stale
    /// generation, unadvertised format, a ticket already
    /// outstanding, empty/oversize bytes, bad CF_HDROP
    /// canonical list. Same recorded-payload shape as
    /// supply_render.
    pub fn host_supply(
        &mut self,
        session: u32,
        user: &str,
        format: Format,
        generation: u64,
        bytes: &[u8],
    ) -> Result<RenderedPayload> {
        self.calls += 1;
        self.check_binding(session, user)?;
        if self.formats.is_empty() {
            return Err(Error::NothingAdvertised);
        }
        if generation != self.generation {
            return Err(Error::StaleGeneration {
                current: self.generation,
                named: generation,
            });
        }
        if !self.formats.contains(&format) {
            return Err(Error::FormatNotAdvertised(format));
        }
        if self.pending.is_some() {
            return Err(Error::RenderAlreadyPending);
        }
        if bytes.is_empty() {
            return Err(Error::EmptyPayload);
        }
        if bytes.len() > MAX_RENDER_BYTES {
            return Err(Error::OversizePayload {
                len: bytes.len(),
                cap: MAX_RENDER_BYTES,
            });
        }
        if format == Format::Hdrop && parse_file_list(bytes).is_err() {
            return Err(Error::BadFileList);
        }
        let payload = RenderedPayload {
            generation: self.generation,
            format,
            bytes: bytes.to_vec(),
        };
        self.rendered
            .retain(|p| !(p.format == payload.format && p.generation == payload.generation));
        self.rendered.push(payload.clone());
        Ok(payload)
    }

    /// State summary text. Payload bytes are never rendered,
    /// only lengths; established is always false.
    pub fn render_state(&self) -> String {
        let mut s = String::new();
        match &self.owner {
            Some((session, user)) => {
                s.push_str(&format!("clipboard owner session={session} user={user}\n"))
            }
            None => s.push_str("clipboard owner none (not armed)\n"),
        }
        let fmts: Vec<&str> = self.formats.iter().map(|f| f.token()).collect();
        s.push_str(&format!(
            "clipboard generation={} formats={}\n",
            self.generation,
            if fmts.is_empty() {
                "none".to_string()
            } else {
                fmts.join(",")
            }
        ));
        for p in &self.rendered {
            s.push_str(&format!(
                "clipboard rendered format={} generation={} bytes={}\n",
                p.format.token(),
                p.generation,
                p.bytes.len()
            ));
        }
        s.push_str(
            "clipboard established=false (membrane records only; no real Wayland/X11/Windows clipboard touched, no guest agent, no PC/VM)\n",
        );
        s
    }

    // ---- Wire codec (svc85 seam shape, mirrors svc82-84) ----
    // Payload: version u32 LE = 1, then key=value lines.
    // Verbs and their exact key sets:
    //   arm:       verb, session, user
    //   advertise: verb, session, user, formats (comma tokens)
    //   clear:     verb, session, user
    //   request:   verb, session, user, format, generation
    //   supply:    verb, session, user, ticket, data-hex
    //   host-supply: verb, session, user, format,
    //                generation, data-hex (no ticket:
    //                host-origin bytes for guest write)
    // Unknown/duplicate/missing key, bad number, bad hex,
    // unknown verb/format, oversize, or non-UTF8 garbage is
    // refused un-echoed with no state change. Semantic
    // refusals return the same typed Error as the API above.
    // Reply text is render_state()-shaped lines plus the
    // verb result; payload bytes never appear in replies.

    pub fn apply_wire(&mut self, payload: &[u8]) -> Result<String> {
        let req = decode_wire_request(payload)?;
        match req.verb.as_str() {
            "arm" => {
                self.arm(req.session, &req.user)?;
                Ok(format!(
                    "clipboard verb=arm session={} user={}\n{}",
                    req.session,
                    req.user,
                    self.render_state()
                ))
            }
            "advertise" => {
                let tokens: Vec<&str> = req.formats.split(',').collect();
                let generation = self.advertise_tokens(req.session, &req.user, &tokens)?;
                Ok(format!(
                    "clipboard verb=advertise generation={generation}\n{}",
                    self.render_state()
                ))
            }
            "clear" => {
                let generation = self.clear(req.session, &req.user)?;
                Ok(format!(
                    "clipboard verb=clear generation={generation}\n{}",
                    self.render_state()
                ))
            }
            "request" => {
                let format =
                    Format::from_token(&req.format).ok_or(Error::UnknownFormat)?;
                let ticket = self.request_render(
                    req.session,
                    &req.user,
                    format,
                    req.generation,
                )?;
                Ok(format!(
                    "clipboard verb=request ticket={} format={} generation={}\n{}",
                    ticket.id,
                    ticket.format.token(),
                    ticket.generation,
                    self.render_state()
                ))
            }
            "supply" => {
                let bytes = decode_hex(&req.data_hex)?;
                let payload =
                    self.supply_render(req.session, &req.user, req.ticket, &bytes)?;
                Ok(format!(
                    "clipboard verb=supply format={} generation={} bytes={}\n{}",
                    payload.format.token(),
                    payload.generation,
                    payload.bytes.len(),
                    self.render_state()
                ))
            }
            "host-supply" => {
                let format =
                    Format::from_token(&req.format).ok_or(Error::UnknownFormat)?;
                let bytes = decode_hex(&req.data_hex)?;
                let payload = self.host_supply(
                    req.session,
                    &req.user,
                    format,
                    req.generation,
                    &bytes,
                )?;
                Ok(format!(
                    "clipboard verb=host-supply format={} generation={} bytes={}\n{}",
                    payload.format.token(),
                    payload.generation,
                    payload.bytes.len(),
                    self.render_state()
                ))
            }
            _ => Err(Error::Wire("unknown verb")),
        }
    }
}

/// One canonical file-list path: absolute only, carried
/// verbatim. Accepted shapes: POSIX `/...` (not `//`),
/// Windows drive `C:\\...` or `C:/...`, UNC
/// `\\\\server\\share\\...`. Relative paths, `.`/`..`
/// components, and control characters refuse whole: the
/// seat never guesses a root and never claims a
/// drive<->POSIX mapping (that is the shared-root seam).
fn valid_file_list_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_FILE_LIST_PATH_BYTES {
        return false;
    }
    if path.chars().any(|c| c.is_control()) {
        return false;
    }
    let bytes = path.as_bytes();
    let (rest, seps): (&str, &[char]) = if path.starts_with('/') {
        if path.starts_with("//") {
            return false;
        }
        (path, &['/'])
    } else if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        (&path[2..], &['\\', '/'])
    } else if path.starts_with("\\\\") {
        // UNC needs non-empty server and share components.
        let mut parts = path[2..].split(['\\', '/']);
        match (parts.next(), parts.next()) {
            (Some(server), Some(share))
                if !server.is_empty() && !share.is_empty() => {}
            _ => return false,
        }
        (path, &['\\', '/'])
    } else {
        return false;
    };
    !rest
        .split(|c| seps.contains(&c))
        .any(|part| part == "." || part == "..")
}

/// Parse the canonical CF_HDROP seat payload: UTF-8,
/// 1..=MAX_FILE_LIST_PATHS absolute paths, each terminated
/// by exactly one LF (including the last), no CR, no empty
/// line. Anything else is BadFileList, refused whole.
pub fn parse_file_list(bytes: &[u8]) -> Result<Vec<String>> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::BadFileList)?;
    if text.is_empty() || !text.ends_with('\n') || text.contains('\r') {
        return Err(Error::BadFileList);
    }
    let mut paths = Vec::new();
    for line in text[..text.len() - 1].split('\n') {
        if !valid_file_list_path(line) {
            return Err(Error::BadFileList);
        }
        paths.push(line.to_string());
        if paths.len() > MAX_FILE_LIST_PATHS {
            return Err(Error::BadFileList);
        }
    }
    Ok(paths)
}

/// Encode paths as the canonical CF_HDROP seat payload.
/// Same validation as parse_file_list; refused whole.
pub fn encode_file_list(paths: &[&str]) -> Result<Vec<u8>> {
    if paths.is_empty() || paths.len() > MAX_FILE_LIST_PATHS {
        return Err(Error::BadFileList);
    }
    let mut out = Vec::new();
    for path in paths {
        if !valid_file_list_path(path) {
            return Err(Error::BadFileList);
        }
        out.extend_from_slice(path.as_bytes());
        out.push(b'\n');
    }
    if out.len() > MAX_RENDER_BYTES {
        return Err(Error::BadFileList);
    }
    Ok(out)
}

/// Shared-root drive<->POSIX mapping (2026-12-23).
/// Relevance, plain: UE-V + NK arms + Wine Mono + fences,
/// one root/session/shell/profile -- file copy/paste
/// through the one seat clipboard so guest Windows apps
/// and host Linux apps feel like one machine under one
/// shared root. The seat payload stays verbatim (guest
/// drive/UNC form from the guest, POSIX form from an
/// unconfigured host); translation happens only at the
/// edges and only through an explicitly configured root
/// pair (guest drive/UNC prefix <-> host POSIX prefix).
/// No path is hardcoded. Only paths under the configured
/// root translate: outside-root, relative, dot-segment,
/// control, empty-component, trailing-dot/space,
/// Win32-invalid-character, or case-colliding paths
/// refuse whole with the exact reason, never guessed.
/// Guest prefix matching is ASCII case-insensitive
/// (Windows shape; non-ASCII must match byte-exact, no
/// Unicode case folding guessed); the remainder is
/// carried verbatim with separators converted. A single
/// trailing separator is preserved. Root config itself
/// is validated the same way, so a bad root can never
/// silently widen what translates.
pub const MAX_SHARED_ROOT_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapError {
    /// Root config malformed (not a guest drive/UNC prefix
    /// + host POSIX prefix, or ambiguous components).
    BadRoot,
    /// Path is well-formed but not under the configured
    /// root on its side; refused whole, never guessed.
    OutsideRoot,
    /// Path shape is ambiguous across the fence (relative,
    /// dot/empty component, control, trailing dot/space,
    /// Win32-invalid character, backslash in a POSIX
    /// component, or a case-colliding list entry).
    Ambiguous,
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapError::BadRoot => write!(
                f,
                "bad shared-root config refused: guest prefix must be a drive/UNC absolute prefix and host prefix a POSIX absolute prefix, no dot/empty/ambiguous components (fail closed)"
            ),
            MapError::OutsideRoot => write!(
                f,
                "path outside the configured shared root refused whole: only paths under the one shared root translate, no mapping guessed (fail closed)"
            ),
            MapError::Ambiguous => write!(
                f,
                "ambiguous path refused whole for shared-root translation: relative/dot/empty component, control, trailing dot/space, or case-colliding entry (fail closed)"
            ),
        }
    }
}

impl std::error::Error for MapError {}

/// One configured shared root. `guest` is normalized to
/// backslash separators with no trailing separator (drive
/// root `Z:\` keeps its separator); `host` has no trailing
/// `/` (host root `/` keeps it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedRoot {
    guest: String,
    host: String,
}

/// Component check shared by both sides: non-empty, not
/// `.`/`..`, no control, no trailing dot/space (Windows
/// strips those, so they are ambiguous across the fence),
/// no Win32-invalid `<>:"|?*`.
fn map_component_ok(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
}

/// Split a guest drive/UNC path into normalized components
/// (drive `Z:` or UNC `\\server\share` kept as the first
/// component text). None = ambiguous shape.
fn guest_components(path: &str) -> Option<Vec<String>> {
    if path.is_empty() || path.len() > MAX_FILE_LIST_PATH_BYTES {
        return None;
    }
    let bytes = path.as_bytes();
    let (head, rest) = if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        (format!("{}:", (bytes[0] as char).to_ascii_uppercase()), &path[3..])
    } else if path.starts_with("\\\\") {
        // UNC: server + share are part of the head so a
        // root can never split inside them.
        let mut it = path[2..].split(['\\', '/']);
        let server = it.next()?;
        let share = it.next()?;
        if !map_component_ok(server) || !map_component_ok(share) {
            return None;
        }
        let consumed = 2 + server.len() + 1 + share.len();
        let rest = if consumed == path.len() {
            ""
        } else if path.as_bytes()[consumed] == b'\\'
            || path.as_bytes()[consumed] == b'/'
        {
            &path[consumed + 1..]
        } else {
            return None;
        };
        (format!("\\\\{server}\\{share}"), rest)
    } else {
        return None;
    };
    let mut comps = vec![head];
    if !rest.is_empty() {
        // One trailing separator is preserved by callers;
        // here it yields a final empty piece, dropped.
        let body = rest.strip_suffix(['\\', '/']).unwrap_or(rest);
        if body.is_empty() {
            return None; // doubled trailing separator
        }
        for part in body.split(['\\', '/']) {
            if !map_component_ok(part) {
                return None;
            }
            comps.push(part.to_string());
        }
    }
    Some(comps)
}

/// Split a host POSIX path into components. Backslash in a
/// component is ambiguous (separator on the guest side).
fn host_components(path: &str) -> Option<Vec<String>> {
    if path.is_empty()
        || path.len() > MAX_FILE_LIST_PATH_BYTES
        || !path.starts_with('/')
        || path.starts_with("//")
    {
        return None;
    }
    let rest = &path[1..];
    let mut comps = Vec::new();
    if !rest.is_empty() {
        let body = rest.strip_suffix('/').unwrap_or(rest);
        if body.is_empty() {
            return None;
        }
        for part in body.split('/') {
            if !map_component_ok(part) || part.contains('\\') {
                return None;
            }
            comps.push(part.to_string());
        }
    }
    Some(comps)
}

fn ascii_fold(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c })
        .collect()
}

impl SharedRoot {
    /// Validate + normalize an explicit root pair. Nothing
    /// is defaulted and no machine path is hardcoded.
    pub fn new(guest: &str, host: &str) -> std::result::Result<Self, MapError> {
        if guest.len() > MAX_SHARED_ROOT_BYTES
            || host.len() > MAX_SHARED_ROOT_BYTES
            || guest.ends_with(['\\', '/']) && guest.len() > 3
            || host.ends_with('/') && host.len() > 1
        {
            return Err(MapError::BadRoot);
        }
        let g = guest_components(guest).ok_or(MapError::BadRoot)?;
        let h = host_components(host).ok_or(MapError::BadRoot)?;
        let guest_norm = if g.len() == 1 && g[0].len() == 2 {
            format!("{}\\", g[0]) // drive root Z:\
        } else {
            g.join("\\")
        };
        let host_norm = if h.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", h.join("/"))
        };
        Ok(SharedRoot {
            guest: guest_norm,
            host: host_norm,
        })
    }

    pub fn guest_prefix(&self) -> &str {
        &self.guest
    }

    pub fn host_prefix(&self) -> &str {
        &self.host
    }

    /// Guest drive/UNC path under the guest root -> host
    /// POSIX path under the host root.
    pub fn guest_to_host(&self, path: &str) -> std::result::Result<String, MapError> {
        let root = guest_components(&self.guest).ok_or(MapError::BadRoot)?;
        let comps = guest_components(path).ok_or(MapError::Ambiguous)?;
        if comps.len() < root.len()
            || !root
                .iter()
                .zip(&comps)
                .all(|(r, c)| ascii_fold(r) == ascii_fold(c))
        {
            return Err(MapError::OutsideRoot);
        }
        let mut out = self.host.clone();
        for part in &comps[root.len()..] {
            if !out.ends_with('/') {
                out.push('/');
            }
            out.push_str(part);
        }
        if path.ends_with(['\\', '/']) && comps.len() > root.len() {
            out.push('/');
        }
        if out.len() > MAX_FILE_LIST_PATH_BYTES {
            return Err(MapError::Ambiguous);
        }
        Ok(out)
    }

    /// Host POSIX path under the host root -> guest
    /// drive/UNC path under the guest root. Host prefix
    /// matching is byte-exact (POSIX is case-sensitive).
    pub fn host_to_guest(&self, path: &str) -> std::result::Result<String, MapError> {
        let root = host_components(&self.host).ok_or(MapError::BadRoot)?;
        let comps = host_components(path).ok_or(MapError::Ambiguous)?;
        if comps.len() < root.len() || comps[..root.len()] != root[..] {
            return Err(MapError::OutsideRoot);
        }
        let mut out = self.guest.clone();
        for part in &comps[root.len()..] {
            if !out.ends_with('\\') {
                out.push('\\');
            }
            out.push_str(part);
        }
        if path.ends_with('/') && comps.len() > root.len() {
            out.push('\\');
        }
        if out.len() > MAX_FILE_LIST_PATH_BYTES {
            return Err(MapError::Ambiguous);
        }
        Ok(out)
    }

    /// Canonical seat file list of guest paths -> canonical
    /// list of host POSIX paths. Refused whole on the
    /// first outside/ambiguous path or on two entries
    /// whose host forms collide under ASCII case folding
    /// (one guest file, two host names: never guessed).
    pub fn guest_list_to_host_list(
        &self,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, MapError> {
        let paths = parse_file_list(bytes).map_err(|_| MapError::Ambiguous)?;
        let mut out: Vec<String> = Vec::with_capacity(paths.len());
        for p in &paths {
            out.push(self.guest_to_host(p)?);
        }
        check_case_collisions(&out)?;
        let refs: Vec<&str> = out.iter().map(|p| p.as_str()).collect();
        encode_file_list(&refs).map_err(|_| MapError::Ambiguous)
    }

    /// Canonical seat file list of host POSIX paths ->
    /// canonical list of guest paths, same refuse-whole
    /// rules (case collision judged on the guest forms).
    pub fn host_list_to_guest_list(
        &self,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, MapError> {
        let paths = parse_file_list(bytes).map_err(|_| MapError::Ambiguous)?;
        let mut out: Vec<String> = Vec::with_capacity(paths.len());
        for p in &paths {
            out.push(self.host_to_guest(p)?);
        }
        check_case_collisions(&out)?;
        let refs: Vec<&str> = out.iter().map(|p| p.as_str()).collect();
        encode_file_list(&refs).map_err(|_| MapError::Ambiguous)
    }
}

/// Two distinct paths that differ only by ASCII case
/// collide across the fence (one guest file, two host
/// names, or the reverse): refused whole, never guessed.
/// Exact duplicates are not a collision.
pub fn check_case_collisions(paths: &[String]) -> std::result::Result<(), MapError> {
    for i in 0..paths.len() {
        for j in i + 1..paths.len() {
            if paths[i] != paths[j]
                && ascii_fold(&paths[i]) == ascii_fold(&paths[j])
            {
                return Err(MapError::Ambiguous);
            }
        }
    }
    Ok(())
}

struct WireRequest {
    verb: String,
    session: u32,
    user: String,
    formats: String,
    format: String,
    generation: u64,
    ticket: u64,
    data_hex: String,
}

fn decode_wire_request(payload: &[u8]) -> Result<WireRequest> {
    if payload.len() < 5 || payload.len() > WIRE_MAX {
        return Err(Error::Wire("bad length"));
    }
    if u32::from_le_bytes(payload[..4].try_into().unwrap()) != WIRE_VERSION {
        return Err(Error::Wire("bad version"));
    }
    let text = std::str::from_utf8(&payload[4..])
        .map_err(|_| Error::Wire("payload not utf8"))?;
    let mut get: std::collections::HashMap<&str, &str> = Default::default();
    for line in text.lines() {
        let (k, v) = line
            .split_once('=')
            .ok_or(Error::Wire("line without key=value"))?;
        const KEYS: [&str; 8] = [
            "verb", "session", "user", "formats", "format", "generation",
            "ticket", "data-hex",
        ];
        if !KEYS.contains(&k) {
            return Err(Error::Wire("unknown key"));
        }
        if get.insert(k, v).is_some() {
            return Err(Error::Wire("duplicate key"));
        }
    }
    let verb = get.get("verb").ok_or(Error::Wire("missing key"))?;
    // Exact key set per verb: no missing, no extras.
    let want: &[&str] = match *verb {
        "arm" | "clear" => &["verb", "session", "user"],
        "advertise" => &["verb", "session", "user", "formats"],
        "request" => &["verb", "session", "user", "format", "generation"],
        "supply" => &["verb", "session", "user", "ticket", "data-hex"],
        "host-supply" => &[
            "verb", "session", "user", "format", "generation", "data-hex",
        ],
        _ => return Err(Error::Wire("unknown verb")),
    };
    if get.len() != want.len() || !want.iter().all(|k| get.contains_key(k)) {
        return Err(Error::Wire("missing or extra key"));
    }
    let num32 = |k: &str| {
        get[k]
            .parse::<u32>()
            .map_err(|_| Error::Wire("bad number"))
    };
    let num64 = |k: &str| {
        get[k]
            .parse::<u64>()
            .map_err(|_| Error::Wire("bad number"))
    };
    Ok(WireRequest {
        verb: verb.to_string(),
        session: num32("session")?,
        user: get["user"].to_string(),
        formats: get.get("formats").copied().unwrap_or("").to_string(),
        format: get.get("format").copied().unwrap_or("").to_string(),
        generation: if get.contains_key("generation") {
            num64("generation")?
        } else {
            0
        },
        ticket: if get.contains_key("ticket") {
            num64("ticket")?
        } else {
            0
        },
        data_hex: get.get("data-hex").copied().unwrap_or("").to_string(),
    })
}

fn decode_hex(s: &str) -> Result<Vec<u8>> {
    if s.len() % 2 != 0 || s.len() / 2 > MAX_RENDER_BYTES {
        return Err(Error::Wire("bad data-hex length"));
    }
    let nibble = |c: u8| -> Result<u8> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(Error::Wire("bad data-hex digit")),
        }
    };
    let raw = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in raw.chunks_exact(2) {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Ok(out)
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Build a wire request. None = fail closed, no wire (newline
/// injection in a field, or over the wire cap).
pub fn encode_wire_request(
    verb: &str,
    session: u32,
    user: &str,
    extra: &[(&str, &str)],
) -> Option<Vec<u8>> {
    if verb.contains(['\n', '\r', '=']) || user.contains(['\n', '\r']) {
        return None;
    }
    let mut text = format!("verb={verb}\nsession={session}\nuser={user}\n");
    for (k, v) in extra {
        if k.contains(['\n', '\r', '=']) || v.contains(['\n', '\r']) {
            return None;
        }
        text.push_str(&format!("{k}={v}\n"));
    }
    if text.len() + 4 > WIRE_MAX {
        return None;
    }
    let mut out = WIRE_VERSION.to_le_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    Some(out)
}

/// Hex for a supply request's data-hex field.
pub fn supply_data_hex(bytes: &[u8]) -> String {
    encode_hex(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn armed() -> SeatClipboard {
        let mut c = SeatClipboard::new();
        c.arm(1, "mikal").unwrap();
        c
    }

    fn utf16le(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    #[test]
    fn format_ids_names_tokens_exact() {
        assert_eq!(Format::Text.id(), Some(1));
        assert_eq!(Format::Dib.id(), Some(8));
        assert_eq!(Format::UnicodeText.id(), Some(13));
        assert_eq!(Format::Hdrop.id(), Some(15));
        assert_eq!(Format::Png.id(), None);
        assert_eq!(Format::Png.name(), "PNG");
        assert_eq!(Format::FileContents.name(), "FileContents");
        assert_eq!(Format::from_id(13), Some(Format::UnicodeText));
        assert_eq!(Format::from_id(15), Some(Format::Hdrop));
        assert_eq!(Format::from_id(9999), None);
        assert_eq!(Format::from_token("cf-hdrop"), Some(Format::Hdrop));
        assert_eq!(Format::from_token("png"), Some(Format::Png));
        assert_eq!(Format::from_token("text/html"), None);
    }

    #[test]
    fn arm_first_wins_rearm_same_ok() {
        let mut c = SeatClipboard::new();
        assert_eq!(c.owner(), None);
        c.arm(1, "mikal").unwrap();
        assert_eq!(c.owner(), Some((1, "mikal")));
        c.arm(1, "mikal").unwrap(); // idempotent re-arm
        assert_eq!(c.generation(), 0);
    }

    #[test]
    fn arm_refusals_session_zero_empty_user() {
        let mut c = SeatClipboard::new();
        assert_eq!(c.arm(0, "mikal"), Err(Error::BadSession(0)));
        assert_eq!(c.arm(1, ""), Err(Error::MissingUser));
        assert_eq!(c.arm(1, " mikal"), Err(Error::BadUser));
        assert_eq!(c.owner(), None);
    }

    #[test]
    fn arm_different_owner_refused_unchanged() {
        let mut c = armed();
        assert_eq!(
            c.arm(2, "mikal"),
            Err(Error::OwnerAlreadyArmed { armed_session: 1 })
        );
        assert_eq!(
            c.arm(1, "someone-else"),
            Err(Error::OwnerAlreadyArmed { armed_session: 1 })
        );
        assert_eq!(c.owner(), Some((1, "mikal")));
    }

    #[test]
    fn verbs_before_arm_refused() {
        let mut c = SeatClipboard::new();
        assert_eq!(
            c.advertise(1, "mikal", &[Format::UnicodeText]),
            Err(Error::NotArmed)
        );
        assert_eq!(c.clear(1, "mikal"), Err(Error::NotArmed));
        assert_eq!(
            c.request_render(1, "mikal", Format::UnicodeText, 0),
            Err(Error::NotArmed)
        );
        assert_eq!(c.supply_render(1, "mikal", 1, b"x"), Err(Error::NotArmed));
        assert_eq!(c.generation(), 0);
    }

    #[test]
    fn advertise_happy_generation_increments() {
        let mut c = armed();
        let g = c
            .advertise(1, "mikal", &[Format::UnicodeText, Format::Hdrop])
            .unwrap();
        assert_eq!(g, 1);
        assert_eq!(c.formats(), [Format::UnicodeText, Format::Hdrop]);
        let g = c.advertise(1, "mikal", &[Format::Png]).unwrap();
        assert_eq!(g, 2);
        assert_eq!(c.formats(), [Format::Png]);
    }

    #[test]
    fn advertise_refusals_leave_state_unchanged() {
        let mut c = armed();
        c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        assert_eq!(
            c.advertise(1, "mikal", &[]),
            Err(Error::EmptyAdvertisement)
        );
        assert_eq!(
            c.advertise(1, "mikal", &[Format::Hdrop, Format::Hdrop]),
            Err(Error::DuplicateFormat(Format::Hdrop))
        );
        assert_eq!(
            c.advertise_tokens(1, "mikal", &["cf-unicodetext", "text/html"]),
            Err(Error::UnknownFormat)
        );
        let many = [Format::Text; MAX_FORMATS + 1];
        assert_eq!(
            c.advertise(1, "mikal", &many),
            Err(Error::TooManyFormats {
                named: MAX_FORMATS + 1,
                cap: MAX_FORMATS
            })
        );
        assert_eq!(c.generation(), 1);
        assert_eq!(c.formats(), [Format::UnicodeText]);
    }

    #[test]
    fn delayed_render_text_happy_path() {
        let mut c = armed();
        let g = c
            .advertise(1, "mikal", &[Format::UnicodeText, Format::Hdrop])
            .unwrap();
        // No data recorded until render is requested+supplied.
        assert_eq!(c.rendered(Format::UnicodeText), None);
        let ticket = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        assert_eq!(ticket.generation, g);
        let bytes = utf16le("hello clipboard");
        let payload = c.supply_render(1, "mikal", ticket.id, &bytes).unwrap();
        assert_eq!(payload.format, Format::UnicodeText);
        assert_eq!(payload.bytes, bytes);
        assert_eq!(
            c.rendered(Format::UnicodeText).map(|p| p.bytes.clone()),
            Some(bytes)
        );
    }

    #[test]
    fn delayed_render_hdrop_file_list_shaped() {
        let mut c = armed();
        let g = c.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        let ticket = c.request_render(1, "mikal", Format::Hdrop, g).unwrap();
        // Canonical seat form: UTF-8 absolute guest paths
        // verbatim, one per LF-terminated line. Raw
        // DROPFILES bytes never cross the seat.
        let bytes = encode_file_list(&[
            r"C:\Users\mikal\a.txt",
            r"C:\Users\mikal\b.png",
        ])
        .unwrap();
        assert_eq!(
            bytes,
            b"C:\\Users\\mikal\\a.txt\nC:\\Users\\mikal\\b.png\n"
        );
        let payload = c.supply_render(1, "mikal", ticket.id, &bytes).unwrap();
        assert_eq!(payload.format, Format::Hdrop);
        assert_eq!(
            parse_file_list(&payload.bytes).unwrap(),
            [r"C:\Users\mikal\a.txt", r"C:\Users\mikal\b.png"]
        );
    }

    #[test]
    fn file_list_canonical_shapes_and_refusals() {
        // Accepted verbatim shapes: POSIX, drive, UNC.
        for ok in [
            "/home/mikal/a b.txt",
            "/a",
            r"C:\a.txt",
            "D:/a/b.txt",
            r"\\server\share\a.txt",
        ] {
            let bytes = encode_file_list(&[ok]).unwrap();
            assert_eq!(parse_file_list(&bytes).unwrap(), [ok]);
        }
        // Refused whole: relative, dot components, CR,
        // missing final LF, empty line, control, bad UTF-8,
        // drive-relative, bare UNC server, POSIX //.
        for bad in [
            &b"relative/a.txt\n"[..],
            b"/home/../etc/passwd\n",
            b"/home/./a\n",
            b"/a\r\n",
            b"/a",
            b"/a\n\n/b\n",
            b"/a\x01b\n",
            b"\xff\xfe\n",
            b"C:a.txt\n",
            b"\\\\server\n",
            b"//server/share\n",
            b"\n",
        ] {
            assert_eq!(parse_file_list(bad), Err(Error::BadFileList));
        }
        assert_eq!(encode_file_list(&[]), Err(Error::BadFileList));
        let many: Vec<&str> = vec!["/a"; MAX_FILE_LIST_PATHS + 1];
        assert_eq!(encode_file_list(&many), Err(Error::BadFileList));
        // Bad supply refuses semantic, ticket consumed,
        // nothing recorded; re-request + good supply lands.
        let mut c = armed();
        let g = c.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        let t = c.request_render(1, "mikal", Format::Hdrop, g).unwrap();
        assert_eq!(
            c.supply_render(1, "mikal", t.id, b"relative.txt\n"),
            Err(Error::BadFileList)
        );
        assert_eq!(
            c.supply_render(1, "mikal", t.id, b"/a.txt\n"),
            Err(Error::NoSuchTicket)
        );
        assert_eq!(c.rendered(Format::Hdrop), None);
        let t = c.request_render(1, "mikal", Format::Hdrop, g).unwrap();
        assert!(c.supply_render(1, "mikal", t.id, b"/a.txt\n").is_ok());
        assert!(!c.established());
    }

    #[test]
    fn render_before_advertisement_refused() {
        let mut c = armed();
        assert_eq!(
            c.request_render(1, "mikal", Format::UnicodeText, 0),
            Err(Error::NothingAdvertised)
        );
    }

    #[test]
    fn stale_generation_and_unadvertised_refused() {
        let mut c = armed();
        c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let g2 = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        assert_eq!(
            c.request_render(1, "mikal", Format::UnicodeText, g2 - 1),
            Err(Error::StaleGeneration {
                current: g2,
                named: g2 - 1
            })
        );
        assert_eq!(
            c.request_render(1, "mikal", Format::Hdrop, g2),
            Err(Error::FormatNotAdvertised(Format::Hdrop))
        );
    }

    #[test]
    fn oversize_and_empty_supply_refused_ticket_consumed() {
        let mut c = armed();
        let g = c.advertise(1, "mikal", &[Format::Dib]).unwrap();
        let ticket = c.request_render(1, "mikal", Format::Dib, g).unwrap();
        let big = vec![0u8; MAX_RENDER_BYTES + 1];
        assert_eq!(
            c.supply_render(1, "mikal", ticket.id, &big),
            Err(Error::OversizePayload {
                len: MAX_RENDER_BYTES + 1,
                cap: MAX_RENDER_BYTES
            })
        );
        // Ticket consumed: same id cannot be retried.
        assert_eq!(
            c.supply_render(1, "mikal", ticket.id, b"x"),
            Err(Error::NoSuchTicket)
        );
        assert_eq!(c.rendered(Format::Dib), None);
        // Re-request, empty supply also refused + consumed.
        let ticket = c.request_render(1, "mikal", Format::Dib, g).unwrap();
        assert_eq!(
            c.supply_render(1, "mikal", ticket.id, &[]),
            Err(Error::EmptyPayload)
        );
        assert_eq!(
            c.supply_render(1, "mikal", ticket.id, b"x"),
            Err(Error::NoSuchTicket)
        );
        // Exactly at cap is accepted.
        let ticket = c.request_render(1, "mikal", Format::Dib, g).unwrap();
        let at_cap = vec![7u8; MAX_RENDER_BYTES];
        assert!(c.supply_render(1, "mikal", ticket.id, &at_cap).is_ok());
    }

    #[test]
    fn clear_increments_generation_render_refused_until_readvertise() {
        let mut c = armed();
        let g = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let ticket = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        c.supply_render(1, "mikal", ticket.id, &utf16le("x"))
            .unwrap();
        let g2 = c.clear(1, "mikal").unwrap();
        assert_eq!(g2, g + 1);
        assert!(c.formats().is_empty());
        assert_eq!(c.rendered(Format::UnicodeText), None);
        assert_eq!(
            c.request_render(1, "mikal", Format::UnicodeText, g2),
            Err(Error::NothingAdvertised)
        );
        let g3 = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        assert_eq!(g3, g2 + 1);
        assert!(c
            .request_render(1, "mikal", Format::UnicodeText, g3)
            .is_ok());
    }

    #[test]
    fn wrong_session_user_refused_every_verb_unchanged() {
        let mut c = armed();
        let g = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let ticket = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        assert_eq!(
            c.advertise(2, "mikal", &[Format::Hdrop]),
            Err(Error::WrongSession { armed: 1, named: 2 })
        );
        assert_eq!(
            c.advertise(1, "someone-else", &[Format::Hdrop]),
            Err(Error::WrongUser)
        );
        assert_eq!(c.clear(2, "mikal"), Err(Error::WrongSession { armed: 1, named: 2 }));
        assert_eq!(c.clear(1, "someone-else"), Err(Error::WrongUser));
        assert_eq!(
            c.request_render(2, "mikal", Format::UnicodeText, g),
            Err(Error::WrongSession { armed: 1, named: 2 })
        );
        assert_eq!(
            c.supply_render(1, "someone-else", ticket.id, b"x"),
            Err(Error::WrongUser)
        );
        assert_eq!(
            c.advertise(0, "mikal", &[Format::Hdrop]),
            Err(Error::BadSession(0))
        );
        assert_eq!(
            c.advertise(1, "", &[Format::Hdrop]),
            Err(Error::MissingUser)
        );
        // Nothing moved; the real ticket still supplies.
        assert_eq!(c.generation(), g);
        assert_eq!(c.formats(), [Format::UnicodeText]);
        assert!(c
            .supply_render(1, "mikal", ticket.id, &utf16le("ok"))
            .is_ok());
    }

    #[test]
    fn one_outstanding_ticket_and_no_reuse() {
        let mut c = armed();
        let g = c
            .advertise(1, "mikal", &[Format::UnicodeText, Format::Hdrop])
            .unwrap();
        let ticket = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        assert_eq!(
            c.request_render(1, "mikal", Format::Hdrop, g),
            Err(Error::RenderAlreadyPending)
        );
        assert_eq!(
            c.supply_render(1, "mikal", ticket.id + 99, b"x"),
            Err(Error::NoSuchTicket)
        );
        c.supply_render(1, "mikal", ticket.id, &utf16le("x"))
            .unwrap();
        assert_eq!(
            c.supply_render(1, "mikal", ticket.id, b"x"),
            Err(Error::NoSuchTicket)
        );
    }

    #[test]
    fn readvertise_invalidates_ticket_and_drops_payloads() {
        let mut c = armed();
        let g = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let ticket = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        c.supply_render(1, "mikal", ticket.id, &utf16le("old"))
            .unwrap();
        let g2 = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        assert_eq!(c.rendered(Format::UnicodeText), None);
        // Pending-ticket invalidation: request, re-advertise,
        // old ticket id is dead.
        let ticket2 = c
            .request_render(1, "mikal", Format::UnicodeText, g2)
            .unwrap();
        c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        assert_eq!(
            c.supply_render(1, "mikal", ticket2.id, &utf16le("late")),
            Err(Error::NoSuchTicket)
        );
    }

    #[test]
    fn wire_round_trip_all_verbs() {
        let mut c = SeatClipboard::new();
        let reply = c
            .apply_wire(&encode_wire_request("arm", 1, "mikal", &[]).unwrap())
            .unwrap();
        assert!(reply.contains("verb=arm"));
        assert!(reply.contains("established=false"));
        let reply = c
            .apply_wire(
                &encode_wire_request(
                    "advertise",
                    1,
                    "mikal",
                    &[("formats", "cf-unicodetext,cf-hdrop")],
                )
                .unwrap(),
            )
            .unwrap();
        assert!(reply.contains("generation=1"));
        let reply = c
            .apply_wire(
                &encode_wire_request(
                    "request",
                    1,
                    "mikal",
                    &[("format", "cf-unicodetext"), ("generation", "1")],
                )
                .unwrap(),
            )
            .unwrap();
        assert!(reply.contains("ticket=1"));
        let hex = supply_data_hex(&utf16le("wire text"));
        let reply = c
            .apply_wire(
                &encode_wire_request(
                    "supply",
                    1,
                    "mikal",
                    &[("ticket", "1"), ("data-hex", &hex)],
                )
                .unwrap(),
            )
            .unwrap();
        assert!(reply.contains("verb=supply"));
        // Payload bytes never appear in replies.
        assert!(!reply.contains(&hex));
        assert!(c.rendered(Format::UnicodeText).is_some());
        let reply = c
            .apply_wire(&encode_wire_request("clear", 1, "mikal", &[]).unwrap())
            .unwrap();
        assert!(reply.contains("generation=2"));
        assert_eq!(c.rendered(Format::UnicodeText), None);
    }

    #[test]
    fn wire_malformed_refused_unechoed_unchanged() {
        let mut c = armed();
        c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let gen_before = c.generation();
        let cases: Vec<Vec<u8>> = vec![
            b"garbage".to_vec(),
            vec![1, 0, 0, 0], // version only, no lines
            {
                let mut v = 99u32.to_le_bytes().to_vec();
                v.extend_from_slice(b"verb=arm\nsession=1\nuser=mikal\n");
                v
            },
            {
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(b"plaintext garbage no equals\n");
                v
            },
            {
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(b"verb=arm\nsession=1\nuser=mikal\nsecret=hunter2\n");
                v
            },
            {
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(b"verb=arm\nverb=arm\nsession=1\nuser=mikal\n");
                v
            },
            {
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(b"verb=explode\nsession=1\nuser=mikal\n");
                v
            },
            {
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(b"verb=arm\nsession=one\nuser=mikal\n");
                v
            },
            {
                // Extra key for the verb.
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(b"verb=clear\nsession=1\nuser=mikal\nformats=png\n");
                v
            },
            {
                // Bad hex digit.
                let mut v = WIRE_VERSION.to_le_bytes().to_vec();
                v.extend_from_slice(
                    b"verb=supply\nsession=1\nuser=mikal\nticket=1\ndata-hex=zz\n",
                );
                v
            },
            vec![0xFF; WIRE_MAX + 1], // oversize
        ];
        for case in &cases {
            let err = c.apply_wire(case).unwrap_err();
            let msg = err.to_string();
            assert!(!msg.contains("hunter2"), "echoed input: {msg}");
            assert!(!msg.contains("garbage"), "echoed input: {msg}");
            assert!(!msg.contains("explode"), "echoed input: {msg}");
        }
        assert_eq!(c.generation(), gen_before);
        assert_eq!(c.formats(), [Format::UnicodeText]);
        assert_eq!(c.owner(), Some((1, "mikal")));
    }

    #[test]
    fn wire_semantic_refusals_same_typed_errors() {
        let mut c = armed();
        // Unknown format token on the wire.
        let err = c
            .apply_wire(
                &encode_wire_request(
                    "advertise",
                    1,
                    "mikal",
                    &[("formats", "cf-unicodetext,text/html")],
                )
                .unwrap(),
            )
            .unwrap_err();
        assert_eq!(err, Error::UnknownFormat);
        assert_eq!(c.generation(), 0);
        // Session 0 on the wire.
        let err = c
            .apply_wire(&encode_wire_request("clear", 0, "mikal", &[]).unwrap())
            .unwrap_err();
        assert_eq!(err, Error::BadSession(0));
        // Encode-side injection refused, no wire produced.
        assert_eq!(encode_wire_request("arm", 1, "mikal\nverb=clear", &[]), None);
    }

    #[test]
    fn shared_root_drive_and_unc_both_directions() {
        let root = SharedRoot::new(r"Z:\share", "/srv/share").unwrap();
        assert_eq!(root.guest_prefix(), r"Z:\share");
        assert_eq!(root.host_prefix(), "/srv/share");
        // Root itself, nested, mixed separators, guest
        // prefix case-insensitive, remainder verbatim,
        // trailing separator preserved below the root.
        assert_eq!(root.guest_to_host(r"Z:\share").unwrap(), "/srv/share");
        assert_eq!(
            root.guest_to_host(r"z:\SHARE\Docs\a b.txt").unwrap(),
            "/srv/share/Docs/a b.txt"
        );
        assert_eq!(
            root.guest_to_host("Z:/share/dir/").unwrap(),
            "/srv/share/dir/"
        );
        assert_eq!(
            root.host_to_guest("/srv/share/Docs/a b.txt").unwrap(),
            r"Z:\share\Docs\a b.txt"
        );
        assert_eq!(root.host_to_guest("/srv/share").unwrap(), r"Z:\share");
        assert_eq!(
            root.host_to_guest("/srv/share/dir/").unwrap(),
            "Z:\\share\\dir\\"
        );
        // UNC guest root, server/share case-insensitive.
        let unc = SharedRoot::new(r"\\fileserver\team\root", "/mnt/team").unwrap();
        assert_eq!(
            unc.guest_to_host(r"\\FILESERVER\TEAM\root\x.txt").unwrap(),
            "/mnt/team/x.txt"
        );
        assert_eq!(
            unc.host_to_guest("/mnt/team/x.txt").unwrap(),
            r"\\fileserver\team\root\x.txt"
        );
        // Drive-root and host-root edges.
        let drive = SharedRoot::new("Z:\\", "/srv").unwrap();
        assert_eq!(drive.guest_to_host(r"Z:\a.txt").unwrap(), "/srv/a.txt");
        assert_eq!(drive.host_to_guest("/srv").unwrap(), "Z:\\");
        // Round-trip is identity on the guest form.
        let p = r"Z:\share\café #1.txt";
        assert_eq!(
            root.host_to_guest(&root.guest_to_host(p).unwrap()).unwrap(),
            p
        );
    }

    #[test]
    fn shared_root_refusals_exact() {
        let root = SharedRoot::new(r"Z:\share", "/srv/share").unwrap();
        // Outside root: sibling prefix, other drive, UNC
        // not under a drive root, host sibling/other tree.
        for p in [r"Z:\share2\a.txt", r"C:\share\a.txt", r"\\srv\share\a.txt"] {
            assert_eq!(root.guest_to_host(p), Err(MapError::OutsideRoot), "{p}");
        }
        for p in ["/srv/share2/a.txt", "/home/mikal/a.txt", "/srv"] {
            assert_eq!(root.host_to_guest(p), Err(MapError::OutsideRoot), "{p}");
        }
        // Ambiguous: relative, dot components, empty
        // component, control, trailing dot/space,
        // Win32-invalid char, backslash in POSIX part,
        // POSIX path offered as guest and vice versa.
        for p in [
            r"share\a.txt",
            r"Z:\share\..\secret",
            r"Z:\share\.\a.txt",
            "Z:\\share\\\\a.txt",
            "Z:\\share\\a\x01.txt",
            r"Z:\share\a.txt ",
            r"Z:\share\a|b.txt",
            "/srv/share/a.txt",
        ] {
            assert_eq!(root.guest_to_host(p), Err(MapError::Ambiguous), "{p:?}");
        }
        for p in [
            "srv/share/a.txt",
            "/srv/share/../secret",
            "/srv//share/a.txt",
            "/srv/share/a\\b.txt",
            "/srv/share/a.txt.",
            r"Z:\share\a.txt",
        ] {
            assert_eq!(root.host_to_guest(p), Err(MapError::Ambiguous), "{p:?}");
        }
        // Bad root config refused, never widened.
        for (g, h) in [
            (r"share", "/srv/share"),
            (r"Z:\share", "srv/share"),
            (r"Z:\share\", "/srv/share"),
            (r"Z:\share", "/srv/share/"),
            (r"Z:\..\share", "/srv/share"),
            (r"\\server", "/srv/share"),
            ("", "/srv/share"),
            (r"Z:\share", ""),
        ] {
            assert_eq!(SharedRoot::new(g, h), Err(MapError::BadRoot), "{g} {h}");
        }
        // Exact reason text, no path echoed.
        let e = root.guest_to_host(r"C:\secret\a.txt").unwrap_err();
        assert!(e.to_string().contains("outside the configured shared root"));
        assert!(!e.to_string().contains("secret"));
    }

    #[test]
    fn shared_root_list_translation_and_case_collision() {
        let root = SharedRoot::new(r"Z:\share", "/srv/share").unwrap();
        let guest = encode_file_list(&[r"Z:\share\a.txt", r"Z:\share\B\c.txt"]).unwrap();
        let host = root.guest_list_to_host_list(&guest).unwrap();
        assert_eq!(host, b"/srv/share/a.txt\n/srv/share/B/c.txt\n");
        assert_eq!(root.host_list_to_guest_list(&host).unwrap(), guest);
        // One outside entry refuses the whole list.
        let mixed = encode_file_list(&[r"Z:\share\a.txt", r"C:\a.txt"]).unwrap();
        assert_eq!(
            root.guest_list_to_host_list(&mixed),
            Err(MapError::OutsideRoot)
        );
        // Case-colliding entries refuse whole both ways:
        // one guest file must not become two host names,
        // two host files must not become one guest name.
        let collide_g =
            encode_file_list(&[r"Z:\share\A.txt", r"Z:\share\a.txt"]).unwrap();
        assert_eq!(
            root.guest_list_to_host_list(&collide_g),
            Err(MapError::Ambiguous)
        );
        let collide_h =
            encode_file_list(&["/srv/share/A.txt", "/srv/share/a.txt"]).unwrap();
        assert_eq!(
            root.host_list_to_guest_list(&collide_h),
            Err(MapError::Ambiguous)
        );
        // Exact duplicates are not a collision.
        let dup = encode_file_list(&[r"Z:\share\a.txt", r"Z:\share\a.txt"]).unwrap();
        assert!(root.guest_list_to_host_list(&dup).is_ok());
    }

    #[test]
    fn host_supply_no_ticket_refusals_exact() {
        let mut c = armed();
        // Nothing advertised yet.
        assert_eq!(
            c.host_supply(1, "mikal", Format::UnicodeText, 0, b"x"),
            Err(Error::NothingAdvertised)
        );
        let g = c
            .advertise(1, "mikal", &[Format::UnicodeText, Format::Hdrop])
            .unwrap();
        // Stale, unadvertised, empty, bad file list: whole
        // refusal, nothing recorded, no ticket involved.
        assert_eq!(
            c.host_supply(1, "mikal", Format::UnicodeText, g - 1, b"x"),
            Err(Error::StaleGeneration {
                current: g,
                named: g - 1
            })
        );
        assert_eq!(
            c.host_supply(1, "mikal", Format::Png, g, b"x"),
            Err(Error::FormatNotAdvertised(Format::Png))
        );
        assert_eq!(
            c.host_supply(1, "mikal", Format::UnicodeText, g, b""),
            Err(Error::EmptyPayload)
        );
        assert_eq!(
            c.host_supply(1, "mikal", Format::Hdrop, g, b"relative\n"),
            Err(Error::BadFileList)
        );
        assert_eq!(c.rendered(Format::UnicodeText), None);
        // Outstanding guest ticket blocks host supply.
        let t = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        assert_eq!(
            c.host_supply(1, "mikal", Format::UnicodeText, g, b"x"),
            Err(Error::RenderAlreadyPending)
        );
        c.supply_render(1, "mikal", t.id, &utf16le("guest"))
            .unwrap();
        // Happy path + wire verb, payload never echoed.
        let bytes = utf16le("host");
        let p = c
            .host_supply(1, "mikal", Format::UnicodeText, g, &bytes)
            .unwrap();
        assert_eq!(p.bytes, bytes);
        let hex = supply_data_hex(b"/srv/share/a.txt\n");
        let reply = c
            .apply_wire(
                &encode_wire_request(
                    "host-supply",
                    1,
                    "mikal",
                    &[
                        ("format", "cf-hdrop"),
                        ("generation", &g.to_string()),
                        ("data-hex", &hex),
                    ],
                )
                .unwrap(),
            )
            .unwrap();
        assert!(reply.contains("verb=host-supply"));
        assert!(!reply.contains(&hex));
        assert!(c.rendered(Format::Hdrop).is_some());
        assert!(!c.established());
    }

    #[test]
    fn established_always_false_and_state_render_honest() {
        let mut c = armed();
        assert!(!c.established());
        let g = c.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let ticket = c
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        c.supply_render(1, "mikal", ticket.id, &utf16le("secret-ish"))
            .unwrap();
        let text = c.render_state();
        assert!(text.contains("established=false"));
        assert!(text.contains("membrane records only"));
        assert!(!text.contains("secret-ish"));
        assert!(!c.established());
    }
}
