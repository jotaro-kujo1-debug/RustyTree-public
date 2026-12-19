//! Syscall adapters for the Configuration Manager (`registry`) subsystem.
//!
//! All 27 `registry` system services enter here: every caller pointer is
//! captured/written through the sealed `User*` wrappers before/after
//! calling into the `registry` core.

#![deny(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use super::{
    KeyEnumerateSubKeys, KeyInfoClass, KeyQueryValue, KeySetInfoClass, KeySetValue,
    KeyValueInfoClass, hive, key_of, notify,
};
use crate::object::handle;
use crate::syscall::capture::{
    KernelOnlyPtr, Requestor, Unsupported, UserIn, UserInBuf, UserInOutBuf, UserOut, UserOutBuf,
    UserVa,
};
use alloc::vec::Vec;
use nk_ntabi::io::{IO_STATUS_BLOCK, UNICODE_STRING};
use nk_ntabi::ob::{Handle, OBJECT_ATTRIBUTES};
use nk_ntabi::status::*;
use nk_registry::Fit;
use nk_security::token::SE_RESTORE_PRIVILEGE;

/// Convert an optional `UNICODE_STRING` class parameter into raw UTF-16LE bytes.
fn class_of(class: UserIn<'_, UNICODE_STRING>) -> Result<Vec<u8>, NTSTATUS> {
    if class.is_null() {
        return Ok(Vec::new());
    }
    let units = class.capture_unicode_string()?;
    let byte_len = units
        .len()
        .checked_mul(2)
        .ok_or(STATUS_INSUFFICIENT_RESOURCES)?;
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(byte_len).is_err() {
        return Err(STATUS_INSUFFICIENT_RESOURCES);
    }
    for u in units {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    Ok(bytes)
}

/// Answer a query for a registry information structure, preserving untouched
/// caller buffer bytes (padding between fields) and retrying if the registry
/// length changes between probes.
fn inform(
    information: UserInOutBuf<'_>,
    length: u32,
    result_length: UserOut<'_, u32>,
    mut format: impl FnMut(&mut [u8]) -> Result<(Fit, usize), NTSTATUS>,
) -> NtResult {
    let mut in_buf = Some(information);
    let mut out_buf: Option<UserOutBuf<'_>> = None;
    let mut out = Vec::new();
    let (fit, needed) = loop {
        let (fit, needed) = format(&mut out)?;
        let room = (length as usize).min(needed);
        if out.len() == room {
            break (fit, needed);
        }
        if let Some(buf) = in_buf.take() {
            let (bytes, writer) = buf.capture_for_write(room)?;
            out = bytes;
            out_buf = Some(writer);
        } else {
            out.clear();
            if out.try_reserve_exact(room).is_err() {
                return Err(nk_ntabi::nt_err!(STATUS_INSUFFICIENT_RESOURCES));
            }
            out.resize(room, 0);
        }
    };
    result_length.write(u32::try_from(needed).unwrap_or(u32::MAX))?;
    if fit != Fit::Nothing
        && let Some(mut writer) = out_buf.or_else(|| in_buf.map(UserInOutBuf::into_out))
    {
        writer.copy_from_slice(&out)?;
    }
    match fit {
        Fit::All => Ok(NtSuccess::SUCCESS),
        Fit::Part => Err(nk_ntabi::nt_err!(STATUS_BUFFER_OVERFLOW)),
        Fit::Nothing => Err(nk_ntabi::nt_err!(STATUS_BUFFER_TOO_SMALL)),
    }
}

// ---- Key creation, open, deletion ---------------------------------------

/// `NtCreateKey`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_key(
    rq: &Requestor<'_>,
    key_handle: UserOut<'_, Handle>,
    desired_access: u32,
    attributes: UserIn<'_, OBJECT_ATTRIBUTES>,
    _title_index: u32,
    class: UserIn<'_, UNICODE_STRING>,
    create_options: u32,
    disposition: UserOut<'_, u32>,
) -> NtResult {
    let class = class_of(class)?;
    let oa = attributes.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let (pending, disp) = super::create_key_core(rq, oa, desired_access, &class, create_options)?;
    // Write optional `disposition` before `key_handle` so a faulting
    // `disposition` pointer never leaves an unpublished handle in `*key_handle`.
    disposition.write_opt(disp)?;
    pending.publish_to(key_handle)?;
    Ok(NtSuccess::SUCCESS)
}

/// `NtCreateKeyTransacted`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_key_transacted(
    rq: &Requestor<'_>,
    key_handle: UserOut<'_, Handle>,
    desired_access: u32,
    attributes: UserIn<'_, OBJECT_ATTRIBUTES>,
    title_index: u32,
    class: UserIn<'_, UNICODE_STRING>,
    create_options: u32,
    transaction_handle: Handle,
    disposition: UserOut<'_, u32>,
) -> NtResult {
    super::validate_transaction(rq, transaction_handle)?;
    create_key(
        rq,
        key_handle,
        desired_access,
        attributes,
        title_index,
        class,
        create_options,
        disposition,
    )
}

/// `NtOpenKey`.
pub(crate) fn open_key(
    rq: &Requestor<'_>,
    key_handle: UserOut<'_, Handle>,
    desired_access: u32,
    attributes: UserIn<'_, OBJECT_ATTRIBUTES>,
) -> NtResult {
    open_key_ex(rq, key_handle, desired_access, attributes, 0)
}

/// `NtOpenKeyEx`.
pub(crate) fn open_key_ex(
    rq: &Requestor<'_>,
    key_handle: UserOut<'_, Handle>,
    desired_access: u32,
    attributes: UserIn<'_, OBJECT_ATTRIBUTES>,
    open_options: u32,
) -> NtResult {
    let oa = attributes.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let pending = super::open_key_core(rq, oa, desired_access, open_options)?;
    pending.publish_to(key_handle)?;
    Ok(NtSuccess::SUCCESS)
}

/// `NtOpenKeyTransacted`.
pub(crate) fn open_key_transacted(
    rq: &Requestor<'_>,
    key_handle: UserOut<'_, Handle>,
    desired_access: u32,
    attributes: UserIn<'_, OBJECT_ATTRIBUTES>,
    transaction_handle: Handle,
) -> NtResult {
    super::validate_transaction(rq, transaction_handle)?;
    open_key(rq, key_handle, desired_access, attributes)
}

/// `NtOpenKeyTransactedEx`.
pub(crate) fn open_key_transacted_ex(
    rq: &Requestor<'_>,
    key_handle: UserOut<'_, Handle>,
    desired_access: u32,
    attributes: UserIn<'_, OBJECT_ATTRIBUTES>,
    open_options: u32,
    transaction_handle: Handle,
) -> NtResult {
    super::validate_transaction(rq, transaction_handle)?;
    open_key_ex(rq, key_handle, desired_access, attributes, open_options)
}

/// `NtDeleteKey`.
pub(crate) fn delete_key(rq: &Requestor<'_>, key_handle: Handle) -> NtResult {
    super::delete_key(rq, key_handle)
}

// ---- Values, enumeration, queries, metadata -----------------------------

/// `NtSetValueKey`.
pub(crate) fn set_value_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    value_name: UserIn<'_, UNICODE_STRING>,
    _title_index: u32,
    kind: u32,
    data: UserInBuf<'_>,
    data_size: u32,
) -> NtResult {
    let held = key_of::<KeySetValue>(rq, key_handle)?;
    let name = value_name.capture_unicode_string()?;
    let data = data.capture_bytes(data_size as usize)?;
    let res = super::set_value_on_handle(&held, &name, kind, &data);
    super::trace_set_value_key(&name, kind, data.len(), &res);
    res
}

/// `NtDeleteValueKey`.
pub(crate) fn delete_value_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    value_name: UserIn<'_, UNICODE_STRING>,
) -> NtResult {
    let held = key_of::<KeySetValue>(rq, key_handle)?;
    let name = value_name.capture_unicode_string()?;
    let res = super::delete_value_on_handle(&held, &name);
    super::trace_delete_value_key(&name, &res);
    res
}

/// `NtEnumerateKey`.
pub(crate) fn enumerate_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    index: u32,
    class: u32,
    information: UserInOutBuf<'_>,
    length: u32,
    result_length: UserOut<'_, u32>,
) -> NtResult {
    let class = KeyInfoClass::from_raw(class)
        .filter(|c| c.is_enumerable())
        .ok_or(STATUS_INVALID_PARAMETER)?;
    let held = key_of::<KeyEnumerateSubKeys>(rq, key_handle)?;
    inform(information, length, result_length, |out| {
        super::format_enumerate_key(&held, index, class, out)
    })
}

/// `NtQueryKey`.
pub(crate) fn query_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    class: u32,
    information: UserInOutBuf<'_>,
    length: u32,
    result_length: UserOut<'_, u32>,
) -> NtResult {
    let class = KeyInfoClass::from_raw(class).ok_or(STATUS_INVALID_PARAMETER)?;
    let held = if class.needs_query_value() {
        key_of::<KeyQueryValue>(rq, key_handle)?
    } else {
        key_of::<handle::NoAccess>(rq, key_handle)?
    };
    inform(information, length, result_length, |out| {
        super::format_query_key(&held, class, out)
    })
}

/// `NtEnumerateValueKey`.
pub(crate) fn enumerate_value_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    index: u32,
    class: u32,
    information: UserInOutBuf<'_>,
    length: u32,
    result_length: UserOut<'_, u32>,
) -> NtResult {
    let class = KeyValueInfoClass::from_raw(class)
        .filter(|c| c.is_enumerable())
        .ok_or(STATUS_INVALID_PARAMETER)?;
    let held = key_of::<KeyQueryValue>(rq, key_handle)?;
    inform(information, length, result_length, |out| {
        super::format_enumerate_value_key(&held, index, class, out)
    })
}

/// `NtQueryValueKey`.
pub(crate) fn query_value_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    value_name: UserIn<'_, UNICODE_STRING>,
    class: u32,
    information: UserInOutBuf<'_>,
    length: u32,
    result_length: UserOut<'_, u32>,
) -> NtResult {
    let class = KeyValueInfoClass::from_raw(class).ok_or(STATUS_INVALID_PARAMETER)?;
    let held = key_of::<KeyQueryValue>(rq, key_handle)?;
    let name = value_name.capture_unicode_string()?;
    let res = inform(information, length, result_length, |out| {
        super::format_query_value_key(&held, &name, class, out)
    });
    super::trace_query_value_key(&name, &res);
    res
}

/// `NtSetInformationKey`.
pub(crate) fn set_information_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    key_set_information_class: u32,
    key_set_information: UserInBuf<'_>,
    key_set_information_length: u32,
) -> NtResult {
    let class = KeySetInfoClass::from_raw(key_set_information_class);
    let held = if class == Some(KeySetInfoClass::HandleTags) {
        key_of::<handle::NoAccess>(rq, key_handle)?
    } else {
        key_of::<KeySetValue>(rq, key_handle)?
    };
    match class {
        Some(KeySetInfoClass::WriteTime) => {
            if key_set_information_length != 8 || key_set_information.is_null() {
                return Err(nk_ntabi::nt_err!(STATUS_INFO_LENGTH_MISMATCH));
            }
            let raw = key_set_information.read::<u64>()?;
            super::set_key_write_time(&held, raw)
        }
        Some(KeySetInfoClass::HandleTags) => {
            if key_set_information_length != 4 || key_set_information.is_null() {
                return Err(nk_ntabi::nt_err!(STATUS_INFO_LENGTH_MISMATCH));
            }
            let tags = key_set_information.read::<u32>()?;
            held.set_handle_tags(tags);
            Ok(NtSuccess::SUCCESS)
        }
        Some(
            KeySetInfoClass::Wow64Flags | KeySetInfoClass::ControlFlags | KeySetInfoClass::SetLayer,
        ) => Err(nk_ntabi::nt_err!(STATUS_NOT_IMPLEMENTED)),
        None => Err(nk_ntabi::nt_err!(STATUS_INVALID_INFO_CLASS)),
    }
}

/// `NtQueryMultipleValueKey`.
pub(crate) fn query_multiple_value_key<'s>(
    rq: &'s Requestor<'s>,
    key_handle: Handle,
    value_entries: UserInOutBuf<'s>,
    entry_count: u32,
    mut value_buffer: UserOutBuf<'s>,
    buffer_length: UserOut<'s, u32>,
    required_buffer_length: UserOut<'s, u32>,
) -> NtResult {
    let held = key_of::<KeyQueryValue>(rq, key_handle)?;
    if buffer_length.is_null() || (entry_count != 0 && value_entries.is_null()) {
        return Err(nk_ntabi::nt_err!(STATUS_INVALID_PARAMETER));
    }
    let buf_cap = value_buffer.len_checked()?;
    const MAX_MULTI_VALUES: usize = 256;
    let count = entry_count as usize;
    if count > MAX_MULTI_VALUES {
        return Err(nk_ntabi::nt_err!(STATUS_INVALID_PARAMETER));
    }
    let (mut entries, names, mut entries_out) = value_entries.capture_key_value_entries(count)?;
    super::trace_query_multiple_value_key(&names);
    let (needed, packed) =
        super::query_multiple_value_key_core(&held, &names, &mut entries, buf_cap)?;
    required_buffer_length.write_opt(u32::try_from(needed).unwrap_or(u32::MAX))?;
    let Some(packed) = packed else {
        return Err(nk_ntabi::nt_err!(STATUS_BUFFER_OVERFLOW));
    };
    if needed != 0 {
        value_buffer.copy_from_slice(&packed)?;
    }
    let entry_size = size_of::<nk_ntabi::cm::KEY_VALUE_ENTRY>();
    for (i, e) in entries.iter().enumerate() {
        let off = i.checked_mul(entry_size).ok_or(STATUS_BUFFER_OVERFLOW)?;
        entries_out.write_at(off, *e)?;
    }
    buffer_length.write(u32::try_from(needed).unwrap_or(u32::MAX))?;
    Ok(NtSuccess::SUCCESS)
}

// ---- Hive persistence & mount/unmount -----------------------------------

/// `NtFlushKey`.
pub(crate) fn flush_key(rq: &Requestor<'_>, key_handle: Handle) -> NtResult {
    hive::flush_key(rq, key_handle)
}

/// `NtInitializeRegistry`.
pub(crate) fn initialize_registry(rq: &Requestor<'_>, boot_condition: u16) -> NtResult {
    hive::initialize_registry(rq, boot_condition)
}

/// `NtSaveKey`.
pub(crate) fn save_key(rq: &Requestor<'_>, key_handle: Handle, file_handle: Handle) -> NtResult {
    hive::save_key(rq, key_handle, file_handle)
}

/// `NtSaveKeyEx`.
pub(crate) fn save_key_ex(
    rq: &Requestor<'_>,
    key_handle: Handle,
    file_handle: Handle,
    format: u32,
) -> NtResult {
    hive::save_key_ex(rq, key_handle, file_handle, format)
}

/// `trace=logon` line for a hive load/unload: target key and source
/// file names and the status. Profile load (NTUSER.DAT under the
/// user SID key) is the door after LsaLogonUser; a bare miss trace
/// cannot distinguish "never attempted" from "attempted and failed".
fn logon_trace_hive(what: &str, target: Option<&[u16]>, source: Option<&[u16]>, status: i32) {
    if crate::debug::trace_logon() {
        kprintln!(
            "logon-trace: pid={} {what} target=\"{}\" source=\"{}\" -> {:#x}",
            crate::process::process::current_pid(),
            target.map_or_else(
                alloc::string::String::new,
                alloc::string::String::from_utf16_lossy
            ),
            source.map_or_else(
                alloc::string::String::new,
                alloc::string::String::from_utf16_lossy
            ),
            status.cast_unsigned()
        );
    }
}

/// `NtLoadKey`.
pub(crate) fn load_key(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
    source_file: UserIn<'_, OBJECT_ATTRIBUTES>,
) -> NtResult {
    load_key2(rq, target_key, source_file, 0)
}

/// `NtLoadKey2`.
pub(crate) fn load_key2(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
    source_file: UserIn<'_, OBJECT_ATTRIBUTES>,
    _flags: u32,
) -> NtResult {
    rq.require_privilege(SE_RESTORE_PRIVILEGE)?;
    let target_oa = target_key.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let source_oa = source_file.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let res = hive::load_key2_captured(rq, &target_oa, &source_oa);
    logon_trace_hive(
        "NtLoadKey2",
        target_oa.name(),
        source_oa.name(),
        res.as_ref()
            .map_or_else(|st| i32::from(*st), |_| STATUS_SUCCESS),
    );
    res
}

/// `NtLoadKeyEx`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load_key_ex(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
    source_file: UserIn<'_, OBJECT_ATTRIBUTES>,
    _flags: u32,
    _trust_class_key: Handle,
    _event: Handle,
    desired_access: u32,
    root_handle: UserOut<'_, Handle>,
    io_status: Unsupported,
) -> NtResult {
    io_status.reject_if_present()?;
    rq.require_privilege(SE_RESTORE_PRIVILEGE)?;
    let target_oa = target_key.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let source_oa = source_file.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let open_root = !root_handle.is_null();
    let target_name = target_oa.name().map(<[u16]>::to_vec);
    let res = hive::load_key_ex_captured(rq, target_oa, &source_oa, desired_access, open_root);
    logon_trace_hive(
        "NtLoadKeyEx",
        target_name.as_deref(),
        source_oa.name(),
        res.as_ref()
            .map_or_else(|st| i32::from(*st), |_| STATUS_SUCCESS),
    );
    if let Some(pending) = res? {
        pending.publish_to(root_handle)?;
    }
    Ok(NtSuccess::SUCCESS)
}

/// `NtLoadKey3`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load_key3(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
    source_file: UserIn<'_, OBJECT_ATTRIBUTES>,
    flags: u32,
    load_parameters: UserInBuf<'_>,
    load_parameter_count: u32,
    desired_access: u32,
    root_handle: UserOut<'_, Handle>,
    _reserved: u32,
) -> NtResult {
    if load_parameter_count > 8 || (load_parameter_count != 0 && load_parameters.is_null()) {
        return Err(nk_ntabi::nt_err!(STATUS_INVALID_PARAMETER));
    }
    let entries = load_parameters
        .capture_array::<nk_ntabi::cm::KEY_LOAD_HANDLE>(load_parameter_count as usize)?;
    let mut trust_class_key = Handle::NULL;
    let mut event = Handle::NULL;
    let mut token = Handle::NULL;
    for entry in &entries {
        let slot = match entry.Type {
            nk_ntabi::cm::KEY_LOAD_TRUST_KEY => &mut trust_class_key,
            nk_ntabi::cm::KEY_LOAD_EVENT => &mut event,
            nk_ntabi::cm::KEY_LOAD_TOKEN => &mut token,
            _ => return Err(nk_ntabi::nt_err!(STATUS_INVALID_PARAMETER)),
        };
        if *slot != Handle::NULL {
            return Err(nk_ntabi::nt_err!(STATUS_INVALID_PARAMETER));
        }
        *slot = Handle(entry.Handle.addr());
    }
    if crate::debug::trace_logon() {
        kprintln!(
            "logon-trace: pid={} NtLoadKey3 flags={:#x} entries={} trust={:#x} event={:#x} token={:#x}",
            crate::process::process::current_pid(),
            flags,
            entries.len(),
            trust_class_key.0,
            event.0,
            token.0,
        );
    }
    if token != Handle::NULL {
        // The token entry names the identity hive-file creation is
        // impersonated under. Validate it is a real token handle; the
        // caller (ProfSvc) already impersonates that user for the load,
        // and NK hive load creates no files under a different identity.
        let _ = handle::lookup::<crate::security::token::TokenBody, handle::NoAccess>(token, rq)?;
    }
    load_key_ex(
        rq,
        target_key,
        source_file,
        flags,
        trust_class_key,
        event,
        desired_access,
        root_handle,
        Unsupported::absent(),
    )
}

/// `NtUnloadKey`.
pub(crate) fn unload_key(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
) -> NtResult {
    unload_key2(rq, target_key, 0)
}

/// `NtUnloadKey2`.
pub(crate) fn unload_key2(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
    flags: u32,
) -> NtResult {
    rq.require_privilege(SE_RESTORE_PRIVILEGE)?;
    let target_oa = target_key.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    let res = hive::unload_key2_captured(rq, &target_oa, flags);
    logon_trace_hive(
        "NtUnloadKey2",
        target_oa.name(),
        None,
        res.as_ref()
            .map_or_else(|st| i32::from(*st), |_| STATUS_SUCCESS),
    );
    res
}

/// `NtUnloadKeyEx`.
pub(crate) fn unload_key_ex(
    rq: &Requestor<'_>,
    target_key: UserIn<'_, OBJECT_ATTRIBUTES>,
    event: Handle,
) -> NtResult {
    let ev = hive::lookup_unload_event(rq, event)?;
    rq.require_privilege(SE_RESTORE_PRIVILEGE)?;
    let target_oa = target_key.capture_oa()?.ok_or(STATUS_INVALID_PARAMETER)?;
    hive::unload_key_ex_captured(rq, &target_oa, ev)
}

// ---- Change notifications -----------------------------------------------

/// `NtNotifyChangeKey`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn notify_change_key(
    rq: &Requestor<'_>,
    key_handle: Handle,
    event: Handle,
    work_item: KernelOnlyPtr<nk_ntabi::ex::WORK_QUEUE_ITEM>,
    queue: UserVa,
    status_block: UserOut<'_, IO_STATUS_BLOCK>,
    filter: u32,
    watch_tree: u8,
    buffer: UserOutBuf<'_>,
    _buffer_size: u32,
    asynchronous: u8,
) -> NtResult {
    buffer.ignore("NtNotifyChangeKey ignores the legacy buffer parameter per WDK");
    let prepared = notify::prepare_notify(rq, key_handle, event, filter)?;
    enum NotifyIosb<'a> {
        User(crate::syscall::capture::DeferredUserOut<IO_STATUS_BLOCK>),
        Kernel(UserOut<'a, IO_STATUS_BLOCK>),
    }
    let iosb_target = if rq.is_user() {
        if status_block.is_null() {
            return Err(nk_ntabi::nt_err!(STATUS_ACCESS_VIOLATION));
        }
        let deferred = crate::process::process::CurrentProcess::get()
            .and_then(|cp| status_block.defer(&cp))
            .ok_or(STATUS_ACCESS_VIOLATION)?;
        NotifyIosb::User(deferred)
    } else {
        NotifyIosb::Kernel(status_block)
    };
    if asynchronous == 0 {
        let iosb = notify::run_notify_sync(rq, prepared, watch_tree != 0)?;
        match iosb_target {
            NotifyIosb::User(deferred) => deferred.complete_iosb(iosb)?,
            NotifyIosb::Kernel(sb) if !sb.is_null() => sb.write_iosb(iosb)?,
            NotifyIosb::Kernel(_) => {}
        }
        return NtSuccess::from_status(iosb.Status);
    }
    let user_iosb = match iosb_target {
        NotifyIosb::User(deferred) => Some(deferred),
        NotifyIosb::Kernel(_) => None,
    };
    let async_work_item = work_item
        .as_kernel_ptr()
        .map_or(0, |p| p.expose_provenance());
    notify::run_notify_async(prepared, watch_tree != 0, async_work_item, queue, user_iosb)
}
