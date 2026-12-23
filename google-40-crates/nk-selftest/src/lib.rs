#![no_std]

use nk_alpc::{msg_type, AlpcManager, AlpcMessage, PortMessageHeader64, MAX_ALPC_PAYLOAD};
use nk_memory::{mem_flags, page_protect, FaultResolution, VirtualMemoryManager};
use nk_ntabi::{ClientId64, Handle, NtStatus};
use nk_object::{HandleTable, ObjectManager, ObjectName, ObjectTypeKind};
use nk_process::ProcessManager;
use nk_registry::{reg_options, reg_type, RegName, RegistryManager};
use nk_security::{AccessMask, SecurityDescriptor, Token};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfTestReport {
    pub passed: u32,
    pub failed: u32,
    pub first_failure: Option<&'static str>,
}

/// Executes all 5 core NT subsystem self-tests in `#![no_std]` memory.
pub fn run_all_selftests() -> SelfTestReport {
    let mut report = SelfTestReport {
        passed: 0,
        failed: 0,
        first_failure: None,
    };

    let tests: [(&'static str, fn() -> Result<(), NtStatus>); 5] = [
        ("object_namespace_and_handles", test_object_manager),
        ("virtual_memory_vad_and_guard_fault", test_memory_manager),
        ("process_thread_tls_and_apc", test_process_manager),
        ("registry_keys_and_values", test_registry_manager),
        ("alpc_csrss_connection_channel", test_alpc_manager),
    ];

    for (name, func) in tests {
        match func() {
            Ok(()) => report.passed += 1,
            Err(_) => {
                report.failed += 1;
                if report.first_failure.is_none() {
                    report.first_failure = Some(name);
                }
            }
        }
    }
    report
}

fn test_object_manager() -> Result<(), NtStatus> {
    let mut ob = ObjectManager::new();
    let mut ht = HandleTable::new();
    let token = Token::default_admin_user(1);

    let bno_id = ob.lookup_path(None, ObjectName::from_ascii(b"\\BaseNamedObjects")?.as_slice())?;
    let ev_id = ob.insert_subsystem_object(
        ObjectTypeKind::Event,
        Some(bno_id),
        ObjectName::from_ascii(b"StartupReady")?,
        1,
        SecurityDescriptor::permissive_default(),
    )?;

    let resolved = ob.lookup_path(
        None,
        ObjectName::from_ascii(b"\\BaseNamedObjects\\startupready")?.as_slice(),
    )?;
    if resolved != ev_id {
        return Err(NtStatus::STATUS_UNSUCCESSFUL);
    }

    let h = ob.open_handle(&mut ht, ev_id, &token, AccessMask::GENERIC_ALL, false)?;
    if ob.close_handle(&mut ht, h) != NtStatus::STATUS_SUCCESS {
        return Err(NtStatus::STATUS_UNSUCCESSFUL);
    }
    Ok(())
}

fn test_memory_manager() -> Result<(), NtStatus> {
    let mut vm = VirtualMemoryManager::new();
    let op = vm.allocate_virtual_memory(
        0,
        0x4000,
        mem_flags::MEM_RESERVE | mem_flags::MEM_COMMIT,
        page_protect::PAGE_READWRITE | page_protect::PAGE_GUARD,
    )?;

    match vm.handle_page_fault(op.base_va + 0x100, true, false) {
        FaultResolution::GuardPageCleared { new_win_protect, .. }
            if new_win_protect == page_protect::PAGE_READWRITE => {}
        _ => return Err(NtStatus::STATUS_UNSUCCESSFUL),
    }

    let _ = vm.free_virtual_memory(op.base_va, 0, mem_flags::MEM_RELEASE)?;
    Ok(())
}

fn test_process_manager() -> Result<(), NtStatus> {
    let mut pm = ProcessManager::new();
    let pid = pm.create_process(
        4,
        1,
        b"cmd.exe",
        0x14000_0000,
        0x7FFF_F000,
        Token::default_admin_user(1),
    )?;
    let tid = pm.alloc_tid();
    let proc = pm.get_process_mut(pid).ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
    let tls_slot = proc.alloc_tls_slot()?;
    proc.free_tls_slot(tls_slot)?;

    let th = proc.create_thread(tid, 0x7FFF_E000, 0x14000_1000, 0x80_0000, 0x7F_0000)?;
    let teb = th.build_initial_teb(0x7FFF_F000);
    if teb.nt_tib.self_ptr != 0x7FFF_E000 {
        return Err(NtStatus::STATUS_UNSUCCESSFUL);
    }
    let _ = proc.terminate_thread(tid, NtStatus::STATUS_SUCCESS)?;
    Ok(())
}

fn test_registry_manager() -> Result<(), NtStatus> {
    let mut reg = RegistryManager::new();
    let path = RegName::from_ascii(b"\\Registry\\Machine\\SOFTWARE\\NkTest")?;
    let (key_id, _) = reg.create_key(None, path.as_slice(), reg_options::REG_OPTION_VOLATILE)?;
    let val_name = RegName::from_ascii(b"BuildTag")?;
    reg.set_value_key(key_id, val_name.as_slice(), reg_type::REG_DWORD, &19045u32.to_le_bytes())?;

    let val = reg.query_value_key(key_id, val_name.as_slice())?;
    if val.data_len != 4 {
        return Err(NtStatus::STATUS_UNSUCCESSFUL);
    }
    reg.delete_key(key_id)?;
    Ok(())
}

fn test_alpc_manager() -> Result<(), NtStatus> {
    let mut alpc = AlpcManager::new();
    let mut port_name = [0u16; 16];
    for (i, &b) in b"\\Windows\\ApiPort".iter().enumerate() {
        port_name[i] = u16::from(b);
    }
    let conn_id = alpc.create_connection_port(8, &port_name, 256)?;
    let (client_port, server_port) = alpc.connect_port(
        conn_id,
        ClientId64 {
            unique_process: Handle(12),
            unique_thread: Handle(16),
        },
        b"hello_csrss",
    )?;

    // Server drains connection request from connection port
    let req = alpc
        .send_wait_receive(conn_id, None, true)?
        .ok_or(NtStatus::STATUS_UNSUCCESSFUL)?;
    if req.header.message_type != msg_type::LPC_CONNECTION_REQUEST {
        return Err(NtStatus::STATUS_UNSUCCESSFUL);
    }

    // Client sends message -> Server receives on `server_port`
    let msg = AlpcMessage {
        header: PortMessageHeader64 {
            data_length: 4,
            total_length: 44,
            message_type: msg_type::LPC_REQUEST,
            data_info_offset: 0,
            client_id: ClientId64 {
                unique_process: Handle(12),
                unique_thread: Handle(16),
            },
            message_id: 0,
            callback_id: 0,
        },
        payload: [0xAB; MAX_ALPC_PAYLOAD],
        attached_view_id: None,
    };
    let _ = alpc.send_wait_receive(client_port, Some(msg), false)?;
    let received = alpc
        .send_wait_receive(server_port, None, true)?
        .ok_or(NtStatus::STATUS_UNSUCCESSFUL)?;
    if received.payload[0] != 0xAB {
        return Err(NtStatus::STATUS_UNSUCCESSFUL);
    }
    Ok(())
}
