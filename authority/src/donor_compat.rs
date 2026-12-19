//! Donor-compat adaptation patterns for RustyTree.
//!
//! This module is original Rust code written for RustyTree. It adapts
//! *patterns* (shapes of solution) seen in neighbouring projects; it does
//! not copy their code, text, tables, or assets:
//!
//! * Proton (BSD-3-Clause): the pattern of a per-application compatibility
//!   configuration selecting a synchronisation backend
//!   (ntsync / fsync / esync / off) plus graphics-layer toggles, with
//!   environment variables able to override the file. Only the pattern is
//!   adapted; the key names, parser, and semantics here are RustyTree's own.
//! * DXVK (zlib) and vkd3d-proton (LGPL-2.1-or-later): pattern only, no
//!   copy. The adapted pattern is "a Direct3D translation layer is an
//!   independently versioned, independently toggleable component", so the
//!   config records an enable flag and an optional pinned version per layer.
//!   No DXVK or vkd3d code, shaders, or data are reproduced.
//! * Barrer (BFSL): pattern only. The adapted pattern is "translate a
//!   Windows path into a host winroot lexically, and refuse anything that
//!   would escape the root". The implementation below is written from the
//!   Windows path rules, not from Barrer source.
//! * ntlinux (GPL): pattern only, no copy. The adapted pattern is
//!   "classify a PE by the names it imports, so kernel components are
//!   recognised before anyone tries to run them as user-mode programs".
//!   The name tables below are curated from public Windows API knowledge.
//! * aurora (MIT): the manifest pattern — a matched pair of artifacts
//!   (Windows DLL + host unix library) is described by a small manifest of
//!   name / architecture / hashes, and verification reports *reasons*, not
//!   just a boolean.
//! * Shipwright / 2Ship (BYOB, docs only): the bring-your-own-media
//!   pattern. A descriptor records only the expected size and SHA-256 of
//!   media the user supplies locally. Assets are never shipped, embedded,
//!   or accepted inside a descriptor; verification runs over bytes the
//!   user already has.
//!
//! Everything here is `std`-only and performs no filesystem or network I/O
//! except reading from a caller-supplied [`std::io::Read`] in
//! [`verify_byob_reader`]. Path translation is purely lexical: it does not
//! resolve symlinks, so callers that need symlink-proof containment must
//! additionally canonicalise the result and re-check the prefix.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::str::FromStr;

// ---------------------------------------------------------------------------
// Per-application compatibility configuration (Proton-style pattern)
// ---------------------------------------------------------------------------

/// Synchronisation backend a Windows program's wait primitives are mapped to.
///
/// Preference order in practice is ntsync (kernel NT synchronisation
/// objects), then fsync, then esync; `Off` leaves waits on the fallback
/// path. The config only records the choice; selecting or probing the
/// actual mechanism is the runtime's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyncBackend {
    NtSync,
    FSync,
    ESync,
    Off,
}

impl SyncBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncBackend::NtSync => "ntsync",
            SyncBackend::FSync => "fsync",
            SyncBackend::ESync => "esync",
            SyncBackend::Off => "off",
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "ntsync" | "nt-sync" | "nt_sync" => Ok(SyncBackend::NtSync),
            "fsync" => Ok(SyncBackend::FSync),
            "esync" => Ok(SyncBackend::ESync),
            "off" | "none" | "disabled" | "fallback" => Ok(SyncBackend::Off),
            other => Err(format!(
                "unknown sync backend {other:?} (expected ntsync, fsync, esync, or off)"
            )),
        }
    }
}

impl fmt::Display for SyncBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SyncBackend {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        SyncBackend::parse(s)
    }
}

impl Default for SyncBackend {
    fn default() -> Self {
        SyncBackend::NtSync
    }
}

/// A dotted numeric component version, e.g. `2.3.1` for a pinned DXVK build.
///
/// One to four numeric components are accepted, with an optional leading
/// `v`. Suffixes such as `-rc1` are rejected on purpose: a pinned graphics
/// layer should name one exact release, and silently accepting a suffix
/// would let two different builds compare as the same pin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Version {
    parts: Vec<u32>,
}

impl Version {
    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        let body = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        if body.is_empty() {
            return Err(format!("empty version in {text:?}"));
        }
        let mut parts = Vec::new();
        for component in body.split('.') {
            if component.is_empty()
                || !component.bytes().all(|b| b.is_ascii_digit())
                || component.len() > 9
            {
                return Err(format!("invalid version {text:?}"));
            }
            parts.push(
                component
                    .parse::<u32>()
                    .map_err(|_| format!("invalid version {text:?}"))?,
            );
        }
        if parts.len() > 4 {
            return Err(format!("version {text:?} has more than four components"));
        }
        Ok(Version { parts })
    }

    pub fn parts(&self) -> &[u32] {
        &self.parts
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rendered: Vec<String> = self.parts.iter().map(u32::to_string).collect();
        f.write_str(&rendered.join("."))
    }
}

impl FromStr for Version {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Version::parse(s)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let width = self.parts.len().max(other.parts.len());
        for i in 0..width {
            let a = self.parts.get(i).copied().unwrap_or(0);
            let b = other.parts.get(i).copied().unwrap_or(0);
            match a.cmp(&b) {
                std::cmp::Ordering::Equal => continue,
                ordering => return ordering,
            }
        }
        std::cmp::Ordering::Equal
    }
}

/// One application's compatibility settings.
///
/// Defaults mirror the usual Proton shape: ntsync preferred, both graphics
/// translation layers enabled at their bundled version (`None` = bundled /
/// unpinned). Setting a version does not by itself toggle a layer; the
/// combined `dxvk = on@2.3.1` form sets both at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatConfig {
    pub app_id: Option<String>,
    pub sync_backend: SyncBackend,
    pub dxvk_enabled: bool,
    pub dxvk_version: Option<Version>,
    pub vkd3d_enabled: bool,
    pub vkd3d_version: Option<Version>,
    /// Extra environment variables for the application, applied last when
    /// building the effective environment.
    pub env_overrides: BTreeMap<String, String>,
}

impl Default for CompatConfig {
    fn default() -> Self {
        CompatConfig {
            app_id: None,
            sync_backend: SyncBackend::NtSync,
            dxvk_enabled: true,
            dxvk_version: None,
            vkd3d_enabled: true,
            vkd3d_version: None,
            env_overrides: BTreeMap::new(),
        }
    }
}

/// A configuration problem. `line` is 1-based; `0` means the problem came
/// from environment overrides or from the document as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub message: String,
}

impl ConfigError {
    fn at(line: usize, message: impl Into<String>) -> Self {
        ConfigError {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "compat config: {}", self.message)
        } else {
            write!(f, "compat config line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ConfigError {}

fn parse_toggle(text: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" | "enabled" | "enable" => Ok(true),
        "off" | "false" | "no" | "0" | "disabled" | "disable" | "none" => Ok(false),
        other => Err(format!(
            "expected a toggle (on/off/true/false/yes/no/1/0), got {other:?}"
        )),
    }
}

fn looks_like_version(text: &str) -> bool {
    let body = text
        .strip_prefix('v')
        .or_else(|| text.strip_prefix('V'))
        .unwrap_or(text);
    body.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// Parses `on`, `off`, `2.3.1` (implies on), or `on@2.3.1` / `off@2.3.1`.
fn parse_layer_value(text: &str) -> Result<(bool, Option<Version>), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty layer value".to_string());
    }
    if let Some((toggle, version)) = trimmed.split_once('@') {
        let enabled = parse_toggle(toggle)?;
        let version = Version::parse(version)?;
        return Ok((enabled, Some(version)));
    }
    if looks_like_version(trimmed) {
        return Ok((true, Some(Version::parse(trimmed)?)));
    }
    Ok((parse_toggle(trimmed)?, None))
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn valid_app_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
        && id.trim() == id
}

impl CompatConfig {
    fn apply_key(&mut self, raw_key: &str, value: &str, line: usize) -> Result<(), ConfigError> {
        let key_trimmed = raw_key.trim();
        // env.NAME=value preserves the case of NAME.
        if key_trimmed.len() > 4 && key_trimmed[..4].eq_ignore_ascii_case("env.") {
            let name = key_trimmed[4..].trim();
            if !valid_env_key(name) {
                return Err(ConfigError::at(
                    line,
                    format!("invalid environment variable name {name:?}"),
                ));
            }
            self.env_overrides
                .insert(name.to_string(), value.trim().to_string());
            return Ok(());
        }
        // Bare SHOUTY_SNAKE keys are environment overrides (DXVK_HUD=1 style).
        if valid_env_key(key_trimmed)
            && key_trimmed.contains('_')
            && key_trimmed.chars().all(|c| !c.is_ascii_lowercase())
        {
            self.env_overrides
                .insert(key_trimmed.to_string(), value.trim().to_string());
            return Ok(());
        }

        let key = key_trimmed.to_ascii_lowercase().replace('-', "_");
        let value = value.trim();
        let err = |message: String| ConfigError::at(line, message);
        match key.as_str() {
            "app" | "app_id" | "name" => {
                if !valid_app_id(value) {
                    return Err(err(format!("invalid app id {value:?}")));
                }
                self.app_id = Some(value.to_string());
            }
            "sync" | "sync_backend" | "synchronization" | "synchronisation" => {
                self.sync_backend = SyncBackend::parse(value).map_err(err)?;
            }
            "dxvk" => {
                let (enabled, version) = parse_layer_value(value).map_err(err)?;
                self.dxvk_enabled = enabled;
                if version.is_some() {
                    self.dxvk_version = version;
                }
            }
            "dxvk.enabled" | "dxvk_enabled" => {
                self.dxvk_enabled = parse_toggle(value).map_err(err)?;
            }
            "dxvk.version" | "dxvk_version" => {
                self.dxvk_version = Some(Version::parse(value).map_err(err)?);
            }
            "vkd3d" | "vkd3d_proton" => {
                let (enabled, version) = parse_layer_value(value).map_err(err)?;
                self.vkd3d_enabled = enabled;
                if version.is_some() {
                    self.vkd3d_version = version;
                }
            }
            "vkd3d.enabled" | "vkd3d_enabled" | "vkd3d_proton.enabled" => {
                self.vkd3d_enabled = parse_toggle(value).map_err(err)?;
            }
            "vkd3d.version" | "vkd3d_version" | "vkd3d_proton.version" => {
                self.vkd3d_version = Some(Version::parse(value).map_err(err)?);
            }
            "env" => {
                let (name, val) = value
                    .split_once('=')
                    .ok_or_else(|| err("env entry must be NAME=value".to_string()))?;
                let name = name.trim();
                if !valid_env_key(name) {
                    return Err(err(format!("invalid environment variable name {name:?}")));
                }
                self.env_overrides
                    .insert(name.to_string(), val.trim().to_string());
            }
            other => {
                return Err(err(format!(
                    "unknown key {other:?} (known: app, sync, dxvk[.enabled|.version], \
                     vkd3d[.enabled|.version], env.NAME, env)"
                )));
            }
        }
        Ok(())
    }

    /// Applies environment-style overrides on top of the file settings.
    ///
    /// Recognised control variables (highest precedence first):
    /// `RUSTYTREE_SYNC` / `RUSTYTREE_SYNC_BACKEND`, then the Proton-style
    /// truthy flags `WINENTSYNC`, `WINEFSYNC`, `WINEESYNC` (a flag set to a
    /// falsey value turns that backend off if it was selected), then
    /// `RUSTYTREE_DXVK[_VERSION]` and `RUSTYTREE_VKD3D[_VERSION]`.
    /// Every other variable is recorded in `env_overrides`.
    pub fn apply_env_pairs(&mut self, pairs: &[(&str, &str)]) -> Result<(), ConfigError> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.apply_env_map(&map)
    }

    pub fn apply_env_map(&mut self, env: &BTreeMap<String, String>) -> Result<(), ConfigError> {
        let err = |message: String| ConfigError::at(0, message);

        if let Some(value) = env
            .get("RUSTYTREE_SYNC")
            .or_else(|| env.get("RUSTYTREE_SYNC_BACKEND"))
        {
            self.sync_backend = SyncBackend::parse(value).map_err(err)?;
        } else {
            // Proton-style flags: collect first so precedence does not
            // depend on iteration order.
            let flag = |name: &str| -> Option<bool> {
                env.get(name).map(|v| parse_toggle(v).unwrap_or(false))
            };
            let ntsync = flag("WINENTSYNC");
            let fsync = flag("WINEFSYNC");
            let esync = flag("WINEESYNC");
            if ntsync == Some(true) {
                self.sync_backend = SyncBackend::NtSync;
            } else if fsync == Some(true) {
                self.sync_backend = SyncBackend::FSync;
            } else if esync == Some(true) {
                self.sync_backend = SyncBackend::ESync;
            } else if (ntsync == Some(false) && self.sync_backend == SyncBackend::NtSync)
                || (fsync == Some(false) && self.sync_backend == SyncBackend::FSync)
                || (esync == Some(false) && self.sync_backend == SyncBackend::ESync)
            {
                self.sync_backend = SyncBackend::Off;
            }
        }

        if let Some(value) = env.get("RUSTYTREE_DXVK") {
            let (enabled, version) = parse_layer_value(value).map_err(err)?;
            self.dxvk_enabled = enabled;
            if version.is_some() {
                self.dxvk_version = version;
            }
        }
        if let Some(value) = env.get("RUSTYTREE_DXVK_VERSION") {
            self.dxvk_version = Some(Version::parse(value).map_err(err)?);
        }
        if let Some(value) = env.get("RUSTYTREE_VKD3D") {
            let (enabled, version) = parse_layer_value(value).map_err(err)?;
            self.vkd3d_enabled = enabled;
            if version.is_some() {
                self.vkd3d_version = version;
            }
        }
        if let Some(value) = env.get("RUSTYTREE_VKD3D_VERSION") {
            self.vkd3d_version = Some(Version::parse(value).map_err(err)?);
        }

        const CONTROL: &[&str] = &[
            "RUSTYTREE_SYNC",
            "RUSTYTREE_SYNC_BACKEND",
            "RUSTYTREE_DXVK",
            "RUSTYTREE_DXVK_VERSION",
            "RUSTYTREE_VKD3D",
            "RUSTYTREE_VKD3D_VERSION",
            "WINENTSYNC",
            "WINEFSYNC",
            "WINEESYNC",
        ];
        for (key, value) in env {
            if !CONTROL.contains(&key.as_str()) && valid_env_key(key) {
                self.env_overrides.insert(key.clone(), value.clone());
            }
        }
        Ok(())
    }

    /// Builds the environment to launch with: `base`, then canonical
    /// RustyTree control variables reflecting this config, then the
    /// per-app `env_overrides` last (an explicit per-app variable wins
    /// over everything, including a control variable of the same name).
    pub fn effective_env(&self, base: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut env = base.clone();
        env.insert(
            "RUSTYTREE_SYNC".to_string(),
            self.sync_backend.as_str().to_string(),
        );
        env.insert(
            "RUSTYTREE_DXVK".to_string(),
            if self.dxvk_enabled { "1" } else { "0" }.to_string(),
        );
        match &self.dxvk_version {
            Some(version) => {
                env.insert("RUSTYTREE_DXVK_VERSION".to_string(), version.to_string());
            }
            None => {
                env.remove("RUSTYTREE_DXVK_VERSION");
            }
        }
        env.insert(
            "RUSTYTREE_VKD3D".to_string(),
            if self.vkd3d_enabled { "1" } else { "0" }.to_string(),
        );
        match &self.vkd3d_version {
            Some(version) => {
                env.insert("RUSTYTREE_VKD3D_VERSION".to_string(), version.to_string());
            }
            None => {
                env.remove("RUSTYTREE_VKD3D_VERSION");
            }
        }
        for (key, value) in &self.env_overrides {
            env.insert(key.clone(), value.clone());
        }
        env
    }

    /// Canonical `key = value` rendering; parsing it yields an equal config.
    pub fn to_canonical_string(&self) -> String {
        let mut out = String::new();
        if let Some(app_id) = &self.app_id {
            out.push_str(&format!("app = {app_id}\n"));
        }
        out.push_str(&format!("sync = {}\n", self.sync_backend));
        out.push_str(&format!(
            "dxvk = {}\n",
            if self.dxvk_enabled { "on" } else { "off" }
        ));
        if let Some(version) = &self.dxvk_version {
            out.push_str(&format!("dxvk.version = {version}\n"));
        }
        out.push_str(&format!(
            "vkd3d = {}\n",
            if self.vkd3d_enabled { "on" } else { "off" }
        ));
        if let Some(version) = &self.vkd3d_version {
            out.push_str(&format!("vkd3d.version = {version}\n"));
        }
        for (key, value) in &self.env_overrides {
            out.push_str(&format!("env.{key} = {value}\n"));
        }
        out
    }
}

/// Parses a whole per-app config document.
///
/// Format: `key = value` lines, `#`/`;` comments, blank lines ignored.
/// Keys before the first `[app]` section are defaults inherited by every
/// section; each `[name]` (or `[app:name]`) section is one application.
/// With no sections, the document describes a single application keyed by
/// its `app` value, or `"default"` when none is given. Duplicate keys:
/// the last one wins. Duplicate sections are an error.
pub fn parse_per_app_configs(text: &str) -> Result<BTreeMap<String, CompatConfig>, ConfigError> {
    let mut defaults = CompatConfig::default();
    let mut defaults_touched = false;
    let mut apps: BTreeMap<String, CompatConfig> = BTreeMap::new();
    let mut current: Option<(String, CompatConfig)> = None;
    let mut saw_section = false;

    let finish = |apps: &mut BTreeMap<String, CompatConfig>,
                  current: &mut Option<(String, CompatConfig)>| {
        if let Some((name, cfg)) = current.take() {
            apps.insert(name, cfg);
        }
    };

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') || line.len() < 3 {
                return Err(ConfigError::at(
                    line_no,
                    format!("malformed section header {line:?}"),
                ));
            }
            let inner = line[1..line.len() - 1].trim();
            let name = inner
                .strip_prefix("app:")
                .or_else(|| inner.strip_prefix("app "))
                .unwrap_or(inner)
                .trim();
            if !valid_app_id(name) {
                return Err(ConfigError::at(
                    line_no,
                    format!("invalid app section name {name:?}"),
                ));
            }
            finish(&mut apps, &mut current);
            if apps.contains_key(name) {
                return Err(ConfigError::at(
                    line_no,
                    format!("duplicate section for app {name:?}"),
                ));
            }
            saw_section = true;
            let mut cfg = defaults.clone();
            cfg.app_id = Some(name.to_string());
            current = Some((name.to_string(), cfg));
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            ConfigError::at(line_no, format!("expected key = value, got {line:?}"))
        })?;
        match &mut current {
            Some((_, cfg)) => cfg.apply_key(key, value, line_no)?,
            None => {
                defaults.apply_key(key, value, line_no)?;
                defaults_touched = true;
            }
        }
    }
    finish(&mut apps, &mut current);

    if !saw_section && defaults_touched {
        let key = defaults
            .app_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        apps.insert(key, defaults);
    }
    Ok(apps)
}

/// Parses a document describing a single application. A document with
/// several app sections is an error here; use [`parse_per_app_configs`].
/// An empty document yields the default config.
pub fn parse_compat_config(text: &str) -> Result<CompatConfig, ConfigError> {
    let apps = parse_per_app_configs(text)?;
    match apps.len() {
        0 => Ok(CompatConfig::default()),
        1 => Ok(apps.into_values().next().expect("one entry")),
        n => Err(ConfigError::at(
            0,
            format!("document describes {n} apps; use parse_per_app_configs"),
        )),
    }
}

// ---------------------------------------------------------------------------
// Windows path -> winroot translation (Barrer-style pattern)
// ---------------------------------------------------------------------------

/// Why a Windows path was refused. Translation never guesses: anything
/// ambiguous or able to escape the winroot is an error, not a rewrite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    Empty,
    WinrootNotAbsolute,
    /// A drive other than `C:`; the winroot is the C: drive.
    UnsupportedDrive(char),
    /// `C:foo` — relative to a per-drive working directory we do not track.
    DriveRelative,
    /// `\\server\share\...` network paths are not inside the winroot.
    UncNotSupported,
    /// `\\.\...` device namespace paths.
    DevicePathNotSupported,
    /// `..` would climb above the winroot.
    TraversalRefused,
    /// `%NAME%` we do not expand.
    UnknownVariable(String),
    /// A component Windows would alias or reject (reserved name, trailing
    /// dot/space, alternate data stream, illegal character, too long).
    InvalidComponent(String),
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathError::Empty => write!(f, "empty Windows path"),
            PathError::WinrootNotAbsolute => write!(f, "winroot must be an absolute path"),
            PathError::UnsupportedDrive(d) => {
                write!(f, "drive {d}: is not the winroot (only C: maps into it)")
            }
            PathError::DriveRelative => {
                write!(f, "drive-relative path (C:foo) has no fixed meaning here")
            }
            PathError::UncNotSupported => write!(f, "UNC paths are not inside the winroot"),
            PathError::DevicePathNotSupported => {
                write!(f, "device-namespace paths are not files in the winroot")
            }
            PathError::TraversalRefused => {
                write!(f, "path traversal above the winroot refused")
            }
            PathError::UnknownVariable(name) => {
                write!(f, "unknown path variable %{name}%")
            }
            PathError::InvalidComponent(component) => {
                write!(f, "invalid Windows path component {component:?}")
            }
        }
    }
}

impl std::error::Error for PathError {}

fn expand_leading_variable(path: &str) -> Result<String, PathError> {
    if !path.starts_with('%') {
        return Ok(path.to_string());
    }
    let close = path[1..]
        .find('%')
        .map(|i| i + 1)
        .ok_or_else(|| PathError::UnknownVariable(path[1..].to_string()))?;
    let name = &path[1..close];
    let rest = &path[close + 1..];
    let base = match name.to_ascii_uppercase().as_str() {
        "SYSTEMROOT" | "WINDIR" => "C:\\Windows",
        "SYSTEMDRIVE" => "C:",
        "PROGRAMFILES" => "C:\\Program Files",
        "PROGRAMFILES(X86)" => "C:\\Program Files (x86)",
        "PROGRAMDATA" => "C:\\ProgramData",
        _ => return Err(PathError::UnknownVariable(name.to_string())),
    };
    if rest.is_empty() {
        Ok(base.to_string())
    } else if rest.starts_with('\\') || rest.starts_with('/') {
        Ok(format!("{base}{rest}"))
    } else {
        Err(PathError::InvalidComponent(path.to_string()))
    }
}

fn validate_component(component: &str) -> Result<(), PathError> {
    let invalid = || PathError::InvalidComponent(component.to_string());
    if component.is_empty() || component.len() > 255 {
        return Err(invalid());
    }
    if component.ends_with('.') || component.ends_with(' ') {
        // Windows strips these, which would alias two names onto one file.
        return Err(invalid());
    }
    if component
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | ':'))
    {
        // ':' also covers alternate data streams (file.txt:hidden).
        return Err(invalid());
    }
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        return Err(invalid());
    }
    Ok(())
}

/// Translates a Windows path into a host path under `winroot`, where
/// `winroot` is the root of the C: drive.
///
/// Accepted: `C:\...` / `C:/...` (either case), rooted `\...`, relative
/// paths (taken as relative to the winroot), the `\\?\C:\...` extended
/// form, and a leading `%SystemRoot%` / `%WinDir%` / `%SystemDrive%` /
/// `%ProgramFiles%` / `%ProgramFiles(x86)%` / `%ProgramData%` variable.
/// `.` and internal `..` are normalised lexically; a `..` that would climb
/// above the winroot is refused. Other drives, UNC and device paths,
/// drive-relative paths, reserved device names, alternate data streams,
/// and components Windows would alias are all refused. Case is preserved.
pub fn translate_windows_path(windows_path: &str, winroot: &Path) -> Result<PathBuf, PathError> {
    // Lexical absoluteness, platform-independent: winroot is a host
    // (Linux) path even when this code is tested on the Windows
    // target, where Path::is_absolute rejects "/winroot". Caught by
    // cargo test --target x86_64-pc-windows-gnu via Wine runner.
    let root_str = winroot.to_string_lossy();
    let lexical_absolute = root_str.starts_with('/')
        || root_str.starts_with('\\')
        || (root_str.len() > 2
            && root_str.as_bytes()[1] == b':'
            && matches!(root_str.as_bytes()[2], b'/' | b'\\'));
    if !lexical_absolute {
        return Err(PathError::WinrootNotAbsolute);
    }
    // Leading whitespace is tolerated (config files), but a trailing space
    // is refused rather than trimmed: Windows strips it, which would alias
    // "file.txt " onto "file.txt".
    if windows_path.ends_with(' ') && !windows_path.trim().is_empty() {
        return Err(PathError::InvalidComponent(
            windows_path.trim_start().to_string(),
        ));
    }
    let trimmed = windows_path.trim();
    if trimmed.is_empty() {
        return Err(PathError::Empty);
    }
    if trimmed.chars().any(|c| c == '\0') {
        return Err(PathError::InvalidComponent(trimmed.to_string()));
    }
    let expanded = expand_leading_variable(trimmed)?;
    let mut rest: &str = &expanded;

    // Extended-length prefix \\?\ is fine when it wraps a drive path;
    // \\.\ is the device namespace; any other \\ is UNC.
    let slashes = |s: &str| s.starts_with("\\\\") || s.starts_with("//") || s.starts_with("\\/");
    if slashes(rest) {
        let after = &rest[2..];
        if let Some(stripped) = after
            .strip_prefix("?\\")
            .or_else(|| after.strip_prefix("?/"))
        {
            rest = stripped;
        } else if after.starts_with(".\\") || after.starts_with("./") {
            return Err(PathError::DevicePathNotSupported);
        } else {
            return Err(PathError::UncNotSupported);
        }
    }

    let bytes = rest.as_bytes();
    let body: &str = if bytes.len() >= 2 && bytes[1] == b':' {
        let drive = bytes[0] as char;
        if !drive.is_ascii_alphabetic() {
            return Err(PathError::InvalidComponent(rest.to_string()));
        }
        if !drive.eq_ignore_ascii_case(&'c') {
            return Err(PathError::UnsupportedDrive(drive.to_ascii_uppercase()));
        }
        let after_drive = &rest[2..];
        if after_drive.is_empty() {
            ""
        } else if after_drive.starts_with('\\') || after_drive.starts_with('/') {
            after_drive
        } else {
            return Err(PathError::DriveRelative);
        }
    } else {
        rest
    };

    let mut stack: Vec<&str> = Vec::new();
    for component in body.split(['\\', '/']) {
        match component {
            "" | "." => continue,
            ".." => {
                if stack.pop().is_none() {
                    return Err(PathError::TraversalRefused);
                }
            }
            _ => {
                validate_component(component)?;
                stack.push(component);
            }
        }
    }

    let mut out = winroot.to_path_buf();
    for component in stack {
        out.push(component);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// PE import-name driver classifier (ntlinux-style pattern)
// ---------------------------------------------------------------------------

/// What a PE appears to be, judged only by the names it imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DriverClass {
    UserMode,
    KernelDriver,
    NetworkDriver,
    StorageDriver,
    GraphicsKernelDriver,
    MediaKernelDriver,
    InputKernelDriver,
    FilesystemFilterDriver,
    Unknown,
}

impl DriverClass {
    pub fn as_str(self) -> &'static str {
        match self {
            DriverClass::UserMode => "user-mode",
            DriverClass::KernelDriver => "kernel-driver",
            DriverClass::NetworkDriver => "network-driver",
            DriverClass::StorageDriver => "storage-driver",
            DriverClass::GraphicsKernelDriver => "graphics-kernel-driver",
            DriverClass::MediaKernelDriver => "media-kernel-driver",
            DriverClass::InputKernelDriver => "input-kernel-driver",
            DriverClass::FilesystemFilterDriver => "filesystem-filter-driver",
            DriverClass::Unknown => "unknown",
        }
    }

    pub fn is_kernel(self) -> bool {
        !matches!(self, DriverClass::UserMode | DriverClass::Unknown)
    }
}

impl fmt::Display for DriverClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether one imported name points at kernel space, user space, or neither
/// conclusion is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportKind {
    Kernel,
    User,
    Unknown,
}

/// Classification result with the evidence, so a caller can log *why*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub class: DriverClass,
    pub kernel_imports: Vec<String>,
    pub user_imports: Vec<String>,
    pub unknown_imports: Vec<String>,
    pub reasons: Vec<String>,
}

fn normalise_dll_name(name: &str) -> String {
    let base = name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_lowercase();
    base
}

fn normalise_function_name(name: &str) -> String {
    let trimmed = name.trim().trim_start_matches('_');
    let without_decoration = trimmed.split('@').next().unwrap_or(trimmed);
    without_decoration.to_string()
}

/// Kernel-space modules and the subclass each implies. Curated from public
/// Windows driver documentation (WDK) module names.
fn kernel_dll_class(dll: &str) -> Option<DriverClass> {
    use DriverClass::*;
    Some(match dll {
        "ntoskrnl.exe" | "ntkrnlmp.exe" | "hal.dll" | "kdcom.dll" | "ci.dll" | "cng.sys"
        | "ksecdd.sys" | "wdf01000.sys" | "wdfldr.sys" | "bootvid.dll" | "securekernel.exe"
        | "ntosext.sys" => KernelDriver,
        "ndis.sys" | "netio.sys" | "tcpip.sys" | "fwpkclnt.sys" | "netbt.sys" => NetworkDriver,
        "storport.sys" | "scsiport.sys" | "ataport.sys" | "disk.sys" | "partmgr.sys"
        | "volmgr.sys" | "mountmgr.sys" | "classpnp.sys" | "storahci.sys" | "stornvme.sys" => {
            StorageDriver
        }
        "dxgkrnl.sys" | "win32k.sys" | "win32kbase.sys" | "win32kfull.sys" => GraphicsKernelDriver,
        "ks.sys" | "portcls.sys" | "usbaudio.sys" | "drmk.sys" => MediaKernelDriver,
        "hidclass.sys" | "hidparse.sys" | "kbdclass.sys" | "mouclass.sys" | "i8042prt.sys" => {
            InputKernelDriver
        }
        "fltmgr.sys" | "ntfs.sys" | "fastfat.sys" | "refs.sys" => FilesystemFilterDriver,
        _ => return None,
    })
}

fn is_user_dll(dll: &str) -> bool {
    if dll.starts_with("api-ms-win-") {
        return true;
    }
    matches!(
        dll,
        "kernel32.dll"
            | "kernelbase.dll"
            | "ntdll.dll"
            | "user32.dll"
            | "gdi32.dll"
            | "gdi32full.dll"
            | "advapi32.dll"
            | "shell32.dll"
            | "shlwapi.dll"
            | "ole32.dll"
            | "oleaut32.dll"
            | "combase.dll"
            | "rpcrt4.dll"
            | "ws2_32.dll"
            | "wininet.dll"
            | "winhttp.dll"
            | "d3d9.dll"
            | "d3d11.dll"
            | "d3d12.dll"
            | "dxgi.dll"
            | "d3dcompiler_47.dll"
            | "vulkan-1.dll"
            | "opengl32.dll"
            | "xinput1_4.dll"
            | "xaudio2_9.dll"
            | "dsound.dll"
            | "winmm.dll"
            | "setupapi.dll"
            | "cfgmgr32.dll"
            | "bcrypt.dll"
            | "crypt32.dll"
            | "sechost.dll"
            | "ucrtbase.dll"
            | "msvcrt.dll"
            | "vcruntime140.dll"
            | "win32u.dll"
    )
}

/// Kernel function families. Two-letter NT prefixes only count when the
/// next character is uppercase, which keeps user names such as
/// `ExitProcess` (Ex…), `SendMessage` (Se…), `PostMessage` (Po…), and
/// `Obtain…` (Ob…) out. `Nt…` and `Rtl…` are deliberately absent: both
/// exist in user-mode ntdll, so they prove nothing alone.
fn kernel_function_class(function: &str) -> Option<DriverClass> {
    use DriverClass::*;
    match function {
        "DriverEntry" | "GsDriverEntry" | "FxDriverEntry" => return Some(KernelDriver),
        _ => {}
    }
    // (prefix, subclass); checked longest-first by construction below.
    const PREFIXES: &[(&str, DriverClass)] = &[
        ("StorPort", StorageDriver),
        ("ScsiPort", StorageDriver),
        ("PortCls", MediaKernelDriver),
        ("FsRtl", FilesystemFilterDriver),
        ("Flt", FilesystemFilterDriver),
        ("Ndis", NetworkDriver),
        ("Dxgk", GraphicsKernelDriver),
        ("HidP_", InputKernelDriver),
        ("Wdf", KernelDriver),
        ("Hal", KernelDriver),
        ("Ke", KernelDriver),
        ("Mm", KernelDriver),
        ("Io", KernelDriver),
        ("Ps", KernelDriver),
        ("Ob", KernelDriver),
        ("Cm", KernelDriver),
        ("Ex", KernelDriver),
        ("Se", KernelDriver),
        ("Po", KernelDriver),
        ("Cc", KernelDriver),
        ("Zw", KernelDriver),
        ("Ks", MediaKernelDriver),
    ];
    for (prefix, class) in PREFIXES {
        if let Some(rest) = function.strip_prefix(prefix) {
            // Short prefixes need an uppercase continuation so ordinary
            // English-named user exports do not trip them.
            if prefix.len() <= 3 && !rest.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                continue;
            }
            if !rest.is_empty() {
                return Some(*class);
            }
        }
    }
    None
}

fn is_user_function(function: &str) -> bool {
    const EXACT: &[&str] = &[
        "CreateFileW",
        "CreateFileA",
        "CreateWindowExW",
        "MessageBoxW",
        "DefWindowProcW",
        "GetModuleHandleW",
        "LoadLibraryW",
        "Direct3DCreate9",
        "D3D11CreateDevice",
        "D3D12CreateDevice",
        "CreateDXGIFactory",
        "vkCreateInstance",
        "WSAStartup",
        "RegOpenKeyExW",
        "ShellExecuteW",
        "CoCreateInstance",
        "DispatchMessageW",
        "GetMessageW",
        "TranslateMessage",
        "BeginPaint",
        "BitBlt",
        "ExitProcess",
        "SendMessageW",
        "PostMessageW",
    ];
    EXACT.contains(&function)
}

/// Classifies a single imported name: a DLL name (`ntoskrnl.exe`), a
/// function name (`KeWaitForSingleObject`), or a qualified pair
/// (`ntoskrnl.exe!KeWaitForSingleObject`, `kernel32.dll::CreateFileW`).
pub fn classify_import_name(name: &str) -> ImportKind {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return ImportKind::Unknown;
    }
    if let Some((dll, function)) = split_qualified(trimmed) {
        let dll = normalise_dll_name(dll);
        if kernel_dll_class(&dll).is_some() {
            return ImportKind::Kernel;
        }
        if is_user_dll(&dll) {
            return ImportKind::User;
        }
        return classify_function(&normalise_function_name(function));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".dll") || lower.ends_with(".sys") || lower.ends_with(".exe") {
        let dll = normalise_dll_name(trimmed);
        if kernel_dll_class(&dll).is_some() {
            return ImportKind::Kernel;
        }
        if is_user_dll(&dll) {
            return ImportKind::User;
        }
        return ImportKind::Unknown;
    }
    classify_function(&normalise_function_name(trimmed))
}

fn classify_function(function: &str) -> ImportKind {
    if kernel_function_class(function).is_some() {
        ImportKind::Kernel
    } else if is_user_function(function) {
        ImportKind::User
    } else {
        ImportKind::Unknown
    }
}

fn split_qualified(name: &str) -> Option<(&str, &str)> {
    if let Some((dll, function)) = name.split_once('!') {
        return Some((dll, function));
    }
    if let Some((dll, function)) = name.split_once("::") {
        return Some((dll, function));
    }
    None
}

/// Subclass priority when several kernel families appear together, so the
/// result does not depend on import order.
fn subclass_rank(class: DriverClass) -> usize {
    match class {
        DriverClass::FilesystemFilterDriver => 0,
        DriverClass::NetworkDriver => 1,
        DriverClass::StorageDriver => 2,
        DriverClass::GraphicsKernelDriver => 3,
        DriverClass::MediaKernelDriver => 4,
        DriverClass::InputKernelDriver => 5,
        DriverClass::KernelDriver => 6,
        DriverClass::UserMode | DriverClass::Unknown => 7,
    }
}

/// Classifies a PE from its import names. Any kernel evidence wins over
/// user evidence (a driver importing user32 is still a driver, and the
/// mix is recorded in the reasons); with no kernel evidence, any known
/// user import makes it user-mode; otherwise it stays `Unknown` rather
/// than guessing.
pub fn classify_imports<I, S>(imports: I) -> Classification
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut kernel_imports: BTreeSet<String> = BTreeSet::new();
    let mut user_imports: BTreeSet<String> = BTreeSet::new();
    let mut unknown_imports: BTreeSet<String> = BTreeSet::new();
    let mut reasons: BTreeSet<String> = BTreeSet::new();
    let mut kernel_classes: Vec<DriverClass> = Vec::new();

    for import in imports {
        let name = import.as_ref().trim().to_string();
        if name.is_empty() {
            continue;
        }
        // Determine subclass evidence from DLL and function parts alike.
        let (dll_part, function_part) = match split_qualified(&name) {
            Some((dll, function)) => (Some(dll), Some(function)),
            None => {
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".dll") || lower.ends_with(".sys") || lower.ends_with(".exe") {
                    (Some(name.as_str()), None)
                } else {
                    (None, Some(name.as_str()))
                }
            }
        };
        let mut subclass = None;
        if let Some(dll) = dll_part {
            if let Some(class) = kernel_dll_class(&normalise_dll_name(dll)) {
                subclass = Some(class);
                reasons.insert(format!("imports kernel module {}", normalise_dll_name(dll)));
            }
        }
        if subclass.is_none() {
            if let Some(function) = function_part {
                let function = normalise_function_name(function);
                if let Some(class) = kernel_function_class(&function) {
                    subclass = Some(class);
                    reasons.insert(format!("imports kernel API {function}"));
                }
            }
        }
        if let Some(class) = subclass {
            kernel_classes.push(class);
            kernel_imports.insert(name);
            continue;
        }
        match classify_import_name(&name) {
            ImportKind::Kernel => {
                kernel_classes.push(DriverClass::KernelDriver);
                kernel_imports.insert(name);
            }
            ImportKind::User => {
                user_imports.insert(name);
            }
            ImportKind::Unknown => {
                unknown_imports.insert(name);
            }
        }
    }

    let class = if !kernel_classes.is_empty() {
        kernel_classes.sort_by_key(|c| subclass_rank(*c));
        let chosen = kernel_classes[0];
        if !user_imports.is_empty() {
            reasons.insert("mixed kernel and user imports; kernel evidence wins".to_string());
        }
        chosen
    } else if !user_imports.is_empty() {
        reasons.insert("only user-mode imports recognised".to_string());
        DriverClass::UserMode
    } else {
        reasons.insert("no recognised kernel or user imports".to_string());
        DriverClass::Unknown
    };

    Classification {
        class,
        kernel_imports: kernel_imports.into_iter().collect(),
        user_imports: user_imports.into_iter().collect(),
        unknown_imports: unknown_imports.into_iter().collect(),
        reasons: reasons.into_iter().collect(),
    }
}

// ---------------------------------------------------------------------------
// SHA-256 (std-only; needed so BYOB / manifest verification needs no crates)
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Incremental SHA-256 hasher (FIPS 180-4), implemented from the spec.
#[derive(Debug, Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];
            if self.buffer_len == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffer_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        self.state = [
            self.state[0].wrapping_add(a),
            self.state[1].wrapping_add(b),
            self.state[2].wrapping_add(c),
            self.state[3].wrapping_add(d),
            self.state[4].wrapping_add(e),
            self.state[5].wrapping_add(f),
            self.state[6].wrapping_add(g),
            self.state[7].wrapping_add(h),
        ];
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buffer_len != 56 {
            self.update(&[0]);
        }
        // Append length without disturbing total_len bookkeeping further:
        // feed the 8 length bytes through the block machinery manually.
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        hex_encode(&self.finalize())
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// SHA-256 of `data` as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

/// True when `text` is exactly 64 hexadecimal characters.
pub fn is_valid_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Lowercase-normalised hash, or `None` when malformed.
pub fn normalize_sha256_hex(text: &str) -> Option<String> {
    if is_valid_sha256_hex(text.trim()) {
        Some(text.trim().to_ascii_lowercase())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Matched DLL/unix pair manifest (aurora-style manifest pattern)
// ---------------------------------------------------------------------------

/// Target architecture of a matched pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Arch {
    X86,
    X86_64,
    Arm,
    Arm64,
}

impl Arch {
    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X86 => "x86",
            Arch::X86_64 => "x86_64",
            Arch::Arm => "arm",
            Arch::Arm64 => "arm64",
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "x86" | "i386" | "i686" | "win32" => Ok(Arch::X86),
            "x86_64" | "x86-64" | "amd64" | "x64" | "win64" => Ok(Arch::X86_64),
            "arm" | "arm32" | "armv7" => Ok(Arch::Arm),
            "arm64" | "aarch64" => Ok(Arch::Arm64),
            other => Err(format!("unknown architecture {other:?}")),
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Arch {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Arch::parse(s)
    }
}

/// Manifest entry for one matched pair: a Windows DLL and its host unix
/// counterpart (the Wine unixlib shape, e.g. `dxgi.dll` + `dxgi.so`).
/// The same struct describes the expected pair and an observed pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairManifest {
    pub name: String,
    pub arch: Arch,
    pub dll_file: String,
    pub unix_file: String,
    pub dll_sha256: String,
    pub unix_sha256: String,
}

/// An observed pair found on disk, described the same way as the manifest.
pub type ObservedPair = PairManifest;

/// One reason a pair does not match. Verification collects all of them
/// instead of stopping at the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairMismatch {
    NameMismatch {
        expected: String,
        found: String,
    },
    ArchMismatch {
        expected: Arch,
        found: Arch,
    },
    DllFileMismatch {
        expected: String,
        found: String,
    },
    UnixFileMismatch {
        expected: String,
        found: String,
    },
    DllHashMismatch {
        expected: String,
        found: String,
    },
    UnixHashMismatch {
        expected: String,
        found: String,
    },
    /// `field` is `dll_sha256` or `unix_sha256`; `side` is `expected` or
    /// `observed`.
    MalformedHash {
        field: &'static str,
        side: &'static str,
    },
    /// Structural problem inside one manifest (stem/extension/shape).
    Structural {
        side: &'static str,
        reason: String,
    },
}

impl fmt::Display for PairMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PairMismatch::NameMismatch { expected, found } => {
                write!(f, "name mismatch: expected {expected:?}, found {found:?}")
            }
            PairMismatch::ArchMismatch { expected, found } => {
                write!(f, "arch mismatch: expected {expected}, found {found}")
            }
            PairMismatch::DllFileMismatch { expected, found } => {
                write!(
                    f,
                    "dll file mismatch: expected {expected:?}, found {found:?}"
                )
            }
            PairMismatch::UnixFileMismatch { expected, found } => {
                write!(
                    f,
                    "unix file mismatch: expected {expected:?}, found {found:?}"
                )
            }
            PairMismatch::DllHashMismatch { expected, found } => {
                write!(f, "dll sha256 mismatch: expected {expected}, found {found}")
            }
            PairMismatch::UnixHashMismatch { expected, found } => {
                write!(
                    f,
                    "unix sha256 mismatch: expected {expected}, found {found}"
                )
            }
            PairMismatch::MalformedHash { field, side } => {
                write!(f, "{side} {field} is not 64 hex characters")
            }
            PairMismatch::Structural { side, reason } => {
                write!(f, "{side} manifest invalid: {reason}")
            }
        }
    }
}

/// Verdict for one pair: empty mismatches means the pair matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairVerdict {
    pub mismatches: Vec<PairMismatch>,
}

impl PairVerdict {
    pub fn is_ok(&self) -> bool {
        self.mismatches.is_empty()
    }
}

fn file_stem(file: &str) -> &str {
    match file.find('.') {
        Some(index) => &file[..index],
        None => file,
    }
}

/// Structural problems in a single manifest entry, as plain reasons.
/// Checks: non-empty bare file names (no directories), `.dll` / `.so`
/// extensions, matching stems (`foo.dll` pairs with `foo.so` or
/// `libfoo.so`), manifest name equal to the DLL stem, and hash format.
pub fn validate_pair_manifest(manifest: &PairManifest) -> Vec<String> {
    let mut problems = Vec::new();
    if manifest.name.trim().is_empty() {
        problems.push("name is empty".to_string());
    }
    if manifest.name.contains(['/', '\\']) {
        problems.push(format!(
            "name {:?} must not contain a path separator",
            manifest.name
        ));
    }
    for (label, file) in [
        ("dll_file", &manifest.dll_file),
        ("unix_file", &manifest.unix_file),
    ] {
        if file.trim().is_empty() {
            problems.push(format!("{label} is empty"));
        } else if file.contains(['/', '\\']) {
            problems.push(format!("{label} {file:?} must be a bare file name"));
        }
    }
    let dll_lower = manifest.dll_file.to_ascii_lowercase();
    if !dll_lower.ends_with(".dll") {
        problems.push(format!(
            "dll_file {:?} does not end in .dll",
            manifest.dll_file
        ));
    }
    let unix_lower = manifest.unix_file.to_ascii_lowercase();
    if !(unix_lower.ends_with(".so") || unix_lower.contains(".so.")) {
        problems.push(format!(
            "unix_file {:?} does not look like a shared library (.so)",
            manifest.unix_file
        ));
    }
    let dll_stem = file_stem(&manifest.dll_file).to_ascii_lowercase();
    let unix_stem = file_stem(&manifest.unix_file).to_ascii_lowercase();
    if dll_stem != unix_stem && unix_stem != format!("lib{dll_stem}") {
        problems.push(format!(
            "stem mismatch: {:?} does not pair with {:?}",
            manifest.dll_file, manifest.unix_file
        ));
    }
    if !manifest.name.eq_ignore_ascii_case(&dll_stem) {
        problems.push(format!(
            "name {:?} does not match dll stem {:?}",
            manifest.name, dll_stem
        ));
    }
    if !is_valid_sha256_hex(manifest.dll_sha256.trim()) {
        problems.push("dll_sha256 is not 64 hex characters".to_string());
    }
    if !is_valid_sha256_hex(manifest.unix_sha256.trim()) {
        problems.push("unix_sha256 is not 64 hex characters".to_string());
    }
    problems
}

fn compare_hash(
    field: &'static str,
    expected: &str,
    found: &str,
    mismatches: &mut Vec<PairMismatch>,
    make_mismatch: fn(String, String) -> PairMismatch,
) {
    let expected_norm = normalize_sha256_hex(expected);
    let found_norm = normalize_sha256_hex(found);
    if expected_norm.is_none() {
        mismatches.push(PairMismatch::MalformedHash {
            field,
            side: "expected",
        });
    }
    if found_norm.is_none() {
        mismatches.push(PairMismatch::MalformedHash {
            field,
            side: "observed",
        });
    }
    if let (Some(expected_norm), Some(found_norm)) = (expected_norm, found_norm) {
        if expected_norm != found_norm {
            mismatches.push(make_mismatch(expected_norm, found_norm));
        }
    }
}

/// Verifies an observed pair against the manifest entry, reporting every
/// mismatch: name and DLL file compare case-insensitively (Windows rules),
/// the unix file compares case-sensitively (host rules), hashes compare
/// case-insensitively after format validation, and structural problems on
/// either side are included.
pub fn verify_pair(expected: &PairManifest, observed: &ObservedPair) -> PairVerdict {
    let mut mismatches = Vec::new();
    for reason in validate_pair_manifest(expected) {
        // Hash-format problems are reported as MalformedHash below, so do
        // not double-report them as structural reasons.
        if !reason.contains("sha256 is not") {
            mismatches.push(PairMismatch::Structural {
                side: "expected",
                reason,
            });
        }
    }
    for reason in validate_pair_manifest(observed) {
        if !reason.contains("sha256 is not") {
            mismatches.push(PairMismatch::Structural {
                side: "observed",
                reason,
            });
        }
    }
    if !expected.name.eq_ignore_ascii_case(&observed.name) {
        mismatches.push(PairMismatch::NameMismatch {
            expected: expected.name.clone(),
            found: observed.name.clone(),
        });
    }
    if expected.arch != observed.arch {
        mismatches.push(PairMismatch::ArchMismatch {
            expected: expected.arch,
            found: observed.arch,
        });
    }
    if !expected.dll_file.eq_ignore_ascii_case(&observed.dll_file) {
        mismatches.push(PairMismatch::DllFileMismatch {
            expected: expected.dll_file.clone(),
            found: observed.dll_file.clone(),
        });
    }
    if expected.unix_file != observed.unix_file {
        mismatches.push(PairMismatch::UnixFileMismatch {
            expected: expected.unix_file.clone(),
            found: observed.unix_file.clone(),
        });
    }
    compare_hash(
        "dll_sha256",
        &expected.dll_sha256,
        &observed.dll_sha256,
        &mut mismatches,
        |expected, found| PairMismatch::DllHashMismatch { expected, found },
    );
    compare_hash(
        "unix_sha256",
        &expected.unix_sha256,
        &observed.unix_sha256,
        &mut mismatches,
        |expected, found| PairMismatch::UnixHashMismatch { expected, found },
    );
    PairVerdict { mismatches }
}

/// Report for a whole manifest set, keyed by `name/arch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairSetReport {
    pub verdicts: BTreeMap<String, PairVerdict>,
    pub missing: Vec<String>,
    pub unexpected: Vec<String>,
    pub duplicates: Vec<String>,
}

impl PairSetReport {
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty()
            && self.unexpected.is_empty()
            && self.duplicates.is_empty()
            && self.verdicts.values().all(PairVerdict::is_ok)
    }
}

fn pair_key(manifest: &PairManifest) -> String {
    format!("{}/{}", manifest.name.to_ascii_lowercase(), manifest.arch)
}

/// Verifies a set of observed pairs against the manifest set. Pairs are
/// matched by name+arch; missing, unexpected, and duplicate entries are
/// reported by key. On duplicates the first entry wins for comparison.
pub fn verify_pair_set(expected: &[PairManifest], observed: &[ObservedPair]) -> PairSetReport {
    let mut duplicates: BTreeSet<String> = BTreeSet::new();
    let mut expected_by_key: BTreeMap<String, &PairManifest> = BTreeMap::new();
    for entry in expected {
        let key = pair_key(entry);
        if expected_by_key.insert(key.clone(), entry).is_some() {
            duplicates.insert(key);
        }
    }
    let mut observed_by_key: BTreeMap<String, &ObservedPair> = BTreeMap::new();
    for entry in observed {
        let key = pair_key(entry);
        if observed_by_key.insert(key.clone(), entry).is_some() {
            duplicates.insert(key);
        }
    }
    let mut verdicts = BTreeMap::new();
    let mut missing = Vec::new();
    for (key, entry) in &expected_by_key {
        match observed_by_key.get(key) {
            Some(found) => {
                verdicts.insert(key.clone(), verify_pair(entry, found));
            }
            None => missing.push(key.clone()),
        }
    }
    let unexpected: Vec<String> = observed_by_key
        .keys()
        .filter(|key| !expected_by_key.contains_key(*key))
        .cloned()
        .collect();
    PairSetReport {
        verdicts,
        missing,
        unexpected,
        duplicates: duplicates.into_iter().collect(),
    }
}

/// Manifest text problem (also used for BYOB descriptors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    pub line: usize,
    pub message: String,
}

impl ManifestError {
    fn at(line: usize, message: impl Into<String>) -> Self {
        ManifestError {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "manifest: {}", self.message)
        } else {
            write!(f, "manifest line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ManifestError {}

/// Parses `key = value` manifest text for one pair. Required keys:
/// `name`, `arch`, `dll`/`dll_file`, `unix`/`unix_file`/`so`,
/// `dll_sha256`, `unix_sha256`. Unknown or duplicated keys are errors —
/// a manifest is an integrity record, so silent tolerance is wrong here.
pub fn parse_pair_manifest(text: &str) -> Result<PairManifest, ManifestError> {
    let mut fields: BTreeMap<&'static str, (String, usize)> = BTreeMap::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            ManifestError::at(line_no, format!("expected key = value, got {line:?}"))
        })?;
        let canonical: &'static str = match key.trim().to_ascii_lowercase().as_str() {
            "name" => "name",
            "arch" | "architecture" => "arch",
            "dll" | "dll_file" => "dll_file",
            "unix" | "unix_file" | "so" => "unix_file",
            "dll_sha256" => "dll_sha256",
            "unix_sha256" => "unix_sha256",
            other => {
                return Err(ManifestError::at(
                    line_no,
                    format!("unknown manifest key {other:?}"),
                ))
            }
        };
        if fields
            .insert(canonical, (value.trim().to_string(), line_no))
            .is_some()
        {
            return Err(ManifestError::at(
                line_no,
                format!("duplicate manifest key {canonical:?}"),
            ));
        }
    }
    let take = |key: &'static str| -> Result<String, ManifestError> {
        fields
            .get(key)
            .map(|(value, _)| value.clone())
            .ok_or_else(|| ManifestError::at(0, format!("manifest is missing {key:?}")))
    };
    let arch_text = take("arch")?;
    let arch =
        Arch::parse(&arch_text).map_err(|message| ManifestError::at(fields["arch"].1, message))?;
    Ok(PairManifest {
        name: take("name")?,
        arch,
        dll_file: take("dll_file")?,
        unix_file: take("unix_file")?,
        dll_sha256: take("dll_sha256")?,
        unix_sha256: take("unix_sha256")?,
    })
}

impl PairManifest {
    pub fn to_canonical_string(&self) -> String {
        format!(
            "name = {}\narch = {}\ndll_file = {}\nunix_file = {}\ndll_sha256 = {}\nunix_sha256 = {}\n",
            self.name,
            self.arch,
            self.dll_file,
            self.unix_file,
            self.dll_sha256.to_ascii_lowercase(),
            self.unix_sha256.to_ascii_lowercase()
        )
    }
}

// ---------------------------------------------------------------------------
// BYOB media descriptor (Shipwright / 2Ship pattern, docs only)
// ---------------------------------------------------------------------------

/// Descriptor for media the user supplies themselves. It records only a
/// label, the expected size, and the expected SHA-256 — never the asset,
/// never a path to ship, never embedded bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByobDescriptor {
    pub name: String,
    pub expected_size: u64,
    pub sha256_hex: String,
}

/// One reason supplied media does not match its descriptor. Reasons carry
/// sizes and hashes only, never media content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByobMismatch {
    EmptyName,
    InvalidName(String),
    ZeroExpectedSize,
    MalformedHash,
    SizeMismatch { expected: u64, found: u64 },
    HashMismatch { expected: String, found: String },
}

impl fmt::Display for ByobMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ByobMismatch::EmptyName => write!(f, "descriptor name is empty"),
            ByobMismatch::InvalidName(name) => {
                write!(f, "descriptor name {name:?} must be a label, not a path")
            }
            ByobMismatch::ZeroExpectedSize => {
                write!(f, "descriptor expected size is zero")
            }
            ByobMismatch::MalformedHash => {
                write!(f, "descriptor sha256 is not 64 hex characters")
            }
            ByobMismatch::SizeMismatch { expected, found } => {
                write!(
                    f,
                    "media size mismatch: expected {expected} bytes, found {found}"
                )
            }
            ByobMismatch::HashMismatch { expected, found } => {
                write!(
                    f,
                    "media sha256 mismatch: expected {expected}, found {found}"
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByobVerdict {
    pub mismatches: Vec<ByobMismatch>,
}

impl ByobVerdict {
    pub fn is_ok(&self) -> bool {
        self.mismatches.is_empty()
    }
}

/// Descriptor-shape problems, independent of any supplied media.
pub fn validate_byob_descriptor(descriptor: &ByobDescriptor) -> Vec<ByobMismatch> {
    let mut problems = Vec::new();
    if descriptor.name.trim().is_empty() {
        problems.push(ByobMismatch::EmptyName);
    } else if descriptor.name.contains(['/', '\\'])
        || descriptor.name.chars().any(|c| c.is_control())
    {
        problems.push(ByobMismatch::InvalidName(descriptor.name.clone()));
    }
    if descriptor.expected_size == 0 {
        problems.push(ByobMismatch::ZeroExpectedSize);
    }
    if !is_valid_sha256_hex(descriptor.sha256_hex.trim()) {
        problems.push(ByobMismatch::MalformedHash);
    }
    problems
}

/// Verifies observed size + hash against the descriptor. The observed hash
/// must itself be 64 hex characters; a malformed observed hash is reported
/// as a hash mismatch against the raw value, never silently accepted.
pub fn verify_byob_descriptor(
    descriptor: &ByobDescriptor,
    observed_size: u64,
    observed_sha256_hex: &str,
) -> ByobVerdict {
    let mut mismatches = validate_byob_descriptor(descriptor);
    if descriptor.expected_size != 0 && observed_size != descriptor.expected_size {
        mismatches.push(ByobMismatch::SizeMismatch {
            expected: descriptor.expected_size,
            found: observed_size,
        });
    }
    if let Some(expected) = normalize_sha256_hex(&descriptor.sha256_hex) {
        match normalize_sha256_hex(observed_sha256_hex) {
            Some(found) if found == expected => {}
            Some(found) => mismatches.push(ByobMismatch::HashMismatch { expected, found }),
            None => mismatches.push(ByobMismatch::HashMismatch {
                expected,
                found: observed_sha256_hex.trim().to_string(),
            }),
        }
    }
    ByobVerdict { mismatches }
}

/// Verifies user-supplied bytes in memory. The bytes are the user's own
/// media, provided at runtime; nothing here ships or stores them.
pub fn verify_byob_bytes(descriptor: &ByobDescriptor, media: &[u8]) -> ByobVerdict {
    verify_byob_descriptor(descriptor, media.len() as u64, &sha256_hex(media))
}

/// Streaming variant for large media: hashes as it reads, in 8 KiB chunks.
pub fn verify_byob_reader<R: Read>(
    descriptor: &ByobDescriptor,
    mut reader: R,
) -> std::io::Result<ByobVerdict> {
    let mut hasher = Sha256::new();
    let mut size: u64 = 0;
    let mut chunk = [0u8; 8192];
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        size = size.checked_add(read as u64).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "media size overflow")
        })?;
        hasher.update(&chunk[..read]);
    }
    Ok(verify_byob_descriptor(
        descriptor,
        size,
        &hasher.finalize_hex(),
    ))
}

/// Parses a BYOB descriptor from `key = value` text. Required: `name`,
/// `size`/`expected_size`, `sha256`. Keys that would embed the asset
/// (`data`, `content`, `base64`, `asset`, `blob`, `embedded`) are refused
/// outright: media is bring-your-own, never shipped in a descriptor.
pub fn parse_byob_descriptor(text: &str) -> Result<ByobDescriptor, ManifestError> {
    let mut name: Option<String> = None;
    let mut size: Option<u64> = None;
    let mut sha256: Option<String> = None;
    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            ManifestError::at(line_no, format!("expected key = value, got {line:?}"))
        })?;
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let duplicate =
            |what: &str| ManifestError::at(line_no, format!("duplicate descriptor key {what:?}"));
        match key.as_str() {
            "name" | "id" | "label" => {
                if name.replace(value.to_string()).is_some() {
                    return Err(duplicate("name"));
                }
            }
            "size" | "expected_size" | "bytes" => {
                if !value.bytes().all(|b| b.is_ascii_digit()) || value.is_empty() {
                    return Err(ManifestError::at(
                        line_no,
                        format!("size must be a plain decimal byte count, got {value:?}"),
                    ));
                }
                let parsed: u64 = value.parse().map_err(|_| {
                    ManifestError::at(line_no, format!("size {value:?} is out of range"))
                })?;
                if size.replace(parsed).is_some() {
                    return Err(duplicate("size"));
                }
            }
            "sha256" | "sha256_hex" | "hash" => {
                if sha256.replace(value.to_string()).is_some() {
                    return Err(duplicate("sha256"));
                }
            }
            "data" | "content" | "base64" | "asset" | "blob" | "embedded" => {
                return Err(ManifestError::at(
                    line_no,
                    "embedded asset payloads are never accepted; \
                     media is bring-your-own and verified locally",
                ));
            }
            other => {
                return Err(ManifestError::at(
                    line_no,
                    format!("unknown descriptor key {other:?}"),
                ))
            }
        }
    }
    let missing = |key: &str| ManifestError::at(0, format!("descriptor is missing {key:?}"));
    Ok(ByobDescriptor {
        name: name.ok_or_else(|| missing("name"))?,
        expected_size: size.ok_or_else(|| missing("size"))?,
        sha256_hex: sha256.ok_or_else(|| missing("sha256"))?,
    })
}

impl ByobDescriptor {
    pub fn to_canonical_string(&self) -> String {
        format!(
            "name = {}\nsize = {}\nsha256 = {}\n",
            self.name,
            self.expected_size,
            self.sha256_hex.to_ascii_lowercase()
        )
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    // SHA-256("abc") and SHA-256("") from FIPS 180-4 examples.
    const SHA_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const SHA_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn sample_pair() -> PairManifest {
        PairManifest {
            name: "dxgi".to_string(),
            arch: Arch::X86_64,
            dll_file: "dxgi.dll".to_string(),
            unix_file: "dxgi.so".to_string(),
            dll_sha256: HASH_A.to_string(),
            unix_sha256: HASH_B.to_string(),
        }
    }

    // -- config -----------------------------------------------------------

    #[test]
    fn config_defaults_are_ntsync_and_layers_on() {
        let cfg = parse_compat_config("").unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::NtSync);
        assert!(cfg.dxvk_enabled && cfg.vkd3d_enabled);
        assert_eq!(cfg.dxvk_version, None);
        assert_eq!(cfg.vkd3d_version, None);
        assert!(cfg.env_overrides.is_empty());
        assert_eq!(cfg, CompatConfig::default());
    }

    #[test]
    fn config_parses_every_sync_backend() {
        for (text, expected) in [
            ("ntsync", SyncBackend::NtSync),
            ("FSYNC", SyncBackend::FSync),
            (" esync ", SyncBackend::ESync),
            ("off", SyncBackend::Off),
            ("none", SyncBackend::Off),
        ] {
            let cfg = parse_compat_config(&format!("sync = {text}\n")).unwrap();
            assert_eq!(cfg.sync_backend, expected, "input {text:?}");
        }
        assert!(parse_compat_config("sync = magic\n").is_err());
    }

    #[test]
    fn config_layer_toggle_and_version_forms() {
        let cfg = parse_compat_config("dxvk = off\nvkd3d = on@2.14.1\n").unwrap();
        assert!(!cfg.dxvk_enabled);
        assert!(cfg.vkd3d_enabled);
        assert_eq!(cfg.vkd3d_version.unwrap().to_string(), "2.14.1");

        let cfg = parse_compat_config("dxvk = 2.3.1\n").unwrap();
        assert!(cfg.dxvk_enabled);
        assert_eq!(cfg.dxvk_version.unwrap().parts(), &[2, 3, 1]);

        let cfg =
            parse_compat_config("dxvk.enabled = false\ndxvk.version = v2.4\nvkd3d_proton = no\n")
                .unwrap();
        assert!(!cfg.dxvk_enabled);
        assert_eq!(cfg.dxvk_version.unwrap().to_string(), "2.4");
        assert!(!cfg.vkd3d_enabled);

        // Version alone does not toggle.
        let cfg = parse_compat_config("dxvk = off\ndxvk.version = 2.3\n").unwrap();
        assert!(!cfg.dxvk_enabled);
        assert!(cfg.dxvk_version.is_some());
    }

    #[test]
    fn config_rejects_bad_versions_and_unknown_keys() {
        for text in [
            "dxvk.version = 2.x\n",
            "dxvk.version = 2.3.1.4.5\n",
            "dxvk.version = 2.3-rc1\n",
            "dxvk = maybe\n",
            "frobnicate = 1\n",
            "sync ntsync\n",
            "env.9BAD = 1\n",
            "app = bad/name\n",
        ] {
            assert!(parse_compat_config(text).is_err(), "input {text:?}");
        }
        let err = parse_compat_config("sync = fsync\nbogus = 1\n").unwrap_err();
        assert_eq!(err.line, 2);
    }

    #[test]
    fn config_env_overrides_forms() {
        let cfg = parse_compat_config(
            "env.DXVK_HUD = fps\nenv = WINEDLLOVERRIDES=dxgi=n\nCUSTOM_FLAG = yes\n",
        )
        .unwrap();
        assert_eq!(cfg.env_overrides["DXVK_HUD"], "fps");
        assert_eq!(cfg.env_overrides["WINEDLLOVERRIDES"], "dxgi=n");
        assert_eq!(cfg.env_overrides["CUSTOM_FLAG"], "yes");
    }

    #[test]
    fn config_per_app_sections_inherit_defaults() {
        let apps = parse_per_app_configs(
            "sync = fsync\ndxvk = on@2.3.1\n\
             [game-one]\nsync = ntsync\n\
             [app:game-two]\ndxvk = off\nenv.FOO = bar\n",
        )
        .unwrap();
        assert_eq!(apps.len(), 2);
        assert_eq!(apps["game-one"].sync_backend, SyncBackend::NtSync);
        assert_eq!(
            apps["game-one"].dxvk_version.as_ref().unwrap().to_string(),
            "2.3.1"
        );
        assert_eq!(apps["game-two"].sync_backend, SyncBackend::FSync);
        assert!(!apps["game-two"].dxvk_enabled);
        assert_eq!(apps["game-two"].app_id.as_deref(), Some("game-two"));
        assert_eq!(apps["game-two"].env_overrides["FOO"], "bar");
        // Single-app parser refuses a multi-app document.
        assert!(parse_compat_config("[a]\nsync = off\n[b]\nsync = off\n").is_err());
        // Duplicate section is an error; duplicate key is last-wins.
        assert!(parse_per_app_configs("[a]\n[a]\n").is_err());
        let cfg = parse_compat_config("sync = esync\nsync = fsync\n").unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::FSync);
        // No section: keyed by app id.
        let apps = parse_per_app_configs("app = solo\nsync = off\n").unwrap();
        assert!(apps.contains_key("solo"));
    }

    #[test]
    fn config_env_overrides_beat_file() {
        let mut cfg = parse_compat_config("sync = esync\ndxvk = on\n").unwrap();
        cfg.apply_env_pairs(&[
            ("RUSTYTREE_SYNC", "ntsync"),
            ("RUSTYTREE_DXVK", "off@2.4"),
            ("RUSTYTREE_VKD3D_VERSION", "2.14"),
            ("SOME_FLAG", "1"),
        ])
        .unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::NtSync);
        assert!(!cfg.dxvk_enabled);
        assert_eq!(cfg.dxvk_version.unwrap().to_string(), "2.4");
        assert_eq!(cfg.vkd3d_version.unwrap().to_string(), "2.14");
        assert_eq!(cfg.env_overrides["SOME_FLAG"], "1");
        assert!(!cfg.env_overrides.contains_key("RUSTYTREE_SYNC"));
    }

    #[test]
    fn config_proton_style_sync_flags() {
        let mut cfg = CompatConfig::default();
        cfg.apply_env_pairs(&[("WINEFSYNC", "1"), ("WINEESYNC", "1")])
            .unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::FSync, "fsync beats esync");
        cfg.apply_env_pairs(&[("WINENTSYNC", "1"), ("WINEFSYNC", "1")])
            .unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::NtSync);
        cfg.apply_env_pairs(&[("WINENTSYNC", "0")]).unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::Off);
        // Explicit RUSTYTREE_SYNC beats the flags.
        cfg.apply_env_pairs(&[("RUSTYTREE_SYNC", "esync"), ("WINENTSYNC", "1")])
            .unwrap();
        assert_eq!(cfg.sync_backend, SyncBackend::ESync);
        assert!(cfg.apply_env_pairs(&[("RUSTYTREE_SYNC", "bogus")]).is_err());
    }

    #[test]
    fn config_effective_env_layering() {
        let cfg = parse_compat_config(
            "sync = fsync\ndxvk = on@2.3.1\nvkd3d = off\nenv.RUSTYTREE_SYNC = esync\nenv.EXTRA = x\n",
        )
        .unwrap();
        let mut base = BTreeMap::new();
        base.insert("PATH".to_string(), "/usr/bin".to_string());
        base.insert("RUSTYTREE_VKD3D_VERSION".to_string(), "9.9".to_string());
        let env = cfg.effective_env(&base);
        assert_eq!(env["PATH"], "/usr/bin");
        assert_eq!(env["RUSTYTREE_DXVK"], "1");
        assert_eq!(env["RUSTYTREE_DXVK_VERSION"], "2.3.1");
        assert_eq!(env["RUSTYTREE_VKD3D"], "0");
        assert!(
            !env.contains_key("RUSTYTREE_VKD3D_VERSION"),
            "unpinned clears stale pin"
        );
        assert_eq!(env["EXTRA"], "x");
        assert_eq!(env["RUSTYTREE_SYNC"], "esync", "per-app env wins last");
    }

    #[test]
    fn config_canonical_roundtrip() {
        let cfg = parse_compat_config(
            "app = game-one\nsync = esync\ndxvk = off\ndxvk.version = 2.3.1\n\
             vkd3d = on@2.14\nenv.B = 2\nenv.A = 1\n",
        )
        .unwrap();
        let again = parse_compat_config(&cfg.to_canonical_string()).unwrap();
        assert_eq!(cfg, again);
    }

    #[test]
    fn version_ordering_pads_missing_components() {
        assert!(Version::parse("2.3").unwrap() < Version::parse("2.3.1").unwrap());
        assert_eq!(
            Version::parse("2.3")
                .unwrap()
                .cmp(&Version::parse("2.3.0").unwrap()),
            std::cmp::Ordering::Equal
        );
        assert!(Version::parse("10.0").unwrap() > Version::parse("9.9").unwrap());
    }

    // -- paths ------------------------------------------------------------

    fn winroot() -> PathBuf {
        PathBuf::from("/home/test/winroot")
    }

    #[test]
    fn path_translates_drive_rooted_and_relative() {
        assert_eq!(
            translate_windows_path(r"C:\Windows\System32\kernel32.dll", &winroot()).unwrap(),
            winroot().join("Windows/System32/kernel32.dll")
        );
        assert_eq!(
            translate_windows_path("c:/Users/Test/game.exe", &winroot()).unwrap(),
            winroot().join("Users/Test/game.exe")
        );
        assert_eq!(
            translate_windows_path(r"\Windows\Fonts", &winroot()).unwrap(),
            winroot().join("Windows/Fonts")
        );
        assert_eq!(
            translate_windows_path(r"Games\Save Data\slot1.sav", &winroot()).unwrap(),
            winroot().join("Games/Save Data/slot1.sav")
        );
        assert_eq!(
            translate_windows_path(r"C:\", &winroot()).unwrap(),
            winroot()
        );
        assert_eq!(
            translate_windows_path(r"\\?\C:\Windows\explorer.exe", &winroot()).unwrap(),
            winroot().join("Windows/explorer.exe")
        );
        // Internal .. that stays inside is normalised, not refused.
        assert_eq!(
            translate_windows_path(r"C:\Windows\System32\..\SysWOW64\a.dll", &winroot()).unwrap(),
            winroot().join("Windows/SysWOW64/a.dll")
        );
        assert_eq!(
            translate_windows_path(r"C:\.\Windows\\.\System32", &winroot()).unwrap(),
            winroot().join("Windows/System32")
        );
    }

    #[test]
    fn path_expands_known_variables() {
        assert_eq!(
            translate_windows_path(r"%SystemRoot%\System32\ntdll.dll", &winroot()).unwrap(),
            winroot().join("Windows/System32/ntdll.dll")
        );
        assert_eq!(
            translate_windows_path(r"%ProgramFiles(x86)%\Game\game.exe", &winroot()).unwrap(),
            winroot().join("Program Files (x86)/Game/game.exe")
        );
        assert_eq!(
            translate_windows_path(r"%SystemDrive%\Windows", &winroot()).unwrap(),
            winroot().join("Windows")
        );
        assert_eq!(
            translate_windows_path(r"%NoSuchVar%\x", &winroot()),
            Err(PathError::UnknownVariable("NoSuchVar".to_string()))
        );
    }

    #[test]
    fn path_refuses_traversal_and_escapes() {
        for path in [
            r"C:\..\etc\passwd",
            r"C:\Windows\..\..\etc\passwd",
            r"..\..\etc\passwd",
            r"C:\Windows\System32\..\..\..\evil",
            "..",
        ] {
            assert_eq!(
                translate_windows_path(path, &winroot()),
                Err(PathError::TraversalRefused),
                "input {path:?}"
            );
        }
    }

    #[test]
    fn path_refuses_other_drives_unc_device_and_drive_relative() {
        assert_eq!(
            translate_windows_path(r"D:\Games\game.exe", &winroot()),
            Err(PathError::UnsupportedDrive('D'))
        );
        assert_eq!(
            translate_windows_path(r"\\server\share\file", &winroot()),
            Err(PathError::UncNotSupported)
        );
        assert_eq!(
            translate_windows_path(r"\\.\PhysicalDrive0", &winroot()),
            Err(PathError::DevicePathNotSupported)
        );
        assert_eq!(
            translate_windows_path(r"C:Windows\System32", &winroot()),
            Err(PathError::DriveRelative)
        );
        assert_eq!(
            translate_windows_path("  ", &winroot()),
            Err(PathError::Empty)
        );
        assert_eq!(
            translate_windows_path(r"C:\Windows", Path::new("relative/root")),
            Err(PathError::WinrootNotAbsolute)
        );
    }

    #[test]
    fn path_refuses_aliasing_components() {
        for path in [
            r"C:\Windows\CON",
            r"C:\Windows\con.txt",
            r"C:\Windows\COM1",
            r"C:\Windows\file.txt:hidden",
            r"C:\Windows\file.txt.",
            "C:\\Windows\\file.txt ",
            r"C:\Windows\bad|name",
            r"C:\Windows\what?.dll",
        ] {
            assert!(
                matches!(
                    translate_windows_path(path, &winroot()),
                    Err(PathError::InvalidComponent(_))
                ),
                "input {path:?}"
            );
        }
        // Lookalikes that are fine.
        assert!(translate_windows_path(r"C:\Windows\console.dll", &winroot()).is_ok());
        assert!(translate_windows_path(r"C:\Windows\com10.txt", &winroot()).is_ok());
    }

    // -- classifier --------------------------------------------------------

    #[test]
    fn classify_user_mode_app() {
        let result = classify_imports([
            "kernel32.dll",
            "user32.dll!CreateWindowExW",
            "d3d11.dll",
            "dxgi.dll::CreateDXGIFactory",
            "api-ms-win-crt-runtime-l1-1-0.dll",
        ]);
        assert_eq!(result.class, DriverClass::UserMode);
        assert!(!result.class.is_kernel());
        assert!(result.kernel_imports.is_empty());
        assert_eq!(result.user_imports.len(), 5);
    }

    #[test]
    fn classify_kernel_driver_and_subclasses() {
        let cases: &[(&[&str], DriverClass)] = &[
            (&["ntoskrnl.exe", "hal.dll"], DriverClass::KernelDriver),
            (&["ndis.sys", "ntoskrnl.exe"], DriverClass::NetworkDriver),
            (&["storport.sys"], DriverClass::StorageDriver),
            (&["dxgkrnl.sys"], DriverClass::GraphicsKernelDriver),
            (&["portcls.sys", "ks.sys"], DriverClass::MediaKernelDriver),
            (&["hidclass.sys"], DriverClass::InputKernelDriver),
            (&["fltmgr.sys"], DriverClass::FilesystemFilterDriver),
            (&["wdf01000.sys"], DriverClass::KernelDriver),
            // Function-name evidence alone.
            (
                &["KeWaitForSingleObject", "IoCreateDevice"],
                DriverClass::KernelDriver,
            ),
            (&["NdisRegisterProtocolDriver"], DriverClass::NetworkDriver),
            (&["StorPortInitialize"], DriverClass::StorageDriver),
            (&["DxgkInitialize"], DriverClass::GraphicsKernelDriver),
            (&["FltRegisterFilter"], DriverClass::FilesystemFilterDriver),
            (&["DriverEntry"], DriverClass::KernelDriver),
            (&["ntoskrnl.exe!ZwCreateFile"], DriverClass::KernelDriver),
        ];
        for (imports, expected) in cases {
            let result = classify_imports(imports.iter().copied());
            assert_eq!(result.class, *expected, "imports {imports:?}");
            assert!(result.class.is_kernel());
            assert!(!result.reasons.is_empty());
        }
    }

    #[test]
    fn classify_mixed_imports_kernel_wins() {
        let result = classify_imports(["user32.dll", "ntoskrnl.exe", "kernel32.dll"]);
        assert_eq!(result.class, DriverClass::KernelDriver);
        assert!(result
            .reasons
            .iter()
            .any(|r| r.contains("kernel evidence wins")));
        assert_eq!(result.user_imports.len(), 2);
    }

    #[test]
    fn classify_unknown_and_ambiguous_stay_unknown() {
        // Nt*/Rtl* exist in user ntdll: not kernel proof on their own.
        let result = classify_imports(["NtCreateFile", "RtlAllocateHeap", "mystery.dll"]);
        assert_eq!(result.class, DriverClass::Unknown);
        assert_eq!(result.unknown_imports.len(), 3);
        assert_eq!(
            classify_imports(Vec::<&str>::new()).class,
            DriverClass::Unknown
        );
        // But ntdll.dll itself is a user-mode module.
        assert_eq!(
            classify_imports(["ntdll.dll!NtCreateFile"]).class,
            DriverClass::UserMode
        );
    }

    #[test]
    fn classify_no_false_positives_on_english_names() {
        for name in ["ExitProcess", "SendMessageW", "PostMessageW", "CreateFileW"] {
            assert_eq!(classify_import_name(name), ImportKind::User, "{name}");
        }
        for name in [
            "KeBugCheckEx",
            "MmMapIoSpace",
            "ExAllocatePool2",
            "ObReferenceObject",
        ] {
            assert_eq!(classify_import_name(name), ImportKind::Kernel, "{name}");
        }
        assert_eq!(classify_import_name(""), ImportKind::Unknown);
        assert_eq!(classify_import_name("something.dll"), ImportKind::Unknown);
        // Decoration is stripped.
        assert_eq!(
            classify_import_name("_KeWaitForSingleObject@12"),
            ImportKind::Kernel
        );
    }

    #[test]
    fn classify_is_order_independent() {
        let a = classify_imports(["ndis.sys", "storport.sys", "ntoskrnl.exe"]);
        let b = classify_imports(["ntoskrnl.exe", "storport.sys", "ndis.sys"]);
        assert_eq!(a, b);
    }

    // -- pair manifest -----------------------------------------------------

    #[test]
    fn pair_exact_match_verifies() {
        let expected = sample_pair();
        assert!(validate_pair_manifest(&expected).is_empty());
        let verdict = verify_pair(&expected, &expected.clone());
        assert!(verdict.is_ok(), "{:?}", verdict.mismatches);
        // Hash case and DLL-name case do not matter; unix name case does.
        let mut observed = expected.clone();
        observed.dll_sha256 = HASH_A.to_ascii_uppercase();
        observed.dll_file = "DXGI.DLL".to_string();
        assert!(verify_pair(&expected, &observed).is_ok());
        observed.unix_file = "DXGI.so".to_string();
        assert!(!verify_pair(&expected, &observed).is_ok());
    }

    #[test]
    fn pair_reports_every_mismatch_reason() {
        let expected = sample_pair();
        let observed = PairManifest {
            name: "d3d11".to_string(),
            arch: Arch::X86,
            dll_file: "d3d11.dll".to_string(),
            unix_file: "d3d11.so".to_string(),
            dll_sha256: HASH_B.to_string(),
            unix_sha256: HASH_A.to_string(),
        };
        let verdict = verify_pair(&expected, &observed);
        assert!(!verdict.is_ok());
        assert_eq!(verdict.mismatches.len(), 6, "{:?}", verdict.mismatches);
        let rendered: Vec<String> = verdict.mismatches.iter().map(ToString::to_string).collect();
        for needle in [
            "name",
            "arch",
            "dll file",
            "unix file",
            "dll sha256",
            "unix sha256",
        ] {
            assert!(
                rendered.iter().any(|r| r.contains(needle)),
                "missing reason {needle:?} in {rendered:?}"
            );
        }
    }

    #[test]
    fn pair_malformed_hash_and_structure() {
        let expected = sample_pair();
        let mut observed = expected.clone();
        observed.dll_sha256 = "xyz".to_string();
        let verdict = verify_pair(&expected, &observed);
        assert_eq!(
            verdict.mismatches,
            vec![PairMismatch::MalformedHash {
                field: "dll_sha256",
                side: "observed"
            }]
        );

        let broken = PairManifest {
            name: "foo".to_string(),
            arch: Arch::Arm64,
            dll_file: "bar.dll".to_string(),
            unix_file: "baz.so".to_string(),
            dll_sha256: HASH_A.to_string(),
            unix_sha256: HASH_B.to_string(),
        };
        let problems = validate_pair_manifest(&broken);
        assert!(
            problems.iter().any(|p| p.contains("stem mismatch")),
            "{problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("does not match dll stem")),
            "{problems:?}"
        );
        // lib-prefixed unix stem pairs fine.
        let mut lib_pair = sample_pair();
        lib_pair.unix_file = "libdxgi.so".to_string();
        assert!(validate_pair_manifest(&lib_pair).is_empty());
        // Paths in file fields are structural problems.
        lib_pair.dll_file = "system32/dxgi.dll".to_string();
        assert!(validate_pair_manifest(&lib_pair)
            .iter()
            .any(|p| p.contains("bare file name")));
    }

    #[test]
    fn pair_manifest_text_roundtrip_and_strictness() {
        let manifest = sample_pair();
        let parsed = parse_pair_manifest(&manifest.to_canonical_string()).unwrap();
        assert_eq!(parsed, manifest);
        let aliased = parse_pair_manifest(&format!(
            "name = dxgi\narch = amd64\ndll = dxgi.dll\nso = dxgi.so\n\
             dll_sha256 = {HASH_A}\nunix_sha256 = {HASH_B}\n"
        ))
        .unwrap();
        assert_eq!(aliased.arch, Arch::X86_64);
        assert!(
            parse_pair_manifest("name = dxgi\n").is_err(),
            "missing keys"
        );
        assert!(
            parse_pair_manifest(&format!("{}\nextra = 1\n", manifest.to_canonical_string()))
                .is_err()
        );
        assert!(parse_pair_manifest(&format!(
            "{}\nname = again\n",
            manifest.to_canonical_string()
        ))
        .is_err());
        assert_eq!(Arch::parse("aarch64").unwrap(), Arch::Arm64);
        assert!(Arch::parse("sparc").is_err());
    }

    #[test]
    fn pair_set_missing_unexpected_duplicate() {
        let dxgi = sample_pair();
        let mut d3d11 = sample_pair();
        d3d11.name = "d3d11".to_string();
        d3d11.dll_file = "d3d11.dll".to_string();
        d3d11.unix_file = "d3d11.so".to_string();
        let mut stray = sample_pair();
        stray.name = "stray".to_string();
        stray.dll_file = "stray.dll".to_string();
        stray.unix_file = "stray.so".to_string();

        let report = verify_pair_set(&[dxgi.clone(), d3d11], &[dxgi.clone(), dxgi.clone(), stray]);
        assert!(!report.is_ok());
        assert_eq!(report.missing, vec!["d3d11/x86_64".to_string()]);
        assert_eq!(report.unexpected, vec!["stray/x86_64".to_string()]);
        assert_eq!(report.duplicates, vec!["dxgi/x86_64".to_string()]);
        assert!(report.verdicts["dxgi/x86_64"].is_ok());

        let clean = verify_pair_set(&[dxgi.clone()], &[dxgi]);
        assert!(clean.is_ok());
    }

    // -- SHA-256 + BYOB ----------------------------------------------------

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(sha256_hex(b""), SHA_EMPTY);
        assert_eq!(sha256_hex(b"abc"), SHA_ABC);
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Incremental feeding at awkward boundaries equals one-shot.
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let mut hasher = Sha256::new();
        for chunk in data.chunks(63) {
            hasher.update(chunk);
        }
        assert_eq!(hasher.finalize_hex(), sha256_hex(&data));
        assert!(is_valid_sha256_hex(SHA_ABC));
        assert!(!is_valid_sha256_hex("abc"));
        assert_eq!(
            normalize_sha256_hex(&SHA_ABC.to_ascii_uppercase()).unwrap(),
            SHA_ABC
        );
    }

    fn abc_descriptor() -> ByobDescriptor {
        ByobDescriptor {
            name: "user media".to_string(),
            expected_size: 3,
            sha256_hex: SHA_ABC.to_string(),
        }
    }

    #[test]
    fn byob_verifies_supplied_media() {
        let descriptor = abc_descriptor();
        assert!(validate_byob_descriptor(&descriptor).is_empty());
        assert!(verify_byob_bytes(&descriptor, b"abc").is_ok());
        assert!(verify_byob_descriptor(&descriptor, 3, &SHA_ABC.to_ascii_uppercase()).is_ok());
        assert!(verify_byob_reader(&descriptor, &b"abc"[..])
            .unwrap()
            .is_ok());
        // Streaming over data larger than one chunk.
        let big = vec![7u8; 100_000];
        let big_descriptor = ByobDescriptor {
            name: "big".to_string(),
            expected_size: big.len() as u64,
            sha256_hex: sha256_hex(&big),
        };
        assert!(verify_byob_reader(&big_descriptor, &big[..])
            .unwrap()
            .is_ok());
    }

    #[test]
    fn byob_reports_size_and_hash_mismatches() {
        let descriptor = abc_descriptor();
        let verdict = verify_byob_bytes(&descriptor, b"abcd");
        assert_eq!(verdict.mismatches.len(), 2, "{:?}", verdict.mismatches);
        assert!(matches!(
            verdict.mismatches[0],
            ByobMismatch::SizeMismatch {
                expected: 3,
                found: 4
            }
        ));
        assert!(matches!(
            verdict.mismatches[1],
            ByobMismatch::HashMismatch { .. }
        ));
        // Same size, wrong content: hash only.
        let verdict = verify_byob_bytes(&descriptor, b"xyz");
        assert_eq!(verdict.mismatches.len(), 1);
        // Malformed observed hash is a mismatch, not a pass.
        let verdict = verify_byob_descriptor(&descriptor, 3, "not-a-hash");
        assert_eq!(verdict.mismatches.len(), 1);
    }

    #[test]
    fn byob_descriptor_shape_validation() {
        let bad = ByobDescriptor {
            name: "a/b".to_string(),
            expected_size: 0,
            sha256_hex: "short".to_string(),
        };
        let problems = validate_byob_descriptor(&bad);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(matches!(problems[0], ByobMismatch::InvalidName(_)));
        assert!(problems.contains(&ByobMismatch::ZeroExpectedSize));
        assert!(problems.contains(&ByobMismatch::MalformedHash));
    }

    #[test]
    fn byob_descriptor_text_and_no_embedded_assets() {
        let descriptor = abc_descriptor();
        let parsed = parse_byob_descriptor(&descriptor.to_canonical_string()).unwrap();
        assert_eq!(parsed, descriptor);
        for payload_key in ["data", "content", "base64", "asset", "blob", "embedded"] {
            let text =
                format!("name = x\nsize = 3\nsha256 = {SHA_ABC}\n{payload_key} = aGVsbG8=\n");
            let err = parse_byob_descriptor(&text).unwrap_err();
            assert!(
                err.message.contains("bring-your-own"),
                "{payload_key}: {err}"
            );
        }
        assert!(
            parse_byob_descriptor("name = x\nsize = 3\n").is_err(),
            "missing sha256"
        );
        assert!(
            parse_byob_descriptor(&format!("name = x\nsize = 3MB\nsha256 = {SHA_ABC}\n")).is_err()
        );
        assert!(parse_byob_descriptor(&format!(
            "name = x\nsize = 3\nsize = 3\nsha256 = {SHA_ABC}\n"
        ))
        .is_err());
    }

    // -- 5-cycle stability --------------------------------------------------

    #[test]
    fn five_cycle_stability_across_all_subsystems() {
        let config_text = "app = game-one\nsync = fsync\ndxvk = on@2.3.1\n\
                           vkd3d = on\nenv.DXVK_HUD = fps\n";
        let descriptor = abc_descriptor();
        let pair = sample_pair();
        let mut first: Option<(
            CompatConfig,
            PathBuf,
            Classification,
            PairVerdict,
            ByobVerdict,
        )> = None;
        for cycle in 0..5 {
            let cfg = parse_compat_config(config_text).unwrap();
            // Serialise/parse roundtrip is a fixed point every cycle.
            let roundtripped = parse_compat_config(&cfg.to_canonical_string()).unwrap();
            assert_eq!(cfg, roundtripped, "cycle {cycle}");
            let path =
                translate_windows_path(r"%SystemRoot%\System32\dxgi.dll", &winroot()).unwrap();
            let classification = classify_imports(["kernel32.dll", "dxgi.dll", "d3d11.dll"]);
            let pair_verdict = verify_pair(&pair, &pair.clone());
            let byob_verdict = verify_byob_bytes(&descriptor, b"abc");
            assert!(
                pair_verdict.is_ok() && byob_verdict.is_ok(),
                "cycle {cycle}"
            );
            let snapshot = (cfg, path, classification, pair_verdict, byob_verdict);
            match &first {
                None => first = Some(snapshot),
                Some(expected) => assert_eq!(&snapshot, expected, "cycle {cycle} drifted"),
            }
        }
    }

    #[test]
    fn five_cycle_traversal_refused_every_time() {
        for _ in 0..5 {
            assert_eq!(
                translate_windows_path(r"C:\Windows\..\..\..\etc\passwd", &winroot()),
                Err(PathError::TraversalRefused)
            );
            assert_eq!(
                classify_imports(["ntoskrnl.exe"]).class,
                DriverClass::KernelDriver
            );
        }
    }
}
