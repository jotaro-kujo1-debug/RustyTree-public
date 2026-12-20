//! orakernel - userspace NT kernel (nanokrnl) for RustyTree.
//! OraKernel (first) and nanokrnl (second) are one entity, not separate:
//! OraKernel is the crate/hosted core, nanokrnl is its NT-kernel face.
//! Third seam (translator authority/nk-om) merges into same whole.
//! Source obvious per part: original Rust MIT/Apache; Wine-derived
//! patch parts LGPL-2.1-or-later (patches/NOTICE-WINE.md); donor parts
//! credited donors/CREDITS.md with per-part license.
//!
//! Modules (per DISPATCH-PLAN-2026-11-29.md):
//! - sud: SUD arming + NT syscall dispatcher.
//! - pe: PE32+ loader (nt-seam), with import resolution against genuine DLLs.
//! - kuser: KUSER_SHARED_DATA page (0x7FFE0000).
//! - teb: minimal TEB + PEB, GS points at the TEB.
//! - ldr: PEB_LDR_DATA builder (loader lists + LDR entries).
//! - dllmain: DllMain caller (Windows x64 ABI) for loaded DLLs.
//! - ob: object manager core (handle table, object types, named-object
//!   directory) — the seam the hosted core builds on.
//! - reg: registry (Configuration Manager, in-memory) built on the object
//!   manager — Nt*Key syscalls, predefined hive roots, value types.
//! - io: device objects, IRPs, and the PnP manager — the hosted core's
//!   I/O surface, built on the object manager.
//! - ksecdd: ksecdd.sys stub — \Device\KsecDD on the IRP core plus the
//!   KsecDD* ALPC buffer validate/copy surface and fixed token, so
//!   lsass gets through init.
//! - win32k: window objects + per-thread message queues — the HWND core.
//! - host_window: HWND -> host desktop surface selection (Wayland first,
//!   then X11/Xwayland), with successful backend choices learned per EXE.
//! - learning: append-only per-EXE syscall/window observations and persisted
//!   Norn state for later runs.

pub mod arm_codec;
pub mod dllmain;
pub mod cr8;
pub mod dpc;
pub mod gdi;
pub mod heap;
pub mod host_window;
pub mod io;
pub mod ksecdd;
pub mod dxgkrnl;
pub mod elf_adapter;
pub mod own_wddm;
pub mod ntshim;
pub mod norn;
pub mod nk_adapter;
#[cfg(unix)]
pub mod nk_puppeteer;
pub mod ntsync_backend;
pub mod iocp;
pub mod supervisor;
pub mod stitch;
pub mod norn_trace;
pub mod ntshim_gen;
pub mod ntshim_impl;
pub mod kuser;
pub mod learning;
pub mod ldr;
pub mod ob;
pub mod oracle;
pub mod pe;
pub mod reg;
pub mod reg_hive;
pub mod hive;
pub mod sud;
pub mod teb;
pub mod wayland;
pub mod x11;
pub mod win32k;
pub mod win32k_crossing;
pub mod pal;
pub mod nk_pieces;
pub mod nk_answers;
pub mod nk_stateful;

pub mod nanox_arm;
