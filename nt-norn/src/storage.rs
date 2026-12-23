//! Brain + genome storage: one checksummed text file.
//!
//! Design lifted from the Google AI Mode "MORE" rounds relayed
//! 2026-12-21 (USB genome path /media/$USER/WIN_USB/... with
//! /tmp fallback). Own format, std only:
//!
//! ```text
//! RTNORN1
//! tick=<u64>
//! last_action=<name>
//! rng_state=<u64>
//! last_hwnd_count=<u32>
//! chemicals=<5 floats, comma separated>
//! dendrites=<n>
//! d <drive_idx> <action_idx> <susceptibility> <stw> <ltw>
//! genome_hex=<RTNG hex from genetics::Genome::export_hex>
//! checksum=<fnv1a64 hex over every preceding byte>
//! ```
//!
//! No Clippy fields exist in this format; a `clippy=` line (or
//! any unknown field) is rejected on load. Writes are atomic
//! (tmp file + rename in the same directory). Load is strict:
//! bad magic, bad checksum, truncation, or out-of-range values
//! are errors, never a half-restored brain.

use crate::genetics::Genome;
use crate::{Action, Brain, Chemical, Dendrite, Drive, CHEMICALS};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MAGIC: &str = "RTNORN1";
pub const FILE_NAME: &str = "oliver-norn-brain.txt";

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn fmt_f32(v: f32) -> String {
    // Quantized decimal: exact round-trip at 1e-6, no locale.
    format!("{:.6}", if v.is_finite() { v } else { 0.0 })
}

pub fn serialize(brain: &Brain, genome: &Genome) -> String {
    let mut s = String::new();
    s.push_str(MAGIC);
    s.push('\n');
    s.push_str(&format!("tick={}\n", brain.tick_count));
    s.push_str(&format!("last_action={}\n", brain.last_action.name()));
    s.push_str(&format!("rng_state={}\n", brain.rng_state()));
    s.push_str(&format!("last_hwnd_count={}\n", brain.last_hwnd_count()));
    let chems: Vec<String> = (0..CHEMICALS)
        .map(|i| fmt_f32(brain.chemicals[i]))
        .collect();
    s.push_str(&format!("chemicals={}\n", chems.join(",")));
    s.push_str(&format!("dendrites={}\n", brain.dendrites.len()));
    for d in &brain.dendrites {
        s.push_str(&format!(
            "d {} {} {} {} {}\n",
            d.drive as usize,
            d.action as usize,
            fmt_f32(d.susceptibility),
            fmt_f32(d.stw),
            fmt_f32(d.ltw)
        ));
    }
    s.push_str(&format!("genome_hex={}\n", genome.export_hex()));
    let checksum = fnv1a64(s.as_bytes());
    s.push_str(&format!("checksum={checksum:016x}\n"));
    s
}

fn parse_f32(text: &str) -> io::Result<f32> {
    let v: f32 = text
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("bad float: {text}")))?;
    if !v.is_finite() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "non-finite float"));
    }
    Ok(v)
}

fn drive_from_index(i: usize) -> io::Result<Drive> {
    Ok(match i {
        0 => Drive::Comfort,
        1 => Drive::Performance,
        2 => Drive::Frugality,
        3 => Drive::Exploration,
        4 => Drive::Rest,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bad drive index {i}"))),
    })
}

fn action_from_name(name: &str) -> io::Result<Action> {
    Ok(match name {
        "idle" => Action::Idle,
        "complain" => Action::Complain,
        "push-gpu" => Action::PushGpu,
        "shrink-memory" => Action::ShrinkMemory,
        "probe-vsock" => Action::ProbeVsock,
        "heal" => Action::Heal,
        "sleep" => Action::Sleep,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bad action: {name}"))),
    })
}

pub fn deserialize(text: &str) -> io::Result<(Brain, Genome)> {
    // Split off and verify the checksum line first.
    let marker = "\nchecksum=";
    let split = text
        .rfind(marker)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing checksum"))?;
    let body = &text[..split + 1];
    let given = text[split + marker.len()..].trim();
    let expected = format!("{:016x}", fnv1a64(body.as_bytes()));
    if given != expected {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "checksum mismatch"));
    }

    let mut lines = body.lines();
    if lines.next() != Some(MAGIC) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad magic"));
    }
    let mut brain = Brain::new(1);
    let mut genome: Option<Genome> = None;
    let mut dendrite_count: Option<usize> = None;
    let mut dendrites: Vec<Dendrite> = Vec::new();
    for line in lines {
        if let Some(rest) = line.strip_prefix("d ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 5 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bad dendrite line: {line}")));
            }
            let drive_idx: usize = parts[0].parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad drive"))?;
            let action_idx: usize = parts[1].parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad action"))?;
            if action_idx >= crate::ACTIONS {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "action index out of range"));
            }
            dendrites.push(Dendrite {
                drive: drive_from_index(drive_idx)?,
                action: Action::from_index(action_idx),
                susceptibility: parse_f32(parts[2])?.clamp(0.0, 1.0),
                stw: parse_f32(parts[3])?.clamp(-2.0, 2.0),
                ltw: parse_f32(parts[4])?.clamp(-2.0, 2.0),
            });
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("bad line: {line}")))?;
        match key {
            "tick" => {
                brain.tick_count = value.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad tick"))?;
            }
            "last_action" => brain.last_action = action_from_name(value)?,
            "rng_state" => {
                let state: u64 = value.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad rng_state"))?;
                brain.set_rng_state(state);
            }
            "last_hwnd_count" => {
                brain.set_last_hwnd_count(
                    value.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad last_hwnd_count"))?,
                );
            }
            "chemicals" => {
                let parts: Vec<&str> = value.split(',').collect();
                if parts.len() != CHEMICALS {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "chemicals count"));
                }
                for (i, p) in parts.iter().enumerate() {
                    brain.chemicals[i] = parse_f32(p)?.clamp(0.0, 1.0);
                }
                let _ = Chemical::Pain; // chemicals are index-ordered as in lib.rs
            }
            "dendrites" => {
                dendrite_count = Some(
                    value.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad dendrites count"))?,
                );
            }
            "genome_hex" => {
                genome = Some(Genome::import_hex(value).map_err(|e| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("bad genome_hex: {e:?}"))
                })?);
            }
            // Unknown fields -- clippy= included -- are rejected.
            other => {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unknown field: {other}")));
            }
        }
    }
    match dendrite_count {
        Some(n) if n == dendrites.len() && n > 0 => brain.dendrites = dendrites,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "dendrite count mismatch")),
    }
    let genome = genome.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing genome_hex"))?;
    Ok((brain, genome))
}

/// Atomic save: write tmp in the same directory, then rename.
pub fn save(path: &Path, brain: &Brain, genome: &Genome) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension("txt.tmp");
    fs::write(&tmp, serialize(brain, genome))?;
    fs::rename(&tmp, path)
}

pub fn load(path: &Path) -> io::Result<(Brain, Genome)> {
    deserialize(&fs::read_to_string(path)?)
}

/// Resolve the storage file path from injected roots (testable).
/// Order: existing /media/<user>/WIN_USB, existing
/// /run/media/<user>/WIN_USB, <home>/.local/share/rustytree/
/// nt-norn, then <tmp>/rustytree-nt-norn.
pub fn resolve_in(media_root: &Path, run_media_root: &Path, home: Option<&Path>, tmp: &Path, user: &str) -> PathBuf {
    for root in [media_root, run_media_root] {
        let usb = root.join(user).join("WIN_USB");
        if usb.is_dir() {
            return usb.join(FILE_NAME);
        }
    }
    if let Some(home) = home {
        return home.join(".local/share/rustytree/nt-norn").join(FILE_NAME);
    }
    tmp.join("rustytree-nt-norn").join(FILE_NAME)
}

/// Resolve from the real environment.
pub fn resolve_path() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_in(
        Path::new("/media"),
        Path::new("/run/media"),
        home.as_deref(),
        &std::env::temp_dir(),
        &user,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Telemetry;

    fn sample() -> (Brain, Genome) {
        let mut brain = Brain::new(99);
        brain.inject_telemetry(&Telemetry { fps: 10.0, vsock_latency_us: 9_000, hwnd_count: 2, guest_rss_mb: 1024, dropped_frames: 3 });
        brain.tick();
        brain.reward();
        let genome = Genome::from_brain(&brain, 3);
        (brain, genome)
    }

    #[test]
    fn serialize_roundtrip_no_clippy() {
        let (brain, genome) = sample();
        let text = serialize(&brain, &genome);
        assert!(!text.to_lowercase().contains("clippy"));
        let (back, genome_back) = deserialize(&text).unwrap();
        assert_eq!(back.tick_count, brain.tick_count);
        assert_eq!(back.last_action, brain.last_action);
        assert_eq!(back.rng_state(), brain.rng_state());
        assert_eq!(back.dendrites.len(), brain.dendrites.len());
        for (a, b) in back.dendrites.iter().zip(brain.dendrites.iter()) {
            assert!((a.stw - b.stw).abs() < 1e-5);
            assert!((a.ltw - b.ltw).abs() < 1e-5);
        }
        assert_eq!(genome_back.generation, genome.generation);
        assert_eq!(genome_back.genes.len(), genome.genes.len());
    }

    #[test]
    fn strict_load_rejects_garbage() {
        let (brain, genome) = sample();
        let text = serialize(&brain, &genome);
        // Tampered body: checksum catches it.
        let tampered = text.replacen("tick=", "tick=9", 1);
        assert!(deserialize(&tampered).is_err());
        // Truncated: no checksum.
        assert!(deserialize(&text[..text.len() / 2]).is_err());
        // Unknown field with a *valid* recomputed checksum is
        // still rejected -- clippy= included.
        let body = &text[..text.rfind("\nchecksum=").unwrap() + 1];
        let forged_body = format!("{body}clippy=jealous\n");
        let forged = format!("{forged_body}checksum={:016x}\n", fnv1a64(forged_body.as_bytes()));
        assert!(deserialize(&forged).is_err());
        assert!(deserialize("hello\n").is_err());
    }

    #[test]
    fn save_load_file_atomic() {
        let dir = std::env::temp_dir().join(format!("rt-norn-storage-test-{}", std::process::id()));
        let path = dir.join("nested").join(FILE_NAME);
        let (brain, genome) = sample();
        save(&path, &brain, &genome).unwrap();
        assert!(path.is_file());
        assert!(!path.with_extension("txt.tmp").exists(), "tmp must be renamed away");
        let (back, _) = load(&path).unwrap();
        assert_eq!(back.tick_count, brain.tick_count);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_resolution_order() {
        let base = std::env::temp_dir().join(format!("rt-norn-paths-test-{}", std::process::id()));
        let media = base.join("media");
        let run_media = base.join("run-media");
        let home = base.join("home");
        let tmp = base.join("tmp");
        // No USB, home present -> home path.
        let p = resolve_in(&media, &run_media, Some(&home), &tmp, "mikal");
        assert!(p.starts_with(home.join(".local/share/rustytree/nt-norn")));
        // No USB, no home -> tmp fallback.
        let p = resolve_in(&media, &run_media, None, &tmp, "mikal");
        assert!(p.starts_with(tmp.join("rustytree-nt-norn")));
        // USB under /run/media wins over home.
        std::fs::create_dir_all(run_media.join("mikal/WIN_USB")).unwrap();
        let p = resolve_in(&media, &run_media, Some(&home), &tmp, "mikal");
        assert!(p.starts_with(run_media.join("mikal/WIN_USB")));
        // USB under /media wins over /run/media.
        std::fs::create_dir_all(media.join("mikal/WIN_USB")).unwrap();
        let p = resolve_in(&media, &run_media, Some(&home), &tmp, "mikal");
        assert!(p.starts_with(media.join("mikal/WIN_USB")));
        let _ = std::fs::remove_dir_all(&base);
    }
}
