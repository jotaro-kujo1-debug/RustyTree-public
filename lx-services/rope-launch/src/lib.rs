//! The rope: existing RustyTree pieces twisted into ONE launch
//! path, in sequence, each stage calling the next with real data.
//! No new donors, no inspired substitutes.
//!
//! Knot pattern is Microsoft's own UE-V + App-V integration:
//! UE-V monitors application open by program name and optionally
//! file/product version, applies stored settings before the app
//! starts normally, and translates file/registry paths to the
//! virtualized location. Here the same identity the appcompat
//! shims matcher uses (exe name + version) is the process-start
//! trigger key:
//!
//!   0. fence     fence-root plan (box folder, RegHive mount,
//!                key/IPC roots, object dirs, symlinks, process
//!                tag, token rule, trap list) BEFORE anything;
//!                bad name/session/traversal fails closed and
//!                launch does not proceed. Then NK logon arm
//!                seat svc82 (Winlogon autologon plan, LSA-secret
//!                reference only, single-session guard) over the
//!                seat frame, then NK arm call seat svc81
//!                fence-establish over the seat frame
//!                (membrane: loopback transport, stub NK answerer
//!                on the other end, ordered mount/dirs/symlinks/
//!                tag/token, reverse unwind); either arm failing
//!                or established=false = no launch. Membrane:
//!                loopback transport, stub NK answerers; actual
//!                NK guest autologon/mount over vsock unproven,
//!                autologon not applied in NK by this stage.
//!   1. trigger   exe name (+ optional bin file version) seen
//!   2. shims     SDB match + Layers merge -> fix plan
//!   3. mediator  NK merged hive (base + virtual store); plan and
//!                Mono RuntimePath written to the virtual store,
//!                base untouched, merged read-back
//!   4. uev-apply stored UE-V package applied into the mediator
//!                hive BEFORE launch (virtualized HKCU location)
//!   5. launch    .NET exe under host Wine/Mono from the prefix
//!                (provisioning-shape run; guest launch unproven)
//!   6. capture   UE-V capture on exit, back into a package
//!   7. fence     seat dxg-fence svc79 signal + wait-check,
//!                ntsync-shape, monotonic
//!
//! Membrane/container proof only. NOT proven: NK guest logon,
//! .NET inside NK guest, real UE-V agent, in-process shim
//! hooking, PC run. Mikal is the bare-metal tester.

use appcompat_shims::fixes::Fix;
use appcompat_shims::matcher::{match_exe, merge_fixes, parse_layers_value, ExeIdentity};
use appcompat_shims::Sdb;
use lx_uev_bridge::registry::{Error as UevError, RegEntryValue, RegValue as UevValue, RegistryBackend};
use lx_uev_bridge::{apply, capture, parse_template, Template};
use nk_uev::{Hive, MergedHive, RegValue as NkValue};
use rt_vmci_seat::{
    answer_dxg_fence_with_state, answer_fence_establish_with_state,
    answer_logon_arm_with_state, parse_dxg_fence_result, DxgFenceRequest,
    DxgFenceState, FenceEstablishResult, FenceEstablishState, LogonArmResult,
    LogonArmState, SeatClient, SeatStream, DXG_FENCE_SIGNAL,
    DXG_FENCE_WAIT_CHECK, STATUS_NOT_IMPLEMENTED, SVC_FENCE_ESTABLISH,
    SVC_LOGON_ARM,
};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const PLAN_KEY: &str = r"HKCU\Software\RustyTree\LaunchPlan";
pub const MONO_KEY: &str = r"HKCU\Software\Wine\Mono";
pub const GUEST_MONO_RUNTIME: &str = r"Z:\wineprefix\share\wine\mono\wine-mono-9.0.0";

/// RegistryBackend over the NK mediator hive. This adapter is the
/// twist point: UE-V capture/apply speak to NK's merged hive, so
/// settings land in the virtual store inside the fenced root and
/// the base hive is never written. Value bytes pass through
/// verbatim (uev-bridge REG_SZ payloads are UTF-8 bytes; stored
/// as-is, read back as-is — no transcoding invented here).
pub struct MediatorBackend {
    pub hive: MergedHive,
}

impl MediatorBackend {
    pub fn new(base: Hive) -> Self {
        MediatorBackend { hive: MergedHive::new(base) }
    }
    fn strip_hkcu(path: &str) -> String {
        let p = path.trim_matches('\\');
        match p.get(..5) {
            Some(h) if h.eq_ignore_ascii_case("HKCU\\") => p[5..].to_string(),
            _ if p.eq_ignore_ascii_case("HKCU") => String::new(),
            _ => p.to_string(),
        }
    }
}

impl RegistryBackend for MediatorBackend {
    fn get(&mut self, path: &str, name: &str) -> Result<Option<UevValue>, UevError> {
        let p = Self::strip_hkcu(path);
        Ok(self.hive.get_value(&p, name).map(|v| UevValue { ty: v.ty, data: v.data.clone() }))
    }
    fn set(&mut self, path: &str, name: &str, value: &UevValue) -> Result<(), UevError> {
        let p = Self::strip_hkcu(path);
        self.hive
            .set_value(&p, name, NkValue { ty: value.ty, data: value.data.clone() })
            .map_err(|e| UevError::Invalid(format!("nk mediator veto: {e:?}")))
    }
    fn list_under(&mut self, path: &str, recursive: bool) -> Result<Vec<RegEntryValue>, UevError> {
        let p = Self::strip_hkcu(path);
        let mut out = Vec::new();
        let mut stack = vec![p.clone()];
        while let Some(cur) = stack.pop() {
            for name in self.hive.enumerate_values(&cur) {
                if let Some(v) = self.hive.get_value(&cur, &name) {
                    out.push(RegEntryValue {
                        path: format!("HKCU\\{cur}"),
                        name,
                        value: UevValue { ty: v.ty, data: v.data.clone() },
                    });
                }
            }
            if recursive {
                for sub in self.hive.enumerate_subkeys(&cur) {
                    stack.push(if cur.is_empty() { sub } else { format!("{cur}\\{sub}") });
                }
            }
        }
        out.sort_by(|a, b| (a.path.clone(), a.name.clone()).cmp(&(b.path.clone(), b.name.clone())));
        Ok(out)
    }
}

#[derive(Debug, Clone)]
pub struct RopeConfig {
    pub exe_name: String,
    pub bin_file_version: Option<u64>,
    pub sdb_path: Option<PathBuf>,
    pub layers: Option<String>,
    pub template_xml: String,
    /// Stored UE-V package applied before launch (None = first run).
    pub package_in: Option<PathBuf>,
    pub package_out: PathBuf,
    pub profile_root: PathBuf,
    /// Host Wine prefix + .NET exe for the launch stage. Either
    /// may be absent; absence is recorded, never faked.
    pub wine_prefix: Option<PathBuf>,
    pub dotnet_exe: Option<PathBuf>,
    pub fence_id: u32,
    pub timestamp: u64,
    /// Fence-root identity: user/box/session for the pre-launch
    /// fence plan. profile_root above is the boxes root.
    pub fence_user: String,
    pub fence_box: String,
    pub fence_session: u32,
    /// NK logon arm (svc82) identity: autologon user/domain and
    /// the LSA-secret reference only — never a password. Target
    /// session is fence_session (the one session).
    pub logon_user: String,
    pub logon_domain: String,
    pub logon_secret_ref: String,
    pub logon_count: Option<u32>,
    pub logon_force: bool,
}

#[derive(Debug, Default)]
pub struct RopeReport {
    pub stages: Vec<String>,
    pub fixes: Vec<Fix>,
    pub applied_values: usize,
    pub captured_values: usize,
    pub launch_output: Option<String>,
    pub launch_exit: Option<i32>,
    pub fence_completed: u64,
    pub base_untouched: bool,
    pub fence_plan: Option<fence_root::FencePlan>,
    pub fence_arm: Option<FenceEstablishResult>,
    pub fence_arm_calls: usize,
    pub logon_arm: Option<LogonArmResult>,
    pub logon_arm_calls: usize,
}

impl RopeReport {
    pub fn render(&self) -> String {
        let mut s = String::new();
        for st in &self.stages {
            s.push_str(st);
            s.push('\n');
        }
        s
    }
}

fn version_str(v: u64) -> String {
    format!("{}.{}.{}.{}", v >> 48, (v >> 32) & 0xffff, (v >> 16) & 0xffff, v & 0xffff)
}

/// Run the whole rope once. Every stage must succeed or the run
/// fails closed with the stage named; the launch stage records
/// absence honestly instead of inventing output.
pub fn run_rope(cfg: &RopeConfig) -> Result<RopeReport, String> {
    let mut rep = RopeReport::default();

    // 0. Fence-root pre-launch plan. Failure = no launch, ever:
    //    a bad box/user/session/traversal never reaches trigger.
    let profile_root = cfg.profile_root.to_string_lossy().to_string();
    let fence = fence_root::plan(&cfg.fence_user, &cfg.fence_box, cfg.fence_session, &profile_root)
        .map_err(|e| format!("fence-root: {e} (launch not proceeding)"))?;
    for line in fence.render().lines() {
        rep.stages.push(format!("fence-root: {line}"));
    }
    rep.stages.push(format!(
        "fence-root: plan carried pre-launch gaps={}",
        fence.gaps().len()
    ));
    // NK logon arm call, seat svc82 over the real seat frame,
    // BEFORE the fence is established inside the session and
    // before launch proceeds. Membrane: loopback TCP transport
    // (same framing as vsock), stub NK answerer on the other
    // end answering svc82 only, everything else
    // NOT_IMPLEMENTED. Payload carries the nk-logon plan config
    // (LSA-secret reference only, never a password); refusal or
    // established=false = no launch. Autologon is not applied
    // in any NK guest by this stage; guest merge + LSA secret
    // storage before first winlogon start remain owed.
    let logon_cfg = nk_logon::LogonConfig {
        user: cfg.logon_user.clone(),
        domain: cfg.logon_domain.clone(),
        secret_ref: cfg.logon_secret_ref.clone(),
        auto_logon_count: cfg.logon_count,
        force_auto_logon: cfg.logon_force,
        target_session: cfg.fence_session,
        existing_sessions: Vec::new(),
        target: nk_logon::Target::SoftwareHive,
    };
    let logon_payload = nk_logon::encode_arm_request(&logon_cfg)
        .ok_or("logon-arm: plan too large or bad field (launch not proceeding)")?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("logon-arm seat bind: {e} (launch not proceeding)"))?;
    let addr = listener.local_addr()
        .map_err(|e| format!("logon-arm seat addr: {e} (launch not proceeding)"))?
        .to_string();
    let answerer = std::thread::spawn(move || {
        let (tcp, _) = listener.accept()?;
        let mut stream = SeatStream::Tcp(tcp);
        let mut state = LogonArmState::default();
        rt_vmci_seat::serve_connection(&mut stream, &mut |service, p| {
            if service == SVC_LOGON_ARM {
                answer_logon_arm_with_state(&mut state, p)
            } else {
                (STATUS_NOT_IMPLEMENTED, Vec::new())
            }
        })
    });
    let mut seat = SeatClient::connect_tcp(&addr, std::time::Duration::from_secs(2))
        .map_err(|e| format!("logon-arm seat connect: {e:?} (launch not proceeding)"))?;
    let logon_res = seat.logon_arm(&logon_payload)
        .map_err(|e| format!("logon-arm svc{SVC_LOGON_ARM}: {e:?} (launch not proceeding)"))?;
    rep.logon_arm_calls = 1;
    drop(seat);
    let _ = answerer.join();
    rep.stages.push(
        "logon-arm transport: seat frame loopback (membrane; vsock guest unproven)".into());
    for line in logon_res.text.lines() {
        rep.stages.push(format!("logon-arm svc{SVC_LOGON_ARM}: {line}"));
    }
    if !logon_res.established {
        let refusal = logon_res.text.lines()
            .find(|l| l.starts_with("logon-arm refusal "))
            .unwrap_or("logon-arm refusal (no reason in record)");
        return Err(format!(
            "logon-arm: not established, {refusal} (launch not proceeding)"));
    }
    rep.logon_arm = Some(logon_res);

    // NK arm fence call, seat svc81 over the real seat frame.
    // Membrane: loopback TCP transport (same framing as vsock),
    // stub NK answerer on the other end answering svc81 only,
    // everything else NOT_IMPLEMENTED. Escape/bad plan above
    // never reaches the wire. Actual NK guest mount unproven.
    let payload = fence_root::encode_arm_request(&fence)
        .ok_or("fence-arm: plan too large (launch not proceeding)")?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("fence-arm seat bind: {e} (launch not proceeding)"))?;
    let addr = listener.local_addr()
        .map_err(|e| format!("fence-arm seat addr: {e} (launch not proceeding)"))?
        .to_string();
    let answerer = std::thread::spawn(move || {
        let (tcp, _) = listener.accept()?;
        let mut stream = SeatStream::Tcp(tcp);
        let mut state = FenceEstablishState::default();
        rt_vmci_seat::serve_connection(&mut stream, &mut |service, p| {
            if service == SVC_FENCE_ESTABLISH {
                answer_fence_establish_with_state(&mut state, p)
            } else {
                (STATUS_NOT_IMPLEMENTED, Vec::new())
            }
        })
    });
    let mut seat = SeatClient::connect_tcp(&addr, std::time::Duration::from_secs(2))
        .map_err(|e| format!("fence-arm seat connect: {e:?} (launch not proceeding)"))?;
    let arm_res = seat.fence_establish(&payload)
        .map_err(|e| format!("fence-arm svc{SVC_FENCE_ESTABLISH}: {e:?} (launch not proceeding)"))?;
    rep.fence_arm_calls = 1;
    drop(seat);
    let _ = answerer.join();
    rep.stages.push(
        "fence-arm transport: seat frame loopback (membrane; vsock guest unproven)".into());
    for line in arm_res.text.lines() {
        rep.stages.push(format!("fence-arm svc{SVC_FENCE_ESTABLISH}: {line}"));
    }
    if !arm_res.established {
        return Err("fence-arm: not established, unwound (launch not proceeding)".into());
    }
    rep.fence_arm = Some(arm_res);
    rep.fence_plan = Some(fence);

    // 1. Process-start trigger: exe name + optional version,
    //    the UE-V/App-V monitoring key and the shims identity.
    let mut id = ExeIdentity::named(cfg.exe_name.clone());
    id.bin_file_version = cfg.bin_file_version;
    if let Some(exe) = &cfg.dotnet_exe {
        if let Ok(md) = std::fs::metadata(exe) {
            id.size = u32::try_from(md.len()).ok();
        }
    }
    rep.stages.push(format!(
        "trigger: process-start {} version={}",
        cfg.exe_name,
        cfg.bin_file_version.map(version_str).unwrap_or_else(|| "unspecified".into())
    ));

    // 2. Shims plan: SDB match merged with Layers overrides.
    let mut fixes: Vec<Fix> = Vec::new();
    if let Some(sdb_path) = &cfg.sdb_path {
        let bytes = std::fs::read(sdb_path)
            .map_err(|e| format!("shims: read {}: {e}", sdb_path.display()))?;
        let sdb = Sdb::parse(&bytes).map_err(|e| format!("shims: parse sdb: {e:?}"))?;
        for m in match_exe(&sdb, &id) {
            fixes = merge_fixes(fixes, m.fixes);
        }
    }
    if let Some(layers) = &cfg.layers {
        fixes = merge_fixes(fixes, parse_layers_value(layers));
    }
    rep.stages.push(format!(
        "shims: {} fix(es) [{}]",
        fixes.len(),
        fixes.iter().map(|f| format!("{}->{}", f.name, f.action)).collect::<Vec<_>>().join(", ")
    ));
    rep.fixes = fixes.clone();

    // 3. NK mediator hive: base carries Mono RuntimePath as the
    //    guest will see it; plan goes to the virtual store only.
    let mut base = Hive::new();
    base.set_value(
        r"Software\Wine\Mono",
        "RuntimePath",
        NkValue { ty: 1, data: GUEST_MONO_RUNTIME.as_bytes().to_vec() },
    );
    let mut backend = MediatorBackend::new(base);
    let plan_text = fixes
        .iter()
        .map(|f| format!("{} {} {}", f.kind, f.name, f.action))
        .collect::<Vec<_>>()
        .join(";");
    backend
        .set(PLAN_KEY, "Exe", &UevValue::sz(&cfg.exe_name))
        .map_err(|e| format!("mediator: write plan exe: {e}"))?;
    backend
        .set(PLAN_KEY, "Fixes", &UevValue::sz(&plan_text))
        .map_err(|e| format!("mediator: write plan fixes: {e}"))?;
    let readback = backend
        .get(PLAN_KEY, "Fixes")
        .map_err(|e| format!("mediator: read plan: {e}"))?
        .and_then(|v| v.as_sz())
        .ok_or("mediator: plan read-back missing")?;
    if readback != plan_text {
        return Err("mediator: plan read-back mismatch".into());
    }
    rep.base_untouched = backend.hive.base().get_value(r"Software\RustyTree\LaunchPlan", "Fixes").is_none();
    if !rep.base_untouched {
        return Err("mediator: virtual write leaked into base hive".into());
    }
    let runtime = backend
        .get(MONO_KEY, "RuntimePath")
        .map_err(|e| format!("mediator: read RuntimePath: {e}"))?
        .and_then(|v| v.as_sz())
        .ok_or("mediator: RuntimePath missing")?;
    rep.stages.push(format!(
        "mediator: plan in virtual store, base untouched, RuntimePath={runtime}"
    ));

    // 4. UE-V apply BEFORE launch, into the mediator hive.
    let template: Template =
        parse_template(&cfg.template_xml).map_err(|e| format!("uev: template: {e}"))?;
    std::fs::create_dir_all(&cfg.profile_root)
        .map_err(|e| format!("uev: profile root: {e}"))?;
    if let Some(pkg) = &cfg.package_in {
        let app = apply(pkg, &cfg.profile_root, &mut backend, true)
            .map_err(|e| format!("uev-apply: {e}"))?;
        rep.applied_values = app.registry_values;
        rep.stages.push(format!(
            "uev-apply: {} registry value(s), {} file(s) applied pre-launch",
            app.registry_values, app.files
        ));
    } else {
        rep.stages.push("uev-apply: no stored package (first run)".into());
    }

    // 5. Launch: .NET exe under host Wine/Mono. Absence recorded.
    match (&cfg.wine_prefix, &cfg.dotnet_exe) {
        (Some(prefix), Some(exe)) if prefix.is_dir() && exe.is_file() => {
            let out = Command::new("wine")
                .arg(exe)
                .env("WINEPREFIX", prefix)
                .env("WINEDEBUG", "-all")
                .output()
                .map_err(|e| format!("launch: spawn wine: {e}"))?;
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            rep.launch_exit = out.status.code();
            rep.stages.push(format!(
                "launch: wine {} exit={:?} output={:?}",
                exe.display(),
                out.status.code(),
                text.trim()
            ));
            rep.launch_output = Some(text);
        }
        _ => {
            rep.stages.push(
                "launch: SKIPPED (wine prefix or .NET exe absent) — not faked".into(),
            );
        }
    }

    // 6. UE-V capture on exit, from the mediator hive.
    let cap = capture(&cfg.profile_root, &template, &mut backend, &cfg.package_out, cfg.timestamp)
        .map_err(|e| format!("uev-capture: {e}"))?;
    rep.captured_values = cap.registry_values;
    rep.stages.push(format!(
        "uev-capture: {} registry value(s), {} file(s) -> {}",
        cap.registry_values,
        cap.files,
        cfg.package_out.display()
    ));

    // 7. Seat fence svc79: signal then wait-check, monotonic.
    let mut state = DxgFenceState::default();
    let sig = DxgFenceRequest { op: DXG_FENCE_SIGNAL, fence_id: cfg.fence_id, value: 1 }
        .encode()
        .ok_or("fence: encode signal")?;
    let (status, data) = answer_dxg_fence_with_state(&mut state, &sig);
    if status != 0 {
        return Err(format!("fence: signal status {status}"));
    }
    let r = parse_dxg_fence_result(&data).ok_or("fence: parse signal result")?;
    let wait = DxgFenceRequest { op: DXG_FENCE_WAIT_CHECK, fence_id: cfg.fence_id, value: 1 }
        .encode()
        .ok_or("fence: encode wait")?;
    let (status, data) = answer_dxg_fence_with_state(&mut state, &wait);
    if status != 0 {
        return Err(format!("fence: wait status {status}"));
    }
    let w = parse_dxg_fence_result(&data).ok_or("fence: parse wait result")?;
    if !w.signaled() || w.completed < 1 {
        return Err("fence: wait-check not signaled after signal".into());
    }
    rep.fence_completed = w.completed;
    rep.stages.push(format!(
        "fence: svc79 signal completed={} wait-check signaled={} ntsync-shape={}",
        r.completed,
        w.signaled(),
        w.ntsync_shape()
    ));

    rep.stages.push("rope: COMPLETE (membrane; guest/PC proof pending)".into());
    Ok(rep)
}

pub fn default_template(exe_name: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<SettingsLocationTemplate xmlns="https://schemas.microsoft.com/UserExperienceVirtualization/2012/SettingsLocationTemplate">
  <Name>Rope Launch</Name><ID>RopeLaunch</ID><Version>1</Version>
  <Processes><Process><Filename>{exe_name}</Filename></Process></Processes>
  <Settings>
    <Registry><Path Recursive="true">Software\RustyTree\LaunchPlan</Path></Registry>
    <Registry><Path>HKCU\Software\Wine\Mono</Path><Name>RuntimePath</Name></Registry>
  </Settings>
</SettingsLocationTemplate>"#
    )
}

pub fn path_arg(p: &str) -> PathBuf {
    Path::new(p).to_path_buf()
}
