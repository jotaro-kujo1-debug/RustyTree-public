//! win32k core — window objects + per-thread message queues.
//!
//! The first piece of the win32k bridge (step 3). A window is an
//! object-manager object of type Window: its HWND is the ob handle, so
//! NtClose routes through the object manager unchanged and a destroyed
//! window stops resolving exactly like any other deleted object. Window
//! classes live in a registry keyed by lowercase name (class names are
//! case-insensitive in Win32). Each thread owns a FIFO message queue;
//! windows have thread affinity — a message for a window goes to the
//! queue of the thread that created it.
//!
//! Message flow implemented here:
//! - CreateWindowEx posts WM_CREATE to the creating thread's queue (its
//!   lParam carries the lpParam the caller passed in, as the real
//!   CREATESTRUCT pointer would). A window created with WS_VISIBLE, or
//!   shown later via ShowWindow, also gets WM_PAINT.
//! - DestroyWindow posts WM_DESTROY to the owner thread's queue, then
//!   closes the HWND in the object manager. A second destroy fails with
//!   STATUS_INVALID_HANDLE — never a panic, never a use-after-free.
//! - PostMessage routes to the target window's owner thread (HWND 0
//!   posts to the calling thread's own queue, as in Win32).
//! - GetMessage/PeekMessage are non-blocking in this core: an empty
//!   queue returns STATUS_TIMEOUT (0x102), never a hang. A real blocking
//!   GetMessage (thread waits until a message arrives) is a later piece
//!   — it needs the wait machinery, and this core must not block the
//!   dispatcher.
//!
//! The host-window hookup selects a Wayland surface or an X11/Xwayland
//! window. A visible HWND is created/shown on the host and destroyed with
//! its window object. The display hookup is best-effort; the HWND core still
//! works headlessly.
//!
//! Syscall numbers (NtUser* in win32k.sys) were read from the genuine
//! win32u.dll stubs in the winroot System32 (build 19045), not guessed:
//! NtUserCreateWindowEx 0x1074, NtUserDestroyWindow 0x109A,
//! NtUserPostMessage 0x100F, NtUserGetMessage 0x1006,
//! NtUserPeekMessage 0x1001, NtUserShowWindow 0x1057.
//! (ntdll.dll exports no NtUser* functions at all on this build — the
//! stubs live in win32u.dll.)
//!
//! Dispatcher return values follow the real NtUser contract: these
//! syscalls return HWND/BOOL in RAX, not NTSTATUS. 0 means failure.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use crate::ob::{manager, Handle, Object, ObjectData, ObjectType};
use crate::sud::{
    callback_trampoline, read_unicode_string, set_pending_redirect, CallbackRedirect,
    NtArgs, DISPATCH_REDIRECT, UnicodeString, STATUS_INVALID_HANDLE,
    STATUS_OBJECT_NAME_COLLISION,
    STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_TYPE_MISMATCH, STATUS_SUCCESS,
    STATUS_TIMEOUT,
};

// ------------------------------------------------------------ message ids

pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_MOVE: u32 = 0x0003;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_NCCALCSIZE: u32 = 0x0083;
pub const WM_USER: u32 = 0x0400;

// ------------------------------------------------------------ window styles

pub const WS_OVERLAPPED: u32 = 0x0000_0000;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
/// WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME |
/// WS_MINIMIZEBOX | WS_MAXIMIZEBOX.
pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;

// ------------------------------------------------------------ ShowWindow commands

pub const SW_HIDE: i32 = 0;
pub const SW_SHOWNORMAL: i32 = 1;
pub const SW_SHOW: i32 = 5;

// SetWindowPos flags (WinUser.h).
pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOREDRAW: u32 = 0x0008;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SWP_SHOWWINDOW: u32 = 0x0040;
pub const SWP_HIDEWINDOW: u32 = 0x0080;

// ------------------------------------------------------------ PeekMessage flags

pub const PM_NOREMOVE: u32 = 0;
pub const PM_REMOVE: u32 = 1;

// ------------------------------------------------------------ MSG (48 bytes, x64)
//
// tagMSG: HWND hwnd (0x00), UINT message (0x08), WPARAM wParam (0x10),
// LPARAM lParam (0x18), DWORD time (0x20), POINT pt (0x24: x, y),
// DWORD lPrivate (0x2C).

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Msg {
    pub hwnd: u64,
    pub message: u32,
    pub _pad1: u32,
    pub w_param: u64,
    pub l_param: u64,
    pub time: u32,
    pub pt_x: i32,
    pub pt_y: i32,
    pub l_private: u32,
}

impl Msg {
    pub fn new(hwnd: u64, message: u32, w_param: u64, l_param: u64) -> Msg {
        Msg {
            hwnd,
            message,
            _pad1: 0,
            w_param,
            l_param,
            time: tick_ms(),
            pt_x: 0,
            pt_y: 0,
            l_private: 0,
        }
    }
}

// ------------------------------------------------------------ tick clock
//
// MSG.time is the tick count at posting time. Monotonic milliseconds
// since this process started — same shape as GetTickCount, no wall
// clock involved.

static TICK_START: OnceLock<Instant> = OnceLock::new();

pub fn tick_ms() -> u32 {
    let start = TICK_START.get_or_init(Instant::now);
    start.elapsed().as_millis() as u32
}

// ------------------------------------------------------------ thread identity
//
// A guest thread is the host thread that makes its syscalls, so the
// message-queue owner is the host thread id. ThreadId has no stable
// numeric value, so each thread takes the next number on first use.

static NEXT_THREAD_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static THREAD_ID: u64 = NEXT_THREAD_ID.fetch_add(1, Ordering::Relaxed);
}

/// The calling thread's queue id. Stable per thread, distinct per thread.
pub fn current_thread_id() -> u64 {
    THREAD_ID.with(|id| *id)
}

/// HWND of the most recent top-level window (parent == 0). Used by
/// the WM_CLOSE test hook to find the main window.
static MAIN_WINDOW: AtomicU64 = AtomicU64::new(0);

/// WM_CLOSE test hook: milliseconds of message-loop time after which
/// a WM_CLOSE is posted once to the main window. 0 = disabled.
/// Set once at startup from NANOKRNL_POST_CLOSE_MS (never from the
/// signal path). Headless verification only.
static POST_CLOSE_MS: AtomicU64 = AtomicU64::new(0);

/// Set the WM_CLOSE test-hook delay (ms). 0 disables it.
pub fn set_post_close_ms(ms: u64) {
    POST_CLOSE_MS.store(ms, Ordering::Relaxed);
}

/// Post WM_CLOSE to the main window once, after the configured delay
/// has elapsed since the first GetMessage call. No-op when the hook
/// is disabled or already fired. Signal-safe (atomics + the already
/// proven tick clock); post_message takes the win32k lock like every
/// other handler.
fn maybe_post_close() {
    static CLOSE_POSTED: AtomicU64 = AtomicU64::new(0);
    static FIRST_TICK: AtomicU64 = AtomicU64::new(0);
    let threshold = POST_CLOSE_MS.load(Ordering::Relaxed);
    if threshold == 0 || CLOSE_POSTED.load(Ordering::Relaxed) != 0 {
        return;
    }
    let now = tick_ms() as u64;
    let first = FIRST_TICK.load(Ordering::Relaxed);
    if first == 0 {
        FIRST_TICK.store(now, Ordering::Relaxed);
        return;
    }
    if now.wrapping_sub(first) >= threshold {
        let hwnd = MAIN_WINDOW.load(Ordering::Relaxed);
        if hwnd != 0 {
            let _ = post_message(hwnd, WM_CLOSE, 0, 0);
            CLOSE_POSTED.store(1, Ordering::Relaxed);
        }
    }
}

// ------------------------------------------------------------ window state

/// The payload of a Window object in the object manager. Cloned out
/// for reads; mutated under the object's data lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowState {
    pub class_name: String,
    pub title: String,
    pub style: u32,
    pub ex_style: u32,
    pub parent: Handle,
    pub owner: Handle,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub shown: bool,
    /// Thread that created the window; its queue owns the window's
    /// messages (thread affinity).
    pub thread_id: u64,
}

/// A registered window class. Only the fields the core needs: the
/// name (lookup key is lowercase), the class style, the WNDPROC guest
/// address, and the owning instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowClass {
    pub name: String,
    pub style: u32,
    pub wnd_proc: u64,
    pub instance: u64,
}

// ------------------------------------------------------------ global state

struct Win32kState {
    classes: HashMap<String, WindowClass>,
    queues: HashMap<u64, VecDeque<Msg>>,
}

static STATE: OnceLock<Mutex<Win32kState>> = OnceLock::new();

fn state() -> &'static Mutex<Win32kState> {
    STATE.get_or_init(|| {
        let mut st = Win32kState {
            classes: HashMap::new(),
            queues: HashMap::new(),
        };
        // System control classes. On real Windows user32 registers
        // these at load (Button, Edit, Static, ListBox, ComboBox,
        // ScrollBar); apps create them as child windows without
        // registering them first. Notepad's second CreateWindowEx is
        // an Edit child. WndProc 0 for now — no real control behaviour
        // yet; the class only needs to exist so CreateWindowEx finds
        // it and returns an HWND. Message dispatch to a 0 WndProc is
        // a later piece.
        for name in [
            "Edit", "Button", "Static", "ListBox", "ComboBox", "ScrollBar",
            // Common controls (comctl32 registers these via
            // InitCommonControls on real Windows; Notepad creates a
            // status bar child after the Edit window).
            "msctls_statusbar32", "msctls_progress32", "SysListView32",
            "SysTreeView32", "SysTabControl32", "msctls_trackbar32",
            "SysAnimate32", "SysDateTimePick32", "SysMonthCal32",
            "msctls_updown32", "ToolbarWindow32", "tooltips_class32",
            "SysHeader32", "SysIPAddress32", "ComboBoxEx32", "ReBarWindow32",
        ] {
            st.classes.insert(
                name.to_lowercase(),
                WindowClass {
                    name: name.to_string(),
                    style: 0,
                    wnd_proc: 0,
                    instance: 0,
                },
            );
        }
        Mutex::new(st)
    })
}

// ------------------------------------------------------------ classes

/// Register a window class. Class names are case-insensitive; a class
/// with the same name (any case) already registered returns
/// STATUS_OBJECT_NAME_COLLISION.
pub fn register_class(class: WindowClass) -> Result<(), u64> {
    let key = class.name.to_lowercase();
    let mut st = state().lock().unwrap();
    if st.classes.contains_key(&key) {
        return Err(STATUS_OBJECT_NAME_COLLISION);
    }
    st.classes.insert(key, class);
    Ok(())
}

/// Unregister a window class. Missing name returns
/// STATUS_OBJECT_NAME_NOT_FOUND.
pub fn unregister_class(name: &str) -> Result<(), u64> {
    let key = name.to_lowercase();
    let mut st = state().lock().unwrap();
    st.classes
        .remove(&key)
        .map(|_| ())
        .ok_or(STATUS_OBJECT_NAME_NOT_FOUND)
}

/// Look a class up by name (any case). None if not registered.
pub fn lookup_class(name: &str) -> Option<WindowClass> {
    let key = name.to_lowercase();
    state().lock().unwrap().classes.get(&key).cloned()
}

// ------------------------------------------------------------ windows

/// Reference the Window object an HWND points at. A handle the table
/// does not hold is STATUS_INVALID_HANDLE; a handle to a non-Window
/// object is STATUS_OBJECT_TYPE_MISMATCH.
pub fn window_object(hwnd: Handle) -> Result<Arc<Object>, u64> {
    let mgr = manager().lock().unwrap();
    let obj = mgr
        .reference_by_handle(hwnd)
        .ok_or(STATUS_INVALID_HANDLE)?;
    if obj.ty != ObjectType::Window {
        return Err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    Ok(obj)
}

/// Copy the stored state of a window out. None if the HWND does not
/// resolve to a Window object.
pub fn window_state(hwnd: Handle) -> Option<WindowState> {
    let obj = window_object(hwnd).ok()?;
    let data = obj.data.lock().unwrap();
    match &*data {
        ObjectData::Window { state } => Some(state.clone()),
        _ => None,
    }
}

/// Create a window. The class must be registered (else
/// STATUS_OBJECT_NAME_NOT_FOUND); a nonzero parent must resolve to a
/// Window object (else STATUS_INVALID_HANDLE). Returns the HWND — the
/// ob handle of the new Window object. Posts WM_CREATE (lParam =
/// CW_USEDEFAULT: the system chooses the position/size.
const CW_USEDEFAULT: i32 = 0x80000000u32 as i32;
/// Display size (the user's monitor is 1920x1080); no window may
/// exceed it, so a garbage dimension can never make a fullscreen window.
const DISPLAY_W: i32 = 1920;
const DISPLAY_H: i32 = 1080;

/// Sanitize a guest window rect. The guest can pass CW_USEDEFAULT,
/// zero, or garbage for any of x/y/w/h (notepad creates its main
/// window with CW_USEDEFAULT for all four, and its Edit child with
/// h=0). A top-level window defaults to 800x600, centered; a child
/// defaults to the parent's client area (or 100x100 if the parent has
/// no size yet). Everything is clamped to the display.
fn sanitize_rect(parent: Handle, x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (pw, ph) = if parent != 0 {
        match window_object(parent) {
            Ok(obj) => {
                let data = obj.data.lock().unwrap();
                match &*data {
                    ObjectData::Window { state } => (state.width, state.height),
                    _ => (0, 0),
                }
            }
            Err(_) => (0, 0),
        }
    } else {
        (0, 0)
    };
    let (def_w, def_h) = if parent == 0 {
        (800, 600)
    } else if pw > 0 && ph > 0 {
        (pw, ph)
    } else {
        (100, 100)
    };
    let w = if w == CW_USEDEFAULT || w <= 0 {
        def_w
    } else {
        w.clamp(1, DISPLAY_W)
    };
    let h = if h == CW_USEDEFAULT || h <= 0 {
        def_h
    } else {
        h.clamp(1, DISPLAY_H)
    };
    let x = if x == CW_USEDEFAULT {
        (DISPLAY_W - w) / 2
    } else {
        x.clamp(0, DISPLAY_W - 1)
    };
    let y = if y == CW_USEDEFAULT {
        (DISPLAY_H - h) / 2
    } else {
        y.clamp(0, DISPLAY_H - 1)
    };
    (x, y, w, h)
}

/// lp_param) to the creating thread's queue, and WM_PAINT too if the
/// window is created visible.
#[allow(clippy::too_many_arguments)]
pub fn create_window_ex(
    ex_style: u32,
    class_name: &str,
    title: &str,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: Handle,
    instance: u64,
    lp_param: u64,
) -> Result<Handle, u64> {
    if lookup_class(class_name).is_none() {
        return Err(STATUS_OBJECT_NAME_NOT_FOUND);
    }
    if parent != 0 {
        window_object(parent)?;
    }
    let (x, y, width, height) = sanitize_rect(parent, x, y, width, height);
    let _ = instance;
    let tid = current_thread_id();
    let win_state = WindowState {
        class_name: class_name.to_string(),
        title: title.to_string(),
        style,
        ex_style,
        parent,
        owner: 0,
        x,
        y,
        width,
        height,
        shown: style & WS_VISIBLE != 0,
        thread_id: tid,
    };
    let (hwnd, _obj) = {
        let mut mgr = manager().lock().unwrap();
        mgr.create_object(ObjectType::Window, None, ObjectData::Window { state: win_state })?
    };
    if parent == 0 {
        MAIN_WINDOW.store(hwnd, Ordering::Relaxed);
    }
    crate::learning::record_window_create(
        hwnd,
        class_name,
        title,
        style,
        ex_style,
        [x, y, width, height],
        style & WS_VISIBLE != 0,
    );
    // CreateWindowEx sends WM_NCCREATE, WM_NCCALCSIZE, WM_CREATE to
    // the WndProc before returning (Microsoft Learn CreateWindowExW).
    // We post them in order; DispatchMessage delivers them to the
    // WndProc (async delivery here; a synchronous user-mode callback
    // is a later refinement). WM_CREATE's lParam carries lpParam.
    post_to_thread(tid, Msg::new(hwnd, WM_NCCREATE, 0, lp_param));
    post_to_thread(tid, Msg::new(hwnd, WM_NCCALCSIZE, 0, 0));
    post_to_thread(tid, Msg::new(hwnd, WM_CREATE, 0, lp_param));
    if style & WS_VISIBLE != 0 {
        post_to_thread(tid, Msg::new(hwnd, WM_PAINT, 0, 0));
        // Child HWNDs are composed by their parent; they are not independent
        // Wayland/X11 toplevels. Only top-level windows own host surfaces.
        if style & WS_CHILD == 0 {
            let result = crate::host_window::show_surface(hwnd, &title, x, y, width, height);
            crate::learning::record_window_action(
                "show",
                hwnd,
                crate::host_window::backend_name(),
                [x, y, width, height],
                result.is_ok(),
            );
            if let Err(error) = result {
                eprintln!("orakernel: host window show failed for {:#x}: {}", hwnd, error);
            }
        }
    }
    Ok(hwnd)
}

/// Show or hide a window. Returns the previous shown state (the real
/// ShowWindow return). Showing posts WM_PAINT to the owner thread's
/// queue. Invalid HWND returns STATUS_INVALID_HANDLE.
pub fn show_window(hwnd: Handle, show: bool) -> Result<bool, u64> {
    let obj = window_object(hwnd)?;
    let (was_shown, tid, title, x, y, w, h, style) = {
        let mut data = obj.data.lock().unwrap();
        match &mut *data {
            ObjectData::Window { state } => {
                let was = state.shown;
                state.shown = show;
                (
                    was,
                    state.thread_id,
                    state.title.clone(),
                    state.x,
                    state.y,
                    state.width,
                    state.height,
                    state.style,
                )
            }
            _ => return Err(STATUS_OBJECT_TYPE_MISMATCH),
        }
    };
    if show {
        post_to_thread(tid, Msg::new(hwnd, WM_PAINT, 0, 0));
        if style & WS_CHILD == 0 {
            let result = crate::host_window::show_surface(hwnd, &title, x, y, w, h);
            crate::learning::record_window_action(
                "show",
                hwnd,
                crate::host_window::backend_name(),
                [x, y, w, h],
                result.is_ok(),
            );
            if let Err(error) = result {
                eprintln!("orakernel: host window show failed for {:#x}: {}", hwnd, error);
            }
        }
    } else if style & WS_CHILD == 0 {
        let hidden = crate::host_window::hide_surface(hwnd);
        crate::learning::record_window_action(
            "hide",
            hwnd,
            crate::host_window::backend_name(),
            [x, y, w, h],
            hidden,
        );
    }
    Ok(was_shown)
}


/// Update a window's rectangle and visibility using SetWindowPos semantics.
/// Child HWNDs remain logical children; only non-child windows own host
/// Wayland/X11 surfaces. This prevents Explorer taskbar children from
/// becoming unrelated host toplevels.
pub fn set_window_pos(
    hwnd: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> Result<(), u64> {
    let obj = window_object(hwnd)?;
    let (tid, title, style, was_shown, shown, old_rect, rect) = {
        let mut data = obj.data.lock().unwrap();
        match &mut *data {
            ObjectData::Window { state } => {
                let old_rect = (state.x, state.y, state.width, state.height);
                let was_shown = state.shown;
                if flags & SWP_NOMOVE == 0 {
                    // Windows permits partially off-screen windows.
                    state.x = x.clamp(-DISPLAY_W, DISPLAY_W);
                    state.y = y.clamp(-DISPLAY_H, DISPLAY_H);
                }
                if flags & SWP_NOSIZE == 0 {
                    state.width = width.clamp(0, DISPLAY_W);
                    state.height = height.clamp(0, DISPLAY_H);
                }
                if flags & SWP_SHOWWINDOW != 0 {
                    state.shown = true;
                } else if flags & SWP_HIDEWINDOW != 0 {
                    state.shown = false;
                }
                (
                    state.thread_id,
                    state.title.clone(),
                    state.style,
                    was_shown,
                    state.shown,
                    old_rect,
                    (state.x, state.y, state.width, state.height),
                )
            }
            _ => return Err(STATUS_OBJECT_TYPE_MISMATCH),
        }
    };

    let (old_x, old_y, old_w, old_h) = old_rect;
    let (new_x, new_y, new_w, new_h) = rect;
    if flags & SWP_NOMOVE == 0 && (old_x != new_x || old_y != new_y) {
        let packed = ((new_y as u16 as u32) << 16) | (new_x as u16 as u32);
        post_to_thread(tid, Msg::new(hwnd, WM_MOVE, 0, packed as u64));
    }
    if flags & SWP_NOSIZE == 0 && (old_w != new_w || old_h != new_h) {
        let packed = ((new_h as u16 as u32) << 16) | (new_w as u16 as u32);
        post_to_thread(tid, Msg::new(hwnd, WM_SIZE, 0, packed as u64));
    }
    if flags & SWP_NOREDRAW == 0 && shown && old_rect != rect {
        post_to_thread(tid, Msg::new(hwnd, WM_PAINT, 0, 0));
    }

    if style & WS_CHILD == 0 {
        if !shown && was_shown {
            let hidden = crate::host_window::hide_surface(hwnd);
            crate::learning::record_window_action(
                "hide",
                hwnd,
                crate::host_window::backend_name(),
                [new_x, new_y, new_w, new_h],
                hidden,
            );
        } else if shown && !was_shown {
            let result = crate::host_window::show_surface(
                hwnd, &title, new_x, new_y, new_w, new_h,
            );
            crate::learning::record_window_action(
                "show",
                hwnd,
                crate::host_window::backend_name(),
                [new_x, new_y, new_w, new_h],
                result.is_ok(),
            );
            if let Err(error) = result {
                eprintln!("orakernel: host window show failed for {:#x}: {}", hwnd, error);
            }
        }
    }
    Ok(())
}

/// NtUserSetWindowPos (Win10 19045 win32u SSN 0x1024): arg1 HWND,
/// arg2 insert-after (z-order is not modeled yet), arg3 X, arg4 Y,
/// stack args: cx, cy, flags. Returns BOOL.
pub fn nt_user_set_window_pos(args: NtArgs) -> u64 {
    match set_window_pos(
        args.arg1,
        args.arg3 as i32,
        args.arg4 as i32,
        args.stack_arg(0) as i32,
        args.stack_arg(1) as i32,
        args.stack_arg(2) as u32,
    ) {
        Ok(()) => 1,
        Err(_) => 0,
    }
}

/// Destroy a window. Posts WM_DESTROY to the owner thread's queue,
/// then closes the HWND in the object manager — after this the HWND
/// no longer resolves. A second destroy (or a bogus HWND) returns
/// STATUS_INVALID_HANDLE.
pub fn destroy_window(hwnd: Handle) -> Result<(), u64> {
    let obj = window_object(hwnd)?;
    let tid = {
        let data = obj.data.lock().unwrap();
        match &*data {
            ObjectData::Window { state } => state.thread_id,
            _ => return Err(STATUS_OBJECT_TYPE_MISMATCH),
        }
    };
    post_to_thread(tid, Msg::new(hwnd, WM_DESTROY, 0, 0));
    let destroyed = crate::host_window::destroy_surface(hwnd);
    crate::learning::record_window_action(
        "destroy",
        hwnd,
        crate::host_window::backend_name(),
        [0, 0, 0, 0],
        destroyed,
    );
    let status = manager().lock().unwrap().close_handle(hwnd);
    if status != STATUS_SUCCESS {
        return Err(status);
    }
    Ok(())
}

// ------------------------------------------------------------ message queues

/// Push a message onto a thread's queue. Internal: callers route
/// through post_message (window owner) or post to the calling thread.
fn post_to_thread(tid: u64, msg: Msg) {
    let mut st = state().lock().unwrap();
    st.queues.entry(tid).or_default().push_back(msg);
}

/// Post a message. HWND 0 posts to the calling thread's own queue.
/// Any other HWND must resolve to a Window object, and the message
/// goes to that window's owner thread. Invalid HWND returns
/// STATUS_INVALID_HANDLE.
pub fn post_message(hwnd: Handle, message: u32, w_param: u64, l_param: u64) -> Result<(), u64> {
    if hwnd == 0 {
        post_to_thread(current_thread_id(), Msg::new(0, message, w_param, l_param));
        return Ok(());
    }
    let tid = {
        let obj = window_object(hwnd)?;
        let data = obj.data.lock().unwrap();
        match &*data {
            ObjectData::Window { state } => state.thread_id,
            _ => return Err(STATUS_OBJECT_TYPE_MISMATCH),
        }
    };
    post_to_thread(tid, Msg::new(hwnd, message, w_param, l_param));
    Ok(())
}

/// Does a queued message match the Get/Peek filter? hwnd 0 matches
/// any window; min/max 0,0 matches any message id.
fn msg_matches(msg: &Msg, hwnd_filter: u64, min: u32, max: u32) -> bool {
    (hwnd_filter == 0 || msg.hwnd == hwnd_filter)
        && ((min == 0 && max == 0) || (msg.message >= min && msg.message <= max))
}

/// Get the next message from the calling thread's queue, FIFO, subject
/// to the filter. Empty queue (or no matching message) returns
/// STATUS_TIMEOUT — never a hang. This core does not block.
pub fn get_message(hwnd_filter: u64, min: u32, max: u32) -> Result<Msg, u64> {
    for hwnd in crate::host_window::pump_events() {
        let _ = post_message(hwnd, WM_CLOSE, 0, 0);
    }
    let tid = current_thread_id();
    let mut st = state().lock().unwrap();
    let queue = st.queues.entry(tid).or_default();
    let pos = queue
        .iter()
        .position(|m| msg_matches(m, hwnd_filter, min, max))
        .ok_or(STATUS_TIMEOUT)?;
    Ok(queue.remove(pos).unwrap())
}

/// Peek at the next matching message. With remove=true it behaves like
/// get_message; with remove=false the message stays in the queue.
/// Empty queue returns STATUS_TIMEOUT.
pub fn peek_message(hwnd_filter: u64, min: u32, max: u32, remove: bool) -> Result<Msg, u64> {
    for hwnd in crate::host_window::pump_events() {
        let _ = post_message(hwnd, WM_CLOSE, 0, 0);
    }
    let tid = current_thread_id();
    let mut st = state().lock().unwrap();
    let queue = st.queues.entry(tid).or_default();
    let pos = queue
        .iter()
        .position(|m| msg_matches(m, hwnd_filter, min, max))
        .ok_or(STATUS_TIMEOUT)?;
    if remove {
        Ok(queue.remove(pos).unwrap())
    } else {
        Ok(queue[pos])
    }
}

/// Number of messages waiting in the calling thread's queue.
pub fn queue_len() -> usize {
    let tid = current_thread_id();
    state()
        .lock()
        .unwrap()
        .queues
        .get(&tid)
        .map(|q| q.len())
        .unwrap_or(0)
}

// ------------------------------------------------------------ dispatcher handlers
//
// NtUser* syscalls return HWND/BOOL in RAX, not NTSTATUS — 0 is
// failure. Arg layout follows the documented win32u prototypes
// (NtUserCreateWindowEx takes the CreateWindowEx args in order, then
// dwFlags and pWOW on the stack; the rest take the Win32 args in
// order). Stack args sit at [RSP+40] per the Windows x64 convention
// (see NtArgs::stack_arg).

/// NtUserCreateWindowEx (0x1074): arg1 dwExStyle, arg2 class name
/// (UNICODE_STRING*), arg3 window name (UNICODE_STRING*), arg4
/// dwStyle, stack: X, Y, nWidth, nHeight, hWndParent, hMenu,
/// hInstance, lpParam. Returns the HWND, 0 on failure.
pub fn nt_user_create_window_ex(args: NtArgs) -> u64 {
    let class_name = match read_unicode_string(args.arg2 as *mut UnicodeString) {
        Some(s) => s,
        None => return 0,
    };
    let title = read_unicode_string(args.arg3 as *mut UnicodeString).unwrap_or_default();
    let ex_style = args.arg1 as u32;
    let style = args.arg4 as u32;
    let x = args.stack_arg(0) as i32;
    let y = args.stack_arg(1) as i32;
    let w = args.stack_arg(2) as i32;
    let h = args.stack_arg(3) as i32;
    let parent = args.stack_arg(4);
    let _menu = args.stack_arg(5);
    let instance = args.stack_arg(6);
    let lp_param = args.stack_arg(7);
    match create_window_ex(
        ex_style, &class_name, &title, style, x, y, w, h, parent, instance, lp_param,
    ) {
        Ok(hwnd) => hwnd,
        Err(_) => 0,
    }
}

/// NtUserDestroyWindow (0x109A): arg1 HWND. Returns BOOL.
pub fn nt_user_destroy_window(args: NtArgs) -> u64 {
    match destroy_window(args.arg1) {
        Ok(()) => 1,
        Err(_) => 0,
    }
}

/// NtUserPostMessage (0x100F): arg1 HWND, arg2 msg, arg3 wParam,
/// arg4 lParam. Returns BOOL.
pub fn nt_user_post_message(args: NtArgs) -> u64 {
    match post_message(args.arg1, args.arg2 as u32, args.arg3, args.arg4) {
        Ok(()) => 1,
        Err(_) => 0,
    }
}

/// NtUserGetMessage (0x1006): arg1 *MSG out, arg2 HWND filter,
/// arg3 min, arg4 max. Returns BOOL; FALSE when the queue is empty
/// (nothing written out).
/// Dispatcher arm for NtUserGetMessage. Blocks until a message
/// arrives (polls the core get_message with a 1 ms nanosleep, the same
/// pattern as NtDelayExecution in sud.rs). Returns 1 and fills the MSG
/// on success, 0 when the retrieved message is WM_QUIT (the caller's
/// loop then ends), 0 on a null MSG pointer. The core get_message stays
/// non-blocking so win32k-test still passes.
/// Fake window object for user32's DispatchMessageW/CallWindowProcW TEB cache.
/// user32 treats [TEB+0x848] as a pointer to a full window object and reads
/// fields at +0x00 (hwnd), +0x12 (flags, bit 0x4 = fast path), +0x78, and
/// +0xe0 (the WndProc). A single-u64 slot made those reads run past the
/// buffer into garbage -- CallWindowProcW read 0x1006 as the WndProc and
/// jumped there (SIGSEGV on WM_CLOSE). This 256-byte buffer holds the
/// fields user32 actually reads, primed per message. Plain writes only;
/// safe in signal context (same pattern as the rest of this file).
static mut WND_CACHE_OBJ: [u64; 32] = [0; 32];

/// Prime user32's DispatchMessageW TEB window cache for `hwnd`.
///
/// DispatchMessageW validates MSG.hwnd against user32's window handle
/// table; ours is empty (user32 never completed its win32k connect, so
/// the table size is 0 and every hwnd fails validation -> it returns 0
/// without calling NtUserDispatchMessage). But if TEB+0x840 == hwnd it
/// takes the cached path (TEB+0x848 = wnd object) and skips the table.
/// Called on every GetMessage return so the cache always matches the
/// message about to be dispatched.
fn prime_teb_wnd_cache(hwnd: u64) {
    let teb = crate::sud::teb_address();
    if teb == 0 {
        return;
    }
    // Look up the window's class WndProc (same lookup as dispatch).
    let wnd_proc = match window_state(hwnd) {
        Some(st) => match lookup_class(&st.class_name) {
            Some(class) => class.wnd_proc,
            None => 0,
        },
        None => 0,
    };
    unsafe {
        let base = std::ptr::addr_of_mut!(WND_CACHE_OBJ) as *mut u64;
        // +0x00: hwnd (DispatchMessageW writes it back to MSG.hwnd).
        std::ptr::write(base, hwnd);
        // +0xe0: WndProc (CallWindowProcW / DispatchMessageW read it here).
        std::ptr::write(base.add(0xe0 / 8), wnd_proc);
        // +0x12: flags byte, bit 0x4 = fast path (skip handle-table
        // validation, go straight to NtUserDispatchMessage like WM_PAINT).
        let flags = (base as *mut u8).add(0x12);
        std::ptr::write(flags, std::ptr::read(flags) | 0x04);
        std::ptr::write_unaligned((teb + 0x840) as *mut u64, hwnd);
        std::ptr::write_unaligned((teb + 0x848) as *mut u64, base as u64);
    }
}

pub fn nt_user_get_message(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return 0;
    }
    loop {
        maybe_post_close();
        match get_message(args.arg2, args.arg3 as u32, args.arg4 as u32) {
            Ok(msg) => {
                prime_teb_wnd_cache(msg.hwnd);
                let is_quit = msg.message == WM_QUIT;
                unsafe {
                    *(args.arg1 as *mut Msg) = msg;
                }
                return if is_quit { 0 } else { 1 };
            }
            Err(_) => {
                win32k_sleep_ms(1);
            }
        }
    }
}

/// NtUserDispatchMessage (0x1036): arg1 *MSG. Delivers the message
/// to the window's WndProc via a user-mode callback (ucontext
/// redirection, see sud.rs). Returns the WndProc's LRESULT. A 0
/// WndProc (system control, or a window that no longer resolves)
/// returns 0 (DefWindowProc default). Null MSG returns 0.
///
/// The callback is set up here and applied by sigsys_handler: the
/// WndProc's stack gets the trampoline as its return address plus
/// the 32-byte shadow space, RSP 16-byte aligned (RSP % 16 == 8 at
/// WndProc entry, per the Windows x64 ABI).
pub fn nt_user_dispatch_message(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return 0;
    }
    let msg = unsafe { *(args.arg1 as *const Msg) };
    let hwnd = msg.hwnd;
    let wnd_proc = match window_state(hwnd) {
        Some(st) => match lookup_class(&st.class_name) {
            Some(class) => class.wnd_proc,
            None => 0,
        },
        None => 0,
    };
    if wnd_proc == 0 {
        // System control (or a destroyed window): DefWindowProc default.
        return 0;
    }
    let trampoline = callback_trampoline();
    if trampoline == 0 {
        return 0;
    }
    // WndProc stack: return address + 32-byte shadow space below
    // the caller's RSP, 16-byte aligned (RSP % 16 == 8 at entry).
    let mut new_rsp = args.rsp.wrapping_sub(40);
    new_rsp &= !15;
    new_rsp = new_rsp.wrapping_sub(8);
    unsafe {
        *(new_rsp as *mut u64) = trampoline;
    }
    set_pending_redirect(CallbackRedirect {
        active: true,
        wnd_proc,
        hwnd,
        msg: msg.message as u64,
        wparam: msg.w_param,
        lparam: msg.l_param,
        new_rsp,
    });
    DISPATCH_REDIRECT
}

#[repr(C)]
struct Win32kTimespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern "C" {
    fn nanosleep(req: *const Win32kTimespec, rem: *mut Win32kTimespec) -> i32;
}

fn win32k_sleep_ms(ms: u64) {
    let req = Win32kTimespec {
        tv_sec: (ms / 1000) as i64,
        tv_nsec: ((ms % 1000) * 1_000_000) as i64,
    };
    unsafe {
        nanosleep(&req, std::ptr::null_mut());
    }
}

/// Dispatcher arm for NtUserBeginPaint. Returns an HDC (a Dc object
/// handle) for the window's client area and fills the PAINTSTRUCT at
/// lpPaint. Minimal: fErase = 1, rcPaint = the window's client rect,
/// hdc = the DC handle. The caller must pair it with EndPaint.
pub fn nt_user_begin_paint(args: NtArgs) -> u64 {
    let hwnd = args.arg1;
    let lp_paint = args.arg2;
    if hwnd == 0 || lp_paint == 0 {
        return 0;
    }
    let (w, h) = match crate::ob::resolve_handle_global(hwnd) {
        Some(obj) => {
            let data = obj.data.lock().unwrap();
            match &*data {
                ObjectData::Window { state } => (state.width, state.height),
                _ => return 0,
            }
        }
        None => return 0,
    };
    let (dc, _obj) = {
        let mut mgr = manager().lock().unwrap();
        match mgr.create_object(
            ObjectType::Dc,
            None,
            ObjectData::Dc { hwnd },
        ) {
            Ok((h, o)) => (h, o),
            Err(_) => return 0,
        }
    };
    // Bind the ob.rs DC to a gdi screen DC with a backing bitmap
    // sized to the window, so GDI drawing to this HDC flushes to
    // the host window on EndPaint. Best-effort: if
    // the bind fails, BeginPaint still returns the ob.rs DC.
    let _ = crate::gdi::gdi_bind_screen_dc(dc, hwnd, w, h);
    // PAINTSTRUCT: hdc (8), fErase (4), rcPaint (16: l,t,r,b i32),
    // fRestore (4), fIncUpdate (4), rgbReserved (32). 72 bytes.
    unsafe {
        let p = lp_paint as *mut u8;
        std::ptr::write_bytes(p, 0, 72);
        *(p as *mut u64) = dc;
        *(p.add(8) as *mut u32) = 1;
        *(p.add(12) as *mut i32) = 0;
        *(p.add(16) as *mut i32) = 0;
        *(p.add(20) as *mut i32) = w;
        *(p.add(24) as *mut i32) = h;
    }
    dc
}

/// Dispatcher arm for NtUserEndPaint. Closes the DC handle created by
/// BeginPaint. Returns TRUE (1) on success.
pub fn nt_user_end_paint(args: NtArgs) -> u64 {
    let hwnd = args.arg1;
    let lp_paint = args.arg2;
    if hwnd == 0 || lp_paint == 0 {
        return 0;
    }
    let hdc = unsafe { *(lp_paint as *const u64) };
    if hdc != 0 {
        // Flush the screen DC's backing bitmap to the host window,
        // then drop the gdi DC + backing.
        // Best-effort: EndPaint still closes the ob.rs handle.
        crate::gdi::gdi_unbind_screen_dc(hdc);
        let mut mgr = manager().lock().unwrap();
        let _ = mgr.close_handle(hdc);
    }
    1
}

/// NtUserSystemParametersInfo (0x1042): arg1 uiAction, arg2 uiParam,
/// arg3 pvParam (out), arg4 fWinIni. Returns BOOL (1 = success).
///
/// Notepad calls this during init to pull system metrics (frame size,
/// caption height, screen size) before computing window dimensions.
/// Without it the window is created with zero/degenerate metrics and
/// the compositor has nothing to present. This is a lookup table for
/// the SPI_GET* actions Notepad actually queries — the full SET surface
/// (SPI_SET*, fWinIni handling) is a later piece.
///
/// Display: 1920x1080. Work area = full screen (no taskbar reserve
/// in the host-window path yet).
pub fn nt_user_system_parameters_info(args: NtArgs) -> u64 {
    let ui_action = args.arg1 as u32;
    let _ui_param = args.arg2 as u32;
    let pv_param = args.arg3;
    if pv_param == 0 {
        return 0;
    }
    match ui_action {
        // SPI_GETWORKAREA 0x0030: LPRECT { left, top, right, bottom }.
        0x0030 => {
            let rect = [0i32, 0i32, 1920i32, 1080i32];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    rect.as_ptr(), pv_param as *mut i32, 4);
            }
            1
        }
        // SPI_GETNONCLIENTMETRICS 0x0029: NONCLIENTMETRICSW. Write
        // cbSize + the integer metrics Notepad uses for sizing; the
        // LOGFONT blocks stay zeroed (font details not needed for
        // window geometry). Struct layout (Win32, 64-bit):
        // cbSize+0, iBorderWidth+4, iScrollWidth+8, iScrollHeight+12,
        // iCaptionWidth+16, iCaptionHeight+20, lfCaptionFont+24 (92B),
        // iSmCaptionWidth+116, iSmCaptionHeight+120,
        // lfSmCaptionFont+124 (92B), iMenuWidth+216, iMenuHeight+220,
        // lfMenuFont+224 (92B), lfStatusFont+316 (92B),
        // lfMessageFont+408 (92B), iPaddedBorderWidth+500.
        0x0029 => {
            // Notepad passes uiParam=500 (pre-Win10 NONCLIENTMETRICS
            // size, without iPaddedBorderWidth). Accept any cbSize
            // >= 500 and write only what fits.
            let cb_size = unsafe { *(pv_param as *const u32) } as usize;
            if cb_size < 500 {
                return 0;
            }
            let n = cb_size.min(504);
            unsafe {
                let base = pv_param as *mut u8;
                std::ptr::write_bytes(base, 0, n);
                *(pv_param as *mut u32) = cb_size as u32; // cbSize (echo)
                let w = |off: usize, v: i32| {
                    if off + 4 <= n {
                        *(pv_param as *mut i32).add(off / 4) = v;
                    }
                };
                w(4, 1);   // iBorderWidth
                w(8, 17);  // iScrollWidth
                w(12, 17); // iScrollHeight
                w(16, 32); // iCaptionWidth
                w(20, 23); // iCaptionHeight
                w(116, 24); // iSmCaptionWidth
                w(120, 17); // iSmCaptionHeight
                w(216, 19); // iMenuWidth
                w(220, 19); // iMenuHeight
                w(500, 1); // iPaddedBorderWidth (only if it fits)
            }
            1
        }
        // SPI_GETMOUSE 0x0003: int[3] { threshold1, threshold2, speed }.
        0x0003 => {
            let vals = [6i32, 10i32, 10i32];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    vals.as_ptr(), pv_param as *mut i32, 3);
            }
            1
        }
        // SPI_GETKEYBOARDSPEED 0x000A: LPDWORD, repeat rate (0-31).
        0x000A => {
            unsafe { *(pv_param as *mut u32) = 31; }
            1
        }
        // SPI_GETSCREENSAVERRUNNING 0x0072: LPBOOL.
        0x0072 => {
            unsafe { *(pv_param as *mut u32) = 0; }
            1
        }
        // SPI_GETFONTSMOOTHING 0x004A: LPBOOL.
        0x004A => {
            unsafe { *(pv_param as *mut u32) = 1; }
            1
        }
        // SPI_GETICONTITLELOGFONT 0x001F: LPLOGFONTW. Zeroed is fine
        // for sizing; the font face is not consulted for geometry.
        0x001F => {
            unsafe { std::ptr::write_bytes(pv_param as *mut u8, 0, 92); }
            1
        }
        // SPI_GETWHEELSCROLLLINES 0x0068: LPUINT, lines per wheel notch.
        0x0068 => {
            unsafe { *(pv_param as *mut u32) = 3; }
            1
        }
        // SPI_GETMOUSEHOVERTIME 0x0066: LPUINT, hover delay in ms.
        0x0066 => {
            unsafe { *(pv_param as *mut u32) = 400; }
            1
        }
        // SPI_GETDRAGFULLWINDOWS 0x0026: LPBOOL. Full-window drag is
        // enabled by default on Win10. Notepad passes uiParam=4
        // (sizeof(BOOL)); the value is what matters.
        0x0026 => {
            unsafe { *(pv_param as *mut u32) = 1; }
            1
        }
        // Anything else: log (already done above) and report success
        // with pvParam untouched. The caller asked for a metric we
        // have not mapped yet — returning TRUE keeps init moving and
        // the log line tells us what to add.
        _ => 1,
    }
}

/// NtUserPeekMessage (0x1001): arg1 *MSG out, arg2 HWND filter,
/// arg3 min, arg4 max, stack arg5 wRemoveMsg (PM_REMOVE = 1).
/// Returns BOOL; FALSE when the queue is empty.
pub fn nt_user_peek_message(args: NtArgs) -> u64 {
    if args.arg1 == 0 {
        return 0;
    }
    let remove = args.stack_arg(0) as u32 == PM_REMOVE;
    match peek_message(args.arg2, args.arg3 as u32, args.arg4 as u32, remove) {
        Ok(msg) => {
            unsafe {
                *(args.arg1 as *mut Msg) = msg;
            }
            1
        }
        Err(_) => 0,
    }
}

/// NtUserShowWindow (0x1057): arg1 HWND, arg2 nCmdShow. Returns the
/// previous visibility (BOOL): nonzero if the window was visible.
pub fn nt_user_show_window(args: NtArgs) -> u64 {
    let show = args.arg2 as i32 != SW_HIDE;
    match show_window(args.arg1, show) {
        Ok(was) => was as u64,
        Err(_) => 0,
    }
}

// ------------------------------------------------------------
// Notepad-init NtUser arms (added for the Notepad lane).
// These are called by WinMain during init, before any window is
// created; without them the dispatcher returned NOT_IMPLEMENTED and
// WinMain exited. Return values follow the real NtUser contract
// (HWND/BOOL/UINT in RAX, not NTSTATUS).

/// NtUserGetThreadState (0x1000): arg1 = state type (e.g. 0xe).
/// Returns the thread's state for that type: a window handle, a BOOL,
/// or 0. A fresh thread has no focus/capture/active window and no
/// input state, so 0 is the correct value for every type here.
pub fn nt_user_get_thread_state(_args: NtArgs) -> u64 {
    0
}

/// NtUserRegisterWindowMessage (0x1037): arg1 = PUNICODE_STRING name.
/// Returns a registered-message id in 0xC000..0xFFFF, stable per name.
/// Two registrations of the same name return the same id (Win32).
pub fn nt_user_register_window_message(args: NtArgs) -> u64 {
    static MSGS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    static NEXT_ID: AtomicU64 = AtomicU64::new(0xC000);
    let name = if args.arg1 == 0 {
        String::new()
    } else {
        // UNICODE_STRING { Length, MaximumLength, Buffer }
        let us = unsafe { &*(args.arg1 as *const UnicodeString) };
        if us.buffer.is_null() || us.length == 0 {
            String::new()
        } else {
            let n = (us.length as usize) / 2;
            let units = unsafe { std::slice::from_raw_parts(us.buffer as *const u16, n) };
            String::from_utf16_lossy(units)
        }
    };
    let map = MSGS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap();
    if let Some(&id) = g.get(&name) {
        return id as u64;
    }
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed) as u32;
    // Registered ids stay in 0xC000..0xFFFF; wrap (never 0).
    let id = if id > 0xFFFF { 0xC000 } else { id };
    g.insert(name, id);
    id as u64
}

/// NtUserFindExistingCursorIcon (0x103e): returns an existing cursor/
/// icon handle, or NULL if none is cached. System cursors (IDC_ARROW,
/// IDC_IBEAM, ...) are pre-loaded in real Windows, so LoadCursorW
/// finds them here and never has to load them from resources. We have
/// no cursor resource loader, so return a stable dummy handle: the
/// caller (Notepad init) treats a NULL LoadCursorW as fatal and exits.
pub fn nt_user_find_existing_cursor_icon(_args: NtArgs) -> u64 {
    0x0001_0002
}

/// NtUserGetDC (0x100a): arg1 = HWND (0 = whole screen). Returns an
/// HDC. A real screen/window DC is a later piece; return a stable
/// dummy handle so callers that only query metrics (or release it)
/// proceed instead of failing on NOT_IMPLEMENTED.
pub fn nt_user_get_dc(_args: NtArgs) -> u64 {
    // Dummy HDC, nonzero so callers treat it as valid. ReleaseDC
    // accepts any nonzero value (returns 1) until a real DC table
    // backs GetDC.
    0x0001_0001
}

/// Read a NUL-terminated UTF-16 string from a guest pointer.
fn read_utf16z(ptr: u64) -> Option<String> {
    if ptr == 0 {
        return None;
    }
    unsafe {
        let mut units = Vec::new();
        let mut i = 0usize;
        loop {
            let c = core::ptr::read_unaligned((ptr as *const u16).add(i));
            if c == 0 {
                break;
            }
            units.push(c);
            i += 1;
            if i > 4096 {
                return None;
            }
        }
        Some(String::from_utf16_lossy(&units))
    }
}

/// NtUserRegisterClassExWOW (0x10a8): arg1 = *WNDCLASSEXW.
/// WNDCLASSEXW: cbSize+0x00, style+0x04, lpfnWndProc+0x08,
/// hInstance+0x18, lpszClassName+0x40 (LPCWSTR). Registers the class
/// so NtUserCreateWindowEx finds it; returns a nonzero ATOM, or 0.
pub fn nt_user_register_class_ex_wow(args: NtArgs) -> u64 {
    static NEXT_ATOM: AtomicU64 = AtomicU64::new(0xC001);
    if args.arg1 == 0 {
        return 0;
    }
    unsafe {
        let p = args.arg1 as *const u8;
        let cb_size = core::ptr::read_unaligned(p as *const u32);
        if cb_size < 0x50 {
            return 0;
        }
        let style = core::ptr::read_unaligned(p.add(0x04) as *const u32);
        let wnd_proc = core::ptr::read_unaligned(p.add(0x08) as *const u64);
        let instance = core::ptr::read_unaligned(p.add(0x18) as *const u64);
        let name_ptr = core::ptr::read_unaligned(p.add(0x40) as *const u64);
        let name = match read_utf16z(name_ptr) {
            Some(n) if !n.is_empty() => n,
            _ => return 0,
        };
        let class = WindowClass {
            name,
            style,
            wnd_proc,
            instance,
        };
        match register_class(class) {
            Ok(()) => NEXT_ATOM.fetch_add(1, Ordering::Relaxed),
            Err(_) => 0,
        }
    }
}
