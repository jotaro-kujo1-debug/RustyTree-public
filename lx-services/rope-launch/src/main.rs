//! rope-launch CLI: one end-to-end launch run.
//! Usage: rope-launch <exe-name> [--layers '<value>'] [--sdb f]
//!        [--prefix dir] [--dotnet-exe f] [--work dir]

use rope_launch::{default_template, run_rope, RopeConfig};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(exe) = args.first().cloned() else {
        eprintln!("usage: rope-launch <exe-name> [--layers '<value>'] [--sdb f] [--prefix dir] [--dotnet-exe f] [--work dir]");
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
    };
    let mut i = 1;
    while i < args.len() {
        let val = args.get(i + 1).cloned();
        match args[i].as_str() {
            "--layers" => cfg.layers = val,
            "--sdb" => cfg.sdb_path = val.map(PathBuf::from),
            "--prefix" => cfg.wine_prefix = val.map(PathBuf::from),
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
