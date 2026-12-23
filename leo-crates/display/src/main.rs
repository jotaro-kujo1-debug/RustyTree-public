use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ChangeWindowAttributes, CreateWindowAux, EventMask, Pixmap,
    Xid,
};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

const LISTEN_PORT: u16 = 9528;

// Message types from the Windows-side capture loop
const MSG_WINDOW_CREATE: u32 = 0;
const MSG_WINDOW_DESTROY: u32 = 1;
const MSG_WINDOW_GEOM: u32 = 2;
const MSG_FRAME: u32 = 3;

struct WinState {
    xid: Xid,
    width: u32,
    height: u32,
}

fn read_u32(r: &mut impl Read) -> Result<u32, std::io::Error> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_exact_n(r: &mut impl Read, buf: &mut [u8]) -> Result<(), std::io::Error> {
    r.read_exact(buf)
}

fn handle_connection(
    mut stream: std::net::TcpStream,
    conn: &RustConnection,
    screen: &x11rb::protocol::xproto::Screen,
    windows: &mut HashMap<u32, WinState>,
) {
    loop {
        let msg_type = match read_u32(&mut stream) {
            Ok(t) => t,
            Err(_) => break,
        };

        let payload_len = match read_u32(&mut stream) {
            Ok(l) => l as usize,
            Err(_) => break,
        };

        if payload_len == 0 || payload_len > 64 * 1024 * 1024 {
            break;
        }

        let mut payload = vec![0u8; payload_len];
        if read_exact_n(&mut stream, &mut payload).is_err() {
            break;
        }

        match msg_type {
            MSG_WINDOW_CREATE => {
                // payload: u32 win_id, u32 x, u32 y, u32 w, u32 h, u32 title_len, title bytes
                let win_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let _x = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
                let _y = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
                let w = u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]);
                let h = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);
                let title_len = u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]) as usize;
                let title = String::from_utf8_lossy(&payload[24..24 + title_len]).to_string();

                let xid = match conn.generate_id() {
                    Ok(id) => id,
                    Err(_) => break,
                };

                let mut aux = CreateWindowAux::new()
                    .event_mask(EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION);

                let status = conn.create_window(
                    screen.root,
                    xid,
                    0, 0, w, h,
                    0,
                    x11rb::protocol::xproto::WindowClass::INPUT_OUTPUT,
                    screen.root,
                    &aux,
                );

                if let Err(e) = status {
                    eprintln!("create_window failed: {:?}", e);
                    break;
                }

                // Set title
                let _ = conn.change_property32(
                    x11rb::protocol::xproto::PropMode::REPLACE,
                    xid,
                    x11rb::protocol::xproto::AtomEnum::WM_NAME,
                    x11rb::protocol::xproto::AtomEnum::STRING,
                    title.as_bytes(),
                );

                // Set background to black
                let _ = conn.change_attribute(
                    xid,
                    &ChangeWindowAttributes::new()
                        .background_pixel(screen.black_pixel)
                        .border_pixel(screen.black_pixel),
                );

                // Map it
                let _ = conn.map_window(xid);

                windows.insert(win_id, WinState { xid, width: w, height: h });
                conn.flush();
            }

            MSG_WINDOW_DESTROY => {
                // payload: u32 win_id
                let win_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                if let Some(state) = windows.remove(&win_id) {
                    let _ = conn.destroy_window(state.xid);
                    conn.flush();
                }
            }

            MSG_WINDOW_GEOM => {
                // payload: u32 win_id, u32 x, u32 y, u32 w, u32 h
                let win_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let x = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
                let y = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
                let w = u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]);
                let h = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);

                if let Some(state) = windows.get_mut(&win_id) {
                    let _ = conn.configure_window(
                        state.xid,
                        &x11rb::protocol::xproto::ConfigureWindow::new()
                            .x(x as i16)
                            .y(y as i16)
                            .width(w)
                            .height(h),
                    );
                    state.width = w;
                    state.height = h;
                    conn.flush();
                }
            }

            MSG_FRAME => {
                // payload: u32 win_id, u32 w, u32 h, then BGRA pixels
                let win_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let w = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
                let h = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
                let pixels = &payload[12..];

                if let Some(state) = windows.get(&win_id) {
                    // Create a pixmap, put the image, copy to window
                    let pix = match conn.generate_id() {
                        Ok(id) => id,
                        Err(_) => break,
                    };

                    let _ = conn.create_pixmap(
                        Pixmap::DEFAULT_DEPTH,
                        pix,
                        state.xid,
                        w,
                        h,
                    );

                    // Use PutImage with ZPixmap format (BGRA for 32bpp)
                    let _ = conn.put_image(
                        pix,
                        screen.root, // gc
                        w,
                        h,
                        0,
                        0,
                        w,
                        h,
                        x11rb::protocol::xproto::ImageFormat::Z_PIXMAP,
                        pixels,
                    );

                    let _ = conn.copy_area(
                        pix,
                        screen.root,
                        state.xid,
                        0, 0,
                        0, 0,
                        w,
                        h,
                    );

                    let _ = conn.free_pixmap(pix);
                    conn.flush();
                }
            }

            _ => {
                // Unknown message, skip
            }
        }
    }
}

fn main() {
    let (conn, screen_num) = RustConnection::connect(None).expect("failed to connect to X server");
    let screen = conn.screen().expect("failed to get screen");

    let listener = TcpListener::bind(format!("0.0.0.0:{}", LISTEN_PORT)).expect("bind failed");
    eprintln!("display listening on 0.0.0.0:{}", LISTEN_PORT);

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let addr = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                eprintln!("display connection from {}", addr);
                let mut windows: HashMap<u32, WinState> = HashMap::new();
                handle_connection(stream, &conn, &screen, &mut windows);
                eprintln!("display connection closed");
            }
            Err(e) => {
                eprintln!("display accept error: {}", e);
            }
        }
    }
}
