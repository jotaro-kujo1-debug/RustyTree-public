//! Registree Rust worker: the NT-answerer seat in membrane form.
//!
//! Connects to the Go broker, registers as `nt-answerer`, and answers held
//! window-create requests with NT truth (class, style, session). In the full
//! weave this seat is LiberNT answering through its seat channel; here the
//! routing and answer contract are proven without a guest.
//!
//! Std-only on purpose: no crates, builds anywhere cargo runs.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::ExitCode;

/// Extract a string field from a flat JSON object line. Frames are flat by
/// contract (see broker Frame), so a full JSON parser is unnecessary weight.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{}\"", key);
    let start = line.find(&pat)? + pat.len();
    let rest = line[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Decide the NT answer for a held window-create request.
/// Returns (approved, style, reason).
fn answer_window(class: &str) -> (bool, &'static str, &'static str) {
    if class.is_empty() {
        return (false, "0", "empty window class");
    }
    // WS_OVERLAPPEDWINDOW, the ordinary top-level style.
    (true, "0xCF0000", "")
}

fn handle(line: &str) -> Option<String> {
    match field(line, "type")? {
        "window_create_request" => {
            let id = field(line, "id").unwrap_or("");
            let window = field(line, "window").unwrap_or("");
            let class = field(line, "class").unwrap_or("");
            let title = field(line, "title").unwrap_or("");
            let (ok, style, reason) = answer_window(class);
            Some(format!(
                "{{\"type\":\"window_create_answer\",\"id\":\"{}\",\"window\":\"{}\",\"class\":\"{}\",\"title\":\"{}\",\"ok\":{},\"error\":\"{}\",\"fields\":{{\"session\":\"1\",\"style\":\"{}\",\"answerer\":\"rust-worker\"}}}}",
                escape(id),
                escape(window),
                escape(class),
                escape(title),
                ok,
                escape(reason),
                style
            ))
        }
        _ => None,
    }
}

fn run(addr: &str, seat: &str) -> std::io::Result<()> {
    let mut stream = TcpStream::connect(addr)?;
    let hello = format!(
        "{{\"type\":\"hello\",\"id\":\"rust-hello\",\"role\":\"nt-answerer\",\"seat\":\"{}\"}}\n",
        escape(seat)
    );
    stream.write_all(hello.as_bytes())?;
    let reader = BufReader::new(stream.try_clone()?);
    for line in reader.lines() {
        let line = line?;
        if let Some(reply) = handle(&line) {
            stream.write_all(reply.as_bytes())?;
            stream.write_all(b"\n")?;
            stream.flush()?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let addr = args.get(1).map(String::as_str).unwrap_or("127.0.0.1:47610");
    let seat = args.get(2).map(String::as_str).unwrap_or("rust-worker");
    match run(addr, seat) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("registree-worker: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_flat_fields() {
        let line = r#"{"type":"window_create_request","id":"r1","window":"w1","class":"Notepad"}"#;
        assert_eq!(field(line, "type"), Some("window_create_request"));
        assert_eq!(field(line, "class"), Some("Notepad"));
        assert_eq!(field(line, "missing"), None);
    }

    #[test]
    fn answers_window_create() {
        let line = r#"{"type":"window_create_request","id":"r1","window":"w1","class":"Notepad","title":"Untitled"}"#;
        let reply = handle(line).expect("reply");
        assert!(reply.contains("\"ok\":true"), "{reply}");
        assert!(reply.contains("\"window\":\"w1\""), "{reply}");
        assert!(reply.contains("0xCF0000"), "{reply}");
    }

    #[test]
    fn refuses_empty_class() {
        let (ok, _, reason) = answer_window("");
        assert!(!ok);
        assert!(!reason.is_empty());
    }

    #[test]
    fn ignores_other_frames() {
        assert!(handle(r#"{"type":"welcome","ok":true}"#).is_none());
        assert!(handle(r#"{"type":"heartbeat_ack"}"#).is_none());
    }
}
