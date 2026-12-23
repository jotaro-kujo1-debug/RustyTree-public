//! uev-probe CLI. Exit: 0 = every import resolved/allowed,
//! 1 = unresolved imports present, 2 = usage / IO / malformed PE or ledger.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;
use uev_probe::{probe_bytes, Ledger};

const USAGE: &str = "\
uev-probe — UE-V genuine-binary import probe vs NK ledger (membrane, read-only)
usage: uev-probe [--ledger <dir>] [--arch x86_64] [--strict] [--json]
                 [--allow-module <dll>[,<dll>...]]... <pe-file>...
  --ledger       NK ledger dir (default: search donors/code/jgarzik-nk/ledger
                 from cwd upward, then ../../donors/code/jgarzik-nk/ledger)
  --strict       partial/library ledger states count as unresolved
  --allow-module module not checked (e.g. kernel32.dll for a user-mode agent;
                 the kernel ledger does not cover user-mode DLLs)
  --json         machine-readable report
exit: 0 resolved, 1 unresolved present, 2 error/malformed";

fn default_ledger() -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        for cand in [
            dir.join("donors/code/jgarzik-nk/ledger"),
            dir.join("../../donors/code/jgarzik-nk/ledger"),
        ] {
            if cand.join("x86_64.json").is_file() {
                return Some(cand);
            }
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut ledger_dir: Option<PathBuf> = None;
    let mut arch = "x86_64".to_string();
    let mut strict = false;
    let mut json_out = false;
    let mut allow: BTreeSet<String> = BTreeSet::new();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        let take = |i: &mut usize, what: &str| -> Result<String, String> {
            *i += 1;
            argv.get(*i)
                .cloned()
                .ok_or_else(|| format!("{what} needs a value"))
        };
        let parsed: Result<(), String> = (|| {
            match a.as_str() {
                "--ledger" => ledger_dir = Some(PathBuf::from(take(&mut i, "--ledger")?)),
                "--arch" => arch = take(&mut i, "--arch")?,
                "--strict" => strict = true,
                "--json" => json_out = true,
                "--allow-module" => {
                    for m in take(&mut i, "--allow-module")?.split(',') {
                        let m = m.trim();
                        if !m.is_empty() {
                            allow.insert(m.to_ascii_lowercase());
                        }
                    }
                }
                "-h" | "--help" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                s if s.starts_with('-') => return Err(format!("unknown flag {s}")),
                s => files.push(PathBuf::from(s)),
            }
            Ok(())
        })();
        if let Err(e) = parsed {
            eprintln!("uev-probe: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
        i += 1;
    }
    if files.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let ledger_dir = match ledger_dir.or_else(default_ledger) {
        Some(d) => d,
        None => {
            eprintln!(
                "uev-probe: NK ledger not found; pass --ledger donors/code/jgarzik-nk/ledger"
            );
            return ExitCode::from(2);
        }
    };
    let ledger = match Ledger::from_dir(&ledger_dir, &arch) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("uev-probe: {e}");
            return ExitCode::from(2);
        }
    };
    if !json_out {
        eprintln!(
            "ledger: {} ({} fixtures, {} module/symbol states, {} MS ntoskrnl ordinals{})",
            ledger_dir.display(),
            ledger.fixture_count,
            ledger.states.len(),
            ledger.ms_ntoskrnl_ordinals.len(),
            ledger
                .reference
                .as_deref()
                .map(|r| format!(", reference {r}"))
                .unwrap_or_default()
        );
        if ledger.ms_ntoskrnl_ordinals.is_empty() {
            eprintln!("warning: ntoskrnl.{arch}.txt absent; ordinal imports cannot be named");
        }
    }

    let mut any_unresolved = false;
    let mut json_reports: Vec<String> = Vec::new();
    for file in &files {
        let data = match std::fs::read(file) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("uev-probe: cannot read {}: {e}", file.display());
                return ExitCode::from(2);
            }
        };
        match probe_bytes(file.clone(), &data, &ledger, &allow, strict) {
            Ok(report) => {
                if report.counts.unresolved > 0 {
                    any_unresolved = true;
                }
                if json_out {
                    json_reports.push(report.to_json(strict));
                } else {
                    print!("{}", report.to_text(strict));
                }
            }
            Err(e) => {
                eprintln!("uev-probe: {}: {e}", file.display());
                return ExitCode::from(2);
            }
        }
    }
    if json_out {
        println!("[{}]", json_reports.join(","));
    }
    if any_unresolved {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
