//! CLI-level refusals: plaintext password rejected and never
//! echoed, missing secret source fails closed, duplicate
//! session refused. Runs the real binary.

use std::process::Command;

fn run(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_nk-logon"))
        .args(args)
        .output()
        .expect("run nk-logon");
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), s)
}

const GOOD: &[&str] = &[
    "plan",
    "--user",
    "mikal",
    "--domain",
    "RUSTYTREE",
    "--secret-ref",
    "lsa:DefaultPassword",
];

#[test]
fn cli_plan_exact_keys() {
    let (ok, out) = run(GOOD);
    assert!(ok, "{out}");
    assert!(out.contains("AutoAdminLogon REG_SZ \"1\""));
    assert!(out.contains("DefaultUserName REG_SZ \"mikal\""));
    assert!(out.contains("DefaultPassword DELETE"));
}

#[test]
fn cli_plaintext_password_rejected_never_echoed() {
    let mut args = GOOD.to_vec();
    args.extend(["--password", "hunter2-secret-value"]);
    let (ok, out) = run(&args);
    assert!(!ok);
    assert!(out.contains("plaintext password refused"), "{out}");
    assert!(!out.contains("hunter2-secret-value"), "password echoed: {out}");
    // = form too
    let mut args = GOOD.to_vec();
    args.push("--password=hunter2-secret-value");
    let (ok, out) = run(&args);
    assert!(!ok);
    assert!(!out.contains("hunter2-secret-value"), "password echoed: {out}");
}

#[test]
fn cli_missing_secret_and_duplicate_session_fail_closed() {
    let (ok, out) = run(&["plan", "--user", "mikal", "--domain", "RUSTYTREE"]);
    assert!(!ok);
    assert!(out.contains("no secret source"), "{out}");

    let mut args = GOOD.to_vec();
    args.extend(["--existing-sessions", "1"]);
    let (ok, out) = run(&args);
    assert!(!ok);
    assert!(out.contains("already exist"), "{out}");

    let mut args = GOOD.to_vec();
    args.extend(["--target", "nk-overlay"]);
    let (ok, out) = run(&args);
    assert!(!ok);
    assert!(out.contains("System"), "{out}");
}

#[test]
fn cli_logoff_request_validates_session_bound() {
    let (ok, out) = run(&["logoff", "--session", "1", "--user", "mikal"]);
    assert!(ok, "{out}");
    assert!(out.contains("session=1 user=mikal force=0"), "{out}");
    assert!(out.contains("not sent, no session ended"), "{out}");
    assert!(out.contains("established=false"), "{out}");
    // Session 0 and missing user fail closed.
    let (ok, out) = run(&["logoff", "--session", "0", "--user", "mikal"]);
    assert!(!ok && out.contains("session 0"), "{out}");
    let (ok, out) = run(&["logoff", "--session", "1"]);
    assert!(!ok && out.contains("no user"), "{out}");
    // Plaintext password refused un-echoed on this verb too.
    let (ok, out) = run(&[
        "logoff", "--session", "1", "--user", "mikal",
        "--password", "hunter2-secret-value",
    ]);
    assert!(!ok && !out.contains("hunter2-secret-value"), "{out}");
}

#[test]
fn cli_shutdown_request_validates_session_bound() {
    let (ok, out) = run(&["shutdown", "--session", "1", "--user", "mikal"]);
    assert!(ok, "{out}");
    assert!(out.contains("session=1 user=mikal force=0"), "{out}");
    assert!(out.contains("not sent, no session ended, nothing powered off"), "{out}");
    assert!(out.contains("established=false"), "{out}");
    // Session 0 and missing user fail closed.
    let (ok, out) = run(&["shutdown", "--session", "0", "--user", "mikal"]);
    assert!(!ok && out.contains("session 0"), "{out}");
    let (ok, out) = run(&["shutdown", "--session", "1"]);
    assert!(!ok && out.contains("no user"), "{out}");
    // Plaintext password refused un-echoed on this verb too.
    let (ok, out) = run(&[
        "shutdown", "--session", "1", "--user", "mikal",
        "--password", "hunter2-secret-value",
    ]);
    assert!(!ok && !out.contains("hunter2-secret-value"), "{out}");
}
