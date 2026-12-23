mod common;

use common::{build_pe, DllSpec, Spec, LEDGER_JSON, MS_TXT};
use std::path::PathBuf;
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("uev-probe-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("ledger")).unwrap();
    std::fs::write(dir.join("ledger/x86_64.json"), LEDGER_JSON).unwrap();
    std::fs::write(dir.join("ledger/ntoskrnl.x86_64.txt"), MS_TXT).unwrap();
    dir
}

fn run(dir: &PathBuf, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_uev-probe"))
        .arg("--ledger")
        .arg(dir.join("ledger"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn cli_exit_codes() {
    let dir = scratch("exit");
    let ok = dir.join("ok.sys");
    std::fs::write(
        &ok,
        build_pe(
            true,
            &[DllSpec {
                dll: "ntoskrnl.exe",
                delay: false,
                imports: vec![Spec::Name("IoCreateDevice")],
            }],
        ),
    )
    .unwrap();
    let (code, stdout) = run(&dir, &[ok.to_str().unwrap()]);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("unresolved=0"), "{stdout}");

    let miss = dir.join("miss.sys");
    std::fs::write(
        &miss,
        build_pe(
            true,
            &[DllSpec {
                dll: "ntoskrnl.exe",
                delay: false,
                imports: vec![Spec::Name("CmRegisterCallbackEx")],
            }],
        ),
    )
    .unwrap();
    let (code, stdout) = run(&dir, &[miss.to_str().unwrap()]);
    assert_eq!(code, 1, "unresolved -> exit 1: {stdout}");
    assert!(stdout.contains("[MISS] CmRegisterCallbackEx"), "{stdout}");

    let bad = dir.join("bad.sys");
    std::fs::write(&bad, b"not a PE at all, just text padding......").unwrap();
    let (code, _) = run(&dir, &[bad.to_str().unwrap()]);
    assert_eq!(code, 2, "malformed -> exit 2");

    let (code, stdout) = run(&dir, &["--json", ok.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(stdout.trim_start().starts_with('['), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
