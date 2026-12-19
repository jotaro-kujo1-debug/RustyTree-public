//! The Norn registry: which Norn owns which syscall, and the shared
//! "documentation sense".
//!
//! The registry is the integration seam's address book. The NanoKernel's
//! dispatch loop asks it `get_for_syscall(api_name)` after decoding a SUD
//! trap; the PE loader calls `on_dll_loaded` when a DLL is mapped so each
//! Norn can index the exports of the modules it cares about and build its
//! documentation sense (what its subsystem is supposed to do).
//!
//! It also carries a minimal social channel: Norns post short signals
//! ("memory norn: this allocation pattern is unusual") that other Norns
//! read on their tick. That is the Social lobe's input.

use std::collections::HashMap;

/// Maps syscalls/APIs to the Norn that owns them, tracks loaded DLL
/// exports, and carries inter-Norn social signals.
#[derive(Default)]
pub struct NornRegistry {
    /// api_name (e.g. "NtCreateMutant") -> norn id (e.g. "sync").
    by_api: HashMap<String, String>,
    /// NT syscall number -> norn id.
    by_ssn: HashMap<u32, String>,
    /// module name -> export names (the documentation sense).
    modules: HashMap<String, Vec<String>>,
    /// (from_norn, message) social signals, oldest first.
    signals: Vec<(String, String)>,
}

impl NornRegistry {
    pub fn new() -> Self {
        NornRegistry::default()
    }

    /// Register a Norn as the owner of an API by name.
    pub fn register_api(&mut self, api_name: &str, norn_id: &str) {
        self.by_api.insert(api_name.to_string(), norn_id.to_string());
    }

    /// Register a Norn as the owner of an NT syscall number.
    pub fn register_ssn(&mut self, ssn: u32, norn_id: &str) {
        self.by_ssn.insert(ssn, norn_id.to_string());
    }

    /// Which Norn owns this API, if any.
    pub fn get_for_syscall(&self, api_name: &str) -> Option<&str> {
        self.by_api.get(api_name).map(|s| s.as_str())
    }

    /// Which Norn owns this syscall number, if any.
    pub fn get_for_ssn(&self, ssn: u32) -> Option<&str> {
        self.by_ssn.get(&ssn).map(|s| s.as_str())
    }

    /// A DLL was mapped by the PE loader. Record its exports so Norns can
    /// build their documentation sense.
    pub fn on_dll_loaded(&mut self, module_name: &str, exports: Vec<String>) {
        self.modules.insert(module_name.to_string(), exports);
    }

    /// The exports of a loaded module, if it was registered.
    pub fn exports_of(&self, module_name: &str) -> Option<&[String]> {
        self.modules.get(module_name).map(|v| v.as_slice())
    }

    /// How many modules the registry knows about.
    pub fn module_count(&self) -> usize {
        self.modules.len()
    }

    /// Post a social signal from one Norn to the others.
    pub fn post_signal(&mut self, from_norn: &str, message: &str) {
        self.signals.push((from_norn.to_string(), message.to_string()));
    }

    /// Drain all pending social signals (oldest first).
    pub fn take_signals(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.signals)
    }

    /// How many signals are waiting.
    pub fn signal_count(&self) -> usize {
        self.signals.len()
    }
}
