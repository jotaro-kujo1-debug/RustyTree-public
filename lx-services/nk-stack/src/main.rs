//! nk-stack CLI (SDD Appendix B.2): up/down/status/logs/snapshot/
//! restore/provision-regf/check-registry (+ provision-prefix).
//! Membrane: `up` only spawns real virtiofsd+QEMU when both
//! binaries and the share dir exist; otherwise it writes a labeled
//! dry-run/blocked run-state.json and says exactly why.

use nk_stack::*;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
nk-stack — NK + UE-V + Wine Mono host orchestration (membrane, SDD-NK-UEV-WINE-001)
usage: nk-stack [--config <nk-stack.toml>] [--state-dir <dir>] <command>
  up [--dry-run]            spawn virtiofsd + QEMU, or labeled dry-run/blocked state
  down                      stop recorded QEMU/virtiofsd pids, release profile lock
  status                    print run-state + binary presence
  logs [--lines N] [--follow]  serial log tail
  snapshot <name>           snapshot profile virtual_store_dir
  restore <name>            restore profile snapshot (lock required)
  provision-regf <manifest> <out.hiv>   manifest -> real REGF hive (refuses .reg)
  read-regf <hive> <Key\\Path> <ValueName>  read one value back via in-tree REGF reader
  virtiofs-smoke            spawn virtiofsd (chroot sandbox), wait socket, terminate
  provision-prefix [--execute]          Wine prefix plan (dry-run unless --execute)
  check-registry [--nk-tree <path>]     NK registry gate probe (R-01)
  launch-plan <exe> [--sdb <file.sdb>] [--layers '<value>'] [--size N] [--checksum N]
                                        appcompat shim fix plan for the loader seam (plan-level only)
  launch <exe> [--dry-run] [--print-env] [--plan <launch-plan.json>]
               [--ntlayer <path>] [--sysroot <path>] [--viewer-dir <path>] [-- <args...>]
                                        consume launch-plan.json (malformed = refuse,
                                        other exe/missing = empty plan), set shim env
                                        tags (__COMPAT_LAYER, RT_SHIM_*), run donor
                                        ntlayer <sysroot> C:\\windows\\system32\\<exe>
                                        (glue tags only; in-process shims NOT done)
  winpriv-argv <exe> [--plan <launch-plan.json>]
               [--reg-override 'HKCU\\Key|Value|REG_DWORD|1']
               [--file-redirect 'C:\\Src|Z:\\Dst'] [-- <args...>]
                                        print WinPrivCmd argv applying the plan
                                        in-process (dry-run; WinPriv not run here)
";

struct Opts {
    config: Option<PathBuf>,
    state_dir: Option<PathBuf>,
    args: Vec<String>,
}

fn parse_opts(argv: &[String]) -> Result<Opts> {
    let mut opts = Opts {
        config: None,
        state_dir: None,
        args: Vec::new(),
    };
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--config" => {
                i += 1;
                opts.config = Some(PathBuf::from(argv.get(i).ok_or("--config needs a path")?));
            }
            "--state-dir" => {
                i += 1;
                opts.state_dir = Some(PathBuf::from(
                    argv.get(i).ok_or("--state-dir needs a path")?,
                ));
            }
            a => opts.args.push(a.to_string()),
        }
        i += 1;
    }
    Ok(opts)
}

fn load_config(opts: &Opts) -> Result<Config> {
    let mut cfg = match &opts.config {
        Some(p) => Config::load(p)?,
        None => Config::default(),
    };
    if let Some(d) = &opts.state_dir {
        cfg.state_dir = d.display().to_string();
    }
    Ok(cfg)
}

fn state_dir(cfg: &Config) -> PathBuf {
    PathBuf::from(&cfg.state_dir)
}

fn cmd_up(cfg: &Config, dry_run: bool) -> Result<()> {
    let q_argv = qemu_argv(cfg);
    let v_argv = virtiofsd_argv(cfg)?; // share-dir guard, fail closed
    let plan = prefix_plan(cfg);
    println!("prefix plan (host provisions, guest runs from Z:):");
    for step in &plan.steps {
        println!("  {step}");
    }
    println!("virtiofsd argv: {}", v_argv.join(" "));
    println!("qemu argv: {}", q_argv.join(" "));

    let blocked = |reason: String| -> Result<()> {
        let st = RunState {
            state: if dry_run {
                "dry-run".into()
            } else {
                "blocked".into()
            },
            reason: reason.clone(),
            qemu_pid: None,
            virtiofsd_pid: None,
            qemu_argv: q_argv.clone(),
            virtiofsd_argv: v_argv.clone(),
        };
        let path = st.write(&state_dir(cfg))?;
        println!("{}: {reason}", st.state);
        println!("run-state: {}", path.display());
        Ok(())
    };

    if dry_run {
        return blocked("--dry-run requested; nothing spawned".into());
    }
    if find_binary(&cfg.virtiofsd_binary).is_none() {
        return blocked(format!(
            "virtiofsd not found: searched PATH for '{}' (install virtiofsd or set [virtiofs] binary in nk-stack.toml); refusing to fake the virtio-fs share",
            cfg.virtiofsd_binary
        ));
    }
    if find_binary(&cfg.qemu_binary).is_none() {
        return blocked(format!(
            "qemu not found: searched PATH for '{}'",
            cfg.qemu_binary
        ));
    }
    if !Path::new(&cfg.shared_dir).is_dir() {
        return blocked(format!(
            "virtiofs shared_dir '{}' does not exist; create the dedicated share directory first",
            cfg.shared_dir
        ));
    }

    // Real spawn path (unproven in container: virtiofsd absent).
    // Single-writer profile lock first; holder becomes the QEMU pid
    // and the lockfile outlives this CLI until `down`.
    let lock = ProfileLock::acquire(Path::new(&cfg.virtual_store_dir))?;
    let mut vchild = spawn_virtiofsd(cfg)?;
    let qchild = match spawn_qemu(cfg) {
        Ok(c) => c,
        Err(e) => {
            let _ = vchild.kill();
            return Err(e);
        }
    };
    lock.set_holder_pid(qchild.id())?;
    std::mem::forget(lock); // lockfile held by the running stack; `down` removes it
    let st = RunState {
        state: "running".into(),
        reason: "virtiofsd + QEMU spawned; guest boot UNPROVEN until serial log shows NK cmd.exe"
            .into(),
        qemu_pid: Some(qchild.id()),
        virtiofsd_pid: Some(vchild.id()),
        qemu_argv: q_argv,
        virtiofsd_argv: v_argv,
    };
    let path = st.write(&state_dir(cfg))?;
    println!(
        "running: qemu pid {}, virtiofsd pid {} (guest boot unproven; check `nk-stack logs`)",
        qchild.id(),
        vchild.id()
    );
    println!("run-state: {}", path.display());
    Ok(())
}

fn kill_pid(pid: u32, what: &str) {
    // std has no signal API; /bin/kill is the host tool for this.
    match std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
    {
        Ok(s) if s.success() => println!("sent SIGTERM to {what} pid {pid}"),
        Ok(s) => println!("kill {what} pid {pid}: exit {s} (already gone?)"),
        Err(e) => println!("kill {what} pid {pid} failed: {e}"),
    }
}

fn cmd_down(cfg: &Config) -> Result<()> {
    let dir = state_dir(cfg);
    match RunState::read(&dir)? {
        None => println!(
            "down: no run-state.json in {}; nothing recorded running",
            dir.display()
        ),
        Some(st) => {
            // SDD order: app, UE-V, unmount, virtiofsd, QEMU. We own
            // only QEMU+virtiofsd; stop QEMU (guest) first so the
            // share is not yanked from under it, then virtiofsd.
            if let Some(pid) = st.qemu_pid {
                kill_pid(pid, "qemu");
            }
            if let Some(pid) = st.virtiofsd_pid {
                kill_pid(pid, "virtiofsd");
            }
            if st.qemu_pid.is_none() && st.virtiofsd_pid.is_none() {
                println!(
                    "down: state was '{}' ({}); nothing was running",
                    st.state, st.reason
                );
            }
            let lock = Path::new(&cfg.virtual_store_dir).join("profile.lock");
            if lock.exists() {
                std::fs::remove_file(&lock)
                    .map_err(|e| format!("remove {}: {e}", lock.display()))?;
                println!("released profile lock {}", lock.display());
            }
            let stopped = RunState {
                state: "stopped".into(),
                reason: format!("down from '{}'", st.state),
                qemu_pid: None,
                virtiofsd_pid: None,
                qemu_argv: Vec::new(),
                virtiofsd_argv: Vec::new(),
            };
            stopped.write(&dir)?;
            println!("state: stopped");
        }
    }
    Ok(())
}

fn cmd_status(cfg: &Config) -> Result<()> {
    let dir = state_dir(cfg);
    match RunState::read(&dir)? {
        Some(st) => {
            println!("state: {}", st.state);
            println!("reason: {}", st.reason);
            println!(
                "qemu_pid: {}",
                st.qemu_pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "null".into())
            );
            println!(
                "virtiofsd_pid: {}",
                st.virtiofsd_pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "null".into())
            );
        }
        None => println!("state: stopped (no run-state.json in {})", dir.display()),
    }
    for (label, bin) in [
        ("qemu", &cfg.qemu_binary),
        ("virtiofsd", &cfg.virtiofsd_binary),
        ("wine", &"wine".to_string()),
    ] {
        match find_binary(bin) {
            Some(p) => println!("{label}: {} ({})", bin, p.display()),
            None => println!("{label}: {bin} NOT FOUND on PATH"),
        }
    }
    println!(
        "shared_dir: {} (exists: {})",
        cfg.shared_dir,
        Path::new(&cfg.shared_dir).is_dir()
    );
    println!(
        "prefix: {} mono {} guest RuntimePath {}",
        cfg.prefix_path,
        cfg.mono_version,
        cfg.mono_runtime_path_guest()
    );
    println!("profile virtual_store_dir: {}", cfg.virtual_store_dir);
    match LaunchPlan::read_json(&dir)? {
        Some(json) => println!("launch-plan.json:\n{json}"),
        None => println!("launch-plan: none recorded (run `nk-stack launch-plan <exe>`)"),
    }
    println!("membrane: no NK guest boot / virtio-fs mount / UE-V run proven by this tool");
    Ok(())
}

fn cmd_logs(cfg: &Config, lines: usize, follow: bool) -> Result<()> {
    let path = Path::new(&cfg.serial_log);
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            println!(
                "logs: cannot read {}: {e} (guest never booted under nk-stack?)",
                path.display()
            );
            return Ok(());
        }
    };
    let all: Vec<&str> = text.lines().collect();
    for line in &all[all.len().saturating_sub(lines)..] {
        println!("{line}");
    }
    if follow {
        let mut seen = text.len();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if let Ok(t) = std::fs::read_to_string(path) {
                if t.len() > seen {
                    print!("{}", &t[seen..]);
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                    seen = t.len();
                }
            }
        }
    }
    Ok(())
}

fn snapshot_dir(cfg: &Config, name: &str) -> Result<PathBuf> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == ".." || name == "." {
        return Err(format!("bad snapshot name '{name}'"));
    }
    Ok(state_dir(cfg).join("snapshots").join(name))
}

fn cmd_snapshot(cfg: &Config, name: &str) -> Result<()> {
    let dest = snapshot_dir(cfg, name)?;
    let lock = ProfileLock::acquire(Path::new(&cfg.virtual_store_dir))?;
    let n = snapshot_profile(Path::new(&cfg.virtual_store_dir), &dest);
    lock.release()?;
    println!("snapshot '{name}': {} files -> {}", n?, dest.display());
    Ok(())
}

fn cmd_restore(cfg: &Config, name: &str) -> Result<()> {
    let src = snapshot_dir(cfg, name)?;
    let lock = ProfileLock::acquire(Path::new(&cfg.virtual_store_dir))?;
    let n = restore_profile(&src, Path::new(&cfg.virtual_store_dir));
    lock.release()?;
    println!(
        "restore '{name}': {} files -> {}",
        n?, cfg.virtual_store_dir
    );
    Ok(())
}

fn cmd_provision_prefix(cfg: &Config, execute: bool) -> Result<()> {
    let plan = prefix_plan(cfg);
    println!("prefix: {}", plan.prefix_path);
    for step in &plan.steps {
        println!("  {step}");
    }
    println!(
        "wineboot argv: {} (env {:?})",
        plan.wineboot_argv.join(" "),
        plan.env
    );
    println!("mono reg argv: {}", plan.mono_reg_argv.join(" "));
    if !execute {
        println!("dry-run: nothing executed (pass --execute to run wineboot --init)");
        return Ok(());
    }
    std::fs::create_dir_all(&plan.prefix_path).map_err(|e| format!("create prefix dir: {e}"))?;
    let status = std::process::Command::new(&plan.wineboot_argv[0])
        .args(&plan.wineboot_argv[1..])
        .envs(plan.env.iter().cloned())
        .status()
        .map_err(|e| format!("spawn wineboot: {e}"))?;
    if !status.success() {
        return Err(format!("wineboot --init failed: {status}"));
    }
    println!("wineboot --init done; Mono payload install + RuntimePath step still manual/unproven");
    Ok(())
}


fn cmd_launch_plan(cfg: &Config, args: &[String]) -> Result<()> {
    let exe = args.get(1).ok_or("launch-plan needs <exe>")?.clone();
    let mut sdb_path: Option<PathBuf> = None;
    let mut layers: Option<String> = None;
    let mut size: Option<u32> = None;
    let mut checksum: Option<u32> = None;
    let mut i = 2;
    while i < args.len() {
        let val = |i: usize, flag: &str| -> Result<String> {
            args.get(i + 1).cloned().ok_or_else(|| format!("{flag} needs a value"))
        };
        match args[i].as_str() {
            "--sdb" => { sdb_path = Some(PathBuf::from(val(i, "--sdb")?)); i += 1; }
            "--layers" => { layers = Some(val(i, "--layers")?); i += 1; }
            "--size" => { size = Some(val(i, "--size")?.parse().map_err(|_| "--size needs a number")?); i += 1; }
            "--checksum" => { checksum = Some(val(i, "--checksum")?.parse().map_err(|_| "--checksum needs a number")?); i += 1; }
            other => return Err(format!("launch-plan: unknown arg {other}")),
        }
        i += 1;
    }
    // Real file on disk: its size is identity data apphelp would use.
    if size.is_none() {
        if let Ok(meta) = std::fs::metadata(&exe) {
            if meta.is_file() {
                size = u32::try_from(meta.len()).ok();
            }
        }
    }
    let sdb_bytes = match &sdb_path {
        Some(p) => Some(std::fs::read(p).map_err(|e| format!("read sdb {}: {e}", p.display()))?),
        None => None,
    };
    let req = LaunchPlanRequest { exe, size, checksum, pe_checksum: None };
    let plan = launch_plan(&req, sdb_bytes.as_deref(), layers.as_deref())?;
    print!("{}", plan.report());
    let path = plan.write(&state_dir(cfg))?;
    println!("recorded: {}", path.display());
    Ok(())
}

/// Consume the recorded launch plan and launch through donor
/// ntlayer, same invocation shape as lx-services/dwm-top/run-dwm.sh.
/// Malformed plan refuses before anything spawns; a plan for a
/// different exe (or none) is an empty plan and changes nothing.
fn cmd_launch(cfg: &Config, args: &[String]) -> Result<()> {
    let exe = args.get(1).ok_or("launch needs <exe>")?.clone();
    if exe.starts_with('-') {
        return Err(format!("launch: exe must come first, got '{exe}'"));
    }
    let mut dry_run = false;
    let mut print_env = false;
    let mut plan_path: Option<PathBuf> = None;
    let mut ntlayer = "donors/code/nekont/ntlayer".to_string();
    let mut sysroot = "donors/code/nekont/sysroot".to_string();
    let mut viewer_dir = "lx-services/dwm-top/bin".to_string();
    let mut extra: Vec<String> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        let val = |i: usize, flag: &str| -> Result<String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match args[i].as_str() {
            "--dry-run" => dry_run = true,
            "--print-env" => print_env = true,
            "--plan" => {
                plan_path = Some(PathBuf::from(val(i, "--plan")?));
                i += 1;
            }
            "--ntlayer" => {
                ntlayer = val(i, "--ntlayer")?;
                i += 1;
            }
            "--sysroot" => {
                sysroot = val(i, "--sysroot")?;
                i += 1;
            }
            "--viewer-dir" => {
                viewer_dir = val(i, "--viewer-dir")?;
                i += 1;
            }
            "--" => {
                extra.extend(args[i + 1..].iter().cloned());
                break;
            }
            other => return Err(format!("launch: unknown arg {other}")),
        }
        i += 1;
    }
    let applied = match &plan_path {
        Some(p) => consume_launch_plan_file(p, &exe)?,
        None => consume_launch_plan(&state_dir(cfg), &exe)?,
    };
    if print_env {
        // run-dwm.sh evals this; stdout carries ONLY export lines.
        print!("{}", shell_env_lines(&applied.env));
        return Ok(());
    }
    print!("{}", applied.report());
    let argv = ntlayer_launch_argv(&ntlayer, &sysroot, &exe, &extra);
    let env = ntlayer_launch_env(&viewer_dir, &applied);
    println!("env:");
    for (k, v) in &env {
        println!("  {k}={v}");
    }
    println!("argv: {}", argv.join(" "));
    if dry_run {
        println!("dry-run: nothing spawned (ntlayer presence not required)");
        return Ok(());
    }
    if !Path::new(&ntlayer).is_file() {
        return Err(format!(
            "launch: no {ntlayer} - build donor first (donors/code/nekont/build.sh); refusing to fake it"
        ));
    }
    if !Path::new(&sysroot).is_dir() {
        return Err(format!(
            "launch: no {sysroot} sysroot - build donor first (donors/code/nekont/build.sh)"
        ));
    }
    let status = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .envs(env.iter().cloned())
        .status()
        .map_err(|e| format!("spawn ntlayer: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("ntlayer exited with {status}"))
    }
}

fn default_nk_tree() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("NK_TREE") {
        return Some(PathBuf::from(p));
    }
    for cand in [
        "donors/code/jgarzik-nk",
        "../../donors/code/jgarzik-nk",
        "../donors/code/jgarzik-nk",
    ] {
        let p = PathBuf::from(cand);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

/// Print the WinPrivCmd argv that would apply the recorded plan
/// in-process inside the guest. Dry-run only: WinPriv itself is a
/// Windows binary, not built or run in this container.
fn cmd_winpriv_argv(cfg: &Config, args: &[String]) -> Result<()> {
    let exe = args.get(1).ok_or("winpriv-argv needs <exe>")?.clone();
    if exe.starts_with('-') {
        return Err(format!("winpriv-argv: exe must come first, got '{exe}'"));
    }
    let mut plan_path: Option<PathBuf> = None;
    let mut reg_overrides: Vec<String> = Vec::new();
    let mut file_redirects: Vec<(String, String)> = Vec::new();
    let mut extra: Vec<String> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        let val = |i: usize, flag: &str| -> Result<String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match args[i].as_str() {
            "--plan" => {
                plan_path = Some(PathBuf::from(val(i, "--plan")?));
                i += 1;
            }
            "--reg-override" => {
                reg_overrides.push(val(i, "--reg-override")?);
                i += 1;
            }
            "--file-redirect" => {
                let spec = val(i, "--file-redirect")?;
                let (src, dst) = spec
                    .split_once('|')
                    .ok_or("file-redirect needs 'Src|Dst'")?;
                file_redirects.push((src.to_string(), dst.to_string()));
                i += 1;
            }
            "--" => {
                extra.extend(args[i + 1..].iter().cloned());
                break;
            }
            other => return Err(format!("winpriv-argv: unknown arg {other}")),
        }
        i += 1;
    }
    let applied = match &plan_path {
        Some(p) => consume_launch_plan_file(p, &exe)?,
        None => consume_launch_plan(&state_dir(cfg), &exe)?,
    };
    let out = winpriv_argv(&applied, &reg_overrides, &file_redirects, &extra)?;
    println!("argv: {}", out.argv.join(" "));
    if let Some(lie) = &out.version_lie {
        println!(
            "version-lie: {lie} via rt_versionlie.dll (set RT_SHIM_VERSION_LIE={lie}, load DLL into target; WinPriv has no version switch)"
        );
    }
    if out.unmapped.is_empty() {
        println!("unmapped plan actions: none");
    } else {
        println!(
            "unmapped plan actions (no WinPriv switch, NOT applied): {}",
            out.unmapped.join(", ")
        );
    }
    println!("dry-run: WinPrivCmd not run here (Windows binary, guest/PC step)");
    Ok(())
}

fn run() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let opts = parse_opts(&argv)?;
    let cfg = load_config(&opts)?;
    let args = &opts.args;
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    match cmd {
        "up" => cmd_up(&cfg, args.iter().any(|a| a == "--dry-run")),
        "down" => cmd_down(&cfg),
        "status" => cmd_status(&cfg),
        "logs" => {
            let mut lines = 50usize;
            let mut follow = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--lines" => {
                        i += 1;
                        lines = args
                            .get(i)
                            .ok_or("--lines needs N")?
                            .parse()
                            .map_err(|_| "--lines needs a number")?;
                    }
                    "--follow" => follow = true,
                    other => return Err(format!("logs: unknown arg {other}")),
                }
                i += 1;
            }
            cmd_logs(&cfg, lines, follow)
        }
        "snapshot" => cmd_snapshot(&cfg, args.get(1).ok_or("snapshot needs <name>")?),
        "restore" => cmd_restore(&cfg, args.get(1).ok_or("restore needs <name>")?),
        "provision-regf" => {
            let manifest_path = args
                .get(1)
                .ok_or("provision-regf needs <manifest> <out.hiv>")?;
            let out = args
                .get(2)
                .ok_or("provision-regf needs <manifest> <out.hiv>")?;
            let text = std::fs::read_to_string(manifest_path)
                .map_err(|e| format!("read manifest {manifest_path}: {e}"))?;
            let n = write_regf_file(&text, Path::new(out))?;
            println!(
                "provision-regf: wrote {n} bytes of real REGF (regf signature verified) to {out}"
            );
            Ok(())
        }
        "virtiofs-smoke" => {
            let smoke = virtiofs_smoke(&cfg)?;
            println!(
                "virtiofs-smoke: virtiofsd pid {} socket {} shared_dir {} sandbox={} (host-side only; guest mount unproven)",
                smoke.pid, smoke.socket, smoke.shared_dir, cfg.virtiofs_sandbox
            );
            println!("virtiofsd argv: {}", smoke.argv.join(" "));
            Ok(())
        }
        "read-regf" => {
            let hive_path = args.get(1).ok_or("read-regf needs <hive> <Key\\Path> <ValueName>")?;
            let key_path = args.get(2).ok_or("read-regf needs <hive> <Key\\Path> <ValueName>")?;
            let value_name = args.get(3).ok_or("read-regf needs <hive> <Key\\Path> <ValueName>")?;
            let bytes = std::fs::read(hive_path)
                .map_err(|e| format!("read hive {hive_path}: {e}"))?;
            let data = read_regf_value(&bytes, key_path, value_name)?;
            let units: Vec<u16> = data
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            match String::from_utf16(&units) {
                Ok(text) => println!(
                    "read-regf: {key_path}\\{value_name} = {:?} ({} bytes)",
                    text.trim_end_matches('\0'),
                    data.len()
                ),
                Err(_) => println!(
                    "read-regf: {key_path}\\{value_name} = {} raw bytes",
                    data.len()
                ),
            }
            Ok(())
        }
        "launch-plan" => cmd_launch_plan(&cfg, args),
        "launch" => cmd_launch(&cfg, args),
        "winpriv-argv" => cmd_winpriv_argv(&cfg, args),
        "provision-prefix" => cmd_provision_prefix(&cfg, args.iter().any(|a| a == "--execute")),
        "check-registry" => {
            let mut tree = None;
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--nk-tree" {
                    i += 1;
                    tree = Some(PathBuf::from(args.get(i).ok_or("--nk-tree needs a path")?));
                } else {
                    return Err(format!("check-registry: unknown arg {}", args[i]));
                }
                i += 1;
            }
            let tree = tree
                .or_else(default_nk_tree)
                .ok_or("NK donor tree not found; pass --nk-tree donors/code/jgarzik-nk")?;
            let gate = check_registry(&tree)?;
            print!("{}", gate.report());
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nk-stack: error: {e}");
            ExitCode::FAILURE
        }
    }
}
