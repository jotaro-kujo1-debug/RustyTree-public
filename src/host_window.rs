//! Host desktop window selection and HWND presentation.
//!
//! Wayland is preferred when available; X11 covers Xorg and Xwayland via
//! DISPLAY. The selected backend remains stable for the process lifetime.

use std::sync::OnceLock;

use crate::ob::Handle;

#[derive(Clone, Copy)]
enum Backend {
    Wayland,
    X11,
}

static BACKEND: OnceLock<Option<Backend>> = OnceLock::new();

fn select_learned_or_available() -> Option<Backend> {
    match crate::learning::preferred_backend() {
        Some("wayland") if crate::wayland::available() => Some(Backend::Wayland),
        Some("x11") if crate::x11::available() => Some(Backend::X11),
        _ if crate::wayland::available() => Some(Backend::Wayland),
        _ if crate::x11::available() => Some(Backend::X11),
        _ => None,
    }
}

fn backend() -> Option<Backend> {
    *BACKEND.get_or_init(|| {
        let preference = std::env::var("NANOKRNL_WINDOW_BACKEND").ok();
        let selected = match preference.as_deref() {
            Some("x11" | "xwayland") => crate::x11::available().then_some(Backend::X11),
            Some("wayland") => crate::wayland::available().then_some(Backend::Wayland),
            Some("auto") | None => select_learned_or_available(),
            Some(other) => {
                eprintln!(
                    "orakernel: unknown NANOKRNL_WINDOW_BACKEND={}; using auto",
                    other
                );
                select_learned_or_available()
            }
        };
        match selected {
            Some(Backend::Wayland) => eprintln!("orakernel: host window backend=wayland"),
            Some(Backend::X11) => eprintln!("orakernel: host window backend=x11 (Xorg/Xwayland)"),
            None => eprintln!("orakernel: no Wayland or X11/Xwayland display available"),
        }
        selected
    })
}

pub fn backend_name() -> &'static str {
    match backend() {
        Some(Backend::Wayland) => "wayland",
        Some(Backend::X11) => "x11",
        None => "unavailable",
    }
}

pub fn available() -> bool {
    backend().is_some()
}

pub fn show_surface(
    hwnd: Handle,
    title: &str,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<u32, String> {
    match backend() {
        Some(Backend::Wayland) => {
            crate::wayland::show_surface(hwnd, title, x, y, width, height)
        }
        Some(Backend::X11) => crate::x11::show_surface(hwnd, title, x, y, width, height),
        None => Err("host window: no display backend".into()),
    }
}

pub fn hide_surface(hwnd: Handle) -> bool {
    match backend() {
        Some(Backend::Wayland) => crate::wayland::hide_surface(hwnd),
        Some(Backend::X11) => crate::x11::hide_surface(hwnd),
        None => false,
    }
}

pub fn destroy_surface(hwnd: Handle) -> bool {
    match backend() {
        Some(Backend::Wayland) => crate::wayland::hide_surface(hwnd),
        Some(Backend::X11) => crate::x11::destroy_surface(hwnd),
        None => false,
    }
}

pub fn present_bitmap(
    hwnd: Handle,
    pixels: &[u8],
    width: i32,
    height: i32,
) -> Result<(), String> {
    match backend() {
        Some(Backend::Wayland) => {
            crate::wayland::present_bitmap(hwnd, pixels, width, height)
        }
        Some(Backend::X11) => crate::x11::present_bitmap(hwnd, pixels, width, height),
        None => Err("host window: no display backend".into()),
    }
}

pub fn pump_events() -> Vec<Handle> {
    match backend() {
        Some(Backend::X11) => crate::x11::pump_events(),
        Some(Backend::Wayland) => crate::wayland::pump_events(),
        None => Vec::new(),
    }
}

pub fn surface_count() -> usize {
    match backend() {
        Some(Backend::Wayland) => crate::wayland::surface_count(),
        Some(Backend::X11) => crate::x11::surface_count(),
        None => 0,
    }
}

pub fn wait_presented(hwnd: Handle, timeout_ms: i32) -> bool {
    match backend() {
        Some(Backend::Wayland) => crate::wayland::wait_presented(hwnd, timeout_ms),
        Some(Backend::X11) => crate::x11::wait_presented(hwnd, timeout_ms),
        None => false,
    }
}
