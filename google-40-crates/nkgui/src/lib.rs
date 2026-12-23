#![no_std]

use nk_ntabi::NtStatus;
use nk_pod::Pod;

pub const MAX_WND_CLASSES: usize = 64;
pub const MAX_WINDOWS: usize = 128;
pub const MAX_MSG_QUEUES: usize = 64;
pub const MAX_QUEUED_MSGS: usize = 64;
pub const MAX_TITLE_LEN: usize = 64;

/// Standard Win32 Window Messages (`WM_*`).
pub mod wm {
    pub const WM_NULL: u32 = 0x0000;
    pub const WM_CREATE: u32 = 0x0001;
    pub const WM_DESTROY: u32 = 0x0002;
    pub const WM_MOVE: u32 = 0x0003;
    pub const WM_SIZE: u32 = 0x0005;
    pub const WM_PAINT: u32 = 0x000F;
    pub const WM_CLOSE: u32 = 0x0010;
    pub const WM_QUIT: u32 = 0x0012;
    pub const WM_KEYDOWN: u32 = 0x0100;
    pub const WM_KEYUP: u32 = 0x0101;
    pub const WM_CHAR: u32 = 0x0102;
    pub const WM_MOUSEMOVE: u32 = 0x0200;
    pub const WM_LBUTTONDOWN: u32 = 0x0201;
    pub const WM_LBUTTONUP: u32 = 0x0202;
}

/// Shadow SSDT Service Numbers (`NtUser*`, `0x1000+`).
pub mod shadow_ssn {
    pub const NT_USER_GET_MESSAGE: u32 = 0x1004;
    pub const NT_USER_PEEK_MESSAGE: u32 = 0x1005;
    pub const NT_USER_POST_MESSAGE: u32 = 0x100E;
    pub const NT_USER_SHOW_WINDOW: u32 = 0x1059;
    pub const NT_USER_CREATE_WINDOW_EX: u32 = 0x1076;
    pub const NT_USER_DESTROY_WINDOW: u32 = 0x109B;
}

/// Windows `RECT` (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
unsafe impl Pod for Rect {}

/// Windows `POINT` (8 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
unsafe impl Pod for Point {}

/// 64-bit Windows `MSG` struct (48 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct WinMsg64 {
    pub hwnd: u64,
    pub message: u32,
    pub _pad0: u32,
    pub w_param: u64,
    pub l_param: i64,
    pub time: u32,
    pub pt: Point,
    pub _pad1: u32,
}
unsafe impl Pod for WinMsg64 {}

/// Registered Window Class (`CLS`).
#[derive(Clone, Copy)]
pub struct WindowClass {
    pub atom: u16,
    pub owner_pid: u64,
    pub style: u32,
    pub wnd_proc_va: u64,
    pub name: [u16; 32],
    pub name_len: usize,
}

/// Kernel Window Object (`WND` / `HWND`).
#[derive(Clone, Copy)]
pub struct WindowObject {
    pub hwnd: u64,
    pub owner_pid: u64,
    pub owner_tid: u64,
    pub class_atom: u16,
    pub parent_hwnd: u64,
    pub style: u32,
    pub ex_style: u32,
    pub rect: Rect,
    pub visible: bool,
    pub title: [u16; MAX_TITLE_LEN],
    pub title_len: usize,
}

/// Per-thread Win32k Message Queue (`THREADINFO::pq`).
pub struct ThreadMessageQueue {
    pub tid: u64,
    msgs: [Option<WinMsg64>; MAX_QUEUED_MSGS],
    head: usize,
    tail: usize,
    count: usize,
    pub quit_posted: bool,
    pub quit_exit_code: i32,
}

impl ThreadMessageQueue {
    pub const fn new(tid: u64) -> Self {
        Self {
            tid,
            msgs: [None; MAX_QUEUED_MSGS],
            head: 0,
            tail: 0,
            count: 0,
            quit_posted: false,
            quit_exit_code: 0,
        }
    }

    pub fn push(&mut self, msg: WinMsg64) -> Result<(), NtStatus> {
        if msg.message == wm::WM_QUIT {
            self.quit_posted = true;
            self.quit_exit_code = msg.w_param as i32;
            return Ok(());
        }
        if self.count >= MAX_QUEUED_MSGS {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        self.msgs[self.tail] = Some(msg);
        self.tail = (self.tail + 1) % MAX_QUEUED_MSGS;
        self.count += 1;
        Ok(())
    }

    pub fn pop(&mut self, remove: bool) -> Option<WinMsg64> {
        if self.count > 0 {
            let msg = self.msgs[self.head];
            if remove {
                self.msgs[self.head] = None;
                self.head = (self.head + 1) % MAX_QUEUED_MSGS;
                self.count -= 1;
            }
            return msg;
        }
        if self.quit_posted {
            if remove {
                self.quit_posted = false;
            }
            return Some(WinMsg64 {
                hwnd: 0,
                message: wm::WM_QUIT,
                _pad0: 0,
                w_param: self.quit_exit_code as u64,
                l_param: 0,
                time: 0,
                pt: Point::default(),
                _pad1: 0,
            });
        }
        None
    }
}

/// Kernel Win32k Windowing Subsystem (`NtUser`).
pub struct Win32kWindowManager {
    classes: [Option<WindowClass>; MAX_WND_CLASSES],
    windows: [Option<WindowObject>; MAX_WINDOWS],
    queues: [Option<ThreadMessageQueue>; MAX_MSG_QUEUES],
    next_atom: u16,
    next_hwnd: u64,
}

impl Win32kWindowManager {
    pub const fn new() -> Self {
        Self {
            classes: [None; MAX_WND_CLASSES],
            windows: [None; MAX_WINDOWS],
            queues: [const { None }; MAX_MSG_QUEUES],
            next_atom: 0xC001,
            next_hwnd: 0x0001_0002,
        }
    }

    fn get_or_create_queue(&mut self, tid: u64) -> Result<&mut ThreadMessageQueue, NtStatus> {
        if let Some(pos) = self
            .queues
            .iter()
            .position(|q| q.as_ref().map(|x| x.tid == tid).unwrap_or(false))
        {
            return Ok(self.queues[pos].as_mut().unwrap());
        }
        for slot in &mut self.queues {
            if slot.is_none() {
                *slot = Some(ThreadMessageQueue::new(tid));
                return Ok(slot.as_mut().unwrap());
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtUserRegisterClassExWOW`: registers a window class and returns its `ATOM`.
    pub fn register_class(
        &mut self,
        owner_pid: u64,
        style: u32,
        wnd_proc_va: u64,
        class_name_utf16: &[u16],
    ) -> Result<u16, NtStatus> {
        if class_name_utf16.len() > 32 {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let atom = self.next_atom;
        let mut name = [0u16; 32];
        name[..class_name_utf16.len()].copy_from_slice(class_name_utf16);

        for slot in &mut self.classes {
            if slot.is_none() {
                *slot = Some(WindowClass {
                    atom,
                    owner_pid,
                    style,
                    wnd_proc_va,
                    name,
                    name_len: class_name_utf16.len(),
                });
                self.next_atom = self.next_atom.wrapping_add(1);
                return Ok(atom);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtUserCreateWindowEx`: creates an `HWND` and queues `WM_CREATE` on `owner_tid`.
    pub fn create_window(
        &mut self,
        owner_pid: u64,
        owner_tid: u64,
        class_atom: u16,
        parent_hwnd: u64,
        style: u32,
        ex_style: u32,
        rect: Rect,
        title_utf16: &[u16],
    ) -> Result<u64, NtStatus> {
        if !self.classes.iter().flatten().any(|c| c.atom == class_atom) {
            return Err(NtStatus::STATUS_INVALID_PARAMETER);
        }
        let hwnd = self.next_hwnd;
        self.next_hwnd += 2;

        let mut title = [0u16; MAX_TITLE_LEN];
        let tlen = title_utf16.len().min(MAX_TITLE_LEN);
        title[..tlen].copy_from_slice(&title_utf16[..tlen]);

        let visible = (style & 0x1000_0000) != 0; // WS_VISIBLE
        let mut placed = false;
        for slot in &mut self.windows {
            if slot.is_none() {
                *slot = Some(WindowObject {
                    hwnd,
                    owner_pid,
                    owner_tid,
                    class_atom,
                    parent_hwnd,
                    style,
                    ex_style,
                    rect,
                    visible,
                    title,
                    title_len: tlen,
                });
                placed = true;
                break;
            }
        }
        if !placed {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }

        let q = self.get_or_create_queue(owner_tid)?;
        q.push(WinMsg64 {
            hwnd,
            message: wm::WM_CREATE,
            ..WinMsg64::default()
        })?;
        Ok(hwnd)
    }

    /// `NtUserShowWindow`: updates visibility and queues `WM_PAINT` when shown.
    pub fn show_window(&mut self, hwnd: u64, visible: bool) -> Result<bool, NtStatus> {
        let (was_visible, tid) = {
            let wnd = self
                .windows
                .iter_mut()
                .flatten()
                .find(|w| w.hwnd == hwnd)
                .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
            let prev = wnd.visible;
            wnd.visible = visible;
            (prev, wnd.owner_tid)
        };
        if visible {
            let q = self.get_or_create_queue(tid)?;
            let _ = q.push(WinMsg64 {
                hwnd,
                message: wm::WM_PAINT,
                ..WinMsg64::default()
            });
        }
        Ok(was_visible)
    }

    /// `NtUserPostMessage`: posts a message to `hwnd`'s owning thread queue.
    pub fn post_message(&mut self, msg: WinMsg64) -> Result<(), NtStatus> {
        let tid = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.hwnd == msg.hwnd)
            .map(|w| w.owner_tid)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
        let q = self.get_or_create_queue(tid)?;
        q.push(msg)
    }

    /// `NtUserPeekMessage` / `NtUserGetMessage` non-blocking dequeue.
    pub fn dequeue_message(&mut self, tid: u64, remove: bool) -> Option<WinMsg64> {
        self.queues
            .iter_mut()
            .flatten()
            .find(|q| q.tid == tid)
            .and_then(|q| q.pop(remove))
    }

    /// `NtUserDestroyWindow`: removes `hwnd` and posts `WM_DESTROY`.
    pub fn destroy_window(&mut self, hwnd: u64) -> Result<(), NtStatus> {
        let idx = self
            .windows
.iter()
.position(|w| w.map(|x| x.hwnd == hwnd).unwrap_or(false))
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let tid = self.windows[idx].unwrap().owner_tid;
self.windows[idx] = None;
if let Ok(q) = self.get_or_create_queue(tid) {
let _ = q.push(WinMsg64 {
hwnd,
message: wm::WM_DESTROY,
..WinMsg64::default()
});
}
Ok(())
}
}

