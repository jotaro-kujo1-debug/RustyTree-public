//! Host-side VMCI proof: ping the guest answerer, then ask the
//! guest registry for its real CurrentBuild over the same channel.
//! Usage: seat-ping <path-to.vmx> [--spawn <cmdline...>]
use std::time::Duration;
use rt_vmci_seat::{
    parse_vmx_cid, SeatClient, SeatError, SVC_CREATE_PROCESS, SVC_REG_QUERY, SVC_SEAT_PING,
    SVC_WINDOW_LIST,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let vmx_path = args.first().cloned().unwrap_or_else(|| {
        eprintln!("usage: seat-ping <path-to.vmx> [--spawn <cmdline...>]");
        std::process::exit(2);
    });
    // Spawn is opt-in only: nothing launches in the guest unless
    // --spawn and a command line were explicitly passed.
    let spawn_cmd: Option<String> = match args.get(1).map(|a| a.as_str()) {
        None => None,
        Some("--spawn") if args.len() > 2 => Some(args[2..].join(" ")),
        _ => {
            eprintln!("usage: seat-ping <path-to.vmx> [--spawn <cmdline...>]");
            std::process::exit(2);
        }
    };
    let vmx = std::fs::read_to_string(&vmx_path).unwrap_or_else(|e| {
        eprintln!("read {vmx_path}: {e}");
        std::process::exit(1);
    });
    let cid = std::env::var("RT_CID").ok().and_then(|v| v.parse().ok()).or_else(|| parse_vmx_cid(&vmx)).unwrap_or_else(|| {
        eprintln!("no usable vmci0.id in {vmx_path}");
        std::process::exit(1);
    });
    println!("guest CID {cid}");
    let mut seat = SeatClient::connect_vsock(cid, Duration::from_secs(5)).unwrap_or_else(|e| {
        eprintln!("connect vsock cid {cid}: {e:?}");
        std::process::exit(1);
    });
    let echo = seat.call(SVC_SEAT_PING, b"rustytree").unwrap_or_else(|e| {
        eprintln!("ping: {e:?}");
        std::process::exit(1);
    });
    println!("ping echo: {}", String::from_utf8_lossy(&echo));
    let build = seat
        .call(
            SVC_REG_QUERY,
            br"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\CurrentBuild",
        )
        .unwrap_or_else(|e| {
            eprintln!("registry query: {e:?}");
            std::process::exit(1);
        });
    println!("guest CurrentBuild: {}", String::from_utf8_lossy(&build));
    // Window list is newer than ping/registry: an old guest exe
    // answers NOT_IMPLEMENTED, which must not fail the proof.
    match seat.call(SVC_WINDOW_LIST, b"") {
        Ok(list) => {
            println!("guest windows (hwnd\\tpid\\ttitle):");
            print!("{}", String::from_utf8_lossy(&list));
            if list.is_empty() {
                println!("(none visible/titled)");
            }
        }
        Err(SeatError::UnknownService(_)) => {
            println!("window list: guest exe predates service 71 (non-fatal)");
        }
        Err(e) => println!("window list: {e:?} (non-fatal)"),
    }
    if let Some(cmd) = spawn_cmd {
        match seat.call(SVC_CREATE_PROCESS, cmd.as_bytes()) {
            Ok(pid) => println!("spawned pid: {}", String::from_utf8_lossy(&pid)),
            Err(e) => {
                eprintln!("spawn {cmd:?}: {e:?}");
                std::process::exit(1);
            }
        }
    }
    println!("VMCI SEAT PROVEN");
}
