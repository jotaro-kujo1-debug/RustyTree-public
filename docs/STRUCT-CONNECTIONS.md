# Struct connections — strangely relevant donors (PROPOSED)

Status: **implemented in `authority/src/struct_connections.rs`** (in-process, no new seam).
Pattern rows in `DONORS.toml`; no code copied.
Neurokernel parked (not now). wineserver-shm parked (new seam).

## SUD — syscall entry boundary (implemented)
```rust
pub struct SyscallCrossing { pub nr: u32, pub args: [u64; 4], pub dispatcher: DispatchKind }
pub struct SudRegion { pub base: usize, pub len: usize, pub selector: i32, pub disabled: AtomicI32 }
```

## Sandlock — fail-closed verifier / signal routing (implemented)
```rust
pub enum Decision { Allow, Deny, Continue }
pub struct Context { pub pid: u32, pub policy_version: u64 }
pub struct Event { pub subsystem: Subsystem, pub syscall: u32, pub observed: Observation }
pub struct Proposal { pub subsystem: Subsystem, pub syscall: u32, pub action: ProposedAction, pub confidence: u8 }
pub trait Norn {
    fn consult(&self, e: &Event) -> Option<Proposal>;
    fn verify(&self, p: &Proposal) -> bool;
    fn receive_signal(&mut self, e: &Event) -> Decision; // proposed, missing today
}
```
Fail-closed: undecidable without race => Deny, ordinary handler runs.

## seacomb — proof-carrying policy compile (implemented)
```rust
pub struct VerifiedPolicy { pub source: PolicySource, pub filter: Vec<BpfInsn>, pub proof: VerusProofId }
pub struct PolicySource { pub rules: Vec<Rule>, pub default: Decision }
```

## phnt-rs + sigmd — NT syscall metadata (implemented)
```rust
pub struct NtSyscall { pub name: &'static str, pub nr: u32, pub params: &'static [NtParam] }
pub struct NtParam { pub name: &'static str, pub ty: NtType, pub direction: Direction,
                     pub buffer_len: Option<&'static str> } // SAL-derived
```

## Lind / RawPOSIX — dispatch + cage (implemented)
```rust
pub struct DispatchTable { pub handlers: &'static [fn(&mut CageState, &[u64]) -> i64] }
pub struct CageState { pub pid: u32, pub fd_map: BTreeMap<i32, LinuxFd>,
                       pub vmem: RegionTable, pub sync: HandleTable }
```

## Neurokernel — routing manifest (parked, proposed)
```toml
[[norn.route]]
from = "sync"
signal = "HandleClosed"
to = ["mem"]
via = "receive-signal"
```
```rust
pub struct Route { pub from: Subsystem, pub signal: SignalKind,
                   pub to: Vec<Subsystem>, pub via: RouteKind }
```

## wineserver-shm — parked new seam (not adopted)
Shared-memory object-manager map would change wineserver IPC model.
Locked shape forbids; pattern row only, no struct adopted.

## 25. Docker / OCI container shape (implemented, pattern only)
Source read: moby/moby `a59bf47` (`api/types/container` Config/HostConfig/Resources),
opencontainers/runtime-spec `daf62c3` (Spec/Linux/Windows), image-spec `4feed4a`
(Manifest/RootFS/Image), runc `e1a1ad5` (libcontainer/configs). All Apache-2.0, no code copied.
```rust
pub struct WinContainerImage { layers: Vec<LayerDescriptor>, diff_ids: Vec<String>,
    entrypoint: Vec<String>, env: Vec<(String,String)>, labels: BTreeMap<String,String> }
pub struct WinContainerSpec { image: WinContainerImage, args: Vec<String>, cwd: String,
    root_read_only: bool, writable_overlay: String, mounts: Vec<ContainerMount>,
    namespaces: Vec<NamespaceKind>, host_namespaces: bool, privileged: bool,
    cgroup: CgroupLimits, layer_folders: Vec<String> }
```
Mapping: layers = WinRoot base + app layer(s); writable overlay = prefix (top RW layer);
Linux pid/mnt/user(+net/ipc/uts/cgroup) namespaces + cgroup limits wrap the Wine process;
OCI `Windows.layerFolders` = layer dirs. Rejected: dockerd/containerd/runc daemon
(new seam), OCI Windows HyperV isolation (QEMU-thin is the VM leg), privileged,
host namespaces. Translator owns lifecycle, wineserver stays authority. Gate `container-oci`.
