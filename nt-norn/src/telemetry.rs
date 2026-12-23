//! Real pod telemetry for the Norn brain, lifted from the Google
//! AI Mode MORE-round telemetry.rs design (PodHealthSnapshot:
//! vsock/kvm existence, shared-frame sequence -> FPS, nt-viewer
//! process count), with its hardcoded RAM stub replaced by real
//! /proc measurements. Own Rust, std only. Summary of the received
//! design: google-more-code/telemetry.txt. No jealous Clippy.
//!
//! Frame sequence layout is explicit, never guessed: the Google
//! copy box put the u64 sequence at bytes 8..16; this repo's
//! pod-weave SharedFrameHeader puts it at bytes 4..12 as a seqlock
//! (even = complete frame, step 2). Both are supported as named
//! layouts so a reader can never silently misread the other.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::Telemetry;

pub const FRAME_MAGIC: u32 = 0x4E54_4642; // "NTFB"

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameLayout {
    /// Google MORE copy box: magic 0..4, sequence u64 at 8..16,
    /// sequence increments by 1 per frame.
    GoogleMore,
    /// pod-weave SharedFrameHeader: magic 0..4, sequence u64 at
    /// 4..12, seqlock (odd = writer mid-frame), step 2 per frame.
    PodWeave,
}

impl FrameLayout {
    fn seq_range(self) -> (usize, usize) {
        match self {
            FrameLayout::GoogleMore => (8, 16),
            FrameLayout::PodWeave => (4, 12),
        }
    }
    fn frame_step(self) -> u64 {
        match self {
            FrameLayout::GoogleMore => 1,
            FrameLayout::PodWeave => 2,
        }
    }
}

/// Read and validate the frame sequence from a shared frame file
/// (ivshmem/memfd/tmpfs). Bad magic, truncation, or a pod-weave
/// writer-mid-frame odd sequence is an honest error, never a guess.
pub fn read_frame_sequence(path: &Path, layout: FrameLayout) -> io::Result<u64> {
    let mut f = fs::File::open(path)?;
    let mut buf = [0u8; 16];
    f.read_exact(&mut buf)?;
    let magic = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    if magic != FRAME_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("bad frame magic {magic:#010x}, want {FRAME_MAGIC:#010x}"),
        ));
    }
    let (lo, hi) = layout.seq_range();
    let seq = u64::from_le_bytes(buf[lo..hi].try_into().unwrap());
    if layout == FrameLayout::PodWeave && seq % 2 == 1 {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            format!("writer mid-frame, odd seqlock sequence {seq}"),
        ));
    }
    Ok(seq)
}

/// Parse MemAvailable (MiB) from /proc/meminfo text.
pub fn parse_mem_available_mb(meminfo: &str) -> Option<u32> {
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some((kb / 1024) as u32);
        }
    }
    None
}

/// Parse VmRSS (MiB) from /proc/<pid>/status text.
pub fn parse_vmrss_mb(status: &str) -> Option<u32> {
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some((kb / 1024) as u32);
        }
    }
    None
}

fn proc_name(proc_root: &Path, pid: &str) -> String {
    // comm is the short name; cmdline catches renamed/long binaries.
    let comm = fs::read_to_string(proc_root.join(pid).join("comm"))
        .unwrap_or_default()
        .trim()
        .to_string();
    if !comm.is_empty() {
        return comm;
    }
    fs::read(proc_root.join(pid).join("cmdline"))
        .map(|b| {
            String::from_utf8_lossy(&b)
                .split('\0')
                .next()
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default()
}

fn numeric_pids(proc_root: &Path) -> Vec<String> {
    let mut pids = Vec::new();
    if let Ok(entries) = fs::read_dir(proc_root) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
                pids.push(name);
            }
        }
    }
    pids
}

/// Sum VmRSS (MiB) of QEMU processes under proc_root. None when no
/// QEMU process is running -- honest absence, no hardcoded figure.
pub fn qemu_rss_mb(proc_root: &Path) -> Option<u32> {
    let mut total: Option<u64> = None;
    for pid in numeric_pids(proc_root) {
        if proc_name(proc_root, &pid).contains("qemu") {
            if let Ok(status) = fs::read_to_string(proc_root.join(&pid).join("status")) {
                if let Some(mb) = parse_vmrss_mb(&status) {
                    total = Some(total.unwrap_or(0) + mb as u64);
                }
            }
        }
    }
    total.map(|mb| mb.min(u32::MAX as u64) as u32)
}

/// Count nt-viewer / ntview processes under proc_root.
pub fn nt_viewer_count(proc_root: &Path) -> u32 {
    numeric_pids(proc_root)
        .iter()
        .filter(|pid| {
            let name = proc_name(proc_root, pid);
            name.contains("nt-viewer") || name.contains("ntview")
        })
        .count() as u32
}

/// One real snapshot of pod health. None fields mean "not present /
/// not measurable", never a simulated stand-in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PodHealthSnapshot {
    pub vsock_exists: bool,
    pub kvm_exists: bool,
    pub frame_sequence: Option<u64>,
    /// Frames per second from sequence delta since previous sample.
    /// 0.0 on the first sample (no delta yet).
    pub fps: f32,
    pub nt_viewer_count: u32,
    /// Real QEMU RSS from /proc, MiB. None = no QEMU running.
    pub guest_rss_mb: Option<u32>,
    /// Host MemAvailable from /proc/meminfo, MiB.
    pub mem_available_mb: Option<u32>,
}

impl PodHealthSnapshot {
    /// Fold into brain Telemetry; latency/HWND/dropped are measured
    /// elsewhere (vsock probe / guest agent) and passed in.
    pub fn to_telemetry(&self, vsock_latency_us: u32, hwnd_count: u32, dropped_frames: u32) -> Telemetry {
        Telemetry {
            fps: self.fps,
            vsock_latency_us,
            hwnd_count,
            guest_rss_mb: self.guest_rss_mb.unwrap_or(0),
            dropped_frames,
        }
    }
}

/// Stateful sampler: remembers the previous sequence + time so FPS
/// is a real delta. Paths are injectable for tests.
pub struct TelemetrySampler {
    pub fb_path: PathBuf,
    pub layout: FrameLayout,
    pub vsock_path: PathBuf,
    pub kvm_path: PathBuf,
    pub proc_root: PathBuf,
    prev_seq: Option<u64>,
    prev_ms: Option<u64>,
    start: Instant,
}

impl Default for TelemetrySampler {
    fn default() -> Self {
        TelemetrySampler::new("/dev/shm/nt-pod-fb", FrameLayout::PodWeave)
    }
}

impl TelemetrySampler {
    pub fn new(fb_path: impl Into<PathBuf>, layout: FrameLayout) -> Self {
        TelemetrySampler {
            fb_path: fb_path.into(),
            layout,
            vsock_path: PathBuf::from("/dev/vsock"),
            kvm_path: PathBuf::from("/dev/kvm"),
            proc_root: PathBuf::from("/proc"),
            prev_seq: None,
            prev_ms: None,
            start: Instant::now(),
        }
    }

    /// Sample now (monotonic clock).
    pub fn sample(&mut self) -> PodHealthSnapshot {
        let ms = self.start.elapsed().as_millis() as u64;
        self.sample_at_ms(ms)
    }

    /// Sample at an explicit monotonic millisecond mark (tests).
    pub fn sample_at_ms(&mut self, now_ms: u64) -> PodHealthSnapshot {
        let frame_sequence = read_frame_sequence(&self.fb_path, self.layout).ok();
        let fps = match (self.prev_seq, self.prev_ms, frame_sequence) {
            (Some(prev), Some(prev_ms), Some(seq)) if now_ms > prev_ms => {
                let frames = seq.wrapping_sub(prev) / self.layout.frame_step();
                frames as f32 * 1000.0 / (now_ms - prev_ms) as f32
            }
            _ => 0.0,
        };
        if frame_sequence.is_some() {
            self.prev_seq = frame_sequence;
            self.prev_ms = Some(now_ms);
        }
        let mem_available_mb = fs::read_to_string(self.proc_root.join("meminfo"))
            .ok()
            .and_then(|t| parse_mem_available_mb(&t));
        PodHealthSnapshot {
            vsock_exists: self.vsock_path.exists(),
            kvm_exists: self.kvm_path.exists(),
            frame_sequence,
            fps,
            nt_viewer_count: nt_viewer_count(&self.proc_root),
            guest_rss_mb: qemu_rss_mb(&self.proc_root),
            mem_available_mb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "nt-norn-telemetry-{}-{tag}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_fb(path: &Path, layout: FrameLayout, seq: u64) {
        let mut buf = [0u8; 64];
        buf[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        let (lo, hi) = layout.seq_range();
        buf[lo..hi].copy_from_slice(&seq.to_le_bytes());
        fs::write(path, buf).unwrap();
    }

    fn write_proc_fixture(root: &Path) {
        fs::write(
            root.join("meminfo"),
            "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\n",
        )
        .unwrap();
        // QEMU guest: 2048 MiB RSS. Viewer x2. Unrelated proc ignored.
        for (pid, comm, rss_kb) in [
            ("101", "qemu-system-x86", 2_097_152u64),
            ("102", "nt-viewer", 51_200),
            ("103", "ntview-wl", 51_200),
            ("104", "bash", 10_240),
        ] {
            let d = root.join(pid);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
            fs::write(d.join("status"), format!("Name:\t{comm}\nVmRSS:\t{rss_kb} kB\n")).unwrap();
        }
    }

    #[test]
    fn google_layout_seq_bytes_8_to_16_and_fps_delta() {
        let dir = temp_dir("google");
        let fb = dir.join("nt-pod-fb");
        write_fb(&fb, FrameLayout::GoogleMore, 100);
        assert_eq!(read_frame_sequence(&fb, FrameLayout::GoogleMore).unwrap(), 100);

        let mut s = TelemetrySampler::new(&fb, FrameLayout::GoogleMore);
        s.proc_root = dir.clone();
        write_proc_fixture(&dir);
        let first = s.sample_at_ms(1_000);
        assert_eq!(first.frame_sequence, Some(100));
        assert_eq!(first.fps, 0.0, "first sample has no delta");

        write_fb(&fb, FrameLayout::GoogleMore, 160); // +60 frames
        let second = s.sample_at_ms(2_000); // over 1s
        assert_eq!(second.frame_sequence, Some(160));
        assert!((second.fps - 60.0).abs() < 0.01, "fps={}", second.fps);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pod_weave_layout_seqlock_and_step_two() {
        let dir = temp_dir("podweave");
        let fb = dir.join("nt-pod-fb");
        write_fb(&fb, FrameLayout::PodWeave, 200);
        assert_eq!(read_frame_sequence(&fb, FrameLayout::PodWeave).unwrap(), 200);
        // Odd = writer mid-frame, rejected honestly.
        write_fb(&fb, FrameLayout::PodWeave, 201);
        assert!(read_frame_sequence(&fb, FrameLayout::PodWeave).is_err());

        write_fb(&fb, FrameLayout::PodWeave, 200);
        let mut s = TelemetrySampler::new(&fb, FrameLayout::PodWeave);
        s.proc_root = dir.clone();
        s.sample_at_ms(0);
        write_fb(&fb, FrameLayout::PodWeave, 320); // +120 seq = 60 frames
        let snap = s.sample_at_ms(1_000);
        assert!((snap.fps - 60.0).abs() < 0.01, "fps={}", snap.fps);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bad_magic_and_missing_fb_are_none_not_guessed() {
        let dir = temp_dir("bad");
        let fb = dir.join("nt-pod-fb");
        fs::write(&fb, [0u8; 64]).unwrap();
        assert!(read_frame_sequence(&fb, FrameLayout::GoogleMore).is_err());
        let mut s = TelemetrySampler::new(dir.join("does-not-exist"), FrameLayout::GoogleMore);
        s.proc_root = dir.clone();
        let snap = s.sample_at_ms(0);
        assert_eq!(snap.frame_sequence, None);
        assert_eq!(snap.fps, 0.0);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn real_proc_rss_meminfo_and_viewer_count_no_hardcoded_ram() {
        let dir = temp_dir("proc");
        write_proc_fixture(&dir);
        assert_eq!(qemu_rss_mb(&dir), Some(2048));
        assert_eq!(nt_viewer_count(&dir), 2);
        assert_eq!(
            parse_mem_available_mb(&fs::read_to_string(dir.join("meminfo")).unwrap()),
            Some(8000)
        );
        // No QEMU in an empty proc root -> None, never 1650.
        let empty = temp_dir("empty");
        assert_eq!(qemu_rss_mb(&empty), None);
        assert_eq!(nt_viewer_count(&empty), 0);

        let mut s = TelemetrySampler::new(dir.join("no-fb"), FrameLayout::PodWeave);
        s.proc_root = dir.clone();
        s.vsock_path = dir.join("vsock");
        s.kvm_path = dir.join("kvm");
        fs::write(dir.join("kvm"), b"").unwrap();
        let snap = s.sample_at_ms(0);
        assert!(!snap.vsock_exists);
        assert!(snap.kvm_exists);
        assert_eq!(snap.guest_rss_mb, Some(2048));
        assert_eq!(snap.mem_available_mb, Some(8000));
        assert_eq!(snap.nt_viewer_count, 2);
        let t = snap.to_telemetry(800, 3, 0);
        assert_eq!(t.guest_rss_mb, 2048);
        fs::remove_dir_all(&dir).ok();
        fs::remove_dir_all(&empty).ok();
    }

    #[test]
    fn sequence_wraparound_fps() {
        let dir = temp_dir("wrap");
        let fb = dir.join("nt-pod-fb");
        write_fb(&fb, FrameLayout::GoogleMore, u64::MAX - 29);
        let mut s = TelemetrySampler::new(&fb, FrameLayout::GoogleMore);
        s.proc_root = dir.clone();
        s.sample_at_ms(0);
        write_fb(&fb, FrameLayout::GoogleMore, 30); // +60 across wrap
        let snap = s.sample_at_ms(1_000);
        assert!((snap.fps - 60.0).abs() < 0.01, "fps={}", snap.fps);
        fs::remove_dir_all(&dir).ok();
    }
}
