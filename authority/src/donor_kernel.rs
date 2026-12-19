// donor_kernel.rs — original, std-only Rust for RustyTree's authority crate.
//
// Pattern-adaptation credits (patterns only; no code copied from any of these):
//   * NekoNT — GPL-3.0, pattern-only, no copy (NT-shaped dispatch/registry shape)
//   * Pratech — GPL-3.0, pattern-only (trap-table / gate structure)
//   * Raven (mirkobrombin) — GPL-3.0, pattern-only (overlay / shell shape)
//   * Raven Colony — GPL-3.0, pattern-only (two-line selection shape)
//   * Xen — GPL-2.0, pattern-only (hypercall allowlist / VT-d gating shape)
//   * Aya — MIT OR Apache-2.0 (eBPF descriptor / program-type shape)
//   * nt61-core — MIT (NT 6.1 hive and shell shape)
// Every type, rule, and line below was written for this file. Semantics are
// RustyTree's own: deny by default, refuse with a named reason, and never
// fabricate a success value for a case that was not actually handled.
//
// Contents: 1 SudDispatchTable, 2 ArchitectureSelector, 3 WinRootOverlay,
// 4 HypercallGate, 5 EbpfObserverValidator, 6 Nt61Validator.
use std::collections::{BTreeMap, BTreeSet};
// Shared Windows-flavoured, winroot-relative path normalisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathProblem { Empty, Traversal, Invalid }
/// Normalise to a lowercase backslash-joined key. `..` is always refused
/// (even if it would stay inside): silently collapsing traversal is one
/// aliasing bug away from escaping the root, so paths must arrive clean.
fn normalize_key(input: &str) -> Result<String, PathProblem> {
    let s = input.trim();
    if s.is_empty() || s.contains('\0') { return Err(PathProblem::Empty); }
    let body: &str = if s.len() >= 2 && s.as_bytes()[1] == b':' {
        if !s.as_bytes()[0].is_ascii_alphabetic() { return Err(PathProblem::Invalid); }
        match s[2..].strip_prefix(['\\', '/']) {
            Some(rest) => rest,
            None => return Err(PathProblem::Invalid), // drive-relative `C:foo`
        }
    } else if s.contains(':') {
        return Err(PathProblem::Invalid);
    } else { s };
    let mut parts: Vec<String> = Vec::new();
    for comp in body.split(['\\', '/']) {
        match comp {
            "" | "." => continue,
            ".." => return Err(PathProblem::Traversal),
            _ => {
                if comp.contains(['*', '?', '<', '>', '|', '"']) || comp.ends_with(['.', ' ']) {
                    return Err(PathProblem::Invalid); }
                parts.push(comp.to_ascii_lowercase()); } } }
    if parts.is_empty() { Err(PathProblem::Empty) } else { Ok(parts.join("\\")) } }
// ---------------------------------------------------------------------------
// 1. SUD trap dispatch table: syscall number -> handler class, deny default.
// ---------------------------------------------------------------------------
/// NT native numbers sit low, win32k starts at 0x1000; headroom, not junk.
pub const MAX_SYSCALL_NR: u32 = 0x1FFF;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HandlerClass {
    NativeAllow,       // run natively on host, no trap work
    Translate,         // answer in the userspace authority translator
    ProxyToAuthority,  // forward across the SUD proxy
    VmEscalate,        // belongs in the VM line, not translation
    DenyExplicit,      // known number, deliberately refused
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchDecision {
    pub nr: u32,
    pub class: HandlerClass,
    /// True only for unregistered numbers (deny-by-default), as opposed to
    /// a deliberate `DenyExplicit` registration.
    pub denied_by_default: bool,
    pub reason: &'static str, }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterError {
    OutOfRange { nr: u32 },
    Duplicate { nr: u32, existing: HandlerClass }, }
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SudStats {
    pub native_allow: u64,
    pub translate: u64,
    pub proxy: u64,
    pub vm_escalate: u64,
    pub denied_explicit: u64,
    pub denied_by_default: u64,
    pub per_nr: BTreeMap<u32, u64>, }
impl SudStats {
    pub fn total(&self) -> u64 {
        self.native_allow + self.translate + self.proxy + self.vm_escalate
            + self.denied_explicit + self.denied_by_default }
    /// Class counters and per-number counters must agree.
    pub fn is_consistent(&self) -> bool {
        self.total() == self.per_nr.values().sum::<u64>() } }
#[derive(Debug, Clone, Default)]
pub struct SudDispatchTable {
    entries: BTreeMap<u32, HandlerClass>,
    stats: SudStats, }
impl SudDispatchTable {
    pub fn new() -> Self { Self::default() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn stats(&self) -> &SudStats { &self.stats }
    pub fn clear_stats(&mut self) { self.stats = SudStats::default(); }
    /// Look up without touching statistics.
    pub fn peek(&self, nr: u32) -> Option<HandlerClass> { self.entries.get(&nr).copied() }
    pub fn unregister(&mut self, nr: u32) -> Option<HandlerClass> { self.entries.remove(&nr) }
    pub fn register(&mut self, nr: u32, class: HandlerClass) -> Result<(), RegisterError> {
        if nr > MAX_SYSCALL_NR { return Err(RegisterError::OutOfRange { nr }); }
        if let Some(&existing) = self.entries.get(&nr) {
            return Err(RegisterError::Duplicate { nr, existing }); }
        self.entries.insert(nr, class);
        Ok(()) }
    /// Stops at the first error, keeping earlier registrations.
    pub fn register_all(&mut self, items: &[(u32, HandlerClass)]) -> Result<usize, RegisterError> {
        for &(nr, class) in items { self.register(nr, class)?; }
        Ok(items.len()) }
    /// Dispatch one trapped syscall. Unregistered numbers are denied by
    /// default — never guessed at, never silently allowed.
    pub fn dispatch(&mut self, nr: u32) -> DispatchDecision {
        *self.stats.per_nr.entry(nr).or_insert(0) += 1;
        match self.entries.get(&nr).copied() {
            Some(class) => {
                match class {
                    HandlerClass::NativeAllow => self.stats.native_allow += 1,
                    HandlerClass::Translate => self.stats.translate += 1,
                    HandlerClass::ProxyToAuthority => self.stats.proxy += 1,
                    HandlerClass::VmEscalate => self.stats.vm_escalate += 1,
                    HandlerClass::DenyExplicit => self.stats.denied_explicit += 1, }
                DispatchDecision { nr, class, denied_by_default: false, reason: match class {
                    HandlerClass::NativeAllow => "registered native fast path",
                    HandlerClass::Translate => "registered for authority translation",
                    HandlerClass::ProxyToAuthority => "registered for SUD proxy",
                    HandlerClass::VmEscalate => "registered for VM escalation",
                    HandlerClass::DenyExplicit => "explicitly denied by policy",
                } } }
            None => {
                self.stats.denied_by_default += 1;
                DispatchDecision { nr, class: HandlerClass::DenyExplicit,
                    denied_by_default: true,
                    reason: "unregistered syscall number: deny by default" } } } } }
// ---------------------------------------------------------------------------
// 2. Two-line architecture selector: translation line vs VM line.
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuArch { X86_64, X86, Arm64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppTraits {
    pub arch: CpuArch,
    pub kernel_mode_driver: bool,
    /// Network anti-cheat kernel component: deliberately never run.
    /// RustyTree is a compatibility runtime, not a bypass.
    pub anti_cheat_kernel: bool,
    pub direct_hardware_access: bool,
    pub dma_passthrough: bool,
    pub exact_hardware_timing: bool,
    pub undocumented_syscall_count: u32,
    pub uses_gui: bool,
    pub wow64_32bit: bool, }
impl Default for AppTraits {
    fn default() -> Self {
        Self { arch: CpuArch::X86_64, kernel_mode_driver: false, anti_cheat_kernel: false,
            direct_hardware_access: false, dma_passthrough: false,
            exact_hardware_timing: false, undocumented_syscall_count: 0,
            uses_gui: false, wow64_32bit: false } } }
/// Past this, the app depends on internals translation cannot vouch for.
pub const UNDOCUMENTED_SYSCALL_VM_THRESHOLD: u32 = 32;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchLine {
    Translation,     // genuine DLLs native on host, authority answers traps
    VirtualMachine,  // whole guest in a VM
    Refused,         // neither line will run it; reason named
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchSelection { pub line: ArchLine, pub reasons: Vec<&'static str> }
#[derive(Debug, Clone, Copy)]
pub struct ArchitectureSelector { pub host_arch: CpuArch }
impl ArchitectureSelector {
    pub fn new(host_arch: CpuArch) -> Self { Self { host_arch } }
    pub fn select(&self, app: &AppTraits) -> ArchSelection {
        if app.anti_cheat_kernel {
            return ArchSelection { line: ArchLine::Refused, reasons: vec![
                "anti-cheat kernel component is deliberately blocked on both lines"] }; }
        let mut vm: Vec<&'static str> = Vec::new();
        if app.arch != self.host_arch && !(app.wow64_32bit && app.arch == CpuArch::X86) {
            vm.push("guest arch differs from host: needs emulation in a VM"); }
        if app.kernel_mode_driver { vm.push("installs a kernel-mode driver: VM line owns ring 0"); }
        if app.direct_hardware_access { vm.push("direct hardware access cannot be translated"); }
        if app.dma_passthrough { vm.push("DMA passthrough needs IOMMU/VT-d under a hypervisor"); }
        if app.exact_hardware_timing { vm.push("exact hardware timing is not reproducible in translation"); }
        if app.undocumented_syscall_count > UNDOCUMENTED_SYSCALL_VM_THRESHOLD {
            vm.push("depends on many undocumented syscalls: VM line"); }
        if !vm.is_empty() { return ArchSelection { line: ArchLine::VirtualMachine, reasons: vm }; }
        let mut reasons = vec!["plain user-mode app: translation line"];
        if app.uses_gui { reasons.push("GUI windows map to host surfaces on the translation line"); }
        if app.wow64_32bit { reasons.push("32-bit WOW64 shape is carried by the translation line"); }
        ArchSelection { line: ArchLine::Translation, reasons } } }
// ---------------------------------------------------------------------------
// 3. WinRoot read-only overlay resolver: lower (read-only) + upper + whiteout.
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayLayer { Lower, Upper }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub key: String, // normalised lowercase key that matched
    pub layer: OverlayLayer,
    pub writable_in_place: bool, // lower never is; upper is
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayError {
    EmptyPath,
    Traversal { input: String },
    InvalidPath { input: String },
    Whiteout { key: String },
    NotFound { key: String },
    AlreadyInUpper { key: String }, }
fn overlay_key(input: &str) -> Result<String, OverlayError> {
    normalize_key(input).map_err(|p| match p {
        PathProblem::Empty => OverlayError::EmptyPath,
        PathProblem::Traversal => OverlayError::Traversal { input: input.to_string() },
        PathProblem::Invalid => OverlayError::InvalidPath { input: input.to_string() },
    }) }
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WritePlan {
    UpperDirect { key: String },
    CopyUpRequired { key: String }, // only in read-only lower
    CreateInUpper { key: String, clears_whiteout: bool }, }
/// A winroot view: immutable lower tree (the genuine install), writable
/// upper tree (per-app changes), whiteouts hiding lower entries.
/// Keys are case-insensitive, as Windows paths are.
#[derive(Debug, Clone, Default)]
pub struct WinRootOverlay {
    lower: BTreeSet<String>,
    upper: BTreeSet<String>,
    whiteouts: BTreeSet<String>, }
impl WinRootOverlay {
    pub fn new() -> Self { Self::default() }
    pub fn lower_len(&self) -> usize { self.lower.len() }
    pub fn upper_len(&self) -> usize { self.upper.len() }
    pub fn whiteout_len(&self) -> usize { self.whiteouts.len() }
    pub fn exists_visible(&self, path: &str) -> bool { self.resolve(path).is_ok() }
    /// Add to read-only lower. A whiteout over it still hides it.
    pub fn insert_lower(&mut self, path: &str) -> Result<bool, OverlayError> {
        Ok(self.lower.insert(overlay_key(path)?)) }
    /// Add to writable upper; creating over a whiteout clears it.
    pub fn insert_upper(&mut self, path: &str) -> Result<bool, OverlayError> {
        let key = overlay_key(path)?;
        self.whiteouts.remove(&key);
        Ok(self.upper.insert(key)) }
    /// Hide a path: removes any upper entry, masks the lower one.
    pub fn add_whiteout(&mut self, path: &str) -> Result<bool, OverlayError> {
        let key = overlay_key(path)?;
        self.upper.remove(&key);
        Ok(self.whiteouts.insert(key)) }
    pub fn remove_whiteout(&mut self, path: &str) -> Result<bool, OverlayError> {
        Ok(self.whiteouts.remove(&overlay_key(path)?)) }
    pub fn resolve(&self, path: &str) -> Result<Resolution, OverlayError> {
        let key = overlay_key(path)?;
        if self.whiteouts.contains(&key) { return Err(OverlayError::Whiteout { key }); }
        if self.upper.contains(&key) {
            return Ok(Resolution { key, layer: OverlayLayer::Upper, writable_in_place: true }); }
        if self.lower.contains(&key) {
            return Ok(Resolution { key, layer: OverlayLayer::Lower, writable_in_place: false }); }
        Err(OverlayError::NotFound { key }) }
    /// What a write must do. Never "write into lower": the genuine install
    /// stays byte-identical.
    pub fn write_plan(&self, path: &str) -> Result<WritePlan, OverlayError> {
        let key = overlay_key(path)?;
        if self.whiteouts.contains(&key) {
            return Ok(WritePlan::CreateInUpper { key, clears_whiteout: true }); }
        if self.upper.contains(&key) { return Ok(WritePlan::UpperDirect { key }); }
        if self.lower.contains(&key) { return Ok(WritePlan::CopyUpRequired { key }); }
        Ok(WritePlan::CreateInUpper { key, clears_whiteout: false }) }
    pub fn copy_up(&mut self, path: &str) -> Result<String, OverlayError> {
        let key = overlay_key(path)?;
        if self.whiteouts.contains(&key) { return Err(OverlayError::Whiteout { key }); }
        if self.upper.contains(&key) { return Err(OverlayError::AlreadyInUpper { key }); }
        if !self.lower.contains(&key) { return Err(OverlayError::NotFound { key }); }
        self.upper.insert(key.clone());
        Ok(key) }
    /// Merged visible listing, sorted, whiteouts applied, each key once.
    pub fn list_visible(&self) -> Vec<String> {
        let mut seen: BTreeSet<&String> = BTreeSet::new();
        for key in self.lower.iter().chain(self.upper.iter()) {
            if !self.whiteouts.contains(key) { seen.insert(key); } }
        seen.into_iter().cloned().collect() } }
// ---------------------------------------------------------------------------
// 4. Hypercall gate: allowlist, VT-d-required ops refused with a reason.
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HypercallOp {
    GetMonotonicTime, YieldCpu, WriteLog, QueryTopology,
    MapSharedPage, UnmapSharedPage,
    DmaMap, PciPassthrough, IommuMap, InterruptRemap, DeviceAssign,
    RebootGuest, }
impl HypercallOp {
    /// Only safe with an IOMMU (Intel VT-d) containing the device. Without
    /// VT-d they are refused, allowlist or not: uncontained DMA can
    /// overwrite the host.
    pub fn requires_vtd(self) -> bool {
        matches!(self, Self::DmaMap | Self::PciPassthrough | Self::IommuMap
            | Self::InterruptRemap | Self::DeviceAssign) }
    pub fn requires_guest_kernel(self) -> bool {
        matches!(self, Self::MapSharedPage | Self::UnmapSharedPage | Self::DmaMap
            | Self::PciPassthrough | Self::IommuMap | Self::InterruptRemap
            | Self::DeviceAssign | Self::RebootGuest) }
    pub fn name(self) -> &'static str {
        match self {
            Self::GetMonotonicTime => "GetMonotonicTime", Self::YieldCpu => "YieldCpu",
            Self::WriteLog => "WriteLog", Self::QueryTopology => "QueryTopology",
            Self::MapSharedPage => "MapSharedPage", Self::UnmapSharedPage => "UnmapSharedPage",
            Self::DmaMap => "DmaMap", Self::PciPassthrough => "PciPassthrough",
            Self::IommuMap => "IommuMap", Self::InterruptRemap => "InterruptRemap",
            Self::DeviceAssign => "DeviceAssign", Self::RebootGuest => "RebootGuest", } } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HypercallRequest { pub op: HypercallOp, pub from_guest_kernel: bool }
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    Allowed { op: HypercallOp },
    Refused { op: HypercallOp, reason: String }, }
impl GateDecision {
    pub fn is_allowed(&self) -> bool { matches!(self, Self::Allowed { .. }) } }
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateStats {
    pub allowed: u64,
    pub refused_not_allowlisted: u64,
    pub refused_vtd: u64,
    pub refused_privilege: u64, }
impl GateStats {
    pub fn total(&self) -> u64 {
        self.allowed + self.refused_not_allowlisted + self.refused_vtd + self.refused_privilege } }
#[derive(Debug, Clone)]
pub struct HypercallGate {
    allowlist: BTreeSet<HypercallOp>,
    vtd_available: bool,
    stats: GateStats, }
impl HypercallGate {
    /// Empty allowlist: everything refused until explicitly allowed.
    pub fn new(vtd_available: bool) -> Self {
        Self { allowlist: BTreeSet::new(), vtd_available, stats: GateStats::default() } }
    /// Conservative default: time, yield, log, topology, shared pages.
    /// No device ops, no reboot.
    pub fn with_default_allowlist(vtd_available: bool) -> Self {
        let mut gate = Self::new(vtd_available);
        for op in [HypercallOp::GetMonotonicTime, HypercallOp::YieldCpu, HypercallOp::WriteLog,
            HypercallOp::QueryTopology, HypercallOp::MapSharedPage, HypercallOp::UnmapSharedPage] {
            gate.allow(op); }
        gate }
    pub fn vtd_available(&self) -> bool { self.vtd_available }
    pub fn stats(&self) -> &GateStats { &self.stats }
    pub fn allow(&mut self, op: HypercallOp) -> bool { self.allowlist.insert(op) }
    pub fn disallow(&mut self, op: HypercallOp) -> bool { self.allowlist.remove(&op) }
    pub fn is_allowlisted(&self, op: HypercallOp) -> bool { self.allowlist.contains(&op) }
    /// Pure evaluation, no statistics. Order: allowlist first (unknown ops
    /// learn nothing), then VT-d, then privilege.
    pub fn evaluate(&self, req: &HypercallRequest) -> GateDecision {
        let op = req.op;
        if !self.allowlist.contains(&op) {
            return GateDecision::Refused { op,
                reason: format!("{} is not on the hypercall allowlist", op.name()) }; }
        if op.requires_vtd() && !self.vtd_available {
            return GateDecision::Refused { op, reason: format!(
                "{} requires VT-d (IOMMU) and VT-d is not available on this host; \
                 refusing rather than exposing uncontained DMA", op.name()) }; }
        if op.requires_guest_kernel() && !req.from_guest_kernel {
            return GateDecision::Refused { op,
                reason: format!("{} may only be requested by the guest kernel", op.name()) }; }
        GateDecision::Allowed { op } }
    /// Evaluate and record statistics.
    pub fn check(&mut self, req: &HypercallRequest) -> GateDecision {
        let decision = self.evaluate(req);
        match &decision {
            GateDecision::Allowed { .. } => self.stats.allowed += 1,
            GateDecision::Refused { op, .. } => {
                if !self.allowlist.contains(op) { self.stats.refused_not_allowlisted += 1; }
                else if op.requires_vtd() && !self.vtd_available { self.stats.refused_vtd += 1; }
                else { self.stats.refused_privilege += 1; } } }
        decision } }
// ---------------------------------------------------------------------------
// 5. eBPF observer descriptor validator: observer-only, no write maps.
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EbpfProgramType {
    Tracepoint, RawTracepoint, Kprobe, Uprobe, PerfEvent,
    // Below: can act on traffic/decisions, not just observe.
    Xdp, TcClassifier, Lsm, CgroupSkb, SocketFilter, KretprobeOverride, }
impl EbpfProgramType {
    pub fn is_observer_allowlisted(self) -> bool {
        matches!(self, Self::Tracepoint | Self::RawTracepoint | Self::Kprobe
            | Self::Uprobe | Self::PerfEvent) }
    pub fn name(self) -> &'static str {
        match self {
            Self::Tracepoint => "tracepoint", Self::RawTracepoint => "raw_tracepoint",
            Self::Kprobe => "kprobe", Self::Uprobe => "uprobe", Self::PerfEvent => "perf_event",
            Self::Xdp => "xdp", Self::TcClassifier => "tc", Self::Lsm => "lsm",
            Self::CgroupSkb => "cgroup_skb", Self::SocketFilter => "socket_filter",
            Self::KretprobeOverride => "kretprobe_override", } } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EbpfMapKind { Array, Hash, PerCpuArray, RingBuffer, PerfEventArray }
impl EbpfMapKind {
    /// Output channels carry observations out; they are not a general
    /// write map the program can mutate and read back.
    pub fn is_output_channel(self) -> bool {
        matches!(self, Self::RingBuffer | Self::PerfEventArray) } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EbpfMapAccess {
    ReadOnly, ReadWrite, WriteOnly,
    OutputOnly, // write-only into an output channel only
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EbpfMapDesc { pub name: String, pub kind: EbpfMapKind, pub access: EbpfMapAccess }
/// Capabilities a descriptor claims. An observer claims none of these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EbpfCapabilities {
    pub writes_kernel_memory: bool,
    pub writes_user_memory: bool,
    pub overrides_return_value: bool,
    pub sends_signal: bool,
    pub redirects_or_drops_packet: bool,
    pub modifies_registers: bool, }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EbpfObserverDesc {
    pub name: String,
    pub program_type: EbpfProgramType,
    pub attach_point: String,
    pub maps: Vec<EbpfMapDesc>,
    pub capabilities: EbpfCapabilities,
    pub observer_only_declared: bool,
    pub gpl_compatible_license: bool, }
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EbpfViolation {
    BadName { name: String },
    ProgramTypeNotAllowlisted { program_type: EbpfProgramType },
    BadAttachPoint { attach_point: String },
    WriteMap { map: String },
    OutputAccessOnDataMap { map: String },
    DuplicateMap { map: String },
    CapabilityClaimed { capability: &'static str },
    ObserverOnlyNotDeclared,
    LicenseNotGplCompatible, }
pub struct EbpfObserverValidator;
impl EbpfObserverValidator {
    /// Collect every violation, not just the first, so a descriptor can be
    /// fixed in one pass. `Ok(())` means genuinely observer-only.
    pub fn validate(desc: &EbpfObserverDesc) -> Result<(), Vec<EbpfViolation>> {
        let mut v: Vec<EbpfViolation> = Vec::new();
        if desc.name.is_empty() || desc.name.len() > 64
            || !desc.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            v.push(EbpfViolation::BadName { name: desc.name.clone() }); }
        if !desc.program_type.is_observer_allowlisted() {
            v.push(EbpfViolation::ProgramTypeNotAllowlisted { program_type: desc.program_type }); }
        if desc.attach_point.is_empty() || desc.attach_point.len() > 128
            || !desc.attach_point.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '/' | '.')) {
            v.push(EbpfViolation::BadAttachPoint { attach_point: desc.attach_point.clone() }); }
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for map in &desc.maps {
            if !seen.insert(map.name.as_str()) {
                v.push(EbpfViolation::DuplicateMap { map: map.name.clone() }); }
            match map.access {
                EbpfMapAccess::ReadOnly => {}
                EbpfMapAccess::OutputOnly => {
                    if !map.kind.is_output_channel() {
                        v.push(EbpfViolation::OutputAccessOnDataMap { map: map.name.clone() }); } }
                EbpfMapAccess::ReadWrite | EbpfMapAccess::WriteOnly => {
                    v.push(EbpfViolation::WriteMap { map: map.name.clone() }); } } }
        let c = &desc.capabilities;
        for (claimed, label) in [
            (c.writes_kernel_memory, "writes_kernel_memory"),
            (c.writes_user_memory, "writes_user_memory"),
            (c.overrides_return_value, "overrides_return_value"),
            (c.sends_signal, "sends_signal"),
            (c.redirects_or_drops_packet, "redirects_or_drops_packet"),
            (c.modifies_registers, "modifies_registers"),
        ] {
            if claimed { v.push(EbpfViolation::CapabilityClaimed { capability: label }); } }
        if !desc.observer_only_declared { v.push(EbpfViolation::ObserverOnlyNotDeclared); }
        // Tracing helpers are GPL-only symbols; reject the shape up front
        // instead of failing at load time.
        if matches!(desc.program_type, EbpfProgramType::Tracepoint
            | EbpfProgramType::RawTracepoint | EbpfProgramType::Kprobe)
            && !desc.gpl_compatible_license {
            v.push(EbpfViolation::LicenseNotGplCompatible); }
        if v.is_empty() { Ok(()) } else { Err(v) } }
    pub fn is_valid(desc: &EbpfObserverDesc) -> bool { Self::validate(desc).is_ok() } }
// ---------------------------------------------------------------------------
// 6. NT 6.1 registry / shell shape validator: hive paths, taskbar entries.
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HiveKind { System, Software, Sam, Security, Default, UserNtUser, UsrClass }
impl HiveKind {
    /// Winroot-relative file the hive must live in (NT 6.1 layout).
    pub fn expected_relative_path(self) -> &'static str {
        match self {
            Self::System => "windows\\system32\\config\\system",
            Self::Software => "windows\\system32\\config\\software",
            Self::Sam => "windows\\system32\\config\\sam",
            Self::Security => "windows\\system32\\config\\security",
            Self::Default => "windows\\system32\\config\\default",
            Self::UserNtUser => "users\\default\\ntuser.dat",
            Self::UsrClass => "users\\default\\appdata\\local\\microsoft\\windows\\usrclass.dat", }
    }
    pub fn registry_path(self) -> &'static str {
        match self {
            Self::System => "\\Registry\\Machine\\SYSTEM",
            Self::Software => "\\Registry\\Machine\\SOFTWARE",
            Self::Sam => "\\Registry\\Machine\\SAM",
            Self::Security => "\\Registry\\Machine\\SECURITY",
            Self::Default => "\\Registry\\User\\.DEFAULT",
            Self::UserNtUser => "\\Registry\\User\\S-1-5-21-0-0-0-1000",
            Self::UsrClass => "\\Registry\\User\\S-1-5-21-0-0-0-1000_Classes", } }
    /// Machine hives a bootable NT 6.1 shape cannot be missing.
    pub fn is_required(self) -> bool {
        matches!(self, Self::System | Self::Software | Self::Sam | Self::Security | Self::Default) }
    pub fn all() -> [HiveKind; 7] {
        [Self::System, Self::Software, Self::Sam, Self::Security,
         Self::Default, Self::UserNtUser, Self::UsrClass] } }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiveSpec { pub kind: HiveKind, pub relative_path: String }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskbarEntry {
    pub label: String,
    pub target: String,
    pub pinned: bool,
    pub order: usize, }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSpec { pub explorer_path: String, pub taskbar: Vec<TaskbarEntry> }
pub const MAX_TASKBAR_ENTRIES: usize = 32;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nt61Violation {
    MissingRequiredHive { kind: HiveKind },
    DuplicateHive { kind: HiveKind },
    HivePathMismatch { kind: HiveKind, expected: &'static str, got: String },
    HivePathTraversal { kind: HiveKind, got: String },
    ExplorerPathMismatch { got: String },
    TooManyTaskbarEntries { count: usize },
    EmptyTaskbarLabel { order: usize },
    DuplicateTaskbarLabel { label: String },
    DuplicatePinnedTarget { target: String },
    TaskbarTargetOutsideWinRoot { label: String, target: String },
    TaskbarTargetNotExecutable { label: String, target: String },
    TaskbarOrderNotContiguous, }
pub struct Nt61Validator;
impl Nt61Validator {
    /// The canonical full hive set, exactly where NT 6.1 puts them.
    pub fn expected_hives() -> Vec<HiveSpec> {
        HiveKind::all().into_iter()
            .map(|kind| HiveSpec { kind, relative_path: kind.expected_relative_path().to_string() })
            .collect() }
    pub fn validate_hives(hives: &[HiveSpec]) -> Result<(), Vec<Nt61Violation>> {
        let mut v: Vec<Nt61Violation> = Vec::new();
        let mut seen: BTreeSet<HiveKind> = BTreeSet::new();
        for hive in hives {
            if !seen.insert(hive.kind) {
                v.push(Nt61Violation::DuplicateHive { kind: hive.kind });
                continue; }
            match normalize_key(&hive.relative_path) {
                Ok(key) if key == hive.kind.expected_relative_path() => {}
                Err(PathProblem::Traversal) => v.push(Nt61Violation::HivePathTraversal {
                    kind: hive.kind, got: hive.relative_path.clone() }),
                _ => v.push(Nt61Violation::HivePathMismatch { kind: hive.kind,
                    expected: hive.kind.expected_relative_path(),
                    got: hive.relative_path.clone() }), } }
        for kind in HiveKind::all() {
            if kind.is_required() && !seen.contains(&kind) {
                v.push(Nt61Violation::MissingRequiredHive { kind }); } }
        if v.is_empty() { Ok(()) } else { Err(v) } }
    pub fn validate_shell(shell: &ShellSpec) -> Result<(), Vec<Nt61Violation>> {
        let mut v: Vec<Nt61Violation> = Vec::new();
        match normalize_key(&shell.explorer_path) {
            Ok(key) if key == "windows\\explorer.exe" => {}
            _ => v.push(Nt61Violation::ExplorerPathMismatch { got: shell.explorer_path.clone() }), }
        if shell.taskbar.len() > MAX_TASKBAR_ENTRIES {
            v.push(Nt61Violation::TooManyTaskbarEntries { count: shell.taskbar.len() }); }
        let mut labels: BTreeSet<String> = BTreeSet::new();
        let mut pinned: BTreeSet<String> = BTreeSet::new();
        let mut orders: Vec<usize> = Vec::new();
        for entry in &shell.taskbar {
            orders.push(entry.order);
            let label = entry.label.trim().to_ascii_lowercase();
            if label.is_empty() {
                v.push(Nt61Violation::EmptyTaskbarLabel { order: entry.order });
            } else if !labels.insert(label) {
                v.push(Nt61Violation::DuplicateTaskbarLabel { label: entry.label.clone() }); }
            match normalize_key(&entry.target) {
                Ok(key) => {
                    if !key.starts_with("windows\\") && !key.starts_with("users\\") {
                        v.push(Nt61Violation::TaskbarTargetOutsideWinRoot {
                            label: entry.label.clone(), target: entry.target.clone() }); }
                    if !(key.ends_with(".exe") || key.ends_with(".lnk")) {
                        v.push(Nt61Violation::TaskbarTargetNotExecutable {
                            label: entry.label.clone(), target: entry.target.clone() }); }
                    if entry.pinned && !pinned.insert(key) {
                        v.push(Nt61Violation::DuplicatePinnedTarget { target: entry.target.clone() });
                    } }
                Err(_) => v.push(Nt61Violation::TaskbarTargetOutsideWinRoot {
                    label: entry.label.clone(), target: entry.target.clone() }), } }
        orders.sort_unstable();
        if orders.iter().enumerate().any(|(i, &o)| o != i) {
            v.push(Nt61Violation::TaskbarOrderNotContiguous); }
        if v.is_empty() { Ok(()) } else { Err(v) } }
    /// Combined shape check: hives plus shell, all violations together.
    pub fn validate(hives: &[HiveSpec], shell: &ShellSpec) -> Result<(), Vec<Nt61Violation>> {
        let mut v: Vec<Nt61Violation> = Vec::new();
        if let Err(mut e) = Self::validate_hives(hives) { v.append(&mut e); }
        if let Err(mut e) = Self::validate_shell(shell) { v.append(&mut e); }
        if v.is_empty() { Ok(()) } else { Err(v) } } }
#[cfg(test)]
mod tests {
    use super::*;
    // -- 1. SUD dispatch ----------------------------------------------------
    #[test] fn sud_empty_table_denies_by_default() {
        let mut t = SudDispatchTable::new();
        let d = t.dispatch(0x42);
        assert_eq!(d.class, HandlerClass::DenyExplicit);
        assert!(d.denied_by_default && d.reason.contains("deny by default"));
        assert_eq!(t.stats().denied_by_default, 1);
        assert!(t.is_empty() && t.stats().is_consistent()); }
    #[test] fn sud_each_handler_class_dispatches_and_counts() {
        let mut t = SudDispatchTable::new();
        let classes = [HandlerClass::NativeAllow, HandlerClass::Translate,
            HandlerClass::ProxyToAuthority, HandlerClass::VmEscalate, HandlerClass::DenyExplicit];
        for (i, c) in classes.iter().enumerate() { t.register(i as u32, *c).unwrap(); }
        for (i, c) in classes.iter().enumerate() {
            let d = t.dispatch(i as u32);
            assert_eq!((d.class, d.denied_by_default), (*c, false)); }
        let s = t.stats();
        assert_eq!((s.native_allow, s.translate, s.proxy, s.vm_escalate, s.denied_explicit),
            (1, 1, 1, 1, 1));
        assert_eq!(s.total(), 5);
        assert!(s.is_consistent()); }
    #[test] fn sud_duplicate_registration_refused_original_kept() {
        let mut t = SudDispatchTable::new();
        t.register(7, HandlerClass::Translate).unwrap();
        assert_eq!(t.register(7, HandlerClass::NativeAllow),
            Err(RegisterError::Duplicate { nr: 7, existing: HandlerClass::Translate }));
        assert_eq!(t.peek(7), Some(HandlerClass::Translate)); }
    #[test] fn sud_range_boundary() {
        let mut t = SudDispatchTable::new();
        assert!(t.register(0, HandlerClass::NativeAllow).is_ok());
        assert!(t.register(MAX_SYSCALL_NR, HandlerClass::Translate).is_ok()); // win32k range
        assert_eq!(t.register(MAX_SYSCALL_NR + 1, HandlerClass::Translate),
            Err(RegisterError::OutOfRange { nr: MAX_SYSCALL_NR + 1 }));
        assert_eq!(t.register(u32::MAX, HandlerClass::Translate),
            Err(RegisterError::OutOfRange { nr: u32::MAX })); }
    #[test] fn sud_register_all_stops_at_first_error() {
        let mut t = SudDispatchTable::new();
        let items = [(1, HandlerClass::Translate), (2, HandlerClass::ProxyToAuthority),
            (1, HandlerClass::NativeAllow), (3, HandlerClass::NativeAllow)];
        assert!(t.register_all(&items).is_err());
        assert_eq!(t.len(), 2);
        assert_eq!(t.peek(3), None); // never reached
    }
    #[test] fn sud_unregister_returns_to_deny_default() {
        let mut t = SudDispatchTable::new();
        t.register(9, HandlerClass::Translate).unwrap();
        assert_eq!(t.unregister(9), Some(HandlerClass::Translate));
        assert_eq!(t.unregister(9), None);
        assert!(t.dispatch(9).denied_by_default); }
    #[test] fn sud_peek_does_not_touch_stats() {
        let mut t = SudDispatchTable::new();
        t.register(3, HandlerClass::ProxyToAuthority).unwrap();
        assert_eq!(t.peek(3), Some(HandlerClass::ProxyToAuthority));
        assert_eq!(t.peek(4), None);
        assert_eq!(t.stats().total(), 0); }
    #[test] fn sud_clear_stats_keeps_entries() {
        let mut t = SudDispatchTable::new();
        t.register(3, HandlerClass::Translate).unwrap();
        t.dispatch(3); t.dispatch(99);
        t.clear_stats();
        assert_eq!(t.stats().total(), 0);
        assert_eq!(t.dispatch(3).class, HandlerClass::Translate);
        assert_eq!(t.stats().per_nr[&3], 1); }
    #[test] fn sud_per_nr_counts_repeat_hits() {
        let mut t = SudDispatchTable::new();
        t.register(5, HandlerClass::NativeAllow).unwrap();
        for _ in 0..7 { t.dispatch(5); }
        for _ in 0..3 { t.dispatch(6); }
        assert_eq!(t.stats().per_nr[&5], 7);
        assert_eq!(t.stats().per_nr[&6], 3);
        assert!(t.stats().is_consistent()); }
    #[test] fn sud_five_cycle_dispatch_is_stable() {
        let mut t = SudDispatchTable::new();
        t.register_all(&[(0x10, HandlerClass::Translate),
            (0x1010, HandlerClass::ProxyToAuthority),
            (0x20, HandlerClass::DenyExplicit)]).unwrap();
        for _ in 0..5 {
            assert_eq!(t.dispatch(0x10).class, HandlerClass::Translate);
            assert_eq!(t.dispatch(0x1010).class, HandlerClass::ProxyToAuthority);
            assert!(!t.dispatch(0x20).denied_by_default);
            assert!(t.dispatch(0x777).denied_by_default); }
        let s = t.stats();
        assert_eq!((s.translate, s.proxy, s.denied_explicit, s.denied_by_default), (5, 5, 5, 5));
        assert_eq!(s.total(), 20);
        assert!(s.is_consistent()); }
    // -- 2. Architecture selector -------------------------------------------
    fn sel(app: &AppTraits) -> ArchSelection {
        ArchitectureSelector::new(CpuArch::X86_64).select(app) }
    #[test] fn arch_plain_user_mode_is_translation() {
        let s = sel(&AppTraits::default());
        assert_eq!(s.line, ArchLine::Translation);
        assert_eq!(s.reasons.len(), 1); }
    #[test] fn arch_gui_and_wow64_stay_translation() {
        let app = AppTraits { arch: CpuArch::X86, wow64_32bit: true, uses_gui: true,
            ..AppTraits::default() };
        let s = sel(&app);
        assert_eq!(s.line, ArchLine::Translation);
        assert_eq!(s.reasons.len(), 3); }
    #[test] fn arch_kernel_driver_is_vm() {
        let app = AppTraits { kernel_mode_driver: true, ..AppTraits::default() };
        let s = sel(&app);
        assert_eq!(s.line, ArchLine::VirtualMachine);
        assert!(s.reasons[0].contains("kernel-mode driver")); }
    #[test] fn arch_anti_cheat_kernel_refused_on_both_lines() {
        // Even traits that would otherwise mean VM do not rescue it.
        let app = AppTraits { anti_cheat_kernel: true, kernel_mode_driver: true,
            dma_passthrough: true, ..AppTraits::default() };
        let s = sel(&app);
        assert_eq!(s.line, ArchLine::Refused);
        assert!(s.reasons[0].contains("deliberately blocked")); }
    #[test] fn arch_mismatch_is_vm_matching_host_is_translation() {
        let arm_app = AppTraits { arch: CpuArch::Arm64, ..AppTraits::default() };
        assert_eq!(sel(&arm_app).line, ArchLine::VirtualMachine);
        assert_eq!(ArchitectureSelector::new(CpuArch::Arm64).select(&arm_app).line,
            ArchLine::Translation);
        // 32-bit x86 without WOW64 shape cannot ride the translation line.
        let x86 = AppTraits { arch: CpuArch::X86, ..AppTraits::default() };
        assert_eq!(sel(&x86).line, ArchLine::VirtualMachine); }
    #[test] fn arch_hardware_traits_each_force_vm_and_accumulate() {
        for app in [
            AppTraits { direct_hardware_access: true, ..AppTraits::default() },
            AppTraits { dma_passthrough: true, ..AppTraits::default() },
            AppTraits { exact_hardware_timing: true, ..AppTraits::default() },
        ] { assert_eq!(sel(&app).line, ArchLine::VirtualMachine); }
        let all = AppTraits { direct_hardware_access: true, dma_passthrough: true,
            exact_hardware_timing: true, kernel_mode_driver: true, ..AppTraits::default() };
        assert_eq!(sel(&all).reasons.len(), 4); }
    #[test] fn arch_undocumented_threshold_boundary() {
        let at = AppTraits { undocumented_syscall_count: UNDOCUMENTED_SYSCALL_VM_THRESHOLD,
            ..AppTraits::default() };
        let over = AppTraits { undocumented_syscall_count: UNDOCUMENTED_SYSCALL_VM_THRESHOLD + 1,
            ..AppTraits::default() };
        assert_eq!(sel(&at).line, ArchLine::Translation);
        assert_eq!(sel(&over).line, ArchLine::VirtualMachine); }
    #[test] fn arch_five_cycle_selection_is_deterministic() {
        let apps = [AppTraits::default(),
            AppTraits { kernel_mode_driver: true, ..AppTraits::default() },
            AppTraits { anti_cheat_kernel: true, ..AppTraits::default() }];
        let first: Vec<ArchSelection> = apps.iter().map(sel).collect();
        for _ in 0..5 {
            assert_eq!(apps.iter().map(sel).collect::<Vec<_>>(), first); }
        assert_eq!(first.iter().map(|s| s.line).collect::<Vec<_>>(),
            vec![ArchLine::Translation, ArchLine::VirtualMachine, ArchLine::Refused]); }
    // -- 3. WinRoot overlay ---------------------------------------------------
    fn overlay() -> WinRootOverlay {
        let mut o = WinRootOverlay::new();
        o.insert_lower(r"Windows\System32\ntdll.dll").unwrap();
        o.insert_lower(r"Windows\explorer.exe").unwrap();
        o.insert_lower(r"Windows\System32\config\SYSTEM").unwrap();
        o }
    #[test] fn overlay_lower_resolves_read_only_case_and_slash_insensitive() {
        let o = overlay();
        for p in [r"windows\system32\ntdll.dll", "WINDOWS/SYSTEM32/NTDLL.DLL",
                  r"C:\Windows\System32\ntdll.dll", r"\Windows\.\System32\ntdll.dll"] {
            let r = o.resolve(p).unwrap();
            assert_eq!((r.layer, r.writable_in_place), (OverlayLayer::Lower, false), "{p}");
            assert_eq!(r.key, r"windows\system32\ntdll.dll"); } }
    #[test] fn overlay_upper_shadows_lower_and_is_writable() {
        let mut o = overlay();
        assert!(o.insert_upper(r"Windows\System32\NTDLL.DLL").unwrap());
        let r = o.resolve(r"windows\system32\ntdll.dll").unwrap();
        assert_eq!((r.layer, r.writable_in_place), (OverlayLayer::Upper, true));
        assert_eq!(o.lower_len(), 3); // lower untouched
    }
    #[test] fn overlay_whiteout_hides_lower_and_upper() {
        let mut o = overlay();
        o.insert_upper(r"Windows\explorer.exe").unwrap();
        assert!(o.add_whiteout(r"windows\EXPLORER.EXE").unwrap());
        assert_eq!(o.resolve(r"Windows\explorer.exe"),
            Err(OverlayError::Whiteout { key: r"windows\explorer.exe".into() }));
        assert!(!o.exists_visible(r"Windows\explorer.exe"));
        assert_eq!(o.upper_len(), 0); }
    #[test] fn overlay_remove_whiteout_restores_lower() {
        let mut o = overlay();
        o.add_whiteout(r"Windows\explorer.exe").unwrap();
        assert!(o.remove_whiteout(r"WINDOWS\EXPLORER.EXE").unwrap());
        assert!(!o.remove_whiteout(r"Windows\explorer.exe").unwrap());
        assert_eq!(o.resolve(r"Windows\explorer.exe").unwrap().layer, OverlayLayer::Lower); }
    #[test] fn overlay_insert_upper_clears_whiteout() {
        let mut o = overlay();
        o.add_whiteout(r"Windows\explorer.exe").unwrap();
        o.insert_upper(r"Windows\explorer.exe").unwrap();
        assert_eq!(o.whiteout_len(), 0);
        assert_eq!(o.resolve(r"Windows\explorer.exe").unwrap().layer, OverlayLayer::Upper); }
    #[test] fn overlay_traversal_always_refused() {
        let mut o = overlay();
        for p in [r"..\secret", r"Windows\..\secret", r"C:\Windows\..\..\secret",
                  "a/../../b", r"Windows\System32\..\..\..\boot.ini"] {
            assert!(matches!(o.resolve(p), Err(OverlayError::Traversal { .. })), "{p}");
            assert!(matches!(o.insert_upper(p), Err(OverlayError::Traversal { .. })), "{p}");
            assert!(matches!(o.add_whiteout(p), Err(OverlayError::Traversal { .. })), "{p}"); }
        assert_eq!(o.upper_len(), 0); }
    #[test] fn overlay_invalid_and_empty_paths_refused() {
        let o = overlay();
        assert_eq!(o.resolve(""), Err(OverlayError::EmptyPath));
        assert_eq!(o.resolve("   "), Err(OverlayError::EmptyPath));
        assert_eq!(o.resolve(r"\"), Err(OverlayError::EmptyPath));
        for p in [r"C:Windows\explorer.exe", r"Windows\*.dll", r"Windows\explorer.exe.",
                  "Windows\\bad|name", "1:\\Windows\\explorer.exe"] {
            assert!(matches!(o.resolve(p), Err(OverlayError::InvalidPath { .. })), "{p}"); } }
    #[test] fn overlay_not_found_is_named() {
        let o = overlay();
        assert_eq!(o.resolve(r"Windows\missing.dll"),
            Err(OverlayError::NotFound { key: r"windows\missing.dll".into() })); }
    #[test] fn overlay_write_plan_covers_all_four_cases() {
        let mut o = overlay();
        o.insert_upper(r"Windows\app.ini").unwrap();
        o.add_whiteout(r"Windows\explorer.exe").unwrap();
        assert_eq!(o.write_plan(r"Windows\app.ini").unwrap(),
            WritePlan::UpperDirect { key: r"windows\app.ini".into() });
        assert_eq!(o.write_plan(r"Windows\System32\ntdll.dll").unwrap(),
            WritePlan::CopyUpRequired { key: r"windows\system32\ntdll.dll".into() });
        assert_eq!(o.write_plan(r"Windows\new.txt").unwrap(),
            WritePlan::CreateInUpper { key: r"windows\new.txt".into(), clears_whiteout: false });
        assert_eq!(o.write_plan(r"Windows\explorer.exe").unwrap(),
            WritePlan::CreateInUpper { key: r"windows\explorer.exe".into(), clears_whiteout: true });
    }
    #[test] fn overlay_copy_up_then_upper_and_second_copy_refused() {
        let mut o = overlay();
        let key = o.copy_up(r"Windows\System32\ntdll.dll").unwrap();
        assert_eq!(key, r"windows\system32\ntdll.dll");
        assert_eq!(o.resolve(&key).unwrap().layer, OverlayLayer::Upper);
        assert_eq!(o.copy_up(&key), Err(OverlayError::AlreadyInUpper { key })); }
    #[test] fn overlay_copy_up_errors_are_honest() {
        let mut o = overlay();
        assert!(matches!(o.copy_up(r"Windows\nope.dll"), Err(OverlayError::NotFound { .. })));
        o.add_whiteout(r"Windows\explorer.exe").unwrap();
        assert!(matches!(o.copy_up(r"Windows\explorer.exe"), Err(OverlayError::Whiteout { .. }))); }
    #[test] fn overlay_list_visible_merged_sorted_whiteout_applied() {
        let mut o = overlay();
        o.insert_upper(r"Windows\System32\ntdll.dll").unwrap(); // shadow, listed once
        o.insert_upper(r"Users\Default\app.ini").unwrap();
        o.add_whiteout(r"Windows\System32\config\SYSTEM").unwrap();
        assert_eq!(o.list_visible(), vec![
            r"users\default\app.ini".to_string(),
            r"windows\explorer.exe".to_string(),
            r"windows\system32\ntdll.dll".to_string()]); }
    #[test] fn overlay_five_cycle_resolve_is_stable() {
        let mut o = overlay();
        o.insert_upper(r"Windows\app.ini").unwrap();
        o.add_whiteout(r"Windows\explorer.exe").unwrap();
        let listing = o.list_visible();
        for _ in 0..5 {
            assert_eq!(o.resolve(r"Windows\System32\ntdll.dll").unwrap().layer, OverlayLayer::Lower);
            assert_eq!(o.resolve(r"Windows\app.ini").unwrap().layer, OverlayLayer::Upper);
            assert!(matches!(o.resolve(r"Windows\explorer.exe"), Err(OverlayError::Whiteout { .. })));
            assert!(!o.insert_lower(r"Windows\System32\ntdll.dll").unwrap()); // idempotent
            assert_eq!(o.list_visible(), listing); } }
    // -- 4. Hypercall gate ----------------------------------------------------
    fn req(op: HypercallOp, kernel: bool) -> HypercallRequest {
        HypercallRequest { op, from_guest_kernel: kernel } }
    #[test] fn gate_empty_allowlist_refuses_everything() {
        let g = HypercallGate::new(true);
        for op in [HypercallOp::GetMonotonicTime, HypercallOp::YieldCpu, HypercallOp::WriteLog] {
            assert!(!g.evaluate(&req(op, true)).is_allowed(), "{op:?}"); } }
    #[test] fn gate_default_allowlist_safe_ops_and_kernel_only_shared_page() {
        let g = HypercallGate::with_default_allowlist(false);
        for op in [HypercallOp::GetMonotonicTime, HypercallOp::YieldCpu,
                   HypercallOp::WriteLog, HypercallOp::QueryTopology] {
            assert!(g.evaluate(&req(op, false)).is_allowed(), "{op:?}"); }
        assert!(g.evaluate(&req(HypercallOp::MapSharedPage, true)).is_allowed());
        match g.evaluate(&req(HypercallOp::MapSharedPage, false)) {
            GateDecision::Refused { reason, .. } => assert!(reason.contains("guest kernel")),
            other => panic!("expected refusal, got {other:?}"), } }
    #[test] fn gate_default_allowlist_excludes_device_ops_and_reboot() {
        let g = HypercallGate::with_default_allowlist(true);
        for op in [HypercallOp::DmaMap, HypercallOp::PciPassthrough, HypercallOp::RebootGuest] {
            assert!(!g.is_allowlisted(op));
            assert!(!g.evaluate(&req(op, true)).is_allowed(), "{op:?}"); } }
    #[test] fn gate_vtd_op_allowlisted_but_no_vtd_refused_with_reason() {
        let mut g = HypercallGate::new(false);
        g.allow(HypercallOp::PciPassthrough);
        match g.check(&req(HypercallOp::PciPassthrough, true)) {
            GateDecision::Refused { reason, .. } => {
                assert!(reason.contains("VT-d"), "{reason}");
                assert!(reason.contains("PciPassthrough"), "{reason}"); }
            other => panic!("expected VT-d refusal, got {other:?}"), }
        assert_eq!(g.stats().refused_vtd, 1); }
    #[test] fn gate_all_vtd_ops_refused_without_vtd_allowed_with_it() {
        let vtd_ops = [HypercallOp::DmaMap, HypercallOp::PciPassthrough, HypercallOp::IommuMap,
            HypercallOp::InterruptRemap, HypercallOp::DeviceAssign];
        let mut no_vtd = HypercallGate::new(false);
        let mut with_vtd = HypercallGate::new(true);
        for op in vtd_ops {
            assert!(op.requires_vtd());
            no_vtd.allow(op); with_vtd.allow(op);
            assert!(!no_vtd.evaluate(&req(op, true)).is_allowed(), "{op:?}");
            assert!(with_vtd.evaluate(&req(op, true)).is_allowed(), "{op:?}");
            // Even with VT-d, guest user-mode may not ask.
            assert!(!with_vtd.evaluate(&req(op, false)).is_allowed(), "{op:?}"); } }
    #[test] fn gate_disallow_and_stats_categories() {
        let mut g = HypercallGate::with_default_allowlist(false);
        assert!(g.check(&req(HypercallOp::YieldCpu, false)).is_allowed());
        assert!(g.disallow(HypercallOp::YieldCpu));
        assert!(!g.disallow(HypercallOp::YieldCpu));
        assert!(!g.check(&req(HypercallOp::YieldCpu, false)).is_allowed());
        assert!(!g.check(&req(HypercallOp::MapSharedPage, false)).is_allowed());
        let s = g.stats();
        assert_eq!((s.allowed, s.refused_not_allowlisted, s.refused_privilege), (1, 1, 1));
        assert_eq!(s.total(), 3); }
    #[test] fn gate_evaluate_does_not_record_stats() {
        let g = HypercallGate::with_default_allowlist(false);
        let _ = g.evaluate(&req(HypercallOp::YieldCpu, false));
        let _ = g.evaluate(&req(HypercallOp::RebootGuest, true));
        assert_eq!(g.stats().total(), 0);
        assert!(!g.vtd_available()); }
    #[test] fn gate_five_cycle_stats_accumulate_exactly() {
        let mut g = HypercallGate::with_default_allowlist(false);
        g.allow(HypercallOp::DmaMap); // allowlisted, still VT-d-refused
        for _ in 0..5 {
            assert!(g.check(&req(HypercallOp::GetMonotonicTime, false)).is_allowed());
            assert!(!g.check(&req(HypercallOp::DmaMap, true)).is_allowed());
            assert!(!g.check(&req(HypercallOp::RebootGuest, true)).is_allowed());
            assert!(!g.check(&req(HypercallOp::MapSharedPage, false)).is_allowed()); }
        let s = g.stats();
        assert_eq!((s.allowed, s.refused_vtd, s.refused_not_allowlisted, s.refused_privilege),
            (5, 5, 5, 5));
        assert_eq!(s.total(), 20); }
    // -- 5. eBPF observer validator -------------------------------------------
    fn good_ebpf() -> EbpfObserverDesc {
        EbpfObserverDesc {
            name: "sud_observer".into(),
            program_type: EbpfProgramType::Tracepoint,
            attach_point: "syscalls:sys_enter_openat".into(),
            maps: vec![
                EbpfMapDesc { name: "config".into(), kind: EbpfMapKind::Array,
                    access: EbpfMapAccess::ReadOnly },
                EbpfMapDesc { name: "events".into(), kind: EbpfMapKind::RingBuffer,
                    access: EbpfMapAccess::OutputOnly },
            ],
            capabilities: EbpfCapabilities::default(),
            observer_only_declared: true,
            gpl_compatible_license: true, } }
    #[test] fn ebpf_good_observer_validates() {
        assert_eq!(EbpfObserverValidator::validate(&good_ebpf()), Ok(()));
        assert!(EbpfObserverValidator::is_valid(&good_ebpf()));
        let mut no_maps = good_ebpf();
        no_maps.maps.clear();
        assert!(EbpfObserverValidator::is_valid(&no_maps)); }
    #[test] fn ebpf_every_allowlisted_program_type_validates() {
        for pt in [EbpfProgramType::Tracepoint, EbpfProgramType::RawTracepoint,
                   EbpfProgramType::Kprobe, EbpfProgramType::Uprobe, EbpfProgramType::PerfEvent] {
            let mut d = good_ebpf();
            d.program_type = pt;
            assert!(EbpfObserverValidator::is_valid(&d), "{pt:?}"); } }
    #[test] fn ebpf_non_allowlisted_program_types_rejected() {
        for pt in [EbpfProgramType::Xdp, EbpfProgramType::TcClassifier, EbpfProgramType::Lsm,
                   EbpfProgramType::CgroupSkb, EbpfProgramType::SocketFilter,
                   EbpfProgramType::KretprobeOverride] {
            let mut d = good_ebpf();
            d.program_type = pt;
            let v = EbpfObserverValidator::validate(&d).unwrap_err();
            assert!(v.contains(&EbpfViolation::ProgramTypeNotAllowlisted { program_type: pt }),
                "{pt:?}"); } }
    #[test] fn ebpf_write_maps_rejected_output_channel_rules_enforced() {
        for access in [EbpfMapAccess::ReadWrite, EbpfMapAccess::WriteOnly] {
            let mut d = good_ebpf();
            d.maps[0].access = access;
            let v = EbpfObserverValidator::validate(&d).unwrap_err();
            assert!(v.contains(&EbpfViolation::WriteMap { map: "config".into() }), "{access:?}"); }
        let mut d = good_ebpf();
        d.maps[0].access = EbpfMapAccess::OutputOnly; // Array is not an output channel
        let v = EbpfObserverValidator::validate(&d).unwrap_err();
        assert!(v.contains(&EbpfViolation::OutputAccessOnDataMap { map: "config".into() }));
        let mut d = good_ebpf();
        d.maps[1].kind = EbpfMapKind::PerfEventArray; // also a real output channel
        assert!(EbpfObserverValidator::is_valid(&d)); }
    #[test] fn ebpf_duplicate_map_rejected() {
        let mut d = good_ebpf();
        d.maps.push(d.maps[0].clone());
        let v = EbpfObserverValidator::validate(&d).unwrap_err();
        assert!(v.contains(&EbpfViolation::DuplicateMap { map: "config".into() })); }
    #[test] fn ebpf_every_claimed_capability_rejected() {
        let setters: [fn(&mut EbpfCapabilities); 6] = [
            |c| c.writes_kernel_memory = true, |c| c.writes_user_memory = true,
            |c| c.overrides_return_value = true, |c| c.sends_signal = true,
            |c| c.redirects_or_drops_packet = true, |c| c.modifies_registers = true,
        ];
        for set in setters {
            let mut d = good_ebpf();
            set(&mut d.capabilities);
            let v = EbpfObserverValidator::validate(&d).unwrap_err();
            assert_eq!(v.len(), 1);
            assert!(matches!(v[0], EbpfViolation::CapabilityClaimed { .. })); } }
    #[test] fn ebpf_name_attach_declaration_and_license_rules() {
        let mut d = good_ebpf();
        d.name = "bad name!".into();
        assert!(matches!(EbpfObserverValidator::validate(&d).unwrap_err()[0],
            EbpfViolation::BadName { .. }));
        let mut d = good_ebpf();
        d.attach_point = "has space".into();
        assert!(matches!(EbpfObserverValidator::validate(&d).unwrap_err()[0],
            EbpfViolation::BadAttachPoint { .. }));
        let mut d = good_ebpf();
        d.observer_only_declared = false;
        assert!(EbpfObserverValidator::validate(&d).unwrap_err()
            .contains(&EbpfViolation::ObserverOnlyNotDeclared));
        let mut d = good_ebpf();
        d.gpl_compatible_license = false; // tracepoint helpers are GPL-only
        assert!(EbpfObserverValidator::validate(&d).unwrap_err()
            .contains(&EbpfViolation::LicenseNotGplCompatible));
        d.program_type = EbpfProgramType::Uprobe; // user probe: no GPL helper need
        assert!(EbpfObserverValidator::is_valid(&d)); }
    #[test] fn ebpf_collects_all_violations_in_one_pass() {
        let mut d = good_ebpf();
        d.program_type = EbpfProgramType::Xdp;
        d.maps[0].access = EbpfMapAccess::ReadWrite;
        d.capabilities.redirects_or_drops_packet = true;
        d.observer_only_declared = false;
        let v = EbpfObserverValidator::validate(&d).unwrap_err();
        assert_eq!(v.len(), 4); }
    #[test] fn ebpf_five_cycle_validation_is_stable() {
        let mut bad = good_ebpf();
        bad.maps[0].access = EbpfMapAccess::WriteOnly;
        let bad_first = EbpfObserverValidator::validate(&bad);
        for _ in 0..5 {
            assert_eq!(EbpfObserverValidator::validate(&good_ebpf()), Ok(()));
            assert_eq!(EbpfObserverValidator::validate(&bad), bad_first); } }
    // -- 6. NT 6.1 registry / shell validator ----------------------------------
    fn entry(label: &str, target: &str, pinned: bool, order: usize) -> TaskbarEntry {
        TaskbarEntry { label: label.into(), target: target.into(), pinned, order } }
    fn good_shell() -> ShellSpec {
        ShellSpec { explorer_path: r"Windows\explorer.exe".into(), taskbar: vec![
            entry("Explorer", r"Windows\explorer.exe", true, 0),
            entry("Notepad", r"Windows\System32\notepad.exe", true, 1),
            entry("WordPad", r"Windows\System32\write.exe", false, 2),
        ] } }
    #[test] fn nt61_expected_hives_validate_and_registry_paths_are_sane() {
        let hives = Nt61Validator::expected_hives();
        assert_eq!(hives.len(), 7);
        assert_eq!(Nt61Validator::validate_hives(&hives), Ok(()));
        assert_eq!(HiveKind::System.registry_path(), r"\Registry\Machine\SYSTEM");
        assert_eq!(HiveKind::Sam.expected_relative_path(), r"windows\system32\config\sam");
        assert!(HiveKind::System.is_required() && !HiveKind::UserNtUser.is_required()); }
    #[test] fn nt61_required_only_subset_valid_missing_required_named() {
        let required: Vec<HiveSpec> = Nt61Validator::expected_hives().into_iter()
            .filter(|h| h.kind.is_required()).collect();
        assert_eq!(required.len(), 5);
        assert_eq!(Nt61Validator::validate_hives(&required), Ok(()));
        let missing_sam: Vec<HiveSpec> = required.into_iter()
            .filter(|h| h.kind != HiveKind::Sam).collect();
        let v = Nt61Validator::validate_hives(&missing_sam).unwrap_err();
        assert_eq!(v, vec![Nt61Violation::MissingRequiredHive { kind: HiveKind::Sam }]);
        assert_eq!(Nt61Validator::validate_hives(&[]).unwrap_err().len(), 5); }
    #[test] fn nt61_duplicate_hive_rejected() {
        let mut hives = Nt61Validator::expected_hives();
        hives.push(hives[0].clone());
        let v = Nt61Validator::validate_hives(&hives).unwrap_err();
        assert_eq!(v, vec![Nt61Violation::DuplicateHive { kind: HiveKind::System }]); }
    #[test] fn nt61_hive_path_mismatch_and_case_slash_tolerance() {
        let mut hives = Nt61Validator::expected_hives();
        hives[0].relative_path = "WINDOWS/SYSTEM32/CONFIG/SYSTEM".into(); // same hive
        assert_eq!(Nt61Validator::validate_hives(&hives), Ok(()));
        hives[0].relative_path = r"Windows\System32\SYSTEM".into(); // wrong directory
        let v = Nt61Validator::validate_hives(&hives).unwrap_err();
        assert!(matches!(v[0], Nt61Violation::HivePathMismatch { kind: HiveKind::System, .. }));
        hives[0].relative_path = r"Windows\System32\config\SOFTWARE".into(); // swapped hive
        assert!(Nt61Validator::validate_hives(&hives).is_err()); }
    #[test] fn nt61_hive_path_traversal_named_separately() {
        let mut hives = Nt61Validator::expected_hives();
        hives[1].relative_path = r"Windows\..\Windows\System32\config\SOFTWARE".into();
        let v = Nt61Validator::validate_hives(&hives).unwrap_err();
        assert!(matches!(v[0], Nt61Violation::HivePathTraversal { kind: HiveKind::Software, .. }));
    }
    #[test] fn nt61_good_shell_and_empty_taskbar_validate() {
        assert_eq!(Nt61Validator::validate_shell(&good_shell()), Ok(()));
        let bare = ShellSpec { explorer_path: r"C:\Windows\EXPLORER.EXE".into(), taskbar: vec![] };
        assert_eq!(Nt61Validator::validate_shell(&bare), Ok(()));
        assert_eq!(Nt61Validator::validate(&Nt61Validator::expected_hives(), &good_shell()),
            Ok(())); }
    #[test] fn nt61_explorer_must_be_windows_explorer() {
        for bad in [r"Windows\System32\explorer.exe", r"explorer.exe",
                    r"Windows\..\Windows\explorer.exe", r"Users\Default\explorer.exe"] {
            let mut s = good_shell();
            s.explorer_path = bad.into();
            let v = Nt61Validator::validate_shell(&s).unwrap_err();
            assert!(matches!(v[0], Nt61Violation::ExplorerPathMismatch { .. }), "{bad}"); } }
    #[test] fn nt61_taskbar_label_rules() {
        let mut s = good_shell();
        s.taskbar[1].label = "EXPLORER".into(); // duplicate, case-insensitive
        assert!(Nt61Validator::validate_shell(&s).unwrap_err().iter()
            .any(|v| matches!(v, Nt61Violation::DuplicateTaskbarLabel { .. })));
        let mut s = good_shell();
        s.taskbar[1].label = "  ".into();
        assert!(Nt61Validator::validate_shell(&s).unwrap_err().iter()
            .any(|v| matches!(v, Nt61Violation::EmptyTaskbarLabel { order: 1 }))); }
    #[test] fn nt61_pinned_target_uniqueness_only_for_pinned() {
        let mut s = good_shell();
        s.taskbar[1].target = r"windows\EXPLORER.EXE".into(); // pinned duplicate
        assert!(Nt61Validator::validate_shell(&s).unwrap_err().iter()
            .any(|v| matches!(v, Nt61Violation::DuplicatePinnedTarget { .. })));
        let mut s = good_shell();
        s.taskbar[2].target = r"Windows\explorer.exe".into(); // unpinned: allowed
        assert_eq!(Nt61Validator::validate_shell(&s), Ok(())); }
    #[test] fn nt61_taskbar_target_shape_rules() {
        let mut s = good_shell();
        s.taskbar[1].target = r"Program Files\app.exe".into();
        assert!(Nt61Validator::validate_shell(&s).unwrap_err().iter()
            .any(|v| matches!(v, Nt61Violation::TaskbarTargetOutsideWinRoot { .. })));
        let mut s = good_shell();
        s.taskbar[1].target = r"Windows\System32\readme.txt".into();
        assert!(Nt61Validator::validate_shell(&s).unwrap_err().iter()
            .any(|v| matches!(v, Nt61Violation::TaskbarTargetNotExecutable { .. })));
        let mut s = good_shell();
        s.taskbar[1].target = r"Users\Default\Desktop\app.lnk".into(); // shortcut in profile
        assert_eq!(Nt61Validator::validate_shell(&s), Ok(()));
        let mut s = good_shell();
        s.taskbar[1].target = r"Windows\..\evil.exe".into(); // traversal target
        assert!(Nt61Validator::validate_shell(&s).is_err()); }
    #[test] fn nt61_taskbar_order_must_be_contiguous() {
        let mut s = good_shell();
        s.taskbar.swap(0, 2); // shuffled but still 0,1,2 as a set
        assert_eq!(Nt61Validator::validate_shell(&s), Ok(()));
        let mut s = good_shell();
        s.taskbar[2].order = 3; // gap
        assert!(Nt61Validator::validate_shell(&s).unwrap_err()
            .contains(&Nt61Violation::TaskbarOrderNotContiguous));
        let mut s = good_shell();
        s.taskbar[2].order = 1; // duplicate
        assert!(Nt61Validator::validate_shell(&s).unwrap_err()
            .contains(&Nt61Violation::TaskbarOrderNotContiguous)); }
    #[test] fn nt61_too_many_taskbar_entries_rejected() {
        let taskbar: Vec<TaskbarEntry> = (0..=MAX_TASKBAR_ENTRIES)
            .map(|i| entry(&format!("App{i}"), &format!(r"Windows\System32\app{i}.exe"), false, i))
            .collect();
        let s = ShellSpec { explorer_path: r"Windows\explorer.exe".into(), taskbar };
        assert!(Nt61Validator::validate_shell(&s).unwrap_err()
            .contains(&Nt61Violation::TooManyTaskbarEntries { count: MAX_TASKBAR_ENTRIES + 1 })); }
    #[test] fn nt61_combined_validate_collects_hive_and_shell_violations() {
        let mut s = good_shell();
        s.explorer_path = r"Windows\winlogon.exe".into();
        let v = Nt61Validator::validate(&[], &s).unwrap_err();
        assert_eq!(v.len(), 6); // 5 missing hives + explorer mismatch
    }
    #[test] fn nt61_five_cycle_validation_is_stable() {
        let hives = Nt61Validator::expected_hives();
        let shell = good_shell();
        let mut bad_shell = good_shell();
        bad_shell.taskbar[0].label = String::new();
        let bad_first = Nt61Validator::validate(&hives, &bad_shell);
        assert!(bad_first.is_err());
        for _ in 0..5 {
            assert_eq!(Nt61Validator::validate(&hives, &shell), Ok(()));
            assert_eq!(Nt61Validator::validate(&hives, &bad_shell), bad_first); } } }
