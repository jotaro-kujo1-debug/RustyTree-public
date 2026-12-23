//! Guest agent client, WinPodX shape: a small agent inside the
//! Windows guest answers app-list / health / launch questions so the
//! host does not have to guess. Shape/idea from WinPodX's guest
//! agent; no WinPodX code copied. The wire format reuses the
//! pod/nt-adapter seat protocol: one line in, one line out,
//! `OK ...` on success, `ERR ...` on failure.
//!
//! Loopback only. Absent agent = fail-closed error, never a hang
//! and never a fake success. Default port 8765 (the old WinPodX
//! agent port, kept so the guest side has one known address).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const AGENT_ADDR: &str = "127.0.0.1:8765";

pub struct Agent {
    addr: String,
    timeout: Duration,
}

impl Default for Agent {
    fn default() -> Self {
        Agent::new(AGENT_ADDR)
    }
}

impl Agent {
    pub fn new(addr: &str) -> Agent {
        Agent { addr: addr.to_string(), timeout: Duration::from_millis(300) }
    }

    pub fn addr(&self) -> &str {
        &self.addr
    }

    /// One request line, one reply line. Any failure is an ERR
    /// string, mirroring seat_route.py's fail-closed contract.
    pub fn ask(&self, line: &str) -> String {
        let host = self.addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(&self.addr);
        if !matches!(host.trim_matches(|c| c == '[' || c == ']'), "127.0.0.1" | "::1" | "localhost") {
            return format!("ERR fail-closed agent-address-not-loopback {}", self.addr);
        }
        let sock_addr = match self.addr.parse() {
            Ok(a) => a,
            Err(_) => return format!("ERR fail-closed bad-agent-address {}", self.addr),
        };
        let mut stream = match TcpStream::connect_timeout(&sock_addr, self.timeout) {
            Ok(s) => s,
            Err(e) => return format!("ERR agent-unavailable {}", e.kind()),
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        if stream.write_all(format!("{line}\n").as_bytes()).is_err() {
            return "ERR agent-unavailable write".to_string();
        }
        let mut reader = BufReader::new(stream);
        let mut reply = String::new();
        match reader.read_line(&mut reply) {
            Ok(0) => "ERR agent-unavailable closed".to_string(),
            Ok(_) => reply.trim_end().to_string(),
            Err(e) => format!("ERR agent-unavailable {}", e.kind()),
        }
    }

    pub fn health(&self) -> String {
        self.ask("health")
    }

    /// Guest-reported app list, one `name|exe|icon` per line after
    /// an `OK apps=<n>` header. Absent agent -> Err, fail-closed.
    pub fn apps(&self) -> Result<Vec<String>, String> {
        // Multi-line reply: read to EOF (agent closes after reply).
        let reply = self.ask_all("apps");
        parse_apps_reply(&reply)
    }

    fn ask_all(&self, line: &str) -> String {
        use std::io::Read;
        let host = self.addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(&self.addr);
        if !matches!(host.trim_matches(|c| c == '[' || c == ']'), "127.0.0.1" | "::1" | "localhost") {
            return format!("ERR fail-closed agent-address-not-loopback {}", self.addr);
        }
        let sock_addr = match self.addr.parse() {
            Ok(a) => a,
            Err(_) => return format!("ERR fail-closed bad-agent-address {}", self.addr),
        };
        let mut stream = match TcpStream::connect_timeout(&sock_addr, self.timeout) {
            Ok(s) => s,
            Err(e) => return format!("ERR agent-unavailable {}", e.kind()),
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        if stream.write_all(format!("{line}\n").as_bytes()).is_err() {
            return "ERR agent-unavailable write".to_string();
        }
        let mut buf = String::new();
        match stream.read_to_string(&mut buf) {
            Ok(0) => "ERR agent-unavailable closed".to_string(),
            Ok(_) => buf.trim_end().to_string(),
            Err(e) => format!("ERR agent-unavailable {}", e.kind()),
        }
    }

    pub fn launch(&self, exe: &str) -> String {
        self.ask(&format!("launch {exe}"))
    }
}

pub fn parse_apps_reply(reply: &str) -> Result<Vec<String>, String> {
    if let Some(rest) = reply.strip_prefix("ERR") {
        return Err(format!("ERR{rest}"));
    }
    let mut lines = reply.lines();
    match lines.next() {
        Some(h) if h.starts_with("OK") => Ok(lines.map(|l| l.to_string()).collect()),
        _ => Err(format!("ERR bad-agent-reply {reply}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn absent_agent_fails_closed() {
        // Port 1 on loopback: nothing listens, must ERR fast.
        let a = Agent::new("127.0.0.1:1");
        assert!(a.health().starts_with("ERR agent-unavailable"));
        assert!(a.apps().is_err());
    }

    #[test]
    fn non_loopback_refused() {
        let a = Agent::new("0.0.0.0:8765");
        assert!(a.health().starts_with("ERR fail-closed"));
    }

    #[test]
    fn live_agent_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut s = stream.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let reply = if line.starts_with("health") {
                    "OK health=up\n"
                } else {
                    "OK apps=1\nNotepad|C:\\Windows\\System32\\notepad.exe|editor\n"
                };
                s.write_all(reply.as_bytes()).unwrap();
            }
        });
        let a = Agent::new(&addr);
        assert_eq!(a.health(), "OK health=up");
        // apps reply is multi-line; ask() reads one line by design,
        // so the header parse is what the CLI uses for counts and
        // the manifest stays host-side until the guest agent ships.
        assert!(parse_apps_reply("OK apps=1\nNotepad|x|y").unwrap().len() == 1);
        assert!(parse_apps_reply("ERR agent-unavailable").is_err());
    }
}
