mod common;

use common::{build_pe, DllSpec, Spec, LEDGER_JSON, MS_TXT};
use std::collections::BTreeSet;
use std::path::PathBuf;
use uev_probe::{parse_pe_imports, probe_bytes, ImportKind, Ledger, NkState, Verdict};

fn ledger() -> Ledger {
    let mut l = Ledger::from_json(LEDGER_JSON).unwrap();
    l.parse_ms_ntoskrnl(MS_TXT).unwrap();
    l
}

fn uev_like(pe32_plus: bool) -> Vec<u8> {
    build_pe(
        pe32_plus,
        &[
            DllSpec {
                dll: "ntoskrnl.exe",
                delay: false,
                imports: vec![
                    Spec::Name("IoCreateDevice"),       // implemented
                    Spec::Name("CmRegisterCallbackEx"), // unknown, MS export
                    Spec::Ordinal(8),                   // -> IoCreateDevice
                    Spec::Ordinal(1),                   // ordinal-only
                ],
            },
            DllSpec {
                dll: "FLTMGR.SYS",
                delay: false,
                imports: vec![Spec::Name("FltRegisterFilter")], // library
            },
        ],
    )
}

#[test]
fn pe32plus_resolved_unresolved_ordinal() {
    let pe = parse_pe_imports(&uev_like(true)).unwrap();
    assert!(pe.pe32_plus);
    assert_eq!(pe.machine, 0x8664);
    assert_eq!(pe.dlls.len(), 2);
    assert_eq!(pe.total_imports(), 5);
    assert_eq!(
        pe.dlls[0].imports[2],
        ImportKind::Ordinal(8),
        "ordinal import preserved"
    );

    let report = probe_bytes(
        PathBuf::from("uevagentdriver.sys"),
        &uev_like(true),
        &ledger(),
        &BTreeSet::new(),
        false,
    )
    .unwrap();
    // IoCreateDevice + ordinal8 + FltRegisterFilter(library) resolved;
    // CmRegisterCallbackEx + ordinal1 unresolved.
    assert_eq!(report.counts.total, 5);
    assert_eq!(report.counts.resolved, 3);
    assert_eq!(report.counts.unresolved, 2);
    assert_eq!(report.counts.warnings, 1);
    let verdicts: Vec<&Verdict> = report.rows.iter().map(|r| &r.3).collect();
    assert_eq!(verdicts[0], &Verdict::State(NkState::Implemented));
    assert_eq!(verdicts[1], &Verdict::Unknown { ms_export: true });
    assert!(matches!(
        verdicts[2],
        Verdict::OrdinalState { name, state: NkState::Implemented, .. } if name == "IoCreateDevice"
    ));
    assert_eq!(verdicts[3], &Verdict::OrdinalUnnamed { ordinal: 1 });
    assert_eq!(verdicts[4], &Verdict::State(NkState::Library));
    let text = report.to_text(false);
    assert!(text.contains("[MISS] CmRegisterCallbackEx"), "{text}");
    assert!(text.contains("unresolved=2"), "{text}");
}

#[test]
fn pe32_parses_and_resolves() {
    let pe = parse_pe_imports(&uev_like(false)).unwrap();
    assert!(!pe.pe32_plus);
    assert_eq!(pe.machine, 0x14c);
    assert_eq!(pe.total_imports(), 5);
    let report = probe_bytes(
        PathBuf::from("agent.exe"),
        &uev_like(false),
        &ledger(),
        &BTreeSet::new(),
        false,
    )
    .unwrap();
    assert_eq!(report.counts.resolved, 3);
    assert_eq!(report.counts.unresolved, 2);
}

#[test]
fn partial_traps_missing_and_strict() {
    let pe = build_pe(
        true,
        &[DllSpec {
            dll: "ntoskrnl.exe",
            delay: false,
            imports: vec![
                Spec::Name("IoAllocateMdl"),
                Spec::Name("KeTrapExample"),
                Spec::Name("MmMissingExample"),
                Spec::Name("NoSuchRoutineAnywhere"),
            ],
        }],
    );
    let loose = probe_bytes(
        PathBuf::from("x.sys"),
        &pe,
        &ledger(),
        &BTreeSet::new(),
        false,
    )
    .unwrap();
    assert_eq!(loose.counts.resolved, 1, "partial resolves loose");
    assert_eq!(loose.counts.unresolved, 3, "traps+missing+unknown fail");
    assert_eq!(
        loose.rows[3].3,
        Verdict::Unknown { ms_export: false },
        "not an MS export either"
    );
    let strict = probe_bytes(
        PathBuf::from("x.sys"),
        &pe,
        &ledger(),
        &BTreeSet::new(),
        true,
    )
    .unwrap();
    assert_eq!(strict.counts.resolved, 0, "strict: partial unresolved");
    assert_eq!(strict.counts.unresolved, 4);
}

#[test]
fn delay_load_and_allow_module() {
    let pe = build_pe(
        true,
        &[
            DllSpec {
                dll: "kernel32.dll",
                delay: false,
                imports: vec![Spec::Name("CreateFileW")],
            },
            DllSpec {
                dll: "ntoskrnl.exe",
                delay: true,
                imports: vec![Spec::Name("IoCreateDevice")],
            },
        ],
    );
    let parsed = parse_pe_imports(&pe).unwrap();
    assert_eq!(parsed.dlls.len(), 2);
    assert!(parsed.dlls.iter().any(|d| d.delay_load));

    let mut allow = BTreeSet::new();
    allow.insert("kernel32.dll".to_string());
    let report = probe_bytes(PathBuf::from("agent.exe"), &pe, &ledger(), &allow, false).unwrap();
    assert_eq!(report.counts.allowed, 1);
    assert_eq!(report.counts.unresolved, 0);
    assert!(report.to_text(false).contains("(delay-load)"));
    assert!(report.to_json(false).contains("\"unresolved\":0"));
}

#[test]
fn no_imports_is_valid_and_empty() {
    let pe = build_pe(true, &[]);
    let parsed = parse_pe_imports(&pe).unwrap();
    assert_eq!(parsed.total_imports(), 0);
    let report = probe_bytes(PathBuf::from("x"), &pe, &ledger(), &BTreeSet::new(), false).unwrap();
    assert_eq!(report.counts.unresolved, 0);
}

#[test]
fn malformed_pes_fail_closed() {
    let good = uev_like(true);
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("short", vec![0x4d, 0x5a]),
        ("bad MZ", {
            let mut b = good.clone();
            b[0] = 0;
            b
        }),
        ("bad PE sig", {
            let mut b = good.clone();
            b[0x80] = 0;
            b
        }),
        ("e_lfanew past EOF", {
            let mut b = good.clone();
            b[0x3c..0x40].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
            b
        }),
        ("bad optional magic", {
            let mut b = good.clone();
            b[0x98] = 0x99; // opt = 0x84+20 = 0x98
            b[0x99] = 0x99;
            b
        }),
        ("truncated mid-section", good[..0x300].to_vec()),
        ("import dir RVA unmapped", {
            let mut b = good.clone();
            // dirs_off = 0x98+112 = 0x108; import dir at +8.
            b[0x110..0x114].copy_from_slice(&0x00f0_0000u32.to_le_bytes());
            b
        }),
        ("section count absurd", {
            let mut b = good.clone();
            b[0x86..0x88].copy_from_slice(&500u16.to_le_bytes());
            b
        }),
    ];
    for (name, bytes) in cases {
        assert!(
            parse_pe_imports(&bytes).is_err(),
            "case {name} must fail closed"
        );
    }
}

#[test]
fn unterminated_dll_name_fails_closed() {
    let mut pe = build_pe(
        true,
        &[DllSpec {
            dll: "ntoskrnl.exe",
            delay: false,
            imports: vec![Spec::Name("IoCreateDevice")],
        }],
    );
    // Scribble over the DLL name string (search for it) removing the NUL
    // and filling to section end with 'A'.
    let pos = pe
        .windows(12)
        .position(|w| w == b"ntoskrnl.exe")
        .expect("dll name in synthetic PE");
    for byte in &mut pe[pos..] {
        *byte = b'A';
    }
    assert!(parse_pe_imports(&pe).is_err());
}

#[test]
fn ledger_parsing_fail_closed() {
    assert!(Ledger::from_json("not json").is_err());
    assert!(Ledger::from_json("{}").is_err(), "no fixtures");
    assert!(
        Ledger::from_json(r#"{"fixtures":[]}"#).is_err(),
        "empty surface refused"
    );
    assert!(Ledger::from_json(
        r#"{"fixtures":[{"imports":[{"module":"a.dll","name":"F","state":"bogus"}]}]}"#
    )
    .is_err());
    assert!(
        Ledger::from_json(
            r#"{"fixtures":[
              {"imports":[{"module":"a.dll","name":"F","state":"implemented"}]},
              {"imports":[{"module":"A.DLL","name":"F","state":"missing"}]}
            ]}"#
        )
        .is_err(),
        "conflicting states refused"
    );
    let mut l = ledger();
    assert!(l.parse_ms_ntoskrnl("garbage line here").is_err());
    assert_eq!(l.ms_ntoskrnl_ordinals.get(&1), Some(&None));
    assert!(l.ms_ntoskrnl_names.contains("CmRegisterCallbackEx"));
    // Module lookup is case-insensitive, symbol exact.
    assert_eq!(
        l.state("NTOSKRNL.EXE", "IoCreateDevice"),
        Some(NkState::Implemented)
    );
    assert_eq!(l.state("ntoskrnl.exe", "iocreatedevice"), None);
}

#[test]
fn ordinal_from_other_module_is_unknown() {
    let pe = build_pe(
        true,
        &[DllSpec {
            dll: "FLTMGR.SYS",
            delay: false,
            imports: vec![Spec::Ordinal(42)],
        }],
    );
    let report = probe_bytes(
        PathBuf::from("x.sys"),
        &pe,
        &ledger(),
        &BTreeSet::new(),
        false,
    )
    .unwrap();
    assert_eq!(report.rows[0].3, Verdict::OrdinalUnnamed { ordinal: 42 });
    assert_eq!(report.counts.unresolved, 1);
}
