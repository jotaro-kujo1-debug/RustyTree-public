use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

/// Control commands exchanged between the outer `kiri` host CLI and `kiri-init` inside the container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NkContainerCommand {
    BootWineserver = 1,
    SpawnWin32Process = 2,
    TickClock64Hz = 3,
    ShutdownContainer = 4,
}

/// Binary wire frame wrapping `kiri_proto` control messages over `AF_UNIX`.
#[derive(Debug, Clone)]
pub struct NkControlFrame {
    pub command: NkContainerCommand,
    pub pid: u64,
    pub payload: Vec<u8>,
}

impl NkControlFrame {
    pub fn new(command: NkContainerCommand, pid: u64, payload: impl Into<Vec<u8>>) -> Self {
        Self {
            command,
            pid,
            payload: payload.into(),
        }
    }

    /// Writes `[magic:4][cmd:1][pid:8][len:4][payload:len]` to a `kiri_proto` Unix stream.
    pub fn write_to(&self, stream: &mut UnixStream) -> io::Result<()> {
        let len = self.payload.len() as u32;
        stream.write_all(b"NKPR")?;
        stream.write_all(&[self.command as u8])?;
        stream.write_all(&self.pid.to_le_bytes())?;
        stream.write_all(&len.to_le_bytes())?;
        stream.write_all(&self.payload)?;
        stream.flush()
    }

    /// Reads one `NkControlFrame` from a `kiri_proto` Unix stream.
    pub fn read_from(stream: &mut UnixStream) -> io::Result<Self> {
        let mut magic = [0u8; 4];
        stream.read_exact(&mut magic)?;
        if &magic != b"NKPR" {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad kiri-proto magic"));
        }

        let mut cmd_byte = [0u8; 1];
        stream.read_exact(&mut cmd_byte)?;
        let command = match cmd_byte[0] {
            1 => NkContainerCommand::BootWineserver,
            2 => NkContainerCommand::SpawnWin32Process,
            3 => NkContainerCommand::TickClock64Hz,
            4 => NkContainerCommand::ShutdownContainer,
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "unknown command")),
        };

        let mut pid_bytes = [0u8; 8];
        stream.read_exact(&mut pid_bytes)?;
        let pid = u64::from_le_bytes(pid_bytes);

        let mut len_bytes = [0u8; 4];
        stream.read_exact(&mut len_bytes)?;
        let len = u32::from_le_bytes(len_bytes) as usize;

        let mut payload = vec![0u8; len];
        stream.read_exact(&mut payload)?;

        Ok(Self {
            command,
            pid,
            payload,
        })
    }
}
