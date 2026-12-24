// shell-merge membrane: guest ManagedShell-shaped truth -> host merge.
// Guest records cross two labelled paths side by side: the
// original RTR1 recorded frames (PASS=8 proof, kept wired)
// and svc86 over the real seat channel (rt-vmci-seat
// StubNkSeat stub/recorded agent, established=false) --
// one Olive taskbar both sides use, guest window/tray
// truth over the same seat as fence/logon/clipboard so
// the host merge consumes guest records, not recorded
// stand-ins; presenter paint boxes carry no truth. Real
// ManagedShell agent in guest is the next seam, unproven.
// Own code. Pattern credit: ManagedShell (Apache-2.0, Cairo team/dremin)
// GroupedWindows + NotificationArea; RetroBar/Open-Shell guest-visible
// Olive shell; FreeRDP RAIL per-window surface records. No donor code.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

fn frame(op: u8, seq: u32, payload: &str) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"RTR1");
    v.push(op);
    v.extend_from_slice(&seq.to_le_bytes());
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload.as_bytes());
    v
}
fn read_frame(s: &mut TcpStream) -> Option<(u8, u32, String)> {
    let mut h = [0u8; 13];
    s.read_exact(&mut h).ok()?;
    if &h[0..4] != b"RTR1" { return None; }
    let len = u32::from_le_bytes(h[9..13].try_into().unwrap()) as usize;
    if len > 65536 { return None; }
    let mut p = vec![0u8; len];
    s.read_exact(&mut p).ok()?;
    Some((h[4], u32::from_le_bytes(h[5..9].try_into().unwrap()),
          String::from_utf8(p).ok()?))
}

#[derive(Clone, Debug)]
struct Win { id: String, group: String, title: String, side: &'static str,
             focused: bool, surface: Option<u32>, gen: u64 }
#[derive(Clone, Debug)]
struct Tray { id: String, tip: String, gen: u64 }

struct Host {
    wins: BTreeMap<String, Win>,
    tray: BTreeMap<String, Tray>,
    gen: u64,
    refused: u32,
}
impl Host {
    fn new() -> Self { Host { wins: BTreeMap::new(), tray: BTreeMap::new(), gen: 0, refused: 0 } }
    // guest record: win|id|group|title|focused|surface  tray-add|id|tip
    // tray-update|id|tip tray-remove|id win-remove|id focus|id
    fn apply_guest(&mut self, rec: &str) -> Result<String, String> {
        let f: Vec<&str> = rec.split('|').collect();
        self.gen += 1;
        let g = self.gen;
        match f.as_slice() {
            ["win", id, group, title, focused, surface] => {
                if self.wins.contains_key(*id) { self.refused += 1; return Err(format!("duplicate-window {id}")); }
                let surf: u32 = surface.parse().map_err(|_| "bad-surface".to_string())?;
                if surf == 0 { self.refused += 1; return Err("rail-surface-zero".into()); }
                self.wins.insert(id.to_string(), Win { id: id.to_string(), group: group.to_string(),
                    title: title.to_string(), side: "guest", focused: *focused == "1",
                    surface: Some(surf), gen: g });
                Ok(format!("win-added {id} group={group} rail_surface={surf}"))
            }
            ["win-remove", id] => {
                match self.wins.remove(*id) {
                    Some(w) if w.side == "guest" => Ok(format!("win-removed {id}")),
                    Some(w) => { self.wins.insert(w.id.clone(), w); self.refused += 1; Err(format!("wrong-side {id}")) }
                    None => { self.refused += 1; Err(format!("stale-window {id}")) }
                }
            }
            ["tray-add", id, tip] => {
                if self.tray.contains_key(*id) { self.refused += 1; return Err(format!("duplicate-tray {id}")); }
                self.tray.insert(id.to_string(), Tray { id: id.to_string(), tip: tip.to_string(), gen: g });
                Ok(format!("tray-added {id}"))
            }
            ["tray-update", id, tip] => {
                match self.tray.get_mut(*id) {
                    Some(t) => { t.tip = tip.to_string(); t.gen = g; Ok(format!("tray-updated {id} tip={tip}")) }
                    None => { self.refused += 1; Err(format!("stale-tray {id}")) }
                }
            }
            ["tray-remove", id] => {
                if self.tray.remove(*id).is_some() { Ok(format!("tray-removed {id}")) }
                else { self.refused += 1; Err(format!("stale-tray {id}")) }
            }
            _ => { self.refused += 1; Err(format!("unknown-record {rec}")) }
        }
    }
    fn add_linux(&mut self, id: &str, group: &str, title: &str) -> Result<String, String> {
        if self.wins.contains_key(id) { self.refused += 1; return Err(format!("duplicate-window {id}")); }
        self.gen += 1;
        self.wins.insert(id.into(), Win { id: id.into(), group: group.into(), title: title.into(),
            side: "linux", focused: false, surface: None, gen: self.gen });
        Ok(format!("linux-win-added {id}"))
    }
    fn click_route(&mut self, id: &str) -> Result<String, String> {
        match self.wins.get(id) {
            Some(w) => {
                let route = if w.side == "guest" { "guest-focus" } else { "linux-focus" };
                let surf = w.surface.map(|s| s.to_string()).unwrap_or_else(|| "none".into());
                Ok(format!("click {id} route={route} group={} rail_surface={surf}", w.group))
            }
            None => { self.refused += 1; Err(format!("stale-window {id}")) }
        }
    }
    fn tray_click(&mut self, id: &str) -> Result<String, String> {
        if self.tray.contains_key(id) { Ok(format!("tray-click {id} route=guest-tray")) }
        else { self.refused += 1; Err(format!("stale-tray {id}")) }
    }
    fn taskbar(&self) -> String {
        // grouped: group -> window ids, both sides merged, sorted
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for w in self.wins.values() { groups.entry(&w.group).or_default().push(&w.id); }
        let g: Vec<String> = groups.iter().map(|(k, v)| format!("{k}:[{}]", v.join(","))).collect();
        let t: Vec<&str> = self.tray.keys().map(|s| s.as_str()).collect();
        format!("taskbar groups={} tray=[{}] wins={}", g.join(" "), t.join(","), self.wins.len())
    }
}

fn main() {
    let mut pass = 0; let mut fail = 0;
    let mut check = |name: &str, ok: bool, detail: String| {
        if ok { pass += 1; println!("PASS {name} {detail}"); }
        else { fail += 1; println!("FAIL {name} {detail}"); }
    };
    // guest agent role: recorded ManagedShell-shaped records over loopback
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let records = vec![
        "win|hwnd:1001|notepad|Untitled - Notepad|1|7",
        "win|hwnd:1002|notepad|notes.txt - Notepad|0|8",
        "win|hwnd:2001|explorer|Documents|0|9",
        "tray-add|tray:simplewall|simplewall 3.8.7",
        "tray-add|tray:volume|Volume",
        "tray-update|tray:volume|Volume 40%",
        "win|hwnd:1001|notepad|duplicate|0|10",       // duplicate refused
        "tray-update|tray:ghost|nope",                  // stale refused
        "bogus|record",                                  // unknown refused
        "win|hwnd:3001|bad|ZeroSurface|0|0",             // RAIL surface 0 refused
        "tray-remove|tray:simplewall",
        "tray-remove|tray:simplewall",                   // stale refused
        "win-remove|hwnd:2001",
        "win-remove|hwnd:2001",                          // stale refused
    ];
    let n = records.len();
    let seat_records = records.clone();
    let guest = thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        for (i, r) in records.iter().enumerate() {
            s.write_all(&frame(6, i as u32, r)).unwrap();
        }
        s.write_all(&frame(6, 999, "quit")).unwrap();
    });
    let (mut stream, _) = listener.accept().unwrap();
    let mut host = Host::new();
    let mut results: Vec<String> = Vec::new();
    loop {
        match read_frame(&mut stream) {
            Some((6, _, p)) if p == "quit" => break,
            Some((6, _, p)) => results.push(match host.apply_guest(&p) {
                Ok(m) => m, Err(e) => format!("refused {e}") }),
            _ => { results.push("refused bad-frame".into()); break; }
        }
    }
    guest.join().unwrap();
    check("guest_records", results.len() == n, format!("records={} results={}", n, results.len()));
    check("grouped_windows", host.wins.len() == 2 && host.wins.values().all(|w| w.group == "notepad"),
        host.taskbar());
    check("tray_lifecycle", host.tray.len() == 1 && host.tray["tray:volume"].tip == "Volume 40%",
        format!("tray={:?}", host.tray.keys().collect::<Vec<_>>()));
    let refused = results.iter().filter(|r| r.starts_with("refused")).count();
    check("fail_closed", refused == 6, format!("refused={refused} {:?}", results.iter().filter(|r| r.starts_with("refused")).collect::<Vec<_>>()));
    // host merge: Linux windows same taskbar
    let l1 = host.add_linux("wayland:dolphin", "dolphin", "Home - Dolphin").unwrap();
    let l2 = host.add_linux("wayland:konsole", "konsole", "Konsole").unwrap();
    let dup = host.add_linux("hwnd:1001", "x", "x").unwrap_err();
    check("linux_merge", host.wins.len() == 4, format!("{l1} {l2} dup={dup} {}", host.taskbar()));
    // click routing exact both sides + tray + stale
    let c1 = host.click_route("hwnd:1001").unwrap();
    let c2 = host.click_route("wayland:dolphin").unwrap();
    let c3 = host.tray_click("tray:volume").unwrap();
    let c4 = host.click_route("hwnd:2001").unwrap_err();
    let c5 = host.tray_click("tray:simplewall").unwrap_err();
    check("click_routes", c1.contains("route=guest-focus") && c1.contains("rail_surface=7")
        && c2.contains("route=linux-focus") && c3.contains("route=guest-tray")
        && c4.contains("stale") && c5.contains("stale"),
        format!("{c1} | {c2} | {c3} | {c4} | {c5}"));
    let focused: Vec<&str> = host.wins.values().filter(|w| w.focused).map(|w| w.id.as_str()).collect();
    check("focus_truth", focused == vec!["hwnd:1001"], format!("focused={focused:?}"));
    check("counters", host.refused == 9, format!("refused_total={} gen={}", host.refused, host.gen));
    // svc86 seat leg: same recorded records (stub agent
    // payload, labelled exact) over the real seat channel
    // into the stub answerer state; host reads merged
    // guest truth back via snapshot + click-route.
    // established=false throughout: no real ManagedShell
    // agent, no guest run, membrane only.
    let (seat_addr, _seat_server) =
        rt_vmci_seat::spawn_stub_nk_tcp().unwrap();
    let mut seat = rt_vmci_seat::SeatClient::connect_tcp(
        &seat_addr, std::time::Duration::from_secs(2)).unwrap();
    let mut seat_accepted: Vec<bool> = Vec::new();
    let mut seat_established_any = false;
    for rec in &seat_records {
        let r = seat.shell(rec).unwrap();
        seat_accepted.push(r.accepted);
        seat_established_any |= r.established;
    }
    let rtr1_accepted: Vec<bool> = results.iter()
        .map(|r| !r.starts_with("refused")).collect();
    check("seat_records_match",
        seat_accepted == rtr1_accepted && !seat_established_any,
        format!("svc86 accepted={seat_accepted:?} rtr1={rtr1_accepted:?} established=false"));
    let snap = seat.shell("snapshot").unwrap();
    check("seat_snapshot",
        snap.accepted && !snap.established
            && snap.wins == 2 && snap.tray == 1
            && snap.text.contains(
                "taskbar groups=notepad:[hwnd:1001,hwnd:1002] tray=[tray:volume] wins=2")
            && snap.text.contains("tray tray:volume tip=Volume 40%"),
        format!("svc86 wins={} tray={} established=false", snap.wins, snap.tray));
    let sc1 = seat.shell("click|hwnd:1001").unwrap();
    let sc2 = seat.shell("tray-click|tray:volume").unwrap();
    let sc3 = seat.shell("click|hwnd:2001").unwrap();
    check("seat_click_routes",
        sc1.accepted && sc1.text.contains("route=guest-focus")
            && sc1.text.contains("rail_surface=7")
            && sc2.accepted && sc2.text.contains("route=guest-tray")
            && !sc3.accepted && sc3.text.contains("stale-window hwnd:2001")
            && !sc1.established && !sc2.established && !sc3.established,
        "svc86 click guest-focus/tray + stale refused established=false".into());
    println!("shell-merge PASS={pass} FAIL={fail} wins={} tray={} refused={}",
        host.wins.len(), host.tray.len(), host.refused);
    if fail > 0 { std::process::exit(1); }
}
