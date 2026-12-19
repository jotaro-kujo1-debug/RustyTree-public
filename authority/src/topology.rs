//! Topology contract: Linux host is block server + Wine runtime;
//! NK/Win10 KVM guest is exclusive NTFS/identity authority.
//! Host must never rw-mount the guest-owned NTFS volume.
//!
//! Locked 2026-12-18 (ISCSI-PIVOT.md, e224001). This module encodes the
//! invariants in types + `validate()` and builds the deterministic QEMU
//! topology record for legs A/B/C. It is a contract, not live proof:
//! live LUN boot / SMB deny / hard-kill replay run via
//! `scripts/iscsi-legs.sh` on a KVM host or Actions, never faked here.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootKernel {
    /// NK drop-in ntoskrnl/hal booting installed Win10 image.
    NkDropInWin10,
    /// Stock Windows kernel (same authority rules).
    StockWin10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostVolumePolicy {
    /// Host only serves raw blocks; no filesystem mount.
    BlockServerOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NtfsAuthority {
    /// Guest owns ntfs.sys/$LogFile/CLFS exclusively.
    GuestExclusiveWriter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareProtocol {
    Smb,
    VirtioFs,
    NineP,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirtyPolicy {
    /// Refuse rw share / host access while guest down or volume dirty.
    FailClosed,
}

/// Guest disk presentation. Must be an unmodified Microsoft inbox
/// storage driver surface: AHCI (storahci) or LSI SAS class. VirtIO
/// storage is deliberately not representable — it would need driver
/// injection into the Win10 image, which the locked topology forbids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestDisk {
    /// ich9-ahci + ide-hd, inbox storahci.sys.
    Ahci,
    /// lsi53c895a, inbox LSI class driver.
    LsiScsi,
}

/// Guest NIC. Must have inbox Win10 drivers; e1000e does, virtio-net
/// does not (unless already installed, which we do not assume).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestNic {
    E1000e,
    Vmxnet3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IscsiTarget {
    pub backing_disk: String,
    pub target_iqn: String,
    /// Portal must be loopback (127.0.0.1). No LAN exposure, ever —
    /// same rule as no LAN RDP.
    pub loopback: bool,
    pub portal: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestShare {
    pub protocol: ShareProtocol,
    pub export_root: String,
    /// Must be true: owner/group/DACL cross byte-identical.
    pub sid_acl_parity: bool,
    /// Must be true: deny is decided by guest NTFS/SMB, never flattened
    /// to Unix mode bits on the host.
    pub authoritative_deny: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostWineRuntime {
    pub wineserver_local_handles: bool,
    pub ntsync_enabled: bool,
    /// Lifted NK Rust modules for allowlisted NT semantics.
    pub rusty_tree_backend: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBootTopology {
    pub host_volume_policy: HostVolumePolicy,
    pub lun: IscsiTarget,
    pub guest_kernel: BootKernel,
    pub ntfs_authority: NtfsAuthority,
    pub dirty_policy: DirtyPolicy,
    pub guest_share: GuestShare,
    pub host_runtime: HostWineRuntime,
    pub guest_disk: GuestDisk,
    pub guest_nic: GuestNic,
}

impl SharedBootTopology {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.host_volume_policy != HostVolumePolicy::BlockServerOnly {
            return Err("host must not mount guest-owned NTFS");
        }
        if self.ntfs_authority != NtfsAuthority::GuestExclusiveWriter {
            return Err("guest must be sole NTFS writer");
        }
        if self.dirty_policy != DirtyPolicy::FailClosed {
            return Err("dirty/down guest must fail closed");
        }
        if !self.lun.loopback
            || !(self.lun.portal == "127.0.0.1"
                || self.lun.portal.starts_with("127.0.0.1:")
                || self.lun.portal == "::1"
                || self.lun.portal == "[::1]"
                || self.lun.portal.starts_with("[::1]:"))
        {
            return Err("iSCSI portal must be loopback only");
        }
        if self.lun.backing_disk.is_empty() || self.lun.target_iqn.is_empty() {
            return Err("backing disk and target IQN must be named");
        }
        if !self.lun.target_iqn.starts_with("iqn.") {
            return Err("target IQN must be an iqn.* name");
        }
        // SMB is the only authoritative profile/save path: virtiofs/9P
        // map to POSIX uid/gid/mode and cannot carry NT SIDs/DACLs
        // byte-identical (ISCSI-PIVOT.md export decision).
        if self.guest_share.protocol != ShareProtocol::Smb {
            return Err("profile/save share must be SMB for SID/DACL parity");
        }
        if self.guest_share.export_root.is_empty() {
            return Err("share export root must be named");
        }
        if !self.guest_share.sid_acl_parity || !self.guest_share.authoritative_deny {
            return Err("share must preserve SID/DACL parity and authoritative deny");
        }
        if !self.host_runtime.wineserver_local_handles || !self.host_runtime.rusty_tree_backend {
            return Err("host Wine must keep wineserver handles + RustyTree NT semantics");
        }
        Ok(())
    }

    /// Deterministic QEMU argument record for the topology (legs A/C).
    /// Host-side iSCSI initiator over loopback; guest sees a plain
    /// inbox-driver disk + NIC and never sees iSCSI itself.
    pub fn qemu_args(&self, serial_log: &str) -> Vec<String> {
        let portal_host = if self.lun.portal.starts_with('[') {
            "::1".to_string()
        } else {
            "127.0.0.1".to_string()
        };
        let drive = format!(
            "file=iscsi://{}/{}/0,format=raw,if=none,id=lun,cache=none,initiator-name=iqn.2026-12.tree.rustytree:host",
            portal_host, self.lun.target_iqn
        );
        let mut args: Vec<String> = [
            "qemu-system-x86_64",
            "-machine", "q35,accel=kvm",
            "-cpu", "host",
            "-smp", "2",
            "-m", "3072",
            "-drive", &drive,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        match self.guest_disk {
            GuestDisk::Ahci => args.extend(
                ["-device", "ich9-ahci,id=ahci", "-device", "ide-hd,drive=lun,bus=ahci.0"]
                    .iter()
                    .map(|s| s.to_string()),
            ),
            GuestDisk::LsiScsi => args.extend(
                ["-device", "lsi53c895a,id=scsi", "-device", "scsi-hd,drive=lun,bus=scsi.0"]
                    .iter()
                    .map(|s| s.to_string()),
            ),
        }
        let nic = match self.guest_nic {
            GuestNic::E1000e => "e1000e,netdev=net0",
            GuestNic::Vmxnet3 => "vmxnet3,netdev=net0",
        };
        // User-mode net; the only forward is guest SMB (445) bound to
        // host loopback 127.0.0.1:1445. Nothing is exposed on LAN.
        args.extend(
            ["-netdev", "user,id=net0,hostfwd=tcp:127.0.0.1:1445-:445", "-device", nic]
                .iter()
                .map(|s| s.to_string()),
        );
        args.extend(
            ["-serial", &format!("file:{serial_log}"), "-display", "none", "-no-reboot"]
                .iter()
                .map(|s| s.to_string()),
        );
        args
    }

    pub fn topology_record(&self, serial_log: &str) -> String {
        format!(
            "portal={} iqn={} backing={} disk={:?} nic={:?} kernel={:?} share={:?} export={} ntsync={} qemu_args={}",
            self.lun.portal,
            self.lun.target_iqn,
            self.lun.backing_disk,
            self.guest_disk,
            self.guest_nic,
            self.guest_kernel,
            self.guest_share.protocol,
            self.guest_share.export_root,
            self.host_runtime.ntsync_enabled,
            self.qemu_args(serial_log).join(" "),
        )
    }
}

/// Runtime guest/volume state for the fail-closed share decision (leg C).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestState {
    /// Guest down: share rw refused, host mount refused.
    Down,
    /// Booting / replaying $LogFile: not yet authority-ready.
    Booting,
    /// Guest owns LUN, volume clean, Administrator session live.
    OwnsLunClean,
    /// Hard-killed / dirty / hibernated: fail closed until guest replay.
    Dirty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareAccess {
    ReadWrite,
    Refused(&'static str),
}

/// Fail-closed rule: rw share access only while the guest exclusively
/// owns the LUN with a clean volume. Every other state refuses; there
/// is no host-mount or permissive fallback.
pub fn share_access(state: GuestState) -> ShareAccess {
    match state {
        GuestState::OwnsLunClean => ShareAccess::ReadWrite,
        GuestState::Down => ShareAccess::Refused("guest down"),
        GuestState::Booting => ShareAccess::Refused("guest booting/replaying"),
        GuestState::Dirty => ShareAccess::Refused("volume dirty, guest replay required"),
    }
}

/// Example locked config.
pub fn locked_topology(
    backing_disk: String,
    target_iqn: String,
    export_root: String,
) -> SharedBootTopology {
    SharedBootTopology {
        host_volume_policy: HostVolumePolicy::BlockServerOnly,
        lun: IscsiTarget {
            backing_disk,
            target_iqn,
            loopback: true,
            portal: "127.0.0.1:3260".to_string(),
        },
        guest_kernel: BootKernel::NkDropInWin10,
        ntfs_authority: NtfsAuthority::GuestExclusiveWriter,
        dirty_policy: DirtyPolicy::FailClosed,
        guest_share: GuestShare {
            protocol: ShareProtocol::Smb,
            export_root,
            sid_acl_parity: true,
            authoritative_deny: true,
        },
        host_runtime: HostWineRuntime {
            wineserver_local_handles: true,
            ntsync_enabled: true,
            rusty_tree_backend: true,
        },
        guest_disk: GuestDisk::Ahci,
        guest_nic: GuestNic::E1000e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked() -> SharedBootTopology {
        locked_topology(
            "win10-root.img".into(),
            "iqn.2026-12.tree.rustytree:win10-root".into(),
            r"\\127.0.0.1\RustyTreeProfile".into(),
        )
    }

    #[test]
    fn locked_topology_validates() {
        assert_eq!(locked().validate(), Ok(()));
    }

    #[test]
    fn non_loopback_portal_refused() {
        let mut t = locked();
        t.lun.portal = "192.168.0.5:3260".into();
        assert!(t.validate().is_err());
        let mut t = locked();
        t.lun.loopback = false;
        assert!(t.validate().is_err());
    }

    #[test]
    fn virtiofs_share_refused_for_profile() {
        let mut t = locked();
        t.guest_share.protocol = ShareProtocol::VirtioFs;
        assert!(t.validate().is_err());
        let mut t = locked();
        t.guest_share.protocol = ShareProtocol::NineP;
        assert!(t.validate().is_err());
    }

    #[test]
    fn parity_and_deny_required() {
        let mut t = locked();
        t.guest_share.sid_acl_parity = false;
        assert!(t.validate().is_err());
        let mut t = locked();
        t.guest_share.authoritative_deny = false;
        assert!(t.validate().is_err());
    }

    #[test]
    fn qemu_args_inbox_drivers_loopback_iscsi() {
        let args = locked().qemu_args("serial.log");
        let joined = args.join(" ");
        assert!(joined.contains("iscsi://127.0.0.1/iqn.2026-12.tree.rustytree:win10-root/0"));
        assert!(joined.contains("ich9-ahci"));
        assert!(joined.contains("ide-hd,drive=lun"));
        assert!(joined.contains("e1000e,netdev=net0"));
        assert!(joined.contains("accel=kvm"));
        // No virtio storage/NIC injection; SMB forward is loopback-only.
        assert!(!joined.contains("virtio"));
        assert!(joined.contains("hostfwd=tcp:127.0.0.1:1445-:445"));
    }

    #[test]
    fn share_fail_closed_except_clean_owner() {
        assert_eq!(share_access(GuestState::OwnsLunClean), ShareAccess::ReadWrite);
        for s in [GuestState::Down, GuestState::Booting, GuestState::Dirty] {
            assert!(matches!(share_access(s), ShareAccess::Refused(_)));
        }
    }

    #[test]
    fn five_cycle_state_walk() {
        // Contract-level 5-cycle baseline: boot -> clean rw -> hard kill
        // (dirty, refused) -> reboot replay (booting, refused) -> clean.
        // This tests the decision contract only; live leg C is the
        // harness on a KVM host.
        for _ in 0..5 {
            assert!(matches!(share_access(GuestState::Booting), ShareAccess::Refused(_)));
            assert_eq!(share_access(GuestState::OwnsLunClean), ShareAccess::ReadWrite);
            assert!(matches!(share_access(GuestState::Dirty), ShareAccess::Refused(_)));
            assert!(matches!(share_access(GuestState::Down), ShareAccess::Refused(_)));
            assert_eq!(share_access(GuestState::OwnsLunClean), ShareAccess::ReadWrite);
        }
    }
}

// ---------------------------------------------------------------------------
// FullTopology: assembled contract (2026-12-18 blocker pass).
//
// Covers the pieces SharedBootTopology alone did not encode: guest->host
// networking (guest cannot reach host 127.0.0.1; user-net portal is
// 10.0.2.2), guest provisioning (LanmanServer/srv2.sys, dirty-state
// traps, restricted non-admin probe identity), SMB mount identity,
// registry hive contention, QMP liveness binding, dirty preflight,
// readiness marker, probe manifest, and scope invariants.
//
// Deliberately std-only, no serde: this crate links into Wine as a
// staticlib and stays lean. Serialization lives in topology.toml +
// scripts/validate-topology.py, which mirror these invariants.
// Secrets are references only (`credref:`/`env:`/`vault:`), never
// plaintext passwords in the struct or the repo.
// ---------------------------------------------------------------------------

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestNetMode {
    /// QEMU slirp user networking; guest reaches host at 10.0.2.2.
    User,
    /// Tap/bridge with a static host-side address.
    Tap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestNet {
    pub mode: GuestNetMode,
    /// Where the iSCSI target listens on the host. Loopback or private
    /// only — a public/LAN bind would expose the root LUN, same rule
    /// as no LAN RDP.
    pub host_bind: SocketAddr,
    /// Address the guest uses to reach the target (e.g. 10.0.2.2:3260).
    /// Must not be loopback: guest 127.0.0.1 is the guest itself.
    pub guest_portal: SocketAddr,
    pub guest_ip: Option<SocketAddr>,
    pub gateway: Option<SocketAddr>,
}

fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private(),
        // Unique-local fc00::/7.
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

impl GuestNet {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.guest_portal.ip().is_loopback() {
            return Err("guest_portal must not be loopback; guest cannot reach host 127.0.0.1");
        }
        if !is_private_ip(self.guest_portal.ip()) {
            return Err("guest_portal must be a private address (e.g. 10.0.2.2)");
        }
        if self.guest_portal.port() != 3260 {
            return Err("guest_portal must be the iSCSI port 3260");
        }
        let bind = self.host_bind.ip();
        if !bind.is_loopback() && !is_private_ip(bind) {
            return Err("host_bind must be loopback or private; never expose LUN on LAN/public");
        }
        if self.host_bind.port() != 3260 {
            return Err("host_bind must be the iSCSI port 3260");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyStateTraps {
    /// powercfg /h off + HiberbootEnabled=0 in guest.
    pub fast_startup_disabled: bool,
    pub hibernation_disabled: bool,
}

impl DirtyStateTraps {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.fast_startup_disabled || !self.hibernation_disabled {
            return Err("Fast Startup and hibernation must be disabled in guest");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmbServerProvision {
    /// Must be "LanmanServer"; if NK cannot run it, SMB leg is blocked
    /// and needs a guest broker fallback, not a silent substitute.
    pub service_name: String,
    pub share_name: String,
    pub share_path: String,
    /// Inbox drivers the guest SMB server needs, e.g. srv2.sys/srvnet.sys.
    pub inbox_driver_required: Vec<String>,
}

impl SmbServerProvision {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.service_name.eq_ignore_ascii_case("LanmanServer") {
            return Err("guest SMB service must be LanmanServer");
        }
        if self.share_name.is_empty() || self.share_path.is_empty() {
            return Err("SMB share name and path must be named");
        }
        for drv in ["srv2.sys", "srvnet.sys"] {
            if !self
                .inbox_driver_required
                .iter()
                .any(|d| d.eq_ignore_ascii_case(drv))
            {
                return Err("guest SMB requires srv2.sys and srvnet.sys inbox drivers");
            }
        }
        Ok(())
    }
}

/// A secret reference, never a plaintext secret. Accepted shapes:
/// `credref:<name>`, `env:<VAR>`, `vault:<path>`.
fn validate_secret_ref(r: &str) -> Result<(), &'static str> {
    let ok = ["credref:", "env:", "vault:"]
        .iter()
        .any(|p| r.starts_with(p) && r.len() > p.len());
    if !ok {
        return Err("secret must be a credref:/env:/vault: reference, never plaintext");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestrictedProbeIdentity {
    /// Restricted test user (e.g. nkprobe). Never Administrator:
    /// admin/owner bypass makes a deny-write probe meaningless.
    pub username: String,
    pub password_secret_ref: String,
    pub protected_path: String,
    /// Granted rights on protected path, e.g. "RX".
    pub granted_rights: String,
    /// Explicitly denied rights; must include "W".
    pub denied_rights: String,
}

impl RestrictedProbeIdentity {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.username.is_empty() || self.username.eq_ignore_ascii_case("Administrator") {
            return Err("probe identity must be a named non-Administrator user");
        }
        validate_secret_ref(&self.password_secret_ref)?;
        if self.protected_path.is_empty() {
            return Err("probe protected path must be named");
        }
        if !self.granted_rights.contains('R') {
            return Err("probe identity needs read grant so deny-write is distinguishable");
        }
        if !self.denied_rights.contains('W') {
            return Err("probe identity must have explicit write deny");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestProvision {
    pub dirty_traps: DirtyStateTraps,
    pub smb: SmbServerProvision,
    pub probe_identity: RestrictedProbeIdentity,
    /// Target IQN if chain-booting attaches the LUN in-guest;
    /// None when the host initiator presents a plain inbox disk.
    pub iscsi_attach: Option<String>,
    /// e.g. C:\ProgramData\rustytree\ready.json, written after logon token.
    pub ready_marker_path: String,
}

impl GuestProvision {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.dirty_traps.validate()?;
        self.smb.validate()?;
        self.probe_identity.validate()?;
        if let Some(iqn) = &self.iscsi_attach {
            if !iqn.starts_with("iqn.") {
                return Err("iscsi_attach must be an iqn.* name");
            }
        }
        if self.ready_marker_path.is_empty() {
            return Err("ready marker path must be named");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmbMountOptions {
    pub vers: String,
    /// Must be true: SID/DACL via cifsacl, not Unix mode flattening.
    pub cifsacl: bool,
    pub nounix: bool,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareConfig {
    pub protocol: ShareProtocol,
    pub export_root: String,
    pub host_mount: PathBuf,
    /// Restricted probe user, never Administrator.
    pub mount_user: String,
    pub credentials_ref: String,
    pub mount_options: SmbMountOptions,
    pub sid_acl_parity: bool,
    pub authoritative_deny: bool,
}

impl ShareConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        // SMB only for profile/save authority; virtiofs/9P are bulk
        // transport and cannot claim SID/DACL parity.
        if self.protocol != ShareProtocol::Smb {
            return Err("profile/save share must be SMB for SID/DACL parity");
        }
        if !self.sid_acl_parity {
            return Err("SID/DACL parity required");
        }
        if !self.authoritative_deny {
            return Err("authoritative deny required");
        }
        if self.mount_user.is_empty() || self.mount_user.eq_ignore_ascii_case("Administrator") {
            return Err("mount_user must be restricted probe identity, not Administrator");
        }
        validate_secret_ref(&self.credentials_ref)?;
        if self.export_root.is_empty() || self.host_mount.as_os_str().is_empty() {
            return Err("share export root and host mount must be named");
        }
        if !self.mount_options.cifsacl || !self.mount_options.nounix {
            return Err("SMB mount must set cifsacl and nounix");
        }
        if self.mount_options.vers.is_empty() {
            return Err("SMB mount version must be pinned");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HivePolicy {
    /// Selected keys cold-seeded from guest hive at session boundaries
    /// once guest export is verified. Guest owns real NTUSER.DAT truth;
    /// prefix user.reg is a local artifact only, never truth/fallback.
    /// Unverified guest hive = Unbound (see registry_authority).
    WinePrefixSync,
    /// Guest stays at logon without loading the interactive hive;
    /// host reads exported hive only while user is logged off.
    GuestOfflineHive,
    /// RustyTree supplies HKCU semantics via backend overlay.
    RustyTreeOverlay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryPolicy {
    pub hive_policy: HivePolicy,
    /// NTUSER.DAT loaded rw by the guest session is never opened rw
    /// by Wine at the same time.
    pub ntuser_dat_guest_owner: bool,
    pub synced_keys: Vec<String>,
}

impl RegistryPolicy {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.ntuser_dat_guest_owner {
            return Err("NTUSER.DAT must remain guest-owned");
        }
        if self.hive_policy == HivePolicy::WinePrefixSync && self.synced_keys.is_empty() {
            return Err("WinePrefixSync needs an explicit synced_keys list");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QmpConfig {
    pub socket: PathBuf,
    pub systemd_unit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivenessConfig {
    pub qmp: QmpConfig,
    /// systemd BindsTo: share mount dies with the guest unit.
    pub binds_to_guest: bool,
    pub unmount_on_stop: bool,
    pub lazy_unmount_fallback: bool,
}

impl LivenessConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.qmp.socket.as_os_str().is_empty() || self.qmp.systemd_unit.is_empty() {
            return Err("QMP socket and guest systemd unit must be named");
        }
        if !self.binds_to_guest {
            return Err("share must BindsTo guest unit");
        }
        if !self.unmount_on_stop {
            return Err("share must unmount on guest stop");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirtyCheckMode {
    /// ntfsinfo -m metadata only; never mounts the volume.
    NtfsInfoMetadataOnly,
    /// ntfsfix -n dry run.
    NtfsFixDryRun,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirtyPreflight {
    pub mode: DirtyCheckMode,
    pub backing_disk: PathBuf,
    pub refuse_on_dirty: bool,
    pub refuse_when_guest_down: bool,
}

impl DirtyPreflight {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.backing_disk.as_os_str().is_empty() {
            return Err("dirty preflight backing disk must be named");
        }
        if !self.refuse_on_dirty || !self.refuse_when_guest_down {
            return Err("dirty preflight must fail closed");
        }
        Ok(())
    }
}

/// Guest-written readiness marker: SMB service up is not enough;
/// the logon session/token must be authoritative and volume clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyMarker {
    pub session: u32,
    pub token: String,
    pub dirty: bool,
    pub boot_id: String,
}

impl ReadyMarker {
    pub fn is_authoritative(&self) -> bool {
        !self.dirty && !self.token.is_empty() && self.session > 0 && !self.boot_id.is_empty()
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.dirty {
            return Err("ready marker reports dirty volume; fail closed");
        }
        if self.session == 0 {
            return Err("ready marker session must not be session 0");
        }
        if self.token.is_empty() || self.boot_id.is_empty() {
            return Err("ready marker needs token identity and boot id");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologySnapshot {
    pub host_volume_policy: String,
    pub ntfs_authority: String,
    pub dirty_policy: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareSnapshot {
    pub protocol: String,
    pub sid_acl_parity: bool,
    pub mount_user: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouterStats {
    pub wineserver_fallbacks: u64,
    pub nk_backend_calls: u64,
}

/// Machine-readable per-probe manifest: no "passed" claim without
/// topology/identity context, 5-cycle baseline, fails=0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeManifest {
    pub commit: String,
    pub topology: TopologySnapshot,
    pub guest_kernel: String,
    pub qemu_args: Vec<String>,
    pub share: ShareSnapshot,
    pub router: RouterStats,
    pub cycles: u32,
    pub fails: u32,
}

impl ProbeManifest {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.commit.is_empty() || self.guest_kernel.is_empty() || self.qemu_args.is_empty() {
            return Err("manifest needs commit, guest kernel, and qemu args");
        }
        if self.topology.host_volume_policy != "block_server_only"
            || self.topology.ntfs_authority != "guest_exclusive_writer"
            || self.topology.dirty_policy != "fail_closed"
        {
            return Err("manifest topology must be the locked topology");
        }
        if self.cycles < 5 {
            return Err("minimum 5 cycles");
        }
        if self.fails != 0 {
            return Err("fails must be 0 to accept");
        }
        if !self.share.sid_acl_parity || self.share.protocol != "smb" {
            return Err("share must prove SMB SID/DACL parity");
        }
        if self.share.mount_user.is_empty()
            || self.share.mount_user.eq_ignore_ascii_case("Administrator")
        {
            return Err("probe mount user must be restricted, not Administrator");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeInvariants {
    pub host_never_mounts_guest_ntfs: bool,
    pub single_ntfs_writer: bool,
    pub deny_sourced_from_guest_or_wineserver: bool,
    pub no_unix_mode_flattening: bool,
    pub anticheat_stealth_out_of_scope: bool,
    pub fail_closed_on_dirty_or_down: bool,
}

impl ScopeInvariants {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.host_never_mounts_guest_ntfs {
            return Err("host NTFS mount forbidden");
        }
        if !self.single_ntfs_writer {
            return Err("single NTFS writer required");
        }
        if !self.deny_sourced_from_guest_or_wineserver {
            return Err("deny must originate from guest or wineserver");
        }
        if !self.no_unix_mode_flattening {
            return Err("no Unix-mode flattening");
        }
        if !self.anticheat_stealth_out_of_scope {
            return Err("anti-cheat stealth is out of scope");
        }
        if !self.fail_closed_on_dirty_or_down {
            return Err("fail closed on dirty/down");
        }
        Ok(())
    }
}

/// Assembled topology: base contract plus every blocker-pass piece.
/// `validate()` fails closed on any violation, including cross-field
/// mismatches (mount user must be the provisioned probe identity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullTopology {
    pub base: SharedBootTopology,
    pub net: GuestNet,
    pub provision: GuestProvision,
    pub share: ShareConfig,
    pub registry: RegistryPolicy,
    pub liveness: LivenessConfig,
    pub dirty_preflight: DirtyPreflight,
    pub scope: ScopeInvariants,
}

impl FullTopology {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.base.validate()?;
        self.net.validate()?;
        self.provision.validate()?;
        self.share.validate()?;
        self.registry.validate()?;
        self.liveness.validate()?;
        self.dirty_preflight.validate()?;
        self.scope.validate()?;
        // Cross-field: the SMB credential Wine presents must be the
        // restricted identity the guest provisioned, with the same
        // secret reference — otherwise deny-write proves nothing.
        if self.share.mount_user != self.provision.probe_identity.username {
            return Err("share mount_user must match provisioned probe identity");
        }
        if self.share.credentials_ref != self.provision.probe_identity.password_secret_ref {
            return Err("share credentials_ref must match probe identity secret ref");
        }
        if self.share.export_root != self.provision.smb.share_name {
            return Err("share export_root must match guest SMB share name");
        }
        Ok(())
    }
}

/// Example locked full config. Secret is a reference only.
pub fn locked_full_topology() -> FullTopology {
    FullTopology {
        base: locked_topology(
            "win10-root.img".into(),
            "iqn.2026-12.tree.rustytree:win10-root".into(),
            "Users".into(),
        ),
        net: GuestNet {
            mode: GuestNetMode::User,
            host_bind: "127.0.0.1:3260".parse().unwrap(),
            guest_portal: "10.0.2.2:3260".parse().unwrap(),
            guest_ip: Some("10.0.2.15:0".parse().unwrap()),
            gateway: Some("10.0.2.2:0".parse().unwrap()),
        },
        provision: GuestProvision {
            dirty_traps: DirtyStateTraps {
                fast_startup_disabled: true,
                hibernation_disabled: true,
            },
            smb: SmbServerProvision {
                service_name: "LanmanServer".into(),
                share_name: "Users".into(),
                share_path: r"C:\Users".into(),
                inbox_driver_required: vec!["srv2.sys".into(), "srvnet.sys".into()],
            },
            probe_identity: RestrictedProbeIdentity {
                username: "nkprobe".into(),
                password_secret_ref: "credref:nkprobe-smb".into(),
                protected_path: r"C:\Users\nkprobe\Protected".into(),
                granted_rights: "RX".into(),
                denied_rights: "W".into(),
            },
            iscsi_attach: None,
            ready_marker_path: r"C:\ProgramData\rustytree\ready.json".into(),
        },
        share: ShareConfig {
            protocol: ShareProtocol::Smb,
            export_root: "Users".into(),
            host_mount: PathBuf::from("/mnt/rustytree-win"),
            mount_user: "nkprobe".into(),
            credentials_ref: "credref:nkprobe-smb".into(),
            mount_options: SmbMountOptions {
                vers: "3.1.1".into(),
                cifsacl: true,
                nounix: true,
                uid: 1000,
                gid: 1000,
            },
            sid_acl_parity: true,
            authoritative_deny: true,
        },
        registry: RegistryPolicy {
            hive_policy: HivePolicy::WinePrefixSync,
            ntuser_dat_guest_owner: true,
            synced_keys: vec![r"Software\RustyTreeProfileProbe".into()],
        },
        liveness: LivenessConfig {
            qmp: QmpConfig {
                socket: PathBuf::from("/run/rustytree/qemu.qmp"),
                systemd_unit: "rustytree-qemu.service".into(),
            },
            binds_to_guest: true,
            unmount_on_stop: true,
            lazy_unmount_fallback: true,
        },
        dirty_preflight: DirtyPreflight {
            mode: DirtyCheckMode::NtfsInfoMetadataOnly,
            backing_disk: PathBuf::from("win10-root.img"),
            refuse_on_dirty: true,
            refuse_when_guest_down: true,
        },
        scope: ScopeInvariants {
            host_never_mounts_guest_ntfs: true,
            single_ntfs_writer: true,
            deny_sourced_from_guest_or_wineserver: true,
            no_unix_mode_flattening: true,
            anticheat_stealth_out_of_scope: true,
            fail_closed_on_dirty_or_down: true,
        },
    }
}

#[cfg(test)]
mod full_topology_tests {
    use super::*;

    #[test]
    fn locked_full_topology_validates() {
        assert_eq!(locked_full_topology().validate(), Ok(()));
    }

    #[test]
    fn guest_portal_loopback_and_public_bind_refused() {
        let mut t = locked_full_topology();
        t.net.guest_portal = "127.0.0.1:3260".parse().unwrap();
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.net.host_bind = "8.8.8.8:3260".parse().unwrap();
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.net.guest_portal = "10.0.2.2:9999".parse().unwrap();
        assert!(t.validate().is_err());
    }

    #[test]
    fn provisioning_blockers_refused() {
        let mut t = locked_full_topology();
        t.provision.dirty_traps.fast_startup_disabled = false;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.provision.smb.inbox_driver_required = vec!["srv2.sys".into()];
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.provision.probe_identity.username = "Administrator".into();
        t.share.mount_user = "Administrator".into();
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.provision.probe_identity.denied_rights = "R".into();
        assert!(t.validate().is_err());
    }

    #[test]
    fn plaintext_secret_refused() {
        let mut t = locked_full_topology();
        t.provision.probe_identity.password_secret_ref = "Probe!12345".into();
        t.share.credentials_ref = "Probe!12345".into();
        assert!(t.validate().is_err());
    }

    #[test]
    fn share_identity_and_mount_options_enforced() {
        let mut t = locked_full_topology();
        t.share.mount_user = "someoneelse".into();
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.share.mount_options.cifsacl = false;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.share.protocol = ShareProtocol::VirtioFs;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.share.export_root = "Other".into();
        assert!(t.validate().is_err());
    }

    #[test]
    fn registry_qmp_dirty_scope_fail_closed() {
        let mut t = locked_full_topology();
        t.registry.ntuser_dat_guest_owner = false;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.registry.synced_keys.clear();
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.liveness.binds_to_guest = false;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.dirty_preflight.refuse_on_dirty = false;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.scope.anticheat_stealth_out_of_scope = false;
        assert!(t.validate().is_err());
        let mut t = locked_full_topology();
        t.scope.host_never_mounts_guest_ntfs = false;
        assert!(t.validate().is_err());
    }

    #[test]
    fn ready_marker_authoritative_only_clean_session() {
        let ok = ReadyMarker {
            session: 1,
            token: "Administrator".into(),
            dirty: false,
            boot_id: "boot-1".into(),
        };
        assert!(ok.is_authoritative());
        assert_eq!(ok.validate(), Ok(()));
        for bad in [
            ReadyMarker { dirty: true, ..ok.clone() },
            ReadyMarker { session: 0, ..ok.clone() },
            ReadyMarker { token: String::new(), ..ok.clone() },
        ] {
            assert!(!bad.is_authoritative());
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn probe_manifest_acceptance() {
        let m = ProbeManifest {
            commit: "9c8ede3".into(),
            topology: TopologySnapshot {
                host_volume_policy: "block_server_only".into(),
                ntfs_authority: "guest_exclusive_writer".into(),
                dirty_policy: "fail_closed".into(),
            },
            guest_kernel: "nk_dropin_win10".into(),
            qemu_args: locked_full_topology().base.qemu_args("serial.log"),
            share: ShareSnapshot {
                protocol: "smb".into(),
                sid_acl_parity: true,
                mount_user: "nkprobe".into(),
            },
            router: RouterStats { wineserver_fallbacks: 0, nk_backend_calls: 42 },
            cycles: 5,
            fails: 0,
        };
        assert_eq!(m.validate(), Ok(()));
        assert!(ProbeManifest { cycles: 4, ..m.clone() }.validate().is_err());
        assert!(ProbeManifest { fails: 1, ..m.clone() }.validate().is_err());
        let mut admin = m.clone();
        admin.share.mount_user = "Administrator".into();
        assert!(admin.validate().is_err());
    }
}
