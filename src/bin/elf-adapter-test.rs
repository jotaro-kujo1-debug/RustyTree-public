//! elf-adapter-test: the dxgkrnl.elf bouncer wired into orakernel,
//! end to end through the SUD dispatcher. No genuine dxgkrnl.sys,
//! no window, no screenshot.
//!
//! E1 boot: `elf_adapter_boot()` (the same function nanokrnl calls
//!     behind NANOKRNL_GPU_ADAPTER) registers the adapter through the
//!     full PnP path and builds the elf stack. Backend kind is
//!     reported; in this container Vulkan is unavailable, so the
//!     software backend is expected with a recorded reason.
//! E2 open: `\Device\DxgKrnl` opens through the dispatcher.
//! E3 adapter surface via IOCTL: ENUMADAPTERS (1 adapter, our LUID,
//!     1 source), OPENADAPTERFROMLUID, OPENADAPTERFROMHDC (HDC 0x1000
//!     -> adapter 1, LUID, source 0), QUERYADAPTERINFO UMDRIVERNAME
//!     ("rustytreed3d11.dll") and ADAPTERREGISTRYINFO ("NVIDIA GeForce
//!     GTX 1060 3GB").
//! E4 device/context/allocation via IOCTL: CREATEDEVICE /
//!     CREATECONTEXT / CREATEALLOCATION.
//! E5 render + present via IOCTL: RENDER then PRESENT (color
//!     0xFF2080E0, HWND 0x1000005c). Verified by the elf, not by the
//!     miniport stub: exactly one frame recorded on the elf's sink,
//!     1x1, BGRA bytes [0xE0, 0x80, 0x20, 0xFF]; fence advanced past
//!     0; no packets pending (the loop was pumped).
//! E6 miniport state still agrees (submit_count >= 1,
//!     present_count >= 1, last_present_color == 0xFF2080E0) — the
//!     elf is behind the adapter, not instead of it.
//! Exit 0 = all checks pass. No window, no screenshot, no env gate.

use orakernel::dxgkrnl::{
    miniport_state, IOCTL_D3DKMT_CREATEALLOCATION, IOCTL_D3DKMT_CREATECONTEXT,
    IOCTL_D3DKMT_CREATEDEVICE, IOCTL_D3DKMT_ENUMADAPTERS, IOCTL_D3DKMT_PRESENT,
    IOCTL_D3DKMT_QUERYADAPTERINFO, IOCTL_D3DKMT_RENDER,
};
use orakernel::elf_adapter::{
    elf_adapter_boot, elf_backend_kind, elf_fence_value, elf_pending_count,
    elf_presented_frames, elf_ready, elf_vulkan_error,
};
use orakernel::ntshim::{g_rd_u16, g_rd_u32, g_rd_u64, g_wr_u32, g_wr_u64, g_zero, guest_alloc};
use orakernel::own_wddm::{
    own_adapter_registered, ADAPTER_HANDLE, ADAPTER_LUID, IOCTL_D3DKMT_CLOSEADAPTER,
    IOCTL_D3DKMT_DESTROYCONTEXT, IOCTL_D3DKMT_DESTROYDEVICE,
    IOCTL_D3DKMT_OPENADAPTERFROMHDC, IOCTL_D3DKMT_OPENADAPTERFROMLUID,
    KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_UMDRIVERNAME,
};
use orakernel::sud::{dispatch, open_device_file, NtArgs};
use std::process::exit;

const NT_DEVICE_IO_CONTROL_FILE: u64 = 0x07;
const PRESENT_COLOR: u32 = 0xFF20_80E0;
const PRESENT_HWND: u64 = 0x1000_005c;

fn checked(fails: &mut Vec<String>, checks: &mut Vec<String>, id: &str, label: &str, ok: bool) {
    if ok {
        checks.push(format!("{}: {}", id, label));
    } else {
        fails.push(format!("{}: {}", id, label));
    }
}

/// One D3DKMT IOCTL through the dispatcher (NtDeviceIoControlFile).
/// `buf` is a guest buffer used for both input and output
/// (METHOD_BUFFERED). Returns (ntstatus, iosb_status, iosb_information).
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

/// Read a NUL-terminated UTF-16LE string out of guest memory.
fn read_wstr(addr: u64) -> String {
    let mut units = Vec::new();
    for i in 0..260 {
        let u = g_rd_u16(addr + (i as u64) * 2);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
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
            "elf-adapter-test: {} failed, {} passed",
            fails.len(),
            checks.len()
        );
        exit(1);
    }
    println!("elf-adapter-test: all {} checks passed", checks.len());
    exit(0);
}

fn run(fails: &mut Vec<String>, checks: &mut Vec<String>) {
    // E1: boot through the nanokrnl path.
    let kind = match elf_adapter_boot() {
        Ok(k) => k,
        Err(s) => {
            checked(fails, checks, "E1", &format!("elf_adapter_boot -> {:#x}", s), false);
            return;
        }
    };
    checked(fails, checks, "E1", &format!("elf_adapter_boot ok (backend: {:?})", kind), true);
    checked(fails, checks, "E1", "elf ready", elf_ready());
    checked(
        fails,
        checks,
        "E1",
        &format!("backend kind reported: {:?}", elf_backend_kind()),
        elf_backend_kind() == Some(kind),
    );
    checked(
        fails,
        checks,
        "E1",
        &format!("adapter registered: {}", own_adapter_registered()),
        own_adapter_registered(),
    );
    // In this container there is no Vulkan device: the backend must
    // be software, with an honest reason recorded. On a box with a
    // Vulkan ICD this check is the wrong one — the kind is reported
    // above, and the test asserts only that a fallback reason exists
    // when the backend is software.
    let reason = elf_vulkan_error();
    match kind {
        dxgkrnl_elf::BackendKind::Software => checked(
            fails,
            checks,
            "E1",
            &format!("software fallback reason: {:?}", reason),
            reason.as_ref().map(|r| !r.is_empty()).unwrap_or(false),
        ),
        dxgkrnl_elf::BackendKind::Vulkan => checked(
            fails,
            checks,
            "E1",
            "Vulkan backend active, no fallback reason",
            reason.is_none(),
        ),
    }
    // E1b: boot is idempotent.
    match elf_adapter_boot() {
        Ok(k2) => checked(fails, checks, "E1", "second boot ok (idempotent)", k2 == kind),
        Err(s) => checked(fails, checks, "E1", &format!("second boot -> {:#x}", s), false),
    }

    // E2: open \Device\DxgKrnl through the dispatcher.
    let handle = match open_device_file("\\Device\\DxgKrnl") {
        Ok(h) => {
            checked(fails, checks, "E2", &format!("open \\Device\\DxgKrnl (handle {})", h), true);
            h
        }
        Err(st) => {
            checked(fails, checks, "E2", &format!("open \\Device\\DxgKrnl -> {:#x}", st), false);
            return;
        }
    };

    // E3: adapter surface via IOCTL.
    let buf = guest_alloc(392);
    g_zero(buf, 392);
    let (st3, _, _) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    checked(fails, checks, "E3", &format!("ENUMADAPTERS -> {:#x}", st3), st3 == 0);
    let n = g_rd_u32(buf);
    checked(fails, checks, "E3", &format!("NumAdapters = {}", n), n == 1);
    checked(fails, checks, "E3", "hAdapter == 1", g_rd_u32(buf + 8) == ADAPTER_HANDLE);
    checked(fails, checks, "E3", "LUID matches", g_rd_u64(buf + 16) == ADAPTER_LUID);
    checked(fails, checks, "E3", "NumOfSources == 1", g_rd_u32(buf + 24) == 1);
    if st3 != 0 || n != 1 {
        return;
    }

    let buf2 = guest_alloc(16);
    g_zero(buf2, 16);
    g_wr_u64(buf2 + 8, ADAPTER_LUID);
    let (st3b, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, buf2, 16);
    checked(fails, checks, "E3", &format!("OPENADAPTERFROMLUID -> {:#x}", st3b), st3b == 0);
    checked(fails, checks, "E3", "opened hAdapter == 1", g_rd_u32(buf2) == ADAPTER_HANDLE);

    let hbuf = guest_alloc(32);
    g_zero(hbuf, 32);
    g_wr_u64(hbuf, 0x1000);
    let (st3c, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMHDC, hbuf, 32);
    checked(fails, checks, "E3", &format!("OPENADAPTERFROMHDC -> {:#x}", st3c), st3c == 0);
    checked(fails, checks, "E3", "HDC hAdapter == 1", g_rd_u32(hbuf + 8) == ADAPTER_HANDLE);
    checked(fails, checks, "E3", "HDC LUID matches", g_rd_u64(hbuf + 16) == ADAPTER_LUID);
    checked(fails, checks, "E3", "HDC VidPnSourceId == 0", g_rd_u32(hbuf + 24) == 0);

    // QUERYADAPTERINFO UMDRIVERNAME (type 1): our D3D11 UMD name.
    let name_out = guest_alloc(524);
    g_zero(name_out, 524);
    g_wr_u32(name_out, 2); // KMTUMDVERSION_DX11
    let qbuf = guest_alloc(32);
    g_zero(qbuf, 32);
    g_wr_u32(qbuf, ADAPTER_HANDLE);
    g_wr_u32(qbuf + 8, KMTQAITYPE_UMDRIVERNAME);
    g_wr_u64(qbuf + 16, name_out);
    g_wr_u32(qbuf + 24, 524);
    let (st3d, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf, 32);
    checked(fails, checks, "E3", &format!("QUERYADAPTERINFO UMDRIVERNAME -> {:#x}", st3d), st3d == 0);
    let umd_name = read_wstr(name_out + 4);
    checked(fails, checks, "E3", &format!("UMD filename = {}", umd_name), umd_name == "rustytreed3d11.dll");

    // QUERYADAPTERINFO ADAPTERREGISTRYINFO (type 8): the GTX 1060 strings.
    let reg_out = guest_alloc(2080);
    g_zero(reg_out, 2080);
    let qbuf2 = guest_alloc(32);
    g_zero(qbuf2, 32);
    g_wr_u32(qbuf2, ADAPTER_HANDLE);
    g_wr_u32(qbuf2 + 8, KMTQAITYPE_ADAPTERREGISTRYINFO);
    g_wr_u64(qbuf2 + 16, reg_out);
    g_wr_u32(qbuf2 + 24, 2080);
    let (st3e, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf2, 32);
    checked(fails, checks, "E3", &format!("QUERYADAPTERINFO ADAPTERREGISTRYINFO -> {:#x}", st3e), st3e == 0);
    let adapter_str = read_wstr(reg_out);
    checked(
        fails,
        checks,
        "E3",
        &format!("adapter string = {}", adapter_str),
        adapter_str == "NVIDIA GeForce GTX 1060 3GB",
    );

    // E4: device / context / allocation via IOCTL.
    let dbuf = guest_alloc(64);
    g_zero(dbuf, 64);
    g_wr_u32(dbuf, ADAPTER_HANDLE);
    let (st4, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, dbuf, 64);
    checked(fails, checks, "E4", &format!("CREATEDEVICE -> {:#x}", st4), st4 == 0);
    let h_device = g_rd_u32(dbuf + 12);
    checked(fails, checks, "E4", &format!("hDevice = {}", h_device), h_device != 0);
    if st4 != 0 || h_device == 0 {
        return;
    }

    let cbuf = guest_alloc(96);
    g_zero(cbuf, 96);
    g_wr_u32(cbuf, h_device);
    let (st4b, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATECONTEXT, cbuf, 96);
    checked(fails, checks, "E4", &format!("CREATECONTEXT -> {:#x}", st4b), st4b == 0);
    let h_context = g_rd_u32(cbuf + 32);
    checked(fails, checks, "E4", &format!("hContext = {}", h_context), h_context != 0);
    let dma_buf = g_rd_u64(cbuf + 40);
    let dma_size = g_rd_u32(cbuf + 48);
    checked(
        fails,
        checks,
        "E4",
        &format!("DMA buffer = {:#x} size {}", dma_buf, dma_size),
        dma_buf != 0 && dma_size > 0,
    );
    if st4b != 0 || h_context == 0 {
        return;
    }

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
    let (st4c, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEALLOCATION, abuf, 72);
    checked(fails, checks, "E4", &format!("CREATEALLOCATION -> {:#x}", st4c), st4c == 0);
    let h_alloc = g_rd_u32(alloc_info);
    checked(fails, checks, "E4", &format!("hAllocation = {}", h_alloc), h_alloc != 0);

    // E5: RENDER + PRESENT through the dispatcher, verified by the elf.
    let cmd = dma_buf;
    g_wr_u32(cmd, 0xE0E0E0E0);
    let rbuf = guest_alloc(384);
    g_zero(rbuf, 384);
    g_wr_u32(rbuf, h_context);
    g_wr_u32(rbuf + 8, 4);
    g_wr_u64(rbuf + 12, dma_buf);
    let (st5, _, _) = ioctl(handle, IOCTL_D3DKMT_RENDER, rbuf, 384);
    checked(fails, checks, "E5", &format!("RENDER -> {:#x}", st5), st5 == 0);

    let pbuf = guest_alloc(448);
    g_zero(pbuf, 448);
    g_wr_u32(pbuf, h_context);
    g_wr_u64(pbuf + 8, PRESENT_HWND);
    g_wr_u32(pbuf + 20, h_alloc);
    g_wr_u32(pbuf + 28, PRESENT_COLOR);
    let (st5b, _, _) = ioctl(handle, IOCTL_D3DKMT_PRESENT, pbuf, 448);
    checked(fails, checks, "E5", &format!("PRESENT -> {:#x}", st5b), st5b == 0);

    // The elf is the proof: one frame, exact pixels, fence advanced,
    // loop drained.
    let frames = elf_presented_frames();
    checked(fails, checks, "E5", &format!("elf recorded {} frame(s)", frames.len()), frames.len() == 1);
    if frames.len() == 1 {
        let f = &frames[0];
        checked(fails, checks, "E5", &format!("frame hwnd = {:#x}", f.hwnd), f.hwnd == PRESENT_HWND);
        checked(fails, checks, "E5", &format!("frame {}x{}", f.width, f.height), f.width == 1 && f.height == 1);
        // 0xFF2080E0 (AARRGGBB) -> BGRA bytes [0xE0, 0x80, 0x20, 0xFF].
        let want: [u8; 4] = [0xE0, 0x80, 0x20, 0xFF];
        checked(
            fails,
            checks,
            "E5",
            &format!("frame BGRA = {:02X?} (want {:02X?})", f.pixels, want),
            f.pixels.len() == 4 && f.pixels[..] == want[..],
        );
    }
    let fence = elf_fence_value();
    checked(fails, checks, "E5", &format!("elf fence value = {}", fence), fence >= 2);
    checked(
        fails,
        checks,
        "E5",
        &format!("elf pending packets = {}", elf_pending_count()),
        elf_pending_count() == 0,
    );

    // E6: the miniport state still agrees — the elf is behind the
    // adapter, not instead of it.
    let mst = miniport_state();
    checked(fails, checks, "E6", &format!("submit_count = {}", mst.submit_count), mst.submit_count >= 1);
    checked(fails, checks, "E6", &format!("present_count = {}", mst.present_count), mst.present_count >= 1);
    checked(
        fails,
        checks,
        "E6",
        &format!("last_present_color = {:#x}", mst.last_present_color),
        mst.last_present_color == PRESENT_COLOR,
    );

    // Cleanup: destroy context/device, close adapter.
    let dctx = guest_alloc(96);
    g_zero(dctx, 96);
    g_wr_u32(dctx, h_context);
    let (st6, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYCONTEXT, dctx, 96);
    checked(fails, checks, "E6", &format!("DESTROYCONTEXT -> {:#x}", st6), st6 == 0);
    let ddev = guest_alloc(64);
    g_zero(ddev, 64);
    g_wr_u32(ddev, h_device);
    let (st6b, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYDEVICE, ddev, 64);
    checked(fails, checks, "E6", &format!("DESTROYDEVICE -> {:#x}", st6b), st6b == 0);
    let cbuf2 = guest_alloc(16);
    g_zero(cbuf2, 16);
    g_wr_u32(cbuf2, ADAPTER_HANDLE);
    let (st6c, _, _) = ioctl(handle, IOCTL_D3DKMT_CLOSEADAPTER, cbuf2, 16);
    checked(fails, checks, "E6", &format!("CLOSEADAPTER -> {:#x}", st6c), st6c == 0);
}
