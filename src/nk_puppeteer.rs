//! nanokrnl's host-side NK puppeteer.
//!
//! This owns a real upstream NK/QEMU guest process and answers NK's existing
//! COM2 serial self-test over the already-proven QEMU Unix socket. It does not
//! enable NKVC control or fabricate NT observations. The guest-side NKVC
//! endpoint is a separate next step.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::nk_adapter::UnixStreamTransport;

const GUEST_TX: &[u8] = b"NK-SER-TX:HELLO-HOST\n";
const HOST_REPLY: &[u8] = b"NK-SER-RX:HELLO-GUEST\n";

pub struct NkPuppeteer {
    supervisor: Child,
    transport: UnixStreamTransport,
    qmp_socket: PathBuf,
    run_dir: PathBuf,
}

impl NkPuppeteer {
    /// Start NK through its own boot_test.py provisioning and QEMU command
    /// builders, then attach nanokrnl to the guest's COM2 socket.
    pub fn launch(nk_source: impl AsRef<Path>, scenario: &str, run_dir: Option<PathBuf>) -> Result<Self, String> {
        let nk_source = nk_source.as_ref().canonicalize()
            .map_err(|e| format!("NK source path: {e}"))?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let helper = root.join("tools/nk_puppeteer.py");
        if !helper.is_file() {
            return Err(format!("missing NK puppeteer helper: {}", helper.display()));
        }
        let run_dir = run_dir.unwrap_or_else(|| {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH)
                .unwrap_or_default().as_millis();
            root.join("target/nk-puppeteer").join(format!("{}-{stamp}", std::process::id()))
        });
        if let Some(parent) = run_dir.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create run directory: {e}"))?;
        }

        let mut supervisor = Command::new("python3")
            .arg(&helper)
            .arg("--nk-source").arg(&nk_source)
            .arg("--run-dir").arg(&run_dir)
            .arg("--scenario").arg(scenario)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| format!("start NK boot supervisor: {e}"))?;

        let stdout = supervisor.stdout.take()
            .ok_or_else(|| "NK supervisor stdout unavailable".to_string())?;
        let mut reader = BufReader::new(stdout);
        let mut ready = String::new();
        if let Err(error) = reader.read_line(&mut ready) {
            let _ = supervisor.kill();
            let _ = supervisor.wait();
            return Err(format!("read NK supervisor readiness: {error}"));
        }
        drop(reader);
        let fields: Vec<_> = ready.trim_end().split('\t').collect();
        if fields.len() != 3 || fields[0] != "READY" {
            let status = supervisor.try_wait().ok().flatten();
            let _ = supervisor.kill();
            let _ = supervisor.wait();
            return Err(format!("NK supervisor failed before READY (status {status:?}): {}", ready.trim()));
        }
        let serial_socket = PathBuf::from(fields[1]);
        let qmp_socket = PathBuf::from(fields[2]);

        let deadline = Instant::now() + Duration::from_secs(30);
        let transport = loop {
            if let Some(status) = supervisor.try_wait().map_err(|e| e.to_string())? {
                return Err(format!("NK QEMU supervisor exited before COM2 connected: {status}"));
            }
            match UnixStreamTransport::connect(&serial_socket) {
                Ok(transport) => break transport,
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                Err(_) => {
                    let _ = supervisor.kill();
                    let _ = supervisor.wait();
                    return Err(format!("timed out connecting to NK COM2 socket {}", serial_socket.display()));
                }
            }
        };

        Ok(Self { supervisor, transport, qmp_socket, run_dir })
    }

    /// Complete NK's real serial.sys/serenum COM2 handshake. This is a
    /// transport self-test response, not an NT-kernel control command.
    pub fn answer_com2_selftest(&self, timeout: Duration) -> Result<Vec<u8>, String> {
        answer_com2_probe(&self.transport, timeout)
    }

    /// Ask QEMU for its current run state through the QMP socket.
    pub fn qmp_status(&self) -> Result<String, String> {
        qmp_command(&self.qmp_socket, "query-status")
    }

    pub fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    /// Stop the guest through QMP, then reap the upstream boot supervisor.
    pub fn shutdown(&mut self) {
        let _ = qmp_command(&self.qmp_socket, "quit");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match self.supervisor.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        let _ = self.supervisor.kill();
        let _ = self.supervisor.wait();
    }
}

impl Drop for NkPuppeteer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn answer_com2_probe(transport: &UnixStreamTransport, timeout: Duration) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + timeout;
    let mut received = Vec::new();
    while Instant::now() < deadline {
        if let Some(chunk) = transport.try_receive_bytes(4096).map_err(|e| format!("COM2 read: {e:?}"))? {
            received.extend_from_slice(&chunk);
            if received.len() > 64 * 1024 {
                return Err("COM2 probe exceeded 64 KiB without a complete handshake".into());
            }
            if received.windows(GUEST_TX.len()).any(|w| w == GUEST_TX) {
                transport.send_bytes(HOST_REPLY).map_err(|e| format!("COM2 reply: {e:?}"))?;
                return Ok(received);
            }
        } else {
            thread::sleep(Duration::from_millis(2));
        }
    }
    Err(format!("timed out waiting for guest COM2 marker {:?}", String::from_utf8_lossy(GUEST_TX)))
}

fn qmp_command(path: &Path, command: &str) -> Result<String, String> {
    let stream = UnixStream::connect(path)
        .map_err(|e| format!("connect QMP {}: {e}", path.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    let reader_stream = stream.try_clone().map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(reader_stream);
    let mut writer = stream;
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| format!("QMP greeting: {e}"))?;

    writer.write_all(b"{\"execute\":\"qmp_capabilities\"}\n").map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())?;
    read_qmp_reply(&mut reader)?;

    let request = format!("{{\"execute\":\"{}\"}}\n", command);
    writer.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())?;
    read_qmp_reply(&mut reader)
}

fn read_qmp_reply(reader: &mut BufReader<UnixStream>) -> Result<String, String> {
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| format!("QMP response: {e}"))?;
        if line.contains("\"return\"") {
            return Ok(line);
        }
        if line.contains("\"error\"") {
            return Err(line);
        }
        if line.is_empty() {
            return Err("QMP closed before replying".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn com2_probe_answers_only_after_real_guest_marker() {
        let (host, mut guest) = UnixStream::pair().unwrap();
        let transport = UnixStreamTransport::from_stream(host).unwrap();
        let peer = thread::spawn(move || {
            guest.write_all(b"NK-SER-TX:HELLO-").unwrap();
            thread::sleep(Duration::from_millis(5));
            guest.write_all(b"HOST\n").unwrap();
            let mut reply = vec![0; HOST_REPLY.len()];
            std::io::Read::read_exact(&mut guest, &mut reply).unwrap();
            reply
        });
        let observed = answer_com2_probe(&transport, Duration::from_secs(1)).unwrap();
        assert!(observed.windows(GUEST_TX.len()).any(|w| w == GUEST_TX));
        assert_eq!(peer.join().unwrap(), HOST_REPLY);
    }
}
