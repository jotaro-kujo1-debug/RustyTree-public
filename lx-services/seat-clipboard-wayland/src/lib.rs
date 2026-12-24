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
//! Virtual-file staging (2026-12-23, membrane): relevance
//! plain -- UE-V + NK arms + Wine Mono + fences, one
//! root/session/shell/profile; clipboard virtual files
//! (Outlook/Explorer-style FileGroupDescriptorW +
//! FileContents) must cross the seat so a Windows app
//! copy pastes as real files on Linux, same desktop, no
//! VM window as finished shape. Guest descriptor is
//! delayed-rendered at paste time, FileContents streams
//! per index in bounded chunks, and this bridge writes
//! chunks incrementally under an explicitly configured
//! seat-owned staging dir only (never arbitrary paths,
//! never whole-file buffered); text/uri-list paste then
//! points at the real staged files. No staging dir
//! configured = no materialization claimed.
//! Host->guest virtual-file writer + staging cleanup
//! done 2026-12-23 (membrane): relevance plain --
//! does this move RustyTree toward running Windows
//! apps natively on Linux, one root/session/shell/
//! profile, UE-V+NK arms+Wine Mono+fences, same
//! desktop no VM window finished shape? Yes: host
//! copy of virtual files must paste into Windows
//! apps via the guest IDataObject writer pulling
//! chunks from the seat (host_virtual_begin/pump
//! here), and staged files need bounded cleanup
//! (staging_cleanup: TTL/count/byte bounds, stale
//! generations, orphan temps, symlink-safe, only
//! the seat-owned staging dir), else clipboard is
//! one-way and leaky.
//!
//! Membrane label, exact: `established` is always false
//! until a real compositor round-trip is proven on a real
//! host session. Container tests prove the core state
//! machine and that the binding compiles and fails closed
//! with no compositor; they do NOT prove a host clipboard
//! changed. Nothing touches a PC/VM. Shared-root mapping +
//! host->guest write done 2026-12-23 (membrane).

use seat_clipboard::{
    check_case_collisions, encode_file_list, parse_file_list,
    CompletedStream, Format, MapError, SeatClipboard, SharedRoot,
    WireStreamChunk, MAX_RENDER_BYTES,
};
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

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
    /// Virtual-file staging refusal (no staging dir,
    /// staging path escapes/symlink/overwrite, io write
    /// failure). Partial staged bytes are discarded,
    /// never pasted. Path content un-echoed.
    Staging(&'static str),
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
            Error::Staging(m) => write!(
                f,
                "virtual-file staging refused whole: {m} (fail closed)"
            ),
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
    /// Virtual files advertised and descriptor recorded,
    /// but these indexes are not staged yet: caller runs
    /// stream-begin/chunk/finish per index (paste-time
    /// fetch), then asks again for text/uri-list.
    VirtualStreamNeeded { generation: u64, indexes: Vec<u32> },
}

/// One staged virtual file: real bytes under the
/// seat-owned staging dir, ready for uri-list paste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFile {
    pub generation: u64,
    pub index: u32,
    pub path: PathBuf,
    pub bytes: u64,
    pub staged_at: std::time::SystemTime,
}

/// Staging cleanup outcome: exact counts, never a
/// claim about files outside the seat-owned dir.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StagingCleanup {
    pub removed_files: usize,
    pub removed_orphans: usize,
    pub removed_bytes: u64,
    pub skipped: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoveOutcome { Removed, Skipped }

/// Delete one path only when it is a regular
/// non-symlink file strictly under root with every
/// parent component a real directory (no symlink
/// hop), and not protected. Anything else: Skipped,
/// nothing deleted, never followed.
fn safe_remove_staged(
    root: &Path, path: &Path, protected: &[PathBuf],
) -> RemoveOutcome {
    if protected.contains(&path.to_path_buf()) {
        return RemoveOutcome::Skipped;
    }
    let Ok(rel) = path.strip_prefix(root) else {
        return RemoveOutcome::Skipped;
    };
    if rel.as_os_str().is_empty() {
        return RemoveOutcome::Skipped;
    }
    let mut cur = root.to_path_buf();
    let comps: Vec<_> = rel.components().collect();
    for comp in &comps[..comps.len() - 1] {
        cur.push(comp);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if !m.file_type().is_symlink() && m.is_dir() => {}
            _ => return RemoveOutcome::Skipped,
        }
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) if !m.file_type().is_symlink() && m.is_file() => {}
        _ => return RemoveOutcome::Skipped,
    }
    match std::fs::remove_file(path) {
        Ok(()) => RemoveOutcome::Removed,
        Err(_) => RemoveOutcome::Skipped,
    }
}

#[derive(Debug, Clone)]
struct HostVirtualFile {
    name: String,
    path: PathBuf,
    size: u64,
}

#[derive(Debug)]
struct HostVirtualProducer {
    generation: u64,
    files: Vec<HostVirtualFile>,
    index: usize,
    ticket: Option<u64>,
    seq: u64,
    offset: u64,
    file: Option<std::fs::File>,
    pending: Option<Vec<u8>>,
    finished: bool,
}

/// Host virtual pump outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostVirtualPump {
    /// Seat queue full or index awaiting guest drain:
    /// guest pulls, then pump again.
    WaitingPull { index: u32 },
    /// Every index finished and drained exact in seat.
    Complete,
}

#[derive(Debug)]
struct StagingActive {
    ticket: u64,
    index: u32,
    generation: u64,
    temp_path: PathBuf,
    final_path: PathBuf,
    file: std::fs::File,
    received: u64,
}

/// Host bridge metadata beside the one svc85 state. The
/// bridge owns no clipboard truth of its own: every verb
/// takes the shared `SeatClipboard` (the same instance
/// vmci-seat answers svc85 with) plus the armed
/// session+user, so host and guest meet in one state.
#[derive(Debug)]
pub struct HostWaylandBridge {
    last_sequence: Option<u64>,
    origin: Origin,
    host_mimes: Vec<&'static str>,
    /// Explicit shared-root config for CF_HDROP edge
    /// translation; None = verbatim-only, guest drive/UNC
    /// paths refuse at uri-list conversion (no fake map).
    shared_root: Option<SharedRoot>,
    /// Explicit seat-owned staging dir for virtual-file
    /// materialization; None = bytes transit the seat
    /// stream counted/hashed only, nothing written.
    staging_dir: Option<PathBuf>,
    staging_active: Option<StagingActive>,
    staged: Vec<StagedFile>,
    staging_ttl: std::time::Duration,
    staging_max_files: usize,
    staging_max_bytes: u64,
    host_virtual: Option<HostVirtualProducer>,
    pub calls: usize,
}

impl Default for HostWaylandBridge {
    fn default() -> Self {
        Self {
            last_sequence: None,
            origin: Origin::None,
            host_mimes: Vec::new(),
            shared_root: None,
            staging_dir: None,
            staging_active: None,
            staged: Vec::new(),
            staging_ttl: std::time::Duration::from_secs(3600),
            staging_max_files: 256,
            staging_max_bytes: 256 * 1024 * 1024,
            host_virtual: None,
            calls: 0,
        }
    }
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
        if clip.formats().contains(&Format::Hdrop)
            || (clip
                .formats()
                .contains(&Format::FileGroupDescriptorW)
                && clip.formats().contains(&Format::FileContents))
        {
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
        if format == Format::Hdrop
            && !clip.formats().contains(&Format::Hdrop)
            && clip
                .formats()
                .contains(&Format::FileGroupDescriptorW)
            && clip.formats().contains(&Format::FileContents)
        {
            return self.answer_virtual_send(clip, session, user);
        }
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

    /// Configure (or clear) the explicit seat-owned
    /// staging dir virtual files materialize under. The
    /// dir must already exist, be absolute, and not be a
    /// symlink itself; it is canonicalized once here and
    /// every staged path is built component by component
    /// under it. Clearing discards any partial staging.
    pub fn set_staging_dir(
        &mut self,
        dir: Option<PathBuf>,
    ) -> Result<()> {
        self.staging_discard();
        match dir {
            None => {
                self.staging_dir = None;
                Ok(())
            }
            Some(d) => {
                if !d.is_absolute() {
                    return Err(Error::Staging(
                        "staging dir must be an absolute path",
                    ));
                }
                let meta = std::fs::symlink_metadata(&d).map_err(|_| {
                    Error::Staging("staging dir does not exist")
                })?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(Error::Staging(
                        "staging dir is not a real directory",
                    ));
                }
                let canon = d.canonicalize().map_err(|_| {
                    Error::Staging("staging dir cannot be resolved")
                })?;
                self.staging_dir = Some(canon);
                Ok(())
            }
        }
    }

    pub fn staging_dir(&self) -> Option<&Path> {
        self.staging_dir.as_deref()
    }

    /// Staged files at the clipboard's current generation.
    pub fn staged_files(&self, clip: &SeatClipboard) -> Vec<StagedFile> {
        self.staged
            .iter()
            .filter(|f| f.generation == clip.generation())
            .cloned()
            .collect()
    }

    /// Descriptor indexes not yet staged at this
    /// generation; None = no descriptor recorded.
    pub fn virtual_pending_indexes(
        &self,
        clip: &SeatClipboard,
    ) -> Option<Vec<u32>> {
        let files = clip.virtual_files()?;
        let staged: Vec<u32> = self
            .staged_files(clip)
            .iter()
            .map(|f| f.index)
            .collect();
        Some(
            (0..files.len() as u32)
                .filter(|i| !staged.contains(i))
                .collect(),
        )
    }

    fn answer_virtual_send(
        &mut self,
        clip: &mut SeatClipboard,
        session: u32,
        user: &str,
    ) -> Result<HostSend> {
        let Some(files) = clip.virtual_files() else {
            // Paste-time descriptor fetch (delayed render):
            // nothing was copied at advertisement.
            if let Some(t) = clip.pending_ticket() {
                if t.format == Format::FileGroupDescriptorW
                    && t.generation == clip.generation()
                {
                    return Ok(HostSend::RenderRequested {
                        ticket: t.id,
                        generation: t.generation,
                    });
                }
                return Err(Error::Seat(
                    seat_clipboard::Error::RenderAlreadyPending,
                ));
            }
            let ticket = clip.request_render(
                session,
                user,
                Format::FileGroupDescriptorW,
                clip.generation(),
            )?;
            self.origin = Origin::Guest;
            return Ok(HostSend::RenderRequested {
                ticket: ticket.id,
                generation: ticket.generation,
            });
        };
        let pending = self.virtual_pending_indexes(clip).unwrap();
        if !pending.is_empty() {
            return Ok(HostSend::VirtualStreamNeeded {
                generation: clip.generation(),
                indexes: pending,
            });
        }
        let staged = self.staged_files(clip);
        if staged.len() != files.len() {
            return Err(Error::Staging(
                "staged set does not match the descriptor",
            ));
        }
        let mut paths: Vec<String> = Vec::with_capacity(files.len());
        for i in 0..files.len() as u32 {
            let f = staged
                .iter()
                .find(|f| f.index == i)
                .ok_or(Error::Staging("staged index missing"))?;
            paths.push(
                f.path
                    .to_str()
                    .ok_or(Error::Staging("staged path not UTF-8"))?
                    .to_string(),
            );
        }
        let refs: Vec<&str> = paths.iter().map(|p| p.as_str()).collect();
        let list = encode_file_list(&refs).map_err(|_| {
            Error::Staging("staged path cannot be a seat file list")
        })?;
        Ok(HostSend::Bytes(file_list_to_uri_list(&list)?))
    }

    /// Sink: core accepted stream-begin. Opens the
    /// staging temp file (component-wise under the
    /// staging dir, symlink components and existing final
    /// files refused). Ok(false) = no staging dir, bytes
    /// transit counted only, no materialization claimed.
    /// Err = caller must abort the core stream whole.
    pub fn staging_begin(&mut self, clip: &SeatClipboard) -> Result<bool> {
        let Some(root) = self.staging_dir.clone() else {
            return Ok(false);
        };
        self.staging_discard();
        let ticket = clip
            .active_stream()
            .ok_or(Error::Staging("no active stream to stage"))?;
        let files = clip
            .virtual_files()
            .ok_or(Error::Staging("no descriptor recorded"))?;
        let name = &files
            .get(ticket.index as usize)
            .ok_or(Error::Staging("stream index out of range"))?
            .name;
        // Descriptor names are already sanitized relative
        // backslash components; re-check at the sink so a
        // path can never escape by construction here.
        if !seat_clipboard::valid_virtual_name(name) {
            return Err(Error::Staging("virtual name refused at staging"));
        }
        let mut dir = root.clone();
        dir.push(format!("generation-{}", ticket.generation));
        let comps: Vec<&str> = name.split('\\').collect();
        for comp in &comps[..comps.len() - 1] {
            dir.push(comp);
        }
        // Create/check each dir component: an existing
        // symlink component refuses whole.
        let mut cur = root.clone();
        for comp in dir
            .strip_prefix(&root)
            .map_err(|_| Error::Staging("staging path escapes"))?
            .components()
        {
            cur.push(comp);
            match std::fs::symlink_metadata(&cur) {
                Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                    return Err(Error::Staging(
                        "staging component is a symlink or not a directory",
                    ));
                }
                Ok(_) => {}
                Err(_) => std::fs::create_dir(&cur).map_err(|_| {
                    Error::Staging("staging directory cannot be created")
                })?,
            }
        }
        let final_path = dir.join(comps[comps.len() - 1]);
        if std::fs::symlink_metadata(&final_path).is_ok() {
            return Err(Error::Staging(
                "staged file already exists, refusing overwrite",
            ));
        }
        let temp_path = dir.join(format!(
            ".{}.part-{}",
            comps[comps.len() - 1],
            ticket.id
        ));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(|_| Error::Staging("staging temp file cannot be created"))?;
        self.staging_active = Some(StagingActive {
            ticket: ticket.id,
            index: ticket.index,
            generation: ticket.generation,
            temp_path,
            final_path,
            file,
            received: 0,
        });
        Ok(true)
    }

    /// Sink: core accepted one chunk; write it now,
    /// incrementally. Err = caller aborts the stream and
    /// the partial temp file is discarded here.
    pub fn staging_chunk(&mut self, chunk: &WireStreamChunk) -> Result<bool> {
        let Some(active) = &mut self.staging_active else {
            return Ok(self.staging_dir.is_none());
        };
        if active.ticket != chunk.ticket
            || active.received != chunk.offset
        {
            self.staging_discard();
            return Err(Error::Staging("staging chunk does not match the stream"));
        }
        if active.file.write_all(&chunk.bytes).is_err() {
            self.staging_discard();
            return Err(Error::Staging("staging write failed"));
        }
        active.received += chunk.bytes.len() as u64;
        Ok(true)
    }

    /// Sink: core finished the stream exact. Sync and
    /// rename temp -> final (never overwrite), record
    /// the staged file for uri-list paste.
    pub fn staging_finish(
        &mut self,
        done: &CompletedStream,
    ) -> Result<Option<PathBuf>> {
        let Some(active) = self.staging_active.take() else {
            return Ok(None);
        };
        if active.index != done.index
            || active.generation != done.generation
            || active.received != done.total
        {
            let _ = std::fs::remove_file(&active.temp_path);
            return Err(Error::Staging(
                "staged bytes do not match the finished stream",
            ));
        }
        if active.file.sync_all().is_err() {
            let _ = std::fs::remove_file(&active.temp_path);
            return Err(Error::Staging("staging sync failed"));
        }
        drop(active.file);
        if std::fs::symlink_metadata(&active.final_path).is_ok()
            || std::fs::rename(&active.temp_path, &active.final_path).is_err()
        {
            let _ = std::fs::remove_file(&active.temp_path);
            return Err(Error::Staging(
                "staged file cannot be put in place without overwrite",
            ));
        }
        let path = active.final_path.clone();
        self.staged
            .retain(|f| !(f.generation == done.generation && f.index == done.index));
        self.staged.push(StagedFile {
            generation: done.generation,
            index: done.index,
            path: path.clone(),
            bytes: done.total,
            staged_at: std::time::SystemTime::now(),
        });
        // Bounded cleanup after each finish: stale
        // generations/TTL/excess die here, current
        // generation's fresh files stay.
        let _ = self.staging_cleanup(
            Some(done.generation),
            std::time::SystemTime::now());
        Ok(Some(path))
    }

    /// Configure staging cleanup bounds: TTL, max staged
    /// file count, max staged bytes. Defaults 3600s /
    /// 256 files / 256 MiB. Out-of-bound policy refuses
    /// whole, previous policy kept.
    pub fn set_staging_policy(
        &mut self, ttl: std::time::Duration,
        max_files: usize, max_bytes: u64,
    ) -> Result<()> {
        if ttl.is_zero()
            || ttl > std::time::Duration::from_secs(7 * 24 * 3600)
            || max_files == 0 || max_files > 4096
            || max_bytes == 0 || max_bytes > 1024 * 1024 * 1024
        {
            return Err(Error::Staging(
                "staging policy outside bounded limits",
            ));
        }
        self.staging_ttl = ttl;
        self.staging_max_files = max_files;
        self.staging_max_bytes = max_bytes;
        Ok(())
    }

    /// Bounded staging cleanup, seat-owned dir only.
    /// Relevance plain: staged virtual files must not
    /// leak across generations or grow without bound,
    /// else the one-profile clipboard fills the disk.
    /// Removes, oldest first: recorded staged files from
    /// a stale generation, past TTL, or over the
    /// count/byte bounds; orphan temp files (`.part-`)
    /// and unrecorded generation-dir files past TTL.
    /// Symlink-safe exact: every path is checked
    /// component-wise under the canonical staging root
    /// with symlink_metadata; symlinks, non-regular
    /// files, outside-root records, and the active
    /// staging temp/final are never deleted (counted
    /// skipped). Scan and removals are bounded; empty
    /// generation dirs are removed. No staging dir =
    /// zero report, nothing owned, nothing deleted.
    pub fn staging_cleanup(
        &mut self, current_generation: Option<u64>,
        now: std::time::SystemTime,
    ) -> Result<StagingCleanup> {
        let Some(root) = self.staging_dir.clone() else {
            return Ok(StagingCleanup::default());
        };
        Ok(self.staging_cleanup_in(&root, current_generation, now))
    }

    fn staging_cleanup_in(
        &mut self, root: &Path,
        current_generation: Option<u64>,
        now: std::time::SystemTime,
    ) -> StagingCleanup {
        let mut report = StagingCleanup::default();
        let active_paths: Vec<PathBuf> = self.staging_active
            .as_ref()
            .map(|a| vec![a.temp_path.clone(), a.final_path.clone()])
            .unwrap_or_default();
        // Recorded files: stale generation / TTL first.
        let mut keep: Vec<StagedFile> = Vec::new();
        let mut recorded = std::mem::take(&mut self.staged);
        recorded.sort_by_key(|f| f.staged_at);
        for f in recorded {
            let stale_gen = current_generation
                .map_or(false, |g| f.generation != g);
            let expired = now.duration_since(f.staged_at)
                .map_or(false, |age| age > self.staging_ttl);
            if stale_gen || expired {
                match safe_remove_staged(root, &f.path, &active_paths) {
                    RemoveOutcome::Removed => {
                        report.removed_files += 1;
                        report.removed_bytes += f.bytes;
                    }
                    RemoveOutcome::Skipped => {
                        report.skipped += 1;
                    }
                }
            } else {
                keep.push(f);
            }
        }
        // Count/byte bounds: oldest first.
        while keep.len() > self.staging_max_files
            || keep.iter().map(|f| f.bytes).sum::<u64>()
                > self.staging_max_bytes
        {
            let f = keep.remove(0);
            match safe_remove_staged(root, &f.path, &active_paths) {
                RemoveOutcome::Removed => {
                    report.removed_files += 1;
                    report.removed_bytes += f.bytes;
                }
                RemoveOutcome::Skipped => report.skipped += 1,
            }
        }
        self.staged = keep;
        // Orphan scan, bounded entries/depth/removals.
        let recorded_paths: Vec<PathBuf> =
            self.staged.iter().map(|f| f.path.clone()).collect();
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
        let mut scanned = 0usize;
        let mut dirs: Vec<PathBuf> = Vec::new();
        while let Some((dir, depth)) = stack.pop() {
            if scanned >= 4096 || report.removed_orphans >= 1024 {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                scanned += 1;
                if scanned >= 4096 {
                    break;
                }
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path)
                else { continue };
                if meta.file_type().is_symlink() {
                    report.skipped += 1;
                    continue;
                }
                if meta.is_dir() {
                    if depth < 8 {
                        dirs.push(path.clone());
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                if !meta.is_file()
                    || recorded_paths.contains(&path)
                    || active_paths.contains(&path)
                {
                    continue;
                }
                let name = path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let is_temp = name.starts_with('.')
                    && name.contains(".part-");
                let in_generation = path.strip_prefix(root)
                    .map(|rel| rel.components().next()
                        .map(|c| c.as_os_str()
                            .to_string_lossy()
                            .starts_with("generation-"))
                        .unwrap_or(false))
                    .unwrap_or(false);
                if !is_temp && !in_generation {
                    continue;
                }
                let stale_generation = current_generation
                    .map_or(false, |g| {
                        path.strip_prefix(root).ok()
                            .and_then(|rel| rel.components().next())
                            .map(|c| c.as_os_str()
                                .to_string_lossy().into_owned())
                            .and_then(|name| name
                                .strip_prefix("generation-")
                                .and_then(|n| n.parse::<u64>().ok()))
                            .map_or(false, |gen| gen != g)
                    });
                let expired = stale_generation
                    || meta.modified().ok()
                    .and_then(|m| now.duration_since(m).ok())
                    .map_or(false, |age| age > self.staging_ttl);
                if !expired && !is_temp {
                    continue;
                }
                if expired {
                    match safe_remove_staged(root, &path, &active_paths) {
                        RemoveOutcome::Removed => {
                            report.removed_orphans += 1;
                            report.removed_bytes += meta.len();
                        }
                        RemoveOutcome::Skipped => report.skipped += 1,
                    }
                }
            }
        }
        // Empty dirs under root, deepest first, bounded.
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for d in dirs.into_iter().take(1024) {
            if d != root {
                let _ = std::fs::remove_dir(&d);
            }
        }
        report
    }

    /// Begin a host->guest virtual-file copy: validate
    /// every host file first (absolute, regular,
    /// non-symlink, size caps, sanitized relative
    /// descriptor name), advertise
    /// FileGroupDescriptorW+FileContents, host-supply
    /// the descriptor with declared sizes. Chunks move
    /// only via host_virtual_pump into the bounded seat
    /// pull queue; the guest IDataObject pulls them.
    /// Refusal whole before advertise on any bad file.
    pub fn host_virtual_begin(
        &mut self, clip: &mut SeatClipboard,
        session: u32, user: &str,
        files: &[(String, PathBuf)],
    ) -> Result<u64> {
        self.calls += 1;
        if self.host_virtual.is_some() {
            return Err(Error::Staging(
                "host virtual copy already in progress",
            ));
        }
        if files.is_empty()
            || files.len() > seat_clipboard::MAX_VIRTUAL_FILES
        {
            return Err(Error::Staging(
                "host virtual file count outside 1..=64",
            ));
        }
        let mut validated = Vec::with_capacity(files.len());
        let mut total: u64 = 0;
        for (name, path) in files {
            if !seat_clipboard::valid_virtual_name(name)
                || !path.is_absolute()
            {
                return Err(Error::Staging(
                    "host virtual name or path refused",
                ));
            }
            let meta = std::fs::symlink_metadata(path)
                .map_err(|_| Error::Staging(
                    "host virtual file does not exist"))?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(Error::Staging(
                    "host virtual file is not a regular file",
                ));
            }
            if meta.len() > seat_clipboard::MAX_VIRTUAL_FILE_BYTES {
                return Err(Error::Staging(
                    "host virtual file over the per-file cap",
                ));
            }
            total += meta.len();
            if total > seat_clipboard::MAX_VIRTUAL_TOTAL_BYTES {
                return Err(Error::Staging(
                    "host virtual files over the total cap",
                ));
            }
            validated.push(HostVirtualFile {
                name: name.clone(), path: path.clone(),
                size: meta.len(),
            });
        }
        let descriptor = seat_clipboard::build_file_group_descriptor(
            &validated.iter().map(|f| seat_clipboard::VirtualFile {
                name: f.name.clone(), size: Some(f.size),
                attributes: 0x80,
            }).collect::<Vec<_>>(),
        ).map_err(|_| Error::Staging(
            "host virtual descriptor refused"))?;
        let generation = clip.advertise(session, user, &[
            Format::FileGroupDescriptorW, Format::FileContents,
        ])?;
        if let Err(e) = clip.host_supply(session, user,
            Format::FileGroupDescriptorW, generation, &descriptor)
        {
            return Err(Error::Seat(e));
        }
        self.origin = Origin::Host;
        self.host_mimes.clear();
        self.host_virtual = Some(HostVirtualProducer {
            generation, files: validated, index: 0,
            ticket: None, seq: 0, offset: 0,
            file: None, pending: None, finished: false,
        });
        Ok(generation)
    }

    /// Pump host virtual chunks into the seat pull queue
    /// until the queue is full (WaitingPull: guest must
    /// pull, call again after), an index finishes and
    /// awaits drain, or every index completed in the
    /// seat (Complete). File shrink/grow, generation
    /// move, or seat refusal aborts whole: active host
    /// stream aborted, producer discarded, exact error,
    /// no partial success claimed.
    pub fn host_virtual_pump(
        &mut self, clip: &mut SeatClipboard,
        session: u32, user: &str,
    ) -> Result<HostVirtualPump> {
        use std::io::Read as _;
        self.calls += 1;
        let Some(prod) = &self.host_virtual else {
            return Err(Error::Staging(
                "no host virtual copy in progress"));
        };
        if clip.generation() != prod.generation {
            self.host_virtual = None;
            return Err(Error::Staging(
                "host virtual generation superseded, producer discarded"));
        }
        loop {
            let prod = self.host_virtual.as_mut().unwrap();
            if prod.index >= prod.files.len() {
                self.host_virtual = None;
                return Ok(HostVirtualPump::Complete);
            }
            if prod.ticket.is_none() {
                let f = &prod.files[prod.index];
                let ticket = match clip.host_stream_begin(
                    session, user, prod.generation,
                    prod.index as u32, f.size)
                {
                    Ok(t) => t,
                    Err(e) => {
                        self.host_virtual = None;
                        return Err(Error::Seat(e));
                    }
                };
                let file = match std::fs::File::open(&f.path) {
                    Ok(file) => file,
                    Err(_) => {
                        let _ = clip.host_stream_abort(
                            session, user, ticket.id);
                        self.host_virtual = None;
                        return Err(Error::Staging(
                            "host virtual file cannot be opened"));
                    }
                };
                prod.ticket = Some(ticket.id);
                prod.seq = 0;
                prod.offset = 0;
                prod.file = Some(file);
                prod.finished = false;
            }
            let prod = self.host_virtual.as_mut().unwrap();
            if prod.finished {
                let done = clip.completed_host_streams().iter()
                    .any(|c| c.index == prod.index as u32
                        && c.generation == prod.generation);
                if done {
                    prod.index += 1;
                    prod.ticket = None;
                    prod.file = None;
                    continue;
                }
                if clip.active_host_stream().is_none() {
                    self.host_virtual = None;
                    return Err(Error::Staging(
                        "host virtual stream aborted by guest pull"));
                }
                return Ok(HostVirtualPump::WaitingPull {
                    index: prod.index as u32,
                });
            }
            if let Some((_, _, queued, _)) = clip.host_stream_state() {
                if queued
                    >= seat_clipboard::MAX_HOST_STREAM_QUEUED_CHUNKS
                {
                    return Ok(HostVirtualPump::WaitingPull {
                        index: prod.index as u32,
                    });
                }
            }
            let prod = self.host_virtual.as_mut().unwrap();
            let size = prod.files[prod.index].size;
            if prod.offset == size {
                let ticket = prod.ticket.unwrap();
                if let Err(e) = clip.host_stream_finish(
                    session, user, ticket, size)
                {
                    self.host_virtual = None;
                    return Err(Error::Seat(e));
                }
                prod.finished = true;
                continue;
            }
            if prod.pending.is_none() {
                let want = ((size - prod.offset) as usize)
                    .min(seat_clipboard::MAX_STREAM_CHUNK_BYTES);
                let mut buf = vec![0u8; want];
                let read = prod.file.as_mut().unwrap()
                    .read_exact(&mut buf);
                if read.is_err() {
                    let ticket = prod.ticket.unwrap();
                    let _ = clip.host_stream_abort(
                        session, user, ticket);
                    self.host_virtual = None;
                    return Err(Error::Staging(
                        "host virtual file shrank or read failed, stream aborted"));
                }
                prod.pending = Some(buf);
            }
            let prod = self.host_virtual.as_mut().unwrap();
            let buf = prod.pending.take().unwrap();
            let (ticket, seq, offset) =
                (prod.ticket.unwrap(), prod.seq, prod.offset);
            match clip.host_stream_chunk(
                session, user, ticket, seq, offset, &buf)
            {
                Ok(_) => {
                    let prod = self.host_virtual.as_mut().unwrap();
                    prod.seq += 1;
                    prod.offset += buf.len() as u64;
                }
                Err(e) => {
                    // Queue-full is backpressure, keep the
                    // chunk pending; anything else aborted
                    // in the seat already.
                    if clip.active_host_stream().is_some() {
                        let prod = self.host_virtual.as_mut().unwrap();
                        prod.pending = Some(buf);
                        return Ok(HostVirtualPump::WaitingPull {
                            index: prod.index as u32,
                        });
                    }
                    self.host_virtual = None;
                    return Err(Error::Seat(e));
                }
            }
        }
    }

    /// Abort a host virtual copy whole: seat queue
    /// discarded, producer dropped. No producer = exact
    /// refusal, nothing changes.
    pub fn host_virtual_abort(
        &mut self, clip: &mut SeatClipboard,
        session: u32, user: &str,
    ) -> Result<()> {
        let Some(prod) = self.host_virtual.take() else {
            return Err(Error::Staging(
                "no host virtual copy in progress"));
        };
        if let Some(ticket) = prod.ticket {
            if clip.active_host_stream()
                .map_or(false, |t| t.id == ticket)
            {
                clip.host_stream_abort(session, user, ticket)?;
            }
        }
        Ok(())
    }

    /// Discard any partial staging temp file whole.
    pub fn staging_discard(&mut self) {
        if let Some(active) = self.staging_active.take() {
            drop(active.file);
            let _ = std::fs::remove_file(&active.temp_path);
        }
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


    fn staging_temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rt-clip-staging-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn virtual_files_stage_and_paste_as_uri_list() {
        use seat_clipboard::{
            build_file_group_descriptor, VirtualFile,
            MAX_STREAM_CHUNK_BYTES,
        };
        let dir = staging_temp("paste");
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        host.set_staging_dir(Some(dir.clone())).unwrap();
        let g = clip
            .advertise(
                1,
                "mikal",
                &[Format::FileGroupDescriptorW, Format::FileContents],
            )
            .unwrap();
        assert_eq!(host.guest_offer_mimes(&clip), [MIME_URI_LIST]);
        // Paste ask first fetches the descriptor (delayed
        // render), nothing was copied at advertisement.
        match host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST) {
            Ok(HostSend::RenderRequested { ticket, generation }) => {
                assert_eq!(generation, g);
                let desc = build_file_group_descriptor(&[
                    VirtualFile {
                        name: "notes final.txt".into(),
                        size: Some(40000),
                        attributes: 0,
                    },
                    VirtualFile {
                        name: r"sub\empty.bin".into(),
                        size: Some(0),
                        attributes: 0,
                    },
                ])
                .unwrap();
                clip.supply_render(1, "mikal", ticket, &desc).unwrap();
            }
            other => panic!("expected descriptor render, got {other:?}"),
        }
        // Then per-index streams are needed, exact indexes.
        assert_eq!(
            host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST),
            Ok(HostSend::VirtualStreamNeeded {
                generation: g,
                indexes: vec![0, 1],
            })
        );
        let data: Vec<u8> = (0..40000u32).map(|i| (i % 253) as u8).collect();
        let ticket = clip.stream_begin(1, "mikal", g, 0, 40000).unwrap();
        assert!(host.staging_begin(&clip).unwrap());
        let mut seq = 0u64;
        for chunk in data.chunks(MAX_STREAM_CHUNK_BYTES) {
            let offset = seq * MAX_STREAM_CHUNK_BYTES as u64;
            clip.stream_chunk(1, "mikal", ticket.id, seq, offset, chunk)
                .unwrap();
            host.staging_chunk(&WireStreamChunk {
                ticket: ticket.id,
                seq,
                offset,
                bytes: chunk.to_vec(),
            })
            .unwrap();
            seq += 1;
        }
        let done = clip.stream_finish(1, "mikal", ticket.id, 40000).unwrap();
        let staged = host.staging_finish(&done).unwrap().unwrap();
        assert_eq!(std::fs::read(&staged).unwrap(), data);
        assert!(staged.starts_with(&dir));
        let ticket = clip.stream_begin(1, "mikal", g, 1, 0).unwrap();
        assert!(host.staging_begin(&clip).unwrap());
        let done = clip.stream_finish(1, "mikal", ticket.id, 0).unwrap();
        let staged2 = host.staging_finish(&done).unwrap().unwrap();
        assert_eq!(std::fs::read(&staged2).unwrap(), Vec::<u8>::new());
        // Uri-list paste points at the real staged files.
        match host.answer_host_send(&mut clip, 1, "mikal", MIME_URI_LIST) {
            Ok(HostSend::Bytes(uri)) => {
                let text = String::from_utf8(uri).unwrap();
                assert!(text.contains("notes%20final.txt"), "{text}");
                assert!(text.contains("sub/empty.bin"), "{text}");
                assert_eq!(text.matches("file://").count(), 2);
            }
            other => panic!("expected uri-list bytes, got {other:?}"),
        }
        assert!(!host.established());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn staging_refusals_abort_and_no_overwrite() {
        use seat_clipboard::{build_file_group_descriptor, VirtualFile};
        let dir = staging_temp("refuse");
        let mut host = HostWaylandBridge::new();
        // Relative / missing staging dirs refuse whole.
        assert!(host.set_staging_dir(Some(PathBuf::from("relative"))).is_err());
        assert!(host
            .set_staging_dir(Some(dir.join("missing")))
            .is_err());
        host.set_staging_dir(Some(dir.clone())).unwrap();
        let mut clip = armed();
        let g = clip
            .advertise(
                1,
                "mikal",
                &[Format::FileGroupDescriptorW, Format::FileContents],
            )
            .unwrap();
        let desc = build_file_group_descriptor(&[VirtualFile {
            name: "a.txt".into(),
            size: Some(3),
            attributes: 0,
        }])
        .unwrap();
        clip.host_supply(1, "mikal", Format::FileGroupDescriptorW, g, &desc)
            .unwrap();
        // Abort discards the partial temp file whole.
        let ticket = clip.stream_begin(1, "mikal", g, 0, 3).unwrap();
        assert!(host.staging_begin(&clip).unwrap());
        clip.stream_chunk(1, "mikal", ticket.id, 0, 0, b"ab").unwrap();
        host.staging_chunk(&WireStreamChunk {
            ticket: ticket.id,
            seq: 0,
            offset: 0,
            bytes: b"ab".to_vec(),
        })
        .unwrap();
        clip.stream_abort(1, "mikal", ticket.id).unwrap();
        host.staging_discard();
        let gen_dir = dir.join(format!("generation-{g}"));
        assert_eq!(std::fs::read_dir(&gen_dir).unwrap().count(), 0);
        // Finish stages; a second stream of the same index
        // refuses overwrite at staging_begin.
        let ticket = clip.stream_begin(1, "mikal", g, 0, 3).unwrap();
        assert!(host.staging_begin(&clip).unwrap());
        clip.stream_chunk(1, "mikal", ticket.id, 0, 0, b"abc").unwrap();
        host.staging_chunk(&WireStreamChunk {
            ticket: ticket.id,
            seq: 0,
            offset: 0,
            bytes: b"abc".to_vec(),
        })
        .unwrap();
        let done = clip.stream_finish(1, "mikal", ticket.id, 3).unwrap();
        host.staging_finish(&done).unwrap();
        let ticket = clip.stream_begin(1, "mikal", g, 0, 3).unwrap();
        assert!(matches!(
            host.staging_begin(&clip),
            Err(Error::Staging(_))
        ));
        clip.stream_abort(1, "mikal", ticket.id).unwrap();
        // No staging dir: sink claims no materialization.
        host.set_staging_dir(None).unwrap();
        let ticket = clip.stream_begin(1, "mikal", g, 0, 3).unwrap();
        assert!(!host.staging_begin(&clip).unwrap());
        clip.stream_abort(1, "mikal", ticket.id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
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
    fn host_virtual_producer_pumps_and_guest_pulls_exact() {
        let dir = staging_temp("hostvirt");
        let big: Vec<u8> = (0..200_000u32)
            .map(|i| (i % 241) as u8).collect();
        std::fs::write(dir.join("big.bin"), &big).unwrap();
        std::fs::write(dir.join("note.txt"), b"hello guest").unwrap();
        let mut clip = armed();
        let mut host = HostWaylandBridge::new();
        // Bad inputs refuse whole before advertise.
        assert!(host.host_virtual_begin(&mut clip, 1, "mikal",
            &[("../evil".into(), dir.join("big.bin"))]).is_err());
        assert!(host.host_virtual_begin(&mut clip, 1, "mikal",
            &[("x.bin".into(), dir.join("missing"))]).is_err());
        assert_eq!(clip.generation(), 0);
        let g = host.host_virtual_begin(&mut clip, 1, "mikal", &[
            ("big.bin".into(), dir.join("big.bin")),
            (r"sub\note.txt".into(), dir.join("note.txt")),
        ]).unwrap();
        assert!(clip.descriptor_host_origin());
        // Pump/pull interleave until complete, bytes exact.
        let mut got: Vec<Vec<u8>> = vec![Vec::new(), Vec::new()];
        let mut index = 0u32;
        loop {
            match host.host_virtual_pump(&mut clip, 1, "mikal").unwrap() {
                HostVirtualPump::Complete => break,
                HostVirtualPump::WaitingPull { index: i } => {
                    index = i;
                    loop {
                        let pull = clip.host_stream_pull(
                            1, "mikal", g, index,
                            got[index as usize].len() as u64,
                            16384);
                        match pull {
                            Ok(p) if p.eof => break,
                            Ok(p) => got[index as usize]
                                .extend_from_slice(&p.bytes),
                            Err(_) => break, // would-block: pump more
                        }
                    }
                }
            }
        }
        assert_eq!(got[0], big);
        assert_eq!(got[1], b"hello guest");
        assert_eq!(clip.completed_host_streams().len(), 2);
        assert!(!host.established());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn staging_cleanup_ttl_stale_excess_symlink_orphan() {
        let dir = staging_temp("cleanup");
        let outside = staging_temp("cleanup-outside");
        std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
        let mut host = HostWaylandBridge::new();
        host.set_staging_dir(Some(dir.clone())).unwrap();
        host.set_staging_policy(
            std::time::Duration::from_secs(60), 2, 1024).unwrap();
        assert!(host.set_staging_policy(
            std::time::Duration::ZERO, 2, 1024).is_err());
        let now = std::time::SystemTime::now();
        let old = now - std::time::Duration::from_secs(3600);
        let mk = |rel: &str, bytes: &[u8]| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            p
        };
        // Recorded: stale-gen, expired, fresh x3 (excess).
        let stale = mk("generation-1/a.bin", b"stale");
        let expired = mk("generation-2/b.bin", b"expired");
        let fresh1 = mk("generation-2/c.bin", b"1111");
        let fresh2 = mk("generation-2/d.bin", b"2222");
        let fresh3 = mk("generation-2/e.bin", b"3333");
        // Symlink recorded + outside record: never deleted.
        let link = dir.join("generation-2/link.bin");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.join("keep.txt"), &link)
            .unwrap();
        host.staged = vec![
            StagedFile { generation: 1, index: 0, path: stale.clone(),
                bytes: 5, staged_at: now },
            StagedFile { generation: 2, index: 1, path: expired.clone(),
                bytes: 7, staged_at: old },
            StagedFile { generation: 2, index: 2, path: fresh1.clone(),
                bytes: 4, staged_at: now },
            StagedFile { generation: 2, index: 3, path: fresh2.clone(),
                bytes: 4, staged_at: now },
            StagedFile { generation: 2, index: 4, path: fresh3.clone(),
                bytes: 4, staged_at: now },
            StagedFile { generation: 1, index: 5, path: link.clone(),
                bytes: 4, staged_at: now },
            StagedFile { generation: 1, index: 6,
                path: outside.join("keep.txt"),
                bytes: 4, staged_at: now },
        ];
        // Orphan temp (expired by mtime trick: policy TTL
        // vs now+2h) + unrecorded generation file.
        let orphan = mk("generation-2/.x.bin.part-9", b"orphan");
        let unrec = mk("generation-2/unrecorded.bin", b"unrec");
        let future = now + std::time::Duration::from_secs(7200);
        let report = host.staging_cleanup(Some(2), future).unwrap();
        assert!(!stale.exists() && !expired.exists());
        assert!(!orphan.exists() && !unrec.exists());
        // Excess bound 2: at most 2 recorded remain, and
        // TTL at future time expired the fresh ones too.
        assert!(host.staged.len() <= 2);
        assert!(report.removed_files >= 2);
        assert!(report.removed_orphans >= 2);
        assert!(report.skipped >= 1);
        // Outside + symlink target untouched.
        assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(),
            b"keep");
        #[cfg(unix)]
        assert!(std::fs::symlink_metadata(&link).is_ok());
        // No staging dir: zero report.
        host.set_staging_dir(None).unwrap();
        assert_eq!(host.staging_cleanup(Some(2), now).unwrap(),
            StagingCleanup::default());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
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
