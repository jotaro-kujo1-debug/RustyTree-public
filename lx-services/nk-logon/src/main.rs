//! nk-logon CLI. Plan/applier for Winlogon autologon into the
//! one interactive session. Never accepts a password: a
//! `--password` flag is refused without echoing its value.

use nk_logon::{
    encode_logoff_request, encode_shutdown_request, plan, write_hive_fragment,
    Error, LogoffConfig, LogonConfig, ShutdownConfig, Target,
};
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
before first winlogon start. No password is ever accepted here.

nk-logon logoff --session <n>=1 --user <name> [--force]

Membrane only: validates the session-bound logoff request shape
(session >= 1, no session-0 fallback, user required) and renders
it exact. It sends nothing and ends no session: the request
travels to the logon authority over seat svc83 (vmci-seat
seat-session logoff), established=false until a real NK guest
session is logged off.

nk-logon shutdown --session <n>=1 --user <name> [--force]

Membrane only: validates the session-bound shutdown request
shape (session >= 1, no session-0 fallback, user required) and
renders it exact. It sends nothing, ends no session, and powers
nothing off: the request travels to the logon authority over
seat svc84 (vmci-seat seat-session shutdown), established=false
until a real NK guest session is shut down.";

fn run(args: &[String]) -> Result<String, String> {
    // Refuse plaintext before anything can echo it. The value is
    // never read into an error, log, or plan.
    if args.iter().any(|a| a == "--password" || a.starts_with("--password=")) {
        return Err(Error::PlaintextPasswordRefused.to_string());
    }
    if args.first().map(|s| s.as_str()) == Some("logoff") {
        return logoff_request(&args[1..]);
    }
    if args.first().map(|s| s.as_str()) == Some("shutdown") {
        return shutdown_request(&args[1..]);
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

/// Logoff request validation/render only (membrane): exact
/// shape check, nothing sent, no session ended. The seat
/// svc83 call itself is vmci-seat's seat-session client.
fn logoff_request(args: &[String]) -> Result<String, String> {
    let mut cfg = LogoffConfig { session: 0, user: String::new(), force: false };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--session" => {
                cfg.session = val(&mut i)?
                    .parse()
                    .map_err(|_| "--session needs a number".to_string())?
            }
            "--user" => cfg.user = val(&mut i)?,
            "--force" => cfg.force = true,
            other => return Err(format!("unknown arg {other:?}\n{USAGE}")),
        }
        i += 1;
    }
    if cfg.session == 0 {
        return Err(Error::BadSession(0).to_string());
    }
    if cfg.user.is_empty() {
        return Err(Error::MissingUser.to_string());
    }
    if cfg.user.contains(['\\', '"']) || cfg.user.chars().any(|c| c.is_control())
        || cfg.user.trim() != cfg.user
    {
        return Err(Error::BadUser(cfg.user.clone()).to_string());
    }
    let payload = encode_logoff_request(&cfg)
        .ok_or_else(|| "logoff request does not encode (fail closed)".to_string())?;
    Ok(format!(
        "nk-logon logoff request (membrane; not sent, no session ended)\n\
         session={} user={} force={} wire-bytes={}\n\
         send over seat svc83 to the logon authority; established=false \
         until a real NK guest session is logged off\n",
        cfg.session, cfg.user, cfg.force as u32, payload.len()))
}

/// Shutdown request validation/render only (membrane): exact
/// shape check, nothing sent, no session ended, nothing
/// powered off. The seat svc84 call itself is vmci-seat's
/// seat-session client.
fn shutdown_request(args: &[String]) -> Result<String, String> {
    let mut cfg = ShutdownConfig { session: 0, user: String::new(), force: false };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--session" => {
                cfg.session = val(&mut i)?
                    .parse()
                    .map_err(|_| "--session needs a number".to_string())?
            }
            "--user" => cfg.user = val(&mut i)?,
            "--force" => cfg.force = true,
            other => return Err(format!("unknown arg {other:?}\n{USAGE}")),
        }
        i += 1;
    }
    if cfg.session == 0 {
        return Err(Error::BadSession(0).to_string());
    }
    if cfg.user.is_empty() {
        return Err(Error::MissingUser.to_string());
    }
    if cfg.user.contains(['\\', '"']) || cfg.user.chars().any(|c| c.is_control())
        || cfg.user.trim() != cfg.user
    {
        return Err(Error::BadUser(cfg.user.clone()).to_string());
    }
    let payload = encode_shutdown_request(&cfg)
        .ok_or_else(|| "shutdown request does not encode (fail closed)".to_string())?;
    Ok(format!(
        "nk-logon shutdown request (membrane; not sent, no session ended, nothing powered off)\n\
         session={} user={} force={} wire-bytes={}\n\
         send over seat svc84 to the logon authority; established=false \
         until a real NK guest session is shut down\n",
        cfg.session, cfg.user, cfg.force as u32, payload.len()))
}
