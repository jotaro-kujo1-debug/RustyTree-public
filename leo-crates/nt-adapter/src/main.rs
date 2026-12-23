use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, GENERIC_READ, GENERIC_WRITE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, CREATE_ALWAYS,
    FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
};
use windows_sys::Win32::System::Registry::{
    RegCreateKeyExW, RegSetValueExW, RegQueryValueExW, RegCloseKey,
    HKEY, KEY_ALL_ACCESS, REG_SZ, REG_DWORD, REG_BINARY, REG_OPEN_CREATE_OPTIONS,
    REG_OPTION_NON_VOLATILE,
};
use windows_sys::Win32::System::Synchronization::{
    CreateEventW, SetEvent, ResetEvent,
};
use windows_sys::Win32::System::Threading::{
    WaitForSingleObject, INFINITE,
};

const LISTEN_PORT: u16 = 9527;

// Wineserver protocol request IDs (subset)
// These match the enum in server/protocol.def
const REQ_CLOSE_HANDLE: u32 = 0;
const REQ_CREATE_KEY: u32 = 1;
const REQ_SET_KEY_VALUE: u32 = 2;
const REQ_GET_KEY_VALUE: u32 = 3;
const REQ_CREATE_EVENT: u32 = 4;
const REQ_EVENT_OP: u32 = 5;
const REQ_OPEN_EVENT: u32 = 6;
const REQ_CREATE_FILE: u32 = 7;
const REQ_READ_FILE: u32 = 8;
const REQ_WRITE_FILE: u32 = 9;

// Event op codes
const PULSE_EVENT: u32 = 0;
const SET_EVENT: u32 = 1;
const RESET_EVENT: u32 = 2;

struct HandleTable {
    next: u32,
    map: HashMap<u32, HANDLE>,
}

impl HandleTable {
    fn new() -> Self {
        Self { next: 0x0020, map: HashMap::new() }
    }

    fn insert(&mut self, handle: HANDLE) -> u32 {
        let wine_h = self.next;
        self.next += 1;
        self.map.insert(wine_h, handle);
        wine_h
    }

    fn get(&self, wine_h: u32) -> Option<HANDLE> {
        self.map.get(&wine_h).copied()
    }

    fn remove(&mut self, wine_h: u32) -> Option<HANDLE> {
        self.map.remove(&wine_h)
    }
}

fn read_exact_n<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<(), std::io::Error> {
    r.read_exact(buf)
}

fn read_u32(r: &mut impl Read) -> Result<u32, std::io::Error> {
    let mut buf = [0u8; 4];
    read_exact_n(r, &mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn write_u32(w: &mut impl Write, val: u32) -> Result<(), std::io::Error> {
    w.write_all(&val.to_le_bytes())?;
    Ok(())
}

fn read_wide_string(data: &[u8], offset: usize, len: usize) -> Vec<u16> {
    let bytes = &data[offset..offset + len * 2];
    bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

fn wide_to_wstr(s: &[u16]) -> Vec<u16> {
    let mut v = s.to_vec();
    v.push(0);
    v
}

fn send_reply(
    stream: &mut TcpStream,
    error: u32,
    data: &[u8],
) -> Result<(), std::io::Error> {
    // reply_header: { unsigned int error; data_size_t reply_size; }
    let reply_size = (8 + data.len()) as u32;
    write_u32(stream, error)?;
    write_u32(stream, reply_size)?;
    if !data.is_empty() {
        stream.write_all(data)?;
    }
    stream.flush()?;
    Ok(())
}

fn handle_close_handle(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    let wine_h = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if let Some(win_h) = handles.lock().unwrap().remove(wine_h) {
        unsafe { CloseHandle(win_h); }
    }
    (0, vec![])
}

fn handle_create_key(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout after request_header:
    // u32 access, u32 options, u32 rootdir, u32 attr_size, u32 name_len, then name (wide)
    let access = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let _options = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let rootdir = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let name_len = u32::from_le_bytes([data[16], data[17], data[18], data[19]]) as usize;
    let name_offset = 20;
    let name_wide = read_wide_string(data, name_offset, name_len);
    let name = wide_to_wstr(&name_wide);

    let root: HKEY = match rootdir {
        0x001c => HKEY::HKEY_LOCAL_MACHINE.0 as HKEY,
        0x0020 => HKEY::HKEY_CURRENT_USER.0 as HKEY,
        0x0024 => HKEY::HKEY_CLASSES_ROOT.0 as HKEY,
        _ => HKEY::HKEY_LOCAL_MACHINE.0 as HKEY,
    };

    let mut hkey: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            name.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            access as u32,
            std::ptr::null_mut(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };

    if status == 0 {
        let wine_h = handles.lock().unwrap().insert(hkey as HANDLE);
        (0, wine_h.to_le_bytes().to_vec())
    } else {
        (0xC0000001, vec![])
    }
}

fn handle_set_key_value(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 hkey, u32 type, u32 name_len, u32 data_len, then name (wide), then data
    let wine_h = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let reg_type = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let name_len = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let data_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let name_offset = 16;
    let data_offset = name_offset + name_len * 2;

    let name_wide = read_wide_string(data, name_offset, name_len);
    let name = wide_to_wstr(&name_wide);
    let value_data = &data[data_offset..data_offset + data_len];

    let win_h = match handles.lock().unwrap().get(wine_h) {
        Some(h) => h,
        None => return (0xC0000007, vec![]),
    };

    let status = unsafe {
        RegSetValueExW(
            win_h as HKEY,
            name.as_ptr(),
            0,
            reg_type,
            value_data.as_ptr(),
            data_len as u32,
        )
    };

    if status == 0 {
        (0, vec![])
    } else {
        (0xC0000001, vec![])
    }
}

fn handle_get_key_value(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 hkey, u32 name_len, then name (wide)
    let wine_h = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let name_len = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let name_offset = 8;
    let name_wide = read_wide_string(data, name_offset, name_len);
    let name = wide_to_wstr(&name_wide);

    let win_h = match handles.lock().unwrap().get(wine_h) {
        Some(h) => h,
        None => return (0xC0000007, vec![]),
    };

    let mut type_: u32 = 0;
    let mut data_size: u32 = 4096;
    let mut buf = vec![0u8; data_size as usize];

    let status = unsafe {
        RegQueryValueExW(
            win_h as HKEY,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut type_,
            buf.as_mut_ptr(),
            &mut data_size,
        )
    };

    if status == 0 {
        buf.truncate(data_size as usize);
        // Reply: u32 type, u32 total, then data
        let mut out = Vec::with_capacity(8 + buf.len());
        out.extend_from_slice(&type_.to_le_bytes());
        out.extend_from_slice(&(data_size as u32).to_le_bytes());
        out.extend_from_slice(&buf);
        (0, out)
    } else {
        (0xC0000013, vec![])
    }
}

fn handle_create_event(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 attr, u32 manual, u32 initial, u32 name_len, then name (wide)
    let _attr = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let manual = data[4] != 0;
    let initial = data[5] != 0;
    let name_len = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let name_offset = 12;
    let name_wide = read_wide_string(data, name_offset, name_len);
    let name = wide_to_wstr(&name_wide);

    let h = unsafe {
        CreateEventW(
            std::ptr::null_mut(),
            if manual { 1 } else { 0 },
            if initial { 1 } else { 0 },
            if name_len > 0 { name.as_ptr() } else { std::ptr::null() },
        )
    };

    if !h.is_null() {
        let wine_h = handles.lock().unwrap().insert(h);
        (0, wine_h.to_le_bytes().to_vec())
    } else {
        (0xC0000001, vec![])
    }
}

fn handle_event_op(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 op, u32 handle
    let op = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let wine_h = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);

    let win_h = match handles.lock().unwrap().get(wine_h) {
        Some(h) => h,
        None => return (0xC0000007, vec![]),
    };

    let result = unsafe {
        match op {
            PULSE_EVENT => {
                SetEvent(win_h);
                ResetEvent(win_h);
                0
            }
            SET_EVENT => {
                if SetEvent(win_h) != 0 { 0 } else { 0xC0000001 }
            }
            RESET_EVENT => {
                if ResetEvent(win_h) != 0 { 0 } else { 0xC0000001 }
            }
            _ => 0xC0000001,
        }
    };

    (result, vec![])
}

fn handle_create_file(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 access, u32 disposition, u32 options, u32 name_len, then name (wide)
    let access = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let disposition = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let _options = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let name_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let name_offset = 16;
    let name_wide = read_wide_string(data, name_offset, name_len);
    let name = wide_to_wstr(&name_wide);

    let win_access = if access & 0x00010000 != 0 { GENERIC_WRITE } else { GENERIC_READ };

    let h = unsafe {
        CreateFileW(
            name.as_ptr(),
            win_access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            disposition,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };

    if h != INVALID_HANDLE_VALUE {
        let wine_h = handles.lock().unwrap().insert(h);
        (0, wine_h.to_le_bytes().to_vec())
    } else {
        (0xC0000001, vec![])
    }
}

fn handle_read_file(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 file, u32 offset, u32 count
    let wine_h = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let _offset = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let count = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);

    let win_h = match handles.lock().unwrap().get(wine_h) {
        Some(h) => h,
        None => return (0xC0000007, vec![]),
    };

    let mut buf = vec![0u8; count as usize];
    let mut bytes_read: u32 = 0;

    let ok = unsafe {
        ReadFile(
            win_h,
            buf.as_mut_ptr(),
            count,
            &mut bytes_read,
            std::ptr::null_mut(),
        )
    };

    if ok != 0 {
        buf.truncate(bytes_read as usize);
        (0, buf)
    } else {
        (0xC0000001, vec![])
    }
}

fn handle_write_file(
    data: &[u8],
    _reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    // Layout: u32 file, u32 offset, u32 count, then data
    let wine_h = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let _offset = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let count = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let file_data = &data[12..12 + count as usize];

    let win_h = match handles.lock().unwrap().get(wine_h) {
        Some(h) => h,
        None => return (0xC0000007, vec![]),
    };

    let mut bytes_written: u32 = 0;
    let ok = unsafe {
        WriteFile(
            win_h,
            file_data.as_ptr(),
            count,
            &mut bytes_written,
            std::ptr::null_mut(),
        )
    };

    if ok != 0 {
        (0, vec![])
    } else {
        (0xC0000001, vec![])
    }
}

fn dispatch(
    req: u32,
    data: &[u8],
    reply_size: u32,
    handles: &Mutex<HandleTable>,
) -> (u32, Vec<u8>) {
    match req {
        REQ_CLOSE_HANDLE => handle_close_handle(data, reply_size, handles),
        REQ_CREATE_KEY => handle_create_key(data, reply_size, handles),
        REQ_SET_KEY_VALUE => handle_set_key_value(data, reply_size, handles),
        REQ_GET_KEY_VALUE => handle_get_key_value(data, reply_size, handles),
        REQ_CREATE_EVENT => handle_create_event(data, reply_size, handles),
        REQ_EVENT_OP => handle_event_op(data, reply_size, handles),
        REQ_CREATE_FILE => handle_create_file(data, reply_size, handles),
        REQ_READ_FILE => handle_read_file(data, reply_size, handles),
        REQ_WRITE_FILE => handle_write_file(data, reply_size, handles),
        _ => (0xC0000022, vec![]),
    }
}

fn serve_connection(mut stream: TcpStream, handles: &Mutex<HandleTable>) {
    loop {
        // Read message length (u32 LE)
        let msg_len = match read_u32(&mut stream) {
            Ok(l) => l as usize,
            Err(_) => break,
        };

        if msg_len == 0 || msg_len > 1_048_576 {
            break;
        }

        // Read the full message
        let mut buf = vec![0u8; msg_len];
        if read_exact_n(&mut stream, &mut buf).is_err() {
            break;
        }

        // Decode request_header: { int req; data_size_t request_size; data_size_t reply_size; }
        let req = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let _request_size = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let reply_size = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);

        // Handler-specific data starts at offset 12
        let handler_data = &buf[12..];

        let (error, reply_data) = dispatch(req, handler_data, reply_size, handles);

        if send_reply(&mut stream, error, &reply_data).is_err() {
            break;
        }
    }
}

fn main() {
    let listener = TcpListener::bind(format!("0.0.0.0:{}", LISTEN_PORT)).expect("bind failed");
    eprintln!("nt-adapter listening on 0.0.0.0:{}", LISTEN_PORT);

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let addr = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                eprintln!("connection from {}", addr);
                let handles = Mutex::new(HandleTable::new());
                serve_connection(stream, &handles);
                eprintln!("connection closed");
            }
            Err(e) => {
                eprintln!("connection error: {}", e);
            }
        }
    }
}
