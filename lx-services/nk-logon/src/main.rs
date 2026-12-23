//! nk-logon CLI. Plan/applier for Winlogon autologon into the
//! one interactive session. Never accepts a password: a
//! `--password` flag is refused without echoing its value.

use nk_logon::{plan, write_hive_fragment, Error, LogonConfig, Target};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
nk-logon plan --user <name> --domain <domain-or-computer-name> \\
  --secret-ref lsa:DefaultPassword [--count <n>] [--force] \\
  [--session <n>=1] [--existing-sessions <n,n,...>] \\
  [--target software-hive|nk-overlay] \\
  [--manifest-out <file>] [--hive-out <file.hiv>]

Membrane only: emits plan + optional manifest/REGF SOFTWARE-hive
fragment. Guest-side owed: merge fragment into guest SOFTWARE
hive and store LSA secret DefaultPassword via LsaStorePrivateData
before first winlogon start. No password is ever accepted here.";

fn run(args: &[String]) -> Result<String, String> {
    // Refuse plaintext before anything can echo it. The value is
    // never read into an error, log, or plan.
    if args.iter().any(|a| a == "--password" || a.starts_with("--password=")) {
        return Err(Error::PlaintextPasswordRefused.to_string());
    }
    if args.first().map(|s| s.as_str()) != Some("plan") {
        return Err(USAGE.into());
    }
    let mut cfg = LogonConfig::default();
    let mut manifest_out: Option<PathBuf> = None;
    let mut hive_out: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--user" => cfg.user = val(&mut i)?,
            "--domain" => cfg.domain = val(&mut i)?,
            "--secret-ref" => cfg.secret_ref = val(&mut i)?,
            "--count" => {
                cfg.auto_logon_count = Some(
                    val(&mut i)?
                        .parse()
                        .map_err(|_| "--count needs a number".to_string())?,
                )
            }
            "--force" => cfg.force_auto_logon = true,
            "--session" => {
                cfg.target_session = val(&mut i)?
                    .parse()
                    .map_err(|_| "--session needs a number".to_string())?
            }
            "--existing-sessions" => {
                let v = val(&mut i)?;
                cfg.existing_sessions = if v.is_empty() {
                    Vec::new()
                } else {
                    v.split(',')
                        .map(|s| s.trim().parse::<u32>())
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| "--existing-sessions needs comma-separated numbers".to_string())?
                };
            }
            "--target" => {
                cfg.target = match val(&mut i)?.as_str() {
                    "software-hive" => Target::SoftwareHive,
                    "nk-overlay" => Target::NkOverlay,
                    other => return Err(format!("unknown --target {other:?} (software-hive|nk-overlay)")),
                }
            }
            "--manifest-out" => manifest_out = Some(PathBuf::from(val(&mut i)?)),
            "--hive-out" => hive_out = Some(PathBuf::from(val(&mut i)?)),
            other => return Err(format!("unknown arg {other:?}\n{USAGE}")),
        }
        i += 1;
    }

    let p = plan(&cfg).map_err(|e| e.to_string())?;
    let mut out = p.render();
    if let Some(path) = &manifest_out {
        std::fs::write(path, p.manifest())
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        out.push_str(&format!("manifest: {} (nk-stack provision-regf input)\n", path.display()));
    }
    if let Some(path) = &hive_out {
        let n = write_hive_fragment(&p, path).map_err(|e| e.to_string())?;
        out.push_str(&format!(
            "hive fragment: {} ({n} bytes REGF, read-back verified, no DefaultPassword)\n",
            path.display()
        ));
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("nk-logon: {e}");
            ExitCode::FAILURE
        }
    }
}
