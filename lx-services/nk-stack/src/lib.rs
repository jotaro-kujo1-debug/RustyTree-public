//! nk-stack: host orchestration for the NK + UE-V + Wine Mono stack
//! (SDD-NK-UEV-WINE-001, Phase 6 / Appendix A + B).
//!
//! Relevance, plainly: this carries NT profile/registry semantics
//! between the Linux host and the NK guest so .NET apps run with
//! their settings intact — QEMU + virtio-fs share, a Wine/Mono
//! prefix provisioned on the host and read by the guest as `Z:`,
//! a single-writer profile lock with snapshot/restore, and REGF
//! hive provisioning for the per-user profile.
//!
//! Honest state: MEMBRANE. Argv builders, config parsing, lock,
//! snapshot/restore and REGF writing are proven by `cargo test` in
//! the container. No NK guest has booted under this tool, no
//! virtio-fs share has mounted in a guest, no UE-V agent has run.
//! `virtiofsd` 1.10.0 extracted at `~/workspace/nk-tools` spawns
//! with `--sandbox=chroot` against the share and QEMU accepts the
//! vhost-user-fs device (container proof 2026-12-22, lane
//! virtiofs-mono); guest-side mount remains UNPROVEN (NK logon
//! credential-path blocker). Missing binary still fails closed
//! with an exact error instead of faking a share.
//!
//! Hard rules baked in:
//! - Wine's `.reg` files are TEXT, not REGF. They are never mounted
//!   into NK as hives (SDD R-04); [`reject_wine_reg_as_regf`] and
//!   [`assert_regf`] enforce it, and `provision-regf` refuses a
//!   `.reg` output name so real REGF bytes are never mislabeled.
//! - The virtio-fs share must be a dedicated directory: `/`, `$HOME`
//!   and ancestors of `$HOME` are refused.
//! - Nothing here binds a network socket; QEMU gets no netdev from
//!   this builder (Appendix A shape), so nothing listens on 0.0.0.0.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, String>;

fn io_err(ctx: &str, e: io::Error) -> String {
    format!("{ctx}: {e}")
}

// ---------------------------------------------------------------- config

/// `nk-stack.toml` (SDD Appendix B.1). Hand-rolled subset parser:
/// `[section]` headers, `key = value`, `"quoted"` or bare values,
/// `#`/`;` comments. Unknown sections/keys, duplicates and malformed
/// lines are errors (fail closed), never silently ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    // [qemu]
    pub qemu_binary: String,
    pub ovmf_code: String,
    pub ovmf_vars: String,
    pub win_disk: String,
    pub esp_disk: String,
    pub memory_mb: u64,
    pub smp: u64,
    pub serial_log: String,
    // [virtiofs]
    pub virtiofsd_binary: String,
    pub virtiofs_socket: String,
    pub shared_dir: String,
    pub virtiofs_cache: String,
    pub virtiofs_sandbox: String,
    // [prefix]
    pub prefix_path: String,
    pub mono_version: String,
    pub mono_install: String,
    /// Explicit `runtime_path_guest`; empty = derive from mono_version.
    pub runtime_path_guest: String,
    // [profile]
    pub user_hive_template: String,
    pub virtual_store_dir: String,
    // host tooling state (run-state.json, snapshots); not in B.1,
    // overridable with --state-dir.
    pub state_dir: String,
}

impl Default for Config {
    /// Defaults exactly as SDD Appendix B.1 (+ Appendix A disk paths).
    fn default() -> Self {
        Config {
            qemu_binary: "qemu-system-x86_64".into(),
            ovmf_code: "/usr/share/OVMF/OVMF_CODE.fd".into(),
            ovmf_vars: "/var/lib/nk-stack/OVMF_VARS.fd".into(),
            win_disk: "/var/lib/nk-stack/win10.img".into(),
            esp_disk: "/var/lib/nk-stack/esp.img".into(),
            memory_mb: 4096,
            smp: 4,
            serial_log: "/var/log/nk-stack/serial.log".into(),
            virtiofsd_binary: "virtiofsd".into(),
            virtiofs_socket: "/tmp/nk-virtiofs.sock".into(),
            shared_dir: "/srv/nk-share".into(),
            virtiofs_cache: "auto".into(),
            virtiofs_sandbox: "chroot".into(),
            prefix_path: "/srv/nk-share/wineprefix".into(),
            mono_version: "5.0.0".into(),
            mono_install: "shared".into(),
            runtime_path_guest: String::new(),
            user_hive_template: "/var/lib/nk-stack/templates/user.hiv".into(),
            virtual_store_dir: "/var/lib/nk-stack/profiles".into(),
            state_dir: "/var/lib/nk-stack".into(),
        }
    }
}

impl Config {
    /// Guest-side Mono runtime path (`HKCU\Software\Wine\Mono`
    /// `RuntimePath`): explicit config wins, else derived from the
    /// Mono version. Default: `Z:\wineprefix\share\wine\mono\wine-mono-5.0.0`.
    pub fn mono_runtime_path_guest(&self) -> String {
        if !self.runtime_path_guest.is_empty() {
            return self.runtime_path_guest.clone();
        }
        format!(
            r"Z:\wineprefix\share\wine\mono\wine-mono-{}",
            self.mono_version
        )
    }

    pub fn parse(text: &str) -> Result<Config> {
        let mut cfg = Config::default();
        let mut section = String::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let line = strip_comment(raw).trim().to_string();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[') {
                let name = rest
                    .strip_suffix(']')
                    .ok_or_else(|| format!("line {line_no}: malformed section header"))?
                    .trim();
                match name {
                    "qemu" | "virtiofs" | "prefix" | "profile" => section = name.to_string(),
                    other => return Err(format!("line {line_no}: unknown section [{other}]")),
                }
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {line_no}: expected key = value"))?;
            let key = key.trim();
            let value = unquote(value.trim());
            if section.is_empty() {
                return Err(format!("line {line_no}: key '{key}' before any [section]"));
            }
            let id = format!("{section}.{key}");
            if !seen.insert(id.clone()) {
                return Err(format!("line {line_no}: duplicate key {id}"));
            }
            let num = |v: &str| -> Result<u64> {
                v.parse::<u64>().map_err(|_| {
                    format!("line {line_no}: {id} must be a non-negative integer, got '{v}'")
                })
            };
            match (section.as_str(), key) {
                ("qemu", "binary") => cfg.qemu_binary = value,
                ("qemu", "ovmf_code") => cfg.ovmf_code = value,
                ("qemu", "ovmf_vars") => cfg.ovmf_vars = value,
                ("qemu", "win_disk") => cfg.win_disk = value,
                ("qemu", "esp_disk") => cfg.esp_disk = value,
                ("qemu", "memory_mb") => cfg.memory_mb = num(&value)?,
                ("qemu", "smp") => cfg.smp = num(&value)?,
                ("qemu", "serial_log") => cfg.serial_log = value,
                ("qemu", "state_dir") => cfg.state_dir = value,
                ("virtiofs", "binary") => cfg.virtiofsd_binary = value,
                ("virtiofs", "socket") => cfg.virtiofs_socket = value,
                ("virtiofs", "shared_dir") => cfg.shared_dir = value,
                ("virtiofs", "cache") => cfg.virtiofs_cache = value,
                ("virtiofs", "sandbox") => cfg.virtiofs_sandbox = value,
                ("prefix", "path") => cfg.prefix_path = value,
                ("prefix", "mono_version") => cfg.mono_version = value,
                ("prefix", "mono_install") => cfg.mono_install = value,
                ("prefix", "runtime_path_guest") => cfg.runtime_path_guest = value,
                ("profile", "user_hive_template") => cfg.user_hive_template = value,
                ("profile", "virtual_store_dir") => cfg.virtual_store_dir = value,
                _ => return Err(format!("line {line_no}: unknown key {id}")),
            }
        }
        if cfg.memory_mb == 0 || cfg.smp == 0 {
            return Err("qemu memory_mb and smp must be > 0".into());
        }
        match cfg.virtiofs_cache.as_str() {
            "auto" | "always" | "none" | "metadata" => {}
            other => {
                return Err(format!(
                    "virtiofs cache '{other}' not one of auto|always|none|metadata"
                ))
            }
        }
        Ok(cfg)
    }

    pub fn load(path: &Path) -> Result<Config> {
        let text = fs::read_to_string(path)
            .map_err(|e| io_err(&format!("read config {}", path.display()), e))?;
        Config::parse(&text)
    }
}

fn strip_comment(line: &str) -> &str {
    // A # or ; inside a quoted string is data, not a comment.
    let mut in_str = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '#' | ';' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        v.to_string()
    }
}

// ---------------------------------------------------------------- argv builders

/// QEMU argv, SDD Appendix A shape: q35+KVM, OVMF pflash code
/// read-only + vars writable, Windows disk + ESP as virtio drives,
/// virtio-fs via vhost-user-fs-pci chardev socket tag=hostshare,
/// serial to file, no display, no netdev.
pub fn qemu_argv(cfg: &Config) -> Vec<String> {
    vec![
        cfg.qemu_binary.clone(),
        "-machine".into(),
        "q35,accel=kvm".into(),
        "-cpu".into(),
        "host".into(),
        "-m".into(),
        cfg.memory_mb.to_string(),
        "-smp".into(),
        cfg.smp.to_string(),
        // vhost-user-fs requires guest RAM in a shared memory
        // backend; without share=on QEMU refuses the device.
        "-object".into(),
        format!(
            "memory-backend-memfd,id=mem,size={}M,share=on",
            cfg.memory_mb
        ),
        "-numa".into(),
        "node,memdev=mem".into(),
        "-drive".into(),
        format!("if=pflash,format=raw,readonly=on,file={}", cfg.ovmf_code),
        "-drive".into(),
        format!("if=pflash,format=raw,file={}", cfg.ovmf_vars),
        "-drive".into(),
        format!("file={},format=raw,if=virtio", cfg.win_disk),
        "-drive".into(),
        format!("file={},format=raw,if=virtio", cfg.esp_disk),
        "-chardev".into(),
        format!("socket,id=char0,path={}", cfg.virtiofs_socket),
        "-device".into(),
        "vhost-user-fs-pci,chardev=char0,tag=hostshare".into(),
        "-serial".into(),
        format!("file:{}", cfg.serial_log),
        "-display".into(),
        "none".into(),
    ]
}

/// virtiofsd argv (SDD Phase 2): socket, shared dir, cache policy,
/// chroot sandbox. Validates the share dir first.
pub fn virtiofsd_argv(cfg: &Config) -> Result<Vec<String>> {
    validate_share_dir(Path::new(&cfg.shared_dir))?;
    Ok(vec![
        cfg.virtiofsd_binary.clone(),
        format!("--socket-path={}", cfg.virtiofs_socket),
        format!("--shared-dir={}", cfg.shared_dir),
        format!("--cache={}", cfg.virtiofs_cache),
        format!("--sandbox={}", cfg.virtiofs_sandbox),
    ])
}

/// The share must be a dedicated directory. Refuses relative paths,
/// `/`, `$HOME`, and any ancestor of `$HOME` (sharing those would
/// expose the whole home tree to the guest).
pub fn validate_share_dir(dir: &Path) -> Result<()> {
    if !dir.is_absolute() {
        return Err(format!(
            "virtiofs shared_dir '{}' is not absolute; refusing",
            dir.display()
        ));
    }
    let norm = normalize(dir);
    if norm == Path::new("/") {
        return Err("virtiofs shared_dir '/' refused: share a dedicated directory only".into());
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            let home = normalize(Path::new(&home));
            if norm == home {
                return Err(format!(
                    "virtiofs shared_dir '{}' is $HOME; refusing to share the home directory, use a dedicated directory",
                    dir.display()
                ));
            }
            if home.starts_with(&norm) {
                return Err(format!(
                    "virtiofs shared_dir '{}' is an ancestor of $HOME '{}'; refusing, use a dedicated directory",
                    dir.display(),
                    home.display()
                ));
            }
        }
    }
    Ok(())
}

/// Lexical normalization (`.`/`..` resolved without touching disk).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::RootDir => out.push("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
            Component::Prefix(_) => {}
        }
    }
    if out.as_os_str().is_empty() {
        out.push("/");
    }
    out
}

/// Resolve a binary: explicit path checked directly, bare name
/// searched on $PATH. `None` = not found (caller fails closed).
pub fn find_binary(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if name.contains('/') {
        return is_executable(p).then(|| p.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(name);
        if is_executable(&cand) {
            return Some(cand);
        }
    }
    None
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(p)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// Spawn virtiofsd, fail-closed: exact error when the binary is
/// absent (the container case) or the share dir is unsafe/missing.
/// Never fakes a share.
pub fn spawn_virtiofsd(cfg: &Config) -> Result<Child> {
    let argv = virtiofsd_argv(cfg)?;
    let bin = find_binary(&cfg.virtiofsd_binary).ok_or_else(|| {
        format!(
            "virtiofsd not found: searched PATH for '{}' (install virtiofsd or set [virtiofs] binary in nk-stack.toml); refusing to fake the virtio-fs share",
            cfg.virtiofsd_binary
        )
    })?;
    let share = Path::new(&cfg.shared_dir);
    if !share.is_dir() {
        return Err(format!(
            "virtiofs shared_dir '{}' does not exist or is not a directory; create the dedicated share directory first",
            cfg.shared_dir
        ));
    }
    Command::new(&bin)
        .args(&argv[1..])
        .spawn()
        .map_err(|e| io_err(&format!("spawn {}", bin.display()), e))
}

/// Result of a virtiofsd daemon smoke run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtiofsSmoke {
    pub pid: u32,
    pub socket: String,
    pub shared_dir: String,
    pub argv: Vec<String>,
}

/// Spawn virtiofsd, wait for its vhost-user socket to appear while
/// the daemon stays alive, then terminate it and remove the socket.
/// Fail-closed: missing binary/share (via [`spawn_virtiofsd`]),
/// daemon exiting early, or socket never appearing are exact
/// errors, never a faked share. Proves host-side daemon + sandbox
/// only; guest mount is a separate, still-unproven step.
pub fn virtiofs_smoke(cfg: &Config) -> Result<VirtiofsSmoke> {
    let argv = virtiofsd_argv(cfg)?;
    let sock = Path::new(&cfg.virtiofs_socket);
    // A stale socket file from a dead daemon would make the wait
    // below lie; remove it before spawning.
    if sock.exists() {
        fs::remove_file(sock)
            .map_err(|e| io_err(&format!("remove stale socket {}", sock.display()), e))?;
    }
    let mut child = spawn_virtiofsd(cfg)?;
    let pid = child.id();
    let deadline = SystemTime::now() + std::time::Duration::from_secs(5);
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                break Err(format!(
                    "virtiofsd exited early with {status} before socket {} appeared",
                    cfg.virtiofs_socket
                ));
            }
            Ok(None) => {}
            Err(e) => break Err(io_err("poll virtiofsd", e)),
        }
        if sock.exists() {
            break Ok(());
        }
        if SystemTime::now() >= deadline {
            break Err(format!(
                "virtiofsd socket {} did not appear within 5s",
                cfg.virtiofs_socket
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(sock);
    outcome?;
    Ok(VirtiofsSmoke {
        pid,
        socket: cfg.virtiofs_socket.clone(),
        shared_dir: cfg.shared_dir.clone(),
        argv,
    })
}

/// Read one value back out of REGF hive bytes with the in-tree
/// nk-registry reader (`Regf::parse` + `read_value`, the same
/// look-up a boot loader makes). `key_path` is `\\`-separated from
/// the hive root. Missing key/value and malformed hives are exact
/// errors. Returns the raw value data bytes.
pub fn read_regf_value(bytes: &[u8], key_path: &str, value_name: &str) -> Result<Vec<u8>> {
    use rt_nk_registry::regf::{Lookup, Regf};
    assert_regf(bytes, "read-regf input")?;
    let regf = Regf::parse(bytes).map_err(|e| format!("REGF parse: {e:?}"))?;
    let parts: Vec<&str> = key_path
        .trim_matches('\\')
        .split('\\')
        .filter(|c| !c.is_empty())
        .collect();
    let mut buf = vec![0u8; 65536];
    match regf.read_value(&parts, value_name, &mut buf) {
        Ok(n) => {
            buf.truncate(n);
            Ok(buf)
        }
        Err(Lookup::NoKey) => Err(format!("key '{key_path}' not in hive")),
        Err(Lookup::NoValue) => Err(format!(
            "value '{value_name}' not under key '{key_path}'"
        )),
        Err(Lookup::TooLong(n)) => Err(format!(
            "value '{value_name}' is {n} bytes, over the 65536 read buffer"
        )),
        Err(Lookup::Bad(e)) => Err(format!("REGF read: {e:?}")),
    }
}

/// Manifest line provisioning the guest Mono RuntimePath into a
/// REGF hive: `HKCU\\Software\\Wine\\Mono\\RuntimePath` as the
/// guest sees it through the virtio-fs `Z:` share. Feed to
/// [`provision_regf`]; verify with [`read_regf_value`] under
/// `Software\\Wine\\Mono`.
pub fn mono_runtime_path_manifest(cfg: &Config) -> String {
    format!(
        "Software\\Wine\\Mono\\RuntimePath = sz:{}\n",
        cfg.mono_runtime_path_guest()
    )
}

/// Spawn QEMU, fail-closed on a missing binary. Caller owns the
/// child; `up` records its pid in run-state.json.
pub fn spawn_qemu(cfg: &Config) -> Result<Child> {
    let argv = qemu_argv(cfg);
    let bin = find_binary(&cfg.qemu_binary).ok_or_else(|| {
        format!(
            "qemu not found: searched PATH for '{}' (install qemu-system-x86_64 or set [qemu] binary in nk-stack.toml)",
            cfg.qemu_binary
        )
    })?;
    if let Some(parent) = Path::new(&cfg.serial_log).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    Command::new(&bin)
        .args(&argv[1..])
        .spawn()
        .map_err(|e| io_err(&format!("spawn {}", bin.display()), e))
}

// ---------------------------------------------------------------- Wine prefix

/// Host-side Wine prefix provisioning plan (SDD Phase 3). Host Wine
/// only *provisions* the prefix + Mono payload; the .NET app runs
/// in the NK guest from `Z:` (SDD 3.4). The plan is data until
/// `provision-prefix --execute` runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixPlan {
    pub prefix_path: String,
    /// `wineboot --init` argv.
    pub wineboot_argv: Vec<String>,
    /// Environment for every provisioning command.
    pub env: Vec<(String, String)>,
    /// `wine reg add HKCU\Software\Wine\Mono /v RuntimePath ...` argv.
    pub mono_reg_argv: Vec<String>,
    pub mono_runtime_path_guest: String,
    pub steps: Vec<String>,
}

pub fn prefix_plan(cfg: &Config) -> PrefixPlan {
    let guest = cfg.mono_runtime_path_guest();
    PrefixPlan {
        prefix_path: cfg.prefix_path.clone(),
        wineboot_argv: vec!["wineboot".into(), "--init".into()],
        env: vec![
            ("WINEPREFIX".into(), cfg.prefix_path.clone()),
            ("WINEDEBUG".into(), "-all".into()),
        ],
        mono_reg_argv: vec![
            "wine".into(),
            "reg".into(),
            "add".into(),
            r"HKCU\Software\Wine\Mono".into(),
            "/v".into(),
            "RuntimePath".into(),
            "/t".into(),
            "REG_SZ".into(),
            "/d".into(),
            guest.clone(),
            "/f".into(),
        ],
        mono_runtime_path_guest: guest,
        steps: vec![
            format!("mkdir -p {}", cfg.prefix_path),
            format!("WINEPREFIX={} wineboot --init", cfg.prefix_path),
            format!(
                "install Wine Mono {} payload under {}/share/wine/mono/ (mono_install={})",
                cfg.mono_version, cfg.prefix_path, cfg.mono_install
            ),
            format!(
                r"set HKCU\Software\Wine\Mono RuntimePath = {} (guest Z: path)",
                cfg.mono_runtime_path_guest()
            ),
            "NEVER mount Wine user.reg/system.reg (text) into NK as REGF hives (R-04)".into(),
        ],
    }
}

/// Guard: Wine/Windows `.reg` TEXT must never be treated as a REGF
/// hive. Checks the known text headers.
pub fn reject_wine_reg_as_regf(bytes: &[u8], label: &str) -> Result<()> {
    let head: String = bytes
        .iter()
        .take(64)
        .map(|b| *b as char)
        .collect::<String>()
        .to_ascii_uppercase();
    for marker in ["WINE REGISTRY", "REGEDIT4", "WINDOWS REGISTRY EDITOR"] {
        if head.contains(marker) {
            return Err(format!(
                "{label} is .reg TEXT ('{marker}...'), not a REGF hive; refusing to mount it into NK (SDD R-04)"
            ));
        }
    }
    Ok(())
}

/// Assert real REGF bytes: `regf` signature + parseable base block
/// (vendored nk-registry reader). The anti-fake check for
/// provision-regf output.
pub fn assert_regf(bytes: &[u8], label: &str) -> Result<()> {
    reject_wine_reg_as_regf(bytes, label)?;
    if bytes.len() < 4 || &bytes[0..4] != b"regf" {
        return Err(format!(
            "{label} is NOT REGF: missing 'regf' signature (first bytes: {:?}); refusing to claim it is a hive",
            &bytes[..bytes.len().min(8)]
        ));
    }
    rt_nk_registry::regf::Regf::parse(bytes)
        .map_err(|e| format!("{label} has regf signature but does not parse: {e:?}"))?;
    Ok(())
}

/// Read a hive file's head and refuse Wine .reg text in hive clothing.
pub fn ensure_hive_file_not_wine_reg(path: &Path) -> Result<()> {
    let bytes = fs::read(path).map_err(|e| io_err(&format!("read {}", path.display()), e))?;
    assert_regf(&bytes, &path.display().to_string())
}

// ---------------------------------------------------------------- profile lock

/// Single-writer lock for the virtualized profile (SDD Phase 4/6):
/// `create_new` lockfile holding the holder pid. A second acquire
/// fails with the holder's recorded pid; release removes the file.
/// Drop releases if still owned.
pub struct ProfileLock {
    path: PathBuf,
    released: bool,
}

impl ProfileLock {
    pub fn acquire(profile_dir: &Path) -> Result<ProfileLock> {
        fs::create_dir_all(profile_dir)
            .map_err(|e| io_err(&format!("create profile dir {}", profile_dir.display()), e))?;
        let path = profile_dir.join("profile.lock");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    let holder = fs::read_to_string(&path).unwrap_or_else(|_| "<unreadable>".into());
                    format!(
                        "profile is locked by another writer ({}: {}); single-writer rule, refusing",
                        path.display(),
                        holder.trim()
                    )
                } else {
                    io_err(&format!("create lock {}", path.display()), e)
                }
            })?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        writeln!(f, "pid={} acquired_unix={}", std::process::id(), now)
            .map_err(|e| io_err("write lockfile", e))?;
        Ok(ProfileLock {
            path,
            released: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Rewrite the holder pid (e.g. `up` hands the lock to QEMU).
    pub fn set_holder_pid(&self, pid: u32) -> Result<()> {
        fs::write(&self.path, format!("pid={pid} holder=qemu\n"))
            .map_err(|e| io_err("rewrite lockfile holder", e))
    }

    pub fn release(mut self) -> Result<()> {
        self.released = true;
        fs::remove_file(&self.path).map_err(|e| io_err("remove lockfile", e))
    }
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        if !self.released {
            let _ = fs::remove_file(&self.path);
        }
    }
}

// ---------------------------------------------------------------- snapshot / restore

/// Copy a profile tree to a snapshot dir. Refuses overlapping
/// src/dest and a non-empty existing dest. Contents only (not
/// perms/timestamps); symlinks are refused rather than followed.
pub fn snapshot_profile(src: &Path, dest: &Path) -> Result<u64> {
    if !src.is_dir() {
        return Err(format!(
            "snapshot source '{}' is not a directory",
            src.display()
        ));
    }
    let (s, d) = (normalize(&absolutize(src)), normalize(&absolutize(dest)));
    if s == d || d.starts_with(&s) || s.starts_with(&d) {
        return Err(format!(
            "snapshot dest '{}' overlaps source '{}'; refusing",
            dest.display(),
            src.display()
        ));
    }
    if dest.exists()
        && fs::read_dir(dest)
            .map(|mut r| r.next().is_some())
            .unwrap_or(true)
    {
        return Err(format!(
            "snapshot dest '{}' exists and is not empty; refusing to overwrite",
            dest.display()
        ));
    }
    copy_tree(src, dest)
}

/// Restore a snapshot over the profile dir: clears the profile
/// contents (keeping the dir itself) then copies the snapshot in.
/// Caller must hold the profile lock (CLI does).
pub fn restore_profile(snapshot: &Path, profile_dir: &Path) -> Result<u64> {
    if !snapshot.is_dir() {
        return Err(format!(
            "snapshot '{}' does not exist or is not a directory",
            snapshot.display()
        ));
    }
    let (s, d) = (
        normalize(&absolutize(snapshot)),
        normalize(&absolutize(profile_dir)),
    );
    if s == d || d.starts_with(&s) || s.starts_with(&d) {
        return Err("restore snapshot/profile overlap; refusing".into());
    }
    fs::create_dir_all(profile_dir)
        .map_err(|e| io_err(&format!("create {}", profile_dir.display()), e))?;
    for entry in fs::read_dir(profile_dir)
        .map_err(|e| io_err(&format!("read {}", profile_dir.display()), e))?
    {
        let entry = entry.map_err(|e| io_err("read profile entry", e))?;
        let p = entry.path();
        if p.file_name().map(|n| n == "profile.lock").unwrap_or(false) {
            continue; // the lock we hold survives the restore
        }
        remove_any(&p)?;
    }
    copy_tree(snapshot, profile_dir)
}

fn absolutize(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(p)
    }
}

fn remove_any(p: &Path) -> Result<()> {
    let md = fs::symlink_metadata(p).map_err(|e| io_err(&format!("stat {}", p.display()), e))?;
    if md.is_dir() && !md.file_type().is_symlink() {
        fs::remove_dir_all(p).map_err(|e| io_err(&format!("remove {}", p.display()), e))
    } else {
        fs::remove_file(p).map_err(|e| io_err(&format!("remove {}", p.display()), e))
    }
}

fn copy_tree(src: &Path, dest: &Path) -> Result<u64> {
    copy_tree_inner(src, dest, true)
}

fn copy_tree_inner(src: &Path, dest: &Path, top: bool) -> Result<u64> {
    fs::create_dir_all(dest).map_err(|e| io_err(&format!("create {}", dest.display()), e))?;
    let mut files = 0u64;
    for entry in fs::read_dir(src).map_err(|e| io_err(&format!("read {}", src.display()), e))? {
        let entry = entry.map_err(|e| io_err("read dir entry", e))?;
        // The live single-writer lock is not profile data: never
        // snapshot it, never restore over the lock we hold.
        if top && entry.file_name() == "profile.lock" {
            continue;
        }
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let md = fs::symlink_metadata(&from)
            .map_err(|e| io_err(&format!("stat {}", from.display()), e))?;
        if md.file_type().is_symlink() {
            return Err(format!(
                "refusing to copy symlink '{}' in profile tree",
                from.display()
            ));
        }
        if md.is_dir() {
            files += copy_tree_inner(&from, &to, false)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|e| io_err(&format!("copy {} -> {}", from.display(), to.display()), e))?;
            files += 1;
        }
    }
    Ok(files)
}

// ---------------------------------------------------------------- provision-regf

/// Build real REGF hive bytes from a manifest, using the vendored
/// nk-registry writer (`save::save`, REGF v1.5) — found in-tree at
/// `third_party/nk-registry`, the same dep registry-deep uses, so
/// no .reg-text fallback is needed. Two input shapes:
/// - NK overlay manifest (`key <path>` / `value <name> <type> <data>`
///   lines): parsed/applied by the donor's own manifest code.
/// - `key=value` lines: `Software\Foo\Bar = data` sets value `Bar`
///   under key `Software\Foo`; `@` as the last component is the
///   default value. Types: bare/`sz:` string, `expand_sz:`,
///   `dword:<n>`, `qword:<n>`, `multi_sz:a;b;c`. `#` comments.
/// Output is verified with [`assert_regf`] before returning.
pub fn provision_regf(manifest_text: &str) -> Result<Vec<u8>> {
    use rt_nk_registry::{manifest, save, Hive};

    let mut hive = Hive::new();
    let root = hive.root().map_err(|e| format!("hive root: {e:?}"))?;

    let is_nk_manifest = manifest_text.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("key ") || l.starts_with("keys ") || l.starts_with("value ")
    });

    if is_nk_manifest {
        let ops = manifest::parse(manifest_text.as_bytes())
            .map_err(|e| format!("nk manifest parse: {e}"))?;
        if ops.is_empty() {
            return Err("manifest describes no keys; refusing to write an empty hive".into());
        }
        manifest::apply(&mut hive, root, &ops, 0)
            .map_err(|e| format!("nk manifest apply: {e:?}"))?;
    } else {
        let mut count = 0usize;
        for (i, raw) in manifest_text.lines().enumerate() {
            let line_no = i + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let (lhs, rhs) = line
                .split_once('=')
                .ok_or_else(|| format!("line {line_no}: expected Key\\Path\\ValueName = data"))?;
            let lhs = lhs.trim().trim_start_matches('\\');
            let rhs = rhs.trim();
            let (key_path, value_name) = match lhs.rsplit_once('\\') {
                Some((k, v)) => (k, v),
                None => ("", lhs),
            };
            if value_name.is_empty() {
                return Err(format!("line {line_no}: empty value name"));
            }
            let value_name = if value_name == "@" { "" } else { value_name };
            // Hive::create makes only the last component; walk down.
            let mut key = root;
            if !key_path.is_empty() {
                for comp in key_path.split('\\') {
                    if comp.is_empty() {
                        return Err(format!("line {line_no}: empty key component in '{lhs}'"));
                    }
                    key = hive
                        .create(key, &utf16(comp))
                        .map_err(|e| format!("line {line_no}: create key '{comp}': {e:?}"))?
                        .0;
                }
            }
            let (kind, data) =
                parse_typed_value(rhs).map_err(|e| format!("line {line_no}: {e}"))?;
            hive.set_value(key, &utf16(value_name), kind, &data)
                .map_err(|e| format!("line {line_no}: set value: {e:?}"))?;
            count += 1;
        }
        if count == 0 {
            return Err("manifest has no key=value lines; refusing to write an empty hive".into());
        }
    }

    let bytes = save::save(&hive, root, 1).map_err(|e| format!("REGF save: {e:?}"))?;
    assert_regf(&bytes, "provision-regf output")?;
    Ok(bytes)
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn utf16_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn parse_typed_value(rhs: &str) -> Result<(u32, Vec<u8>)> {
    // REG_SZ=1, REG_EXPAND_SZ=2, REG_DWORD=4, REG_MULTI_SZ=7, REG_QWORD=11
    if let Some(v) = rhs.strip_prefix("dword:") {
        let n = parse_int(v.trim())?;
        let n = u32::try_from(n).map_err(|_| format!("dword out of range: {v}"))?;
        Ok((4, n.to_le_bytes().to_vec()))
    } else if let Some(v) = rhs.strip_prefix("qword:") {
        Ok((11, parse_int(v.trim())?.to_le_bytes().to_vec()))
    } else if let Some(v) = rhs.strip_prefix("expand_sz:") {
        Ok((2, utf16_bytes(v)))
    } else if let Some(v) = rhs.strip_prefix("multi_sz:") {
        let mut data = Vec::new();
        for part in v.split(';') {
            data.extend(utf16_bytes(part));
        }
        data.extend([0u8, 0]);
        Ok((7, data))
    } else if let Some(v) = rhs.strip_prefix("sz:") {
        Ok((1, utf16_bytes(v)))
    } else {
        Ok((1, utf16_bytes(rhs)))
    }
}

fn parse_int(v: &str) -> Result<u64> {
    if let Some(hex) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|_| format!("bad integer '{v}'"))
    } else {
        v.parse::<u64>().map_err(|_| format!("bad integer '{v}'"))
    }
}

/// Write a provisioned hive, refusing a `.reg` output name (that
/// extension means text; real REGF under it would be a mislabel)
/// and refusing to overwrite an existing file.
pub fn write_regf_file(manifest_text: &str, out: &Path) -> Result<usize> {
    if out
        .extension()
        .map(|e| e.eq_ignore_ascii_case("reg"))
        .unwrap_or(false)
    {
        return Err(format!(
            "refusing to write REGF hive bytes to '{}': .reg means registry TEXT; name it .hiv (NOT-REGF label guard)",
            out.display()
        ));
    }
    let bytes = provision_regf(manifest_text)?;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| io_err(&format!("create {}", out.display()), e))?;
    f.write_all(&bytes)
        .map_err(|e| io_err(&format!("write {}", out.display()), e))?;
    Ok(bytes.len())
}

// ---------------------------------------------------------------- check-registry

/// Registry gate probe over the NK donor tree (SDD Phase 4 gate /
/// Risk R-01): does NK expose NtLoadKeyEx (per-user hive mount),
/// CmRegisterCallback (kernel registry-filter callbacks UE-V might
/// need), and the boot OVERLAY hive?
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryGate {
    pub tree: String,
    pub nt_load_key_ex_hits: usize,
    pub nt_load_key_ex_implemented: bool,
    pub cm_register_callback_hits: usize,
    /// Hits outside `ledger/` (i.e. real code, not the import ledger).
    pub cm_register_callback_code_hits: usize,
    pub overlay_hits: usize,
    pub overlay_boot_path: bool,
}

impl RegistryGate {
    /// UE-V kernel-mode virtual store needs registry callbacks.
    pub fn kernel_callback_gate_open(&self) -> bool {
        self.cm_register_callback_code_hits > 0
    }
    /// Isolated per-user hive mount path.
    pub fn isolated_hive_gate_open(&self) -> bool {
        self.nt_load_key_ex_implemented
    }

    pub fn report(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("check-registry: NK donor tree {}\n", self.tree));
        s.push_str(&format!(
            "  NtLoadKeyEx: {} hits, syscall table Implemented: {}\n",
            self.nt_load_key_ex_hits,
            if self.nt_load_key_ex_implemented {
                "yes"
            } else {
                "no"
            }
        ));
        s.push_str(&format!(
            "  CmRegisterCallback: {} hits ({} in code, {} ledger-only)\n",
            self.cm_register_callback_hits,
            self.cm_register_callback_code_hits,
            self.cm_register_callback_hits - self.cm_register_callback_code_hits
        ));
        s.push_str(&format!(
            "  OVERLAY: {} hits, boot path \\\\NK\\\\OVERLAY: {}\n",
            self.overlay_hits,
            if self.overlay_boot_path { "yes" } else { "no" }
        ));
        if self.kernel_callback_gate_open() {
            s.push_str("  GATE: registry filter callbacks present in code; UE-V kernel-mode virtual store may proceed to Phase 4 probes (still unproven until run)\n");
        } else {
            s.push_str("  R-01 SOURCE GAP: no CmRegisterCallback in NK code (ledger listing only) — kernel-mode virtual-store shape cannot hook NK today; UE-V itself is template/.pkgx apply-capture via agent service and needs no registry callback (see lx-services/nk-uev/GATE.md), so the UE-V gate passes user-mode\n");
        }
        if self.isolated_hive_gate_open() {
            s.push_str("  GATE OPEN: NtLoadKeyEx implemented — isolated per-user hive mount (\\Registry\\User\\<SID>) is the available UE-V path; merged-read virtual store remains UNPROVEN\n");
        } else {
            s.push_str("  GATE BLOCKED: NtLoadKeyEx not implemented in syscall table\n");
        }
        s
    }
}

pub fn check_registry(tree: &Path) -> Result<RegistryGate> {
    if !tree.is_dir() {
        return Err(format!(
            "NK donor tree '{}' not found (pass --nk-tree <path to donors/code/jgarzik-nk>)",
            tree.display()
        ));
    }
    let mut gate = RegistryGate {
        tree: tree.display().to_string(),
        nt_load_key_ex_hits: 0,
        nt_load_key_ex_implemented: false,
        cm_register_callback_hits: 0,
        cm_register_callback_code_hits: 0,
        overlay_hits: 0,
        overlay_boot_path: false,
    };
    let mut stack = vec![tree.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name != "target" && name != ".git" {
                    stack.push(p);
                }
                continue;
            }
            let ext = p.extension().map(|e| e.to_string_lossy().to_string());
            if !matches!(ext.as_deref(), Some("rs") | Some("md") | Some("txt")) {
                continue;
            }
            let text = match fs::read_to_string(&p) {
                Ok(t) => t,
                Err(_) => continue,
            };
            gate.nt_load_key_ex_hits += text.matches("NtLoadKeyEx").count();
            if text.contains("Implemented, NtLoadKeyEx") {
                gate.nt_load_key_ex_implemented = true;
            }
            let cm = text.matches("CmRegisterCallback").count();
            gate.cm_register_callback_hits += cm;
            let in_ledger = p.components().any(|c| c.as_os_str() == "ledger");
            if !in_ledger {
                gate.cm_register_callback_code_hits += cm;
            }
            gate.overlay_hits += text.matches("OVERLAY").count();
            if text.contains(r"\\NK\\OVERLAY") || text.contains(r"\NK\OVERLAY") {
                gate.overlay_boot_path = true;
            }
        }
    }
    Ok(gate)
}


// ---------------------------------------------------------------- launch plan

/// Launch-plan glue at the loader seam: run Microsoft appcompat
/// (SDB) matching for one exe and emit the fix plan the
/// loader/NekoNT path would apply, merged with any
/// `AppCompatFlags\Layers` override value, exactly the merge
/// Windows does. PLAN-LEVEL ONLY: this computes and records the
/// plan; in-process shim application (hooking APIs inside the
/// loaded exe) is NOT done here and is not claimed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchPlanRequest {
    /// Exe path or bare name; matching uses the base name.
    pub exe: String,
    pub size: Option<u32>,
    pub checksum: Option<u32>,
    pub pe_checksum: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub exe: String,
    /// App names from SDB entries that matched (empty = no match).
    pub matched_apps: Vec<String>,
    /// Compatibility-mode layers that applied, as stored.
    pub layers: Vec<String>,
    /// Fixes to apply, SDB first then Layers overrides, deduped.
    pub fixes: Vec<appcompat_shims::fixes::Fix>,
    pub sdb_used: bool,
}

impl LaunchPlan {
    pub fn matched(&self) -> bool {
        !self.matched_apps.is_empty()
    }
    pub fn report(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("launch-plan: {}\n", self.exe));
        out.push_str(&format!(
            "sdb: {}\n",
            if self.sdb_used { "matched against supplied .sdb" } else { "none supplied" }
        ));
        if self.matched() {
            out.push_str(&format!("matched apps: {}\n", self.matched_apps.join(", ")));
        } else {
            out.push_str("matched apps: none\n");
        }
        if !self.layers.is_empty() {
            out.push_str(&format!("layers: {}\n", self.layers.join(" ")));
        }
        if self.fixes.is_empty() {
            out.push_str("fixes: none (empty plan; loader applies nothing)\n");
        } else {
            out.push_str("fixes (plan-level; in-process shim application NOT done):\n");
            for f in &self.fixes {
                out.push_str(&format!("  {} {} -> {}", f.kind, f.name, f.action));
                if let Some(cmd) = &f.command_line {
                    out.push_str(&format!(" [{cmd}]"));
                }
                out.push('\n');
            }
        }
        out
    }
    pub fn to_json(&self) -> String {
        let fixes: Vec<String> = self
            .fixes
            .iter()
            .map(|f| {
                format!(
                    "{{\"kind\": \"{}\", \"name\": \"{}\", \"action\": \"{}\"}}",
                    f.kind,
                    json_escape(&f.name),
                    json_escape(&f.action.to_string())
                )
            })
            .collect();
        format!(
            "{{\n  \"exe\": \"{}\",\n  \"sdb_used\": {},\n  \"matched_apps\": {},\n  \"layers\": {},\n  \"fixes\": [{}],\n  \"application\": \"plan-level only; in-process shim application not done\"\n}}\n",
            json_escape(&self.exe),
            self.sdb_used,
            json_str_array(&self.matched_apps),
            json_str_array(&self.layers),
            fixes.join(", ")
        )
    }
    /// Record the plan in the state dir; `status` surfaces it.
    pub fn write(&self, state_dir: &Path) -> Result<PathBuf> {
        fs::create_dir_all(state_dir)
            .map_err(|e| io_err(&format!("create state dir {}", state_dir.display()), e))?;
        let path = state_dir.join("launch-plan.json");
        fs::write(&path, self.to_json())
            .map_err(|e| io_err(&format!("write {}", path.display()), e))?;
        Ok(path)
    }
    pub fn read_json(state_dir: &Path) -> Result<Option<String>> {
        let path = state_dir.join("launch-plan.json");
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&format!("read {}", path.display()), e)),
        }
    }
}

/// Compute the launch plan. A malformed SDB fails closed (Err,
/// no plan): applying fixes from a database we could not parse
/// is worse than refusing. No SDB and no Layers value is a
/// valid empty plan, not an error.
pub fn launch_plan(
    req: &LaunchPlanRequest,
    sdb_bytes: Option<&[u8]>,
    layers_value: Option<&str>,
) -> Result<LaunchPlan> {
    if req.exe.trim().is_empty() {
        return Err("launch-plan needs an exe path/name".into());
    }
    let mut matched_apps = Vec::new();
    let mut layers: Vec<String> = Vec::new();
    let mut fixes = Vec::new();
    if let Some(bytes) = sdb_bytes {
        let sdb = appcompat_shims::Sdb::parse(bytes)
            .map_err(|e| format!("appcompat SDB parse failed (fail closed, no plan): {e:?}"))?;
        let mut id = appcompat_shims::matcher::ExeIdentity::named(req.exe.clone());
        id.size = req.size;
        id.checksum = req.checksum;
        id.pe_checksum = req.pe_checksum;
        for m in appcompat_shims::matcher::match_exe(&sdb, &id) {
            matched_apps.push(m.app_name.unwrap_or_else(|| m.exe_name.clone()));
            for l in m.layers {
                if !layers.contains(&l) {
                    layers.push(l);
                }
            }
            fixes = appcompat_shims::matcher::merge_fixes(fixes, m.fixes);
        }
    }
    if let Some(value) = layers_value {
        let overrides = appcompat_shims::matcher::parse_layers_value(value);
        for f in &overrides {
            if f.kind == appcompat_shims::fixes::FixKind::Layer && !layers.contains(&f.name) {
                layers.push(f.name.clone());
            }
        }
        fixes = appcompat_shims::matcher::merge_fixes(fixes, overrides);
    }
    Ok(LaunchPlan {
        exe: req.exe.clone(),
        matched_apps,
        layers,
        fixes,
        sdb_used: sdb_bytes.is_some(),
    })
}

// ------------------------------------------------- launch-plan consumption
//
// The loader seam, consuming half: `launch-plan` (above) records
// launch-plan.json; this reads it back at launch time and turns it
// into glue-level environment tags for the donor ntlayer process.
// Env names (documented contract, membrane):
//   __COMPAT_LAYER          space-joined layers; the real Windows
//                           apphelp env var, so genuine apphelp in
//                           the payload sees Microsoft's own layers
//   RT_SHIM_EXE             exe base name the plan applied to
//   RT_SHIM_LAYERS          space-joined layers
//   RT_SHIM_FIXES           comma-joined kind:name, plan order
//   RT_SHIM_ACTIONS         comma-joined action tags, deduped
//   RT_SHIM_VERSION_LIE     version-lie detail(s), comma-joined
//   RT_SHIM_ADMIN_SPOOF=1   admin-spoof action present
//   RT_SHIM_ELEVATE=1       elevate action present
//   RT_SHIM_RUN_AS_INVOKER=1, RT_SHIM_FILE_VIRTUALIZE=1,
//   RT_SHIM_REGISTRY_VIRTUALIZE=1, RT_SHIM_DPI_AWARE=1,
//   RT_SHIM_DPI_UNAWARE=1, RT_SHIM_GDI_DPI_SCALING=1,
//   RT_SHIM_DISABLE_FULLSCREEN_OPTIMIZATIONS=1,
//   RT_SHIM_DISABLE_THEMES=1, RT_SHIM_DISABLE_DWM=1,
//   RT_SHIM_LEGACY_COLOR_MANAGEMENT=1,
//   RT_SHIM_SINGLE_PROC_AFFINITY=1, RT_SHIM_HEAP_EMULATION=1,
//   RT_SHIM_MEMORY_STATUS_LIE=1   (same pattern, =1 when present)
//   RT_SHIM_VIRTUALIZE      virtualize(...) detail(s), comma-joined
//   RT_SHIM_COLOR_DEPTH     e.g. 8-bit; RT_SHIM_RESOLUTION e.g. 640x480
//   RT_SHIM_UNKNOWN_FIXES   names whose action is unknown(preserved)
// Nothing here hooks APIs inside the exe: in-process shim
// application is still NOT done. These tags are what the loader /
// ntlayer glue can see and act on; claiming more would be a lie.
//
// Fail-closed rules: a present-but-malformed plan (bad JSON, wrong
// types, unknown keys/kinds/actions, duplicate keys, trailing
// garbage) is an Err and the caller must not launch. A missing
// plan file, or a plan recorded for a different exe base name
// (case-insensitive), is an empty applied plan: no env tags, the
// launch proceeds exactly as it did before shims existed.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedFix {
    pub kind: String,
    pub name: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedLaunchPlan {
    /// Exe the caller asked to launch, as given.
    pub exe: String,
    /// Exe recorded in the plan file; None = no plan file.
    pub plan_exe: Option<String>,
    /// True when the plan was recorded for this exe base name.
    pub applies: bool,
    pub matched_apps: Vec<String>,
    pub layers: Vec<String>,
    pub fixes: Vec<AppliedFix>,
    /// Glue env tags to set on the ntlayer process (empty = none).
    pub env: Vec<(String, String)>,
}

impl AppliedLaunchPlan {
    pub fn empty(exe: &str, plan_exe: Option<String>) -> AppliedLaunchPlan {
        AppliedLaunchPlan {
            exe: exe.to_string(),
            plan_exe,
            applies: false,
            matched_apps: Vec::new(),
            layers: Vec::new(),
            fixes: Vec::new(),
            env: Vec::new(),
        }
    }
    pub fn report(&self) -> String {
        let mut out = String::new();
        match (&self.plan_exe, self.applies) {
            (None, _) => out.push_str(&format!(
                "launch-plan: none recorded for {} (empty plan, no shim env)\n",
                self.exe
            )),
            (Some(p), false) => out.push_str(&format!(
                "launch-plan: recorded for {p}, not {} (empty plan, no shim env)\n",
                self.exe
            )),
            (Some(p), true) => {
                out.push_str(&format!("launch-plan: applies to {p}\n"));
                if !self.matched_apps.is_empty() {
                    out.push_str(&format!(
                        "matched apps: {}\n",
                        self.matched_apps.join(", ")
                    ));
                }
                if self.env.is_empty() {
                    out.push_str("shim env: none (matched exe, empty fix list)\n");
                } else {
                    out.push_str("shim env (glue tags; in-process shim application NOT done):\n");
                    for (k, v) in &self.env {
                        out.push_str(&format!("  {k}={v}\n"));
                    }
                }
            }
        }
        out
    }
}

pub fn exe_base_name(exe: &str) -> &str {
    let trimmed = exe.trim().trim_end_matches(['\\', '/']);
    match trimmed.rfind(['\\', '/']) {
        Some(i) => &trimmed[i + 1..],
        None => trimmed,
    }
}

/// Strict JSON value parser (std-only) for our own plan file.
/// Anything it cannot parse exactly is malformed, fail closed.
#[derive(Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num,
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

struct JsonParser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while matches!(self.chars.peek(), Some(c) if c.is_whitespace()) {
            self.chars.next();
        }
    }
    fn expect(&mut self, want: char) -> Result<()> {
        self.ws();
        match self.chars.next() {
            Some(c) if c == want => Ok(()),
            other => Err(format!(
                "launch-plan.json malformed: expected '{want}', got {other:?} (fail closed)"
            )),
        }
    }
    fn value(&mut self) -> Result<Json> {
        self.depth += 1;
        if self.depth > 32 {
            return Err("launch-plan.json malformed: nesting too deep (fail closed)".into());
        }
        self.ws();
        let out = match self.chars.peek() {
            Some('{') => {
                self.chars.next();
                let mut obj: Vec<(String, Json)> = Vec::new();
                self.ws();
                if self.chars.peek() == Some(&'}') {
                    self.chars.next();
                } else {
                    loop {
                        let key = match self.value()? {
                            Json::Str(s) => s,
                            _ => {
                                return Err(
                                    "launch-plan.json malformed: object key not a string (fail closed)"
                                        .into(),
                                )
                            }
                        };
                        if obj.iter().any(|(k, _)| *k == key) {
                            return Err(format!(
                                "launch-plan.json malformed: duplicate key '{key}' (fail closed)"
                            ));
                        }
                        self.expect(':')?;
                        let val = self.value()?;
                        obj.push((key, val));
                        self.ws();
                        match self.chars.next() {
                            Some(',') => continue,
                            Some('}') => break,
                            other => {
                                return Err(format!(
                                    "launch-plan.json malformed: expected ',' or '}}', got {other:?} (fail closed)"
                                ))
                            }
                        }
                    }
                }
                Json::Obj(obj)
            }
            Some('[') => {
                self.chars.next();
                let mut arr = Vec::new();
                self.ws();
                if self.chars.peek() == Some(&']') {
                    self.chars.next();
                } else {
                    loop {
                        arr.push(self.value()?);
                        self.ws();
                        match self.chars.next() {
                            Some(',') => continue,
                            Some(']') => break,
                            other => {
                                return Err(format!(
                                    "launch-plan.json malformed: expected ',' or ']', got {other:?} (fail closed)"
                                ))
                            }
                        }
                    }
                }
                Json::Arr(arr)
            }
            Some('"') => Json::Str(self.string()?),
            Some('t') => self.literal("true", Json::Bool(true))?,
            Some('f') => self.literal("false", Json::Bool(false))?,
            Some('n') => self.literal("null", Json::Null)?,
            Some(c) if *c == '-' || c.is_ascii_digit() => {
                // Numbers never appear in the plan schema; consume a
                // well-formed one so schema validation rejects it.
                let mut seen_digit = false;
                while matches!(self.chars.peek(), Some(c) if c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')) {
                    if self.chars.peek().unwrap().is_ascii_digit() {
                        seen_digit = true;
                    }
                    self.chars.next();
                }
                if !seen_digit {
                    return Err("launch-plan.json malformed: bad number (fail closed)".into());
                }
                Json::Num
            }
            other => {
                return Err(format!(
                    "launch-plan.json malformed: unexpected {other:?} (fail closed)"
                ))
            }
        };
        self.depth -= 1;
        Ok(out)
    }
    fn literal(&mut self, word: &str, val: Json) -> Result<Json> {
        for want in word.chars() {
            if self.chars.next() != Some(want) {
                return Err(format!(
                    "launch-plan.json malformed: bad literal, wanted {word} (fail closed)"
                ));
            }
        }
        Ok(val)
    }
    fn string(&mut self) -> Result<String> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            match self.chars.next() {
                None => {
                    return Err(
                        "launch-plan.json malformed: unterminated string (fail closed)".into(),
                    )
                }
                Some('"') => return Ok(out),
                Some('\\') => match self.chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('b') => out.push('\u{0008}'),
                    Some('f') => out.push('\u{000c}'),
                    Some('u') => {
                        let mut code: u32 = 0;
                        for _ in 0..4 {
                            let d = self.chars.next().and_then(|c| c.to_digit(16)).ok_or(
                                "launch-plan.json malformed: bad \\u escape (fail closed)",
                            )?;
                            code = code * 16 + d;
                        }
                        // Lone surrogates have no char; reject rather
                        // than guess (our writer never emits them).
                        out.push(char::from_u32(code).ok_or(
                            "launch-plan.json malformed: bad \\u codepoint (fail closed)",
                        )?);
                    }
                    _ => {
                        return Err(
                            "launch-plan.json malformed: bad escape (fail closed)".into()
                        )
                    }
                },
                Some(c) if (c as u32) < 0x20 => {
                    return Err(
                        "launch-plan.json malformed: control char in string (fail closed)"
                            .into(),
                    )
                }
                Some(c) => out.push(c),
            }
        }
    }
}

fn parse_json_strict(text: &str) -> Result<Json> {
    let mut p = JsonParser {
        chars: text.chars().peekable(),
        depth: 0,
    };
    let v = p.value()?;
    p.ws();
    if p.chars.next().is_some() {
        return Err("launch-plan.json malformed: trailing garbage (fail closed)".into());
    }
    Ok(v)
}

fn plan_err(msg: &str) -> String {
    format!("launch-plan.json malformed: {msg} (fail closed, not launching)")
}

fn json_obj<'a>(v: &'a Json, what: &str) -> Result<&'a [(String, Json)]> {
    match v {
        Json::Obj(o) => Ok(o),
        _ => Err(plan_err(&format!("{what} is not an object"))),
    }
}
fn json_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}
fn json_str(v: &Json, what: &str) -> Result<String> {
    match v {
        Json::Str(s) if !s.trim().is_empty() && !s.chars().any(|c| (c as u32) < 0x20) => {
            Ok(s.clone())
        }
        _ => Err(plan_err(&format!("{what} is not a non-empty string"))),
    }
}
fn json_parse_str_array(v: &Json, what: &str) -> Result<Vec<String>> {
    match v {
        Json::Arr(items) => items.iter().map(|i| json_str(i, what)).collect(),
        _ => Err(plan_err(&format!("{what} is not an array of strings"))),
    }
}

/// Action strings are exactly `ActionTag`'s Display output
/// (appcompat-shims fixes.rs). Anything else is a plan we do not
/// understand: refuse, never silently drop a fix Windows wanted.
fn validate_action(action: &str) -> Result<()> {
    const PLAIN: &[&str] = &[
        "admin-spoof",
        "elevate",
        "run-as-invoker",
        "file-virtualize",
        "registry-virtualize",
        "dpi-aware",
        "dpi-unaware",
        "gdi-dpi-scaling",
        "disable-fullscreen-optimizations",
        "disable-themes",
        "disable-dwm",
        "legacy-color-management",
        "single-proc-affinity",
        "heap-emulation",
        "memory-status-lie",
        "unknown(preserved)",
    ];
    if PLAIN.contains(&action) {
        return Ok(());
    }
    for prefix in ["version-lie(", "virtualize(", "color-depth(", "resolution("] {
        if let Some(rest) = action.strip_prefix(prefix) {
            if let Some(detail) = rest.strip_suffix(')') {
                if !detail.is_empty()
                    && !detail
                        .chars()
                        .any(|c| c.is_whitespace() || c == '(' || c == ')' || c == ',')
                {
                    return Ok(());
                }
            }
            return Err(plan_err(&format!("bad action '{action}'")));
        }
    }
    Err(plan_err(&format!("unknown action '{action}'")))
}

fn action_detail<'a>(action: &'a str, prefix: &str) -> Option<&'a str> {
    action
        .strip_prefix(prefix)
        .and_then(|r| r.strip_suffix(')'))
}

fn shim_env(exe: &str, layers: &[String], fixes: &[AppliedFix]) -> Vec<(String, String)> {
    if layers.is_empty() && fixes.is_empty() {
        return Vec::new();
    }
    let mut env: Vec<(String, String)> = Vec::new();
    let push = |env: &mut Vec<(String, String)>, k: &str, v: String| {
        if !env.iter().any(|(ek, _)| ek == k) {
            env.push((k.to_string(), v));
        }
    };
    if !layers.is_empty() {
        push(&mut env, "__COMPAT_LAYER", layers.join(" "));
    }
    push(&mut env, "RT_SHIM_EXE", exe_base_name(exe).to_string());
    if !layers.is_empty() {
        push(&mut env, "RT_SHIM_LAYERS", layers.join(" "));
    }
    if !fixes.is_empty() {
        push(
            &mut env,
            "RT_SHIM_FIXES",
            fixes
                .iter()
                .map(|f| format!("{}:{}", f.kind, f.name))
                .collect::<Vec<_>>()
                .join(","),
        );
        let mut actions: Vec<&str> = Vec::new();
        for f in fixes {
            if !actions.contains(&f.action.as_str()) {
                actions.push(&f.action);
            }
        }
        push(&mut env, "RT_SHIM_ACTIONS", actions.join(","));
    }
    // Per-action tags, in first-seen order.
    let mut details: Vec<(&str, Vec<String>)> = Vec::new();
    let add_detail = |details: &mut Vec<(&str, Vec<String>)>, key: &'static str, val: &str| {
        match details.iter_mut().find(|(k, _)| *k == key) {
            Some((_, vals)) => {
                // WINXPSP3 (layer) vs WinXPSP3 (VersionLie shim) is
                // the same lie twice; keep the first spelling only.
                if !vals.iter().any(|v| v.eq_ignore_ascii_case(val)) {
                    vals.push(val.to_string());
                }
            }
            None => details.push((key, vec![val.to_string()])),
        }
    };
    for f in fixes {
        let a = f.action.as_str();
        if let Some(d) = action_detail(a, "version-lie(") {
            add_detail(&mut details, "RT_SHIM_VERSION_LIE", d);
        } else if let Some(d) = action_detail(a, "virtualize(") {
            add_detail(&mut details, "RT_SHIM_VIRTUALIZE", d);
        } else if let Some(d) = action_detail(a, "color-depth(") {
            add_detail(&mut details, "RT_SHIM_COLOR_DEPTH", d);
        } else if let Some(d) = action_detail(a, "resolution(") {
            add_detail(&mut details, "RT_SHIM_RESOLUTION", d);
        } else if a == "unknown(preserved)" {
            add_detail(&mut details, "RT_SHIM_UNKNOWN_FIXES", &f.name);
        } else {
            let key = match a {
                "admin-spoof" => "RT_SHIM_ADMIN_SPOOF",
                "elevate" => "RT_SHIM_ELEVATE",
                "run-as-invoker" => "RT_SHIM_RUN_AS_INVOKER",
                "file-virtualize" => "RT_SHIM_FILE_VIRTUALIZE",
                "registry-virtualize" => "RT_SHIM_REGISTRY_VIRTUALIZE",
                "dpi-aware" => "RT_SHIM_DPI_AWARE",
                "dpi-unaware" => "RT_SHIM_DPI_UNAWARE",
                "gdi-dpi-scaling" => "RT_SHIM_GDI_DPI_SCALING",
                "disable-fullscreen-optimizations" => {
                    "RT_SHIM_DISABLE_FULLSCREEN_OPTIMIZATIONS"
                }
                "disable-themes" => "RT_SHIM_DISABLE_THEMES",
                "disable-dwm" => "RT_SHIM_DISABLE_DWM",
                "legacy-color-management" => "RT_SHIM_LEGACY_COLOR_MANAGEMENT",
                "single-proc-affinity" => "RT_SHIM_SINGLE_PROC_AFFINITY",
                "heap-emulation" => "RT_SHIM_HEAP_EMULATION",
                "memory-status-lie" => "RT_SHIM_MEMORY_STATUS_LIE",
                _ => continue, // validate_action already refused others
            };
            push(&mut env, key, "1".to_string());
        }
    }
    for (key, vals) in details {
        push(&mut env, key, vals.join(","));
    }
    env
}

/// Parse + schema-validate launch-plan.json text and apply it to
/// `exe`. Different exe base name = empty applied plan. Malformed
/// = Err (fail closed).
pub fn consume_launch_plan_json(text: &str, exe: &str) -> Result<AppliedLaunchPlan> {
    if exe_base_name(exe).is_empty() {
        return Err("launch needs an exe path/name".into());
    }
    let root = parse_json_strict(text)?;
    let obj = json_obj(&root, "plan")?;
    for (k, _) in obj {
        if !matches!(
            k.as_str(),
            "exe" | "sdb_used" | "matched_apps" | "layers" | "fixes" | "application"
        ) {
            return Err(plan_err(&format!("unknown key '{k}'")));
        }
    }
    let plan_exe = json_str(
        json_get(obj, "exe").ok_or_else(|| plan_err("missing 'exe'"))?,
        "exe",
    )?;
    if let Some(v) = json_get(obj, "sdb_used") {
        if !matches!(v, Json::Bool(_)) {
            return Err(plan_err("'sdb_used' is not a bool"));
        }
    }
    if let Some(v) = json_get(obj, "application") {
        json_str(v, "application")?;
    }
    let matched_apps = json_parse_str_array(
        json_get(obj, "matched_apps").ok_or_else(|| plan_err("missing 'matched_apps'"))?,
        "matched_apps[]",
    )?;
    let layers = json_parse_str_array(
        json_get(obj, "layers").ok_or_else(|| plan_err("missing 'layers'"))?,
        "layers[]",
    )?;
    for layer in &layers {
        if layer.chars().any(|c| c.is_whitespace()) {
            return Err(plan_err(&format!("layer '{layer}' contains whitespace")));
        }
    }
    let fixes_json = match json_get(obj, "fixes") {
        Some(Json::Arr(items)) => items,
        Some(_) => return Err(plan_err("'fixes' is not an array")),
        None => return Err(plan_err("missing 'fixes'")),
    };
    let mut fixes = Vec::new();
    for item in fixes_json {
        let fo = json_obj(item, "fixes[]")?;
        for (k, _) in fo {
            if !matches!(k.as_str(), "kind" | "name" | "action") {
                return Err(plan_err(&format!("unknown fix key '{k}'")));
            }
        }
        let kind = json_str(
            json_get(fo, "kind").ok_or_else(|| plan_err("fix missing 'kind'"))?,
            "fix kind",
        )?;
        if !matches!(kind.as_str(), "shim" | "flag" | "layer" | "patch") {
            return Err(plan_err(&format!("unknown fix kind '{kind}'")));
        }
        let name = json_str(
            json_get(fo, "name").ok_or_else(|| plan_err("fix missing 'name'"))?,
            "fix name",
        )?;
        if name.chars().any(|c| c.is_whitespace()) {
            return Err(plan_err(&format!("fix name '{name}' contains whitespace")));
        }
        let action = json_str(
            json_get(fo, "action").ok_or_else(|| plan_err("fix missing 'action'"))?,
            "fix action",
        )?;
        validate_action(&action)?;
        fixes.push(AppliedFix { kind, name, action });
    }
    // Schema is valid; only now decide applicability, so a malformed
    // plan refuses even when it was recorded for another exe.
    if !exe_base_name(&plan_exe).eq_ignore_ascii_case(exe_base_name(exe)) {
        return Ok(AppliedLaunchPlan::empty(exe, Some(plan_exe)));
    }
    let env = shim_env(exe, &layers, &fixes);
    Ok(AppliedLaunchPlan {
        exe: exe.to_string(),
        plan_exe: Some(plan_exe),
        applies: true,
        matched_apps,
        layers,
        fixes,
        env,
    })
}

/// Read `<state_dir>/launch-plan.json` for `exe`. Missing file =
/// empty applied plan; present-but-malformed = Err (fail closed).
pub fn consume_launch_plan(state_dir: &Path, exe: &str) -> Result<AppliedLaunchPlan> {
    consume_launch_plan_file(&state_dir.join("launch-plan.json"), exe)
}

pub fn consume_launch_plan_file(path: &Path, exe: &str) -> Result<AppliedLaunchPlan> {
    match fs::read_to_string(path) {
        Ok(text) => consume_launch_plan_json(&text, exe),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Ok(AppliedLaunchPlan::empty(exe, None))
        }
        Err(e) => Err(io_err(&format!("read {}", path.display()), e)),
    }
}

/// Donor ntlayer invocation, shape unchanged from run-dwm.sh:
/// `ntlayer <sysroot> C:\windows\system32\<exe> [extra...]`.
/// An exe given as a Windows path (contains `:` or `\`) is passed
/// through as-is instead of being rooted in System32.
pub fn ntlayer_launch_argv(
    ntlayer: &str,
    sysroot: &str,
    exe: &str,
    extra_args: &[String],
) -> Vec<String> {
    let guest_exe = if exe.contains(':') || exe.contains('\\') {
        exe.to_string()
    } else {
        format!(r"C:\windows\system32\{}", exe_base_name(exe))
    };
    let mut argv = vec![ntlayer.to_string(), sysroot.to_string(), guest_exe];
    argv.extend(extra_args.iter().cloned());
    argv
}

/// run-dwm.sh's NT_* env, unchanged, plus the plan's shim tags.
pub fn ntlayer_launch_env(
    viewer_dir: &str,
    applied: &AppliedLaunchPlan,
) -> Vec<(String, String)> {
    let mut env = vec![
        ("NT_PRESENT".to_string(), "1".to_string()),
        ("NT_VIEWER".to_string(), viewer_dir.to_string()),
        ("NT_WIN32K".to_string(), "1".to_string()),
        ("NT_W32K_SESSION".to_string(), "1".to_string()),
        ("NT_SESSION".to_string(), "1".to_string()),
    ];
    env.extend(applied.env.iter().cloned());
    env
}

/// Shell-quoted `export K='V'` lines for run-dwm.sh to eval.
/// Values come from a validated plan; single-quote escaping keeps
/// even a hostile fix name inert in the shell.
pub fn shell_env_lines(env: &[(String, String)]) -> String {
    let mut out = String::new();
    for (k, v) in env {
        out.push_str(&format!("export {k}='{}'\n", v.replace('\'', "'\\''")));
    }
    out
}

// ---------------------------------------------------------------- run state

/// run-state.json: hand-rolled JSON (std-only). `state` is one of
/// `running`, `dry-run`, `blocked`, `stopped` — dry-run/blocked are
/// labeled as such, never dressed up as running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunState {
    pub state: String,
    pub reason: String,
    pub qemu_pid: Option<u32>,
    pub virtiofsd_pid: Option<u32>,
    pub qemu_argv: Vec<String>,
    pub virtiofsd_argv: Vec<String>,
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_str_array(items: &[String]) -> String {
    let inner: Vec<String> = items
        .iter()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect();
    format!("[{}]", inner.join(", "))
}

impl RunState {
    pub fn to_json(&self) -> String {
        let pid = |p: Option<u32>| p.map(|n| n.to_string()).unwrap_or_else(|| "null".into());
        format!(
            "{{\n  \"state\": \"{}\",\n  \"reason\": \"{}\",\n  \"qemu_pid\": {},\n  \"virtiofsd_pid\": {},\n  \"qemu_argv\": {},\n  \"virtiofsd_argv\": {}\n}}\n",
            json_escape(&self.state),
            json_escape(&self.reason),
            pid(self.qemu_pid),
            pid(self.virtiofsd_pid),
            json_str_array(&self.qemu_argv),
            json_str_array(&self.virtiofsd_argv),
        )
    }

    /// Minimal field extraction for our own file shape (status/down).
    pub fn from_json(text: &str) -> Result<RunState> {
        let get_str = |key: &str| -> Result<String> {
            let pat = format!("\"{key}\": \"");
            let start = text
                .find(&pat)
                .ok_or_else(|| format!("run-state.json missing '{key}'"))?
                + pat.len();
            let mut out = String::new();
            let mut chars = text[start..].chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => return Ok(out),
                    '\\' => match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('r') => out.push('\r'),
                        Some('t') => out.push('\t'),
                        Some(other) => out.push(other),
                        None => break,
                    },
                    c => out.push(c),
                }
            }
            Err(format!("run-state.json unterminated '{key}'"))
        };
        let get_pid = |key: &str| -> Option<u32> {
            let pat = format!("\"{key}\": ");
            let start = text.find(&pat)? + pat.len();
            let rest = &text[start..];
            if rest.starts_with("null") {
                return None;
            }
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse().ok()
        };
        Ok(RunState {
            state: get_str("state")?,
            reason: get_str("reason").unwrap_or_default(),
            qemu_pid: get_pid("qemu_pid"),
            virtiofsd_pid: get_pid("virtiofsd_pid"),
            qemu_argv: Vec::new(),
            virtiofsd_argv: Vec::new(),
        })
    }

    pub fn write(&self, state_dir: &Path) -> Result<PathBuf> {
        fs::create_dir_all(state_dir)
            .map_err(|e| io_err(&format!("create state dir {}", state_dir.display()), e))?;
        let path = state_dir.join("run-state.json");
        fs::write(&path, self.to_json())
            .map_err(|e| io_err(&format!("write {}", path.display()), e))?;
        Ok(path)
    }

    pub fn read(state_dir: &Path) -> Result<Option<RunState>> {
        let path = state_dir.join("run-state.json");
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(RunState::from_json(&text)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&format!("read {}", path.display()), e)),
        }
    }
}

// ------------------------------------------------- WinPriv arm (glue)
//
// WinPriv (NoMoreFood/WinPriv, MIT, Bryan Berns): finished Windows
// launcher whose bundled Detours fork intercepts registry reads
// (/RegOverride, /RegBlock, /PolicyBlock), file access
// (/FileRedirect), admin membership (/AdminImpersonate), server
// edition, privileges, clock, MAC/host, in target + descendants.
// That is the in-process shim-application verb the launch plan
// lacked, as an arm off NK: NK runs NT untouched, plan decides
// the lies, WinPriv applies them inside the guest process.
//
// Glue only: this builds the WinPrivCmd argv from an applied
// launch plan plus explicit overrides. Donor code is NOT vendored
// or built here (upstream build needs VS v145 + Windows SDK;
// container has MinGW only, and the donor tree failed an
// execution-risk check, so it was read as text only). Actions
// WinPriv has no switch for are reported unmapped, never faked.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinPrivArgv {
    pub argv: Vec<String>,
    /// Plan actions with no WinPriv switch; caller must not claim
    /// these were applied.
    pub unmapped: Vec<String>,
    /// Version-lie detail (e.g. WINXPSP3) when the plan carries
    /// one. WinPriv has no version switch; our own
    /// rt_versionlie.dll (lx-services/version-lie) applies it
    /// in-process from RT_SHIM_VERSION_LIE. Caller must load that
    /// DLL into the target and set the env tag, or the lie is
    /// not applied.
    pub version_lie: Option<String>,
}

/// One explicit registry override: `KeyPath|ValueName|Type|Data`.
pub fn parse_reg_override(spec: &str) -> Result<[String; 4]> {
    let parts: Vec<&str> = spec.splitn(4, '|').collect();
    if parts.len() != 4 || parts.iter().any(|p| p.is_empty()) {
        return Err(format!(
            "reg-override needs KeyPath|ValueName|Type|Data, got '{spec}' (fail closed)"
        ));
    }
    let key = parts[0];
    if !["HKCU\\", "HKLM\\", "HKCR\\", "HKU\\", "HKCC\\"]
        .iter()
        .any(|p| key.to_ascii_uppercase().starts_with(p))
    {
        return Err(format!("reg-override key must start HKCU/HKLM/HKCR/HKU/HKCC, got '{key}'"));
    }
    let ty = parts[2].to_ascii_uppercase();
    if !matches!(
        ty.as_str(),
        "REG_SZ" | "REG_EXPAND_SZ" | "REG_DWORD" | "REG_QWORD" | "REG_BINARY" | "REG_MULTI_SZ"
    ) {
        return Err(format!("reg-override type '{ty}' not a REG_* type WinPriv takes"));
    }
    if (ty == "REG_DWORD" || ty == "REG_QWORD") && parts[3].parse::<u64>().is_err() {
        return Err(format!("reg-override {ty} data '{}' is not a number", parts[3]));
    }
    Ok([key.into(), parts[1].into(), ty, parts[3].into()])
}

/// Build `WinPrivCmd.exe [switches] <exe> [args...]`.
/// Mapping (plan action -> switch): admin-spoof and elevate ->
/// /AdminImpersonate (the app sees admin membership; no UAC
/// elevation is performed or claimed).
/// Explicit reg overrides / file redirects pass through validated.
/// version-lie(X) maps to `version_lie` (rt_versionlie.dll arm).
/// Everything else lands in `unmapped` verbatim.
pub fn winpriv_argv(
    applied: &AppliedLaunchPlan,
    reg_overrides: &[String],
    file_redirects: &[(String, String)],
    target_args: &[String],
) -> Result<WinPrivArgv> {
    if exe_base_name(&applied.exe).is_empty() {
        return Err("winpriv-argv needs an exe".into());
    }
    let mut argv = vec!["WinPrivCmd.exe".to_string()];
    let mut unmapped: Vec<String> = Vec::new();
    let mut version_lie: Option<String> = None;
    let mut seen: Vec<String> = Vec::new();
    for f in &applied.fixes {
        if seen.contains(&f.action) {
            continue;
        }
        seen.push(f.action.clone());
        match f.action.as_str() {
            "admin-spoof" | "elevate" => {
                if !argv.iter().any(|a| a == "/AdminImpersonate") {
                    argv.push("/AdminImpersonate".into());
                }
            }
            other => {
                if let Some(d) = action_detail(other, "version-lie(") {
                    if version_lie.is_none() {
                        version_lie = Some(d.to_string());
                    }
                } else {
                    unmapped.push(other.to_string());
                }
            }
        }
    }
    for spec in reg_overrides {
        let [k, v, t, d] = parse_reg_override(spec)?;
        argv.extend(["/RegOverride".into(), k, v, t, d]);
    }
    for (src, dst) in file_redirects {
        if src.is_empty() || dst.is_empty() {
            return Err("file-redirect needs non-empty source and destination".into());
        }
        argv.extend(["/FileRedirect".into(), src.clone(), dst.clone()]);
    }
    argv.push(applied.exe.clone());
    argv.extend(target_args.iter().cloned());
    Ok(WinPrivArgv { argv, unmapped, version_lie })
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nk-stack-test-{}-{}-{}",
            tag,
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn config_defaults_match_sdd_appendix_b1() {
        let c = Config::default();
        assert_eq!(c.qemu_binary, "qemu-system-x86_64");
        assert_eq!(c.ovmf_code, "/usr/share/OVMF/OVMF_CODE.fd");
        assert_eq!(c.ovmf_vars, "/var/lib/nk-stack/OVMF_VARS.fd");
        assert_eq!(c.memory_mb, 4096);
        assert_eq!(c.smp, 4);
        assert_eq!(c.serial_log, "/var/log/nk-stack/serial.log");
        assert_eq!(c.virtiofs_socket, "/tmp/nk-virtiofs.sock");
        assert_eq!(c.shared_dir, "/srv/nk-share");
        assert_eq!(c.virtiofs_cache, "auto");
        assert_eq!(c.virtiofs_sandbox, "chroot");
        assert_eq!(c.prefix_path, "/srv/nk-share/wineprefix");
        assert_eq!(c.mono_version, "5.0.0");
        assert_eq!(c.mono_install, "shared");
        assert_eq!(
            c.mono_runtime_path_guest(),
            r"Z:\wineprefix\share\wine\mono\wine-mono-5.0.0"
        );
        assert_eq!(c.user_hive_template, "/var/lib/nk-stack/templates/user.hiv");
        assert_eq!(c.virtual_store_dir, "/var/lib/nk-stack/profiles");
    }

    #[test]
    fn config_parse_appendix_b1_text() {
        let text = r#"
[qemu]
binary = "qemu-system-x86_64"
ovmf_code = "/usr/share/OVMF/OVMF_CODE.fd"
ovmf_vars = "/var/lib/nk-stack/OVMF_VARS.fd"
memory_mb = 8192
smp = 2
serial_log = "/var/log/nk-stack/serial.log" # comment

[virtiofs]
socket = "/tmp/nk-virtiofs.sock"
shared_dir = "/srv/nk-share"
cache = "none"
sandbox = "chroot"

[prefix]
path = "/srv/nk-share/wineprefix"
mono_version = "9.1.0"
mono_install = "shared"
runtime_path_guest = "Z:\\wineprefix\\share\\wine\\mono\\wine-mono-9.1.0"

[profile]
user_hive_template = "/var/lib/nk-stack/templates/user.hiv"
virtual_store_dir = "/var/lib/nk-stack/profiles"
"#;
        let c = Config::parse(text).unwrap();
        assert_eq!(c.memory_mb, 8192);
        assert_eq!(c.smp, 2);
        assert_eq!(c.virtiofs_cache, "none");
        assert_eq!(
            c.mono_runtime_path_guest(),
            r"Z:\wineprefix\share\wine\mono\wine-mono-9.1.0"
        );
    }

    #[test]
    fn config_parse_fails_closed() {
        assert!(Config::parse("[bogus]\nx = 1").is_err());
        assert!(Config::parse("[qemu]\nbogus = 1").is_err());
        assert!(Config::parse("binary = \"x\"").is_err());
        assert!(Config::parse("[qemu]\nsmp = 4\nsmp = 2").is_err());
        assert!(Config::parse("[qemu]\nsmp = lots").is_err());
        assert!(Config::parse("[qemu]\nsmp 4").is_err());
        assert!(Config::parse("[virtiofs]\ncache = \"sometimes\"").is_err());
    }

    #[test]
    fn qemu_argv_appendix_a_shape() {
        let argv = qemu_argv(&Config::default());
        let joined = argv.join(" ");
        for needle in [
            "q35,accel=kvm",
            "if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE.fd",
            "if=pflash,format=raw,file=/var/lib/nk-stack/OVMF_VARS.fd",
            "file=/var/lib/nk-stack/win10.img,format=raw,if=virtio",
            "file=/var/lib/nk-stack/esp.img,format=raw,if=virtio",
            "socket,id=char0,path=/tmp/nk-virtiofs.sock",
            "vhost-user-fs-pci,chardev=char0,tag=hostshare",
            "file:/var/log/nk-stack/serial.log",
        ] {
            assert!(joined.contains(needle), "missing {needle} in {joined}");
        }
        assert_eq!(argv[0], "qemu-system-x86_64");
        assert_eq!(&argv[argv.len() - 2..], ["-display", "none"]);
        assert!(!joined.contains("0.0.0.0"));
        assert!(!joined.contains("-netdev"));
    }

    #[test]
    fn virtiofsd_argv_and_share_guard() {
        let argv = virtiofsd_argv(&Config::default()).unwrap();
        assert_eq!(
            argv,
            vec![
                "virtiofsd",
                "--socket-path=/tmp/nk-virtiofs.sock",
                "--shared-dir=/srv/nk-share",
                "--cache=auto",
                "--sandbox=chroot",
            ]
        );
        assert!(validate_share_dir(Path::new("/")).is_err());
        assert!(validate_share_dir(Path::new("relative/share")).is_err());
        if let Ok(home) = std::env::var("HOME") {
            assert!(validate_share_dir(Path::new(&home)).is_err());
            if let Some(parent) = Path::new(&home).parent() {
                assert!(validate_share_dir(parent).is_err());
            }
        }
        assert!(validate_share_dir(Path::new("/srv/nk-share")).is_ok());
    }

    #[test]
    fn virtiofsd_absent_fails_closed_exact_error() {
        let mut cfg = Config::default();
        cfg.virtiofsd_binary = "nk-stack-definitely-no-such-virtiofsd".into();
        cfg.shared_dir = "/srv/nk-share".into();
        let err = spawn_virtiofsd(&cfg).unwrap_err();
        assert!(err.contains("virtiofsd not found"), "{err}");
        assert!(err.contains("refusing to fake"), "{err}");
    }

    #[test]
    fn prefix_plan_wineboot_and_mono_runtime_path() {
        let plan = prefix_plan(&Config::default());
        assert_eq!(plan.wineboot_argv, vec!["wineboot", "--init"]);
        assert!(plan
            .env
            .contains(&("WINEPREFIX".into(), "/srv/nk-share/wineprefix".into())));
        assert_eq!(
            plan.mono_runtime_path_guest,
            r"Z:\wineprefix\share\wine\mono\wine-mono-5.0.0"
        );
        assert!(plan
            .mono_reg_argv
            .contains(&r"HKCU\Software\Wine\Mono".to_string()));
        assert!(plan
            .mono_reg_argv
            .contains(&r"Z:\wineprefix\share\wine\mono\wine-mono-5.0.0".to_string()));
    }

    #[test]
    fn wine_reg_text_never_regf() {
        let wine = b"WINE REGISTRY Version 2\n;; All keys relative to \\\\Registry\n";
        let err = reject_wine_reg_as_regf(wine, "user.reg").unwrap_err();
        assert!(err.contains("not a REGF hive"), "{err}");
        assert!(assert_regf(wine, "user.reg").is_err());
        assert!(assert_regf(b"REGEDIT4\n", "x.reg").is_err());
        let err = assert_regf(b"not a hive at all", "x.hiv").unwrap_err();
        assert!(err.contains("NOT REGF"), "{err}");
    }

    #[test]
    fn profile_lock_single_writer() {
        let dir = temp_dir("lock");
        let lock = ProfileLock::acquire(&dir).unwrap();
        let held = fs::read_to_string(lock.path()).unwrap();
        assert!(held.contains(&format!("pid={}", std::process::id())));
        let err = ProfileLock::acquire(&dir).err().unwrap();
        assert!(err.contains("single-writer"), "{err}");
        assert!(err.contains("pid="), "{err}");
        lock.release().unwrap();
        let lock2 = ProfileLock::acquire(&dir).unwrap();
        drop(lock2); // Drop releases
        assert!(!dir.join("profile.lock").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn snapshot_restore_roundtrip() {
        let base = temp_dir("snap");
        let profile = base.join("profile");
        fs::create_dir_all(profile.join("AppData/Roaming")).unwrap();
        fs::write(profile.join("NTUSER.DAT"), b"regf-fake-for-copy-test").unwrap();
        fs::write(
            profile.join("AppData/Roaming/settings.bin"),
            [0u8, 1, 2, 255],
        )
        .unwrap();

        let snap = base.join("snapshots/one");
        assert_eq!(snapshot_profile(&profile, &snap).unwrap(), 2);
        // second snapshot into same dest refused
        assert!(snapshot_profile(&profile, &snap).is_err());
        // overlap refused
        assert!(snapshot_profile(&profile, &profile.join("inner")).is_err());

        // mutate, then restore
        fs::write(profile.join("NTUSER.DAT"), b"changed").unwrap();
        fs::write(profile.join("extra.txt"), b"extra").unwrap();
        assert_eq!(restore_profile(&snap, &profile).unwrap(), 2);
        assert_eq!(
            fs::read(profile.join("NTUSER.DAT")).unwrap(),
            b"regf-fake-for-copy-test"
        );
        assert_eq!(
            fs::read(profile.join("AppData/Roaming/settings.bin")).unwrap(),
            [0u8, 1, 2, 255]
        );
        assert!(!profile.join("extra.txt").exists());
        assert!(restore_profile(&base.join("nope"), &profile).is_err());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn provision_regf_key_value_real_regf_roundtrip() {
        let manifest = "\
# per-user profile seed
Software\\RustyTree\\SeatProof = hello
Software\\Wine\\Mono\\RuntimePath = Z:\\wineprefix\\share\\wine\\mono\\wine-mono-5.0.0
Software\\RustyTree\\Count = dword:42
Software\\RustyTree\\@ = default-value
";
        let bytes = provision_regf(manifest).unwrap();
        assert_eq!(&bytes[0..4], b"regf");
        assert_regf(&bytes, "test.hiv").unwrap();
        // read back through the donor REGF reader
        let regf = rt_nk_registry::regf::Regf::parse(&bytes).unwrap();
        let mut buf = [0u8; 64];
        let n = regf
            .read_value(&["Software", "RustyTree"], "SeatProof", &mut buf)
            .unwrap();
        let text: Vec<u16> = buf[..n]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(String::from_utf16(&text).unwrap(), "hello\0");
        let n = regf
            .read_value(&["Software", "RustyTree"], "Count", &mut buf)
            .unwrap();
        assert_eq!(&buf[..n], &42u32.to_le_bytes());
    }

    #[test]
    fn provision_regf_nk_manifest_format() {
        let manifest = "key Software\\RustyTree\nvalue SeatProof sz hello\nvalue Count dword 7\n";
        let bytes = provision_regf(manifest).unwrap();
        assert_eq!(&bytes[0..4], b"regf");
        let regf = rt_nk_registry::regf::Regf::parse(&bytes).unwrap();
        let mut buf = [0u8; 64];
        let n = regf
            .read_value(&["Software", "RustyTree"], "Count", &mut buf)
            .unwrap();
        assert_eq!(&buf[..n], &7u32.to_le_bytes());
    }

    #[test]
    fn provision_regf_refusals() {
        assert!(provision_regf("").is_err());
        assert!(provision_regf("# only comments\n").is_err());
        assert!(provision_regf("no equals sign here").is_err());
        let dir = temp_dir("regf");
        let err = write_regf_file("A\\B = x\n", &dir.join("user.reg")).unwrap_err();
        assert!(err.contains(".reg means registry TEXT"), "{err}");
        let out = dir.join("user.hiv");
        let n = write_regf_file("A\\B = x\n", &out).unwrap();
        assert!(n > 4096);
        assert!(write_regf_file("A\\B = x\n", &out).is_err()); // no overwrite
        ensure_hive_file_not_wine_reg(&out).unwrap();
        let fake = dir.join("fake.hiv");
        fs::write(&fake, b"WINE REGISTRY Version 2\n").unwrap();
        assert!(ensure_hive_file_not_wine_reg(&fake).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn check_registry_gate_classification() {
        let dir = temp_dir("nk");
        fs::create_dir_all(dir.join("kernel/registry")).unwrap();
        fs::create_dir_all(dir.join("ledger")).unwrap();
        fs::create_dir_all(dir.join("boot")).unwrap();
        fs::write(
            dir.join("kernel/syscall.rs"),
            "typed Implemented, NtLoadKeyEx => load_key_ex,\n",
        )
        .unwrap();
        fs::write(
            dir.join("ledger/ntoskrnl.txt"),
            "107 CmRegisterCallback code\n",
        )
        .unwrap();
        fs::write(
            dir.join("boot/main.rs"),
            r#"const OVERLAY_PATH: &str = "\\NK\\OVERLAY";"#,
        )
        .unwrap();
        let gate = check_registry(&dir).unwrap();
        assert!(gate.nt_load_key_ex_implemented);
        assert_eq!(gate.cm_register_callback_hits, 1);
        assert_eq!(gate.cm_register_callback_code_hits, 0);
        assert!(!gate.kernel_callback_gate_open());
        assert!(gate.isolated_hive_gate_open());
        assert!(gate.overlay_boot_path);
        let report = gate.report();
        assert!(report.contains("R-01 SOURCE GAP"), "{report}");
        assert!(report.contains("UE-V gate passes user-mode"), "{report}");
        assert!(report.contains("GATE OPEN"), "{report}");
        assert!(check_registry(&dir.join("missing")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn run_state_json_roundtrip() {
        let dir = temp_dir("state");
        let st = RunState {
            state: "blocked".into(),
            reason: "virtiofsd not found: \"quoted\" \\ path".into(),
            qemu_pid: None,
            virtiofsd_pid: Some(1234),
            qemu_argv: qemu_argv(&Config::default()),
            virtiofsd_argv: vec!["virtiofsd".into()],
        };
        let path = st.write(&dir).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"state\": \"blocked\""));
        assert!(text.contains("vhost-user-fs-pci"));
        let back = RunState::read(&dir).unwrap().unwrap();
        assert_eq!(back.state, "blocked");
        assert_eq!(back.reason, st.reason);
        assert_eq!(back.qemu_pid, None);
        assert_eq!(back.virtiofsd_pid, Some(1234));
        assert!(RunState::read(&dir.join("empty")).unwrap().is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Minimal synthetic SDB (documented tag format, built in-code;
    /// no Microsoft database): one app, oldgame.exe, one shim ref
    /// and a WINXPSP3 layer ref, library defines the layer.
    fn synthetic_sdb() -> Vec<u8> {
        use std::collections::HashMap;
        struct B { strings: Vec<String>, refs: HashMap<String, u32> }
        impl B {
            fn intern(&mut self, s: &str) -> u32 {
                if let Some(r) = self.refs.get(s) { return *r; }
                let mut off = 6u32;
                for e in &self.strings { off += 6 + (e.chars().count() as u32 + 1) * 2; }
                self.strings.push(s.into());
                self.refs.insert(s.into(), off);
                off
            }
            fn sref(&mut self, tag: u16, s: &str) -> Vec<u8> {
                let r = self.intern(s);
                let mut o = tag.to_le_bytes().to_vec();
                o.extend_from_slice(&r.to_le_bytes());
                o
            }
            fn table(&self) -> Vec<u8> {
                let mut items = Vec::new();
                for s in &self.strings {
                    let mut d = Vec::new();
                    for u in s.encode_utf16().chain(std::iter::once(0)) {
                        d.extend_from_slice(&u.to_le_bytes());
                    }
                    items.extend_from_slice(&0x8801u16.to_le_bytes());
                    items.extend_from_slice(&(d.len() as u32).to_le_bytes());
                    items.extend_from_slice(&d);
                }
                list(0x7801, items)
            }
        }
        fn list(tag: u16, children: Vec<u8>) -> Vec<u8> {
            let mut o = tag.to_le_bytes().to_vec();
            o.extend_from_slice(&(children.len() as u32).to_le_bytes());
            o.extend_from_slice(&children);
            o
        }
        let mut b = B { strings: Vec::new(), refs: HashMap::new() };
        let library = list(0x7002, list(0x700B, [b.sref(0x6001, "WINXPSP3"),
            list(0x7009, b.sref(0x6001, "WinXPSP3VersionLie"))].concat()));
        let app = list(0x7006, [
            b.sref(0x6001, "Old Game"),
            list(0x7007, [
                b.sref(0x6001, "oldgame.exe"),
                list(0x7009, b.sref(0x6001, "ForceAdminAccess")),
                list(0x700B, b.sref(0x6001, "WINXPSP3")),
            ].concat()),
        ].concat());
        let database = list(0x7001, [library, app].concat());
        let table = b.table();
        let mut out = Vec::new();
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(b"sdbf");
        out.extend_from_slice(&database);
        out.extend_from_slice(&table);
        out
    }

    #[test]
    fn launch_plan_matched_exe_gets_fixes_unmatched_empty_malformed_fails_closed() {
        let sdb = synthetic_sdb();
        let req = LaunchPlanRequest { exe: r"C:\Games\OLDGAME.EXE".into(), ..Default::default() };
        let plan = launch_plan(&req, Some(&sdb), Some("~ RUNASADMIN")).unwrap();
        assert!(plan.matched());
        assert_eq!(plan.matched_apps, vec!["Old Game".to_string()]);
        assert_eq!(plan.layers, vec!["WINXPSP3".to_string()]);
        let names: Vec<&str> = plan.fixes.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"ForceAdminAccess"), "{names:?}");
        assert!(names.contains(&"WinXPSP3VersionLie"), "{names:?}");
        assert!(names.contains(&"RUNASADMIN"), "{names:?}");
        assert!(plan.report().contains("plan-level"));
        assert!(plan.to_json().contains("admin-spoof"));

        let req2 = LaunchPlanRequest { exe: "nope.exe".into(), ..Default::default() };
        let empty = launch_plan(&req2, Some(&sdb), None).unwrap();
        assert!(!empty.matched() && empty.fixes.is_empty() && empty.layers.is_empty());

        // Layers-only plan (no SDB) still works; malformed SDB refuses.
        let layers_only = launch_plan(&req2, None, Some("~ WINXPSP3")).unwrap();
        assert_eq!(layers_only.layers, vec!["WINXPSP3".to_string()]);
        assert!(launch_plan(&req, Some(b"not an sdb at all"), None).is_err());
        assert!(launch_plan(&req, Some(&sdb[..20]), None).is_err());

        // Recorded plan round-trips through the state dir for `status`.
        let dir = temp_dir("launch-plan");
        plan.write(&dir).unwrap();
        let json = LaunchPlan::read_json(&dir).unwrap().unwrap();
        assert!(json.contains("Old Game") && json.contains("not done"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn consume_matched_plan_applies_env_tags() {
        // Round-trip through the real writer: SDB match + Layers
        // override, then consume for the same exe (bare name, other
        // case) exactly as the launch path does.
        let sdb = synthetic_sdb();
        let req = LaunchPlanRequest {
            exe: r"C:\Games\OLDGAME.EXE".into(),
            ..Default::default()
        };
        let plan = launch_plan(&req, Some(&sdb), Some("~ RUNASADMIN")).unwrap();
        let dir = temp_dir("consume-matched");
        plan.write(&dir).unwrap();
        let applied = consume_launch_plan(&dir, "oldgame.exe").unwrap();
        assert!(applied.applies);
        assert_eq!(applied.matched_apps, vec!["Old Game".to_string()]);
        let env: std::collections::HashMap<&str, &str> = applied
            .env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(env.get("__COMPAT_LAYER"), Some(&"WINXPSP3"));
        assert_eq!(env.get("RT_SHIM_LAYERS"), Some(&"WINXPSP3"));
        assert_eq!(env.get("RT_SHIM_VERSION_LIE"), Some(&"WINXPSP3"));
        assert_eq!(env.get("RT_SHIM_ADMIN_SPOOF"), Some(&"1"));
        assert_eq!(env.get("RT_SHIM_ELEVATE"), Some(&"1"));
        assert!(env["RT_SHIM_FIXES"].contains("shim:ForceAdminAccess"));
        assert!(env["RT_SHIM_ACTIONS"].contains("admin-spoof"));
        // Donor invocation shape + NT_* env unchanged, tags appended.
        let argv = ntlayer_launch_argv("/x/ntlayer", "/x/sysroot", "oldgame.exe", &[]);
        assert_eq!(
            argv,
            vec![
                "/x/ntlayer".to_string(),
                "/x/sysroot".to_string(),
                r"C:\windows\system32\oldgame.exe".to_string()
            ]
        );
        let full_env = ntlayer_launch_env("/x/bin", &applied);
        assert_eq!(full_env[0], ("NT_PRESENT".into(), "1".into()));
        assert!(full_env.iter().any(|(k, _)| k == "RT_SHIM_ELEVATE"));
        assert!(shell_env_lines(&applied.env).contains("export RT_SHIM_ELEVATE='1'"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn consume_unmatched_or_missing_plan_is_empty() {
        let sdb = synthetic_sdb();
        let req = LaunchPlanRequest {
            exe: "oldgame.exe".into(),
            ..Default::default()
        };
        let plan = launch_plan(&req, Some(&sdb), Some("~ RUNASADMIN")).unwrap();
        // Plan recorded for another exe: empty, no tags, no error.
        let other = consume_launch_plan_json(&plan.to_json(), "dwm.exe").unwrap();
        assert!(!other.applies && other.env.is_empty() && other.fixes.is_empty());
        assert_eq!(other.plan_exe.as_deref(), Some("oldgame.exe"));
        // No plan file at all: same empty result.
        let dir = temp_dir("consume-missing");
        let missing = consume_launch_plan(&dir, "dwm.exe").unwrap();
        assert!(!missing.applies && missing.env.is_empty() && missing.plan_exe.is_none());
        // Matched exe with an empty fix list: applies, still no env.
        let empty_plan = launch_plan(
            &LaunchPlanRequest {
                exe: "nope.exe".into(),
                ..Default::default()
            },
            Some(&sdb),
            None,
        )
        .unwrap();
        let applied_empty = consume_launch_plan_json(&empty_plan.to_json(), "nope.exe").unwrap();
        assert!(applied_empty.applies && applied_empty.env.is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn consume_malformed_plan_fails_closed() {
        let good = r#"{"exe": "oldgame.exe", "sdb_used": true, "matched_apps": ["Old Game"], "layers": ["WINXPSP3"], "fixes": [{"kind": "flag", "name": "RUNASADMIN", "action": "elevate"}], "application": "plan-level only; in-process shim application not done"}"#;
        assert!(consume_launch_plan_json(good, "oldgame.exe").unwrap().applies);
        for bad in [
            "not json at all",
            "",
            r#"{"exe": "oldgame.exe"}"#, // missing required fields
            r#"{"exe": 7, "matched_apps": [], "layers": [], "fixes": []}"#,
            r#"{"exe": "oldgame.exe", "matched_apps": [], "layers": [], "fixes": [], "surprise": true}"#,
            r#"{"exe": "oldgame.exe", "exe": "x.exe", "matched_apps": [], "layers": [], "fixes": []}"#,
            r#"{"exe": "oldgame.exe", "matched_apps": [], "layers": ["WIN XP"], "fixes": []}"#,
            r#"{"exe": "oldgame.exe", "matched_apps": [], "layers": [], "fixes": [{"kind": "weird", "name": "X", "action": "elevate"}]}"#,
            r#"{"exe": "oldgame.exe", "matched_apps": [], "layers": [], "fixes": [{"kind": "flag", "name": "X", "action": "do-a-barrel-roll"}]}"#,
            r#"{"exe": "oldgame.exe", "matched_apps": [], "layers": [], "fixes": [{"kind": "flag", "name": "X"}]}"#,
            // Malformed refuses even for a different exe: schema
            // validation runs before the applicability check.
            r#"{"exe": "other.exe", "matched_apps": [], "layers": [], "fixes": [{"kind": "flag", "name": "X", "action": "nope"}]}"#,
        ] {
            assert!(
                consume_launch_plan_json(bad, "oldgame.exe").is_err(),
                "must fail closed: {bad}"
            );
        }
        let trailing = format!("{good} garbage");
        assert!(consume_launch_plan_json(&trailing, "oldgame.exe").is_err());
        // Present-but-malformed file on disk also refuses.
        let dir = temp_dir("consume-malformed");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("launch-plan.json"), "{oops").unwrap();
        assert!(consume_launch_plan(&dir, "oldgame.exe").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn qemu_argv_shared_memory_for_vhost_user_fs() {
        let argv = qemu_argv(&Config::default());
        let joined = argv.join(" ");
        assert!(
            joined.contains("memory-backend-memfd,id=mem,size=4096M,share=on"),
            "{joined}"
        );
        assert!(joined.contains("node,memdev=mem"), "{joined}");
    }

    #[test]
    fn virtiofs_smoke_missing_binary_fails_closed() {
        let mut cfg = Config::default();
        cfg.virtiofsd_binary = "nk-stack-definitely-no-such-virtiofsd".into();
        cfg.shared_dir = "/srv/nk-share".into();
        cfg.virtiofs_socket = "/tmp/nk-stack-smoke-absent.sock".into();
        let err = virtiofs_smoke(&cfg).unwrap_err();
        assert!(err.contains("virtiofsd not found"), "{err}");
        assert!(!Path::new(&cfg.virtiofs_socket).exists());
    }

    #[test]
    fn regf_runtime_path_round_trip_byte_exact() {
        let mut cfg = Config::default();
        cfg.mono_version = "9.0.0".into();
        let manifest = mono_runtime_path_manifest(&cfg);
        assert_eq!(
            manifest,
            "Software\\Wine\\Mono\\RuntimePath = sz:Z:\\wineprefix\\share\\wine\\mono\\wine-mono-9.0.0\n"
        );
        let bytes = provision_regf(&manifest).unwrap();
        assert_eq!(&bytes[..4], b"regf");
        let data = read_regf_value(&bytes, r"Software\Wine\Mono", "RuntimePath").unwrap();
        // REG_SZ data is UTF-16LE with terminating NUL, byte-exact.
        let expect: Vec<u8> = r"Z:\wineprefix\share\wine\mono\wine-mono-9.0.0"
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(data, expect);
        // Missing key/value and non-REGF input fail closed.
        assert!(read_regf_value(&bytes, r"Software\Nope", "RuntimePath").is_err());
        assert!(read_regf_value(&bytes, r"Software\Wine\Mono", "Nope").is_err());
        assert!(read_regf_value(b"WINE REGISTRY Version 2\n", "Software", "X").is_err());
    }

    #[test]
    fn winpriv_argv_maps_admin_spoof_and_reports_unmapped() {
        let plan = r#"{"exe":"oldgame.exe","sdb_used":true,"matched_apps":["Old"],"layers":["RUNASADMIN"],"fixes":[{"kind":"layer","name":"RUNASADMIN","action":"admin-spoof"},{"kind":"shim","name":"WinXPSP3VersionLie","action":"version-lie(WINXPSP3)"},{"kind":"shim","name":"ForceAdminAccess","action":"admin-spoof"}],"application":"plan-level"}"#;
        let applied = consume_launch_plan_json(plan, "oldgame.exe").unwrap();
        let out = winpriv_argv(
            &applied,
            &[r"HKCU\Software\Demo|Enabled|REG_DWORD|1".into()],
            &[(r"C:\App\Data".into(), r"Z:\wineprefix\Data".into())],
            &["-windowed".into()],
        )
        .unwrap();
        assert_eq!(
            out.argv,
            vec![
                "WinPrivCmd.exe", "/AdminImpersonate",
                "/RegOverride", r"HKCU\Software\Demo", "Enabled", "REG_DWORD", "1",
                "/FileRedirect", r"C:\App\Data", r"Z:\wineprefix\Data",
                "oldgame.exe", "-windowed",
            ]
        );
        // Version lie maps to the rt_versionlie.dll arm, not
        // unmapped and not faked as a WinPriv switch.
        assert!(out.unmapped.is_empty());
        assert_eq!(out.version_lie.as_deref(), Some("WINXPSP3"));
    }

    #[test]
    fn winpriv_argv_empty_plan_and_bad_override_fail_closed() {
        let applied = AppliedLaunchPlan::empty("app.exe", None);
        let out = winpriv_argv(&applied, &[], &[], &[]).unwrap();
        assert_eq!(out.argv, vec!["WinPrivCmd.exe", "app.exe"]);
        assert!(out.unmapped.is_empty());
        assert!(out.version_lie.is_none());
        for bad in [
            "Software\\Demo|Enabled|REG_DWORD|1",
            r"HKCU\Software\Demo|Enabled|REG_NOPE|1",
            r"HKCU\Software\Demo|Enabled|REG_DWORD|abc",
            r"HKCU\Software\Demo|Enabled",
        ] {
            assert!(parse_reg_override(bad).is_err(), "{bad}");
        }
        assert!(winpriv_argv(&applied, &[], &[("".into(), "x".into())], &[]).is_err());
    }
}
