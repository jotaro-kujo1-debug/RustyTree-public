//! Fitting struct connections, in-process only — no new seam.
//! Patterns (no code copied): SUD boundary, Sandlock fail-closed
//! Decision/Event, seacomb verified policy compile, phnt/sigmd NT
//! syscall metadata, Lind dispatch/cage. wineserver-shm rejected
//! (new seam); Neurokernel parked.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Subsystem { Sync, Mem, File, Token, Registry, Object }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchKind { Sync, Mem, WinePassthrough }

// ---- SUD boundary ----
pub const SIGSYS: i32 = 31;
pub struct SyscallCrossing { pub nr: u32, pub args: [u64; 4], pub dispatcher: DispatchKind }
pub struct SudRegion { pub base: usize, pub len: usize, pub selector: i32, pub disabled: AtomicI32 }
impl SudRegion {
    pub fn new(base: usize, len: usize) -> Option<Self> {
        if base == 0 || len == 0 || base.checked_add(len).is_none() { return None; }
        Some(Self { base, len, selector: SIGSYS, disabled: AtomicI32::new(1) })
    }
    /// Native fast path when disabled=1; redirect only inside region.
    pub fn should_redirect(&self, addr: usize) -> bool {
        self.disabled.load(Ordering::SeqCst) == 0
            && addr >= self.base && addr < self.base + self.len
    }
    pub fn set_enabled(&self, on: bool) { self.disabled.store(if on {0} else {1}, Ordering::SeqCst); }
}
impl SyscallCrossing {
    pub fn route(&self) -> DispatchKind { self.dispatcher }
}

// ---- Sandlock Decision/Event, fail-closed Norn ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision { Allow, Deny, Continue }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context { pub pid: u32, pub policy_version: u64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation { HandleClosed, HandleOpened, RegionFreed, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event { pub subsystem: Subsystem, pub syscall: u32, pub observed: Observation }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposedAction { CacheAnswer, Invalidate, Passthrough }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proposal { pub subsystem: Subsystem, pub syscall: u32, pub action: ProposedAction, pub confidence: u8 }

pub trait Norn {
    fn consult(&self, e: &Event) -> Option<Proposal>;
    fn verify(&self, p: &Proposal) -> bool;
    fn receive_signal(&mut self, e: &Event) -> Decision;
}

/// Fail-closed wrapper: unverified / low-confidence / absent proposal
/// => Deny (ordinary handler runs). Correctness never depends on Norn.
pub struct FailClosed<N: Norn> { pub inner: N, pub min_confidence: u8 }
impl<N: Norn> Norn for FailClosed<N> {
    fn consult(&self, e: &Event) -> Option<Proposal> { self.inner.consult(e) }
    fn verify(&self, p: &Proposal) -> bool { self.inner.verify(p) }
    fn receive_signal(&mut self, e: &Event) -> Decision {
        match self.inner.consult(e) {
            Some(p) if p.confidence >= self.min_confidence
                && p.subsystem == e.subsystem && p.syscall == e.syscall
                && self.inner.verify(&p) => Decision::Continue,
            _ => Decision::Deny,
        }
    }
}

// ---- seacomb VerifiedPolicy (local witness, not a Verus claim) ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule { pub syscall: u32, pub decision: Decision }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicySource { pub rules: Vec<Rule>, pub default: Decision }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BpfInsn { pub syscall: u32, pub decision: Decision }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPolicy { pub source: PolicySource, pub filter: Vec<BpfInsn>, pub proof: u64 }

fn witness(src: &PolicySource) -> u64 {
    // FNV-1a over canonical source; tamper-evident local witness.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |b: u8| { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); };
    for r in &src.rules { for b in r.syscall.to_le_bytes() { mix(b); } mix(r.decision as u8); }
    mix(src.default as u8); h
}
impl VerifiedPolicy {
    pub fn compile(source: PolicySource) -> Self {
        let filter = source.rules.iter().map(|r| BpfInsn { syscall: r.syscall, decision: r.decision }).collect();
        let proof = witness(&source);
        Self { source, filter, proof }
    }
    pub fn verify(&self) -> bool {
        self.proof == witness(&self.source)
            && self.filter.len() == self.source.rules.len()
            && self.filter.iter().zip(&self.source.rules)
                .all(|(f, r)| f.syscall == r.syscall && f.decision == r.decision)
    }
    pub fn decide(&self, syscall: u32) -> Decision {
        if !self.verify() { return Decision::Deny; } // fail closed
        self.filter.iter().find(|f| f.syscall == syscall)
            .map(|f| f.decision).unwrap_or(self.source.default)
    }
}

// ---- phnt/sigmd NtSyscall metadata ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction { In, Out, InOut }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NtType { Handle, Pointer, Ulong, ObjectAttributes, UnicodeString }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtParam { pub name: &'static str, pub ty: NtType, pub direction: Direction,
                     pub buffer_len: Option<&'static str> }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtSyscall { pub name: &'static str, pub nr: Option<u32>, pub params: &'static [NtParam] }

const P_HANDLE_OUT: &[NtParam] = &[
    NtParam { name: "Handle", ty: NtType::Handle, direction: Direction::Out, buffer_len: Some("sizeof(HANDLE)") },
    NtParam { name: "ObjectAttributes", ty: NtType::ObjectAttributes, direction: Direction::In, buffer_len: Some("ObjectAttributes->Length") },
];
/// nr is None where build-specific: honest unknown, never guessed.
pub const NT_SYSCALLS: &[NtSyscall] = &[
    NtSyscall { name: "NtCreateMutant", nr: None, params: P_HANDLE_OUT },
    NtSyscall { name: "NtCreateEvent", nr: None, params: P_HANDLE_OUT },
    NtSyscall { name: "NtCreateFile", nr: None, params: P_HANDLE_OUT },
    NtSyscall { name: "NtClose", nr: None, params: &[
        NtParam { name: "Handle", ty: NtType::Handle, direction: Direction::In, buffer_len: None }] },
];
pub fn nt_syscall(name: &str) -> Option<&'static NtSyscall> {
    NT_SYSCALLS.iter().find(|s| s.name == name)
}

// ---- Lind dispatch / cage ----
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RegionTable { pub regions: BTreeMap<u64, u64> } // base -> len
impl RegionTable {
    pub fn contains(&self, addr: u64) -> bool {
        self.regions.iter().any(|(b, l)| addr >= *b && addr < b + l)
    }
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HandleTable { pub live: BTreeMap<i64, Subsystem> }
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CageState {
    pub pid: u32,
    pub fd_map: BTreeMap<i64, i32>, // NT handle -> Linux fd
    pub vmem: RegionTable,
    pub sync: HandleTable,
}
pub type Handler = fn(&mut CageState, &[u64]) -> i64;
pub struct DispatchTable { pub handlers: &'static [Handler] }
impl DispatchTable {
    pub fn dispatch(&self, cage: &mut CageState, nr: usize, args: &[u64]) -> i64 {
        match self.handlers.get(nr) {
            Some(h) => h(cage, args),
            None => -1, // honest error, no zero placeholder success
        }
    }
}


// ---- 7. ntsync Event/Semaphore ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtSyncEvent { pub signaled: bool, pub manual_reset: bool }
impl NtSyncEvent {
    pub fn set(&mut self) { self.signaled = true; }
    pub fn reset(&mut self) { self.signaled = false; }
    /// Poll wait: auto-reset consumes signal, manual-reset keeps it.
    pub fn wait_poll(&mut self) -> bool {
        if !self.signaled { return false; }
        if !self.manual_reset { self.signaled = false; }
        true
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtSyncSemaphore { pub count: u32, pub max: u32 }
impl NtSyncSemaphore {
    pub fn acquire(&mut self) -> bool {
        if self.count == 0 { return false; }
        self.count -= 1; true
    }
    pub fn release(&mut self, n: u32) -> Result<u32, &'static str> {
        let prev = self.count;
        if prev.checked_add(n).map_or(true, |v| v > self.max) { return Err("semaphore limit"); }
        self.count += n; Ok(prev)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtSyncDevice { pub present: bool }
impl NtSyncDevice {
    pub const PATH: &'static str = "/dev/ntsync";
    pub fn usable(&self) -> bool { self.present }
}

// ---- 8. DMTCP/CRIU checkpoint state ----
pub const CRIU_LINKED: bool = false; // GPL-2.0-only: external test tool only
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointSnapshot {
    pub epoch: u64, pub dmtcp_image_present: bool,
    pub savevm_present: bool, pub guest_stopped: bool,
}
impl CheckpointSnapshot {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.guest_stopped { return Err("guest not stopped"); }
        if !self.dmtcp_image_present { return Err("missing DMTCP half"); }
        if !self.savevm_present { return Err("missing savevm half"); }
        Ok(())
    }
}

// ---- 9. Perfetto/wstrace TracePacket/SyscallEvent ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyscallEvent { pub ts_ns: u64, pub pid: u32, pub nr: u32, pub args: [u64; 4], pub ret: i64 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracePacket { pub seq: u64, pub events: Vec<SyscallEvent> }
impl TracePacket {
    pub fn checksum(&self) -> u64 {
        let mut h = self.seq ^ 0x9e37_79b9_7f4a_7c15;
        for e in &self.events { h = h.wrapping_mul(0x100_0000_01b3) ^ e.ts_ns ^ (e.nr as u64) ^ (e.ret as u64); }
        h
    }
    pub fn monotonic(&self) -> bool { self.events.windows(2).all(|w| w[0].ts_ns <= w[1].ts_ns) }
}

// ---- 10. sigmd Buffer/Expression ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferExpr { Fixed(u64), ParamTimes(usize, u64), NullTerminated }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferSpec { pub param: usize, pub expr: BufferExpr }
impl BufferExpr {
    pub fn eval(&self, params: &[u64]) -> Option<u64> {
        match *self {
            BufferExpr::Fixed(n) => Some(n),
            BufferExpr::ParamTimes(i, k) => params.get(i).and_then(|v| v.checked_mul(k)),
            BufferExpr::NullTerminated => None, // needs memory scan, honest unknown
        }
    }
}
impl BufferSpec {
    pub fn resolve(&self, params: &[u64]) -> Option<u64> {
        params.get(self.param)?; self.expr.eval(params)
    }
}

// ---- 11. seacomb Policy/Action ----
pub type Action = Decision;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy { pub rules: Vec<Rule>, pub default: Action }
impl Policy {
    pub fn compile(self) -> VerifiedPolicy {
        VerifiedPolicy::compile(PolicySource { rules: self.rules, default: self.default })
    }
}

// ---- 12. QEMU MicrovmConfig/QmpChannel (separate process) ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicrovmConfig { pub memory_mb: u32, pub vcpus: u32, pub pcie: bool }
impl MicrovmConfig {
    pub const MACHINE: &'static str = "microvm";
    pub const BIOS: &'static str = "qboot.rom";
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.memory_mb < 128 { return Err("memory too small"); }
        if self.vcpus == 0 || self.vcpus > 64 { return Err("bad vcpus"); }
        Ok(())
    }
    pub fn machine_arg(&self) -> String {
        if self.pcie { "microvm,pcie=on".into() } else { "microvm".into() }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QmpChannel { pub socket_path: String }
impl QmpChannel {
    pub fn command(&self, execute: &str) -> String {
        format!("{{\"execute\":\"{}\"}}", execute)
    }
    pub fn valid(&self) -> bool { self.socket_path.starts_with('/') }
}


#[cfg(feature = "handle-truth")]
pub mod fam13 {
use super::*;
// ---- 13. Handle table (ground truth) ----
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GroundTruthHandles { pub table: BTreeMap<i64, Subsystem>, pub next: i64 }
impl GroundTruthHandles {
    pub fn alloc(&mut self, kind: Subsystem) -> i64 {
        self.next += 4; let h = self.next; self.table.insert(h, kind); h
    }
    pub fn close(&mut self, h: i64) -> bool { self.table.remove(&h).is_some() }
    pub fn live(&self, h: i64) -> Option<Subsystem> { self.table.get(&h).copied() }
}

}
#[cfg(feature = "handle-truth")]
pub use fam13::*;
#[cfg(feature = "registry-truth")]
pub mod fam14 {
use super::*;
// ---- 14. Registry hive, read-only view ----
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HiveView { pub values: BTreeMap<String, u32>, pub read_only: bool }
impl HiveView {
    pub fn get(&self, key: &str) -> Option<u32> { self.values.get(key).copied() }
    pub fn set(&mut self, key: &str, v: u32) -> Result<(), &'static str> {
        if self.read_only { return Err("hive read-only"); }
        self.values.insert(key.into(), v); Ok(())
    }
}

}
#[cfg(feature = "registry-truth")]
pub use fam14::*;
#[cfg(feature = "loader-pe")]
pub mod fam15 {
use super::*;
// ---- 15. PE / LDR ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeImage { pub machine: u16, pub sections: u16, pub entry_rva: u32 }
impl PeImage {
    pub const MACHINE_AMD64: u16 = 0x8664;
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" { return None; }
        let pe = u32::from_le_bytes(bytes[0x3c..0x40].try_into().ok()?) as usize;
        if bytes.len() < pe + 24 || &bytes[pe..pe+4] != b"PE\0\0" { return None; }
        let machine = u16::from_le_bytes(bytes[pe+4..pe+6].try_into().ok()?);
        let sections = u16::from_le_bytes(bytes[pe+6..pe+8].try_into().ok()?);
        let entry_rva = u32::from_le_bytes(bytes[pe+24+16..pe+24+20].try_into().ok()?);
        Some(Self { machine, sections, entry_rva })
    }
    pub fn is_amd64(&self) -> bool { self.machine == Self::MACHINE_AMD64 }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdrEntry { pub name: String, pub base: u64, pub size: u64 }
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LdrList { pub entries: Vec<LdrEntry> }
impl LdrList {
    pub fn find(&self, name: &str) -> Option<&LdrEntry> {
        self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))
    }
}

}
#[cfg(feature = "loader-pe")]
pub use fam15::*;
#[cfg(feature = "peb-teb")]
pub mod fam16 {
use super::*;
// ---- 16. PEB / TEB shapes ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peb { pub image_base: u64, pub session_id: u32, pub being_debugged: bool }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Teb { pub tid: u32, pub last_error: u32, pub stack_base: u64 }
impl Peb {
    pub fn validate(&self) -> bool { self.image_base != 0 && self.session_id != 0 }
}

}
#[cfg(feature = "peb-teb")]
pub use fam16::*;
#[cfg(feature = "apiset")]
pub mod fam17 {
use super::*;
// ---- 17. API-set ----
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApiSet { pub map: BTreeMap<String, String> }
impl ApiSet {
    pub fn resolve(&self, dll: &str) -> Option<&str> {
        self.map.get(&dll.to_ascii_lowercase()).map(|s| s.as_str())
    }
}

}
#[cfg(feature = "apiset")]
pub use fam17::*;
#[cfg(feature = "alpc-inproc")]
pub mod fam18 {
use super::*;
// ---- 18. ALPC in-process only (no new IPC seam) ----
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AlpcPort { pub name: String, pub queue: Vec<Vec<u8>> }
impl AlpcPort {
    pub fn send(&mut self, msg: Vec<u8>) { self.queue.push(msg); }
    pub fn recv(&mut self) -> Option<Vec<u8>> {
        if self.queue.is_empty() { None } else { Some(self.queue.remove(0)) }
    }
}

}
#[cfg(feature = "alpc-inproc")]
pub use fam18::*;
#[cfg(feature = "trace-etw")]
pub mod fam19 {
use super::*;
// ---- 19. ETW test-only ----
pub const ETW_RUNTIME_LINKED: bool = false;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EtwEvent { pub id: u16, pub level: u8 }

}
#[cfg(feature = "trace-etw")]
pub use fam19::*;
#[cfg(feature = "sxs")]
pub mod fam20 {
use super::*;
// ---- 20. SxS ----
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SxsAssembly { pub name: String, pub version: (u16, u16, u16, u16) }
impl SxsAssembly {
    pub fn satisfies(&self, min: (u16, u16, u16, u16)) -> bool { self.version >= min }
}

}
#[cfg(feature = "sxs")]
pub use fam20::*;
#[cfg(feature = "harness-mono-gecko")]
pub mod fam21 {
use super::*;
// ---- 21. Mono/Gecko fixture ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureKind { Mono, Gecko }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fixture { pub kind: FixtureKind, pub present: bool, pub version_ok: bool }
impl Fixture { pub fn usable(&self) -> bool { self.present && self.version_ok } }

}
#[cfg(feature = "harness-mono-gecko")]
pub use fam21::*;
#[cfg(feature = "graphics-hotpath")]
pub mod fam22 {
use super::*;
// ---- 22. vkd3d hot-path ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vkd3dHotPath { pub device_present: bool, pub queue_families: u32 }
impl Vkd3dHotPath {
    pub fn ready(&self) -> bool { self.device_present && self.queue_families > 0 }
}

}
#[cfg(feature = "graphics-hotpath")]
pub use fam22::*;
#[cfg(feature = "arch-arm64")]
pub mod fam23 {
use super::*;
// ---- 23. FEX/Box64 thunk, non-x86 only ----
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostArch { X86_64, Aarch64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThunkLayer { pub host: HostArch }
impl ThunkLayer {
    pub fn needed(&self) -> bool { self.host != HostArch::X86_64 }
}

}
#[cfg(feature = "arch-arm64")]
pub use fam23::*;
#[cfg(feature = "container-oci")]
pub mod fam25 {
use super::*;
// ---- 25. Docker / OCI container shape (pattern only, no daemon) ----
// Source read: moby/moby a59bf47 (api/types/container Config/HostConfig/
// Resources), opencontainers/runtime-spec daf62c3 (Spec/Linux/Windows),
// image-spec 4feed4a (Manifest/RootFS/Image), runc e1a1ad5
// (libcontainer/configs Config). All Apache-2.0; no code copied.
// Mapping: image layers = WinRoot base + app layer(s), writable layer =
// prefix overlay; Linux namespaces+cgroup wrap the Wine process;
// OCI Windows.layerFolders = layer dirs, HyperV isolation NOT adopted
// (VM leg is existing QEMU-thin). dockerd/containerd/runc as a daemon
// would be a new seam: rejected, translator keeps lifecycle, wineserver
// stays authority.
pub const DOCKER_DAEMON_ADOPTED: bool = false;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerDescriptor { pub digest: String, pub media_type: String, pub size: u64 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinContainerImage {
    pub layers: Vec<LayerDescriptor>,   // OCI Manifest.layers, bottom..top
    pub diff_ids: Vec<String>,          // OCI RootFS.diff_ids, same order
    pub entrypoint: Vec<String>,        // moby Config.Entrypoint/Cmd
    pub env: Vec<(String, String)>,
    pub labels: BTreeMap<String, String>,
}
impl WinContainerImage {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.layers.is_empty() { return Err("image needs >=1 layer"); }
        if self.diff_ids.len() != self.layers.len() { return Err("diff_ids != layers"); }
        if self.layers.iter().any(|l| l.digest.is_empty() || l.size == 0) {
            return Err("layer digest/size empty");
        }
        if self.entrypoint.is_empty() { return Err("entrypoint empty"); }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NamespaceKind { Pid, Network, Mount, Ipc, Uts, User, Cgroup, Time }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CgroupLimits { pub memory_bytes: u64, pub cpu_quota_us: u64,
                          pub cpu_period_us: u64, pub pids_max: u64 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerMount { pub source: String, pub destination: String, pub read_only: bool }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinContainerSpec {
    pub image: WinContainerImage,
    pub args: Vec<String>,              // OCI Process.args
    pub cwd: String,                    // e.g. C:\app (NT path, translator-owned)
    pub root_read_only: bool,           // OCI Root.readonly; writes go to overlay
    pub writable_overlay: String,       // prefix overlay dir (top RW layer)
    pub mounts: Vec<ContainerMount>,    // OCI Mounts / moby HostConfig.Binds
    pub namespaces: Vec<NamespaceKind>, // OCI Linux.namespaces
    pub host_namespaces: bool,          // moby PidMode/NetworkMode=host: rejected
    pub privileged: bool,               // moby HostConfig.Privileged: rejected
    pub cgroup: CgroupLimits,           // OCI Linux.resources / moby Resources
    pub layer_folders: Vec<String>,     // OCI Windows.layerFolders
}
impl WinContainerSpec {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.image.validate()?;
        if self.privileged { return Err("privileged rejected"); }
        if self.host_namespaces { return Err("host namespaces rejected"); }
        if self.writable_overlay.is_empty() { return Err("writable overlay required"); }
        if self.layer_folders.len() != self.image.layers.len() {
            return Err("layer_folders != layers");
        }
        for need in [NamespaceKind::Pid, NamespaceKind::Mount, NamespaceKind::User] {
            if !self.namespaces.contains(&need) { return Err("missing core namespace"); }
        }
        if self.cgroup.memory_bytes == 0 || self.cgroup.pids_max == 0 {
            return Err("cgroup memory/pids limit required");
        }
        if self.cgroup.cpu_period_us > 0
            && self.cgroup.cpu_quota_us > self.cgroup.cpu_period_us * 64 {
            return Err("cpu quota implausible");
        }
        if self.mounts.iter().any(|m| m.destination.is_empty()) {
            return Err("mount destination empty");
        }
        Ok(())
    }
}
}
#[cfg(feature = "container-oci")]
pub use fam25::*;
// ---- 26. Dicker build manifest DAG (pattern only) ----
// Source read: mrjj/dicker 9e81aa8 (MIT, src/tasks.js, src/manifest.js):
// YAML/JSON manifest = task list, each task/tags/skip/dependsOn/args/
// context, paths relative to manifest dir, later manifests override by
// task name, required deps of a runnable task are un-skipped.
// Mapping: WinContainerImage build plan (WinRoot base -> deps -> app
// layer tasks), translator runs tasks in-process. Dicker shelling out to
// `docker build` is NOT adopted (daemon seam, family 25).
#[cfg(feature = "container-oci")]
pub mod fam26 {
use super::*;
pub const DICKER_DOCKER_CLI_ADOPTED: bool = false;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTask {
    pub name: String,
    pub depends_on: Vec<String>,
    pub skip: bool,
    pub tags: Vec<String>,
    pub args: BTreeMap<String, String>,
    pub context: String, // manifest-relative, never absolute host path leak
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildManifest { pub tasks: Vec<BuildTask> }
impl BuildManifest {
    /// Later manifest overrides earlier by task name (dicker mixin rule).
    pub fn merge(&mut self, other: BuildManifest) {
        for t in other.tasks {
            if let Some(slot) = self.tasks.iter_mut().find(|x| x.name == t.name) {
                *slot = t;
            } else { self.tasks.push(t); }
        }
    }
    /// Topo order of runnable tasks; skipped tasks excluded unless a
    /// runnable task depends on them (then they run). Err on dup,
    /// unknown dep, or cycle.
    pub fn order(&self) -> Result<Vec<String>, &'static str> {
        let mut names = BTreeMap::new();
        for t in &self.tasks {
            if t.name.is_empty() || names.insert(t.name.as_str(), t).is_some() {
                return Err("dup/empty task");
            }
        }
        let mut needed: BTreeMap<&str, bool> = BTreeMap::new();
        fn mark<'a>(n: &'a str, names: &BTreeMap<&'a str, &'a BuildTask>,
                    needed: &mut BTreeMap<&'a str, bool>) -> Result<(), &'static str> {
            let t = names.get(n).ok_or("unknown dep")?;
            if needed.insert(n, true).is_some() { return Ok(()); }
            for d in &t.depends_on { mark(d, names, needed)?; }
            Ok(())
        }
        for t in &self.tasks { if !t.skip { mark(&t.name, &names, &mut needed)?; } }
        let mut out = Vec::new();
        let mut state: BTreeMap<&str, u8> = BTreeMap::new(); // 1=visiting 2=done
        fn visit<'a>(n: &'a str, names: &BTreeMap<&'a str, &'a BuildTask>,
                     needed: &BTreeMap<&'a str, bool>, state: &mut BTreeMap<&'a str, u8>,
                     out: &mut Vec<String>) -> Result<(), &'static str> {
            match state.get(n) { Some(2) => return Ok(()), Some(1) => return Err("cycle"), _ => {} }
            state.insert(n, 1);
            for d in &names[n].depends_on {
                if needed.contains_key(d.as_str()) { visit(d, names, needed, state, out)?; }
            }
            state.insert(n, 2);
            out.push(n.to_string());
            Ok(())
        }
        for t in &self.tasks {
            if needed.contains_key(t.name.as_str()) {
                visit(&t.name, &names, &needed, &mut state, &mut out)?;
            }
        }
        Ok(out)
    }
}
}
#[cfg(feature = "container-oci")]
pub use fam26::*;
// ---- 27. Rocker multi-stage build (pattern only) ----
// Source read: grammarly/rocker da7d6d0 (Apache-2.0, discontinued 2018,
// src/build/commands.go): Rockerfile superset of Dockerfile, client-driven
// (no context upload), MOUNT cache volume not in final image, EXPORT/
// IMPORT artifact between stages, template vars, TAG in file, ATTACH
// breakpoint, per-layer size report.
// Mapping: installer stage EXPORTs installed app tree -> runtime stage
// IMPORTs it into WinContainerImage app layer; MOUNT = installer/prefix
// cache kept out of shipped image; ATTACH = harness breakpoint only.
// Rocker's Docker client/daemon path NOT adopted (family 25 seam rule).
#[cfg(feature = "container-oci")]
pub mod fam27 {
use super::*;
pub const ROCKER_DOCKER_CLIENT_ADOPTED: bool = false;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageExport { pub source: String, pub dest: String }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildStage {
    pub name: String,
    pub base: String,                    // FROM: WinRoot base or prior stage
    pub exports: Vec<StageExport>,       // EXPORT: artifact to next stage
    pub imports: Vec<StageExport>,       // IMPORT: needs a prior EXPORT
    pub mount_caches: Vec<String>,       // MOUNT: cache, never shipped
    pub template_vars: BTreeMap<String, String>,
    pub attach_breakpoint: bool,         // ATTACH: harness only
    pub layer_sizes: Vec<u64>,           // per-layer size report
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StagePlan { pub stages: Vec<BuildStage> }
impl StagePlan {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.stages.is_empty() { return Err("no stages"); }
        let mut exported: Vec<&str> = Vec::new();
        for (i, s) in self.stages.iter().enumerate() {
            if s.name.is_empty() || s.base.is_empty() { return Err("stage name/base empty"); }
            for imp in &s.imports {
                if !exported.contains(&imp.source.as_str()) {
                    return Err("IMPORT without prior EXPORT");
                }
            }
            if s.mount_caches.iter().any(|m| m.is_empty()) { return Err("mount cache empty"); }
            // Cache must not double as an exported/shipped artifact.
            if s.exports.iter().any(|e| s.mount_caches.contains(&e.source)) {
                return Err("mount cache exported into image");
            }
            if s.attach_breakpoint && i + 1 == self.stages.len() && self.stages.len() > 1 {
                return Err("ATTACH in final shipped stage");
            }
            exported.extend(s.exports.iter().map(|e| e.dest.as_str()));
        }
        Ok(())
    }
    pub fn total_layer_bytes(&self) -> u64 {
        self.stages.iter().flat_map(|s| s.layer_sizes.iter()).sum()
    }
}
}
#[cfg(feature = "container-oci")]
pub use fam27::*;
// ---- 28. Podman pod shape (pattern only, daemonless) ----
// Podman pods: an infra container holds the shared namespaces
// (net/ipc/uts by default, pid optional), member containers join the
// infra namespaces, share volumes and a pod-level cgroup, and start/
// stop as one unit. Podman is daemonless: lifecycle is owned by the
// invoking process, which here is the translator. No podman/libpod/
// conmon daemon adopted (new seam); wineserver stays authority,
// QEMU-thin stays a separate GPL-firewalled process member.
#[cfg(feature = "container-oci")]
pub mod fam28 {
use super::*;
pub const PODMAN_DAEMON_ADOPTED: bool = false;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PodMemberRole { Infra, Translator, Wineserver, App, QemuThin }
impl PodMemberRole {
    fn rank(&self) -> u8 {
        match self { Self::Infra=>0, Self::Translator=>1, Self::Wineserver=>2,
                     Self::QemuThin=>3, Self::App=>4 }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartPolicy { Never, OnFailure, Always }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodMember {
    pub name: String,
    pub role: PodMemberRole,
    pub spec: Option<WinContainerSpec>, // infra may have none (pause-like)
    pub join_namespaces: Vec<NamespaceKind>, // subset of pod shared set
    pub restart: RestartPolicy,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinPod {
    pub name: String,
    pub shared_namespaces: Vec<NamespaceKind>, // held by infra member
    pub members: Vec<PodMember>,
    pub shared_volumes: Vec<ContainerMount>, // prefix + socket dir
    pub cgroup: CgroupLimits,                // pod-level parent cgroup
}
impl WinPod {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.name.is_empty() || self.members.is_empty() { return Err("pod name/members empty"); }
        for need in [NamespaceKind::Network, NamespaceKind::Ipc, NamespaceKind::Uts] {
            if !self.shared_namespaces.contains(&need) {
                return Err("pod must share net/ipc/uts (podman default)");
            }
        }
        if self.shared_volumes.is_empty()
            || self.shared_volumes.iter().any(|m| m.destination.is_empty()) {
            return Err("shared volume (prefix/sockets) required");
        }
        if self.cgroup.memory_bytes == 0 || self.cgroup.pids_max == 0 {
            return Err("pod cgroup memory/pids limit required");
        }
        let count = |r: PodMemberRole| self.members.iter().filter(|m| m.role == r).count();
        if count(PodMemberRole::Infra) != 1 { return Err("exactly one infra member"); }
        if count(PodMemberRole::Translator) != 1 { return Err("exactly one translator (lifecycle owner)"); }
        if count(PodMemberRole::Wineserver) != 1 { return Err("exactly one wineserver (authority)"); }
        if count(PodMemberRole::App) == 0 { return Err("at least one app member"); }
        if count(PodMemberRole::QemuThin) > 1 { return Err("at most one qemu-thin member"); }
        if self.members[0].role != PodMemberRole::Infra {
            return Err("infra member first (holds shared namespaces)");
        }
        let mut names: Vec<&str> = Vec::new();
        for m in &self.members {
            if m.name.is_empty() || names.contains(&m.name.as_str()) {
                return Err("dup/empty member name");
            }
            names.push(&m.name);
            if m.join_namespaces.iter().any(|n| !self.shared_namespaces.contains(n)) {
                return Err("member joins namespace pod does not share");
            }
            match m.role {
                PodMemberRole::Infra => {
                    if m.join_namespaces.len() != self.shared_namespaces.len() {
                        return Err("infra holds all shared namespaces");
                    }
                }
                PodMemberRole::Translator | PodMemberRole::Wineserver | PodMemberRole::App => {
                    for need in [NamespaceKind::Network, NamespaceKind::Ipc] {
                        if !m.join_namespaces.contains(&need) {
                            return Err("translator/wineserver/app join shared net+ipc");
                        }
                    }
                }
                PodMemberRole::QemuThin => {
                    // Separate process, GPL firewall: shared net + socket
                    // volume only, never the pod ipc namespace.
                    if !m.join_namespaces.contains(&NamespaceKind::Network)
                        || m.join_namespaces.contains(&NamespaceKind::Ipc) {
                        return Err("qemu-thin joins net only, not ipc");
                    }
                }
            }
            if let Some(spec) = &m.spec {
                spec.validate()?;
                if m.join_namespaces.iter().any(|n| !spec.namespaces.contains(n)) {
                    return Err("member spec missing joined namespace");
                }
            } else if m.role != PodMemberRole::Infra {
                return Err("non-infra member needs container spec");
            }
        }
        Ok(())
    }
    /// Start infra -> translator -> wineserver -> qemu-thin -> app(s);
    /// stop is the exact reverse. Pod is one lifecycle unit.
    pub fn start_order(&self) -> Vec<String> {
        let mut ms: Vec<&PodMember> = self.members.iter().collect();
        ms.sort_by_key(|m| m.role.rank());
        ms.iter().map(|m| m.name.clone()).collect()
    }
    pub fn stop_order(&self) -> Vec<String> {
        self.start_order().into_iter().rev().collect()
    }
}
}
#[cfg(feature = "container-oci")]
pub use fam28::*;
// ---- 24. wineserver-shm: PARKED (new seam, not adopted) ----
pub const WINESERVER_SHM_ADOPTED: bool = false;

#[cfg(test)]
mod tests {
    use super::*;
    struct Good;
    impl Norn for Good {
        fn consult(&self, e: &Event) -> Option<Proposal> {
            Some(Proposal { subsystem: e.subsystem, syscall: e.syscall,
                            action: ProposedAction::Invalidate, confidence: 90 })
        }
        fn verify(&self, _p: &Proposal) -> bool { true }
        fn receive_signal(&mut self, _e: &Event) -> Decision { Decision::Allow }
    }
    struct Bad;
    impl Norn for Bad {
        fn consult(&self, _e: &Event) -> Option<Proposal> { None }
        fn verify(&self, _p: &Proposal) -> bool { false }
        fn receive_signal(&mut self, _e: &Event) -> Decision { Decision::Allow }
    }
    #[test]
    fn struct_connections_5_cycles_fails0() {
        let mut fails = 0;
        for cycle in 0..5u32 {
            // SUD
            let r = SudRegion::new(0x1000, 0x1000).unwrap();
            if r.should_redirect(0x1500) { fails += 1; } // disabled = native
            r.set_enabled(true);
            if !r.should_redirect(0x1500) || r.should_redirect(0x2500) { fails += 1; }
            let c = SyscallCrossing { nr: cycle, args: [0; 4], dispatcher: DispatchKind::Sync };
            if c.route() != DispatchKind::Sync { fails += 1; }
            // Sandlock fail-closed
            let e = Event { subsystem: Subsystem::Sync, syscall: cycle, observed: Observation::HandleClosed };
            let mut g = FailClosed { inner: Good, min_confidence: 50 };
            if g.receive_signal(&e) != Decision::Continue { fails += 1; }
            let mut b = FailClosed { inner: Bad, min_confidence: 50 };
            if b.receive_signal(&e) != Decision::Deny { fails += 1; }
            // seacomb
            let pol = VerifiedPolicy::compile(PolicySource {
                rules: vec![Rule { syscall: cycle, decision: Decision::Allow }],
                default: Decision::Deny });
            if !pol.verify() || pol.decide(cycle) != Decision::Allow
                || pol.decide(cycle + 100) != Decision::Deny { fails += 1; }
            let mut tampered = pol.clone(); tampered.filter[0].decision = Decision::Deny;
            if tampered.decide(cycle) != Decision::Deny || tampered.verify() { fails += 1; }
            // phnt/sigmd
            match nt_syscall("NtCreateMutant") {
                Some(s) if s.nr.is_none() && s.params[0].buffer_len.is_some() => {}
                _ => fails += 1,
            }
            if nt_syscall("NtNope").is_some() { fails += 1; }
            // Lind cage/dispatch
            fn h(cage: &mut CageState, args: &[u64]) -> i64 {
                cage.fd_map.insert(args[0] as i64, 3); 0
            }
            let dt = DispatchTable { handlers: &[h] };
            let mut cage = CageState { pid: 1, ..Default::default() };
            cage.vmem.regions.insert(0x10000, 0x1000);
            if dt.dispatch(&mut cage, 0, &[7]) != 0 || cage.fd_map.get(&7) != Some(&3)
                || !cage.vmem.contains(0x10800) || dt.dispatch(&mut cage, 9, &[]) != -1 { fails += 1; }
        }
        assert_eq!(fails, 0, "struct_connections fails={fails}");
    }
    #[test]
    fn families_7_12_5_cycles_fails0() {
        let mut fails = 0;
        for _ in 0..5 {
            let mut ev = NtSyncEvent { signaled: false, manual_reset: false };
            if ev.wait_poll() { fails += 1; }
            ev.set(); if !ev.wait_poll() || ev.wait_poll() { fails += 1; }
            let mut sem = NtSyncSemaphore { count: 1, max: 2 };
            if !sem.acquire() || sem.acquire() || sem.release(3).is_ok()
                || sem.release(2) != Ok(0) { fails += 1; }
            if !(NtSyncDevice { present: true }).usable() { fails += 1; }
            let snap = CheckpointSnapshot { epoch: 1, dmtcp_image_present: true,
                savevm_present: true, guest_stopped: true };
            if snap.validate().is_err() || CRIU_LINKED { fails += 1; }
            let pkt = TracePacket { seq: 1, events: vec![
                SyscallEvent { ts_ns: 1, pid: 1, nr: 1, args: [0;4], ret: 0 },
                SyscallEvent { ts_ns: 2, pid: 1, nr: 2, args: [0;4], ret: 0 }] };
            if !pkt.monotonic() || pkt.checksum() == 0 { fails += 1; }
            let spec = BufferSpec { param: 0, expr: BufferExpr::ParamTimes(1, 2) };
            if spec.resolve(&[9, 21]) != Some(42)
                || BufferExpr::NullTerminated.eval(&[1]).is_some() { fails += 1; }
            let pol = Policy { rules: vec![Rule { syscall: 1, decision: Action::Allow }],
                               default: Action::Deny }.compile();
            if pol.decide(1) != Decision::Allow || pol.decide(2) != Decision::Deny { fails += 1; }
            let cfg = MicrovmConfig { memory_mb: 512, vcpus: 2, pcie: true };
            if cfg.validate().is_err() || cfg.machine_arg() != "microvm,pcie=on" { fails += 1; }
            let qmp = QmpChannel { socket_path: "/tmp/qmp.sock".into() };
            if !qmp.valid() || qmp.command("query-status") != "{\"execute\":\"query-status\"}" { fails += 1; }
        }
        assert_eq!(fails, 0, "families_7_12 fails={fails}");
    }
    #[test]
    fn families_13_23_5_cycles_fails0() {
        let mut fails = 0;
        for _ in 0..5 {
            let mut ht = GroundTruthHandles::default();
            let h = ht.alloc(Subsystem::Sync);
            if ht.live(h) != Some(Subsystem::Sync) || !ht.close(h) || ht.live(h).is_some() { fails += 1; }
            let mut hive = HiveView { values: BTreeMap::new(), read_only: true };
            if hive.set("k", 1).is_ok() { fails += 1; }
            hive.read_only = false;
            if hive.set("k", 7).is_err() || hive.get("k") != Some(7) { fails += 1; }
            let mut pe = vec![0u8; 0x100]; pe[0]=b'M'; pe[1]=b'Z';
            pe[0x3c]=0x80; pe[0x80]=b'P'; pe[0x81]=b'E';
            pe[0x84]=0x64; pe[0x85]=0x86; pe[0x86]=3;
            match PeImage::parse(&pe) { Some(i) if i.is_amd64() && i.sections==3 => {}, _ => fails += 1 }
            if PeImage::parse(b"nope").is_some() { fails += 1; }
            let ldr = LdrList { entries: vec![LdrEntry { name: "ntdll.dll".into(), base: 1, size: 2 }] };
            if ldr.find("NTDLL.DLL").is_none() { fails += 1; }
            if !(Peb { image_base: 1, session_id: 1, being_debugged: false }).validate() { fails += 1; }
            let _teb = Teb { tid: 1, last_error: 0, stack_base: 1 };
            let mut api = ApiSet::default();
            api.map.insert("api-ms-win-core-file-l1-1-0.dll".into(), "kernelbase.dll".into());
            if api.resolve("API-MS-WIN-CORE-FILE-L1-1-0.DLL") != Some("kernelbase.dll") { fails += 1; }
            let mut port = AlpcPort { name: "\\RPC Control\\x".into(), queue: vec![] };
            port.send(vec![1]); if port.recv() != Some(vec![1]) || port.recv().is_some() { fails += 1; }
            if ETW_RUNTIME_LINKED { fails += 1; }
            let _etw = EtwEvent { id: 1, level: 4 };
            if !(SxsAssembly { name: "a".into(), version: (6,0,0,0) }).satisfies((5,0,0,0)) { fails += 1; }
            if !(Fixture { kind: FixtureKind::Mono, present: true, version_ok: true }).usable() { fails += 1; }
            if !(Vkd3dHotPath { device_present: true, queue_families: 1 }).ready() { fails += 1; }
            if (ThunkLayer { host: HostArch::X86_64 }).needed()
                || !(ThunkLayer { host: HostArch::Aarch64 }).needed() { fails += 1; }
            if WINESERVER_SHM_ADOPTED { fails += 1; }
        }
        assert_eq!(fails, 0, "families_13_23 fails={fails}");
    }

    #[test]
    fn family25_docker_oci_5_cycles_fails0() {
        let mut fails = 0;
        for _ in 0..5 {
            let img = WinContainerImage {
                layers: vec![
                    LayerDescriptor { digest: "sha256:base".into(), media_type: "winroot".into(), size: 10 },
                    LayerDescriptor { digest: "sha256:app".into(), media_type: "app".into(), size: 5 }],
                diff_ids: vec!["sha256:d1".into(), "sha256:d2".into()],
                entrypoint: vec!["C:\\app\\app.exe".into()], env: vec![], labels: BTreeMap::new() };
            let spec = WinContainerSpec { image: img, args: vec![], cwd: "C:\\app".into(),
                root_read_only: true, writable_overlay: "prefix-overlay".into(), mounts: vec![],
                namespaces: vec![NamespaceKind::Pid, NamespaceKind::Mount, NamespaceKind::User,
                                 NamespaceKind::Network, NamespaceKind::Ipc, NamespaceKind::Uts,
                                 NamespaceKind::Cgroup],
                host_namespaces: false, privileged: false,
                cgroup: CgroupLimits { memory_bytes: 1<<31, cpu_quota_us: 100_000,
                                       cpu_period_us: 100_000, pids_max: 512 },
                layer_folders: vec!["layers/base".into(), "layers/app".into()] };
            if spec.validate().is_err() { fails += 1; }
            let mut bad = spec.clone(); bad.privileged = true;
            if bad.validate().is_ok() { fails += 1; }
            let mut bad = spec.clone(); bad.host_namespaces = true;
            if bad.validate().is_ok() { fails += 1; }
            let mut bad = spec.clone(); bad.image.diff_ids.pop();
            if bad.validate().is_ok() { fails += 1; }
            let mut bad = spec.clone(); bad.cgroup.memory_bytes = 0;
            if bad.validate().is_ok() { fails += 1; }
            if DOCKER_DAEMON_ADOPTED { fails += 1; }
        }
        assert_eq!(fails, 0, "family25 fails={fails}");
    }
    #[test]
    fn families_26_27_dicker_rocker_5_cycles_fails0() {
        let mut fails = 0;
        for _ in 0..5 {
            let task = |name: &str, deps: &[&str], skip: bool| BuildTask {
                name: name.into(), depends_on: deps.iter().map(|s| s.to_string()).collect(),
                skip, tags: vec![], args: BTreeMap::new(), context: ".".into() };
            let mut m = BuildManifest { tasks: vec![
                task("winroot", &[], false), task("deps", &["winroot"], true),
                task("app", &["deps"], false), task("extras", &[], true)] };
            // skipped dep of runnable app is un-skipped; extras stays out
            if m.order() != Ok(vec!["winroot".into(), "deps".into(), "app".into()]) { fails += 1; }
            m.merge(BuildManifest { tasks: vec![task("extras", &[], false)] });
            if m.order().map(|o| o.len()) != Ok(4) { fails += 1; }
            let cyc = BuildManifest { tasks: vec![task("a", &["b"], false), task("b", &["a"], false)] };
            if cyc.order().is_ok() { fails += 1; }
            let unknown = BuildManifest { tasks: vec![task("a", &["nope"], false)] };
            if unknown.order().is_ok() { fails += 1; }
            if DICKER_DOCKER_CLI_ADOPTED || ROCKER_DOCKER_CLIENT_ADOPTED { fails += 1; }
            let stage = |name: &str, exports: Vec<StageExport>, imports: Vec<StageExport>| BuildStage {
                name: name.into(), base: "winroot".into(), exports, imports,
                mount_caches: vec!["installer-cache".into()], template_vars: BTreeMap::new(),
                attach_breakpoint: false, layer_sizes: vec![10, 5] };
            let plan = StagePlan { stages: vec![
                stage("install", vec![StageExport { source: "C:\\app".into(), dest: "app-tree".into() }], vec![]),
                stage("runtime", vec![], vec![StageExport { source: "app-tree".into(), dest: "C:\\app".into() }])] };
            if plan.validate().is_err() || plan.total_layer_bytes() != 30 { fails += 1; }
            let mut bad = plan.clone(); bad.stages[0].exports.clear();
            if bad.validate().is_ok() { fails += 1; } // IMPORT without EXPORT
            let mut bad = plan.clone();
            bad.stages[0].exports[0].source = "installer-cache".into();
            if bad.validate().is_ok() { fails += 1; } // cache shipped
        }
        assert_eq!(fails, 0, "families_26_27 fails={fails}");
    }

    #[test]
    fn family28_podman_pod_5_cycles_fails0() {
        let mut fails = 0;
        for _ in 0..5 {
            let spec = || WinContainerSpec {
                image: WinContainerImage {
                    layers: vec![LayerDescriptor { digest: "sha256:base".into(),
                        media_type: "winroot".into(), size: 10 }],
                    diff_ids: vec!["sha256:d1".into()],
                    entrypoint: vec!["C:\\app\\app.exe".into()],
                    env: vec![], labels: BTreeMap::new() },
                args: vec![], cwd: "C:\\app".into(), root_read_only: true,
                writable_overlay: "prefix-overlay".into(), mounts: vec![],
                namespaces: vec![NamespaceKind::Pid, NamespaceKind::Mount,
                    NamespaceKind::User, NamespaceKind::Network,
                    NamespaceKind::Ipc, NamespaceKind::Uts, NamespaceKind::Cgroup],
                host_namespaces: false, privileged: false,
                cgroup: CgroupLimits { memory_bytes: 1<<30, cpu_quota_us: 100_000,
                    cpu_period_us: 100_000, pids_max: 256 },
                layer_folders: vec!["layers/base".into()] };
            let shared = vec![NamespaceKind::Network, NamespaceKind::Ipc, NamespaceKind::Uts];
            let member = |name: &str, role: PodMemberRole, join: Vec<NamespaceKind>| PodMember {
                name: name.into(), role,
                spec: if role == PodMemberRole::Infra { None } else { Some(spec()) },
                join_namespaces: join, restart: RestartPolicy::OnFailure };
            let pod = WinPod { name: "rustytree-app".into(),
                shared_namespaces: shared.clone(),
                members: vec![
                    member("infra", PodMemberRole::Infra, shared.clone()),
                    member("app", PodMemberRole::App, shared.clone()),
                    member("wineserver", PodMemberRole::Wineserver, shared.clone()),
                    member("qemu-thin", PodMemberRole::QemuThin, vec![NamespaceKind::Network]),
                    member("translator", PodMemberRole::Translator, shared.clone())],
                shared_volumes: vec![ContainerMount { source: "prefix".into(),
                    destination: "/prefix".into(), read_only: false },
                    ContainerMount { source: "sockets".into(),
                    destination: "/run/rt".into(), read_only: false }],
                cgroup: CgroupLimits { memory_bytes: 1<<32, cpu_quota_us: 200_000,
                    cpu_period_us: 100_000, pids_max: 1024 } };
            if pod.validate().is_err() { fails += 1; }
            if pod.start_order() != vec!["infra","translator","wineserver","qemu-thin","app"] { fails += 1; }
            if pod.stop_order() != vec!["app","qemu-thin","wineserver","translator","infra"] { fails += 1; }
            let mut bad = pod.clone(); bad.members.retain(|m| m.role != PodMemberRole::Wineserver);
            if bad.validate().is_ok() { fails += 1; } // authority required
            let mut bad = pod.clone();
            bad.members.iter_mut().find(|m| m.role == PodMemberRole::QemuThin)
                .unwrap().join_namespaces.push(NamespaceKind::Ipc);
            if bad.validate().is_ok() { fails += 1; } // qemu ipc = firewall breach
            let mut bad = pod.clone(); bad.shared_namespaces.retain(|n| *n != NamespaceKind::Ipc);
            if bad.validate().is_ok() { fails += 1; } // pod must share ipc
            let mut bad = pod.clone(); bad.members.swap(0, 1);
            if bad.validate().is_ok() { fails += 1; } // infra first
            if PODMAN_DAEMON_ADOPTED { fails += 1; }
        }
        assert_eq!(fails, 0, "family28 fails={fails}");
    }
}
