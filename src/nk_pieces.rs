//! The two NK pieces, put in (Mikal, 2026-12-19 21:35 PST).
//!
//! NK (jgarzik/nk @d629c20) already satisfies Windows 10 at both
//! layers RustyTree needs, so regular Windows and a Rust win32
//! reimplementation are not needed:
//!
//! 1. Native & Win32 Subsystem — ntdll, smss, csrss
//!    (csrsrv/basesrv/winsrv/sxssrv), wininit, lsass, services,
//!    svchost, winlogon, kernelbase/kernel32, cmd, msrpc.sys.
//!    471-entry SSDT, writable REGF v1.5 hives + HvLE logs, ALPC,
//!    Session 0/1, job objects, API-Set Schema v6, APCs, VEH/SEH,
//!    \Device\DeviceApi, user-mode ETW.
//!    Crates: kernel `nkkrnl`/`nkkernel`, lib `nk-object`,
//!    `nk-registry`, `nk-alpc`, `nk-executive`, `nk-process`,
//!    `nk-memory`, `nk-io`, `nk-security`, `nk-apiset`, `nk-ntabi`.
//! 2. Display, GUI & Console — watchdog, dxgkrnl, BasicDisplay,
//!    BasicRender, monitor, win32k*, condrv, conhost, fontdrvhost,
//!    dwm, LogonUI, user32/gdi32/win32u/comctl32. GOP framebuffer,
//!    per-session PML4[498], 1,316-entry shadow SSDT,
//!    KeUserModeCallback, dwm + LogonUI + LSA Administrator logon.
//!    Crates: user `nkgui`, `nkcon`, `nkwin`, `nkws` over the
//!    kernel shadow SSDT (`kernel/syscall/shadow.rs`).
//!
//! This module is the adapter surface: PAL downcalls (src/pal.rs)
//! route to the NK piece that answers them. Routing is by downcall
//! name so PAL enum renames do not break the table. Real: routing,
//! session fail-closed, counters. Stubbed: the calls themselves —
//! transport to a live NK guest is stitch slice 3 / Spectre channel;
//! no NK code is linked into this crate yet (feature gates below
//! mark the two pieces for when vendoring lands).

pub const NK_NATIVE_SSDT_ENTRIES: u32 = 471;
pub const NK_GUI_SHADOW_SSDT_ENTRIES: u32 = 1316;
pub const NK_COMMIT: &str = "d629c20";

pub const NK_NATIVE_CRATES: &[&str] = &[
    "nkkrnl", "nkkernel", "nk-object", "nk-registry", "nk-alpc",
    "nk-executive", "nk-process", "nk-memory", "nk-io",
    "nk-security", "nk-apiset", "nk-ntabi", "nk-rtl",
];
pub const NK_GUI_CRATES: &[&str] = &["nkgui", "nkcon", "nkwin", "nkws"];

pub const NK_NATIVE_ENABLED: bool = cfg!(feature = "nk-native");
pub const NK_GUI_ENABLED: bool = cfg!(feature = "nk-gui");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NkPiece {
    Native,
    Gui,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NkRoute {
    pub piece: NkPiece,
    pub crate_name: &'static str,
    pub nt_service: &'static str,
}

/// PAL downcall name -> NK piece/crate/service that answers it.
/// GUI downcalls need Session 1; everything else is native.
pub fn pal_downcall_route(name: &str) -> Option<NkRoute> {
    let r = |piece, crate_name, nt_service| Some(NkRoute { piece, crate_name, nt_service });
    match name {
        "VirtualMemoryAlloc" => r(NkPiece::Native, "nk-memory", "NtAllocateVirtualMemory"),
        "VirtualMemoryFree" => r(NkPiece::Native, "nk-memory", "NtFreeVirtualMemory"),
        "VirtualMemoryProtect" => r(NkPiece::Native, "nk-memory", "NtProtectVirtualMemory"),
        "ThreadCreate" => r(NkPiece::Native, "nk-process", "NtCreateThreadEx"),
        "ThreadExit" => r(NkPiece::Native, "nk-process", "NtTerminateThread"),
        "ThreadYield" | "ThreadYieldExecution" => r(NkPiece::Native, "nk-executive", "NtYieldExecution"),
        "ThreadDelayExecution" => r(NkPiece::Native, "nk-executive", "NtDelayExecution"),
        "NotificationEventCreate" | "SynchronizationEventCreate" => {
            r(NkPiece::Native, "nk-object", "NtCreateEvent")
        }
        "NotificationEventSet" | "EventSet" => r(NkPiece::Native, "nk-object", "NtSetEvent"),
        "NotificationEventWait" | "SemaphoreWait" | "ObjectsWaitAny" => {
            r(NkPiece::Native, "nk-executive", "NtWaitForMultipleObjects")
        }
        "SemaphoreCreate" => r(NkPiece::Native, "nk-object", "NtCreateSemaphore"),
        "SemaphoreRelease" => r(NkPiece::Native, "nk-object", "NtReleaseSemaphore"),
        "StreamOpen" => r(NkPiece::Native, "nk-io", "NtCreateFile"),
        "StreamRead" => r(NkPiece::Native, "nk-io", "NtReadFile"),
        "StreamWrite" => r(NkPiece::Native, "nk-io", "NtWriteFile"),
        "StreamClose" | "ObjectClose" => r(NkPiece::Native, "nk-object", "NtClose"),
        "SystemTimeQuery" => r(NkPiece::Native, "nk-executive", "NtQuerySystemTime"),
        "FrameBufferNotifyUpdate" => r(NkPiece::Gui, "nkgui", "NtGdiDdDDIPresent"),
        "InputEventRead" => r(NkPiece::Gui, "nkgui", "NtUserGetMessage"),
        "DisplayMonitorsQuery" => r(NkPiece::Gui, "nkgui", "NtUserEnumDisplayMonitors"),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NkError {
    UnknownDowncall,
    /// GUI piece requires Session 1; session 0 fails closed.
    SessionZeroGui,
    PieceDisabled,
    /// Transport to live NK guest not wired yet (slice 3/Spectre).
    TransportNotWired,
}

/// Adapter trait: one entry per piece. Implementations dispatch to
/// the NK guest (dirty/oracle) or local clean path per weaver route.
pub trait NkSubsystem {
    fn native_call(&mut self, downcall: &str, session: u32) -> Result<NkRoute, NkError>;
    fn gui_call(&mut self, downcall: &str, session: u32) -> Result<NkRoute, NkError>;
}

/// Routing adapter with counters; transport honestly not wired.
#[derive(Default, Debug)]
pub struct NkPiecesAdapter {
    pub native_routed: u64,
    pub gui_routed: u64,
    pub rejected: u64,
}

impl NkPiecesAdapter {
    fn route(&mut self, downcall: &str, session: u32, want: NkPiece) -> Result<NkRoute, NkError> {
        let route = pal_downcall_route(downcall).ok_or_else(|| {
            self.rejected += 1;
            NkError::UnknownDowncall
        })?;
        if route.piece != want {
            self.rejected += 1;
            return Err(NkError::UnknownDowncall);
        }
        match route.piece {
            NkPiece::Native => {
                if !NK_NATIVE_ENABLED {
                    self.rejected += 1;
                    return Err(NkError::PieceDisabled);
                }
                self.native_routed += 1;
            }
            NkPiece::Gui => {
                if session == 0 {
                    self.rejected += 1;
                    return Err(NkError::SessionZeroGui);
                }
                if !NK_GUI_ENABLED {
                    self.rejected += 1;
                    return Err(NkError::PieceDisabled);
                }
                self.gui_routed += 1;
            }
        }
        // Routed and counted; live transport is slice 3/Spectre.
        Err(NkError::TransportNotWired)
    }
}

impl NkSubsystem for NkPiecesAdapter {
    fn native_call(&mut self, downcall: &str, session: u32) -> Result<NkRoute, NkError> {
        self.route(downcall, session, NkPiece::Native)
    }
    fn gui_call(&mut self, downcall: &str, session: u32) -> Result<NkRoute, NkError> {
        self.route(downcall, session, NkPiece::Gui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssdt_sizes_and_crates() {
        assert_eq!(NK_NATIVE_SSDT_ENTRIES, 471);
        assert_eq!(NK_GUI_SHADOW_SSDT_ENTRIES, 1316);
        assert!(NK_NATIVE_CRATES.contains(&"nk-registry"));
        assert!(NK_NATIVE_CRATES.contains(&"nk-alpc"));
        assert!(NK_GUI_CRATES.contains(&"nkgui"));
    }

    #[test]
    fn pal_routes_split_native_gui() {
        assert_eq!(pal_downcall_route("StreamOpen").unwrap().piece, NkPiece::Native);
        assert_eq!(pal_downcall_route("StreamOpen").unwrap().nt_service, "NtCreateFile");
        let gui = pal_downcall_route("DisplayMonitorsQuery").unwrap();
        assert_eq!(gui.piece, NkPiece::Gui);
        assert_eq!(gui.nt_service, "NtUserEnumDisplayMonitors");
        assert!(pal_downcall_route("Nope").is_none());
    }

    #[test]
    fn session_zero_gui_fails_closed() {
        let mut a = NkPiecesAdapter::default();
        assert_eq!(a.gui_call("InputEventRead", 0), Err(NkError::SessionZeroGui));
        assert_eq!(a.rejected, 1);
        assert_eq!(a.gui_routed, 0);
    }

    #[test]
    fn routed_but_transport_honest() {
        let mut a = NkPiecesAdapter::default();
        // Feature gates default on; if built without them, PieceDisabled.
        let expect = if NK_NATIVE_ENABLED {
            NkError::TransportNotWired
        } else {
            NkError::PieceDisabled
        };
        assert_eq!(a.native_call("VirtualMemoryAlloc", 1), Err(expect));
        assert_eq!(a.native_call("DisplayMonitorsQuery", 1), Err(NkError::UnknownDowncall));
    }
}
