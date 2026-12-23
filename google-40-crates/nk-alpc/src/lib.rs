#![no_std]

use core::mem::size_of;
use nk_ntabi::{ClientId64, NtStatus};
use nk_pod::Pod;

pub const MAX_ALPC_PORTS: usize = 64;
pub const MAX_ALPC_MESSAGES_PER_PORT: usize = 32;
pub const MAX_ALPC_PAYLOAD: usize = 256;
pub const MAX_ALPC_VIEWS: usize = 32;
pub const MAX_PORT_NAME: usize = 64;

/// Windows `PORT_MESSAGE` message types (`LPC_*` / `ALPC_*`).
pub mod msg_type {
    pub const LPC_REQUEST: u16 = 1;
    pub const LPC_REPLY: u16 = 2;
    pub const LPC_DATAGRAM: u16 = 3;
    pub const LPC_LOST_REPLY: u16 = 4;
    pub const LPC_PORT_CLOSED: u16 = 5;
    pub const LPC_CLIENT_DIED: u16 = 6;
    pub const LPC_EXCEPTION: u16 = 7;
    pub const LPC_DEBUG_EVENT: u16 = 8;
    pub const LPC_ERROR_EVENT: u16 = 9;
    pub const LPC_CONNECTION_REQUEST: u16 = 10;
}

/// Flags for `NtAlpcSendWaitReceivePort`.
pub mod alpc_flags {
    pub const ALPC_MSGFLG_REPLY_MESSAGE: u32 = 0x0000_0001;
    pub const ALPC_MSGFLG_LPC_MODE: u32 = 0x0000_0002;
    pub const ALPC_MSGFLG_RELEASE_MESSAGE: u32 = 0x0001_0000;
    pub const ALPC_MSGFLG_SYNC_REQUEST: u32 = 0x0002_0000;
}

/// Binary Windows 10 x86_64 `PORT_MESSAGE` header (40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PortMessageHeader64 {
    pub data_length: u16,
    pub total_length: u16,
    pub message_type: u16,
    pub data_info_offset: u16,
    pub client_id: ClientId64,
    pub message_id: u32,
    pub callback_id: u32,
}
unsafe impl Pod for PortMessageHeader64 {}

const _: () = assert!(size_of::<PortMessageHeader64>() == 40);

/// Large-message shared section view attached to an ALPC message (`ALPC_DATA_VIEW_ATTR`).
#[derive(Debug, Clone, Copy)]
pub struct AlpcSectionView {
    pub view_id: u32,
    pub owner_port_id: u32,
    pub view_base_va: u64,
    pub view_size: u64,
}

/// Complete queued ALPC message packet.
#[derive(Clone, Copy)]
pub struct AlpcMessage {
    pub header: PortMessageHeader64,
    pub payload: [u8; MAX_ALPC_PAYLOAD],
    pub attached_view_id: Option<u32>,
}

/// ALPC Port role in the `csrss` / RPC connection handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlpcPortKind {
    /// Named server listening port (e.g. `\Windows\ApiPort`).
    ServerConnectionPort,
    /// Server-side per-client communication port created by `NtAlpcAcceptConnectPort`.
    ServerCommunicationPort,
    /// Client-side communication port created by `NtAlpcConnectPort`.
    ClientCommunicationPort,
}

/// Kernel `ALPC_PORT` object.
pub struct AlpcPort {
    pub id: u32,
    pub kind: AlpcPortKind,
    pub owner_pid: u64,
    pub peer_port_id: Option<u32>,
    pub name: [u16; MAX_PORT_NAME],
    pub name_len: usize,
    pub max_message_length: u32,
    queue: [Option<AlpcMessage>; MAX_ALPC_MESSAGES_PER_PORT],
    head: usize,
    tail: usize,
    count: usize,
}

impl AlpcPort {
    pub const fn new(
        id: u32,
        kind: AlpcPortKind,
        owner_pid: u64,
        max_message_length: u32,
    ) -> Self {
        Self {
            id,
            kind,
            owner_pid,
            peer_port_id: None,
            name: [0; MAX_PORT_NAME],
            name_len: 0,
            max_message_length,
            queue: [None; MAX_ALPC_MESSAGES_PER_PORT],
            head: 0,
            tail: 0,
            count: 0,
        }
    }

    pub fn enqueue(&mut self, msg: AlpcMessage) -> Result<(), NtStatus> {
        if self.count >= MAX_ALPC_MESSAGES_PER_PORT {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        self.queue[self.tail] = Some(msg);
        self.tail = (self.tail + 1) % MAX_ALPC_MESSAGES_PER_PORT;
        self.count += 1;
        Ok(())
    }

    pub fn dequeue(&mut self) -> Option<AlpcMessage> {
        if self.count == 0 {
            return None;
        }
        let msg = self.queue[self.head].take();
        self.head = (self.head + 1) % MAX_ALPC_MESSAGES_PER_PORT;
        self.count -= 1;
        msg
    }

    #[inline]
    pub const fn queued_count(&self) -> usize {
        self.count
    }
}

/// Central ALPC Manager (`Alpc`) powering `csrss.exe` / Win32 subsystem and RPC channels.
pub struct AlpcManager {
    ports: [Option<AlpcPort>; MAX_ALPC_PORTS],
    views: [Option<AlpcSectionView>; MAX_ALPC_VIEWS],
    next_id: u32,
    next_message_id: u32,
}

impl AlpcManager {
    pub const fn new() -> Self {
        Self {
            ports: [const { None }; MAX_ALPC_PORTS],
            views: [None; MAX_ALPC_VIEWS],
            next_id: 1,
            next_message_id: 1,
        }
    }

    fn alloc_port(&mut self, mut port: AlpcPort) -> Result<u32, NtStatus> {
        let id = self.next_id;
        for slot in &mut self.ports {
            if slot.is_none() {
                port.id = id;
                *slot = Some(port);
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtAlpcCreatePort`: creates a named server connection port (e.g. `\Windows\ApiPort`).
    pub fn create_connection_port(
        &mut self,
        owner_pid: u64,
        port_name_utf16: &[u16],
        max_message_length: u32,
    ) -> Result<u32, NtStatus> {
        if port_name_utf16.len() > MAX_PORT_NAME {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let mut port = AlpcPort::new(
            0,
            AlpcPortKind::ServerConnectionPort,
            owner_pid,
            max_message_length,
        );
        port.name[..port_name_utf16.len()].copy_from_slice(port_name_utf16);
        port.name_len = port_name_utf16.len();
        self.alloc_port(port)
    }

    pub fn find_connection_port(&self, port_name_utf16: &[u16]) -> Option<u32> {
        for p in self.ports.iter().flatten() {
            if p.kind == AlpcPortKind::ServerConnectionPort
                && p.name_len == port_name_utf16.len()
                && p.name[..p.name_len] == *port_name_utf16
            {
                return Some(p.id);
            }
        }
        None
    }

    /// `NtAlpcConnectPort` + `NtAlpcAcceptConnectPort` handshake:
    /// creates paired client and server communication ports and queues `LPC_CONNECTION_REQUEST`
    /// on the listening `connection_port_id` (standard `csrss.exe` startup sequence).
    pub fn connect_port(
        &mut self,
        connection_port_id: u32,
        client_id: ClientId64,
        connect_payload: &[u8],
    ) -> Result<(u32, u32), NtStatus> {
        if connect_payload.len() > MAX_ALPC_PAYLOAD {
            return Err(NtStatus::STATUS_BUFFER_OVERFLOW);
        }
        let (server_pid, max_len) = {
            let conn = self
                .ports
                .iter()
                .flatten()
                .find(|p| p.id == connection_port_id)
                .ok_or(NtStatus::STATUS_OBJECT_NAME_NOT_FOUND)?;
            (conn.owner_pid, conn.max_message_length)
        };

        let client_comm_id = self.alloc_port(AlpcPort::new(
            0,
            AlpcPortKind::ClientCommunicationPort,
            client_id.unique_process.0,
            max_len,
        ))?;
        let server_comm_id = self.alloc_port(AlpcPort::new(
            0,
            AlpcPortKind::ServerCommunicationPort,
            server_pid,
            max_len,
        ))?;

        // Link bidirectional peers
        if let Some(cp) = self.ports.iter_mut().flatten().find(|p| p.id == client_comm_id) {
            cp.peer_port_id = Some(server_comm_id);
        }
        if let Some(sp) = self.ports.iter_mut().flatten().find(|p| p.id == server_comm_id) {
            sp.peer_port_id = Some(client_comm_id);
        }

        // Queue `LPC_CONNECTION_REQUEST` onto `connection_port_id` for `csrss.exe` to accept
        let msg_id = self.next_message_id;
        self.next_message_id += 1;
        let mut payload = [0u8; MAX_ALPC_PAYLOAD];
        payload[..connect_payload.len()].copy_from_slice(connect_payload);

        let conn_msg = AlpcMessage {
            header: PortMessageHeader64 {
                data_length: connect_payload.len() as u16,
                total_length: (size_of::<PortMessageHeader64>() + connect_payload.len()) as u16,
                message_type: msg_type::LPC_CONNECTION_REQUEST,
                data_info_offset: 0,
                client_id,
                message_id: msg_id,
                callback_id: server_comm_id, // Carries newly created server comm port ID
            },
            payload,
            attached_view_id: None,
        };

        let conn_port = self
            .ports
            .iter_mut()
            .flatten()
            .find(|p| p.id == connection_port_id)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
        conn_port.enqueue(conn_msg)?;

        Ok((client_comm_id, server_comm_id))
    }

    /// `NtAlpcCreateSectionView`: registers a shared memory view for large ALPC transfers.
    pub fn create_section_view(
        &mut self,
        owner_port_id: u32,
        view_base_va: u64,
        view_size: u64,
    ) -> Result<u32, NtStatus> {
        let view_id = self.next_id;
        for slot in &mut self.views {
            if slot.is_none() {
                *slot = Some(AlpcSectionView {
                    view_id,
                    owner_port_id,
                    view_base_va,
                    view_size,
                });
                self.next_id += 1;
                return Ok(view_id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtAlpcSendWaitReceivePort`: sends `send_msg` to `port_id`'s peer (if `Some`) and/or
    /// pops the next incoming message from `port_id` (if `receive` is true).
    pub fn send_wait_receive(
        &mut self,
        port_id: u32,
        send_msg: Option<AlpcMessage>,
        receive: bool,
    ) -> Result<Option<AlpcMessage>, NtStatus> {
        if let Some(mut msg) = send_msg {
            let peer_id = self
                .ports
                .iter()
                .flatten()
.find(|p| p.id == port_id)
.and_then(|p| p.peer_port_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
if msg.header.message_id == 0 {
msg.header.message_id = self.next_message_id;
self.next_message_id += 1;
}
let peer = self
.ports
.iter_mut()
.flatten()
.find(|p| p.id == peer_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
peer.enqueue(msg)?;
}
if receive {
let self_port = self
.ports
.iter_mut()
.flatten()
.find(|p| p.id == port_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
Ok(self_port.dequeue())
} else {
Ok(None)
}
}
}
