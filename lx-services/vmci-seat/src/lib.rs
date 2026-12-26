//! VMCI seat channel: host forwards kernel-bound calls to the guest
//! NT kernel acting as wineserver, over VMware VMCI sockets.
//!
//! Shipped shape: VMware hosts Windows, WinApps paints per-app
//! windows, this channel is how host pieces ask the guest kernel
//! seat questions (registry, events, create-process, .NET) with
//! real NT semantics answering, instead of a reimplementation.
//!
//! Transport: Linux host AF_VSOCK (40) stream socket to
//! (guest CID, SEAT_PORT). Guest CID is `vmci0.id` in the .vmx;
//! host CID is VMADDR_CID_HOST=2 from the guest's side. Windows
//! guest answerer uses Winsock with the address family from
//! VMCISock_GetAFValue() (vmci_sockets.h, shipped with VMware
//! Tools) and sockaddr_vm { svm_cid, svm_port }.
//!
//! Framing reuses the lx-services ring frame: service u32 LE,
//! payload_len u32 LE, payload. Response payload is status i32 LE
//! followed by data. Service numbers are the existing dispatch map
//! (no new collisions): 1 reg query, 2 reg set, 3 event signal,
//! 4 event wait-check, 5 create-process, window 10-15, files
//! 20-27, gpu 30-31, stdio 40-43, registry-deep 50-58, dotnet
//! 60-63, reverse 101-103, seat block 70-87 (80 reg-enum, 81 fence-establish,
//! 82 logon-arm, 83 logoff, 84 shutdown, 85 clipboard,
//! 86 shell-merge guest records, 87 frame/input ring).
//! This crate adds SVC_SEAT_PING=70
//! (channel liveness) and SVC_WINDOW_LIST=71 (guest window list
//! for host composition) in the free 70-99 block.
//!
//! Fail-closed everywhere: unknown service, oversize frame,
//! service mismatch, timeout, and guest death (EOF mid-frame or
//! between frames) are errors, never empty success.
//!
//! Membrane: framing, client, fake-guest round-trip, and vsock
//! connect code proven in-container over loopback TCP stand-in
//! (same framing). NOT proven: real VMCI connect to a VMware
//! guest, Windows guest answerer, any PC run. See README.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const SVC_REG_QUERY: u32 = 1;
pub const SVC_REG_SET: u32 = 2;
/// Registry value types for SVC_REG_SET payload
/// (type u32 LE, path_len u32 LE, path, raw value bytes).
pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_MULTI_SZ: u32 = 7;
pub const REG_QWORD: u32 = 11;
/// Named manual-reset event in the guest: payload is the event
/// name bytes, no NUL, max 512 printable ASCII (backslash
/// allowed for Global\... names). Signal = create/open +
/// SetEvent, STATUS_OK. Wait-check = non-blocking: STATUS_OK
/// signaled, STATUS_WAIT_TIMEOUT (258) not yet.
pub const SVC_EVENT_SIGNAL: u32 = 3;
pub const SVC_EVENT_WAIT_CHECK: u32 = 4;
pub const MAX_EVENT_NAME: usize = 512;
pub const SVC_CREATE_PROCESS: u32 = 5;
/// Filesystem symbiosis (files block 20-27): guest NT kernel /
/// NTFS is the filesystem manager, host asks over the seat.
/// 20 list: payload dir path, response "name<TAB>size<TAB>
/// is_dir\n" lines. 21 stat: payload path, response 24 bytes
/// size u64 + mtime FILETIME u64 + attrs u32 + is_dir u32.
/// 22 read chunk: offset u64 + length u32 (1..=60000) +
/// path_len u32 + path, response raw chunk (short at EOF).
/// 23 write chunk: offset u64 + flags u32 (bit0 create/
/// truncate) + path_len u32 + path + data (<=60000),
/// response written u32. Paths drive-absolute, no ".."
/// component; guest core fails traversal closed.
///
/// Two tables (design; full text in guest file_win.h): one
/// headless guest manages the shared tree, described by a
/// windows-boot table (canonical_id -> NT path) and a
/// linux-boot table (canonical_id -> Linux path). One writer
/// per canonical_id, dirty-state sync, conflict keeps both.
/// Today junctions + \\tsclient\home give one-copy home
/// symbiosis; these services add real NTFS semantics.
pub const SVC_FILE_LIST: u32 = 20;
pub const SVC_FILE_STAT: u32 = 21;
pub const SVC_FILE_READ: u32 = 22;
pub const SVC_FILE_WRITE: u32 = 23;
pub const MAX_FILE_PATH: usize = 1024;
pub const FILE_CHUNK: usize = 60000;
pub const FILE_FLAG_CREATE: u32 = 1;

/// One parsed SVC_FILE_LIST line.
#[derive(Debug, PartialEq)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}
/// Parse file-list lines; malformed line = None, fail closed.
pub fn parse_file_list(data: &[u8]) -> Option<Vec<FileEntry>> {
    let text = std::str::from_utf8(data).ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.is_empty() { continue; }
        let f: Vec<&str> = line.splitn(3, '\t').collect();
        if f.len() != 3 || f[0].is_empty() { return None; }
        out.push(FileEntry {
            name: f[0].to_string(),
            size: f[1].parse().ok()?,
            is_dir: match f[2] { "0" => false, "1" => true, _ => return None },
        });
    }
    Some(out)
}

/// Parsed SVC_FILE_STAT response (24 bytes).
#[derive(Debug, PartialEq)]
pub struct FileStat {
    pub size: u64,
    pub mtime_filetime: u64,
    pub attrs: u32,
    pub is_dir: bool,
}
pub fn parse_file_stat(data: &[u8]) -> Option<FileStat> {
    if data.len() != 24 { return None; }
    let u64le = |o: usize| u64::from_le_bytes(data[o..o+8].try_into().unwrap());
    let u32le = |o: usize| u32::from_le_bytes(data[o..o+4].try_into().unwrap());
    Some(FileStat { size: u64le(0), mtime_filetime: u64le(8),
                    attrs: u32le(16), is_dir: u32le(20) != 0 })
}
/// GPU adapter identity (existing lx-direct gpu block 30-31):
/// payload u32 LE version 1, response 168-byte adapter struct
/// (10 u32 LE + name[64] + driver[64]). Guest view: Linux host
/// owns the GTX 1060, avgpu shape; DX split across seat later.
pub const SVC_GPU_QUERY_ADAPTER: u32 = 30;
pub const GPU_VERSION: u32 = 1;
pub const ADAPTER_SIZE: usize = 168;
/// Service 76 gpu-adapter (SEAT-PLAN): host avgpu adapter
/// identity + caps. Reconciles with service 30: 30 is the
/// guest-asserted 168-byte identity struct (lx-direct shape);
/// 76 is the host-answered query the guest dxgkrnl stub will
/// make, identity plus explicit caps fields. Request 8 bytes:
/// version u32=1, caps_mask u32 (nonzero subset of CAP_*).
/// Response 200 bytes: version, struct_size, vendor, device,
/// subsys, revision, vram_mb, wddm_major, wddm_minor, flags,
/// caps_known_mask, caps_unknown_mask, d3d_feature_level
/// (major<<8|minor), vulkan_api_version (major<<22|minor<<12|
/// patch), shader_model (major<<8|minor), ray_tracing
/// (0 unknown/no, 1 yes), reserved 0, name[64], driver[64].
/// Caps honesty rule: a caps value is meaningful only when its
/// bit is in caps_known_mask; unknown caps are explicit zero
/// with the bit in caps_unknown_mask, never invented numbers.
/// Today no host probe/Vulkan query is wired into the seat, so
/// every requested cap answers unknown. Identity (GTX 1060
/// 3GB, 0x10DE:0x1C02, 3072MB) matches service 30.
pub const SVC_GPU_ADAPTER_CAPS: u32 = 76;
pub const GPU_CAPS_VERSION: u32 = 1;
pub const GPU_CAPS_REQ_SIZE: usize = 8;
pub const GPU_CAPS_RESP_SIZE: usize = 200;
pub const GPU_CAP_D3D_FEATURE_LEVEL: u32 = 1;
pub const GPU_CAP_VULKAN_API: u32 = 2;
pub const GPU_CAP_SHADER_MODEL: u32 = 4;
pub const GPU_CAP_RAY_TRACING: u32 = 8;
pub const GPU_CAPS_ALL: u32 = GPU_CAP_D3D_FEATURE_LEVEL
    | GPU_CAP_VULKAN_API | GPU_CAP_SHADER_MODEL | GPU_CAP_RAY_TRACING;
pub const GPU_FLAG_HOST_PCI_IDENTITY: u32 = 8;
pub const GPU_FLAG_HOST_ANSWERED: u32 = 16;
pub const GPU_FLAGS_KNOWN: u32 = GPU_FLAG_HOST_PCI_IDENTITY
    | GPU_FLAG_HOST_ANSWERED;
/// Service 77 gpu-submit (SEAT-PLAN): command-buffer packets,
/// cheap half guest-side, heavy half host avgpu on the real
/// GTX via Vulkan/D3D12. Request: 24-byte header (version=1,
/// queue_id nonzero, submit_id nonzero, packet_count
/// 1..=256, packets_len, flags=0) then packets, each opcode
/// u32 + payload_len u32 (multiple of 4, <=4096) + payload.
/// Opcodes: 1 NOP (0B), 2 CLEAR (16B: color_bgra, depth_milli
/// 0..=1000, stencil 0..=255, reserved 0), 3 DRAW (24B:
/// vertex_count 1..=16M, instance_count 1..=65535,
/// first_vertex, first_instance, topology 1..=5, reserved 0),
/// 4 DISPATCH (12B: x/y/z 1..=65535, product <=16M),
/// 5 BARRIER (8B: src/dst stage masks, nonzero subset 0x3F).
/// Response 36 bytes: version, struct_size, submit_id,
/// queue_id, validated_packets, executed_packets, flags,
/// packet_bytes, checksum (FNV-1a32 of the packet stream,
/// proves the exact bytes arrived). Execution honesty, same
/// rule as service 76 caps: no host Vulkan/D3D12 executor is
/// wired into the seat yet, so packets run on a Winlator-style
/// dummy/software GPU (in-memory framebuffer/state) and the
/// answer says so: executed_packets=validated with
/// GPU_SUBMIT_DUMMY_EXECUTED set, never a claim of real
/// GTX/Vulkan execution. A reply claiming execution without
/// the EXECUTED flag, executed > validated, or dummy with
/// executed != validated is a lie and the parser rejects it.
pub const SVC_GPU_SUBMIT: u32 = 77;
pub const GPU_SUBMIT_VERSION: u32 = 1;
pub const GPU_SUBMIT_HDR_SIZE: usize = 24;
pub const GPU_SUBMIT_RESP_SIZE: usize = 36;
pub const GPU_SUBMIT_MAX_PACKETS: u32 = 256;
pub const GPU_SUBMIT_MAX_PACKET_PAYLOAD: u32 = 4096;
pub const GPU_OP_NOP: u32 = 1;
pub const GPU_OP_CLEAR: u32 = 2;
pub const GPU_OP_DRAW: u32 = 3;
pub const GPU_OP_DISPATCH: u32 = 4;
pub const GPU_OP_BARRIER: u32 = 5;
pub const GPU_SUBMIT_VALIDATED: u32 = 1;
pub const GPU_SUBMIT_EXECUTED: u32 = 2;
pub const GPU_SUBMIT_EXECUTOR_UNAVAILABLE: u32 = 4;
pub const GPU_SUBMIT_DUMMY_EXECUTED: u32 = 8;
pub const GPU_SUBMIT_FLAGS_KNOWN: u32 = GPU_SUBMIT_VALIDATED
    | GPU_SUBMIT_EXECUTED | GPU_SUBMIT_EXECUTOR_UNAVAILABLE
    | GPU_SUBMIT_DUMMY_EXECUTED;
/// Service 78 gpu-present (SEAT-PLAN): present one frame the
/// dummy executor (77) produced. Request 32 bytes: version=1,
/// frame_id nonzero, width/height 1..=8192 (product
/// <= 7680*4320), format (1 = BGRA8, the service-72 surface
/// format), checksum nonzero (FNV-1a32 of the dummy
/// framebuffer, proves which frame), flags=0, reserved=0.
/// Response 40 bytes: version, struct_size, frame_id, width,
/// height, flags, presented_count, checksum, format,
/// reserved=0. Presentation honesty, same rule as 76/77: no
/// host Wayland/Vulkan presenter is wired into the seat yet,
/// so the frame is recorded in the dummy framebuffer state
/// (presented_count bumps, last frame/dims/checksum kept)
/// and the answer says so: PRESENTED + DUMMY_PRESENTED,
/// never a claim of a real Wayland surface or Vulkan
/// swapchain present. A reply claiming presentation without
/// the PRESENTED flag, dummy without presented, or
/// presenter-unavailable alongside a presentation claim is
/// a lie and the parser rejects it.
pub const SVC_GPU_PRESENT: u32 = 78;
pub const GPU_PRESENT_VERSION: u32 = 1;
pub const GPU_PRESENT_REQ_SIZE: usize = 32;
pub const GPU_PRESENT_RESP_SIZE: usize = 40;
pub const GPU_PRESENT_FORMAT_BGRA8: u32 = 1;
pub const GPU_PRESENT_MAX_DIM: u32 = 8192;
pub const GPU_PRESENT_MAX_PIXELS: u64 = 7680 * 4320;
pub const GPU_PRESENT_VALIDATED: u32 = 1;
pub const GPU_PRESENT_PRESENTED: u32 = 2;
pub const GPU_PRESENT_DUMMY_PRESENTED: u32 = 4;
pub const GPU_PRESENT_PRESENTER_UNAVAILABLE: u32 = 8;
pub const GPU_PRESENT_FLAGS_KNOWN: u32 = GPU_PRESENT_VALIDATED
    | GPU_PRESENT_PRESENTED | GPU_PRESENT_DUMMY_PRESENTED
    | GPU_PRESENT_PRESENTER_UNAVAILABLE;
/// Service 79 dxg-fence: fence between kernels. Most NT calls
/// answered Linux-side by NK; specific dxg fence crosses seat.
/// Req 32B: ver,op(1=signal,2=wait-check),fence_id nonzero,
/// value_lo,value_hi,flags0,res0,res1. Resp 40B: ver,size,
/// fence_id,op,flags,completed_lo,completed_hi,event_id,res0.
/// Honesty: no /dev/ntsync wired yet, flags say NTSYNC_SHAPE
/// (manual-reset event shape, monotonic completed value),
/// never real kernel NTSync. Signal regressing value fails.
pub const SVC_DXG_FENCE: u32 = 79;
pub const DXG_FENCE_VERSION: u32 = 1;
pub const DXG_FENCE_REQ_SIZE: usize = 32;
pub const DXG_FENCE_RESP_SIZE: usize = 40;
pub const DXG_FENCE_SIGNAL: u32 = 1;
pub const DXG_FENCE_WAIT_CHECK: u32 = 2;
pub const DXG_FENCE_VALIDATED: u32 = 1;
pub const DXG_FENCE_SIGNALED: u32 = 2;
pub const DXG_FENCE_NTSYNC_SHAPE: u32 = 4;
pub const DXG_FENCE_FLAGS_KNOWN: u32 = 7;
/// Service 80 reg-enum: one page of subkeys or values under a
/// guest registry key, so UE-V capture can walk a tree
/// recursively instead of named values only (services 1/2).
/// Next free number in the 70-99 seat block after 76-79.
/// Request 24-byte header + key path: version=1, kind
/// (1 subkeys, 2 values), start_index, max_count 1..=256,
/// reserved=0, path_len, path bytes ("HKCU\Software\RustyTree";
/// hive prefix optional, default HKLM as service 1; bare
/// "HKCU" = hive root; unknown HK hive, empty component,
/// leading/trailing backslash fail closed). Response 24-byte
/// header: version, kind, start_index, returned_count, flags,
/// reserved=0; then entries. Subkey entry: name_len u32 +
/// name. Value entry: name_len, type (verbatim guest REG_*
/// type), data_len, name (empty = default value), raw data
/// exactly as stored (string NUL kept, unlike service 1).
/// Flags: HAS_MORE (further entry probed past this page),
/// VALIDATED. Start past end = OK with 0 returned; unknown
/// key = STATUS_OBJECT_NAME_NOT_FOUND; a page exceeding the
/// frame cap fails whole STATUS_BUFFER_TOO_SMALL, never a
/// partial page. Membrane: loopback fake + harness only;
/// PC guest run unproven (Mikal is bare-metal tester).
pub const SVC_REG_ENUM: u32 = 80;
/// Fence establish (NK arm): payload version u32=1 + fence-root
/// plan text; handler steps mount->dirs->symlinks->tag->token,
/// fail-closed, reverse unwind. Free id in seat block 70-99.
/// Membrane stub NK side in fence-root crate; actual NK guest
/// mount unproven.
pub const SVC_FENCE_ESTABLISH: u32 = 81;
pub const FENCE_ESTABLISH_VERSION: u32 = 1;
/// Request: version u32=1 + fence-root plan render() text,
/// bounded exactly as fence-root's arm (16384). Response:
/// 24-byte header (version, established 0/1, steps_ok,
/// steps_total, unwound_count, text_len) + ArmResult render
/// text. A not-established result (partial step failure,
/// reverse unwind done answerer-side) travels as STATUS_OK
/// with established=0 so the unwind record is not lost; the
/// caller must treat established=0 as no launch. Malformed
/// request = STATUS_INVALID_PARAMETER, no state touched.
/// Membrane: loopback seat transport + stub NK answerer;
/// actual NK guest mount over vsock unproven.
pub const FENCE_ESTABLISH_MAX: usize = 16384;
pub const FENCE_ESTABLISH_HDR_SIZE: usize = 24;
pub const FENCE_ESTABLISH_STEPS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FenceEstablishResult {
    pub established: bool,
    pub steps_ok: u32,
    pub steps_total: u32,
    pub unwound: u32,
    pub text: String,
}

pub fn parse_fence_establish_result(d: &[u8]) -> Option<FenceEstablishResult> {
    if d.len() < FENCE_ESTABLISH_HDR_SIZE { return None; }
    let f = |i: usize| u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != FENCE_ESTABLISH_VERSION || f(1) > 1 { return None; }
    let (established, steps_ok, steps_total, unwound) =
        (f(1) == 1, f(2), f(3), f(4));
    if steps_total == 0 || steps_total > FENCE_ESTABLISH_STEPS
        || steps_ok > steps_total || unwound > FENCE_ESTABLISH_STEPS
        || d.len() != FENCE_ESTABLISH_HDR_SIZE + f(5) as usize
    { return None; }
    // Honesty: established means every step ok, nothing unwound;
    // not-established means a step failed (ok < total).
    if established && (steps_ok != FENCE_ESTABLISH_STEPS
        || steps_total != FENCE_ESTABLISH_STEPS || unwound != 0)
    { return None; }
    if !established && steps_ok == steps_total { return None; }
    let text = std::str::from_utf8(&d[FENCE_ESTABLISH_HDR_SIZE..]).ok()?.to_string();
    // Header must agree with the arm's own render, membrane
    // label included; a lying header fails closed.
    let want = if established { "arm established=true" } else { "arm established=false" };
    if !text.contains(want) || !text.contains("membrane stub NK")
        || text.matches("arm unwind ").count() != unwound as usize
        || text.matches(" ok\n").count() != steps_ok as usize
    { return None; }
    Some(FenceEstablishResult { established, steps_ok, steps_total, unwound, text })
}

/// Answerer state for svc81: the stub NK arm, persistent across
/// calls so any second establish (same or different root)
/// fails at mount instead of silently re-establishing or
/// stacking a second root/session/shell/profile; same
/// one-fence-per-lifetime semantics as guest seat_core.c.
#[derive(Default)]
pub struct FenceEstablishState { pub arm: fence_root::StubNkArm }

pub fn answer_fence_establish_with_state(
    st: &mut FenceEstablishState, payload: &[u8],
) -> (i32, Vec<u8>) {
    if payload.len() < 5 || payload.len() > FENCE_ESTABLISH_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap())
            != FENCE_ESTABLISH_VERSION
    { return (STATUS_INVALID_PARAMETER, Vec::new()); }
    match st.arm.establish(payload) {
        Err(_) => (STATUS_INVALID_PARAMETER, Vec::new()),
        Ok(r) => {
            let text = r.render();
            let mut o = Vec::with_capacity(FENCE_ESTABLISH_HDR_SIZE + text.len());
            for v in [FENCE_ESTABLISH_VERSION, r.established as u32,
                      r.steps.iter().filter(|s| s.ok).count() as u32,
                      r.steps.len() as u32, r.unwound.len() as u32,
                      text.len() as u32]
            { o.extend_from_slice(&v.to_le_bytes()); }
            o.extend_from_slice(text.as_bytes());
            (STATUS_OK, o)
        }
    }
}
pub fn answer_fence_establish(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_fence_establish_with_state(&mut FenceEstablishState::default(), payload)
}

/// Logon arm (NK arm): payload version u32=1 + nk-logon
/// key=value plan config (user/domain/secret-ref/count/force/
/// target-session/existing-sessions/target); LSA-secret
/// reference only, a plaintext password field on the wire is
/// refused un-echoed. Free id in seat block 70-99 after 81.
/// Membrane stub NK side in nk-logon crate; autologon is not
/// applied in any NK guest by this service.
pub const SVC_LOGON_ARM: u32 = 82;
/// Request bounded exactly as nk-logon's arm (4096). Response:
/// 24-byte header (version, established 0/1, steps_ok,
/// steps_total, unwound_count, text_len) + LogonArmResult
/// render text, same shape as svc81. A refused/not-established
/// result (plan refusal or partial step failure, reverse
/// unwind done answerer-side) travels as STATUS_OK with
/// established=0 so the refusal/unwind record is not lost; the
/// caller must treat established=0 as no launch. Malformed
/// request (bad version/size, unknown/duplicate/missing key,
/// plaintext password field) = STATUS_INVALID_PARAMETER, no
/// state touched, password value never echoed. Membrane:
/// loopback seat transport + stub NK answerer; actual NK
/// guest autologon over vsock unproven.
pub const LOGON_ARM_MAX: usize = 4096;
pub const LOGON_ARM_HDR_SIZE: usize = 24;
pub const LOGON_ARM_STEPS: u32 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogonArmResult {
    pub established: bool,
    pub steps_ok: u32,
    pub steps_total: u32,
    pub unwound: u32,
    pub text: String,
}

pub fn parse_logon_arm_result(d: &[u8]) -> Option<LogonArmResult> {
    if d.len() < LOGON_ARM_HDR_SIZE { return None; }
    let f = |i: usize| u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != nk_logon::LOGON_ARM_VERSION || f(1) > 1 { return None; }
    let (established, steps_ok, steps_total, unwound) =
        (f(1) == 1, f(2), f(3), f(4));
    if steps_total == 0 || steps_total > LOGON_ARM_STEPS
        || steps_ok > steps_total || unwound > LOGON_ARM_STEPS
        || d.len() != LOGON_ARM_HDR_SIZE + f(5) as usize
    { return None; }
    // Honesty: established means every step ok, nothing unwound;
    // not-established means a step failed (ok < total).
    if established && (steps_ok != LOGON_ARM_STEPS
        || steps_total != LOGON_ARM_STEPS || unwound != 0)
    { return None; }
    if !established && steps_ok == steps_total { return None; }
    let text = std::str::from_utf8(&d[LOGON_ARM_HDR_SIZE..]).ok()?.to_string();
    // Header must agree with the arm's own render, membrane
    // label included; a lying header fails closed.
    let want = if established { "logon-arm established=true" }
               else { "logon-arm established=false" };
    if !text.contains(want) || !text.contains("membrane stub NK")
        || !text.contains("autologon not applied in NK guest")
        || text.matches("logon-arm unwind ").count() != unwound as usize
        || text.matches(" ok\n").count() != steps_ok as usize
    { return None; }
    Some(LogonArmResult { established, steps_ok, steps_total, unwound, text })
}

/// Answerer state for svc82: the stub NK logon arm, persistent
/// across calls so a second arm hits the single-session guard
/// instead of silently re-arming.
#[derive(Default)]
pub struct LogonArmState { pub arm: nk_logon::StubNkLogonArm }

pub fn answer_logon_arm_with_state(
    st: &mut LogonArmState, payload: &[u8],
) -> (i32, Vec<u8>) {
    if payload.len() < 5 || payload.len() > LOGON_ARM_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap())
            != nk_logon::LOGON_ARM_VERSION
    { return (STATUS_INVALID_PARAMETER, Vec::new()); }
    match st.arm.apply(payload) {
        Err(_) => (STATUS_INVALID_PARAMETER, Vec::new()),
        Ok(r) => {
            let text = r.render();
            let mut o = Vec::with_capacity(LOGON_ARM_HDR_SIZE + text.len());
            for v in [nk_logon::LOGON_ARM_VERSION, r.established as u32,
                      r.steps.iter().filter(|s| s.ok).count() as u32,
                      r.steps.len() as u32, r.unwound.len() as u32,
                      text.len() as u32]
            { o.extend_from_slice(&v.to_le_bytes()); }
            o.extend_from_slice(text.as_bytes());
            (STATUS_OK, o)
        }
    }
}
pub fn answer_logon_arm(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_logon_arm_with_state(&mut LogonArmState::default(), payload)
}

/// Logoff (NK arm): payload version u32=1 + nk-logon logoff
/// key=value request (session/user/force); session+user bound
/// to the one session svc82 armed, no session-0 fallback, a
/// plaintext password field on the wire is refused un-echoed.
/// Free id in seat block 70-99 after 82. Membrane stub NK side
/// in nk-logon crate, same LogonArmState as svc82 so arm ->
/// logoff is one lifecycle on one seat; no NK guest session
/// is ended by this service and `established` is always 0 --
/// `logged_off` is the stub-acceptance signal, never a claim
/// a real session ended.
pub const SVC_LOGOFF: u32 = 83;
/// Request bounded exactly as nk-logon's logoff arm (4096).
/// Response: 24-byte header (version, logged_off 0/1,
/// steps_ok, steps_total, established 0, text_len) + LogoffResult
/// render text, same shape as svc82. A refused logoff travels
/// as STATUS_OK with logged_off=0 so the refusal record is not
/// lost; the caller must treat logged_off=0 as session still
/// up. Malformed request (bad version/size, unknown/
/// duplicate/missing key, plaintext password field) =
/// STATUS_INVALID_PARAMETER, no state touched, password value
/// never echoed. Membrane: loopback seat transport + stub NK
/// answerer; actual NK guest logoff over vsock unproven.
/// The guest C answerer now speaks 83 in the same recorded
/// svc82 state (membrane harness + cross-impl E2E,
/// established=false, guest run unproven, never a fake
/// logoff).
pub const LOGOFF_MAX: usize = 4096;
pub const LOGOFF_HDR_SIZE: usize = 24;
pub const LOGOFF_STEPS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoffResult {
    pub logged_off: bool,
    pub steps_ok: u32,
    pub steps_total: u32,
    /// Always false in the membrane (header field pinned 0).
    pub established: bool,
    pub text: String,
}

pub fn parse_logoff_result(d: &[u8]) -> Option<LogoffResult> {
    if d.len() < LOGOFF_HDR_SIZE { return None; }
    let f = |i: usize| u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != nk_logon::LOGOFF_ARM_VERSION || f(1) > 1 || f(4) != 0
    { return None; }
    let (logged_off, steps_ok, steps_total) = (f(1) == 1, f(2), f(3));
    if steps_total == 0 || steps_total > LOGOFF_STEPS
        || steps_ok > steps_total
        || d.len() != LOGOFF_HDR_SIZE + f(5) as usize
    { return None; }
    // Honesty: logged_off means every step ok; a refusal means
    // a step failed. established=true is a lie in the membrane.
    if logged_off && (steps_ok != LOGOFF_STEPS
        || steps_total != LOGOFF_STEPS)
    { return None; }
    if !logged_off && steps_ok == steps_total { return None; }
    let text = std::str::from_utf8(&d[LOGOFF_HDR_SIZE..]).ok()?.to_string();
    if !text.contains("logoff established=false")
        || !text.contains("membrane stub NK")
        || !text.contains("no NK guest session was logged off")
        || text.matches(" ok\n").count() != steps_ok as usize
    { return None; }
    if logged_off && !text.contains("logged_off=true") { return None; }
    if !logged_off && !text.contains("logoff refusal") { return None; }
    Some(LogoffResult {
        logged_off, steps_ok, steps_total, established: false, text,
    })
}

pub fn answer_logoff_with_state(
    st: &mut LogonArmState, payload: &[u8],
) -> (i32, Vec<u8>) {
    if payload.len() < 5 || payload.len() > LOGOFF_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap())
            != nk_logon::LOGOFF_ARM_VERSION
    { return (STATUS_INVALID_PARAMETER, Vec::new()); }
    match st.arm.logoff(payload) {
        Err(_) => (STATUS_INVALID_PARAMETER, Vec::new()),
        Ok(r) => {
            let text = r.render();
            let mut o = Vec::with_capacity(LOGOFF_HDR_SIZE + text.len());
            for v in [nk_logon::LOGOFF_ARM_VERSION, r.logged_off as u32,
                      r.steps.iter().filter(|s| s.ok).count() as u32,
                      r.steps.len() as u32, r.established as u32,
                      text.len() as u32]
            { o.extend_from_slice(&v.to_le_bytes()); }
            o.extend_from_slice(text.as_bytes());
            (STATUS_OK, o)
        }
    }
}
pub fn answer_logoff(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_logoff_with_state(&mut LogonArmState::default(), payload)
}
/// Shutdown (NK arm): payload version u32=1 + nk-logon shutdown
/// key=value request (session/user/force); session+user bound
/// to the one session svc82 armed, no session-0 fallback, a
/// plaintext password field on the wire is refused un-echoed.
/// Free id in seat block 70-99 after 83. Membrane stub NK side
/// in nk-logon crate, same LogonArmState as svc82 so arm ->
/// logoff/shutdown is one lifecycle on one seat; no NK guest
/// session is ended by this service, nothing is powered off,
/// and `established` is always 0 -- `shut_down` is the
/// stub-acceptance signal, never a claim a real session
/// ended or a machine shut down.
pub const SVC_SHUTDOWN: u32 = 84;
/// Request bounded exactly as nk-logon's shutdown arm (4096).
/// Response: 24-byte header (version, shut_down 0/1,
/// steps_ok, steps_total, established 0, text_len) + ShutdownResult
/// render text, same shape as svc82. A refused shutdown travels
/// as STATUS_OK with shut_down=0 so the refusal record is not
/// lost; the caller must treat shut_down=0 as session still
/// up. Malformed request (bad version/size, unknown/
/// duplicate/missing key, plaintext password field) =
/// STATUS_INVALID_PARAMETER, no state touched, password value
/// never echoed. Membrane: loopback seat transport + stub NK
/// answerer; actual NK guest shutdown over vsock unproven.
/// The guest C answerer now speaks 84 in the same recorded
/// svc82 state (membrane harness + cross-impl E2E,
/// established=false, guest run unproven, never a fake
/// shutdown, nothing powered off).
pub const SHUTDOWN_MAX: usize = 4096;
pub const SHUTDOWN_HDR_SIZE: usize = 24;
pub const SHUTDOWN_STEPS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownResult {
    pub shut_down: bool,
    pub steps_ok: u32,
    pub steps_total: u32,
    /// Always false in the membrane (header field pinned 0).
    pub established: bool,
    pub text: String,
}

pub fn parse_shutdown_result(d: &[u8]) -> Option<ShutdownResult> {
    if d.len() < SHUTDOWN_HDR_SIZE { return None; }
    let f = |i: usize| u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != nk_logon::SHUTDOWN_ARM_VERSION || f(1) > 1 || f(4) != 0
    { return None; }
    let (shut_down, steps_ok, steps_total) = (f(1) == 1, f(2), f(3));
    if steps_total == 0 || steps_total > SHUTDOWN_STEPS
        || steps_ok > steps_total
        || d.len() != SHUTDOWN_HDR_SIZE + f(5) as usize
    { return None; }
    // Honesty: shut_down means every step ok; a refusal means
    // a step failed. established=true is a lie in the membrane.
    if shut_down && (steps_ok != SHUTDOWN_STEPS
        || steps_total != SHUTDOWN_STEPS)
    { return None; }
    if !shut_down && steps_ok == steps_total { return None; }
    let text = std::str::from_utf8(&d[SHUTDOWN_HDR_SIZE..]).ok()?.to_string();
    if !text.contains("shutdown established=false")
        || !text.contains("membrane stub NK")
        || !text.contains("no NK guest session was shut down and nothing was powered off")
        || text.matches(" ok\n").count() != steps_ok as usize
    { return None; }
    if shut_down && !text.contains("shut_down=true") { return None; }
    if !shut_down && !text.contains("shutdown refusal") { return None; }
    Some(ShutdownResult {
        shut_down, steps_ok, steps_total, established: false, text,
    })
}

pub fn answer_shutdown_with_state(
    st: &mut LogonArmState, payload: &[u8],
) -> (i32, Vec<u8>) {
    if payload.len() < 5 || payload.len() > SHUTDOWN_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap())
            != nk_logon::SHUTDOWN_ARM_VERSION
    { return (STATUS_INVALID_PARAMETER, Vec::new()); }
    match st.arm.shutdown(payload) {
        Err(_) => (STATUS_INVALID_PARAMETER, Vec::new()),
        Ok(r) => {
            let text = r.render();
            let mut o = Vec::with_capacity(SHUTDOWN_HDR_SIZE + text.len());
            for v in [nk_logon::SHUTDOWN_ARM_VERSION, r.shut_down as u32,
                      r.steps.iter().filter(|s| s.ok).count() as u32,
                      r.steps.len() as u32, r.established as u32,
                      text.len() as u32]
            { o.extend_from_slice(&v.to_le_bytes()); }
            o.extend_from_slice(text.as_bytes());
            (STATUS_OK, o)
        }
    }
}
pub fn answer_shutdown(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_shutdown_with_state(&mut LogonArmState::default(), payload)
}
/// Clipboard (seat arm): payload version u32=1 + seat-clipboard
/// key=value request (verb arm/advertise/clear/request/supply,
/// session/user bound to the one armed session+user, format
/// advertisement + delayed render); session 0, wrong
/// session/user, stale generation, unadvertised format all
/// refuse whole and change nothing; no session-0 fallback.
/// Free id in seat block 70-99 after 84. Membrane state in
/// seat-clipboard crate; no real Wayland/X11/Windows clipboard
/// is read or written by this service and `established` is
/// always 0 -- `accepted` is the membrane-acceptance signal,
/// never a claim a real clipboard changed. Relevance, plain:
/// UE-V + NK arms + Wine Mono + fences, one
/// root/session/shell/profile; the clipboard is part of the
/// one session/profile shared between guest apps and the
/// Linux shell, session-bound and fail-closed.
pub const SVC_CLIPBOARD: u32 = 85;
/// Request bounded by the seat frame cap (MAX_FRAME), which
/// binds before seat-clipboard's own wire cap: a supply
/// payload hex-encoded past one frame (~33 KiB of bytes)
/// refuses whole STATUS_INVALID_PARAMETER, no state touched,
/// ticket not consumed. Virtual-file FileContents rides
/// stream-begin/chunk/finish/abort verbs in bounded
/// 16 KiB chunks (2026-12-23): the core counts/hashes,
/// chunk bytes transit to the host staging sink beside
/// this state and are written incrementally under an
/// explicitly configured seat-owned staging dir only;
/// mismatch/truncation aborts whole and discards partial
/// staged bytes. Relevance plain: UE-V + NK arms + Wine
/// Mono + fences, one root/session/shell/profile;
/// clipboard virtual files must cross the seat so a
/// Windows app copy pastes as real files on Linux. Response: 24-byte header
/// (version, accepted 0/1, generation, formats_count,
/// established 0, text_len) + seat-clipboard render text,
/// same shape as svc83/84. A semantic refusal (wrong
/// session/user, session 0, stale generation, unadvertised
/// format, second owner, ...) travels as STATUS_OK with
/// accepted=0 so the refusal record is not lost; the caller
/// must treat accepted=0 as clipboard unchanged. Malformed
/// request (bad version/size, unknown/duplicate/missing/
/// extra key, unknown verb, bad number/hex, a plaintext
/// password field) = STATUS_INVALID_PARAMETER + empty reply,
/// no state touched, input never echoed. Payload bytes never
/// appear in replies, only lengths. Membrane: loopback seat
/// transport + membrane answerer; the guest C answerer
/// speaks the same svc85 wire (cross_e2e Rust<->C), guest
/// agent clipboard listener is wired guest-side; the host
/// Wayland data-control bridge (seat-clipboard-wayland)
/// drives this same state from the host side, membrane
/// exact, established still always 0 until a real
/// compositor round-trip is proven.
pub const CLIPBOARD_MAX: usize = MAX_FRAME;
pub const CLIPBOARD_HDR_SIZE: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardResult {
    pub accepted: bool,
    pub generation: u32,
    pub formats_count: u32,
    /// Always false in the membrane (header field pinned 0).
    pub established: bool,
    pub text: String,
}

pub fn parse_clipboard_result(d: &[u8]) -> Option<ClipboardResult> {
    if d.len() < CLIPBOARD_HDR_SIZE { return None; }
    let f = |i: usize| u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != seat_clipboard::WIRE_VERSION || f(1) > 1 || f(4) != 0
        || f(3) > seat_clipboard::MAX_FORMATS as u32
        || d.len() != CLIPBOARD_HDR_SIZE + f(5) as usize
    { return None; }
    let (accepted, generation, formats_count) = (f(1) == 1, f(2), f(3));
    let text = std::str::from_utf8(&d[CLIPBOARD_HDR_SIZE..]).ok()?.to_string();
    // Header must agree with the membrane's own render,
    // membrane label included; a lying header fails closed.
    // established=true is a lie in the membrane.
    if !text.contains("clipboard established=false")
        || !text.contains("membrane records only")
        || !text.contains("no real Wayland/X11/Windows clipboard touched")
    { return None; }
    if accepted && (!text.contains("clipboard verb=")
        || text.contains("clipboard refusal"))
    { return None; }
    if !accepted && (!text.contains("clipboard refusal")
        || text.contains("clipboard verb="))
    { return None; }
    // Generation + advertised-format count in the render must
    // match the header exactly.
    let gen_line = text.lines()
        .find(|l| l.starts_with("clipboard generation="))?;
    let (gen_text, fmts_text) = gen_line
        .strip_prefix("clipboard generation=")?
        .split_once(" formats=")?;
    if gen_text.parse::<u64>().ok()? != generation as u64 { return None; }
    let fmts = if fmts_text == "none" { 0 }
               else { fmts_text.split(',').count() as u32 };
    if fmts != formats_count { return None; }
    Some(ClipboardResult {
        accepted, generation, formats_count, established: false, text,
    })
}

/// Answerer state for svc85: the seat-clipboard membrane,
/// persistent across calls so arm -> advertise -> request ->
/// supply is one clipboard on one seat, bound to the one
/// session+user that armed it.
#[derive(Default)]
pub struct ClipboardState {
    pub clipboard: seat_clipboard::SeatClipboard,
    /// Host Wayland data-control bridge metadata beside the
    /// one svc85 state (no second clipboard truth): host
    /// selection changes advertise through `clipboard`, a
    /// guest supply is offered to the host from `clipboard`.
    pub host: seat_clipboard_wayland::HostWaylandBridge,
}

impl ClipboardState {
    /// Configure the shared root for CF_HDROP edge
    /// translation on the host bridge (explicit config,
    /// validated by seat_clipboard::SharedRoot::new;
    /// None = verbatim-only, no fake drive<->POSIX map).
    /// The seat payload itself stays verbatim; translation
    /// happens at the host edge (uri-list) and the guest
    /// edge (DROPFILES/SetClipboardData).
    pub fn set_shared_root(
        &mut self, root: Option<seat_clipboard::SharedRoot>,
    ) {
        self.host.set_shared_root(root);
    }

    /// Configure the explicit seat-owned staging dir
    /// virtual-file streams materialize under (host
    /// bridge sink). None = stream bytes transit counted/
    /// hashed only, no materialization claimed.
    pub fn set_staging_dir(
        &mut self, dir: Option<std::path::PathBuf>,
    ) -> seat_clipboard_wayland::Result<()> {
        self.host.set_staging_dir(dir)
    }

    /// Staging cleanup bounds (TTL/count/bytes).
    pub fn set_staging_policy(
        &mut self, ttl: std::time::Duration,
        max_files: usize, max_bytes: u64,
    ) -> seat_clipboard_wayland::Result<()> {
        self.host.set_staging_policy(ttl, max_files, max_bytes)
    }

    /// Bounded staging cleanup in the seat-owned dir
    /// only (stale generation/TTL/excess/orphans,
    /// symlink-safe). Also runs on advertise/clear.
    pub fn staging_cleanup(
        &mut self,
    ) -> seat_clipboard_wayland::Result<
        seat_clipboard_wayland::StagingCleanup> {
        self.host.staging_cleanup(
            Some(self.clipboard.generation()),
            std::time::SystemTime::now())
    }

    /// Host->guest virtual-file copy: validate host
    /// files, advertise descriptor+contents, host-supply
    /// descriptor. Pump chunks; guest IDataObject pulls.
    pub fn host_virtual_begin(
        &mut self, session: u32, user: &str,
        files: &[(String, std::path::PathBuf)],
    ) -> seat_clipboard_wayland::Result<u64> {
        self.host.host_virtual_begin(
            &mut self.clipboard, session, user, files)
    }
    pub fn host_virtual_pump(
        &mut self, session: u32, user: &str,
    ) -> seat_clipboard_wayland::Result<
        seat_clipboard_wayland::HostVirtualPump> {
        self.host.host_virtual_pump(
            &mut self.clipboard, session, user)
    }
    pub fn host_virtual_abort(
        &mut self, session: u32, user: &str,
    ) -> seat_clipboard_wayland::Result<()> {
        self.host.host_virtual_abort(
            &mut self.clipboard, session, user)
    }

    /// Host selection changed: advertise through the same
    /// svc85 state a guest advertise would move.
    pub fn host_selection_changed(
        &mut self, session: u32, user: &str, sequence: u64, mimes: &[&str],
    ) -> seat_clipboard_wayland::Result<seat_clipboard_wayland::SelectionOutcome> {
        self.host.host_selection_changed(
            &mut self.clipboard, session, user, sequence, mimes)
    }

    /// Host selection cleared through the same svc85 state.
    pub fn host_selection_cleared(
        &mut self, session: u32, user: &str, sequence: u64,
    ) -> seat_clipboard_wayland::Result<seat_clipboard_wayland::SelectionOutcome> {
        self.host.host_selection_cleared(
            &mut self.clipboard, session, user, sequence)
    }

    /// Host offer bytes answer the outstanding guest ticket
    /// (text or text/uri-list for CF_HDROP).
    pub fn host_supply(
        &mut self, session: u32, user: &str, bytes: &[u8],
    ) -> seat_clipboard_wayland::Result<usize> {
        self.host.host_supply(
            &mut self.clipboard, session, user, bytes)
    }

    /// Host offer bytes answer the outstanding guest ticket.
    pub fn host_supply_text(
        &mut self, session: u32, user: &str, bytes: &[u8],
    ) -> seat_clipboard_wayland::Result<usize> {
        self.host.host_supply_text(
            &mut self.clipboard, session, user, bytes)
    }

    /// Host send request answered from the guest supply in
    /// the same svc85 state (delayed-render ticket if the
    /// guest has advertised but not supplied yet).
    pub fn answer_host_send(
        &mut self, session: u32, user: &str, mime: &str,
    ) -> seat_clipboard_wayland::Result<seat_clipboard_wayland::HostSend> {
        self.host.answer_host_send(
            &mut self.clipboard, session, user, mime)
    }
}

pub fn answer_clipboard_with_state(
    st: &mut ClipboardState, payload: &[u8],
) -> (i32, Vec<u8>) {
    if payload.len() < 5 || payload.len() > CLIPBOARD_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap())
            != seat_clipboard::WIRE_VERSION
    { return (STATUS_INVALID_PARAMETER, Vec::new()); }
    // Stream sink beside the core: chunk bytes decoded
    // here (core remains the refusal authority) and
    // written incrementally to staging only after the
    // core accepts the chunk exact.
    let verb = seat_clipboard::wire_verb(payload);
    let wire_chunk = seat_clipboard::decode_stream_chunk(payload);
    let (accepted, text) = match st.clipboard.apply_wire(payload) {
        Ok(text) => {
            let staging = match verb.as_deref() {
                Some("stream-begin") => {
                    st.host.staging_begin(&st.clipboard).map(|_| ())
                }
                Some("stream-chunk") => match &wire_chunk {
                    Some(c) => st.host.staging_chunk(c).map(|_| ()),
                    None => Ok(()),
                },
                Some("stream-finish") => {
                    match st.clipboard.completed_streams().last().copied() {
                        Some(done) => {
                            st.host.staging_finish(&done).map(|_| ())
                        }
                        None => Ok(()),
                    }
                }
                Some("stream-abort") => {
                    st.host.staging_discard();
                    Ok(())
                }
                Some("advertise") | Some("clear") => {
                    st.host.staging_discard();
                    // Stale-generation staged files die
                    // bounded here, never leak.
                    let _ = st.host.staging_cleanup(
                        Some(st.clipboard.generation()),
                        std::time::SystemTime::now());
                    Ok(())
                }
                _ => Ok(()),
            };
            match staging {
                Ok(()) => (true, text),
                Err(e) => {
                    // Staging failed after core accept: abort
                    // the core stream whole and discard
                    // partial bytes; never claim the paste.
                    if let (Some(t), Some((session, user))) = (
                        st.clipboard.active_stream(),
                        st.clipboard
                            .owner()
                            .map(|(s, u)| (s, u.to_string())),
                    ) {
                        let _ = st
                            .clipboard
                            .stream_abort(session, &user, t.id);
                    }
                    st.host.staging_discard();
                    (false, format!(
                        "clipboard refusal: {e}\n{}",
                        st.clipboard.render_state()
                    ))
                }
            }
        }
        // Malformed wire (incl. bad hex, unknown key/verb):
        // INVALID un-echoed, no state change, same as svc83/84.
        Err(seat_clipboard::Error::Wire(_)) => {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        // Semantic refusal: record travels back, accepted=0,
        // state unchanged (membrane guarantees it).
        Err(e) => {
            // Stream mismatch/truncation aborts in the
            // core; partial staged bytes die with it.
            if matches!(
                verb.as_deref(),
                Some("stream-chunk") | Some("stream-finish")
                    | Some("stream-begin")
            ) {
                st.host.staging_discard();
            }
            (false, format!(
                "clipboard refusal: {e}\n{}",
                st.clipboard.render_state()))
        }
    };
    // Generation past u32 would make the header lie against
    // the render text; the parser then fails closed. It takes
    // 4 billion advertise/clear calls to reach, never wrapped.
    let generation = u32::try_from(st.clipboard.generation())
        .unwrap_or(u32::MAX);
    let mut o = Vec::with_capacity(CLIPBOARD_HDR_SIZE + text.len());
    for v in [seat_clipboard::WIRE_VERSION, accepted as u32,
              generation, st.clipboard.formats().len() as u32,
              st.clipboard.established() as u32, text.len() as u32]
    { o.extend_from_slice(&v.to_le_bytes()); }
    o.extend_from_slice(text.as_bytes());
    (STATUS_OK, o)
}
pub fn answer_clipboard(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_clipboard_with_state(&mut ClipboardState::default(), payload)
}
/// Shell-merge guest records (seat arm): payload version
/// u32=1 + one shell-merge record verbatim (the exact grammar
/// lx-services/shell-merge Host::apply_guest consumes:
/// win|id|group|title|focused|surface[|owner|kind],
/// win-remove|id,
/// tray-add|id|tip[|owner suffix][|hidden:0|1]
/// [|icon:<ref|->][|px:<-|16:<hex>>]
/// [|tooltip:<text|->], tray-update
/// same, tray-remove|id; old records parse visible/
/// iconless/pxless/tooltip-less, malformed hidden
/// refuses bad-tray-hidden whole, malformed icon
/// bad-tray-icon whole, malformed px bad-tray-px
/// whole (tray icon pixels 2026-12-24: seat ring
/// owns shared truth both sides paint into; guest
/// tray icons painted from win-<exe> catalog icon-ref
/// show wrong art when the real tray icon differs,
/// so real guest pixels cross the seat: px:16: plus
/// exactly 2048 lowercase hex chars = 16x16 BGRA
/// top-down row-major, 1024 bytes; 32x32 hex/base64
/// exceeds the 4096 SHELL_MAX record cap, so 16 only;
/// '-' none, absent keep, markers refuse px,
/// snapshot px= before tooltip= last, icon-ref stays
/// fallback identity, pixels never fabricated),
/// malformed tooltip
/// bad-tray-tooltip whole (real szTip hover text,
/// '-' none, absent keep, markers refuse tooltip,
/// snapshot tooltip= last) -- guest overflow/hidden
/// + icon + px + tooltip
/// truth crosses the seat or the host Olive tray paints
/// it in the main row like a visible text tile
/// (2026-12-24 tray hidden/overflow + tray icon-ref:
/// ref format/validation exact win field-13 icon-ref,
/// '-' = none, absent update keeps, markers refuse
/// icon), or
/// the seat verbs snapshot (read merged guest truth back),
/// click|id and tray-click|id (click-route: guest-focus /
/// guest-minimize-toggle on the focused top window
/// (2026-12-24 task-button toggle, queues minimize
/// kind 5) / guest-tray, stale refused exact). Focus/taskbar sync
/// both sides (2026-12-23): relevance plain -- the seat
/// ring owns shared shell truth both sides paint into, so
/// a host taskbar click must cross back through the seat
/// as a focus/activate intent the guest arm applies, and
/// guest focus truth must show pressed on the host bar,
/// no KDE flash/marker fallback; one root/session/shell
/// in the ring-between-rings plan. click|id therefore
/// queues a pending focus intent (tray-click|tray:start
/// queues a start intent, tray-click|<icon> a tray intent
/// kind 7 -- before 2026-12-24 it was accepted and
/// dropped; identity/profile markers refuse marker-tray)
/// in this state, deduped, capped
/// SHELL_MAX_PENDING, intent-queue-full refused whole;
/// snapshot carries the pending line exact. Focused flags
/// here stay guest-originated truth only -- a queued
/// intent never fakes focus; the guest agent drains the
/// queue in-process (seat_shell_drain_intent, guest C),
/// applies it, and its next poll originates the real new
/// focus. win-remove/tray-remove purge pending intents
/// for the gone id, so a stale intent is never applied.
/// Free id in seat block
/// 70-99 after 85. Relevance, plain: one Olive taskbar both
/// sides use -- guest window/tray truth (ManagedShell-shaped
/// GroupedWindows + NotificationArea, pattern credit only,
/// no donor code) must cross the same seat channel as
/// fence/logon/clipboard so the host merge consumes real
/// guest records, not recorded stand-ins; presenter paint
/// boxes carry no truth. UE-V + NK arms + Wine Mono +
/// fences, one root/session/shell/profile. Membrane: the
/// guest shell agent (guest/vmci-answerer/shell_agent.c,
/// opt-in RT_SHELL_AGENT=1) may originate the records
/// from real guest windows/identity, but no guest session
/// is established, so `established` is always 0 --
/// `accepted` is the membrane-acceptance signal, never a
/// claim an established guest session exists. Semantic
/// refusals mirror shell-merge
/// apply_guest exact (duplicate-window, stale-window,
/// duplicate-tray, stale-tray, unknown-record,
/// rail-surface-zero, bad-surface) plus bounded-shape
/// refusals (empty-id, empty-group, field-too-long,
/// bad-focused, too-many-windows, too-many-tray); they
/// travel as STATUS_OK with accepted=0 so the refusal
/// record is not lost, state unchanged apart from the
/// refused/gen counters. Malformed request (bad version/
/// size, empty or non-printable-ASCII record) =
/// STATUS_INVALID_PARAMETER + empty reply, no state
/// touched, input never echoed. Response: 24-byte header
/// (version, accepted 0/1, wins_count, tray_count,
/// established 0, text_len) + render text, same shape as
/// svc83-85. The guest C answerer speaks the same svc86
/// wire byte-exact (cross_e2e Rust<->C) and its shell
/// agent originates records into that state in-process
/// (seat_shell_apply); guest run unproven, no PC/VM
/// touched. Popup/owned parenting (2026-12-24):
/// relevance plain -- seat ring owns shared truth both
/// sides paint into; a guest dialog/menu must paint as
/// a child of its owner host surface (xdg_popup /
/// set_parent), never as a stray top-level with its own
/// taskbar button. Optional trailing |owner|kind:
/// kind top|owned|popup, owner "-" iff top, else the
/// owner window id (dangling allowed at the seat: the
/// owner record may land later; host defers/unparents).
/// 6-field records stay top (compat). Snapshot win line
/// appends " owner=<id> kind=<kind>" only for non-top;
/// taskbar groups list top windows only (wins count is
/// all windows). bad-kind/bad-owner refuse whole.
/// Modal + geometry (2026-12-24): relevance plain --
/// modal dialogs/popup placement are Windows semantics
/// the seat must own so host focus/taskbar and host
/// surfaces match guest truth, no KDE flash/marker
/// fallback. Optional trailing |modal|geom after
/// |owner|kind (10-field): modal 0|1, 1 only for owned
/// (bad-modal otherwise); geom "-" or x,y,w,h exact
/// (x/y -100000..100000, w/h 1..16384, bad-geometry
/// refuses whole, never fake placement). Snapshot /
/// win-added append " modal=1" / " geom=x,y,w,h" only
/// when set. Click on a window with a modal owned
/// child redirects focus intent to the modal (chain
/// descended, cycle refused modal-cycle, route=
/// guest-focus-modal modal=<id>); removing a modal
/// queues focus-return to its owner when present.
/// Popup grab/dismiss + owned minimize/restore
/// (2026-12-24): relevance plain -- popup grab and
/// owned-window minimize coupling are Windows semantics
/// the seat must own so host focus/taskbar/surfaces
/// match guest truth, no KDE flash/marker fallback.
/// Optional trailing |grab|min after |modal|geom
/// (12-field): grab 1 only popup (bad-grab), min 0|1
/// (bad-minimized). grab|id|0|1 guest-originated grab
/// begin/end on a popup; dismiss|id host-originated,
/// queues a dismiss intent to the guest (popup must
/// be grabbed: bad-dismiss / not-grabbed refuse whole,
/// grab state itself stays guest truth, never faked
/// cleared host-side). minimize|id / restore|id
/// guest-originated truth: owner minimized hides its
/// owned/popup descendants (snapshot hidden=1, no
/// taskbar button already), restore brings them back;
/// modal chain respected (click on minimized owner
/// queues restore intents for the minimized chain
/// then focus intent to the modal target, queue full
/// refuses whole). Snapshot/win-added append
/// grab=1 / min=1 / hidden=1 only when set.
/// Classic task-button menu (2026-12-24): relevance
/// plain -- Mikal confirmed classic right-click; the
/// host Olive taskbar menu (Restore/Minimize/Close)
/// must route through the seat ring like click, linux
/// windows kwin-side, guest windows as intents the
/// guest arm applies. task-minimize|id / task-close|id
/// host-originated, queue minimize/close intents
/// (top only: not-task-window; already-minimized and
/// modal-open modal=<id> refuse whole, seat re-checks
/// host paint); Restore rides click| restore coupling.
/// minimize|/restore| stay guest truth, never faked.
/// Maximize (2026-12-24 weave): seat carried no max
/// truth, so the classic menu could not paint Maximize
/// from guest truth. Optional trailing |max:0|1 after
/// 12-field grab/min (13-field svc86 win; max:1 top
/// only, bad-maximized otherwise, misplaced/malformed
/// refuses whole). Snapshot/win-added append max=1
/// only when set. task-maximize|id queues maximize
/// intent (guest kind 12 SW_MAXIMIZE); already-
/// minimized/already-maximized/not-task-window refuse
/// whole, modal child does not block (minimize shape).
/// Restore-from-maximized (2026-12-24 weave):
/// task-restore|id queues task-restore intent (guest
/// kind 13 SW_RESTORE verified not-IsZoomed and
/// not-IsIconic, next poll re-originates max/min
/// clearing truth); minimized or maximized guest
/// truth required, neither refuses not-restorable
/// whole, modal does not block; click coupling
/// kind 4 restore stays the button-click path.
/// Window attention/flashing (2026-12-24 weave):
/// guest app flashing its taskbar button
/// (FlashWindowEx / foreground-denied, Microsoft
/// Learn) is Windows semantics the seat must own
/// or the host Olive button never shows attention.
/// Optional trailing |flash:0|1 after |max:0|1
/// (14-field svc86 win; flash:1 top only and
/// unfocused only -- flashing stops on foreground,
/// bad-flashing otherwise, misplaced/malformed
/// refuses whole). Snapshot/win-added append
/// flash=1 only when set. Guest originates from
/// HSHELL_FLASH shell-hook truth, clears on
/// activation; host paints attention, never faked.
/// Fullscreen (2026-12-25 weave): relevance plain --
/// seat ring owns shared window truth both faces
/// paint into, one root/session/shell/profile; host
/// kind14/15 could ask the guest to strip style to
/// rcMonitor, but a guest window going fullscreen
/// itself never told the host presenter. Optional
/// trailing |fs:0|1 after |flash:0|1 (15-field
/// svc86 win; fs:1 top only, never minimized,
/// bad-fullscreen otherwise, misplaced/malformed
/// refuses whole). Snapshot/win-added append fs=1
/// after flash=1 only when set. Guest originates
/// from style-strip + rect==rcMonitor truth
/// (fullscreen|id / unfullscreen|id flips, reply
/// fs=0|1); presenter drives host fullscreen from
/// this truth, intent never fakes it.
/// Task-button tooltip (2026-12-24 weave): hovering
/// the host Olive task button shows the guest
/// window's real full title (button label elides),
/// never stale/marker/exe-label. Optional trailing
/// |tooltip:<text|-> after any win form (top only
/// text, tooltip:- explicit none, absent old-record
/// none, malformed/misplaced/non-top bad-win-tooltip
/// whole). Snapshot/win-added append tooltip= last.
/// Guest agent always carries it, sanitized at
/// origination; host QML ToolTip paints it exact.
pub const SVC_SHELL: u32 = 86;
pub const SHELL_VERSION: u32 = 1;
pub const SHELL_MAX: usize = 4096;
pub const SHELL_HDR_SIZE: usize = 24;
pub const SHELL_MAX_WINS: usize = 128;
pub const SHELL_MAX_TRAY: usize = 64;
pub const SHELL_MAX_ID: usize = 64;
pub const SHELL_MAX_GROUP: usize = 32;
pub const SHELL_MAX_TITLE: usize = 128;
pub const SHELL_MAX_PENDING: usize = 16;
pub const SHELL_MAX_PINS: usize = 64;
pub const SHELL_MAX_TOASTS: usize = 8;
pub const SHELL_MAX_JUMPS: usize = 64;
pub const SHELL_MAX_APPS: usize = 512;
pub const SHELL_MAX_ASSOCS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellResult {
    pub accepted: bool,
    pub wins: u32,
    pub tray: u32,
    /// Always false in the membrane (header field pinned 0).
    pub established: bool,
    pub text: String,
}

pub fn parse_shell_result(d: &[u8]) -> Option<ShellResult> {
    if d.len() < SHELL_HDR_SIZE { return None; }
    let f = |i: usize| u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != SHELL_VERSION || f(1) > 1 || f(4) != 0
        || f(2) as usize > SHELL_MAX_WINS
        || f(3) as usize > SHELL_MAX_TRAY
        || d.len() != SHELL_HDR_SIZE + f(5) as usize
    { return None; }
    let (accepted, wins, tray) = (f(1) == 1, f(2), f(3));
    let text = std::str::from_utf8(&d[SHELL_HDR_SIZE..]).ok()?.to_string();
    // Header must agree with the render, membrane label
    // included; a lying header fails closed.
    // established=true is a lie in the membrane.
    if !text.contains("shell established=false")
        || !text.contains("membrane records only")
        || !text.contains("guest shell agent may originate records")
    { return None; }
    if accepted && (!text.contains("shell verb=")
        || text.contains("shell refusal"))
    { return None; }
    if !accepted && (!text.contains("shell refusal: ")
        || text.contains("shell verb="))
    { return None; }
    // Wins/tray counts in the render must match the header.
    let counts = text.lines()
        .find(|l| l.starts_with("shell wins="))?;
    let rest = counts.strip_prefix("shell wins=")?;
    let (wins_text, rest) = rest.split_once(" tray=")?;
    let (tray_text, _) = rest.split_once(" refused=")?;
    if wins_text.parse::<u32>().ok()? != wins
        || tray_text.parse::<u32>().ok()? != tray
    { return None; }
    Some(ShellResult {
        accepted, wins, tray, established: false, text,
    })
}

/// Encode one svc86 request: version + record verbatim.
/// None = record cannot ride the wire (empty, oversize, or
/// non-printable-ASCII), fail closed before sending.
pub fn encode_shell_request(record: &str) -> Option<Vec<u8>> {
    if record.is_empty() || record.len() + 4 > SHELL_MAX
        || !record.bytes().all(|b| (0x20..=0x7e).contains(&b))
    { return None; }
    let mut v = SHELL_VERSION.to_le_bytes().to_vec();
    v.extend_from_slice(record.as_bytes());
    Some(v)
}

#[derive(Clone, Debug)]
struct ShellWin {
    group: String, title: String, focused: bool, surface: u32,
    /// "-" for top, else owner window id.
    owner: String,
    /// "top" | "owned" | "popup".
    kind: &'static str,
    /// Modal owned dialog: owner cannot take focus.
    modal: bool,
    /// Guest window rect x,y,w,h; None = unknown exact.
    geom: Option<(i32, i32, u32, u32)>,
    /// Popup grab (guest truth): host outside-click
    /// routes dismiss intent, never clears this.
    grab: bool,
    /// Minimized (guest truth); owned/popup under a
    /// minimized owner are hidden derived, not stored.
    minimized: bool,
    /// Maximized (guest truth, top only); host menu
    /// paints Maximize enabled from this, never faked.
    maximized: bool,
    /// Fullscreen (guest truth, top only, never
    /// minimized); presenter set_fullscreen from
    /// this, never faked.
    fullscreen: bool,
    /// Flashing/attention (guest truth, top +
    /// unfocused only); host task button paints
    /// attention from this, never faked.
    flashing: bool,
    /// Task-button tooltip (2026-12-24): trailing
    /// tooltip:<text|-> on win, real full-title hover
    /// text top only; None = none known/cleared.
    tooltip: Option<String>,
}

/// Parse svc86 geom field: "-" = unknown, else
/// x,y,w,h canonical decimal (optional leading - on
/// x/y only, no +, no leading zeros but "0" itself).
/// None outer = bad-geometry.
pub fn parse_shell_geom(s: &str)
    -> Option<Option<(i32, i32, u32, u32)>>
{
    if s == "-" { return Some(None); }
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 4 { return None; }
    let num = |t: &str, neg: bool| -> Option<i64> {
        let (sign, digits) = match t.strip_prefix('-') {
            Some(d) if neg => (-1i64, d),
            _ => (1i64, t),
        };
        if digits.is_empty()
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || (digits.len() > 1 && digits.starts_with('0'))
            || (sign < 0 && digits == "0")
        { return None; }
        digits.parse::<i64>().ok().map(|v| sign * v)
    };
    let x = num(parts[0], true)?;
    let y = num(parts[1], true)?;
    let w = num(parts[2], false)?;
    let h = num(parts[3], false)?;
    if !(-100000..=100000).contains(&x)
        || !(-100000..=100000).contains(&y)
        || !(1..=16384).contains(&w)
        || !(1..=16384).contains(&h)
    { return None; }
    Some(Some((x as i32, y as i32, w as u32, h as u32)))
}

/// Answerer state for svc86: merged guest window/tray truth
/// as fed by the stub/recorded agent, persistent across
/// calls so records -> snapshot -> click-route is one
/// shell truth on one seat. Guest side only; Linux windows
/// merge host-side in shell-merge, never here.
/// Seat-side armed record as carried on the svc86 snapshot
/// binding line (2026-12-23): relevance plain -- seat ring
/// owns shared truth both sides paint into; the armed tuple
/// a presenter checks svc86 markers against must come from
/// seat truth (svc82 state on this same seat), not a
/// driftable env copy. Snapshot detail ends with exactly
/// one line: `shell binding state=unarmed
/// established=false`, `shell binding
/// state=armed-record-incomplete session=<n>
/// established=false`, or `shell binding state=armed
/// sid=<SID> session=<n> profile=<profile>
/// established=false` (profile last, may carry spaces).
/// None on ShellState = no seat binding state attached
/// (direct answer_shell / recorded snapshot): no line,
/// presenter env copy is the labelled fallback there.
/// Membrane: established=false always, stub seat only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotBinding {
    Unarmed,
    ArmedRecordIncomplete { session: u32 },
    Armed { sid: String, session: u32, profile: String },
}
pub fn snapshot_binding(logon: &LogonArmState) -> SnapshotBinding {
    match (logon.arm.armed_session,
           logon.arm.armed_user.clone(),
           logon.arm.armed_sid.clone(),
           logon.arm.armed_profile.clone()) {
        (Some(session), Some(_user), Some(sid), Some(profile)) =>
            SnapshotBinding::Armed { sid, session, profile },
        (Some(session), _, _, _) =>
            SnapshotBinding::ArmedRecordIncomplete { session },
        _ => SnapshotBinding::Unarmed,
    }
}

#[derive(Default)]
pub struct ShellState {
    /// Armed record from the seat's own svc82 state,
    /// refreshed by StubNkSeat on every svc86 call.
    pub binding: Option<SnapshotBinding>,
    wins: std::collections::BTreeMap<String, ShellWin>,
    /// tip + optional Shell_NotifyIcon owner
    /// (hwnd, uid, callback, version) originated with
    /// the icon + hidden/overflow flag + icon-ref +
    /// px pixel payload + tooltip hover text;
    /// None owner =
    /// legacy/marker, kind-7 click fails closed
    /// guest-side, never faked.
    tray: std::collections::BTreeMap<
        String, (String, Option<(u64, u32, u32, u32)>,
                 bool, Option<String>,
                 Option<String>, Option<String>)>,
    /// Pinned taskbar apps, guest-originated truth:
    /// catalog app id -> pinned order (unique).
    pins: std::collections::BTreeMap<String, u32>,
    /// Toast notifications, guest-originated truth
    /// (2026-12-24): (toast:<slug>, owner top id,
    /// title) in stack order; re-add updates in
    /// place keeping position, cap 8, win-remove
    /// cascades owned toasts. Mirror guest C exact.
    toasts: Vec<(String, String, String)>,
    /// Jump List destinations, guest-originated
    /// truth (2026-12-24): (app, section, order,
    /// label, target) insertion order, re-add same
    /// key updates in place, cap 64. Host jump|
    /// intent queues kind 16 by key only.
    jumps: Vec<(String, String, u32, String, String)>,
    /// Unified catalog, guest-originated truth
    /// (2026-12-25 weave, svc88 record on svc86):
    /// (id, name, icon-ref, icon-sha256|-, profile-ref,
    /// save-ref, start) insertion order, re-add updates
    /// in place, cap 512. Guest authority only: sides
    /// and preferred are exactly guest on the wire,
    /// host catalog merge unions sides presenter-side.
    apps: Vec<(String, String, String, String, String,
               String, bool)>,
    /// File associations, guest-originated truth
    /// (2026-12-25 weave, rt-publish assoc record on
    /// svc86): (app id, ext, priority canonical,
    /// enabled, mime) insertion order, re-add updates
    /// in place, cap 512. Enabled must name current
    /// guest catalog truth; app-remove cascades.
    assocs: Vec<(String, String, String, bool, String)>,
    /// Pending host->guest intents, FIFO: ("focus", win id)
    /// from click|id, ("start", "tray:start") / ("tray",
    /// icon id) from tray-click|id. Guest drains in-process.
    pending: std::collections::VecDeque<(&'static str, String)>,
    /// Seat envelope idempotency (2026-12-24 minimal
    /// interop): per-origin (epoch, last accepted lsn),
    /// 0 epoch = no enveloped record yet. env|origin|
    /// epoch|lsn|<record> replay/duplicate/stale-epoch
    /// refuses whole; bare legacy records still apply
    /// (labelled, no replay protection claimed).
    env_host: (u64, u64),
    env_guest: (u64, u64),
    gen: u64,
    refused: u64,
}

/// Tray owner suffix hwnd:<n>|uid:<n>|cb:<n>|ver:<0|3|4>,
/// canonical decimal, hwnd/cb nonzero, ver4 uid 16-bit
/// (Microsoft NOTIFYICONDATA). Mirror exact guest C.
/// Optional trailing hidden:0|hidden:1 on tray-add/
/// update (4-field no-owner, 8-field with owner).
/// Ok(None) = absent (add: visible; update: keep),
/// Err = malformed, caller refuses bad-tray-hidden
/// whole. Mirror exact guest C / shell-merge.
fn parse_tray_hidden(f: &[&str]) -> Result<Option<bool>, ()> {
    match f.len() {
        3 | 7 => Ok(None),
        4 | 8 => match f[f.len() - 1] {
            "hidden:0" => Ok(Some(false)),
            "hidden:1" => Ok(Some(true)),
            _ => Err(()),
        },
        _ => Err(()),
    }
}
/// Optional trailing icon:<ref|-> on tray-add/update,
/// after owner/hidden. Ref validation exact win
/// field-13 icon-ref (plasma_shell bad-win-icon): '-'
/// = none, else 1..=256 chars, no leading/trailing
/// space, no control chars. Ok(None) = absent (add:
/// none; update: keep), Ok(Some(None)) = icon:- clear,
/// Err = malformed/misplaced/marker icon, caller
/// refuses bad-tray-icon whole. Mirror guest C /
/// shell-merge / plasma / trayclock seat.js.
fn parse_tray_icon(f: &[&str], id: &str)
    -> Result<Option<Option<String>>, ()>
{
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("icon:") else {
        // Misplaced icon field refuses, never ignored.
        if f[3..].iter().any(|x| x.starts_with("icon:")) {
            return Err(());
        }
        return Ok(None);
    };
    // Stripped shape must be a known tray shape.
    if !matches!(f.len() - 1, 3 | 4 | 7 | 8) {
        return Err(());
    }
    if matches!(id, "tray:start" | "tray:identity"
                | "tray:profile") {
        return Err(());
    }
    if r == "-" { return Ok(Some(None)); }
    if r.is_empty() || r.chars().count() > 256
        || r.trim() != r
        || r.chars().any(|c| (c as u32) < 32) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
/// Optional trailing tooltip:<text|-> on tray-add/
/// update, after icon (2026-12-24 tray tooltip: real
/// szTip hover text crosses the seat or the host
/// Olive tray has no hover truth; tip stays the
/// button label). '-' = none, else 1..=128 chars, no
/// leading/trailing space, no control chars.
/// Ok(None) = absent (add: none; update: keep),
/// Ok(Some(None)) = tooltip:- clear, Err =
/// malformed/misplaced/marker tooltip, caller
/// refuses bad-tray-tooltip whole. Mirror guest C /
/// shell-merge / plasma / trayclock seat.js.
fn parse_tray_tooltip(f: &[&str], id: &str)
    -> Result<Option<Option<String>>, ()>
{
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("tooltip:") else {
        if f[3..].iter().any(|x| x.starts_with("tooltip:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10) {
        return Err(());
    }
    if matches!(id, "tray:start" | "tray:identity"
                | "tray:profile") {
        return Err(());
    }
    if r == "-" { return Ok(Some(None)); }
    if r.is_empty() || r.chars().count() > 128
        || r.trim() != r
        || r.chars().any(|c| (c as u32) < 32) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
/// Optional trailing px:<-|16:<hex>> on tray-add/
/// update, after icon, before tooltip (2026-12-24
/// tray icon pixels: real guest 16x16 BGRA top-down
/// row-major, exactly 1024 bytes as 2048 lowercase
/// hex chars; '-' = none, absent keep, markers
/// refuse, misplaced/malformed/dimension-or-length
/// mismatch refuses). Ok(None) = absent (add: none;
/// update: keep), Ok(Some(None)) = px:- clear,
/// Err = caller refuses bad-tray-px whole. Mirror
/// guest C / shell-merge / plasma / trayclock
/// seat.js byte-exact.
fn parse_tray_px(f: &[&str], id: &str)
    -> Result<Option<Option<String>>, ()>
{
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("px:") else {
        if f[3..].iter().any(|x| x.starts_with("px:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 3 | 4 | 5 | 7 | 8 | 9) {
        return Err(());
    }
    if matches!(id, "tray:start" | "tray:identity"
                | "tray:profile") {
        return Err(());
    }
    if r == "-" { return Ok(Some(None)); }
    let Some(hex) = r.strip_prefix("16:") else {
        return Err(());
    };
    if hex.len() != 2048
        || !hex.bytes().all(|b| b.is_ascii_digit()
            || (b'a'..=b'f').contains(&b)) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
/// Optional trailing tooltip:<text|-> on win
/// (2026-12-24 task-button tooltip): '-' none, else
/// 1..=128, no lead/trail space, no control,
/// misplaced (field 5+ not last; title exempt)
/// refuses. Ok(None) absent, Ok(Some(None)) clear,
/// Ok(Some(Some)) text, Err malformed/misplaced.
/// Caller refuses bad-win-tooltip whole when the
/// stripped base is a known win shape, else
/// unknown-record; non-top text checked by caller.
/// Mirror guest C / shell-merge / plasma / seat.js.
fn parse_win_tooltip(f: &[&str])
    -> Result<Option<Option<String>>, ()>
{
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("tooltip:") else {
        if f.len() > 4
            && f[4..].iter()
                .any(|x| x.starts_with("tooltip:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 6 | 8 | 10 | 12 | 13 | 14 | 15) {
        return Err(());
    }
    if r == "-" { return Ok(Some(None)); }
    if r.is_empty() || r.chars().count() > 128
        || r.trim() != r
        || r.chars().any(|c| (c as u32) < 32) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
/// Field count with trailing tooltip + px + icon
/// stripped (owner / hidden parsers see the
/// pre-icon shape).
fn tray_base_len(f: &[&str]) -> usize {
    let mut n = f.len();
    if f[n - 1].starts_with("tooltip:") { n -= 1; }
    if f[n - 1].starts_with("px:") { n -= 1; }
    if f[n - 1].starts_with("icon:") { n -= 1; }
    n
}
fn parse_tray_owner(f: &[&str]) -> Option<(u64, u32, u32, u32)> {
    fn num(s: &str, prefix: &str) -> Option<u64> {
        let v = s.strip_prefix(prefix)?;
        if v.is_empty()
            || (v.len() > 1 && v.starts_with('0'))
            || !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        v.parse().ok()
    }
    let hwnd = num(f[3], "hwnd:")?;
    let uid = num(f[4], "uid:")?;
    let cb = num(f[5], "cb:")?;
    let ver = num(f[6], "ver:")?;
    if hwnd == 0 || cb == 0 || uid > 0xffff_ffff
        || cb > 0xffff_ffff
        || !(ver == 0 || ver == 3 || ver == 4)
        || (ver == 4 && uid > 0xffff) {
        return None;
    }
    Some((hwnd, uid as u32, cb as u32, ver as u32))
}

impl ShellState {
    fn render(&self, head: &str, detail: &str) -> String {
        format!(
            "{head}\n{detail}\nshell wins={} tray={} refused={} gen={}\n\
             shell established=false (membrane records only; \
             guest shell agent may originate records, \
             no established guest session, no PC/VM)\n",
            self.wins.len(), self.tray.len(), self.refused, self.gen)
    }
    fn refuse(&mut self, reason: String) -> (bool, String) {
        self.refused += 1;
        let text = self.render(&format!("shell refusal: {reason}"), "shell unchanged");
        (false, text)
    }
    /// Hidden derived: non-top window with a minimized
    /// owner ancestor (cycle-safe bounded walk).
    fn hidden(&self, id: &str) -> bool {
        let mut cur = id.to_string();
        let mut seen: Vec<String> = vec![cur.clone()];
        loop {
            let Some(w) = self.wins.get(&cur) else {
                return false;
            };
            if w.kind == "top" { return false; }
            let owner = w.owner.clone();
            if seen.contains(&owner) { return false; }
            match self.wins.get(&owner) {
                Some(o) if o.minimized => return true,
                Some(_) => { seen.push(owner.clone()); cur = owner; }
                None => return false,
            }
        }
    }
    /// Owned/popup descendants of id (owner chain
    /// reaches id, cycle-safe), for coupling counts.
    fn coupled_count(&self, id: &str) -> usize {
        self.wins.keys().filter(|cid| {
            let mut cur = (*cid).clone();
            let mut seen: Vec<String> = vec![cur.clone()];
            loop {
                let Some(w) = self.wins.get(&cur) else {
                    return false;
                };
                if w.kind == "top" { return false; }
                if w.owner == id { return true; }
                if seen.contains(&w.owner) { return false; }
                seen.push(w.owner.clone());
                cur = w.owner.clone();
            }
        }).count()
    }
    fn snapshot_detail(&self) -> String {
        // Grouped taskbar line mirrors shell-merge
        // Host::taskbar exact (guest records only here),
        // then one line per window/tray record, id-sorted.
        let mut groups: std::collections::BTreeMap<&str, Vec<&str>> =
            std::collections::BTreeMap::new();
        for (id, w) in &self.wins {
            // Taskbar buttons are top windows only;
            // owned/popup paint under their owner.
            if w.kind == "top" {
                groups.entry(&w.group).or_default().push(id);
            }
        }
        let g: Vec<String> = groups.iter()
            .map(|(k, v)| format!("{k}:[{}]", v.join(","))).collect();
        let t: Vec<&str> = self.tray.keys().map(|s| s.as_str()).collect();
        let mut out = format!("taskbar groups={} tray=[{}] wins={}",
            g.join(" "), t.join(","), self.wins.len());
        for (id, w) in &self.wins {
            out.push_str(&format!(
                "\nwin {id} group={} title={} focused={} surface={}",
                w.group, w.title, w.focused as u32, w.surface));
            if w.kind != "top" {
                out.push_str(&format!(
                    " owner={} kind={}", w.owner, w.kind));
            }
            if w.modal { out.push_str(" modal=1"); }
            if let Some((x, y, gw, gh)) = w.geom {
                out.push_str(&format!(" geom={x},{y},{gw},{gh}"));
            }
            if w.grab { out.push_str(" grab=1"); }
            if w.minimized { out.push_str(" min=1"); }
            if w.maximized { out.push_str(" max=1"); }
            if w.flashing { out.push_str(" flash=1"); }
            if w.fullscreen { out.push_str(" fs=1"); }
            if self.hidden(id) { out.push_str(" hidden=1"); }
            if let Some(tooltip) = &w.tooltip {
                out.push_str(&format!(" tooltip={tooltip}"));
            }
        }
        for (id, (tip, _owner, hidden, icon, px, tooltip))
            in &self.tray {
            out.push_str(&format!("\ntray {id} tip={tip}"));
            if *hidden { out.push_str(" hidden=1"); }
            if let Some(icon) = icon {
                out.push_str(&format!(" icon={icon}"));
            }
            if let Some(px) = px {
                out.push_str(&format!(" px={px}"));
            }
            if let Some(tooltip) = tooltip {
                out.push_str(&format!(" tooltip={tooltip}"));
            }
        }
        let mut pin_list: Vec<(&String, &u32)> =
            self.pins.iter().collect();
        pin_list.sort_by_key(|(_, o)| **o);
        let pin_seg: Vec<String> = pin_list.iter()
            .map(|(id, o)| format!("{id}@{o}")).collect();
        out.push_str(&format!(
            "\npinned [{}]", pin_seg.join(",")));
        let toast_seg: Vec<String> = self.toasts.iter()
            .map(|(id, owner, _)| format!("{id}@{owner}"))
            .collect();
        out.push_str(&format!(
            "\ntoasts [{}]", toast_seg.join(",")));
        for (id, owner, title) in &self.toasts {
            out.push_str(&format!(
                "\ntoast {id} owner={owner} \
                 title={title}"));
        }
        let jump_seg: Vec<String> = self.jumps.iter()
            .map(|(a, s, o, _, _)| format!("{a}:{s}:{o}"))
            .collect();
        out.push_str(&format!(
            "\njumps [{}]", jump_seg.join(",")));
        for (a, s, o, label, target) in &self.jumps {
            out.push_str(&format!(
                "\njump {a}|{s}|{o}|{label}|{target}"));
        }
        let app_seg: Vec<&str> = self.apps.iter()
            .map(|(id, ..)| id.as_str()).collect();
        out.push_str(&format!(
            "\napps [{}]", app_seg.join(",")));
        for (id, name, icon, sha, profile, save, start)
            in &self.apps {
            out.push_str(&format!(
                "\napp|{id}|{name}|{icon}|{sha}|guest|guest|\
                 {profile}|{save}|{}",
                *start as u32));
        }
        let assoc_seg: Vec<String> = self.assocs.iter()
            .map(|(id, ext, ..)| format!("{id}:{ext}"))
            .collect();
        out.push_str(&format!(
            "\nassocs [{}]", assoc_seg.join(",")));
        for (id, ext, prio, enabled, mime) in &self.assocs {
            out.push_str(&format!(
                "\nassoc|{id}|{ext}|{prio}|{}|{mime}",
                *enabled as u32));
        }
        let ids: Vec<String> = self.pending.iter()
            .map(|(k, id)| format!("{k}:{id}")).collect();
        out.push_str(&format!(
            "\nfocus-pending count={} ids=[{}]",
            self.pending.len(), ids.join(",")));
        match &self.binding {
            None => {}
            Some(SnapshotBinding::Unarmed) => out.push_str(
                "\nshell binding state=unarmed established=false"),
            Some(SnapshotBinding::ArmedRecordIncomplete { session }) =>
                out.push_str(&format!(
                    "\nshell binding state=armed-record-incomplete \
                     session={session} established=false")),
            Some(SnapshotBinding::Armed { sid, session, profile }) =>
                out.push_str(&format!(
                    "\nshell binding state=armed sid={sid} \
                     session={session} profile={profile} \
                     established=false")),
        }
        for (origin, (epoch, lsn)) in
            [("host", self.env_host), ("guest", self.env_guest)]
        {
            if epoch > 0 {
                out.push_str(&format!(
                    "\nshell envelope {origin} epoch={epoch} \
                     lsn={lsn} established=false"));
            }
        }
        out
    }
    /// Queue one host->guest intent, deduped exact.
    /// Err = queue full, caller refuses whole, no state
    /// change beyond the refused/gen counters.
    fn queue_intent(&mut self, kind: &'static str, id: &str)
        -> Result<usize, ()>
    {
        if self.pending.iter().any(|(k, i)| *k == kind && i == id) {
            return Ok(self.pending.len());
        }
        if self.pending.len() >= SHELL_MAX_PENDING {
            return Err(());
        }
        self.pending.push_back((kind, id.to_string()));
        Ok(self.pending.len())
    }
    /// Modal descendant of id: descend owned modal
    /// children (smallest id first, BTree order) until
    /// a window with no modal child. Ok(None) = no
    /// modal child, focus id itself. Err = owner cycle.
    fn modal_target(&self, id: &str)
        -> Result<Option<String>, ()>
    {
        let mut cur = id.to_string();
        let mut seen: Vec<String> = vec![cur.clone()];
        loop {
            let child = self.wins.iter()
                .find(|(_, w)| w.modal && w.owner == cur)
                .map(|(cid, _)| cid.clone());
            match child {
                None => return Ok(if cur == id {
                    None
                } else {
                    Some(cur)
                }),
                Some(cid) => {
                    if seen.contains(&cid) { return Err(()); }
                    seen.push(cid.clone());
                    cur = cid;
                }
            }
        }
    }
    /// Apply one record/verb; (accepted, render text).
    /// Caller validated printable ASCII + bounds of the
    /// whole record; field bounds refuse semantic here.
    fn apply(&mut self, rec: &str) -> (bool, String) {
        // Seat envelope (2026-12-24): env|host|epoch|lsn|
        // <record> / env|guest|... Per-origin monotonic
        // lsn inside an epoch; newer epoch resets lsn;
        // stale epoch / duplicate-or-older lsn (replay)
        // refuses whole, state untouched. LSN commits
        // only when the inner record is accepted, so a
        // refused inner record may retry same lsn.
        // Snapshot/nested env/malformed = bad-envelope.
        if rec == "env" || rec.starts_with("env|") {
            let mut it = rec.splitn(5, '|');
            let parsed = (|| {
                if it.next()? != "env" { return None; }
                let origin = it.next()?;
                if origin != "host" && origin != "guest" {
                    return None;
                }
                let num = |s: &str| -> Option<u64> {
                    if s.is_empty() || s.len() > 19
                        || !s.bytes().all(|b| b.is_ascii_digit())
                        || (s.len() > 1 && s.starts_with('0'))
                    { return None; }
                    let v: u64 = s.parse().ok()?;
                    if v == 0 { None } else { Some(v) }
                };
                let epoch = num(it.next()?)?;
                let lsn = num(it.next()?)?;
                let inner = it.next()?;
                if inner.is_empty() || inner == "snapshot"
                    || inner == "env"
                    || inner.starts_with("env|")
                { return None; }
                Some((origin, epoch, lsn, inner.to_string()))
            })();
            let Some((origin, epoch, lsn, inner)) = parsed
            else {
                self.gen += 1;
                return self.refuse("bad-envelope".into());
            };
            let cur = if origin == "host" {
                self.env_host
            } else { self.env_guest };
            if epoch < cur.0 {
                self.gen += 1;
                return self.refuse(format!(
                    "stale-epoch {origin} epoch={epoch} \
                     current={}", cur.0));
            }
            if epoch == cur.0 && lsn <= cur.1 {
                self.gen += 1;
                return self.refuse(format!(
                    "duplicate-lsn {origin} epoch={epoch} \
                     lsn={lsn}"));
            }
            let (accepted, text) = self.apply_inner(&inner);
            if accepted {
                if origin == "host" {
                    self.env_host = (epoch, lsn);
                } else {
                    self.env_guest = (epoch, lsn);
                }
            }
            return (accepted, text);
        }
        self.apply_inner(rec)
    }
    fn apply_inner(&mut self, rec: &str) -> (bool, String) {
        if rec == "snapshot" {
            // Query only: gen/refused untouched.
            let detail = self.snapshot_detail();
            return (true, self.render("shell verb=snapshot", &detail));
        }
        self.gen += 1;
        let f: Vec<&str> = rec.split('|').collect();
        let id_ok = |id: &str| -> Option<&'static str> {
            if id.is_empty() { Some("empty-id") }
            else if id.len() > SHELL_MAX_ID { Some("field-too-long") }
            else { None }
        };
        // Task-button tooltip strips first (any win
        // form); malformed on a known win shape refuses
        // bad-win-tooltip whole, else unknown-record.
        let win_tooltip = if f[0] == "win" {
            match parse_win_tooltip(&f) {
                Ok(t) => t,
                Err(()) => {
                    let base = if f[f.len() - 1]
                        .starts_with("tooltip:")
                    { f.len() - 1 } else { f.len() };
                    if matches!(base, 6 | 8 | 10 | 12
                                | 13 | 14 | 15) {
                        return self.refuse(
                            "bad-win-tooltip".into());
                    }
                    None
                }
            }
        } else { None };
        let f_win: Vec<&str> = if win_tooltip.is_some() {
            f[..f.len() - 1].to_vec()
        } else { f.clone() };
        // Normalize win 6-field (top) / 8-field
        // (|owner|kind) into one arm; other counts fall
        // to unknown-record exact as before.
        let win_fields: Option<(&str,&str,&str,&str,&str,&str,&str,&str,&str,&str,&str,&str,&str,&str)> =
            match f_win.as_slice() {
                ["win", id, group, title, focused, surface] =>
                    Some((id, group, title, focused, surface,
                          "-", "top", "0", "-", "0", "0",
                          "max:0", "flash:0", "fs:0")),
                ["win", id, group, title, focused, surface,
                 owner, kind] =>
                    Some((id, group, title, focused, surface,
                          owner, kind, "0", "-", "0", "0",
                          "max:0", "flash:0", "fs:0")),
                ["win", id, group, title, focused, surface,
                 owner, kind, modal, geom] =>
                    Some((id, group, title, focused, surface,
                          owner, kind, modal, geom, "0", "0",
                          "max:0", "flash:0", "fs:0")),
                ["win", id, group, title, focused, surface,
                 owner, kind, modal, geom, grab, min] =>
                    Some((id, group, title, focused, surface,
                          owner, kind, modal, geom, grab, min,
                          "max:0", "flash:0", "fs:0")),
                ["win", id, group, title, focused, surface,
                 owner, kind, modal, geom, grab, min, max] =>
                    Some((id, group, title, focused, surface,
                          owner, kind, modal, geom, grab, min,
                          max, "flash:0", "fs:0")),
                ["win", id, group, title, focused, surface,
                 owner, kind, modal, geom, grab, min, max,
                 flash] =>
                    Some((id, group, title, focused, surface,
                          owner, kind, modal, geom, grab, min,
                          max, flash, "fs:0")),
                ["win", id, group, title, focused, surface,
                 owner, kind, modal, geom, grab, min, max,
                 flash, fs] =>
                    Some((id, group, title, focused, surface,
                          owner, kind, modal, geom, grab, min,
                          max, flash, fs)),
                _ => None,
            };
        match f.as_slice() {
            ["win", ..] if win_fields.is_some() => {
                let (id, group, title, focused, surface,
                     owner, kind, modal, geom, grab, min, max,
                     flash, fs) = win_fields.unwrap();
                let (id, group, title, focused, surface,
                     owner, kind, modal, geom, grab, min, max,
                     flash, fs) =
                    (&id, &group, &title, &focused, &surface,
                     &owner, &kind, &modal, &geom, &grab, &min,
                     &max, &flash, &fs);
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if group.len() > SHELL_MAX_GROUP
                    || title.len() > SHELL_MAX_TITLE
                { return self.refuse("field-too-long".into()); }
                if group.is_empty() {
                    return self.refuse("empty-group".into());
                }
                if self.wins.contains_key(*id) {
                    return self.refuse(format!("duplicate-window {id}"));
                }
                if *focused != "0" && *focused != "1" {
                    return self.refuse("bad-focused".into());
                }
                // Decimal u32 exact: no sign, no spaces,
                // no leading + (Rust parse would take +7;
                // the C mirror must agree byte-exact).
                let surf: u32 = if !surface.is_empty()
                    && surface.bytes().all(|b| b.is_ascii_digit())
                {
                    match surface.parse() {
                        Ok(v) => v,
                        Err(_) => return self.refuse("bad-surface".into()),
                    }
                } else {
                    return self.refuse("bad-surface".into());
                };
                if surf == 0 {
                    return self.refuse("rail-surface-zero".into());
                }
                let kind_static: &'static str = match *kind {
                    "top" => "top",
                    "owned" => "owned",
                    "popup" => "popup",
                    _ => return self.refuse("bad-kind".into()),
                };
                if owner.is_empty() || owner.len() > SHELL_MAX_ID
                    || *owner == *id
                    || (kind_static == "top") != (*owner == "-")
                {
                    return self.refuse("bad-owner".into());
                }
                let modal_flag = match *modal {
                    "0" => false,
                    "1" if kind_static == "owned" => true,
                    _ => return self.refuse("bad-modal".into()),
                };
                let geom_val = match parse_shell_geom(geom) {
                    Some(g) => g,
                    None => return self.refuse(
                        "bad-geometry".into()),
                };
                let grab_flag = match *grab {
                    "0" => false,
                    "1" if kind_static == "popup" => true,
                    _ => return self.refuse("bad-grab".into()),
                };
                let min_flag = match *min {
                    "0" => false,
                    "1" => true,
                    _ => return self.refuse(
                        "bad-minimized".into()),
                };
                let max_flag = match *max {
                    "max:0" => false,
                    "max:1" if kind_static == "top" => true,
                    _ => return self.refuse(
                        "bad-maximized".into()),
                };
                let flash_flag = match *flash {
                    "flash:0" => false,
                    "flash:1" if kind_static == "top"
                        && *focused == "0" => true,
                    _ => return self.refuse(
                        "bad-flashing".into()),
                };
                let fs_flag = match *fs {
                    "fs:0" => false,
                    "fs:1" if kind_static == "top"
                        && !min_flag => true,
                    _ => return self.refuse(
                        "bad-fullscreen".into()),
                };
                let win_tooltip = match win_tooltip {
                    Some(Some(t)) if kind_static == "top" =>
                        Some(t),
                    Some(Some(_)) => return self.refuse(
                        "bad-win-tooltip".into()),
                    _ => None,
                };
                if self.wins.len() >= SHELL_MAX_WINS {
                    return self.refuse("too-many-windows".into());
                }
                self.wins.insert(id.to_string(), ShellWin {
                    group: group.to_string(), title: title.to_string(),
                    focused: *focused == "1", surface: surf,
                    owner: owner.to_string(), kind: kind_static,
                    modal: modal_flag, geom: geom_val,
                    grab: grab_flag, minimized: min_flag,
                    maximized: max_flag, flashing: flash_flag,
                    fullscreen: fs_flag,
                    tooltip: win_tooltip.clone(),
                });
                let mut detail = format!(
                    "win-added {id} group={group} rail_surface={surf}");
                if kind_static != "top" {
                    detail.push_str(&format!(
                        " owner={owner} kind={kind_static}"));
                }
                if modal_flag { detail.push_str(" modal=1"); }
                if let Some((x, y, gw, gh)) = geom_val {
                    detail.push_str(&format!(
                        " geom={x},{y},{gw},{gh}"));
                }
                if grab_flag { detail.push_str(" grab=1"); }
                if min_flag { detail.push_str(" min=1"); }
                if max_flag { detail.push_str(" max=1"); }
                if flash_flag { detail.push_str(" flash=1"); }
                if fs_flag { detail.push_str(" fs=1"); }
                if self.hidden(id) {
                    detail.push_str(" hidden=1");
                }
                if let Some(tooltip) = &win_tooltip {
                    detail.push_str(
                        &format!(" tooltip={tooltip}"));
                }
                (true, self.render("shell verb=win", &detail))
            }
            ["win-remove", id] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                // Modal close returns focus to its owner:
                // queue before removing; queue full refuses
                // whole, modal stays (never lose return).
                let focus_return = self.wins.get(*id)
                    .filter(|w| w.modal)
                    .map(|w| w.owner.clone())
                    .filter(|o| self.wins.contains_key(o));
                if let Some(owner) = &focus_return {
                    let queued = self.pending.iter()
                        .any(|(k, i)| *k == "focus" && i == owner);
                    if !queued
                        && self.pending.len() >= SHELL_MAX_PENDING
                    {
                        return self.refuse(
                            "intent-queue-full".into());
                    }
                }
                if self.wins.remove(*id).is_some() {
                    // Toast owner gone = toast gone
                    // (2026-12-24 cascade, mirror C).
                    self.toasts.retain(
                        |(_, owner, _)| owner != id);
                    self.pending.retain(|(k, i)|
                        !((*k == "focus" || *k == "dismiss"
                           || *k == "restore"
                           || *k == "minimize"
                           || *k == "maximize"
                           || *k == "task-restore"
                           || *k == "close") && i == id)
                        // Pending drag order naming the
                        // closed window is stale whole
                        // (nested drain precedent).
                        && !(*k == "task-order"
                             && i.split('|')
                                 .any(|x| x == *id)));
                    let mut detail = format!("win-removed {id}");
                    if let Some(owner) = focus_return {
                        // Checked above: cannot be full.
                        let n = self.queue_intent("focus", &owner)
                            .unwrap_or(self.pending.len());
                        detail.push_str(&format!(
                            " focus-return={owner} \
                             focus-pending={n}"));
                    }
                    (true, self.render("shell verb=win-remove", &detail))
                } else {
                    self.refuse(format!("stale-window {id}"))
                }
            }
            ["tray-add", id, tip] | ["tray-add", id, tip, _]
            | ["tray-add", id, tip, _, _]
            | ["tray-add", id, tip, _, _, _]
            | ["tray-add", id, tip, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _, _, _] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if tip.len() > SHELL_MAX_TITLE {
                    return self.refuse("field-too-long".into());
                }
                let tooltip = match parse_tray_tooltip(&f, id) {
                    Ok(t) => t,
                    Err(()) => return self.refuse(
                        "bad-tray-tooltip".into()),
                };
                let px_end = if tooltip.is_some() {
                    f.len() - 1 } else { f.len() };
                let px = match parse_tray_px(
                        &f[..px_end], id) {
                    Ok(p) => p,
                    Err(()) => return self.refuse(
                        "bad-tray-px".into()),
                };
                let icon_end = if px.is_some() {
                    px_end - 1 } else { px_end };
                let icon = match parse_tray_icon(
                        &f[..icon_end], id) {
                    Ok(i) => i,
                    Err(()) => return self.refuse(
                        "bad-tray-icon".into()),
                };
                let base = tray_base_len(&f);
                let owner = if base >= 7 {
                    match parse_tray_owner(&f) {
                        Some(o) => Some(o),
                        None => return self.refuse(
                            "bad-tray-owner".into()),
                    }
                } else { None };
                let hidden = match parse_tray_hidden(&f[..base]) {
                    Ok(h) => h.unwrap_or(false),
                    Err(()) => return self.refuse(
                        "bad-tray-hidden".into()),
                };
                if self.tray.contains_key(*id) {
                    return self.refuse(format!("duplicate-tray {id}"));
                }
                if self.tray.len() >= SHELL_MAX_TRAY {
                    return self.refuse("too-many-tray".into());
                }
                let icon = icon.flatten();
                let px = px.flatten();
                let tooltip = tooltip.flatten();
                self.tray.insert(id.to_string(),
                                 (tip.to_string(), owner,
                                  hidden, icon.clone(),
                                  px.clone(),
                                  tooltip.clone()));
                let mut detail = format!("tray-added {id}");
                if let Some((h, u, c, v)) = owner {
                    detail.push_str(&format!(
                        " owner=hwnd:{h} uid={u} cb={c} ver={v}"));
                }
                if hidden { detail.push_str(" hidden=1"); }
                if let Some(icon) = &icon {
                    detail.push_str(&format!(" icon={icon}"));
                }
                if let Some(px) = &px {
                    detail.push_str(&format!(" px={px}"));
                }
                if let Some(tooltip) = &tooltip {
                    detail.push_str(
                        &format!(" tooltip={tooltip}"));
                }
                (true, self.render("shell verb=tray-add", &detail))
            }
            ["tray-update", id, tip]
            | ["tray-update", id, tip, _]
            | ["tray-update", id, tip, _, _]
            | ["tray-update", id, tip, _, _, _]
            | ["tray-update", id, tip, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _, _, _] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if tip.len() > SHELL_MAX_TITLE {
                    return self.refuse("field-too-long".into());
                }
                let tooltip = match parse_tray_tooltip(&f, id) {
                    Ok(t) => t,
                    Err(()) => return self.refuse(
                        "bad-tray-tooltip".into()),
                };
                let px_end = if tooltip.is_some() {
                    f.len() - 1 } else { f.len() };
                let px = match parse_tray_px(
                        &f[..px_end], id) {
                    Ok(p) => p,
                    Err(()) => return self.refuse(
                        "bad-tray-px".into()),
                };
                let icon_end = if px.is_some() {
                    px_end - 1 } else { px_end };
                let icon = match parse_tray_icon(
                        &f[..icon_end], id) {
                    Ok(i) => i,
                    Err(()) => return self.refuse(
                        "bad-tray-icon".into()),
                };
                let base = tray_base_len(&f);
                let owner = if base >= 7 {
                    match parse_tray_owner(&f) {
                        Some(o) => Some(o),
                        None => return self.refuse(
                            "bad-tray-owner".into()),
                    }
                } else { None };
                let hidden = match parse_tray_hidden(&f[..base]) {
                    Ok(h) => h,
                    Err(()) => return self.refuse(
                        "bad-tray-hidden".into()),
                };
                match self.tray.get_mut(*id) {
                    Some(t) => {
                        t.0 = tip.to_string();
                        if owner.is_some() { t.1 = owner; }
                        if let Some(h) = hidden { t.2 = h; }
                        if let Some(i) = icon { t.3 = i; }
                        if let Some(p) = px { t.4 = p; }
                        if let Some(tt) = tooltip { t.5 = tt; }
                        let mut detail = format!(
                            "tray-updated {id} tip={tip}");
                        if t.2 { detail.push_str(" hidden=1"); }
                        if let Some(icon) = &t.3 {
                            detail.push_str(
                                &format!(" icon={icon}"));
                        }
                        if let Some(px) = &t.4 {
                            detail.push_str(
                                &format!(" px={px}"));
                        }
                        if let Some(tooltip) = &t.5 {
                            detail.push_str(&format!(
                                " tooltip={tooltip}"));
                        }
                        (true, self.render("shell verb=tray-update", &detail))
                    }
                    None => self.refuse(format!("stale-tray {id}")),
                }
            }
            ["tray-remove", id] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if self.tray.remove(*id).is_some() {
                    self.pending.retain(|(k, i)|
                        !((*k == "start" || *k == "tray"
                            || *k == "tray-context"
                            || *k == "tray-dblclick"
                            || *k == "tray-middleclick")
                          && i == id));
                    let detail = format!("tray-removed {id}");
                    (true, self.render("shell verb=tray-remove", &detail))
                } else {
                    self.refuse(format!("stale-tray {id}"))
                }
            }
            ["click", id] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                // Modal owner cannot take focus: redirect
                // intent + pressed truth to the modal.
                let target = match self.modal_target(id) {
                    Ok(t) => t,
                    Err(()) => return self.refuse(
                        "modal-cycle".into()),
                };
                let focus_id = target.as_deref().unwrap_or(id);
                let (group, surface) = {
                    let w = &self.wins[focus_id];
                    (w.group.clone(), w.surface)
                };
                // Task-button toggle (2026-12-24 classic
                // taskbar): click on the already-focused
                // top window (guest focused truth, not
                // minimized, no modal child taking the
                // click) queues the existing minimize
                // intent (guest kind 5) instead of a
                // redundant focus intent. Focused/min
                // truth stays guest-originated: nothing
                // flips here, guest applies minimize and
                // re-originates min=1 / focused truth,
                // pressed clears from that. Minimized
                // focused truth restores via chain below.
                if target.is_none() {
                    let w = &self.wins[*id];
                    if w.focused && w.kind == "top"
                        && !w.minimized
                    {
                        return match self
                            .queue_intent("minimize", id)
                        {
                            Ok(n) => {
                                let detail = format!(
                                    "click {id} \
                                     route=guest-minimize-toggle \
                                     group={group} \
                                     rail_surface={surface} \
                                     minimize-pending={n}");
                                (true, self.render(
                                    "shell verb=click",
                                    &detail))
                            }
                            Err(()) => self.refuse(
                                "intent-queue-full".into()),
                        };
                    }
                }
                // Minimized coupling: restore intents for
                // the minimized chain (target up through
                // owners, topmost first) before focus;
                // capacity checked whole, nothing queued
                // on refusal. Modal target already chosen.
                let mut restore_ids: Vec<String> = Vec::new();
                {
                    let mut cur = focus_id.to_string();
                    let mut seen: Vec<String> = Vec::new();
                    loop {
                        if seen.contains(&cur) { break; }
                        seen.push(cur.clone());
                        let Some(w) = self.wins.get(&cur)
                        else { break; };
                        if w.minimized {
                            restore_ids.push(cur.clone());
                        }
                        if w.kind == "top" { break; }
                        cur = w.owner.clone();
                    }
                    restore_ids.reverse();
                }
                let new_intents = restore_ids.iter()
                    .filter(|rid| !self.pending.iter()
                        .any(|(k, i)| *k == "restore"
                             && i == *rid))
                    .count()
                    + (!self.pending.iter().any(|(k, i)|
                        *k == "focus" && i == focus_id))
                      as usize;
                if self.pending.len() + new_intents
                    > SHELL_MAX_PENDING
                {
                    return self.refuse(
                        "intent-queue-full".into());
                }
                for rid in &restore_ids {
                    let _ = self.queue_intent("restore", rid);
                }
                match self.queue_intent("focus", focus_id) {
                    Ok(n) => {
                        let detail = match &target {
                            Some(m) => format!(
                                "click {id} \
                                 route=guest-focus-modal \
                                 modal={m} group={group} \
                                 rail_surface={surface} \
                                 focus-pending={n}"),
                            None => format!(
                                "click {id} route=guest-focus \
                                 group={group} \
                                 rail_surface={surface} \
                                 focus-pending={n}"),
                        };
                        let detail = if restore_ids.is_empty() {
                            detail
                        } else {
                            format!("{detail} restore=[{}]",
                                    restore_ids.join(","))
                        };
                        (true, self.render(
                            "shell verb=click", &detail))
                    }
                    Err(()) => self.refuse(
                        "intent-queue-full".into()),
                }
            }
            ["grab", id, state] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                let grab_flag = match *state {
                    "0" => false,
                    "1" => true,
                    _ => return self.refuse("bad-grab".into()),
                };
                if self.wins[*id].kind != "popup" {
                    return self.refuse("bad-grab".into());
                }
                self.wins.get_mut(*id).unwrap().grab =
                    grab_flag;
                let detail = format!(
                    "grab {id} grab={}", grab_flag as u32);
                (true, self.render("shell verb=grab", &detail))
            }
            ["dismiss", id] => {
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                if self.wins[*id].kind != "popup" {
                    return self.refuse("bad-dismiss".into());
                }
                if !self.wins[*id].grab {
                    return self.refuse("not-grabbed".into());
                }
                match self.queue_intent("dismiss", id) {
                    Ok(n) => {
                        let detail = format!(
                            "dismiss {id} \
                             route=guest-dismiss grab=1 \
                             dismiss-pending={n}");
                        (true, self.render(
                            "shell verb=dismiss", &detail))
                    }
                    Err(()) => self.refuse(
                        "intent-queue-full".into()),
                }
            }
            ["task-restore", id] | ["task-minimize", id]
            | ["task-maximize", id]
            | ["task-close", id] => {
                // Classic task-button menu (2026-12-24):
                // host-originated Minimize/Close intents,
                // dismiss shape. minimize|/restore| stay
                // guest-originated truth; the host never
                // fakes min state, it queues an intent
                // the guest agent applies and re-originates
                // as truth. Top windows only (owned/popup
                // have no task button): not-task-window.
                // Close under a modal child refuses
                // modal-open (dialog blocks owner close);
                // minimize already-minimized refuses
                // exact. Restore (kind 13) needs min or
                // max guest truth, else not-restorable;
                // click| coupling kind 4 stays click.
                let verb = f[0];
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                if self.wins[*id].kind != "top" {
                    return self.refuse(
                        format!("not-task-window {id}"));
                }
                if verb == "task-minimize"
                    && self.wins[*id].minimized
                {
                    return self.refuse(
                        format!("already-minimized {id}"));
                }
                if verb == "task-maximize"
                    && self.wins[*id].minimized
                {
                    return self.refuse(
                        format!("already-minimized {id}"));
                }
                if verb == "task-maximize"
                    && self.wins[*id].maximized
                {
                    return self.refuse(
                        format!("already-maximized {id}"));
                }
                if verb == "task-restore"
                    && !self.wins[*id].minimized
                    && !self.wins[*id].maximized
                {
                    return self.refuse(
                        format!("not-restorable {id}"));
                }
                if verb == "task-close" {
                    match self.modal_target(id) {
                        Ok(Some(m)) => return self.refuse(
                            format!("modal-open modal={m}")),
                        Err(()) => return self.refuse(
                            "modal-cycle".into()),
                        Ok(None) => {}
                    }
                }
                let (kind, route) = if verb == "task-restore" {
                    ("task-restore", "guest-restore")
                } else if verb == "task-minimize" {
                    ("minimize", "guest-minimize")
                } else if verb == "task-maximize" {
                    ("maximize", "guest-maximize")
                } else {
                    ("close", "guest-close")
                };
                match self.queue_intent(kind, id) {
                    Ok(n) => {
                        let detail = format!(
                            "{verb} {id} route={route} \
                             {kind}-pending={n}");
                        (true, self.render(
                            &format!("shell verb={verb}"),
                            &detail))
                    }
                    Err(()) => self.refuse(
                        "intent-queue-full".into()),
                }
            }
            ["focus", id] => {
                // Guest-originated focus flip (2026-12-25
                // weave): relevance plain -- seat ring
                // owns shared truth both faces paint
                // into, one taskbar; nested vsock
                // consumer already accepts focus|id
                // (guest-applied host click re-originates
                // it), but this seat refused it
                // unknown-record, so svc86 snapshot kept
                // painting the old window pressed.
                // Mirror nested _inner/apply_focus exact:
                // empty-id / field-too-long /
                // stale-window / already-focused (sole
                // focused, not minimized) refuse whole;
                // target sole focused, minimized clears
                // (restore if iconic), every other
                // focused flag clears, flashing stops on
                // foreground (bad-flashing invariant).
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                let foc: Vec<&String> = self.wins.iter()
                    .filter(|(_, w)| w.focused)
                    .map(|(i, _)| i).collect();
                if foc.len() == 1 && foc[0] == *id
                    && !self.wins[*id].minimized
                {
                    return self.refuse(
                        format!("already-focused {id}"));
                }
                for (i, w) in self.wins.iter_mut() {
                    w.focused = i == *id;
                    if i == *id {
                        w.minimized = false;
                        w.flashing = false;
                    }
                }
                let detail = format!("focus {id} focused=1");
                (true, self.render("shell verb=focus", &detail))
            }
            ["maximize", id] | ["unmaximize", id] => {
                // Guest-originated maximized flip
                // (2026-12-25 weave): relevance plain --
                // seat ring owns shared truth both faces
                // paint into, one taskbar; nested vsock
                // consumer already accepts maximize|id /
                // unmaximize|id (guest-applied task-
                // maximize/task-restore re-originates
                // it), but this seat refused it unknown-
                // record, so svc86 snapshot kept painting
                // max= truth from win-add only. Mirror
                // nested _inner exact refusal order:
                // empty-id / field-too-long /
                // stale-window / not-task-window, then
                // maximize: already-minimized before
                // already-maximized; unmaximize:
                // not-restorable. Refusals whole.
                let verb = f[0];
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                let w = &self.wins[*id];
                if w.kind != "top" {
                    return self.refuse(
                        format!("not-task-window {id}"));
                }
                if verb == "maximize" && w.minimized {
                    return self.refuse(
                        format!("already-minimized {id}"));
                }
                if verb == "maximize" && w.maximized {
                    return self.refuse(
                        format!("already-maximized {id}"));
                }
                if verb == "unmaximize" && !w.maximized {
                    return self.refuse(
                        format!("not-restorable {id}"));
                }
                let maximized = verb == "maximize";
                self.wins.get_mut(*id).unwrap().maximized =
                    maximized;
                let detail = format!(
                    "{verb} {id} max={}",
                    maximized as u32);
                (true, self.render(
                    &format!("shell verb={verb}"), &detail))
            }
            ["fullscreen", id] | ["unfullscreen", id] => {
                // Guest-originated fullscreen flip
                // (2026-12-25 weave): relevance plain --
                // seat ring owns shared window truth
                // both faces paint into, one
                // root/session/shell/profile; host
                // kind14/15 asked, but a guest window
                // going fullscreen itself never told
                // the host presenter. Mirror the
                // maximize arm exact refusal order:
                // empty-id / field-too-long /
                // stale-window / not-task-window, then
                // fullscreen already-minimized before
                // already-fullscreen; unfullscreen
                // not-fullscreen. Reply fs=1 / fs=0.
                let verb = f[0];
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                let w = &self.wins[*id];
                if w.kind != "top" {
                    return self.refuse(
                        format!("not-task-window {id}"));
                }
                if verb == "fullscreen" && w.minimized {
                    return self.refuse(
                        format!("already-minimized {id}"));
                }
                if verb == "fullscreen" && w.fullscreen {
                    return self.refuse(
                        format!("already-fullscreen {id}"));
                }
                if verb == "unfullscreen" && !w.fullscreen {
                    return self.refuse(
                        format!("not-fullscreen {id}"));
                }
                let fullscreen = verb == "fullscreen";
                self.wins.get_mut(*id).unwrap().fullscreen =
                    fullscreen;
                let detail = format!(
                    "{verb} {id} fs={}",
                    fullscreen as u32);
                (true, self.render(
                    &format!("shell verb={verb}"), &detail))
            }
            ["minimize", id] | ["restore", id] => {
                let verb = f[0];
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if !self.wins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-window {id}"));
                }
                let minimized = verb == "minimize";
                let w = self.wins.get_mut(*id).unwrap();
                w.minimized = minimized;
                // Minimized is never fullscreen (win
                // fs:1 rule exact): minimize clears fs.
                if minimized { w.fullscreen = false; }
                // Coupling count: owned/popup descendants
                // hidden (minimize) or shown (restore)
                // with this owner, modal chain included.
                let coupled = self.coupled_count(id);
                let detail = format!(
                    "{verb} {id} min={} coupled={coupled}",
                    minimized as u32);
                (true, self.render(
                    &format!("shell verb={verb}"), &detail))
            }
            ["toast-add", id, owner, title] => {
                // Toast truth (2026-12-24 guest toast
                // origination): exact host grammar,
                // mirror guest C + plasma parse.
                let slug = id.strip_prefix("toast:")
                    .unwrap_or("");
                let id_bad = id.len() > SHELL_MAX_ID
                    || slug.is_empty()
                    || !matches!(slug.chars().next(),
                        Some(c) if c.is_ascii_lowercase()
                            || c.is_ascii_digit())
                    || !slug.chars().all(|c|
                        c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    return self.refuse(
                        format!("bad-toast {id}"));
                }
                let shape_bad = owner.len()
                        > SHELL_MAX_ID
                    || !((owner.len() > 6
                          && owner.starts_with("linux:"))
                         || (owner.len() > 5
                             && owner.starts_with(
                                 "hwnd:")))
                    || title.is_empty()
                    || title.len() > SHELL_MAX_TITLE
                    || title.starts_with(' ')
                    || title.ends_with(' ')
                    || title.bytes().any(|b|
                        !(32..=126).contains(&b));
                if shape_bad {
                    return self.refuse(
                        format!("bad-toast {id}"));
                }
                let at = self.toasts.iter()
                    .position(|(t, _, _)| t == id);
                if at.is_none()
                    && self.toasts.len()
                        >= SHELL_MAX_TOASTS {
                    return self.refuse(
                        "too-many-toasts".into());
                }
                let owner_top = self.wins.get(*owner)
                    .map(|w| w.kind == "top")
                    .unwrap_or(false);
                if !owner_top {
                    return self.refuse(format!(
                        "bad-toast-owner {owner}"));
                }
                let updated = at.is_some();
                match at {
                    Some(i) => {
                        self.toasts[i].1 =
                            owner.to_string();
                        self.toasts[i].2 =
                            title.to_string();
                    }
                    None => self.toasts.push((
                        id.to_string(),
                        owner.to_string(),
                        title.to_string())),
                }
                let detail = format!(
                    "{} {id} owner={owner} toasts={}",
                    if updated { "toast-updated" }
                    else { "toast-added" },
                    self.toasts.len());
                (true, self.render(
                    "shell verb=toast-add", &detail))
            }
            ["toast-remove", id] => {
                let slug = id.strip_prefix("toast:")
                    .unwrap_or("");
                let id_bad = id.len() > SHELL_MAX_ID
                    || slug.is_empty()
                    || !matches!(slug.chars().next(),
                        Some(c) if c.is_ascii_lowercase()
                            || c.is_ascii_digit())
                    || !slug.chars().all(|c|
                        c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    return self.refuse(
                        format!("bad-toast {id}"));
                }
                match self.toasts.iter()
                    .position(|(t, _, _)| t == id) {
                    Some(i) => {
                        self.toasts.remove(i);
                        let detail = format!(
                            "toast-removed {id} \
                             toasts={}",
                            self.toasts.len());
                        (true, self.render(
                            "shell verb=toast-remove",
                            &detail))
                    }
                    None => self.refuse(
                        format!("stale-toast {id}")),
                }
            }

            ["jump-add", app, section, order, _, _]
            | ["jump-remove", app, section, order]
            | ["jump", app, section, order] => {
                // Jump List truth + jump intent
                // (2026-12-24): guest-originated per-app
                // pinned/recent/custom/task destinations, key
                // (app,section,order 0..15), cap 64,
                // re-add updates in place; host jump|
                // queues kind 16 only when the key is
                // current seat truth, target never
                // crosses back from the host.
                let verb = f[0];

                let mut chars = app.chars();
                let app_bad = app.len() > 64
                    || matches!(*app, "tray:start"
                        | "tray:identity" | "tray:profile")
                    || !matches!(chars.next(),
                        Some(c) if c.is_ascii_lowercase()
                            || c.is_ascii_digit())
                    || !chars.all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                let order_v: Option<u32> =
                    if !order.is_empty()
                        && order.bytes()
                            .all(|b| b.is_ascii_digit())
                        && !(order.len() > 1
                             && order.starts_with('0')) {
                        order.parse().ok()
                            .filter(|v| *v < 16)
                    } else { None };
                if app_bad
                    || !matches!(*section,
                        "pinned" | "recent" | "custom" | "task")
                    || order_v.is_none() {
                    return self.refuse(format!("bad-jump {app} {section} {order}"));
                }
                let order_v = order_v.unwrap();
                let at = self.jumps.iter().position(
                    |(a, s, o, _, _)| a == app
                        && s == section && *o == order_v);
                if verb == "jump" {
                    if at.is_none() {
                        return self.refuse(format!("stale-jump {app} {section} {order_v}"));
                    }
                    let key = format!(
                        "{app}:{section}:{order_v}");
                    match self.queue_intent("jump", &key) { Ok(n) => { let detail = format!("jump {key} route=guest-jump pending={n}"); (true, self.render("shell verb=jump", &detail)) } Err(()) => self.refuse("intent-queue-full".into()), }
                } else if verb == "jump-remove" {
                    match at {
                        Some(i) => {
                            self.jumps.remove(i);
                            let key = format!(
                                "{app}:{section}:{order_v}");
                            self.pending.retain(
                                |(k, id)| !(*k == "jump"
                                    && *id == key));
                            let detail = format!(
                                "jump-removed {app} {section} {order_v} jumps={}",
                                self.jumps.len());
                            (true, self.render(
                    &format!("shell verb={verb}"), &detail))
                        }
                        None => {
                            return self.refuse(format!("stale-jump {app} {section} {order_v}"));
                        }
                    }
                } else {
                    let (label, target) = (f[4], f[5]);
                    let shape_bad = label.is_empty()
                        || label.len() > 128
                        || label.starts_with(' ')
                        || label.ends_with(' ')
                        || label.bytes().any(|b|
                            !(32..=126).contains(&b))
                        || target.is_empty()
                        || target.len() > 256
                        || target.starts_with(' ')
                        || target.ends_with(' ')
                        || target.bytes().any(|b|
                            !(32..=126).contains(&b));
                    if shape_bad {
                        return self.refuse(format!("bad-jump {app} {section} {order_v}"));
                    }
                    if at.is_none()
                        && self.jumps.len() >= SHELL_MAX_JUMPS {
                        return self.refuse("too-many-jumps".into());
                    }
                    let updated = at.is_some();
                    match at {
                        Some(i) => {
                            self.jumps[i].3 =
                                label.to_string();
                            self.jumps[i].4 =
                                target.to_string();
                        }
                        None => self.jumps.push((
                            app.to_string(),
                            section.to_string(), order_v,
                            label.to_string(),
                            target.to_string())),
                    }
                    let detail = format!(
                        "{} {app} {section} {order_v} jumps={}",
                        if updated { "jump-updated" }
                        else { "jump-added" },
                        self.jumps.len());
                    (true, self.render(
                    &format!("shell verb={verb}"), &detail))
                }
            }
            ["pin-add", id, _]
            | ["pin-update", id, _]
            | ["pin-remove", id]
            | ["pin", id] | ["unpin", id] => {
                // Pinned truth + pin/unpin intents
                // (2026-12-24, header): guest truth
                // verbs mutate pins, host intent verbs
                // only queue. App id catalog grammar,
                // markers never, order canonical
                // 0..63 unique exact.
                let verb = f[0];
                if let Some(r) = id_ok(id) {
                    return self.refuse(r.into());
                }
                if matches!(*id, "tray:start"
                            | "tray:identity"
                            | "tray:profile") {
                    return self.refuse(
                        format!("marker-app {id}"));
                }
                let mut chars = id.chars();
                let id_bad = !matches!(chars.next(),
                        Some(c) if c.is_ascii_lowercase()
                                   || c.is_ascii_digit())
                    || !chars.all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    return self.refuse(
                        format!("bad-app-id {id}"));
                }
                if verb == "pin" || verb == "unpin" {
                    if verb == "pin"
                        && self.pins.contains_key(*id) {
                        return self.refuse(format!(
                            "already-pinned {id}"));
                    }
                    if verb == "unpin"
                        && !self.pins.contains_key(*id) {
                        return self.refuse(format!(
                            "not-pinned {id}"));
                    }
                    let kind: &'static str =
                        if verb == "pin" { "pin" }
                        else { "unpin" };
                    return match self
                        .queue_intent(kind, id) {
                        Ok(n) => {
                            let detail = format!(
                                "{verb} {id} \
                                 route=guest-{verb} \
                                 pending={n}");
                            (true, self.render(
                                &format!(
                                    "shell verb={verb}"),
                                &detail))
                        }
                        Err(()) => self.refuse(
                            "intent-queue-full".into()),
                    };
                }
                if verb == "pin-remove" {
                    if self.pins.remove(*id).is_some() {
                        self.pending.retain(|(k, i)|
                            !(*k == "unpin" && i == id));
                        let detail = format!(
                            "pin-removed {id} pins={}",
                            self.pins.len());
                        return (true, self.render(
                            "shell verb=pin-remove",
                            &detail));
                    }
                    return self.refuse(
                        format!("stale-pin {id}"));
                }
                let order_s = f[2];
                let order: u32 = if !order_s.is_empty()
                    && order_s.bytes()
                        .all(|b| b.is_ascii_digit())
                    && !(order_s.len() > 1
                         && order_s.starts_with('0'))
                {
                    match order_s.parse() {
                        Ok(v) if v < SHELL_MAX_PINS as u32
                            => v,
                        _ => return self.refuse(
                            "bad-pin-order".into()),
                    }
                } else {
                    return self.refuse(
                        "bad-pin-order".into());
                };
                if verb == "pin-add"
                    && self.pins.contains_key(*id) {
                    return self.refuse(
                        format!("duplicate-pin {id}"));
                }
                if verb == "pin-update"
                    && !self.pins.contains_key(*id) {
                    return self.refuse(
                        format!("stale-pin {id}"));
                }
                if self.pins.iter().any(|(k, o)|
                        k != id && *o == order) {
                    return self.refuse(format!(
                        "duplicate-pin-order {order}"));
                }
                if verb == "pin-add"
                    && self.pins.len() >= SHELL_MAX_PINS {
                    return self.refuse(
                        "too-many-pins".into());
                }
                self.pins.insert(id.to_string(), order);
                if verb == "pin-add" {
                    self.pending.retain(|(k, i)|
                        !(*k == "pin" && i == id));
                }
                let detail = format!(
                    "{} {id} order={order} pins={}",
                    if verb == "pin-add" {
                        "pin-added"
                    } else { "pin-updated" },
                    self.pins.len());
                (true, self.render(
                    &format!("shell verb={verb}"), &detail))
            }
            ["launch", id, side] => {
                // Start right-click choose-side
                // (2026-12-24): host Start menu Open in
                // guest crosses the seat as launch|<id>|
                // guest, queued pending kind launch
                // (guest kind 11), dedup exact. Only the
                // guest side crosses: host choice stays
                // host (sink seat|none), a host/local/
                // auto side field here refuses
                // bad-launch-side whole. App id is svc88
                // catalog grammar capped at the seat id
                // bound; markers are session truth, not
                // apps. Catalog/side-availability/guest-
                // awake truth is the host sink's (catalog
                // truth rides svc86 app| records since
                // 2026-12-25, but no stale check or purge
                // source here yet -- labelled exact);
                // guest apply fails closed with no real
                // launcher truth, never a faked launch.
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if matches!(*id, "tray:start"
                            | "tray:identity"
                            | "tray:profile") {
                    return self.refuse(
                        format!("marker-app {id}"));
                }
                let mut chars = id.chars();
                let id_bad = !matches!(chars.next(),
                        Some(c) if c.is_ascii_lowercase()
                                   || c.is_ascii_digit())
                    || !chars.all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    return self.refuse(
                        format!("bad-app-id {id}"));
                }
                if *side != "guest" {
                    return self.refuse(
                        format!("bad-launch-side {side}"));
                }
                match self.queue_intent("launch", id) {
                    Ok(n) => {
                        let detail = format!(
                            "launch {id} side=guest \
                             route=guest-launch pending={n}");
                        (true, self.render(
                            "shell verb=launch", &detail))
                    }
                    Err(()) => self.refuse(
                        "intent-queue-full".into()),
                }
            }
            ["tray-click", id] | ["tray-context", id]
            | ["tray-dblclick", id]
            | ["tray-middleclick", id] => {
                // tray-context = right-click (2026-12-24):
                // distinct pending kind so left+right on
                // one icon both queue; guest kind 8.
                // tray-dblclick = double-click, guest
                // kind 9 WM_LBUTTONDBLCLK, distinct so
                // click+context+dblclick all queue.
                // tray-middleclick = middle-click, guest
                // kind 10 WM_MBUTTONUP, fourth distinct.
                // tray:start context/dblclick/middleclick
                // refuses
                // marker: Start is host menu truth,
                // not a guest tray callback.
                let verb = f[0];
                if let Some(r) = id_ok(id) { return self.refuse(r.into()); }
                if *id == "tray:identity"
                    || *id == "tray:profile"
                    || ((verb == "tray-context"
                         || verb == "tray-dblclick"
                         || verb == "tray-middleclick")
                        && *id == "tray:start") {
                    // Session markers are truth, not icons.
                    self.refuse(format!("marker-tray {id}"))
                } else if self.tray.contains_key(*id) {
                    // Non-start icon click queues a tray
                    // intent (guest kind 7) the guest agent
                    // drains; before this it was accepted
                    // and silently dropped.
                    let queued = if *id == "tray:start" {
                        self.queue_intent("start", id)
                    } else if verb == "tray-context" {
                        self.queue_intent("tray-context", id)
                    } else if verb == "tray-dblclick" {
                        self.queue_intent("tray-dblclick", id)
                    } else if verb == "tray-middleclick" {
                        self.queue_intent("tray-middleclick", id)
                    } else {
                        self.queue_intent("tray", id)
                    };
                    match queued {
                        Ok(n) => {
                            let mut detail = format!(
                                "{verb} {id} route=guest-tray \
                                 pending={n}");
                            if *id != "tray:start" {
                                if let Some((h, _, _, _)) =
                                    self.tray[*id].1 {
                                    detail.push_str(&format!(
                                        " owner=hwnd:{h}"));
                                }
                            }
                            (true, self.render(
                                &format!("shell verb={verb}"),
                                &detail))
                        }
                        Err(()) => self.refuse(
                            "intent-queue-full".into()),
                    }
                } else {
                    self.refuse(format!("stale-tray {id}"))
                }
            }
            ["task-order", ..] => {
                // Drag-reorder order (2026-12-25 weave):
                // host task-order|top-id[|top-id...] full
                // painted order crosses env|host (sink
                // task-reorder expansion; previously this
                // seat refused unknown-record and
                // sink_to_seat dropped the line seat|none,
                // so the guest taskbar face never consumed
                // the order both faces paint -- nested
                // vsock intent arm already carried it).
                // Grammar mirrors nested intent arm /
                // plasma parse_state exact: 1..128 ids,
                // no duplicates, linux:/hwnd: prefixed,
                // clean fields, at least one hwnd: id,
                // else bad-task-order whole. Every hwnd:
                // id must be a current top window
                // (stale-window / not-task-window, task
                // arm names); linux: ids are host-owned
                // paint positions kept for relative order
                // only, never applied guest-side. Queues
                // kind task-order, id the joined order; a
                // newer drag replaces a pending order in
                // place (latest wins, nested precedent),
                // win-remove drops a pending order naming
                // the closed window whole.
                let ids = &f[1..];
                let mut seen: Vec<&str> = Vec::new();
                let mut bad = ids.is_empty()
                    || ids.len() > SHELL_MAX_WINS
                    || !ids.iter().any(|x|
                        x.starts_with("hwnd:"));
                for x in ids {
                    if x.len() > SHELL_MAX_ID
                        || x.trim() != *x
                        || !(x.starts_with("linux:")
                             || x.starts_with("hwnd:"))
                        || seen.contains(x)
                    {
                        bad = true;
                    }
                    seen.push(x);
                }
                if bad {
                    return self.refuse(
                        "bad-task-order".into());
                }
                for x in ids {
                    if !x.starts_with("hwnd:") {
                        continue;
                    }
                    match self.wins.get(*x) {
                        None => return self.refuse(
                            format!("stale-window {x}")),
                        Some(w) if w.kind != "top" =>
                            return self.refuse(format!(
                                "not-task-window {x}")),
                        Some(_) => {}
                    }
                }
                let joined = ids.join("|");
                let n = if let Some(slot) = self.pending
                    .iter_mut()
                    .find(|(k, _)| *k == "task-order")
                {
                    slot.1 = joined.clone();
                    self.pending.len()
                } else {
                    match self.queue_intent(
                        "task-order", &joined)
                    {
                        Ok(n) => n,
                        Err(()) => return self.refuse(
                            "intent-queue-full".into()),
                    }
                };
                let detail = format!(
                    "task-order {joined} \
                     route=guest-task-order \
                     task-order-pending={n}");
                (true, self.render(
                    "shell verb=task-order", &detail))
            }
            ["app", ..] | ["app-remove", ..] => {
                // Unified catalog origination
                // (2026-12-25 weave): relevance plain --
                // seat ring owns shared truth both sides
                // paint into; the guest Start Menu app
                // table must originate over the seat or
                // host Start paints a presenter-injected
                // list the guest never said (nested vsock
                // consumer already carried app| truth,
                // this seat refused unknown-record).
                // Grammar/refusal order mirror nested
                // _app / app-catalog catalog.py exact:
                // shape, id slug capped at seat id bound,
                // icon sha '-' or 64 lower hex, sides
                // exactly guest (bad-sides), preferred
                // guest (preferred-not-in-sides), clean
                // name/icon-ref/profile-ref/save-ref,
                // cap 512 (too-many-apps). Re-add
                // updates in place keeping paint
                // position; app-remove stale refuses
                // stale-app; app-remove cascades assocs
                // naming it (assoc arm below, nested
                // exact) so seat truth stays paintable.
                // Membrane, established=false.
                let app_id_ok = |id: &str| -> bool {
                    let mut chars = id.chars();
                    id.len() <= SHELL_MAX_ID
                        && matches!(chars.next(),
                            Some(c) if c.is_ascii_lowercase()
                                || c.is_ascii_digit())
                        && chars.all(|c|
                            c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, '.' | '_' | '-'))
                };
                if f[0] == "app-remove" {
                    if f.len() != 2 {
                        return self.refuse(format!(
                            "unknown-record {rec}"));
                    }
                    let id = f[1];
                    if !app_id_ok(id) {
                        return self.refuse(format!(
                            "bad-id {id}"));
                    }
                    match self.apps.iter().position(
                        |(a, ..)| a == id) {
                        Some(i) => {
                            self.apps.remove(i);
                            self.assocs.retain(
                                |(a, ..)| a != id);
                            let detail = format!(
                                "app-removed {id} apps={}",
                                self.apps.len());
                            (true, self.render(
                                "shell verb=app-remove",
                                &detail))
                        }
                        None => self.refuse(format!(
                            "stale-app {id}")),
                    }
                } else {
                    if f.len() != 10
                        || !matches!(f[9], "0" | "1") {
                        return self.refuse(
                            "bad-app-record".into());
                    }
                    let (id, name, icon, sha, sides,
                         preferred, profile, save, start) =
                        (f[1], f[2], f[3], f[4], f[5],
                         f[6], f[7], f[8], f[9]);
                    if !app_id_ok(id) {
                        return self.refuse(format!(
                            "bad-id {id}"));
                    }
                    if sha != "-"
                        && !(sha.len() == 64
                            && sha.bytes().all(|b|
                                b.is_ascii_digit()
                                || (b'a'..=b'f')
                                    .contains(&b))) {
                        return self.refuse(
                            "bad-icon-sha256".into());
                    }
                    if sides != "guest" {
                        return self.refuse(
                            "bad-sides".into());
                    }
                    if preferred != "guest" {
                        return self.refuse(
                            "preferred-not-in-sides"
                                .into());
                    }
                    for (value, what) in [
                        (name, "name"),
                        (icon, "icon-ref"),
                        (profile, "profile-ref"),
                        (save, "save-ref"),
                    ] {
                        if value.is_empty()
                            || value.len() > 256
                            || value.trim() != value {
                            return self.refuse(format!(
                                "bad-{what}"));
                        }
                    }
                    let at = self.apps.iter().position(
                        |(a, ..)| a == id);
                    if at.is_none()
                        && self.apps.len()
                            >= SHELL_MAX_APPS {
                        return self.refuse(
                            "too-many-apps".into());
                    }
                    let entry = (
                        id.to_string(), name.to_string(),
                        icon.to_string(), sha.to_string(),
                        profile.to_string(),
                        save.to_string(), start == "1");
                    let updated = at.is_some();
                    match at {
                        Some(i) => self.apps[i] = entry,
                        None => self.apps.push(entry),
                    }
                    let detail = format!(
                        "{} {id} apps={}",
                        if updated { "app-updated" }
                        else { "app-added" },
                        self.apps.len());
                    (true, self.render(
                        "shell verb=app", &detail))
                }
            }
            ["assoc", ..] | ["assoc-remove", ..] => {
                // Assoc origination (2026-12-25 weave):
                // relevance plain -- seat ring owns
                // shared truth both sides paint into;
                // guest file-association truth must
                // originate over the seat or host
                // double-click resolves a presenter-
                // injected list the guest never said
                // (nested vsock consumer already carried
                // assoc| truth, this seat refused
                // unknown-record). Grammar/refusal order
                // mirror nested _assoc / publish_bridge
                // parse_assoc_line exact: remove shape
                // (unknown-record), bad-id, ext
                // (bad-assoc-record), stale-assoc; add
                // shape/ext/priority canonical/enabled/
                // mime (bad-assoc-record), bad-id,
                // enabled naming no guest catalog app
                // (stale-app, paint stays paintable;
                // disabled may name none), cap 512
                // (too-many-assocs). Re-add updates in
                // place keeping paint position.
                // Membrane, established=false.
                let id_ok = |id: &str| -> bool {
                    let mut chars = id.chars();
                    id.len() <= SHELL_MAX_ID
                        && matches!(chars.next(),
                            Some(c) if c.is_ascii_lowercase()
                                || c.is_ascii_digit())
                        && chars.all(|c|
                            c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, '.' | '_' | '-'))
                };
                let ext_ok = |e: &str| -> bool {
                    let mut chars = e.chars();
                    (1..=32).contains(&e.len())
                        && matches!(chars.next(),
                            Some(c) if c.is_ascii_lowercase()
                                || c.is_ascii_digit())
                        && chars.all(|c|
                            c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, '.' | '_' | '+'
                                        | '-'))
                };
                if f[0] == "assoc-remove" {
                    if f.len() != 3 {
                        return self.refuse(format!(
                            "unknown-record {rec}"));
                    }
                    let (id, ext) = (f[1], f[2]);
                    if !id_ok(id) {
                        return self.refuse(format!(
                            "bad-id {id}"));
                    }
                    if !ext_ok(ext) {
                        return self.refuse(
                            "bad-assoc-record".into());
                    }
                    match self.assocs.iter().position(
                        |(a, e, ..)| a == id && e == ext) {
                        Some(i) => {
                            self.assocs.remove(i);
                            let detail = format!(
                                "assoc-removed {id} {ext} \
                                 assocs={}",
                                self.assocs.len());
                            (true, self.render(
                                "shell verb=assoc-remove",
                                &detail))
                        }
                        None => self.refuse(format!(
                            "stale-assoc {id} {ext}")),
                    }
                } else {
                    if f.len() != 6 {
                        return self.refuse(
                            "bad-assoc-record".into());
                    }
                    let (id, ext, prio, enabled, mime) =
                        (f[1], f[2], f[3], f[4], f[5]);
                    let digits = prio.strip_prefix('-')
                        .unwrap_or(prio);
                    let mime_ok = {
                        let parts: Vec<&str> =
                            mime.split('/').collect();
                        parts.len() == 2 && parts.iter()
                            .all(|part| {
                                let mut chars =
                                    part.chars();
                                matches!(chars.next(),
                                    Some(c) if c
                                        .is_ascii_lowercase()
                                        || c.is_ascii_digit())
                                    && chars.all(|c| c
                                        .is_ascii_lowercase()
                                        || c.is_ascii_digit()
                                        || matches!(c, '.'
                                            | '+' | '-'))
                            })
                    };
                    if !ext_ok(ext)
                        || digits.is_empty()
                        || digits.len() > 10
                        || !digits.bytes().all(
                            |b| b.is_ascii_digit())
                        || (digits.len() > 1
                            && digits.starts_with('0'))
                        || prio == "-0"
                        || !matches!(enabled, "0" | "1")
                        || !mime_ok {
                        return self.refuse(
                            "bad-assoc-record".into());
                    }
                    if !id_ok(id) {
                        return self.refuse(format!(
                            "bad-id {id}"));
                    }
                    if enabled == "1"
                        && !self.apps.iter().any(
                            |(a, ..)| a == id) {
                        return self.refuse(format!(
                            "stale-app {id}"));
                    }
                    let at = self.assocs.iter().position(
                        |(a, e, ..)| a == id && e == ext);
                    if at.is_none()
                        && self.assocs.len()
                            >= SHELL_MAX_ASSOCS {
                        return self.refuse(
                            "too-many-assocs".into());
                    }
                    let entry = (id.to_string(),
                        ext.to_string(), prio.to_string(),
                        enabled == "1", mime.to_string());
                    let updated = at.is_some();
                    match at {
                        Some(i) => self.assocs[i] = entry,
                        None => self.assocs.push(entry),
                    }
                    let detail = format!(
                        "{} {id} {ext} assocs={}",
                        if updated { "assoc-updated" }
                        else { "assoc-added" },
                        self.assocs.len());
                    (true, self.render(
                        "shell verb=assoc", &detail))
                }
            }
            _ => self.refuse(format!("unknown-record {rec}")),
        }
    }
}

pub fn answer_shell_with_state(
    st: &mut ShellState, payload: &[u8],
) -> (i32, Vec<u8>) {
    if payload.len() < 5 || payload.len() > SHELL_MAX
        || u32::from_le_bytes(payload[..4].try_into().unwrap())
            != SHELL_VERSION
        || !payload[4..].iter().all(|b| (0x20..=0x7e).contains(b))
    { return (STATUS_INVALID_PARAMETER, Vec::new()); }
    // Printable ASCII checked above, so UTF-8 cannot fail.
    let rec = std::str::from_utf8(&payload[4..]).unwrap();
    let (accepted, text) = st.apply(rec);
    let mut o = Vec::with_capacity(SHELL_HDR_SIZE + text.len());
    for v in [SHELL_VERSION, accepted as u32,
              st.wins.len() as u32, st.tray.len() as u32,
              0, text.len() as u32]
    { o.extend_from_slice(&v.to_le_bytes()); }
    o.extend_from_slice(text.as_bytes());
    (STATUS_OK, o)
}
pub fn answer_shell(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_shell_with_state(&mut ShellState::default(), payload)
}

/// One-user session binding (2026-12-23): relevance plain --
/// the seat ring owns shared truth both sides paint into;
/// one root/session/shell/profile means guest shell records
/// must belong to the one svc82-armed user session or be
/// refused whole, no session-0 fallback, no second user
/// painting into the bar. The guest shell agent originates
/// tray:identity (sid=<SID> session=<n>) + tray:profile
/// markers in svc86 state; this check binds them to the
/// svc82-armed record (session + user + expected SID +
/// profile carried on the arm). Any mismatch, missing or
/// malformed marker, incomplete armed record, or unarmed
/// session refuses whole with the exact reason -- the
/// presenter/bar must render nothing guest-side on Err.
/// Membrane: a passing binding proves the records match
/// the armed record in this container only; it is NOT an
/// established real guest session (svc86 established stays
/// false always, never faked from recorded/stub truth).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundShellSession {
    pub user: String,
    pub sid: String,
    pub session: u32,
    pub profile: String,
    /// Always false in the membrane.
    pub established: bool,
}
pub fn shell_session_binding(
    logon: &LogonArmState, shell: &ShellState,
) -> Result<BoundShellSession, String> {
    let refuse = |r: &str| Err(format!("session-binding refused: {r}"));
    let (Some(session), Some(user)) =
        (logon.arm.armed_session, logon.arm.armed_user.clone())
    else { return refuse("unarmed-session") };
    let (Some(armed_sid), Some(armed_profile)) =
        (logon.arm.armed_sid.clone(), logon.arm.armed_profile.clone())
    else { return refuse("armed-record-incomplete") };
    let Some((tip, _, _, _, _, _)) = shell.tray.get("tray:identity") else {
        return refuse("missing-identity-marker");
    };
    let parsed = tip.strip_prefix("sid=").and_then(|rest| {
        let (sid, sess) = rest.split_once(" session=")?;
        if !nk_logon::valid_sid(sid) || sess.is_empty()
            || !sess.bytes().all(|b| b.is_ascii_digit())
            || (sess.len() > 1 && sess.starts_with('0'))
        { return None; }
        Some((sid.to_string(), sess.parse::<u32>().ok()?))
    });
    let Some((sid, marker_session)) = parsed else {
        return refuse("malformed-identity-marker");
    };
    if sid != armed_sid { return refuse("sid-mismatch"); }
    if marker_session != session { return refuse("session-mismatch"); }
    let Some((profile, _, _, _, _, _)) = shell.tray.get("tray:profile") else {
        return refuse("missing-profile-marker");
    };
    if !nk_logon::valid_profile(profile) {
        return refuse("malformed-profile-marker");
    }
    if *profile != armed_profile { return refuse("profile-mismatch"); }
    Ok(BoundShellSession {
        user, sid, session, profile: profile.clone(),
        established: false,
    })
}
/// Frame/input ring (2026-12-23): relevance plain -- the
/// seat ring owns shared truth both sides paint into;
/// identity/session/focus/taskbar sync + clipboard are
/// wired, so guest native windows next need frames copied
/// to the host presenter and host input routed back to
/// the focused guest window, both bound to the one
/// svc82-armed session, or guest windows cannot paint or
/// take input in the host Olive shell. svc87 is the next
/// free seat id after svc86. It glues the existing pieces
/// as-is: svc72 surface identity (hwnd + rail surface),
/// svc73 seq/doorbell shape (monotonic seq, stale refused),
/// svc74 InputEvent validation, svc78 BGRA8 frame shape,
/// svc86 window/focus truth, shell_session_binding gate.
/// No donor code lifted, nothing rewritten/snipped.
///
/// Wire: common header version u32=1, verb u32, session
/// u32, sid_len u32, sid bytes; then verb body.
/// Verb 1 frame (guest->host): hwnd u64, seq u64, x/y i32,
/// w/h u32, format u32 (1 BGRA8, 2 RGBA8), stride u32
/// (= w*4 exact), dirty_count u32, payload_kind u32
/// (1 inline pixels, 2 IVSHMEM-shaped descriptor:
/// buffer_id/offset/len u64 each, pixel bytes still ride
/// the container payload as the shared-buffer contents --
/// labelled exact, no real IVSHMEM, no GPU), checksum
/// u32 FNV-1a32 of pixel bytes, reserved u32=0, dirty
/// rects (x/y/w/h, 16B each), pixel bytes w*h*4 exact.
/// Verb 2 input (host->guest): hwnd u64, seq u64, kind/
/// x/y/code/flags (svc74 shape), reserved u32=0; queued
/// only for the focused bound window. Verb 3 poll-input:
/// guest drains queued input records. Verb 4 snapshot:
/// presenter surfaces + queue counts. Verb 5 pull-pixels
/// (2026-12-23, dwm_top pixel paint seam): hwnd u64, seq
/// u64, expected checksum u32, reserved u32=0; reply is
/// the 24-byte header + render text + the deposited
/// pixel bytes exact (bounded FRAME_MAX_PIXEL_BYTES),
/// only when seq/checksum equal the surface record exact
/// (drift/unknown refuse whole, no fake/zero pixels).
/// Native-size chunked transport (2026-12-25 weave):
/// no real IVSHMEM host/guest surface exists in tree
/// (descriptor shape only, pixels still rode the
/// container payload), so native frames cross the
/// existing seat wire in bounded chunks, clipboard
/// stream-begin/chunk/finish shape glued as-is.
/// Verb 6 frame-begin: hwnd/seq u64, x/y i32, w/h,
/// format, stride=w*4 (u32 each), pixel_bytes u64
/// (=w*h*4 exact, <=FRAME_NATIVE_MAX_PIXEL_BYTES,
/// dims <=FRAME_NATIVE_MAX_DIM), checksum u32 FNV of
/// full pixel bytes, reserved u32=0; full-frame dirty
/// implied. Verb 7 frame-chunk: hwnd/seq/offset u64 +
/// 1..=FRAME_CHUNK_MAX pixel bytes, sequential offset
/// only; mismatch/overflow refuses + discards staging,
/// last good surface kept. Verb 8 frame-finish:
/// hwnd/seq u64; complete+checksum exact or torn-frame
/// + staging discarded; seq stale/duplicate rules exact
/// as verb 1, surface replaced only at finish. Verb 9
/// frame-abort: hwnd/seq u64, discards matching
/// staging. Verb 10 pull-chunk: hwnd/seq u64, checksum
/// u32, reserved u32=0, offset u64, len u32
/// (1..=FRAME_CHUNK_MAX), reserved u32=0; reply tail =
/// that slice exact, drift/unknown/out-of-range refuse
/// whole empty tail. Verb 5 on a native surface past
/// the inline cap refuses frame-too-large-for-pull.
/// One staging per hwnd; a new begin supersedes it.
/// Cursor shape (2026-12-25 weave): verb 11 cursor
/// (guest->host): hwnd/seq u64, shape u32, flags/
/// reserved/reserved u32=0 (32B body). Shape codes are
/// the standard IDC_* set only (0 hidden, 1 default/
/// IDC_ARROW .. 14 help/IDC_HELP; cursor_shape_name);
/// unknown/custom shape refuses whole
/// unknown-cursor-shape, never guessed/defaulted
/// seat-side. Known svc86 window only (hover shape is
/// not focus truth, so no focused gate); seq stale/
/// duplicate rules exact as input. Snapshot renders
/// `cursor hwnd= seq= shape= name=` lines for windows
/// still in svc86 truth (closed window purged at
/// snapshot = reset); an accepted kind=5 mouse-leave
/// input clears that hwnd's cursor (leave reset).
/// Presenters apply the name (Wayland cursor-shape /
/// pixel-file header) and reset default on leave/
/// close/focus-loss locally.
/// Key release-all (2026-12-25 weave): input kind 6
/// (x/y/code/flags pinned 0) is the keyboard focus-loss
/// reset mirror of mouse-leave/cursor reset: host
/// wl_keyboard leave queued nothing, so a key held
/// through focus loss stayed down in the guest forever
/// (SendInput state is global). Seat tracks pressed
/// VKs per hwnd from accepted kind=4 down/up (extended
/// bit kept); snapshot renders `keys-down hwnd=
/// count= codes=` (sorted, `e` suffix = extended) for
/// live windows with keys held, closed purged at
/// snapshot. Kind 6 queues like any input (seq truth
/// exact) and clears that hwnd's pressed set; it and a
/// kind=4 up for a seat-tracked pressed key are exempt
/// from the focused gate (known window only, like the
/// cursor verb) -- focus already left, that is the
/// point. Guest agent releases every pressed VK via
/// SendInput KEYUP, never foregrounds. Host faces:
/// window-host kbd leave queues kind 6 when keys held,
/// kbd enter syncs held keys down; bridge frame-key
/// kind=6 records route; dwm_top RT_FRAME_KEY=
/// release-all emits one.
/// Button release-all (2026-12-25 weave): input kind 7
/// (x/y/code/flags pinned 0) is the pointer mirror of
/// kind 6: wl_pointer leave queued only kind=5, so a
/// button held through pointer/focus loss (drag out)
/// stayed down in the guest forever (SendInput button
/// state is global, stuck drag). Seat tracks pressed
/// buttons per hwnd from accepted kind=2 down/up
/// (codes 0..4); snapshot renders `buttons-down hwnd=
/// count= codes=` (sorted) for live windows with
/// buttons held, closed purged at snapshot. Kind 7
/// queues like any input and clears that hwnd's
/// pressed set; it and a kind=2 up for a seat-tracked
/// pressed button are exempt from the focused gate
/// (known window only) -- pointer/focus already left,
/// that is the point. Kind=5 leave alone does NOT
/// clear buttons-down: the guest button is still
/// down until kind 7 lands, seat truth stays exact.
/// Guest agent releases every pressed button via
/// SendInput button-up (XUP for XBUTTON1/2), never
/// foregrounds. Host faces: window-host pointer leave
/// queues kind 7 before kind=5 when buttons held,
/// bridge frame-pointer kind=7 records route, dwm_top
/// RT_FRAME_POINTER=x,y,release-all emits one.
/// Every verb binds
/// first: shell_session_binding(logon, shell) must pass
/// and the record sid/session must equal the armed
/// record, else refused whole exact, no session-0
/// fallback, no partial paint/queue. Torn frame (pixel
/// length or checksum mismatch) refused, surface
/// unchanged. Stale seq refused; duplicate seq with
/// identical checksum/geometry (frame) or identical event
/// (input) is idempotent accepted, never repainted/
/// requeued; duplicate seq with different content refused.
/// Response: 24-byte header (version, accepted, verb,
/// established 0, count, text_len) + render text, same
/// shape as svc83-86. Malformed structure = STATUS_
/// INVALID_PARAMETER + empty, no state touched.
/// Membrane: container pattern frames only, NOT a real
/// Windows window, no Wayland/KWin surface; guest C
/// answerer mirrors svc87 exact (2026-12-25 weave);
/// established=false always.
pub const SVC_FRAME_INPUT: u32 = 87;
pub const FRAME_INPUT_VERSION: u32 = 1;
pub const FRAME_INPUT_MAX: usize = MAX_FRAME;
pub const FRAME_INPUT_HDR_SIZE: usize = 24;
pub const FRAME_VERB_FRAME: u32 = 1;
pub const FRAME_VERB_INPUT: u32 = 2;
pub const FRAME_VERB_POLL_INPUT: u32 = 3;
pub const FRAME_VERB_SNAPSHOT: u32 = 4;
pub const FRAME_VERB_PULL_PIXELS: u32 = 5;
pub const FRAME_VERB_FRAME_BEGIN: u32 = 6;
pub const FRAME_VERB_FRAME_CHUNK: u32 = 7;
pub const FRAME_VERB_FRAME_FINISH: u32 = 8;
pub const FRAME_VERB_FRAME_ABORT: u32 = 9;
pub const FRAME_VERB_PULL_CHUNK: u32 = 10;
pub const FRAME_VERB_CURSOR: u32 = 11;
/// Cursor shape codes (standard IDC_* only).
pub const CURSOR_HIDDEN: u32 = 0;
pub const CURSOR_DEFAULT: u32 = 1;
pub const CURSOR_TEXT: u32 = 2;
pub const CURSOR_WAIT: u32 = 3;
pub const CURSOR_CROSSHAIR: u32 = 4;
pub const CURSOR_VERTICAL_TEXT: u32 = 5;
pub const CURSOR_NWSE_RESIZE: u32 = 6;
pub const CURSOR_NESW_RESIZE: u32 = 7;
pub const CURSOR_EW_RESIZE: u32 = 8;
pub const CURSOR_NS_RESIZE: u32 = 9;
pub const CURSOR_ALL_SCROLL: u32 = 10;
pub const CURSOR_NOT_ALLOWED: u32 = 11;
pub const CURSOR_POINTER: u32 = 12;
pub const CURSOR_PROGRESS: u32 = 13;
pub const CURSOR_HELP: u32 = 14;
pub fn cursor_shape_name(shape: u32) -> Option<&'static str> {
    Some(match shape {
        CURSOR_HIDDEN => "hidden",
        CURSOR_DEFAULT => "default",
        CURSOR_TEXT => "text",
        CURSOR_WAIT => "wait",
        CURSOR_CROSSHAIR => "crosshair",
        CURSOR_VERTICAL_TEXT => "vertical-text",
        CURSOR_NWSE_RESIZE => "nwse-resize",
        CURSOR_NESW_RESIZE => "nesw-resize",
        CURSOR_EW_RESIZE => "ew-resize",
        CURSOR_NS_RESIZE => "ns-resize",
        CURSOR_ALL_SCROLL => "all-scroll",
        CURSOR_NOT_ALLOWED => "not-allowed",
        CURSOR_POINTER => "pointer",
        CURSOR_PROGRESS => "progress",
        CURSOR_HELP => "help",
        _ => return None,
    })
}
pub const FRAME_NATIVE_MAX_DIM: u32 = 8192;
pub const FRAME_NATIVE_MAX_PIXEL_BYTES: usize =
    33_177_600; // 3840*2160*4
pub const FRAME_CHUNK_MAX: usize = 61_440;
pub const FRAME_FORMAT_BGRA8: u32 = 1;
pub const FRAME_FORMAT_RGBA8: u32 = 2;
pub const FRAME_PAYLOAD_INLINE: u32 = 1;
pub const FRAME_PAYLOAD_IVSHMEM_SHAPED: u32 = 2;
pub const FRAME_MAX_DIM: u32 = 1024;
pub const FRAME_MAX_PIXEL_BYTES: usize = 61_440;
pub const FRAME_MAX_DIRTY: usize = 16;
pub const FRAME_MAX_SURFACES: usize = 128;
pub const FRAME_MAX_QUEUED_INPUT: usize = 64;

pub fn frame_checksum(pixels: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in pixels {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Deterministic container test-frame producer (membrane
/// pattern, NOT a real Windows window): BGRA8 gradient +
/// olive border + seq bar, so the presenter pixel-read
/// has exact known RGB values to verify.
pub fn render_test_frame(w: u32, h: u32, seq: u64) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let border = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            let (b, g, r) = if border {
                (32u8, 128u8, 64u8)
            } else if y == 1 + (seq % (h.saturating_sub(2).max(1) as u64)) as u32 {
                (255u8, 255u8, 255u8)
            } else {
                ((x * 255 / w.max(1)) as u8,
                 (y * 255 / h.max(1)) as u8, 200u8)
            };
            px[i] = b; px[i + 1] = g; px[i + 2] = r; px[i + 3] = 255;
        }
    }
    px
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameRecord {
    pub hwnd: u64, pub seq: u64, pub x: i32, pub y: i32,
    pub w: u32, pub h: u32, pub format: u32,
    pub payload_kind: u32, pub buffer_id: u64,
    pub buffer_offset: u64,
    pub dirty: Vec<(i32, i32, u32, u32)>,
    pub pixels: Vec<u8>,
}

fn frame_common(verb: u32, sid: &str, session: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for n in [FRAME_INPUT_VERSION, verb, session,
              sid.len() as u32] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v.extend_from_slice(sid.as_bytes());
    v
}

/// Encode one svc87 frame record. None = cannot ride the
/// wire (bad sid/geometry/format/dirty/pixel length),
/// fail closed before sending.
pub fn encode_frame_request(
    sid: &str, session: u32, f: &FrameRecord,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || f.hwnd == 0 || f.seq == 0
        || f.w == 0 || f.h == 0
        || f.w > FRAME_MAX_DIM || f.h > FRAME_MAX_DIM
        || f.pixels.len() != (f.w as usize) * (f.h as usize) * 4
        || f.pixels.len() > FRAME_MAX_PIXEL_BYTES
        || !matches!(f.format,
            FRAME_FORMAT_BGRA8 | FRAME_FORMAT_RGBA8)
        || !matches!(f.payload_kind,
            FRAME_PAYLOAD_INLINE | FRAME_PAYLOAD_IVSHMEM_SHAPED)
        || f.dirty.is_empty() || f.dirty.len() > FRAME_MAX_DIRTY
        || f.dirty.iter().any(|&(dx, dy, dw, dh)|
            dx < 0 || dy < 0 || dw == 0 || dh == 0
            || dx as u32 + dw > f.w || dy as u32 + dh > f.h)
    { return None; }
    let mut v = frame_common(FRAME_VERB_FRAME, sid, session);
    v.extend_from_slice(&f.hwnd.to_le_bytes());
    v.extend_from_slice(&f.seq.to_le_bytes());
    for n in [f.x as u32, f.y as u32, f.w, f.h, f.format,
              f.w * 4, f.dirty.len() as u32, f.payload_kind] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v.extend_from_slice(&f.buffer_id.to_le_bytes());
    v.extend_from_slice(&f.buffer_offset.to_le_bytes());
    v.extend_from_slice(&(f.pixels.len() as u64).to_le_bytes());
    v.extend_from_slice(&frame_checksum(&f.pixels).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    for &(dx, dy, dw, dh) in &f.dirty {
        for n in [dx as u32, dy as u32, dw, dh] {
            v.extend_from_slice(&n.to_le_bytes());
        }
    }
    v.extend_from_slice(&f.pixels);
    if v.len() > FRAME_INPUT_MAX { return None; }
    Some(v)
}

/// Encode one svc87 input record (svc74 event shape).
pub fn encode_frame_input_request(
    sid: &str, session: u32, seq: u64, ev: &InputEvent,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || seq == 0 || ev.hwnd == 0 || ev.encode().is_none()
    { return None; }
    let mut v = frame_common(FRAME_VERB_INPUT, sid, session);
    v.extend_from_slice(&ev.hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    for n in [ev.kind, ev.x as u32, ev.y as u32,
              ev.code, ev.flags, 0] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    Some(v)
}

pub fn encode_frame_poll_request(
    sid: &str, session: u32, verb: u32,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || !matches!(verb,
            FRAME_VERB_POLL_INPUT | FRAME_VERB_SNAPSHOT)
    { return None; }
    Some(frame_common(verb, sid, session))
}

/// Encode one svc87 pull-pixels record: the presenter
/// asks for the deposited bytes of one surface, naming
/// the seq/checksum it saw in the snapshot record, so a
/// surface that moved on refuses instead of painting
/// stale/drifted pixels. None = cannot ride the wire.
pub fn encode_frame_pull_request(
    sid: &str, session: u32, hwnd: u64, seq: u64,
    checksum: u32,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || hwnd == 0 || seq == 0
    { return None; }
    let mut v = frame_common(
        FRAME_VERB_PULL_PIXELS, sid, session);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    v.extend_from_slice(&checksum.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    Some(v)
}

/// Encode one svc87 frame-begin record (native chunked
/// deposit). None = cannot ride the wire, fail closed.
#[allow(clippy::too_many_arguments)]
pub fn encode_frame_begin_request(
    sid: &str, session: u32, hwnd: u64, seq: u64,
    x: i32, y: i32, w: u32, h: u32, format: u32,
    pixel_bytes: u64, checksum: u32,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || hwnd == 0 || seq == 0 || w == 0 || h == 0
        || w > FRAME_NATIVE_MAX_DIM
        || h > FRAME_NATIVE_MAX_DIM
        || pixel_bytes != (w as u64) * (h as u64) * 4
        || pixel_bytes as usize
            > FRAME_NATIVE_MAX_PIXEL_BYTES
        || !matches!(format,
            FRAME_FORMAT_BGRA8 | FRAME_FORMAT_RGBA8)
    { return None; }
    let mut v = frame_common(
        FRAME_VERB_FRAME_BEGIN, sid, session);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    for n in [x as u32, y as u32, w, h, format, w * 4] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v.extend_from_slice(&pixel_bytes.to_le_bytes());
    v.extend_from_slice(&checksum.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    Some(v)
}

/// Encode one svc87 frame-chunk record: sequential
/// offset + 1..=FRAME_CHUNK_MAX pixel bytes.
pub fn encode_frame_chunk_request(
    sid: &str, session: u32, hwnd: u64, seq: u64,
    offset: u64, bytes: &[u8],
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || hwnd == 0 || seq == 0 || bytes.is_empty()
        || bytes.len() > FRAME_CHUNK_MAX
    { return None; }
    let mut v = frame_common(
        FRAME_VERB_FRAME_CHUNK, sid, session);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    v.extend_from_slice(&offset.to_le_bytes());
    v.extend_from_slice(bytes);
    if v.len() > FRAME_INPUT_MAX { return None; }
    Some(v)
}

/// Encode frame-finish (verb 8) / frame-abort (verb 9).
pub fn encode_frame_finish_request(
    sid: &str, session: u32, verb: u32, hwnd: u64,
    seq: u64,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || hwnd == 0 || seq == 0
        || !matches!(verb, FRAME_VERB_FRAME_FINISH
            | FRAME_VERB_FRAME_ABORT)
    { return None; }
    let mut v = frame_common(verb, sid, session);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    Some(v)
}

/// Encode one svc87 pull-chunk record (native presenter
/// pull): slice offset/len of the deposited pixels.
#[allow(clippy::too_many_arguments)]
pub fn encode_frame_pull_chunk_request(
    sid: &str, session: u32, hwnd: u64, seq: u64,
    checksum: u32, offset: u64, len: u32,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || hwnd == 0 || seq == 0 || len == 0
        || len as usize > FRAME_CHUNK_MAX
    { return None; }
    let mut v = frame_common(
        FRAME_VERB_PULL_CHUNK, sid, session);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    v.extend_from_slice(&checksum.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&offset.to_le_bytes());
    v.extend_from_slice(&len.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    Some(v)
}

/// Encode one svc87 cursor record (guest->host shape).
/// None = cannot ride the wire (unknown shape etc),
/// fail closed before sending.
pub fn encode_frame_cursor_request(
    sid: &str, session: u32, hwnd: u64, seq: u64,
    shape: u32,
) -> Option<Vec<u8>> {
    if !nk_logon::valid_sid(sid) || session == 0
        || hwnd == 0 || seq == 0
        || cursor_shape_name(shape).is_none()
    { return None; }
    let mut v = frame_common(FRAME_VERB_CURSOR, sid, session);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&seq.to_le_bytes());
    for n in [shape, 0, 0, 0] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    Some(v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameInputResult {
    pub accepted: bool,
    pub verb: u32,
    pub count: u32,
    /// Always false in the membrane.
    pub established: bool,
    pub text: String,
}

pub fn parse_frame_input_result(
    d: &[u8],
) -> Option<FrameInputResult> {
    if d.len() < FRAME_INPUT_HDR_SIZE { return None; }
    let f = |i: usize|
        u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != FRAME_INPUT_VERSION || f(1) > 1
        || !(FRAME_VERB_FRAME..=FRAME_VERB_CURSOR)
            .contains(&f(2))
        // Accepted pull replies carry a binary pixel
        // tail; the pull parsers own those exact.
        || (f(1) == 1 && matches!(f(2),
            FRAME_VERB_PULL_PIXELS | FRAME_VERB_PULL_CHUNK))
        || f(3) != 0
        || d.len() != FRAME_INPUT_HDR_SIZE + f(5) as usize
    { return None; }
    let (accepted, verb, count) = (f(1) == 1, f(2), f(4));
    let text = std::str::from_utf8(&d[FRAME_INPUT_HDR_SIZE..])
        .ok()?.to_string();
    if !text.contains("frame-input established=false")
        || !text.contains("membrane pattern/container payload only")
        || !text.contains("no real Windows window")
    { return None; }
    if accepted && (!text.contains("frame-input verb=")
        || text.contains("frame-input refusal"))
    { return None; }
    if !accepted && (!text.contains("frame-input refusal: ")
        || text.contains("frame-input verb="))
    { return None; }
    Some(FrameInputResult {
        accepted, verb, count, established: false, text,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePullResult {
    pub accepted: bool,
    pub count: u32,
    /// Always false in the membrane.
    pub established: bool,
    pub text: String,
    /// Deposited pixel bytes exact; empty on refusal.
    pub pixels: Vec<u8>,
}

/// Parse one svc87 pull-pixels reply exact: header +
/// render text + pixel tail. Accepted replies must name
/// geometry/format/nonzero/checksum/pixel-bytes in the
/// render and the tail must match all of them exact
/// (length, FNV checksum, nonzero count, bounded), else
/// None -- torn/short/oversize/drifted pixels never
/// reach a presenter. Refusals carry no tail.
pub fn parse_frame_pull_result(
    d: &[u8],
) -> Option<FramePullResult> {
    if d.len() < FRAME_INPUT_HDR_SIZE { return None; }
    let f = |i: usize|
        u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != FRAME_INPUT_VERSION || f(1) > 1
        || f(2) != FRAME_VERB_PULL_PIXELS || f(3) != 0
        || d.len() < FRAME_INPUT_HDR_SIZE + f(5) as usize
    { return None; }
    let (accepted, count) = (f(1) == 1, f(4));
    let text = std::str::from_utf8(
        &d[FRAME_INPUT_HDR_SIZE
           ..FRAME_INPUT_HDR_SIZE + f(5) as usize])
        .ok()?.to_string();
    let pixels = &d[FRAME_INPUT_HDR_SIZE + f(5) as usize..];
    if !text.contains("frame-input established=false")
        || !text.contains("membrane pattern/container payload only")
        || !text.contains("no real Windows window")
    { return None; }
    if !accepted {
        if count != 0 || !pixels.is_empty()
            || !text.contains("frame-input refusal: ")
            || text.contains("frame-input verb=")
        { return None; }
        return Some(FramePullResult {
            accepted, count, established: false,
            text, pixels: Vec::new(),
        });
    }
    if count != 1
        || !text.contains("frame-input verb=pull-pixels")
        || text.contains("frame-input refusal")
    { return None; }
    // pixels line fields must describe the tail exact.
    let line = text.lines().find(
        |l| l.starts_with("pixels hwnd="))?;
    let field = |key: &str| -> Option<&str> {
        line.split(' ').find_map(
            |t| t.strip_prefix(key))
    };
    let toks: Vec<&str> = line.split(' ').collect();
    let gi = toks.iter().position(
        |t| t.starts_with("geometry="))?;
    let (_x, _y) = toks[gi]
        .strip_prefix("geometry=")?.split_once(',')?;
    let (w, h) = toks.get(gi + 1)?.split_once('x')?;
    let (w, h): (u32, u32) =
        (w.parse().ok()?, h.parse().ok()?);
    let format: u32 = field("format=")?.parse().ok()?;
    let nonzero: u64 =
        field("nonzero-pixels=")?.parse().ok()?;
    let checksum = u32::from_str_radix(
        field("checksum=")?, 16).ok()?;
    let pixel_bytes: usize =
        field("pixel-bytes=")?.parse().ok()?;
    if w == 0 || h == 0 || w > FRAME_MAX_DIM
        || h > FRAME_MAX_DIM
        || !matches!(format,
            FRAME_FORMAT_BGRA8 | FRAME_FORMAT_RGBA8)
        || pixel_bytes != (w as usize) * (h as usize) * 4
        || pixel_bytes > FRAME_MAX_PIXEL_BYTES
        || pixels.len() != pixel_bytes
        || frame_checksum(pixels) != checksum
        || pixels.chunks_exact(4)
            .filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0)
            .count() as u64 != nonzero
    { return None; }
    Some(FramePullResult {
        accepted, count, established: false,
        text, pixels: pixels.to_vec(),
    })
}

/// Parse one svc87 pull-chunk reply exact: header +
/// render + chunk tail. Accepted replies must name
/// geometry/format/nonzero/checksum/pixel-bytes and
/// chunk offset/chunk-bytes in the render, tail length
/// must equal chunk-bytes within the native caps, else
/// None -- torn/drifted slices never reach a presenter.
/// Whole-frame checksum/nonzero verification is the
/// caller's, after assembling every chunk exact.
pub fn parse_frame_chunk_result(
    d: &[u8],
) -> Option<FramePullResult> {
    if d.len() < FRAME_INPUT_HDR_SIZE { return None; }
    let f = |i: usize|
        u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
    if f(0) != FRAME_INPUT_VERSION || f(1) > 1
        || f(2) != FRAME_VERB_PULL_CHUNK || f(3) != 0
        || d.len() < FRAME_INPUT_HDR_SIZE + f(5) as usize
    { return None; }
    let (accepted, count) = (f(1) == 1, f(4));
    let text = std::str::from_utf8(
        &d[FRAME_INPUT_HDR_SIZE
           ..FRAME_INPUT_HDR_SIZE + f(5) as usize])
        .ok()?.to_string();
    let pixels = &d[FRAME_INPUT_HDR_SIZE + f(5) as usize..];
    if !text.contains("frame-input established=false")
        || !text.contains("membrane pattern/container payload only")
        || !text.contains("no real Windows window")
    { return None; }
    if !accepted {
        if count != 0 || !pixels.is_empty()
            || !text.contains("frame-input refusal: ")
            || text.contains("frame-input verb=")
        { return None; }
        return Some(FramePullResult {
            accepted, count, established: false,
            text, pixels: Vec::new(),
        });
    }
    if count != 1
        || !text.contains("frame-input verb=pull-chunk")
        || text.contains("frame-input refusal")
    { return None; }
    let line = text.lines().find(
        |l| l.starts_with("pixels hwnd="))?;
    let field = |key: &str| -> Option<&str> {
        line.split(' ').find_map(
            |t| t.strip_prefix(key))
    };
    let toks: Vec<&str> = line.split(' ').collect();
    let gi = toks.iter().position(
        |t| t.starts_with("geometry="))?;
    let (w, h) = toks.get(gi + 1)?.split_once('x')?;
    let (w, h): (u32, u32) =
        (w.parse().ok()?, h.parse().ok()?);
    let format: u32 = field("format=")?.parse().ok()?;
    let pixel_bytes: usize =
        field("pixel-bytes=")?.parse().ok()?;
    let cline = text.lines().find(
        |l| l.starts_with("chunk hwnd="))?;
    let cfield = |key: &str| -> Option<&str> {
        cline.split(' ').find_map(
            |t| t.strip_prefix(key))
    };
    let offset: usize = cfield("offset=")?.parse().ok()?;
    let chunk_bytes: usize =
        cfield("chunk-bytes=")?.parse().ok()?;
    if w == 0 || h == 0 || w > FRAME_NATIVE_MAX_DIM
        || h > FRAME_NATIVE_MAX_DIM
        || !matches!(format,
            FRAME_FORMAT_BGRA8 | FRAME_FORMAT_RGBA8)
        || pixel_bytes != (w as usize) * (h as usize) * 4
        || pixel_bytes > FRAME_NATIVE_MAX_PIXEL_BYTES
        || chunk_bytes == 0
        || chunk_bytes > FRAME_CHUNK_MAX
        || offset + chunk_bytes > pixel_bytes
        || pixels.len() != chunk_bytes
    { return None; }
    Some(FramePullResult {
        accepted, count, established: false,
        text, pixels: pixels.to_vec(),
    })
}

#[derive(Clone)]
struct PresentedSurface {
    seq: u64, x: i32, y: i32, w: u32, h: u32,
    format: u32, rail_surface: u32, checksum: u32,
    pixels: Vec<u8>, frames: u64, duplicates: u64,
}

/// Host presenter side of the ring: retains one surface
/// per bound hwnd, pixel-read stats exact. Membrane
/// pattern frames only; not a Wayland/KWin surface.
#[derive(Default)]
pub struct FramePresenter {
    surfaces: std::collections::BTreeMap<u64, PresentedSurface>,
}

impl FramePresenter {
    pub fn surface_count(&self) -> usize { self.surfaces.len() }
    /// (nonzero_pixels, checksum, pixel at (0,0) BGRA,
    /// center pixel BGRA) for one presented hwnd.
    pub fn pixel_read(
        &self, hwnd: u64,
    ) -> Option<(u64, u32, [u8; 4], [u8; 4])> {
        let s = self.surfaces.get(&hwnd)?;
        let nonzero = s.pixels.chunks_exact(4)
            .filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0)
            .count() as u64;
        let at = |x: u32, y: u32| {
            let i = ((y * s.w + x) * 4) as usize;
            [s.pixels[i], s.pixels[i+1], s.pixels[i+2],
             s.pixels[i+3]]
        };
        Some((nonzero, s.checksum, at(0, 0),
              at(s.w / 2, s.h / 2)))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct QueuedInput {
    hwnd: u64, seq: u64, kind: u32, x: i32, y: i32,
    code: u32, flags: u32,
}

/// Answerer state for svc87: presenter surfaces + queued
/// host->guest input + per-hwnd seq truth, persistent
/// across calls on the one seat.
/// One in-flight native chunked deposit per hwnd;
/// surface truth changes only at frame-finish.
struct FrameStaging {
    seq: u64, x: i32, y: i32, w: u32, h: u32,
    format: u32, rail_surface: u32, checksum: u32,
    pixel_bytes: usize, pixels: Vec<u8>,
}

#[derive(Default)]
pub struct FrameInputState {
    pub presenter: FramePresenter,
    staging: std::collections::BTreeMap<u64, FrameStaging>,
    queue: std::collections::VecDeque<QueuedInput>,
    cursors: std::collections::BTreeMap<u64, (u64, u32)>,
    // Pressed VKs per hwnd: (vk, extended) set from
    // accepted kind=4 down/up; kind 6 clears.
    keys_down: std::collections::BTreeMap<
        u64, std::collections::BTreeSet<(u32, bool)>>,
    // Pressed buttons per hwnd: codes 0..4 from
    // accepted kind=2 down/up; kind 7 clears.
    buttons_down: std::collections::BTreeMap<
        u64, std::collections::BTreeSet<u32>>,
    last_input: std::collections::BTreeMap<u64, QueuedInput>,
    refused: u64,
    gen: u64,
}

impl FrameInputState {
    fn render(&self, head: &str, detail: &str) -> String {
        format!(
            "{head}\n{detail}\nframe-input surfaces={} \
             queued-input={} refused={} gen={}\n\
             frame-input established=false (membrane \
             pattern/container payload only; no real \
             Windows window, no real IVSHMEM/GPU, no \
             Wayland/KWin surface, no PC/VM)\n",
            self.presenter.surfaces.len(), self.queue.len(),
            self.refused, self.gen)
    }
    fn refuse(
        &mut self, verb: u32, reason: &str,
    ) -> (i32, Vec<u8>) {
        self.refused += 1;
        let text = self.render(
            &format!("frame-input refusal: {reason}"),
            "frame-input unchanged");
        frame_input_reply(false, verb, 0, &text)
    }
    fn accept(
        &self, verb: u32, count: u32, detail: &str,
    ) -> (i32, Vec<u8>) {
        let name = match verb {
            FRAME_VERB_FRAME => "frame",
            FRAME_VERB_INPUT => "input",
            FRAME_VERB_POLL_INPUT => "poll-input",
            FRAME_VERB_PULL_PIXELS => "pull-pixels",
            FRAME_VERB_FRAME_BEGIN => "frame-begin",
            FRAME_VERB_FRAME_CHUNK => "frame-chunk",
            FRAME_VERB_FRAME_FINISH => "frame-finish",
            FRAME_VERB_FRAME_ABORT => "frame-abort",
            FRAME_VERB_PULL_CHUNK => "pull-chunk",
            FRAME_VERB_CURSOR => "cursor",
            _ => "snapshot",
        };
        let text = self.render(
            &format!("frame-input verb={name}"), detail);
        frame_input_reply(true, verb, count, &text)
    }
}

fn frame_input_reply(
    accepted: bool, verb: u32, count: u32, text: &str,
) -> (i32, Vec<u8>) {
    let mut o = Vec::with_capacity(
        FRAME_INPUT_HDR_SIZE + text.len());
    for v in [FRAME_INPUT_VERSION, accepted as u32, verb,
              0, count, text.len() as u32] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    o.extend_from_slice(text.as_bytes());
    (STATUS_OK, o)
}

pub fn answer_frame_input_with_state(
    st: &mut FrameInputState,
    logon: &LogonArmState,
    shell: &ShellState,
    payload: &[u8],
) -> (i32, Vec<u8>) {
    let bad = (STATUS_INVALID_PARAMETER, Vec::new());
    if payload.len() < 17 || payload.len() > FRAME_INPUT_MAX {
        return bad;
    }
    let u32le = |o: usize| -> Option<u32> {
        payload.get(o..o+4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let (Some(version), Some(verb), Some(session),
         Some(sid_len)) =
        (u32le(0), u32le(4), u32le(8), u32le(12))
    else { return bad };
    if version != FRAME_INPUT_VERSION
        || !(FRAME_VERB_FRAME..=FRAME_VERB_CURSOR)
            .contains(&verb)
        || sid_len == 0 || sid_len > 128
        || payload.len() < 16 + sid_len as usize
    { return bad; }
    let sid = match std::str::from_utf8(
        &payload[16..16 + sid_len as usize]) {
        Ok(s) if nk_logon::valid_sid(s) => s.to_string(),
        _ => return bad,
    };
    let body = &payload[16 + sid_len as usize..];
    // Structural body size per verb, before any binding
    // or state touch. Frame pixel length is checked
    // semantically below (torn), not here.
    let body_ok = match verb {
        FRAME_VERB_FRAME => body.len() >= 80,
        FRAME_VERB_INPUT => body.len() == 40,
        FRAME_VERB_PULL_PIXELS => body.len() == 24,
        FRAME_VERB_FRAME_BEGIN => body.len() == 56,
        FRAME_VERB_FRAME_CHUNK =>
            body.len() > 24
                && body.len() <= 24 + FRAME_CHUNK_MAX,
        FRAME_VERB_FRAME_FINISH
        | FRAME_VERB_FRAME_ABORT => body.len() == 16,
        FRAME_VERB_PULL_CHUNK => body.len() == 40,
        FRAME_VERB_CURSOR => body.len() == 32,
        _ => body.is_empty(),
    };
    if !body_ok { return bad; }
    st.gen += 1;
    // Binding gate first, whole-record refusal exact.
    let bound = match shell_session_binding(logon, shell) {
        Ok(b) => b,
        Err(e) => {
            let reason = e.strip_prefix(
                "session-binding refused: ")
                .unwrap_or("unarmed-session").to_string();
            return st.refuse(verb, &reason);
        }
    };
    if sid != bound.sid {
        return st.refuse(verb, "sid-mismatch");
    }
    if session != bound.session {
        return st.refuse(verb, "session-mismatch");
    }
    let bu64 = |o: usize|
        u64::from_le_bytes(body[o..o+8].try_into().unwrap());
    let bu32 = |o: usize|
        u32::from_le_bytes(body[o..o+4].try_into().unwrap());
    let bi32 = |o: usize| bu32(o) as i32;
    match verb {
        FRAME_VERB_FRAME => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            let (x, y, w, h) =
                (bi32(16), bi32(20), bu32(24), bu32(28));
            let (format, stride, dirty_count, kind) =
                (bu32(32), bu32(36), bu32(40), bu32(44));
            let (buffer_id, buffer_offset, buffer_len) =
                (bu64(48), bu64(56), bu64(64));
            let (checksum, reserved) = (bu32(72), bu32(76));
            if hwnd == 0 || seq == 0 || reserved != 0 {
                return bad;
            }
            let Some(win) = shell.wins.get(
                &format!("hwnd:{hwnd}")) else {
                return st.refuse(verb, "unknown-window");
            };
            let rail_surface = win.surface;
            if w == 0 || h == 0 || w > FRAME_MAX_DIM
                || h > FRAME_MAX_DIM
                || (w as usize) * (h as usize) * 4
                    > FRAME_MAX_PIXEL_BYTES
                || stride != w * 4
            { return st.refuse(verb, "bad-geometry"); }
            if !matches!(format,
                FRAME_FORMAT_BGRA8 | FRAME_FORMAT_RGBA8)
                || !matches!(kind, FRAME_PAYLOAD_INLINE
                    | FRAME_PAYLOAD_IVSHMEM_SHAPED)
            { return st.refuse(verb, "bad-format"); }
            if dirty_count == 0
                || dirty_count as usize > FRAME_MAX_DIRTY
                || body.len() < 80 + dirty_count as usize * 16
            { return st.refuse(verb, "bad-dirty-rect"); }
            for i in 0..dirty_count as usize {
                let o = 80 + i * 16;
                let (dx, dy, dw, dh) = (bi32(o), bi32(o+4),
                    bu32(o+8), bu32(o+12));
                if dx < 0 || dy < 0 || dw == 0 || dh == 0
                    || dx as u32 + dw > w
                    || dy as u32 + dh > h
                { return st.refuse(verb, "bad-dirty-rect"); }
            }
            let pixels = &body[80 + dirty_count as usize * 16..];
            let want = (w as usize) * (h as usize) * 4;
            if pixels.len() != want
                || buffer_len != want as u64
                || frame_checksum(pixels) != checksum
            { return st.refuse(verb, "torn-frame"); }
            if let Some(s) = st.presenter.surfaces.get(&hwnd) {
                if seq < s.seq {
                    return st.refuse(verb, "stale-seq");
                }
                if seq == s.seq {
                    if checksum == s.checksum && w == s.w
                        && h == s.h && x == s.x && y == s.y
                        && format == s.format
                    {
                        let s = st.presenter.surfaces
                            .get_mut(&hwnd).unwrap();
                        s.duplicates += 1;
                        let detail = format!(
                            "frame-duplicate hwnd={hwnd} \
                             seq={seq} duplicates={} \
                             repainted=0 checksum={checksum:08x}",
                            s.duplicates);
                        return st.accept(verb, 1, &detail);
                    }
                    return st.refuse(
                        verb, "duplicate-seq-conflict");
                }
            } else if st.presenter.surfaces.len()
                >= FRAME_MAX_SURFACES {
                return st.refuse(verb, "too-many-surfaces");
            }
            let frames = st.presenter.surfaces.get(&hwnd)
                .map(|s| s.frames + 1).unwrap_or(1);
            let duplicates = st.presenter.surfaces.get(&hwnd)
                .map(|s| s.duplicates).unwrap_or(0);
            st.presenter.surfaces.insert(hwnd, PresentedSurface {
                seq, x, y, w, h, format, rail_surface,
                checksum, pixels: pixels.to_vec(),
                frames, duplicates,
            });
            let (nonzero, _, corner, center) =
                st.presenter.pixel_read(hwnd).unwrap();
            let transport = if kind == FRAME_PAYLOAD_INLINE {
                "inline".to_string()
            } else {
                format!("ivshmem-shaped-descriptor \
                         buffer={buffer_id} \
                         offset={buffer_offset} \
                         (container payload, no real IVSHMEM)")
            };
            let detail = format!(
                "frame hwnd={hwnd} rail_surface={rail_surface} \
                 seq={seq} geometry={x},{y} {w}x{h} \
                 format={format} dirty={dirty_count} \
                 transport={transport} \
                 nonzero-pixels={nonzero} \
                 checksum={checksum:08x} \
                 corner-bgra={corner:?} center-bgra={center:?} \
                 frames={frames}");
            st.accept(verb, 1, &detail)
        }
        FRAME_VERB_INPUT => {
            let ev = InputEvent {
                hwnd: bu64(0), kind: bu32(16),
                x: bi32(20), y: bi32(24),
                code: bu32(28), flags: bu32(32),
            };
            let seq = bu64(8);
            if ev.hwnd == 0 || seq == 0 || bu32(36) != 0 {
                return bad;
            }
            if ev.encode().is_none() {
                return st.refuse(verb, "bad-input-event");
            }
            let Some(win) = shell.wins.get(
                &format!("hwnd:{}", ev.hwnd)) else {
                return st.refuse(verb, "unknown-window");
            };
            // Focus-loss reset + focus/close/resize-
            // request exemption: kind 6/7/9/10/11 and
            // a kind=4 up for a seat-tracked pressed
            // key queue to a known unfocused window
            // (focus already left / focus gain / host
            // X-button / host resize target).
            // Everything else keeps the focused gate
            // exact. Kind 9/10/11 never set focused,
            // closed, or geometry truth: guest
            // applies, svc86/frame originates real.
            let release_exempt = ev.kind
                == INPUT_KEY_RELEASE_ALL
                || ev.kind == INPUT_BUTTON_RELEASE_ALL
                || ev.kind == INPUT_FOCUS_REQUEST
                || ev.kind == INPUT_CLOSE_REQUEST
                || ev.kind == INPUT_RESIZE_REQUEST
                || ev.kind == INPUT_MAXIMIZE_REQUEST
                || ev.kind == INPUT_UNMAXIMIZE_REQUEST
                || ev.kind == INPUT_FULLSCREEN_REQUEST
                || ev.kind == INPUT_UNFULLSCREEN_REQUEST
                || (ev.kind == INPUT_KEY
                    && ev.flags & INPUT_FLAG_UP != 0
                    && st.keys_down.get(&ev.hwnd).is_some_and(
                        |set| set.contains(&(
                            ev.code,
                            ev.flags & INPUT_FLAG_EXTENDED
                                != 0))))
                || (ev.kind == INPUT_MOUSE_BUTTON
                    && ev.flags & INPUT_FLAG_UP != 0
                    && st.buttons_down.get(&ev.hwnd)
                        .is_some_and(|set| {
                            set.contains(&ev.code)
                        }));
            if !win.focused && !release_exempt {
                return st.refuse(
                    verb, "unfocused-input-target");
            }
            // Key repeat truth: re-down only of a VK the
            // seat already tracks pressed for this hwnd.
            if ev.kind == INPUT_KEY
                && ev.flags & INPUT_FLAG_REPEAT != 0
                && !st.keys_down.get(&ev.hwnd).is_some_and(
                    |set| set.contains(&(
                        ev.code,
                        ev.flags & INPUT_FLAG_EXTENDED
                            != 0))) {
                return st.refuse(
                    verb, "repeat-not-pressed");
            }
            let q = QueuedInput {
                hwnd: ev.hwnd, seq, kind: ev.kind,
                x: ev.x, y: ev.y, code: ev.code,
                flags: ev.flags,
            };
            if let Some(last) = st.last_input.get(&ev.hwnd) {
                if seq < last.seq {
                    return st.refuse(verb, "stale-input-seq");
                }
                if seq == last.seq {
                    if *last == q {
                        let detail = format!(
                            "input-duplicate hwnd={} seq={seq} \
                             requeued=0 queued={}",
                            ev.hwnd, st.queue.len());
                        return st.accept(
                            verb, st.queue.len() as u32, &detail);
                    }
                    return st.refuse(
                        verb, "duplicate-input-seq-conflict");
                }
            }
            // Hover-move / resize coalescing: an
            // undrained tail move or resize-request
            // for the same hwnd is replaced in place
            // by the newer same-kind record (seq/x/y
            // exact, drain order kept), so pointer
            // motion / configure storm cannot fill
            // the 64-deep queue and starve clicks/
            // keys. Any other tail kind breaks
            // coalescing; full queue still accepts a
            // coalescable record, refuses the rest.
            if ev.kind == INPUT_MOUSE_MOVE
                || ev.kind == INPUT_RESIZE_REQUEST {
                if let Some(tail) = st.queue.back_mut() {
                    if tail.kind == ev.kind
                        && tail.hwnd == ev.hwnd {
                        *tail = q.clone();
                        st.last_input.insert(ev.hwnd, q);
                        let detail = format!(
                            "input-coalesced hwnd={} seq={seq} \
                             kind={} x={} y={} queued={}",
                            ev.hwnd, ev.kind, ev.x, ev.y,
                            st.queue.len());
                        return st.accept(
                            verb, st.queue.len() as u32, &detail);
                    }
                }
            }
            if st.queue.len() >= FRAME_MAX_QUEUED_INPUT {
                return st.refuse(verb, "input-queue-full");
            }
            if ev.kind == INPUT_MOUSE_LEAVE {
                // Leave reset: host pointer left, guest
                // cursor shape for this hwnd is stale.
                st.cursors.remove(&ev.hwnd);
            }
            // Pressed-key truth follows queued records
            // exact (duplicate/coalesced paths returned
            // above, never double-counted).
            match ev.kind {
                INPUT_KEY => {
                    let key = (ev.code,
                        ev.flags & INPUT_FLAG_EXTENDED != 0);
                    if ev.flags & INPUT_FLAG_DOWN != 0 {
                        st.keys_down.entry(ev.hwnd)
                            .or_default().insert(key);
                    } else if let Some(set) =
                        st.keys_down.get_mut(&ev.hwnd) {
                        set.remove(&key);
                        if set.is_empty() {
                            st.keys_down.remove(&ev.hwnd);
                        }
                    }
                }
                INPUT_KEY_RELEASE_ALL => {
                    st.keys_down.remove(&ev.hwnd);
                }
                INPUT_MOUSE_BUTTON => {
                    if ev.flags & INPUT_FLAG_DOWN != 0 {
                        st.buttons_down.entry(ev.hwnd)
                            .or_default().insert(ev.code);
                    } else if let Some(set) =
                        st.buttons_down.get_mut(&ev.hwnd) {
                        set.remove(&ev.code);
                        if set.is_empty() {
                            st.buttons_down.remove(&ev.hwnd);
                        }
                    }
                }
                INPUT_BUTTON_RELEASE_ALL => {
                    st.buttons_down.remove(&ev.hwnd);
                }
                _ => {}
            }
            st.last_input.insert(ev.hwnd, q.clone());
            st.queue.push_back(q);
            let detail = format!(
                "input hwnd={} seq={seq} kind={} x={} y={} \
                 code={} flags={} queued={}",
                ev.hwnd, ev.kind, ev.x, ev.y, ev.code,
                ev.flags, st.queue.len());
            st.accept(verb, st.queue.len() as u32, &detail)
        }
        FRAME_VERB_POLL_INPUT => {
            let drained: Vec<QueuedInput> =
                st.queue.drain(..).collect();
            let lines: Vec<String> = drained.iter().map(|q|
                format!("input-record hwnd={} seq={} kind={} \
                         x={} y={} code={} flags={}",
                    q.hwnd, q.seq, q.kind, q.x, q.y,
                    q.code, q.flags)).collect();
            let detail = format!("drained={}{}",
                drained.len(),
                if lines.is_empty() { String::new() }
                else { format!("\n{}", lines.join("\n")) });
            st.accept(verb, drained.len() as u32, &detail)
        }
        FRAME_VERB_PULL_PIXELS => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            let (want_checksum, reserved) =
                (bu32(16), bu32(20));
            if hwnd == 0 || seq == 0 || reserved != 0 {
                return bad;
            }
            let Some(s) =
                st.presenter.surfaces.get(&hwnd) else {
                return st.refuse(verb, "unknown-surface");
            };
            if seq != s.seq || want_checksum != s.checksum {
                return st.refuse(verb, "pixel-drift");
            }
            if s.pixels.len() > FRAME_MAX_PIXEL_BYTES {
                return st.refuse(
                    verb, "frame-too-large-for-pull");
            }
            let (nonzero, _, _, _) =
                st.presenter.pixel_read(hwnd).unwrap();
            let detail = format!(
                "pull bound sid={} session={} \
                 profile={} established=false\n\
                 pixels hwnd={hwnd} \
                 rail_surface={} seq={seq} \
                 geometry={},{} {}x{} format={} \
                 nonzero-pixels={nonzero} \
                 checksum={:08x} pixel-bytes={}",
                bound.sid, bound.session, bound.profile,
                s.rail_surface, s.x, s.y, s.w, s.h,
                s.format, s.checksum, s.pixels.len());
            let text = st.render(
                "frame-input verb=pull-pixels", &detail);
            let (status, mut reply) =
                frame_input_reply(true, verb, 1, &text);
            reply.extend_from_slice(
                &st.presenter.surfaces[&hwnd].pixels);
            (status, reply)
        }
        FRAME_VERB_FRAME_BEGIN => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            let (x, y, w, h) =
                (bi32(16), bi32(20), bu32(24), bu32(28));
            let (format, stride) = (bu32(32), bu32(36));
            let pixel_bytes = bu64(40);
            let (checksum, reserved) = (bu32(48), bu32(52));
            if hwnd == 0 || seq == 0 || reserved != 0 {
                return bad;
            }
            let Some(win) = shell.wins.get(
                &format!("hwnd:{hwnd}")) else {
                return st.refuse(verb, "unknown-window");
            };
            let rail_surface = win.surface;
            if w == 0 || h == 0
                || w > FRAME_NATIVE_MAX_DIM
                || h > FRAME_NATIVE_MAX_DIM
                || pixel_bytes != (w as u64) * (h as u64) * 4
                || pixel_bytes as usize
                    > FRAME_NATIVE_MAX_PIXEL_BYTES
                || stride != w * 4
            { return st.refuse(verb, "bad-geometry"); }
            if !matches!(format,
                FRAME_FORMAT_BGRA8 | FRAME_FORMAT_RGBA8)
            { return st.refuse(verb, "bad-format"); }
            if !st.presenter.surfaces.contains_key(&hwnd)
                && !st.staging.contains_key(&hwnd)
                && st.presenter.surfaces.len()
                    + st.staging.len() >= FRAME_MAX_SURFACES
            { return st.refuse(verb, "too-many-surfaces"); }
            st.staging.insert(hwnd, FrameStaging {
                seq, x, y, w, h, format, rail_surface,
                checksum,
                pixel_bytes: pixel_bytes as usize,
                pixels: Vec::new(),
            });
            let detail = format!(
                "frame-begin hwnd={hwnd} \
                 rail_surface={rail_surface} seq={seq} \
                 geometry={x},{y} {w}x{h} format={format} \
                 pixel-bytes={pixel_bytes} \
                 checksum={checksum:08x} \
                 transport=chunked-native staged=0");
            st.accept(verb, 1, &detail)
        }
        FRAME_VERB_FRAME_CHUNK => {
            let (hwnd, seq, offset) =
                (bu64(0), bu64(8), bu64(16));
            if hwnd == 0 || seq == 0 {
                return bad;
            }
            let bytes = &body[24..];
            let Some(g) = st.staging.get(&hwnd) else {
                return st.refuse(verb, "no-staging");
            };
            if seq != g.seq {
                return st.refuse(verb, "staging-mismatch");
            }
            if offset != g.pixels.len() as u64
                || g.pixels.len() + bytes.len()
                    > g.pixel_bytes
            {
                st.staging.remove(&hwnd);
                return st.refuse(
                    verb, "chunk-offset-mismatch");
            }
            let g = st.staging.get_mut(&hwnd).unwrap();
            g.pixels.extend_from_slice(bytes);
            let detail = format!(
                "frame-chunk hwnd={hwnd} seq={seq} \
                 offset={offset} chunk-bytes={} staged={} \
                 pixel-bytes={}",
                bytes.len(), g.pixels.len(), g.pixel_bytes);
            st.accept(verb, 1, &detail)
        }
        FRAME_VERB_FRAME_FINISH => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            if hwnd == 0 || seq == 0 {
                return bad;
            }
            let Some(g) = st.staging.get(&hwnd) else {
                return st.refuse(verb, "no-staging");
            };
            if seq != g.seq {
                return st.refuse(verb, "staging-mismatch");
            }
            let g = st.staging.remove(&hwnd).unwrap();
            if g.pixels.len() != g.pixel_bytes
                || frame_checksum(&g.pixels) != g.checksum
            { return st.refuse(verb, "torn-frame"); }
            if let Some(surf) =
                st.presenter.surfaces.get(&hwnd)
            {
                if seq < surf.seq {
                    return st.refuse(verb, "stale-seq");
                }
                if seq == surf.seq {
                    if g.checksum == surf.checksum
                        && g.w == surf.w && g.h == surf.h
                        && g.x == surf.x && g.y == surf.y
                        && g.format == surf.format
                    {
                        let surf = st.presenter.surfaces
                            .get_mut(&hwnd).unwrap();
                        surf.duplicates += 1;
                        let detail = format!(
                            "frame-duplicate hwnd={hwnd} \
                             seq={seq} duplicates={} \
                             repainted=0 \
                             checksum={:08x}",
                            surf.duplicates, g.checksum);
                        return st.accept(verb, 1, &detail);
                    }
                    return st.refuse(
                        verb, "duplicate-seq-conflict");
                }
            }
            let frames = st.presenter.surfaces.get(&hwnd)
                .map(|s| s.frames + 1).unwrap_or(1);
            let duplicates = st.presenter.surfaces
                .get(&hwnd).map(|s| s.duplicates)
                .unwrap_or(0);
            let (x, y, w, h, format, rail_surface,
                 checksum) = (g.x, g.y, g.w, g.h,
                 g.format, g.rail_surface, g.checksum);
            st.presenter.surfaces.insert(hwnd,
                PresentedSurface {
                    seq, x, y, w, h, format,
                    rail_surface, checksum,
                    pixels: g.pixels, frames, duplicates,
                });
            let (nonzero, _, corner, center) =
                st.presenter.pixel_read(hwnd).unwrap();
            let detail = format!(
                "frame hwnd={hwnd} \
                 rail_surface={rail_surface} seq={seq} \
                 geometry={x},{y} {w}x{h} \
                 format={format} dirty=1 \
                 transport=chunked-native \
                 nonzero-pixels={nonzero} \
                 checksum={checksum:08x} \
                 corner-bgra={corner:?} \
                 center-bgra={center:?} frames={frames}");
            st.accept(verb, 1, &detail)
        }
        FRAME_VERB_FRAME_ABORT => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            if hwnd == 0 || seq == 0 {
                return bad;
            }
            let Some(g) = st.staging.get(&hwnd) else {
                return st.refuse(verb, "no-staging");
            };
            if seq != g.seq {
                return st.refuse(verb, "staging-mismatch");
            }
            let g = st.staging.remove(&hwnd).unwrap();
            let detail = format!(
                "frame-abort hwnd={hwnd} seq={seq} \
                 discarded={} pixel-bytes={}",
                g.pixels.len(), g.pixel_bytes);
            st.accept(verb, 1, &detail)
        }
        FRAME_VERB_PULL_CHUNK => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            let (want_checksum, reserved) =
                (bu32(16), bu32(20));
            let offset = bu64(24);
            let (len, reserved2) = (bu32(32), bu32(36));
            if hwnd == 0 || seq == 0 || reserved != 0
                || reserved2 != 0
            { return bad; }
            let Some(surf) =
                st.presenter.surfaces.get(&hwnd) else {
                return st.refuse(verb, "unknown-surface");
            };
            if seq != surf.seq
                || want_checksum != surf.checksum
            { return st.refuse(verb, "pixel-drift"); }
            if len == 0 || len as usize > FRAME_CHUNK_MAX
                || offset > surf.pixels.len() as u64
                || offset + len as u64
                    > surf.pixels.len() as u64
            { return st.refuse(verb, "chunk-out-of-range"); }
            let (nonzero, _, _, _) =
                st.presenter.pixel_read(hwnd).unwrap();
            let detail = format!(
                "pull bound sid={} session={} \
                 profile={} established=false\n\
                 pixels hwnd={hwnd} \
                 rail_surface={} seq={seq} \
                 geometry={},{} {}x{} format={} \
                 nonzero-pixels={nonzero} \
                 checksum={:08x} pixel-bytes={}\n\
                 chunk hwnd={hwnd} seq={seq} \
                 offset={offset} chunk-bytes={len}",
                bound.sid, bound.session, bound.profile,
                surf.rail_surface, surf.x, surf.y, surf.w,
                surf.h, surf.format, surf.checksum,
                surf.pixels.len());
            let text = st.render(
                "frame-input verb=pull-chunk", &detail);
            let (status, mut reply) =
                frame_input_reply(true, verb, 1, &text);
            reply.extend_from_slice(
                &st.presenter.surfaces[&hwnd].pixels
                    [offset as usize
                     ..offset as usize + len as usize]);
            (status, reply)
        }
        FRAME_VERB_CURSOR => {
            let (hwnd, seq) = (bu64(0), bu64(8));
            let shape = bu32(16);
            if hwnd == 0 || seq == 0 || bu32(20) != 0
                || bu32(24) != 0 || bu32(28) != 0 {
                return bad;
            }
            let Some(name) = cursor_shape_name(shape)
            else {
                return st.refuse(
                    verb, "unknown-cursor-shape");
            };
            if !shell.wins.contains_key(
                &format!("hwnd:{hwnd}")) {
                return st.refuse(verb, "unknown-window");
            }
            if let Some(&(lseq, lshape)) =
                st.cursors.get(&hwnd) {
                if seq < lseq {
                    return st.refuse(
                        verb, "stale-cursor-seq");
                }
                if seq == lseq {
                    if shape == lshape {
                        let detail = format!(
                            "cursor-duplicate hwnd={hwnd} \
                             seq={seq} shape={shape} \
                             name={name} reapplied=0");
                        return st.accept(verb, 1, &detail);
                    }
                    return st.refuse(
                        verb, "duplicate-cursor-seq-conflict");
                }
            }
            st.cursors.insert(hwnd, (seq, shape));
            let detail = format!(
                "cursor hwnd={hwnd} seq={seq} \
                 shape={shape} name={name}");
            st.accept(verb, 1, &detail)
        }
        _ => {
            // Close reset: cursor truth for a window no
            // longer in svc86 truth is purged, never
            // rendered stale to a presenter.
            st.cursors.retain(|hwnd, _| shell.wins
                .contains_key(&format!("hwnd:{hwnd}")));
            // Same close reset for pressed-key truth.
            st.keys_down.retain(|hwnd, _| shell.wins
                .contains_key(&format!("hwnd:{hwnd}")));
            // Same close reset for pressed-button truth.
            st.buttons_down.retain(|hwnd, _| shell.wins
                .contains_key(&format!("hwnd:{hwnd}")));
            let mut lines = vec![format!(
                "snapshot bound sid={} session={} \
                 profile={} established=false",
                bound.sid, bound.session, bound.profile)];
            for (hwnd, s) in &st.presenter.surfaces {
                let (nonzero, _, _, _) =
                    st.presenter.pixel_read(*hwnd).unwrap();
                lines.push(format!(
                    "surface hwnd={hwnd} \
                     rail_surface={} seq={} geometry={},{} \
                     {}x{} format={} nonzero-pixels={nonzero} \
                     checksum={:08x} frames={} duplicates={}",
                    s.rail_surface, s.seq, s.x, s.y, s.w,
                    s.h, s.format, s.checksum, s.frames,
                    s.duplicates));
            }
            for (hwnd, (seq, shape)) in &st.cursors {
                lines.push(format!(
                    "cursor hwnd={hwnd} seq={seq} \
                     shape={shape} name={}",
                    cursor_shape_name(*shape).unwrap()));
            }
            for (hwnd, set) in &st.keys_down {
                if set.is_empty() {
                    continue;
                }
                let codes: Vec<String> = set.iter()
                    .map(|(vk, ext)| if *ext {
                        format!("{vk}e")
                    } else {
                        format!("{vk}")
                    }).collect();
                lines.push(format!(
                    "keys-down hwnd={hwnd} count={} \
                     codes={}",
                    set.len(), codes.join(",")));
            }
            for (hwnd, set) in &st.buttons_down {
                if set.is_empty() {
                    continue;
                }
                let codes: Vec<String> = set.iter()
                    .map(|code| format!("{code}"))
                    .collect();
                lines.push(format!(
                    "buttons-down hwnd={hwnd} count={} \
                     codes={}",
                    set.len(), codes.join(",")));
            }
            let count = st.presenter.surfaces.len() as u32;
            st.accept(verb, count, &lines.join("\n"))
        }
    }
}

pub const REG_ENUM_VERSION: u32 = 1;
pub const REG_ENUM_HDR_SIZE: usize = 24;
pub const REG_ENUM_SUBKEYS: u32 = 1;
pub const REG_ENUM_VALUES: u32 = 2;
pub const REG_ENUM_MAX_COUNT: u32 = 256;
pub const REG_ENUM_MAX_NAME: usize = 1024;
pub const REG_ENUM_HAS_MORE: u32 = 1;
pub const REG_ENUM_VALIDATED: u32 = 2;
pub const REG_ENUM_FLAGS_KNOWN: u32 = REG_ENUM_HAS_MORE | REG_ENUM_VALIDATED;
pub const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
pub const SVC_DOTNET_ACTIVATE: u32 = 60;
pub const SVC_DOTNET_INVOKE: u32 = 61;
pub const SVC_DOTNET_RELEASE: u32 = 62;
pub const SVC_DOTNET_PING: u32 = 63;
/// Channel liveness, new in the free 70-99 block.
pub const SVC_SEAT_PING: u32 = 70;
/// Window list (unity/rail stub shape): empty payload, response
/// data is "hwnd<TAB>pid<TAB>title\n" lines for visible titled
/// guest windows. Oversize list fails closed in the guest with
/// STATUS_BUFFER_TOO_SMALL, never truncated.
pub const SVC_WINDOW_LIST: u32 = 71;
/// Surface list stub: empty payload, response data is
/// "hwnd<TAB>pid<TAB>x<TAB>y<TAB>w<TAB>h<TAB>format<TAB>shm_id
/// <TAB>title\n" lines for the service-71 windows with real
/// geometry. shm_id 0 = no shared buffer yet (host falls back
/// to RAIL/dirty-rect). Oversize fails closed in the guest.
pub const SVC_SURFACE_LIST: u32 = 72;
/// Doorbell poll: payload version u32=1, since_seq u32 (host's
/// last seen seq, 0 = unknown), name_len u32, event name bytes
/// (empty = no event check). Guest hashes its service-71
/// window list and bumps seq only on a real change, and
/// wait-checks the named event, one round trip. Response 20
/// bytes: seq, flags, window_count, hash, event_state (u32 LE
/// each). Flags bit0 changed vs since_seq (re-list 71/72),
/// bit1 event signaled, bit2 baseline (first poll this
/// answerer lifetime). event_state 0 none / 1 not-yet /
/// 2 signaled. Answerer restart resets seq; mismatch still
/// sets bit0 so the host re-lists instead of going stale.
pub const SVC_DOORBELL: u32 = 73;
pub const DOORBELL_VERSION: u32 = 1;
pub const DOORBELL_SIZE: usize = 20;
pub const DOORBELL_CHANGED: u32 = 1;
pub const DOORBELL_EVENT_SIGNALED: u32 = 2;
pub const DOORBELL_BASELINE: u32 = 4;
pub const DOORBELL_EVENT_NONE: u32 = 0;
pub const DOORBELL_EVENT_NOT_YET: u32 = 1;
pub const DOORBELL_EVENT_SIGNALED_STATE: u32 = 2;

/// Parsed SVC_DOORBELL response.
#[derive(Debug, PartialEq)]
pub struct Doorbell {
    pub seq: u32,
    pub flags: u32,
    pub window_count: u32,
    pub hash: u32,
    pub event_state: u32,
}

impl Doorbell {
    pub fn changed(&self) -> bool { self.flags & DOORBELL_CHANGED != 0 }
    pub fn baseline(&self) -> bool { self.flags & DOORBELL_BASELINE != 0 }
    pub fn event_signaled(&self) -> bool {
        self.event_state == DOORBELL_EVENT_SIGNALED_STATE
    }
}

/// Parse the 20-byte doorbell response. Wrong length, seq 0
/// (reserved for "unknown"), unknown flag bits, bad
/// event_state, or flag/state disagreement = None, fail closed.
pub fn parse_doorbell(data: &[u8]) -> Option<Doorbell> {
    if data.len() != DOORBELL_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    let d = Doorbell { seq: f(0), flags: f(1), window_count: f(2),
                       hash: f(3), event_state: f(4) };
    if d.seq == 0
        || d.flags & !(DOORBELL_CHANGED | DOORBELL_EVENT_SIGNALED
                       | DOORBELL_BASELINE) != 0
        || d.event_state > DOORBELL_EVENT_SIGNALED_STATE
        || (d.flags & DOORBELL_EVENT_SIGNALED != 0) != d.event_signaled()
    {
        return None;
    }
    Some(d)
}
/// Input injection stub: 32-byte payload (version u32=1, hwnd
/// u64, kind u32, x i32, y i32 guest screen px, code u32,
/// flags u32), guest injects via SendInput, response u32 LE
/// injected count. Kinds 1 move / 2 button (code L/R/M/X1/X2=0/1/2/3/4) /
/// 3 wheel (code = signed delta) / 4 key (code = VK 1..255).
/// Flags bit0 down, bit1 up (exactly one for button/key),
/// bit2 extended key, bit3 horizontal wheel (kind 3 only,
/// positive delta = right, WM_MOUSEHWHEEL shape), bit4
/// key repeat (kind 4 down only, pressed VK only),
/// 8 char-text (code = Unicode scalar, x/y/flags 0;
/// guest KEYEVENTF_UNICODE -> VK_PACKET/WM_CHAR, for
/// composed/non-ASCII text no VK carries), 9 focus-
/// request (x/y/code/flags 0, hwnd required, exempt
/// from focused gate, guest foregrounds verified),
/// 10 close-request (x/y/code/flags 0, hwnd required,
/// exempt from focused gate, guest posts WM_CLOSE;
/// app may prompt/refuse, svc86 win-remove is truth),
/// 11 resize-request (x=width y=height 1..=8192,
/// code/flags 0, hwnd required, exempt from focused
/// gate, guest SetWindowPos no-move/no-zorder/
/// no-activate; app min/max may clamp, frame/svc86
/// geometry is truth, intent never fakes size),
/// 12 maximize-request / 13 unmaximize-request
/// (x/y/code/flags 0, hwnd required, exempt from
/// focused gate, guest ShowWindow SW_MAXIMIZE /
/// SW_RESTORE verified IsZoomed / not-IsZoomed+
/// not-IsIconic; svc86 max= is truth, intent never
/// fakes maximized), 14 fullscreen-request / 15
/// unfullscreen-request (x/y/code/flags 0, hwnd
/// required, exempt from focused gate, guest saves
/// style+placement, strips caption/thickframe/
/// min/max/sysmenu, SetWindowPos covers rcMonitor
/// verified exact / restores saved verified
/// not-fullscreen; svc86 fs= is truth from the
/// guest agent's next poll, intent never fakes
/// fullscreen).
/// hwnd 0 = current focus/pointer.
pub const SVC_INPUT: u32 = 74;
pub const INPUT_VERSION: u32 = 1;
pub const INPUT_SIZE: usize = 32;
pub const INPUT_MOUSE_MOVE: u32 = 1;
pub const INPUT_MOUSE_BUTTON: u32 = 2;
pub const INPUT_MOUSE_WHEEL: u32 = 3;
pub const INPUT_KEY: u32 = 4;
/// Pointer left the host surface (WM_MOUSELEAVE shape);
/// code/flags pinned 0, x/y = last inside position.
pub const INPUT_MOUSE_LEAVE: u32 = 5;
/// Keyboard focus lost host-side: release every pressed
/// key guest-side (SendInput KEYUP all); x/y/code/flags
/// pinned 0. Seat-tracked pressed set clears; exempt
/// from the svc87 focused gate (known window only).
pub const INPUT_KEY_RELEASE_ALL: u32 = 6;
/// Pointer/focus lost host-side with a button held:
/// release every pressed button guest-side (SendInput
/// button-up all); x/y/code/flags pinned 0.
/// Seat-tracked pressed set clears; exempt from the
/// svc87 focused gate (known window only).
pub const INPUT_BUTTON_RELEASE_ALL: u32 = 7;
/// Char-text: one Unicode scalar value (0x20..=0x10FFFF
/// except 0x7F and surrogates D800..DFFF; controls ride
/// kind 4 VKs), x/y/flags pinned 0, focused gate exact,
/// no pressed truth. Guest SendInputs KEYEVENTF_UNICODE
/// down/up per UTF-16 unit (wVk=0, wScan=unit).
pub const INPUT_CHAR_TEXT: u32 = 8;
/// Focus-request: host focus gain (wl_keyboard enter)
/// for a known window, x/y/code/flags pinned 0, hwnd
/// required. Exempt from svc87 focused gate (target
/// is unfocused by definition); seat focused truth
/// unchanged -- guest foregrounds verified exact and
/// svc86 originates the real flip, intent never fakes.
pub const INPUT_FOCUS_REQUEST: u32 = 9;
/// Close-request: host X button (xdg_toplevel close /
/// popup done) for a known window, x/y/code/flags
/// pinned 0, hwnd required. Exempt from svc87 focused
/// gate (X on an unfocused window still closes); seat
/// window truth unchanged -- guest posts WM_CLOSE
/// exact (ask, never force; app may prompt/refuse)
/// and svc86 originates win-remove only when the
/// window is really gone, intent never fakes close.
pub const INPUT_CLOSE_REQUEST: u32 = 10;
/// Resize-request: host toplevel configure size
/// (KWin drag-resize / maximize configure) for a
/// known window, x=width y=height each 1..=8192
/// (frame native max dim; bigger could not paint),
/// code/flags pinned 0, hwnd required. Exempt from
/// svc87 focused gate (host resizes unfocused too);
/// seat geometry truth unchanged -- guest
/// SetWindowPos(SWP_NOMOVE|NOZORDER|NOACTIVATE)
/// exact, app WM_GETMINMAXINFO may clamp, next
/// frame/svc86 poll originates real geometry.
/// Undrained tail resize same hwnd coalesces in
/// place like hover move (configure storm).
pub const INPUT_RESIZE_REQUEST: u32 = 11;
/// Maximize-request: host toplevel configure
/// maximized state flip (KWin maximize) for a known
/// window, x/y/code/flags pinned 0, hwnd required.
/// Exempt from svc87 focused gate (host maximizes
/// unfocused too); seat maximized truth unchanged --
/// guest ShowWindow(SW_MAXIMIZE) verified IsZoomed
/// exact, next svc86 poll originates max=1. Distinct
/// from task-menu pending kind 12 (shell intent
/// channel); this is presenter configure truth.
pub const INPUT_MAXIMIZE_REQUEST: u32 = 12;
/// Unmaximize-request: host configure maximized
/// state cleared for a window this presenter saw
/// maximized, x/y/code/flags pinned 0, hwnd
/// required, exempt like kind 12; guest
/// ShowWindow(SW_RESTORE) verified not-IsZoomed
/// and not-IsIconic, svc86 max=0 is truth.
pub const INPUT_UNMAXIMIZE_REQUEST: u32 = 13;
/// Fullscreen-request: host toplevel configure
/// fullscreen state flip for a known window,
/// x/y/code/flags pinned 0, hwnd required. Exempt
/// from svc87 focused gate; seat truth unchanged --
/// guest style-strip + rcMonitor cover verified
/// exact, next svc86 poll originates fs=1.
/// Distinct from shell pending kind 14 (pin intent
/// channel); this is presenter configure truth.
pub const INPUT_FULLSCREEN_REQUEST: u32 = 14;
/// Unfullscreen-request: host configure fullscreen
/// state cleared for a window this presenter saw
/// fullscreen, x/y/code/flags pinned 0, hwnd
/// required, exempt like kind 14; guest restores
/// saved style+placement verified not-fullscreen,
/// svc86 fs=0 is truth.
pub const INPUT_UNFULLSCREEN_REQUEST: u32 = 15;
pub const INPUT_FLAG_DOWN: u32 = 1;
pub const INPUT_FLAG_UP: u32 = 2;
pub const INPUT_FLAG_EXTENDED: u32 = 4;
/// Wheel kind only: horizontal axis (WM_MOUSEHWHEEL,
/// positive delta = right); absent = vertical.
pub const INPUT_FLAG_HORIZONTAL: u32 = 8;
/// Key kind only, down only: host-synthesized repeat
/// of a VK already pressed (wl_keyboard repeat_info
/// timer host-side). Seat queues it only while the
/// VK is in pressed truth (refusal repeat-not-pressed
/// otherwise); guest SendInputs another KEYDOWN.
pub const INPUT_FLAG_REPEAT: u32 = 16;

/// One service-74 input event. code is button index, wheel
/// delta (as i32 bits), or virtual-key, per kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputEvent {
    pub hwnd: u64,
    pub kind: u32,
    pub x: i32,
    pub y: i32,
    pub code: u32,
    pub flags: u32,
}

impl InputEvent {
    pub fn mouse_move(hwnd: u64, x: i32, y: i32) -> Self {
        InputEvent { hwnd, kind: INPUT_MOUSE_MOVE, x, y, code: 0, flags: 0 }
    }
    pub fn mouse_button(hwnd: u64, x: i32, y: i32, button: u32, down: bool) -> Self {
        InputEvent { hwnd, kind: INPUT_MOUSE_BUTTON, x, y, code: button,
                     flags: if down { INPUT_FLAG_DOWN } else { INPUT_FLAG_UP } }
    }
    pub fn mouse_wheel(hwnd: u64, x: i32, y: i32,
                       delta: i32, horizontal: bool) -> Self {
        InputEvent { hwnd, kind: INPUT_MOUSE_WHEEL, x, y,
                     code: delta as u32,
                     flags: if horizontal {
                         INPUT_FLAG_HORIZONTAL } else { 0 } }
    }
    pub fn mouse_leave(hwnd: u64, x: i32, y: i32) -> Self {
        InputEvent { hwnd, kind: INPUT_MOUSE_LEAVE, x, y,
                     code: 0, flags: 0 }
    }
    pub fn key_release_all(hwnd: u64) -> Self {
        InputEvent { hwnd, kind: INPUT_KEY_RELEASE_ALL,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn button_release_all(hwnd: u64) -> Self {
        InputEvent { hwnd,
                     kind: INPUT_BUTTON_RELEASE_ALL,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn key(hwnd: u64, vk: u32, down: bool) -> Self {
        InputEvent { hwnd, kind: INPUT_KEY, x: 0, y: 0, code: vk,
                     flags: if down { INPUT_FLAG_DOWN } else { INPUT_FLAG_UP } }
    }
    pub fn key_repeat(hwnd: u64, vk: u32) -> Self {
        InputEvent { hwnd, kind: INPUT_KEY, x: 0, y: 0, code: vk,
                     flags: INPUT_FLAG_DOWN | INPUT_FLAG_REPEAT }
    }
    pub fn char_text(hwnd: u64, codepoint: u32) -> Self {
        InputEvent { hwnd, kind: INPUT_CHAR_TEXT,
                     x: 0, y: 0, code: codepoint, flags: 0 }
    }
    pub fn focus_request(hwnd: u64) -> Self {
        InputEvent { hwnd, kind: INPUT_FOCUS_REQUEST,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn close_request(hwnd: u64) -> Self {
        InputEvent { hwnd, kind: INPUT_CLOSE_REQUEST,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn resize_request(hwnd: u64, width: i32,
                          height: i32) -> Self {
        InputEvent { hwnd,
                     kind: INPUT_RESIZE_REQUEST,
                     x: width, y: height,
                     code: 0, flags: 0 }
    }
    pub fn maximize_request(hwnd: u64) -> Self {
        InputEvent { hwnd,
                     kind: INPUT_MAXIMIZE_REQUEST,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn unmaximize_request(hwnd: u64) -> Self {
        InputEvent { hwnd,
                     kind: INPUT_UNMAXIMIZE_REQUEST,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn fullscreen_request(hwnd: u64) -> Self {
        InputEvent { hwnd,
                     kind: INPUT_FULLSCREEN_REQUEST,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    pub fn unfullscreen_request(hwnd: u64) -> Self {
        InputEvent { hwnd,
                     kind: INPUT_UNFULLSCREEN_REQUEST,
                     x: 0, y: 0, code: 0, flags: 0 }
    }
    /// Client-side validation mirroring the guest core; invalid
    /// events never reach the wire. None = fail closed.
    pub fn encode(&self) -> Option<[u8; INPUT_SIZE]> {
        if !(-32768..=65535).contains(&self.x) || !(-32768..=65535).contains(&self.y) {
            return None;
        }
        let ok = match self.kind {
            INPUT_MOUSE_MOVE | INPUT_MOUSE_LEAVE =>
                self.code == 0 && self.flags == 0,
            INPUT_KEY_RELEASE_ALL
            | INPUT_BUTTON_RELEASE_ALL =>
                self.x == 0 && self.y == 0
                    && self.code == 0 && self.flags == 0,
            INPUT_FOCUS_REQUEST | INPUT_CLOSE_REQUEST
            | INPUT_MAXIMIZE_REQUEST
            | INPUT_UNMAXIMIZE_REQUEST
            | INPUT_FULLSCREEN_REQUEST
            | INPUT_UNFULLSCREEN_REQUEST =>
                self.hwnd != 0 && self.x == 0
                    && self.y == 0 && self.code == 0
                    && self.flags == 0,
            INPUT_RESIZE_REQUEST =>
                self.hwnd != 0
                    && (1..=8192).contains(&self.x)
                    && (1..=8192).contains(&self.y)
                    && self.code == 0 && self.flags == 0,
            INPUT_CHAR_TEXT =>
                self.x == 0 && self.y == 0
                    && self.flags == 0
                    && (0x20..=0x10ffff).contains(&self.code)
                    && self.code != 0x7f
                    && !(0xd800..=0xdfff).contains(&self.code),
            INPUT_MOUSE_BUTTON => self.code <= 4
                && (self.flags == INPUT_FLAG_DOWN || self.flags == INPUT_FLAG_UP),
            INPUT_MOUSE_WHEEL => {
                let d = self.code as i32;
                matches!(self.flags, 0 | INPUT_FLAG_HORIZONTAL)
                    && d != 0 && (-12000..=12000).contains(&d)
            }
            INPUT_KEY => (1..=255).contains(&self.code)
                && self.flags & !(INPUT_FLAG_DOWN | INPUT_FLAG_UP
                    | INPUT_FLAG_EXTENDED | INPUT_FLAG_REPEAT) == 0
                && ((self.flags & INPUT_FLAG_DOWN) != 0)
                    != ((self.flags & INPUT_FLAG_UP) != 0)
                && (self.flags & INPUT_FLAG_REPEAT == 0
                    || self.flags & INPUT_FLAG_DOWN != 0),
            _ => false,
        };
        if !ok {
            return None;
        }
        let mut out = [0u8; INPUT_SIZE];
        out[0..4].copy_from_slice(&INPUT_VERSION.to_le_bytes());
        out[4..12].copy_from_slice(&self.hwnd.to_le_bytes());
        out[12..16].copy_from_slice(&self.kind.to_le_bytes());
        out[16..20].copy_from_slice(&self.x.to_le_bytes());
        out[20..24].copy_from_slice(&self.y.to_le_bytes());
        out[24..28].copy_from_slice(&self.code.to_le_bytes());
        out[28..32].copy_from_slice(&self.flags.to_le_bytes());
        Some(out)
    }
}

/// One parsed SVC_SURFACE_LIST line.
#[derive(Debug, PartialEq)]
pub struct SurfaceInfo {
    pub hwnd: u64,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub format: String,
    pub shm_id: u64,
    pub title: String,
}

/// Parse surface-list response data. Empty data = empty list.
/// Any malformed line = None, fail closed: host must never
/// compose from a half-parsed surface set.
pub fn parse_surface_list(data: &[u8]) -> Option<Vec<SurfaceInfo>> {
    let text = std::str::from_utf8(data).ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.splitn(9, '\t').collect();
        if f.len() != 9 {
            return None;
        }
        out.push(SurfaceInfo {
            hwnd: f[0].parse().ok()?,
            pid: f[1].parse().ok()?,
            x: f[2].parse().ok()?,
            y: f[3].parse().ok()?,
            w: f[4].parse().ok()?,
            h: f[5].parse().ok()?,
            format: f[6].to_string(),
            shm_id: f[7].parse().ok()?,
            title: f[8].to_string(),
        });
    }
    Some(out)
}
/// Window state: 36-byte request (version u32=1, hwnd u64
/// nonzero, op u32, x/y/w/h i32, flags u32=0), 32-byte reply
/// (hwnd u64, state flags u32, x/y/w/h i32, pid u32). Ops:
/// 1 query, 2 move/resize (w/h 1..=65535), 3 minimize,
/// 4 maximize, 5 restore, 6 close (WM_CLOSE posted, reply is
/// pre-close snapshot + CLOSING flag; app may refuse).
/// Non-move ops carry zero geometry. Guest DWM/win32k stays
/// authoritative (SetWindowPos no-zorder/no-activate,
/// ShowWindow); reply is the guest's re-read real state.
pub const SVC_WINDOW_STATE: u32 = 75;
pub const STATE_VERSION: u32 = 1;
pub const STATE_REQ_SIZE: usize = 36;
pub const STATE_RESP_SIZE: usize = 32;
pub const STATE_QUERY: u32 = 1;
pub const STATE_MOVE_RESIZE: u32 = 2;
pub const STATE_MINIMIZE: u32 = 3;
pub const STATE_MAXIMIZE: u32 = 4;
pub const STATE_RESTORE: u32 = 5;
pub const STATE_CLOSE: u32 = 6;
pub const STATE_FLAG_VISIBLE: u32 = 1;
pub const STATE_FLAG_MINIMIZED: u32 = 2;
pub const STATE_FLAG_MAXIMIZED: u32 = 4;
pub const STATE_FLAG_FOREGROUND: u32 = 8;
pub const STATE_FLAG_CLOSING: u32 = 16;

/// Parsed SVC_WINDOW_STATE reply.
#[derive(Debug, PartialEq)]
pub struct WindowState {
    pub hwnd: u64,
    pub flags: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub pid: u32,
}

impl WindowState {
    pub fn visible(&self) -> bool { self.flags & STATE_FLAG_VISIBLE != 0 }
    pub fn minimized(&self) -> bool { self.flags & STATE_FLAG_MINIMIZED != 0 }
    pub fn maximized(&self) -> bool { self.flags & STATE_FLAG_MAXIMIZED != 0 }
    pub fn foreground(&self) -> bool { self.flags & STATE_FLAG_FOREGROUND != 0 }
    pub fn closing(&self) -> bool { self.flags & STATE_FLAG_CLOSING != 0 }
}

/// Parse the 32-byte state reply. Wrong length, hwnd 0,
/// unknown flag bits, or negative size = None, fail closed.
pub fn parse_window_state(data: &[u8]) -> Option<WindowState> {
    if data.len() != STATE_RESP_SIZE {
        return None;
    }
    let u32le = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    let i32le = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    let s = WindowState {
        hwnd: u64::from_le_bytes(data[0..8].try_into().unwrap()),
        flags: u32le(8),
        x: i32le(12), y: i32le(16), w: i32le(20), h: i32le(24),
        pid: u32le(28),
    };
    if s.hwnd == 0 || s.w < 0 || s.h < 0
        || s.flags & !(STATE_FLAG_VISIBLE | STATE_FLAG_MINIMIZED
                       | STATE_FLAG_MAXIMIZED | STATE_FLAG_FOREGROUND
                       | STATE_FLAG_CLOSING) != 0
    {
        return None;
    }
    Some(s)
}
pub const REV_NT_QUERY_VERSION: u32 = 101;
pub const REV_DOTNET_EVENT: u32 = 103;

/// Parsed SVC_GPU_QUERY_ADAPTER response.
#[derive(Debug, PartialEq)]
pub struct GpuAdapter {
    pub vendor: u32,
    pub device: u32,
    pub wddm: (u32, u32),
    pub vram_mb: u32,
    pub flags: u32,
    pub name: String,
    pub driver: String,
}

/// Parse the 168-byte adapter struct. Wrong length = None,
/// fail closed; name/driver are NUL-padded ASCII.
pub fn parse_gpu_adapter(data: &[u8]) -> Option<GpuAdapter> {
    if data.len() != ADAPTER_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    let text = |off: usize| {
        let raw = &data[off..off + 64];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(64);
        String::from_utf8_lossy(&raw[..end]).into_owned()
    };
    Some(GpuAdapter {
        vendor: f(0),
        device: f(1),
        wddm: (f(6), f(7)),
        vram_mb: f(8),
        flags: f(9),
        name: text(40),
        driver: text(104),
    })
}

/// Parsed service-76 response. Caps fields are zero unless
/// the matching bit is in caps_known_mask.
#[derive(Debug, PartialEq)]
pub struct GpuAdapterCaps {
    pub vendor: u32,
    pub device: u32,
    pub subsys: u32,
    pub revision: u32,
    pub vram_mb: u32,
    pub wddm: (u32, u32),
    pub flags: u32,
    pub caps_known_mask: u32,
    pub caps_unknown_mask: u32,
    pub d3d_feature_level: u32,
    pub vulkan_api_version: u32,
    pub shader_model: u32,
    pub ray_tracing: u32,
    pub name: String,
    pub driver: String,
}

impl GpuAdapterCaps {
    pub fn cap_known(&self, cap: u32) -> bool {
        self.caps_known_mask & cap != 0
    }
}

/// Parse the 200-byte service-76 response, fail closed: wrong
/// length/version/struct_size, zero vendor/device/vram, unknown
/// flag or caps bits, known/unknown overlap, a nonzero caps
/// value without its known bit (invented cap), ray_tracing
/// > 1, reserved nonzero, or empty/non-printable name/driver
/// all return None.
pub fn parse_gpu_adapter_caps(data: &[u8]) -> Option<GpuAdapterCaps> {
    if data.len() != GPU_CAPS_RESP_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    if f(0) != GPU_CAPS_VERSION || f(1) as usize != GPU_CAPS_RESP_SIZE {
        return None;
    }
    let text = |off: usize| -> Option<String> {
        let raw = &data[off..off + 64];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(64);
        if end == 0 || !raw[..end].iter().all(|&b| (0x20..=0x7e).contains(&b))
            || raw[end..].iter().any(|&b| b != 0)
        {
            return None;
        }
        Some(String::from_utf8_lossy(&raw[..end]).into_owned())
    };
    let c = GpuAdapterCaps {
        vendor: f(2), device: f(3), subsys: f(4), revision: f(5),
        vram_mb: f(6), wddm: (f(7), f(8)), flags: f(9),
        caps_known_mask: f(10), caps_unknown_mask: f(11),
        d3d_feature_level: f(12), vulkan_api_version: f(13),
        shader_model: f(14), ray_tracing: f(15),
        name: text(72)?, driver: text(136)?,
    };
    let caps = [
        (GPU_CAP_D3D_FEATURE_LEVEL, c.d3d_feature_level),
        (GPU_CAP_VULKAN_API, c.vulkan_api_version),
        (GPU_CAP_SHADER_MODEL, c.shader_model),
        (GPU_CAP_RAY_TRACING, c.ray_tracing),
    ];
    if c.vendor == 0 || c.device == 0 || c.vram_mb == 0
        || c.flags & !GPU_FLAGS_KNOWN != 0
        || (c.caps_known_mask | c.caps_unknown_mask) & !GPU_CAPS_ALL != 0
        || c.caps_known_mask & c.caps_unknown_mask != 0
        || c.ray_tracing > 1
        || f(16) != 0 || f(17) != 0
        || caps.iter().any(|(bit, v)| *v != 0 && c.caps_known_mask & bit == 0)
    {
        return None;
    }
    Some(c)
}

/// Host avgpu source of truth for service 76: build the
/// response for a requested caps_mask. Identity is the real
/// host card shape (GTX 1060 3GB); every cap answers unknown
/// (known mask 0, value 0) until a host probe/Vulkan query is
/// wired in. Bad mask (0 or unknown bits) = None, fail closed.
pub fn host_gpu_adapter_caps(caps_mask: u32) -> Option<[u8; GPU_CAPS_RESP_SIZE]> {
    if caps_mask == 0 || caps_mask & !GPU_CAPS_ALL != 0 {
        return None;
    }
    let fields: [u32; 18] = [
        GPU_CAPS_VERSION, GPU_CAPS_RESP_SIZE as u32,
        0x10DE, 0x1C02, 0, 0, 3072, 3, 1,
        GPU_FLAG_HOST_PCI_IDENTITY | GPU_FLAG_HOST_ANSWERED,
        0, caps_mask, 0, 0, 0, 0, 0, 0,
    ];
    let mut out = [0u8; GPU_CAPS_RESP_SIZE];
    for (i, v) in fields.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out[72..72 + 23].copy_from_slice(b"NVIDIA GeForce GTX 1060");
    out[136..136 + 13].copy_from_slice(b"avgpu_umd.dll");
    Some(out)
}

/// Host-side answerer for a service-76 request payload, for
/// the reverse channel (guest stub asks, host avgpu answers)
/// and the loopback fake guest. Returns (status, data);
/// malformed payload = STATUS_INVALID_PARAMETER, no data.
pub fn answer_gpu_adapter_caps(payload: &[u8]) -> (i32, Vec<u8>) {
    if payload.len() != GPU_CAPS_REQ_SIZE
        || payload[0..4] != GPU_CAPS_VERSION.to_le_bytes()
    {
        return (STATUS_INVALID_PARAMETER, Vec::new());
    }
    let mask = u32::from_le_bytes(payload[4..8].try_into().unwrap());
    match host_gpu_adapter_caps(mask) {
        Some(resp) => (STATUS_OK, resp.to_vec()),
        None => (STATUS_INVALID_PARAMETER, Vec::new()),
    }
}


/// One service-77 command packet: opcode + u32 payload words.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuPacket {
    pub opcode: u32,
    pub words: Vec<u32>,
}

impl GpuPacket {
    pub fn nop() -> Self { GpuPacket { opcode: GPU_OP_NOP, words: vec![] } }
    pub fn clear(color_bgra: u32, depth_milli: u32, stencil: u32) -> Self {
        GpuPacket { opcode: GPU_OP_CLEAR,
                    words: vec![color_bgra, depth_milli, stencil, 0] }
    }
    pub fn draw(vertex_count: u32, instance_count: u32,
                first_vertex: u32, first_instance: u32,
                topology: u32) -> Self {
        GpuPacket { opcode: GPU_OP_DRAW,
                    words: vec![vertex_count, instance_count,
                                first_vertex, first_instance, topology, 0] }
    }
    pub fn dispatch(x: u32, y: u32, z: u32) -> Self {
        GpuPacket { opcode: GPU_OP_DISPATCH, words: vec![x, y, z] }
    }
    pub fn barrier(src_mask: u32, dst_mask: u32) -> Self {
        GpuPacket { opcode: GPU_OP_BARRIER, words: vec![src_mask, dst_mask] }
    }
}

/// FNV-1a32, same hash family as the doorbell window hash.
pub fn gpu_submit_checksum(packet_bytes: &[u8]) -> u32 {
    let mut h: u32 = 2166136261;
    for &b in packet_bytes {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

/// Validate a whole service-77 request payload. Returns
/// (queue_id, submit_id, packet_count, packets_len, checksum)
/// or None, fail closed: bad header, count/length mismatch,
/// truncated/oversize packet, unknown opcode, wrong payload
/// size for the opcode, out-of-range fields, nonzero reserved.
pub fn validate_gpu_submit(payload: &[u8])
    -> Option<(u32, u32, u32, u32, u32)>
{
    if payload.len() < GPU_SUBMIT_HDR_SIZE + 8 {
        return None;
    }
    let f = |o: usize| u32::from_le_bytes(payload[o..o + 4].try_into().unwrap());
    let (queue_id, submit_id, count, packets_len) = (f(4), f(8), f(12), f(16));
    if f(0) != GPU_SUBMIT_VERSION || queue_id == 0 || submit_id == 0
        || count == 0 || count > GPU_SUBMIT_MAX_PACKETS || f(20) != 0
        || packets_len as usize != payload.len() - GPU_SUBMIT_HDR_SIZE
    {
        return None;
    }
    let stream = &payload[GPU_SUBMIT_HDR_SIZE..];
    let mut off = 0usize;
    for _ in 0..count {
        if off + 8 > stream.len() {
            return None;
        }
        let g = |o: usize| u32::from_le_bytes(stream[o..o + 4].try_into().unwrap());
        let (opcode, plen) = (g(off), g(off + 4) as usize);
        if plen % 4 != 0 || plen > GPU_SUBMIT_MAX_PACKET_PAYLOAD as usize
            || off + 8 + plen > stream.len()
        {
            return None;
        }
        let w = |i: usize| g(off + 8 + i * 4);
        let ok = match opcode {
            GPU_OP_NOP => plen == 0,
            GPU_OP_CLEAR => plen == 16 && w(1) <= 1000 && w(2) <= 255 && w(3) == 0,
            GPU_OP_DRAW => plen == 24
                && (1..=16_000_000).contains(&w(0))
                && (1..=65535).contains(&w(1))
                && (1..=5).contains(&w(4)) && w(5) == 0,
            GPU_OP_DISPATCH => plen == 12
                && [w(0), w(1), w(2)].iter().all(|&v| (1..=65535).contains(&v))
                && w(0) as u64 * w(1) as u64 * w(2) as u64 <= 16_000_000,
            GPU_OP_BARRIER => plen == 8
                && w(0) != 0 && w(1) != 0
                && w(0) & !0x3F == 0 && w(1) & !0x3F == 0,
            _ => false,
        };
        if !ok {
            return None;
        }
        off += 8 + plen;
    }
    if off != stream.len() {
        return None;
    }
    Some((queue_id, submit_id, count, packets_len,
          gpu_submit_checksum(stream)))
}

/// Parsed service-77 response.
#[derive(Debug, PartialEq)]
pub struct GpuSubmitResult {
    pub submit_id: u32,
    pub queue_id: u32,
    pub validated_packets: u32,
    pub executed_packets: u32,
    pub flags: u32,
    pub packet_bytes: u32,
    pub checksum: u32,
}

impl GpuSubmitResult {
    pub fn executor_unavailable(&self) -> bool {
        self.flags & GPU_SUBMIT_EXECUTOR_UNAVAILABLE != 0
    }
    pub fn executed(&self) -> bool {
        self.flags & GPU_SUBMIT_EXECUTED != 0
    }
    pub fn dummy_executed(&self) -> bool {
        self.flags & GPU_SUBMIT_DUMMY_EXECUTED != 0
    }
}

/// Parse the 36-byte service-77 response, fail closed: wrong
/// length/version/struct_size, zero ids, unknown flags,
/// missing VALIDATED, executed > validated, EXECUTED flag
/// disagreeing with executed_packets, EXECUTOR_UNAVAILABLE
/// alongside any execution claim, or DUMMY_EXECUTED without
/// executed == validated all return None.
pub fn parse_gpu_submit_result(data: &[u8]) -> Option<GpuSubmitResult> {
    if data.len() != GPU_SUBMIT_RESP_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    if f(0) != GPU_SUBMIT_VERSION || f(1) as usize != GPU_SUBMIT_RESP_SIZE {
        return None;
    }
    let r = GpuSubmitResult {
        submit_id: f(2), queue_id: f(3),
        validated_packets: f(4), executed_packets: f(5),
        flags: f(6), packet_bytes: f(7), checksum: f(8),
    };
    if r.submit_id == 0 || r.queue_id == 0
        || r.validated_packets == 0
        || r.validated_packets > GPU_SUBMIT_MAX_PACKETS
        || r.executed_packets > r.validated_packets
        || r.flags & !GPU_SUBMIT_FLAGS_KNOWN != 0
        || r.flags & GPU_SUBMIT_VALIDATED == 0
        || r.executed() != (r.executed_packets > 0)
        || (r.executor_unavailable()
            && (r.executed_packets != 0 || r.executed()))
        || (r.dummy_executed()
            && r.executed_packets != r.validated_packets)
        || (r.packet_bytes as usize) < r.validated_packets as usize * 8
    {
        return None;
    }
    Some(r)
}

/// Winlator-style dummy/software GPU: 64x64 in-memory BGRA
/// framebuffer + state, no real GTX/Vulkan/D3D12 work.
/// CLEAR fills the frame, DRAW raster-stubs a deterministic
/// pixel pattern (capped at frame size), DISPATCH counts
/// workgroups, BARRIER counts stage transitions, NOP does
/// nothing. Exists so submits complete honestly as
/// dummy-executed until the avgpu executor is wired.
pub const DUMMY_GPU_WIDTH: usize = 64;
pub const DUMMY_GPU_HEIGHT: usize = 64;

#[derive(Debug, PartialEq)]
pub struct DummyGpu {
    pub framebuffer: Vec<u32>,
    pub depth_milli: u32,
    pub stencil: u32,
    pub draws: u64,
    pub dispatches: u64,
    pub barriers: u64,
    pub pixels_written: u64,
    pub workgroups: u64,
    /// Service-78 presentation record: frames presented into
    /// this dummy state, and the last one (id/dims/checksum).
    pub presented_count: u64,
    pub last_presented_frame_id: u32,
    pub last_presented_width: u32,
    pub last_presented_height: u32,
    pub last_presented_checksum: u32,
}

impl Default for DummyGpu {
    fn default() -> Self { Self::new() }
}

impl DummyGpu {
    pub fn new() -> Self {
        DummyGpu {
            framebuffer: vec![0; DUMMY_GPU_WIDTH * DUMMY_GPU_HEIGHT],
            depth_milli: 1000, stencil: 0, draws: 0,
            dispatches: 0, barriers: 0, pixels_written: 0,
            workgroups: 0, presented_count: 0,
            last_presented_frame_id: 0, last_presented_width: 0,
            last_presented_height: 0, last_presented_checksum: 0,
        }
    }
    pub fn frame_checksum(&self) -> u32 {
        let mut h: u32 = 2166136261;
        for px in &self.framebuffer {
            for b in px.to_le_bytes() {
                h ^= b as u32;
                h = h.wrapping_mul(16777619);
            }
        }
        h
    }
    /// Record one presented frame in the dummy state
    /// (service 78). No pixels move and no Wayland/Vulkan
    /// present happens; the count and last-frame record are
    /// the whole effect, which the answer flags as dummy.
    pub fn present_frame(&mut self, req: &GpuPresentRequest) {
        self.presented_count += 1;
        self.last_presented_frame_id = req.frame_id;
        self.last_presented_width = req.width;
        self.last_presented_height = req.height;
        self.last_presented_checksum = req.checksum;
    }
    fn execute(&mut self, opcode: u32, w: &[u32]) {
        match opcode {
            GPU_OP_NOP => {}
            GPU_OP_CLEAR => {
                for px in &mut self.framebuffer { *px = w[0]; }
                self.depth_milli = w[1];
                self.stencil = w[2];
                self.pixels_written += self.framebuffer.len() as u64;
            }
            GPU_OP_DRAW => {
                self.draws += 1;
                let n = ((w[0] as u64 * w[1] as u64) as usize)
                    .min(self.framebuffer.len());
                for i in 0..n {
                    let idx = (w[2] as usize + i) % self.framebuffer.len();
                    self.framebuffer[idx] = 0xFF00_0000
                        | ((i as u32 & 0xFF) << 8) | (w[4] & 0xFF);
                }
                self.pixels_written += n as u64;
            }
            GPU_OP_DISPATCH => {
                self.dispatches += 1;
                self.workgroups += w[0] as u64 * w[1] as u64 * w[2] as u64;
            }
            GPU_OP_BARRIER => { self.barriers += 1; }
            _ => unreachable!("validate_gpu_submit ran first"),
        }
    }
}

/// Validate then dummy-execute a service-77 payload.
/// Returns (queue_id, submit_id, validated, packets_len,
/// packet checksum, dummy state) or None, fail closed:
/// nothing executes unless every packet validates first.
pub fn dummy_execute_gpu_submit(payload: &[u8])
    -> Option<(u32, u32, u32, u32, u32, DummyGpu)>
{
    let (queue_id, submit_id, count, packets_len, checksum) =
        validate_gpu_submit(payload)?;
    let stream = &payload[GPU_SUBMIT_HDR_SIZE..];
    let g = |o: usize| u32::from_le_bytes(stream[o..o + 4].try_into().unwrap());
    let mut gpu = DummyGpu::new();
    let mut off = 0usize;
    for _ in 0..count {
        let (opcode, plen) = (g(off), g(off + 4) as usize);
        let words: Vec<u32> = (0..plen / 4).map(|i| g(off + 8 + i * 4)).collect();
        gpu.execute(opcode, &words);
        off += 8 + plen;
    }
    Some((queue_id, submit_id, count, packets_len, checksum, gpu))
}

/// Host-side answerer for a service-77 request payload, for
/// the reverse channel (guest stub submits, host avgpu
/// answers) and the loopback fake guest. Validates every
/// packet, dummy-executes on the software GPU, and says so:
/// executed=validated + EXECUTED + DUMMY_EXECUTED, never a
/// claim of real GTX/Vulkan execution.
pub fn answer_gpu_submit(payload: &[u8]) -> (i32, Vec<u8>) {
    let Some((queue_id, submit_id, count, packets_len, checksum, _gpu)) =
        dummy_execute_gpu_submit(payload)
    else {
        return (STATUS_INVALID_PARAMETER, Vec::new());
    };
    let fields: [u32; 9] = [
        GPU_SUBMIT_VERSION, GPU_SUBMIT_RESP_SIZE as u32,
        submit_id, queue_id, count, count,
        GPU_SUBMIT_VALIDATED | GPU_SUBMIT_EXECUTED
            | GPU_SUBMIT_DUMMY_EXECUTED,
        packets_len, checksum,
    ];
    let mut out = Vec::with_capacity(GPU_SUBMIT_RESP_SIZE);
    for v in fields {
        out.extend_from_slice(&v.to_le_bytes());
    }
    (STATUS_OK, out)
}

/// One service-78 present request: which dummy-executor
/// frame, its dims/format, and its framebuffer checksum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuPresentRequest {
    pub frame_id: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub checksum: u32,
}

impl GpuPresentRequest {
    pub fn bgra8(frame_id: u32, width: u32, height: u32,
                 checksum: u32) -> Self {
        GpuPresentRequest { frame_id, width, height,
                            format: GPU_PRESENT_FORMAT_BGRA8,
                            checksum }
    }
    fn valid(&self) -> bool {
        self.frame_id != 0
            && (1..=GPU_PRESENT_MAX_DIM).contains(&self.width)
            && (1..=GPU_PRESENT_MAX_DIM).contains(&self.height)
            && self.width as u64 * self.height as u64
                <= GPU_PRESENT_MAX_PIXELS
            && self.format == GPU_PRESENT_FORMAT_BGRA8
            && self.checksum != 0
    }
    /// Client-side encode mirroring the guest core; invalid
    /// requests never reach the wire. None = fail closed.
    pub fn encode(&self) -> Option<[u8; GPU_PRESENT_REQ_SIZE]> {
        if !self.valid() {
            return None;
        }
        let mut out = [0u8; GPU_PRESENT_REQ_SIZE];
        for (i, v) in [GPU_PRESENT_VERSION, self.frame_id,
                       self.width, self.height, self.format,
                       self.checksum, 0, 0].iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        Some(out)
    }
}

/// Validate a whole service-78 request payload. Returns the
/// parsed request or None, fail closed: wrong length/
/// version, zero frame_id/checksum, dims out of range or
/// over the pixel cap, unknown format, nonzero flags/
/// reserved.
pub fn validate_gpu_present(payload: &[u8]) -> Option<GpuPresentRequest> {
    if payload.len() != GPU_PRESENT_REQ_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(payload[i * 4..i * 4 + 4].try_into().unwrap());
    if f(0) != GPU_PRESENT_VERSION || f(6) != 0 || f(7) != 0 {
        return None;
    }
    let req = GpuPresentRequest {
        frame_id: f(1), width: f(2), height: f(3),
        format: f(4), checksum: f(5),
    };
    if req.valid() { Some(req) } else { None }
}

/// Parsed service-78 response.
#[derive(Debug, PartialEq)]
pub struct GpuPresentResult {
    pub frame_id: u32,
    pub width: u32,
    pub height: u32,
    pub flags: u32,
    pub presented_count: u32,
    pub checksum: u32,
    pub format: u32,
}

impl GpuPresentResult {
    pub fn presenter_unavailable(&self) -> bool {
        self.flags & GPU_PRESENT_PRESENTER_UNAVAILABLE != 0
    }
    pub fn presented(&self) -> bool {
        self.flags & GPU_PRESENT_PRESENTED != 0
    }
    pub fn dummy_presented(&self) -> bool {
        self.flags & GPU_PRESENT_DUMMY_PRESENTED != 0
    }
}

/// Parse the 40-byte service-78 response, fail closed: wrong
/// length/version/struct_size, zero frame_id/checksum, dims
/// out of range, unknown format/flags, missing VALIDATED,
/// PRESENTED flag disagreeing with presented_count, DUMMY
/// without presented, PRESENTER_UNAVAILABLE alongside any
/// presentation claim, or nonzero reserved all return None.
pub fn parse_gpu_present_result(data: &[u8]) -> Option<GpuPresentResult> {
    if data.len() != GPU_PRESENT_RESP_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    if f(0) != GPU_PRESENT_VERSION || f(1) as usize != GPU_PRESENT_RESP_SIZE {
        return None;
    }
    let r = GpuPresentResult {
        frame_id: f(2), width: f(3), height: f(4), flags: f(5),
        presented_count: f(6), checksum: f(7), format: f(8),
    };
    if r.frame_id == 0 || r.checksum == 0
        || !(1..=GPU_PRESENT_MAX_DIM).contains(&r.width)
        || !(1..=GPU_PRESENT_MAX_DIM).contains(&r.height)
        || r.width as u64 * r.height as u64 > GPU_PRESENT_MAX_PIXELS
        || r.format != GPU_PRESENT_FORMAT_BGRA8
        || r.flags & !GPU_PRESENT_FLAGS_KNOWN != 0
        || r.flags & GPU_PRESENT_VALIDATED == 0
        || r.presented() != (r.presented_count > 0)
        || (r.dummy_presented() && !r.presented())
        || (r.presenter_unavailable()
            && (r.presented_count != 0 || r.presented()
                || r.dummy_presented()))
        || f(9) != 0
    {
        return None;
    }
    Some(r)
}

/// Host-side answerer for a service-78 request payload, for
/// the reverse channel (guest stub presents, host avgpu
/// answers) and the loopback fake guest. Validates first
/// (fail closed, nothing recorded on a bad request), then
/// records the frame in the dummy state and says so:
/// PRESENTED + DUMMY_PRESENTED with the running
/// presented_count, never a claim of a real Wayland/Vulkan
/// present.
pub fn answer_gpu_present_with_state(gpu: &mut DummyGpu,
                                     payload: &[u8])
    -> (i32, Vec<u8>)
{
    let Some(req) = validate_gpu_present(payload) else {
        return (STATUS_INVALID_PARAMETER, Vec::new());
    };
    gpu.present_frame(&req);
    let fields: [u32; 10] = [
        GPU_PRESENT_VERSION, GPU_PRESENT_RESP_SIZE as u32,
        req.frame_id, req.width, req.height,
        GPU_PRESENT_VALIDATED | GPU_PRESENT_PRESENTED
            | GPU_PRESENT_DUMMY_PRESENTED,
        gpu.presented_count as u32, req.checksum, req.format, 0,
    ];
    let mut out = Vec::with_capacity(GPU_PRESENT_RESP_SIZE);
    for v in fields {
        out.extend_from_slice(&v.to_le_bytes());
    }
    (STATUS_OK, out)
}

/// Stateless wrapper (fresh dummy state, presented_count=1)
/// for callers that do not keep the framebuffer state.
pub fn answer_gpu_present(payload: &[u8]) -> (i32, Vec<u8>) {
    answer_gpu_present_with_state(&mut DummyGpu::new(), payload)
}
#[derive(Debug,Clone,Copy,PartialEq)]
pub struct DxgFenceRequest{pub op:u32,pub fence_id:u32,pub value:u64}
impl DxgFenceRequest{
 pub fn encode(&self)->Option<[u8;DXG_FENCE_REQ_SIZE]>{
  if self.fence_id==0||!(DXG_FENCE_SIGNAL..=DXG_FENCE_WAIT_CHECK).contains(&self.op){return None}
  let mut o=[0u8;32];for(i,v)in[DXG_FENCE_VERSION,self.op,self.fence_id,self.value as u32,(self.value>>32)as u32,0,0,0].iter().enumerate(){o[i*4..i*4+4].copy_from_slice(&v.to_le_bytes())}Some(o)}}
pub fn validate_dxg_fence(p:&[u8])->Option<DxgFenceRequest>{
 if p.len()!=32{return None}let f=|i:usize|u32::from_le_bytes(p[i*4..i*4+4].try_into().unwrap());
 if f(0)!=1||f(5)!=0||f(6)!=0||f(7)!=0{return None}
 let r=DxgFenceRequest{op:f(1),fence_id:f(2),value:f(3)as u64|((f(4)as u64)<<32)};
 if r.encode().is_some(){Some(r)}else{None}}
#[derive(Debug,PartialEq)]
pub struct DxgFenceResult{pub fence_id:u32,pub op:u32,pub flags:u32,pub completed:u64,pub event_id:u32}
impl DxgFenceResult{pub fn signaled(&self)->bool{self.flags&DXG_FENCE_SIGNALED!=0}
 pub fn ntsync_shape(&self)->bool{self.flags&DXG_FENCE_NTSYNC_SHAPE!=0}}
pub fn parse_dxg_fence_result(d:&[u8])->Option<DxgFenceResult>{
 if d.len()!=40{return None}let f=|i:usize|u32::from_le_bytes(d[i*4..i*4+4].try_into().unwrap());
 if f(0)!=1||f(1)!=40||f(9)!=0{return None}
 let r=DxgFenceResult{fence_id:f(2),op:f(3),flags:f(4),completed:f(5)as u64|((f(6)as u64)<<32),event_id:f(7)};
 if r.fence_id==0||r.event_id!=r.fence_id||!(1..=2).contains(&r.op)||r.flags&!7!=0||r.flags&DXG_FENCE_VALIDATED==0||!r.ntsync_shape(){return None}Some(r)}
/// Fence state: fence_id -> monotonic completed value.
/// Shape of NTSync manual-reset event per fence value.
#[derive(Default)]pub struct DxgFenceState{pub fences:std::collections::HashMap<u32,u64>}
pub fn answer_dxg_fence_with_state(st:&mut DxgFenceState,p:&[u8])->(i32,Vec<u8>){
 let Some(r)=validate_dxg_fence(p)else{return(STATUS_INVALID_PARAMETER,vec![])};
 let cur=*st.fences.get(&r.fence_id).unwrap_or(&0);
 if r.op==DXG_FENCE_SIGNAL&&r.value<cur{return(STATUS_INVALID_PARAMETER,vec![])}
 let completed=if r.op==DXG_FENCE_SIGNAL{st.fences.insert(r.fence_id,r.value);r.value}else{cur};
 let flags=DXG_FENCE_VALIDATED|DXG_FENCE_NTSYNC_SHAPE|if completed>=r.value{DXG_FENCE_SIGNALED}else{0};
 let mut o=Vec::with_capacity(40);
 for v in[1,40,r.fence_id,r.op,flags,completed as u32,(completed>>32)as u32,r.fence_id,0,0]{o.extend_from_slice(&v.to_le_bytes())}
 (STATUS_OK,o)}
pub fn answer_dxg_fence(p:&[u8])->(i32,Vec<u8>){answer_dxg_fence_with_state(&mut DxgFenceState::default(),p)}

/// One service-80 entry. Subkeys: value_type 0, data empty.
/// Values: verbatim type + raw stored data.
#[derive(Debug, Clone, PartialEq)]
pub struct RegEnumEntry {
    pub name: String,
    pub value_type: u32,
    pub data: Vec<u8>,
}

/// One service-80 page.
#[derive(Debug, PartialEq)]
pub struct RegEnumPage {
    pub kind: u32,
    pub start_index: u32,
    pub flags: u32,
    pub entries: Vec<RegEnumEntry>,
}
impl RegEnumPage {
    pub fn has_more(&self) -> bool { self.flags & REG_ENUM_HAS_MORE != 0 }
}

/// Client-side key-path validation mirroring the guest core.
pub fn reg_enum_path_ok(path: &str) -> bool {
    let b = path.as_bytes();
    if b.is_empty() || b.len() > 1024
        || b.iter().any(|&c| c < 0x20 || c == 0x7f)
        || path.starts_with('\\') || path.ends_with('\\')
        || path.contains("\\\\")
    {
        return false;
    }
    let first = path.split('\\').next().unwrap_or("");
    let up = first.to_ascii_uppercase();
    const HIVES: [&str; 8] = ["HKLM", "HKCU", "HKCR", "HKU",
        "HKEY_LOCAL_MACHINE", "HKEY_CURRENT_USER",
        "HKEY_CLASSES_ROOT", "HKEY_USERS"];
    if HIVES.contains(&up.as_str()) {
        return true;
    }
    // Unknown HK hive is a bad hive, not a subkey name.
    !(up.starts_with("HK") && (up.len() <= 4 || up.starts_with("HKEY_")))
}

/// Encode a service-80 request. None = fail closed, no wire.
pub fn encode_reg_enum(kind: u32, start_index: u32,
                       max_count: u32, path: &str) -> Option<Vec<u8>> {
    if !(REG_ENUM_SUBKEYS..=REG_ENUM_VALUES).contains(&kind)
        || max_count == 0 || max_count > REG_ENUM_MAX_COUNT
        || !reg_enum_path_ok(path)
    {
        return None;
    }
    let mut out = Vec::with_capacity(REG_ENUM_HDR_SIZE + path.len());
    for v in [REG_ENUM_VERSION, kind, start_index, max_count, 0,
              path.len() as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(path.as_bytes());
    Some(out)
}

/// Validate a whole service-80 request payload (answerer
/// side). Returns (kind, start_index, max_count, path).
pub fn validate_reg_enum(payload: &[u8])
    -> Option<(u32, u32, u32, String)>
{
    if payload.len() < REG_ENUM_HDR_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(
        payload[i * 4..i * 4 + 4].try_into().unwrap());
    let (kind, start, max_count, path_len) = (f(1), f(2), f(3), f(5));
    if f(0) != REG_ENUM_VERSION || f(4) != 0 || path_len == 0
        || payload.len() != REG_ENUM_HDR_SIZE + path_len as usize
    {
        return None;
    }
    let path = std::str::from_utf8(&payload[REG_ENUM_HDR_SIZE..]).ok()?;
    encode_reg_enum(kind, start, max_count, path)?;
    Some((kind, start, max_count, path.to_string()))
}

/// Parse a service-80 response page, fail closed: wrong
/// version/kind/start echo, reserved nonzero, unknown flags,
/// missing VALIDATED, returned > max_count, HAS_MORE without
/// a full page, truncated/oversize entry, NUL/control or
/// backslash in a subkey name, trailing bytes all = None.
pub fn parse_reg_enum(data: &[u8], want_kind: u32,
                      want_start: u32, max_count: u32)
    -> Option<RegEnumPage>
{
    if data.len() < REG_ENUM_HDR_SIZE {
        return None;
    }
    let f = |i: usize| u32::from_le_bytes(
        data[i * 4..i * 4 + 4].try_into().unwrap());
    let (kind, start, returned, flags) = (f(1), f(2), f(3), f(4));
    if f(0) != REG_ENUM_VERSION || kind != want_kind
        || start != want_start || f(5) != 0
        || flags & !REG_ENUM_FLAGS_KNOWN != 0
        || flags & REG_ENUM_VALIDATED == 0
        || returned > max_count
        || (flags & REG_ENUM_HAS_MORE != 0 && returned != max_count)
    {
        return None;
    }
    let mut off = REG_ENUM_HDR_SIZE;
    let mut entries = Vec::new();
    for _ in 0..returned {
        let hdr = if kind == REG_ENUM_VALUES { 12 } else { 4 };
        if off + hdr > data.len() {
            return None;
        }
        let g = |o: usize| u32::from_le_bytes(
            data[o..o + 4].try_into().unwrap()) as usize;
        let name_len = g(off);
        let (value_type, data_len) = if kind == REG_ENUM_VALUES {
            (g(off + 4) as u32, g(off + 8))
        } else {
            (0, 0)
        };
        if name_len > REG_ENUM_MAX_NAME
            || (kind == REG_ENUM_SUBKEYS && name_len == 0)
            || off + hdr + name_len + data_len > data.len()
        {
            return None;
        }
        let name = std::str::from_utf8(
            &data[off + hdr..off + hdr + name_len]).ok()?;
        if name.bytes().any(|c| c < 0x20 || c == 0x7f)
            || (kind == REG_ENUM_SUBKEYS && name.contains('\\'))
        {
            return None;
        }
        entries.push(RegEnumEntry {
            name: name.to_string(),
            value_type,
            data: data[off + hdr + name_len
                       ..off + hdr + name_len + data_len].to_vec(),
        });
        off += hdr + name_len + data_len;
    }
    if off != data.len() {
        return None;
    }
    Some(RegEnumPage { kind, start_index: start, flags, entries })
}

/// Fake-guest answerer for service 80 (loopback tests; same
/// in-memory tree as the C harness fake): HKCU\Software\
/// RustyTree subkeys SeatProof/Doorbell, values ""/Seat/Count;
/// HKLM\LXDirect value Version; HKCU root subkey Software.
/// Unknown key = STATUS_OBJECT_NAME_NOT_FOUND, bad request =
/// STATUS_INVALID_PARAMETER. Not a real registry.
pub fn answer_reg_enum(payload: &[u8]) -> (i32, Vec<u8>) {
    let Some((kind, start, max_count, path)) =
        validate_reg_enum(payload)
    else {
        return (STATUS_INVALID_PARAMETER, Vec::new());
    };
    let up = path.to_ascii_uppercase();
    let subkeys: &[&str];
    let values: &[(&str, u32, &[u8])];
    match up.as_str() {
        "HKCU\\SOFTWARE\\RUSTYTREE" => {
            subkeys = &["SeatProof", "Doorbell"];
            values = &[("", REG_SZ, b"root\0"),
                       ("Seat", REG_SZ, b"vmci\0"),
                       ("Count", REG_DWORD, &[7, 0, 0, 0])];
        }
        "HKLM\\LXDIRECT" | "LXDIRECT" => {
            subkeys = &[];
            values = &[("Version", REG_SZ, b"10.0.19045\0")];
        }
        "HKCU" => {
            subkeys = &["Software"];
            values = &[];
        }
        _ => return (STATUS_OBJECT_NAME_NOT_FOUND, Vec::new()),
    }
    let total = if kind == REG_ENUM_SUBKEYS {
        subkeys.len()
    } else {
        values.len()
    };
    let begin = (start as usize).min(total);
    let end = (begin + max_count as usize).min(total);
    let mut flags = REG_ENUM_VALIDATED;
    if end < total {
        flags |= REG_ENUM_HAS_MORE;
    }
    let mut out = Vec::new();
    for v in [REG_ENUM_VERSION, kind, start,
              (end - begin) as u32, flags, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for i in begin..end {
        if kind == REG_ENUM_SUBKEYS {
            out.extend_from_slice(
                &(subkeys[i].len() as u32).to_le_bytes());
            out.extend_from_slice(subkeys[i].as_bytes());
        } else {
            let (name, ty, data) = values[i];
            for v in [name.len() as u32, ty, data.len() as u32] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
        }
    }
    (STATUS_OK, out)
}

/// vsock port the guest answerer listens on. Above the reserved
/// range (<1024 needs privilege on Linux), fixed so host and
/// guest agree without discovery.
pub const SEAT_PORT: u32 = 27351;

pub const AF_VSOCK: i32 = 40;
pub const VMADDR_CID_HOST: u32 = 2;
pub const VMADDR_CID_ANY: u32 = u32::MAX;

pub const MAX_FRAME: usize = 65_536 + 1024;

pub const STATUS_OK: i32 = 0;
/// Wait-check not-yet answer. Normal, not an error.
pub const STATUS_WAIT_TIMEOUT: i32 = 258;
pub const STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;

#[derive(Debug, PartialEq)]
pub enum SeatError {
    Oversize,
    Truncated,
    /// Guest answered STATUS_NOT_IMPLEMENTED (unknown service).
    UnknownService(u32),
    /// Guest answered a nonzero NTSTATUS.
    GuestStatus(i32),
    /// Response frame carried a different service than requested.
    ServiceMismatch { want: u32, got: u32 },
    /// No complete response inside the deadline. Fail closed.
    Timeout,
    /// TCP connect refused: nothing is listening at the seat
    /// address. Distinct from a dead established channel so the
    /// caller can tell "seat not up" from "seat died mid-frame".
    Refused,
    /// EOF from guest: VM powered off, answerer died, channel cut.
    GuestDead,
    Io(String),
}

impl From<io::Error> for SeatError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => SeatError::Timeout,
            io::ErrorKind::ConnectionRefused => SeatError::Refused,
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe => SeatError::GuestDead,
            _ => SeatError::Io(e.to_string()),
        }
    }
}

/// Frame: service u32 LE, payload_len u32 LE, payload.
pub fn frame(service: u32, payload: &[u8]) -> Result<Vec<u8>, SeatError> {
    if payload.len() > MAX_FRAME {
        return Err(SeatError::Oversize);
    }
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&service.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Read one frame. Oversize length is rejected before allocating
/// the body. Clean EOF before any header byte and EOF mid-frame
/// both mean the guest is gone.
pub fn read_frame(r: &mut impl Read) -> Result<(u32, Vec<u8>), SeatError> {
    let mut hdr = [0u8; 8];
    read_exact_guest(r, &mut hdr)?;
    let service = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
    if len > MAX_FRAME {
        return Err(SeatError::Oversize);
    }
    let mut body = vec![0u8; len];
    read_exact_guest(r, &mut body)?;
    Ok((service, body))
}

fn read_exact_guest(r: &mut impl Read, buf: &mut [u8]) -> Result<(), SeatError> {
    let mut filled = 0;
    while filled < buf.len() {
        match r.read(&mut buf[filled..]) {
            Ok(0) => return Err(SeatError::GuestDead),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Parse the guest CID out of .vmx text: `vmci0.id = "1456032017"`.
pub fn parse_vmx_cid(vmx: &str) -> Option<u32> {
    for line in vmx.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("vmci0.id") {
            let rest = rest.trim_start().strip_prefix('=')?.trim();
            let digits = rest.trim_matches('"');
            // VMware writes vmci0.id as a signed 32-bit decimal
            // (e.g. "-1235632484"); the CID is the same bits as u32.
            if let Ok(raw) = digits.parse::<i64>() {
                let cid = raw as i32 as u32;
                if cid > VMADDR_CID_HOST && cid != VMADDR_CID_ANY {
                    return Some(cid);
                }
            }
        }
    }
    None
}

/// A connected seat stream, either real vsock or the loopback TCP
/// stand-in used for container tests. Same framing on both.
pub enum SeatStream {
    Tcp(TcpStream),
    #[cfg(target_os = "linux")]
    Vsock(std::os::unix::net::UnixStream),
}

impl Read for SeatStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            SeatStream::Tcp(s) => s.read(buf),
            #[cfg(target_os = "linux")]
            SeatStream::Vsock(s) => s.read(buf),
        }
    }
}

impl Write for SeatStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            SeatStream::Tcp(s) => s.write(buf),
            #[cfg(target_os = "linux")]
            SeatStream::Vsock(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            SeatStream::Tcp(s) => s.flush(),
            #[cfg(target_os = "linux")]
            SeatStream::Vsock(s) => s.flush(),
        }
    }
}

impl SeatStream {
    pub fn set_timeouts(&self, timeout: Duration) -> Result<(), SeatError> {
        match self {
            SeatStream::Tcp(s) => {
                s.set_read_timeout(Some(timeout))?;
                s.set_write_timeout(Some(timeout))?;
                Ok(())
            }
            #[cfg(target_os = "linux")]
            SeatStream::Vsock(s) => {
                use std::os::unix::io::AsRawFd;
                set_sock_timeouts(s.as_raw_fd(), timeout)
            }
        }
    }
}

/// Host client. One outstanding request at a time; the seat is a
/// synchronous question/answer channel like the ring.
pub struct SeatClient {
    stream: SeatStream,
}

impl SeatClient {
    pub fn from_stream(stream: SeatStream, timeout: Duration) -> Result<Self, SeatError> {
        stream.set_timeouts(timeout)?;
        Ok(SeatClient { stream })
    }

    #[cfg(target_os = "linux")]
    pub fn from_vsock_stream(s: std::os::unix::net::UnixStream, timeout: Duration) -> Result<Self, SeatError> {
        SeatClient::from_stream(SeatStream::Vsock(s), timeout)
    }

    pub fn connect_tcp_stream(s: TcpStream, timeout: Duration) -> Result<Self, SeatError> {
        SeatClient::from_stream(SeatStream::Tcp(s), timeout)
    }

    /// Real TCP transport for the seat frame: length-prefixed
    /// frames (service u32 LE, payload_len u32 LE, payload) over
    /// a TcpStream, same framing as vsock. This is the shape of
    /// the proven PC seat path (guest seat over TCP); pointing
    /// it at 127.0.0.1 in container tests is membrane only, not
    /// PC, not vsock, not an NK guest. Connect is bounded by
    /// `timeout` (a dead address cannot hang the caller on the
    /// OS connect timeout), read/write get the same deadline,
    /// refusal is SeatError::Refused, and short/corrupt frames
    /// fail closed in `call`. Zero timeout fails closed.
    pub fn connect_tcp(addr: &str, timeout: Duration) -> Result<Self, SeatError> {
        if timeout.is_zero() {
            return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
        }
        let mut last_err: Option<SeatError> = None;
        let addrs = addr
            .to_socket_addrs()
            .map_err(|e| SeatError::Io(format!("seat tcp addr {addr}: {e}")))?;
        for sock_addr in addrs {
            match TcpStream::connect_timeout(&sock_addr, timeout) {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return SeatClient::from_stream(SeatStream::Tcp(s), timeout);
                }
                Err(e) => last_err = Some(e.into()),
            }
        }
        Err(last_err.unwrap_or_else(|| {
            SeatError::Io(format!("seat tcp addr {addr}: no addresses"))
        }))
    }

    /// Real channel: AF_VSOCK stream to (guest_cid, SEAT_PORT).
    /// guest_cid comes from parse_vmx_cid on the VM's .vmx.
    #[cfg(target_os = "linux")]
    pub fn connect_vsock(guest_cid: u32, timeout: Duration) -> Result<Self, SeatError> {
        connect_vsock_port(guest_cid, SEAT_PORT, timeout)
    }

    /// Ask one question. Returns response data (status stripped)
    /// only on STATUS_OK; everything else fails closed.
    pub fn call(&mut self, service: u32, payload: &[u8]) -> Result<Vec<u8>, SeatError> {
        let req = frame(service, payload)?;
        self.stream.write_all(&req)?;
        let (got_service, body) = read_frame(&mut self.stream)?;
        if got_service != service {
            return Err(SeatError::ServiceMismatch { want: service, got: got_service });
        }
        if body.len() < 4 {
            return Err(SeatError::Truncated);
        }
        let status = i32::from_le_bytes(body[0..4].try_into().unwrap());
        match status {
            STATUS_OK => Ok(body[4..].to_vec()),
            STATUS_NOT_IMPLEMENTED => Err(SeatError::UnknownService(service)),
            other => Err(SeatError::GuestStatus(other)),
        }
    }

    /// Service 2: set a registry value in the guest
    /// (RegCreateKeyEx + RegSetValueEx guest-side). Path shape
    /// matches service 1 ("HKCU\\Software\\RustyTree\\SeatProof").
    /// Client-side validation fail-closed: bad type, DWORD != 4
    /// bytes, QWORD != 8, empty/NUL path never reach the wire.
    pub fn reg_set(&mut self, path: &str, reg_type: u32, value: &[u8]) -> Result<(), SeatError> {
        let bad = SeatError::GuestStatus(STATUS_INVALID_PARAMETER);
        if path.is_empty() || path.len() > 1024 || path.as_bytes().contains(&0)
            || !path.contains('\\')
        {
            return Err(bad);
        }
        match reg_type {
            REG_SZ | REG_EXPAND_SZ | REG_BINARY | REG_MULTI_SZ => {}
            REG_DWORD if value.len() == 4 => {}
            REG_QWORD if value.len() == 8 => {}
            _ => return Err(bad),
        }
        let mut payload = Vec::with_capacity(8 + path.len() + value.len());
        payload.extend_from_slice(&reg_type.to_le_bytes());
        payload.extend_from_slice(&(path.len() as u32).to_le_bytes());
        payload.extend_from_slice(path.as_bytes());
        payload.extend_from_slice(value);
        self.call(SVC_REG_SET, &payload)?;
        Ok(())
    }

    /// Service 2 REG_SZ convenience.
    pub fn reg_set_sz(&mut self, path: &str, value: &str) -> Result<(), SeatError> {
        self.reg_set(path, REG_SZ, value.as_bytes())
    }

    fn check_event_name(name: &str) -> Result<(), SeatError> {
        if name.is_empty()
            || name.len() > MAX_EVENT_NAME
            || !name.bytes().all(|b| (0x20..=0x7e).contains(&b))
        {
            return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
        }
        Ok(())
    }

    /// Service 3: set the named manual-reset event in the guest.
    pub fn event_signal(&mut self, name: &str) -> Result<(), SeatError> {
        Self::check_event_name(name)?;
        self.call(SVC_EVENT_SIGNAL, name.as_bytes())?;
        Ok(())
    }

    /// Service 4: non-blocking check. Ok(true) signaled,
    /// Ok(false) not yet (guest status 258), Err fail-closed.
    pub fn event_wait_check(&mut self, name: &str) -> Result<bool, SeatError> {
        Self::check_event_name(name)?;
        match self.call(SVC_EVENT_WAIT_CHECK, name.as_bytes()) {
            Ok(_) => Ok(true),
            Err(SeatError::GuestStatus(STATUS_WAIT_TIMEOUT)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Service 73: doorbell poll. since_seq is the seq from the
    /// last poll (0 first time); event_name None skips the event
    /// half. Bad name fails client-side, bad reply fails closed.
    pub fn doorbell(&mut self, since_seq: u32, event_name: Option<&str>)
        -> Result<Doorbell, SeatError>
    {
        let name = event_name.unwrap_or("");
        if !name.is_empty() {
            Self::check_event_name(name)?;
        }
        let mut payload = Vec::with_capacity(12 + name.len());
        payload.extend_from_slice(&DOORBELL_VERSION.to_le_bytes());
        payload.extend_from_slice(&since_seq.to_le_bytes());
        payload.extend_from_slice(&(name.len() as u32).to_le_bytes());
        payload.extend_from_slice(name.as_bytes());
        let data = self.call(SVC_DOORBELL, &payload)?;
        parse_doorbell(&data).ok_or(SeatError::Truncated)
    }

    /// Service 74: inject one input event in the guest via
    /// SendInput. Returns injected count; invalid event or bad
    /// guest reply fails closed.
    pub fn input(&mut self, ev: &InputEvent) -> Result<u32, SeatError> {
        let payload = ev
            .encode()
            .ok_or(SeatError::GuestStatus(STATUS_INVALID_PARAMETER))?;
        let data = self.call(SVC_INPUT, &payload)?;
        if data.len() != 4 {
            return Err(SeatError::Truncated);
        }
        let n = u32::from_le_bytes(data[0..4].try_into().unwrap());
        if n == 0 || n > 16 {
            return Err(SeatError::Truncated);
        }
        Ok(n)
    }

    /// Service 75: window-state op in the guest. Geometry is
    /// only meaningful for STATE_MOVE_RESIZE and must be zero
    /// otherwise. Invalid request fails client-side, bad or
    /// mismatched reply (wrong hwnd, closing flag on a
    /// non-close op) fails closed.
    pub fn window_state(&mut self, hwnd: u64, op: u32,
                        x: i32, y: i32, w: i32, h: i32)
        -> Result<WindowState, SeatError>
    {
        let bad = SeatError::GuestStatus(STATUS_INVALID_PARAMETER);
        let ok = hwnd != 0 && match op {
            STATE_MOVE_RESIZE => (-32768..=65535).contains(&x)
                && (-32768..=65535).contains(&y)
                && (1..=65535).contains(&w)
                && (1..=65535).contains(&h),
            STATE_QUERY | STATE_MINIMIZE | STATE_MAXIMIZE
            | STATE_RESTORE | STATE_CLOSE => x == 0 && y == 0 && w == 0 && h == 0,
            _ => false,
        };
        if !ok {
            return Err(bad);
        }
        let mut payload = [0u8; STATE_REQ_SIZE];
        payload[0..4].copy_from_slice(&STATE_VERSION.to_le_bytes());
        payload[4..12].copy_from_slice(&hwnd.to_le_bytes());
        payload[12..16].copy_from_slice(&op.to_le_bytes());
        payload[16..20].copy_from_slice(&x.to_le_bytes());
        payload[20..24].copy_from_slice(&y.to_le_bytes());
        payload[24..28].copy_from_slice(&w.to_le_bytes());
        payload[28..32].copy_from_slice(&h.to_le_bytes());
        let data = self.call(SVC_WINDOW_STATE, &payload)?;
        let s = parse_window_state(&data).ok_or(SeatError::Truncated)?;
        if s.hwnd != hwnd || s.closing() != (op == STATE_CLOSE) {
            return Err(SeatError::Truncated);
        }
        Ok(s)
    }

    /// Service 75 query: real guest state, no change.
    pub fn query_window_state(&mut self, hwnd: u64)
        -> Result<WindowState, SeatError>
    {
        self.window_state(hwnd, STATE_QUERY, 0, 0, 0, 0)
    }

    fn check_file_path(path: &str) -> Result<(), SeatError> {
        // Mirror guest core: drive-absolute X:\..., no ".."
        // component, no control chars / forward slash.
        let b = path.as_bytes();
        let bad = SeatError::GuestStatus(STATUS_INVALID_PARAMETER);
        if b.len() < 3 || b.len() > MAX_FILE_PATH
            || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\'
            || b.iter().any(|&c| c < 0x20 || c == 0x7f || c == b'/')
            || path.split('\\').any(|c| c == "..")
        {
            return Err(bad);
        }
        Ok(())
    }

    /// Service 20: list a guest directory.
    pub fn file_list(&mut self, path: &str) -> Result<Vec<FileEntry>, SeatError> {
        Self::check_file_path(path)?;
        let data = self.call(SVC_FILE_LIST, path.as_bytes())?;
        parse_file_list(&data).ok_or(SeatError::Truncated)
    }

    /// Service 21: stat a guest path.
    pub fn file_stat(&mut self, path: &str) -> Result<FileStat, SeatError> {
        Self::check_file_path(path)?;
        let data = self.call(SVC_FILE_STAT, path.as_bytes())?;
        parse_file_stat(&data).ok_or(SeatError::Truncated)
    }

    fn file_rw_payload(offset: u64, word: u32, path: &str, data: &[u8]) -> Vec<u8> {
        let mut p = Vec::with_capacity(16 + path.len() + data.len());
        p.extend_from_slice(&offset.to_le_bytes());
        p.extend_from_slice(&word.to_le_bytes());
        p.extend_from_slice(&(path.len() as u32).to_le_bytes());
        p.extend_from_slice(path.as_bytes());
        p.extend_from_slice(data);
        p
    }

    /// Service 22: read one chunk (<= FILE_CHUNK). Short
    /// return = EOF; loop offset += got for whole files.
    pub fn file_read(&mut self, path: &str, offset: u64, length: u32)
        -> Result<Vec<u8>, SeatError>
    {
        Self::check_file_path(path)?;
        if length == 0 || length as usize > FILE_CHUNK {
            return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
        }
        self.call(SVC_FILE_READ, &Self::file_rw_payload(offset, length, path, &[]))
    }

    /// Service 23: write one chunk (<= FILE_CHUNK).
    /// create=true truncates/creates first (offset normally 0).
    /// Returns bytes written; short write is an error here.
    pub fn file_write(&mut self, path: &str, offset: u64, data: &[u8], create: bool)
        -> Result<u32, SeatError>
    {
        Self::check_file_path(path)?;
        if data.len() > FILE_CHUNK {
            return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
        }
        let flags = if create { FILE_FLAG_CREATE } else { 0 };
        let resp = self.call(SVC_FILE_WRITE,
                             &Self::file_rw_payload(offset, flags, path, data))?;
        if resp.len() != 4 {
            return Err(SeatError::Truncated);
        }
        let n = u32::from_le_bytes(resp[0..4].try_into().unwrap());
        if n as usize != data.len() {
            return Err(SeatError::Truncated);
        }
        Ok(n)
    }

    /// Service 76: host avgpu adapter identity + caps.
    /// Bad mask fails client-side; malformed or caps-lying
    /// reply (unknown mask not covering the request) fails
    /// closed.
    pub fn gpu_adapter_caps(&mut self, caps_mask: u32)
        -> Result<GpuAdapterCaps, SeatError>
    {
        if caps_mask == 0 || caps_mask & !GPU_CAPS_ALL != 0 {
            return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
        }
        let mut payload = [0u8; GPU_CAPS_REQ_SIZE];
        payload[0..4].copy_from_slice(&GPU_CAPS_VERSION.to_le_bytes());
        payload[4..8].copy_from_slice(&caps_mask.to_le_bytes());
        let data = self.call(SVC_GPU_ADAPTER_CAPS, &payload)?;
        let c = parse_gpu_adapter_caps(&data).ok_or(SeatError::Truncated)?;
        if (c.caps_known_mask | c.caps_unknown_mask) & caps_mask != caps_mask {
            return Err(SeatError::Truncated);
        }
        Ok(c)
    }

    /// Service 77: submit command packets for host avgpu
    /// execution. Client-side encode + validate; reply must
    /// echo queue/submit ids, validated count, packet bytes
    /// and checksum exactly, else fail closed. Today the
    /// honest answer is dummy-executed (Winlator-style
    /// software GPU), never real GTX/Vulkan execution.
    pub fn gpu_submit(&mut self, queue_id: u32, submit_id: u32,
                      packets: &[GpuPacket])
        -> Result<GpuSubmitResult, SeatError>
    {
        let bad = SeatError::GuestStatus(STATUS_INVALID_PARAMETER);
        if queue_id == 0 || submit_id == 0 || packets.is_empty()
            || packets.len() > GPU_SUBMIT_MAX_PACKETS as usize
        {
            return Err(bad);
        }
        let mut stream = Vec::new();
        for p in packets {
            stream.extend_from_slice(&p.opcode.to_le_bytes());
            stream.extend_from_slice(&((p.words.len() * 4) as u32).to_le_bytes());
            for w in &p.words {
                stream.extend_from_slice(&w.to_le_bytes());
            }
        }
        let mut payload = Vec::with_capacity(GPU_SUBMIT_HDR_SIZE + stream.len());
        for v in [GPU_SUBMIT_VERSION, queue_id, submit_id,
                  packets.len() as u32, stream.len() as u32, 0] {
            payload.extend_from_slice(&v.to_le_bytes());
        }
        let checksum = gpu_submit_checksum(&stream);
        payload.extend_from_slice(&stream);
        if validate_gpu_submit(&payload).is_none() {
            return Err(bad);
        }
        let data = self.call(SVC_GPU_SUBMIT, &payload)?;
        let r = parse_gpu_submit_result(&data).ok_or(SeatError::Truncated)?;
        if r.queue_id != queue_id || r.submit_id != submit_id
            || r.validated_packets as usize != packets.len()
            || r.packet_bytes as usize != stream.len()
            || r.checksum != checksum
        {
            return Err(SeatError::Truncated);
        }
        Ok(r)
    }

    /// Service 78: present one dummy-executor frame (BGRA8).
    /// Client-side encode + validate; reply must echo frame
    /// id, dims, format and checksum exactly, else fail
    /// closed. Today the honest answer is dummy-presented
    /// (recorded in dummy framebuffer state), never a real
    /// Wayland/Vulkan present.
    pub fn gpu_present(&mut self, frame_id: u32, width: u32,
                       height: u32, checksum: u32)
        -> Result<GpuPresentResult, SeatError>
    {
        let req = GpuPresentRequest::bgra8(frame_id, width,
                                           height, checksum);
        let payload = req.encode()
            .ok_or(SeatError::GuestStatus(STATUS_INVALID_PARAMETER))?;
        let data = self.call(SVC_GPU_PRESENT, &payload)?;
        let r = parse_gpu_present_result(&data)
            .ok_or(SeatError::Truncated)?;
        if r.frame_id != frame_id || r.width != width
            || r.height != height || r.checksum != checksum
            || r.format != GPU_PRESENT_FORMAT_BGRA8
        {
            return Err(SeatError::Truncated);
        }
        Ok(r)
    }

    pub fn dxg_fence(&mut self,op:u32,fence_id:u32,value:u64)->Result<DxgFenceResult,SeatError>{
        let req=DxgFenceRequest{op,fence_id,value};
        let payload=req.encode().ok_or(SeatError::GuestStatus(STATUS_INVALID_PARAMETER))?;
        let data=self.call(SVC_DXG_FENCE,&payload)?;
        let r=parse_dxg_fence_result(&data).ok_or(SeatError::Truncated)?;
        if r.fence_id!=fence_id||r.op!=op{return Err(SeatError::Truncated)}Ok(r)}
    /// Service 80: one page of subkeys/values under a guest
    /// registry key. Bad kind/count/path fails client-side;
    /// malformed or echo-mismatched reply fails closed.
    pub fn reg_enum(&mut self, kind: u32, path: &str,
                    start_index: u32, max_count: u32)
        -> Result<RegEnumPage, SeatError>
    {
        let payload = encode_reg_enum(kind, start_index, max_count, path)
            .ok_or(SeatError::GuestStatus(STATUS_INVALID_PARAMETER))?;
        let data = self.call(SVC_REG_ENUM, &payload)?;
        parse_reg_enum(&data, kind, start_index, max_count)
            .ok_or(SeatError::Truncated)
    }

    /// Service 80 whole-key walk: page until HAS_MORE clears.
    /// Bounded (4096 pages); a page claiming HAS_MORE with no
    /// entries is a lie and fails closed, never loops forever.
    pub fn reg_enum_all(&mut self, kind: u32, path: &str)
        -> Result<Vec<RegEnumEntry>, SeatError>
    {
        let mut out = Vec::new();
        let mut start = 0u32;
        for _ in 0..4096 {
            let page = self.reg_enum(kind, path, start, REG_ENUM_MAX_COUNT)?;
            let n = page.entries.len() as u32;
            let more = page.has_more();
            out.extend(page.entries);
            if !more {
                return Ok(out);
            }
            if n == 0 {
                return Err(SeatError::Truncated);
            }
            start += n;
        }
        Err(SeatError::Truncated)
    }

    /// Service 81: fence-establish over the seat frame. Payload
    /// is fence_root::encode_arm_request output (version + plan
    /// text); bad version/size fails client-side, malformed or
    /// lying reply fails closed. established=false is a real
    /// answer (unwind record in text), not a transport error:
    /// caller must not launch on it.
    pub fn fence_establish(&mut self, payload: &[u8])
        -> Result<FenceEstablishResult, SeatError>
    {
        if payload.len() < 5 || payload.len() > FENCE_ESTABLISH_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != FENCE_ESTABLISH_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_FENCE_ESTABLISH, payload)?;
        parse_fence_establish_result(&data).ok_or(SeatError::Truncated)
    }

    /// Service 82: logon-arm over the seat frame. Payload is
    /// nk_logon::encode_arm_request output (version + key=value
    /// config, LSA-secret reference only); bad version/size
    /// fails client-side, malformed or lying reply fails
    /// closed. established=false is a real answer (refusal or
    /// unwind record in text), not a transport error: caller
    /// must not launch on it.
    pub fn logon_arm(&mut self, payload: &[u8])
        -> Result<LogonArmResult, SeatError>
    {
        if payload.len() < 5 || payload.len() > LOGON_ARM_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != nk_logon::LOGON_ARM_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_LOGON_ARM, payload)?;
        parse_logon_arm_result(&data).ok_or(SeatError::Truncated)
    }

    /// Service 83: logoff over the seat frame. Payload is
    /// nk_logon::encode_logoff_request output (version +
    /// session/user/force, session+user bound to the armed
    /// session); bad version/size fails client-side, malformed
    /// or lying reply fails closed. logged_off=false is a real
    /// answer (refusal record in text), not a transport error:
    /// caller must treat the session as still up.
    /// established is always false in the membrane.
    pub fn logoff(&mut self, payload: &[u8])
        -> Result<LogoffResult, SeatError>
    {
        if payload.len() < 5 || payload.len() > LOGOFF_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != nk_logon::LOGOFF_ARM_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_LOGOFF, payload)?;
        parse_logoff_result(&data).ok_or(SeatError::Truncated)
    }

    /// Service 84: shutdown over the seat frame. Payload is
    /// nk_logon::encode_shutdown_request output (version +
    /// session/user/force, session+user bound to the armed
    /// session); bad version/size fails client-side, malformed
    /// or lying reply fails closed. shut_down=false is a real
    /// answer (refusal record in text), not a transport error:
    /// caller must treat the session as still up.
    /// established is always false in the membrane; nothing
    /// is powered off by this call.
    pub fn shutdown(&mut self, payload: &[u8])
        -> Result<ShutdownResult, SeatError>
    {
        if payload.len() < 5 || payload.len() > SHUTDOWN_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != nk_logon::SHUTDOWN_ARM_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_SHUTDOWN, payload)?;
        parse_shutdown_result(&data).ok_or(SeatError::Truncated)
    }

    /// Service 85: clipboard over the seat frame. Payload is
    /// seat_clipboard::encode_wire_request output (version +
    /// verb/session/user key=value lines, supply bytes hex);
    /// bad version/size fails client-side, malformed or lying
    /// reply fails closed. accepted=false is a real answer
    /// (refusal record in text), not a transport error: caller
    /// must treat the clipboard as unchanged. established is
    /// always false in the membrane; no real clipboard is
    /// touched by this call.
    pub fn clipboard(&mut self, payload: &[u8])
        -> Result<ClipboardResult, SeatError>
    {
        if payload.len() < 5 || payload.len() > CLIPBOARD_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != seat_clipboard::WIRE_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_CLIPBOARD, payload)?;
        parse_clipboard_result(&data).ok_or(SeatError::Truncated)
    }

    /// Service 86: shell-merge guest record over the seat
    /// frame. Payload is encode_shell_request output
    /// (version + one shell-merge record / snapshot /
    /// click-route verb verbatim); bad record shape fails
    /// client-side, malformed or lying reply fails closed.
    /// accepted=false is a real answer (refusal record in
    /// text), not a transport error: caller must treat the
    /// guest shell truth as unchanged. established is
    /// always false in the membrane; no real ManagedShell
    /// agent or guest window is touched by this call.
    pub fn shell(&mut self, record: &str)
        -> Result<ShellResult, SeatError>
    {
        let payload = encode_shell_request(record)
            .ok_or(SeatError::GuestStatus(STATUS_INVALID_PARAMETER))?;
        let data = self.call(SVC_SHELL, &payload)?;
        parse_shell_result(&data).ok_or(SeatError::Truncated)
    }
    /// svc87 frame/input ring record (frame deposit,
    /// input queue, poll-input drain, snapshot), bound
    /// answerer-side to the svc82-armed session.
    pub fn frame_input(&mut self, payload: &[u8])
        -> Result<FrameInputResult, SeatError>
    {
        if payload.len() < 17 || payload.len() > FRAME_INPUT_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != FRAME_INPUT_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_FRAME_INPUT, payload)?;
        parse_frame_input_result(&data).ok_or(SeatError::Truncated)
    }

    /// svc87 pull-pixels record: deposited pixel bytes
    /// for one bound surface, seq/checksum exact or the
    /// answerer refuses whole. established=false always.
    pub fn frame_pull(&mut self, payload: &[u8])
        -> Result<FramePullResult, SeatError>
    {
        if payload.len() < 17 || payload.len() > FRAME_INPUT_MAX
            || u32::from_le_bytes(payload[..4].try_into().unwrap())
                != FRAME_INPUT_VERSION
        { return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER)); }
        let data = self.call(SVC_FRAME_INPUT, payload)?;
        parse_frame_pull_result(&data).ok_or(SeatError::Truncated)
    }

    pub fn ping(&mut self) -> Result<(), SeatError> {
        let data = self.call(SVC_SEAT_PING, b"rt-seat")?;
        if data == b"rt-seat" {
            Ok(())
        } else {
            Err(SeatError::Truncated)
        }
    }
}

/// Answerer side, shared by the fake guest in tests and (later)
/// the real guest answerer shape: handler returns (status, data);
/// unknown services must return STATUS_NOT_IMPLEMENTED.
pub fn serve_connection(
    stream: &mut SeatStream,
    handler: &mut impl FnMut(u32, &[u8]) -> (i32, Vec<u8>),
) -> Result<(), SeatError> {
    loop {
        let (service, payload) = match read_frame(stream) {
            Ok(f) => f,
            // Host hung up between frames: clean end of session.
            Err(SeatError::GuestDead) => return Ok(()),
            Err(e) => return Err(e),
        };
        let (status, data) = handler(service, &payload);
        let mut body = Vec::with_capacity(4 + data.len());
        body.extend_from_slice(&status.to_le_bytes());
        body.extend_from_slice(&data);
        let resp = frame(service, &body)?;
        stream.write_all(&resp)?;
    }
}

/// Stub NK seat answerer for the arm services: svc82 logon-arm,
/// svc83 logoff, svc84 shutdown (same logon state, one session
/// lifecycle), svc85 clipboard (seat-clipboard membrane state,
/// bound to the one session+user that armed it), and
/// svc81 fence-establish, svc86 shell-merge guest records
/// (stub/recorded agent state, established always false),
/// svc87 frame/input ring (presenter surfaces + queued
/// input, bound to the svc82-armed session + svc86 focus),
/// plus svc70 ping echo, everything
/// else STATUS_NOT_IMPLEMENTED. State persists across calls and
/// across connections, so a second logon arm hits the
/// single-session guard, any second fence-establish (same
/// or different root) is refused, and a second clipboard
/// owner is refused, exactly as one long-lived
/// seat with one root/session/shell/profile would.
/// Membrane: this is the stub NK arm shape, not an NK guest;
/// established=true here proves the wire round-trip only, and
/// svc85 established is always false.
#[derive(Default)]
pub struct StubNkSeat {
    pub logon: LogonArmState,
    pub fence: FenceEstablishState,
    pub clipboard: ClipboardState,
    pub shell: ShellState,
    pub frame_input: FrameInputState,
}

impl StubNkSeat {
    /// svc86 records bound to the svc82-armed session on
    /// this same seat, or refused whole (exact reason).
    /// established=false always in the membrane.
    pub fn shell_binding(&self) -> Result<BoundShellSession, String> {
        shell_session_binding(&self.logon, &self.shell)
    }
    pub fn handle(&mut self, service: u32, payload: &[u8]) -> (i32, Vec<u8>) {
        match service {
            SVC_SEAT_PING => (STATUS_OK, payload.to_vec()),
            SVC_LOGON_ARM => answer_logon_arm_with_state(&mut self.logon, payload),
            SVC_LOGOFF => answer_logoff_with_state(&mut self.logon, payload),
            SVC_SHUTDOWN => answer_shutdown_with_state(&mut self.logon, payload),
            SVC_CLIPBOARD => {
                answer_clipboard_with_state(&mut self.clipboard, payload)
            }
            SVC_SHELL => {
                // Snapshot binding line carries this seat's
                // own svc82-armed record; presenters fetch
                // armed truth here, env copy cannot drift.
                self.shell.binding =
                    Some(snapshot_binding(&self.logon));
                answer_shell_with_state(&mut self.shell, payload)
            }
            SVC_FRAME_INPUT => answer_frame_input_with_state(
                &mut self.frame_input, &self.logon,
                &self.shell, payload),
            SVC_FENCE_ESTABLISH => {
                answer_fence_establish_with_state(&mut self.fence, payload)
            }
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        }
    }
}

/// Serve the stub NK seat on a TCP listener forever: one
/// thread per connection, seat state locked per frame.
/// Relevance plain: seat ring owns shared truth both
/// sides paint into, so the guest arm depositing svc87
/// frames / originating svc86 records and the host
/// presenter polling svc86/svc87 must be connected at
/// the same time; the old one-connection-at-a-time loop
/// starved every guest-side connection behind the
/// presenter's held socket (2026-12-24 live presenter
/// leg, deposit timed out). Frame-atomic locking keeps
/// one root/session/shell/profile truth; a bad
/// connection fails that connection only, never the
/// listener; answerer state persists across connections.
pub fn serve_stub_nk_tcp(listener: TcpListener) -> Result<(), SeatError> {
    let seat = std::sync::Arc::new(std::sync::Mutex::new(
        StubNkSeat::default(),
    ));
    loop {
        let (tcp, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        let _ = tcp.set_nodelay(true);
        // A client that connects and goes silent cannot wedge
        // the seat for the next connection.
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(30)));
        let seat = std::sync::Arc::clone(&seat);
        std::thread::spawn(move || {
            let mut stream = SeatStream::Tcp(tcp);
            let _ = serve_connection(
                &mut stream,
                &mut |service, payload| {
                    let mut seat = seat
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    seat.handle(service, payload)
                },
            );
        });
    }
}

/// Spawn the stub NK seat on 127.0.0.1 with an ephemeral port.
/// Returns the address to connect_tcp to. Membrane/container
/// shape: loopback socket, stub answerer; not PC, not vsock,
/// not an NK guest.
pub fn spawn_stub_nk_tcp() -> Result<(String, std::thread::JoinHandle<()>), SeatError> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?.to_string();
    let handle = std::thread::spawn(move || {
        let _ = serve_stub_nk_tcp(listener);
    });
    Ok((addr, handle))
}

#[cfg(target_os = "linux")]
mod vsock_sys {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct SockaddrVm {
        pub svm_family: u16,
        pub svm_reserved1: u16,
        pub svm_port: u32,
        pub svm_cid: u32,
        pub svm_flags: u8,
        pub svm_zero: [u8; 3],
    }

    #[repr(C)]
    pub struct Timeval {
        pub tv_sec: i64,
        pub tv_usec: i64,
    }

    extern "C" {
        pub fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        pub fn connect(fd: i32, addr: *const c_void, len: u32) -> i32;
        pub fn setsockopt(fd: i32, level: i32, name: i32, val: *const c_void, len: u32) -> i32;
        pub fn close(fd: i32) -> i32;
    }
}

#[cfg(target_os = "linux")]
fn set_sock_timeouts(fd: i32, timeout: Duration) -> Result<(), SeatError> {
    const SOL_SOCKET: i32 = 1;
    const SO_RCVTIMEO: i32 = 20;
    const SO_SNDTIMEO: i32 = 21;
    let tv = vsock_sys::Timeval {
        tv_sec: timeout.as_secs() as i64,
        tv_usec: timeout.subsec_micros() as i64,
    };
    for name in [SO_RCVTIMEO, SO_SNDTIMEO] {
        let rc = unsafe {
            vsock_sys::setsockopt(
                fd,
                SOL_SOCKET,
                name,
                &tv as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<vsock_sys::Timeval>() as u32,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn connect_vsock_port(guest_cid: u32, port: u32, timeout: Duration) -> Result<SeatClient, SeatError> {
    use std::os::unix::io::FromRawFd;
    const SOCK_STREAM: i32 = 1;
    if guest_cid <= VMADDR_CID_HOST {
        return Err(SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    }
    let fd = unsafe { vsock_sys::socket(AF_VSOCK, SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error().into());
    }
    // Timeouts before connect so a dead guest cannot hang the host.
    if let Err(e) = set_sock_timeouts(fd, timeout) {
        unsafe { vsock_sys::close(fd) };
        return Err(e);
    }
    let addr = vsock_sys::SockaddrVm {
        svm_family: AF_VSOCK as u16,
        svm_reserved1: 0,
        svm_port: port,
        svm_cid: guest_cid,
        svm_flags: 0,
        svm_zero: [0; 3],
    };
    let rc = unsafe {
        vsock_sys::connect(
            fd,
            &addr as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<vsock_sys::SockaddrVm>() as u32,
        )
    };
    if rc != 0 {
        let e = io::Error::last_os_error();
        unsafe { vsock_sys::close(fd) };
        // Refused/reset on connect = no answerer = guest not ready.
        return Err(match e.kind() {
            io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset => {
                SeatError::GuestDead
            }
            _ => e.into(),
        });
    }
    // UnixStream is only an fd owner here; the fd is a vsock.
    let stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
    SeatClient::from_stream(SeatStream::Vsock(stream), timeout)
}
