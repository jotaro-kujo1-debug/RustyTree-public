//! CLI: dump an .sdb, match an exe against it, list fixes, parse a
//! Layers registry value. Membrane tool; no Microsoft binaries involved.

use appcompat_shims::fixes::{known_fixes, Fix};
use appcompat_shims::matcher::{
    library, match_exe, merge_fixes, parse_layers_value, ExeIdentity,
};
use appcompat_shims::Sdb;
use std::process::ExitCode;

fn print_fixes(fixes: &[Fix]) {
    for fix in fixes {
        match &fix.command_line {
            Some(cmd) => println!("  {} {} [{}] cmdline={cmd:?}", fix.kind, fix.name, fix.action),
            None => println!("  {} {} [{}]", fix.kind, fix.name, fix.action),
        }
    }
}

fn load(path: &str) -> Result<Sdb, String> {
    let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    Sdb::parse(&data).map_err(|e| format!("parse {path}: {e}"))
}

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  appcompat-shims dump <file.sdb>\n  appcompat-shims match <file.sdb> <exe-name> [--size N] [--checksum N] [--pe-checksum N] [--layers \"~ RUNASADMIN WINXPSP3\"]\n  appcompat-shims fixes [file.sdb]\n  appcompat-shims layers \"~ RUNASADMIN WINXPSP3\""
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(cmd) = args.get(1).map(|s| s.as_str()) else {
        return usage();
    };
    match cmd {
        "dump" => {
            let Some(path) = args.get(2) else { return usage() };
            match load(path) {
                Ok(sdb) => {
                    print!("{}", sdb.dump());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        "fixes" => match args.get(2) {
            None => {
                println!("built-in known-fix registry:");
                print_fixes(&known_fixes());
                ExitCode::SUCCESS
            }
            Some(path) => match load(path) {
                Ok(sdb) => {
                    let lib = library(&sdb);
                    println!("library shims ({}):", lib.shims.len());
                    for n in &lib.shims {
                        println!("  shim {n}");
                    }
                    println!("library flags ({}):", lib.flags.len());
                    for n in &lib.flags {
                        println!("  flag {n}");
                    }
                    println!("library patches ({}):", lib.patches.len());
                    for n in &lib.patches {
                        println!("  patch {n}");
                    }
                    println!("library layers ({}):", lib.layers.len());
                    for (name, shims) in &lib.layers {
                        println!("  layer {name} -> {}", shims.join(", "));
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            },
        },
        "layers" => {
            let Some(value) = args.get(2) else { return usage() };
            let fixes = parse_layers_value(value);
            if fixes.is_empty() {
                println!("no layers");
            } else {
                print_fixes(&fixes);
            }
            ExitCode::SUCCESS
        }
        "match" => {
            let (Some(path), Some(exe)) = (args.get(2), args.get(3)) else {
                return usage();
            };
            let mut id = ExeIdentity::named(exe.clone());
            let mut layers_value: Option<String> = None;
            let mut i = 4;
            while i < args.len() {
                let flag = args[i].as_str();
                let Some(value) = args.get(i + 1) else {
                    return usage();
                };
                let parse_u32 = |v: &str| -> Option<u32> {
                    v.strip_prefix("0x")
                        .map(|h| u32::from_str_radix(h, 16).ok())
                        .unwrap_or_else(|| v.parse().ok())
                };
                match flag {
                    "--size" => id.size = parse_u32(value),
                    "--checksum" => id.checksum = parse_u32(value),
                    "--pe-checksum" => id.pe_checksum = parse_u32(value),
                    "--layers" => layers_value = Some(value.clone()),
                    _ => return usage(),
                }
                if flag != "--layers"
                    && ((flag == "--size" && id.size.is_none())
                        || (flag == "--checksum" && id.checksum.is_none())
                        || (flag == "--pe-checksum" && id.pe_checksum.is_none()))
                {
                    eprintln!("bad number for {flag}: {value}");
                    return ExitCode::from(2);
                }
                i += 2;
            }
            let sdb = match load(path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            let results = match_exe(&sdb, &id);
            let overrides = layers_value
                .as_deref()
                .map(parse_layers_value)
                .unwrap_or_default();
            if results.is_empty() && overrides.is_empty() {
                println!("NO MATCH for {}", id.name);
                return ExitCode::from(1);
            }
            if results.is_empty() {
                println!("no SDB match for {}; Layers overrides only:", id.name);
                print_fixes(&overrides);
                return ExitCode::SUCCESS;
            }
            for result in &results {
                println!(
                    "MATCH {} (app: {}, vendor: {})",
                    result.exe_name,
                    result.app_name.as_deref().unwrap_or("?"),
                    result.vendor.as_deref().unwrap_or("?")
                );
                if !result.layers.is_empty() {
                    println!("  layers: {}", result.layers.join(", "));
                }
                print_fixes(&merge_fixes(result.fixes.clone(), overrides.clone()));
            }
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
