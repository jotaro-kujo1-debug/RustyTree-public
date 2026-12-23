//! lx-direct: direct LiberNT-kernel-to-Linux communication path.
//!
//! LXRun/WSL1 shape, inverted. In WSL1 the NT kernel forwards Linux
//! syscalls from pico processes to lxcore.sys, a clean-room Linux ABI
//! living in a kernel driver, with the LXSS Manager as broker. Here
//! Linux is boss underneath and the NT side (LiberNT DLLs under
//! ntlayer today, LiberNT kernel in the pod later) is the pico side:
//! its stateful questions (registry, events) go to a seat on the Linux
//! side. The direct part: no socket framing, no RPC marshalling. One
//! mmap'd shared-memory ring, fixed slots, a futex word as doorbell.
//! Client writes a slot, bumps req_head, rings futex wake. Seat wakes,
//! answers into the reply slot, bumps reply_head, rings back.
//!
//! mmap/futex are raw syscalls via inline asm (x86_64), builds
//! offline. Seat brain is NK: registry answers come from the vendored
//! nk-registry Hive and event state lives in the nk-object named
//! object tree — the same crates the rt-google-glue seat answers
//! with, so host-as-LXCore and the one-root seat share one brain.
//! Membrane: the LiberNT kernel itself is not modified and no guest
//! driver exists yet. See MANIFEST.md.

use std::fs::OpenOptions;
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{fence, AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub const MAGIC: u64 = 0x4c58_4449_5245_4354; // "LXDIRECT"
pub const VERSION: u32 = 2;
pub const SLOT_COUNT: usize = 64;
pub const SLOT_SIZE: usize = 256;
pub const DATA_MAX: usize = 240;
const HEADER_SIZE: usize = 4096;
pub const SHM_SIZE: usize = HEADER_SIZE + 4 * SLOT_COUNT * SLOT_SIZE;

// Header field offsets.
const OFF_MAGIC: usize = 0;
const OFF_VERSION: usize = 8;
const OFF_REQ_HEAD: usize = 16;
const OFF_REPLY_HEAD: usize = 20;
const OFF_SEAT_READY: usize = 24;
const OFF_REV_REQ_HEAD: usize = 28;
const OFF_REV_REPLY_HEAD: usize = 32;
/// Header bytes 40..56 reserved for the ivshmem-doorbell peer
/// publish (pod/lx-doorbell): seat peer id u32 @40, guest peer id
/// u32 @44, doorbell vector count u32 @48, reserved u32 @52.
/// Zero until doorbell transport lands; polling ring never reads
/// or writes them, so old clients/stubs stay compatible. Bytes
/// 36..40 stay spare alignment before the reserve.
pub const OFF_PEER_ID_SEAT: usize = 40;
pub const OFF_PEER_ID_GUEST: usize = 44;
pub const OFF_DOORBELL_VECTORS: usize = 48;
pub const OFF_HEADER_RESERVED_END: usize = 56;
const OFF_REQ_SLOTS: usize = HEADER_SIZE;
const OFF_REPLY_SLOTS: usize = HEADER_SIZE + SLOT_COUNT * SLOT_SIZE;
// Reverse channel (bidirectional LXCore): seat asks, guest stub answers.
const OFF_REV_REQ_SLOTS: usize = HEADER_SIZE + 2 * SLOT_COUNT * SLOT_SIZE;
const OFF_REV_REPLY_SLOTS: usize = HEADER_SIZE + 3 * SLOT_COUNT * SLOT_SIZE;

// Services: same four as pod/nt-adapter.
pub const SVC_REG_QUERY: u32 = 1;
pub const SVC_REG_SET: u32 = 2;
pub const SVC_EVENT_SIGNAL: u32 = 3;
pub const SVC_EVENT_WAIT_CHECK: u32 = 4;
/// Create-process, WSL-interop shape flipped (microsoft/WSL MIT
/// interop message as reference): guest forwards a launch request,
/// seat creates the process on the side that owns it and returns
/// the real pid. Payload: exe NUL cwd NUL arg NUL arg... (cwd may
/// be empty; bare exe with no NULs is the old driver form). Reply
/// payload: "pid=<n>". Child stdio is piped into the stdio
/// relay (services 40-43): stdout/stderr/exit relay back.
///
/// cwd is the shortcut "Start in" directory: empty = create
/// root (unchanged). Non-empty must be an absolute guest path
/// (cwd_guest_ok: drive-letter shape, <=160 bytes, no control
/// chars); relative/UNC/host paths refuse STATUS_INVALID_
/// PARAMETER. The seat resolves it inside the create root
/// (canonical, must stay under root, must be an existing
/// directory) and current_dir()s the real child there;
/// nonexistent / a file / escaping the root refuses
/// STATUS_OBJECT_PATH_NOT_FOUND, nothing spawned. `..`
/// components that canonicalize back inside the root are the
/// profile author's own path, allowed; escaping is not.
///
/// Optional appcompat env block, immediately after cwd:
///   ENV_BLOCK_BEGIN NUL KEY=VAL NUL ... ENV_BLOCK_END NUL arg...
/// KEY must be one of SHIM_ENV_KEYS (the nk-stack launch-plan
/// contract: __COMPAT_LAYER + RT_SHIM_*) or RT_SHOW (shortcut
/// "Run:" window state, normal|minimized|maximized, see
/// RT_SHOW_KEY); unknown/malformed/duplicate entries, a missing
/// end marker, or an RT_SHIM_EXE naming a different exe refuse
/// the launch, nothing spawned. The seat strips any inherited
/// shim vars and RT_SHOW from the child env first, so no block
/// = no tag vars at all (never empty-string fakes, never
/// seat-environment leakage). Entries that do not fit the
/// 240-byte ring slot refuse whole; never truncated/dropped.
pub const SVC_CREATE_PROCESS: u32 = 5;
pub const ENV_BLOCK_BEGIN: &str = "\u{1f}RTENV1";
pub const ENV_BLOCK_END: &str = "\u{1f}";

/// Shim env keys the seat will forward into a create-process
/// child. Exactly the nk-stack launch-plan contract
/// (lx-services/nk-stack/src/lib.rs shim_env); RT_SHIM_VERSION_LIE
/// is the name rt_versionlie / winpriv-guest rt_launch already
/// read. Anything else is refused, fail closed.
pub const SHIM_ENV_KEYS: &[&str] = &[
    "__COMPAT_LAYER",
    "RT_SHIM_EXE",
    "RT_SHIM_LAYERS",
    "RT_SHIM_FIXES",
    "RT_SHIM_ACTIONS",
    "RT_SHIM_VERSION_LIE",
    "RT_SHIM_VIRTUALIZE",
    "RT_SHIM_COLOR_DEPTH",
    "RT_SHIM_RESOLUTION",
    "RT_SHIM_UNKNOWN_FIXES",
    "RT_SHIM_ADMIN_SPOOF",
    "RT_SHIM_ELEVATE",
    "RT_SHIM_RUN_AS_INVOKER",
    "RT_SHIM_FILE_VIRTUALIZE",
    "RT_SHIM_REGISTRY_VIRTUALIZE",
    "RT_SHIM_DPI_AWARE",
    "RT_SHIM_DPI_UNAWARE",
    "RT_SHIM_GDI_DPI_SCALING",
    "RT_SHIM_DISABLE_FULLSCREEN_OPTIMIZATIONS",
    "RT_SHIM_DISABLE_THEMES",
    "RT_SHIM_DISABLE_DWM",
    "RT_SHIM_LEGACY_COLOR_MANAGEMENT",
    "RT_SHIM_SINGLE_PROC_AFFINITY",
    "RT_SHIM_HEAP_EMULATION",
    "RT_SHIM_MEMORY_STATUS_LIE",
];

/// Boolean shim tags: nk-stack emits exactly "=1" when present.
const SHIM_ENV_BOOL_KEYS: &[&str] = &[
    "RT_SHIM_ADMIN_SPOOF",
    "RT_SHIM_ELEVATE",
    "RT_SHIM_RUN_AS_INVOKER",
    "RT_SHIM_FILE_VIRTUALIZE",
    "RT_SHIM_REGISTRY_VIRTUALIZE",
    "RT_SHIM_DPI_AWARE",
    "RT_SHIM_DPI_UNAWARE",
    "RT_SHIM_GDI_DPI_SCALING",
    "RT_SHIM_DISABLE_FULLSCREEN_OPTIMIZATIONS",
    "RT_SHIM_DISABLE_THEMES",
    "RT_SHIM_DISABLE_DWM",
    "RT_SHIM_LEGACY_COLOR_MANAGEMENT",
    "RT_SHIM_SINGLE_PROC_AFFINITY",
    "RT_SHIM_HEAP_EMULATION",
    "RT_SHIM_MEMORY_STATUS_LIE",
];

/// One KEY=VAL shim entry, seat/client shared validation: known
/// key, non-empty value (<=120), value charset limited to what
/// nk-stack's validated plan can produce (layer/fix names, comma
/// lists, action details like version-lie(WINXPSP3), 640x480,
/// 8-bit), boolean tags exactly "1". False = refuse, no spawn.
pub fn shim_env_entry_ok(key: &str, value: &str) -> bool {
    if !SHIM_ENV_KEYS.contains(&key) || value.is_empty() || value.len() > 120 {
        return false;
    }
    if SHIM_ENV_BOOL_KEYS.contains(&key) {
        return value == "1";
    }
    value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " _.,:()~+-".contains(c))
}
/// Create-process cwd shape, seat/client shared validation:
/// empty (create root) or an absolute guest path `X:\...` /
/// `X:/...`, <=160 bytes, no control chars. Relative paths,
/// UNC (`\\server\share`), and host paths are refused: a
/// shortcut "Start in" is absolute, and relative would make
/// the child's directory depend on seat state. Existence /
/// is-a-directory / stays-inside-root is the seat's resolve
/// step (STATUS_OBJECT_PATH_NOT_FOUND), not shape.
pub fn cwd_guest_ok(cwd: &str) -> bool {
    if cwd.is_empty() {
        return true;
    }
    let b = cwd.as_bytes();
    cwd.len() <= 160
        && b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/')
        && !cwd.chars().any(|c| c.is_control())
}

/// Shortcut "Run:" window state, carried to the seat child in
/// the same svc5 env block as the shim tags under this one
/// extra key (smallest honest carrier: the guest agent reads
/// RT_SHOW and applies it as STARTUPINFO wShowWindow when it
/// creates the real window; membrane child env is the proof
/// surface, no window state is applied here). Value is exactly
/// normal|minimized|maximized; anything else refuses, and the
/// seat strips an inherited RT_SHOW like the shim keys so a
/// non-shortcut launch never sees a stale one.
pub const RT_SHOW_KEY: &str = "RT_SHOW";

/// One KEY=VAL entry for the svc5 env block: a shim tag
/// (shim_env_entry_ok, nk-stack contract unchanged) or the
/// RT_SHOW window-state key above. Seat/client shared.
pub fn create_env_entry_ok(key: &str, value: &str) -> bool {
    if key == RT_SHOW_KEY {
        return matches!(value, "normal" | "minimized" | "maximized");
    }
    shim_env_entry_ok(key, value)
}

/// Parsed Windows Shell Link (.lnk), MS-SHLLINK subset the
/// profile shell launches from: LinkInfo target, StringData
/// name/relative/working-dir/arguments/icon, header show
/// command. ExtraData is ignored, never interpreted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellLink {
    /// LocalBasePath + CommonPathSuffix joined (see
    /// parse_shell_link); shape (absolute guest .exe path) is
    /// the caller's validation, as with cwd.
    pub target: String,
    pub name: Option<String>,
    pub relative_path: Option<String>,
    pub working_dir: Option<String>,
    pub arguments: Option<String>,
    pub icon_location: Option<String>,
    /// "normal" | "minimized" | "maximized" (RT_SHOW values).
    pub show: &'static str,
}

const LNK_MAX_BYTES: usize = 1_048_576;
const LNK_MAX_STRING_CHARS: usize = 4096;
const LNK_CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

fn lnk_u16(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn lnk_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// One parsed string field, fail closed: control chars refuse
/// (tab allowed only where the caller says so, the arguments
/// tail), ANSI bytes above ASCII refuse (codepage is not
/// recorded in the file; IsUnicode is the modern form and the
/// honest one to require for non-ASCII paths).
fn lnk_string_ok(s: &str, allow_tab: bool) -> Result<String, &'static str> {
    if s.chars().count() > LNK_MAX_STRING_CHARS {
        return Err("string-too-long");
    }
    if s.chars()
        .any(|c| c.is_control() && !(allow_tab && c == '\t'))
    {
        return Err("control-char");
    }
    Ok(s.to_string())
}

fn lnk_ansi_string(bytes: &[u8], allow_tab: bool) -> Result<String, &'static str> {
    if bytes.iter().any(|b| *b > 0x7f) {
        return Err("non-ascii-string");
    }
    lnk_string_ok(std::str::from_utf8(bytes).map_err(|_| "non-ascii-string")?, allow_tab)
}

fn lnk_unicode_string(units: &[u16], allow_tab: bool) -> Result<String, &'static str> {
    let s = String::from_utf16(units).map_err(|_| "bad-unicode")?;
    lnk_string_ok(&s, allow_tab)
}

/// NUL-terminated string inside LinkInfo at `off` (relative to
/// the LinkInfo start), bounded by the LinkInfo size.
fn lnk_linkinfo_string(
    data: &[u8],
    base: usize,
    size: usize,
    off: usize,
    unicode: bool,
) -> Result<String, &'static str> {
    if off == 0 || off >= size {
        return Err("bad-string-offset");
    }
    let start = base + off;
    let end = base + size;
    if unicode {
        let mut units = Vec::new();
        let mut p = start;
        loop {
            if p + 2 > end {
                return Err("unterminated-string");
            }
            let u = lnk_u16(data, p).ok_or("unterminated-string")?;
            if u == 0 {
                break;
            }
            units.push(u);
            if units.len() > LNK_MAX_STRING_CHARS {
                return Err("string-too-long");
            }
            p += 2;
        }
        lnk_unicode_string(&units, false)
    } else {
        let slice = data.get(start..end).ok_or("bad-string-offset")?;
        let nul = slice
            .iter()
            .position(|b| *b == 0)
            .ok_or("unterminated-string")?;
        lnk_ansi_string(&slice[..nul], false)
    }
}

/// Parse a Shell Link (.lnk) binary, MS-SHLLINK: 76-byte
/// header (HeaderSize 0x4C, LinkCLSID
/// 00021401-0000-0000-C000-000000000046, LinkFlags at 0x14,
/// ShowCommand at 0x3C), optional LinkTargetIDList skipped by
/// its u16 size, optional LinkInfo (LocalBasePath /
/// CommonPathSuffix, Unicode offsets preferred when the
/// header is >= 0x24), StringData in spec order (NAME,
/// RELATIVE_PATH, WORKING_DIR, COMMAND_LINE_ARGUMENTS,
/// ICON_LOCATION; u16 char count, UTF-16LE when IsUnicode,
/// else ANSI), ExtraData ignored safely (not parsed).
///
/// ShowCommand: 1 normal, 3 maximized, 7 minimized
/// (SW_SHOWMINNOACTIVE, the value Explorer stores for
/// "Run: Minimized"). MS-SHLLINK says other values are
/// treated as normal; here they refuse whole, stricter and
/// fail closed, so a corrupt shortcut never launches with a
/// guessed window state.
///
/// Target is LocalBasePath with CommonPathSuffix appended
/// (spec construction), joining with one separator when
/// neither side carries one. No LinkInfo local target
/// (IDList-only, network-only, ForceNoLinkInfo, relative-path
/// only) refuses: the PIDL walk is not implemented and a
/// relative target would make the launch depend on seat
/// state. Err is a stable reason slug for the caller.
pub fn parse_shell_link(data: &[u8]) -> Result<ShellLink, &'static str> {
    if data.len() > LNK_MAX_BYTES {
        return Err("too-large");
    }
    if data.len() < 76 {
        return Err("too-small");
    }
    if lnk_u32(data, 0) != Some(0x4c) {
        return Err("bad-header-size");
    }
    if data[4..20] != LNK_CLSID {
        return Err("bad-clsid");
    }
    let flags = lnk_u32(data, 0x14).ok_or("too-small")?;
    let show = match lnk_u32(data, 0x3c) {
        Some(1) => "normal",
        Some(3) => "maximized",
        Some(7) => "minimized",
        _ => return Err("bad-show-command"),
    };
    let has_idlist = flags & 0x0000_0001 != 0;
    let has_linkinfo = flags & 0x0000_0002 != 0;
    let force_no_linkinfo = flags & 0x0000_0100 != 0;
    let is_unicode = flags & 0x0000_0080 != 0;
    let mut pos = 76usize;
    if has_idlist {
        let size = lnk_u16(data, pos).ok_or("truncated-idlist")? as usize;
        pos += 2;
        if pos.checked_add(size).map_or(true, |end| end > data.len()) {
            return Err("truncated-idlist");
        }
        pos += size;
    }
    let mut target: Option<String> = None;
    if has_linkinfo && !force_no_linkinfo {
        let size = lnk_u32(data, pos).ok_or("truncated-linkinfo")? as usize;
        if size < 0x1c {
            return Err("bad-linkinfo-size");
        }
        if pos.checked_add(size).map_or(true, |end| end > data.len()) {
            return Err("truncated-linkinfo");
        }
        let header_size = lnk_u32(data, pos + 4).ok_or("truncated-linkinfo")? as usize;
        if header_size < 0x1c || header_size > size {
            return Err("bad-linkinfo-size");
        }
        let info_flags = lnk_u32(data, pos + 8).ok_or("truncated-linkinfo")?;
        if info_flags & 0x1 != 0 {
            // VolumeIDAndLocalBasePath: a local target exists.
            let ansi_base = lnk_u32(data, pos + 16).ok_or("truncated-linkinfo")? as usize;
            let ansi_suffix = lnk_u32(data, pos + 24).ok_or("truncated-linkinfo")? as usize;
            let (base_off, base_unicode) = if header_size >= 0x24 {
                match lnk_u32(data, pos + 28) {
                    Some(off) if off != 0 => (off as usize, true),
                    _ => (ansi_base, false),
                }
            } else {
                (ansi_base, false)
            };
            let (suffix_off, suffix_unicode) = if header_size >= 0x24 {
                match lnk_u32(data, pos + 32) {
                    Some(off) if off != 0 => (off as usize, true),
                    _ => (ansi_suffix, false),
                }
            } else {
                (ansi_suffix, false)
            };
            let base_path = lnk_linkinfo_string(data, pos, size, base_off, base_unicode)?;
            // CommonPathSuffix offset 0 = no suffix recorded.
            let suffix = if suffix_off == 0 {
                String::new()
            } else {
                lnk_linkinfo_string(data, pos, size, suffix_off, suffix_unicode)?
            };
            target = Some(if suffix.is_empty() {
                base_path
            } else if base_path.ends_with(['\\', '/']) && suffix.starts_with(['\\', '/']) {
                format!("{base_path}{}", &suffix[1..])
            } else if base_path.ends_with(['\\', '/']) || suffix.starts_with(['\\', '/']) {
                format!("{base_path}{suffix}")
            } else {
                format!("{base_path}\\{suffix}")
            });
        }
        pos += size;
    }
    // StringData, spec order, present per LinkFlags.
    let mut fields: [Option<String>; 5] = [None, None, None, None, None];
    for (i, bit) in [0x4u32, 0x8, 0x10, 0x20, 0x40].iter().enumerate() {
        if flags & bit == 0 {
            continue;
        }
        let count = lnk_u16(data, pos).ok_or("truncated-stringdata")? as usize;
        pos += 2;
        if count > LNK_MAX_STRING_CHARS {
            return Err("string-too-long");
        }
        let allow_tab = i == 3; // COMMAND_LINE_ARGUMENTS tail
        let value = if is_unicode {
            let byte_len = count * 2;
            let slice = data
                .get(pos..pos + byte_len)
                .ok_or("truncated-stringdata")?;
            let units: Vec<u16> = slice
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            pos += byte_len;
            lnk_unicode_string(&units, allow_tab)?
        } else {
            let slice = data.get(pos..pos + count).ok_or("truncated-stringdata")?;
            pos += count;
            lnk_ansi_string(slice, allow_tab)?
        };
        fields[i] = Some(value);
    }
    // ExtraData after StringData is ignored, never interpreted.
    let [name, relative_path, working_dir, arguments, icon_location] = fields;
    let target = match target {
        Some(t) if !t.is_empty() => t,
        _ if relative_path.as_deref().map_or(false, |r| !r.is_empty()) => {
            return Err("relative-target-only")
        }
        _ => return Err("no-target"),
    };
    Ok(ShellLink {
        target,
        name,
        relative_path,
        working_dir,
        arguments,
        icon_location,
        show,
    })
}

// Integration renumbering (lane 1/8), collision-free. Prototypes
// each proposed 6+; assigned blocks: window 10-15, files 20-23,
// gpu 30-31. Reverse 101 version, 102 input.
pub const SVC_WIN_REGISTER_CLASS: u32 = 10;
pub const SVC_WIN_CREATE: u32 = 11;
pub const SVC_WIN_SHOW: u32 = 12;
pub const SVC_WIN_DESTROY: u32 = 13;
pub const SVC_WIN_POST: u32 = 14;
pub const SVC_WIN_GET_MESSAGE: u32 = 15;
pub const SVC_FILE_OPEN: u32 = 20;
pub const SVC_FILE_READ: u32 = 21;
pub const SVC_FILE_WRITE: u32 = 22;
pub const SVC_FILE_CLOSE: u32 = 23;
pub const SVC_FILE_LIST: u32 = 24;
pub const SVC_FILE_DELETE: u32 = 25;
pub const SVC_FILE_RENAME: u32 = 26;
pub const SVC_FILE_STAT: u32 = 27;
pub const SVC_GPU_QUERY_ADAPTER: u32 = 30;
pub const SVC_GPU_GET_CAPSETS: u32 = 31;
// Stdio relay renumbered 40-43 (crate lx-stdio proposed 20-23,
// which collided with files; seat translates 40-43 -> crate
// 20-23, crate ownership untouched).
pub const SVC_STDIO_POLL: u32 = 40;
pub const SVC_STDIN_WRITE: u32 = 41;
pub const SVC_STDIN_CLOSE: u32 = 42;
pub const SVC_STDIO_WAIT: u32 = 43;
// Registry-deep renumbered 50-58 (crate proposed 20-28; seat
// translates 50-58 -> crate 20-28). Shared hive: RegistryDeep
// owns the seat Hive, shallow 1/2 answer from the same brain.
pub const SVC_REG_ENUM_KEYS: u32 = 50;
pub const SVC_REG_ENUM_VALUES: u32 = 51;
pub const SVC_REG_QUERY_VALUE: u32 = 52;
pub const SVC_REG_SET_VALUE: u32 = 53;
pub const SVC_REG_DELETE_VALUE: u32 = 54;
pub const SVC_REG_DELETE_KEY: u32 = 55;
pub const SVC_REG_NOTIFY_REGISTER: u32 = 56;
pub const SVC_REG_NOTIFY_POLL: u32 = 57;
pub const SVC_REG_CREATE_KEY: u32 = 58;
// Reverse services: host seat asks the guest NK side NT questions,
// the way lxcore used NT kernel APIs underneath (fork process
// creation, scheduling, I/O). Answered by the client stub.
pub const REV_NT_QUERY_VERSION: u32 = 101;
/// Host compositor input -> guest stub (INPUT frame, 40 bytes).
pub const REV_WIN_INPUT: u32 = 102;

pub mod services;

/// Service name for the security allowlist / audit log. None =
/// unknown service, fails closed NOT_IMPLEMENTED.
pub fn service_name(service: u32) -> Option<&'static str> {
    Some(match service {
        SVC_REG_QUERY => "registry-query",
        SVC_REG_SET => "registry-set",
        SVC_EVENT_SIGNAL => "event-signal",
        SVC_EVENT_WAIT_CHECK => "event-wait",
        SVC_CREATE_PROCESS => "create-process",
        SVC_WIN_REGISTER_CLASS => "window-register-class",
        SVC_WIN_CREATE => "window-create",
        SVC_WIN_SHOW => "window-show",
        SVC_WIN_DESTROY => "window-destroy",
        SVC_WIN_POST => "window-post",
        SVC_WIN_GET_MESSAGE => "window-get-message",
        SVC_FILE_OPEN => "file-open",
        SVC_FILE_READ => "file-read",
        SVC_FILE_WRITE => "file-write",
        SVC_FILE_CLOSE => "file-close",
        SVC_FILE_LIST => "file-list",
        SVC_FILE_DELETE => "file-delete",
        SVC_FILE_RENAME => "file-rename",
        SVC_FILE_STAT => "file-stat",
        SVC_GPU_QUERY_ADAPTER => "gpu-query-adapter",
        SVC_GPU_GET_CAPSETS => "gpu-get-capsets",
        SVC_STDIO_POLL => "stdio-poll",
        SVC_STDIN_WRITE => "stdin-write",
        SVC_STDIN_CLOSE => "stdin-close",
        SVC_STDIO_WAIT => "stdio-wait",
        SVC_REG_ENUM_KEYS => "registry-enum-keys",
        SVC_REG_ENUM_VALUES => "registry-enum-values",
        SVC_REG_QUERY_VALUE => "registry-query-value",
        SVC_REG_SET_VALUE => "registry-set-value",
        SVC_REG_DELETE_VALUE => "registry-delete-value",
        SVC_REG_DELETE_KEY => "registry-delete-key",
        SVC_REG_NOTIFY_REGISTER => "registry-notify-register",
        SVC_REG_NOTIFY_POLL => "registry-notify-poll",
        SVC_REG_CREATE_KEY => "registry-create-key",
        _ => return None,
    })
}

/// Mutating services invalidate provisional norn-cache answers.
fn is_mutating(service: u32) -> bool {
    matches!(
        service,
        SVC_REG_SET
            | SVC_EVENT_SIGNAL
            | SVC_CREATE_PROCESS
            | SVC_WIN_REGISTER_CLASS
            | SVC_WIN_CREATE
            | SVC_WIN_SHOW
            | SVC_WIN_DESTROY
            | SVC_WIN_POST
            | SVC_FILE_OPEN
            | SVC_FILE_WRITE
            | SVC_FILE_CLOSE
            | SVC_FILE_DELETE
            | SVC_FILE_RENAME
            | SVC_STDIN_WRITE
            | SVC_STDIN_CLOSE
            | SVC_REG_SET_VALUE
            | SVC_REG_DELETE_VALUE
            | SVC_REG_DELETE_KEY
            | SVC_REG_CREATE_KEY
    )
}

pub const STATUS_OK: i32 = 0;
pub const STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
pub const STATUS_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
/// Create-process cwd ("Start in") does not resolve to a
/// directory inside the create root: nonexistent, a file, or
/// escaping the root. Distinct from STATUS_NOT_FOUND (the exe
/// itself) so callers can name the cwd refusal exactly.
pub const STATUS_OBJECT_PATH_NOT_FOUND: i32 = 0xC000_003Au32 as i32;
pub const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;
pub const WAIT_TIMEOUT: i32 = 258;

// --- raw syscalls (x86_64, std-only) ---

unsafe fn syscall6(nr: i64, a1: i64, a2: i64, a3: i64, a4: i64, a5: i64, a6: i64) -> i64 {
    let ret: i64;
    core::arch::asm!(
        "syscall",
        inlateout("rax") nr => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        in("r10") a4,
        in("r8") a5,
        in("r9") a6,
        lateout("rcx") _,
        lateout("r11") _,
        options(nostack)
    );
    ret
}

const SYS_MMAP: i64 = 9;
const SYS_MUNMAP: i64 = 11;
const SYS_FUTEX: i64 = 202;
const FUTEX_WAIT: i64 = 0;
const FUTEX_WAKE: i64 = 1;

fn futex_wake(word: *const u32) {
    unsafe { syscall6(SYS_FUTEX, word as i64, FUTEX_WAKE, i32::MAX as i64, 0, 0, 0) };
}

/// Wait while *word == expected, bounded. Returns false on timeout.
fn futex_wait(word: *const u32, expected: u32, timeout: Duration) -> bool {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    let ts = Timespec {
        sec: timeout.as_secs() as i64,
        nsec: timeout.subsec_nanos() as i64,
    };
    let r = unsafe {
        syscall6(
            SYS_FUTEX,
            word as i64,
            FUTEX_WAIT,
            expected as i64,
            &ts as *const Timespec as i64,
            0,
            0,
        )
    };
    // 0 = woken, -EAGAIN = value already changed (also progress),
    // -ETIMEDOUT = timeout.
    r == 0 || r == -11
}

// --- shared memory mapping ---

pub struct Shm {
    ptr: *mut u8,
    len: usize,
    _file: std::fs::File,
}

// The mapping is process-shared by design; synchronization is via the
// atomic head words + futex, not Rust aliasing rules. Single client,
// single seat (SPSC) is the protocol contract.
unsafe impl Send for Shm {}
unsafe impl Sync for Shm {}

impl Shm {
    /// Seat side: create/truncate the file, map it, write the header.
    pub fn create(path: &str) -> Result<Shm, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .map_err(|e| format!("open {path}: {e}"))?;
        file.set_len(SHM_SIZE as u64)
            .map_err(|e| format!("set_len: {e}"))?;
        let shm = Self::map(file)?;
        unsafe {
            std::ptr::write_bytes(shm.ptr, 0, SHM_SIZE);
            (shm.ptr.add(OFF_MAGIC) as *mut u64).write(MAGIC);
            (shm.ptr.add(OFF_VERSION) as *mut u32).write(VERSION);
        }
        fence(Ordering::SeqCst);
        shm.word(OFF_SEAT_READY).store(1, Ordering::Release);
        Ok(shm)
    }

    /// Client side: map existing file, verify magic/version, wait
    /// bounded for the seat-ready flag. Fail closed on any mismatch.
    pub fn open(path: &str, timeout: Duration) -> Result<Shm, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("open {path}: {e}"))?;
        let shm = Self::map(file)?;
        let deadline = Instant::now() + timeout;
        loop {
            let magic = unsafe { (shm.ptr.add(OFF_MAGIC) as *const u64).read() };
            let version = unsafe { (shm.ptr.add(OFF_VERSION) as *const u32).read() };
            if magic == MAGIC && version == VERSION
                && shm.word(OFF_SEAT_READY).load(Ordering::Acquire) == 1
            {
                return Ok(shm);
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "seat not ready in {path} (magic={magic:#x} version={version}); fail closed"
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn map(file: std::fs::File) -> Result<Shm, String> {
        let addr = unsafe {
            syscall6(
                SYS_MMAP,
                0,
                SHM_SIZE as i64,
                0x1 | 0x2, // PROT_READ|PROT_WRITE
                0x01,      // MAP_SHARED
                file.as_raw_fd() as i64,
                0,
            )
        };
        if addr < 0 && addr > -4096 {
            return Err(format!("mmap failed errno {}", -addr));
        }
        Ok(Shm {
            ptr: addr as *mut u8,
            len: SHM_SIZE,
            _file: file,
        })
    }

    fn word(&self, off: usize) -> &AtomicU32 {
        unsafe { &*(self.ptr.add(off) as *const AtomicU32) }
    }

    fn slot_ptr(&self, base: usize, seq: u32) -> *mut u8 {
        unsafe { self.ptr.add(base + (seq as usize % SLOT_COUNT) * SLOT_SIZE) }
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        unsafe { syscall6(SYS_MUNMAP, self.ptr as i64, self.len as i64, 0, 0, 0, 0) };
    }
}

// --- slot encode/decode ---

fn write_slot(shm: &Shm, base: usize, seq: u32, kind: u32, data: &[u8]) {
    let p = shm.slot_ptr(base, seq);
    let n = data.len().min(DATA_MAX);
    unsafe {
        (p as *mut u64).write(seq as u64);
        (p.add(8) as *mut u32).write(kind);
        (p.add(12) as *mut u32).write(n as u32);
        std::ptr::copy_nonoverlapping(data.as_ptr(), p.add(16), n);
    }
}

fn read_slot(shm: &Shm, base: usize, seq: u32) -> (u32, Vec<u8>) {
    let p = shm.slot_ptr(base, seq);
    unsafe {
        let kind = (p.add(8) as *const u32).read();
        let n = ((p.add(12) as *const u32).read() as usize).min(DATA_MAX);
        let mut data = vec![0u8; n];
        std::ptr::copy_nonoverlapping(p.add(16), data.as_mut_ptr(), n);
        (kind, data)
    }
}

// --- seat state + dispatch ---

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Seat state, NK brain: registry in the vendored nk-registry Hive
/// (keys under \LXDirect, value name "Value", REG_BINARY raw bytes so
/// the ring payload round-trips unchanged), events as named objects
/// in the nk-object tree under \BaseNamedObjects (present = signaled,
/// the same namespace shape the rt-google-glue seat seeds). No
/// HashMap hive of our own anymore.
pub struct SeatState {
    /// Registry brain, shared: RegistryDeep owns the Hive;
    /// shallow reg-query/set (1/2) and deep 50-58 are two doors
    /// into the same hive, never two copies.
    registry: lx_registry_deep::RegistryDeep,
    objects: rt_nk_object::tree::Tree<u32>,
    seeded: bool,
    /// Create-process config. Both root and allowlist must be set
    /// or every launch is denied (default deny, fail closed).
    /// Root is the one-root session root on the host; guest exe/cwd
    /// paths (C:\... or relative) resolve inside it and nowhere
    /// else. Allowlist holds exe basenames, case-insensitive.
    create_root: Option<std::path::PathBuf>,
    create_allow: Vec<String>,
    /// Optional launcher program (one-root shape, e.g.
    /// scripts/rustytree-one-root.sh): exec'd as
    /// `launcher run <guest-exe-path> -- <args...>` with cwd set.
    /// Unset: the resolved file under root is exec'd directly.
    create_launcher: Option<std::path::PathBuf>,
    /// Stdio relay (40-43): create-process children register
    /// here with piped stdio; relay owns reaping after drain.
    stdio: lx_stdio::StdioRelay,
    /// Last opened registry key: hot queries repeat one key, and the
    /// Hive walk allocates utf16 path buffers. Cache (name, id).
    last_key: Option<(String, rt_nk_registry::KeyId)>,
    /// Window authority (10-15), ported prototype state.
    window: services::WindowSeat,
    /// File service (20-23). None until configured (from_env seat
    /// or with_profile); unconfigured file calls deny, fail closed,
    /// and never create a profile dir as a side effect of a query.
    files: Option<lx_files::FileService>,
    /// Security gate: check_service per ring request + audit log.
    /// Ring v2 has no token field, so the seat holds its session
    /// token internally (session 1, epoch, secret from
    /// RT_LX_SEAT_SECRET or generated); guest token provisioning
    /// over the ring is a named blocker, not faked.
    security: lx_security::SeatSecurity,
    token: lx_security::SessionToken,
    audit: lx_security::AuditLog,
    /// Norn cache wrapping pure queries (reg-query). GPU seam
    /// note: gpu-query-adapter/get-capsets (30/31) are pure
    /// (identity/caps, no state change) but norn-cache classify()
    /// (lx-services/norn-cache, other ownership) has no 30/31 arm,
    /// so they classify Unknown and bypass here — fail-closed,
    /// never cached unclassified. Seam to close: add 30/31 =>
    /// PureQuery there, then route 30/31 through cache.serve like
    /// reg-query below; adapter identity can change only on seat
    /// restart/env change, which already drops the cache.
    /// Mutations invalidate.
    norn: Option<norn_cache::NornCache>,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Default for SeatState {
    fn default() -> Self {
        // Seat session secret: env-provided or generated from
        // pid+time. Internal only until ring carries a token.
        let secret = std::env::var("RT_LX_SEAT_SECRET")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| s.into_bytes())
            .unwrap_or_else(|| {
                format!("lx-seat-{}-{}", std::process::id(), now_unix()).into_bytes()
            });
        let mut security = lx_security::SeatSecurity::new(1, secret.clone());
        // Allowlist = wired services. Create-process is added at
        // dispatch time only when create is configured (explicit
        // opt-in, matching lx-security default-deny shape).
        security.allow = [
            "registry-query",
            "registry-set",
            "event-signal",
            "event-wait",
            "window-register-class",
            "window-create",
            "window-show",
            "window-destroy",
            "window-post",
            "window-get-message",
            "file-open",
            "file-read",
            "file-write",
            "file-close",
            "file-list",
            "file-delete",
            "file-rename",
            "file-stat",
            "gpu-query-adapter",
            "gpu-get-capsets",
            "stdio-poll",
            "stdin-write",
            "stdin-close",
            "stdio-wait",
            "registry-enum-keys",
            "registry-enum-values",
            "registry-query-value",
            "registry-set-value",
            "registry-delete-value",
            "registry-delete-key",
            "registry-notify-register",
            "registry-notify-poll",
            "registry-create-key",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        SeatState {
            registry: lx_registry_deep::RegistryDeep::with_hive(
                rt_nk_registry::Hive::new(),
            ),
            objects: rt_nk_object::tree::Tree::new(),
            seeded: false,
            create_root: None,
            create_allow: Vec::new(),
            create_launcher: None,
            stdio: lx_stdio::StdioRelay::new(),
            last_key: None,
            window: services::WindowSeat::new(),
            files: None,
            security,
            token: lx_security::SessionToken {
                session_id: 1,
                integrity_rid: lx_security::INTEGRITY_HIGH,
                epoch: 1,
                expires_unix: now_unix() + 86_400,
                secret,
            },
            audit: lx_security::AuditLog::default(),
            norn: Some(norn_cache::NornCache::default()),
        }
    }
}

impl SeatState {
    /// Create-process config from environment (seat mode):
    /// RT_LX_CREATE_ROOT, RT_LX_CREATE_ALLOW (comma basenames),
    /// RT_LX_CREATE_LAUNCHER (optional). Unset = launches denied.
    pub fn from_env() -> SeatState {
        let mut s = SeatState::default();
        if let Ok(r) = std::env::var("RT_LX_CREATE_ROOT") {
            if !r.is_empty() {
                s.create_root = Some(std::path::PathBuf::from(r));
            }
        }
        if let Ok(a) = std::env::var("RT_LX_CREATE_ALLOW") {
            s.create_allow = a
                .split(',')
                .map(|x| x.trim().to_ascii_lowercase())
                .filter(|x| !x.is_empty())
                .collect();
        }
        if let Ok(l) = std::env::var("RT_LX_CREATE_LAUNCHER") {
            if !l.is_empty() {
                s.create_launcher = Some(std::path::PathBuf::from(l));
            }
        }
        // File service from RT_PROFILE_DIR / one-root default.
        // Failure leaves files unconfigured (deny), never guesses.
        s.files = lx_files::FileService::from_env().ok();
        s
    }

    pub fn create_configured(&self) -> bool {
        self.create_root.is_some() && !self.create_allow.is_empty()
    }

    /// Configure file service against an explicit profile root
    /// (tests, host-launch). User name = root file name.
    pub fn with_profile(mut self, root: std::path::PathBuf) -> Result<SeatState, String> {
        self.files = Some(lx_files::FileService::new(root)?);
        Ok(self)
    }

    pub fn audit_lines(&self) -> &[String] {
        &self.audit.lines
    }

    pub fn norn_counters(&self) -> norn_cache::Counters {
        self.norn.as_ref().map(|c| c.counters()).unwrap_or_default()
    }

    /// Host compositor input: queue in window seat, frame for
    /// reverse channel 102. Caller sends via reverse_call.
    pub fn inject_input(
        &mut self,
        hwnd: u64,
        wm: u32,
        w: u64,
        l: i64,
        x: i32,
        y: i32,
    ) -> (i32, Vec<u8>) {
        self.window.inject_input(hwnd, wm, w, l, x, y)
    }
}

impl SeatState {
    fn seed(&mut self) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        if let Ok(root) = self.registry.hive().root() {
            let _ = self.registry.hive().create(root, &utf16("LXDirect"));
        }
        let any = rt_nk_object::tree::Options::new(true);
        let _ = self
            .objects
            .create_directory(None, &utf16("\\BaseNamedObjects"), any);
    }

    /// Ensure \LXDirect\<key> exists (intermediates created), return it.
    fn ensure_key(&mut self, key: &str) -> Option<rt_nk_registry::KeyId> {
        self.seed();
        let root = self.registry.hive().root().ok()?;
        let mut prefix = String::from("LXDirect");
        let mut id = self.registry.hive().open(root, &utf16(&prefix)).ok()?;
        for part in key.split('\\').filter(|p| !p.is_empty()) {
            prefix.push('\\');
            prefix.push_str(part);
            id = self.registry.hive().create(root, &utf16(&prefix)).ok()?.0;
        }
        Some(id)
    }

    fn open_key(&mut self, key: &str) -> Option<rt_nk_registry::KeyId> {
        if let Some((name, id)) = &self.last_key {
            if name == key {
                return Some(*id);
            }
        }
        self.seed();
        let root = self.registry.hive().root().ok()?;
        let id = self
            .registry.hive()
            .open(root, &utf16(&format!("LXDirect\\{key}")))
            .ok()?;
        self.last_key = Some((key.to_string(), id));
        Some(id)
    }

    /// Resolve a guest path inside the create root. Drive letter
    /// stripped, backslashes become slashes, canonical result must
    /// stay under canonical root. None = outside/missing, denied.
    fn resolve_in_root(&self, guest: &str) -> Option<std::path::PathBuf> {
        let root = self.create_root.as_ref()?.canonicalize().ok()?;
        let mut p = guest.replace('\\', "/");
        if p.len() >= 2 && p.as_bytes()[1] == b':' {
            p = p[2..].to_string();
        }
        let rel = p.trim_start_matches('/');
        if rel.is_empty() {
            return Some(root);
        }
        let joined = root.join(rel).canonicalize().ok()?;
        if joined.starts_with(&root) {
            Some(joined)
        } else {
            None
        }
    }

    /// SVC_CREATE_PROCESS. Fail closed at every gate: unconfigured,
    /// oversize/malformed fields, exe outside root, basename not
    /// allowlisted, cwd outside root. Success spawns a real child
    /// in the one-root session env shape and returns its real pid.
    fn create_process(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if !self.create_configured() {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        if data.len() > DATA_MAX || data.is_empty() {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let text = match std::str::from_utf8(data) {
            Ok(t) => t,
            Err(_) => return (STATUS_INVALID_PARAMETER, Vec::new()),
        };
        let fields: Vec<&str> = text.split('\0').collect();
        let exe_guest = fields.first().copied().unwrap_or("");
        let cwd_guest = fields.get(1).copied().unwrap_or("");
        let rest: &[&str] = if fields.len() > 2 { &fields[2..] } else { &[] };
        // Optional shim env block (see SVC_CREATE_PROCESS). Any
        // malformed/unknown/duplicate entry refuses the whole
        // launch before allowlist/spawn; tags are never dropped
        // silently to make a launch fit.
        let mut shim_env: Vec<(&str, &str)> = Vec::new();
        let arg_fields: &[&str] = if rest.first() == Some(&ENV_BLOCK_BEGIN) {
            let end = match rest.iter().position(|f| *f == ENV_BLOCK_END) {
                Some(i) if i > 1 => i,
                _ => return (STATUS_INVALID_PARAMETER, Vec::new()),
            };
            for entry in &rest[1..end] {
                let (k, v) = match entry.split_once('=') {
                    Some(kv) => kv,
                    None => return (STATUS_INVALID_PARAMETER, Vec::new()),
                };
                if !create_env_entry_ok(k, v)
                    || shim_env.iter().any(|(ek, _)| *ek == k)
                {
                    return (STATUS_INVALID_PARAMETER, Vec::new());
                }
                shim_env.push((k, v));
            }
            if shim_env.len() > SHIM_ENV_KEYS.len() + 1 {
                return (STATUS_INVALID_PARAMETER, Vec::new());
            }
            &rest[end + 1..]
        } else {
            rest
        };
        let args: Vec<&str> = arg_fields.iter().copied().filter(|a| !a.is_empty()).collect();
        if exe_guest.is_empty() || exe_guest.len() > 160 || !cwd_guest_ok(cwd_guest)
            || args.len() > 16 || args.iter().any(|a| a.len() > 120)
        {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let base = exe_guest
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !self.create_allow.iter().any(|a| a == &base) {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        // Tags recorded for a different exe never ride this launch.
        if let Some((_, v)) = shim_env.iter().find(|(k, _)| *k == "RT_SHIM_EXE") {
            if !v.eq_ignore_ascii_case(&base) {
                return (STATUS_INVALID_PARAMETER, Vec::new());
            }
        }
        let exe_host = match self.resolve_in_root(exe_guest) {
            Some(p) if p.is_file() => p,
            _ => return (STATUS_NOT_FOUND, Vec::new()),
        };
        let cwd_host = if cwd_guest.is_empty() {
            match self.create_root.as_ref().and_then(|r| r.canonicalize().ok()) {
                Some(p) => p,
                None => return (STATUS_NOT_FOUND, Vec::new()),
            }
        } else {
            // "Start in": must resolve to an existing directory
            // inside the create root; nonexistent / a file /
            // escaping the root refuses whole, no spawn, with a
            // status distinct from a missing exe.
            match self.resolve_in_root(cwd_guest) {
                Some(p) if p.is_dir() => p,
                _ => return (STATUS_OBJECT_PATH_NOT_FOUND, Vec::new()),
            }
        };
        let mut cmd = match &self.create_launcher {
            // One-root launcher shape: `launcher run <guest-exe> -- args`
            // (scripts/rustytree-one-root.sh run 'C:\...'). The exe
            // still had to resolve+allowlist above; launcher never
            // widens what may launch.
            Some(l) => {
                let mut c = std::process::Command::new(l);
                c.arg("run").arg(exe_guest).arg("--").args(&args);
                c
            }
            None => {
                let mut c = std::process::Command::new(&exe_host);
                c.args(&args);
                c
            }
        };
        // One-root session identity shape (rustytree-one-root.sh):
        // NT_SESSION=1 / NT_W32K_SESSION=1 shared session, session
        // id passed through when the seat was started with one.
        // Stdio piped into the relay (40-43): guest polls
        // stdout/stderr chunks and exit code back, WSL-interop
        // shape flipped. Bounded queues = backpressure.
        cmd.current_dir(&cwd_host)
            .env("NT_SESSION", "1")
            .env("NT_W32K_SESSION", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Ok(id) = std::env::var("RUSTYTREE_SESSION_ID") {
            cmd.env("RUSTYTREE_SESSION_ID", id);
        }
        // Shim tags: strip anything inherited from the seat's own
        // environment first (a no-tag launch must see no tag vars,
        // not the seat's), then set exactly the forwarded block.
        for k in SHIM_ENV_KEYS {
            cmd.env_remove(k);
        }
        cmd.env_remove(RT_SHOW_KEY);
        for (k, v) in &shim_env {
            cmd.env(k, v);
        }
        match cmd.spawn() {
            Ok(child) => match self.stdio.register_child(child) {
                Ok(pid) => (STATUS_OK, format!("pid={pid}").into_bytes()),
                // Relay full (16 children): register_child killed
                // the child; deny plainly, pid never faked.
                Err(st) => (st, Vec::new()),
            },
            Err(_) => (STATUS_NOT_FOUND, Vec::new()),
        }
    }

    /// Returns (status, payload). Security gate per request, then
    /// norn-cache wrap for pure reg-query, mutation invalidation.
    /// Unknown service fails closed NOT_IMPLEMENTED.
    pub fn dispatch(&mut self, service: u32, data: &[u8]) -> (i32, Vec<u8>) {
        let name = match service_name(service) {
            Some(n) => n,
            None => {
                self.audit
                    .record(false, &format!("service-{service}"), "unknown service");
                if let Some(c) = self.norn.as_mut() {
                    c.invalidate();
                }
                return (STATUS_NOT_IMPLEMENTED, Vec::new());
            }
        };
        // Create-process joins the allowlist only when explicitly
        // configured; otherwise the gate itself denies it.
        if service == SVC_CREATE_PROCESS {
            let allowed = self.create_configured();
            self.security
                .allow
                .retain(|s| s != "create-process");
            if allowed {
                self.security.allow.push("create-process".to_string());
            }
        }
        if self
            .security
            .check_service(&self.token.clone(), name, now_unix(), &mut self.audit)
            .is_err()
        {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        if service == SVC_REG_QUERY {
            // Pure query through norn cache: provisional hits after
            // promotion, generation-checked, labelled in counters.
            if let Some(mut cache) = self.norn.take() {
                let (status, payload, _source) =
                    cache.serve(service, data, |s, d| self.dispatch_inner(s, d));
                self.norn = Some(cache);
                return (status, payload);
            }
        }
        let result = self.dispatch_inner(service, data);
        if is_mutating(service) {
            if let Some(c) = self.norn.as_mut() {
                c.invalidate();
            }
        }
        result
    }

    fn dispatch_inner(&mut self, service: u32, data: &[u8]) -> (i32, Vec<u8>) {
        match service {
            SVC_REG_QUERY => {
                let key = String::from_utf8_lossy(data).into_owned();
                match self.open_key(&key) {
                    Some(id) => match self.registry.hive().value(id, &utf16("Value")) {
                        // kind 3 = REG_BINARY, payload bytes as stored.
                        Ok((_name, _kind, bytes)) => (STATUS_OK, bytes.to_vec()),
                        Err(_) => (STATUS_NOT_FOUND, Vec::new()),
                    },
                    None => (STATUS_NOT_FOUND, Vec::new()),
                }
            }
            SVC_REG_SET => {
                let text = String::from_utf8_lossy(data).into_owned();
                match text.split_once('\0') {
                    Some((k, v)) => match self.ensure_key(k) {
                        Some(id) => match self.registry.hive().set_value(id, &utf16("Value"), 3, v.as_bytes()) {
                            Ok(()) => (STATUS_OK, Vec::new()),
                            Err(_) => (STATUS_NOT_FOUND, Vec::new()),
                        },
                        None => (STATUS_NOT_FOUND, Vec::new()),
                    },
                    None => (STATUS_NOT_FOUND, Vec::new()),
                }
            }
            SVC_EVENT_SIGNAL => {
                self.seed();
                let name = String::from_utf8_lossy(data).into_owned();
                let path = utf16(&format!("\\BaseNamedObjects\\{name}"));
                let any = rt_nk_object::tree::Options::new(true);
                // Already present = already signaled; idempotent.
                if self.objects.lookup(None, &path, any).is_ok() {
                    return (STATUS_OK, Vec::new());
                }
                match self.objects.insert_object(None, &path, any, 1) {
                    Ok(_) => (STATUS_OK, Vec::new()),
                    Err(_) => (STATUS_NOT_FOUND, Vec::new()),
                }
            }
            SVC_EVENT_WAIT_CHECK => {
                self.seed();
                let name = String::from_utf8_lossy(data).into_owned();
                let path = utf16(&format!("\\BaseNamedObjects\\{name}"));
                let any = rt_nk_object::tree::Options::new(true);
                match self.objects.lookup(None, &path, any) {
                    Ok(outcome)
                        if matches!(outcome.found, rt_nk_object::tree::Found::Object(_)) =>
                    {
                        (STATUS_OK, Vec::new())
                    }
                    _ => (WAIT_TIMEOUT, Vec::new()),
                }
            }
            SVC_CREATE_PROCESS => self.create_process(data),
            SVC_WIN_REGISTER_CLASS
            | SVC_WIN_CREATE
            | SVC_WIN_SHOW
            | SVC_WIN_DESTROY
            | SVC_WIN_POST
            | SVC_WIN_GET_MESSAGE => self.window.dispatch(service, data),
            SVC_FILE_OPEN
            | SVC_FILE_READ
            | SVC_FILE_WRITE
            | SVC_FILE_CLOSE
            | SVC_FILE_LIST
            | SVC_FILE_DELETE
            | SVC_FILE_RENAME
            | SVC_FILE_STAT => {
                // lx-files crate constants are seat numbers 20-27;
                // pass through directly.
                match self.files.as_mut() {
                    Some(f) => f.dispatch(service, data),
                    None => (STATUS_ACCESS_DENIED, Vec::new()),
                }
            }
            SVC_GPU_QUERY_ADAPTER | SVC_GPU_GET_CAPSETS => {
                services::gpu_dispatch(service, data)
            }
            SVC_STDIO_POLL | SVC_STDIN_WRITE | SVC_STDIN_CLOSE | SVC_STDIO_WAIT => {
                // Seat 40-43 -> lx-stdio crate 20-23.
                self.stdio.dispatch(service - 20, data)
            }
            SVC_REG_ENUM_KEYS
            | SVC_REG_ENUM_VALUES
            | SVC_REG_QUERY_VALUE
            | SVC_REG_SET_VALUE
            | SVC_REG_DELETE_VALUE
            | SVC_REG_DELETE_KEY
            | SVC_REG_NOTIFY_REGISTER
            | SVC_REG_NOTIFY_POLL
            | SVC_REG_CREATE_KEY => {
                // Seat 50-58 -> lx-registry-deep crate 20-28,
                // same Hive shallow 1/2 answer from.
                self.registry.dispatch(service - 30, data)
            }
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        }
    }
}

/// Seat loop: serve until `stop_after` requests handled (0 = forever).
pub fn serve(shm: &Shm, state: &mut SeatState, stop_after: u32) -> u32 {
    let mut done: u32 = 0;
    loop {
        // Bounded spin first (hot path: client is already running),
        // then futex sleep so an idle seat costs nothing.
        let mut head = shm.word(OFF_REQ_HEAD).load(Ordering::Acquire);
        if head == done {
            for _ in 0..4000 {
                core::hint::spin_loop();
                head = shm.word(OFF_REQ_HEAD).load(Ordering::Acquire);
                if head != done {
                    break;
                }
            }
        }
        if head == done {
            let word = unsafe { shm.ptr.add(OFF_REQ_HEAD) as *const u32 };
            futex_wait(word, done, Duration::from_millis(100));
            continue;
        }
        let (service, data) = read_slot(shm, OFF_REQ_SLOTS, done);
        let (status, payload) = state.dispatch(service, &data);
        write_slot(shm, OFF_REPLY_SLOTS, done, status as u32, &payload);
        fence(Ordering::SeqCst);
        shm.word(OFF_REPLY_HEAD).store(done + 1, Ordering::Release);
        futex_wake(unsafe { shm.ptr.add(OFF_REPLY_HEAD) as *const u32 });
        done += 1;
        if stop_after != 0 && done >= stop_after {
            return done;
        }
    }
}

/// Client: one outstanding request. Bounded wait, fail closed.
pub fn call(shm: &Shm, service: u32, data: &[u8], timeout: Duration) -> Result<(i32, Vec<u8>), String> {
    if data.len() > DATA_MAX {
        return Err(format!(
            "payload {} bytes over ring max {DATA_MAX}; rejected, not truncated",
            data.len()
        ));
    }
    let seq = shm.word(OFF_REQ_HEAD).load(Ordering::Acquire);
    write_slot(shm, OFF_REQ_SLOTS, seq, service, data);
    fence(Ordering::SeqCst);
    shm.word(OFF_REQ_HEAD).store(seq + 1, Ordering::Release);
    futex_wake(unsafe { shm.ptr.add(OFF_REQ_HEAD) as *const u32 });

    // Bounded spin first: seat thread is hot during bursts.
    for _ in 0..4000 {
        if shm.word(OFF_REPLY_HEAD).load(Ordering::Acquire) > seq {
            let (status, payload) = read_slot(shm, OFF_REPLY_SLOTS, seq);
            return Ok((status as i32, payload));
        }
        core::hint::spin_loop();
    }
    let deadline = Instant::now() + timeout;
    loop {
        let reply_head = shm.word(OFF_REPLY_HEAD).load(Ordering::Acquire);
        if reply_head > seq {
            let (status, payload) = read_slot(shm, OFF_REPLY_SLOTS, seq);
            return Ok((status as i32, payload));
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "no reply for service {service} seq {seq} within {timeout:?}; fail closed"
            ));
        }
        let word = unsafe { shm.ptr.add(OFF_REPLY_HEAD) as *const u32 };
        futex_wait(word, reply_head, deadline - now);
    }
}


/// Reverse channel, seat side: ask the guest stub an NT question.
/// Same slot layout and doorbell, mirrored heads. Bounded, fail closed.
pub fn reverse_call(shm: &Shm, service: u32, data: &[u8], timeout: Duration) -> Result<(i32, Vec<u8>), String> {
    let seq = shm.word(OFF_REV_REQ_HEAD).load(Ordering::Acquire);
    write_slot(shm, OFF_REV_REQ_SLOTS, seq, service, data);
    fence(Ordering::SeqCst);
    shm.word(OFF_REV_REQ_HEAD).store(seq + 1, Ordering::Release);
    futex_wake(unsafe { shm.ptr.add(OFF_REV_REQ_HEAD) as *const u32 });
    let deadline = Instant::now() + timeout;
    loop {
        let reply_head = shm.word(OFF_REV_REPLY_HEAD).load(Ordering::Acquire);
        if reply_head > seq {
            let (status, payload) = read_slot(shm, OFF_REV_REPLY_SLOTS, seq);
            return Ok((status as i32, payload));
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!("no reverse reply for service {service} within {timeout:?}; fail closed"));
        }
        let word = unsafe { shm.ptr.add(OFF_REV_REPLY_HEAD) as *const u32 };
        futex_wait(word, reply_head, deadline - now);
    }
}

/// Reverse channel, guest-stub side: answer seat questions until
/// `stop_after` handled (0 = forever). Unknown service fails closed.
/// The stub answers nt-query-version from its own NT identity; in the
/// pod this is the guest NK kernel answering, here the client stub.
pub fn serve_reverse(shm: &Shm, stop_after: u32) -> u32 {
    let mut done: u32 = 0;
    loop {
        let head = shm.word(OFF_REV_REQ_HEAD).load(Ordering::Acquire);
        if head == done {
            let word = unsafe { shm.ptr.add(OFF_REV_REQ_HEAD) as *const u32 };
            futex_wait(word, done, Duration::from_millis(100));
            continue;
        }
        let (service, data) = read_slot(shm, OFF_REV_REQ_SLOTS, done);
        let (status, payload): (i32, Vec<u8>) = match service {
            REV_NT_QUERY_VERSION => (STATUS_OK, b"10.0.19045".to_vec()),
            // Compositor input frame: validate shape, ack with
            // hwnd echoed. Guest WndProc delivery is stub-driver
            // work in the pod, named, not faked here.
            REV_WIN_INPUT if data.len() == services::INPUT_SIZE => {
                (STATUS_OK, data[..8].to_vec())
            }
            REV_WIN_INPUT => (STATUS_INVALID_PARAMETER, Vec::new()),
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        };
        write_slot(shm, OFF_REV_REPLY_SLOTS, done, status as u32, &payload);
        fence(Ordering::SeqCst);
        shm.word(OFF_REV_REPLY_HEAD).store(done + 1, Ordering::Release);
        futex_wake(unsafe { shm.ptr.add(OFF_REV_REPLY_HEAD) as *const u32 });
        done += 1;
        if stop_after != 0 && done >= stop_after {
            return done;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_service_fails_closed() {
        let mut s = SeatState::default();
        let (status, _) = s.dispatch(9999, b"x");
        assert_eq!(status, STATUS_NOT_IMPLEMENTED);
    }

    #[test]
    fn hive_set_then_query() {
        let mut s = SeatState::default();
        let (st, _) = s.dispatch(SVC_REG_SET, b"OliverTree\0RustyTree");
        assert_eq!(st, STATUS_OK);
        let (st, v) = s.dispatch(SVC_REG_QUERY, b"OliverTree");
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"RustyTree");
        let (st, _) = s.dispatch(SVC_REG_QUERY, b"missing");
        assert_eq!(st, STATUS_NOT_FOUND);
    }

    #[test]
    fn event_signal_then_wait_check() {
        let mut s = SeatState::default();
        let (st, _) = s.dispatch(SVC_EVENT_WAIT_CHECK, b"ev1");
        assert_eq!(st, WAIT_TIMEOUT);
        let (st, _) = s.dispatch(SVC_EVENT_SIGNAL, b"ev1");
        assert_eq!(st, STATUS_OK);
        let (st, _) = s.dispatch(SVC_EVENT_WAIT_CHECK, b"ev1");
        assert_eq!(st, STATUS_OK);
    }

    #[test]
    fn ring_round_trip_in_process() {
        let path = format!("/tmp/lx-direct-test-{}.shm", std::process::id());
        let seat_shm = Shm::create(&path).unwrap();
        let client_shm = Shm::open(&path, Duration::from_secs(2)).unwrap();
        let handle = std::thread::spawn(move || {
            let mut state = SeatState::default();
            serve(&seat_shm, &mut state, 3)
        });
        let (st, _) = call(&client_shm, SVC_REG_SET, b"k\0v", Duration::from_secs(2)).unwrap();
        assert_eq!(st, STATUS_OK);
        let (st, v) = call(&client_shm, SVC_REG_QUERY, b"k", Duration::from_secs(2)).unwrap();
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"v");
        let (st, _) = call(&client_shm, 4242, b"", Duration::from_secs(2)).unwrap();
        assert_eq!(st, STATUS_NOT_IMPLEMENTED);
        assert_eq!(handle.join().unwrap(), 3);
        let _ = std::fs::remove_file(&path);
    }
    fn create_fixture(tag: &str) -> (SeatState, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("lx-create-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Windows/System32")).unwrap();
        let exe = root.join("Windows/System32/rt-hello.exe");
        std::fs::write(&exe, "#!/bin/sh\necho \"$NT_SESSION $1\" > marker.txt\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut s = SeatState::default();
        s.create_root = Some(root.clone());
        s.create_allow = vec!["rt-hello.exe".to_string()];
        (s, root)
    }

    #[test]
    fn create_process_spawns_real_pid_in_root() {
        let (mut s, root) = create_fixture("spawn");
        let (st, v) = s.dispatch(
            SVC_CREATE_PROCESS,
            b"C:\\Windows\\System32\\rt-hello.exe\0C:\\Windows\\System32\0oliver",
        );
        assert_eq!(st, STATUS_OK);
        let text = String::from_utf8(v).unwrap();
        let pid: u32 = text.strip_prefix("pid=").unwrap().parse().unwrap();
        assert!(pid > 0);
        // Child writes marker in guest cwd, session env present.
        let marker = root.join("Windows/System32/marker.txt");
        for _ in 0..100 {
            if marker.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "1 oliver");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_process_fails_closed() {
        // Unconfigured seat denies.
        let mut s = SeatState::default();
        let (st, v) = s.dispatch(SVC_CREATE_PROCESS, b"C:\\app.exe");
        assert_eq!(st, STATUS_ACCESS_DENIED);
        assert!(v.is_empty());
        let (mut s, root) = create_fixture("deny");
        // Not allowlisted.
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, b"C:\\Windows\\System32\\evil.exe");
        assert_eq!(st, STATUS_ACCESS_DENIED);
        // Traversal outside root (allowlisted basename, escapes).
        let (st, _) = s.dispatch(
            SVC_CREATE_PROCESS,
            b"C:\\..\\..\\bin\\rt-hello.exe",
        );
        assert_eq!(st, STATUS_NOT_FOUND);
        // Missing file inside root.
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, b"rt-hello.exe");
        assert_eq!(st, STATUS_NOT_FOUND);
        // Oversize field / too many args.
        let big = format!("C:\\{}.exe", "a".repeat(200));
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, big.as_bytes());
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        let many = format!("rt-hello.exe\0\0{}", vec!["x"; 17].join("\0"));
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, many.as_bytes());
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        // Empty payload.
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, b"");
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_process_cwd_start_in_exact_and_refused() {
        let (mut s, root) = create_fixture("cwd");
        let exe = root.join("Windows/System32/rt-hello.exe");
        std::fs::write(
            &exe,
            "#!/bin/sh\n{ pwd -P; echo \"arg=$1\"; } > cwd-marker.txt\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let docs = root.join("Users/Public/My Docs");
        std::fs::create_dir_all(&docs).unwrap();
        let guest_exe = "C:\\Windows\\System32\\rt-hello.exe";
        // "Start in" with spaces: real child cwd exact (pwd -P).
        let payload = format!("{guest_exe}\0C:\\Users\\Public\\My Docs\0oliver");
        let (st, v) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
        assert_eq!(st, STATUS_OK, "{}", String::from_utf8_lossy(&v));
        let marker = docs.join("cwd-marker.txt");
        for _ in 0..100 {
            if marker.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap(),
            format!("{}\narg=oliver\n", docs.canonicalize().unwrap().display())
        );
        std::fs::remove_file(&marker).unwrap();
        // Refusals, nothing spawned: nonexistent / a file /
        // escaping the root = OBJECT_PATH_NOT_FOUND; relative /
        // UNC / control char / oversize shape = INVALID_PARAMETER.
        for (cwd, want) in [
            ("C:\\Nope\\Missing", STATUS_OBJECT_PATH_NOT_FOUND),
            ("C:\\Windows\\System32\\rt-hello.exe", STATUS_OBJECT_PATH_NOT_FOUND),
            ("C:\\..\\..\\etc", STATUS_OBJECT_PATH_NOT_FOUND),
            ("Windows\\System32", STATUS_INVALID_PARAMETER),
            ("\\\\server\\share", STATUS_INVALID_PARAMETER),
            ("/tmp", STATUS_INVALID_PARAMETER),
            ("C:\\Bad\u{1}Dir", STATUS_INVALID_PARAMETER),
        ] {
            let payload = format!("{guest_exe}\0{cwd}\0oliver");
            let (st, v) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
            assert_eq!(st, want, "cwd {cwd:?}");
            assert!(v.is_empty(), "cwd {cwd:?}");
        }
        let big_cwd = format!("C:\\{}", "a".repeat(160));
        let payload = format!("{guest_exe}\0{big_cwd}\0oliver");
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        std::thread::sleep(Duration::from_millis(150));
        assert!(!marker.exists(), "refused cwd still spawned");
        assert!(
            !root.join("cwd-marker.txt").exists(),
            "refused cwd spawned in root"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn env_fixture(tag: &str) -> (SeatState, std::path::PathBuf) {
        let (s, root) = create_fixture(tag);
        let exe = root.join("Windows/System32/rt-hello.exe");
        std::fs::write(
            &exe,
            "#!/bin/sh\n{\n\
             echo \"NT_SESSION=${NT_SESSION-unset}\"\n\
             echo \"__COMPAT_LAYER=${__COMPAT_LAYER-unset}\"\n\
             echo \"RT_SHIM_EXE=${RT_SHIM_EXE-unset}\"\n\
             echo \"RT_SHIM_VERSION_LIE=${RT_SHIM_VERSION_LIE-unset}\"\n\
             echo \"RT_SHIM_ELEVATE=${RT_SHIM_ELEVATE-unset}\"\n\
             echo \"RT_SHOW=${RT_SHOW-unset}\"\n\
             echo \"arg=$1\"\n\
             } > env-marker.txt\n",
        )
        .unwrap();
        (s, root)
    }

    fn wait_marker(root: &std::path::Path) -> String {
        let marker = root.join("env-marker.txt");
        for _ in 0..100 {
            if let Ok(t) = std::fs::read_to_string(&marker) {
                if t.contains("arg=") {
                    return t;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("env marker never written under {}", root.display());
    }

    #[test]
    fn create_process_forwards_shim_env_exact() {
        let (mut s, root) = env_fixture("envfwd");
        let payload = format!(
            "C:\\Windows\\System32\\rt-hello.exe\0\0{ENV_BLOCK_BEGIN}\0\
             __COMPAT_LAYER=WINXPSP3\0RT_SHIM_EXE=rt-hello.exe\0\
             RT_SHIM_VERSION_LIE=WINXPSP3\0RT_SHIM_ELEVATE=1\0\
             {ENV_BLOCK_END}\0oliver"
        );
        let (st, v) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
        assert_eq!(st, STATUS_OK, "{}", String::from_utf8_lossy(&v));
        assert_eq!(
            wait_marker(&root),
            "NT_SESSION=1\n__COMPAT_LAYER=WINXPSP3\n\
             RT_SHIM_EXE=rt-hello.exe\nRT_SHIM_VERSION_LIE=WINXPSP3\n\
             RT_SHIM_ELEVATE=1\nRT_SHOW=unset\narg=oliver\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_process_no_env_block_child_env_clean() {
        let (mut s, root) = env_fixture("envclean");
        let (st, _) = s.dispatch(
            SVC_CREATE_PROCESS,
            b"C:\\Windows\\System32\\rt-hello.exe\0\0oliver",
        );
        assert_eq!(st, STATUS_OK);
        assert_eq!(
            wait_marker(&root),
            "NT_SESSION=1\n__COMPAT_LAYER=unset\nRT_SHIM_EXE=unset\n\
             RT_SHIM_VERSION_LIE=unset\nRT_SHIM_ELEVATE=unset\nRT_SHOW=unset\narg=oliver\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_process_bad_shim_env_refused_no_spawn() {
        let (mut s, root) = env_fixture("envdeny");
        let exe = "C:\\Windows\\System32\\rt-hello.exe";
        for block in [
            // Unknown tag key.
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_BOGUS=1\0{ENV_BLOCK_END}"),
            // Non-shim key (env injection attempt).
            format!("{ENV_BLOCK_BEGIN}\0LD_PRELOAD=/tmp/x.so\0{ENV_BLOCK_END}"),
            // Malformed entry, no '='.
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_ELEVATE\0{ENV_BLOCK_END}"),
            // Empty value (empty-string fake).
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_VERSION_LIE=\0{ENV_BLOCK_END}"),
            // Boolean tag not exactly 1.
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_ELEVATE=yes\0{ENV_BLOCK_END}"),
            // Duplicate key.
            format!(
                "{ENV_BLOCK_BEGIN}\0RT_SHIM_VERSION_LIE=WIN95\0\
                 RT_SHIM_VERSION_LIE=WINXPSP3\0{ENV_BLOCK_END}"
            ),
            // Tags recorded for a different exe.
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_EXE=other.exe\0{ENV_BLOCK_END}"),
            // Missing end marker.
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_ELEVATE=1"),
            // Empty block.
            format!("{ENV_BLOCK_BEGIN}\0{ENV_BLOCK_END}"),
            // Value charset outside the plan contract.
            format!("{ENV_BLOCK_BEGIN}\0RT_SHIM_VERSION_LIE=$(id)\0{ENV_BLOCK_END}"),
        ] {
            let payload = format!("{exe}\0\0{block}\0oliver");
            let (st, v) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
            assert_eq!(st, STATUS_INVALID_PARAMETER, "block {block:?}");
            assert!(v.is_empty());
        }
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !root.join("env-marker.txt").exists(),
            "refused shim env still spawned"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_process_rt_show_exact_and_bad_refused() {
        let (mut s, root) = env_fixture("rtshow");
        let exe = "C:\\Windows\\System32\\rt-hello.exe";
        // Shortcut Run: state rides the env block exact.
        let payload = format!(
            "{exe}\0\0{ENV_BLOCK_BEGIN}\0RT_SHOW=maximized\0{ENV_BLOCK_END}\0oliver"
        );
        let (st, v) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
        assert_eq!(st, STATUS_OK, "{}", String::from_utf8_lossy(&v));
        assert!(wait_marker(&root).contains("RT_SHOW=maximized\n"));
        let _ = std::fs::remove_file(root.join("env-marker.txt"));
        // Invalid / duplicate RT_SHOW refuses whole, no spawn.
        for block in [
            format!("{ENV_BLOCK_BEGIN}\0RT_SHOW=hidden\0{ENV_BLOCK_END}"),
            format!("{ENV_BLOCK_BEGIN}\0RT_SHOW=7\0{ENV_BLOCK_END}"),
            format!(
                "{ENV_BLOCK_BEGIN}\0RT_SHOW=normal\0RT_SHOW=minimized\0{ENV_BLOCK_END}"
            ),
        ] {
            let payload = format!("{exe}\0\0{block}\0oliver");
            let (st, v) = s.dispatch(SVC_CREATE_PROCESS, payload.as_bytes());
            assert_eq!(st, STATUS_INVALID_PARAMETER, "block {block:?}");
            assert!(v.is_empty());
        }
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !root.join("env-marker.txt").exists(),
            "refused RT_SHOW still spawned"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Own-code Shell Link fixture builder (no Microsoft
    /// binary): header + optional IDList + LinkInfo (ANSI and
    /// Unicode base/suffix) + StringData + ExtraData tail.
    struct LnkFixture {
        flags: u32,
        show: u32,
        idlist: Option<Vec<u8>>,
        base: Option<String>,
        suffix: Option<String>,
        unicode_linkinfo: bool,
        name: Option<String>,
        relative: Option<String>,
        working_dir: Option<String>,
        arguments: Option<String>,
        icon: Option<String>,
    }
    impl Default for LnkFixture {
        fn default() -> Self {
            LnkFixture {
                // HasLinkInfo | HasWorkingDir | HasArguments | IsUnicode
                flags: 0x2 | 0x10 | 0x20 | 0x80,
                show: 1,
                idlist: None,
                base: Some("C:\\Windows\\System32\\rt-hello.exe".into()),
                suffix: Some(String::new()),
                unicode_linkinfo: true,
                name: None,
                relative: None,
                working_dir: Some("C:\\Users\\Public".into()),
                arguments: Some("/open \"hello world\"".into()),
                icon: None,
            }
        }
    }
    fn lnk_fixture(f: &LnkFixture) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0x4cu32.to_le_bytes());
        out.extend_from_slice(&LNK_CLSID);
        out.extend_from_slice(&f.flags.to_le_bytes());
        out.extend_from_slice(&[0u8; 28]); // attrs + 3 FILETIMEs
        out.extend_from_slice(&0u32.to_le_bytes()); // FileSize
        out.extend_from_slice(&0i32.to_le_bytes()); // IconIndex
        out.extend_from_slice(&f.show.to_le_bytes());
        out.extend_from_slice(&[0u8; 12]); // HotKey + reserved
        assert_eq!(out.len(), 76);
        if f.flags & 0x1 != 0 {
            let id = f.idlist.clone().unwrap_or_default();
            out.extend_from_slice(&(id.len() as u16).to_le_bytes());
            out.extend_from_slice(&id);
        }
        if f.flags & 0x2 != 0 {
            let header_size: u32 = if f.unicode_linkinfo { 0x24 } else { 0x1c };
            let base = f.base.clone().unwrap_or_default();
            let suffix = f.suffix.clone().unwrap_or_default();
            let mut info = vec![0u8; header_size as usize];
            let put = |info: &mut Vec<u8>, bytes: &[u8]| -> u32 {
                let off = info.len() as u32;
                info.extend_from_slice(bytes);
                info.push(0);
                off
            };
            let base_off = put(&mut info, base.as_bytes());
            let suffix_off = put(&mut info, suffix.as_bytes());
            let (base_u_off, suffix_u_off) = if f.unicode_linkinfo {
                let b: Vec<u8> = base.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                let bo = info.len() as u32;
                info.extend_from_slice(&b);
                info.extend_from_slice(&[0, 0]);
                let sf: Vec<u8> = suffix
                    .encode_utf16()
                    .flat_map(|u| u.to_le_bytes())
                    .collect();
                let so = info.len() as u32;
                info.extend_from_slice(&sf);
                info.extend_from_slice(&[0, 0]);
                (bo, so)
            } else {
                (0, 0)
            };
            let size = info.len() as u32;
            info[0..4].copy_from_slice(&size.to_le_bytes());
            info[4..8].copy_from_slice(&header_size.to_le_bytes());
            let info_flags: u32 = if f.base.is_some() { 0x1 } else { 0x2 };
            info[8..12].copy_from_slice(&info_flags.to_le_bytes());
            info[16..20].copy_from_slice(&base_off.to_le_bytes());
            info[24..28].copy_from_slice(&suffix_off.to_le_bytes());
            if f.unicode_linkinfo {
                info[28..32].copy_from_slice(&base_u_off.to_le_bytes());
                info[32..36].copy_from_slice(&suffix_u_off.to_le_bytes());
            }
            out.extend_from_slice(&info);
        }
        let unicode = f.flags & 0x80 != 0;
        for (bit, field) in [
            (0x4, &f.name),
            (0x8, &f.relative),
            (0x10, &f.working_dir),
            (0x20, &f.arguments),
            (0x40, &f.icon),
        ] {
            if f.flags & bit == 0 {
                continue;
            }
            let s = field.clone().unwrap_or_default();
            if unicode {
                let units: Vec<u16> = s.encode_utf16().collect();
                out.extend_from_slice(&(units.len() as u16).to_le_bytes());
                out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            } else {
                out.extend_from_slice(&(s.len() as u16).to_le_bytes());
                out.extend_from_slice(s.as_bytes());
            }
        }
        out.extend_from_slice(&0u32.to_le_bytes()); // ExtraData terminal
        out
    }

    #[test]
    fn shell_link_parse_exact() {
        // Unicode StringData + Unicode LinkInfo, minimized.
        let link = parse_shell_link(&lnk_fixture(&LnkFixture {
            show: 7,
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(link.target, "C:\\Windows\\System32\\rt-hello.exe");
        assert_eq!(link.show, "minimized");
        assert_eq!(link.working_dir.as_deref(), Some("C:\\Users\\Public"));
        assert_eq!(link.arguments.as_deref(), Some("/open \"hello world\""));
        // IDList skipped, name/relative/icon in spec order,
        // maximized, base dir + suffix joined with separator.
        let link = parse_shell_link(&lnk_fixture(&LnkFixture {
            flags: 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80,
            show: 3,
            idlist: Some(vec![0x14, 0x00, 0x1f, 0x50]),
            base: Some("C:\\Program Files\\App".into()),
            suffix: Some("app.exe".into()),
            name: Some("My App".into()),
            relative: Some("..\\App\\app.exe".into()),
            icon: Some("C:\\Program Files\\App\\app.exe".into()),
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(link.target, "C:\\Program Files\\App\\app.exe");
        assert_eq!(link.show, "maximized");
        assert_eq!(link.name.as_deref(), Some("My App"));
        assert_eq!(link.relative_path.as_deref(), Some("..\\App\\app.exe"));
        assert_eq!(
            link.icon_location.as_deref(),
            Some("C:\\Program Files\\App\\app.exe")
        );
        // ANSI form (no IsUnicode, 0x1C LinkInfo header).
        let link = parse_shell_link(&lnk_fixture(&LnkFixture {
            flags: 0x2 | 0x10 | 0x20,
            unicode_linkinfo: false,
            base: Some("C:\\Windows\\System32\\".into()),
            suffix: Some("\\rt-hello.exe".into()),
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(link.target, "C:\\Windows\\System32\\rt-hello.exe");
        assert_eq!(link.show, "normal");
    }

    #[test]
    fn shell_link_parse_refused() {
        let good = lnk_fixture(&LnkFixture::default());
        assert_eq!(parse_shell_link(&good[..40]), Err("too-small"));
        let mut bad = good.clone();
        bad[4] = 0xff;
        assert_eq!(parse_shell_link(&bad), Err("bad-clsid"));
        let mut bad = good.clone();
        bad[0] = 0x50;
        assert_eq!(parse_shell_link(&bad), Err("bad-header-size"));
        // ShowCommand outside 1/3/7 refuses (stricter than
        // MS-SHLLINK normalize-to-normal, fail closed).
        for show in [0u32, 2, 5, 0xffff] {
            assert_eq!(
                parse_shell_link(&lnk_fixture(&LnkFixture {
                    show,
                    ..Default::default()
                })),
                Err("bad-show-command"),
                "show {show}"
            );
        }
        // Relative-path only, no LinkInfo target.
        assert_eq!(
            parse_shell_link(&lnk_fixture(&LnkFixture {
                flags: 0x8 | 0x80,
                base: None,
                relative: Some("..\\rt-hello.exe".into()),
                working_dir: None,
                arguments: None,
                ..Default::default()
            })),
            Err("relative-target-only")
        );
        // Network-only LinkInfo (no local base path flag).
        assert_eq!(
            parse_shell_link(&lnk_fixture(&LnkFixture {
                base: None,
                ..Default::default()
            })),
            Err("no-target")
        );
        // Truncated StringData / LinkInfo / IDList.
        assert_eq!(
            parse_shell_link(&good[..good.len() - 8]),
            Err("truncated-stringdata")
        );
        assert_eq!(parse_shell_link(&good[..90]), Err("truncated-linkinfo"));
        assert_eq!(
            parse_shell_link(&lnk_fixture(&LnkFixture {
                flags: 0x1 | 0x2 | 0x80,
                idlist: Some(vec![0u8; 300]),
                working_dir: None,
                arguments: None,
                ..Default::default()
            })[..100]),
            Err("truncated-idlist")
        );
        // Control char in working dir; oversize string count.
        assert_eq!(
            parse_shell_link(&lnk_fixture(&LnkFixture {
                working_dir: Some("C:\\Bad\u{1}Dir".into()),
                ..Default::default()
            })),
            Err("control-char")
        );
        assert_eq!(
            parse_shell_link(&lnk_fixture(&LnkFixture {
                arguments: Some("x".repeat(4097)),
                ..Default::default()
            })),
            Err("string-too-long")
        );
    }

    fn utf16_bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
    }

    #[test]
    fn window_services_renumbered() {
        let mut s = SeatState::default();
        // Register class 10 -> atom 0xC001.
        let mut reg = vec![0u8; 24];
        reg[0..8].copy_from_slice(&1u64.to_le_bytes());
        reg.extend_from_slice(&utf16_bytes("OliverClass"));
        let (st, v) = s.dispatch(SVC_WIN_REGISTER_CLASS, &reg);
        assert_eq!(st, STATUS_OK);
        assert_eq!(u16::from_le_bytes(v[..2].try_into().unwrap()), 0xC001);
        // Create 11 -> hwnd 0x10002, WM_CREATE queued.
        let mut create = vec![0u8; 52];
        create[0..8].copy_from_slice(&1u64.to_le_bytes());
        create[8..16].copy_from_slice(&7u64.to_le_bytes());
        create[16..18].copy_from_slice(&0xC001u16.to_le_bytes());
        create.extend_from_slice(&utf16_bytes("OliverTree"));
        let (st, v) = s.dispatch(SVC_WIN_CREATE, &create);
        assert_eq!(st, STATUS_OK);
        let hwnd = u64::from_le_bytes(v[..8].try_into().unwrap());
        assert_eq!(hwnd, 0x10002);
        // Show 12, get-message 15 drains WM_CREATE then WM_PAINT.
        let mut show = vec![0u8; 16];
        show[..8].copy_from_slice(&hwnd.to_le_bytes());
        show[8] = 1;
        let (st, _) = s.dispatch(SVC_WIN_SHOW, &show);
        assert_eq!(st, STATUS_OK);
        let mut get = vec![0u8; 16];
        get[..8].copy_from_slice(&7u64.to_le_bytes());
        get[8] = 1;
        let (st, msg) = s.dispatch(SVC_WIN_GET_MESSAGE, &get);
        assert_eq!(st, STATUS_OK);
        assert_eq!(msg.len(), 48);
        assert_eq!(u32::from_le_bytes(msg[8..12].try_into().unwrap()), 0x0001);
        let (st, msg) = s.dispatch(SVC_WIN_GET_MESSAGE, &get);
        assert_eq!(st, STATUS_OK);
        assert_eq!(u32::from_le_bytes(msg[8..12].try_into().unwrap()), 0x000F);
        // Input injection queues WM_LBUTTONDOWN, frame for rev 102.
        let (st, frame) = s.inject_input(hwnd, 0x0201, 0, 0, 5, 6);
        assert_eq!(st, STATUS_OK);
        assert_eq!(frame.len(), services::INPUT_SIZE);
        let (st, msg) = s.dispatch(SVC_WIN_GET_MESSAGE, &get);
        assert_eq!(st, STATUS_OK);
        assert_eq!(u32::from_le_bytes(msg[8..12].try_into().unwrap()), 0x0201);
        // Destroy 13, bad hwnd fails closed, old numbers dead.
        let (st, _) = s.dispatch(SVC_WIN_DESTROY, &hwnd.to_le_bytes());
        assert_eq!(st, STATUS_OK);
        let (st, _) = s.dispatch(SVC_WIN_DESTROY, &hwnd.to_le_bytes());
        assert_eq!(st, services::STATUS_INVALID_HANDLE);
        let (st, _) = s.dispatch(6, &reg);
        assert_eq!(st, STATUS_NOT_IMPLEMENTED);
    }

    #[test]
    fn file_and_gpu_services_renumbered() {
        let root = std::env::temp_dir()
            .join(format!("lx-int-files-{}", std::process::id()))
            .join("root/users/mikal");
        let _ = std::fs::remove_dir_all(root.parent().unwrap().parent().unwrap());
        let mut s = SeatState::default().with_profile(root.clone()).unwrap();
        // File open 20 write-truncate, write 22, close 23, read back.
        let mut open = vec![1u8];
        open.extend_from_slice(br"C:\users\mikal\Documents\save.txt");
        let (st, v) = s.dispatch(SVC_FILE_OPEN, &open);
        assert_eq!(st, STATUS_OK);
        let handle = u32::from_le_bytes(v[..4].try_into().unwrap());
        let mut write = Vec::new();
        write.extend_from_slice(&handle.to_le_bytes());
        write.extend_from_slice(&0u64.to_le_bytes());
        write.extend_from_slice(b"OliverTree");
        let (st, _) = s.dispatch(SVC_FILE_WRITE, &write);
        assert_eq!(st, STATUS_OK);
        let (st, _) = s.dispatch(SVC_FILE_CLOSE, &handle.to_le_bytes());
        assert_eq!(st, STATUS_OK);
        let mut open = vec![0u8];
        open.extend_from_slice(br"C:\users\mikal\Documents\save.txt");
        let (st, v) = s.dispatch(SVC_FILE_OPEN, &open);
        assert_eq!(st, STATUS_OK);
        let handle = u32::from_le_bytes(v[..4].try_into().unwrap());
        let mut read = Vec::new();
        read.extend_from_slice(&handle.to_le_bytes());
        read.extend_from_slice(&0u64.to_le_bytes());
        read.extend_from_slice(&200u16.to_le_bytes());
        let (st, v) = s.dispatch(SVC_FILE_READ, &read);
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"OliverTree");
        // Traversal denied through seat numbers too.
        let mut evil = vec![0u8];
        evil.extend_from_slice(br"C:\users\mikal\..\..\etc\passwd");
        let (st, _) = s.dispatch(SVC_FILE_OPEN, &evil);
        assert_ne!(st, STATUS_OK);
        // GPU 30/31 dummy identity, bad version fails closed.
        let (st, v) = s.dispatch(SVC_GPU_QUERY_ADAPTER, &1u32.to_le_bytes());
        assert_eq!(st, STATUS_OK);
        assert_eq!(v.len(), services::ADAPTER_SIZE);
        assert_eq!(u32::from_le_bytes(v[0..4].try_into().unwrap()), 0x1414);
        let (st, v) = s.dispatch(SVC_GPU_GET_CAPSETS, &1u32.to_le_bytes());
        assert_eq!(st, STATUS_OK);
        assert_eq!(u32::from_le_bytes(v[0..4].try_into().unwrap()), 1);
        let (st, _) = s.dispatch(SVC_GPU_QUERY_ADAPTER, &99u32.to_le_bytes());
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        let _ = std::fs::remove_dir_all(root.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn security_gate_and_norn_wrap() {
        let mut s = SeatState::default();
        s.dispatch(SVC_REG_SET, b"k\0v");
        // Pure queries: promotion after 10, then provisional hits.
        for _ in 0..15 {
            let (st, v) = s.dispatch(SVC_REG_QUERY, b"k");
            assert_eq!(st, STATUS_OK);
            assert_eq!(v, b"v");
        }
        let c = s.norn_counters();
        assert!(c.cache_hits > 0, "hits={}", c.cache_hits);
        assert!(c.promotions >= 1);
        // Mutation invalidates: next query goes back to seat truth.
        s.dispatch(SVC_REG_SET, b"k\0v2");
        let hits_before = s.norn_counters().cache_hits;
        let (st, v) = s.dispatch(SVC_REG_QUERY, b"k");
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"v2");
        assert_eq!(s.norn_counters().cache_hits, hits_before);
        // Audit: allow lines for wired, deny for unknown + create
        // process while unconfigured (gate denies, not just inner).
        let (st, _) = s.dispatch(SVC_CREATE_PROCESS, b"C:\\app.exe");
        assert_eq!(st, STATUS_ACCESS_DENIED);
        let (st, _) = s.dispatch(9999, b"x");
        assert_eq!(st, STATUS_NOT_IMPLEMENTED);
        let audit = s.audit_lines().join("\n");
        assert!(audit.contains("ALLOW registry-query"), "{audit}");
        assert!(audit.contains("DENY create-process"), "{audit}");
        assert!(audit.contains("DENY service-9999"), "{audit}");
    }

    #[test]
    fn ring_new_services_round_trip() {
        let path = format!("/tmp/lx-direct-int-{}.shm", std::process::id());
        let seat_shm = Shm::create(&path).unwrap();
        let client_shm = Shm::open(&path, Duration::from_secs(2)).unwrap();
        let handle = std::thread::spawn(move || {
            let mut state = SeatState::default();
            serve(&seat_shm, &mut state, 3)
        });
        let (st, v) = call(
            &client_shm,
            SVC_GPU_QUERY_ADAPTER,
            &1u32.to_le_bytes(),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(st, STATUS_OK);
        assert_eq!(v.len(), services::ADAPTER_SIZE);
        let mut reg = vec![0u8; 24];
        reg.extend_from_slice(&utf16_bytes("RingClass"));
        let (st, v) = call(&client_shm, SVC_WIN_REGISTER_CLASS, &reg, Duration::from_secs(2))
            .unwrap();
        assert_eq!(st, STATUS_OK);
        assert_eq!(u16::from_le_bytes(v[..2].try_into().unwrap()), 0xC001);
        let (st, _) = call(&client_shm, 6, b"x", Duration::from_secs(2)).unwrap();
        assert_eq!(st, STATUS_NOT_IMPLEMENTED);
        assert_eq!(handle.join().unwrap(), 3);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reverse_channel_seat_asks_guest() {
        let path = format!("/tmp/lx-direct-rev-test-{}.shm", std::process::id());
        let seat_shm = Shm::create(&path).unwrap();
        let client_shm = Shm::open(&path, Duration::from_secs(2)).unwrap();
        let handle = std::thread::spawn(move || serve_reverse(&client_shm, 2));
        let (st, v) = reverse_call(&seat_shm, REV_NT_QUERY_VERSION, b"", Duration::from_secs(2)).unwrap();
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"10.0.19045");
        let (st, _) = reverse_call(&seat_shm, 9999, b"", Duration::from_secs(2)).unwrap();
        assert_eq!(st, STATUS_NOT_IMPLEMENTED);
        assert_eq!(handle.join().unwrap(), 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn files_24_27_list_stat_rename_delete() {
        let root = std::env::temp_dir()
            .join(format!("lx-polish-files-{}", std::process::id()))
            .join("root/users/mikal");
        let _ = std::fs::remove_dir_all(root.parent().unwrap().parent().unwrap());
        let mut s = SeatState::default().with_profile(root.clone()).unwrap();
        let mut open = vec![1u8];
        open.extend_from_slice(br"C:\users\mikal\Documents\a.txt");
        let (st, v) = s.dispatch(SVC_FILE_OPEN, &open);
        assert_eq!(st, STATUS_OK);
        let handle = u32::from_le_bytes(v[..4].try_into().unwrap());
        let mut write = handle.to_le_bytes().to_vec();
        write.extend_from_slice(&0u64.to_le_bytes());
        write.extend_from_slice(b"Oliver");
        assert_eq!(s.dispatch(SVC_FILE_WRITE, &write).0, STATUS_OK);
        assert_eq!(s.dispatch(SVC_FILE_CLOSE, &handle.to_le_bytes()).0, STATUS_OK);
        // List 24: start u16 + path, entry name present.
        let mut list = 0u16.to_le_bytes().to_vec();
        list.extend_from_slice(br"C:\users\mikal\Documents");
        let (st, v) = s.dispatch(SVC_FILE_LIST, &list);
        assert_eq!(st, STATUS_OK);
        assert!(String::from_utf8_lossy(&v).contains("a.txt"), "{v:?}");
        // Stat 27: kind + size 6.
        let (st, v) = s.dispatch(SVC_FILE_STAT, br"C:\users\mikal\Documents\a.txt");
        assert_eq!(st, STATUS_OK);
        assert_eq!(u64::from_le_bytes(v[1..9].try_into().unwrap()), 6);
        // Rename 26 then delete 25; second delete fails closed.
        let mut ren = vec![0u8];
        ren.extend_from_slice(br"C:\users\mikal\Documents\a.txt");
        ren.push(0);
        ren.extend_from_slice(br"C:\users\mikal\Documents\b.txt");
        assert_eq!(s.dispatch(SVC_FILE_RENAME, &ren).0, STATUS_OK);
        assert_eq!(
            s.dispatch(SVC_FILE_DELETE, br"C:\users\mikal\Documents\b.txt").0,
            STATUS_OK
        );
        assert_ne!(
            s.dispatch(SVC_FILE_DELETE, br"C:\users\mikal\Documents\b.txt").0,
            STATUS_OK
        );
        let _ = std::fs::remove_dir_all(root.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn stdio_40_43_create_piped_poll_wait() {
        let root = std::env::temp_dir().join(format!("lx-polish-stdio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Windows/System32")).unwrap();
        let exe = root.join("Windows/System32/rt-echo.exe");
        std::fs::write(&exe, "#!/bin/sh\necho hello-$1\necho oops >&2\nexit 7\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut s = SeatState::default();
        s.create_root = Some(root.clone());
        s.create_allow = vec!["rt-echo.exe".to_string()];
        let (st, v) = s.dispatch(
            SVC_CREATE_PROCESS,
            b"C:\\Windows\\System32\\rt-echo.exe\0C:\\Windows\\System32\0oliver",
        );
        assert_eq!(st, STATUS_OK);
        let pid: u32 = String::from_utf8(v).unwrap().strip_prefix("pid=").unwrap().parse().unwrap();
        // Poll stdout 40 until EOF flag, bytes byte-identical.
        let mut out = Vec::new();
        for _ in 0..200 {
            let mut req = pid.to_le_bytes().to_vec();
            req.push(1);
            let (st, v) = s.dispatch(SVC_STDIO_POLL, &req);
            assert_eq!(st, STATUS_OK);
            out.extend_from_slice(&v[9..]);
            if v[0] & 1 != 0 { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(out, b"hello-oliver\n");
        // Stderr stream 2, then wait 43 exit 7, stdin close 42 ok,
        // unknown pid fails closed.
        let mut err = Vec::new();
        for _ in 0..200 {
            let mut req = pid.to_le_bytes().to_vec();
            req.push(2);
            let (st, v) = s.dispatch(SVC_STDIO_POLL, &req);
            assert_eq!(st, STATUS_OK);
            err.extend_from_slice(&v[9..]);
            if v[0] & 1 != 0 { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(err, b"oops\n");
        let (st, v) = s.dispatch(SVC_STDIO_WAIT, &pid.to_le_bytes());
        assert_eq!(st, STATUS_OK);
        assert_eq!(i32::from_le_bytes(v[1..5].try_into().unwrap()), 7);
        let (st, _) = s.dispatch(SVC_STDIO_POLL, &999999u32.to_le_bytes().iter().chain([1].iter()).copied().collect::<Vec<u8>>());
        assert_eq!(st, STATUS_NOT_FOUND);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn registry_deep_50_58_shared_hive() {
        let mut s = SeatState::default();
        // Shallow set (2) visible through deep query-value (52).
        assert_eq!(s.dispatch(SVC_REG_SET, b"OliverTree\0RustyTree").0, STATUS_OK);
        let mut q = 0u32.to_le_bytes().to_vec();
        q.extend_from_slice(b"OliverTree\0Value");
        let (st, v) = s.dispatch(SVC_REG_QUERY_VALUE, &q);
        assert_eq!(st, STATUS_OK);
        assert_eq!(&v[12..], b"RustyTree");
        // Deep set-value (53) visible through shallow query (1).
        let mut set = Vec::new();
        set.extend_from_slice(&3u32.to_le_bytes());
        set.extend_from_slice(&5u32.to_le_bytes());
        set.extend_from_slice(&0u32.to_le_bytes());
        set.extend_from_slice(b"DeepKey\0Value\0hello");
        assert_eq!(s.dispatch(SVC_REG_SET_VALUE, &set).0, STATUS_OK);
        let (st, v) = s.dispatch(SVC_REG_QUERY, b"DeepKey");
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"hello");
        // Enum keys (50) at root lists both; create-key (58),
        // delete-value (54), delete-key (55) round trip.
        let mut e = 0u32.to_le_bytes().to_vec();
        let (st, v) = s.dispatch(SVC_REG_ENUM_KEYS, &e);
        assert_eq!(st, STATUS_OK);
        assert!(u32::from_le_bytes(v[..4].try_into().unwrap()) >= 2);
        assert_eq!(s.dispatch(SVC_REG_CREATE_KEY, b"TempKey").0, STATUS_OK);
        assert_eq!(s.dispatch(SVC_REG_DELETE_VALUE, b"DeepKey\0Value").0, STATUS_OK);
        assert_eq!(s.dispatch(SVC_REG_QUERY, b"DeepKey").0, STATUS_NOT_FOUND);
        assert_eq!(s.dispatch(SVC_REG_DELETE_KEY, b"TempKey").0, STATUS_OK);
        // Notify register (56) + poll (57) shape: no change yet.
        let mut reg = 0u32.to_le_bytes().to_vec();
        reg.push(0);
        reg.extend_from_slice(b"OliverTree");
        let (st, v) = s.dispatch(SVC_REG_NOTIFY_REGISTER, &reg);
        if st == STATUS_OK {
            let watch = u32::from_le_bytes(v[..4].try_into().unwrap());
            let (st2, _) = s.dispatch(SVC_REG_NOTIFY_POLL, &watch.to_le_bytes());
            assert!(st2 == WAIT_TIMEOUT || st2 == STATUS_OK, "{st2}");
        }
        // Old crate numbers are not seat services anymore.
        assert_eq!(s.dispatch(28, b"x").0, STATUS_NOT_IMPLEMENTED);
    }

    #[test]
    fn header_reserve_40_55_zero_and_clear_of_heads() {
        assert_eq!(OFF_PEER_ID_SEAT, 40);
        assert_eq!(OFF_PEER_ID_GUEST, 44);
        assert_eq!(OFF_DOORBELL_VECTORS, 48);
        assert_eq!(OFF_HEADER_RESERVED_END, 56);
        assert!(OFF_REV_REPLY_HEAD + 4 <= OFF_PEER_ID_SEAT);
        let path = format!("/tmp/lx-direct-reserve-{}.shm", std::process::id());
        let shm = Shm::create(&path).unwrap();
        for off in (OFF_PEER_ID_SEAT..OFF_HEADER_RESERVED_END).step_by(4) {
            assert_eq!(shm.word(off).load(Ordering::Acquire), 0);
        }
        drop(shm);
        let _ = std::fs::remove_file(&path);
    }
}
