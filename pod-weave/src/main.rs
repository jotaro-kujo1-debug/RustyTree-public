//! Membrane proof: real frame buffer crop (pixel-checked, PPM
//! written for screenshot), real SCM_RIGHTS fd roundtrip, guest
//! protocol dispatch. Not PC, no guest, no RAIL.
use rustytree_pod_weave::fd_handoff::{recv_fd, send_fd};
use rustytree_pod_weave::*;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

fn usb_wineserver(root: &str) {
    use rustytree_pod_weave::usb_wineserver::*;
    let usb = UsbRoot::init(std::path::Path::new(root), UsbManifest::default()).unwrap();
    let mut seat = WineServerSeat::new(&usb.manifest.profile);
    for req in [
        PodRequest::Ping,
        PodRequest::MountAppV { name: "WordPad".into() },
        PodRequest::SyncUevOut { profile: usb.manifest.profile.clone() },
        PodRequest::LaunchProcess { exe: "notepad.exe".into(), args: vec![] },
        PodRequest::SetClipboardText { text: "olive".into() },
    ] {
        let (resp, _) = dispatch(&mut seat, &req.encode()).unwrap();
        assert!(!matches!(resp, PodResponse::Error { .. }), "{req:?} -> {resp:?}");
    }
    let hwnd = seat.windows[0].hwnd;
    let (resp, _) = dispatch(&mut seat, &PodRequest::SendInput {
        hwnd, msg: 0x0201, wparam: 1, lparam: 2 }.encode()).unwrap();
    assert_eq!(resp, PodResponse::Ok);
    // Frame file on USB root (ivshmem backing shape).
    let px = vec![0u8; 96 * 64 * 4];
    let mut frame = vec![0u8; FRAME_HEADER_LEN + px.len()];
    write_frame(&mut frame, 200, 96, 64, PixelFormat::Xrgb8888, &px).unwrap();
    std::fs::write(usb.frame_path(), &frame).unwrap();
    assert_eq!(FrameHeader::decode(&std::fs::read(usb.frame_path()).unwrap()).unwrap().sequence, 200);
    seat.save(&usb.state_path()).unwrap();
    let back = WineServerSeat::load(&usb.state_path()).unwrap();
    assert_eq!(back.windows.len(), 1);
    assert!(back.mounted_appv.contains("WordPad") && back.uev_synced);
    let blocker = match usb.guest_image() {
        Some(p) => format!("guest_image={}", p.display()),
        None => "BLOCKER guest kernel-pod image absent on USB root (pod/kernel-pod.img); seat+frame+state proven membrane, guest boot not proven".into(),
    };
    println!("USB-POD-WINESERVER: PASS (membrane) root={} profile={} hwnd={:#x} windows={} appv={:?} clipboard={} frame_seq=200 rail=off anti_cheat=blocked {}",
        usb.root.display(), back.profile, hwnd, back.windows.len(), back.mounted_appv, back.clipboard, blocker);
    println!("QEMU-PLAN: qemu-system-x86_64 {}", usb.qemu_args(
        &usb.root.join("pod/kernel-pod.img")).join(" "));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("usb-wineserver") {
        usb_wineserver(args.get(2).map(String::as_str).unwrap_or("/tmp/WIN_USB"));
        return;
    }
    // 96x64 desktop frame: black bg, olive taskbar bottom, white
    // window rect -- same shape as the one-root shell surface.
    let (w, h) = (96u32, 64u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    let mut set = |x: u32, y: u32, b: u8, g: u8, r: u8| {
        let o = ((y * w + x) * 4) as usize;
        px[o..o + 4].copy_from_slice(&[b, g, r, 255]);
    };
    for y in 0..h {
        for x in 0..w {
            if y >= h - 8 {
                set(x, y, 0, 128, 128); // olive-ish taskbar (BGRA)
            } else if (16..72).contains(&x) && (10..44).contains(&y) {
                set(x, y, 240, 240, 240); // window
            } else if (20..40).contains(&x) && (14..20).contains(&y) {
                set(x, y, 200, 60, 30); // title-ish block inside window
            }
        }
    }
    // Title block drawn after window fill order above is window-first;
    // repaint it so it is visible in the crop.
    for y in 14..20 {
        for x in 20..40 {
            set(x, y, 200, 60, 30);
        }
    }
    let mut frame = vec![0u8; FRAME_HEADER_LEN + px.len()];
    let hdr = write_frame(&mut frame, 100, w, h, PixelFormat::Xrgb8888, &px).unwrap();
    assert_eq!(FrameHeader::decode(&frame).unwrap(), hdr);

    // Crop the window rect, pixel-check corners, write PPM.
    let rect = CropRect { x: 16, y: 10, width: 56, height: 34 };
    let mut crop = vec![0u8; (rect.width * rect.height * 4) as usize];
    let copied = crop_frame(&frame, rect, &mut crop, (rect.width * 4) as usize).unwrap();
    assert_eq!(copied, (rect.width * rect.height) as usize);
    assert_eq!(&crop[0..4], &[240, 240, 240, 255]);
    let spec = WlShmSpec::new(rect.width, rect.height, PixelFormat::Xrgb8888).unwrap();
    assert_eq!(spec.stride, rect.width * 4);
    let ppm_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "pod-weave-crop.ppm".into());
    let mut ppm = format!("P6\n{} {}\n255\n", rect.width, rect.height).into_bytes();
    for p in crop.chunks_exact(4) {
        ppm.extend_from_slice(&[p[2], p[1], p[0]]); // BGRA -> RGB
    }
    std::fs::write(&ppm_path, &ppm).unwrap();
    println!(
        "FRAME: PASS (membrane) seq={} {}x{} crop={}x{} copied={} wl_shm_format={} ppm={}",
        hdr.sequence, w, h, rect.width, rect.height, copied, spec.wl_format(), ppm_path
    );

    // Real fd roundtrip: pass a temp file fd, write through it.
    let (a, b) = UnixStream::pair().unwrap();
    let path = std::env::temp_dir().join(format!("pod-weave-proof-{}", std::process::id()));
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"pod").unwrap();
    send_fd(&a, file.as_raw_fd(), b"nt-pod-fb").unwrap();
    let (owned, meta) = recv_fd(&b).unwrap();
    assert_eq!(meta, b"nt-pod-fb");
    let mut received = std::fs::File::from(owned);
    received.write_all(b"-weave").unwrap();
    drop(received);
    drop(file);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "pod-weave");
    let _ = std::fs::remove_file(&path);
    println!("FD-HANDOFF: PASS (membrane) SCM_RIGHTS roundtrip, shared offset verified");

    // Protocol dispatch: Ping answers, unwired stays honest error.
    let mut handler = NotWiredHandler;
    let (resp, _) = dispatch(&mut handler, &PodRequest::Ping.encode()).unwrap();
    assert_eq!(resp, PodResponse::Pong);
    let (resp, _) = dispatch(
        &mut handler,
        &PodRequest::LaunchProcess { exe: "notepad.exe".into(), args: vec![] }.encode(),
    )
    .unwrap();
    assert!(matches!(resp, PodResponse::Error { .. }));
    println!("PROTOCOL: PASS (membrane) Ping->Pong, LaunchProcess honest not-wired error");
}
