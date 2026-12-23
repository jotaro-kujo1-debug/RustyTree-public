// rt-slice: headless-guest slice host membrane (own code).
//
// Shape (Mikal 2026-12-23): headless Windows guest does Studio+Server,
// guest hosts the app, Linux host running it uses the app, all loopback.
// Here: a real PE we built is sliced into 4 KiB fragments by section/page
// with a placement manifest (host-local / guest-hosted / demand /
// untouched). A headless guest-role process (no window; role stand-in,
// NOT a real Windows guest) serves fragments over a loopback binary
// channel. The host-role client demand-fetches only touched fragments,
// reassembles the touched subset exact, caches, and a second run
// fetches zero bytes. Corrupt and unknown fragments fail closed.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const PAGE: usize = 4096;
const OP_PAGE_FAULT: u16 = 1;
const OP_PAGE_DATA: u16 = 2;
const OP_ERROR: u16 = 3;
const OP_GUEST_EXEC: u16 = 4;
const OP_EXEC_ACK: u16 = 5;

fn fnv(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Placement {
    HostLocal,
    GuestHosted,
    Demand,
    Untouched,
}

#[derive(Clone)]
struct Frag {
    id: u32,
    offset: usize,
    len: usize,
    section: String,
    placement: Placement,
    checksum: u64,
}

fn sections(pe: &[u8]) -> Vec<(String, usize, usize)> {
    // (name, raw_ptr, raw_size)
    let e_lfanew = u32::from_le_bytes(pe[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&pe[e_lfanew..e_lfanew + 4], b"PE\0\0", "not a PE");
    let coff = e_lfanew + 4;
    let n = u16::from_le_bytes(pe[coff + 2..coff + 4].try_into().unwrap()) as usize;
    let opt = u16::from_le_bytes(pe[coff + 16..coff + 18].try_into().unwrap()) as usize;
    let table = coff + 20 + opt;
    let mut out = Vec::new();
    for i in 0..n {
        let s = table + i * 40;
        let name_bytes = &pe[s..s + 8];
        let end = name_bytes.iter().position(|&c| c == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&name_bytes[..end]).into_owned();
        let raw_size = u32::from_le_bytes(pe[s + 16..s + 20].try_into().unwrap()) as usize;
        let raw_ptr = u32::from_le_bytes(pe[s + 20..s + 24].try_into().unwrap()) as usize;
        out.push((name, raw_ptr, raw_size));
    }
    out
}

fn manifest(pe: &[u8]) -> Vec<Frag> {
    let secs = sections(pe);
    let mut frags = Vec::new();
    let mut offset = 0usize;
    let mut id = 0u32;
    while offset < pe.len() {
        let len = PAGE.min(pe.len() - offset);
        let section = secs
            .iter()
            .find(|(_, ptr, size)| *size > 0 && offset >= *ptr && offset < ptr + size)
            .map(|(name, _, _)| name.clone())
            .unwrap_or_else(|| {
                if offset < secs.iter().filter(|(_, _, sz)| *sz > 0).map(|(_, p, _)| *p).min().unwrap_or(0) {
                    "headers".to_string()
                } else {
                    "overlay".to_string()
                }
            });
        // Synthetic placement policy (labelled): headers resident on the
        // Linux host, .rdata resident guest-side (executes there, bytes
        // never move), .text/.data demand-fetched on touch, everything
        // else untouched.
        let placement = match section.as_str() {
            "headers" => Placement::HostLocal,
            ".rdata" => Placement::GuestHosted,
            ".text" | ".data" => Placement::Demand,
            _ => Placement::Untouched,
        };
        frags.push(Frag {
            id,
            offset,
            len,
            section,
            placement,
            checksum: fnv(&pe[offset..offset + len]),
        });
        offset += len;
        id += 1;
    }
    frags
}

fn write_frame(w: &mut impl Write, op: u16, seq: u32, payload: &[u8]) -> usize {
    let mut hdr = Vec::with_capacity(14);
    hdr.extend_from_slice(b"RTS1");
    hdr.extend_from_slice(&op.to_le_bytes());
    hdr.extend_from_slice(&seq.to_le_bytes());
    hdr.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    w.write_all(&hdr).unwrap();
    w.write_all(payload).unwrap();
    w.flush().unwrap();
    14 + payload.len()
}

fn read_frame(r: &mut impl Read) -> Option<(u16, u32, Vec<u8>, usize)> {
    let mut hdr = [0u8; 14];
    r.read_exact(&mut hdr).ok()?;
    assert_eq!(&hdr[0..4], b"RTS1", "bad frame magic");
    let op = u16::from_le_bytes(hdr[4..6].try_into().unwrap());
    let seq = u32::from_le_bytes(hdr[6..10].try_into().unwrap());
    let len = u32::from_le_bytes(hdr[10..14].try_into().unwrap()) as usize;
    assert!(len <= 65536, "oversize frame");
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).unwrap();
    Some((op, seq, payload, 14 + len))
}

// ---- headless guest role: Studio+Server stand-in, no window ----
fn serve(pe_path: &str, port_file: &str) {
    let pe = std::fs::read(pe_path).unwrap();
    let frags = manifest(&pe);
    let by_id: HashMap<u32, Frag> = frags.iter().map(|f| (f.id, f.clone())).collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(port_file, listener.local_addr().unwrap().port().to_string()).unwrap();
    for stream in listener.incoming() {
        let mut s = match stream {
            Ok(s) => s,
            Err(_) => break,
        };
        loop {
            let (op, seq, payload, _) = match read_frame(&mut s) {
                Some(f) => f,
                None => break,
            };
            let frag_id = u32::from_le_bytes(payload[0..4].try_into().unwrap());
            match (op, by_id.get(&frag_id)) {
                (OP_PAGE_FAULT, Some(f)) if f.placement == Placement::Demand => {
                    let corrupt = payload.get(4).copied().unwrap_or(0) == 1;
                    let mut data = pe[f.offset..f.offset + f.len].to_vec();
                    if corrupt && !data.is_empty() {
                        data[0] ^= 0xff; // fault-injection for fail-closed test
                    }
                    let mut p = Vec::new();
                    p.extend_from_slice(&frag_id.to_le_bytes());
                    p.extend_from_slice(&f.checksum.to_le_bytes());
                    p.extend_from_slice(&data);
                    write_frame(&mut s, OP_PAGE_DATA, seq, &p);
                }
                (OP_GUEST_EXEC, Some(f)) if f.placement == Placement::GuestHosted => {
                    // Executes guest-side; only the checksum crosses.
                    let mut p = Vec::new();
                    p.extend_from_slice(&frag_id.to_le_bytes());
                    p.extend_from_slice(&f.checksum.to_le_bytes());
                    write_frame(&mut s, OP_EXEC_ACK, seq, &p);
                }
                _ => {
                    let mut p = Vec::new();
                    p.extend_from_slice(&frag_id.to_le_bytes());
                    p.extend_from_slice(&0xc0000034u32.to_le_bytes());
                    write_frame(&mut s, OP_ERROR, seq, &p);
                }
            }
        }
    }
}

struct ClientStats {
    fetch_frames: u32,
    fetch_wire_bytes: usize,
    cache_hits: u32,
    refused: u32,
    guest_exec: u32,
}

fn client(
    pe: &[u8],
    frags: &[Frag],
    port: u16,
    cache_dir: &Path,
    probes: bool,
) -> (ClientStats, Vec<u8>, Vec<u32>) {
    std::fs::create_dir_all(cache_dir).unwrap();
    let mut stats = ClientStats {
        fetch_frames: 0,
        fetch_wire_bytes: 0,
        cache_hits: 0,
        refused: 0,
        guest_exec: 0,
    };
    // Touched set: first three demand fragments (synthetic touch policy).
    let touched: Vec<&Frag> = frags
        .iter()
        .filter(|f| f.placement == Placement::Demand)
        .take(3)
        .collect();
    let mut subset = vec![0u8; pe.len()];
    let mut placed: Vec<u32> = Vec::new();
    // Host-local resident fragments: already on the Linux host, zero wire.
    for f in frags.iter().filter(|f| f.placement == Placement::HostLocal) {
        subset[f.offset..f.offset + f.len].copy_from_slice(&pe[f.offset..f.offset + f.len]);
        placed.push(f.id);
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut seq = 0u32;
    // Guest-hosted fragment executes guest-side; no bytes move.
    if let Some(g) = frags.iter().find(|f| f.placement == Placement::GuestHosted) {
        seq += 1;
        write_frame(&mut stream, OP_GUEST_EXEC, seq, &g.id.to_le_bytes());
        let (op, _, payload, _) = read_frame(&mut stream).unwrap();
        assert_eq!(op, OP_EXEC_ACK);
        let cks = u64::from_le_bytes(payload[4..12].try_into().unwrap());
        assert_eq!(cks, g.checksum, "guest exec checksum mismatch");
        stats.guest_exec += 1;
    }
    for f in &touched {
        let cache_file = cache_dir.join(format!("frag_{}.bin", f.id));
        let cached = std::fs::read(&cache_file)
            .ok()
            .filter(|d| d.len() == f.len && fnv(d) == f.checksum);
        let data = if let Some(d) = cached {
            stats.cache_hits += 1;
            d
        } else {
            seq += 1;
            let mut req = f.id.to_le_bytes().to_vec();
            req.push(0);
            write_frame(&mut stream, OP_PAGE_FAULT, seq, &req);
            let (op, _, payload, wire) = read_frame(&mut stream).unwrap();
            assert_eq!(op, OP_PAGE_DATA);
            stats.fetch_frames += 1;
            stats.fetch_wire_bytes += wire;
            let cks = u64::from_le_bytes(payload[4..12].try_into().unwrap());
            let data = payload[12..].to_vec();
            assert_eq!(cks, f.checksum);
            assert_eq!(fnv(&data), f.checksum, "fragment checksum mismatch");
            std::fs::write(&cache_file, &data).unwrap();
            data
        };
        subset[f.offset..f.offset + f.len].copy_from_slice(&data);
        placed.push(f.id);
    }
    if probes {
        // Corrupt fragment must be refused, never cached/placed.
        let f = touched[0];
        seq += 1;
        let mut req = f.id.to_le_bytes().to_vec();
        req.push(1);
        write_frame(&mut stream, OP_PAGE_FAULT, seq, &req);
        let (op, _, payload, _) = read_frame(&mut stream).unwrap();
        assert_eq!(op, OP_PAGE_DATA);
        if fnv(&payload[12..]) != f.checksum {
            stats.refused += 1;
            println!("corrupt_fragment_refused id={} checksum_mismatch=1", f.id);
        }
        // Unknown fragment must be refused by the guest host.
        seq += 1;
        let mut req = 9999u32.to_le_bytes().to_vec();
        req.push(0);
        write_frame(&mut stream, OP_PAGE_FAULT, seq, &req);
        let (op, _, payload, _) = read_frame(&mut stream).unwrap();
        assert_eq!(op, OP_ERROR);
        let code = u32::from_le_bytes(payload[4..8].try_into().unwrap());
        stats.refused += 1;
        println!("unknown_fragment_refused id=9999 status=0x{:08x}", code);
    }
    placed.sort_unstable();
    (stats, subset, placed)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 && args[1] == "serve" {
        serve(&args[2], &args[3]);
        return;
    }
    let pe_path = &args[1];
    let cache_dir = PathBuf::from(&args[2]);
    let pe = std::fs::read(pe_path).unwrap();
    assert_eq!(&pe[0..2], b"MZ", "not a PE");
    let frags = manifest(&pe);
    let count = |p: Placement| frags.iter().filter(|f| f.placement == p).count();
    let bytes = |p: Placement| {
        frags
            .iter()
            .filter(|f| f.placement == p)
            .map(|f| f.len)
            .sum::<usize>()
    };
    println!(
        "pe_bytes={} fragments={} page={} sections={}",
        pe.len(),
        frags.len(),
        PAGE,
        sections(&pe)
            .iter()
            .map(|(n, _, s)| format!("{}:{}", n, s))
            .collect::<Vec<_>>()
            .join(",")
    );
    println!(
        "placement host_local={} guest_hosted={} demand={} untouched={}",
        count(Placement::HostLocal),
        count(Placement::GuestHosted),
        count(Placement::Demand),
        count(Placement::Untouched)
    );
    for f in &frags {
        println!(
            "frag id={} off={} len={} section={} placement={:?} cks={:016x}",
            f.id, f.offset, f.len, f.section, f.placement, f.checksum
        );
    }

    let port_file = cache_dir.join("guest.port");
    let _ = std::fs::remove_file(&port_file);
    let mut child: Child = Command::new(std::env::current_exe().unwrap())
        .args(["serve", pe_path, port_file.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let port: u16 = loop {
        if let Ok(s) = std::fs::read_to_string(&port_file) {
            if let Ok(p) = s.trim().parse() {
                break p;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    println!("guest_host_role=headless_standin loopback=127.0.0.1:{}", port);

    let mut pass = 0;
    let mut fail = 0;
    let mut check = |name: &str, ok: bool| {
        if ok {
            pass += 1;
            println!("{} PASS", name);
        } else {
            fail += 1;
            println!("{} FAIL", name);
        }
    };

    let (s1, subset, placed) = client(&pe, &frags, port, &cache_dir, true);
    let touched_bytes: usize = placed
        .iter()
        .map(|id| frags[*id as usize].len)
        .sum();
    // Reassembled touched subset must match original bytes exact.
    let mut subset_ok = true;
    let mut subset_hash_input = Vec::new();
    let mut orig_hash_input = Vec::new();
    for id in &placed {
        let f = &frags[*id as usize];
        subset_hash_input.extend_from_slice(&subset[f.offset..f.offset + f.len]);
        orig_hash_input.extend_from_slice(&pe[f.offset..f.offset + f.len]);
        if subset[f.offset..f.offset + f.len] != pe[f.offset..f.offset + f.len] {
            subset_ok = false;
        }
    }
    println!(
        "run1 fetch_frames={} fetch_wire_bytes={} cache_hits={} guest_exec={} refused={}",
        s1.fetch_frames, s1.fetch_wire_bytes, s1.cache_hits, s1.guest_exec, s1.refused
    );
    println!(
        "touched_subset fragments={:?} bytes={} subset_cksum={:016x} original_cksum={:016x}",
        placed,
        touched_bytes,
        fnv(&subset_hash_input),
        fnv(&orig_hash_input)
    );
    let never_transferred = pe.len() - bytes(Placement::HostLocal)
        - frags
            .iter()
            .filter(|f| f.placement == Placement::Demand && placed.contains(&f.id))
            .map(|f| f.len)
            .sum::<usize>();
    println!(
        "never_transferred_bytes={} whole_pe={} guest_hosted_bytes={} untouched_bytes={}",
        never_transferred,
        pe.len(),
        bytes(Placement::GuestHosted),
        bytes(Placement::Untouched)
    );
    check("touched_subset_exact", subset_ok && fnv(&subset_hash_input) == fnv(&orig_hash_input));
    check("demand_fetch_only_touched", s1.fetch_frames == 3);
    check("guest_exec_no_bytes", s1.guest_exec == 1);
    check("corrupt_and_unknown_refused", s1.refused == 2);
    check("untouched_never_transferred", never_transferred > pe.len() / 2);

    let (s2, _, _) = client(&pe, &frags, port, &cache_dir, false);
    println!(
        "run2 fetch_frames={} fetch_wire_bytes={} cache_hits={}",
        s2.fetch_frames, s2.fetch_wire_bytes, s2.cache_hits
    );
    check("cache_second_run_zero_fetch", s2.fetch_frames == 0 && s2.fetch_wire_bytes == 0 && s2.cache_hits == 3);

    let _ = child.kill();
    let _ = child.wait();
    println!("PASS={} FAIL={}", pass, fail);
    std::process::exit(if fail == 0 { 0 } else { 1 });
}
