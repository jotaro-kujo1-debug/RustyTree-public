//! Launch and puppeteer a real NK guest through the upstream UEFI/QEMU lane.
//!
//! Usage:
//!   cargo run --bin nk-puppeteer -- --nk-source /path/to/nk
//!
//! This first runtime milestone completes NK's existing COM2 serial.sys
//! self-test handshake. It does not enable NKVC control.

use std::path::PathBuf;
use std::time::Duration;

#[cfg(unix)]
fn main() {
    let mut nk_source = None;
    let mut scenario = "x86_64-serial".to_string();
    let mut run_dir = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--nk-source" => nk_source = args.next().map(PathBuf::from),
            "--scenario" => scenario = args.next().unwrap_or_default(),
            "--run-dir" => run_dir = args.next().map(PathBuf::from),
            "--help" | "-h" => {
                println!("usage: nk-puppeteer --nk-source PATH [--scenario x86_64-serial] [--run-dir PATH]");
                return;
            }
            other => {
                eprintln!("nk-puppeteer: unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    let Some(nk_source) = nk_source else {
        eprintln!("usage: nk-puppeteer --nk-source PATH [--scenario x86_64-serial] [--run-dir PATH]");
        std::process::exit(2);
    };

    let mut guest = match orakernel::nk_puppeteer::NkPuppeteer::launch(
        nk_source, &scenario, run_dir,
    ) {
        Ok(guest) => guest,
        Err(error) => {
            eprintln!("nk-puppeteer: launch failed: {error}");
            std::process::exit(1);
        }
    };
    println!("nk-puppeteer: NK guest launched from upstream scenario {scenario}");
    match guest.answer_com2_selftest(Duration::from_secs(90)) {
        Ok(bytes) => println!(
            "nk-puppeteer: guest COM2 TX observed ({:?}); host reply delivered",
            String::from_utf8_lossy(&bytes)
        ),
        Err(error) => {
            eprintln!("nk-puppeteer: COM2 self-test failed: {error}");
            std::process::exit(1);
        }
    }
    match guest.qmp_status() {
        Ok(status) => println!("nk-puppeteer: QMP guest status {status}"),
        Err(error) => eprintln!("nk-puppeteer: QMP status unavailable: {error}"),
    }
    println!("nk-puppeteer: control lane remains DISABLED; press Ctrl-C to stop NK");
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("nk-puppeteer: the QEMU Unix-socket COM2 transport requires a Unix host");
    std::process::exit(2);
}
