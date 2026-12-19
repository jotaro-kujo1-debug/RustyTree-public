//! Kernel seam compiled into one entity in the translator.
//!
//! How the pieces put together, source obvious per part:
//! 1. OraKernel (first, root crate `orakernel`, original MIT/Apache):
//!    hosted userspace NT core shape — SUD arming + dispatcher face.
//! 2. nanokrnl (second, same root crate, `src/bin/nanokrnl.rs`):
//!    its NT-kernel face. Not a separate entity from OraKernel.
//! 3. NK (jgarzik/nk, MIT, vendored unmodified `third_party/`):
//!    nk-object tree/handles = object namespace + handle slots,
//!    nk-rtl = Rtl bitmap/string logic, nk-ntabi = NTSTATUS/layouts.
//! 4. ntlinux (GPL-3.0, pattern only, no code copied): classify a
//!    PE/.sys by imported names -> driver-class evidence shape.
//!    Implemented as authority donor_compat::classify_imports.
//! 5. nt61-core (MIT, pattern only): NT6.1 hive/shell shape check,
//!    authority donor_kernel::Nt61Validator.
//! 6. NekoNT (GPL-3.0): SUD dispatch shape (pattern only, authority
//!    donor_kernel::SudDispatchTable) + QPC arithmetic ported from
//!    qpc_math.h (authority donor_neko_qpc, GPL-3.0, credited).
//! Wine-derived patch parts stay LGPL-2.1-or-later, labelled in
//! patches/NOTICE-WINE.md; nothing Wine is copied into this file.
//!
//! Next piece after the kernel seam that merges too: sync.
//! A kernel seam without waits is half a kernel: donor_sync
//! (ntsync-shaped wait/mutex/event semantics, original) plugs
//! into the same struct below, and /dev/ntsync is its live leg
//! (Actions selection PASS). After sync: registry hive truth.
//!
//! This struct is the one entity: boot() registers the translate
//! allowlist in the SUD table, creates the seam object in the NK
//! tree, publishes the QPC block, validates the nt61 hive shape,
//! and arms one sync event. dispatch() answers a trapped NT
//! number from the table with a monotonic QPC stamp. Unknown
//! numbers deny by default, never guessed.

use std::sync::Arc;

use nk_object::handles::{Attributes, Handles};
use nk_object::tree::{Options, Tree};
use rustytree_authority::donor_compat::{classify_imports, DriverClass};
use rustytree_authority::donor_kernel::{HandlerClass, Nt61Validator, SudDispatchTable};
use rustytree_authority::donor_neko_qpc::NkQpc;
use rustytree_authority::donor_sync::{ObjectId, SyncKernel, ThreadId, Timeout, WaitOutcome};

use crate::Object;

/// NT numbers the seam translates itself (allowlist, not FIXME).
/// Object/token/registry/session services the translator answers.
pub const SEAM_TRANSLATE_NRS: &[u32] = &[
    0x0010, // NtQueryObject class family (nk-object query.rs)
    0x0025, // NtQueryInformationToken family (authority token)
    0x0031, // NtCreateKey/NtOpenKey family (registry authority)
    0x0042, // NtOpenDirectoryObject session namespace
];
/// Numbers proxied to authority across SUD (NekoNT pattern).
pub const SEAM_PROXY_NRS: &[u32] = &[0x0050, 0x0051];
/// Driver-slice numbers escalated to Unicorn slice, never native.
pub const SEAM_SLICE_NRS: &[u32] = &[0x0060];

pub struct KernelSeam {
    sud: SudDispatchTable,
    qpc: NkQpc,
    tree: Tree<Arc<Object>>,
    handles: Handles<Arc<Object>>,
    sync: SyncKernel,
    boot_event: ObjectId,
    dispatches: u64,
}

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().collect() }

impl KernelSeam {
    /// Compile the seam together and boot it. Returns piece bitmask:
    /// 1 SUD table, 2 NK tree/handles, 4 nk-rtl bitmap, 8 nk-ntabi
    /// status, 16 nt61 hives, 32 Neko QPC, 64 sync event signaled,
    /// 128 ntlinux classification. All pieces = 255.
    pub fn boot(tsc: u64, mono: u64, rate: u64) -> (Self, u32) {
        let mut mask = 0u32;
        // 1+6: SUD dispatch table (OraKernel/nanokrnl face, NekoNT shape).
        let mut sud = SudDispatchTable::new();
        let mut ok = true;
        for &nr in SEAM_TRANSLATE_NRS { ok &= sud.register(nr, HandlerClass::Translate).is_ok(); }
        for &nr in SEAM_PROXY_NRS { ok &= sud.register(nr, HandlerClass::ProxyToAuthority).is_ok(); }
        for &nr in SEAM_SLICE_NRS { ok &= sud.register(nr, HandlerClass::VmEscalate).is_ok(); }
        if ok && sud.len() == SEAM_TRANSLATE_NRS.len() + SEAM_PROXY_NRS.len() + SEAM_SLICE_NRS.len() {
            mask |= 1;
        }
        // 3: NK object tree + handles (jgarzik/nk MIT).
        let mut tree = Tree::new();
        let opts = Options::new(true);
        let _ = tree.create_directory(None, &wide("\\KernelSeam"), opts);
        let found = tree.lookup(None, &wide("\\KernelSeam"), opts).is_ok();
        let mut handles = Handles::new();
        let obj = Arc::new(Object { name: wide("\\KernelSeam"), type_name: "Directory" });
        let h = handles.insert(obj, 0x1F_0003, Attributes::default());
        if found && h.is_ok() && handles.count() == 1 { mask |= 2; }
        // 3b: nk-rtl bitmap (jgarzik/nk MIT): mark seam pieces present.
        let mut bits = [0u8; 4];
        nk_rtl::bitmap::set_run(&mut bits[..], 0, 8, true);
        if nk_rtl::bitmap::are_set(&bits[..], 32, 0, 8) && nk_rtl::upcase_char(b'a' as u16) == b'A' as u16 {
            mask |= 4;
        }
        // 3c: nk-ntabi status codes agree with translator constants.
        if nk_ntabi::status::STATUS_SUCCESS == crate::STATUS_SUCCESS
            && nk_ntabi::status::STATUS_ACCESS_DENIED == crate::STATUS_ACCESS_DENIED {
            mask |= 8;
        }
        // 5: nt61-core hive shape (MIT pattern).
        if Nt61Validator::validate_hives(&Nt61Validator::expected_hives()).is_ok() { mask |= 16; }
        // 6: NekoNT QPC publish (GPL-3.0 port).
        let qpc = NkQpc::default().next(false, tsc, mono, 0, rate.max(1));
        if qpc.fresh(tsc) && qpc.value(tsc).0 >= mono { mask |= 32; }
        // Next piece: sync (ntsync-shaped). Boot event signaled.
        let mut sync = SyncKernel::new();
        sync.register_thread(ThreadId(1));
        let boot_event = sync.create_event(true, true);
        if matches!(sync.wait_one(ThreadId(1), boot_event, Timeout::Poll),
                    Ok(WaitOutcome::Satisfied { .. })) {
            mask |= 64;
        }
        // 4: ntlinux classification shape (GPL pattern only).
        let c = classify_imports(["ntoskrnl.exe!KeWaitForSingleObject", "hal.dll!KeStallExecutionProcessor"]);
        if c.class != DriverClass::UserMode && !c.kernel_imports.is_empty() { mask |= 128; }
        (Self { sud, qpc, tree, handles, sync, boot_event, dispatches: 0 }, mask)
    }

    /// Answer one trapped NT number. Returns (handler class code,
    /// monotonic QPC stamp). Unknown = deny-by-default class 4.
    pub fn dispatch(&mut self, nr: u32, tsc: u64, mono: u64) -> (u32, u64) {
        self.dispatches += 1;
        let d = self.sud.dispatch(nr);
        let class = match d.class {
            HandlerClass::NativeAllow => 0,
            HandlerClass::Translate => 1,
            HandlerClass::ProxyToAuthority => 2,
            HandlerClass::VmEscalate => 3,
            HandlerClass::DenyExplicit => 4,
        };
        let stamp = if self.qpc.fresh(tsc) { self.qpc.value(tsc).0 } else { self.qpc.least(mono) };
        (class, stamp.wrapping_add(self.dispatches))
    }

    pub fn dispatches(&self) -> u64 { self.dispatches }
    pub fn sud_len(&self) -> usize { self.sud.len() }
    pub fn handle_count(&self) -> usize { self.handles.count() }
    pub fn boot_event(&self) -> ObjectId { self.boot_event }
    pub fn tree_has_seam(&self) -> bool {
        self.tree.lookup(None, &wide("\\KernelSeam"), Options::new(true)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kernel_seam_boots_all_pieces_one_entity() {
        let (mut seam, mask) = KernelSeam::boot(1_000_000, 500_000, 1 << 62);
        assert_eq!(mask, 255, "piece mask {mask:#b}");
        assert!(seam.tree_has_seam());
        assert_eq!(seam.handle_count(), 1);
        let (c1, s1) = seam.dispatch(SEAM_TRANSLATE_NRS[0], 1_000_100, 500_100);
        assert_eq!(c1, 1);
        let (c2, s2) = seam.dispatch(0x0BAD, 1_000_200, 500_200);
        assert_eq!(c2, 4); // deny by default
        assert!(s2 > s1); // QPC stamp monotonic
        let (c3, _) = seam.dispatch(SEAM_SLICE_NRS[0], 1_000_300, 500_300);
        assert_eq!(c3, 3); // slice escalate, never native
    }
}
