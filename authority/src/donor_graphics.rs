//! Graphics-path policy for RustyTree: translation-layer selection, a
//! Vulkan version floor, and shader-cache keys. Original Rust, `std`-only,
//! no I/O. Patterns adapted, no code/text/tables copied: DXVK (zlib) /
//! vkd3d-proton (LGPL-2.1-or-later) — D3D8-11 and D3D12 served by two
//! independently versioned Vulkan layers, each with its own floor (floors
//! below are RustyTree policy, not upstream tables); Proton (BSD-3-Clause)
//! — per-application override over an automatic default; Mesa/Vulkan-loader
//! practice — a cache entry is valid only for the exact device, driver,
//! layer version, and compile inputs that produced it.
//! Invariants: no silent downgrade across API families (D3D12 never falls
//! back to DXVK/WineD3D; an incompatible forced layer is an error); WineD3D
//! fallback only when allowed and always warned; cache keys use fixed
//! FNV-1a over length-prefixed canonical encoding, never `DefaultHasher`.
use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;

/// A Vulkan API version, ordered lexicographically as Vulkan compares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VulkanVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl VulkanVersion {
    pub const V1_0: Self = Self::new(1, 0, 0);
    pub const V1_1: Self = Self::new(1, 1, 0);
    pub const V1_2: Self = Self::new(1, 2, 0);
    pub const V1_3: Self = Self::new(1, 3, 0);
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self { major, minor, patch }
    }

    /// Parse `"1.3"` or `"1.3.275"`; rejects signs, empty or extra
    /// components, and values outside the packed encoding's field widths.
    pub fn parse(text: &str) -> Result<Self, GraphicsError> {
        let bad = || GraphicsError::BadVersion(text.to_string());
        let mut parts = text.trim().split('.');
        let mut next = |required: bool| match parts.next() {
            None if !required => Ok(0),
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                p.parse::<u16>().map_err(|_| bad())
            }
            _ => Err(bad()),
        };
        let v = Self::new(next(true)?, next(true)?, next(false)?);
        if parts.next().is_some() || v.major > 0x7f || v.minor > 0x3ff || v.patch > 0xfff {
            return Err(bad());
        }
        Ok(v)
    }

    /// Packed form (`VK_MAKE_API_VERSION`, variant 0): major 7 bits at
    /// shift 22, minor 10 bits at shift 12, patch 12 bits.
    pub const fn to_packed(self) -> u32 {
        ((self.major as u32) << 22) | ((self.minor as u32) << 12) | self.patch as u32
    }

    pub const fn from_packed(packed: u32) -> Self {
        Self::new(
            ((packed >> 22) & 0x7f) as u16,
            ((packed >> 12) & 0x3ff) as u16,
            (packed & 0xfff) as u16,
        )
    }

    /// At or above `floor`, patch included: 1.3.0 misses a 1.3.1 floor.
    pub const fn meets(self, floor: Self) -> bool {
        self.major > floor.major
            || (self.major == floor.major
                && (self.minor > floor.minor
                    || (self.minor == floor.minor && self.patch >= floor.patch)))
    }
}

impl fmt::Display for VulkanVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The graphics API a program was built against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GraphicsApi {
    D3d8, D3d9, D3d10, D3d11, D3d12, Vulkan, OpenGl,
}

impl GraphicsApi {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::D3d8 => "d3d8", Self::D3d9 => "d3d9", Self::D3d10 => "d3d10",
            Self::D3d11 => "d3d11", Self::D3d12 => "d3d12",
            Self::Vulkan => "vulkan", Self::OpenGl => "opengl",
        }
    }

    /// The Direct3D family DXVK (and WineD3D) serves: 8 through 11.
    pub const fn is_dxvk_family(self) -> bool {
        matches!(self, Self::D3d8 | Self::D3d9 | Self::D3d10 | Self::D3d11)
    }
}

/// Classify by an imported graphics DLL. `dxgi.dll` alone is ambiguous
/// (it fronts both D3D11 and D3D12), so it returns `None`.
pub fn classify_graphics_dll(name: &str) -> Option<GraphicsApi> {
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name).to_ascii_lowercase();
    Some(match base.as_str() {
        "d3d8.dll" => GraphicsApi::D3d8,
        "d3d9.dll" => GraphicsApi::D3d9,
        "d3d10.dll" | "d3d10_1.dll" => GraphicsApi::D3d10,
        "d3d11.dll" => GraphicsApi::D3d11,
        "d3d12.dll" => GraphicsApi::D3d12,
        "vulkan-1.dll" => GraphicsApi::Vulkan,
        "opengl32.dll" => GraphicsApi::OpenGl,
        _ => return None,
    })
}

/// Chosen layer. `DxvkLegacy` (Vulkan 1.1/1.2 branch) is distinct: its
/// feature set and shader cache differ from the modern branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TranslationLayer {
    DxvkModern, DxvkLegacy, Vkd3dProton, WineD3d, Native,
}

impl TranslationLayer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DxvkModern => "dxvk", Self::DxvkLegacy => "dxvk-legacy",
            Self::Vkd3dProton => "vkd3d-proton", Self::WineD3d => "wined3d",
            Self::Native => "native",
        }
    }

    /// Whether this layer can serve `api` at all, ignoring device caps.
    pub const fn can_serve(self, api: GraphicsApi) -> bool {
        match self {
            Self::DxvkModern | Self::DxvkLegacy | Self::WineD3d => api.is_dxvk_family(),
            Self::Vkd3dProton => matches!(api, GraphicsApi::D3d12),
            Self::Native => matches!(api, GraphicsApi::Vulkan | GraphicsApi::OpenGl),
        }
    }
}

/// RustyTree's Vulkan floor for a layer; `None` if it does not use Vulkan.
pub const fn vulkan_floor_for(layer: TranslationLayer, api: GraphicsApi) -> Option<VulkanVersion> {
    use TranslationLayer::*;
    match layer {
        DxvkModern | Vkd3dProton => Some(VulkanVersion::V1_3),
        DxvkLegacy => Some(VulkanVersion::V1_1),
        WineD3d => None,
        Native => match api {
            GraphicsApi::Vulkan => Some(VulkanVersion::V1_0),
            _ => None,
        },
    }
}

/// Extensions required before selecting a Vulkan layer; ray tracing adds
/// its two on top of the vkd3d-proton base set.
pub fn required_extensions(layer: TranslationLayer, wants_ray_tracing: bool) -> Vec<&'static str> {
    use TranslationLayer::*;
    let mut exts = match layer {
        DxvkModern => vec!["VK_KHR_swapchain", "VK_KHR_dynamic_rendering"],
        DxvkLegacy => vec!["VK_KHR_swapchain"],
        Vkd3dProton => vec!["VK_KHR_swapchain", "VK_EXT_descriptor_indexing",
            "VK_KHR_timeline_semaphore"],
        WineD3d | Native => Vec::new(),
    };
    if wants_ray_tracing && layer == Vkd3dProton {
        exts.extend(["VK_KHR_acceleration_structure", "VK_KHR_ray_tracing_pipeline"]);
    }
    exts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Discrete, Integrated, Software, Other,
}

/// Host device facts as probed by the caller; this module never probes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCaps {
    pub vulkan: VulkanVersion,
    pub vendor_id: u32, pub device_id: u32, pub driver_version: u32,
    pub kind: DeviceKind,
    pub extensions: BTreeSet<String>,
    pub descriptor_indexing: bool, pub timeline_semaphore: bool, pub geometry_shader: bool,
}

/// Per-application override. `Auto` lets policy decide; `Force*` pins a
/// layer and fails rather than substituting another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverridePolicy {
    Auto, ForceDxvk, ForceVkd3d, ForceWineD3d, DisableTranslation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphicsRequest {
    pub api: GraphicsApi,
    pub override_policy: OverridePolicy,
    /// Permit WineD3D when no Vulkan layer can serve the program.
    /// Never permits a WineD3D substitution for Direct3D 12.
    pub allow_wined3d_fallback: bool,
    /// Permit a software Vulkan device (e.g. llvmpipe).
    pub allow_software: bool,
    pub wants_ray_tracing: bool,
}

impl GraphicsRequest {
    pub const fn auto(api: GraphicsApi) -> Self {
        Self { api, override_policy: OverridePolicy::Auto, allow_wined3d_fallback: true,
            allow_software: false, wants_ray_tracing: false }
    }
}

/// Non-fatal facts the caller should surface (log / HUD), not swallow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphicsWarning {
    LegacyDxvkBranch, FellBackToWineD3d, ForcedByOverride,
    SoftwareRenderer, IntegratedGpuForD3d12, MissingGeometryShader,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsDecision {
    pub layer: TranslationLayer,
    /// The floor the chosen layer was checked against, if it uses Vulkan.
    pub vulkan_floor: Option<VulkanVersion>,
    pub warnings: Vec<GraphicsWarning>,
    /// Layers to try next if this one fails at runtime, in order.
    /// Empty for D3D12 and native: there is no honest next layer.
    pub fallback_chain: Vec<TranslationLayer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphicsError {
    BadVersion(String),
    VulkanTooOld { layer: TranslationLayer, have: VulkanVersion, floor: VulkanVersion },
    MissingExtensions { layer: TranslationLayer, missing: Vec<String> },
    MissingFeature { layer: TranslationLayer, feature: &'static str },
    IncompatibleOverride { layer: TranslationLayer, api: GraphicsApi },
    SoftwareRendererDenied,
    InvalidCacheInput(&'static str),
    ConflictingDefine(String),
}

impl fmt::Display for GraphicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use GraphicsError::*;
        match self {
            BadVersion(t) => write!(f, "bad version string: {t:?}"),
            VulkanTooOld { layer, have, floor } => {
                write!(f, "{} needs Vulkan {floor}, device offers {have}", layer.as_str())
            }
            MissingExtensions { layer, missing } => {
                write!(f, "{} missing extensions: {}", layer.as_str(), missing.join(", "))
            }
            MissingFeature { layer, feature } => {
                write!(f, "{} needs feature {feature}", layer.as_str())
            }
            IncompatibleOverride { layer, api } => {
                write!(f, "{} cannot serve {}", layer.as_str(), api.as_str())
            }
            SoftwareRendererDenied => write!(f, "software renderer not allowed"),
            InvalidCacheInput(why) => write!(f, "invalid shader cache input: {why}"),
            ConflictingDefine(key) => write!(f, "shader define {key} given conflicting values"),
        }
    }
}

impl std::error::Error for GraphicsError {}
fn check_layer(
    layer: TranslationLayer,
    request: &GraphicsRequest,
    caps: &DeviceCaps,
) -> Result<(), GraphicsError> {
    if let Some(floor) = vulkan_floor_for(layer, request.api) {
        if !caps.vulkan.meets(floor) {
            return Err(GraphicsError::VulkanTooOld { layer, have: caps.vulkan, floor });
        }
    }
    let missing: Vec<String> = required_extensions(layer, request.wants_ray_tracing)
        .into_iter()
        .filter(|ext| !caps.extensions.contains(*ext))
        .map(str::to_string)
        .collect();
    if !missing.is_empty() {
        return Err(GraphicsError::MissingExtensions { layer, missing });
    }
    if layer == TranslationLayer::Vkd3dProton {
        for (present, feature) in [
            (caps.descriptor_indexing, "descriptor_indexing"),
            (caps.timeline_semaphore, "timeline_semaphore"),
        ] {
            if !present {
                return Err(GraphicsError::MissingFeature { layer, feature });
            }
        }
    }
    Ok(())
}

fn decide(
    layer: TranslationLayer,
    request: &GraphicsRequest,
    caps: &DeviceCaps,
    mut warnings: Vec<GraphicsWarning>,
) -> GraphicsDecision {
    use GraphicsWarning::*;
    use TranslationLayer::*;
    if caps.kind == DeviceKind::Software {
        warnings.push(SoftwareRenderer);
    }
    if layer == Vkd3dProton && caps.kind == DeviceKind::Integrated {
        warnings.push(IntegratedGpuForD3d12);
    }
    if matches!(request.api, GraphicsApi::D3d10 | GraphicsApi::D3d11)
        && layer != Native
        && !caps.geometry_shader
    {
        warnings.push(MissingGeometryShader);
    }
    let fallback_chain = match layer {
        DxvkModern => vec![DxvkLegacy, WineD3d],
        DxvkLegacy => vec![WineD3d],
        _ => Vec::new(),
    };
    GraphicsDecision { layer, vulkan_floor: vulkan_floor_for(layer, request.api), warnings, fallback_chain }
}

/// Pick the graphics layer for a program on a device.
pub fn select_layer(
    request: &GraphicsRequest,
    caps: &DeviceCaps,
) -> Result<GraphicsDecision, GraphicsError> {
    use GraphicsWarning::*;
    use OverridePolicy::*;
    use TranslationLayer::*;
    if caps.kind == DeviceKind::Software
        && !request.allow_software
        && request.api != GraphicsApi::OpenGl
    {
        return Err(GraphicsError::SoftwareRendererDenied);
    }
    let forced = vec![ForcedByOverride];
    match request.override_policy {
        ForceDxvk => {
            if !request.api.is_dxvk_family() {
                return Err(GraphicsError::IncompatibleOverride { layer: DxvkModern, api: request.api });
            }
            // Forcing DXVK still respects the floor: modern if the device
            // qualifies, legacy if it only meets the lower floor.
            match check_layer(DxvkModern, request, caps) {
                Ok(()) => Ok(decide(DxvkModern, request, caps, forced)),
                Err(modern_err) => {
                    check_layer(DxvkLegacy, request, caps).map_err(|_| modern_err)?;
                    let mut warnings = forced;
                    warnings.push(LegacyDxvkBranch);
                    Ok(decide(DxvkLegacy, request, caps, warnings))
                }
            }
        }
        ForceVkd3d => {
            if request.api != GraphicsApi::D3d12 {
                return Err(GraphicsError::IncompatibleOverride { layer: Vkd3dProton, api: request.api });
            }
            check_layer(Vkd3dProton, request, caps)?;
            Ok(decide(Vkd3dProton, request, caps, forced))
        }
        ForceWineD3d | DisableTranslation => {
            if WineD3d.can_serve(request.api) {
                Ok(decide(WineD3d, request, caps, forced))
            } else if Native.can_serve(request.api) && request.override_policy == DisableTranslation {
                // Nothing to disable for a native API; that is just native.
                Ok(decide(Native, request, caps, forced))
            } else {
                Err(GraphicsError::IncompatibleOverride { layer: WineD3d, api: request.api })
            }
        }
        Auto => select_auto(request, caps),
    }
}

fn select_auto(request: &GraphicsRequest, caps: &DeviceCaps) -> Result<GraphicsDecision, GraphicsError> {
    use GraphicsWarning::*;
    use TranslationLayer::*;
    match request.api {
        GraphicsApi::Vulkan | GraphicsApi::OpenGl => {
            check_layer(Native, request, caps)?;
            Ok(decide(Native, request, caps, Vec::new()))
        }
        GraphicsApi::D3d12 => {
            // No fallback: WineD3D cannot serve D3D12, so the real error
            // (floor / extension / feature) is what the caller must see.
            check_layer(Vkd3dProton, request, caps)?;
            Ok(decide(Vkd3dProton, request, caps, Vec::new()))
        }
        api if api.is_dxvk_family() => {
            if check_layer(DxvkModern, request, caps).is_ok() {
                return Ok(decide(DxvkModern, request, caps, Vec::new()));
            }
            match check_layer(DxvkLegacy, request, caps) {
                Ok(()) => Ok(decide(DxvkLegacy, request, caps, vec![LegacyDxvkBranch])),
                Err(legacy_err) if request.allow_wined3d_fallback => {
                    let _ = legacy_err;
                    Ok(decide(WineD3d, request, caps, vec![FellBackToWineD3d]))
                }
                Err(legacy_err) => Err(legacy_err),
            }
        }
        _ => unreachable!("all GraphicsApi variants covered above"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShaderStage {
    Vertex, Pixel, Geometry, Hull, Domain, Compute,
}

impl ShaderStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vertex => "vs", Self::Pixel => "ps", Self::Geometry => "gs",
            Self::Hull => "hs", Self::Domain => "ds", Self::Compute => "cs",
        }
    }
}

/// Everything a compiled shader depends on. Any field change changes the
/// key, except Vulkan *patch* level and define/flag order or duplication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderCacheInputs {
    /// Stable per-application id, e.g. `"game-one"` (see [`validate_app_id`]).
    pub app_id: String,
    pub layer: TranslationLayer,
    /// Layer release, e.g. `"2.3.1"`. A layer upgrade invalidates entries.
    pub layer_version: String,
    pub api: GraphicsApi, pub stage: ShaderStage,
    pub entry_point: String,
    pub bytecode: Vec<u8>,
    pub defines: Vec<(String, String)>,
    pub flags: Vec<String>,
    pub vulkan: VulkanVersion,
    pub vendor_id: u32, pub device_id: u32, pub driver_version: u32,
    /// MSAA sample count the pipeline was compiled for (1, 2, 4, 8, ...).
    pub sample_count: u32,
    /// Primary colour target format, e.g. `"R8G8B8A8_UNORM"`.
    pub color_format: String,
}

/// A computed cache key. `digest` is FNV-1a-64 over the canonical encoding
/// of the inputs; a cache discriminator, not a security hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShaderCacheKey {
    pub app_id: String, pub layer: TranslationLayer, pub stage: ShaderStage, pub digest: u64,
}

impl ShaderCacheKey {
    pub fn hex(&self) -> String {
        format!("{:016x}", self.digest)
    }

    pub fn file_name(&self) -> String {
        format!("{}-{}-{}-{}.cache", self.app_id, self.layer.as_str(), self.stage.as_str(), self.hex())
    }

    /// Sharded relative path `<app>/<first two hex chars>/<file>`, so no
    /// single directory accumulates every entry for an application.
    pub fn relative_path(&self) -> PathBuf {
        PathBuf::from(&self.app_id).join(&self.hex()[..2]).join(self.file_name())
    }
}

/// App ids become directory names: 1-64 chars of `[a-z0-9-_]`, starting
/// alphanumeric; refuses `.`/`..`/separators/case-colliding variants.
pub fn validate_app_id(app_id: &str) -> Result<(), GraphicsError> {
    let ok = !app_id.is_empty()
        && app_id.len() <= 64
        && app_id.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && app_id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if ok { Ok(()) } else { Err(GraphicsError::InvalidCacheInput("app_id")) }
}

fn validate_layer_version(version: &str) -> Result<(), GraphicsError> {
    let v = version.trim();
    let ok = !v.is_empty()
        && v.len() <= 32
        && v.bytes().next().is_some_and(|b| b.is_ascii_digit())
        && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !v.ends_with('.')
        && !v.contains("..");
    if ok { Ok(()) } else { Err(GraphicsError::InvalidCacheInput("layer_version")) }
}

/// FNV-1a 64 over length-prefixed fields; the prefixes make the encoding
/// unambiguous, so `("ab", "c")` and `("a", "bc")` hash differently.
struct CanonicalHasher(u64);
impl CanonicalHasher {
    fn field(&mut self, tag: &str, bytes: &[u8]) {
        for &b in tag.as_bytes().iter().chain(&(bytes.len() as u64).to_le_bytes()).chain(bytes) {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn text(&mut self, tag: &str, value: &str) {
        self.field(tag, value.as_bytes());
    }

    fn u32(&mut self, tag: &str, value: u32) {
        self.field(tag, &value.to_le_bytes());
    }
}

/// Defines normalised: keys trimmed/upper-cased, values trimmed, sorted,
/// exact duplicates dropped; one key with two values is an error.
fn normalized_defines(defines: &[(String, String)]) -> Result<Vec<(String, String)>, GraphicsError> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in defines {
        let key = key.trim().to_ascii_uppercase();
        if key.is_empty() || key.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(GraphicsError::InvalidCacheInput("define key"));
        }
        let value = value.trim().to_string();
        match out.iter().find(|(k, _)| *k == key) {
            Some((_, existing)) if *existing != value => {
                return Err(GraphicsError::ConflictingDefine(key))
            }
            Some(_) => {}
            None => out.push((key, value)),
        }
    }
    out.sort();
    Ok(out)
}

fn normalized_flags(flags: &[String]) -> Result<Vec<String>, GraphicsError> {
    let mut set = BTreeSet::new();
    for flag in flags {
        let flag = flag.trim().to_ascii_lowercase();
        if flag.is_empty() || flag.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(GraphicsError::InvalidCacheInput("flag"));
        }
        set.insert(flag);
    }
    Ok(set.into_iter().collect())
}

/// Compute the shader cache key for a set of inputs.
pub fn shader_cache_key(inputs: &ShaderCacheInputs) -> Result<ShaderCacheKey, GraphicsError> {
    validate_app_id(&inputs.app_id)?;
    validate_layer_version(&inputs.layer_version)?;
    if inputs.bytecode.is_empty() {
        return Err(GraphicsError::InvalidCacheInput("empty bytecode"));
    }
    let entry = inputs.entry_point.trim();
    if entry.is_empty() || entry.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) {
        return Err(GraphicsError::InvalidCacheInput("entry_point"));
    }
    if inputs.sample_count == 0 || inputs.sample_count > 64 || !inputs.sample_count.is_power_of_two() {
        return Err(GraphicsError::InvalidCacheInput("sample_count"));
    }
    let color_format = inputs.color_format.trim().to_ascii_uppercase();
    if color_format.is_empty() {
        return Err(GraphicsError::InvalidCacheInput("color_format"));
    }
    let mut h = CanonicalHasher(0xcbf2_9ce4_8422_2325);
    h.text("domain", "rustytree-shader-cache-v1");
    h.text("app", &inputs.app_id);
    h.text("layer", inputs.layer.as_str());
    h.text("layer_version", inputs.layer_version.trim());
    h.text("api", inputs.api.as_str());
    h.text("stage", inputs.stage.as_str());
    h.text("entry", entry);
    h.field("bytecode", &inputs.bytecode);
    for (key, value) in normalized_defines(&inputs.defines)? {
        h.text("define_key", &key);
        h.text("define_value", &value);
    }
    for flag in normalized_flags(&inputs.flags)? {
        h.text("flag", &flag);
    }
    // Major/minor only: a Vulkan patch bump must not invalidate the whole
    // cache. Driver version is hashed below, so real driver changes miss.
    h.u32("vulkan_major", u32::from(inputs.vulkan.major));
    h.u32("vulkan_minor", u32::from(inputs.vulkan.minor));
    h.u32("vendor_id", inputs.vendor_id);
    h.u32("device_id", inputs.device_id);
    h.u32("driver_version", inputs.driver_version);
    h.u32("sample_count", inputs.sample_count);
    h.text("color_format", &color_format);
    Ok(ShaderCacheKey { app_id: inputs.app_id.clone(), layer: inputs.layer,
        stage: inputs.stage, digest: h.0 })
}

#[cfg(test)]
mod tests {
    use super::GraphicsApi::*;
    use super::GraphicsWarning::*;
    use super::OverridePolicy::*;
    use super::TranslationLayer::*;
    use super::*;
    fn caps(vulkan: VulkanVersion) -> DeviceCaps {
        DeviceCaps {
            vulkan, vendor_id: 0x10de, device_id: 0x2504, driver_version: 0x0002_0000,
            kind: DeviceKind::Discrete,
            extensions: ["VK_KHR_swapchain", "VK_KHR_dynamic_rendering",
                "VK_EXT_descriptor_indexing", "VK_KHR_timeline_semaphore",
                "VK_KHR_acceleration_structure", "VK_KHR_ray_tracing_pipeline"]
                .iter().map(|s| s.to_string()).collect(),
            descriptor_indexing: true, timeline_semaphore: true, geometry_shader: true,
        }
    }

    fn inputs() -> ShaderCacheInputs {
        ShaderCacheInputs {
            app_id: "game-one".into(), layer: DxvkModern, layer_version: "2.3.1".into(),
            api: D3d11, stage: ShaderStage::Pixel, entry_point: "main".into(),
            bytecode: vec![0x44, 0x58, 0x42, 0x43, 1, 2, 3, 4],
            defines: vec![("QUALITY".into(), "2".into())],
            flags: vec!["-O2".into()],
            vulkan: VulkanVersion::new(1, 3, 275), vendor_id: 0x10de, device_id: 0x2504,
            driver_version: 0x0002_0000, sample_count: 4,
            color_format: "R8G8B8A8_UNORM".into(),
        }
    }

    fn auto(api: GraphicsApi, vulkan: VulkanVersion) -> Result<GraphicsDecision, GraphicsError> {
        select_layer(&GraphicsRequest::auto(api), &caps(vulkan))
    }

    #[test]
    fn version_parse_pack_floor_and_dll_classification() {
        assert_eq!(VulkanVersion::parse("1.3").unwrap(), VulkanVersion::V1_3);
        assert_eq!(VulkanVersion::parse(" 1.3.275 ").unwrap(), VulkanVersion::new(1, 3, 275));
        for bad in ["", "1", "1.3.4.5", "1.x", "-1.3", "1..3", "128.0", "1.1024"] {
            assert!(VulkanVersion::parse(bad).is_err(), "{bad:?}");
        }
        let v = VulkanVersion::new(1, 3, 275);
        assert_eq!(VulkanVersion::from_packed(v.to_packed()), v);
        assert_eq!(VulkanVersion::V1_3.to_packed(), (1 << 22) | (3 << 12));
        assert!(VulkanVersion::V1_3.meets(VulkanVersion::V1_3));
        assert!(!VulkanVersion::new(1, 2, 999).meets(VulkanVersion::V1_3));
        assert!(!VulkanVersion::V1_3.meets(VulkanVersion::new(1, 3, 1)));
        assert_eq!(v.to_string(), "1.3.275");
        assert_eq!(classify_graphics_dll(r"C:\game\D3D12.DLL"), Some(D3d12));
        assert_eq!(classify_graphics_dll("d3d10_1.dll"), Some(D3d10));
        assert_eq!(classify_graphics_dll("vulkan-1.dll"), Some(Vulkan));
        assert_eq!(classify_graphics_dll("dxgi.dll"), None, "ambiguous alone");
        assert_eq!(classify_graphics_dll("kernel32.dll"), None);
    }

    #[test]
    fn auto_selects_modern_dxvk_and_vkd3d() {
        for api in [D3d8, D3d9, D3d10, D3d11] {
            let d = auto(api, VulkanVersion::new(1, 3, 275)).unwrap();
            assert_eq!(d.layer, DxvkModern, "{api:?}");
            assert_eq!(d.vulkan_floor, Some(VulkanVersion::V1_3));
            assert!(d.warnings.is_empty());
            assert_eq!(d.fallback_chain, vec![DxvkLegacy, WineD3d]);
        }
        let d = auto(D3d12, VulkanVersion::V1_3).unwrap();
        assert_eq!(d.layer, Vkd3dProton);
        assert!(d.fallback_chain.is_empty(), "no silent D3D12 downgrade");
        assert_eq!(vulkan_floor_for(DxvkLegacy, D3d9), Some(VulkanVersion::V1_1));
        assert_eq!(vulkan_floor_for(WineD3d, D3d11), None);
        assert_eq!(vulkan_floor_for(Native, OpenGl), None);
        let d = auto(Vulkan, VulkanVersion::V1_0).unwrap();
        assert_eq!((d.layer, d.vulkan_floor), (Native, Some(VulkanVersion::V1_0)));
    }

    #[test]
    fn auto_legacy_then_wined3d_as_vulkan_drops() {
        let d = auto(D3d11, VulkanVersion::V1_2).unwrap();
        assert_eq!((d.layer, d.warnings), (DxvkLegacy, vec![LegacyDxvkBranch]));
        let d = auto(D3d11, VulkanVersion::V1_0).unwrap();
        assert_eq!((d.layer, d.vulkan_floor), (WineD3d, None));
        assert_eq!(d.warnings, vec![FellBackToWineD3d]);
        let strict = GraphicsRequest { allow_wined3d_fallback: false, ..GraphicsRequest::auto(D3d11) };
        assert_eq!(
            select_layer(&strict, &caps(VulkanVersion::V1_0)),
            Err(GraphicsError::VulkanTooOld {
                layer: DxvkLegacy,
                have: VulkanVersion::V1_0,
                floor: VulkanVersion::V1_1,
            })
        );
        // Missing swapchain sinks both DXVK branches, then WineD3D if allowed.
        let mut device = caps(VulkanVersion::V1_3);
        device.extensions.remove("VK_KHR_swapchain");
        let d = select_layer(&GraphicsRequest::auto(D3d11), &device).unwrap();
        assert_eq!(d.layer, WineD3d);
    }

    #[test]
    fn d3d12_never_falls_back() {
        // Below floor: the floor error surfaces even with fallback allowed.
        assert!(matches!(
            auto(D3d12, VulkanVersion::V1_2),
            Err(GraphicsError::VulkanTooOld { layer: Vkd3dProton, .. })
        ));
        let mut no_indexing = caps(VulkanVersion::V1_3);
        no_indexing.descriptor_indexing = false;
        assert_eq!(
            select_layer(&GraphicsRequest::auto(D3d12), &no_indexing),
            Err(GraphicsError::MissingFeature { layer: Vkd3dProton, feature: "descriptor_indexing" })
        );
        let mut no_swapchain = caps(VulkanVersion::V1_3);
        no_swapchain.extensions.remove("VK_KHR_swapchain");
        assert!(matches!(
            select_layer(&GraphicsRequest::auto(D3d12), &no_swapchain),
            Err(GraphicsError::MissingExtensions { missing, .. }) if missing == ["VK_KHR_swapchain"]
        ));
    }

    #[test]
    fn ray_tracing_requires_its_extensions() {
        let mut req = GraphicsRequest::auto(D3d12);
        req.wants_ray_tracing = true;
        assert!(select_layer(&req, &caps(VulkanVersion::V1_3)).is_ok());
        let mut device = caps(VulkanVersion::V1_3);
        device.extensions.remove("VK_KHR_ray_tracing_pipeline");
        assert!(matches!(
            select_layer(&req, &device),
            Err(GraphicsError::MissingExtensions { missing, .. })
                if missing == ["VK_KHR_ray_tracing_pipeline"]
        ));
        req.wants_ray_tracing = false;
        assert!(select_layer(&req, &device).is_ok(), "same device fine without RT");
    }

    #[test]
    fn overrides_pin_or_refuse() {
        let device = caps(VulkanVersion::V1_3);
        let mut req = GraphicsRequest::auto(D3d11);
        for (api, policy) in [(D3d11, ForceVkd3d), (D3d12, ForceDxvk), (D3d12, DisableTranslation)] {
            req.api = api;
            req.override_policy = policy;
            assert!(
                matches!(select_layer(&req, &device), Err(GraphicsError::IncompatibleOverride { .. })),
                "{api:?} {policy:?}"
            );
        }
        req.api = D3d11;
        req.override_policy = ForceWineD3d;
        let d = select_layer(&req, &device).unwrap();
        assert_eq!((d.layer, d.warnings), (WineD3d, vec![ForcedByOverride]));
        // Forced DXVK on a 1.2 device takes the legacy branch, not an error.
        req.override_policy = ForceDxvk;
        let d = select_layer(&req, &caps(VulkanVersion::V1_2)).unwrap();
        assert_eq!(d.layer, DxvkLegacy);
        assert!(d.warnings.contains(&LegacyDxvkBranch));
        assert!(d.warnings.contains(&ForcedByOverride));
        // Disabling translation for a native API is just native.
        req.api = Vulkan;
        req.override_policy = DisableTranslation;
        assert_eq!(select_layer(&req, &device).unwrap().layer, Native);
    }

    #[test]
    fn software_and_warning_policy() {
        let mut software = caps(VulkanVersion::V1_3);
        software.kind = DeviceKind::Software;
        assert_eq!(
            select_layer(&GraphicsRequest::auto(D3d11), &software),
            Err(GraphicsError::SoftwareRendererDenied)
        );
        let mut req = GraphicsRequest::auto(D3d11);
        req.allow_software = true;
        let d = select_layer(&req, &software).unwrap();
        assert!(d.warnings.contains(&SoftwareRenderer));
        let mut device = caps(VulkanVersion::V1_3);
        device.kind = DeviceKind::Integrated;
        let d = select_layer(&GraphicsRequest::auto(D3d12), &device).unwrap();
        assert!(d.warnings.contains(&IntegratedGpuForD3d12));
        device.geometry_shader = false;
        let d = select_layer(&GraphicsRequest::auto(D3d11), &device).unwrap();
        assert!(d.warnings.contains(&MissingGeometryShader));
        let d = select_layer(&GraphicsRequest::auto(D3d9), &device).unwrap();
        assert!(!d.warnings.contains(&MissingGeometryShader), "D3D9 predates GS");
    }

    #[test]
    fn cache_key_is_stable_and_shaped() {
        let key = shader_cache_key(&inputs()).unwrap();
        assert_eq!(key, shader_cache_key(&inputs()).unwrap());
        assert_eq!(key.hex().len(), 16);
        assert!(key.hex().bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(key.file_name(), format!("game-one-dxvk-ps-{}.cache", key.hex()));
        let path = key.relative_path();
        assert_eq!(path.components().count(), 3);
        assert!(path.starts_with("game-one"));
        assert!(validate_app_id("../escape").is_err());
    }

    #[test]
    fn cache_key_changes_with_every_real_input() {
        let base = shader_cache_key(&inputs()).unwrap().digest;
        let mutations: Vec<fn(&mut ShaderCacheInputs)> = vec![
            |i| i.app_id = "game-two".into(), |i| i.layer = DxvkLegacy,
            |i| i.layer_version = "2.3.2".into(), |i| i.api = D3d10,
            |i| i.stage = ShaderStage::Vertex, |i| i.entry_point = "main2".into(),
            |i| i.bytecode = vec![9, 9, 9],
            |i| i.defines = vec![("QUALITY".into(), "3".into())],
            |i| i.flags = vec!["-O3".into()],
            |i| i.vulkan = VulkanVersion::V1_2,
            |i| i.vendor_id = 0x1002, |i| i.device_id = 0x9999,
            |i| i.driver_version = 0x0003_0000,
            |i| i.sample_count = 8, |i| i.color_format = "B8G8R8A8_UNORM".into(),
        ];
        for mutate in mutations {
            let mut variant = inputs();
            mutate(&mut variant);
            assert_ne!(shader_cache_key(&variant).unwrap().digest, base);
        }
    }

    #[test]
    fn cache_key_ignores_order_patch_and_case_noise() {
        let base = shader_cache_key(&inputs()).unwrap();
        let mut patched = inputs();
        patched.vulkan = VulkanVersion::new(1, 3, 999);
        assert_eq!(shader_cache_key(&patched).unwrap(), base, "patch must not invalidate");
        let mut shuffled = inputs();
        shuffled.defines = vec![
            ("quality".into(), " 2 ".into()),
            ("QUALITY".into(), "2".into()),
            ("HDR".into(), "1".into()),
        ];
        shuffled.flags = vec!["-o2".into(), "-O2".into()];
        shuffled.color_format = "r8g8b8a8_unorm".into();
        let mut ordered = inputs();
        ordered.defines = vec![("HDR".into(), "1".into()), ("QUALITY".into(), "2".into())];
        assert_eq!(shader_cache_key(&shuffled).unwrap(), shader_cache_key(&ordered).unwrap());
        // Length-prefixing: field boundaries cannot be smuggled across.
        let mut a = inputs();
        a.entry_point = "ma".into();
        a.bytecode = b"in".to_vec();
        assert_ne!(shader_cache_key(&a).unwrap().digest, base.digest);
    }

    #[test]
    fn cache_input_validation() {
        for bad_app in ["", "..", "../game", "Game One", "-game", "game/one", "game.one"] {
            assert!(validate_app_id(bad_app).is_err(), "{bad_app:?}");
        }
        assert!(validate_app_id("game-one_2").is_ok());
        let mutations: Vec<fn(&mut ShaderCacheInputs)> = vec![
            |i| i.bytecode = Vec::new(), |i| i.layer_version = "2.x".into(),
            |i| i.layer_version = "2.".into(),
            |i| i.entry_point = "  ".into(), |i| i.entry_point = "ma in".into(),
            |i| i.sample_count = 0, |i| i.sample_count = 3, |i| i.sample_count = 128,
            |i| i.color_format = " ".into(),
            |i| i.defines = vec![("".into(), "1".into())],
            |i| i.flags = vec!["-O 2".into()],
        ];
        for mutate in mutations {
            let mut case = inputs();
            mutate(&mut case);
            assert!(shader_cache_key(&case).is_err());
        }
        let mut conflicting = inputs();
        conflicting.defines = vec![("QUALITY".into(), "2".into()), ("quality".into(), "3".into())];
        assert_eq!(
            shader_cache_key(&conflicting),
            Err(GraphicsError::ConflictingDefine("QUALITY".to_string()))
        );
    }

    #[test]
    fn five_cycle_selection_and_key_stability() {
        let device = caps(VulkanVersion::new(1, 3, 275));
        let mut first: Option<(GraphicsDecision, GraphicsDecision, ShaderCacheKey)> = None;
        for cycle in 0..5 {
            let dxvk = select_layer(&GraphicsRequest::auto(D3d11), &device).unwrap();
            let vkd3d = select_layer(&GraphicsRequest::auto(D3d12), &device).unwrap();
            let key = shader_cache_key(&inputs()).unwrap();
            assert_eq!(VulkanVersion::parse(&device.vulkan.to_string()).unwrap(), device.vulkan);
            assert_eq!(VulkanVersion::from_packed(device.vulkan.to_packed()), device.vulkan);
            // Refusals refuse every cycle too.
            assert!(matches!(auto(D3d12, VulkanVersion::V1_1), Err(GraphicsError::VulkanTooOld { .. })));
            assert!(validate_app_id("../escape").is_err());
            let snapshot = (dxvk, vkd3d, key);
            match &first {
                None => first = Some(snapshot),
                Some(expected) => assert_eq!(&snapshot, expected, "cycle {cycle} drifted"),
            }
        }
    }
}
