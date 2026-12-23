//! UE-V + Wine Mono semantics bridge (SDD-NK-UEV-WINE-001,
//! Phases 3-5 shape). Carries NT per-user profile/registry
//! semantics between the Linux host and the NK guest so .NET apps
//! run with their settings intact:
//!
//! - `template`: UE-V settings-location template XML subset
//!   (Registry/File settings), HKCU + AppData\Roaming only,
//!   machine/system locations rejected fail-closed with reasons.
//! - `package`: capture a profile into a settings package
//!   directory (manifest + registry.tsv + files/ tree), apply it
//!   to another profile, last-write-wins by capture timestamp.
//! - `registry`: backend trait + in-memory and file-backed
//!   implementations.
//! - `seat`: vmci-seat service 1/2 payload shapes as a backend
//!   over a transport closure (named values only; no enumeration
//!   service exists yet — stated, not papered over).
//! - `mono`: Wine Mono RuntimePath resolution order as a pure
//!   function over injected probes.
//!
//! Membrane only: proven in-container by `cargo test`. NOT
//! proven: real UE-V agent/template catalog, NK guest hive
//! mounting, virtio-fs carriage, any Wine Mono payload or .NET
//! app run (no Mono in this container — see README), PC run.
//! Mikal is the bare-metal tester.

pub mod mono;
pub mod package;
pub mod registry;
pub mod seat;
pub mod template;

pub use mono::{resolve_mono, resolve_mono_fs, MonoResolution, MonoSource};
pub use package::{apply, capture, read_manifest, ApplyReport, CaptureReport, Manifest};
pub use registry::{
    Error, FileBackend, MemoryBackend, RegEntryValue, RegValue, RegistryBackend, Result,
};
pub use seat::SeatBackend;
pub use template::{parse_template, FileSetting, RegistrySetting, Rejected, Template};
