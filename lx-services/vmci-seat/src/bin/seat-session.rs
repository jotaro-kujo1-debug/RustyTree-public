//! Session lifecycle client for the NK logon arm seat:
//! svc82 logon-arm, svc83 logoff, and svc84 shutdown against
//! whatever seat
//! answers at <addr>, plus a membrane stub seat server for
//! container tests.
//!
//! Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
//! root/session/shell/profile. A real Windows Start Menu Log
//! Off / Shut Down ends the user's session through the logon
//! authority; this client is how the shell's LOG OFF / SHUT
//! DOWN rows (dwm-top menu-launch.sh --logoff / --shutdown)
//! request that over the seat instead of spawning anything on
//! the host. Shutdown here powers nothing off. Arm off NK; NK
//! upstream untouched.
//!
//! Usage:
//!   seat-session logon-arm <addr> --user <u> --domain <d>
//!     --secret-ref lsa:DefaultPassword [--session <n>=1]
//!     [--count <n>] [--force]
//!   seat-session logoff <addr> --session <n>=1 --user <u>
//!     [--force]
//!   seat-session shutdown <addr> --session <n>=1 --user <u>
//!     [--force]
//!   seat-session serve-stub <addr>
//!
//! Exit codes exact: 0 = arm established / logoff or shutdown
//! accepted by the answerer, 2 = refused (answerer refusal or
//! bad request shape, nothing changed), 6 = seat unreachable /
//! transport or malformed reply (fail closed, never a fake
//! logoff/shutdown). Membrane: loopback stub answerer proves
//! the wire only; logoff/shutdown established=false always --
//! no NK guest session is ended here and nothing is powered
//! off. A plaintext --password is refused un-echoed.

use rt_vmci_seat::{serve_stub_nk_tcp, SeatClient};
use std::net::TcpListener;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "usage: seat-session logon-arm <addr> --user <u> --domain <d> \
--secret-ref lsa:DefaultPassword [--session <n>=1] [--count <n>] [--force]\n\
       seat-session logoff <addr> --session <n>=1 --user <u> [--force]\n\
       seat-session shutdown <addr> --session <n>=1 --user <u> [--force]\n\
       seat-session serve-stub <addr>";

fn flag_val(args: &[String], i: &mut usize) -> Option<String> {
    *i += 1;
    args.get(*i).cloned()
}

fn connect(addr: &str) -> Result<SeatClient, ExitCode> {
    SeatClient::connect_tcp(addr, Duration::from_millis(2000)).map_err(|e| {
        eprintln!("seat-session: connect {addr}: {e:?} (fail closed)");
        ExitCode::from(6)
    })
}

fn logon_arm(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut cfg = nk_logon::LogonConfig::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--user" => match flag_val(args, &mut i) {
                Some(v) => cfg.user = v,
                None => return ExitCode::from(2),
            },
            "--domain" => match flag_val(args, &mut i) {
                Some(v) => cfg.domain = v,
                None => return ExitCode::from(2),
            },
            "--secret-ref" => match flag_val(args, &mut i) {
                Some(v) => cfg.secret_ref = v,
                None => return ExitCode::from(2),
            },
            "--session" => match flag_val(args, &mut i)
                .and_then(|v| v.parse().ok())
            {
                Some(v) => cfg.target_session = v,
                None => return ExitCode::from(2),
            },
            "--count" => match flag_val(args, &mut i)
                .and_then(|v| v.parse().ok())
            {
                Some(v) => cfg.auto_logon_count = Some(v),
                None => return ExitCode::from(2),
            },
            "--force" => cfg.force_auto_logon = true,
            other => {
                eprintln!("seat-session: unknown arg {other:?}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let Some(payload) = nk_logon::encode_arm_request(&cfg) else {
        eprintln!("seat-session: logon-arm request does not encode (fail closed)");
        return ExitCode::from(2);
    };
    let mut seat = match connect(&addr) {
        Ok(s) => s,
        Err(c) => return c,
    };
    match seat.logon_arm(&payload) {
        Ok(r) => {
            println!(
                "seat-session svc82 established={} steps_ok={} steps_total={} unwound={} session={} user={}",
                r.established as u32, r.steps_ok, r.steps_total, r.unwound,
                cfg.target_session, cfg.user
            );
            for line in r.text.lines() {
                println!("svc82: {line}");
            }
            if r.established {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            eprintln!("seat-session: svc82 logon-arm: {e:?} (fail closed)");
            ExitCode::from(6)
        }
    }
}

/// Exact refusal token for the summary line, classified from
/// the answerer's own refusal text; anything unrecognized is
/// seat-refused, never guessed finer.
fn logoff_reason(text: &str) -> &'static str {
    if text.contains("no interactive session is armed") {
        "no-session-armed"
    } else if text.contains("armed interactive session is") {
        "wrong-session"
    } else if text.contains("different user") {
        "wrong-user"
    } else if text.contains("session 0 is services-only") {
        "session-zero"
    } else if text.contains("no user:") {
        "no-user"
    } else if text.contains("bad user name") {
        "bad-user"
    } else {
        "seat-refused"
    }
}

fn logoff(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut cfg = nk_logon::LogoffConfig {
        session: 0,
        user: String::new(),
        force: false,
    };
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--session" => match flag_val(args, &mut i)
                .and_then(|v| v.parse().ok())
            {
                Some(v) => cfg.session = v,
                None => return ExitCode::from(2),
            },
            "--user" => match flag_val(args, &mut i) {
                Some(v) => cfg.user = v,
                None => return ExitCode::from(2),
            },
            "--force" => cfg.force = true,
            other => {
                eprintln!("seat-session: unknown arg {other:?}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let Some(payload) = nk_logon::encode_logoff_request(&cfg) else {
        eprintln!("seat-session: logoff request does not encode (fail closed)");
        return ExitCode::from(2);
    };
    let mut seat = match connect(&addr) {
        Ok(s) => s,
        Err(c) => return c,
    };
    match seat.logoff(&payload) {
        Ok(r) => {
            println!(
                "seat-session svc83 logged_off={} established={} steps_ok={} steps_total={} session={} user={} force={} reason={}",
                r.logged_off as u32, r.established as u32, r.steps_ok,
                r.steps_total, cfg.session, cfg.user, cfg.force as u32,
                if r.logged_off { "none" } else { logoff_reason(&r.text) }
            );
            for line in r.text.lines() {
                println!("svc83: {line}");
            }
            if r.logged_off {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            eprintln!("seat-session: svc83 logoff: {e:?} (fail closed)");
            ExitCode::from(6)
        }
    }
}

/// Exact refusal token for the summary line, classified from
/// the answerer's own refusal text; anything unrecognized is
/// seat-refused, never guessed finer.
fn shutdown_reason(text: &str) -> &'static str {
    if text.contains("no interactive session is armed") {
        "no-session-armed"
    } else if text.contains("armed interactive session is") {
        "wrong-session"
    } else if text.contains("different user") {
        "wrong-user"
    } else if text.contains("session 0 is services-only") {
        "session-zero"
    } else if text.contains("no user:") {
        "no-user"
    } else if text.contains("bad user name") {
        "bad-user"
    } else {
        "seat-refused"
    }
}

fn shutdown(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut cfg = nk_logon::ShutdownConfig {
        session: 0,
        user: String::new(),
        force: false,
    };
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--session" => match flag_val(args, &mut i)
                .and_then(|v| v.parse().ok())
            {
                Some(v) => cfg.session = v,
                None => return ExitCode::from(2),
            },
            "--user" => match flag_val(args, &mut i) {
                Some(v) => cfg.user = v,
                None => return ExitCode::from(2),
            },
            "--force" => cfg.force = true,
            other => {
                eprintln!("seat-session: unknown arg {other:?}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let Some(payload) = nk_logon::encode_shutdown_request(&cfg) else {
        eprintln!("seat-session: shutdown request does not encode (fail closed)");
        return ExitCode::from(2);
    };
    let mut seat = match connect(&addr) {
        Ok(s) => s,
        Err(c) => return c,
    };
    match seat.shutdown(&payload) {
        Ok(r) => {
            println!(
                "seat-session svc84 shut_down={} established={} steps_ok={} steps_total={} session={} user={} force={} reason={}",
                r.shut_down as u32, r.established as u32, r.steps_ok,
                r.steps_total, cfg.session, cfg.user, cfg.force as u32,
                if r.shut_down { "none" } else { shutdown_reason(&r.text) }
            );
            for line in r.text.lines() {
                println!("svc84: {line}");
            }
            if r.shut_down {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            eprintln!("seat-session: svc84 shutdown: {e:?} (fail closed)");
            ExitCode::from(6)
        }
    }
}

fn serve_stub(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("seat-session: bind {addr}: {e}");
            return ExitCode::from(6);
        }
    };
    match listener.local_addr() {
        Ok(local) => println!("seat-session stub listening {local}"),
        Err(e) => {
            eprintln!("seat-session: local_addr: {e}");
            return ExitCode::from(6);
        }
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    match serve_stub_nk_tcp(listener) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("seat-session: serve-stub: {e:?}");
            ExitCode::from(6)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Refuse plaintext before anything can echo it.
    if args
        .iter()
        .any(|a| a == "--password" || a.starts_with("--password="))
    {
        eprintln!(
            "seat-session: {}",
            nk_logon::Error::PlaintextPasswordRefused
        );
        return ExitCode::from(2);
    }
    match args.first().map(|s| s.as_str()) {
        Some("logon-arm") => logon_arm(&args[1..]),
        Some("logoff") => logoff(&args[1..]),
        Some("shutdown") => shutdown(&args[1..]),
        Some("serve-stub") => serve_stub(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
