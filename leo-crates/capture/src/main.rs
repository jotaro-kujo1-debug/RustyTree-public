use std::io::Write;
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetModuleHandleW, HWND, LPARAM, POINT, RECT, WNDPROC, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    GetDC, GetDIBits, ReleaseDC, SelectObject, CAPTUREBLT, CREATESTRUCTW,
    DIB_RGB_COLORS, GetDeviceCaps, LOGPIXELSX, LOGPIXELSY,
    GetObjectW, GetWindowDC, PrintWindow, RGBQUAD,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS as _,
    SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, FindWindowW, GetClientRect, GetWindowLongPtrW,
    GetWindowRect, SetWindowLongPtrW, GWLP_USERDATA, GWLP_WNDPROC,
    DefWindowProcW, EnumWindows, IsWindowVisible,
};

const DISPLAY_PORT: u16 = 9528;
const DISPLAY_HOST: &str = "10.0.2.2"; // Linux host (NAT gateway in KVM/QEMU)
const FPS: u64 = 30;

// Message types (must match display crate)
const MSG_WINDOW_CREATE: u32 = 0;
const MSG_WINDOW_DESTROY: u32 = 1;
const MSG_WINDOW_GEOM: u32 = 2;
const MSG_FRAME: u32 = 3;

struct CaptureState {
    stream: TcpStream,
    win_id: u32,
}

fn send_msg(stream: &mut TcpStream, msg_type: u32, payload: &[u8]) -> Result<(), std::io::Error> {
    let hdr = (4 + payload.len()) as u32;
    stream.write_all(&msg_type.to_le_bytes())?;
    stream.write_all(&hdr.to_le_bytes())?;
    stream.write_all(payload)?;
    stream.flush()?;
    Ok(())
}

fn capture_window_bgra(hwnd: HWND, width: u32, height: u32) -> Option<Vec<u8>> {
    unsafe {
        // Create a memory DC
        let src_dc = GetWindowDC(hwnd);
        if src_dc.is_null() {
            return None;
        }

        let mem_dc = CreateCompatibleDC(src_dc);
        if mem_dc.is_null() {
            ReleaseDC(hwnd, src_dc);
            return None;
        }

        // Create a DIB section (BGRA)
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };

        let mut bits_ptr: *mut u8 = std::ptr::null_mut();
        let dib = CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            std::ptr::null_mut(),
            0,
        );

        if dib.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(hwnd, src_dc);
            return None;
        }

        let old_obj = SelectObject(mem_dc, dib);

        // PrintWindow with PW_RENDERFULLCONTENT (0x2) to capture even DWM-composed content
        let ok = PrintWindow(hwnd, mem_dc, 2);

        if ok != 0 {
            let size = (width * height * 4) as usize;
            let buf = std::slice::from_raw_parts(bits_ptr, size).to_vec();
            SelectObject(mem_dc, old_obj);
            DeleteObject(dib);
            DeleteDC(mem_dc);
            ReleaseDC(hwnd, src_dc);
            return Some(buf);
        }

        SelectObject(mem_dc, old_obj);
        DeleteObject(dib);
        DeleteDC(mem_dc);
        ReleaseDC(hwnd, src_dc);
        None
    }
}

fn get_window_title(hwnd: HWND) -> String {
    unsafe {
        let len = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(hwnd);
        let mut buf = vec![0u16; (len + 1) as usize];
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf)
    }
}

fn capture_loop(hwnd: HWND, mut stream: TcpStream) {
    let win_id: u32 = 1;
    let frame_delay = Duration::from_millis(1000 / FPS);

    loop {
        unsafe {
            let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(hwnd, &mut rect);
            let w = (rect.right - rect.left) as u32;
            let h = (rect.bottom - rect.top) as u32;

            if w == 0 || h == 0 || w > 7680 || h > 4320 {
                thread::sleep(frame_delay);
                continue;
            }

            // Send geometry (in case it changed)
            let mut geom = Vec::with_capacity(20);
            geom.extend_from_slice(&win_id.to_le_bytes());
            geom.extend_from_slice(&(rect.left as u32).to_le_bytes());
            geom.extend_from_slice(&(rect.top as u32).to_le_bytes());
            geom.extend_from_slice(&w.to_le_bytes());
            geom.extend_from_slice(&h.to_le_bytes());
            if send_msg(&mut stream, MSG_WINDOW_GEOM, &geom).is_err() {
                break;
            }

            // Capture frame
            if let Some(bgra) = capture_window_bgra(hwnd, w, h) {
                let mut payload = Vec::with_capacity(12 + bgra.len());
                payload.extend_from_slice(&win_id.to_le_bytes());
                payload.extend_from_slice(&w.to_le_bytes());
                payload.extend_from_slice(&h.to_le_bytes());
                payload.extend_from_slice(&bgra);

                if send_msg(&mut stream, MSG_FRAME, &payload).is_err() {
                    break;
                }
            }
        }

        thread::sleep(frame_delay);
    }
}

fn main() {
    // Target: find a window by title. Change this to whatever you want to capture.
    // For testing, use "notepad" or any visible window.
    let target = std::env::args().nth(1).unwrap_or_else(|| "Notepad".to_string());
    let target_wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();

    let hwnd = unsafe { FindWindowW(std::ptr::null(), target_wide.as_ptr()) };

    if hwnd.is_null() {
        eprintln!("window '{}' not found", target);
        // Fallback: find any visible top-level window
        let mut found: *mut HWND = std::ptr::null_mut();
        unsafe {
            EnumWindows(
                Some(|h, _| -> i32 {
                    if IsWindowVisible(h) != 0 {
                        found = h;
                        return 0; // stop
                    }
                    1
                }),
                std::ptr::null_mut(),
            );
        }
        if found.is_null() {
            eprintln!("no visible windows found");
            return;
        }
        eprintln!("using fallback window");
        let _hwnd = found;
        // Re-assign
        let hwnd = found;

        // Connect to display
        let addr = format!("{}:{}", DISPLAY_HOST, DISPLAY_PORT);
        let stream = TcpStream::connect(&addr).unwrap_or_else(|e| {
            eprintln!("failed to connect to display at {}: {}", addr, e);
            std::process::exit(1);
        });

        // Send window create
        let title = get_window_title(hwnd);
        let title_bytes = title.as_bytes();
        let mut create_payload = Vec::with_capacity(24 + title_bytes.len());
        create_payload.extend_from_slice(&1u32.to_le_bytes()); // win_id
        create_payload.extend_from_slice(&0u32.to_le_bytes()); // x
        create_payload.extend_from_slice(&0u32.to_le_bytes()); // y
        create_payload.extend_from_slice(&800u32.to_le_bytes()); // w (placeholder)
        create_payload.extend_from_slice(&600u32.to_le_bytes()); // h (placeholder)
        create_payload.extend_from_slice(&(title_bytes.len() as u32).to_le_bytes());
        create_payload.extend_from_slice(title_bytes);

        send_msg(&mut stream, MSG_WINDOW_CREATE, &create_payload).unwrap();

        capture_loop(hwnd, stream);
        return;
    }

    // Connect to display
    let addr = format!("{}:{}", DISPLAY_HOST, DISPLAY_PORT);
    let stream = TcpStream::connect(&addr).unwrap_or_else(|e| {
        eprintln!("failed to connect to display at {}: {}", addr, e);
        std::process::exit(1);
    });

    // Get initial geometry
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(hwnd, &mut rect); }
    let w = (rect.right - rect.left) as u32;
    let h = (rect.bottom - rect.top) as u32;
    let title = get_window_title(hwnd);
    let title_bytes = title.as_bytes();

    // Send window create
    let mut create_payload = Vec::with_capacity(24 + title_bytes.len());
    create_payload.extend_from_slice(&1u32.to_le_bytes());
    create_payload.extend_from_slice(&(rect.left as u32).to_le_bytes());
    create_payload.extend_from_slice(&(rect.top as u32).to_le_bytes());
    create_payload.extend_from_slice(&w.to_le_bytes());
    create_payload.extend_from_slice(&h.to_le_bytes());
    create_payload.extend_from_slice(&(title_bytes.len() as u32).to_le_bytes());
    create_payload.extend_from_slice(title_bytes);

    send_msg(&mut stream, MSG_WINDOW_CREATE, &create_payload).unwrap();

    // Start capturing
    capture_loop(hwnd, stream);

    // Send window destroy on exit
    let mut destroy_payload = [0u8; 4];
    destroy_payload.copy_from_slice(&1u32.to_le_bytes());
    let _ = send_msg(&mut stream, MSG_WINDOW_DESTROY, &destroy_payload);
}
