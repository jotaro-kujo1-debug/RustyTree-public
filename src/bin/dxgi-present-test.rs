//! dxgi-present-test: drive the own WDDM adapter from a DXGI client and
//! present a REAL window on screen via Wayland. The "real or nothing" slice.
//!
//! The client speaks the D3DKMT IOCTL surface exactly as DXGI would
//! (ENUMADAPTERS -> OPENADAPTERFROMLUID -> CREATEDEVICE -> CREATECONTEXT
//! -> CREATEALLOCATION -> RENDER -> PRESENT) through the real NT
//! dispatcher, and the PRESENT carries the HWND of a real Wayland window
//! (created via NtUserCreateWindowEx / NtUserShowWindow). The present
//! paints that window's surface with the presented color, and a
//! screenshot pixel read proves the presented frame is on screen.
//!
//! The presented color (green) is distinct from the window's initial
//! paint (blue fill / red center / gold border), so the pixel read
//! proves the PRESENT — not the show — put the frame on screen.
//! There is no literal DXGI swapchain object yet (no dxgi.dll); the
//! swapchain here is the HWND-bound Wayland surface the present targets.
//! The real DXGI UMD (DLL lane) will use this same adapter + present path.
//!
//! Gates:
//! P1 own driver init + AddDevice + StartDevice.
//! P2 real window: NtUserCreateWindowEx + NtUserShowWindow, 1 surface, presented.
//! P3 DXGI client IOCTLs: ENUMADAPTERS/OPENADAPTER/CREATEDEVICE/
//!     CREATECONTEXT/CREATEALLOCATION/RENDER/PRESENT (HWND + green), all SUCCESS,
//!     miniport present_count >= 1, last_present_color == green.
//! P4 pixel read: screenshot shows the presented green, window-sized bbox,
//!     initial blue overwritten (FILL small), not black.
//! P5 window persists: still 1 surface after a HOLD_SECS hold, then
//!     destroyed, surface gone.
//! Exit 0 = all gates PASS. Exit 1 = any FAIL.

use orakernel::dxgkrnl::{
    miniport_state, wait_fence, IOCTL_D3DKMT_CREATEALLOCATION, IOCTL_D3DKMT_CREATECONTEXT,
    IOCTL_D3DKMT_CREATEDEVICE, IOCTL_D3DKMT_ENUMADAPTERS, IOCTL_D3DKMT_PRESENT,
    IOCTL_D3DKMT_QUERYADAPTERINFO, IOCTL_D3DKMT_RENDER,
};
use orakernel::ntshim::{
    drain_dpcs, g_rd_u32, g_rd_u64, g_wr_u32, g_wr_u64, g_zero, guest_alloc, trigger_interrupt,
    DEVICE_OBJECT_SIZE,
};
use orakernel::own_wddm::{
    own_add_device, own_dispatch_installed, own_driver_init, own_fdo, own_miniport_ctx,
    own_start_device, own_started, ADAPTER_HANDLE, ADAPTER_LUID, IOCTL_D3DKMT_CLOSEADAPTER,
    IOCTL_D3DKMT_DESTROYCONTEXT, IOCTL_D3DKMT_DESTROYDEVICE, IOCTL_D3DKMT_OPENADAPTERFROMLUID,
    PRESENT_HWND,
};
use orakernel::sud::{dispatch, open_device_file, NtArgs, UnicodeString};
use orakernel::wayland;
use orakernel::win32k::{register_class, WindowClass, SW_SHOW, WS_OVERLAPPEDWINDOW};
use std::process::{exit, Command};
use std::time::{Duration, Instant};

const NT_DEVICE_IO_CONTROL_FILE: u64 = 0x07;
const SHOT: &str = "/tmp/dxgi-shot.png";
const SCAN: &str = "/tmp/wl_scan.py";

/// Presented color (ARGB): bright green, distinct from the window's
/// initial blue fill / red center / gold border.
const PRESENT_COLOR: u32 = 0xFF00_C853;
/// The same color as RGB for the pixel scan.
const PRESENT_RGB: (u8, u8, u8) = (0x00, 0xC8, 0x53);

fn hold_secs() -> u64 {
    std::env::var("DXGI_PRESENT_HOLD_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10)
}

fn checked(fails: &mut Vec<String>, checks: &mut Vec<String>, id: &str, label: &str, ok: bool) {
    if ok {
        checks.push(format!("{}: {}", id, label));
    } else {
        fails.push(format!("{}: {}", id, label));
    }
}

/// One D3DKMT IOCTL through the dispatcher (NtDeviceIoControlFile).
fn ioctl(handle: u64, code: u32, buf: u64, len: usize) -> (u64, u64, u64) {
    let iosb = guest_alloc(16);
    g_zero(iosb, 16);
    let stack = guest_alloc(128);
    g_zero(stack, 128);
    g_wr_u64(stack + 40, iosb);
    g_wr_u64(stack + 48, code as u64);
    g_wr_u64(stack + 56, buf);
    g_wr_u64(stack + 64, len as u64);
    g_wr_u64(stack + 72, buf);
    g_wr_u64(stack + 80, len as u64);
    let args = NtArgs {
        arg1: handle,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: stack,
    };
    let st = dispatch(NT_DEVICE_IO_CONTROL_FILE, args);
    (st, g_rd_u64(iosb), g_rd_u64(iosb + 8))
}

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
    let mut fails: Vec<String> = Vec::new();
    let mut checks: Vec<String> = Vec::new();
    run(&mut fails, &mut checks);
    for c in &checks {
        println!("PASS: {}", c);
    }
    if !fails.is_empty() {
        for f in &fails {
            println!("FAIL: {}", f);
        }
        println!(
            "dxgi-present-test: {} failed, {} passed",
            fails.len(),
            checks.len()
        );
        exit(1);
    }
    println!("dxgi-present-test: all {} checks passed", checks.len());
    exit(0);
}

fn run(fails: &mut Vec<String>, checks: &mut Vec<String>) {
    // P1: own driver init + AddDevice + StartDevice.
    let (drv, _dev) = match own_driver_init() {
        Ok(v) => v,
        Err(s) => {
            checked(fails, checks, "P1", &format!("driver init -> {:#x}", s), false);
            return;
        }
    };
    checked(fails, checks, "P1", &format!("driver object = {:#x}", drv), drv != 0);
    checked(fails, checks, "P1", "dispatch installed", own_dispatch_installed());
    let mut handle: u64 = 0;
    match open_device_file("\\\\Device\\\\DxgKrnl") {
        Ok(h) => {
            handle = h;
            checked(fails, checks, "P1", "open \\Device\\DxgKrnl succeeds", true);
        }
        Err(st) => {
            checked(fails, checks, "P1", &format!("open \\Device\\DxgKrnl -> {:#x}", st), false);
        }
    }
    let pdo = guest_alloc(DEVICE_OBJECT_SIZE);
    g_zero(pdo, DEVICE_OBJECT_SIZE);
    let st = own_add_device(pdo);
    checked(fails, checks, "P1", &format!("AddDevice -> {:#x}", st), st == 0);
    checked(fails, checks, "P1", "miniport ctx non-null", own_miniport_ctx() != 0);
    checked(fails, checks, "P1", "FDO non-null", own_fdo() != 0);
    if st != 0 || own_miniport_ctx() == 0 {
        return;
    }
    let st3 = own_start_device();
    checked(fails, checks, "P1", &format!("StartDevice -> {:#x}", st3), st3 == 0);
    checked(fails, checks, "P1", "started flag set", own_started());
    if st3 != 0 || handle == 0 {
        return;
    }

    // P2: real window via NtUserCreateWindowEx + NtUserShowWindow.
    let class = WindowClass {
        name: "DxgiPresent".to_string(),
        style: 0,
        wnd_proc: 0x140001000,
        instance: 0x140000000,
    };
    let reg = register_class(class).is_ok();
    let class_u = utf16("DxgiPresent");
    let title_u = utf16("RustyTree D3D11");
    let class_us = uni(&class_u);
    let title_us = uni(&title_u);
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
    checked(fails, checks, "P2", &format!("NtUserCreateWindowEx -> hwnd={:#x}", hwnd), reg && hwnd != 0);
    if hwnd == 0 {
        return;
    }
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
    checked(
        fails,
        checks,
        "P2",
        &format!("NtUserShowWindow: was={} surfaces={} presented={}", shown, n_surfaces, presented),
        shown == 0 && n_surfaces == 1 && presented,
    );
    if shown != 0 || n_surfaces != 1 || !presented {
        return;
    }

    // P3: DXGI client IOCTLs — ENUMADAPTERS -> OPENADAPTER -> CREATEDEVICE
    // -> CREATECONTEXT -> CREATEALLOCATION -> RENDER -> PRESENT (HWND + green).
    let buf = guest_alloc(392);
    g_zero(buf, 392);
    let (st4, _, _) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    checked(fails, checks, "P3", &format!("ENUMADAPTERS -> {:#x}", st4), st4 == 0);
    let n = g_rd_u32(buf);
    checked(fails, checks, "P3", &format!("NumAdapters = {}", n), n >= 1);
    let luid = g_rd_u64(buf + 16);
    checked(fails, checks, "P3", &format!("LUID = {:#x}", luid), luid == ADAPTER_LUID);
    if st4 != 0 || n == 0 {
        return;
    }
    let buf2 = guest_alloc(16);
    g_zero(buf2, 16);
    g_wr_u64(buf2 + 8, ADAPTER_LUID);
    let (st4b, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, buf2, 16);
    checked(fails, checks, "P3", &format!("OPENADAPTERFROMLUID -> {:#x}", st4b), st4b == 0);
    let h_open = g_rd_u32(buf2);
    checked(fails, checks, "P3", &format!("opened hAdapter = {}", h_open), h_open == ADAPTER_HANDLE);
    if st4b != 0 {
        return;
    }
    // QUERYADAPTERINFO UMDRIVERPRIVATE: confirm the 8-format list.
    let qout = guest_alloc(40);
    g_zero(qout, 40);
    let qbuf = guest_alloc(32);
    g_zero(qbuf, 32);
    g_wr_u32(qbuf, ADAPTER_HANDLE);
    g_wr_u32(qbuf + 8, 0);
    g_wr_u64(qbuf + 16, qout);
    g_wr_u32(qbuf + 24, 40);
    let (st4c, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf, 32);
    checked(fails, checks, "P3", &format!("QUERYADAPTERINFO UMDRIVERPRIVATE -> {:#x}", st4c), st4c == 0);
    checked(fails, checks, "P3", &format!("format count = {}", g_rd_u32(qout)), g_rd_u32(qout) == 8);
    if st4c != 0 {
        return;
    }
    // CREATEDEVICE.
    let dbuf = guest_alloc(64);
    g_zero(dbuf, 64);
    g_wr_u32(dbuf, ADAPTER_HANDLE);
    let (st5, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, dbuf, 64);
    checked(fails, checks, "P3", &format!("CREATEDEVICE -> {:#x}", st5), st5 == 0);
    let h_device = g_rd_u32(dbuf + 12);
    checked(fails, checks, "P3", &format!("hDevice = {}", h_device), h_device != 0);
    if st5 != 0 || h_device == 0 {
        return;
    }
    // CREATECONTEXT.
    let cbuf = guest_alloc(96);
    g_zero(cbuf, 96);
    g_wr_u32(cbuf, h_device);
    let (st5b, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATECONTEXT, cbuf, 96);
    checked(fails, checks, "P3", &format!("CREATECONTEXT -> {:#x}", st5b), st5b == 0);
    let h_context = g_rd_u32(cbuf + 32);
    checked(fails, checks, "P3", &format!("hContext = {}", h_context), h_context != 0);
    let dma_buf = g_rd_u64(cbuf + 40);
    let dma_size = g_rd_u32(cbuf + 48);
    checked(fails, checks, "P3", &format!("DMA buffer = {:#x} size {}", dma_buf, dma_size), dma_buf != 0 && dma_size > 0);
    if st5b != 0 || h_context == 0 {
        return;
    }
    // CREATEALLOCATION.
    let abuf = guest_alloc(72);
    g_zero(abuf, 72);
    g_wr_u32(abuf, h_device);
    let std_alloc = guest_alloc(64);
    g_zero(std_alloc, 64);
    g_wr_u32(std_alloc, 1);
    g_wr_u64(abuf + 32, std_alloc);
    g_wr_u32(abuf + 44, 1);
    let alloc_info = guest_alloc(64);
    g_zero(alloc_info, 64);
    g_wr_u64(abuf + 48, alloc_info);
    let (st5c, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEALLOCATION, abuf, 72);
    checked(fails, checks, "P3", &format!("CREATEALLOCATION -> {:#x}", st5c), st5c == 0);
    let h_alloc = g_rd_u32(alloc_info);
    checked(fails, checks, "P3", &format!("hAllocation = {}", h_alloc), h_alloc != 0);
    if st5c != 0 {
        return;
    }
    // RENDER.
    let cmd = dma_buf;
    g_wr_u32(cmd, 0xE0E0E0E0);
    let rbuf = guest_alloc(384);
    g_zero(rbuf, 384);
    g_wr_u32(rbuf, h_context);
    g_wr_u32(rbuf + 8, 4);
    g_wr_u64(rbuf + 12, dma_buf);
    let (st5d, _, _) = ioctl(handle, IOCTL_D3DKMT_RENDER, rbuf, 384);
    checked(fails, checks, "P3", &format!("RENDER -> {:#x}", st5d), st5d == 0);
    if st5d != 0 {
        return;
    }
    // PRESENT (HWND + green). This is the real present: the adapter
    // paints the HWND's Wayland surface with the presented color.
    let pbuf = guest_alloc(448);
    g_zero(pbuf, 448);
    g_wr_u32(pbuf, h_context);
    g_wr_u64(pbuf + PRESENT_HWND, hwnd);
    g_wr_u32(pbuf + 20, h_alloc);
    g_wr_u32(pbuf + 28, PRESENT_COLOR);
    let (st5e, _, _) = ioctl(handle, IOCTL_D3DKMT_PRESENT, pbuf, 448);
    checked(fails, checks, "P3", &format!("PRESENT -> {:#x}", st5e), st5e == 0);
    trigger_interrupt();
    drain_dpcs();
    let mst = miniport_state();
    checked(fails, checks, "P3", &format!("present_count = {}", mst.present_count), mst.present_count >= 1);
    checked(fails, checks, "P3", &format!("last_present_color = {:#x}", mst.last_present_color), mst.last_present_color == PRESENT_COLOR);
    let fence = wait_fence(1, 5000);
    checked(fails, checks, "P3", &format!("wait_fence(1) = {:?}", fence), fence.is_some());
    if st5e != 0 || mst.present_count < 1 {
        return;
    }

    // P4: pixel read — screenshot shows the PRESENTED green, not the
    // initial blue. The green only appears if the present repainted.
    let mut g4 = false;
    let mut scan_line = String::new();
    let _ = std::fs::remove_file(SHOT);
    std::thread::sleep(Duration::from_millis(1000));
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
        let scan = Command::new("python3")
            .args([SCAN, SHOT, &PRESENT_RGB.0.to_string(), &PRESENT_RGB.1.to_string(), &PRESENT_RGB.2.to_string()])
            .output();
        if let Ok(out) = scan {
            scan_line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let mut fill = 0u64;
            let mut border = 0u64;
            let mut present_n = 0u64;
            let mut bw = 0u64;
            let mut bh = 0u64;
            for part in scan_line.split_whitespace() {
                if let Some(v) = part.strip_prefix("FILL=") {
                    fill = v.parse().unwrap_or(0);
                } else if let Some(v) = part.strip_prefix("BORDER=") {
                    border = v.parse().unwrap_or(0);
                } else if let Some(v) = part.strip_prefix("PRESENT=") {
                    present_n = v.parse().unwrap_or(0);
                } else if let Some(v) = part.strip_prefix("PBBOX=") {
                    if let Some((_, dims)) = v.rsplit_once(',') {
                        if let Some((w, h)) = dims.split_once('x') {
                            bw = w.parse().unwrap_or(0);
                            bh = h.parse().unwrap_or(0);
                        }
                    }
                }
            }
            let aspect = if bh > 0 { bw as f64 / bh as f64 } else { 0.0 };
            let density = if bw > 0 && bh > 0 {
                present_n as f64 / (bw * bh) as f64
            } else {
                0.0
            };
            // PRESENT (green) must dominate: the present repainted the
            // surface. FILL (initial blue) must be mostly gone, proving
            // the present — not the show — put the frame on screen.
            // Density is a weak bar on purpose: a real desktop window can
            // be partially occluded by other windows (measured 0.25 with
            // the left 3/4 covered by a dark window, right 1/4 solid
            // green). The absolute PRESENT count + window-sized bbox +
            // blue-overwritten are the proof, not the density.
            g4 = present_n > 100_000
                && fill < 50_000
                && border > 5_000
                && (600..=900).contains(&bw)
                && (450..=700).contains(&bh)
                && (1.2..=1.5).contains(&aspect)
                && density > 0.15;
            println!(
                "[dxgi-present-test] P4 scan: {} aspect={:.2} density={:.2}",
                scan_line, aspect, density
            );
        }
    }
    checked(fails, checks, "P4", &format!("screenshot pixel read (presented green): {}", scan_line), g4);
    if !g4 {
        // Leave the window up briefly so the failure can be seen, then clean up.
        std::thread::sleep(Duration::from_millis(2000));
        let destroy_args = NtArgs { arg1: hwnd, arg2: 0, arg3: 0, arg4: 0, rsp: 0 };
        let _ = orakernel::win32k::nt_user_destroy_window(destroy_args);
        return;
    }

    // P5: window persists — still 1 surface after the hold, then destroyed.
    let hold = hold_secs();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(hold));
    let still = wayland::surface_count();
    checked(
        fails,
        checks,
        "P5",
        &format!("window persists: {}s hold, surfaces={}", hold, still),
        still == 1 && t0.elapsed().as_secs() >= hold,
    );
    let destroy_args = NtArgs {
        arg1: hwnd,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: 0,
    };
    let _ = orakernel::win32k::nt_user_destroy_window(destroy_args);
    let gone = wayland::surface_count();
    checked(fails, checks, "P5", &format!("window destroyed, surfaces={}", gone), gone == 0);

    // Cleanup: destroy context/device, close adapter.
    let dctx = guest_alloc(96);
    g_zero(dctx, 96);
    g_wr_u32(dctx, h_context);
    let (st5f, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYCONTEXT, dctx, 96);
    checked(fails, checks, "P3", &format!("DESTROYCONTEXT -> {:#x}", st5f), st5f == 0);
    let ddev = guest_alloc(64);
    g_zero(ddev, 64);
    g_wr_u32(ddev, h_device);
    let (st5g, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYDEVICE, ddev, 64);
    checked(fails, checks, "P3", &format!("DESTROYDEVICE -> {:#x}", st5g), st5g == 0);
    let cbuf2 = guest_alloc(16);
    g_zero(cbuf2, 16);
    g_wr_u32(cbuf2, ADAPTER_HANDLE);
    let (st5h, _, _) = ioctl(handle, IOCTL_D3DKMT_CLOSEADAPTER, cbuf2, 16);
    checked(fails, checks, "P3", &format!("CLOSEADAPTER -> {:#x}", st5h), st5h == 0);
}
