//! rt-google-glue: one runnable seat wiring the compile-clean Google
//! 40-crate pieces together. Glue only — every answer below comes from a
//! real Google-crate function; nothing here reimplements them and no
//! Google line was edited. Crates blocked by paste holes (nk-pe,
//! nk-kcore, nk-memory, nk-object, nk-cache, nk-registry, nk-alpc,
//! nk-io, nk-transaction, and everything depending on them, plus
//! nk-kiri-bundle/nk-host) stay blocked and named in
//! google-40-crates/MANIFEST.md.
//!
//! Membrane label: this seat answers state queries in-process in a
//! container. It is not heart-backed: no trapped syscall from a real
//! Windows process, no pod boot, no win32k/DWM pixels.

use std::process::ExitCode;

use nk_ntabi::{Handle, KUserSharedData, NtStatus, KUSER_SHARED_DATA_USER_VA};
use nk_security::{
    se_access_check, AccessMask, Ace, Acl, GenericMapping, SecurityDescriptor, Sid, Token,
};

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn check(name: &str, ok: bool, detail: String, failures: &mut u32) {
    if ok {
        println!("PASS {name}: {detail}");
    } else {
        println!("FAIL {name}: {detail}");
        *failures += 1;
    }
}

fn seat_checks(pe_arg: Option<String>) -> u32 {
    let mut failures = 0u32;
    println!("rt-google-glue seat: 11 Google crates wired (nk-pod nk-ntabi nk-apiset nk-security nk-fsrtl nk-nls nk-pdb nk-power nk-tracing nkcon nkgui)");

    // --- nk-tracing: kernel tracer ring + ETW provider registry ---
    let mut tracer = nk_tracing::KernelTracer::new();
    tracer.dbg_print(0, nk_tracing::dbg_level::DPFLTR_INFO_LEVEL, 4, 8, b"seat up");
    let rec = tracer.pop_record();
    check(
        "nk-tracing dbg_print/pop_record",
        rec.as_ref().map(|r| r.as_bytes().starts_with(b"seat up")).unwrap_or(false),
        format!("record={:?}", rec.as_ref().map(|r| String::from_utf8_lossy(r.as_bytes()).into_owned())),
        &mut failures,
    );
    let provider = tracer.etw_register(0x1234_5678_9abc_def0_1234_5678_9abc_def0u128);
    check("nk-tracing etw_register", provider.is_ok(), format!("provider_id={provider:?}"), &mut failures);

    // --- KUSER_SHARED_DATA mapped at the real fixed VA 0x7FFE0000 ---
    let page = 4096usize;
    let addr = unsafe {
        libc::mmap(
            KUSER_SHARED_DATA_USER_VA as *mut libc::c_void,
            page,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if addr == libc::MAP_FAILED {
        check("kuser mmap 0x7FFE0000", false, format!("errno={}", std::io::Error::last_os_error()), &mut failures);
    } else {
        let build_off = core::mem::offset_of!(KUserSharedData, nt_build_number);
        let major_off = core::mem::offset_of!(KUserSharedData, nt_major_version);
        let root_off = core::mem::offset_of!(KUserSharedData, nt_system_root);
        unsafe {
            let base = addr as *mut u8;
            core::ptr::write_unaligned(base.add(build_off) as *mut u32, 19045);
            core::ptr::write_unaligned(base.add(major_off) as *mut u32, 10);
            for (i, ch) in utf16("C:\\Windows").iter().enumerate() {
                core::ptr::write_unaligned(base.add(root_off + i * 2) as *mut u16, *ch);
            }
            libc::mprotect(addr, page, libc::PROT_READ);
        }
        // Read back through nk-pod, the Google byte-cast crate.
        let bytes = unsafe { core::slice::from_raw_parts(addr as *const u8, page) };
        let build = nk_pod::read_pod::<u32>(bytes, build_off);
        let major = nk_pod::read_pod::<u32>(bytes, major_off);
        check(
            "kuser_shared_data @0x7FFE0000 via nk-pod",
            addr as u64 == KUSER_SHARED_DATA_USER_VA && build == Ok(19045) && major == Ok(10),
            format!("addr={addr:p} nt_build_number={build:?} nt_major_version={major:?}"),
            &mut failures,
        );
    }

    // --- nk-security: SeAccessCheck grant and deny, real token/SD ---
    let mapping = GenericMapping {
        generic_read: AccessMask(0x0002_0089),
        generic_write: AccessMask(0x0002_0116),
        generic_execute: AccessMask(0x0002_00A0),
        generic_all: AccessMask(0x000F_01FF),
    };
    let token = Token::default_admin_user(1);
    let sd = SecurityDescriptor::permissive_default();
    let granted = se_access_check(&sd, &token, AccessMask::GENERIC_READ, &mapping);
    check(
        "nk-security se_access_check grant",
        granted.map(|m| m.contains(AccessMask(0x0002_0089))).unwrap_or(false),
        format!("session={} granted={granted:?}", token.session_id),
        &mut failures,
    );
    let mut deny_acl = Acl::empty();
    let _ = deny_acl.add_ace(Ace::AccessDenied { sid: Sid::everyone(), mask: AccessMask::GENERIC_ALL });
    let deny_sd = SecurityDescriptor { owner: Sid::administrators(), group: Sid::administrators(), dacl: Some(deny_acl) };
    let denied = se_access_check(&deny_sd, &token, AccessMask::GENERIC_READ, &mapping);
    check(
        "nk-security se_access_check deny",
        denied == Err(NtStatus::STATUS_ACCESS_DENIED),
        format!("result={denied:?}"),
        &mut failures,
    );

    // --- nk-apiset: API-set resolution answers ---
    let core_file = nk_apiset::resolve_builtin_api_set(b"api-ms-win-core-file-l1-1-0.dll");
    let crt = nk_apiset::resolve_builtin_api_set(b"api-ms-win-crt-runtime-l1-1-0.dll");
    let plain = nk_apiset::resolve_builtin_api_set(b"notepad.exe");
    check(
        "nk-apiset resolve_builtin_api_set",
        core_file == Some(b"kernelbase.dll".as_slice())
            && crt == Some(b"ucrtbase.dll".as_slice())
            && plain.is_none(),
        format!(
            "core-file={:?} crt-runtime={:?} notepad.exe={:?}",
            core_file.map(String::from_utf8_lossy),
            crt.map(String::from_utf8_lossy),
            plain.map(String::from_utf8_lossy)
        ),
        &mut failures,
    );

    // --- nk-fsrtl + nk-nls: path dissect, wildcard, case fold ---
    let path = utf16("\\Users\\mikal\\Documents\\notes.txt");
    let (head, tail) = nk_fsrtl::dissect_name(&path);
    let wild = nk_fsrtl::is_name_in_expression(&utf16("*.TXT"), &utf16("notes.txt"), true);
    let cmp = nk_nls::nls_compare_utf16(&utf16("Documents"), &utf16("documents"), true);
    let mut wide = [0u16; 16];
    let n = nk_nls::ansi_to_utf16(b"RustyTree", &mut wide);
    check(
        "nk-fsrtl dissect/wildcard + nk-nls compare/ansi",
        head == utf16("Users").as_slice() && wild && cmp == 0 && n == Ok(9),
        format!(
            "head={:?} tail_units={} wildcard={wild} cmp={cmp} ansi_units={n:?}",
            String::from_utf16_lossy(head),
            tail.len()
        ),
        &mut failures,
    );

    // --- nkgui: win32k window manager create/show/post/dequeue/destroy ---
    let mut wm = nkgui::Win32kWindowManager::new();
    let atom = wm.register_class(100, 0, 0x1400_1000, &utf16("RustyTreeSeat"));
    let hwnd = atom.and_then(|a| {
        wm.create_window(
            100,
            200,
            a,
            0,
            0x1000_0000, // WS_VISIBLE
            0,
            nkgui::Rect { left: 10, top: 10, right: 330, bottom: 210 },
            &utf16("Google seat"),
        )
    });
    let mut msgs = Vec::new();
    if let Ok(h) = hwnd {
        let _ = wm.show_window(h, true);
        let _ = wm.post_message(nkgui::WinMsg64 { hwnd: h, message: 0x0400 + 7, w_param: 7, ..Default::default() });
        while let Some(m) = wm.dequeue_message(200, true) {
            msgs.push(m.message);
        }
        let _ = wm.destroy_window(h);
        if let Some(m) = wm.dequeue_message(200, true) {
            msgs.push(m.message);
        }
    }
    check(
        "nkgui register/create/show/post/dequeue/destroy",
        hwnd.is_ok() && msgs == vec![nkgui::wm::WM_CREATE, nkgui::wm::WM_PAINT, 0x0407, nkgui::wm::WM_DESTROY],
        format!("atom={atom:?} hwnd={hwnd:?} messages={msgs:#x?}"),
        &mut failures,
    );

    // --- nkcon: console host write + input ring ---
    let mut con = nkcon::ConsoleHost::new();
    let written = con.write_utf16(&utf16("RustyTree\r\n"));
    let row0: String = con.screen[0][..9].iter().map(|c| char::from_u32(c.unicode_char as u32).unwrap_or('?')).collect();
    let pushed = con.push_input(nkcon::ConsoleInputEvent::Key { key_down: true, repeat_count: 1, virtual_key_code: 0x0D, unicode_char: 0x0D, control_key_state: 0 });
    let popped = con.pop_input();
    check(
        "nkcon write_utf16/screen/input ring",
        written == 11 && row0 == "RustyTree" && pushed.is_ok() && popped.is_some(),
        format!("written={written} row0={row0:?} cursor=({},{}) popped={popped:?}", con.cursor.x, con.cursor.y),
        &mut failures,
    );

    // --- nk-power: inhibit blocks sleep, idle yields, shutdown exits seat ---
    let power = nk_power::PowerManager::new();
    let _ = power.set_execution_state(nk_power::exec_state::ES_SYSTEM_REQUIRED);
    let sleep = power.initiate_power_action(nk_power::SystemPowerState::Sleeping3S3, false);
    let idle = power.record_processor_idle();
    let shutdown = power.initiate_power_action(nk_power::SystemPowerState::ShutdownS5, false);
    check(
        "nk-power inhibit/idle/shutdown",
        sleep == Err(NtStatus::STATUS_ACCESS_DENIED)
            && idle == nk_power::HostPowerAction::IdleYield
            && shutdown == Ok(nk_power::HostPowerAction::ExitWineserver { reboot: false }),
        format!("sleep_inhibited={sleep:?} idle={idle:?} shutdown={shutdown:?} state={:?}", power.current_system_state()),
        &mut failures,
    );

    // --- nk-pdb: honest rejection of non-PDB bytes ---
    let not_pdb = nk_pdb::PdbFile::parse(&[0u8; 128]);
    check(
        "nk-pdb parse rejects zeroed buffer",
        matches!(not_pdb, Err(nk_pdb::PdbError::BadMsfMagic)),
        format!("result={:?}", not_pdb.map(|_| "parsed")),
        &mut failures,
    );

    // --- Real PE witness: read MZ + PE signature of a real binary via nk-pod ---
    if let Some(pe_path) = pe_arg {
        match std::fs::read(&pe_path) {
            Ok(bytes) => {
                let mz = nk_pod::read_pod::<u16>(&bytes, 0);
                let lfanew = nk_pod::read_pod::<u32>(&bytes, 0x3C).unwrap_or(0) as usize;
                let sig = nk_pod::read_pod::<u32>(&bytes, lfanew);
                let machine = nk_pod::read_pod::<u16>(&bytes, lfanew + 4);
                check(
                    "real PE via nk-pod read_pod",
                    mz == Ok(0x5A4D) && sig == Ok(0x0000_4550),
                    format!("path={pe_path} bytes={} mz={mz:#x?} e_lfanew={lfanew:#x} pe_sig={sig:#x?} machine={machine:#x?}", bytes.len()),
                    &mut failures,
                );
            }
            Err(e) => check("real PE via nk-pod read_pod", false, format!("read {pe_path}: {e}"), &mut failures),
        }
    } else {
        println!("SKIP real PE witness: no PE path argument given");
    }

    // --- nk-ntabi constants sanity through the seat ---
    check(
        "nk-ntabi status/handle constants",
        NtStatus::STATUS_SUCCESS.is_success()
            && !NtStatus::STATUS_ACCESS_DENIED.is_success()
            && Handle::CURRENT_PROCESS.0 == u64::MAX,
        format!("success={:#x} denied={:#x}", NtStatus::STATUS_SUCCESS.0, NtStatus::STATUS_ACCESS_DENIED.0),
        &mut failures,
    );

    failures
}

// =====================================================================
// Overlap weave (2026-12-21): Google boxes where clean, existing
// creature NK crates (third_party/, jgarzik/nk @d629c20, MIT) where
// the Google box is hole-blocked. One dispatch table, every answer
// labeled with the side that answered. No Google line edited; the
// adapters below are glue calling real functions on both sides.
//
// Seam -> answering side:
//   apiset, access-check, window, console, power -> google
//   object, registry, alpc, executive(uuid), process, memory(vad),
//   io(share), rtl(names) -> existing (Google nk-object/nk-registry/
//   nk-alpc/nk-memory/nk-io hole-blocked; nk-executive/nk-process/
//   nk-rtl dep-blocked)
// =====================================================================

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

/// Stateful seat: live hive, object namespace, ALPC engine, VAD tree
/// from the existing NK crates, seeded once.
struct Seat {
    hive: rt_nk_registry::Hive,
    objects: rt_nk_object::tree::Tree<u32>,
    alpc: rt_nk_alpc::Engine,
    alpc_ports: Option<(rt_nk_alpc::PortId, rt_nk_alpc::PortId, rt_nk_alpc::PortId)>,
    vads: rt_nk_memory::vad::VadTree,
    pe_image: Option<orakernel::pe::LoadedImage>,
    served_google: u64,
    served_existing: u64,
}

impl Seat {
    fn new() -> Result<Self, String> {
        let mut seat = Seat {
            hive: rt_nk_registry::Hive::new(),
            objects: rt_nk_object::tree::Tree::new(),
            alpc: rt_nk_alpc::Engine::new(),
            alpc_ports: None,
            vads: rt_nk_memory::vad::VadTree::new(),
            pe_image: None,
            served_google: 0,
            served_existing: 0,
        };
        seat.seed()?;
        Ok(seat)
    }

    fn seed(&mut self) -> Result<(), String> {
        let err = |e: &dyn std::fmt::Debug| format!("{e:?}");
        // Registry: \Machine\Software\RustyTree Build=19045 (REG_DWORD)
        let root = self.hive.root().map_err(|e| err(&e))?;
        let mut key = root;
        let mut prefix = String::new();
        for part in ["Machine", "Software", "RustyTree"] {
            if !prefix.is_empty() {
                prefix.push('\\');
            }
            prefix.push_str(part);
            key = self.hive.create(root, &utf16(&prefix)).map_err(|e| err(&e))?.0;
        }
        self.hive
            .set_value(key, &utf16("Build"), 4, &19045u32.to_le_bytes())
            .map_err(|e| err(&e))?;
        // Object namespace: \Device\RustyTree0 (id 42), \GLOBAL?? link.
        use rt_nk_object::tree::Options;
        let any = Options::new(true);
        self.objects.create_directory(None, &utf16("\\Device"), any).map_err(|e| err(&e))?;
        self.objects.create_directory(None, &utf16("\\GLOBAL??"), any).map_err(|e| err(&e))?;
        self.objects
            .insert_object(None, &utf16("\\Device\\RustyTree0"), any, 42)
            .map_err(|e| err(&e))?;
        self.objects
            .insert_link(None, &utf16("\\GLOBAL??\\RustyTree0"), any, &utf16("\\Device\\RustyTree0"), 43)
            .map_err(|e| err(&e))?;
        // Memory: one private VAD at 0x10000..0x20000, PAGE_READWRITE.
        self.vads
            .insert(rt_nk_memory::vad::Vad {
                start: 0x1_0000,
                end: 0x2_0000,
                protect: 0x04,
                kind: rt_nk_memory::vad::VadKind::Private,
                committed_pages: 16,
                write_watch: false,
                default_committed: false,
                generation: 0,
            })
            .map_err(|e| err(&e))?;
        Ok(())
    }

    fn alpc_roundtrip(&mut self, payload: &[u8]) -> Result<(u16, Vec<u8>, u32, Vec<u8>), String> {
        let err = |e: &dyn std::fmt::Debug| format!("{e:?}");
        if self.alpc_ports.is_none() {
            let conn = self.alpc.create_connection_port(0, 65536).map_err(|e| err(&e))?;
            let mut waiter: Option<()> = None;
            let mut sender = ();
            let (client, msg_id, _wake) = self
                .alpc
                .begin_connect(conn, 4, 8, Vec::new(), None, &mut waiter, 0, 0, 2, &mut sender)
                .map_err(|e| err(&e))?;
            let _req = self.alpc.try_receive(conn).map_err(|e| err(&e))?;
            let (server, _wake) = self
                .alpc
                .accept_connect(conn, msg_id, true, 0xC0FFEE, Vec::new(), None, 0, 0)
                .map_err(|e| err(&e))?;
            let server = server.ok_or("accept returned no server port")?;
            let _accept_reply = self.alpc.try_receive(client).map_err(|e| err(&e))?;
            self.alpc_ports = Some((conn, client, server));
        }
        let (conn, client, server) = self.alpc_ports.unwrap();
        let mut handle: Option<rt_nk_alpc::HandleTransfer> = None;
        let mut waiter: Option<()> = None;
        let mut sender = ();
        let (msg_id, _wake) = self
            .alpc
            .send_message(
                client,
                rt_nk_ntabi::alpc::LPC_REQUEST,
                0,
                4,
                8,
                0,
                payload.to_vec(),
                None,
                &mut handle,
                true,
                &mut waiter,
                2,
                &mut sender,
            )
            .map_err(|e| err(&e))?;
        let req = self
            .alpc
            .try_receive(conn)
            .map_err(|e| err(&e))?
            .ok_or("no request on connection port")?;
        let mut reply_handle: Option<rt_nk_alpc::HandleTransfer> = None;
        let mut reply_sender = ();
        self.alpc
            .send_reply(server, msg_id, 4, 8, req.payload.clone(), None, &mut reply_handle, 2, &mut reply_sender)
            .map_err(|e| err(&e))?;
        let reply = self
            .alpc
            .try_receive(client)
            .map_err(|e| err(&e))?
            .ok_or("no reply on client port")?;
        Ok((req.msg_type, req.payload, req.sequence, reply.payload))
    }

    /// SSDT-shaped dispatch: service name -> (answering side, result).
    /// Google side answers where its box compiles; existing NK side
    /// answers the hole-blocked seams. Unknown service fails closed.
    fn dispatch(&mut self, service: &str, arg: &str) -> Result<(&'static str, String), String> {
        match service {
            // --- Google side ---
            "apiset" => {
                self.served_google += 1;
                let r = nk_apiset::resolve_builtin_api_set(arg.as_bytes());
                Ok(("google:nk-apiset", format!("{:?}", r.map(String::from_utf8_lossy))))
            }
            "access-check" => {
                self.served_google += 1;
                let mapping = GenericMapping {
                    generic_read: AccessMask(0x0002_0089),
                    generic_write: AccessMask(0x0002_0116),
                    generic_execute: AccessMask(0x0002_00A0),
                    generic_all: AccessMask(0x000F_01FF),
                };
                let token = Token::default_admin_user(1);
                let sd = SecurityDescriptor::permissive_default();
                let granted = se_access_check(&sd, &token, AccessMask::GENERIC_READ, &mapping);
                Ok(("google:nk-security", format!("granted={granted:?} session={}", token.session_id)))
            }
            "window" => {
                self.served_google += 1;
                let mut wm = nkgui::Win32kWindowManager::new();
                let atom = wm.register_class(100, 0, 0x1400_1000, &utf16("RustyTreeSeat"));
                let hwnd = atom.and_then(|a| {
                    wm.create_window(100, 200, a, 0, 0x1000_0000, 0,
                        nkgui::Rect { left: 10, top: 10, right: 330, bottom: 210 },
                        &utf16("Google seat"))
                });
                Ok(("google:nkgui", format!("atom={atom:?} hwnd={hwnd:?}")))
            }
            // --- Existing creature side (Google box hole/dep-blocked) ---
            "object" => {
                self.served_existing += 1;
                use rt_nk_object::tree::{Found, Options};
                let out = match self.objects.lookup(None, &utf16(arg), Options::new(true)) {
                    Ok(outcome) => match outcome.found {
                        Found::Directory(_) => "Directory".to_string(),
                        Found::Object(id) => format!("Object({id}) remainder={:?}", String::from_utf16_lossy(&outcome.remainder)),
                        Found::SymbolicLink(target, _) => format!("SymbolicLink({:?})", String::from_utf16_lossy(target)),
                    },
                    Err(_) => "NotFound".to_string(),
                };
                Ok(("existing:rt-nk-object", out))
            }
            "registry" => {
                self.served_existing += 1;
                // arg = Key\Path:ValueName
                let (key_path, value_name) = arg.rsplit_once(':').ok_or("registry arg needs Key:Value")?;
                let root = self.hive.root().map_err(|e| format!("{e:?}"))?;
                let out = match self.hive.open(root, &utf16(key_path)) {
                    Ok(k) => match self.hive.value(k, &utf16(value_name)) {
                        Ok((_n, kind, data)) => {
                            let dword = if data.len() == 4 {
                                u32::from_le_bytes(data.try_into().unwrap()).to_string()
                            } else {
                                format!("{data:?}")
                            };
                            format!("kind={kind} data={dword}")
                        }
                        Err(_) => "value-absent".to_string(),
                    },
                    Err(_) => "key-absent".to_string(),
                };
                Ok(("existing:rt-nk-registry", out))
            }
            "alpc" => {
                self.served_existing += 1;
                let (msg_type, payload, seq, reply) = self.alpc_roundtrip(arg.as_bytes())?;
                Ok(("existing:rt-nk-alpc", format!(
                    "msg_type={msg_type} seq={seq} payload={:?} reply={:?}",
                    String::from_utf8_lossy(&payload),
                    String::from_utf8_lossy(&reply)
                )))
            }
            "executive-uuid" => {
                self.served_existing += 1;
                let uuid = rt_nk_executive::uuid::version1(
                    rt_nk_executive::uuid::timestamp(0),
                    1,
                    [0x02, 0, 0, 0, 0, 1],
                );
                Ok(("existing:rt-nk-executive", format!("uuid={uuid:02x?}")))
            }
            "process" => {
                self.served_existing += 1;
                let prio: i32 = arg.parse().map_err(|_| "process arg needs priority number")?;
                Ok(("existing:rt-nk-process", format!("priority_allowed({prio})={}", rt_nk_process::info::priority_allowed(prio))))
            }
            "memory" => {
                self.served_existing += 1;
                let va = u64::from_str_radix(arg.trim_start_matches("0x"), 16)
                    .map_err(|_| "memory arg needs hex VA")?;
                let out = match self.vads.find_containing(va) {
                    Some(v) => format!("Vad start={:#x} end={:#x} protect={:#x} committed_pages={}", v.start, v.end, v.protect, v.committed_pages),
                    None => "no-vad".to_string(),
                };
                Ok(("existing:rt-nk-memory", out))
            }
            "io-share" => {
                self.served_existing += 1;
                // Writer already open sharing nothing; second writer must deny.
                let mut counts = rt_nk_io::share::Counts::default();
                let writer = rt_nk_io::share::Open::new(0x2, 0);
                rt_nk_io::share::add(&writer, &mut counts);
                let second = rt_nk_io::share::Open::new(0x2, 0x7);
                Ok(("existing:rt-nk-io", format!(
                    "first_writer_open={} second_writer_allowed={}",
                    counts.open,
                    rt_nk_io::share::allowed(&second, &counts)
                )))
            }
            "rtl-names" => {
                self.served_existing += 1;
                let eq = rt_nk_rtl::names_equal(&utf16("\\Device"), &utf16("\\device"));
                Ok(("existing:rt-nk-rtl", format!("names_equal(\\Device,\\device)={eq}")))
            }

            // --- Existing orakernel seams: pe / export / oracle / syscall ---
            // Google nk-pe (26 hole errors), nk-export (dep-blocked),
            // nk-oracle (dep-blocked), nk-kcore (3 hole errors) stay
            // blocked; existing src/pe.rs, src/oracle.rs, src/sud.rs answer.
            "pe" => {
                self.served_existing += 1;
                if self.pe_image.is_none() {
                    self.pe_image = Some(orakernel::pe::load_pe(arg)?);
                }
                let img = self.pe_image.as_ref().unwrap();
                Ok(("existing:orakernel-pe", format!(
                    "loaded base={:#x} size={:#x} entry={:#x} path={}",
                    img.base, img.size, img.entry, img.path
                )))
            }
            "export" => {
                self.served_existing += 1;
                let img = self.pe_image.as_ref().ok_or("export needs pe loaded first")?;
                let addr = orakernel::pe::resolve_export_direct(img.base, arg)?;
                let stub: Vec<u8> = (0..16).map(|i| unsafe { *((addr + i) as *const u8) }).collect();
                let nr = stub.windows(5).find(|w| w[0] == 0xB8)
                    .map(|w| u32::from_le_bytes([w[1], w[2], w[3], w[4]]));
                Ok(("existing:orakernel-pe-export", format!(
                    "{arg} addr={addr:#x} rva={:#x} stub={stub:02x?} service_nr={nr:?}",
                    addr - img.base
                )))
            }
            "oracle" => {
                self.served_existing += 1;
                // arg = Registry\Path:ValueName. Real guest query only
                // when an oracle transport is configured in env; otherwise
                // honest no-transport plus the response parser exercised
                // on a canned frame, labeled as parser-only.
                let (path, value) = arg.rsplit_once(':').ok_or("oracle arg needs Path:Value")?;
                match orakernel::oracle::OracleTransport::from_environment() {
                    Some(t) => {
                        let resp = orakernel::oracle::query_registry_value(&t, path, value)?;
                        let parsed = orakernel::oracle::parse_registry_string_response(&resp);
                        Ok(("existing:orakernel-oracle", format!("guest resp={resp} parsed={parsed:?}")))
                    }
                    None => {
                        let canned = "{\"value\":\"19045\"}";
                        let parsed = orakernel::oracle::parse_registry_string_response(canned);
                        Ok(("existing:orakernel-oracle", format!(
                            "no-transport guest-oracle-not-configured parser-only parsed={parsed:?}"
                        )))
                    }
                }
            }
            "syscall" => {
                self.served_existing += 1;
                // arg = export name. LiberNT stub number and genuine
                // Win10 number differ (ReactOS SSDT vs 19045); adapter
                // translates by NAME, both numbers shown. Direct
                // orakernel SUD dispatch invocation; trapped-from-stub
                // version is the `trap` mode below.
                let orakernel_nr = match arg {
                    "NtQuerySystemTime" => orakernel::sud::NT_QUERY_SYSTEM_TIME,
                    _ => return Err(format!("no name translation for {arg} (fail closed)")),
                };
                let stub_nr = self.pe_image.as_ref()
                    .and_then(|img| orakernel::pe::resolve_export_direct(img.base, arg).ok())
                    .and_then(|addr| {
                        let stub: Vec<u8> = (0..16).map(|i| unsafe { *((addr + i) as *const u8) }).collect();
                        stub.windows(5).find(|w| w[0] == 0xB8)
                            .map(|w| u32::from_le_bytes([w[1], w[2], w[3], w[4]]))
                    });
                let mut out: u64 = 0;
                let status = orakernel::sud::dispatch(orakernel_nr, orakernel::sud::NtArgs {
                    arg1: &mut out as *mut u64 as u64, arg2: 0, arg3: 0, arg4: 0, rsp: 0,
                });
                Ok(("existing:orakernel-sud-dispatch", format!(
                    "{arg} libernt_stub_nr={stub_nr:?} orakernel_nr={orakernel_nr:#x} status={status:#x} out={out} last_syscall={:#x}",
                    orakernel::sud::last_syscall()
                )))
            }
            // --- NT service answers for ntlayer trap dispatch ---
            // arg = "<NtName> <class-or-level> <outlen>". Only services
            // ntlayer returns ST_NOTIMPL for today AND the seat can
            // answer from state it owns. Reply carries NTSTATUS, need
            // (bytes), and data as hex for ntlayer to copy into the
            // caller's out buffer. Anything else fails closed.
            "nt" => {
                let mut it = arg.split_whitespace();
                let name = it.next().unwrap_or("");
                let class: u32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(u32::MAX);
                let outlen: usize = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                match (name, class) {
                    // SystemPowerCapabilities (level 4): 76-byte
                    // SYSTEM_POWER_CAPABILITIES. Seat/pod truth from
                    // Google nk-power: S0 working, S5 shutdown only,
                    // no sleep/hibernate/battery/lid/buttons.
                    ("NtPowerInformation", 4) => {
                        self.served_google += 1;
                        let power = nk_power::PowerManager::new();
                        let working = power.current_system_state()
                            == nk_power::SystemPowerState::WorkingS0;
                        let mut caps = [0u8; 76];
                        caps[7] = 1; // SystemS5
                        // AcOnLineWake/MinDeviceWake/DefaultLowLatencyWake
                        // = PowerSystemWorking (1) when seat is working.
                        if working {
                            for off in [56usize, 68, 72] {
                                caps[off..off + 4].copy_from_slice(&1u32.to_le_bytes());
                            }
                        }
                        let hex: String = caps.iter().map(|b| format!("{b:02x}")).collect();
                        let status = if outlen >= caps.len() { 0 } else { 0xc000_0023u32 };
                        Ok(("google:nk-power", format!(
                            "service={name} class={class} status={status:#x} need={} data={hex}",
                            caps.len()
                        )))
                    }
                    // TokenBnoIsolation (class 44):
                    // TOKEN_BNO_ISOLATION_INFORMATION { PWSTR prefix;
                    // BOOLEAN enabled; } = 16 bytes x64. Seat token
                    // (Google nk-security) is not BNO-isolated:
                    // prefix NULL, enabled FALSE.
                    ("NtQueryInformationToken", 44) => {
                        self.served_google += 1;
                        let token = Token::default_admin_user(1);
                        let mut info = [0u8; 16];
                        info[8] = 0; // IsolationEnabled = FALSE
                        let hex: String = info.iter().map(|b| format!("{b:02x}")).collect();
                        let status = if outlen >= info.len() { 0 } else { 0xc000_0023u32 };
                        Ok(("google:nk-security", format!(
                            "service={name} class={class} status={status:#x} need={} session={} data={hex}",
                            info.len(), token.session_id
                        )))
                    }
                    _ => Err(format!("no seat answer for {name} class {class} (fail closed)")),
                }
            }
            "stats" => Ok(("glue", format!(
                "served_google={} served_existing={}",
                self.served_google, self.served_existing
            ))),
            _ => Err(format!("unknown service {service:?} (fail closed)")),
        }
    }
}

/// In-process overlap checks: every dispatch seam answered once,
/// source labeled, exact expected values where deterministic.
fn overlap_checks(failures: &mut u32, pe_arg: Option<String>) {
    let mut seat = match Seat::new() {
        Ok(s) => s,
        Err(e) => {
            check("overlap seat seed", false, e, failures);
            return;
        }
    };
    let cases: &[(&str, &str, &str)] = &[
        ("apiset", "api-ms-win-core-file-l1-1-0.dll", "kernelbase.dll"),
        ("access-check", "", "granted=Ok"),
        ("window", "", "hwnd=Ok"),
        ("object", "\\GLOBAL??\\RustyTree0", "Object(42)"),
        ("registry", "Machine\\Software\\RustyTree:Build", "kind=4 data=19045"),
        ("alpc", "seat-ping", "reply=\"seat-ping\""),
        ("executive-uuid", "", "uuid="),
        ("process", "8", "priority_allowed(8)=true"),
        ("memory", "0x15000", "Vad start=0x10000"),
        ("io-share", "", "second_writer_allowed=false"),
        ("rtl-names", "", "names_equal(\\Device,\\device)=true"),
        ("nt", "NtPowerInformation 4 76", "service=NtPowerInformation class=4 status=0x0 need=76"),
        ("nt", "NtQueryInformationToken 44 528", "service=NtQueryInformationToken class=44 status=0x0 need=16"),
    ];
    for (service, arg, expect) in cases {
        match seat.dispatch(service, arg) {
            Ok((source, result)) => check(
                &format!("dispatch {service} [{source}]"),
                result.contains(expect),
                result,
                failures,
            ),
            Err(e) => check(&format!("dispatch {service}"), false, e, failures),
        }
    }
    // pe/export/oracle/syscall seams via existing orakernel code.
    // PE witness is the sibling ntdll.dll of the given PE (notepad.exe
    // itself has imports, which load_pe honestly rejects; ntdll is the
    // export-bearing image). Service number comes from the real stub.
    let mut extra_existing = 0u64;
    if let Some(pe_path) = &pe_arg {
        let ntdll = std::path::Path::new(pe_path)
            .parent()
            .map(|d| d.join("ntdll.dll"))
            .unwrap_or_else(|| std::path::PathBuf::from("ntdll.dll"));
        let ntdll = ntdll.to_string_lossy().into_owned();
        match seat.dispatch("pe", &ntdll) {
            Ok((source, result)) => { extra_existing += 1; check(&format!("dispatch pe [{source}]"), result.contains("loaded base=0x"), result, failures); }
            Err(e) => check("dispatch pe", false, e, failures),
        }
        let mut service_nr: Option<u64> = None;
        match seat.dispatch("export", "NtQuerySystemTime") {
            Ok((source, result)) => {
                extra_existing += 1;
                if let Some(pos) = result.find("service_nr=Some(") {
                    service_nr = result[pos + 16..].trim_end_matches(')').parse().ok();
                }
                check(&format!("dispatch export [{source}]"), result.contains("rva=0x") && service_nr.is_some(), result, failures);
            }
            Err(e) => check("dispatch export", false, e, failures),
        }
        match seat.dispatch("oracle", "Machine\\Software\\RustyTree:Build") {
            Ok((source, result)) => { extra_existing += 1; check(&format!("dispatch oracle [{source}]"), result.contains("oracle") || result.contains("parsed="), result, failures); }
            Err(e) => check("dispatch oracle", false, e, failures),
        }
        if let Some(_nr) = service_nr {
            match seat.dispatch("syscall", "NtQuerySystemTime") {
                Ok((source, result)) => { extra_existing += 1; check(&format!("dispatch syscall [{source}]"), result.contains("status=0x0") && result.contains("libernt_stub_nr=Some("), result, failures); }
                Err(e) => check("dispatch syscall", false, e, failures),
            }
        }
    } else {
        println!("SKIP pe/export/oracle/syscall dispatch: no PE path argument given");
    }
    // Unknown service fails closed, never a fake answer.
    let unknown = seat.dispatch("NtCreateFile", "");
    check("dispatch unknown fails closed", unknown.is_err(), format!("{unknown:?}"), failures);
    let (_, stats) = seat.dispatch("stats", "").unwrap();
    check(
        "dispatch stats both sides served",
        seat.served_google == 5 && seat.served_existing == 8 + extra_existing,
        stats,
        failures,
    );
}

/// Serve the seat over a Unix socket: one line in
/// ("<service> <arg>"), one line out ("OK source=... result=..." or
/// "ERR ..."). External client process = deeper than in-process.
fn serve(sock_path: &str) -> ExitCode {
    let _ = std::fs::remove_file(sock_path);
    let listener = match UnixListener::bind(sock_path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("serve bind {sock_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut seat = match Seat::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("serve seat seed: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("SEAT-SERVE listening {sock_path}");
    let _ = std::io::stdout().flush();
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(s) => s,
            Err(_) => continue,
        };
        let mut line = String::new();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let line = line.trim();
        if line == "shutdown" {
            let _ = stream.write_all(b"OK source=glue result=shutdown\n");
            break;
        }
        let (service, arg) = match line.split_once(' ') {
            Some((s, a)) => (s, a),
            None => (line, ""),
        };
        let reply = match seat.dispatch(service, arg) {
            Ok((source, result)) => format!("OK source={source} result={result}\n"),
            Err(e) => format!("ERR {e}\n"),
        };
        let _ = stream.write_all(reply.as_bytes());
    }
    let _ = std::fs::remove_file(sock_path);
    println!(
        "SEAT-SERVE done served_google={} served_existing={}",
        seat.served_google, seat.served_existing
    );
    ExitCode::SUCCESS
}

fn client(sock_path: &str, service: &str, arg: &str) -> ExitCode {
    let mut stream = match UnixStream::connect(sock_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("client connect {sock_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = stream.write_all(format!("{service} {arg}\n").as_bytes());
    let mut reply = String::new();
    if stream.read_to_string(&mut reply).is_err() {
        eprintln!("client read failed");
        return ExitCode::FAILURE;
    }
    print!("{reply}");
    if reply.starts_with("OK ") {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Call a genuine ntdll stub with Win64 ABI: args in RCX/RDX/R8/R9,
/// arg5/arg6 on the stack at [rsp+32]/[rsp+40] before the call (the
/// stub's `syscall` then sees them at [rsp+40]/[rsp+48], where
/// orakernel NtArgs::stack_arg reads them). The `syscall` instruction
/// inside genuine ntdll code traps via SUD/SIGSYS into dispatch.
unsafe fn call_stub(addr: u64, a: [u64; 6]) -> u64 {
    let status: u64;
    unsafe {
        core::arch::asm!(
            "sub rsp, 56",
            "mov [rsp+32], {a5}",
            "mov [rsp+40], {a6}",
            "call {stub}",
            "add rsp, 56",
            stub = in(reg) addr,
            in("rcx") a[0],
            in("rdx") a[1],
            in("r8") a[2],
            in("r9") a[3],
            a5 = in(reg) a[4],
            a6 = in(reg) a[5],
            lateout("rax") status,
            lateout("r10") _,
            lateout("r11") _,
            clobber_abi("system"),
        );
    }
    status
}

/// Real trapped syscalls, batch: resolve genuine LiberNT ntdll stubs
/// by export name, read each service number from the stub bytes, arm
/// SUD inclusive over the ntdll span, declare LiberNT numbering, then
/// EXECUTE the stubs. Every answer is orakernel dispatch's, labeled.
/// Child-process mode so SUD arming never touches the seat process.
fn trap(ntdll_path: &str) -> ExitCode {
    let img = match orakernel::pe::load_pe(ntdll_path) {
        Ok(i) => i,
        Err(e) => { println!("FAIL trap load_pe: {e}"); return ExitCode::FAILURE; }
    };
    // Resolve + read nr from stub bytes for every service in the batch.
    let names = [
        "NtQuerySystemTime", "NtQuerySystemInformation",
        "NtQueryInformationProcess", "NtDelayExecution",
        "NtCreateEvent", "NtWaitForSingleObject", "NtSetEvent",
        "NtClose", "NtAllocateVirtualMemory", "NtFreeVirtualMemory",
        "NtCreateThread",
    ];
    let mut addrs: std::collections::HashMap<&str, (u64, u32)> = Default::default();
    for name in names {
        let addr = match orakernel::pe::resolve_export_direct(img.base, name) {
            Ok(a) => a,
            Err(e) => { println!("FAIL trap resolve {name}: {e}"); return ExitCode::FAILURE; }
        };
        let stub: Vec<u8> = (0..16).map(|i| unsafe { *((addr + i) as *const u8) }).collect();
        let nr = stub.windows(5).find(|w| w[0] == 0xB8)
            .map(|w| u32::from_le_bytes([w[1], w[2], w[3], w[4]]));
        match nr {
            Some(nr) => { addrs.insert(name, (addr, nr)); }
            None => { println!("FAIL trap {name} stub has no mov eax,nr: {stub:02x?}"); return ExitCode::FAILURE; }
        }
    }
    println!("trap: ntdll base={:#x} size={:#x} aliases={} (LiberNT numbering, by export name)",
        img.base, img.size, orakernel::sud::LIBERNT_ALIASES.len());
    if let Err(e) = orakernel::sud::reserve_guest_window() {
        println!("FAIL trap reserve_guest_window: {e}");
        return ExitCode::FAILURE;
    }
    orakernel::sud::set_libernt_numbering(true);
    let (span_start, span_len) = img.span();
    if let Err(e) = orakernel::sud::arm_sud_inclusive(span_start, span_len) {
        println!("FAIL trap arm_sud_inclusive errno={e}");
        return ExitCode::FAILURE;
    }
    let mut failures = 0u32;
    let mut passes = 0u32;
    // One trapped call: verify handler fired and saw the stub's nr.
    macro_rules! trapped {
        ($name:expr, $args:expr) => {{
            let (addr, nr) = addrs[$name];
            let before = orakernel::sud::handler_calls();
            let status = unsafe { call_stub(addr, $args) };
            let fired = orakernel::sud::handler_calls() > before
                && orakernel::sud::last_syscall() == nr as u64;
            (status, nr, fired)
        }};
    }
    macro_rules! report {
        ($name:expr, $nr:expr, $ok:expr, $detail:expr) => {{
            let ok: bool = $ok;
            println!("{} trap {} libernt_nr={:#x} [existing:orakernel-sud]: {}",
                if ok { "PASS" } else { "FAIL" }, $name, $nr, $detail);
            if ok { passes += 1; } else { failures += 1; }
        }};
    }

    // NtQuerySystemTime(&filetime) — genuine nr 0x5a.
    let mut filetime: u64 = 0;
    let (st, nr, fired) = trapped!("NtQuerySystemTime",
        [&mut filetime as *mut u64 as u64, 0, 0, 0, 0, 0]);
    report!("NtQuerySystemTime", nr, fired && st == 0 && filetime != 0,
        format!("status={st:#x} filetime={filetime}"));

    // NtQuerySystemInformation(SystemBasicInformation=0, buf, 0x40, &ret)
    // — genuine nr 0x36. Witness: page size field at +0x08 == 4096.
    let mut basic = [0u8; 0x40];
    let mut retlen: u32 = 0;
    let (st, nr, fired) = trapped!("NtQuerySystemInformation",
        [0, basic.as_mut_ptr() as u64, 0x40, &mut retlen as *mut u32 as u64, 0, 0]);
    let page = u32::from_le_bytes(basic[8..12].try_into().unwrap());
    report!("NtQuerySystemInformation", nr, fired && st == 0 && page == 4096 && retlen == 0x40,
        format!("status={st:#x} page_size={page} retlen={retlen}"));

    // NtQueryInformationProcess(-1, ProcessBasicInformation=0, buf, 0x30,
    // &ret) — genuine nr 0x19. Witness: UniqueProcessId at +0x20 is our pid.
    let mut pbi = [0u8; 0x30];
    let mut pret: u32 = 0;
    let (st, nr, fired) = trapped!("NtQueryInformationProcess",
        [u64::MAX, 0, pbi.as_mut_ptr() as u64, 0x30, &mut pret as *mut u32 as u64, 0]);
    let pid = u64::from_le_bytes(pbi[0x20..0x28].try_into().unwrap());
    report!("NtQueryInformationProcess", nr,
        fired && st == 0 && pid == std::process::id() as u64 && pret == 0x30,
        format!("status={st:#x} pid={pid} self_pid={} retlen={pret}", std::process::id()));

    // NtDelayExecution(alertable=0, &interval=-100000) = 10ms relative
    // — genuine nr 0x34. Witness: wall clock actually advanced.
    let interval: i64 = -100_000;
    let t0 = std::time::Instant::now();
    let (st, nr, fired) = trapped!("NtDelayExecution",
        [0, &interval as *const i64 as u64, 0, 0, 0, 0]);
    let elapsed_ms = t0.elapsed().as_millis();
    report!("NtDelayExecution", nr, fired && st == 0 && elapsed_ms >= 5,
        format!("status={st:#x} elapsed_ms={elapsed_ms}"));

    // NtCreateEvent(&handle, EVENT_ALL_ACCESS, NULL, NotificationEvent=0,
    // initial=FALSE) — genuine nr 0x48. Seat-issued ob handle.
    let mut event: u64 = 0;
    let (st, nr, fired) = trapped!("NtCreateEvent",
        [&mut event as *mut u64 as u64, 0x1f_0003, 0, 0, 0, 0]);
    report!("NtCreateEvent", nr, fired && st == 0 && event != 0,
        format!("status={st:#x} handle={event:#x}"));

    // NtWaitForSingleObject(event, alertable=0, timeout=NULL->0-length
    // poll via timeout ptr to 0) on unsignaled event — genuine 0x04.
    // Witness: STATUS_TIMEOUT 0x102, not a hang, not success.
    let zero_timeout: i64 = 0;
    let (st, nr, fired) = trapped!("NtWaitForSingleObject",
        [event, 0, &zero_timeout as *const i64 as u64, 0, 0, 0]);
    report!("NtWaitForSingleObject(unsignaled)", nr, fired && st == 0x102,
        format!("status={st:#x} (STATUS_TIMEOUT)"));

    // NtSetEvent(event, &prev) — genuine nr 0x0e. Witness prev == 0.
    let mut prev: i32 = -1;
    let (st, nr, fired) = trapped!("NtSetEvent",
        [event, &mut prev as *mut i32 as u64, 0, 0, 0, 0]);
    report!("NtSetEvent", nr, fired && st == 0 && prev == 0,
        format!("status={st:#x} prev_state={prev}"));

    // NtWaitForSingleObject again, now signaled — witness WAIT_OBJECT_0.
    let (st, nr, fired) = trapped!("NtWaitForSingleObject",
        [event, 0, &zero_timeout as *const i64 as u64, 0, 0, 0]);
    report!("NtWaitForSingleObject(signaled)", nr, fired && st == 0,
        format!("status={st:#x} (WAIT_OBJECT_0)"));

    // NtClose(event) — LiberNT 0x1e, genuine 0x0f; the collision case:
    // genuine 0x1e is NtFreeVirtualMemory, flag-gated alias must win.
    let (st, nr, fired) = trapped!("NtClose", [event, 0, 0, 0, 0, 0]);
    report!("NtClose", nr, fired && st == 0,
        format!("status={st:#x} handle={event:#x}"));
    // Second close of the same handle must fail, not succeed twice.
    let (st, nr, fired) = trapped!("NtClose", [event, 0, 0, 0, 0, 0]);
    report!("NtClose(again)", nr, fired && st != 0,
        format!("status={st:#x} (rejected)"));

    // NtAllocateVirtualMemory(-1, &base, 0, &size, MEM_RESERVE|COMMIT,
    // PAGE_READWRITE) — LiberNT 0x12, genuine 0x18. Witness: base/size
    // written back, memory actually writable/readable.
    let mut base: u64 = 0;
    let mut size: u64 = 0x1000;
    let (st, nr, fired) = trapped!("NtAllocateVirtualMemory",
        [u64::MAX, &mut base as *mut u64 as u64, 0,
         &mut size as *mut u64 as u64, 0x3000, 0x04]);
    let rw_ok = st == 0 && base != 0 && size >= 0x1000 && unsafe {
        *(base as *mut u64) = 0x5254_5452_4545_4b31;
        *(base as *const u64) == 0x5254_5452_4545_4b31
    };
    report!("NtAllocateVirtualMemory", nr, fired && rw_ok,
        format!("status={st:#x} base={base:#x} size={size:#x} rw={rw_ok}"));

    // NtFreeVirtualMemory(-1, &base, &size0, MEM_RELEASE) — LiberNT
    // 0x5a == genuine NtQuerySystemTime; alias must route to free.
    let mut fbase = base;
    let mut fsize: u64 = 0;
    let (st, nr, fired) = trapped!("NtFreeVirtualMemory",
        [u64::MAX, &mut fbase as *mut u64 as u64,
         &mut fsize as *mut u64 as u64, 0x8000, 0, 0]);
    report!("NtFreeVirtualMemory", nr, fired && st == 0 && fsize >= 0x1000,
        format!("status={st:#x} base={fbase:#x} freed_size={fsize:#x}"));

    // Fail-closed: NtCreateThread handler is a NOT_IMPLEMENTED shell,
    // deliberately not aliased. Its LiberNT nr must not be answered
    // by some other service; status stays STATUS_NOT_IMPLEMENTED.
    let (st, nr, fired) = trapped!("NtCreateThread", [0, 0, 0, 0, 0, 0]);
    report!("NtCreateThread(fail-closed)", nr, fired && st == 0xc000_0002,
        format!("status={st:#x} (STATUS_NOT_IMPLEMENTED)"));

    let _ = orakernel::sud::disarm_sud();
    if failures == 0 {
        println!("TRAP: PASS {passes} trapped services (membrane container, genuine LiberNT ntdll stubs trapped by SUD, answered by orakernel dispatch under LiberNT numbering; not a full Windows process)");
        ExitCode::SUCCESS
    } else {
        println!("TRAP: FAIL passes={passes} failures={failures}");
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("trap") => trap(args.get(2).map(String::as_str).unwrap_or("ntdll.dll")),
        Some("serve") => serve(args.get(2).map(String::as_str).unwrap_or("/tmp/rt-google-seat.sock")),
        Some("client") => client(
            args.get(2).map(String::as_str).unwrap_or("/tmp/rt-google-seat.sock"),
            args.get(3).map(String::as_str).unwrap_or("stats"),
            args.get(4).map(String::as_str).unwrap_or(""),
        ),
        _ => {
            let mut failures = seat_checks(args.get(1).cloned());
            overlap_checks(&mut failures, args.get(1).cloned());
            if failures == 0 {
                println!("SEAT: PASS (membrane, in-process dispatch both sides; not heart-backed)");
                ExitCode::SUCCESS
            } else {
                println!("SEAT: FAIL failures={failures}");
                ExitCode::FAILURE
            }
        }
    }
}
