//! rt-bridge: plain-output CLI over rt-pod + rt-apps + rt-agent.
//!
//!   rt-bridge status           pod disk/container + agent health
//!   rt-bridge apps             app manifest (host-side list)
//!   rt-bridge launch <app>     RemoteApp window for one app
//!   rt-bridge desktop-entries  write KDE menu entries
//!   rt-bridge pod <cmd...>     pass through to pod.sh (guard intact)
//!
//! Exit codes: 0 ok, 1 refused/failed, 2 usage.

use std::process::{exit, Command};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(|s| s.as_str()) {
        Some("status") => status(),
        Some("apps") => apps(),
        Some("launch") => match args.get(1) {
            Some(name) => launch(name),
            None => usage(),
        },
        Some("desktop-entries") => desktop_entries(),
        Some("pod") => pod_passthrough(&args[1..]),
        _ => usage(),
    };
    exit(code);
}

fn usage() -> i32 {
    println!("usage: rt-bridge status|apps|launch <app>|desktop-entries|pod <check|up|down|backup|restore <dir>|logs>");
    2
}

fn status() -> i32 {
    let mut code = 0;
    match rt_pod::Pod::locate() {
        Some(pod) => {
            let (state, out) = pod.disk_state();
            println!("{}", out.text);
            println!("bridge: disk={} rdp={} screen={}", state.as_str(), rt_pod::RDP_ADDR, rt_pod::SCREEN_URL);
            if !out.ok {
                code = 1;
            }
        }
        None => {
            println!("REFUSED: pod.sh not found (set RT_POD_SH or run inside the RustyTree repo).");
            code = 1;
        }
    }
    let agent = rt_agent::Agent::default();
    println!("bridge: agent {} -> {}", agent.addr(), agent.health());
    code
}

fn apps() -> i32 {
    let cfg = rt_apps::load_config();
    let apps = rt_apps::load_apps(&cfg);
    for app in &apps {
        println!("{} | {} | {}", app.name, app.exe, app.icon);
    }
    println!("bridge: {} apps, rdp={}, user={}", apps.len(), cfg.rdp,
        cfg.user.as_deref().unwrap_or("(not configured)"));
    0
}

fn launch(name: &str) -> i32 {
    let cfg = rt_apps::load_config();
    let apps = rt_apps::load_apps(&cfg);
    let Some(app) = rt_apps::find_app(&apps, name) else {
        println!("REFUSED: no app named '{name}' in the manifest. Run: rt-bridge apps");
        return 1;
    };
    if !rt_pod::is_loopback(&cfg.rdp) {
        println!("REFUSED: RDP address {} is not loopback. Nothing launched.", cfg.rdp);
        return 1;
    }
    let argv = match rt_apps::remoteapp_argv(&cfg, app) {
        Ok(a) => a,
        Err(e) => {
            println!("{e}");
            return 1;
        }
    };
    // Dry-run mode for tests and for showing the exact command.
    if std::env::var("RT_BRIDGE_DRY_RUN").is_ok() {
        println!("bridge: would run: {}", argv.join(" "));
        return 0;
    }
    println!("bridge: launching {} as its own window via {}", app.name, cfg.rdp);
    match Command::new(&argv[0]).args(&argv[1..]).spawn() {
        Ok(_) => 0,
        Err(e) => {
            println!("REFUSED: could not start {}: {e}", argv[0]);
            1
        }
    }
}

fn desktop_entries() -> i32 {
    let cfg = rt_apps::load_config();
    let apps = rt_apps::load_apps(&cfg);
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let out_dir = std::env::var("RT_BRIDGE_DESKTOP_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from(&home).join(".local/share/applications"));
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        println!("REFUSED: cannot create {}: {e}", out_dir.display());
        return 1;
    }
    let bridge_bin = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "rt-bridge".to_string());
    let mut written = 0;
    for app in &apps {
        let path = out_dir.join(format!("rustytree-{}.desktop", rt_apps::slug(&app.name)));
        match std::fs::write(&path, rt_apps::desktop_entry(app, &bridge_bin)) {
            Ok(_) => {
                println!("wrote {}", path.display());
                written += 1;
            }
            Err(e) => println!("REFUSED: {}: {e}", path.display()),
        }
    }
    println!("bridge: {written} menu entries written");
    if written == apps.len() { 0 } else { 1 }
}

fn pod_passthrough(rest: &[String]) -> i32 {
    let Some(pod) = rt_pod::Pod::locate() else {
        println!("REFUSED: pod.sh not found (set RT_POD_SH or run inside the RustyTree repo).");
        return 1;
    };
    let out = match rest.first().map(|s| s.as_str()) {
        Some("check") => pod.check(),
        Some("status") => pod.status(),
        Some("up") => pod.up(),
        Some("down") => pod.down(),
        Some("backup") => pod.backup(),
        Some("logs") => pod.logs(),
        Some("restore") => match rest.get(1) {
            Some(d) => pod.restore(d),
            None => {
                println!("usage: rt-bridge pod restore <backup-dir>");
                return 2;
            }
        },
        _ => return usage(),
    };
    println!("{}", out.text);
    if out.ok { 0 } else { 1 }
}
