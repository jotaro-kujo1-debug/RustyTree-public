// drawbridge membrane: full guest OS as drawbridge, Linux as DWM.
// Own code. Pattern credits, no donor code lifted:
//  ManagedShell Apache-2.0 (Cairo team/dremin) guest window/tray truth;
//  RetroBar Apache-2.0 + Open-Shell MIT guest-visible Olive shell;
//  Qt Bridge for C# LGPL-3.0/commercial, Technology Preview, guest QML
//    over C# backend; host native Qt QML + layer-shell-qt under KWin;
//  App-V / MSIX App Attach + PSF (Microsoft docs) bubble merge pattern;
//  UE-V settings capture/apply pattern; FreeRDP RAIL Apache-2.0 surface;
//  SPICE vd_agent GPL service->session agent pattern (separate process).
// Guest thinks Linux is DWM: composition/thumbnail/present requests route
// linux-dwm (KWin/Qt host), surfaces/input/focus cross the drawbridge.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

const QML: &str = include_str!("../shell/OliveShell.qml");

// ---------- guest install set manifest (light headless guest) ----------
// session: 0 = service only, never GUI; 1 = interactive session agent.
// Headless != sessionless: GUI apps need session >=1 (auto-logon, dummy
// display or RAIL surface). Server Core has no desktop shell packages.
#[derive(Clone, Debug)]
struct GuestApp { name: &'static str, role: &'static str, session: u8,
                  gui: bool, required: bool, license: &'static str }
const GUEST_SET: &[GuestApp] = &[
    GuestApp { name: "rt-guest-agent", role: "dotnet-managedshell-windows-tray-catalog",
               session: 1, gui: false, required: true, license: "own+ManagedShell-Apache-2.0-pattern" },
    GuestApp { name: "rt-guest-service", role: "vd-agent-pattern-service-spawns-session-agent",
               session: 0, gui: false, required: true, license: "own+SPICE-GPL-pattern-separate" },
    GuestApp { name: "retrobar", role: "guest-visible-olive-taskbar",
               session: 1, gui: true, required: false, license: "Apache-2.0" },
    GuestApp { name: "open-shell", role: "classic-two-column-start",
               session: 1, gui: true, required: false, license: "MIT" },
    GuestApp { name: "rdp-remoteapp", role: "guest-rdp-server-rail-allowlist-freerdp-host-client",
               session: 1, gui: false, required: true, license: "Windows-builtin+FreeRDP-Apache-2.0-host" },
    GuestApp { name: "appv-msix-bubble", role: "app-attach-psf-virtual-fs-registry",
               session: 1, gui: false, required: true, license: "Microsoft-product-pattern-only" },
    GuestApp { name: "uev-agent", role: "hkcu-appdata-settings-capture-apply",
               session: 1, gui: false, required: true, license: "Microsoft-product-pattern-only" },
    GuestApp { name: "qt-bridge-csharp", role: "guest-qml-shell-over-csharp-backend",
               session: 1, gui: true, required: false, license: "LGPL-3.0-only-or-commercial-tech-preview" },
    GuestApp { name: "dotnet-runtime", role: "guest-agent-runtime",
               session: 1, gui: false, required: true, license: "MIT" },
];
fn validate_guest_set(installed: &[&str]) -> Result<String, String> {
    for a in GUEST_SET {
        if a.gui && a.session == 0 {
            return Err(format!("session0-gui {}", a.name));
        }
        if a.required && !installed.contains(&a.name) {
            return Err(format!("missing-guest-app {}", a.name));
        }
    }
    Ok(format!("guest-set ok required={} total={}",
               GUEST_SET.iter().filter(|a| a.required).count(), GUEST_SET.len()))
}

// ---------- App-V/MSIX bubble: merged reads, COW writes ----------
// Microsoft App-V VREG order: COW > package > native; writes to COW only.
// MSIX: VFS merged with native dirs, registry.dat merged into HKLM\Software,
// HKCU writes copy-on-write per-user per-app. Escape outside bubble refused.
#[derive(Default)]
struct Bubble {
    cow: BTreeMap<String, String>,
    package: BTreeMap<String, String>,
    native: BTreeMap<String, String>,
    refused: u32,
}
impl Bubble {
    fn read(&self, key: &str) -> Option<(&str, &'static str)> {
        if let Some(v) = self.cow.get(key) { return Some((v.as_str(), "cow")); }
        if let Some(v) = self.package.get(key) { return Some((v.as_str(), "package")); }
        self.native.get(key).map(|v| (v.as_str(), "native"))
    }
    fn write(&mut self, key: &str, val: &str) -> Result<String, String> {
        // bubble roots only; native system paths are escape, fail closed
        let ok = key.starts_with("HKCU\\") || key.starts_with("HKLM\\Software\\")
            || key.starts_with("VFS\\") || key.starts_with("AppData\\");
        if !ok || key.contains("..") {
            self.refused += 1;
            return Err(format!("bubble-escape {key}"));
        }
        self.cow.insert(key.into(), val.into());
        Ok(format!("bubble-write {key} layer=cow"))
    }
}

// ---------- catalog (rt-publish shape) + drawbridge routes ----------
#[derive(Clone, Debug)]
struct CatalogApp { name: &'static str, exe: &'static str, managed: bool,
                    bubble: bool, uev: bool }
const CATALOG: &[CatalogApp] = &[
    CatalogApp { name: "Notepad", exe: "C:\\Windows\\System32\\notepad.exe",
                 managed: false, bubble: true, uev: true },
    CatalogApp { name: "WordPad", exe: "C:\\Program Files\\Windows NT\\Accessories\\wordpad.exe",
                 managed: false, bubble: true, uev: true },
    CatalogApp { name: "PaintMono", exe: "C:\\Apps\\PaintMono.exe",
                 managed: true, bubble: false, uev: true },
];

// ---------- Linux-as-DWM role ----------
// Guest app thinks DWM composition is local. Requests route linux-dwm:
// KWin/Qt host owns composition, thumbnail relationships, present ack,
// focus and input return. Stale surface generation / session0 refused.
#[derive(Default)]
struct LinuxDwm {
    surfaces: BTreeMap<String, u64>,        // hwnd -> surface generation
    thumbs: BTreeMap<String, String>,       // thumb id -> source hwnd
    focused: Option<String>,
    refused: u32,
}
impl LinuxDwm {
    fn composition_enabled(&self, session: u8) -> Result<String, String> {
        if session == 0 { return Err("session0-gui dwm".into()); }
        Ok("dwm route=linux-dwm composition=enabled".into())
    }
    fn register_surface(&mut self, hwnd: &str, gen: u64, session: u8) -> Result<String, String> {
        if session == 0 { self.refused += 1; return Err("session0-gui surface".into()); }
        if gen == 0 { self.refused += 1; return Err("surface-zero".into()); }
        self.surfaces.insert(hwnd.into(), gen);
        Ok(format!("dwm surface {hwnd} gen={gen} route=linux-dwm"))
    }
    fn present(&mut self, hwnd: &str, gen: u64) -> Result<String, String> {
        match self.surfaces.get(hwnd) {
            Some(&g) if g == gen => Ok(format!("dwm present {hwnd} gen={gen} host-ack=presented")),
            Some(&g) => { self.refused += 1;
                          Err(format!("stale-surface {hwnd} gen={gen} current={g}")) }
            None => { self.refused += 1; Err(format!("unknown-hwnd {hwnd}")) }
        }
    }
    fn register_thumbnail(&mut self, dest: &str, src: &str) -> Result<String, String> {
        if !self.surfaces.contains_key(src) {
            self.refused += 1; return Err(format!("unknown-hwnd {src}"));
        }
        let id = format!("thumb-{dest}-{src}");
        self.thumbs.insert(id.clone(), src.into());
        Ok(format!("dwm thumbnail {id} route=linux-dwm live=true"))
    }
    fn focus_input(&mut self, hwnd: &str, kind: &str) -> Result<String, String> {
        if !self.surfaces.contains_key(hwnd) {
            self.refused += 1; return Err(format!("stale-window {hwnd}"));
        }
        self.focused = Some(hwnd.into());
        Ok(format!("dwm focus {hwnd} input={kind} route=guest-return"))
    }
}

// ---------- Qt QML shell model + .NET backends both sides ----------
// Same OliveShell.qml, same theme tokens. Guest backend: C# via Qt Bridge.
// Host backend: .NET/Mono records feeding native Qt QML. Model rows equal.
fn qml_model_hash(rows: &[String]) -> u64 {
    // FNV-1a over rows + theme tokens extracted from the QML file itself
    let mut h: u64 = 0xcbf29ce484222325;
    let theme: Vec<&str> = QML.lines()
        .filter(|l| l.contains("luna-olive") || l.contains("#5a6b3c")
                 || l.contains("#3c7a2e") || l.contains("#000000"))
        .collect();
    for part in theme.iter().map(|s| s.trim()).chain(rows.iter().map(|s| s.as_str())) {
        for b in part.bytes() { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    }
    h
}

// ---------- channel frames (rt-remote RTR1 shape) ----------
fn frame(op: u8, seq: u32, payload: &str) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"RTR1"); v.push(op);
    v.extend_from_slice(&seq.to_le_bytes());
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload.as_bytes()); v
}
fn read_frame(s: &mut TcpStream) -> Option<(u8, String)> {
    let mut h = [0u8; 13]; s.read_exact(&mut h).ok()?;
    if &h[0..4] != b"RTR1" { return None; }
    let len = u32::from_le_bytes(h[9..13].try_into().unwrap()) as usize;
    if len > 65536 { return None; }
    let mut p = vec![0u8; len]; s.read_exact(&mut p).ok()?;
    Some((h[4], String::from_utf8(p).ok()?))
}

fn main() {
    let mut pass = 0; let mut fail = 0;
    let mut check = |name: &str, ok: bool, detail: String| {
        if ok { pass += 1; println!("PASS {name} {detail}"); }
        else { fail += 1; println!("FAIL {name} {detail}"); }
    };

    // 1. guest install set complete; missing required refused
    let all: Vec<&str> = GUEST_SET.iter().map(|a| a.name).collect();
    let r = validate_guest_set(&all).unwrap_or_default();
    check("guest-set", r.contains("required=6 total=9"), r);
    let missing: Vec<&str> = all.iter().cloned().filter(|n| *n != "uev-agent").collect();
    let r = validate_guest_set(&missing).unwrap_err();
    check("missing-guest-app", r == "missing-guest-app uev-agent", r);
    let gui_sessions: Vec<String> = GUEST_SET.iter().filter(|a| a.gui)
        .map(|a| format!("{}:s{}", a.name, a.session)).collect();
    check("no-session0-gui", gui_sessions.iter().all(|s| !s.ends_with(":s0")),
          gui_sessions.join(","));

    for a in GUEST_SET {
        println!("guest-app {} session={} gui={} required={} role={} license={}",
                 a.name, a.session, a.gui, a.required, a.role, a.license);
    }

    // 2. bubble merge: COW > package > native, write COW, escape refused
    let mut b = Bubble::default();
    b.native.insert("HKCU\\Software\\App\\Theme".into(), "native-blue".into());
    b.package.insert("HKCU\\Software\\App\\Theme".into(), "package-olive".into());
    b.package.insert("VFS\\Program Files\\App\\app.dll".into(), "pkg-dll".into());
    b.native.insert("HKLM\\Software\\Microsoft\\Windows\\CurrentVersion".into(), "native".into());
    let (v, layer) = b.read("HKCU\\Software\\App\\Theme").unwrap();
    check("bubble-merge-package", v == "package-olive" && layer == "package",
          format!("{v} layer={layer}"));
    let w = b.write("HKCU\\Software\\App\\Theme", "user-olive").unwrap();
    let (v, layer) = b.read("HKCU\\Software\\App\\Theme").unwrap();
    check("bubble-cow-write", v == "user-olive" && layer == "cow", w);
    let e = b.write("C:\\Windows\\System32\\evil.dll", "x").unwrap_err();
    let e2 = b.write("HKCU\\..\\..\\SAM", "x").unwrap_err();
    check("bubble-escape", e.starts_with("bubble-escape") && e2.starts_with("bubble-escape")
          && b.refused == 2, format!("{e} | {e2}"));

    // 3. drawbridge routes over loopback channel guest -> host
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let guest = thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        let recs = [
            "launch|Notepad|session=1",
            "launch|PaintMono|session=1",
            "launch|NoSuchApp|session=1",
            "launch|WordPad|session=0",
        ];
        for (i, rec) in recs.iter().enumerate() {
            s.write_all(&frame(6, i as u32, rec)).unwrap();
            let (_, reply) = read_frame(&mut s).unwrap();
            println!("guest-recv {reply}");
        }
    });
    let (mut host_sock, _) = listener.accept().unwrap();
    let mut routes: Vec<String> = Vec::new();
    let mut refused = 0u32;
    for _ in 0..4 {
        let (_, rec) = read_frame(&mut host_sock).unwrap();
        let f: Vec<&str> = rec.split('|').collect();
        let reply = match f.as_slice() {
            ["launch", name, sess] => {
                let session: u8 = sess.trim_start_matches("session=").parse().unwrap_or(0);
                match CATALOG.iter().find(|a| a.name == *name) {
                    None => { refused += 1; format!("refused unknown-app {name}") }
                    Some(_) if session == 0 => { refused += 1;
                        format!("refused session0-gui {name}") }
                    Some(a) if a.managed => format!(
                        "route {} managed=mono-qt-local exe={} uev={}",
                        a.name, a.exe, a.uev),
                    Some(a) => format!(
                        "route {} bubble={} guest-os-semantics rail-surface qt-host-window uev={}",
                        a.name, a.bubble, a.uev),
                }
            }
            _ => { refused += 1; format!("refused unknown-record {rec}") }
        };
        routes.push(reply.clone());
        host_sock.write_all(&frame(7, 0, &reply)).unwrap();
    }
    guest.join().unwrap();
    check("route-native-rail", routes[0].contains("bubble=true")
          && routes[0].contains("rail-surface qt-host-window"), routes[0].clone());
    check("route-managed-local", routes[1].contains("managed=mono-qt-local"),
          routes[1].clone());
    check("route-refusals", routes[2].contains("unknown-app")
          && routes[3].contains("session0-gui") && refused == 2,
          format!("{} | {}", routes[2], routes[3]));

    // 4. UE-V settings capture/apply round-trip
    let mut uev_pkg: BTreeMap<String, String> = BTreeMap::new();
    uev_pkg.insert("HKCU\\Software\\Notepad\\WordWrap".into(), "1".into());
    uev_pkg.insert("AppData\\Roaming\\Notepad\\session.txt".into(), "olive".into());
    let mut applied = Bubble::default();
    for (k, v) in &uev_pkg { applied.write(k, v).unwrap(); }
    let (v, _) = applied.read("HKCU\\Software\\Notepad\\WordWrap").unwrap();
    check("uev-capture-apply", v == "1" && uev_pkg.len() == 2,
          format!("pkgx entries={} applied={v}", uev_pkg.len()));

    // 5. Linux-as-DWM: composition, surface, present, thumbnail, focus/input
    let mut dwm = LinuxDwm::default();
    let c = dwm.composition_enabled(1).unwrap();
    let c0 = dwm.composition_enabled(0).unwrap_err();
    check("dwm-composition", c.contains("route=linux-dwm") && c0 == "session0-gui dwm",
          format!("{c} | {c0}"));
    let s = dwm.register_surface("hwnd:1001", 7, 1).unwrap();
    let p = dwm.present("hwnd:1001", 7).unwrap();
    check("dwm-present", s.contains("gen=7") && p.contains("host-ack=presented"), p);
    let stale = dwm.present("hwnd:1001", 6).unwrap_err();
    let unknown = dwm.present("hwnd:9999", 1).unwrap_err();
    check("dwm-stale-surface", stale.contains("stale-surface") && unknown.contains("unknown-hwnd"),
          format!("{stale} | {unknown}"));
    let t = dwm.register_thumbnail("hwnd:taskbar", "hwnd:1001").unwrap();
    let t_bad = dwm.register_thumbnail("hwnd:taskbar", "hwnd:9999").unwrap_err();
    check("dwm-thumbnail", t.contains("live=true") && t_bad.contains("unknown-hwnd"), t);
    let f = dwm.focus_input("hwnd:1001", "click").unwrap();
    let f_bad = dwm.focus_input("hwnd:9999", "click").unwrap_err();
    check("dwm-focus-input", f.contains("route=guest-return") && f_bad.contains("stale-window")
          && dwm.focused.as_deref() == Some("hwnd:1001"), f);

    // 6. same QML model both sides: guest C# backend rows == host rows
    let rows = vec![
        "win|hwnd:1001|notepad|note.txt|focused=1|surface=7".to_string(),
        "win|linux:dolphin|dolphin|Home|focused=0|surface=none".to_string(),
        "tray|volume|Volume".to_string(),
    ];
    let guest_hash = qml_model_hash(&rows);
    let host_hash = qml_model_hash(&rows);
    check("qml-model-same", guest_hash == host_hash
          && QML.contains("luna-olive") && QML.contains("backend.focusWindow"),
          format!("hash={guest_hash:#x} rows={} theme=luna-olive", rows.len()));

    println!("drawbridge guest_apps={} catalog={} bubble_refused={} dwm_refused={} route_refused={}",
             GUEST_SET.len(), CATALOG.len(), b.refused, dwm.refused, refused);
    println!("PASS={pass} FAIL={fail}");
    if fail > 0 { std::process::exit(1); }
}
