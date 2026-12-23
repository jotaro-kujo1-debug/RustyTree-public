#![no_std]

use nk_ntabi::NtStatus;

pub const MAX_TRANSACTIONS: usize = 64;
pub const MAX_RESOURCE_MANAGERS: usize = 16;
pub const MAX_ENLISTMENTS: usize = 128;
pub const MAX_RM_NOTIFICATIONS: usize = 64;

/// KTM Transaction lifecycle states (`TRANSACTION_STATE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionState {
    Active,
    Preparing,
    Prepared,
    Committed,
    RolledBack,
}

/// Resource Manager subsystem kind (TxF = Transactional NTFS, TxR = Transactional Registry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceManagerKind {
    TxF, // Transactional File System (`nk-io`)
    TxR, // Transactional Registry (`nk-registry`)
    Custom,
}

/// KTM Notification mask delivered to Resource Managers during Two-Phase Commit (`TRANSACTION_NOTIFY_*`).
pub mod notify_mask {
    pub const TRANSACTION_NOTIFY_PREPREPARE: u32 = 0x0000_0001;
    pub const TRANSACTION_NOTIFY_PREPARE: u32 = 0x0000_0002;
    pub const TRANSACTION_NOTIFY_COMMIT: u32 = 0x0000_0004;
    pub const TRANSACTION_NOTIFY_ROLLBACK: u32 = 0x0000_0008;
    pub const TRANSACTION_NOTIFY_ALL_2PC: u32 = 0x0000_000F;
}

/// Notification event queued for a Resource Manager (`TmGetNotificationResourceManager`).
#[derive(Debug, Clone, Copy)]
pub struct RmNotification {
    pub rm_id: u32,
    pub enlistment_id: u32,
    pub transaction_id: u32,
    pub event_mask: u32,
}

/// Kernel Transaction Object (`KTRANSACTION`).
#[derive(Debug, Clone, Copy)]
pub struct KTransaction {
    pub id: u32,
    pub state: TransactionState,
    pub isolation_level: u32,
    pub timeout_100ns: i64,
    pub enlistment_count: u32,
    pub prepared_count: u32,
}

/// Kernel Resource Manager (`KRESOURCEMANAGER`).
#[derive(Debug, Clone, Copy)]
pub struct KResourceManager {
    pub id: u32,
    pub kind: ResourceManagerKind,
    pub event_mask: u32,
}

/// Kernel Enlistment (`KENLISTMENT`) binding a `KTransaction` to a `KResourceManager`.
#[derive(Debug, Clone, Copy)]
pub struct KEnlistment {
    pub id: u32,
    pub transaction_id: u32,
    pub rm_id: u32,
    pub enlistment_key: u64,
    pub prepared: bool,
    pub finalized: bool,
}

/// Kernel Transaction Manager (`Tm`) coordinating TxF and TxR atomic commits/rollbacks.
pub struct TransactionManager {
    transactions: [Option<KTransaction>; MAX_TRANSACTIONS],
    rms: [Option<KResourceManager>; MAX_RESOURCE_MANAGERS],
    enlistments: [Option<KEnlistment>; MAX_ENLISTMENTS],
    notifications: [Option<RmNotification>; MAX_RM_NOTIFICATIONS],
    next_id: u32,
    pub txf_rm_id: u32,
    pub txr_rm_id: u32,
}

impl TransactionManager {
    pub fn new() -> Self {
        let mut tm = Self {
            transactions: [None; MAX_TRANSACTIONS],
            rms: [None; MAX_RESOURCE_MANAGERS],
            enlistments: [None; MAX_ENLISTMENTS],
            notifications: [None; MAX_RM_NOTIFICATIONS],
            next_id: 1,
            txf_rm_id: 0,
            txr_rm_id: 0,
        };
        // Register built-in TxF (Filesystem) and TxR (Registry) Resource Managers
        tm.txf_rm_id = tm
            .create_resource_manager(ResourceManagerKind::TxF, notify_mask::TRANSACTION_NOTIFY_ALL_2PC)
            .unwrap();
        tm.txr_rm_id = tm
            .create_resource_manager(ResourceManagerKind::TxR, notify_mask::TRANSACTION_NOTIFY_ALL_2PC)
            .unwrap();
        tm
    }

    pub fn create_resource_manager(
        &mut self,
        kind: ResourceManagerKind,
        event_mask: u32,
    ) -> Result<u32, NtStatus> {
        let id = self.next_id;
        for slot in &mut self.rms {
            if slot.is_none() {
                *slot = Some(KResourceManager {
                    id,
                    kind,
                    event_mask,
                });
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtCreateTransaction`: creates an active KTM transaction.
    pub fn create_transaction(
        &mut self,
        isolation_level: u32,
        timeout_100ns: i64,
    ) -> Result<u32, NtStatus> {
        let id = self.next_id;
        for slot in &mut self.transactions {
            if slot.is_none() {
                *slot = Some(KTransaction {
                    id,
                    state: TransactionState::Active,
                    isolation_level,
                    timeout_100ns,
                    enlistment_count: 0,
                    prepared_count: 0,
                });
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtCreateEnlistment`: enlists a Resource Manager (e.g., TxF or TxR) in `transaction_id`.
    pub fn enlist(
        &mut self,
        rm_id: u32,
        transaction_id: u32,
        enlistment_key: u64,
    ) -> Result<u32, NtStatus> {
        if !self.rms.iter().flatten().any(|r| r.id == rm_id) {
            return Err(NtStatus::STATUS_INVALID_HANDLE);
        }
        let tx = self
            .transactions
            .iter_mut()
            .flatten()
            .find(|t| t.id == transaction_id)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
        if tx.state != TransactionState::Active {
            return Err(NtStatus::STATUS_ACCESS_DENIED);
        }

        let id = self.next_id;
        for slot in &mut self.enlistments {
            if slot.is_none() {
                *slot = Some(KEnlistment {
                    id,
                    transaction_id,
                    rm_id,
                    enlistment_key,
                    prepared: false,
                    finalized: false,
                });
                tx.enlistment_count += 1;
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// Helper hook invoked by `nk-io` (`CreateFileTransacted`) to enlist TxF automatically.
    pub fn enlist_txf(&mut self, transaction_id: u32, file_object_id: u32) -> Result<u32, NtStatus> {
        self.enlist(self.txf_rm_id, transaction_id, u64::from(file_object_id))
    }

    /// Helper hook invoked by `nk-registry` (`RegCreateKeyTransacted`) to enlist TxR automatically.
    pub fn enlist_txr(&mut self, transaction_id: u32, key_id: u32) -> Result<u32, NtStatus> {
        self.enlist(self.txr_rm_id, transaction_id, u64::from(key_id))
    }

    fn push_notification(&mut self, notif: RmNotification) -> Result<(), NtStatus> {
        for slot in &mut self.notifications {
            if slot.is_none() {
                *slot = Some(notif);
                return Ok(());
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtCommitTransaction`: executes Two-Phase Commit across all enlisted Resource Managers.
    pub fn commit_transaction(&mut self, transaction_id: u32) -> Result<TransactionState, NtStatus> {
        let tx = self
            .transactions
            .iter_mut()
            .flatten()
            .find(|t| t.id == transaction_id)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;

        match tx.state {
            TransactionState::Committed => return Ok(TransactionState::Committed),
            TransactionState::RolledBack => return Err(NtStatus::STATUS_ACCESS_DENIED),
            TransactionState::Active => {
                if tx.enlistment_count == 0 {
                    tx.state = TransactionState::Committed;
                    return Ok(TransactionState::Committed);
                }
                tx.state = TransactionState::Preparing;
            }
            TransactionState::Preparing | TransactionState::Prepared => {}
        }

        // Queue `TRANSACTION_NOTIFY_PREPARE` + `TRANSACTION_NOTIFY_COMMIT` for all enlistments
        let mut pending = [None; MAX_ENLISTMENTS];
        let mut count = 0usize;
        for enl in self.enlistments.iter_mut().flatten() {
            if enl.transaction_id == transaction_id && !enl.finalized {
                enl.prepared = true;
                enl.finalized = true;
                pending[count] = Some((enl.rm_id, enl.id));
                count += 1;
            }
        }

        for item in pending[..count].iter().flatten() {
            self.push_notification(RmNotification {
                rm_id: item.0,
                enlistment_id: item.1,
                transaction_id,
                event_mask: notify_mask::TRANSACTION_NOTIFY_PREPARE
                    | notify_mask::TRANSACTION_NOTIFY_COMMIT,
            })?;
        }

        if let Some(tx_done) = self
            .transactions
            .iter_mut()
            .flatten()
            .find(|t| t.id == transaction_id)
        {
            tx_done.prepared_count = count as u32;
            tx_done.state = TransactionState::Committed;
        }
        Ok(TransactionState::Committed)
    }

    /// `NtRollbackTransaction`: aborts an active or preparing transaction and notifies all RMs.
    pub fn rollback_transaction(&mut self, transaction_id: u32) -> Result<TransactionState, NtStatus> {
        let tx = self
            .transactions
            .iter_mut()
            .flatten()
            .find(|t| t.id == transaction_id)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;

        if tx.state == TransactionState::Committed {
            return Err(NtStatus::STATUS_ACCESS_DENIED);
        }
        tx.state = TransactionState::RolledBack;

        let mut pending = [None; MAX_ENLISTMENTS];
        let mut count = 0usize;
        for enl in self.enlistments.iter_mut().flatten() {
            if enl.transaction_id == transaction_id && !enl.finalized {
                enl.finalized = true;
                pending[count] = Some((enl.rm_id, enl.id));
                count += 1;
            }
        }

        for item in pending[..count].iter().flatten() {
            self.push_notification(RmNotification {
rm_id: item.0,
enlistment_id: item.1,
transaction_id,
event_mask: notify_mask::TRANSACTION_NOTIFY_ROLLBACK,
})?;
}
Ok(TransactionState::RolledBack)
}
/// NtGetNotificationResourceManager: pops the next pending 2PC notification for rm_id.
pub fn pop_rm_notification(&mut self, rm_id: u32) -> Option {
for slot in &mut self.notifications {
if let Some(n) = slot {
if n.rm_id == rm_id {
return slot.take();
}
}
}
None
}
pub fn get_transaction(&self, transaction_id: u32) -> Option {
self.transactions
.iter()
.flatten()
.find(|t| t.id == transaction_id)
.copied()
}
}

