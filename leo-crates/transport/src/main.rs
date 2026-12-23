use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixListener;
use std::thread;

const UNIX_SOCK: &str = "/tmp/.wine-nt-transport";
const REMOTE: &str = "127.0.0.1:9527";

fn pump<R: Read + Send, W: Write + Send>(mut r: R, mut w: W) {
    let mut buf = [0u8; 65536];
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if w.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
}

fn handle(ux: std::os::unix::net::UnixStream) {
    let remote_addr = match REMOTE.to_socket_addrs().next() {
        Some(a) => a,
        None => {
            eprintln!("failed to resolve remote address");
            return;
        }
    };

    let tx = match TcpStream::connect(remote_addr) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tcp connect failed: {}", e);
            return;
        }
    };

    // Split into halves for bidirectional pumping
    let (ux_read, ux_write) = ux.into_split();
    let (tx_read, tx_write) = tx.into_split();

    thread::spawn(move || pump(ux_read, tx_write));
    pump(tx_read, ux_write);
}

fn main() {
    // Remove stale socket
    let _ = std::fs::remove_file(UNIX_SOCK);

    let listener = UnixListener::bind(UNIX_SOCK).expect("failed to bind unix socket");
    eprintln!("transport listening on {}", UNIX_SOCK);
    eprintln!("forwarding to {}", REMOTE);

    for stream in listener.incoming() {
        match stream {
            Ok(ux) => handle(ux),
            Err(e) => eprintln!("unix accept error: {}", e),
        }
    }
}
