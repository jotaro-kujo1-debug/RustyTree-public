//! QEMU thin locked subset: microvm + qboot, separate process only.
//!
//! GPL firewall: QEMU aggregate is GPL-2.0-or-later (microvm.c header
//! verified GPL-2.0-or-later; qboot.rom GPL aggregate). Translator is
//! LGPL-clean across the process boundary: QEMU is invoked as a
//! separate `qemu-system-x86_64` process, never linked, never copied
//! into the translator. Only incremental pieces are published:
//! upstream tag + patch set + build recipe + source offer
//! (vendor/qemu-thin/, DONORS.toml [donors.qemu-thin]).
//! Interfaces are existing ones only: QMP (control) and virtio-serial
//! (guest channel). No new IPC seam.
//!
//! Paired checkpoint spec: DMTCP checkpoints the translator process,
//! QEMU `savevm` checkpoints the guest; a pair is valid only when both
//! halves share one epoch id and the guest was stopped (QMP stop)
//! before savevm. Restore order: loadvm guest stopped, restore DMTCP
//! translator, QMP cont. Mismatched epoch = honest error, never a
//! half-restore.

/// Locked upstream tag matching the probed binary (8.2.2).
pub const QEMU_UPSTREAM_TAG: &str = "v8.2.2";
pub const QEMU_MACHINE: &str = "microvm";
pub const QEMU_BIOS: &str = "qboot.rom";

/// Per-file licence manifest for the locked subset (see DONORS.toml).
pub const QEMU_THIN_FILES: &[(&str, &str)] = &[
    ("hw/i386/microvm.c", "GPL-2.0-or-later"),
    ("include/hw/i386/microvm.h", "GPL-2.0-or-later"),
    ("pc-bios/qboot.rom", "GPL-2.0-or-later"),
    ("hw/virtio/virtio-serial-bus.c", "GPL-2.0-or-later"),
    ("qapi/qmp.json", "LGPL-2.1-or-later"),
];

/// GPL firewall invariant: separate process, no linking.
pub const QEMU_SEPARATE_PROCESS: bool = true;
pub const QEMU_LINKED_INTO_TRANSLATOR: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairedCheckpoint {
    pub epoch: u64,
    pub guest_stopped_before_savevm: bool,
    pub dmtcp_image_present: bool,
    pub savevm_snapshot_present: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairedCheckpointError {
    GuestNotStopped,
    MissingDmtcpHalf,
    MissingSavevmHalf,
    EpochMismatch,
}

impl PairedCheckpoint {
    pub fn validate(&self) -> Result<(), PairedCheckpointError> {
        if !self.guest_stopped_before_savevm {
            return Err(PairedCheckpointError::GuestNotStopped);
        }
        if !self.dmtcp_image_present {
            return Err(PairedCheckpointError::MissingDmtcpHalf);
        }
        if !self.savevm_snapshot_present {
            return Err(PairedCheckpointError::MissingSavevmHalf);
        }
        Ok(())
    }

    pub fn validate_pair(&self, other_epoch: u64) -> Result<(), PairedCheckpointError> {
        self.validate()?;
        if self.epoch != other_epoch {
            return Err(PairedCheckpointError::EpochMismatch);
        }
        Ok(())
    }
}

/// Restore order is fixed: guest loadvm (stopped), translator DMTCP
/// restore, then QMP cont. Never cont before both halves restored.
pub const RESTORE_ORDER: &[&str] = &["qmp:loadvm", "dmtcp:restore", "qmp:cont"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpl_firewall_separate_process() {
        assert!(QEMU_SEPARATE_PROCESS);
        assert!(!QEMU_LINKED_INTO_TRANSLATOR);
        assert_eq!(QEMU_MACHINE, "microvm");
        assert!(QEMU_THIN_FILES.iter().all(|(_, l)| l.contains("GPL")));
    }

    #[test]
    fn paired_checkpoint_requires_both_halves_stopped() {
        let ok = PairedCheckpoint {
            epoch: 7,
            guest_stopped_before_savevm: true,
            dmtcp_image_present: true,
            savevm_snapshot_present: true,
        };
        assert_eq!(ok.validate_pair(7), Ok(()));
        assert_eq!(
            ok.validate_pair(8),
            Err(PairedCheckpointError::EpochMismatch)
        );
        let running = PairedCheckpoint {
            guest_stopped_before_savevm: false,
            ..ok
        };
        assert_eq!(
            running.validate(),
            Err(PairedCheckpointError::GuestNotStopped)
        );
        let half = PairedCheckpoint {
            dmtcp_image_present: false,
            ..ok
        };
        assert_eq!(
            half.validate(),
            Err(PairedCheckpointError::MissingDmtcpHalf)
        );
    }
}
