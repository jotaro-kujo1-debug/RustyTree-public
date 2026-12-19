//! wayland-test — proves the HWND -> Wayland surface hookup with a real run.
//!
//! Gates (all through the real NtUser* dispatcher handlers, the same
//! functions the SUD dispatcher calls for SSN 0x1074/0x1057/0x109A):
//! 1. Wayland backend reachable — the compositor answers.
//! 2. NtUserCreateWindowEx returns a real HWND.
//! 3. NtUserShowWindow shows it: one live Wayland surface, and the
//!    compositor presents a frame for it (wl_surface.frame callback).
//! 4. Screenshot pixel read: the painted colors are on screen in the
//!    screenshot taken by spectacle — FILL/CENTER/BORDER counts and a
//!    window-sized bounding box. This is the proof, not a harness draw.
//! 5. NtUserDestroyWindow: surface gone, WM_DESTROY posted, HWND no
//!    longer resolves.
//!
//! Exit 0 = all gates PASS. Exit 1 = any FAIL.

use orakernel::sud::{NtArgs, UnicodeString};
use orakernel::wayland;
use orakernel::win32k::{
    get_message, register_class, show_window, window_state, WindowClass, SW_SHOW,
    WM_DESTROY, WS_OVERLAPPEDWINDOW,
};
use std::process::Command;

const SHOT: &str = "/tmp/wl-shot.png";
const SCAN: &str = "/tmp/wl_scan.py";

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn uni(v: &[u16]) -> UnicodeString {
    UnicodeString {
        length: (v.len() * 2) as u16,
        maximum_length: (v.len() * 2) as u16,
        buffer: v.as_ptr() as *mut u16,
    }
}

fn main() {
    let mut failures = 0;

    // Gate 1 — Wayland backend reachable.
    let g1 = wayland::available();
    println!(
        "[wayland-test] gate1 compositor reachable: {}",
        if g1 { "PASS" } else { "FAIL" }
    );
    if !g1 {
        failures += 1;
    }

    // Gate 2 — NtUserCreateWindowEx (the real dispatcher handler) returns HWND.
    let class = WindowClass {
        name: "WlTest".to_string(),
        style: 0,
        wnd_proc: 0x140001000,
        instance: 0x140000000,
    };
    let reg = register_class(class).is_ok();
    let class_u = utf16("WlTest");
    let title_u = utf16("Hello Window");
    let class_us = uni(&class_u);
    let title_us = uni(&title_u);
    // Windows x64 stack args sit at [RSP+40] (slot 5); NtArgs::stack_arg
    // reads slot 5+idx. Build the stack the dispatcher would see.
    let mut stack = [0u64; 16];
    stack[5] = 100; // X
    stack[6] = 100; // Y
    stack[7] = 640; // nWidth
    stack[8] = 480; // nHeight
    stack[9] = 0; // hWndParent
    stack[10] = 0; // hMenu
    stack[11] = 0x140000000; // hInstance
    stack[12] = 0x1234; // lpParam
    let args = NtArgs {
        arg1: 0, // dwExStyle
        arg2: &class_us as *const UnicodeString as u64,
        arg3: &title_us as *const UnicodeString as u64,
        arg4: WS_OVERLAPPEDWINDOW as u64,
        rsp: stack.as_ptr() as u64,
    };
    let hwnd = orakernel::win32k::nt_user_create_window_ex(args);
    let g2 = reg && hwnd != 0;
    println!(
        "[wayland-test] gate2 NtUserCreateWindowEx -> hwnd={:#x}: {}",
        hwnd,
        if g2 { "PASS" } else { "FAIL" }
    );
    if !g2 {
        failures += 1;
    }

    // Gate 3 — NtUserShowWindow: one live surface, frame presented.
    let show_args = NtArgs {
        arg1: hwnd,
        arg2: SW_SHOW as u64,
        arg3: 0,
        arg4: 0,
        rsp: 0,
    };
    let shown = orakernel::win32k::nt_user_show_window(show_args);
    let n_surfaces = wayland::surface_count();
    let presented = wayland::wait_presented(hwnd, 5000);
    let g3 = shown == 0 && n_surfaces == 1 && presented;
    println!(
        "[wayland-test] gate3 NtUserShowWindow: was={} surfaces={} presented={} -> {}",
        shown,
        n_surfaces,
        presented,
        if g3 { "PASS" } else { "FAIL" }
    );
    if !g3 {
        failures += 1;
    }

    // Gate 4 — screenshot pixel read (spectacle + PIL scan).
    // The output runs at 1.25 scale, so a 640x480 window paints at
    // ~1.25x: FILL bbox ~787x587, FILL ~342k / CENTER ~119k /
    // BORDER ~11k pixels (measured run 2). Thresholds sit well under
    // the measured values; the bbox aspect must match the window's
    // (632/472 = 1.34) and the fill must densely cover its bbox, so
    // scattered noise cannot pass.
    let mut g4 = false;
    let mut scan_line = String::new();
    let _ = std::fs::remove_file(SHOT);
    // Let the compositor settle so its window is presented before the screenshot.
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let shot = Command::new("sudo")
        .args([
            "-u",
            "mikal",
            "env",
            "WAYLAND_DISPLAY=wayland-1",
            "XDG_RUNTIME_DIR=/run/user/1000",
            "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus",
            "spectacle",
            "-b",
            "-n",
            "-o",
            SHOT,
        ])
        .status();
    let shot_ok = matches!(shot, Ok(s) if s.success())
        && std::fs::metadata(SHOT).map(|m| m.len() > 0).unwrap_or(false);
    if shot_ok {
        let scan = Command::new("python3").args([SCAN, SHOT]).output();
        if let Ok(out) = scan {
            scan_line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let mut fill = 0u64;
            let mut center = 0u64;
            let mut border = 0u64;
            let mut bw = 0u64;
            let mut bh = 0u64;
            for part in scan_line.split_whitespace() {
                if let Some(v) = part.strip_prefix("FILL=") {
                    fill = v.parse().unwrap_or(0);
                } else if let Some(v) = part.strip_prefix("CENTER=") {
                    center = v.parse().unwrap_or(0);
                } else if let Some(v) = part.strip_prefix("BORDER=") {
                    border = v.parse().unwrap_or(0);
                } else if let Some(v) = part.strip_prefix("BBOX=") {
                    // BBOX=minx,miny,WxH
                    if let Some((_, wh)) = v.split_once(',') {
                        let _ = wh;
                        if let Some((_, dims)) = v.rsplit_once(',') {
                            if let Some((w, h)) = dims.split_once('x') {
                                bw = w.parse().unwrap_or(0);
                                bh = h.parse().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            let aspect = if bh > 0 { bw as f64 / bh as f64 } else { 0.0 };
            let density = if bw > 0 && bh > 0 {
                fill as f64 / (bw * bh) as f64
            } else {
                0.0
            };
            g4 = fill > 100_000
                && center > 50_000
                && border > 5_000
                && (600..=900).contains(&bw)
                && (450..=700).contains(&bh)
                && (1.2..=1.5).contains(&aspect)
                && density > 0.5;
        }
    }
    println!("[wayland-test] gate4 screenshot pixel read: {} -> {}", scan_line, if g4 { "PASS" } else { "FAIL" });
    if !g4 {
        failures += 1;
    }

    // Gate 5 — NtUserDestroyWindow: surface gone, WM_DESTROY, HWND dead.
    let destroy_args = NtArgs {
        arg1: hwnd,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: 0,
    };
    let destroyed = orakernel::win32k::nt_user_destroy_window(destroy_args);
    // Drain the queue: WM_CREATE, WM_PAINT, then WM_DESTROY.
    let mut saw_destroy = false;
    for _ in 0..8 {
        match get_message(0, 0, 0) {
            Ok(m) if m.message == WM_DESTROY && m.hwnd == hwnd => {
                saw_destroy = true;
                break;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    let g5 = destroyed == 1
        && wayland::surface_count() == 0
        && saw_destroy
        && window_state(hwnd).is_none();
    println!(
        "[wayland-test] gate5 NtUserDestroyWindow: destroyed={} surfaces={} wm_destroy={} resolves={} -> {}",
        destroyed,
        wayland::surface_count(),
        saw_destroy,
        window_state(hwnd).is_some(),
        if g5 { "PASS" } else { "FAIL" }
    );
    if !g5 {
        failures += 1;
    }

    let _ = show_window;
    if failures == 0 {
        println!("[wayland-test] RESULT: PASS");
    } else {
        println!("[wayland-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
