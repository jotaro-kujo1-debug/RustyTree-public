//! RustyTree stitch slice 2 guest agent.
//!
//! Runs inside NK Session 1 (nkgui-style, staged as Setup CmdLine
//! or launched by winlogon session), answers ONE allowlisted
//! win32k service: NtUserEnumDisplayMonitors (0x104a), by calling
//! user32 EnumDisplayMonitors, which lands in genuine win32k.sys
//! hosted by NK's shadow SSDT. Session 0 fails closed: writes
//! nothing, exits nonzero.
//!
//! Transport truth, verified in jgarzik/nk source 2026-12-19:
//! NK guest has no virtio-serial device and no user-mode serial
//! channel; COM1 is kernel tracing console. Until a guest channel
//! device exists, the agent writes the NKVC Graphics response
//! frame to \??\C:\nk\crossing-response.bin plus a handshake
//! witness \??\C:\nk\crossing-handshake.txt (session, service,
//! monitor count, rects). Host bridge (scripts/win32k-crossing-
//! bridge.py) serves that frame on the unix datagram socket the
//! Wine win32u redirect talks to. Frame format identical to
//! src/win32k_crossing.rs Win32kResponse on ChannelId::Graphics.

#![no_std]
#![no_main]

use core::ffi::c_void;
use core::panic::PanicInfo;

type Handle = *mut c_void;
type Bool = i32;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: Handle,
    object_name: *const UnicodeString,
    attributes: u32,
    security_descriptor: *const c_void,
    security_quality_of_service: *const c_void,
}

#[repr(C)]
#[derive(Default)]
struct IoStatusBlock {
    status: i32,
    information: usize,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> Bool;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: *const c_void,
                      ta: *const c_void, inherit: Bool, flags: u32,
                      env: *const c_void, cwd: *const u16,
                      startup: *mut u8, info: *mut u8) -> Bool;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(ex_style: u32, class: *const u16, name: *const u16,
        style: u32, x: i32, y: i32, w: i32, h: i32, parent: Handle,
        menu: Handle, instance: Handle, param: *mut c_void) -> Handle;
    fn DestroyWindow(hwnd: Handle) -> Bool;
    fn IsWindow(hwnd: Handle) -> Bool;
    fn ShowWindow(hwnd: Handle, cmd: i32) -> Bool;
    fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> Bool;
    fn PeekMessageW(msg: *mut u8, hwnd: Handle, min: u32, max: u32, remove: u32) -> Bool;
    fn RegisterClassW(wc: *const WndClassW) -> u16;
    fn DefWindowProcW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn SendMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn EnumDisplayMonitors(
        hdc: Handle,
        clip: *const Rect,
        proc: extern "system" fn(Handle, Handle, *mut Rect, isize) -> Bool,
        data: isize,
    ) -> Bool;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut Handle,
        access: u32,
        attrs: *const ObjectAttributes,
        io: *mut IoStatusBlock,
        alloc: *const i64,
        file_attrs: u32,
        share: u32,
        disposition: u32,
        options: u32,
        ea: *const c_void,
        ea_len: u32,
    ) -> i32;
    fn NtWriteFile(
        handle: Handle,
        event: Handle,
        apc: *const c_void,
        ctx: *mut c_void,
        io: *mut IoStatusBlock,
        buf: *const u8,
        len: u32,
        offset: *const i64,
        key: *const u32,
    ) -> i32;
    fn NtClose(handle: Handle) -> i32;
    fn NtOpenEvent(handle: *mut Handle, access: u32, attrs: *const ObjectAttributes) -> i32;
    fn NtWaitForSingleObject(handle: Handle, alertable: u8, timeout: *const i64) -> i32;
    fn NtTerminateProcess(process: Handle, status: i32) -> i32;
}

#[repr(C)]
struct WndClassW {
    style: u32,
    _pad: u32,
    wndproc: extern "system" fn(Handle, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    brush: Handle,
    menu_name: *const u16,
    class_name: *const u16,
}

static mut CB_SEEN: u64 = 0;
static mut CB_MSG: u64 = 0;
static mut CB_W: u64 = 0;

/// Wndproc reached only through genuine win32k
/// KeUserModeCallback (create/send dispatch). Records the
/// callback witness message WM_USER+8 + correlation wparam,
/// returns magic 0x52544342 ("RTCB").
extern "system" fn cb_wndproc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
    if msg == 0x0408 {
        unsafe { CB_SEEN = 1; CB_MSG = msg as u64; CB_W = wparam as u64; }
        return 0x5254_4342;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

static mut MONITORS: [Rect; 8] = [Rect { left: 0, top: 0, right: 0, bottom: 0 }; 8];
static mut COUNT: usize = 0;

extern "system" fn enum_proc(_mon: Handle, _dc: Handle, rect: *mut Rect, _data: isize) -> Bool {
    unsafe {
        if COUNT < 8 && !rect.is_null() {
            MONITORS[COUNT] = *rect;
            COUNT += 1;
        }
    }
    1
}

fn write_file(path: &[u16], bytes: &[u8]) -> bool {
    let name = UnicodeString {
        length: ((path.len() - 1) * 2) as u16,
        maximum_length: (path.len() * 2) as u16,
        buffer: path.as_ptr(),
    };
    let attrs = ObjectAttributes {
        length: core::mem::size_of::<ObjectAttributes>() as u32,
        root_directory: core::ptr::null_mut(),
        object_name: &name,
        attributes: 0x40, // OBJ_CASE_INSENSITIVE
        security_descriptor: core::ptr::null(),
        security_quality_of_service: core::ptr::null(),
    };
    let mut handle: Handle = core::ptr::null_mut();
    let mut io = IoStatusBlock::default();
    // FILE_GENERIC_WRITE, share all, FILE_OVERWRITE_IF, synchronous
    let st = unsafe {
        NtCreateFile(
            &mut handle, 0x4000_0000, &attrs, &mut io,
            core::ptr::null(), 0x80, 0x7, 5, 0x20,
            core::ptr::null(), 0,
        )
    };
    if st < 0 || handle.is_null() {
        return false;
    }
    let mut io2 = IoStatusBlock::default();
    let st = unsafe {
        NtWriteFile(
            handle, core::ptr::null_mut(), core::ptr::null(),
            core::ptr::null_mut(), &mut io2, bytes.as_ptr(),
            bytes.len() as u32, core::ptr::null(), core::ptr::null(),
        )
    };
    unsafe { NtClose(handle) };
    st >= 0
}

fn put_u16(b: &mut [u8], at: usize, v: u16) { b[at..at + 2].copy_from_slice(&v.to_le_bytes()); }
fn put_u32(b: &mut [u8], at: usize, v: u32) { b[at..at + 4].copy_from_slice(&v.to_le_bytes()); }
fn put_u64(b: &mut [u8], at: usize, v: u64) { b[at..at + 8].copy_from_slice(&v.to_le_bytes()); }

fn write_response_frame(path: &[u16], service: u32, values: &[u64]) -> bool {
    let mut frame = [0u8; 24 + 12 + 8 * 8];
    frame[0..4].copy_from_slice(b"NKVC");
    put_u16(&mut frame, 4, 1);
    put_u16(&mut frame, 6, 5);
    put_u16(&mut frame, 8, 0x101);
    put_u64(&mut frame, 12, 1);
    put_u32(&mut frame, 20, (12 + values.len() * 8) as u32);
    put_u32(&mut frame, 24, service);
    put_u32(&mut frame, 28, 1);
    put_u32(&mut frame, 32, values.len() as u32);
    for (i, v) in values.iter().enumerate() {
        put_u64(&mut frame, 36 + i * 8, *v);
    }
    write_file(path, &frame[..24 + 12 + values.len() * 8])
}

#[unsafe(no_mangle)]
pub extern "C" fn mainCRTStartup() -> ! {
    let mut session: u32 = 0;
    let ok = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    if ok == 0 || session == 0 {
        // Session 0 never answers. Staged as wininit.exe, its only
        // job is the nkgui keepalive: wait for NkGuiDone, no frame.
        const EV: &[u16] = &[
            0x5c,0x42,0x61,0x73,0x65,0x4e,0x61,0x6d,0x65,0x64,0x4f,0x62,0x6a,0x65,0x63,0x74,0x73,
            0x5c,0x4e,0x6b,0x47,0x75,0x69,0x44,0x6f,0x6e,0x65,0,
        ]; // \BaseNamedObjects\NkGuiDone
        let name = UnicodeString { length: ((EV.len()-1)*2) as u16,
            maximum_length: (EV.len()*2) as u16, buffer: EV.as_ptr() };
        let attrs = ObjectAttributes { length: core::mem::size_of::<ObjectAttributes>() as u32,
            root_directory: core::ptr::null_mut(), object_name: &name, attributes: 0x40,
            security_descriptor: core::ptr::null(), security_quality_of_service: core::ptr::null() };
        let mut ev: Handle = core::ptr::null_mut();
        if unsafe { NtOpenEvent(&mut ev, 0x0010_0000, &attrs) } >= 0 && !ev.is_null() {
            unsafe { NtWaitForSingleObject(ev, 0, core::ptr::null()) };
            unsafe { NtTerminateProcess(-1isize as Handle, 0) };
        }
        unsafe { NtTerminateProcess(-1isize as Handle, 0xC000_0022u32 as i32) };
        loop {}
    }
    const STAGE: &[u16] = &[0x5c,0x3f,0x3f,0x5c,0x43,0x3a,0x5c,0x6e,0x6b,0x5c,0x61,0x67,0x65,0x6e,0x74,0x2d,0x73,0x74,0x61,0x67,0x65,0x2e,0x74,0x78,0x74,0];
    let mut stage = [0u8; 32];
    stage[..16].copy_from_slice(b"NKAGENT stage=s1");
    stage[16] = b'0' + (session % 10) as u8; stage[17] = b'\n';
    write_file(STAGE, &stage[..18]);
    let ok = unsafe { EnumDisplayMonitors(core::ptr::null_mut(), core::ptr::null(), enum_proc, 0) };
    let count = unsafe { COUNT };
    if ok == 0 || count == 0 {
        unsafe { NtTerminateProcess(-1isize as Handle, 0xC000_0001u32 as i32) };
        loop {}
    }
    // NKVC frame: header 24, payload service/status/value_count/values
    let values = 1 + count * 5;
    let mut frame = [0u8; 24 + 12 + (1 + 8 * 5) * 8];
    frame[0..4].copy_from_slice(b"NKVC");
    put_u16(&mut frame, 4, 1); // version
    put_u16(&mut frame, 6, 5); // ChannelId::Graphics
    put_u16(&mut frame, 8, 0x101); // MSG_WIN32K_RESPONSE
    put_u64(&mut frame, 12, 1); // sequence
    put_u32(&mut frame, 20, (12 + values * 8) as u32);
    put_u32(&mut frame, 24, 0x104a); // NtUserEnumDisplayMonitors
    put_u32(&mut frame, 28, 1); // status TRUE
    put_u32(&mut frame, 32, values as u32);
    put_u64(&mut frame, 36, count as u64);
    for i in 0..count {
        let r = unsafe { MONITORS[i] };
        let base = 36 + (1 + i * 5) * 8;
        put_u64(&mut frame, base, r.left as i64 as u64);
        put_u64(&mut frame, base + 8, r.top as i64 as u64);
        put_u64(&mut frame, base + 16, r.right as i64 as u64);
        put_u64(&mut frame, base + 24, r.bottom as i64 as u64);
        put_u64(&mut frame, base + 32, if i == 0 { 1 } else { 0 });
    }
    let frame_len = 24 + 12 + values * 8;
    const RESP: &[u16] = &[
        0x5c, 0x3f, 0x3f, 0x5c, 0x43, 0x3a, 0x5c, 0x6e, 0x6b, 0x5c, // \??\C:\nk\
        0x63, 0x72, 0x6f, 0x73, 0x73, 0x69, 0x6e, 0x67, 0x2d, // crossing-
        0x72, 0x65, 0x73, 0x70, 0x6f, 0x6e, 0x73, 0x65, 0x2e, 0x62, 0x69, 0x6e, 0,
    ];
    let wrote = write_file(RESP, &frame[..frame_len]);
    // CreateWindowEx crossing: real window in genuine win32k
    // (STATIC predefined class), then DestroyWindow. Both
    // answers written as NKVC frames; host binds HWND token
    // from create frame, drops it on destroy frame.
    const STATIC_CLS: &[u16] = &[0x53,0x54,0x41,0x54,0x49,0x43,0];
    const WIN_NAME: &[u16] = &[0x52,0x75,0x73,0x74,0x79,0x54,0x72,0x65,0x65,0];
    let hwnd = unsafe { CreateWindowExW(0, STATIC_CLS.as_ptr(), WIN_NAME.as_ptr(),
        0x00CF_0000, 10, 10, 320, 200, core::ptr::null_mut(),
        core::ptr::null_mut(), GetModuleHandleW(core::ptr::null()),
        core::ptr::null_mut()) };
    let is_win = if hwnd.is_null() { 0 } else { unsafe { IsWindow(hwnd) } };
    if !hwnd.is_null() { unsafe { ShowWindow(hwnd, 5) }; }
    const CRESP: &[u16] = &[
        0x5c,0x3f,0x3f,0x5c,0x43,0x3a,0x5c,0x6e,0x6b,0x5c,
        0x63,0x72,0x6f,0x73,0x73,0x69,0x6e,0x67,0x2d,0x63,0x72,0x65,0x61,0x74,0x65,0x2d,
        0x72,0x65,0x73,0x70,0x6f,0x6e,0x73,0x65,0x2e,0x62,0x69,0x6e,0,
    ];
    let wrote_create = write_response_frame(CRESP, 0x1074,
        &[hwnd as u64, is_win as u64, 10, 10, 320, 200]);
    // Message queue ownership start: post WM_USER+7 with
    // correlation 7 in wparam to the real window, retrieve it
    // from this thread's genuine win32k queue (PeekMessage
    // PM_REMOVE). Guest thread owns queue; host token/correlation
    // protocol is src/win32k_crossing.rs MessageQueueTable.
    let posted = if hwnd.is_null() { 0 } else {
        unsafe { PostMessageW(hwnd, 0x0407, 7, 0) } };
    let mut msgbuf = [0u8; 48];
    let got = if posted == 0 { 0 } else {
        unsafe { PeekMessageW(msgbuf.as_mut_ptr(), hwnd, 0x0407, 0x0407, 1) } };
    let q_msg = u32::from_le_bytes(msgbuf[8..12].try_into().unwrap()) as u64;
    let q_w = u64::from_le_bytes(msgbuf[16..24].try_into().unwrap());
    let q_l = u64::from_le_bytes(msgbuf[24..32].try_into().unwrap());
    const QRESP: &[u16] = &[
        0x5c,0x3f,0x3f,0x5c,0x43,0x3a,0x5c,0x6e,0x6b,0x5c,
        0x63,0x72,0x6f,0x73,0x73,0x69,0x6e,0x67,0x2d,0x71,0x75,0x65,0x75,0x65,0x2d,
        0x72,0x65,0x73,0x70,0x6f,0x6e,0x73,0x65,0x2e,0x62,0x69,0x6e,0,
    ];
    let wrote_queue = write_response_frame(QRESP, 0x1006,
        &[hwnd as u64, posted as u64, got as u64, q_msg, q_w, q_l, q_w]);
    // Persistent window + KeUserModeCallback wndproc path:
    // custom class window stays alive across SendMessage;
    // genuine win32k calls back into cb_wndproc, which
    // records WM_USER+8/corr=8 and returns magic. Frame
    // values=[hwnd, seen, msg, corr, result, is_window_after]
    // (service NtUserMessageCall 0x1007). Destroyed only
    // after witness written.
    const CB_CLS: &[u16] = &[0x52,0x75,0x73,0x74,0x79,0x54,0x72,0x65,0x65,0x43,0x62,0];
    let wc = WndClassW {
        style: 0, _pad: 0, wndproc: cb_wndproc,
        cls_extra: 0, wnd_extra: 0,
        instance: unsafe { GetModuleHandleW(core::ptr::null()) },
        icon: core::ptr::null_mut(), cursor: core::ptr::null_mut(),
        brush: core::ptr::null_mut(), menu_name: core::ptr::null(),
        class_name: CB_CLS.as_ptr(),
    };
    let atom = unsafe { RegisterClassW(&wc) };
    let cb_hwnd = if atom == 0 { core::ptr::null_mut() } else {
        unsafe { CreateWindowExW(0, CB_CLS.as_ptr(), WIN_NAME.as_ptr(),
            0x00CF_0000, 30, 30, 320, 200, core::ptr::null_mut(),
            core::ptr::null_mut(), GetModuleHandleW(core::ptr::null()),
            core::ptr::null_mut()) } };
    if !cb_hwnd.is_null() { unsafe { ShowWindow(cb_hwnd, 5) }; }
    let cb_result = if cb_hwnd.is_null() { 0 } else {
        unsafe { SendMessageW(cb_hwnd, 0x0408, 8, 0) } };
    let cb_seen = unsafe { CB_SEEN };
    let cb_msg = unsafe { CB_MSG };
    let cb_w = unsafe { CB_W };
    let cb_alive = if cb_hwnd.is_null() { 0 } else { unsafe { IsWindow(cb_hwnd) } };
    const CBRESP: &[u16] = &[
        0x5c,0x3f,0x3f,0x5c,0x43,0x3a,0x5c,0x6e,0x6b,0x5c,
        0x63,0x72,0x6f,0x73,0x73,0x69,0x6e,0x67,0x2d,0x63,0x61,0x6c,0x6c,0x62,0x61,0x63,0x6b,0x2d,
        0x72,0x65,0x73,0x70,0x6f,0x6e,0x73,0x65,0x2e,0x62,0x69,0x6e,0,
    ];
    let wrote_callback = write_response_frame(CBRESP, 0x1007,
        &[cb_hwnd as u64, cb_seen, cb_msg, cb_w,
          cb_result as u64, cb_alive as u64]);
    let cb_destroyed = if cb_hwnd.is_null() { 0 } else { unsafe { DestroyWindow(cb_hwnd) } };
    let destroyed = if hwnd.is_null() { 0 } else { unsafe { DestroyWindow(hwnd) } };
    let is_after = if hwnd.is_null() { 0 } else { unsafe { IsWindow(hwnd) } };
    const DRESP: &[u16] = &[
        0x5c,0x3f,0x3f,0x5c,0x43,0x3a,0x5c,0x6e,0x6b,0x5c,
        0x63,0x72,0x6f,0x73,0x73,0x69,0x6e,0x67,0x2d,0x64,0x65,0x73,0x74,0x72,0x6f,0x79,0x2d,
        0x72,0x65,0x73,0x70,0x6f,0x6e,0x73,0x65,0x2e,0x62,0x69,0x6e,0,
    ];
    let wrote_destroy = write_response_frame(DRESP, 0x109a,
        &[hwnd as u64, destroyed as u64, is_after as u64]);
    // Handshake witness: session + service + count, plain text.
    let mut hs = [0u8; 256];
    let prefix = b"NKAGENT session=";
    hs[..prefix.len()].copy_from_slice(prefix);
    let mut at = prefix.len();
    hs[at] = b'0' + (session % 10) as u8;
    at += 1;
    let mid = b" service=0x104a monitors=";
    hs[at..at + mid.len()].copy_from_slice(mid);
    at += mid.len();
    hs[at] = b'0' + (count % 10) as u8;
    at += 1;
    let win = b" create=0x1074 hwnd=";
    hs[at..at + win.len()].copy_from_slice(win); at += win.len();
    // hwnd hex, no leading zeros beyond one digit
    let mut v = hwnd as u64; let mut digits = [0u8; 16]; let mut nd = 0;
    if v == 0 { digits[0] = b'0'; nd = 1; }
    while v > 0 { let d = (v & 0xf) as u8;
        digits[nd] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
        nd += 1; v >>= 4; }
    hs[at] = b'0'; hs[at + 1] = b'x'; at += 2;
    for i in (0..nd).rev() { hs[at] = digits[i]; at += 1; }
    let tail = b" destroy=0x109a destroyed=";
    hs[at..at + tail.len()].copy_from_slice(tail); at += tail.len();
    hs[at] = if destroyed != 0 { b'1' } else { b'0' }; at += 1;
    let tail2 = b" is_after=";
    hs[at..at + tail2.len()].copy_from_slice(tail2); at += tail2.len();
    hs[at] = if is_after != 0 { b'1' } else { b'0' }; at += 1;
    let qt = b" queue=0x1006 posted=";
    hs[at..at + qt.len()].copy_from_slice(qt); at += qt.len();
    hs[at] = if posted != 0 { b'1' } else { b'0' }; at += 1;
    let qt2 = b" got=";
    hs[at..at + qt2.len()].copy_from_slice(qt2); at += qt2.len();
    hs[at] = if got != 0 { b'1' } else { b'0' }; at += 1;
    let qt3 = b" msg=0x407 corr=7";
    hs[at..at + qt3.len()].copy_from_slice(qt3); at += qt3.len();
    let ct = b" callback=0x1007 seen=";
    hs[at..at + ct.len()].copy_from_slice(ct); at += ct.len();
    hs[at] = if cb_seen != 0 { b'1' } else { b'0' }; at += 1;
    let ct2 = b" msg=0x408 corr=8 alive=";
    hs[at..at + ct2.len()].copy_from_slice(ct2); at += ct2.len();
    hs[at] = if cb_alive != 0 { b'1' } else { b'0' }; at += 1;
    hs[at] = b'\n';
    at += 1;
    const HS: &[u16] = &[
        0x5c, 0x3f, 0x3f, 0x5c, 0x43, 0x3a, 0x5c, 0x6e, 0x6b, 0x5c,
        0x63, 0x72, 0x6f, 0x73, 0x73, 0x69, 0x6e, 0x67, 0x2d,
        0x68, 0x61, 0x6e, 0x64, 0x73, 0x68, 0x61, 0x6b, 0x65, 0x2e, 0x74, 0x78, 0x74, 0,
    ];
    let wrote_hs = write_file(HS, &hs[..at]);
    // Chain to genuine nkgui proof so gui scenario verdict still
    // comes from NK's own Session 1 checks.
    let mut cmd: [u16; 48] = [0; 48];
    let src: &[u16] = &[0x43,0x3a,0x5c,0x57,0x69,0x6e,0x64,0x6f,0x77,0x73,0x5c,0x53,0x79,0x73,0x74,0x65,0x6d,0x33,0x32,0x5c,0x6e,0x6b,0x67,0x75,0x69,0x2d,0x72,0x65,0x61,0x6c,0x2e,0x65,0x78,0x65,0x20,0x2d,0x2d,0x73,0x65,0x73,0x73,0x69,0x6f,0x6e,0x31,0];
    cmd[..src.len()].copy_from_slice(src);
    let mut startup = [0u8; 104]; startup[0..4].copy_from_slice(&104u32.to_le_bytes());
    let mut info = [0u8; 24];
    let spawned = unsafe { CreateProcessW(core::ptr::null(), cmd.as_mut_ptr(),
        core::ptr::null(), core::ptr::null(), 0, 0, core::ptr::null(),
        core::ptr::null(), startup.as_mut_ptr(), info.as_mut_ptr()) };
    if spawned != 0 {
        let proc = unsafe { *(info.as_ptr() as *const Handle) };
        unsafe { WaitForSingleObject(proc, 0xFFFF_FFFF) };
    }
    let status = if wrote && wrote_hs && wrote_create && wrote_destroy && wrote_queue && wrote_callback && posted != 0 && got != 0 && q_msg == 0x407 && q_w == 7 && !hwnd.is_null() && destroyed != 0 && is_after == 0 && !cb_hwnd.is_null() && cb_seen == 1 && cb_msg == 0x408 && cb_w == 8 && cb_result == 0x5254_4342 && cb_alive != 0 && cb_destroyed != 0 { 0 } else { 0xC000_0001u32 as i32 };
    unsafe { NtTerminateProcess(-1isize as Handle, status) };
    loop {}
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}
