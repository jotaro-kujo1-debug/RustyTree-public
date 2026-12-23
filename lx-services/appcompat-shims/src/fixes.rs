//! Fix registry: known shim / flag / layer names mapped to RustyTree action
//! tags. Unknown names are preserved verbatim with `ActionTag::Unknown`,
//! never dropped — a fix we do not understand yet is still a fix Windows
//! would have applied, and the loader must be able to see it.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixKind {
    Shim,
    Flag,
    Layer,
    Patch,
}

impl fmt::Display for FixKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FixKind::Shim => write!(f, "shim"),
            FixKind::Flag => write!(f, "flag"),
            FixKind::Layer => write!(f, "layer"),
            FixKind::Patch => write!(f, "patch"),
        }
    }
}

/// What RustyTree should do about a fix, in loader/runtime terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionTag {
    /// Lie about the OS version (detail names the version, e.g. "WINXPSP3").
    VersionLie(String),
    /// Spoof administrator membership / force admin access checks to pass.
    AdminSpoof,
    /// Request elevation for this process or its children.
    Elevate,
    /// Run with the invoker's rights, suppressing elevation.
    RunAsInvoker,
    /// Redirect writes to protected file locations into the per-user store.
    FileVirtualize,
    /// Redirect HKLM/HKCR writes into the per-user hive.
    RegistryVirtualize,
    /// Generic virtualization shim (detail is the original fix name).
    Virtualize(String),
    DpiAware,
    DpiUnaware,
    GdiDpiScaling,
    ColorDepth(u32),
    Resolution640x480,
    DisableFullscreenOptimizations,
    DisableThemes,
    DisableDwm,
    LegacyColorManagement,
    SingleProcAffinity,
    HeapEmulation,
    MemoryStatusLie,
    /// Known to Windows, not yet mapped to a RustyTree action. Preserved.
    Unknown,
}

impl fmt::Display for ActionTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActionTag::VersionLie(v) => write!(f, "version-lie({v})"),
            ActionTag::AdminSpoof => write!(f, "admin-spoof"),
            ActionTag::Elevate => write!(f, "elevate"),
            ActionTag::RunAsInvoker => write!(f, "run-as-invoker"),
            ActionTag::FileVirtualize => write!(f, "file-virtualize"),
            ActionTag::RegistryVirtualize => write!(f, "registry-virtualize"),
            ActionTag::Virtualize(n) => write!(f, "virtualize({n})"),
            ActionTag::DpiAware => write!(f, "dpi-aware"),
            ActionTag::DpiUnaware => write!(f, "dpi-unaware"),
            ActionTag::GdiDpiScaling => write!(f, "gdi-dpi-scaling"),
            ActionTag::ColorDepth(b) => write!(f, "color-depth({b}-bit)"),
            ActionTag::Resolution640x480 => write!(f, "resolution(640x480)"),
            ActionTag::DisableFullscreenOptimizations => {
                write!(f, "disable-fullscreen-optimizations")
            }
            ActionTag::DisableThemes => write!(f, "disable-themes"),
            ActionTag::DisableDwm => write!(f, "disable-dwm"),
            ActionTag::LegacyColorManagement => write!(f, "legacy-color-management"),
            ActionTag::SingleProcAffinity => write!(f, "single-proc-affinity"),
            ActionTag::HeapEmulation => write!(f, "heap-emulation"),
            ActionTag::MemoryStatusLie => write!(f, "memory-status-lie"),
            ActionTag::Unknown => write!(f, "unknown(preserved)"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub name: String,
    pub kind: FixKind,
    pub command_line: Option<String>,
    pub action: ActionTag,
}

impl Fix {
    pub fn new(name: impl Into<String>, kind: FixKind) -> Fix {
        let name = name.into();
        let action = action_for(&name);
        Fix {
            name,
            kind,
            command_line: None,
            action,
        }
    }
}

/// Compatibility-mode layer names from the AppCompatFlags\Layers registry
/// value and from SDB TAG_LAYER definitions.
pub const VERSION_LAYERS: &[&str] = &[
    "WIN95",
    "WIN98",
    "WIN4SP5",
    "WIN2000",
    "WINXPSP2",
    "WINXPSP3",
    "VISTARTM",
    "VISTASP1",
    "VISTASP2",
    "WIN7RTM",
    "WIN8RTM",
    "WINSRV03SP1",
    "WINSRV08SP1",
];

/// Map a fix/layer/flag name to a RustyTree action tag. Case-insensitive;
/// the original name is always kept by the caller.
pub fn action_for(name: &str) -> ActionTag {
    let up = name.to_ascii_uppercase();
    if VERSION_LAYERS.contains(&up.as_str()) {
        return ActionTag::VersionLie(up);
    }
    match up.as_str() {
        "RUNASADMIN" | "RUNASHIGHEST" | "ELEVATECREATEPROCESS" => return ActionTag::Elevate,
        "RUNASINVOKER" => return ActionTag::RunAsInvoker,
        "FORCEADMINACCESS" => return ActionTag::AdminSpoof,
        "HIGHDPIAWARE" | "PERPROCESSSYSTEMDPIFORCEON" => return ActionTag::DpiAware,
        "DPIUNAWARE" | "PERPROCESSSYSTEMDPIFORCEOFF" => return ActionTag::DpiUnaware,
        "GDIDPISCALING" => return ActionTag::GdiDpiScaling,
        "256COLOR" => return ActionTag::ColorDepth(8),
        "16BITCOLOR" => return ActionTag::ColorDepth(16),
        "640X480" => return ActionTag::Resolution640x480,
        "DISABLEDXMAXIMIZEDWINDOWEDMODE" => {
            return ActionTag::DisableFullscreenOptimizations
        }
        "DISABLETHEMES" => return ActionTag::DisableThemes,
        "DISABLEDWM" => return ActionTag::DisableDwm,
        "TRANSFORMLEGACYCOLORMANAGED" => return ActionTag::LegacyColorManagement,
        "SINGLEPROCAFFINITY" => return ActionTag::SingleProcAffinity,
        "EMULATEHEAP" => return ActionTag::HeapEmulation,
        "GLOBALMEMORYSTATUSLIE" | "GLOBALMEMORYSTATUSEXLIE" => {
            return ActionTag::MemoryStatusLie
        }
        "VIRTUALIZEDELETEFILE" | "VIRTUALIZEFILENAME" | "CORRECTFILEPATHS"
        | "CORRECTFILEPATHSUNCTOLETTER" => return ActionTag::FileVirtualize,
        "VIRTUALIZEHKCRLITE" | "VIRTUALIZEREGISTERTYPELIB" => {
            return ActionTag::RegistryVirtualize
        }
        _ => {}
    }
    // Shim-name families: WinXPSP3VersionLie, VistaVersionLie, GetVersionLie…
    if up.ends_with("VERSIONLIE") {
        let stem = name[..name.len() - "VersionLie".len()].to_string();
        return ActionTag::VersionLie(if stem.is_empty() {
            "generic".to_string()
        } else {
            stem
        });
    }
    if up.starts_with("VIRTUALIZE") {
        return ActionTag::Virtualize(name.to_string());
    }
    ActionTag::Unknown
}

/// The built-in known-fix registry, for `fixes` with no SDB file.
pub fn known_fixes() -> Vec<Fix> {
    let mut out: Vec<Fix> = VERSION_LAYERS
        .iter()
        .map(|n| Fix::new(*n, FixKind::Layer))
        .collect();
    for n in [
        "RUNASADMIN",
        "RUNASHIGHEST",
        "RUNASINVOKER",
        "ELEVATECREATEPROCESS",
        "HIGHDPIAWARE",
        "DPIUNAWARE",
        "GDIDPISCALING",
        "256COLOR",
        "16BITCOLOR",
        "640X480",
        "DISABLEDXMAXIMIZEDWINDOWEDMODE",
        "DISABLETHEMES",
        "DISABLEDWM",
        "TRANSFORMLEGACYCOLORMANAGED",
    ] {
        out.push(Fix::new(n, FixKind::Flag));
    }
    for n in [
        "WinXPSP2VersionLie",
        "WinXPSP3VersionLie",
        "VistaVersionLie",
        "Win7VersionLie",
        "ForceAdminAccess",
        "VirtualizeDeleteFile",
        "VirtualizeHKCRLite",
        "VirtualizeRegisterTypeLib",
        "CorrectFilePaths",
        "SingleProcAffinity",
        "EmulateHeap",
        "GlobalMemoryStatusLie",
    ] {
        out.push(Fix::new(n, FixKind::Shim));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_layers_and_shim_families() {
        assert_eq!(
            action_for("WINXPSP3"),
            ActionTag::VersionLie("WINXPSP3".into())
        );
        assert_eq!(
            action_for("Win7VersionLie"),
            ActionTag::VersionLie("Win7".into())
        );
        assert_eq!(action_for("RUNASADMIN"), ActionTag::Elevate);
        assert_eq!(action_for("ForceAdminAccess"), ActionTag::AdminSpoof);
        assert_eq!(
            action_for("VirtualizeSomethingNew"),
            ActionTag::Virtualize("VirtualizeSomethingNew".into())
        );
        assert_eq!(action_for("TotallyMadeUpFix"), ActionTag::Unknown);
    }
}
