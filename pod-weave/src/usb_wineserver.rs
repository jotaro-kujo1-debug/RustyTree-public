//! USB pod-as-wineserver seat, woven from Google MORE rounds +
//! existing pod-weave protocol. Shape (Mikal 2026-12-21): kernel
//! seat lives in a pod on a USB/root; DLLs/shell stay outside and
//! ask the seat. Seat owns wineserver-like authority only:
//! HWND/handle allocation, window list, clipboard, App-V mount
//! set, UE-V profile sync state, input queue. It does NOT launch
//! processes, boot a guest, or fake DXGI/win32k: LaunchProcess
//! records a seat window request (membrane), guest image absence
//! is reported by the proof binary. No RAIL, anti-cheat blocked.

use crate::{PodHandler, PodRequest, PodResponse, WindowInfo};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const MANIFEST_NAME: &str = "rustytree-usb-kernel.toml";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UsbManifest {
    pub kernel_seat: String,
    pub transport: String,
    pub vsock_cid: u32,
    pub vsock_port: u32,
    pub frame: String,
    pub profile: String,
    pub rail: bool,
    pub anti_cheat_blocked: bool,
}
impl Default for UsbManifest {
    fn default() -> Self {
        Self { kernel_seat: "wineserver".into(), transport: "vsock".into(),
            vsock_cid: 3, vsock_port: 5000, frame: "ivshmem".into(),
            profile: "Mikal Walton".into(), rail: false, anti_cheat_blocked: true }
    }
}
impl UsbManifest {
    pub fn render(&self) -> String {
        format!("kernel_seat={}\ntransport={}\nvsock_cid={}\nvsock_port={}\nframe={}\nprofile={}\nrail={}\nanti_cheat={}\n",
            self.kernel_seat, self.transport, self.vsock_cid, self.vsock_port,
            self.frame, self.profile, if self.rail {"on"} else {"off"},
            if self.anti_cheat_blocked {"blocked"} else {"allowed"})
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut m = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            let (k, v) = line.split_once('=').ok_or_else(|| format!("bad manifest line: {line}"))?;
            match (k.trim(), v.trim()) {
                ("kernel_seat", v) => m.kernel_seat = v.into(),
                ("transport", v) => m.transport = v.into(),
                ("vsock_cid", v) => m.vsock_cid = v.parse().map_err(|_| "bad vsock_cid")?,
                ("vsock_port", v) => m.vsock_port = v.parse().map_err(|_| "bad vsock_port")?,
                ("frame", v) => m.frame = v.into(),
                ("profile", v) => m.profile = v.into(),
                ("rail", "off") => m.rail = false,
                ("rail", "on") => m.rail = true,
                ("anti_cheat", "blocked") => m.anti_cheat_blocked = true,
                ("anti_cheat", "allowed") => m.anti_cheat_blocked = false,
                (k, _) => return Err(format!("unknown manifest key: {k}")),
            }
        }
        m.validate()?;
        Ok(m)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.kernel_seat != "wineserver" { return Err("kernel_seat must be wineserver".into()); }
        if self.transport != "vsock" && self.transport != "unix" { return Err("transport must be vsock or unix".into()); }
        if self.vsock_cid < 3 { return Err("vsock_cid must be >=3 (guest)".into()); }
        if self.frame != "ivshmem" && self.frame != "memfd" { return Err("frame must be ivshmem or memfd".into()); }
        if self.profile.trim().is_empty() { return Err("profile must be preserved, not fresh-user".into()); }
        if self.rail { return Err("RAIL refused: pod is kernel seat only".into()); }
        if !self.anti_cheat_blocked { return Err("anti-cheat kernel drivers must stay blocked".into()); }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct UsbRoot { pub root: PathBuf, pub manifest: UsbManifest }
impl UsbRoot {
    /// Candidate roots in Google storage order, then RTDATA shape.
    pub fn candidates(user: &str) -> Vec<PathBuf> {
        vec![PathBuf::from(format!("/media/{user}/WIN_USB")),
             PathBuf::from(format!("/run/media/{user}/WIN_USB")),
             PathBuf::from("/mnt/data"), PathBuf::from("/mnt/usb")]
    }
    pub fn discover(user: &str) -> Option<PathBuf> {
        Self::candidates(user).into_iter().find(|p| p.join(MANIFEST_NAME).is_file())
    }
    pub fn init(root: &Path, manifest: UsbManifest) -> std::io::Result<Self> {
        manifest.validate().map_err(std::io::Error::other)?;
        for d in ["pod", "profile", "state", "frame"] { std::fs::create_dir_all(root.join(d))?; }
        let mp = root.join(MANIFEST_NAME);
        if !mp.exists() { std::fs::write(&mp, manifest.render())?; }
        let parsed = UsbManifest::parse(&std::fs::read_to_string(&mp)?).map_err(std::io::Error::other)?;
        Ok(Self { root: root.to_path_buf(), manifest: parsed })
    }
    pub fn state_path(&self) -> PathBuf { self.root.join("state/wineserver-seat.txt") }
    pub fn frame_path(&self) -> PathBuf { self.root.join("frame/nt-pod-fb") }
    pub fn guest_image(&self) -> Option<PathBuf> {
        ["pod/kernel-pod.img", "pod/usb_desktop.img", "rustytree-usb.img"]
            .iter().map(|p| self.root.join(p)).find(|p| p.is_file())
    }
    /// QEMU launch plan for the kernel pod off this USB root.
    /// Plan only: caller runs it; no RAIL/hostfwd/non-loopback.
    pub fn qemu_args(&self, image: &Path) -> Vec<String> {
        vec!["-m".into(), "2048".into(), "-smp".into(), "2".into(),
            "-drive".into(), format!("file={},format=raw,if=virtio", image.display()),
            "-object".into(), format!("memory-backend-file,id=ntfb,mem-path={},size=16M,share=on", self.frame_path().display()),
            "-device".into(), "ivshmem-plain,memdev=ntfb".into(),
            "-device".into(), format!("vhost-vsock-pci,guest-cid={}", self.manifest.vsock_cid),
            "-netdev".into(), "user,id=net0,restrict=on".into(),
            "-device".into(), "virtio-net-pci,netdev=net0".into(),
            "-display".into(), "none".into()]
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in bytes { h ^= *b as u64; h = h.wrapping_mul(0x100000001b3); }
    h
}

#[derive(Clone, Debug, Default)]
pub struct WineServerSeat {
    pub profile: String,
    pub next_hwnd: u64,
    pub windows: Vec<WindowInfo>,
    pub clipboard: String,
    pub mounted_appv: BTreeSet<String>,
    pub uev_synced: bool,
    pub input_queue: Vec<(u64, u32, u64, u64)>,
    pub shutdown: bool,
}
impl WineServerSeat {
    pub fn new(profile: &str) -> Self {
        Self { profile: profile.into(), next_hwnd: 0x20000, ..Default::default() }
    }
    fn err(&self, m: &str) -> PodResponse { PodResponse::Error { message: m.into() } }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut body = format!("profile={}\nnext_hwnd={}\nclipboard={}\nuev_synced={}\n",
            self.profile, self.next_hwnd, self.clipboard.replace('\n', "\\n"), self.uev_synced);
        for w in &self.windows {
            body += &format!("window={},{},{},{},{},{}\n", w.hwnd, w.x, w.y, w.width, w.height, w.title.replace(',', "\\c"));
        }
        for a in &self.mounted_appv { body += &format!("appv={a}\n"); }
        let text = format!("RTWS1\nchecksum={:016x}\n{body}", fnv1a(body.as_bytes()));
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let mut lines = text.lines();
        if lines.next() != Some("RTWS1") { return Err(std::io::Error::other("bad seat magic")); }
        let sum = lines.next().and_then(|l| l.strip_prefix("checksum="))
            .ok_or_else(|| std::io::Error::other("missing checksum"))?;
        let body: Vec<&str> = lines.collect();
        let body_text = body.join("\n") + "\n";
        if format!("{:016x}", fnv1a(body_text.as_bytes())) != sum {
            return Err(std::io::Error::other("seat checksum mismatch"));
        }
        let mut seat = Self::default();
        for line in body {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "profile" => seat.profile = v.into(),
                "next_hwnd" => seat.next_hwnd = v.parse().unwrap_or(0x20000),
                "clipboard" => seat.clipboard = v.replace("\\n", "\n"),
                "uev_synced" => seat.uev_synced = v == "true",
                "appv" => { seat.mounted_appv.insert(v.into()); }
                "window" => {
                    let p: Vec<&str> = v.splitn(6, ',').collect();
                    if p.len() == 6 {
                        seat.windows.push(WindowInfo {
                            hwnd: p[0].parse().unwrap_or(0), x: p[1].parse().unwrap_or(0),
                            y: p[2].parse().unwrap_or(0), width: p[3].parse().unwrap_or(0),
                            height: p[4].parse().unwrap_or(0), title: p[5].replace("\\c", ",") });
                    }
                }
                _ => return Err(std::io::Error::other(format!("unknown seat field {k}"))),
            }
        }
        Ok(seat)
    }
}
impl PodHandler for WineServerSeat {
    fn handle(&mut self, req: &PodRequest) -> PodResponse {
        if self.shutdown && *req != PodRequest::Ping { return self.err("seat shut down"); }
        match req {
            PodRequest::Ping => PodResponse::Pong,
            PodRequest::MountAppV { name } if !name.trim().is_empty() => {
                self.mounted_appv.insert(name.clone()); PodResponse::Ok }
            PodRequest::UnmountAppV { name } => {
                if self.mounted_appv.remove(name) { PodResponse::Ok } else { self.err("appv not mounted") } }
            PodRequest::SyncUevIn { profile } | PodRequest::SyncUevOut { profile } => {
                if profile == &self.profile { self.uev_synced = true; PodResponse::Ok }
                else { self.err("UE-V profile mismatch: preserved profile wins") } }
            PodRequest::LaunchProcess { exe, .. } => {
                if exe.trim().is_empty() { return self.err("empty exe"); }
                // Seat authority only: allocate HWND/window record.
                // No process is launched by this membrane handler.
                let hwnd = self.next_hwnd; self.next_hwnd += 2;
                self.windows.push(WindowInfo { hwnd, x: 16, y: 10, width: 640, height: 400, title: exe.clone() });
                PodResponse::Ok }
            PodRequest::GetWindows => PodResponse::Windows { windows: self.windows.clone() },
            PodRequest::GetClipboardText => PodResponse::ClipboardText { text: self.clipboard.clone() },
            PodRequest::SetClipboardText { text } => { self.clipboard = text.clone(); PodResponse::Ok }
            PodRequest::SendInput { hwnd, msg, wparam, lparam } => {
                if self.windows.iter().any(|w| w.hwnd == *hwnd) {
                    self.input_queue.push((*hwnd, *msg, *wparam, *lparam)); PodResponse::Ok
                } else { self.err("SendInput to unknown HWND") } }
            PodRequest::DropFiles { hwnd, paths } => {
                if paths.is_empty() { self.err("no drop paths") }
                else if self.windows.iter().any(|w| w.hwnd == *hwnd) { PodResponse::Ok }
                else { self.err("DropFiles to unknown HWND") } }
            PodRequest::Shutdown => { self.shutdown = true; PodResponse::Ok }
            _ => self.err("empty App-V name"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rt-usb-ws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p); p
    }
    #[test]
    fn manifest_rejects_rail_and_anticheat_allowed() {
        assert!(UsbManifest::parse("rail=on\n").is_err());
        assert!(UsbManifest::parse("anti_cheat=allowed\n").is_err());
        assert!(UsbManifest::parse("kernel_seat=desktop\n").is_err());
        let m = UsbManifest::parse(&UsbManifest::default().render()).unwrap();
        assert_eq!(m.profile, "Mikal Walton");
        assert_eq!((m.vsock_cid, m.vsock_port), (3, 5000));
    }
    #[test]
    fn usb_root_layout_and_qemu_plan_no_rail() {
        let root = tmp("layout");
        let usb = UsbRoot::init(&root, UsbManifest::default()).unwrap();
        for d in ["pod", "profile", "state", "frame"] { assert!(root.join(d).is_dir()); }
        assert!(usb.guest_image().is_none());
        let args = usb.qemu_args(Path::new("/media/mikal/WIN_USB/pod/kernel-pod.img")).join(" ");
        assert!(args.contains("ivshmem-plain") && args.contains("vhost-vsock-pci,guest-cid=3"));
        assert!(args.contains("restrict=on") && !args.contains("hostfwd") && !args.to_lowercase().contains("rail"));
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn seat_authority_windows_clipboard_appv_uev_input() {
        let mut s = WineServerSeat::new("Mikal Walton");
        assert_eq!(s.handle(&PodRequest::Ping), PodResponse::Pong);
        assert_eq!(s.handle(&PodRequest::MountAppV { name: "WordPad".into() }), PodResponse::Ok);
        assert_eq!(s.handle(&PodRequest::SyncUevOut { profile: "Fresh User".into() }),
            PodResponse::Error { message: "UE-V profile mismatch: preserved profile wins".into() });
        assert_eq!(s.handle(&PodRequest::SyncUevOut { profile: "Mikal Walton".into() }), PodResponse::Ok);
        assert_eq!(s.handle(&PodRequest::LaunchProcess { exe: "notepad.exe".into(), args: vec![] }), PodResponse::Ok);
        let PodResponse::Windows { windows } = s.handle(&PodRequest::GetWindows) else { panic!("windows") };
        assert_eq!(windows.len(), 1); assert_eq!(windows[0].hwnd, 0x20000);
        assert_eq!(s.handle(&PodRequest::SendInput { hwnd: 0x20000, msg: 0x201, wparam: 1, lparam: 2 }), PodResponse::Ok);
        assert!(matches!(s.handle(&PodRequest::SendInput { hwnd: 9, msg: 1, wparam: 0, lparam: 0 }), PodResponse::Error { .. }));
        s.handle(&PodRequest::SetClipboardText { text: "tree".into() });
        assert_eq!(s.handle(&PodRequest::GetClipboardText), PodResponse::ClipboardText { text: "tree".into() });
    }
    #[test]
    fn seat_state_persists_on_usb_root_checksummed() {
        let root = tmp("persist");
        let usb = UsbRoot::init(&root, UsbManifest::default()).unwrap();
        let mut s = WineServerSeat::new(&usb.manifest.profile);
        s.handle(&PodRequest::MountAppV { name: "WordPad".into() });
        s.handle(&PodRequest::LaunchProcess { exe: "explorer.exe".into(), args: vec![] });
        s.handle(&PodRequest::SetClipboardText { text: "olive".into() });
        s.save(&usb.state_path()).unwrap();
        let back = WineServerSeat::load(&usb.state_path()).unwrap();
        assert_eq!(back.windows.len(), 1);
        assert!(back.mounted_appv.contains("WordPad"));
        assert_eq!(back.clipboard, "olive");
        // Tamper rejected.
        let mut text = std::fs::read_to_string(usb.state_path()).unwrap();
        text.push_str("appv=Evil\n"); std::fs::write(usb.state_path(), text).unwrap();
        assert!(WineServerSeat::load(&usb.state_path()).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
