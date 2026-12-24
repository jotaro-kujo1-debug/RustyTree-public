//! Session lifecycle client for the NK logon arm seat:
//! svc82 logon-arm, svc83 logoff, svc84 shutdown, svc85
//! clipboard, svc86 shell-merge guest records, and svc87
//! frame/input ring records against
//! whatever seat answers at <addr>, plus a membrane stub
//! seat server for container tests.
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
//!     [--count <n>] [--force] [--sid <SID> --profile <dir>]
//!   seat-session logoff <addr> --session <n>=1 --user <u>
//!     [--force]
//!   seat-session shutdown <addr> --session <n>=1 --user <u>
//!     [--force]
//!   seat-session clipboard <addr> --verb
//!     arm|advertise|clear|request|supply --session <n>
//!     --user <u> [--formats <a,b>] [--format <tok>]
//!     [--generation <n>] [--ticket <n>] [--data-hex <hex>]
//!     [--extra <key=value>]...
//!   seat-session shell <addr> --record <shell-merge record>
//!   seat-session frame-input <addr> --verb
//!     input|poll-input|snapshot --sid <SID> --session <n>
//!     [--hwnd <n> --seq <n> --kind <1-4> --x <n> --y <n>
//!      --code <n> --flags <n>]
//!   seat-session serve-stub <addr>
//!
//! Exit codes exact: 0 = arm established / logoff, shutdown,
//! clipboard verb, shell record, or frame-input record
//! accepted by the answerer,
//! 2 = refused
//! (answerer semantic refusal or bad request shape, nothing
//! changed), 6 = seat unreachable / transport or malformed
//! reply, including a svc85 STATUS_INVALID_PARAMETER for
//! malformed wire (fail closed, never a fake logoff/
//! shutdown/clipboard change). Membrane: loopback stub
//! answerer proves the wire only; logoff/shutdown/clipboard
//! established=false always -- no NK guest session is ended
//! here, nothing is powered off, and no real clipboard is
//! touched. A plaintext --password is refused un-echoed.

use rt_vmci_seat::{
    encode_frame_input_request, encode_frame_poll_request,
    serve_stub_nk_tcp, InputEvent, SeatClient,
    FRAME_VERB_POLL_INPUT, FRAME_VERB_SNAPSHOT,
};
use std::net::TcpListener;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "usage: seat-session logon-arm <addr> --user <u> --domain <d> \
--secret-ref lsa:DefaultPassword [--session <n>=1] [--count <n>] [--force] \
[--sid <SID> --profile <dir>]\n\
       seat-session logoff <addr> --session <n>=1 --user <u> [--force]\n\
       seat-session shutdown <addr> --session <n>=1 --user <u> [--force]\n\
       seat-session clipboard <addr> --verb arm|advertise|clear|request|supply \
--session <n> --user <u> [--formats <a,b>] [--format <tok>] \
[--generation <n>] [--ticket <n>] [--data-hex <hex>] [--extra <key=value>]...\n\
       seat-session shell <addr> --record <shell-merge record>\n\
       seat-session frame-input <addr> --verb input|poll-input|snapshot \
--sid <SID> --session <n> [--hwnd <n> --seq <n> --kind <1-4> --x <n> \
--y <n> --code <n> --flags <n>]\n\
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
            // Expected identity binding carried on the arm;
            // seat snapshot binding line serves it back to
            // presenters (both or neither, nk-logon plan()).
            "--sid" => match flag_val(args, &mut i) {
                Some(v) => cfg.sid = v,
                None => return ExitCode::from(2),
            },
            "--profile" => match flag_val(args, &mut i) {
                Some(v) => cfg.profile = v,
                None => return ExitCode::from(2),
            },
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

/// Exact refusal token for the summary line, classified from
/// the answerer's own refusal text; anything unrecognized is
/// seat-refused, never guessed finer.
fn clipboard_reason(text: &str) -> &'static str {
    if text.contains("no clipboard owner is armed") {
        "not-armed"
    } else if text.contains("already armed for session") {
        "owner-armed"
    } else if text.contains("armed clipboard session is") {
        "wrong-session"
    } else if text.contains("different user") {
        "wrong-user"
    } else if text.contains("session 0 is services-only") {
        "session-zero"
    } else if text.contains("no user:") {
        "no-user"
    } else if text.contains("bad user name") {
        "bad-user"
    } else if text.contains("unknown clipboard format") {
        "unknown-format"
    } else if text.contains("duplicate format") {
        "duplicate-format"
    } else if text.contains("formats, cap is") {
        "too-many-formats"
    } else if text.contains("nothing advertised") {
        "nothing-advertised"
    } else if text.contains("stale generation") {
        "stale-generation"
    } else if text.contains("not in the current advertisement") {
        "format-not-advertised"
    } else if text.contains("already outstanding") {
        "render-pending"
    } else if text.contains("no outstanding render ticket") {
        "no-such-ticket"
    } else if text.contains("bad FileGroupDescriptorW") {
        "bad-descriptor"
    } else if text.contains("virtual-file FileContents stream refused") {
        "stream-refused"
    } else if text.contains("virtual-file staging refused") {
        "staging-refused"
    } else if text.contains("bad CF_HDROP file-list") {
        "bad-file-list"
    } else if text.contains("empty render payload") {
        "empty-payload"
    } else if text.contains("bytes over cap") {
        "oversize-payload"
    } else {
        "seat-refused"
    }
}

/// svc85 clipboard verb against the seat at <addr>: one verb
/// per connection, guest/host state persistent across
/// connections. Relevance, plain: UE-V + NK arms + Wine Mono
/// + fences, one root/session/shell/profile; the guest
/// clipboard service must speak the same svc85 wire as the
/// host seat so one profile's clipboard crosses the fence,
/// membrane exact. --extra key=value appends a raw wire key
/// (malformed-wire legs: the answerer must refuse INVALID
/// un-echoed); values are never printed here.
fn clipboard(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (mut verb, mut session, mut user) =
        (String::new(), 0u32, String::new());
    let mut extra: Vec<(String, String)> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--verb" => match flag_val(args, &mut i) {
                Some(v) => verb = v,
                None => return ExitCode::from(2),
            },
            "--session" => match flag_val(args, &mut i)
                .and_then(|v| v.parse().ok())
            {
                Some(v) => session = v,
                None => return ExitCode::from(2),
            },
            "--user" => match flag_val(args, &mut i) {
                Some(v) => user = v,
                None => return ExitCode::from(2),
            },
            "--formats" | "--format" | "--generation"
            | "--ticket" | "--data-hex" | "--index" | "--total"
            | "--seq" | "--offset" => {
                let key = args[i].trim_start_matches('-').to_string();
                match flag_val(args, &mut i) {
                    Some(v) => extra.push((key, v)),
                    None => return ExitCode::from(2),
                }
            }
            "--extra" => match flag_val(args, &mut i)
                .and_then(|v| {
                    v.split_once('=')
                        .map(|(k, val)| (k.to_string(), val.to_string()))
                }) {
                Some(kv) => extra.push(kv),
                None => return ExitCode::from(2),
            },
            other => {
                eprintln!("seat-session: unknown arg {other:?}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    if verb.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let extra_refs: Vec<(&str, &str)> = extra
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let Some(payload) =
        seat_clipboard::encode_wire_request(&verb, session, &user, &extra_refs)
    else {
        eprintln!("seat-session: clipboard request does not encode (fail closed)");
        return ExitCode::from(2);
    };
    let mut seat = match connect(&addr) {
        Ok(s) => s,
        Err(c) => return c,
    };
    match seat.clipboard(&payload) {
        Ok(r) => {
            println!(
                "seat-session svc85 verb={} accepted={} established={} generation={} formats={} session={} user={} reason={}",
                verb, r.accepted as u32, r.established as u32,
                r.generation, r.formats_count, session, user,
                if r.accepted { "none" } else { clipboard_reason(&r.text) }
            );
            for line in r.text.lines() {
                println!("svc85: {line}");
            }
            if r.accepted {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            // Status/transport only; the payload (which may
            // carry a malformed-leg secret) is never echoed.
            eprintln!("seat-session: svc85 clipboard verb={verb}: {e:?} (fail closed)");
            ExitCode::from(6)
        }
    }
}

/// Exact refusal token for the summary line, classified from
/// the answerer's own refusal text; anything unrecognized is
/// seat-refused, never guessed finer.
fn shell_reason(text: &str) -> &'static str {
    if text.contains("shell refusal: duplicate-window") {
        "duplicate-window"
    } else if text.contains("shell refusal: stale-window") {
        "stale-window"
    } else if text.contains("shell refusal: duplicate-tray") {
        "duplicate-tray"
    } else if text.contains("shell refusal: marker-tray") {
        "marker-tray"
    } else if text.contains("shell refusal: bad-tray-icon") {
        "bad-tray-icon"
    } else if text.contains("shell refusal: bad-tray-owner") {
        "bad-tray-owner"
    } else if text.contains("shell refusal: bad-tray-hidden") {
        "bad-tray-hidden"
    } else if text.contains("shell refusal: stale-tray") {
        "stale-tray"
    } else if text.contains("shell refusal: unknown-record") {
        "unknown-record"
    } else if text.contains("shell refusal: rail-surface-zero") {
        "rail-surface-zero"
    } else if text.contains("shell refusal: bad-surface") {
        "bad-surface"
    } else if text.contains("shell refusal: bad-focused") {
        "bad-focused"
    } else if text.contains("shell refusal: empty-id") {
        "empty-id"
    } else if text.contains("shell refusal: empty-group") {
        "empty-group"
    } else if text.contains("shell refusal: field-too-long") {
        "field-too-long"
    } else if text.contains("shell refusal: too-many-windows") {
        "too-many-windows"
    } else if text.contains("shell refusal: too-many-tray") {
        "too-many-tray"
    } else if text.contains("shell refusal: bad-kind") {
        "bad-kind"
    } else if text.contains("shell refusal: bad-owner") {
        "bad-owner"
    } else if text.contains("shell refusal: bad-modal") {
        "bad-modal"
    } else if text.contains("shell refusal: bad-geometry") {
        "bad-geometry"
    } else if text.contains("shell refusal: modal-cycle") {
        "modal-cycle"
    } else if text.contains("shell refusal: bad-grab") {
        "bad-grab"
    } else if text.contains("shell refusal: bad-minimized") {
        "bad-minimized"
    } else if text.contains("shell refusal: bad-dismiss") {
        "bad-dismiss"
    } else if text.contains("shell refusal: not-grabbed") {
        "not-grabbed"
    } else if text.contains("shell refusal: intent-queue-full") {
        "intent-queue-full"
    } else {
        "seat-refused"
    }
}

/// svc86 shell-merge guest record against the seat at
/// <addr>: one record per connection, guest/host state
/// persistent across connections. Relevance, plain: one
/// Olive taskbar both sides use -- guest window/tray truth
/// (ManagedShell-shaped GroupedWindows + NotificationArea,
/// pattern credit only) crosses the same seat channel as
/// fence/logon/clipboard so the host merge consumes real
/// guest records, not recorded stand-ins; membrane exact,
/// the recorded record here is the stub agent payload,
/// established=false always, no real ManagedShell agent
/// or guest window touched.
fn shell(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut record = String::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--record" => match flag_val(args, &mut i) {
                Some(v) => record = v,
                None => return ExitCode::from(2),
            },
            other => {
                eprintln!("seat-session: unknown arg {other:?}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    if record.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    // Verb token only in the summary; the record itself is
    // printed back solely inside the answerer's own render.
    let verb = record.split('|').next().unwrap_or("").to_string();
    let mut seat = match connect(&addr) {
        Ok(s) => s,
        Err(c) => return c,
    };
    match seat.shell(&record) {
        Ok(r) => {
            println!(
                "seat-session svc86 verb={} accepted={} established={} wins={} tray={} reason={}",
                verb, r.accepted as u32, r.established as u32,
                r.wins, r.tray,
                if r.accepted { "none" } else { shell_reason(&r.text) }
            );
            for line in r.text.lines() {
                println!("svc86: {line}");
            }
            if r.accepted {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            eprintln!("seat-session: svc86 shell verb={verb}: {e:?} (fail closed)");
            ExitCode::from(6)
        }
    }
}


/// svc87 frame/input ring client (2026-12-24 guest leg):
/// queue one host input record for the focused bound
/// window, poll-drain queued input, or snapshot surfaces
/// against whatever seat answers -- Rust stub or the
/// guest C answerer, same wire/render exact. Relevance
/// plain: the seat ring owns shared input truth both
/// sides paint into under the one bound session, so host
/// wl_pointer/wl_keyboard input must queue into the
/// guest arm that drains and applies it, not only into
/// the stub. established=false always, membrane.
fn frame_input(args: &[String]) -> ExitCode {
    let Some(addr) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (mut verb, mut sid, mut session) =
        (String::new(), String::new(), 0u32);
    let (mut hwnd, mut seq, mut kind) = (0u64, 0u64, 0u32);
    let (mut x, mut y, mut code, mut flags) =
        (0i32, 0i32, 0u32, 0u32);
    let mut i = 1;
    while i < args.len() {
        macro_rules! num {
            ($t:ty) => {
                match flag_val(args, &mut i)
                    .and_then(|v| v.parse::<$t>().ok())
                {
                    Some(v) => v,
                    None => return ExitCode::from(2),
                }
            };
        }
        match args[i].as_str() {
            "--verb" => match flag_val(args, &mut i) {
                Some(v) => verb = v,
                None => return ExitCode::from(2),
            },
            "--sid" => match flag_val(args, &mut i) {
                Some(v) => sid = v,
                None => return ExitCode::from(2),
            },
            "--session" => session = num!(u32),
            "--hwnd" => hwnd = num!(u64),
            "--seq" => seq = num!(u64),
            "--kind" => kind = num!(u32),
            "--x" => x = num!(i32),
            "--y" => y = num!(i32),
            "--code" => code = num!(u32),
            "--flags" => flags = num!(u32),
            other => {
                eprintln!(
                    "seat-session: unknown arg {other:?}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let payload = match verb.as_str() {
        "input" => encode_frame_input_request(
            &sid, session, seq,
            &InputEvent { hwnd, kind, x, y, code, flags }),
        "poll-input" => encode_frame_poll_request(
            &sid, session, FRAME_VERB_POLL_INPUT),
        "snapshot" => encode_frame_poll_request(
            &sid, session, FRAME_VERB_SNAPSHOT),
        _ => None,
    };
    let Some(payload) = payload else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut seat = match connect(&addr) {
        Ok(s) => s,
        Err(c) => return c,
    };
    match seat.frame_input(&payload) {
        Ok(r) => {
            let reason = r.text.lines().next()
                .and_then(|l| l.strip_prefix(
                    "frame-input refusal: "))
                .unwrap_or("none");
            println!(
                "seat-session svc87 verb={verb} accepted={} \
                 established={} count={} reason={reason}",
                r.accepted as u32, r.established as u32, r.count);
            for line in r.text.lines() {
                println!("svc87: {line}");
            }
            if r.accepted {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            eprintln!(
                "seat-session: svc87 verb={verb}: {e:?} \
                 (fail closed)");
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
        Some("clipboard") => clipboard(&args[1..]),
        Some("shell") => shell(&args[1..]),
        Some("frame-input") => frame_input(&args[1..]),
        Some("serve-stub") => serve_stub(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
