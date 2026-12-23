//! seat-clipboard-wayland — host Wayland data-control bridge
//! for the svc85 seat clipboard.
//!
//! Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
//! root/session/shell/profile. The clipboard is part of the
//! one profile/session the user sees: the guest Windows
//! clipboard must meet the host Linux clipboard through the
//! seat, not a second profile. This crate is the host side
//! of that meeting point — a host Wayland selection change
//! advertises through the same svc85 `SeatClipboard` state a
//! guest supply would, and a guest supply can be offered to
//! the host. One state, one profile, no second clipboard
//! truth. Arm off NK; NK upstream untouched; own code.
//!
//! Shape, mirroring the guest clip_source split:
//! - Portable core (this file, std-only): offer/selection
//!   state machine over injected protocol-shaped events.
//!   MIME allow-list `text/plain;charset=utf-8` +
//!   `text/plain` + `text/uri-list` (CF_HDROP file list:
//!   host file:// URIs <-> canonical seat absolute paths,
//!   percent-encoding exact, non-file/malformed refused
//!   whole, guest drive/UNC paths carried verbatim in the
//!   seat and refused at uri-list conversion -- no fake
//!   drive<->POSIX mapping); supply/request mirror svc85
//!   advertise/supply semantics; dedupe by host selection
//!   sequence; malformed / oversize / unknown-MIME refused
//!   whole with no state change; payload bytes never appear
//!   in renders or errors, only lengths.
//! - Real protocol arm (`wayland` feature, `wayland_arm`
//!   module): binds `zwlr_data_control_manager_v1`
//!   (wlr-data-control-unstable-v1; the ext-data-control-v1
//!   staging shape is the same verbs) via wayland-client.
//!   Selection event -> core advertise, offer receive ->
//!   core supply, set_selection source send -> core answer.
//!   Opt-in, fail-closed: no compositor / no manager global
//!   is an honest error, never a fake success.
//!
//! Membrane label, exact: `established` is always false
//! until a real compositor round-trip is proven on a real
//! host session. Container tests prove the core state
//! machine and that the binding compiles and fails closed
//! with no compositor; they do NOT prove a host clipboard
//! changed. Nothing touches a PC/VM. Shared-root mapping +
//! host->guest write done 2026-12-23 (membrane).

use seat_clipboard::{
    check_case_collisions, encode_file_list, parse_file_list, Format,
    MapError, SeatClipboard,
    SharedRoot, MAX_RENDER_BYTES,
};
use std::fmt;

#[cfg(feature = "wayland")]
pub mod wayland_arm;

/// Host MIME types this bridge will carry. Anything else is
/// refused whole (fail closed) until the allow-list grows.
pub const MIME_UTF8: &str = "text/plain;charset=utf-8";
pub const MIME_PLAIN: &str = "text/plain";
/// CF_HDROP file list (RFC 2483 text/uri-list).
pub const MIME_URI_LIST: &str = "text/uri-list";

/// Host text cap: converted CF_UNICODETEXT (UTF-16LE + NUL)
/// must fit the svc85 render cap, so UTF-8 input is capped
/// well below it; exact converted length is checked too.
pub const MAX_HOST_TEXT_BYTES: usize = MAX_RENDER_BYTES / 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Unknown MIME type in a host offer: refused whole,
    /// input not echoed.
    UnknownMime,
    /// Duplicate MIME type in one offer: malformed.
    DuplicateMime,
    /// Empty offer (selection with no types): malformed;
    /// a cleared selection is `host_selection_cleared`.
    EmptyOffer,
    /// Selection sequence not newer than the last processed
    /// one (and not an exact duplicate): stale, refused.
    StaleSequence {
        last: u64,
        named: u64,
    },
    /// Host supply with no outstanding guest render ticket
    /// for a text/file-list format.
    NoPendingRender,
    /// Host supply bytes are not valid UTF-8 / not ASCII
    /// for CF_TEXT / contain an interior NUL.
    BadText,
    /// Host text/uri-list malformed: non-file URI, bad
    /// authority, bad percent-encoding, query/fragment,
    /// relative or dot-component path, empty list. Refused
    /// whole before the ticket is touched, un-echoed.
    BadUriList,
    EmptyPayload,
    OversizePayload {
        len: usize,
        cap: usize,
    },
    /// Guest payload cannot be offered to host (wrong
    /// format recorded, bad UTF-16LE, interior NUL).
    BadGuestPayload,
    /// MIME asked for on host send is not allow-listed or
    /// not in the current guest advertisement.
    MimeNotOffered,
    /// Shared-root translation refused whole (outside the
    /// configured root or ambiguous); exact reason, path
    /// never echoed. Ticket untouched on host supply.
    SharedRoot(MapError),
    /// svc85 membrane refusal, unchanged semantics.
    Seat(seat_clipboard::Error),
    /// Real-arm failure (no compositor, no manager global,
    /// io). Honest error text, no payload content.
    Arm(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownMime => write!(f, "unknown host MIME type refused whole: allow-list is text/plain;charset=utf-8 + text/plain + text/uri-list (fail closed)"),
            Error::DuplicateMime => write!(f, "duplicate MIME type in host offer refused whole (fail closed)"),
            Error::EmptyOffer => write!(f, "empty host offer refused: a cleared selection is a clear, not an empty offer (fail closed)"),
            Error::StaleSequence { last, named } => write!(f, "stale host selection sequence {named}, last processed is {last}; refusing (fail closed)"),
            Error::NoPendingRender => write!(f, "host supply with no outstanding text render ticket; refusing (fail closed)"),
            Error::BadText => write!(f, "host text payload malformed (bad UTF-8/ASCII or interior NUL); refused whole (fail closed)"),
            Error::BadUriList => write!(f, "host text/uri-list malformed (non-file URI, bad authority/percent-encoding, or non-absolute path); refused whole (fail closed)"),
            Error::EmptyPayload => write!(f, "empty host payload refused (fail closed)"),
            Error::OversizePayload { len, cap } => write!(f, "host payload {len} bytes over cap {cap}; refused whole (fail closed)"),
            Error::BadGuestPayload => write!(f, "guest payload cannot be offered to host (bad shape); refusing (fail closed)"),
            Error::MimeNotOffered => write!(f, "MIME type not offered to host in current advertisement; refusing (fail closed)"),
            Error::SharedRoot(e) => write!(f, "{e}"),
            Error::Seat(e) => write!(f, "{e}"),
            Error::Arm(m) => write!(f, "wayland arm: {m} (fail closed)"),
        }
    }
}

impl std::error::Error for Error {}
impl From<seat_clipboard::Error> for Error {
    fn from(e: seat_clipboard::Error) -> Self {
        Error::Seat(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Which side originated the current advertisement. Record
/// only; used to label renders and avoid echo confusion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    None,
    Host,
    Guest,
}

/// Outcome of a host selection event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionOutcome {
    /// New selection advertised; svc85 generation moved.
    Advertised { generation: u64 },
    /// Same sequence as last processed: deduped, no change.
    Deduped { generation: u64 },
    /// Selection cleared; svc85 generation moved.
    Cleared { generation: u64 },
}

/// Answer to a host source `send` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostSend {
    /// Bytes ready to write to the send fd. Never logged.
    Bytes(Vec<u8>),
    /// Guest has advertised but not supplied yet; a svc85
    /// delayed-render ticket was issued. Call again after
    /// the guest supplies.
    RenderRequested { ticket: u64, generation: u64 },
}

/// Host bridge metadata beside the one svc85 state. The
/// bridge owns no clipboard truth of its own: every verb
/// takes the shared `SeatClipboard` (the same instance
/// vmci-seat answers svc85 with) plus the armed
/// session+user, so host and guest meet in one state.
#[derive(Debug, Default)]
pub struct HostWaylandBridge {
    last_sequence: Option<u64>,
    origin: Origin,
    host_mimes: Vec<&'static str>,
    /// Explicit shared-root config for CF_HDROP edge
    /// translation; None = verbatim-only, guest drive/UNC
    /// paths refuse at uri-list conversion (no fake map).
    shared_root: Option<SharedRoot>,
    pub calls: usize,
}

impl Default for Origin {
    fn default() -> Self {
        Origin::None
    }
}

fn mime_format(mime: &str) -> Option<Format> {
    match mime {
        MIME_UTF8 => Some(Format::UnicodeText),
        MIME_PLAIN => Some(Format::Text),
        MIME_URI_LIST => Some(Format::Hdrop),
        _ => None,
    }
}

fn format_mime(format: Format) -> Option<&'static str> {
    match format {
        Format::UnicodeText => Some(MIME_UTF8),
        Format::Text => Some(MIME_PLAIN),
        Format::Hdrop => Some(MIME_URI_LIST),
        _ => None,
    }
}

/// RFC 2483 text/uri-list -> canonical seat file list.
/// Lines CRLF (LF also accepted, bare CR refused), `#`
/// comment lines ignored, one URI per line. Only
/// file:// with empty/localhost authority; percent-decoding
/// exact (decoded bytes must be UTF-8, no control); raw
/// space/non-ASCII/query/fragment/backslash refused. The
/// decoded POSIX absolute paths are carried verbatim into
/// the seat; seat validation (absolute, no dot components)
/// refuses whole on anything else.
pub fn uri_list_to_file_list(bytes: &[u8]) -> Result<Vec<u8>> {
    uri_list_to_file_list_with_root(bytes, None)
}

/// text/uri-list -> canonical seat file list, translating
/// through the configured shared root when one is set:
/// host POSIX paths under the host root become guest
/// drive/UNC paths in the seat (the seat stays verbatim,
/// translation is an edge act); a host path outside the
/// root refuses whole (SharedRoot/OutsideRoot), never
/// carried as a POSIX path the guest cannot paste. With
/// no root, POSIX paths are carried verbatim exactly as
/// before.
pub fn uri_list_to_file_list_with_root(
    bytes: &[u8],
    root: Option<&SharedRoot>,
) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::BadUriList)?;
    if text.is_empty() {
        return Err(Error::BadUriList);
    }
    let mut paths: Vec<String> = Vec::new();
    // A final terminator yields one empty tail piece; any
    // other empty line is malformed.
    let body = text.strip_suffix('\n').unwrap_or(text);
    for raw in body.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.contains('\r') || line.is_empty() {
            return Err(Error::BadUriList);
        }
        if line.starts_with('#') {
            continue;
        }
        paths.push(file_uri_to_path(line)?);
    }
    if paths.is_empty() {
        return Err(Error::BadUriList);
    }
    let refs: Vec<&str> = paths.iter().map(|p| p.as_str()).collect();
    let seat = encode_file_list(&refs).map_err(|_| Error::BadUriList)?;
    match root {
        None => Ok(seat),
        Some(root) => root
            .host_list_to_guest_list(&seat)
            .map_err(Error::SharedRoot),
    }
}

fn file_uri_to_path(uri: &str) -> Result<String> {
    let rest = uri.strip_prefix("file://").ok_or(Error::BadUriList)?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => return Err(Error::BadUriList),
    };
    if !(authority.is_empty() || authority.eq_ignore_ascii_case("localhost")) {
        return Err(Error::BadUriList);
    }
    if path.chars().any(|c| {
        !c.is_ascii()
            || c.is_ascii_control()
            || matches!(
                c,
                ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' | '#' | '?'
            )
    }) {
        return Err(Error::BadUriList);
    }
    let raw = path.as_bytes();
    let mut decoded = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = raw.get(i + 1..i + 3).ok_or(Error::BadUriList)?;
            let digit = |c: u8| -> Result<u8> {
                match c {
                    b'0'..=b'9' => Ok(c - b'0'),
                    b'a'..=b'f' => Ok(c - b'a' + 10),
                    b'A'..=b'F' => Ok(c - b'A' + 10),
                    _ => Err(Error::BadUriList),
                }
            };
            decoded.push((digit(hex[0])? << 4) | digit(hex[1])?);
            i += 3;
        } else {
            decoded.push(raw[i]);
            i += 1;
        }
    }
    let path = String::from_utf8(decoded).map_err(|_| Error::BadUriList)?;
    if path.chars().any(|c| c.is_control()) {
        return Err(Error::BadUriList);
    }
    Ok(path)
}

/// Canonical seat file list -> RFC 2483 text/uri-list
/// (CRLF lines, final CRLF). Only POSIX absolute paths
/// convert; guest drive/UNC paths refuse whole
/// (BadGuestPayload) -- no fake drive<->POSIX mapping is
/// claimed; that is the shared-root seam. Percent-encoding:
/// unreserved + sub-delims + `:@/` stay raw, every other
/// byte is %XX uppercase.
pub fn file_list_to_uri_list(bytes: &[u8]) -> Result<Vec<u8>> {
    file_list_to_uri_list_with_root(bytes, None)
}

/// Canonical seat file list -> text/uri-list, translating
/// through the configured shared root when one is set:
/// guest drive/UNC paths under the guest root become host
/// POSIX file:// URIs; a guest path outside the root, or
/// a POSIX seat path outside the host root, refuses whole
/// (SharedRoot, exact reason). With no root, only POSIX
/// seat paths convert and guest drive/UNC paths refuse
/// whole (BadGuestPayload), exactly as before: no fake
/// mapping is ever claimed without explicit config.
pub fn file_list_to_uri_list_with_root(
    bytes: &[u8],
    root: Option<&SharedRoot>,
) -> Result<Vec<u8>> {
    let paths = match root {
        None => parse_file_list(bytes).map_err(|_| Error::BadGuestPayload)?,
        Some(root) => {
            // Translate the whole list first (refuse-whole,
            // case collisions included); POSIX seat paths
            // are already host form but must sit under the
            // host root when one is configured.
            let seat = parse_file_list(bytes)
                .map_err(|_| Error::BadGuestPayload)?;
            let mut host_paths = Vec::with_capacity(seat.len());
            for p in &seat {
                if p.starts_with('/') {
                    root.host_to_guest(p).map_err(Error::SharedRoot)?;
                    host_paths.push(p.clone());
                } else {
                    host_paths
                        .push(root.guest_to_host(p).map_err(Error::SharedRoot)?);
                }
            }
            check_case_collisions(&host_paths)
                .map_err(Error::SharedRoot)?;
            host_paths
        }
    };
    let mut out = Vec::new();
    for path in &paths {
        if !path.starts_with('/') {
            return Err(Error::BadGuestPayload);
        }
        out.extend_from_slice(b"file://");
        for &b in path.as_bytes() {
            if b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'-' | b'.'
                        | b'_'
                        | b'~'
                        | b'!'
                        | b'$'
                        | b'&'
                        | b'\''
                        | b'('
                        | b')'
                        | b'*'
                        | b'+'
                        | b','
                        | b';'
                        | b'='
                        | b':'
                        | b'@'
                        | b'/'
                )
            {
                out.push(b);
            } else {
                out.extend_from_slice(format!("%{b:02X}").as_bytes());
            }
        }
        out.extend_from_slice(b"\r\n");
    }
    Ok(out)
}

impl HostWaylandBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Always false until a real compositor round-trip is
    /// proven on a real host session. Never claimed here.
    pub fn established(&self) -> bool {
        false
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// Configure (or clear) the shared root used to
    /// translate CF_HDROP paths at this host edge. Config
    /// is explicit input, validated by SharedRoot::new;
    /// nothing is hardcoded or defaulted.
    pub fn set_shared_root(&mut self, root: Option<SharedRoot>) {
        self.shared_root = root;
    }

    pub fn shared_root(&self) -> Option<&SharedRoot> {
        self.shared_root.as_ref()
    }

    pub fn last_sequence(&self) -> Option<u64> {
        self.last_sequence
    }

    /// MIME types of the current host selection, if the
    /// current advertisement came from the host.
    pub fn host_mimes(&self) -> &[&'static str] {
        &self.host_mimes
    }

    fn check_sequence(&self, sequence: u64) -> Result<bool> {
        // Ok(true) = exact duplicate, dedupe. Ok(false) = new.
        match self.last_sequence {
            Some(last) if sequence == last => Ok(true),
            Some(last) if sequence < last => Err(Error::StaleSequence {
                last,
                named: sequence,
            }),
            _ => Ok(false),
        }
    }

    /// Host selection changed (data-control `selection`
    /// event with an offer): validate the whole MIME set
    /// first, then advertise the mapped formats through the
    /// shared svc85 state. Unknown/duplicate/empty MIME set
    /// or stale sequence refuses whole, nothing changes,
    /// sequence not consumed. Exact-duplicate sequence is
    /// deduped with no generation move.
    pub fn host_selection_changed(
        &mut self,
        clip: &mut SeatClipboard,
        session: u32,
        user: &str,
        sequence: u64,
        mimes: &[&str],
    ) -> Result<SelectionOutcome> {
        self.calls += 1;
        if self.check_sequence(sequence)? {
            return Ok(SelectionOutcome::Deduped {
                generation: clip.generation(),
            });
        }
        if mimes.is_empty() {
            return Err(Error::EmptyOffer);
        }
        let mut formats = Vec::with_capacity(mimes.len());
        let mut canonical: Vec<&'static str> = Vec::with_capacity(mimes.len());
        for m in mimes {
            let fmt = mime_format(m).ok_or(Error::UnknownMime)?;
            if formats.contains(&fmt) {
                return Err(Error::DuplicateMime);
            }
            formats.push(fmt);
            canonical.push(format_mime(fmt).ok_or(Error::UnknownMime)?);
        }
        // svc85 advertise is itself refuse-whole; only on
        // success does bridge metadata move.
        let generation = clip.advertise(session, user, &formats)?;
        self.last_sequence = Some(sequence);
        self.origin = Origin::Host;
        self.host_mimes = canonical;
        Ok(SelectionOutcome::Advertised { generation })
    }

    /// Host selection cleared (data-control `selection`
    /// event with no offer): clear through the shared svc85
    /// state. Same sequence dedupe/stale rules.
    pub fn host_selection_cleared(
        &mut self,
        clip: &mut SeatClipboard,
        session: u32,
        user: &str,
        sequence: u64,
    ) -> Result<SelectionOutcome> {
        self.calls += 1;
        if self.check_sequence(sequence)? {
            return Ok(SelectionOutcome::Deduped {
                generation: clip.generation(),
            });
        }
        let generation = clip.clear(session, user)?;
        self.last_sequence = Some(sequence);
        self.origin = Origin::Host;
        self.host_mimes.clear();
        Ok(SelectionOutcome::Cleared { generation })
    }

    /// Host offer bytes arrived (data-control offer
    /// `receive` fd read): answer the outstanding guest
    /// delayed-render ticket. UTF-8 text converts to
    /// CF_UNICODETEXT (UTF-16LE + NUL) or CF_TEXT (ASCII +
    /// NUL); text/uri-list converts to the canonical
    /// CF_HDROP seat file list. Malformed/empty/oversize
    /// refuses whole before the ticket is touched, so the
    /// caller may re-receive; a well-formed supply goes
    /// through svc85 supply semantics exactly.
    pub fn host_supply(
        &mut self,
        clip: &mut SeatClipboard,
        session: u32,
        user: &str,
        bytes: &[u8],
    ) -> Result<usize> {
        self.calls += 1;
        let ticket = clip.pending_ticket().ok_or(Error::NoPendingRender)?;
        if bytes.is_empty() {
            return Err(Error::EmptyPayload);
        }
        let cap = if ticket.format == Format::Hdrop {
            MAX_RENDER_BYTES
        } else {
            MAX_HOST_TEXT_BYTES
        };
        if bytes.len() > cap {
            return Err(Error::OversizePayload {
                len: bytes.len(),
                cap,
            });
        }
        let converted: Vec<u8> = match ticket.format {
            Format::Hdrop => uri_list_to_file_list_with_root(
                bytes,
                self.shared_root.as_ref(),
            )?,
            Format::UnicodeText | Format::Text => {
                let text = std::str::from_utf8(bytes).map_err(|_| Error::BadText)?;
                if text.contains('\0') {
                    return Err(Error::BadText);
                }
                if ticket.format == Format::UnicodeText {
                    text.encode_utf16()
                        .chain(std::iter::once(0))
                        .flat_map(u16::to_le_bytes)
                        .collect()
                } else {
                    if !text.is_ascii() {
                        return Err(Error::BadText);
                    }
                    let mut v = bytes.to_vec();
                    v.push(0);
                    v
                }
            }
            _ => return Err(Error::NoPendingRender),
        };
        if converted.len() > MAX_RENDER_BYTES {
            return Err(Error::OversizePayload {
                len: converted.len(),
                cap: MAX_RENDER_BYTES,
            });
        }
        let payload = clip.supply_render(session, user, ticket.id, &converted)?;
        Ok(payload.bytes.len())
    }

    /// Text-named alias kept for existing callers; same
    /// semantics as host_supply (uri-list included).
    pub fn host_supply_text(
        &mut self,
        clip: &mut SeatClipboard,
        session: u32,
        user: &str,
        bytes: &[u8],
    ) -> Result<usize> {
        self.host_supply(clip, session, user, bytes)
    }

    /// MIME types to offer the host for the current guest
    /// advertisement (data-control source `offer` calls).
    /// Text formats + CF_HDROP as text/uri-list. CF_HDROP
    /// is never offered as plain text.
    pub fn guest_offer_mimes(&self, clip: &SeatClipboard) -> Vec<&'static str> {
        let mut out = Vec::new();
        if clip.formats().contains(&Format::UnicodeText) {
            out.push(MIME_UTF8);
        }
        if clip.formats().contains(&Format::Text) {
            out.push(MIME_PLAIN);
        }
        if clip.formats().contains(&Format::Hdrop) {
            out.push(MIME_URI_LIST);
        }
        out
    }

    /// Host asked for the guest selection (data-control
    /// source `send` event): if the guest already supplied
    /// bytes, convert and return them; if advertised but
    /// not supplied, issue the svc85 delayed-render ticket
    /// (or report the already-outstanding one) and ask the
    /// caller to retry after supply. Unknown/unadvertised
    /// MIME refuses whole.
    pub fn answer_host_send(
        &mut self,
        clip: &mut SeatClipboard,
        session: u32,
        user: &str,
        mime: &str,
    ) -> Result<HostSend> {
        self.calls += 1;
        let format = mime_format(mime).ok_or(Error::UnknownMime)?;
        if !clip.formats().contains(&format) {
            return Err(Error::MimeNotOffered);
        }
        if let Some(p) = clip.rendered(format) {
            let bytes = guest_payload_to_host(
                format,
                &p.bytes,
                self.shared_root.as_ref(),
            )?;
            return Ok(HostSend::Bytes(bytes));
        }
        if let Some(t) = clip.pending_ticket() {
            if t.format == format && t.generation == clip.generation() {
                return Ok(HostSend::RenderRequested {
                    ticket: t.id,
                    generation: t.generation,
                });
            }
            // A different render is outstanding; svc85 allows
            // one. Refuse whole, change nothing.
            return Err(Error::Seat(seat_clipboard::Error::RenderAlreadyPending));
        }
        let ticket = clip.request_render(session, user, format, clip.generation())?;
        self.origin = Origin::Guest;
        Ok(HostSend::RenderRequested {
            ticket: ticket.id,
            generation: ticket.generation,
        })
    }

    /// Note that the current advertisement came from the
    /// guest (svc85 advertise path), so renders label the
    /// origin honestly. Metadata only; state untouched.
    pub fn note_guest_advertise(&mut self) {
        self.origin = Origin::Guest;
        self.host_mimes.clear();
    }

    /// Bridge state summary. Payload bytes never rendered,
    /// only counts/lengths; established always false.
    pub fn render_state(&self, clip: &SeatClipboard) -> String {
        let origin = match self.origin {
            Origin::None => "none",
            Origin::Host => "host",
            Origin::Guest => "guest",
        };
        format!(
            "clipboard-host origin={origin} sequence={} host-mimes={} generation={}\n\
             clipboard-host established=false (membrane: no real compositor round-trip proven, no PC/VM)\n",
            self.last_sequence
                .map(|s| s.to_string())
                .unwrap_or_else(|| "none".to_string()),
            if self.host_mimes.is_empty() {
                "none".to_string()
            } else {
                self.host_mimes.join(",")
            },
            clip.generation(),
        )
    }
}

/// Guest recorded payload -> host text bytes. CF_UNICODETEXT
/// is UTF-16LE with optional trailing NUL; CF_TEXT is ASCII
/// with optional trailing NUL. Interior NUL, odd length,
/// unpaired surrogate, or non-ASCII CF_TEXT refuses whole.
fn guest_payload_to_host(
    format: Format,
    bytes: &[u8],
    root: Option<&SharedRoot>,
) -> Result<Vec<u8>> {
    match format {
        Format::UnicodeText => {
            if bytes.len() % 2 != 0 || bytes.is_empty() {
                return Err(Error::BadGuestPayload);
            }
            let mut units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            if units.last() == Some(&0) {
                units.pop();
            }
            if units.contains(&0) {
                return Err(Error::BadGuestPayload);
            }
            let text = String::from_utf16(&units).map_err(|_| Error::BadGuestPayload)?;
            if text.is_empty() {
                return Err(Error::BadGuestPayload);
            }
            Ok(text.into_bytes())
        }
        Format::Text => {
            let body = if bytes.last() == Some(&0) {
                &bytes[..bytes.len() - 1]
            } else {
                bytes
            };
            if body.is_empty() || body.contains(&0) || !body.is_ascii() {
                return Err(Error::BadGuestPayload);
            }
            Ok(body.to_vec())
        }
        Format::Hdrop => file_list_to_uri_list_with_root(bytes, root),
        _ => Err(Error::BadGuestPayload),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn armed() -> SeatClipboard {
        let mut c = SeatClipboard::new();
        c.arm(1, "mikal").unwrap();
        c
    }

    #[test]
    fn host_selection_advertises_through_svc85_state() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        let out = host
            .host_selection_changed(&mut clip, 1, "mikal", 10, &[MIME_UTF8, MIME_PLAIN])
            .unwrap();
        assert_eq!(out, SelectionOutcome::Advertised { generation: 1 });
        assert_eq!(clip.formats(), [Format::UnicodeText, Format::Text]);
        assert_eq!(host.origin(), Origin::Host);
        assert_eq!(host.host_mimes(), [MIME_UTF8, MIME_PLAIN]);
        assert!(!host.established());
    }

    #[test]
    fn host_supply_answers_guest_ticket_utf16_exact() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_UTF8])
            .unwrap();
        let ticket = clip
            .request_render(1, "mikal", Format::UnicodeText, clip.generation())
            .unwrap();
        let n = host
            .host_supply_text(&mut clip, 1, "mikal", "héllo".as_bytes())
            .unwrap();
        // 5 UTF-16 units + NUL = 12 bytes.
        assert_eq!(n, 12);
        let p = clip.rendered(Format::UnicodeText).unwrap();
        assert_eq!(p.generation, ticket.generation);
        let units: Vec<u16> = p
            .bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(units, [0x68, 0xe9, 0x6c, 0x6c, 0x6f, 0]);
    }

    #[test]
    fn host_supply_cf_text_ascii_only() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_PLAIN])
            .unwrap();
        clip.request_render(1, "mikal", Format::Text, clip.generation())
            .unwrap();
        // Non-ASCII refused whole, ticket still outstanding.
        assert_eq!(
            host.host_supply_text(&mut clip, 1, "mikal", "héllo".as_bytes()),
            Err(Error::BadText)
        );
        assert!(clip.pending_ticket().is_some());
        let n = host
            .host_supply_text(&mut clip, 1, "mikal", b"hello")
            .unwrap();
        assert_eq!(n, 6); // + NUL
        assert_eq!(clip.rendered(Format::Text).unwrap().bytes, b"hello\0");
    }

    #[test]
    fn guest_supply_offered_to_host_round_trip() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        // Guest advertises + supplies CF_UNICODETEXT via svc85.
        let g = clip.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        host.note_guest_advertise();
        assert_eq!(host.guest_offer_mimes(&clip), [MIME_UTF8]);
        // Host send before supply: delayed-render ticket.
        let first = host
            .answer_host_send(&mut clip, 1, "mikal", MIME_UTF8)
            .unwrap();
        let ticket = match first {
            HostSend::RenderRequested { ticket, generation } => {
                assert_eq!(generation, g);
                ticket
            }
            other => panic!("expected RenderRequested, got {other:?}"),
        };
        // Second send while pending: same ticket, no new one.
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_UTF8)
                .unwrap(),
            HostSend::RenderRequested {
                ticket,
                generation: g
            }
        );
        let bytes: Vec<u8> = "guest text"
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        clip.supply_render(1, "mikal", ticket, &bytes).unwrap();
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_UTF8)
                .unwrap(),
            HostSend::Bytes(b"guest text".to_vec())
        );
    }

    #[test]
    fn dedupe_and_stale_sequence() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 5, &[MIME_UTF8])
            .unwrap();
        let g = clip.generation();
        // Exact duplicate sequence: deduped, generation still.
        assert_eq!(
            host.host_selection_changed(&mut clip, 1, "mikal", 5, &[MIME_PLAIN])
                .unwrap(),
            SelectionOutcome::Deduped { generation: g }
        );
        assert_eq!(clip.generation(), g);
        assert_eq!(clip.formats(), [Format::UnicodeText]);
        // Older sequence: stale refusal, nothing changes.
        assert_eq!(
            host.host_selection_changed(&mut clip, 1, "mikal", 4, &[MIME_PLAIN]),
            Err(Error::StaleSequence { last: 5, named: 4 })
        );
        assert_eq!(clip.generation(), g);
        // Newer sequence moves generation monotonically.
        let out = host
            .host_selection_changed(&mut clip, 1, "mikal", 6, &[MIME_PLAIN])
            .unwrap();
        assert_eq!(out, SelectionOutcome::Advertised { generation: g + 1 });
    }

    #[test]
    fn unknown_duplicate_empty_mime_refused_whole() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_UTF8])
            .unwrap();
        let g = clip.generation();
        assert_eq!(
            host.host_selection_changed(&mut clip, 1, "mikal", 2, &[MIME_UTF8, "text/html"]),
            Err(Error::UnknownMime)
        );
        assert_eq!(
            host.host_selection_changed(&mut clip, 1, "mikal", 2, &[MIME_UTF8, MIME_UTF8]),
            Err(Error::DuplicateMime)
        );
        assert_eq!(
            host.host_selection_changed(&mut clip, 1, "mikal", 2, &[]),
            Err(Error::EmptyOffer)
        );
        // Nothing moved; sequence 2 not consumed.
        assert_eq!(clip.generation(), g);
        assert_eq!(clip.formats(), [Format::UnicodeText]);
        assert_eq!(host.last_sequence(), Some(1));
        assert!(host
            .host_selection_changed(&mut clip, 1, "mikal", 2, &[MIME_PLAIN])
            .is_ok());
    }

    #[test]
    fn malformed_oversize_supply_refused_ticket_kept() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_UTF8])
            .unwrap();
        // Supply with no ticket.
        assert_eq!(
            host.host_supply_text(&mut clip, 1, "mikal", b"x"),
            Err(Error::NoPendingRender)
        );
        clip.request_render(1, "mikal", Format::UnicodeText, clip.generation())
            .unwrap();
        assert_eq!(
            host.host_supply_text(&mut clip, 1, "mikal", b""),
            Err(Error::EmptyPayload)
        );
        assert_eq!(
            host.host_supply_text(&mut clip, 1, "mikal", &[0xFF, 0xFE]),
            Err(Error::BadText)
        );
        assert_eq!(
            host.host_supply_text(&mut clip, 1, "mikal", b"a\0b"),
            Err(Error::BadText)
        );
        let big = vec![b'a'; MAX_HOST_TEXT_BYTES + 1];
        assert_eq!(
            host.host_supply_text(&mut clip, 1, "mikal", &big),
            Err(Error::OversizePayload {
                len: MAX_HOST_TEXT_BYTES + 1,
                cap: MAX_HOST_TEXT_BYTES
            })
        );
        // Ticket survived every refusal; good supply lands.
        assert!(clip.pending_ticket().is_some());
        assert!(host.host_supply_text(&mut clip, 1, "mikal", b"ok").is_ok());
    }

    #[test]
    fn host_clear_and_wrong_owner_refused() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_UTF8])
            .unwrap();
        // Wrong session: svc85 refusal travels, state unchanged.
        let g = clip.generation();
        assert!(matches!(
            host.host_selection_cleared(&mut clip, 2, "mikal", 2),
            Err(Error::Seat(seat_clipboard::Error::WrongSession { .. }))
        ));
        assert_eq!(clip.generation(), g);
        assert_eq!(host.last_sequence(), Some(1));
        let out = host
            .host_selection_cleared(&mut clip, 1, "mikal", 2)
            .unwrap();
        assert_eq!(out, SelectionOutcome::Cleared { generation: g + 1 });
        assert!(clip.formats().is_empty());
        assert!(host.host_mimes().is_empty());
    }

    #[test]
    fn host_send_refusals_and_bad_guest_payload() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        clip.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        // CF_HDROP offered as uri-list, never as plain text.
        assert_eq!(host.guest_offer_mimes(&clip), [MIME_URI_LIST]);
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_UTF8),
            Err(Error::MimeNotOffered)
        );
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", "text/html"),
            Err(Error::UnknownMime)
        );
        // Bad UTF-16LE guest payload refused whole.
        let g = clip.advertise(1, "mikal", &[Format::UnicodeText]).unwrap();
        let t = clip
            .request_render(1, "mikal", Format::UnicodeText, g)
            .unwrap();
        clip.supply_render(1, "mikal", t.id, &[0x00, 0xD8, 0x00, 0x00])
            .unwrap(); // unpaired surrogate
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_UTF8),
            Err(Error::BadGuestPayload)
        );
    }

    #[test]
    fn host_uri_list_selection_supply_exact() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        let out = host
            .host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_URI_LIST, MIME_UTF8])
            .unwrap();
        assert_eq!(out, SelectionOutcome::Advertised { generation: 1 });
        assert_eq!(clip.formats(), [Format::Hdrop, Format::UnicodeText]);
        assert_eq!(host.host_mimes(), [MIME_URI_LIST, MIME_UTF8]);
        clip.request_render(1, "mikal", Format::Hdrop, clip.generation())
            .unwrap();
        // Comment line ignored, localhost authority, percent
        // decoding exact (%20 space, %23 #, UTF-8 %C3%A9).
        let n = host
            .host_supply(
                &mut clip,
                1,
                "mikal",
                b"# copied\r\nfile:///home/mikal/a%20b.txt\r\nfile://localhost/home/mikal/caf%C3%A9%23.txt\r\n",
            )
            .unwrap();
        let p = clip.rendered(Format::Hdrop).unwrap();
        assert_eq!(n, p.bytes.len());
        assert_eq!(
            p.bytes,
            "/home/mikal/a b.txt\n/home/mikal/café#.txt\n".as_bytes()
        );
        assert!(!host.established());
    }

    #[test]
    fn host_uri_list_malformed_refused_ticket_kept() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_URI_LIST])
            .unwrap();
        clip.request_render(1, "mikal", Format::Hdrop, clip.generation())
            .unwrap();
        for bad in [
            &b"https://example.com/a.txt\r\n"[..],
            b"file://otherhost/a.txt\r\n",
            b"file:///a%2\r\n",
            b"file:///a%zz\r\n",
            b"file:///a b.txt\r\n",
            b"file:///a.txt?x=1\r\n",
            b"file:///a.txt#frag\r\n",
            b"file:relative.txt\r\n",
            b"file:///home/../etc/passwd\r\n",
            b"# only a comment\r\n",
            b"file:///a.txt\r\n\r\nfile:///b.txt\r\n",
            b"file:///a\\b.txt\r\n",
            b"file:///caf\xc3\xa9.txt\r\n",
        ] {
            assert_eq!(
                host.host_supply(&mut clip, 1, "mikal", bad),
                Err(Error::BadUriList),
                "accepted malformed uri-list"
            );
            assert!(clip.pending_ticket().is_some());
        }
        assert!(host
            .host_supply(&mut clip, 1, "mikal", b"file:///a.txt\n")
            .is_ok());
        assert_eq!(clip.rendered(Format::Hdrop).unwrap().bytes, b"/a.txt\n");
    }

    #[test]
    fn guest_file_list_offered_as_uri_list_round_trip() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        let g = clip.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        host.note_guest_advertise();
        assert_eq!(host.guest_offer_mimes(&clip), [MIME_URI_LIST]);
        let first = host
            .answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST)
            .unwrap();
        let ticket = match first {
            HostSend::RenderRequested { ticket, generation } => {
                assert_eq!(generation, g);
                ticket
            }
            other => panic!("expected RenderRequested, got {other:?}"),
        };
        clip.supply_render(
            1,
            "mikal",
            ticket,
            "/home/mikal/a b.txt\n/home/mikal/café#.txt\n".as_bytes(),
        )
        .unwrap();
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST)
                .unwrap(),
            HostSend::Bytes(
                b"file:///home/mikal/a%20b.txt\r\nfile:///home/mikal/caf%C3%A9%23.txt\r\n".to_vec()
            )
        );
        // Guest drive paths: verbatim in seat, refused at
        // uri-list conversion, no fake mapping.
        let g = clip.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        let t = clip.request_render(1, "mikal", Format::Hdrop, g).unwrap();
        clip.supply_render(1, "mikal", t.id, b"C:\\Users\\mikal\\a.txt\n")
            .unwrap();
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST),
            Err(Error::BadGuestPayload)
        );
        // Pure converters round-trip.
        let seat = uri_list_to_file_list(b"file:///a%20b\r\n").unwrap();
        assert_eq!(seat, b"/a b\n");
        assert_eq!(file_list_to_uri_list(&seat).unwrap(), b"file:///a%20b\r\n");
    }

    #[test]
    fn shared_root_host_uri_list_lands_as_guest_paths() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.set_shared_root(Some(
            SharedRoot::new(r"Z:\share", "/srv/share").unwrap(),
        ));
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_URI_LIST])
            .unwrap();
        clip.request_render(1, "mikal", Format::Hdrop, clip.generation())
            .unwrap();
        // Percent-encoded host paths under the root land in
        // the seat as guest drive paths, verbatim remainder.
        host.host_supply(
            &mut clip,
            1,
            "mikal",
            b"file:///srv/share/a%20b.txt\r\nfile:///srv/share/caf%C3%A9%23.txt\r\n",
        )
        .unwrap();
        assert_eq!(
            clip.rendered(Format::Hdrop).unwrap().bytes,
            "Z:\\share\\a b.txt\nZ:\\share\\café#.txt\n".as_bytes()
        );
        assert!(!host.established());
    }

    #[test]
    fn shared_root_outside_refused_ticket_kept() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.set_shared_root(Some(
            SharedRoot::new(r"Z:\share", "/srv/share").unwrap(),
        ));
        host.host_selection_changed(&mut clip, 1, "mikal", 1, &[MIME_URI_LIST])
            .unwrap();
        clip.request_render(1, "mikal", Format::Hdrop, clip.generation())
            .unwrap();
        // Outside-root host path: exact refusal, ticket
        // kept, nothing recorded; in-root retry lands.
        assert_eq!(
            host.host_supply(
                &mut clip,
                1,
                "mikal",
                b"file:///home/mikal/a.txt\r\n"
            ),
            Err(Error::SharedRoot(MapError::OutsideRoot))
        );
        assert!(clip.pending_ticket().is_some());
        assert_eq!(clip.rendered(Format::Hdrop), None);
        assert!(host
            .host_supply(&mut clip, 1, "mikal", b"file:///srv/share/a.txt\r\n")
            .is_ok());
        // Guest drive path outside the root refuses whole
        // at host send; under the root it pastes as a URI.
        let g = clip.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        let t = clip.request_render(1, "mikal", Format::Hdrop, g).unwrap();
        clip.supply_render(1, "mikal", t.id, b"C:\\Users\\mikal\\a.txt\n")
            .unwrap();
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST),
            Err(Error::SharedRoot(MapError::OutsideRoot))
        );
        let g = clip.advertise(1, "mikal", &[Format::Hdrop]).unwrap();
        let t = clip.request_render(1, "mikal", Format::Hdrop, g).unwrap();
        clip.supply_render(
            1,
            "mikal",
            t.id,
            "Z:\\share\\a b.txt\nZ:\\share\\café#.txt\n".as_bytes(),
        )
        .unwrap();
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST)
                .unwrap(),
            HostSend::Bytes(
                b"file:///srv/share/a%20b.txt\r\nfile:///srv/share/caf%C3%A9%23.txt\r\n"
                    .to_vec()
            )
        );
        // Pure converters round-trip through the root,
        // percent-encoding exact both ways.
        let root = SharedRoot::new(r"\\fileserver\team", "/mnt/team").unwrap();
        let seat = uri_list_to_file_list_with_root(
            b"file:///mnt/team/a%25b.txt\r\n",
            Some(&root),
        )
        .unwrap();
        assert_eq!(seat, b"\\\\fileserver\\team\\a%b.txt\n");
        assert_eq!(
            file_list_to_uri_list_with_root(&seat, Some(&root)).unwrap(),
            b"file:///mnt/team/a%25b.txt\r\n"
        );
    }

    #[test]
    fn established_false_and_render_never_echoes_payload() {
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.host_selection_changed(&mut clip, 1, "mikal", 7, &[MIME_UTF8])
            .unwrap();
        clip.request_render(1, "mikal", Format::UnicodeText, clip.generation())
            .unwrap();
        host.host_supply_text(&mut clip, 1, "mikal", b"secret-ish")
            .unwrap();
        let text = host.render_state(&clip);
        assert!(text.contains("established=false"));
        assert!(text.contains("origin=host"));
        assert!(text.contains("sequence=7"));
        assert!(!text.contains("secret-ish"));
        assert!(!host.established());
        assert!(!clip.established());
    }
}
