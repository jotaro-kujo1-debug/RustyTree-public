//! Small round-trip harness for the guest oracle transport.

use std::process::exit;

use orakernel::oracle::{query_registry_value, OracleTransport};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 || args[0] != "--transport" {
        eprintln!("usage: oracle-test --transport unix|tcp|vsock <address-or-cid> [port]");
        exit(2);
    }

    let transport = match args[1].as_str() {
        "unix" => OracleTransport::Unix(args[2].clone()),
        "tcp" => OracleTransport::Tcp(args[2].clone()),
        "vsock" => OracleTransport::Vsock {
            cid: args[2].parse().unwrap_or_else(|_| {
                eprintln!("oracle-test: invalid VSock CID");
                exit(2);
            }),
            port: args.get(3).and_then(|v| v.parse().ok()).unwrap_or(1024),
        },
        other => {
            eprintln!("oracle-test: unsupported transport {}", other);
            exit(2);
        }
    };

    match query_registry_value(
        &transport,
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    ) {
        Ok(response) => println!("{}", response),
        Err(error) => {
            eprintln!("oracle-test: {}", error);
            exit(1);
        }
    }
}
