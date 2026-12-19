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

## 26. Dicker build manifest DAG (implemented, pattern only)
Source read: mrjj/dicker `9e81aa8` (MIT, `src/tasks.js`/`src/manifest.js`):
manifest = task list with `dependsOn`/`skip`/`tags`/`args`/context,
manifest-relative paths, later manifests override by task name, required
deps of a runnable task are un-skipped.
```rust
pub struct BuildTask { name: String, depends_on: Vec<String>, skip: bool,
    tags: Vec<String>, args: BTreeMap<String,String>, context: String }
pub struct BuildManifest { tasks: Vec<BuildTask> } // merge() + order() topo
```
Mapping: build plan for `WinContainerImage` (WinRoot base -> deps -> app
layer). Rejected: shelling out to `docker build` (daemon seam).

## 27. Rocker multi-stage build (implemented, pattern only)
Source read: grammarly/rocker `da7d6d0` (Apache-2.0, discontinued 2018,
`src/build/commands.go`): client-driven Rockerfile, `MOUNT` cache volume
not in final image, `EXPORT`/`IMPORT` artifact between stages, template
vars, per-layer size report, `ATTACH` breakpoint.
```rust
pub struct BuildStage { name: String, base: String, exports: Vec<StageExport>,
    imports: Vec<StageExport>, mount_caches: Vec<String>,
    template_vars: BTreeMap<String,String>, attach_breakpoint: bool,
    layer_sizes: Vec<u64> }
pub struct StagePlan { stages: Vec<BuildStage> }
```
Mapping: installer stage EXPORTs installed app tree, runtime stage
IMPORTs it into the app layer; MOUNT = installer/prefix cache kept out of
the shipped image; ATTACH = harness breakpoint only. Rejected: Docker
client/daemon path. Gate `container-oci` (families 25-27).

## 28. Podman pod shape (implemented, pattern only)
Podman pods: infra container holds shared namespaces (net/ipc/uts default),
members join them, share volumes + pod cgroup, start/stop as one unit.
Daemonless — lifecycle owned by invoking process = translator here.
```rust
pub enum PodMemberRole { Infra, Translator, Wineserver, App, QemuThin }
pub struct PodMember { name: String, role: PodMemberRole,
    spec: Option<WinContainerSpec>, join_namespaces: Vec<NamespaceKind>,
    restart: RestartPolicy }
pub struct WinPod { name: String, shared_namespaces: Vec<NamespaceKind>,
    members: Vec<PodMember>, shared_volumes: Vec<ContainerMount>,
    cgroup: CgroupLimits }
```
Mapping: infra first holds shared net/ipc/uts; translator+wineserver+app
join shared net+ipc; qemu-thin joins net only, never ipc (separate-process
GPL firewall, QMP/virtio-serial via shared socket volume); shared volumes =
prefix + socket dir; pod-level cgroup wraps all members. Start order
infra -> translator -> wineserver -> qemu-thin -> app, stop reverse.
Exactly one infra/translator/wineserver, >=1 app, <=1 qemu-thin.
Rejected: podman/libpod/conmon daemon (new seam). Gate `container-oci`.
