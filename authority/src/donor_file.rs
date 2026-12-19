//! File SD policy helper: share-mode conflict checks, deny-write ACE
//! effects, and create-disposition handling.
//!
//! Original, std-only, self-contained. Not a filesystem and not an SD
//! parser: the caller supplies target existence/attributes, the DACL as
//! decoded ACEs, its SIDs, and handles already open; this decides
//! whether a new open proceeds, with what grant, action, and
//! information value.
//!
//! Pinned semantics (NT create behaviour):
//! * Sharing has three categories only: read = `FILE_READ_DATA`, write =
//!   `FILE_WRITE_DATA | FILE_APPEND_DATA`, delete = `DELETE`. Execute,
//!   attribute/EA access, and `FILE_DELETE_CHILD` never participate —
//!   but a handle's share mode governs later opens in those categories
//!   regardless of what that handle itself was granted, so share-none
//!   blocks any later read/write/delete open.
//! * Share conflicts are symmetric: new desired access must be shared
//!   by every existing handle, and every existing grant must be shared
//!   by the new open's share mode.
//! * DACL evaluation is deny-wins (ACE order irrelevant); null DACL
//!   grants the whole request, empty DACL grants nothing but
//!   owner-implicit rights; inherit-only ACEs skip the object itself.
//!   A deny-write ACE removes exactly the write bits it names: denying
//!   `FILE_WRITE_DATA` does not block append, and vice versa.
//! * Dispositions follow the NT table: supersede/overwrite truncate an
//!   existing file and need `DELETE` / `FILE_WRITE_DATA` granted;
//!   neither applies to a directory or read-only file; create over an
//!   existing file collides; open/overwrite of a missing file is
//!   not-found.
//! * Combined order: existence-only disposition errors, then DACL,
//!   then granted-dependent disposition rules, then sharing. A missing
//!   file has no DACL and no existing handles; authorising creation in
//!   the parent directory is the caller's job, not guessed here.
use std::fmt;

// --- File access mask ---
/// 32-bit file access mask: object-specific low bits plus standard and
/// generic rights shared by all NT object types.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FileAccess(pub u32);
impl FileAccess {
    pub const NONE: Self = Self(0);
    pub const READ_DATA: Self = Self(0x0000_0001); // LIST_DIRECTORY on a dir
    pub const WRITE_DATA: Self = Self(0x0000_0002); // ADD_FILE on a dir
    pub const APPEND_DATA: Self = Self(0x0000_0004); // ADD_SUBDIRECTORY on a dir
    pub const READ_EA: Self = Self(0x0000_0008); pub const WRITE_EA: Self = Self(0x0000_0010);
    pub const EXECUTE: Self = Self(0x0000_0020); // TRAVERSE on a dir
    pub const DELETE_CHILD: Self = Self(0x0000_0040); pub const SPECIFIC_ALL: Self = Self(0x0000_01ff);
    pub const READ_ATTRIBUTES: Self = Self(0x0000_0080);
    pub const WRITE_ATTRIBUTES: Self = Self(0x0000_0100);
    pub const DELETE: Self = Self(0x0001_0000);
    pub const READ_CONTROL: Self = Self(0x0002_0000);
    pub const WRITE_DAC: Self = Self(0x0004_0000);
    pub const WRITE_OWNER: Self = Self(0x0008_0000);
    pub const SYNCHRONIZE: Self = Self(0x0010_0000);
    pub const STANDARD_ALL: Self = Self(0x001f_0000);
    pub const ALL_ACCESS: Self = Self(0x001f_01ff);
    pub const GENERIC_ALL: Self = Self(0x1000_0000); pub const GENERIC_EXECUTE: Self = Self(0x2000_0000);
    pub const GENERIC_WRITE: Self = Self(0x4000_0000); pub const GENERIC_READ: Self = Self(0x8000_0000);
    pub const GENERIC_ANY: Self = Self(0xf000_0000);
    /// Request flag, not grantable: "grant as much as possible".
    pub const MAXIMUM_ALLOWED: Self = Self(0x0200_0000);
    pub const OWNER_IMPLICIT: Self = Self(Self::READ_CONTROL.0 | Self::WRITE_DAC.0);
    /// Data-level write bits (the sharing "write" category).
    pub const DATA_WRITE: Self = Self(Self::WRITE_DATA.0 | Self::APPEND_DATA.0);
    /// All write-flavoured specific rights; excludes DELETE/WRITE_DAC,
    /// which are control rights, not writes to the contents.
    pub const WRITE_BITS: Self = Self(
        Self::WRITE_DATA.0 | Self::APPEND_DATA.0 | Self::WRITE_EA.0 | Self::WRITE_ATTRIBUTES.0);
    pub const fn bits(self) -> u32 { self.0 }
    pub const fn is_empty(self) -> bool { self.0 == 0 }
    pub const fn contains(self, o: Self) -> bool { self.0 & o.0 == o.0 }
    pub const fn intersects(self, o: Self) -> bool { self.0 & o.0 != 0 }
    pub const fn union(self, o: Self) -> Self { Self(self.0 | o.0) }
    pub const fn intersection(self, o: Self) -> Self { Self(self.0 & o.0) }
    pub const fn difference(self, o: Self) -> Self { Self(self.0 & !o.0) }
    /// Expand generic rights via the file generic mapping.
    /// `MAXIMUM_ALLOWED` and unknown bits pass through unchanged.
    pub const fn expand_generic(self) -> Self {
        let mut out = self.0 & !Self::GENERIC_ANY.0;
        if self.0 & Self::GENERIC_READ.0 != 0 { out |= 0x0012_0089; }
        if self.0 & Self::GENERIC_WRITE.0 != 0 { out |= 0x0012_0116; }
        if self.0 & Self::GENERIC_EXECUTE.0 != 0 { out |= 0x0012_00a0; }
        if self.0 & Self::GENERIC_ALL.0 != 0 { out |= Self::ALL_ACCESS.0; }
        Self(out)
    }
    /// Sharing-category membership; generic bits expand first, so a raw
    /// desired mask works as well as an expanded grant.
    pub const fn wants_read(self) -> bool { self.expand_generic().intersects(Self::READ_DATA) }
    pub const fn wants_write(self) -> bool { self.expand_generic().intersects(Self::DATA_WRITE) }
    pub const fn wants_delete(self) -> bool { self.expand_generic().intersects(Self::DELETE) }
}
impl fmt::Debug for FileAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "FileAccess(0x{:08x})", self.0) }
}
impl std::ops::BitOr for FileAccess { type Output = Self; fn bitor(self, r: Self) -> Self { self.union(r) } }
impl std::ops::BitAnd for FileAccess { type Output = Self; fn bitand(self, r: Self) -> Self { self.intersection(r) } }
impl std::ops::Not for FileAccess { type Output = Self; fn not(self) -> Self { Self(!self.0) } }

// --- Status ---
/// NTSTATUS-shaped code; only the values this helper produces.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Status(pub u32);
impl Status {
    pub const SUCCESS: Self = Self(0x0000_0000);
    pub const INVALID_PARAMETER: Self = Self(0xc000_000d);
    pub const ACCESS_DENIED: Self = Self(0xc000_0022);
    pub const OBJECT_NAME_NOT_FOUND: Self = Self(0xc000_0034);
    pub const OBJECT_NAME_COLLISION: Self = Self(0xc000_0035);
    pub const SHARING_VIOLATION: Self = Self(0xc000_0043);
    pub const FILE_IS_A_DIRECTORY: Self = Self(0xc000_00ba);
    pub const fn is_success(self) -> bool { self.0 & 0x8000_0000 == 0 }
}
impl fmt::Debug for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "Status(0x{:08x})", self.0) }
}

// --- Share mode ---
/// `FILE_SHARE_*` bits: which later opens this handle tolerates.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ShareMode(pub u32);
impl ShareMode {
    pub const NONE: Self = Self(0); pub const READ: Self = Self(0x1);
    pub const WRITE: Self = Self(0x2); pub const DELETE: Self = Self(0x4);
    pub const ALL: Self = Self(0x7);
    /// `None` if bits outside READ|WRITE|DELETE are set.
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !Self::ALL.0 == 0 { Some(Self(bits)) } else { None }
    }
    pub const fn allows_read(self) -> bool { self.0 & Self::READ.0 != 0 }
    pub const fn allows_write(self) -> bool { self.0 & Self::WRITE.0 != 0 }
    pub const fn allows_delete(self) -> bool { self.0 & Self::DELETE.0 != 0 }
}
impl fmt::Debug for ShareMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "ShareMode(0x{:x})", self.0) }
}
impl std::ops::BitOr for ShareMode { type Output = Self; fn bitor(self, r: Self) -> Self { Self(self.0 | r.0) } }

/// One already-open handle on the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OpenHandle { pub granted: FileAccess, pub share: ShareMode }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShareCategory { Read, Write, Delete }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictDirection {
    /// New desired access is not shared by an existing handle.
    NewDesiredNotSharedByExisting,
    /// An existing grant is not shared by the new open.
    ExistingGrantNotSharedByNew,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShareConflict {
    /// Index into the existing-handle slice; `None` from aggregate
    /// `ShareState` counts, which have no individual handles.
    pub existing_index: Option<usize>,
    pub category: ShareCategory,
    pub direction: ConflictDirection,
}
const CATEGORIES: [ShareCategory; 3] =
    [ShareCategory::Read, ShareCategory::Write, ShareCategory::Delete];
fn wants(access: FileAccess, c: ShareCategory) -> bool {
    match c {
        ShareCategory::Read => access.wants_read(),
        ShareCategory::Write => access.wants_write(),
        ShareCategory::Delete => access.wants_delete(),
    }
}
fn allows(share: ShareMode, c: ShareCategory) -> bool {
    match c {
        ShareCategory::Read => share.allows_read(),
        ShareCategory::Write => share.allows_write(),
        ShareCategory::Delete => share.allows_delete(),
    }
}

/// Check a new open against every existing handle. Order is pinned:
/// handles in slice order, categories read/write/delete, and within a
/// category new-desired before existing-grant.
pub fn check_share_access(
    existing: &[OpenHandle], desired: FileAccess, share: ShareMode,
) -> Result<(), ShareConflict> {
    for (index, handle) in existing.iter().enumerate() {
        for category in CATEGORIES {
            if wants(desired, category) && !allows(handle.share, category) {
                return Err(ShareConflict { existing_index: Some(index), category,
                    direction: ConflictDirection::NewDesiredNotSharedByExisting });
            }
            if wants(handle.granted, category) && !allows(share, category) {
                return Err(ShareConflict { existing_index: Some(index), category,
                    direction: ConflictDirection::ExistingGrantNotSharedByNew });
            }
        }
    }
    Ok(())
}

/// Aggregate sharing counts for one file, in the shape of NT's
/// `SHARE_ACCESS`. Equivalent to `check_share_access` over the handles.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ShareState {
    open_count: u32, readers: u32, writers: u32, deleters: u32,
    shared_read: u32, shared_write: u32, shared_delete: u32,
}
impl ShareState {
    pub fn new() -> Self { Self::default() }
    pub fn open_count(&self) -> u32 { self.open_count }
    pub fn readers(&self) -> u32 { self.readers }
    pub fn writers(&self) -> u32 { self.writers }
    pub fn deleters(&self) -> u32 { self.deleters }
    fn holders(&self, c: ShareCategory) -> u32 {
        match c { ShareCategory::Read => self.readers,
                  ShareCategory::Write => self.writers,
                  ShareCategory::Delete => self.deleters }
    }
    fn sharers(&self, c: ShareCategory) -> u32 {
        match c { ShareCategory::Read => self.shared_read,
                  ShareCategory::Write => self.shared_write,
                  ShareCategory::Delete => self.shared_delete }
    }
    pub fn check(&self, desired: FileAccess, share: ShareMode) -> Result<(), ShareConflict> {
        for category in CATEGORIES {
            // Some handle withholds the category iff not all share it.
            if wants(desired, category) && self.sharers(category) < self.open_count {
                return Err(ShareConflict { existing_index: None, category,
                    direction: ConflictDirection::NewDesiredNotSharedByExisting });
            }
            if self.holders(category) > 0 && !allows(share, category) {
                return Err(ShareConflict { existing_index: None, category,
                    direction: ConflictDirection::ExistingGrantNotSharedByNew });
            }
        }
        Ok(())
    }
    /// Check, then record the handle. On conflict nothing changes.
    pub fn add(&mut self, granted: FileAccess, share: ShareMode) -> Result<(), ShareConflict> {
        self.check(granted, share)?;
        self.open_count += 1;
        if granted.wants_read() { self.readers += 1; }
        if granted.wants_write() { self.writers += 1; }
        if granted.wants_delete() { self.deleters += 1; }
        if share.allows_read() { self.shared_read += 1; }
        if share.allows_write() { self.shared_write += 1; }
        if share.allows_delete() { self.shared_delete += 1; }
        Ok(())
    }
    /// Record a close. `false` (state unchanged) if the described
    /// handle cannot be present — caller bug reported, not papered over.
    pub fn remove(&mut self, granted: FileAccess, share: ShareMode) -> bool {
        let ok = self.open_count > 0
            && (!granted.wants_read() || self.readers > 0)
            && (!granted.wants_write() || self.writers > 0)
            && (!granted.wants_delete() || self.deleters > 0)
            && (!share.allows_read() || self.shared_read > 0)
            && (!share.allows_write() || self.shared_write > 0)
            && (!share.allows_delete() || self.shared_delete > 0);
        if !ok { return false; }
        self.open_count -= 1;
        if granted.wants_read() { self.readers -= 1; }
        if granted.wants_write() { self.writers -= 1; }
        if granted.wants_delete() { self.deleters -= 1; }
        if share.allows_read() { self.shared_read -= 1; }
        if share.allows_write() { self.shared_write -= 1; }
        if share.allows_delete() { self.shared_delete -= 1; }
        true
    }
}

// --- DACL / deny-write ACE evaluation ---
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AceKind { Allow, Deny }

/// ACE inheritance flags.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AceFlags(pub u32);
impl AceFlags {
    pub const NONE: Self = Self(0); pub const OBJECT_INHERIT: Self = Self(0x01);
    pub const CONTAINER_INHERIT: Self = Self(0x02); pub const NO_PROPAGATE: Self = Self(0x04);
    pub const INHERIT_ONLY: Self = Self(0x08); pub const INHERITED: Self = Self(0x10);
    /// Inherit-only ACEs govern children, not the carrying object.
    pub const fn applies_to_self(self) -> bool { self.0 & Self::INHERIT_ONLY.0 == 0 }
    /// Flags carried onto a child, or `None` if not propagating to that
    /// kind of child. The child copy applies to the child itself unless
    /// `NO_PROPAGATE`, which makes it inherit-only and strips inherit
    /// bits so it stops there.
    pub const fn child_flags(self, child_is_directory: bool) -> Option<Self> {
        let needed = if child_is_directory { Self::CONTAINER_INHERIT.0 }
                     else { Self::OBJECT_INHERIT.0 };
        if self.0 & needed == 0 { return None; }
        let mut out = (self.0 & !Self::INHERIT_ONLY.0) | Self::INHERITED.0;
        if self.0 & Self::NO_PROPAGATE.0 != 0 {
            out = (out & !(Self::OBJECT_INHERIT.0 | Self::CONTAINER_INHERIT.0
                           | Self::NO_PROPAGATE.0)) | Self::INHERIT_ONLY.0;
        }
        Some(Self(out))
    }
}
impl fmt::Debug for AceFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "AceFlags(0x{:02x})", self.0) }
}
impl std::ops::BitOr for AceFlags { type Output = Self; fn bitor(self, r: Self) -> Self { Self(self.0 | r.0) } }

/// One decoded DACL entry. `trustee` is a SID string in the caller's
/// canonical form; matching against principals is exact equality.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ace { pub kind: AceKind, pub trustee: String, pub mask: FileAccess, pub flags: AceFlags }
impl Ace {
    pub fn allow(trustee: &str, mask: FileAccess) -> Self {
        Self { kind: AceKind::Allow, trustee: trustee.into(), mask, flags: AceFlags::NONE }
    }
    pub fn deny(trustee: &str, mask: FileAccess) -> Self {
        Self { kind: AceKind::Deny, trustee: trustee.into(), mask, flags: AceFlags::NONE }
    }
    pub fn with_flags(mut self, flags: AceFlags) -> Self { self.flags = flags; self }
}

/// The caller: every SID in its token (user plus groups), and ownership.
#[derive(Clone, Copy, Debug)]
pub struct Principal<'a> { pub sids: &'a [&'a str], pub is_owner: bool }
impl<'a> Principal<'a> {
    pub fn new(sids: &'a [&'a str]) -> Self { Self { sids, is_owner: false } }
    pub fn owner(sids: &'a [&'a str]) -> Self { Self { sids, is_owner: true } }
    fn matches(&self, trustee: &str) -> bool { self.sids.iter().any(|s| *s == trustee) }
}

/// DACL check outcome. `requested` is effective (generic-expanded;
/// `ALL_ACCESS` for `MAXIMUM_ALLOWED`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccessDecision {
    pub requested: FileAccess,
    pub granted: FileAccess,
    /// Requested bits a matching deny ACE named, allow ACE or not.
    pub denied_by_deny: FileAccess,
    /// Requested bits not granted, for any reason.
    pub ungranted: FileAccess,
}
impl AccessDecision {
    /// Every requested bit granted. Zero request (metadata open) is
    /// fully granted with an empty grant.
    pub fn is_fully_granted(&self) -> bool { self.ungranted.is_empty() }
}

/// Deny-wins DACL evaluation. `None` = null DACL (grant whole request);
/// `Some(&[])` = empty DACL (nothing but owner-implicit rights, still
/// subject to deny ACEs). Generic bits in ACE masks expand.
pub fn evaluate_file_access(
    dacl: Option<&[Ace]>, principal: Principal<'_>, desired: FileAccess,
) -> AccessDecision {
    let expanded = desired.expand_generic();
    let requested = if expanded.intersects(FileAccess::MAXIMUM_ALLOWED) {
        FileAccess::ALL_ACCESS
    } else { expanded.difference(FileAccess::MAXIMUM_ALLOWED) };
    let Some(aces) = dacl else {
        return AccessDecision { requested, granted: requested,
            denied_by_deny: FileAccess::NONE, ungranted: FileAccess::NONE };
    };
    let (mut allowed, mut denied) = (FileAccess::NONE, FileAccess::NONE);
    for ace in aces {
        if !ace.flags.applies_to_self() || !principal.matches(&ace.trustee) { continue; }
        match ace.kind {
            AceKind::Allow => allowed = allowed.union(ace.mask.expand_generic()),
            AceKind::Deny => denied = denied.union(ace.mask.expand_generic()),
        }
    }
    if principal.is_owner { allowed = allowed.union(FileAccess::OWNER_IMPLICIT); }
    let granted = requested.intersection(allowed).difference(denied);
    AccessDecision { requested, granted,
        denied_by_deny: requested.intersection(denied),
        ungranted: requested.difference(granted) }
}

/// What a decision means for writing, and whether overwrite (needs
/// `FILE_WRITE_DATA` granted) can proceed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WriteEffect {
    pub granted_write: FileAccess,
    pub blocked_write: FileAccess,
    pub can_write_data: bool,
    pub can_append_data: bool,
    pub can_write_ea: bool,
    pub can_write_attributes: bool,
    pub overwrite_possible: bool,
}
pub fn write_effect(decision: &AccessDecision) -> WriteEffect {
    let g = decision.granted.intersection(FileAccess::WRITE_BITS);
    WriteEffect {
        granted_write: g,
        blocked_write: decision.denied_by_deny.intersection(FileAccess::WRITE_BITS),
        can_write_data: g.contains(FileAccess::WRITE_DATA),
        can_append_data: g.contains(FileAccess::APPEND_DATA),
        can_write_ea: g.contains(FileAccess::WRITE_EA),
        can_write_attributes: g.contains(FileAccess::WRITE_ATTRIBUTES),
        overwrite_possible: g.contains(FileAccess::WRITE_DATA),
    }
}
/// Evaluate and summarise the write side in one call.
pub fn evaluate_write_access(
    dacl: Option<&[Ace]>, principal: Principal<'_>, desired: FileAccess,
) -> WriteEffect {
    write_effect(&evaluate_file_access(dacl, principal, desired))
}

// --- Disposition ---
/// `FILE_*` create dispositions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Disposition { Supersede = 0, Open = 1, Create = 2, OpenIf = 3, Overwrite = 4, OverwriteIf = 5 }
impl Disposition {
    pub const fn from_u32(value: u32) -> Option<Self> {
        Some(match value {
            0 => Self::Supersede, 1 => Self::Open, 2 => Self::Create,
            3 => Self::OpenIf, 4 => Self::Overwrite, 5 => Self::OverwriteIf,
            _ => return None,
        })
    }
    pub const fn as_u32(self) -> u32 { self as u32 }
    pub const fn creates_if_missing(self) -> bool {
        matches!(self, Self::Supersede | Self::Create | Self::OpenIf | Self::OverwriteIf)
    }
    pub const fn truncates_if_exists(self) -> bool {
        matches!(self, Self::Supersede | Self::Overwrite | Self::OverwriteIf)
    }
}

/// `FILE_*` information values reported from a create. `Exists` /
/// `DoesNotExist` come only from existence probes, never from here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Information { Superseded = 0, Opened = 1, Created = 2, Overwritten = 3, Exists = 4, DoesNotExist = 5 }
impl Information { pub const fn as_u32(self) -> u32 { self as u32 } }

/// What the caller knows about the target path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TargetState { pub exists: bool, pub is_directory: bool, pub read_only: bool }
impl TargetState {
    pub const fn missing() -> Self { Self { exists: false, is_directory: false, read_only: false } }
    pub const fn file(read_only: bool) -> Self { Self { exists: true, is_directory: false, read_only } }
    pub const fn directory() -> Self { Self { exists: true, is_directory: true, read_only: false } }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DispositionAction {
    OpenExisting,
    CreateNew,
    /// Truncate to zero, keeping the file and its SD.
    TruncateExisting,
    /// Replace contents under supersede semantics.
    SupersedeExisting,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DispositionOutcome {
    pub action: DispositionAction, pub information: Information,
    pub truncate: bool, pub created: bool,
}

/// Errors decidable from existence alone, before any access check.
pub fn existence_error(disposition: Disposition, target: TargetState) -> Option<Status> {
    match (disposition, target.exists) {
        (Disposition::Open | Disposition::Overwrite, false) => Some(Status::OBJECT_NAME_NOT_FOUND),
        (Disposition::Create, true) => Some(Status::OBJECT_NAME_COLLISION),
        _ => None,
    }
}

/// Full disposition decision; `granted` unused for a missing file.
/// Truncating dispositions check, in order: directory, read-only,
/// required granted right (`DELETE` supersede, `WRITE_DATA` overwrite).
pub fn decide_disposition(
    disposition: Disposition, target: TargetState, granted: FileAccess,
) -> Result<DispositionOutcome, Status> {
    if let Some(status) = existence_error(disposition, target) { return Err(status); }
    if !target.exists {
        return Ok(DispositionOutcome { action: DispositionAction::CreateNew,
            information: Information::Created, truncate: false, created: true });
    }
    match disposition {
        Disposition::Open | Disposition::OpenIf => Ok(DispositionOutcome {
            action: DispositionAction::OpenExisting, information: Information::Opened,
            truncate: false, created: false }),
        Disposition::Create => unreachable!("existence_error handled create-on-existing"),
        Disposition::Supersede | Disposition::Overwrite | Disposition::OverwriteIf => {
            if target.is_directory { return Err(Status::FILE_IS_A_DIRECTORY); }
            if target.read_only { return Err(Status::ACCESS_DENIED); }
            let (required, action, information) = if disposition == Disposition::Supersede {
                (FileAccess::DELETE, DispositionAction::SupersedeExisting, Information::Superseded)
            } else {
                (FileAccess::WRITE_DATA, DispositionAction::TruncateExisting, Information::Overwritten)
            };
            if !granted.contains(required) { return Err(Status::ACCESS_DENIED); }
            Ok(DispositionOutcome { action, information, truncate: true, created: false })
        }
    }
}

// --- Combined open policy ---
pub struct OpenRequest<'a> {
    pub disposition: Disposition,
    pub desired: FileAccess,
    pub share: ShareMode,
    pub target: TargetState,
    /// Existing file's DACL; ignored when the target does not exist.
    pub dacl: Option<&'a [Ace]>,
    pub principal: Principal<'a>,
    /// Handles already open; ignored when the target does not exist.
    pub existing: &'a [OpenHandle],
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OpenOutcome {
    pub granted: FileAccess, pub action: DispositionAction,
    pub information: Information, pub truncate: bool, pub created: bool,
    pub share: ShareMode,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OpenError {
    pub status: Status,
    /// Requested bits the DACL did not grant; empty for other errors.
    pub denied_bits: FileAccess,
    pub share_conflict: Option<ShareConflict>,
}
impl OpenError {
    fn plain(status: Status) -> Self {
        Self { status, denied_bits: FileAccess::NONE, share_conflict: None }
    }
}

/// Decide a whole open: disposition existence, DACL (deny-write ACEs
/// included), truncating-disposition rules, then sharing. Sharing is
/// checked against the *granted* access, so a `MAXIMUM_ALLOWED` open
/// granted write must share write with existing readers. A zero-access
/// metadata open still participates in sharing via its share mode.
pub fn open_policy(request: &OpenRequest<'_>) -> Result<OpenOutcome, OpenError> {
    if let Some(status) = existence_error(request.disposition, request.target) {
        return Err(OpenError::plain(status));
    }
    let granted = if request.target.exists {
        let decision = evaluate_file_access(request.dacl, request.principal, request.desired);
        if !decision.is_fully_granted() {
            return Err(OpenError { status: Status::ACCESS_DENIED,
                denied_bits: decision.ungranted, share_conflict: None });
        }
        decision.granted
    } else {
        // No file, no DACL: grant is the expanded request; parent-dir
        // authorisation is the caller's concern.
        let expanded = request.desired.expand_generic();
        if expanded.intersects(FileAccess::MAXIMUM_ALLOWED) { FileAccess::ALL_ACCESS }
        else { expanded.difference(FileAccess::MAXIMUM_ALLOWED) }
    };
    let outcome = decide_disposition(request.disposition, request.target, granted)
        .map_err(OpenError::plain)?;
    if request.target.exists {
        check_share_access(request.existing, granted, request.share).map_err(|conflict| {
            OpenError { status: Status::SHARING_VIOLATION,
                denied_bits: FileAccess::NONE, share_conflict: Some(conflict) }
        })?;
    }
    Ok(OpenOutcome { granted, action: outcome.action, information: outcome.information,
        truncate: outcome.truncate, created: outcome.created, share: request.share })
}

// --- Tests: every case runs 5 cycles, pinning determinism. ---
#[cfg(test)]
mod tests {
    use super::*;
    const CYCLES: usize = 5;
    const ALICE: &str = "S-1-5-21-1-2-3-1001";
    const BOB: &str = "S-1-5-21-1-2-3-1002";
    const EVERYONE: &str = "S-1-1-0";
    const READ: FileAccess = FileAccess::READ_DATA;
    const WRITE: FileAccess = FileAccess::WRITE_DATA;
    const APPEND: FileAccess = FileAccess::APPEND_DATA;
    fn alice() -> Principal<'static> { Principal::new(&[ALICE, EVERYONE]) }
    fn handle(granted: FileAccess, share: ShareMode) -> OpenHandle { OpenHandle { granted, share } }

    #[test]
    fn generic_expansion_matches_file_mapping() {
        for _ in 0..CYCLES {
            assert_eq!(FileAccess::GENERIC_READ.expand_generic().bits(), 0x0012_0089);
            assert_eq!(FileAccess::GENERIC_WRITE.expand_generic().bits(), 0x0012_0116);
            assert_eq!(FileAccess::GENERIC_EXECUTE.expand_generic().bits(), 0x0012_00a0);
            assert_eq!(FileAccess::GENERIC_ALL.expand_generic(), FileAccess::ALL_ACCESS);
            let both = (FileAccess::GENERIC_READ | FileAccess::GENERIC_WRITE).expand_generic();
            assert!(both.contains(READ | WRITE | APPEND) && !both.intersects(FileAccess::GENERIC_ANY));
            let raw = FileAccess::DELETE | FileAccess::MAXIMUM_ALLOWED;
            assert_eq!(raw.expand_generic(), raw); // non-generic bits pass through
        }
    }
    #[test]
    fn share_read_conflict_both_directions() {
        for _ in 0..CYCLES {
            // Existing reader withholds read-sharing: new reader blocked.
            let existing = [handle(READ, ShareMode::WRITE | ShareMode::DELETE)];
            let err = check_share_access(&existing, READ, ShareMode::ALL).unwrap_err();
            assert_eq!((err.category, err.existing_index), (ShareCategory::Read, Some(0)));
            assert_eq!(err.direction, ConflictDirection::NewDesiredNotSharedByExisting);
            // Existing shares read, new open shares nothing: its grant
            // is not shared by the new open.
            let existing = [handle(READ, ShareMode::ALL)];
            let err = check_share_access(&existing, READ, ShareMode::NONE).unwrap_err();
            assert_eq!(err.direction, ConflictDirection::ExistingGrantNotSharedByNew);
            assert!(check_share_access(&existing, READ, ShareMode::READ).is_ok());
        }
    }
    #[test]
    fn share_write_covers_append_not_attributes_or_execute() {
        for _ in 0..CYCLES {
            let writer = [handle(WRITE, ShareMode::READ | ShareMode::DELETE)];
            // Append is write for sharing; GENERIC_WRITE counts too.
            assert_eq!(check_share_access(&writer, APPEND, ShareMode::ALL).unwrap_err().category,
                       ShareCategory::Write);
            assert!(check_share_access(&writer, FileAccess::GENERIC_WRITE, ShareMode::ALL).is_err());
            // Attribute/EA writes and execute are not sharing categories.
            let attr = FileAccess::WRITE_ATTRIBUTES | FileAccess::WRITE_EA | FileAccess::EXECUTE;
            assert!(check_share_access(&writer, attr, ShareMode::WRITE).is_ok());
            // A grant of only execute/attributes blocks nobody — provided
            // its share mode tolerates the new open. Share-none would
            // block regardless of grant (see header).
            let exec_only = [handle(attr, ShareMode::ALL)];
            assert!(check_share_access(&exec_only, READ | WRITE, ShareMode::NONE).is_ok());
            let share_none = [handle(attr, ShareMode::NONE)];
            assert!(check_share_access(&share_none, READ, ShareMode::ALL).is_err());
        }
    }
    #[test]
    fn share_delete_is_delete_right_not_delete_child() {
        for _ in 0..CYCLES {
            let deleter = [handle(FileAccess::DELETE, ShareMode::READ | ShareMode::WRITE)];
            assert_eq!(check_share_access(&deleter, FileAccess::DELETE, ShareMode::ALL)
                           .unwrap_err().category, ShareCategory::Delete);
            let sharing = [handle(FileAccess::DELETE, ShareMode::ALL)];
            assert!(check_share_access(&sharing, FileAccess::DELETE, ShareMode::DELETE).is_ok());
            // DELETE_CHILD grant is not a delete-category grant.
            let child = [handle(FileAccess::DELETE_CHILD, ShareMode::ALL)];
            assert!(check_share_access(&child, READ, ShareMode::NONE).is_ok());
        }
    }
    #[test]
    fn share_conflict_reports_first_handle() {
        for _ in 0..CYCLES {
            let existing = [handle(READ, ShareMode::ALL),
                            handle(WRITE, ShareMode::READ)]; // withholds write
            let err = check_share_access(&existing, WRITE, ShareMode::ALL).unwrap_err();
            assert_eq!((err.existing_index, err.category), (Some(1), ShareCategory::Write));
            assert!(check_share_access(&[], READ | WRITE | FileAccess::DELETE, ShareMode::NONE).is_ok());
            assert_eq!(ShareMode::from_bits(0x8), None);
            assert_eq!(ShareMode::from_bits(0x7), Some(ShareMode::ALL));
        }
    }
    #[test]
    fn share_state_matches_slice_check_and_tracks_counts() {
        for _ in 0..CYCLES {
            let mut state = ShareState::new();
            state.add(READ, ShareMode::ALL).unwrap();
            state.add(WRITE, ShareMode::READ | ShareMode::DELETE).unwrap();
            assert_eq!(state.open_count(), 2);
            assert_eq!((state.readers(), state.writers(), state.deleters()), (1, 1, 0));
            let err = state.check(WRITE, ShareMode::ALL).unwrap_err();
            assert_eq!((err.existing_index, err.category), (None, ShareCategory::Write));
            assert!(state.add(WRITE, ShareMode::ALL).is_err() && state.open_count() == 2);
            assert!(state.remove(WRITE, ShareMode::READ | ShareMode::DELETE));
            assert!(state.add(APPEND, ShareMode::ALL).is_ok() && state.writers() == 1);
            assert!(!state.remove(FileAccess::DELETE, ShareMode::ALL)); // not present
            assert_eq!(state.open_count(), 2);
        }
    }
    #[test]
    fn deny_write_ace_blocks_write_not_read() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS), Ace::deny(ALICE, WRITE)];
            let d = evaluate_file_access(Some(&dacl), alice(), READ | WRITE | APPEND);
            assert_eq!((d.granted, d.denied_by_deny, d.ungranted), (READ | APPEND, WRITE, WRITE));
            let effect = write_effect(&d);
            assert!(!effect.can_write_data && effect.can_append_data && !effect.overwrite_possible);
            assert_eq!(effect.blocked_write, WRITE);
            let bob = Principal::new(&[BOB, EVERYONE]); // untouched by Alice's deny
            assert!(evaluate_file_access(Some(&dacl), bob, READ | WRITE).is_fully_granted());
        }
    }
    #[test]
    fn deny_append_and_deny_generic_write_are_distinct() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS), Ace::deny(ALICE, APPEND)];
            let effect = evaluate_write_access(Some(&dacl), alice(), WRITE | APPEND);
            assert!(effect.can_write_data && !effect.can_append_data && effect.overwrite_possible);
            // Deny GENERIC_WRITE expands to every write bit.
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS),
                        Ace::deny(ALICE, FileAccess::GENERIC_WRITE)];
            let effect = evaluate_write_access(Some(&dacl), alice(), FileAccess::WRITE_BITS | READ);
            assert_eq!(effect.granted_write, FileAccess::NONE);
            assert_eq!(effect.blocked_write, FileAccess::WRITE_BITS);
        }
    }
    #[test]
    fn null_dacl_grants_all_empty_dacl_grants_nothing() {
        for _ in 0..CYCLES {
            let d = evaluate_file_access(None, alice(), READ | WRITE);
            assert!(d.is_fully_granted() && d.granted == READ | WRITE);
            let d = evaluate_file_access(Some(&[]), alice(), READ | WRITE);
            assert_eq!((d.granted, d.ungranted, d.denied_by_deny),
                       (FileAccess::NONE, READ | WRITE, FileAccess::NONE));
            let d = evaluate_file_access(Some(&[]), alice(), FileAccess::NONE);
            assert!(d.is_fully_granted() && d.granted.is_empty()); // metadata open
        }
    }
    #[test]
    fn inherit_only_deny_write_skips_self_applies_to_child() {
        for _ in 0..CYCLES {
            let flags = AceFlags::OBJECT_INHERIT | AceFlags::INHERIT_ONLY;
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS),
                        Ace::deny(ALICE, WRITE).with_flags(flags)];
            assert!(evaluate_file_access(Some(&dacl), alice(), WRITE).is_fully_granted());
            let child = flags.child_flags(false).unwrap();
            assert!(child.applies_to_self() && child.0 & AceFlags::INHERITED.0 != 0);
            let child_dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS),
                              Ace::deny(ALICE, WRITE).with_flags(child)];
            assert_eq!(evaluate_file_access(Some(&child_dacl), alice(), WRITE).granted,
                       FileAccess::NONE);
            assert_eq!(flags.child_flags(true), None); // no container-inherit
            let np = (AceFlags::CONTAINER_INHERIT | AceFlags::NO_PROPAGATE)
                .child_flags(true).unwrap();
            assert!(!np.applies_to_self() && np.child_flags(true).is_none());
        }
    }
    #[test]
    fn owner_implicit_rights_still_subject_to_deny() {
        for _ in 0..CYCLES {
            let owner = Principal::owner(&[ALICE]);
            let d = evaluate_file_access(Some(&[]), owner,
                FileAccess::READ_CONTROL | FileAccess::WRITE_DAC | WRITE);
            assert_eq!((d.granted, d.ungranted), (FileAccess::OWNER_IMPLICIT, WRITE));
            let dacl = [Ace::deny(ALICE, FileAccess::WRITE_DAC)];
            let d = evaluate_file_access(Some(&dacl), owner, FileAccess::WRITE_DAC);
            assert_eq!((d.granted, d.denied_by_deny), (FileAccess::NONE, FileAccess::WRITE_DAC));
        }
    }
    #[test]
    fn maximum_allowed_grants_all_minus_deny_write() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS),
                        Ace::deny(ALICE, FileAccess::DATA_WRITE)];
            let d = evaluate_file_access(Some(&dacl), alice(), FileAccess::MAXIMUM_ALLOWED);
            assert_eq!(d.requested, FileAccess::ALL_ACCESS);
            assert_eq!(d.granted, FileAccess::ALL_ACCESS.difference(FileAccess::DATA_WRITE));
            assert!(!write_effect(&d).overwrite_possible);
            let d = evaluate_file_access(None, alice(), FileAccess::MAXIMUM_ALLOWED);
            assert!(d.is_fully_granted() && d.granted == FileAccess::ALL_ACCESS);
        }
    }
    #[test]
    fn disposition_table_exists_and_missing() {
        // (disposition, exists) -> information or status, full grant.
        let cases: [(Disposition, bool, Result<Information, Status>); 12] = [
            (Disposition::Supersede, true, Ok(Information::Superseded)),
            (Disposition::Supersede, false, Ok(Information::Created)),
            (Disposition::Open, true, Ok(Information::Opened)),
            (Disposition::Open, false, Err(Status::OBJECT_NAME_NOT_FOUND)),
            (Disposition::Create, true, Err(Status::OBJECT_NAME_COLLISION)),
            (Disposition::Create, false, Ok(Information::Created)),
            (Disposition::OpenIf, true, Ok(Information::Opened)),
            (Disposition::OpenIf, false, Ok(Information::Created)),
            (Disposition::Overwrite, true, Ok(Information::Overwritten)),
            (Disposition::Overwrite, false, Err(Status::OBJECT_NAME_NOT_FOUND)),
            (Disposition::OverwriteIf, true, Ok(Information::Overwritten)),
            (Disposition::OverwriteIf, false, Ok(Information::Created)),
        ];
        for _ in 0..CYCLES {
            for (disposition, exists, expected) in cases {
                let target = if exists { TargetState::file(false) } else { TargetState::missing() };
                let got = decide_disposition(disposition, target, FileAccess::ALL_ACCESS)
                    .map(|o| o.information);
                assert_eq!(got, expected, "{disposition:?} exists={exists}");
            }
            assert_eq!(Disposition::from_u32(6), None);
            assert_eq!(Disposition::from_u32(0), Some(Disposition::Supersede));
            assert!(Disposition::OverwriteIf.truncates_if_exists());
            assert!(Disposition::OpenIf.creates_if_missing() && !Disposition::Open.creates_if_missing());
        }
    }
    #[test]
    fn truncating_dispositions_need_rights_and_plain_file() {
        for _ in 0..CYCLES {
            let file = TargetState::file(false);
            // Overwrite needs WRITE_DATA; append is not enough.
            assert_eq!(decide_disposition(Disposition::Overwrite, file, READ | APPEND),
                       Err(Status::ACCESS_DENIED));
            let ok = decide_disposition(Disposition::Overwrite, file, WRITE).unwrap();
            assert!(ok.truncate && !ok.created && ok.action == DispositionAction::TruncateExisting);
            // Supersede needs DELETE; write alone is not enough.
            assert_eq!(decide_disposition(Disposition::Supersede, file, WRITE),
                       Err(Status::ACCESS_DENIED));
            let ok = decide_disposition(Disposition::Supersede, file, FileAccess::DELETE).unwrap();
            assert_eq!(ok.action, DispositionAction::SupersedeExisting);
            assert_eq!(decide_disposition(Disposition::OverwriteIf, TargetState::file(true),
                           FileAccess::ALL_ACCESS), Err(Status::ACCESS_DENIED)); // read-only
            assert_eq!(decide_disposition(Disposition::Supersede, TargetState::directory(),
                           FileAccess::ALL_ACCESS), Err(Status::FILE_IS_A_DIRECTORY));
            assert!(decide_disposition(Disposition::Open, TargetState::directory(), READ).is_ok());
            assert!(decide_disposition(Disposition::Open, TargetState::file(true), READ).is_ok());
        }
    }
    #[test]
    fn combined_deny_write_blocks_overwrite_before_sharing() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS), Ace::deny(ALICE, WRITE)];
            // Existing writer also withholds write-sharing; DACL wins.
            let existing = [handle(WRITE, ShareMode::READ)];
            let request = OpenRequest { disposition: Disposition::Overwrite, desired: WRITE,
                share: ShareMode::ALL, target: TargetState::file(false), dacl: Some(&dacl),
                principal: alice(), existing: &existing };
            let err = open_policy(&request).unwrap_err();
            assert_eq!((err.status, err.denied_bits, err.share_conflict),
                       (Status::ACCESS_DENIED, WRITE, None));
            // Same file opens for read beside that writer.
            let request = OpenRequest { desired: READ, disposition: Disposition::Open, ..request };
            let ok = open_policy(&request).unwrap();
            assert_eq!((ok.granted, ok.information), (READ, Information::Opened));
        }
    }
    #[test]
    fn combined_sharing_violation_and_success() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS)];
            let existing = [handle(READ, ShareMode::READ | ShareMode::DELETE)];
            let base = OpenRequest { disposition: Disposition::Open, desired: WRITE,
                share: ShareMode::ALL, target: TargetState::file(false), dacl: Some(&dacl),
                principal: alice(), existing: &existing };
            let err = open_policy(&base).unwrap_err();
            assert_eq!(err.status, Status::SHARING_VIOLATION);
            assert_eq!(err.share_conflict.unwrap().category, ShareCategory::Write);
            let existing = [handle(READ, ShareMode::ALL)]; // reader shares write
            assert_eq!(open_policy(&OpenRequest { existing: &existing, ..base }).unwrap().granted,
                       WRITE);
            // Zero-access share-none open still conflicts with a writer.
            let existing = [handle(WRITE, ShareMode::ALL)];
            let request = OpenRequest { desired: FileAccess::NONE, share: ShareMode::NONE,
                existing: &existing, ..base };
            let err = open_policy(&request).unwrap_err();
            assert_eq!(err.status, Status::SHARING_VIOLATION);
            assert_eq!(err.share_conflict.unwrap().direction,
                       ConflictDirection::ExistingGrantNotSharedByNew);
        }
    }
    #[test]
    fn combined_create_and_open_if_on_missing_file() {
        for _ in 0..CYCLES {
            // Deny-all DACL is meaningless for a nonexistent file.
            let dacl = [Ace::deny(ALICE, FileAccess::ALL_ACCESS)];
            let request = OpenRequest { disposition: Disposition::Create,
                desired: FileAccess::GENERIC_WRITE, share: ShareMode::NONE,
                target: TargetState::missing(), dacl: Some(&dacl), principal: alice(),
                existing: &[] };
            let ok = open_policy(&request).unwrap();
            assert!(ok.created && !ok.truncate && ok.information == Information::Created);
            assert!(ok.granted.contains(WRITE | APPEND));
            let allow = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS)];
            let request = OpenRequest { disposition: Disposition::OpenIf,
                target: TargetState::file(false), dacl: Some(&allow), ..request };
            let ok = open_policy(&request).unwrap();
            assert!(!ok.created && ok.information == Information::Opened);
            let request = OpenRequest { disposition: Disposition::Create, ..request };
            assert_eq!(open_policy(&request).unwrap_err().status, Status::OBJECT_NAME_COLLISION);
        }
    }
    #[test]
    fn combined_overwrite_success_truncates_readonly_refused() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(ALICE, READ | WRITE)];
            let request = OpenRequest { disposition: Disposition::OverwriteIf,
                desired: READ | WRITE, share: ShareMode::READ, target: TargetState::file(false),
                dacl: Some(&dacl), principal: alice(), existing: &[] };
            let ok = open_policy(&request).unwrap();
            assert!(ok.truncate && !ok.created && ok.information == Information::Overwritten);
            assert_eq!(ok.action, DispositionAction::TruncateExisting);
            // DACL grants write, but read-only target refuses truncation.
            let request = OpenRequest { target: TargetState::file(true), ..request };
            let err = open_policy(&request).unwrap_err();
            assert_eq!((err.status, err.denied_bits), (Status::ACCESS_DENIED, FileAccess::NONE));
        }
    }
    #[test]
    fn decisions_are_deterministic_across_cycles() {
        let dacl = [Ace::allow(EVERYONE, FileAccess::ALL_ACCESS), Ace::deny(ALICE, WRITE)];
        let existing = [handle(READ, ShareMode::ALL)];
        let mut first = None;
        for _ in 0..CYCLES {
            let request = OpenRequest { disposition: Disposition::Open, desired: READ | APPEND,
                share: ShareMode::ALL, target: TargetState::file(false), dacl: Some(&dacl),
                principal: alice(), existing: &existing };
            let outcome = open_policy(&request).unwrap();
            match first { None => first = Some(outcome), Some(prev) => assert_eq!(prev, outcome) }
        }
    }
}
