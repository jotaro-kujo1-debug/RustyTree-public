//! Synthetic PE builder for tests: one .rdata section, import + delay-load
//! directories, named and ordinal imports. No Microsoft binary involved.

#[derive(Clone)]
#[allow(dead_code)] // Ordinal unused in the cli test binary
pub enum Spec {
    Name(&'static str),
    Ordinal(u16),
}

pub struct DllSpec {
    pub dll: &'static str,
    pub delay: bool,
    pub imports: Vec<Spec>,
}

const SECT_RVA: u32 = 0x1000;
const SECT_RAW: usize = 0x200;
const SECT_SIZE: usize = 0x1000;

fn put16(b: &mut [u8], off: usize, v: u16) {
    b[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

pub fn build_pe(pe32_plus: bool, dlls: &[DllSpec]) -> Vec<u8> {
    let mut b = vec![0u8; SECT_RAW + SECT_SIZE];
    put16(&mut b, 0, 0x5a4d); // MZ
    put32(&mut b, 0x3c, 0x80); // e_lfanew
    put32(&mut b, 0x80, 0x4550); // PE\0\0
    let coff = 0x84;
    put16(&mut b, coff, if pe32_plus { 0x8664 } else { 0x14c });
    put16(&mut b, coff + 2, 1); // sections
    let opt_size: u16 = if pe32_plus { 240 } else { 224 };
    put16(&mut b, coff + 16, opt_size);
    let opt = coff + 20;
    put16(&mut b, opt, if pe32_plus { 0x20b } else { 0x10b });
    put32(&mut b, opt + 56, SECT_RVA + SECT_SIZE as u32); // SizeOfImage
    put32(&mut b, opt + 60, SECT_RAW as u32); // SizeOfHeaders
    let (num_dirs_off, dirs_off) = if pe32_plus {
        (opt + 108, opt + 112)
    } else {
        (opt + 92, opt + 96)
    };
    put32(&mut b, num_dirs_off, 16);

    let sect = opt + opt_size as usize;
    b[sect..sect + 6].copy_from_slice(b".rdata");
    put32(&mut b, sect + 8, SECT_SIZE as u32);
    put32(&mut b, sect + 12, SECT_RVA);
    put32(&mut b, sect + 16, SECT_SIZE as u32);
    put32(&mut b, sect + 20, SECT_RAW as u32);

    // Section allocator: offset within section -> RVA.
    let mut cur = 0usize;
    let mut alloc = |b: &mut [u8], bytes: &[u8]| -> u32 {
        let rva = SECT_RVA + cur as u32;
        b[SECT_RAW + cur..SECT_RAW + cur + bytes.len()].copy_from_slice(bytes);
        cur += bytes.len();
        cur = (cur + 7) & !7;
        rva
    };

    let normal: Vec<&DllSpec> = dlls.iter().filter(|d| !d.delay).collect();
    let delayed: Vec<&DllSpec> = dlls.iter().filter(|d| d.delay).collect();

    // Reserve descriptor tables first so directory RVAs are stable.
    let desc_rva = if normal.is_empty() {
        0
    } else {
        alloc(&mut b, &vec![0u8; (normal.len() + 1) * 20])
    };
    let delay_rva = if delayed.is_empty() {
        0
    } else {
        alloc(&mut b, &vec![0u8; (delayed.len() + 1) * 32])
    };
    if desc_rva != 0 {
        put32(&mut b, dirs_off + 8, desc_rva);
        put32(&mut b, dirs_off + 12, ((normal.len() + 1) * 20) as u32);
    }
    if delay_rva != 0 {
        put32(&mut b, dirs_off + 13 * 8, delay_rva);
        put32(
            &mut b,
            dirs_off + 13 * 8 + 4,
            ((delayed.len() + 1) * 32) as u32,
        );
    }

    let entry_size = if pe32_plus { 8 } else { 4 };
    for (group, table_rva, desc_size) in
        [(&normal, desc_rva, 20usize), (&delayed, delay_rva, 32usize)]
    {
        for (i, spec) in group.iter().enumerate() {
            let mut name_bytes = spec.dll.as_bytes().to_vec();
            name_bytes.push(0);
            let name_rva = alloc(&mut b, &name_bytes);

            // Thunk table.
            let thunk_bytes = vec![0u8; (spec.imports.len() + 1) * entry_size];
            let thunk_rva = alloc(&mut b, &thunk_bytes);
            let thunk_off = SECT_RAW + (thunk_rva - SECT_RVA) as usize;
            for (j, imp) in spec.imports.iter().enumerate() {
                let value: u64 = match imp {
                    Spec::Ordinal(o) => {
                        (if pe32_plus { 1u64 << 63 } else { 1u64 << 31 }) | *o as u64
                    }
                    Spec::Name(n) => {
                        let mut hn = vec![0u8, 0u8]; // hint
                        hn.extend_from_slice(n.as_bytes());
                        hn.push(0);
                        alloc(&mut b, &hn) as u64
                    }
                };
                if pe32_plus {
                    put64(&mut b, thunk_off + j * 8, value);
                } else {
                    put32(&mut b, thunk_off + j * 4, value as u32);
                }
            }

            let desc_off = SECT_RAW + (table_rva - SECT_RVA) as usize + i * desc_size;
            if spec.delay {
                put32(&mut b, desc_off + 4, name_rva);
                put32(&mut b, desc_off + 16, thunk_rva); // INT
                put32(&mut b, desc_off + 24, thunk_rva); // IAT
            } else {
                put32(&mut b, desc_off, thunk_rva); // OFT
                put32(&mut b, desc_off + 12, name_rva);
                put32(&mut b, desc_off + 16, thunk_rva); // FT
            }
        }
    }
    b
}

pub const LEDGER_JSON: &str = r#"{
  "reference": "synthetic test ledger",
  "fixtures": [
    {"name": "fixture-a", "imports": [
      {"module": "ntoskrnl.exe", "name": "IoCreateDevice", "state": "implemented"},
      {"module": "ntoskrnl.exe", "name": "IoAllocateMdl", "state": "partial"},
      {"module": "ntoskrnl.exe", "name": "KeTrapExample", "state": "traps"},
      {"module": "ntoskrnl.exe", "name": "MmMissingExample", "state": "missing"},
      {"module": "FLTMGR.SYS", "name": "FltRegisterFilter", "state": "library"}
    ]}
  ]
}"#;

pub const MS_TXT: &str = "\
# synthetic
1 - code
8 IoCreateDevice code
107 CmRegisterCallback code
108 CmRegisterCallbackEx code
";
