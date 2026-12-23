//! rope-launch CLI: one end-to-end launch run.
//! Usage: rope-launch <exe-name> [--layers '<value>'] [--sdb f]
//!        [--prefix dir] [--dotnet-exe f] [--work dir]
//!        [--fence-user u] [--fence-box b] [--fence-session n]
//!        [--logon-user u] [--logon-domain d] [--logon-count n] [--logon-force]
//!        [--seat-tcp addr] [--seat-timeout-ms n]
//! Seat transport: stub NK on 127.0.0.1 by default (membrane);
//! --seat-tcp points svc82/svc81 at an external seat address
//! over a real TcpStream, same length-prefixed frame.

use rope_launch::{default_template, run_rope, RopeConfig, SeatTransport};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(exe) = args.first().cloned() else {
        eprintln!("usage: rope-launch <exe-name> [--layers '<value>'] [--sdb f] [--prefix dir] [--dotnet-exe f] [--work dir] [--fence-user u] [--fence-box b] [--fence-session n] [--logon-user u] [--logon-domain d] [--logon-count n] [--logon-force] [--seat-tcp addr] [--seat-timeout-ms n]");
        return ExitCode::from(2);
    };
    let mut cfg = RopeConfig {
        exe_name: exe.clone(),
        bin_file_version: None,
        sdb_path: None,
        layers: None,
        template_xml: default_template(&exe),
        package_in: None,
        package_out: PathBuf::from("rope-package-out"),
        profile_root: PathBuf::from("rope-profile"),
        wine_prefix: None,
        dotnet_exe: None,
        fence_id: 79,
        timestamp: 1_700_000_000,
        fence_user: "mikal".into(),
        fence_box: exe.trim_end_matches(".exe").trim_end_matches(".EXE").to_string(),
        fence_session: 1,
        logon_user: "mikal".into(),
        logon_domain: "RUSTYTREE".into(),
        logon_secret_ref: "lsa:DefaultPassword".into(),
        logon_count: None,
        logon_force: false,
        seat_transport: SeatTransport::Stub,
        seat_timeout_ms: 2000,
    };
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--logon-force" {
            cfg.logon_force = true;
            i += 1;
            continue;
        }
        let val = args.get(i + 1).cloned();
        match args[i].as_str() {
            "--layers" => cfg.layers = val,
            "--sdb" => cfg.sdb_path = val.map(PathBuf::from),
            "--prefix" => cfg.wine_prefix = val.map(PathBuf::from),
            "--fence-user" => cfg.fence_user = val.unwrap_or_default(),
            "--fence-box" => cfg.fence_box = val.unwrap_or_default(),
            "--fence-session" => {
                cfg.fence_session = val.and_then(|v| v.parse().ok()).unwrap_or(0)
            }
            "--logon-user" => cfg.logon_user = val.unwrap_or_default(),
            "--logon-domain" => cfg.logon_domain = val.unwrap_or_default(),
            "--logon-count" => {
                cfg.logon_count = val.and_then(|v| v.parse().ok())
            }
            "--seat-tcp" => {
                cfg.seat_transport = SeatTransport::Tcp(val.unwrap_or_default())
            }
            "--seat-timeout-ms" => {
                cfg.seat_timeout_ms = val.and_then(|v| v.parse().ok()).unwrap_or(0)
            }
            "--dotnet-exe" => cfg.dotnet_exe = val.map(PathBuf::from),
            "--work" => {
                if let Some(w) = val {
                    let w = PathBuf::from(w);
                    cfg.profile_root = w.join("profile");
                    cfg.package_out = w.join("package-out");
                    let pkg_in = w.join("package-in");
                    if pkg_in.is_dir() {
                        cfg.package_in = Some(pkg_in);
                    }
                }
            }
            other => {
                eprintln!("rope-launch: unknown arg {other}");
                return ExitCode::from(2);
            }
        }
        i += 2;
    }
    match run_rope(&cfg) {
        Ok(rep) => {
            print!("{}", rep.render());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rope: FAILED {e}");
            ExitCode::from(1)
        }
    }
}
