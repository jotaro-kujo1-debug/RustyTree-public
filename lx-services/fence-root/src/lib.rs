//! Fence-root plan emitter (own glue, membrane only).
//!
//! Pattern sources, read-only, no code copied:
//! - Sandboxie (GPL-3.0 Classic, Sophos 2020 release, donor at
//!   ~/workspace/donors/sandboxie): a box is one folder
//!   (FileRootPath default \??\%SystemDrive%\Sandbox\%USER%\%SANDBOX%,
//!   core/drv/box.c Box_InitPaths) holding a RegHive file
//!   (core/drv/key.c Key_MountHive) mounted with ZwLoadKey at
//!   \REGISTRY\USER\Sandbox_%USER%_%SANDBOX%, plus an IPC object
//!   directory \Sandbox\%USER%\%SANDBOX%\Session_%SESSION%
//!   created with ZwCreateDirectoryObject / ZwCreateSymbolicLinkObject
//!   (core/drv/ipc.c). Processes are tagged at creation
//!   (PsSetCreateProcessNotifyRoutineEx, core/drv/process.c),
//!   registry writes filtered via CmRegisterCallbackEx
//!   (core/drv/key_flt.c), files via FltRegisterFilter minifilter
//!   (core/drv/file_flt.c), handles via ObRegisterCallbacks
//!   (core/drv/obj_flt.c), token restricted via SeFilterToken
//!   (core/drv/api.c).
//! - MojoPac/RingThree VM1: same shape shipped 2008, closed.
//!
//! RustyTree mapping: NK is the mediator/fence-keeper, so the
//! plan below is what the arm asks NK to establish before launch.
//! NK status verified in kernel code 2026-12-22 (discrepancy:
//! uev-probe called ZwLoadKey/ZwUnloadKey/ZwCreateSymbolicLinkObject
//! unresolved because they are absent from ledger x86_64.json
//! fixture imports = UNKNOWN, not missing; kernel/syscall/mod.rs
//! marks NtLoadKey/NtUnloadKey/NtCreateSymbolicLinkObject
//! Implemented with registry/object syscall bodies):
//! ZwLoadKey/ZwUnloadKey, ZwCreateSymbolicLinkObject and
//! PsSetCreateProcessNotifyRoutineEx implemented;
//! ZwCreateDirectoryObject Partial in syscall table + ledger
//! fixture, SeFilterToken partial in ledger fixture (export body
//! in kernel/security/exports/token.rs);
//! KeServiceDescriptorTable is absent (no SSDT hooking — NK owns
//! syscall dispatch, the arm must not hook), FltRegisterFilter is
//! absent (no fltmgr), ZwCreateToken absent, CmRegisterCallbackEx
//! is ledger-only with no kernel implementation found. Those are
//! exact gaps, not faked: the plan labels each trap.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadName(&'static str, String),
    BadSession(u32),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadName(what, v) => write!(f, "bad {what} name: {v:?} (fail closed)"),
            Error::BadSession(s) => write!(f, "bad session id: {s} (fail closed)"),
        }
    }
}
impl std::error::Error for Error {}

fn check_name(what: &'static str, v: &str) -> Result<(), Error> {
    // Fail closed: one path component, no separators/traversal/
    // wildcards/control, bounded length. Box/user names become
    // registry and object-namespace components, so anything that
    // could escape the fence root is refused, never sanitized.
    if v.is_empty()
        || v.len() > 64
        || v == "."
        || v == ".."
        || v.chars().any(|c| {
            matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '%')
                || c.is_control()
        })
    {
        return Err(Error::BadName(what, v.to_string()));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trap {
    pub primitive: &'static str,
    pub purpose: &'static str,
    /// NK status: "implemented", "ledger-only", or "absent".
    pub nk_status: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FencePlan {
    pub user: String,
    pub box_name: String,
    pub session: u32,
    /// Host-side profile root folder for the box (one folder).
    pub file_root: String,
    /// Hive file inside file_root (Sandboxie: \RegHive).
    pub hive_file: String,
    /// Registry mount point for the hive inside NK.
    pub key_root: String,
    /// Object-namespace directory fencing IPC names.
    pub ipc_root: String,
    /// Named-pipe root derived from ipc_root.
    pub pipe_root: String,
    pub object_dirs: Vec<String>,
    pub symlinks: Vec<(String, String)>,
    pub process_tag_rule: String,
    pub token_rule: String,
    pub traps: Vec<Trap>,
}

pub fn plan(user: &str, box_name: &str, session: u32, profile_root: &str) -> Result<FencePlan, Error> {
    check_name("user", user)?;
    check_name("box", box_name)?;
    if session == 0 {
        return Err(Error::BadSession(session));
    }
    if profile_root.is_empty() || profile_root.contains("..") {
        return Err(Error::BadName("profile_root", profile_root.to_string()));
    }
    let root = profile_root.trim_end_matches(['/', '\\']);
    let file_root = format!("{root}/{user}/{box_name}");
    let hive_file = format!("{file_root}/RegHive");
    let key_root = format!(r"\REGISTRY\USER\RustyTree_{user}_{box_name}");
    let ipc_root = format!(r"\RustyTree\{user}\{box_name}\Session_{session}");
    let pipe_root = format!(r"\Device\NamedPipe\RustyTree\{user}\{box_name}\Session_{session}");
    Ok(FencePlan {
        user: user.to_string(),
        box_name: box_name.to_string(),
        session,
        object_dirs: vec![
            format!(r"\RustyTree\{user}"),
            format!(r"\RustyTree\{user}\{box_name}"),
            ipc_root.clone(),
        ],
        symlinks: vec![
            (format!(r"{ipc_root}\BaseNamedObjects"), ipc_root.clone()),
            (format!(r"{key_root}\Software"), format!(r"{key_root}\Software")),
        ],
        process_tag_rule: format!(
            "tag every descendant of the launched root process with box={box_name} user={user} session={session} at creation (PsSetCreateProcessNotifyRoutineEx shape); untagged processes never see {key_root} or {ipc_root}"
        ),
        token_rule:
            "restrict token before launch (SeFilterToken shape): disable admin SIDs, delete dangerous privileges; ZwCreateToken absent in NK, so filter the existing token, never mint one"
                .to_string(),
        traps: vec![
            Trap { primitive: "ZwLoadKey/ZwUnloadKey", purpose: "mount RegHive at key_root", nk_status: "implemented" },
            Trap { primitive: "ZwCreateDirectoryObject", purpose: "create ipc object dirs", nk_status: "partial" },
            Trap { primitive: "ZwCreateSymbolicLinkObject", purpose: "fence named-object aliases inside ipc_root", nk_status: "implemented" },
            Trap { primitive: "PsSetCreateProcessNotifyRoutineEx", purpose: "tag descendants with the box at creation", nk_status: "implemented" },
            Trap { primitive: "SeFilterToken", purpose: "restrict the launch token", nk_status: "partial" },
            Trap { primitive: "CmRegisterCallbackEx", purpose: "registry write filter/redirect into hive", nk_status: "ledger-only" },
            Trap { primitive: "ObRegisterCallbacks", purpose: "handle-access filter for fenced objects", nk_status: "ledger-only" },
            Trap { primitive: "FltRegisterFilter", purpose: "file minifilter redirect into file_root", nk_status: "absent" },
            Trap { primitive: "KeServiceDescriptorTable", purpose: "SSDT hooking (Sandboxie/MojoPac era trap)", nk_status: "absent" },
            Trap { primitive: "ZwCreateToken", purpose: "mint a fresh restricted token", nk_status: "absent" },
        ],
        file_root,
        hive_file,
        key_root,
        ipc_root,
        pipe_root,
    })
}

impl FencePlan {
    /// Stable line format for rope-launch pre-launch consumption.
    pub fn render(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("fence user={} box={} session={}\n", self.user, self.box_name, self.session));
        s.push_str(&format!("file-root {}\n", self.file_root));
        s.push_str(&format!("hive-file {}\n", self.hive_file));
        s.push_str(&format!("key-root {}\n", self.key_root));
        s.push_str(&format!("ipc-root {}\n", self.ipc_root));
        s.push_str(&format!("pipe-root {}\n", self.pipe_root));
        for d in &self.object_dirs {
            s.push_str(&format!("object-dir {d}\n"));
        }
        for (a, b) in &self.symlinks {
            s.push_str(&format!("symlink {a} -> {b}\n"));
        }
        s.push_str(&format!("process-tag {}\n", self.process_tag_rule));
        s.push_str(&format!("token {}\n", self.token_rule));
        for t in &self.traps {
            s.push_str(&format!("trap {} nk={} {}\n", t.primitive, t.nk_status, t.purpose));
        }
        s
    }
    pub fn gaps(&self) -> Vec<&Trap> {
        self.traps.iter().filter(|t| t.nk_status != "implemented").collect()
    }
}

// ---- NK arm fence call (seat service 81, membrane) ----
// Request payload: version u32 LE =1, then plan render() text.
// Handler is labelled stub NK side in-process: ordered steps
// mount -> dirs -> symlinks -> tag -> token, each fail-closed,
// partial failure unwinds completed steps in reverse. Partial
// NK primitives (ZwCreateDirectoryObject, SeFilterToken) are
// labelled partial in every result, never upgraded.
pub const FENCE_ARM_VERSION: u32 = 1;
pub const FENCE_ARM_MAX: usize = 16384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmStep { pub name: &'static str, pub primitive: &'static str, pub nk_status: &'static str, pub ok: bool }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmResult { pub steps: Vec<ArmStep>, pub unwound: Vec<&'static str>, pub established: bool, pub refusal: Option<String> }
impl ArmResult {
    pub fn render(&self) -> String {
        let mut s = String::new();
        for st in &self.steps { s.push_str(&format!("arm step {} {} nk={} {}\n", st.name, st.primitive, st.nk_status, if st.ok {"ok"} else {"FAILED"})); }
        for u in &self.unwound { s.push_str(&format!("arm unwind {u}\n")); }
        if let Some(r) = &self.refusal { s.push_str(&format!("arm refusal {r}\n")); }
        s.push_str(&format!("arm established={} (membrane stub NK; actual NK guest mount unproven)\n", self.established));
        s
    }
}

pub fn encode_arm_request(plan: &FencePlan) -> Option<Vec<u8>> {
    let text = plan.render();
    if text.len() + 4 > FENCE_ARM_MAX { return None; }
    let mut v = FENCE_ARM_VERSION.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    Some(v)
}

#[derive(Default)]
pub struct StubNkArm {
    pub mounted: Vec<String>, pub dirs: Vec<String>, pub symlinks: Vec<String>,
    pub tags: Vec<String>, pub tokens: Vec<String>,
    /// Test-only fault injection: step name that fails.
    pub fail_at: Option<&'static str>,
    pub calls: usize,
}

const STEPS: [(&str,&str,&str,&str);5] = [
    ("mount","ZwLoadKey","implemented","unload-hive"),
    ("dirs","ZwCreateDirectoryObject","partial","remove-dirs"),
    ("symlinks","ZwCreateSymbolicLinkObject","implemented","remove-symlinks"),
    ("tag","PsSetCreateProcessNotifyRoutineEx","implemented","untag"),
    ("token","SeFilterToken","partial","restore-token"),
];

impl StubNkArm {
    pub fn establish(&mut self, payload: &[u8]) -> Result<ArmResult, String> {
        self.calls += 1;
        if payload.len() < 5 || payload.len() > FENCE_ARM_MAX { return Err("fence-arm: bad payload length (fail closed)".into()); }
        if u32::from_le_bytes(payload[..4].try_into().unwrap()) != FENCE_ARM_VERSION {
            return Err("fence-arm: bad version (fail closed)".into());
        }
        let text = std::str::from_utf8(&payload[4..]).map_err(|_| "fence-arm: payload not utf8 (fail closed)".to_string())?;
        let get = |k:&str| text.lines().find_map(|l| l.strip_prefix(k)).map(|s|s.trim().to_string());
        let hive = get("hive-file ").ok_or("fence-arm: missing hive-file")?;
        let key = get("key-root ").ok_or("fence-arm: missing key-root")?;
        let ipc = get("ipc-root ").ok_or("fence-arm: missing ipc-root")?;
        if !key.starts_with(r"\REGISTRY\USER\RustyTree_") || !ipc.starts_with(r"\RustyTree\") || hive.contains("..") {
            return Err("fence-arm: plan roots outside fence (fail closed)".into());
        }
        let dirs: Vec<String> = text.lines().filter_map(|l| l.strip_prefix("object-dir ")).map(|s|s.trim().into()).collect();
        let links: Vec<String> = text.lines().filter_map(|l| l.strip_prefix("symlink ")).map(|s|s.trim().into()).collect();
        if dirs.is_empty() || links.is_empty() || get("process-tag ").is_none() || get("token ").is_none() {
            return Err("fence-arm: incomplete plan (fail closed)".into());
        }
        let mut res = ArmResult { steps: vec![], unwound: vec![], established: false, refusal: None };
        for (name, prim, status, _undo) in STEPS {
            let dup = match name {
                // One root/session/shell/profile: once a fence
                // is established, any second establish is a
                // second root, same plan or not (guest
                // seat_core.c svc81 semantics). Partial failure
                // unwinds to empty, so retry after unwind is
                // still allowed; nothing was established.
                "mount" => !self.mounted.is_empty(),
                "dirs" => dirs.iter().any(|d| self.dirs.contains(d)),
                "symlinks" => links.iter().any(|d| self.symlinks.contains(d)),
                "tag" => self.tags.contains(&ipc),
                _ => self.tokens.contains(&ipc),
            };
            if dup || self.fail_at == Some(name) {
                if dup && name == "mount" {
                    res.refusal = Some("duplicate/second fence establish refused: one root/session/shell/profile, fence arm already established by this answerer (fail closed)".into());
                }
                res.steps.push(ArmStep{name, primitive:prim, nk_status:status, ok:false});
                // Unwind completed steps in reverse.
                for (n,_,_,undo) in STEPS.iter().rev() {
                    if res.steps.iter().any(|s| s.name==*n && s.ok) {
                        match *n {
                            "mount" => self.mounted.retain(|x| x!=&key),
                            "dirs" => self.dirs.retain(|x| !dirs.contains(x)),
                            "symlinks" => self.symlinks.retain(|x| !links.contains(x)),
                            "tag" => self.tags.retain(|x| x!=&ipc),
                            _ => self.tokens.retain(|x| x!=&ipc),
                        }
                        res.unwound.push(undo);
                    }
                }
                return Ok(res);
            }
            match name {
                "mount" => self.mounted.push(key.clone()),
                "dirs" => self.dirs.extend(dirs.iter().cloned()),
                "symlinks" => self.symlinks.extend(links.iter().cloned()),
                "tag" => self.tags.push(ipc.clone()),
                _ => self.tokens.push(ipc.clone()),
            }
            res.steps.push(ArmStep{name, primitive:prim, nk_status:status, ok:true});
        }
        res.established = true;
        Ok(res)
    }
}
