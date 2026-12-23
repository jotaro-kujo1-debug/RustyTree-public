//! Stdio relay for seat create-process (service 5 in lx-direct).
//!
//! Create-process today spawns with null stdio, named honestly in
//! lx-direct MANIFEST. This is the relay that closes that gap, WSL
//! interop shape flipped: the side that creates the process owns
//! its pipes, the asking side polls chunks over the ring and gets
//! stdout, stderr, and the exit code back, byte-identical.
//!
//! Ring fit: slot payload cap is 240 bytes (lx-direct DATA_MAX).
//! Chunk data is capped at 200 so headers always fit. Oversize
//! requests are rejected, never truncated.
//!
//! Backpressure, bounded everywhere, no drops, no unbounded RAM:
//! - Each output stream has a bounded queue (QUEUE_CHUNKS x 200B).
//!   The reader thread blocks when it is full, the OS pipe fills,
//!   and the child blocks on write. Guest polling drains it.
//!   Memory per child is capped no matter how much it prints.
//! - Stdin has a bounded queue too. When full, stdin-write
//!   returns STATUS_BUFFER_TOO_SMALL and the guest retries; the
//!   seat never buffers unbounded input and never blocks the
//!   dispatch loop on a child that is not reading.
//! - Chunk sequence numbers per stream let the guest detect loss
//!   or reorder instead of silently corrupting output.
//!
//! Services (proposed 20-23, clear of files/window/gpu 6-11):
//! - 20 poll:        req pid u32 LE + stream u8 (1=out, 2=err)
//!                   reply flags u8 + seq u32 LE + exit i32 LE
//!                         + chunk bytes (<=200, may be empty)
//!                   flags bit0 EOF (stream drained), bit1 EXITED
//!                   (exit field valid; -1 = killed by signal)
//! - 21 stdin-write: req pid u32 LE + bytes (<=200)
//!                   reply written u32 LE
//! - 22 stdin-close: req pid u32 LE, reply empty
//! - 23 wait:        req pid u32 LE
//!                   reply flags u8 (bit1 EXITED) + exit i32 LE
//!                   nonblocking; reaps the child once exited and
//!                   both streams are drained, then pid is gone.
//!
//! Unknown pid fails closed STATUS_NOT_FOUND. Bad stream or
//! malformed payload STATUS_INVALID_PARAMETER. Nothing is faked:
//! no chunk means empty chunk with EOF clear, not invented bytes.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};

pub const SVC_STDIO_POLL: u32 = 20;
pub const SVC_STDIO_STDIN_WRITE: u32 = 21;
pub const SVC_STDIO_STDIN_CLOSE: u32 = 22;
pub const SVC_STDIO_WAIT: u32 = 23;

pub const STREAM_STDOUT: u8 = 1;
pub const STREAM_STDERR: u8 = 2;

pub const FLAG_EOF: u8 = 0b01;
pub const FLAG_EXITED: u8 = 0b10;

/// Chunk data cap. Reply header is 9 bytes, so 209 <= 240 ring cap.
pub const CHUNK_MAX: usize = 200;
/// Bounded output queue per stream: 64 * 200 = 12,800 bytes max
/// buffered per stream before backpressure reaches the child.
pub const QUEUE_CHUNKS: usize = 64;
/// Bounded stdin queue: 32 * 200 = 6,400 bytes max buffered.
pub const STDIN_QUEUE_CHUNKS: usize = 32;
pub const MAX_CHILDREN: usize = 16;

pub const STATUS_OK: i32 = 0;
pub const STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
pub const STATUS_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
pub const STATUS_INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;

struct StreamState {
    rx: Receiver<Vec<u8>>,
    seq: u32,
    eof: bool,
}

struct ChildState {
    child: Child,
    out: StreamState,
    err: StreamState,
    stdin_tx: Option<SyncSender<Vec<u8>>>,
    exit_code: Option<i32>,
}

fn reader_thread<R: Read + Send + 'static>(mut pipe: R) -> Receiver<Vec<u8>> {
    let (tx, rx) = sync_channel::<Vec<u8>>(QUEUE_CHUNKS);
    std::thread::spawn(move || {
        let mut buf = [0u8; CHUNK_MAX];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    // Blocking send is the backpressure: full queue
                    // stalls this thread, pipe fills, child blocks.
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        // tx drop = EOF signal to the poll side.
    });
    rx
}

fn stdin_thread(mut pipe: ChildStdin) -> SyncSender<Vec<u8>> {
    let (tx, rx) = sync_channel::<Vec<u8>>(STDIN_QUEUE_CHUNKS);
    std::thread::spawn(move || {
        while let Ok(chunk) = rx.recv() {
            if pipe.write_all(&chunk).is_err() || pipe.flush().is_err() {
                break;
            }
        }
        // rx closed or write failed: pipe drop closes child stdin.
    });
    tx
}

#[derive(Default)]
pub struct StdioRelay {
    children: HashMap<u32, ChildState>,
}

impl StdioRelay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn child_count(&self) -> usize {
        self.children.len()
    }

    /// Seat integration point: create-process spawns with piped
    /// stdio instead of null and hands the Child here. Returns
    /// the pid the guest already got from service 5.
    pub fn register_child(&mut self, mut child: Child) -> Result<u32, i32> {
        if self.children.len() >= MAX_CHILDREN {
            let _ = child.kill();
            return Err(STATUS_INSUFFICIENT_RESOURCES);
        }
        let pid = child.id();
        let stdout: ChildStdout = child.stdout.take().ok_or(STATUS_INVALID_PARAMETER)?;
        let stderr: ChildStderr = child.stderr.take().ok_or(STATUS_INVALID_PARAMETER)?;
        let stdin: ChildStdin = child.stdin.take().ok_or(STATUS_INVALID_PARAMETER)?;
        self.children.insert(
            pid,
            ChildState {
                child,
                out: StreamState { rx: reader_thread(stdout), seq: 0, eof: false },
                err: StreamState { rx: reader_thread(stderr), seq: 0, eof: false },
                stdin_tx: Some(stdin_thread(stdin)),
                exit_code: None,
            },
        );
        Ok(pid)
    }

    /// Convenience spawn with piped stdio (tests, simple callers).
    /// The seat's create-process keeps its own allowlist/root
    /// checks and uses register_child; this never widens that.
    pub fn spawn(&mut self, cmd: &mut Command) -> Result<u32, i32> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = cmd.spawn().map_err(|_| STATUS_NOT_FOUND)?;
        self.register_child(child)
    }

    fn refresh_exit(st: &mut ChildState) {
        if st.exit_code.is_none() {
            if let Ok(Some(status)) = st.child.try_wait() {
                st.exit_code = Some(status.code().unwrap_or(-1));
            }
        }
    }

    fn poll(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 5 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let pid = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let stream = data[4];
        if stream != STREAM_STDOUT && stream != STREAM_STDERR {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let st = match self.children.get_mut(&pid) {
            Some(s) => s,
            None => return (STATUS_NOT_FOUND, Vec::new()),
        };
        Self::refresh_exit(st);
        let s = if stream == STREAM_STDOUT { &mut st.out } else { &mut st.err };
        let mut chunk: Vec<u8> = Vec::new();
        if !s.eof {
            match s.rx.try_recv() {
                Ok(c) => {
                    chunk = c;
                    s.seq = s.seq.wrapping_add(1);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    s.eof = true;
                }
            }
        }
        let mut flags = 0u8;
        if s.eof {
            flags |= FLAG_EOF;
        }
        if st.exit_code.is_some() {
            flags |= FLAG_EXITED;
        }
        let mut reply = Vec::with_capacity(9 + chunk.len());
        reply.push(flags);
        reply.extend_from_slice(&s.seq.to_le_bytes());
        reply.extend_from_slice(&st.exit_code.unwrap_or(0).to_le_bytes());
        reply.extend_from_slice(&chunk);
        (STATUS_OK, reply)
    }

    fn stdin_write(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 4 || data.len() - 4 > CHUNK_MAX {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let pid = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let st = match self.children.get_mut(&pid) {
            Some(s) => s,
            None => return (STATUS_NOT_FOUND, Vec::new()),
        };
        let tx = match &st.stdin_tx {
            Some(t) => t,
            None => return (STATUS_INVALID_PARAMETER, Vec::new()),
        };
        match tx.try_send(data[4..].to_vec()) {
            Ok(()) => (STATUS_OK, ((data.len() - 4) as u32).to_le_bytes().to_vec()),
            // Full queue = backpressure signal, guest retries.
            // Disconnected = child stdin gone.
            Err(TrySendError::Full(_)) => (STATUS_BUFFER_TOO_SMALL, Vec::new()),
            Err(TrySendError::Disconnected(_)) => (STATUS_NOT_FOUND, Vec::new()),
        }
    }

    fn stdin_close(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 4 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let pid = u32::from_le_bytes(data[0..4].try_into().unwrap());
        match self.children.get_mut(&pid) {
            Some(st) => {
                st.stdin_tx = None; // drop closes the pipe via thread exit
                (STATUS_OK, Vec::new())
            }
            None => (STATUS_NOT_FOUND, Vec::new()),
        }
    }

    fn wait(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 4 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let pid = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let st = match self.children.get_mut(&pid) {
            Some(s) => s,
            None => return (STATUS_NOT_FOUND, Vec::new()),
        };
        Self::refresh_exit(st);
        let mut flags = 0u8;
        if st.exit_code.is_some() {
            flags |= FLAG_EXITED;
        }
        let mut reply = Vec::with_capacity(5);
        reply.push(flags);
        reply.extend_from_slice(&st.exit_code.unwrap_or(0).to_le_bytes());
        // Reap only once exited AND both streams drained to EOF,
        // so no output is lost by an early wait poll. EOF is
        // learned through poll; check channels without consuming:
        // a disconnected-but-undrained queue still holds chunks,
        // so only the eof flags set by poll count as drained.
        if st.exit_code.is_some() && st.out.eof && st.err.eof {
            self.children.remove(&pid);
        }
        (STATUS_OK, reply)
    }

    /// Same signature as SeatState::dispatch. Unknown service
    /// fails closed.
    pub fn dispatch(&mut self, service: u32, data: &[u8]) -> (i32, Vec<u8>) {
        match service {
            SVC_STDIO_POLL => self.poll(data),
            SVC_STDIO_STDIN_WRITE => self.stdin_write(data),
            SVC_STDIO_STDIN_CLOSE => self.stdin_close(data),
            SVC_STDIO_WAIT => self.wait(data),
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        }
    }
}

/// Guest-side drain helper over a transport closure. Production
/// passes lx_direct::call; tests pass dispatch directly. Collects
/// stdout and stderr byte-identical until both EOF and exited.
/// Bounded: max_polls caps the loop, never spins forever.
pub fn drain<F>(
    transport: &mut F,
    pid: u32,
    max_polls: usize,
) -> Result<(Vec<u8>, Vec<u8>, i32), String>
where
    F: FnMut(u32, &[u8]) -> (i32, Vec<u8>),
{
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let mut out_eof = false;
    let mut err_eof = false;
    let mut exit: Option<i32> = None;
    let mut last_seq = [0u32; 3];
    for _ in 0..max_polls {
        for stream in [STREAM_STDOUT, STREAM_STDERR] {
            let done = if stream == STREAM_STDOUT { out_eof } else { err_eof };
            if done {
                continue;
            }
            let mut req = pid.to_le_bytes().to_vec();
            req.push(stream);
            let (status, reply) = transport(SVC_STDIO_POLL, &req);
            if status != STATUS_OK || reply.len() < 9 {
                return Err(format!("poll stream {stream} status {status:#x}"));
            }
            let flags = reply[0];
            let seq = u32::from_le_bytes(reply[1..5].try_into().unwrap());
            if reply.len() > 9 {
                if seq != last_seq[stream as usize].wrapping_add(1) {
                    return Err(format!(
                        "stream {stream} seq gap: got {seq}, expected {}",
                        last_seq[stream as usize].wrapping_add(1)
                    ));
                }
                last_seq[stream as usize] = seq;
                if stream == STREAM_STDOUT {
                    out.extend_from_slice(&reply[9..]);
                } else {
                    err.extend_from_slice(&reply[9..]);
                }
            }
            if flags & FLAG_EXITED != 0 {
                exit = Some(i32::from_le_bytes(reply[5..9].try_into().unwrap()));
            }
            if flags & FLAG_EOF != 0 {
                if stream == STREAM_STDOUT {
                    out_eof = true;
                } else {
                    err_eof = true;
                }
            }
        }
        if out_eof && err_eof {
            if let Some(code) = exit {
                return Ok((out, err, code));
            }
            // Streams drained but exit not seen yet: ask wait.
            let (status, reply) = transport(SVC_STDIO_WAIT, &pid.to_le_bytes());
            if status == STATUS_OK && reply.len() == 5 && reply[0] & FLAG_EXITED != 0 {
                return Ok((
                    out,
                    err,
                    i32::from_le_bytes(reply[1..5].try_into().unwrap()),
                ));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Err(format!("drain pid {pid} exceeded {max_polls} polls"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(script);
        c
    }

    #[test]
    fn real_child_output_byte_identical_and_exit_code() {
        let mut relay = StdioRelay::new();
        // Binary bytes incl NUL on stdout, text on stderr, exit 7.
        let pid = relay
            .spawn(&mut sh(
                "printf 'a\\000b\\377c'; printf 'err-line\\n' >&2; exit 7",
            ))
            .unwrap();
        let (out, err, code) = drain(&mut |s, d| relay.dispatch(s, d), pid, 10_000).unwrap();
        assert_eq!(out, vec![b'a', 0, b'b', 0xff, b'c']);
        assert_eq!(err, b"err-line\n".to_vec());
        assert_eq!(code, 7);
    }

    #[test]
    fn large_output_backpressure_no_deadlock_no_loss() {
        let mut relay = StdioRelay::new();
        // 100,000 bytes >> 12,800 queue cap: child must block on
        // the pipe until polling drains; nothing dropped.
        let pid = relay
            .spawn(&mut sh(
                "i=0; while [ $i -lt 1000 ]; do printf '0123456789%.0s' 1 2 3 4 5 6 7 8 9 10; i=$((i+1)); done",
            ))
            .unwrap();
        let (out, err, code) = drain(&mut |s, d| relay.dispatch(s, d), pid, 100_000).unwrap();
        assert_eq!(out.len(), 100_000);
        assert!(out.iter().all(|b| b.is_ascii_digit()));
        // Pattern repeats every 10 bytes: spot-check alignment.
        assert_eq!(&out[99_990..], b"0123456789");
        assert!(err.is_empty());
        assert_eq!(code, 0);
    }

    #[test]
    fn stdin_round_trip_through_cat() {
        let mut relay = StdioRelay::new();
        let pid = relay.spawn(&mut Command::new("/bin/cat")).unwrap();
        let payload = b"hello stdin\x00binary\n".to_vec();
        let mut req = pid.to_le_bytes().to_vec();
        req.extend_from_slice(&payload);
        let (status, reply) = relay.dispatch(SVC_STDIO_STDIN_WRITE, &req);
        assert_eq!(status, STATUS_OK);
        assert_eq!(u32::from_le_bytes(reply.try_into().unwrap()) as usize, payload.len());
        let (status, _) = relay.dispatch(SVC_STDIO_STDIN_CLOSE, &pid.to_le_bytes());
        assert_eq!(status, STATUS_OK);
        let (out, err, code) = drain(&mut |s, d| relay.dispatch(s, d), pid, 10_000).unwrap();
        assert_eq!(out, payload);
        assert!(err.is_empty());
        assert_eq!(code, 0);
    }

    #[test]
    fn fail_closed_matrix() {
        let mut relay = StdioRelay::new();
        // Unknown pid every service.
        for svc in [SVC_STDIO_POLL, SVC_STDIO_STDIN_CLOSE, SVC_STDIO_WAIT] {
            let mut req = 424242u32.to_le_bytes().to_vec();
            if svc == SVC_STDIO_POLL {
                req.push(STREAM_STDOUT);
            }
            assert_eq!(relay.dispatch(svc, &req).0, STATUS_NOT_FOUND);
        }
        // Unknown service.
        assert_eq!(relay.dispatch(99, &[]).0, STATUS_NOT_IMPLEMENTED);
        let pid = relay.spawn(&mut sh("sleep 0.2")).unwrap();
        // Bad stream.
        let mut req = pid.to_le_bytes().to_vec();
        req.push(9);
        assert_eq!(relay.dispatch(SVC_STDIO_POLL, &req).0, STATUS_INVALID_PARAMETER);
        // Oversize stdin chunk rejected, not truncated.
        let mut req = pid.to_le_bytes().to_vec();
        req.extend_from_slice(&[b'x'; CHUNK_MAX + 1]);
        assert_eq!(
            relay.dispatch(SVC_STDIO_STDIN_WRITE, &req).0,
            STATUS_INVALID_PARAMETER
        );
        // Malformed poll length.
        assert_eq!(relay.dispatch(SVC_STDIO_POLL, &[1, 2]).0, STATUS_INVALID_PARAMETER);
        let (_, _, code) = drain(&mut |s, d| relay.dispatch(s, d), pid, 10_000).unwrap();
        assert_eq!(code, 0);
    }

    #[test]
    fn wait_reaps_only_after_drain() {
        let mut relay = StdioRelay::new();
        let pid = relay.spawn(&mut sh("printf done; exit 3")).unwrap();
        // Wait before draining: exit may show, child must remain
        // registered so output is not lost.
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (status, reply) = relay.dispatch(SVC_STDIO_WAIT, &pid.to_le_bytes());
        assert_eq!(status, STATUS_OK);
        assert_eq!(reply[0] & FLAG_EXITED, FLAG_EXITED);
        assert_eq!(i32::from_le_bytes(reply[1..5].try_into().unwrap()), 3);
        assert_eq!(relay.child_count(), 1);
        let (out, _, code) = drain(&mut |s, d| relay.dispatch(s, d), pid, 10_000).unwrap();
        assert_eq!(out, b"done".to_vec());
        assert_eq!(code, 3);
        // After drain, wait reaps; pid then unknown.
        let (status, _) = relay.dispatch(SVC_STDIO_WAIT, &pid.to_le_bytes());
        assert_eq!(status, STATUS_OK);
        assert_eq!(relay.child_count(), 0);
        assert_eq!(
            relay.dispatch(SVC_STDIO_WAIT, &pid.to_le_bytes()).0,
            STATUS_NOT_FOUND
        );
    }

    #[test]
    fn stdin_full_queue_is_backpressure_not_drop() {
        let mut relay = StdioRelay::new();
        // Child never reads stdin; fill bounded queue, expect
        // BUFFER_TOO_SMALL rather than unbounded buffering.
        let pid = relay.spawn(&mut sh("sleep 0.5")).unwrap();
        let chunk = [b'y'; CHUNK_MAX];
        let mut saw_full = false;
        for _ in 0..(STDIN_QUEUE_CHUNKS + 64) {
            let mut req = pid.to_le_bytes().to_vec();
            req.extend_from_slice(&chunk);
            let (status, _) = relay.dispatch(SVC_STDIO_STDIN_WRITE, &req);
            if status == STATUS_BUFFER_TOO_SMALL {
                saw_full = true;
                break;
            }
            assert_eq!(status, STATUS_OK);
        }
        assert!(saw_full, "stdin queue must signal backpressure when full");
        let (_, _, code) = drain(&mut |s, d| relay.dispatch(s, d), pid, 10_000).unwrap();
        assert_eq!(code, 0);
    }
}
