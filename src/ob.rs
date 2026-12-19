//! Object manager core: handle table, object types, named-object directory.
//!
//! The seam everything else touches. NT objects are reference-counted,
//! named objects live in a directory tree, and handles are per-process
//! indices into a handle table. This is the smallest object manager real
//! NT code can use: create/open by name, duplicate, close, and the Ob*
//! API the rest of the hosted core (registry, device objects, files)
//! will call.
//!
//! NT semantics implemented here:
//! - Handles are multiples of 4, handed out from OB_HANDLE_BASE
//!   (0x1000_0000). The base keeps ob handles disjoint from the host
//!   fds the dispatcher already uses as file handles, so NtClose can
//!   tell them apart without changing the fd path.
//! - Objects are reference-counted with Arc; the handle table and the
//!   directory each hold a reference. A named object is temporary: when
//!   the last handle closes, its directory entry is removed and the
//!   object is freed (OBJ_PERMANENT is not implemented yet).
//! - Names are case-insensitive (NT object names are). Lookup keys are
//!   lowercased; the object keeps its original-case full path.
//! - Paths resolve from the root: `\??` (DOS devices) and
//!   `\BaseNamedObjects\` (session named objects). A bare name resolves
//!   in `\BaseNamedObjects\`; `Global\Name` inside it is the same object
//!   as `\BaseNamedObjects\Name`. `\Sessions\0\BaseNamedObjects\` is an
//!   alias for `\BaseNamedObjects\` (same directory object).
//! - Create of an existing name returns STATUS_OBJECT_NAME_COLLISION;
//!   open of a missing name returns STATUS_OBJECT_NAME_NOT_FOUND;
//!   close/duplicate of a bad handle returns STATUS_INVALID_HANDLE.
//! - Key objects carry values + subkeys; predefined roots are permanent.
//! - Identity (Issue14): this manager's handle map is the ONE handle
//!   table. A named sync object created twice, opened by name, opened
//!   through a symbolic link, or duplicated is the same `Arc<Object>`
//!   behind a NEW handle value each time -- never a second object and
//!   never the same handle value handed out twice. Each handle entry
//!   carries its granted access; open/create/duplicate validate the
//!   desired access against the object type's valid mask and deny
//!   bits outside it (no security-descriptor parsing yet: the type
//!   mask is the ceiling, documented in `ObjectType::valid_access`).
//! - A sync object may own one backend fd (ntsync/eventfd) attached
//!   to the Object itself, so the fd's lifetime is the object's
//!   lifetime: closing one of several handles does not close it, and
//!   the last Arc drop closes it exactly once. No second fd table.
//! - Rundown protection (EX_RUNDOWN_REF shape) lives on the Object:
//!   acquire fails once teardown begins, wait marks the object
//!   closing and blocks until the last holder releases, and every
//!   waiter is woken at zero. This is the teardown gate for
//!   Thread/Process objects; it is not wired into NtClose (closing a
//!   handle never waits) and does not yet back the generated Ex*
//!   rundown shims, which operate on guest pointers, not Objects.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::sud::{
    STATUS_ACCESS_DENIED, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_TYPE_MISMATCH,
    STATUS_SUCCESS,
};

extern "C" {
    fn close(fd: i32) -> i32;
}

/// NT access mask (DesiredAccess / GrantedAccess).
pub type AccessMask = u32;
pub const DELETE: AccessMask = 0x0001_0000;
pub const READ_CONTROL: AccessMask = 0x0002_0000;
pub const WRITE_DAC: AccessMask = 0x0004_0000;
pub const WRITE_OWNER: AccessMask = 0x0008_0000;
pub const SYNCHRONIZE: AccessMask = 0x0010_0000;
pub const STANDARD_RIGHTS_ALL: AccessMask = 0x001F_0000;
pub const MAXIMUM_ALLOWED: AccessMask = 0x0200_0000;
pub const GENERIC_ALL: AccessMask = 0x1000_0000;
pub const GENERIC_EXECUTE: AccessMask = 0x2000_0000;
pub const GENERIC_WRITE: AccessMask = 0x4000_0000;
pub const GENERIC_READ: AccessMask = 0x8000_0000;
const GENERIC_BITS: AccessMask =
    GENERIC_ALL | GENERIC_EXECUTE | GENERIC_WRITE | GENERIC_READ | MAXIMUM_ALLOWED;


/// First ob handle value. NT handles are multiples of 4; the base keeps
/// them disjoint from host fds (small integers) used as file handles.
pub const OB_HANDLE_BASE: u64 = 0x1000_0000;

/// NT handle value.
pub type Handle = u64;

/// NT object types the hosted core will need. The type name is what NT
/// reports for OBJECT_TYPE.Name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectType {
    Directory,
    SymbolicLink,
    Mutant,
    Event,
    Semaphore,
    Timer,
    IoCompletion,
    Section,
    File,
    Key,
    Device,
    Driver,
    Window,
    Dc,
    Process,
    Thread,
    Type,
}

impl ObjectType {
    /// The type name NT reports (OBJECT_TYPE.Name).
    pub fn type_name(&self) -> &'static str {
        match self {
            ObjectType::Directory => "Directory",
            ObjectType::SymbolicLink => "SymbolicLink",
            ObjectType::Mutant => "Mutant",
            ObjectType::Event => "Event",
            ObjectType::Semaphore => "Semaphore",
            ObjectType::Timer => "Timer",
            ObjectType::IoCompletion => "IoCompletion",
            ObjectType::Section => "Section",
            ObjectType::File => "File",
            ObjectType::Key => "Key",
            ObjectType::Device => "Device",
            ObjectType::Driver => "Driver",
            ObjectType::Window => "Window",
            ObjectType::Dc => "Dc",
            ObjectType::Process => "Process",
            ObjectType::Thread => "Thread",
            ObjectType::Type => "Type",
        }
    }

    /// Ceiling of specific+standard rights this type can grant.
    /// Specific bits are the documented per-type rights (event/mutant/
    /// semaphore query+modify = 0x1|0x2, directory 0x1..0x8, key
    /// 0x1..0x20, section 0x1..0x10, file 0x1ff, process/thread
    /// 0xfff). No DACL is parsed yet, so this mask -- not a security
    /// descriptor -- is what an access check can honestly enforce:
    /// a desired bit outside it is STATUS_ACCESS_DENIED, never
    /// silently granted.
    pub fn valid_access(&self) -> AccessMask {
        let specific: AccessMask = match self {
            ObjectType::Directory => 0x000F,
            ObjectType::SymbolicLink => 0x0001,
            ObjectType::Mutant | ObjectType::Event | ObjectType::Semaphore => 0x0003,
            // IO_COMPLETION_QUERY_STATE | MODIFY_STATE.
            ObjectType::Timer | ObjectType::IoCompletion => 0x0003,
            ObjectType::Section => 0x001F,
            ObjectType::File => 0x01FF,
            ObjectType::Key => 0x003F,
            ObjectType::Process | ObjectType::Thread => 0x0FFF,
            ObjectType::Device | ObjectType::Driver | ObjectType::Window | ObjectType::Dc
            | ObjectType::Type => 0,
        };
        specific | STANDARD_RIGHTS_ALL
    }
}

/// Validate `desired` for `ty` and compute the granted mask.
/// Generic/maximum bits expand to the type's valid mask; any other
/// bit outside the valid mask is denied. DesiredAccess 0 grants 0
/// (NT allows opening with no access for query-by-handle shapes).
pub fn grant_access(ty: ObjectType, desired: AccessMask) -> Result<AccessMask, u64> {
    let valid = ty.valid_access();
    if desired & !(valid | GENERIC_BITS) != 0 {
        return Err(STATUS_ACCESS_DENIED);
    }
    let mut granted = desired & valid;
    if desired & GENERIC_BITS != 0 {
        granted |= valid;
    }
    Ok(granted)
}

/// Per-type payload. Most types carry no state yet; Mutant and Event
/// carry the state their wait semantics need. A directory carries its
/// children. New types add a variant here rather than a new struct.
#[derive(Debug)]
pub enum ObjectData {
    None,
    Directory { children: HashMap<String, Arc<Object>> },
    Mutant { owner: Option<u64>, count: u32 },
    Event { signaled: bool, manual_reset: bool },
    Semaphore { count: i32, maximum: i32 },
    Section { size: u64, file: u64 },
    /// Waitable timer: nanokrnl table is sole authority (mainline
    /// ntsync has no timer object). `deadline` is an absolute
    /// FILETIME (100ns since 1601) or None when disarmed;
    /// `period_ms` re-arms a synchronization timer after expiry.
    Timer { signaled: bool, manual: bool, deadline: Option<i64>, period_ms: u32 },
    /// I/O completion port: nanokrnl table is sole authority
    /// (mainline ntsync has no IOCP object). Queue + eventfd
    /// doorbell live in crate::iocp; Arc so remove can block
    /// without holding the object data lock.
    IoCompletion { port: Arc<crate::iocp::CompletionPort> },
    /// Registry key: values in insertion order (original-case name, type,
    /// bytes) and subkeys as children (keyed by lowercase leaf).
    Key {
        values: Vec<(String, u32, Vec<u8>)>,
        children: HashMap<String, Arc<Object>>,
    },
    /// Device object: driver, dispatch table, attach stack, PnP state.
    /// Payload is crate::io::DeviceState.
    Device { state: crate::io::DeviceState },
    /// Symbolic link: target NT path. Resolution follows it (bounded);
    /// the target string lives on the link object itself, not in a
    /// side table, so link identity and target cannot diverge.
    SymbolicLink { target: String },
    /// Window object: HWND state. Payload is crate::win32k::WindowState.
    Window { state: crate::win32k::WindowState },
    Dc { hwnd: u64 },
}

/// One NT object. Identity is the Arc pointer: two handles refer to the
/// same object iff their Arcs point at the same allocation.
#[derive(Debug)]
pub struct Object {
    pub ty: ObjectType,
    /// Full NT path if named (e.g. `\BaseNamedObjects\MyMutex`), else None.
    pub name: Option<String>,
    pub data: Mutex<ObjectData>,
    /// Permanent namespace roots survive the last handle closing;
    /// temporary objects leave the namespace when their last handle closes.
    pub permanent: AtomicBool,
    /// Owned backend fd (ntsync object fd), -1 = table-only object.
    /// Exactly one per object; closed on last Arc drop.
    backend_fd: AtomicI32,
    /// Rundown state: live holder count + closing flag, with the
    /// condvar teardown waiters sleep on. One per object, like the
    /// backend fd -- no side table keyed by object address.
    rundown: Mutex<RundownState>,
    rundown_drained: Condvar,
}

#[derive(Debug, Default)]
struct RundownState {
    count: u32,
    closing: bool,
}

impl Object {
    pub fn new(ty: ObjectType, name: Option<String>, data: ObjectData) -> Arc<Object> {
        Arc::new(Object {
            ty,
            name,
            data: Mutex::new(data),
            permanent: AtomicBool::new(false),
            backend_fd: AtomicI32::new(-1),
            rundown: Mutex::new(RundownState::default()),
            rundown_drained: Condvar::new(),
        })
    }

    /// Identity: the address of the allocation. Two Arcs to the same
    /// object have the same id.
    pub fn id(&self) -> u64 {
        self as *const Object as u64
    }

    /// True if this object is a permanent namespace root: closing its
    /// last handle does not remove it from the directory.
    pub fn is_permanent(&self) -> bool {
        self.permanent.load(Ordering::Relaxed)
    }

    /// Attach the object's one backend fd, taking ownership.
    /// Err(fd) hands ownership back if one is already attached --
    /// a second fd for the same identity is a caller bug, and the
    /// caller must close the returned fd itself.
    pub fn attach_backend_fd(&self, fd: i32) -> Result<(), i32> {
        if fd < 0 {
            return Err(fd);
        }
        match self
            .backend_fd
            .compare_exchange(-1, fd, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => Ok(()),
            Err(_) => Err(fd),
        }
    }

    /// The attached backend fd, or -1 for a table-only object.
    /// Borrowed: the caller must not close it.
    pub fn backend_fd(&self) -> i32 {
        self.backend_fd.load(Ordering::SeqCst)
    }

    /// ExAcquireRundownProtection: take a rundown reference so
    /// teardown cannot finish while the caller uses the object.
    /// False once teardown has begun (`rundown_wait` was called) --
    /// the caller must treat the object as gone and not touch it.
    /// Also false at count saturation rather than wrapping.
    pub fn rundown_acquire(&self) -> bool {
        let mut st = self.rundown.lock().unwrap();
        if st.closing || st.count == u32::MAX {
            return false;
        }
        st.count += 1;
        true
    }

    /// ExReleaseRundownProtection: drop one rundown reference.
    /// The release that drains a closing object to zero wakes every
    /// teardown waiter. Releasing without a matching acquire is a
    /// caller bug (NT bugchecks); here it is ignored rather than
    /// underflowing into a count no waiter could ever drain.
    pub fn rundown_release(&self) {
        let drained = {
            let mut st = self.rundown.lock().unwrap();
            if st.count == 0 {
                return;
            }
            st.count -= 1;
            st.count == 0 && st.closing
        };
        if drained {
            self.rundown_drained.notify_all();
        }
    }

    /// ExWaitForRundownProtectionRelease: begin teardown and block
    /// until every holder has released. Sets the closing flag
    /// first, so acquires racing teardown fail instead of extending
    /// it. Idempotent and safe for several waiters: all return once
    /// the count is zero, and the object stays closing until
    /// `rundown_reinitialize`. A holder waiting on itself deadlocks,
    /// exactly as in NT -- release before waiting.
    pub fn rundown_wait(&self) {
        let mut st = self.rundown.lock().unwrap();
        st.closing = true;
        while st.count != 0 {
            st = self.rundown_drained.wait(st).unwrap();
        }
    }

    /// ExReInitializeRundownProtection: reopen a drained object for
    /// a new rundown epoch. Refused (false, closing stays set) while
    /// holders remain -- reopening under live holders would let a
    /// later wait return while they still use the object.
    pub fn rundown_reinitialize(&self) -> bool {
        let mut st = self.rundown.lock().unwrap();
        if st.count != 0 {
            return false;
        }
        st.closing = false;
        true
    }

    /// True once teardown has begun and until reinitialized.
    pub fn rundown_is_closing(&self) -> bool {
        self.rundown.lock().unwrap().closing
    }

    /// Live rundown holder count (diagnostics/tests).
    pub fn rundown_count(&self) -> u32 {
        self.rundown.lock().unwrap().count
    }

    /// Acquire as an RAII guard: releases on drop, including early
    /// returns, so a holder cannot leak its reference and wedge
    /// teardown forever. None if the object is already closing.
    pub fn rundown_guard(&self) -> Option<RundownGuard<'_>> {
        if self.rundown_acquire() {
            Some(RundownGuard { object: self })
        } else {
            None
        }
    }
}

/// One held rundown reference; dropping it releases the reference.
pub struct RundownGuard<'a> {
    object: &'a Object,
}

impl Drop for RundownGuard<'_> {
    fn drop(&mut self) {
        self.object.rundown_release();
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        let fd = self.backend_fd.load(Ordering::SeqCst);
        if fd >= 0 {
            // Last reference gone (handle table, directory, and every
            // caller Arc): the backend object dies with its identity.
            unsafe { close(fd) };
        }
    }
}

/// One handle-table entry: the object plus the access this handle
/// was granted. Two handles to one object can carry different access.
struct HandleEntry {
    object: Arc<Object>,
    granted_access: AccessMask,
}

/// The object manager: one handle table + one namespace, per process.
/// The nanokrnl runs one guest process, so one manager is enough; the
/// global `manager()` is what the dispatcher calls. Tests construct
/// their own manager directly (no global state in tests).
pub struct ObjectManager {
    handles: HashMap<Handle, HandleEntry>,
    next_handle: Handle,
    root: Arc<Object>,
    /// NT base priority per thread id (0..=31), for PI/boost math.
    base_priority: HashMap<u64, i32>,
    /// Priority-inheritance waiters per object id: (object, [(tid,
    /// waiter priority)]). The Arc is held so an object id cannot be
    /// recycled under a live waiter registration.
    pi_waiters: HashMap<u64, (Arc<Object>, Vec<(u64, i32)>)>,
    /// Boost channel: explicit priority boost per thread id
    /// (NtSetEventBoostPriority / KeBoostPriorityThread shape),
    /// decaying back toward base one step per decay call.
    boost: HashMap<u64, i32>,
}

impl ObjectManager {
    /// New manager with the standard namespace: root `\`, `\??`,
    /// `\BaseNamedObjects\`, and `\Sessions\0\BaseNamedObjects\` as an
    /// alias for the session directory (same Arc, two paths).
    pub fn new() -> ObjectManager {
        let root = Object::new(
            ObjectType::Directory,
            Some("\\".to_string()),
            ObjectData::Directory {
                children: HashMap::new(),
            },
        );
        let mut m = ObjectManager {
            handles: HashMap::new(),
            next_handle: OB_HANDLE_BASE,
            root: root.clone(),
            base_priority: HashMap::new(),
            pi_waiters: HashMap::new(),
            boost: HashMap::new(),
        };
        let _dos = m.mkdir(&root, "??", "\\??");
        let bno = m.mkdir(&root, "BaseNamedObjects", "\\BaseNamedObjects");
        let sessions = m.mkdir(&root, "Sessions", "\\Sessions");
        let s0 = m.mkdir(&sessions, "0", "\\Sessions\\0");
        {
            let mut pdata = s0.data.lock().unwrap();
            if let Some(children) = children_of_mut(&mut pdata) {
                children.insert("basenamedobjects".to_string(), bno);
            }
        }
        m
    }

    /// Create a child directory under `parent`, insert it, return it.
    fn mkdir(&mut self, parent: &Arc<Object>, leaf: &str, full_path: &str) -> Arc<Object> {
        let dir = Object::new(
            ObjectType::Directory,
            Some(full_path.to_string()),
            ObjectData::Directory {
                children: HashMap::new(),
            },
        );
        let key = leaf.to_lowercase();
        let mut pdata = parent.data.lock().unwrap();
        if let Some(children) = children_of_mut(&mut pdata) {
            children.insert(key, dir.clone());
        }
        dir
    }

    fn alloc_handle(&mut self) -> Handle {
        let h = self.next_handle;
        self.next_handle += 4;
        h
    }


    // --- priority inheritance / aggregate waits / boost channel ---
    // Linux-NSPA diff: NSPA is an out-of-tree PREEMPT_RT kernel whose
    // NTsync extensions add priority inheritance, aggregate waits and
    // boost channels in the driver for Wine-NSPA. Upstream ntsync has
    // none of that (owner/count only), and this container has no
    // /dev/ntsync at all, so the NK object layer carries the same
    // semantics in userspace: a mutant owner inherits the highest
    // waiter priority across EVERY mutant it owns (aggregate), a
    // WAIT_ALL registration boosts every owner in the set, and an
    // explicit boost channel raises a thread above base with decay.
    // Honest scope: this computes effective NT priority; it does not
    // renice Linux threads and no ntsync ioctl is claimed.

    /// Record a thread's NT base priority (clamped 0..=31).
    pub fn set_thread_base_priority(&mut self, tid: u64, priority: i32) {
        self.base_priority.insert(tid, priority.clamp(0, 31));
    }

    pub fn thread_base_priority(&self, tid: u64) -> i32 {
        self.base_priority.get(&tid).copied().unwrap_or(8)
    }

    /// Effective priority: max(base, boost, highest PI waiter across
    /// all mutants this thread owns).
    pub fn pi_effective_priority(&self, tid: u64) -> i32 {
        let mut eff = self.thread_base_priority(tid);
        if let Some(b) = self.boost.get(&tid) {
            eff = eff.max(*b);
        }
        for (obj, waiters) in self.pi_waiters.values() {
            let owner = match &*obj.data.lock().unwrap() {
                ObjectData::Mutant { owner, .. } => *owner,
                _ => None,
            };
            if owner == Some(tid) {
                for (_, prio) in waiters {
                    eff = eff.max(*prio);
                }
            }
        }
        eff.clamp(0, 31)
    }

    /// Register `tid` waiting on `obj` at `priority`; returns the
    /// mutant owner's new effective priority, if it has an owner.
    pub fn pi_wait_begin(&mut self, obj: &Arc<Object>, tid: u64, priority: i32) -> Option<i32> {
        let prio = priority.clamp(0, 31);
        let entry = self
            .pi_waiters
            .entry(obj.id())
            .or_insert_with(|| (obj.clone(), Vec::new()));
        entry.1.retain(|(t, _)| *t != tid);
        entry.1.push((tid, prio));
        let owner = match &*obj.data.lock().unwrap() {
            ObjectData::Mutant { owner, .. } => *owner,
            _ => None,
        };
        owner.map(|o| self.pi_effective_priority(o))
    }

    /// Aggregate WAIT_ALL registration: one waiter, many objects;
    /// every owner in the set inherits. Returns each owner's
    /// effective priority in input order (None = unowned/non-mutant).
    pub fn pi_aggregate_wait_begin(
        &mut self,
        objs: &[Arc<Object>],
        tid: u64,
        priority: i32,
    ) -> Vec<Option<i32>> {
        objs.iter()
            .map(|o| self.pi_wait_begin(o, tid, priority))
            .collect()
    }

    /// Wait satisfied/timed out: drop the registration everywhere.
    pub fn pi_wait_end(&mut self, tid: u64) {
        for (_, waiters) in self.pi_waiters.values_mut() {
            waiters.retain(|(t, _)| *t != tid);
        }
        self.pi_waiters.retain(|_, (_, w)| !w.is_empty());
    }

    /// Boost channel: raise `tid` by `amount` above its current
    /// effective priority, capped at 31. Returns new effective.
    pub fn boost_thread(&mut self, tid: u64, amount: i32) -> i32 {
        let target = (self.pi_effective_priority(tid) + amount.max(0)).clamp(0, 31);
        self.boost.insert(tid, target);
        self.pi_effective_priority(tid)
    }

    /// One decay step: boost falls one level toward base (NT boost
    /// decay); at/below base the channel entry is removed.
    pub fn decay_boost(&mut self, tid: u64) -> i32 {
        if let Some(b) = self.boost.get(&tid).copied() {
            let base = self.thread_base_priority(tid);
            if b - 1 <= base {
                self.boost.remove(&tid);
            } else {
                self.boost.insert(tid, b - 1);
            }
        }
        self.pi_effective_priority(tid)
    }

    /// Number of live handles in the table.
    pub fn handle_count(&self) -> usize {
        self.handles.len()
    }

    /// Create an object. If `name` is Some, the object is named: the
    /// parent directory must exist, the leaf must not, and the object is
    /// inserted into the parent's children. A name that already exists
    /// returns STATUS_OBJECT_NAME_COLLISION; a missing parent returns
    /// STATUS_OBJECT_NAME_NOT_FOUND. Returns the new handle and the object.
    pub fn create_object(
        &mut self,
        ty: ObjectType,
        name: Option<&str>,
        data: ObjectData,
    ) -> Result<(Handle, Arc<Object>), u64> {
        self.create_object_with_access(ty, name, data, MAXIMUM_ALLOWED)
    }

    /// `create_object` with an explicit desired access, validated
    /// against the type mask before anything is created.
    pub fn create_object_with_access(
        &mut self,
        ty: ObjectType,
        name: Option<&str>,
        data: ObjectData,
        desired: AccessMask,
    ) -> Result<(Handle, Arc<Object>), u64> {
        let granted = grant_access(ty, desired)?;
        let obj = self.insert_new_object(None, ty, name, data)?;
        let h = self.alloc_handle();
        self.handles.insert(
            h,
            HandleEntry {
                object: obj.clone(),
                granted_access: granted,
            },
        );
        Ok((h, obj))
    }

    /// Insert a brand-new object into the namespace (or unnamed).
    /// `root` is the RootDirectory object for a relative name; an
    /// absolute name ignores it, matching NT. Collision and missing
    /// parent are errors; no handle is allocated here.
    fn insert_new_object(
        &mut self,
        root: Option<&Arc<Object>>,
        ty: ObjectType,
        name: Option<&str>,
        data: ObjectData,
    ) -> Result<Arc<Object>, u64> {
        match name {
            Some(n) if !n.is_empty() => {
                let (parent, leaf) = self
                    .resolve_parent_from(root, n)
                    .ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
                let key = leaf.to_lowercase();
                {
                    let pdata = parent.data.lock().unwrap();
                    match children_of(&pdata) {
                        Some(children) => {
                            if children.contains_key(&key) {
                                return Err(STATUS_OBJECT_NAME_COLLISION);
                            }
                        }
                        None => return Err(STATUS_INVALID_PARAMETER),
                    }
                }
                let full = full_path(&parent, &leaf);
                let obj = Object::new(ty, Some(full), data);
                let mut pdata = parent.data.lock().unwrap();
                if let Some(children) = children_of_mut(&mut pdata) {
                    children.insert(key, obj.clone());
                }
                Ok(obj)
            }
            _ => Ok(Object::new(ty, None, data)),
        }
    }

    /// NT create-or-open identity for named objects (the
    /// NtCreateEvent/Mutant/Semaphore shape): if the name already
    /// exists, return a NEW handle to the SAME object with
    /// `existed=true` (the caller reports STATUS_OBJECT_NAME_EXISTS
    /// and the supplied initial-state `data` is discarded, never
    /// applied over the live object). A name held by a different
    /// type is STATUS_OBJECT_TYPE_MISMATCH; a desired access outside
    /// the type mask is STATUS_ACCESS_DENIED and allocates no handle.
    /// A symbolic-link leaf is followed to its target object.
    /// Unnamed (None/empty) always creates a fresh object.
    pub fn create_or_open_object(
        &mut self,
        root: Option<&Arc<Object>>,
        ty: ObjectType,
        name: Option<&str>,
        data: ObjectData,
        desired: AccessMask,
    ) -> Result<(Handle, Arc<Object>, bool), u64> {
        let granted = grant_access(ty, desired)?;
        if let Some(n) = name.filter(|n| !n.is_empty()) {
            if let Some(existing) = self.resolve_from(root, n, true) {
                if existing.ty != ty {
                    return Err(STATUS_OBJECT_TYPE_MISMATCH);
                }
                let h = self.alloc_handle();
                self.handles.insert(
                    h,
                    HandleEntry {
                        object: existing.clone(),
                        granted_access: granted,
                    },
                );
                return Ok((h, existing, true));
            }
        }
        let obj = self.insert_new_object(root, ty, name, data)?;
        let h = self.alloc_handle();
        self.handles.insert(
            h,
            HandleEntry {
                object: obj.clone(),
                granted_access: granted,
            },
        );
        Ok((h, obj, false))
    }

    /// Open a named object by path. Returns a new handle to the same
    /// object. A missing name returns STATUS_OBJECT_NAME_NOT_FOUND.
    pub fn open_by_name(&mut self, path: &str) -> Result<(Handle, Arc<Object>), u64> {
        self.open_relative(None, path, None, MAXIMUM_ALLOWED, true)
    }

    /// Open without following a final symbolic link (the
    /// OBJ_OPENLINK / IoDeleteSymbolicLink shape): the handle names
    /// the link object itself.
    pub fn open_by_name_no_follow(
        &mut self,
        path: &str,
    ) -> Result<(Handle, Arc<Object>), u64> {
        self.open_relative(None, path, None, MAXIMUM_ALLOWED, false)
    }

    /// Typed, access-checked open, optionally relative to a
    /// RootDirectory object. Wrong type is
    /// STATUS_OBJECT_TYPE_MISMATCH (no handle allocated); access
    /// outside the type mask is STATUS_ACCESS_DENIED.
    pub fn open_relative(
        &mut self,
        root: Option<&Arc<Object>>,
        path: &str,
        expected: Option<ObjectType>,
        desired: AccessMask,
        follow_link: bool,
    ) -> Result<(Handle, Arc<Object>), u64> {
        let obj = self
            .resolve_from(root, path, follow_link)
            .ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        if let Some(ty) = expected {
            if obj.ty != ty {
                return Err(STATUS_OBJECT_TYPE_MISMATCH);
            }
        }
        let granted = grant_access(obj.ty, desired)?;
        let h = self.alloc_handle();
        self.handles.insert(
            h,
            HandleEntry {
                object: obj.clone(),
                granted_access: granted,
            },
        );
        Ok((h, obj))
    }

    /// Close a handle. Drops the table's reference; if that was the last
    /// handle to a named object, the object is temporary, so its
    /// directory entry is removed and the object is freed once the
    /// caller drops its own Arc. A handle the table does not hold
    /// returns STATUS_INVALID_HANDLE.
    pub fn close_handle(&mut self, h: Handle) -> u64 {
        let obj = match self.handles.remove(&h) {
            Some(e) => e.object,
            None => return STATUS_INVALID_HANDLE,
        };
        if !self.handles.values().any(|e| Arc::ptr_eq(&e.object, &obj)) {
            // Permanent namespace roots stay in the directory even with
            // no live handles; temporary objects leave it.
            if !obj.is_permanent() {
                if let Some(name) = obj.name.clone() {
                    self.remove_from_directory(&obj, &name);
                }
            }
        }
        STATUS_SUCCESS
    }

    /// Delete an object outright: remove it from the directory. Handles
    /// to it still close normally; the object is freed once the caller
    /// drops its own Arc. Used by IoDeleteDevice — device objects are
    /// deleted explicitly, not by handle close.
    pub fn delete_object(&mut self, obj: &Arc<Object>) {
        if let Some(name) = obj.name.clone() {
            self.remove_from_directory(obj, &name);
        }
    }

    /// Duplicate a handle: a new handle to the same object, carrying
    /// the same granted access. A handle the table does not hold
    /// returns STATUS_INVALID_HANDLE.
    pub fn duplicate_handle(&mut self, h: Handle) -> Result<Handle, u64> {
        self.duplicate_handle_with_access(h, None)
    }

    /// Duplicate with an explicit desired access (None =
    /// DUPLICATE_SAME_ACCESS). The new granted mask is validated
    /// against the object type; it never widens past the type mask.
    pub fn duplicate_handle_with_access(
        &mut self,
        h: Handle,
        desired: Option<AccessMask>,
    ) -> Result<Handle, u64> {
        let (obj, granted) = {
            let e = self.handles.get(&h).ok_or(STATUS_INVALID_HANDLE)?;
            let granted = match desired {
                Some(d) => grant_access(e.object.ty, d)?,
                None => e.granted_access,
            };
            (e.object.clone(), granted)
        };
        let nh = self.alloc_handle();
        self.handles.insert(
            nh,
            HandleEntry {
                object: obj,
                granted_access: granted,
            },
        );
        Ok(nh)
    }

    /// Granted access recorded for a handle, if the table holds it.
    pub fn granted_access(&self, h: Handle) -> Option<AccessMask> {
        self.handles.get(&h).map(|e| e.granted_access)
    }

    /// Reference the object a handle points at (ObReferenceObjectByHandle).
    /// The returned Arc keeps the object alive while the caller uses it.
    /// None if the table does not hold the handle.
    pub fn reference_by_handle(&self, h: Handle) -> Option<Arc<Object>> {
        self.handles.get(&h).map(|e| e.object.clone())
    }

    /// Resolve a full NT path to its object, following symbolic
    /// links. Bare names resolve in `\BaseNamedObjects\`. None if
    /// any component is missing or a non-directory is walked through.
    pub fn resolve(&self, path: &str) -> Option<Arc<Object>> {
        self.resolve_from(None, path, true)
    }

    /// Resolve `path`, relative to `root` when the path is relative
    /// and a RootDirectory object is given. Symbolic links are
    /// followed (intermediate always, final only if `follow_link`),
    /// bounded at 32 hops so a link loop resolves to None instead
    /// of spinning. A link target is an absolute NT path, or
    /// relative to the link's parent directory.
    pub fn resolve_from(
        &self,
        root: Option<&Arc<Object>>,
        path: &str,
        follow_link: bool,
    ) -> Option<Arc<Object>> {
        let (start, comps) = self.start_and_comps(root, path);
        self.walk(start, &comps, follow_link, 0)
    }

    fn start_and_comps(
        &self,
        root: Option<&Arc<Object>>,
        path: &str,
    ) -> (Arc<Object>, Vec<String>) {
        if path.starts_with('\\') {
            (self.root.clone(), split_path(&normalize(path)))
        } else if let Some(r) = root {
            (r.clone(), split_path(path))
        } else {
            (self.root.clone(), split_path(&normalize(path)))
        }
    }

    fn walk(
        &self,
        start: Arc<Object>,
        comps: &[String],
        follow_link: bool,
        depth: usize,
    ) -> Option<Arc<Object>> {
        if depth > 32 {
            return None;
        }
        let mut cur = start;
        for (i, comp) in comps.iter().enumerate() {
            let key = comp.to_lowercase();
            let next = {
                let data = cur.data.lock().unwrap();
                children_of(&data).and_then(|c| c.get(&key).cloned())
            }?;
            cur = next;
            let is_final = i + 1 == comps.len();
            if !is_final || follow_link {
                if let Some(target) = symlink_target(&cur) {
                    let rest: String = comps[i + 1..]
                        .iter()
                        .map(|c| format!("\\{}", c))
                        .collect();
                    let full = if target.starts_with('\\') {
                        format!("{}{}", target, rest)
                    } else {
                        // Relative to the link's parent directory.
                        let parent = cur
                            .name
                            .as_deref()
                            .and_then(|n| n.rfind('\\').map(|p| &n[..p.max(1)]))
                            .unwrap_or("\\");
                        format!("{}\\{}{}", parent, target, rest)
                    };
                    return self.walk(
                        self.root.clone(),
                        &split_path(&normalize(&full)),
                        follow_link,
                        depth + 1,
                    );
                }
            }
        }
        Some(cur)
    }

    /// Resolve the parent directory of a path, returning (parent, leaf).
    /// The parent must exist and be a directory.
    fn resolve_parent(&self, path: &str) -> Option<(Arc<Object>, String)> {
        self.resolve_parent_from(None, path)
    }

    fn resolve_parent_from(
        &self,
        root: Option<&Arc<Object>>,
        path: &str,
    ) -> Option<(Arc<Object>, String)> {
        let (start, comps) = self.start_and_comps(root, path);
        if comps.is_empty() {
            return None;
        }
        let leaf = comps[comps.len() - 1].clone();
        let parent = self.walk(start, &comps[..comps.len() - 1], true, 0)?;
        // The parent must be a container (Directory or Key) — a key can
        // be the parent of a subkey.
        let is_container = children_of(&parent.data.lock().unwrap()).is_some();
        if !is_container {
            return None;
        }
        Some((parent, leaf))
    }

    /// Remove a named object from its parent directory, but only if the
    /// entry there is still this object (a new object may have been
    /// created under the same name since).
    fn remove_from_directory(&mut self, obj: &Arc<Object>, full_path: &str) {
        let (parent, leaf) = match self.resolve_parent(full_path) {
            Some(x) => x,
            None => return,
        };
        let key = leaf.to_lowercase();
        let mut pdata = parent.data.lock().unwrap();
        if let Some(children) = children_of_mut(&mut pdata) {
            if let Some(cur) = children.get(&key) {
                if Arc::ptr_eq(cur, obj) {
                    children.remove(&key);
                }
            }
        }
    }
}

/// Full path of a new child under `parent`: the parent's stored path
/// plus the leaf. The root's stored path is `\`, so its children are
/// `\Leaf`.
fn full_path(parent: &Arc<Object>, leaf: &str) -> String {
    match &parent.name {
        Some(p) if p == "\\" => format!("\\{}", leaf),
        Some(p) => format!("{}\\{}", p, leaf),
        None => format!("\\{}", leaf),
    }
}

/// Normalize a name to a full NT path. A leading `\` means the name is
/// already full. A bare name resolves in `\BaseNamedObjects\`; a leading
/// `Global\` (any case) is stripped first.
fn normalize(name: &str) -> String {
    if name.starts_with('\\') {
        return name.to_string();
    }
    let mut bare = name;
    if bare.len() >= 7 && bare[..7].eq_ignore_ascii_case("global\\") {
        bare = &bare[7..];
    }
    format!("\\BaseNamedObjects\\{}", bare)
}

/// Split an NT path into components, skipping empty parts (leading `\`,
/// doubled `\\`). A `Global` component directly under a BaseNamedObjects
/// directory is the global namespace, not a subdirectory — drop it.
fn split_path(path: &str) -> Vec<String> {
    let mut comps: Vec<String> = path
        .split('\\')
        .filter(|c| !c.is_empty())
        .map(|s| s.to_string())
        .collect();
    if comps.len() >= 2
        && comps[0].eq_ignore_ascii_case("BaseNamedObjects")
        && comps[1].eq_ignore_ascii_case("Global")
    {
        comps.remove(1);
    }
    if comps.len() >= 4
        && comps[0].eq_ignore_ascii_case("Sessions")
        && comps[1] == "0"
        && comps[2].eq_ignore_ascii_case("BaseNamedObjects")
        && comps[3].eq_ignore_ascii_case("Global")
    {
        comps.remove(3);
    }
    comps
}

/// Target path if `obj` is a symbolic link with a stored target.
fn symlink_target(obj: &Arc<Object>) -> Option<String> {
    if obj.ty != ObjectType::SymbolicLink {
        return None;
    }
    match &*obj.data.lock().unwrap() {
        ObjectData::SymbolicLink { target } if !target.is_empty() => Some(target.clone()),
        _ => None,
    }
}

/// Children map of a container object (Directory or Key), if it has one.
fn children_of(data: &ObjectData) -> Option<&HashMap<String, Arc<Object>>> {
    match data {
        ObjectData::Directory { children } => Some(children),
        ObjectData::Key { children, .. } => Some(children),
        _ => None,
    }
}

/// Mutable children map of a container object (Directory or Key).
fn children_of_mut(data: &mut ObjectData) -> Option<&mut HashMap<String, Arc<Object>>> {
    match data {
        ObjectData::Directory { children } => Some(children),
        ObjectData::Key { children, .. } => Some(children),
        _ => None,
    }
}

// ---------------------------------------------------------- global manager

static MANAGER: OnceLock<Mutex<ObjectManager>> = OnceLock::new();

/// The process-wide object manager, for the dispatcher.
pub fn manager() -> &'static Mutex<ObjectManager> {
    MANAGER.get_or_init(|| Mutex::new(ObjectManager::new()))
}

/// True if the handle is held by the object manager. The dispatcher
/// uses this to route NtClose; anything the table does not hold falls
/// through to the host-fd path unchanged (including the -1/-2
/// pseudo-handles).
pub fn is_ob_handle(h: Handle) -> bool {
    manager().lock().unwrap().handles.contains_key(&h)
}

/// Close through the global manager. Returns STATUS_INVALID_HANDLE if
/// the table does not hold the handle.
pub fn close_handle_global(h: Handle) -> u64 {
    manager().lock().unwrap().close_handle(h)
}

/// Resolve a handle to its object through the global manager.
pub fn resolve_handle_global(h: Handle) -> Option<Arc<Object>> {
    manager()
        .lock()
        .unwrap()
        .handles
        .get(&h)
        .map(|e| e.object.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sud::{STATUS_ACCESS_DENIED, STATUS_OBJECT_TYPE_MISMATCH};

    fn event_data() -> ObjectData {
        ObjectData::Event { signaled: false, manual_reset: true }
    }

    #[test]
    fn create_or_open_named_is_one_identity_new_handle() {
        let mut m = ObjectManager::new();
        let (h1, o1, existed1) = m
            .create_or_open_object(None, ObjectType::Event, Some("IdentityEv"), event_data(), SYNCHRONIZE | 0x2)
            .unwrap();
        assert!(!existed1);
        // Second create (different case + Global prefix): same object,
        // NEW handle value, existed=true, initial state not reapplied.
        {
            let mut d = o1.data.lock().unwrap();
            if let ObjectData::Event { signaled, .. } = &mut *d { *signaled = true; }
        }
        let (h2, o2, existed2) = m
            .create_or_open_object(None, ObjectType::Event, Some("Global\\identityev"),
                ObjectData::Event { signaled: false, manual_reset: false }, SYNCHRONIZE)
            .unwrap();
        assert!(existed2);
        assert_ne!(h1, h2);
        assert!(Arc::ptr_eq(&o1, &o2));
        match &*o2.data.lock().unwrap() {
            ObjectData::Event { signaled, manual_reset } => {
                assert!(*signaled && *manual_reset, "existing state preserved");
            }
            _ => panic!("wrong data"),
        }
        // Open by name: third handle, same object.
        let (h3, o3) = m.open_relative(None, "\\BaseNamedObjects\\IDENTITYEV",
            Some(ObjectType::Event), 0x1, true).unwrap();
        assert!(Arc::ptr_eq(&o1, &o3));
        assert_ne!(h3, h1); assert_ne!(h3, h2);
        // Granted access is per-handle.
        assert_eq!(m.granted_access(h1), Some(SYNCHRONIZE | 0x2));
        assert_eq!(m.granted_access(h3), Some(0x1));
        // Closing two handles keeps name + object; last close removes name.
        assert_eq!(m.close_handle(h1), STATUS_SUCCESS);
        assert_eq!(m.close_handle(h2), STATUS_SUCCESS);
        assert!(m.resolve("IdentityEv").is_some());
        assert_eq!(m.close_handle(h3), STATUS_SUCCESS);
        assert!(m.resolve("IdentityEv").is_none());
        let weak = Arc::downgrade(&o1);
        drop(o1); drop(o2); drop(o3);
        assert!(weak.upgrade().is_none(), "freed after last reference");
    }

    #[test]
    fn type_and_access_checks_allocate_no_handle() {
        let mut m = ObjectManager::new();
        let (h1, _o, _) = m.create_or_open_object(
            None, ObjectType::Mutant, Some("IdentityMu"),
            ObjectData::Mutant { owner: None, count: 0 }, MAXIMUM_ALLOWED).unwrap();
        let before = m.handle_count();
        // Same name, wrong type.
        assert_eq!(
            m.create_or_open_object(None, ObjectType::Event, Some("IdentityMu"), event_data(), SYNCHRONIZE).err(),
            Some(STATUS_OBJECT_TYPE_MISMATCH));
        assert_eq!(
            m.open_relative(None, "IdentityMu", Some(ObjectType::Event), SYNCHRONIZE, true).err(),
            Some(STATUS_OBJECT_TYPE_MISMATCH));
        // Access bit outside the mutant mask (0x4) is denied, not granted.
        assert_eq!(
            m.open_relative(None, "IdentityMu", Some(ObjectType::Mutant), 0x4, true).err(),
            Some(STATUS_ACCESS_DENIED));
        assert_eq!(
            m.duplicate_handle_with_access(h1, Some(0x8)).err(),
            Some(STATUS_ACCESS_DENIED));
        assert_eq!(m.handle_count(), before, "failed checks allocate nothing");
        // Duplicate same-access and narrowed access: same object.
        let hd = m.duplicate_handle(h1).unwrap();
        assert_eq!(m.granted_access(hd), m.granted_access(h1));
        let hn = m.duplicate_handle_with_access(h1, Some(SYNCHRONIZE)).unwrap();
        assert_eq!(m.granted_access(hn), Some(SYNCHRONIZE));
        assert!(Arc::ptr_eq(&m.reference_by_handle(hd).unwrap(),
                             &m.reference_by_handle(hn).unwrap()));
    }

    #[test]
    fn root_directory_relative_and_symlink_follow() {
        let mut m = ObjectManager::new();
        let (hb, bno) = m.open_by_name("\\BaseNamedObjects").unwrap();
        let (h1, o1, _) = m.create_or_open_object(
            Some(&bno), ObjectType::Semaphore, Some("IdentitySem"),
            ObjectData::Semaphore { count: 1, maximum: 2 }, SYNCHRONIZE | 0x2).unwrap();
        // Absolute open finds the relatively-created object.
        let (_h2, o2) = m.open_by_name("\\Sessions\\0\\BaseNamedObjects\\IdentitySem").unwrap();
        assert!(Arc::ptr_eq(&o1, &o2));
        // Symlink leaf follows to the same object; no-follow names the link.
        let (hl, _link) = m.create_object(ObjectType::SymbolicLink,
            Some("\\BaseNamedObjects\\IdentitySemLink"),
            ObjectData::SymbolicLink { target: "\\BaseNamedObjects\\IdentitySem".into() }).unwrap();
        let (_h3, o3) = m.open_relative(None, "IdentitySemLink",
            Some(ObjectType::Semaphore), SYNCHRONIZE, true).unwrap();
        assert!(Arc::ptr_eq(&o1, &o3));
        let (_h4, o4) = m.open_by_name_no_follow("\\BaseNamedObjects\\IdentitySemLink").unwrap();
        assert_eq!(o4.ty, ObjectType::SymbolicLink);
        assert!(!Arc::ptr_eq(&o1, &o4));
        // Create-or-open through the link is the target identity.
        let (_h5, o5, existed) = m.create_or_open_object(None, ObjectType::Semaphore,
            Some("IdentitySemLink"), ObjectData::Semaphore { count: 0, maximum: 1 },
            SYNCHRONIZE).unwrap();
        assert!(existed && Arc::ptr_eq(&o1, &o5));
        let _ = (hb, h1, hl);
    }

    #[test]
    fn backend_fd_lives_and_dies_with_object() {
        extern "C" { fn pipe(fds: *mut i32) -> i32; fn fcntl(fd: i32, cmd: i32, ...) -> i32; }
        let mut fds = [0i32; 2];
        assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
        let (read_fd, write_fd) = (fds[0], fds[1]);
        let mut m = ObjectManager::new();
        let (h1, o1, _) = m.create_or_open_object(None, ObjectType::Event,
            Some("IdentityFdEv"), event_data(), SYNCHRONIZE).unwrap();
        o1.attach_backend_fd(write_fd).unwrap();
        // Second attach is refused and ownership handed back.
        let mut fds2 = [0i32; 2];
        assert_eq!(unsafe { pipe(fds2.as_mut_ptr()) }, 0);
        assert_eq!(o1.attach_backend_fd(fds2[1]), Err(fds2[1]));
        unsafe { close(fds2[0]); close(fds2[1]); }
        let (h2, o2) = m.open_by_name("IdentityFdEv").unwrap();
        assert_eq!(o2.backend_fd(), write_fd);
        // Closing one handle must not close the fd.
        assert_eq!(m.close_handle(h1), STATUS_SUCCESS);
        assert!(unsafe { fcntl(write_fd, 1 /*F_GETFD*/) } >= 0);
        // Last handle + last Arc: fd closed exactly then.
        assert_eq!(m.close_handle(h2), STATUS_SUCCESS);
        drop(o1); drop(o2);
        assert_eq!(unsafe { fcntl(write_fd, 1) }, -1);
        unsafe { close(read_fd); }
    }

    #[test]
    fn unnamed_objects_are_distinct() {
        let mut m = ObjectManager::new();
        let (h1, o1, e1) = m.create_or_open_object(None, ObjectType::Event, None, event_data(), SYNCHRONIZE).unwrap();
        let (h2, o2, e2) = m.create_or_open_object(None, ObjectType::Event, None, event_data(), SYNCHRONIZE).unwrap();
        assert!(!e1 && !e2 && h1 != h2 && !Arc::ptr_eq(&o1, &o2));
    }

    fn rundown_object() -> Arc<Object> {
        Object::new(ObjectType::Thread, None, ObjectData::None)
    }

    /// Poll until teardown has begun; bounded so a broken wait
    /// fails the test instead of hanging the suite.
    fn wait_until_closing(obj: &Object) {
        for _ in 0..2000 {
            if obj.rundown_is_closing() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("rundown_wait never set the closing flag");
    }

    #[test]
    fn rundown_acquire_release_wait_reinitialize() {
        let obj = rundown_object();
        assert!(!obj.rundown_is_closing());
        assert!(obj.rundown_acquire());
        assert!(obj.rundown_acquire());
        assert_eq!(obj.rundown_count(), 2);
        // Reinitialize under live holders is refused, stays open.
        assert!(!obj.rundown_reinitialize());
        assert!(!obj.rundown_is_closing());
        obj.rundown_release();
        obj.rundown_release();
        assert_eq!(obj.rundown_count(), 0);
        // Wait at zero returns at once but closes the gate.
        obj.rundown_wait();
        assert!(obj.rundown_is_closing());
        assert!(!obj.rundown_acquire(), "no acquire after teardown begins");
        assert!(obj.rundown_guard().is_none());
        // Second wait is idempotent; reinitialize opens a new epoch.
        obj.rundown_wait();
        assert!(obj.rundown_reinitialize());
        assert!(!obj.rundown_is_closing());
        assert!(obj.rundown_acquire());
        obj.rundown_release();
    }

    #[test]
    fn rundown_wait_blocks_until_last_release_wakes_all_waiters() {
        let obj = rundown_object();
        assert!(obj.rundown_acquire());
        assert!(obj.rundown_acquire());
        let waiters: Vec<_> = (0..3)
            .map(|_| {
                let o = obj.clone();
                std::thread::spawn(move || o.rundown_wait())
            })
            .collect();
        wait_until_closing(&obj);
        // Acquires racing teardown fail; they do not extend it.
        assert!(!obj.rundown_acquire());
        // One release is not enough: waiters stay blocked (checked
        // via the still-held count, then drained for real below).
        obj.rundown_release();
        assert_eq!(obj.rundown_count(), 1);
        assert!(obj.rundown_is_closing());
        // Last release wakes every waiter.
        obj.rundown_release();
        for w in waiters {
            w.join().unwrap();
        }
        assert_eq!(obj.rundown_count(), 0);
        assert!(obj.rundown_is_closing(), "stays closing until reinitialize");
    }

    #[test]
    fn rundown_guard_releases_on_drop_and_unmatched_release_is_safe() {
        let obj = rundown_object();
        // Unmatched release must not underflow/wedge a later wait.
        obj.rundown_release();
        assert_eq!(obj.rundown_count(), 0);
        {
            let _g1 = obj.rundown_guard().unwrap();
            let _g2 = obj.rundown_guard().unwrap();
            assert_eq!(obj.rundown_count(), 2);
        }
        assert_eq!(obj.rundown_count(), 0, "guards released on drop");
        // Guard held across a waiter: drop is the draining release.
        let guard = obj.rundown_guard().unwrap();
        let o = obj.clone();
        let waiter = std::thread::spawn(move || o.rundown_wait());
        wait_until_closing(&obj);
        drop(guard);
        waiter.join().unwrap();
    }

    #[test]
    fn pi_owner_inherits_highest_waiter_and_drops_on_wait_end() {
        let mut m = ObjectManager::new();
        m.set_thread_base_priority(100, 8);
        let (_, mutant) = m.create_object(ObjectType::Mutant, None,
            ObjectData::Mutant { owner: Some(100), count: 1 }).unwrap();
        assert_eq!(m.pi_effective_priority(100), 8);
        assert_eq!(m.pi_wait_begin(&mutant, 200, 24), Some(24));
        assert_eq!(m.pi_wait_begin(&mutant, 201, 12), Some(24));
        assert_eq!(m.pi_effective_priority(100), 24);
        m.pi_wait_end(200);
        assert_eq!(m.pi_effective_priority(100), 12);
        m.pi_wait_end(201);
        assert_eq!(m.pi_effective_priority(100), 8);
    }

    #[test]
    fn pi_aggregate_wait_boosts_every_owner() {
        let mut m = ObjectManager::new();
        m.set_thread_base_priority(100, 6);
        m.set_thread_base_priority(101, 10);
        let (_, a) = m.create_object(ObjectType::Mutant, None,
            ObjectData::Mutant { owner: Some(100), count: 1 }).unwrap();
        let (_, b) = m.create_object(ObjectType::Mutant, None,
            ObjectData::Mutant { owner: Some(101), count: 1 }).unwrap();
        let (_, ev) = m.create_object(ObjectType::Event, None, event_data()).unwrap();
        let eff = m.pi_aggregate_wait_begin(&[a, b, ev], 200, 20);
        assert_eq!(eff, vec![Some(20), Some(20), None]);
        assert_eq!(m.pi_effective_priority(100), 20);
        assert_eq!(m.pi_effective_priority(101), 20);
        m.pi_wait_end(200);
        assert_eq!(m.pi_effective_priority(100), 6);
        assert_eq!(m.pi_effective_priority(101), 10);
    }

    #[test]
    fn boost_channel_caps_at_31_and_decays_to_base() {
        let mut m = ObjectManager::new();
        m.set_thread_base_priority(100, 8);
        assert_eq!(m.boost_thread(100, 4), 12);
        assert_eq!(m.boost_thread(100, 100), 31);
        assert_eq!(m.decay_boost(100), 30);
        for _ in 0..30 { m.decay_boost(100); }
        assert_eq!(m.pi_effective_priority(100), 8);
        m.set_thread_base_priority(100, 99);
        assert_eq!(m.thread_base_priority(100), 31);
    }
}
