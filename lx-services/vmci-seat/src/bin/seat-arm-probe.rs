//! Cross-implementation seat arm probe: svc82 logon-arm then
//! svc81 fence-establish, one connection, in rope-launch order,
//! against whatever seat answers at <addr> — built to point at
//! the real guest C core (guest/vmci-answerer seat_core.c via
//! seat_tcp_linux, or vmci-answerer.exe --tcp under Wine/guest),
//! not the Rust stub NK. Rope itself stops after svc82
//! established=false and never sends svc81, so this probe is
//! what proves both wire shapes against the other
//! implementation; drift in either direction fails here
//! instead of on Mikal's PC.
//!
//! Honest outcome against the guest answerer today: both arms
//! answer established=false (no NK hive mount / SOFTWARE merge
//! / LSA secret / autologon wired guest-side yet). Exit 0 only
//! when both replies parse through the host parsers, say
//! established=false, and carry the guest refusal text. An
//! established=true, a parse failure, or a transport error is
//! exit 1 — never a fake pass. Membrane: connecting proves
//! nothing about who answers; loopback is not PC/vsock/NK guest.
//!
//! Usage: seat-arm-probe <addr> [profile-root]

use rt_vmci_seat::SeatClient;
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(addr) = args.first().cloned() else {
        eprintln!("usage: seat-arm-probe <addr> [profile-root]");
        return ExitCode::from(2);
    };
    let profile_root = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "rope-profile".to_string());

    let logon_cfg = nk_logon::LogonConfig {
        user: "mikal".into(),
        domain: "RUSTYTREE".into(),
        secret_ref: "lsa:DefaultPassword".into(),
        auto_logon_count: None,
        force_auto_logon: false,
        target_session: 1,
        existing_sessions: Vec::new(),
        target: nk_logon::Target::SoftwareHive,
        ..Default::default()
    };
    let Some(logon_payload) = nk_logon::encode_arm_request(&logon_cfg) else {
        eprintln!("seat-arm-probe: logon payload encode failed");
        return ExitCode::from(1);
    };
    let fence = match fence_root::plan("mikal", "oldgame", 1, &profile_root) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("seat-arm-probe: fence plan failed: {e}");
            return ExitCode::from(1);
        }
    };
    let Some(fence_payload) = fence_root::encode_arm_request(&fence) else {
        eprintln!("seat-arm-probe: fence payload encode failed");
        return ExitCode::from(1);
    };

    let mut seat = match SeatClient::connect_tcp(&addr, Duration::from_millis(2000)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("seat-arm-probe: connect {addr}: {e:?}");
            return ExitCode::from(1);
        }
    };

    // svc82 first, exactly as rope-launch sends it.
    let logon = match seat.logon_arm(&logon_payload) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("seat-arm-probe: svc82 logon-arm: {e:?}");
            return ExitCode::from(1);
        }
    };
    println!(
        "svc82 logon-arm: established={} steps_ok={} steps_total={} unwound={}",
        logon.established, logon.steps_ok, logon.steps_total, logon.unwound
    );
    for line in logon.text.lines() {
        println!("svc82: {line}");
    }

    // svc81 on the same connection, answerer state persistent.
    let arm = match seat.fence_establish(&fence_payload) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("seat-arm-probe: svc81 fence-establish: {e:?}");
            return ExitCode::from(1);
        }
    };
    println!(
        "svc81 fence-establish: established={} steps_ok={} steps_total={} unwound={}",
        arm.established, arm.steps_ok, arm.steps_total, arm.unwound
    );
    for line in arm.text.lines() {
        println!("svc81: {line}");
    }
    drop(seat);

    let ok = !logon.established
        && logon.text.contains("logon-arm established=false")
        && logon.text.contains("logon-arm refusal")
        && !arm.established
        && arm.text.contains("arm established=false")
        && arm.text.contains("arm refusal");
    if ok {
        println!(
            "PASS seat-arm-probe svc82+svc81 established=false (membrane; fence/logon NOT established)"
        );
        ExitCode::SUCCESS
    } else {
        eprintln!("seat-arm-probe: unexpected arm result (see above), failing closed");
        ExitCode::from(1)
    }
}
