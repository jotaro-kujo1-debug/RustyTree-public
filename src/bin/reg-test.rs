//! reg-test — gate test for the registry (hosted core, step 3).
//!
//! Exercises the Nt*Key syscall surface through the real SUD dispatcher
//! (`sud::dispatch`) with guest-memory structs built in this process's own
//! memory, plus the direct reg API for a cross-check. Creates a key, opens
//! it by name through a second handle, sets REG_SZ / REG_DWORD /
//! REG_BINARY values, queries them back, enumerates values and subkeys,
//! closes the handles, and verifies the key is gone after the last close.
//!
//! Exit 0 = all tests PASS. Exit 1 = any FAIL.

use orakernel::ob::*;
use orakernel::reg::*;
use orakernel::sud::*;
use std::ptr::null_mut;
use std::sync::Arc;

fn check(ok: bool, label: &str, failures: &mut i32) {
    println!("[reg-test] {} -> {}", label, if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

/// UTF-16 buffer with a trailing NUL.
fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// UNICODE_STRING over a UTF-16 buffer; length excludes the NUL.
fn us(buf: &mut [u16], len_chars: usize) -> UnicodeString {
    UnicodeString {
        length: (len_chars * 2) as u16,
        maximum_length: (buf.len() * 2) as u16,
        buffer: buf.as_mut_ptr(),
    }
}

/// OBJECT_ATTRIBUTES for an absolute path (RootDirectory = 0).
fn attrs(us_ptr: *mut UnicodeString) -> ObjectAttributes {
    ObjectAttributes {
        length: 48,
        root_directory: 0,
        object_name: us_ptr,
        attributes: 0,
        security_descriptor: null_mut(),
        security_qos: null_mut(),
    }
}

/// Call the dispatcher with a fake guest stack: stack_args[0] is arg5,
/// [1] is arg6, [2] is arg7. The fake stack lives until dispatch returns.
fn call(nr: u64, a1: u64, a2: u64, a3: u64, a4: u64, stack_args: &[u64]) -> u64 {
    let mut stack = [0u64; 16];
    for (i, v) in stack_args.iter().enumerate() {
        stack[5 + i] = *v;
    }
    let args = NtArgs {
        arg1: a1,
        arg2: a2,
        arg3: a3,
        arg4: a4,
        rsp: stack.as_ptr() as u64,
    };
    dispatch(nr, args)
}

fn read_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_ne_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_utf16(buf: &[u8], off: usize, nbytes: usize) -> String {
    let units: Vec<u16> = buf[off..off + nbytes]
        .chunks_exact(2)
        .map(|c| u16::from_ne_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

/// NtCreateKey via dispatch. Returns (status, handle, disposition).
fn t_create(path: &str) -> (u64, u64, u32) {
    let mut path16 = utf16(path);
    let nchars = path16.len() - 1;
    let mut u = us(&mut path16, nchars);
    let mut a = attrs(&mut u as *mut UnicodeString);
    let mut handle: u64 = 0;
    let mut disp: u32 = 0;
    let s = call(
        NT_CREATE_KEY,
        &mut handle as *mut u64 as u64,
        0,
        &mut a as *mut ObjectAttributes as u64,
        0,
        &[0, 0, &mut disp as *mut u32 as u64],
    );
    (s, handle, disp)
}

/// NtOpenKey via dispatch. Returns (status, handle).
fn t_open(path: &str) -> (u64, u64) {
    let mut path16 = utf16(path);
    let nchars = path16.len() - 1;
    let mut u = us(&mut path16, nchars);
    let mut a = attrs(&mut u as *mut UnicodeString);
    let mut handle: u64 = 0;
    let s = call(
        NT_OPEN_KEY,
        &mut handle as *mut u64 as u64,
        0,
        &mut a as *mut ObjectAttributes as u64,
        0,
        &[],
    );
    (s, handle)
}

/// NtSetValueKey via dispatch.
fn t_set(h: u64, name: &str, ty: u32, data: &[u8]) -> u64 {
    let mut name16 = utf16(name);
    let nchars = name16.len() - 1;
    let mut u = us(&mut name16, nchars);
    call(
        NT_SET_VALUE_KEY,
        h,
        &mut u as *mut UnicodeString as u64,
        0,
        ty as u64,
        &[data.as_ptr() as u64, data.len() as u64],
    )
}

/// NtQueryValueKey via dispatch with KeyValuePartialInformation.
/// Returns (status, type, data bytes).
fn t_query_partial(h: u64, name: &str) -> (u64, u32, Vec<u8>) {
    let mut name16 = utf16(name);
    let nchars = name16.len() - 1;
    let mut u = us(&mut name16, nchars);
    let mut out = [0u8; 512];
    let mut result_len: u32 = 0;
    let s = call(
        NT_QUERY_VALUE_KEY,
        h,
        &mut u as *mut UnicodeString as u64,
        KEY_VALUE_PARTIAL_INFORMATION as u64,
        out.as_mut_ptr() as u64,
        &[out.len() as u64, &mut result_len as *mut u32 as u64],
    );
    if s != STATUS_SUCCESS {
        return (s, 0, Vec::new());
    }
    let ty = read_u32(&out, 4);
    let data_len = read_u32(&out, 8) as usize;
    (s, ty, out[12..12 + data_len].to_vec())
}

/// NtClose via dispatch.
fn t_close(h: u64) -> u64 {
    call(NT_CLOSE, h, 0, 0, 0, &[])
}

fn main() {
    let mut failures = 0;
    init_registry();

    // Gate 1 — create the parent, then the test key.
    let (s, h_soft, disp) = t_create("\\Registry\\Machine\\SOFTWARE");
    check(
        s == STATUS_SUCCESS && disp == REG_CREATED_NEW_KEY && h_soft != 0,
        "gate1 create SOFTWARE",
        &mut failures,
    );
    let (s, h1, disp) = t_create("\\Registry\\Machine\\SOFTWARE\\RegTest");
    check(
        s == STATUS_SUCCESS && disp == REG_CREATED_NEW_KEY && h1 != 0,
        "gate1 create RegTest (new)",
        &mut failures,
    );

    // Gate 2 — open the same key by name (different case) through a
    // second handle; both handles refer to the same object.
    let (s, h2) = t_open("\\registry\\machine\\software\\regtest");
    check(s == STATUS_SUCCESS && h2 != 0 && h2 != h1, "gate2 open by name", &mut failures);
    let same = {
        let mgr = manager().lock().unwrap();
        match (
            mgr.reference_by_handle(h1),
            mgr.reference_by_handle(h2),
        ) {
            (Some(o1), Some(o2)) => Arc::ptr_eq(&o1, &o2),
            _ => false,
        }
    };
    check(same, "gate2 both handles same object", &mut failures);

    // Gate 3 — create again: opens existing, disposition tells so.
    let (s, h3, disp) = t_create("\\Registry\\Machine\\SOFTWARE\\RegTest");
    check(
        s == STATUS_SUCCESS && disp == REG_OPENED_EXISTING_KEY && h3 != 0,
        "gate3 create existing opens",
        &mut failures,
    );

    // Gate 4 — set three values of different types.
    let greeting = utf16("Hello from registry!");
    let greeting_bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(greeting.as_ptr() as *const u8, greeting.len() * 2)
    };
    check(
        t_set(h1, "Greeting", REG_SZ, greeting_bytes) == STATUS_SUCCESS,
        "gate4 set REG_SZ Greeting",
        &mut failures,
    );
    check(
        t_set(h1, "Answer", REG_DWORD, &42u32.to_le_bytes()) == STATUS_SUCCESS,
        "gate4 set REG_DWORD Answer",
        &mut failures,
    );
    check(
        t_set(h1, "Blob", REG_BINARY, &[1, 2, 3, 4]) == STATUS_SUCCESS,
        "gate4 set REG_BINARY Blob",
        &mut failures,
    );

    // Gate 5 — query the values back through the second handle.
    let (s, ty, data) = t_query_partial(h2, "Greeting");
    check(
        s == STATUS_SUCCESS && ty == REG_SZ && data == greeting_bytes,
        "gate5 query REG_SZ Greeting",
        &mut failures,
    );
    let (s, ty, data) = t_query_partial(h2, "Answer");
    check(
        s == STATUS_SUCCESS && ty == REG_DWORD && data == 42u32.to_le_bytes(),
        "gate5 query REG_DWORD Answer",
        &mut failures,
    );
    let (s, ty, data) = t_query_partial(h2, "answer"); // case-insensitive
    check(
        s == STATUS_SUCCESS && ty == REG_DWORD && data == 42u32.to_le_bytes(),
        "gate5 query case-insensitive",
        &mut failures,
    );
    let (s, _, _) = t_query_partial(h2, "Missing");
    check(
        s == STATUS_OBJECT_NAME_NOT_FOUND,
        "gate5 query missing value not found",
        &mut failures,
    );
    // Too-small buffer: BUFFER_OVERFLOW with the required length.
    {
        let mut name16 = utf16("Greeting");
        let nchars = name16.len() - 1;
        let mut u = us(&mut name16, nchars);
        let mut out = [0u8; 4];
        let mut result_len: u32 = 0;
        let s = call(
            NT_QUERY_VALUE_KEY,
            h2,
            &mut u as *mut UnicodeString as u64,
            KEY_VALUE_PARTIAL_INFORMATION as u64,
            out.as_mut_ptr() as u64,
            &[out.len() as u64, &mut result_len as *mut u32 as u64],
        );
        check(
            s == STATUS_BUFFER_OVERFLOW && result_len == 12 + greeting_bytes.len() as u32,
            "gate5 query small buffer overflow",
            &mut failures,
        );
    }

    // Gate 6 — enumerate values (Basic): all three names, then no more.
    let mut value_names: Vec<String> = Vec::new();
    for i in 0..4u64 {
        let mut out = [0u8; 256];
        let mut result_len: u32 = 0;
        let s = call(
            NT_ENUMERATE_VALUE_KEY,
            h1,
            i,
            KEY_VALUE_BASIC_INFORMATION as u64,
            out.as_mut_ptr() as u64,
            &[out.len() as u64, &mut result_len as *mut u32 as u64],
        );
        if i < 3 {
            if s == STATUS_SUCCESS {
                let name_len = read_u32(&out, 8) as usize;
                value_names.push(read_utf16(&out, 12, name_len));
            } else {
                check(false, "gate6 enumerate value success", &mut failures);
            }
        } else {
            check(
                s == STATUS_NO_MORE_ENTRIES,
                "gate6 enumerate value no more entries",
                &mut failures,
            );
        }
    }
    value_names.sort();
    check(
        value_names == vec!["Answer".to_string(), "Blob".to_string(), "Greeting".to_string()],
        "gate6 enumerate all three values",
        &mut failures,
    );

    // Gate 7 — subkey: create Child, enumerate subkeys of RegTest.
    let (s, h_child, _) = t_create("\\Registry\\Machine\\SOFTWARE\\RegTest\\Child");
    check(s == STATUS_SUCCESS && h_child != 0, "gate7 create subkey Child", &mut failures);
    {
        let mut out = [0u8; 256];
        let mut result_len: u32 = 0;
        let s = call(
            NT_ENUMERATE_KEY,
            h1,
            0,
            KEY_BASIC_INFORMATION as u64,
            out.as_mut_ptr() as u64,
            &[out.len() as u64, &mut result_len as *mut u32 as u64],
        );
        let name_ok = if s == STATUS_SUCCESS {
            let name_len = read_u32(&out, 12) as usize;
            read_utf16(&out, 16, name_len) == "Child"
        } else {
            false
        };
        check(name_ok, "gate7 enumerate subkey Child", &mut failures);
        let mut out = [0u8; 256];
        let mut result_len: u32 = 0;
        let s = call(
            NT_ENUMERATE_KEY,
            h1,
            1,
            KEY_BASIC_INFORMATION as u64,
            out.as_mut_ptr() as u64,
            &[out.len() as u64, &mut result_len as *mut u32 as u64],
        );
        check(
            s == STATUS_NO_MORE_ENTRIES,
            "gate7 enumerate subkey no more entries",
            &mut failures,
        );
    }

    // Gate 8 — NtQueryKey: Basic name, Full counts.
    {
        let mut out = [0u8; 256];
        let mut result_len: u32 = 0;
        let s = call(
            NT_QUERY_KEY,
            h1,
            KEY_BASIC_INFORMATION as u64,
            out.as_mut_ptr() as u64,
            out.len() as u64,
            &[&mut result_len as *mut u32 as u64],
        );
        let name_ok = if s == STATUS_SUCCESS {
            let name_len = read_u32(&out, 12) as usize;
            read_utf16(&out, 16, name_len) == "RegTest"
        } else {
            false
        };
        check(name_ok, "gate8 query key basic name", &mut failures);
        let mut out = [0u8; 256];
        let mut result_len: u32 = 0;
        let s = call(
            NT_QUERY_KEY,
            h1,
            KEY_FULL_INFORMATION as u64,
            out.as_mut_ptr() as u64,
            out.len() as u64,
            &[&mut result_len as *mut u32 as u64],
        );
        let counts_ok = s == STATUS_SUCCESS
            && read_u32(&out, 20) == 1 // SubKeys
            && read_u32(&out, 32) == 3 // Values
            && read_u32(&out, 36) == 8 // MaxValueNameLen ("Greeting")
            && read_u32(&out, 40) == greeting_bytes.len() as u32; // MaxValueLen
        check(counts_ok, "gate8 query key full counts", &mut failures);
    }

    // Gate 9 — error paths: missing key, missing parent.
    let (s, _) = t_open("\\Registry\\Machine\\SOFTWARE\\NoSuchKey");
    check(
        s == STATUS_OBJECT_NAME_NOT_FOUND,
        "gate9 open missing key not found",
        &mut failures,
    );
    let (s, _, _) = t_create("\\Registry\\Machine\\SOFTWARE\\NoSuchParent\\Key");
    check(
        s == STATUS_OBJECT_NAME_NOT_FOUND,
        "gate9 create under missing parent not found",
        &mut failures,
    );

    // Gate 10 — predefined roots are permanent: close and reopen.
    let (s, h_m) = t_open("\\Registry\\Machine");
    check(s == STATUS_SUCCESS && h_m != 0, "gate10 open Machine", &mut failures);
    check(t_close(h_m) == STATUS_SUCCESS, "gate10 close Machine", &mut failures);
    let (s, h_m2) = t_open("\\Registry\\Machine");
    check(
        s == STATUS_SUCCESS && h_m2 != 0,
        "gate10 Machine still there after close",
        &mut failures,
    );
    check(t_close(h_m2) == STATUS_SUCCESS, "gate10 close Machine again", &mut failures);

    // Gate 11 — direct API cross-check on \Registry\User.
    {
        let (s, h, disp) = create_key("\\Registry\\User\\RegApiTest");
        check(
            s == STATUS_SUCCESS && disp == REG_CREATED_NEW_KEY && h.is_some(),
            "gate11 direct api create",
            &mut failures,
        );
        let h = h.unwrap();
        check(
            set_value(h, "Direct", REG_DWORD, &7u32.to_le_bytes()) == STATUS_SUCCESS,
            "gate11 direct api set",
            &mut failures,
        );
        match query_value(h, "Direct") {
            Ok((ty, data)) => check(
                ty == REG_DWORD && data == 7u32.to_le_bytes(),
                "gate11 direct api query",
                &mut failures,
            ),
            Err(_) => check(false, "gate11 direct api query", &mut failures),
        }
        check(
            delete_value(h, "Direct") == STATUS_SUCCESS,
            "gate11 direct api delete value",
            &mut failures,
        );
        check(
            matches!(query_value(h, "Direct"), Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND),
            "gate11 direct api value gone",
            &mut failures,
        );
        check(t_close(h) == STATUS_SUCCESS, "gate11 direct api close", &mut failures);
        let (s, _) = t_open("\\Registry\\User\\RegApiTest");
        check(
            s == STATUS_OBJECT_NAME_NOT_FOUND,
            "gate11 direct api key gone after close",
            &mut failures,
        );
    }

    // Gate 12 (the gate) — close every RegTest handle; the key must be gone.
    check(t_close(h1) == STATUS_SUCCESS, "gate12 close h1", &mut failures);
    check(t_close(h2) == STATUS_SUCCESS, "gate12 close h2", &mut failures);
    check(t_close(h3) == STATUS_SUCCESS, "gate12 close h3", &mut failures);
    check(t_close(h_child) == STATUS_SUCCESS, "gate12 close child", &mut failures);
    check(t_close(h_soft) == STATUS_SUCCESS, "gate12 close SOFTWARE", &mut failures);
    let (s, _) = t_open("\\Registry\\Machine\\SOFTWARE\\RegTest");
    check(
        s == STATUS_OBJECT_NAME_NOT_FOUND,
        "gate12 key gone after last close",
        &mut failures,
    );
    let (s, _) = t_open("\\Registry\\Machine\\SOFTWARE\\RegTest\\Child");
    check(
        s == STATUS_OBJECT_NAME_NOT_FOUND,
        "gate12 subkey gone after last close",
        &mut failures,
    );

    // Gate 13 — hive read-through through the real SUD dispatcher.
    // Mounts the genuine Windows hives (env NANOKRNL_HIVE_DIR, else the
    // extracted image in this workspace) and proves a real key/value
    // answers through NtOpenKey / NtQueryValueKey / NtEnumerateKey.
    // Skipped (not failed) when no hive dir exists.
    {
        use orakernel::reg_hive;
        match reg_hive::test_hive_dir() {
            None => println!("[reg-test] gate13 SKIPPED (no hive dir)"),
            Some(dir) => {
                let n = reg_hive::load_hives_from_dir(&dir);
                check(n >= 5, "gate13 mount >= 5 hives", &mut failures);
                // Open the real CurrentVersion key via dispatch.
                let cv = "\\Registry\\Machine\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
                let (s, h_cv) = t_open(cv);
                check(s == STATUS_SUCCESS && h_cv != 0, "gate13 open real CurrentVersion", &mut failures);
                if s == STATUS_SUCCESS && h_cv != 0 {
                    // CurrentBuildNumber is REG_SZ "19045" in the genuine hive.
                    let mut name16 = utf16("CurrentBuildNumber");
                    let nchars = name16.len() - 1;
                    let mut u = us(&mut name16, nchars);
                    let mut out = [0u8; 256];
                    let mut result_len: u32 = 0;
                    let s = call(
                        NT_QUERY_VALUE_KEY,
                        h_cv,
                        &mut u as *mut UnicodeString as u64,
                        KEY_VALUE_PARTIAL_INFORMATION as u64,
                        out.as_mut_ptr() as u64,
                        &[out.len() as u64, &mut result_len as *mut u32 as u64],
                    );
                    let build_ok = if s == STATUS_SUCCESS {
                        let ty = read_u32(&out, 4);
                        let data_len = read_u32(&out, 8) as usize;
                        ty == REG_SZ
                            && read_utf16(&out, 12, data_len).trim_end_matches('\0') == "19045"
                    } else {
                        false
                    };
                    check(build_ok, "gate13 query CurrentBuildNumber = 19045", &mut failures);
                    // Enumerate subkeys: the real key has 80+ (AeDebug among them).
                    let mut found_aedebug = false;
                    let mut count = 0u64;
                    for i in 0..200u64 {
                        let mut out = [0u8; 256];
                        let mut result_len: u32 = 0;
                        let s = call(
                            NT_ENUMERATE_KEY,
                            h_cv,
                            i,
                            KEY_BASIC_INFORMATION as u64,
                            out.as_mut_ptr() as u64,
                            &[out.len() as u64, &mut result_len as *mut u32 as u64],
                        );
                        if s != STATUS_SUCCESS {
                            break;
                        }
                        count += 1;
                        let name_len = read_u32(&out, 12) as usize;
                        if read_utf16(&out, 16, name_len).eq_ignore_ascii_case("AeDebug") {
                            found_aedebug = true;
                        }
                    }
                    check(count >= 50, "gate13 enumerate >= 50 subkeys", &mut failures);
                    check(found_aedebug, "gate13 enumerate finds AeDebug", &mut failures);
                    // Overlay write through dispatch: set a value on the
                    // real key, read it back, close, reopen, still there.
                    let (s, ty, _) = t_query_partial(h_cv, "CurrentBuildNumber");
                    check(
                        s == STATUS_SUCCESS && ty == REG_SZ,
                        "gate13 base value readable before overlay",
                        &mut failures,
                    );
                    let ov = utf16("4242");
                    let ov_bytes: &[u8] = unsafe {
                        std::slice::from_raw_parts(ov.as_ptr() as *const u8, ov.len() * 2)
                    };
                    check(
                        t_set(h_cv, "RegTestOverlay", REG_SZ, ov_bytes) == STATUS_SUCCESS,
                        "gate13 overlay set on real key",
                        &mut failures,
                    );
                    let (s, ty, data) = t_query_partial(h_cv, "RegTestOverlay");
                    check(
                        s == STATUS_SUCCESS
                            && ty == REG_SZ
                            && data == ov_bytes,
                        "gate13 overlay value reads back",
                        &mut failures,
                    );
                    check(t_close(h_cv) == STATUS_SUCCESS, "gate13 close real key", &mut failures);
                    let (s, h_cv2) = t_open(cv);
                    check(s == STATUS_SUCCESS && h_cv2 != 0, "gate13 reopen real key", &mut failures);
                    if s == STATUS_SUCCESS && h_cv2 != 0 {
                        let (s, ty, data) = t_query_partial(h_cv2, "RegTestOverlay");
                        check(
                            s == STATUS_SUCCESS && ty == REG_SZ && data == ov_bytes,
                            "gate13 overlay survives reopen",
                            &mut failures,
                        );
                        check(t_close(h_cv2) == STATUS_SUCCESS, "gate13 close real key again", &mut failures);
                    }
                }
            }
        }
    }

    if failures == 0 {
        println!("[reg-test] RESULT: PASS");
    } else {
        println!("[reg-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
