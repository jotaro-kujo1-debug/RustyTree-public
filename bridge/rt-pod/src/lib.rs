//! Pod control: a thin Rust wrapper over `pod/rustytree-pod/pod.sh`.
//!
//! The guard lives in pod.sh and is not reimplemented here: a fresh
//! install over an existing disk is refused unless `--fresh` is given
//! AND the user types FRESH, and a backup runs first. This crate calls
//! the same script the terminal and the GUI call, so there is one
//! logic path, never a second one that can drift.
//!
//! Ports are fixed and loopback. Nothing here binds a socket at all.

use std::path::PathBuf;
use std::process::Command;

pub const RDP_ADDR: &str = "127.0.0.1:8005";
pub const SCREEN_URL: &str = "http://127.0.0.1:8007/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskState {
    Absent,
    Empty,
    Installed,
    Unknown(String),
}

impl DiskState {
    pub fn as_str(&self) -> &str {
        match self {
            DiskState::Absent => "absent",
            DiskState::Empty => "empty",
            DiskState::Installed => "installed",
            DiskState::Unknown(s) => s.as_str(),
        }
    }
}

#[derive(Debug)]
pub struct PodOutput {
    pub ok: bool,
    pub code: i32,
    pub text: String,
}

pub struct Pod {
    pod_sh: PathBuf,
}

impl Pod {
    /// Locate pod.sh: $RT_POD_SH, else walk up from cwd looking for
    /// pod/rustytree-pod/pod.sh (repo root), else the path relative
    /// to this crate's build tree (bridge/../pod/...).
    pub fn locate() -> Option<Pod> {
        if let Ok(p) = std::env::var("RT_POD_SH") {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(Pod { pod_sh: p });
            }
        }
        let mut dir = std::env::current_dir().ok()?;
        loop {
            let cand = dir.join("pod/rustytree-pod/pod.sh");
            if cand.is_file() {
                return Some(Pod { pod_sh: cand });
            }
            if !dir.pop() {
                return None;
            }
        }
    }

    pub fn from_path(pod_sh: PathBuf) -> Pod {
        Pod { pod_sh }
    }

    pub fn pod_sh(&self) -> &PathBuf {
        &self.pod_sh
    }

    fn run(&self, args: &[&str]) -> PodOutput {
        match Command::new("bash").arg(&self.pod_sh).args(args).output() {
            Ok(o) => {
                let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&o.stderr));
                PodOutput {
                    ok: o.status.success(),
                    code: o.status.code().unwrap_or(-1),
                    text: text.trim_end().to_string(),
                }
            }
            Err(e) => PodOutput {
                ok: false,
                code: -1,
                text: format!("REFUSED: could not run pod.sh: {e}"),
            },
        }
    }

    pub fn check(&self) -> PodOutput {
        self.run(&["check"])
    }
    pub fn status(&self) -> PodOutput {
        self.run(&["status"])
    }
    pub fn up(&self) -> PodOutput {
        self.run(&["up"])
    }
    /// Fresh install: pod.sh still demands typed FRESH on stdin and
    /// runs a backup first. This wrapper cannot bypass that; it does
    /// not feed stdin.
    pub fn up_fresh(&self) -> PodOutput {
        self.run(&["up", "--fresh"])
    }
    pub fn down(&self) -> PodOutput {
        self.run(&["down"])
    }
    pub fn backup(&self) -> PodOutput {
        self.run(&["backup"])
    }
    pub fn restore(&self, backup: &str) -> PodOutput {
        self.run(&["restore", backup])
    }
    pub fn logs(&self) -> PodOutput {
        self.run(&["logs"])
    }

    /// Disk state from `pod.sh check`: its last stdout line is the
    /// bare state word (absent|empty|installed).
    pub fn disk_state(&self) -> (DiskState, PodOutput) {
        let out = self.check();
        (parse_disk_state(&out.text), out)
    }
}

pub fn parse_disk_state(check_text: &str) -> DiskState {
    for line in check_text.lines().rev() {
        match line.trim() {
            "absent" => return DiskState::Absent,
            "empty" => return DiskState::Empty,
            "installed" => return DiskState::Installed,
            _ => {}
        }
    }
    DiskState::Unknown("unknown".to_string())
}

/// Loopback audit for any address string this bridge is handed:
/// only 127.0.0.1 / ::1 / localhost pass. 0.0.0.0 never passes.
pub fn is_loopback(addr: &str) -> bool {
    let host = addr
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or(addr)
        .trim_matches(|c| c == '[' || c == ']');
    matches!(host, "127.0.0.1" | "::1" | "localhost")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_are_loopback() {
        assert!(is_loopback(RDP_ADDR));
        assert!(!is_loopback("0.0.0.0:8005"));
        assert!(!is_loopback("192.168.1.5:8005"));
        assert!(is_loopback("[::1]:8005"));
    }

    #[test]
    fn parse_states() {
        assert_eq!(parse_disk_state("[pod] x\ninstalled"), DiskState::Installed);
        assert_eq!(parse_disk_state("absent\n"), DiskState::Absent);
        assert_eq!(parse_disk_state("[pod] guard verdict: y\nempty"), DiskState::Empty);
        assert_eq!(parse_disk_state("nothing"), DiskState::Unknown("unknown".into()));
    }
}
