//! kernel — the Norn brain's kernel (event bus, time manager, subsystems).
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running Windows
//! apps natively on Linux. The Norn brain is the adaptive layer inside the
//! NT subsystem, and the kernel is the substrate its subsystems run on:
//! the async event bus (subsystems post events, never call each other
//! directly), the hybrid time manager (each subsystem ticks at its own
//! rate and wakes early on the events it cares about), and the subsystem
//! contract. Without this substrate the subsystems can't be real
//! subsystems.
//!
//! IDENTITY (user order): NORNNT IS RUSTYTREE. One project, one
//! subsystem. This kernel lives inside the nornnt crate — part of the
//! RustyTree subsystem, not a separate runtime or AI management layer.
//!
//! LAYOUT (concrete spec, user 2026-12-01):
//! - event_bus.rs — the async priority-queue bus (PR1).
//! - context.rs — KernelContext, what a subsystem sees (PR1).
//! - time.rs — Subsystem trait + SubsystemDescriptor + the Kernel
//!   advance loop (PR2).
//! - limbic.rs — LIMBIC.sys (PR6, additive).
//! - crash.rs — CRASH.sys (PR7, additive).
//! - pfc.rs — PFC.sys, attention gating by STDP (PR8, additive).

pub mod context;
pub mod crash;
pub mod event_bus;
pub mod limbic;
pub mod pfc;
pub mod time;
