//! Automation envelope: every config + invariant the iSCSI/SMB topology
//! automation needs, gated by one `AutomationEnvelope::validate()`.
//!
//! Companion to `topology.rs` (guest-owned NTFS, Linux block server +
//! Wine runtime, fail-closed dirty policy). This module covers the
//! operational surface around it: iSCSI target, QEMU launch args, NK
//! vendor pin + module allowlist, Unicorn slice registry, NTsync
//! policy, typed probe legs, exit-code taxonomy, teardown ordering,
//! artifact capture, and build pins.
//!
//! No serde: this crate is linked into Wine's ntdll as a staticlib and
//! was already trimmed once for size (54MB -> 24MB); config parsing
//! stays in the shell/Python layer (`topology.toml`,
//! `scripts/validate-topology.py`), these types are the contract the
//! parsed values must satisfy. Secret fields are references into a
//! credentials store, never plaintext.
//!
//! Contract, not live proof: legs A/B/C still need a KVM host.

use std::net::SocketAddr;
use std::path::PathBuf;

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn non_empty_unique(items: &[String]) -> bool {
    !items.is_empty()
        && items.iter().all(|i| !i.trim().is_empty())
        && items
            .iter()
            .enumerate()
            .all(|(i, a)| !items[i + 1..].contains(a))
}

// ---------- iSCSI target ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IscsiTargetConfig {
    pub backing_disk: PathBuf,
    pub target_iqn: String,
    pub backstore_name: String, // "win10-root"
    pub listen: SocketAddr,     // must match GuestNet.host_bind
    pub authentication: bool,   // false only for loopback, true for CHAP
    pub chap_user_ref: Option<String>,
    pub generate_node_acls: bool,
}

impl IscsiTargetConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.backing_disk.as_os_str().is_empty() {
            return Err("backing_disk required");
        }
        if !self.target_iqn.starts_with("iqn.") || self.target_iqn.len() < 8 {
            return Err("target_iqn must be an iqn.* name");
        }
        if self.backstore_name.trim().is_empty() {
            return Err("backstore_name required");
        }
        if self.listen.port() == 0 {
            return Err("iSCSI listen port required");
        }
        // Unauthenticated target is loopback-only. A private/tap or
        // unspecified bind reaches beyond this host, so CHAP is
        // mandatory there; a public bind is refused outright (same
        // rule as no LAN RDP: the LUN is not a network service).
        let ip = self.listen.ip();
        let is_private = match ip {
            std::net::IpAddr::V4(v4) => v4.is_private(),
            std::net::IpAddr::V6(v6) => v6.is_unique_local(),
        };
        if !ip.is_loopback() && !is_private && !ip.is_unspecified() {
            return Err("iSCSI target must not bind a public address");
        }
        if !ip.is_loopback() && !self.authentication {
            return Err("non-loopback iSCSI listen requires CHAP authentication");
        }
        if self.authentication
            && self
                .chap_user_ref
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err("CHAP enabled without secret ref");
        }
        Ok(())
    }
}

// ---------- QEMU launch ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QemuConfig {
    pub binary: String,  // "qemu-system-x86_64"
    pub machine: String, // "q35,accel=kvm"
    pub cpu: String,     // "host"
    pub memory_mb: u32,
    pub cpus: u32,
    pub ovmf_code: PathBuf,
    pub ovmf_vars: PathBuf,
    pub esp_disk: Option<PathBuf>, // boot disk for two-stage boot
    pub nic_model: String,         // "e1000e" for inbox Win10 driver
    pub netdev_id: String,
    pub serial_log: PathBuf,
    pub qmp_socket: PathBuf,
    pub vga: String, // "std" headless GOP framebuffer, no passthrough
    pub extra_args: Vec<String>,
}

impl QemuConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.binary.trim().is_empty() {
            return Err("qemu binary required");
        }
        if self.memory_mb < 4096 {
            return Err("memory too low for Win10 guest");
        }
        if self.cpus == 0 {
            return Err("cpus must be > 0");
        }
        if !self.machine.contains("accel=kvm") {
            return Err("KVM acceleration required for acceptable perf");
        }
        // Inbox Win10 NIC only for the iSCSI path; virtio-net needs a
        // driver the stock image does not carry.
        if !matches!(self.nic_model.as_str(), "e1000e" | "vmxnet3" | "e1000") {
            return Err("use inbox Win10 NIC (e1000e/vmxnet3) for iSCSI path");
        }
        if self.netdev_id.trim().is_empty() {
            return Err("netdev_id required");
        }
        if self.ovmf_code.as_os_str().is_empty() || self.ovmf_vars.as_os_str().is_empty() {
            return Err("OVMF code/vars paths required");
        }
        if self.serial_log.as_os_str().is_empty() || self.qmp_socket.as_os_str().is_empty() {
            return Err("serial log and QMP socket paths required");
        }
        if self.vga != "std" {
            return Err("guest VGA must be std (headless GOP, no GPU passthrough)");
        }
        // No VFIO/hostdev/IOMMU: Ivy Bridge host has no VT-d and the
        // guest is headless; the discrete GPU stays on the host.
        let machine_low = self.machine.to_ascii_lowercase();
        if machine_low.contains("vfio")
            || machine_low.contains("hostdev")
            || machine_low.contains("iommu")
        {
            return Err("no VFIO/passthrough/IOMMU in machine config");
        }
        // Extra args must not smuggle a second disk/netdev past the
        // contract (e.g. a host-mounted backing or LAN forward), nor
        // passthrough/display overrides.
        for a in &self.extra_args {
            let low = a.to_ascii_lowercase();
            if a.starts_with("-drive")
                || a.starts_with("-netdev")
                || a.starts_with("-device")
                || a.starts_with("-vga")
                || a.starts_with("-display")
                || a.contains("hostfwd")
                || low.contains("vfio")
                || low.contains("hostdev")
                || low.contains("iommu")
            {
                return Err("extra_args must not add drives/netdevs/devices/forwards/passthrough");
            }
        }
        Ok(())
    }

    pub fn build_args(&self) -> Vec<String> {
        let mut a = vec![
            "-machine".into(),
            self.machine.clone(),
            "-cpu".into(),
            self.cpu.clone(),
            "-m".into(),
            self.memory_mb.to_string(),
            "-smp".into(),
            self.cpus.to_string(),
            "-drive".into(),
            format!(
                "if=pflash,format=raw,readonly=on,file={}",
                self.ovmf_code.display()
            ),
            "-drive".into(),
            format!("if=pflash,format=raw,file={}", self.ovmf_vars.display()),
            "-netdev".into(),
            format!("user,id={}", self.netdev_id),
            "-device".into(),
            format!("{},netdev={}", self.nic_model, self.netdev_id),
            "-serial".into(),
            format!("file:{}", self.serial_log.display()),
            "-qmp".into(),
            format!("unix:{},server=on,wait=off", self.qmp_socket.display()),
            "-vga".into(),
            self.vga.clone(),
            "-display".into(),
            "none".into(),
        ];
        if let Some(esp) = &self.esp_disk {
            // ich9-ahci/ide-hd (inbox storahci), not virtio-scsi: the
            // guest must boot on unmodified Microsoft inbox drivers.
            a.extend([
                "-device".into(),
                "ich9-ahci,id=ahci0".into(),
                "-drive".into(),
                format!(
                    "if=none,id=esp,file={},format=raw,readonly=on",
                    esp.display()
                ),
                "-device".into(),
                "ide-hd,drive=esp,bus=ahci0.0".into(),
            ]);
        }
        a.extend(self.extra_args.iter().cloned());
        a
    }
}

// ---------- NK vendor pin / module allowlist ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NkVendorPin {
    pub repo: String,        // "github.com/jgarzik/nk"
    pub commit: String,      // pinned commit hash
    pub crates: Vec<String>, // ["nk-rtl", "nk-object", ...]
    pub cargo_lock_sha256: String,
    pub license: String, // "MIT"
}

impl NkVendorPin {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.repo.trim().is_empty() {
            return Err("NK vendor repo required");
        }
        if !is_hex(&self.commit, 40) {
            return Err("NK vendor commit must be a full 40-hex pin");
        }
        if !non_empty_unique(&self.crates) {
            return Err("NK vendor crates must be non-empty and unique");
        }
        if !is_hex(&self.cargo_lock_sha256, 64) {
            return Err("NK cargo_lock_sha256 must be 64 hex chars");
        }
        if self.license != "MIT" {
            return Err("NK vendor license must be recorded as MIT");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NkModuleAllowlist {
    pub modules: Vec<String>, // e.g. ["object", "token", "registry", "access_check"]
    pub forbidden_modules: Vec<String>, // e.g. ["kernel_arch", "hal"]
    pub no_std_only: bool,
}

impl NkModuleAllowlist {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.no_std_only {
            return Err("NK crates must stay no_std");
        }
        if !non_empty_unique(&self.modules) {
            return Err("NK module allowlist must be non-empty and unique");
        }
        for m in &self.modules {
            if self.forbidden_modules.contains(m) {
                return Err("forbidden module in allowlist");
            }
        }
        Ok(())
    }
}

// ---------- Unicorn slice registry ----------

/// IOCTLs proven live for the hybrid slice hand-off (45f2b43, 3fd2b9a).
pub const SLICE_IOCTL_ALLOWLIST: [u32; 2] = [0x0022_2000, 0x0022_2008];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnicornSliceEntry {
    pub id: String,
    pub pe_path: PathBuf,
    pub entry_symbol: String,
    pub ioctl_code: Option<u32>, // allowlist by IOCTL code if applicable
    pub stateful: bool,
    pub fault_no_writeback: bool,
    pub stub_map: Vec<String>, // kernel imports routed to NK/wineserver
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnicornSliceRegistry {
    pub slices: Vec<UnicornSliceEntry>,
    pub default_status_on_unsupported: String, // "STATUS_NOT_SUPPORTED"
}

impl UnicornSliceRegistry {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.default_status_on_unsupported != "STATUS_NOT_SUPPORTED" {
            return Err("unsupported slice must return STATUS_NOT_SUPPORTED, never fake success");
        }
        let mut ids: Vec<&str> = Vec::new();
        for s in &self.slices {
            if s.id.trim().is_empty() || ids.contains(&s.id.as_str()) {
                return Err("slice ids must be non-empty and unique");
            }
            ids.push(&s.id);
            if !s.fault_no_writeback {
                return Err("slice must guarantee fault no write-back");
            }
            if s.pe_path.as_os_str().is_empty() {
                return Err("slice PE path required");
            }
            if s.entry_symbol.trim().is_empty() {
                return Err("slice entry symbol required");
            }
            if let Some(code) = s.ioctl_code {
                if !SLICE_IOCTL_ALLOWLIST.contains(&code) {
                    return Err("slice IOCTL not on allowlist");
                }
            }
            // A stateful slice commits state only on STATUS_SUCCESS;
            // that is meaningless without the fault guarantee above,
            // and stubs must be named so unknown imports stop the
            // slice instead of returning a fake value.
            if s.stateful && s.stub_map.is_empty() {
                return Err("stateful slice must name its stub map");
            }
        }
        Ok(())
    }
}

// ---------- NTsync policy ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NtSyncPolicy {
    Required,       // fail if /dev/ntsync absent
    PreferWithWarn, // use if present, log fallback
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtSyncConfig {
    pub policy: NtSyncPolicy,
    pub device: PathBuf, // /dev/ntsync
    pub fallback_logged: bool,
}

impl NtSyncConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        match self.policy {
            NtSyncPolicy::Required | NtSyncPolicy::PreferWithWarn => {
                if self.device.as_os_str().is_empty() {
                    return Err("NTsync device path required");
                }
            }
            NtSyncPolicy::Disabled => {}
        }
        // Fallback to wineserver sync must never be silent.
        if self.policy == NtSyncPolicy::PreferWithWarn && !self.fallback_logged {
            return Err("NTsync fallback must be logged, never silent");
        }
        Ok(())
    }
}

// ---------- Probe leg definitions ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeLegKind {
    LiveLunBoot,
    SmbDenyWrite,
    HardKillDirty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeLeg {
    pub kind: ProbeLegKind,
    pub script: PathBuf,
    pub cycles: u32,
    pub timeout_secs: u64,
    pub require_fails_zero: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeSuite {
    pub legs: Vec<ProbeLeg>,
    pub output_json: PathBuf,
    pub abort_on_first_fail: bool,
}

impl ProbeSuite {
    pub fn validate(&self) -> Result<(), &'static str> {
        // All three legs, exactly once each, in dependency order:
        // export and dirty tests are meaningless before the guest
        // boots and owns the LUN.
        let want = [
            ProbeLegKind::LiveLunBoot,
            ProbeLegKind::SmbDenyWrite,
            ProbeLegKind::HardKillDirty,
        ];
        if self.legs.len() != want.len()
            || self.legs.iter().map(|l| l.kind).collect::<Vec<_>>() != want
        {
            return Err("probe legs must be LiveLunBoot, SmbDenyWrite, HardKillDirty in order");
        }
        for l in &self.legs {
            if l.script.as_os_str().is_empty() {
                return Err("probe leg script required");
            }
            if l.cycles < 5 {
                return Err("minimum 5 cycles per leg");
            }
            if l.timeout_secs == 0 {
                return Err("probe leg timeout required (no hanging legs)");
            }
            if !l.require_fails_zero {
                return Err("leg must require fails=0");
            }
        }
        if self.output_json.as_os_str().is_empty() {
            return Err("probe output_json required");
        }
        if !self.abort_on_first_fail {
            return Err("probe suite must abort on first fail");
        }
        Ok(())
    }
}

// ---------- Exit code taxonomy ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ExitCode {
    Ok = 0,
    HostMountedBacking = 10,    // refused: host mounted guest NTFS
    GuestExitedEarly = 11,      // refused: guest died before share ready
    DirtyVolume = 12,           // refused: NTFS dirty flag present
    GuestDown = 13,             // refused: share requires live guest
    IdentityNotRestricted = 14, // refused: Administrator mount for deny probe
    NtSyncMissing = 15,         // NTsync required but absent
    SliceUnsafe = 16,           // Unicorn slice lacks fault-no-writeback
    ProbeFailed = 20,
    BlockedEnvironment = 21,
}

impl ExitCode {
    pub fn code(self) -> i32 {
        self as i32
    }

    pub fn from_code(code: i32) -> Option<Self> {
        use ExitCode::*;
        Some(match code {
            0 => Ok,
            10 => HostMountedBacking,
            11 => GuestExitedEarly,
            12 => DirtyVolume,
            13 => GuestDown,
            14 => IdentityNotRestricted,
            15 => NtSyncMissing,
            16 => SliceUnsafe,
            20 => ProbeFailed,
            21 => BlockedEnvironment,
            _ => return None,
        })
    }

    /// Refusals (10-16) are fail-closed policy stops, distinct from a
    /// probe that ran and failed (20) and an environment that cannot
    /// run the leg at all (21, explicitly blocked, never a pass).
    pub fn is_refusal(self) -> bool {
        (10..=16).contains(&self.code())
    }
}

// ---------- Teardown ordering ----------

pub const TEARDOWN_STEPS: [&str; 4] = ["unmount_share", "kill_qemu", "stop_iscsi", "verify_dirty"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeardownOrder {
    pub steps: Vec<String>, // TEARDOWN_STEPS, in order
    pub lazy_unmount_fallback: bool,
    pub verify_no_host_mount_after: bool,
}

impl TeardownOrder {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.verify_no_host_mount_after {
            return Err("teardown must verify no host mount remains");
        }
        // Share dies before the guest, guest before the target, dirty
        // state checked last: any other order risks Wine touching a
        // dead/dirty share or the host seeing a half-stopped LUN.
        if self.steps != TEARDOWN_STEPS {
            return Err(
                "teardown steps must be unmount_share, kill_qemu, stop_iscsi, verify_dirty",
            );
        }
        Ok(())
    }
}

// ---------- Artifact capture ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactConfig {
    pub dir: PathBuf,
    pub capture: Vec<String>, // ["serial.log", "qmp.events", "cifsacl.dump", "manifest.json", "router.log"]
    pub max_bytes_per_file: u64,
}

impl ArtifactConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.dir.as_os_str().is_empty() {
            return Err("artifact dir required");
        }
        if !non_empty_unique(&self.capture) {
            return Err("artifact capture list must be non-empty and unique");
        }
        for name in &self.capture {
            // Plain file names only: artifacts must not escape the
            // capture dir or pull in host paths.
            if name.contains('/') || name.contains('\\') || name == ".." || name == "." {
                return Err("artifact capture names must be plain file names");
            }
        }
        if self.max_bytes_per_file == 0 {
            return Err("artifact max_bytes_per_file must be > 0");
        }
        Ok(())
    }
}

// ---------- Build pin manifest ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildPins {
    pub wine_tag: String, // "wine-12.0-rc2" -> eventually "wine-12.0"
    pub wine_commit: String,
    pub nk_vendor: NkVendorPin,
    pub cargo_lock_sha256: String,
    pub unixlib_abi_version: u32,
    pub router_abi_version: u32,
}

impl BuildPins {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.wine_tag.trim().is_empty() {
            return Err("wine_tag required");
        }
        if !is_hex(&self.wine_commit, 40) {
            return Err("wine_commit must be a full 40-hex pin");
        }
        self.nk_vendor.validate()?;
        if !is_hex(&self.cargo_lock_sha256, 64) {
            return Err("cargo_lock_sha256 must be 64 hex chars");
        }
        if self.unixlib_abi_version == 0 || self.router_abi_version == 0 {
            return Err("ABI versions must be > 0");
        }
        Ok(())
    }
}

// ---------- Full automation envelope ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationEnvelope {
    pub iscsi: IscsiTargetConfig,
    pub qemu: QemuConfig,
    pub nk_pin: NkVendorPin,
    pub nk_allowlist: NkModuleAllowlist,
    pub slices: UnicornSliceRegistry,
    pub ntsync: NtSyncConfig,
    pub probes: ProbeSuite,
    pub teardown: TeardownOrder,
    pub artifacts: ArtifactConfig,
    pub pins: BuildPins,
}

impl AutomationEnvelope {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.iscsi.validate()?;
        self.qemu.validate()?;
        self.nk_pin.validate()?;
        self.nk_allowlist.validate()?;
        self.slices.validate()?;
        self.ntsync.validate()?;
        self.probes.validate()?;
        self.teardown.validate()?;
        self.artifacts.validate()?;
        self.pins.validate()?;
        // Cross-checks: the pin manifest and the live NK pin must be
        // the same vendor snapshot, and every vendored crate the
        // allowlist claims must actually be in the pin.
        if self.pins.nk_vendor != self.nk_pin {
            return Err("build pins NK vendor does not match envelope NK pin");
        }
        for m in &self.nk_allowlist.modules {
            let crate_name = format!("nk-{m}");
            if !self
                .nk_pin
                .crates
                .iter()
                .any(|c| c == &crate_name || c == m)
            {
                return Err("allowlisted NK module not present in vendor pin crates");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope() -> AutomationEnvelope {
        let nk_pin = NkVendorPin {
            repo: "github.com/jgarzik/nk".into(),
            commit: "d629c20b38ddab86c138699ca2a3c8fb646415df".into(),
            crates: vec![
                "nk-rtl".into(),
                "nk-object".into(),
                "nk-ntabi".into(),
                "nk-pod".into(),
            ],
            cargo_lock_sha256: "a".repeat(64),
            license: "MIT".into(),
        };
        AutomationEnvelope {
            iscsi: IscsiTargetConfig {
                backing_disk: "/var/lib/rustytree/win10-root.raw".into(),
                target_iqn: "iqn.2026-12.local.rustytree:win10-root".into(),
                backstore_name: "win10-root".into(),
                listen: "127.0.0.1:3260".parse().unwrap(),
                authentication: false,
                chap_user_ref: None,
                generate_node_acls: true,
            },
            qemu: QemuConfig {
                binary: "qemu-system-x86_64".into(),
                machine: "q35,accel=kvm".into(),
                cpu: "host".into(),
                memory_mb: 4096,
                cpus: 2,
                ovmf_code: "/usr/share/OVMF/OVMF_CODE.fd".into(),
                ovmf_vars: "/var/lib/rustytree/OVMF_VARS.fd".into(),
                esp_disk: Some("/var/lib/rustytree/esp.fat".into()),
                nic_model: "e1000e".into(),
                netdev_id: "n0".into(),
                serial_log: "/var/log/rustytree/guest-serial.log".into(),
                qmp_socket: "/run/rustytree/qemu.qmp".into(),
                vga: "std".into(),
                extra_args: vec![],
            },
            nk_pin: nk_pin.clone(),
            nk_allowlist: NkModuleAllowlist {
                modules: vec!["object".into(), "rtl".into()],
                forbidden_modules: vec!["kernel_arch".into(), "hal".into()],
                no_std_only: true,
            },
            slices: UnicornSliceRegistry {
                slices: vec![UnicornSliceEntry {
                    id: "driver-slice".into(),
                    pe_path: "slices/driver.sys".into(),
                    entry_symbol: "DriverEntry".into(),
                    ioctl_code: Some(0x0022_2008),
                    stateful: true,
                    fault_no_writeback: true,
                    stub_map: vec!["KeQuerySystemTime".into()],
                }],
                default_status_on_unsupported: "STATUS_NOT_SUPPORTED".into(),
            },
            ntsync: NtSyncConfig {
                policy: NtSyncPolicy::PreferWithWarn,
                device: "/dev/ntsync".into(),
                fallback_logged: true,
            },
            probes: ProbeSuite {
                legs: vec![
                    ProbeLeg {
                        kind: ProbeLegKind::LiveLunBoot,
                        script: "scripts/probe-live-lun-boot.sh".into(),
                        cycles: 5,
                        timeout_secs: 600,
                        require_fails_zero: true,
                    },
                    ProbeLeg {
                        kind: ProbeLegKind::SmbDenyWrite,
                        script: "scripts/probe-smb-deny.sh".into(),
                        cycles: 5,
                        timeout_secs: 300,
                        require_fails_zero: true,
                    },
                    ProbeLeg {
                        kind: ProbeLegKind::HardKillDirty,
                        script: "scripts/probe-hard-kill.sh".into(),
                        cycles: 5,
                        timeout_secs: 600,
                        require_fails_zero: true,
                    },
                ],
                output_json: "probe-results.json".into(),
                abort_on_first_fail: true,
            },
            teardown: TeardownOrder {
                steps: TEARDOWN_STEPS.iter().map(|s| s.to_string()).collect(),
                lazy_unmount_fallback: true,
                verify_no_host_mount_after: true,
            },
            artifacts: ArtifactConfig {
                dir: "artifacts".into(),
                capture: vec!["serial.log".into(), "manifest.json".into()],
                max_bytes_per_file: 8 * 1024 * 1024,
            },
            pins: BuildPins {
                wine_tag: "wine-12.0-rc2".into(),
                wine_commit: "b".repeat(40),
                nk_vendor: nk_pin,
                cargo_lock_sha256: "c".repeat(64),
                unixlib_abi_version: 1,
                router_abi_version: 1,
            },
        }
    }

    #[test]
    fn valid_envelope_passes() {
        assert_eq!(envelope().validate(), Ok(()));
    }

    #[test]
    fn iscsi_loopback_unauth_ok_nonloopback_needs_chap_public_refused() {
        let mut e = envelope();
        e.iscsi.listen = "10.0.2.2:3260".parse().unwrap();
        assert!(e.validate().is_err()); // no CHAP
        e.iscsi.authentication = true;
        assert!(e.validate().is_err()); // CHAP without secret ref
        e.iscsi.chap_user_ref = Some("vault:iscsi-chap".into());
        assert_eq!(e.validate(), Ok(()));
        e.iscsi.listen = "8.8.8.8:3260".parse().unwrap();
        assert!(e.validate().is_err()); // public bind refused even with CHAP
    }

    #[test]
    fn qemu_args_inbox_drivers_only() {
        let e = envelope();
        let args = e.qemu.build_args().join(" ");
        assert!(args.contains("e1000e,netdev=n0"));
        assert!(args.contains("ich9-ahci"));
        assert!(args.contains("ide-hd,drive=esp"));
        assert!(!args.contains("virtio"));
        assert!(args.contains("-qmp unix:/run/rustytree/qemu.qmp,server=on,wait=off"));

        let mut e = envelope();
        e.qemu.nic_model = "virtio-net-pci".into();
        assert!(e.validate().is_err());
        let mut e = envelope();
        e.qemu.extra_args = vec!["-netdev".into(), "user,id=x,hostfwd=tcp::445-:445".into()];
        assert!(e.validate().is_err());
        let mut e = envelope();
        e.qemu.memory_mb = 2048;
        assert!(e.validate().is_err());
    }

    #[test]
    fn nk_pin_and_allowlist() {
        let mut e = envelope();
        e.nk_pin.commit = "d629c20".into(); // short pin refused
        e.pins.nk_vendor.commit = "d629c20".into();
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.nk_allowlist.modules.push("hal".into());
        assert!(e.validate().is_err()); // forbidden + not vendored

        let mut e = envelope();
        e.nk_allowlist.no_std_only = false;
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.pins.nk_vendor.commit = "e".repeat(40);
        assert!(e.validate().is_err()); // pin mismatch
    }

    #[test]
    fn slice_registry_rules() {
        let mut e = envelope();
        e.slices.slices[0].fault_no_writeback = false;
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.slices.slices[0].ioctl_code = Some(0x0022_2004); // non-allowlist
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.slices.default_status_on_unsupported = "STATUS_SUCCESS".into();
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.slices.slices[0].stub_map.clear(); // stateful without stubs
        assert!(e.validate().is_err());
    }

    #[test]
    fn ntsync_fallback_never_silent() {
        let mut e = envelope();
        e.ntsync.fallback_logged = false;
        assert!(e.validate().is_err());
        e.ntsync.policy = NtSyncPolicy::Required;
        assert_eq!(e.validate(), Ok(()));
    }

    #[test]
    fn probe_legs_order_cycles_timeout() {
        let mut e = envelope();
        e.probes.legs.swap(0, 1);
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.probes.legs[0].cycles = 50; // baseline is 5; 50 passes >=5 but
        assert_eq!(e.validate(), Ok(())); // order/timeout are the gate here
        e.probes.legs[0].cycles = 4;
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.probes.legs[2].timeout_secs = 0;
        assert!(e.validate().is_err());
    }

    #[test]
    fn exit_code_taxonomy() {
        assert_eq!(ExitCode::Ok.code(), 0);
        assert_eq!(ExitCode::from_code(12), Some(ExitCode::DirtyVolume));
        assert_eq!(ExitCode::from_code(21), Some(ExitCode::BlockedEnvironment));
        assert_eq!(ExitCode::from_code(99), None);
        assert!(ExitCode::HostMountedBacking.is_refusal());
        assert!(!ExitCode::ProbeFailed.is_refusal());
        assert!(!ExitCode::BlockedEnvironment.is_refusal());
    }

    #[test]
    fn teardown_and_artifacts() {
        let mut e = envelope();
        e.teardown.steps.swap(0, 1); // kill guest before unmount: refused
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.artifacts.capture.push("../secret".into());
        assert!(e.validate().is_err());

        let mut e = envelope();
        e.pins.unixlib_abi_version = 0;
        assert!(e.validate().is_err());
    }
}
