#![no_std]

use nk_alpc::AlpcManager;
use nk_ntabi::{ClientId64, Handle, NtStatus};
use nkcon::ConsoleHost;
use nkgui::Win32kWindowManager;

pub const MAX_WINDOW_STATIONS: usize = 8;
pub const MAX_DESKTOPS: usize = 16;

/// Win32 Window Station (`HWINSTA`, e.g. `WinSta0`).
#[derive(Clone, Copy)]
pub struct WindowStation {
    pub id: u32,
    pub session_id: u32,
    pub interactive: bool,
    pub name: [u16; 32],
    pub name_len: usize,
}

/// Win32 Desktop (`HDESK`, e.g. `Default`, `Winlogon`).
#[derive(Clone, Copy)]
pub struct Desktop {
    pub id: u32,
    pub winsta_id: u32,
    pub name: [u16; 32],
    pub name_len: usize,
}

/// Complete Win32 Subsystem Coordinator (`csrss` + `win32k` + `conhost`).
pub struct Win32Subsystem {
    pub window_stations: [Option<WindowStation>; MAX_WINDOW_STATIONS],
    pub desktops: [Option<Desktop>; MAX_DESKTOPS],
    pub console: ConsoleHost,
    pub win32k: Win32kWindowManager,
    pub csrss_api_port_id: u32,
    pub winsta0_id: u32,
    pub default_desktop_id: u32,
    next_id: u32,
}

impl Win32Subsystem {
    /// Initializes Session 1 `WinSta0\Default`, `conhost`, `win32k`, and `\Windows\ApiPort`.
    pub fn bootstrap(alpc: &mut AlpcManager, csrss_pid: u64) -> Result<Self, NtStatus> {
        let mut sub = Self {
            window_stations: [None; MAX_WINDOW_STATIONS],
            desktops: [None; MAX_DESKTOPS],
            console: ConsoleHost::new(),
            win32k: Win32kWindowManager::new(),
            csrss_api_port_id: 0,
            winsta0_id: 0,
            default_desktop_id: 0,
            next_id: 1,
        };

        let winsta0 = sub.create_window_station(1, b"WinSta0", true)?;
        let default_desk = sub.create_desktop(winsta0, b"Default")?;
        let _ = sub.create_desktop(winsta0, b"Winlogon")?;
        sub.winsta0_id = winsta0;
        sub.default_desktop_id = default_desk;

        let mut api_port_name = [0u16; 16];
        for (i, &b) in b"\\Windows\\ApiPort".iter().enumerate() {
            api_port_name[i] = u16::from(b);
        }
        sub.csrss_api_port_id = alpc.create_connection_port(csrss_pid, &api_port_name, 256)?;

        Ok(sub)
    }

    pub fn create_window_station(
        &mut self,
        session_id: u32,
        ascii_name: &[u8],
        interactive: bool,
    ) -> Result<u32, NtStatus> {
        if ascii_name.len() > 32 {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let id = self.next_id;
        let mut name = [0u16; 32];
        for (i, &b) in ascii_name.iter().enumerate() {
            name[i] = u16::from(b);
        }
        for slot in &mut self.window_stations {
            if slot.is_none() {
                *slot = Some(WindowStation {
                    id,
                    session_id,
                    interactive,
                    name,
                    name_len: ascii_name.len(),
                });
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    pub fn create_desktop(&mut self, winsta_id: u32, ascii_name: &[u8]) -> Result<u32, NtStatus> {
        if ascii_name.len() > 32 {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let id = self.next_id;
        let mut name = [0u16; 32];
        for (i, &b) in ascii_name.iter().enumerate() {
            name[i] = u16::from(b);
        }
        for slot in &mut self.desktops {
            if slot.is_none() {
                *slot = Some(Desktop {
                    id,
                    winsta_id,
                    name,
                    name_len: ascii_name.len(),
                });
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// Registers a newly spawned Win32 `.exe` with `csrss` (`CsrClientConnectToServer`).
    pub fn register_win32_process(
        &mut self,
        alpc: &mut AlpcManager,
        pid: u64,
        tid: u64,
    ) -> Result<(u32, u32), NtStatus> {
        alpc.connect_port(
            self.csrss_api_port_id,
            ClientId64 {
                unique_process: Handle(pid),
                unique_thread: Handle(tid),
            },
            b"CSRSS_CONNECT",
        )
    }
}
