// rt-publish: RAS-pattern publishing catalog membrane, own code.
//
// Pattern credit: Parallels RAS publishing (catalog of published apps:
// exe path, arguments, working folder, icon, file-type associations;
// guest agent launches). No donor code. On loopback for one user the
// broker/gateway/farm collapse; what survives is the catalog, the
// host-side resolver, and the guest-agent validator.
//
// Membrane only: catalog records + launch plans, no real guest, no
// RAIL session, no PC. Launch plan is exact argv, never a shell string.

use std::collections::BTreeSet;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Placement { Local, Guest, Demand }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WindowMode { Rail, Mono }

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    exe: String,            // guest absolute path, e.g. C:\Windows\System32\notepad.exe
    args: Vec<String>,      // exact argv templates, "{file}" substituted
    workdir: String,
    icon: String,           // icon reference, e.g. notepad.exe,0
    exts: Vec<String>,      // lowercase, no dot
    mime: String,
    placement: Placement,
    window: WindowMode,
    priority: i32,          // higher wins duplicate-extension conflicts
    enabled: bool,
}

#[derive(Clone, Debug)]
struct LaunchPlan {
    app: String,
    argv: Vec<String>,      // argv[0] = exe, exact, no shell
    workdir: String,
    icon: String,
    mime: String,
    placement: Placement,
    window: WindowMode,
}

#[derive(Debug, PartialEq, Eq, Clone)]
enum Refuse {
    UnknownExtension(String),
    DisabledOnly(String),
    NotFound(String),
    RelativePath,
    UncPath,
    Traversal,
    ControlChar,
    OutsideRoot,
    NotAllowlisted,
    NotExe,
    BadCatalog(String),
}
impl fmt::Display for Refuse {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "{:?}", self) }
}

// Catalog text format, one entry per line, pipe-delimited:
// name|exe|args(space-sep, may be empty)|workdir|icon|exts(comma)|mime|placement|window|priority|enabled
const CATALOG: &str = "\
Notepad|C:\\Windows\\System32\\notepad.exe|{file}|C:\\Users\\mikal|notepad.exe,0|txt,log|text/plain|guest|rail|10|1
WordPad|C:\\Program Files\\Windows NT\\Accessories\\wordpad.exe|{file}|C:\\Users\\mikal\\Documents|wordpad.exe,0|rtf,docx|application/rtf|guest|rail|20|1
WriterMono|C:\\RustyTree\\apps\\writer.exe|--open {file}|C:\\Users\\mikal\\Documents|writer.exe,0|docx,odt|application/vnd.openxmlformats-officedocument.wordprocessingml.document|local|mono|5|1
PaintMono|C:\\RustyTree\\apps\\paint.exe|{file}|C:\\Users\\mikal\\Pictures|paint.exe,0|png,bmp|image/png|demand|mono|10|1
LegacyViewer|C:\\RustyTree\\apps\\legacy.exe|{file}|C:\\Users\\mikal|legacy.exe,0|xyz|application/x-legacy|guest|rail|10|0
";

fn parse_catalog(text: &str) -> Result<Vec<Entry>, Refuse> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() { continue; }
        let f: Vec<&str> = line.split('|').collect();
        if f.len() != 11 { return Err(Refuse::BadCatalog(line.to_string())); }
        let placement = match f[7] {
            "local" => Placement::Local,
            "guest" => Placement::Guest,
            "demand" => Placement::Demand,
            other => return Err(Refuse::BadCatalog(other.to_string())),
        };
        let window = match f[8] {
            "rail" => WindowMode::Rail,
            "mono" => WindowMode::Mono,
            other => return Err(Refuse::BadCatalog(other.to_string())),
        };
        out.push(Entry {
            name: f[0].to_string(),
            exe: f[1].to_string(),
            args: if f[2].is_empty() { vec![] } else { f[2].split(' ').map(|s| s.to_string()).collect() },
            workdir: f[3].to_string(),
            icon: f[4].to_string(),
            exts: f[5].split(',').map(|s| s.to_ascii_lowercase()).collect(),
            mime: f[6].to_string(),
            placement,
            window,
            priority: f[9].parse().map_err(|_| Refuse::BadCatalog(f[9].to_string()))?,
            enabled: f[10] == "1",
        });
    }
    Ok(out)
}

// ---- guest-agent validation -------------------------------------------
// Root confinement: guest root is C:\. Refuse relative, UNC, traversal,
// control characters, non-.exe, anything outside the root, and any exe
// not on the catalog allowlist (enabled entries only).
fn validate_guest_exe(path: &str, allowlist: &BTreeSet<String>) -> Result<(), Refuse> {
    if path.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(Refuse::ControlChar);
    }
    if path.starts_with("\\\\") { return Err(Refuse::UncPath); }
    let bytes = path.as_bytes();
    let drive_abs = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !drive_abs { return Err(Refuse::RelativePath); }
    if !path[..2].eq_ignore_ascii_case("C:") { return Err(Refuse::OutsideRoot); }
    for seg in path[3..].split(['\\', '/']) {
        if seg == ".." || seg == "." { return Err(Refuse::Traversal); }
        if seg.is_empty() { return Err(Refuse::Traversal); }
    }
    if !path.to_ascii_lowercase().ends_with(".exe") { return Err(Refuse::NotExe); }
    if !allowlist.contains(&path.to_ascii_lowercase()) {
        return Err(Refuse::NotAllowlisted);
    }
    Ok(())
}

struct Catalog { entries: Vec<Entry> }

impl Catalog {
    fn allowlist(&self) -> BTreeSet<String> {
        self.entries.iter().filter(|e| e.enabled)
            .map(|e| e.exe.to_ascii_lowercase()).collect()
    }
    // Menu entries: enabled only, sorted by name.
    fn menu(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.iter().filter(|e| e.enabled).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
    // Name search: case-insensitive substring, enabled only.
    fn search(&self, q: &str) -> Vec<&Entry> {
        let q = q.to_ascii_lowercase();
        self.menu().into_iter()
            .filter(|e| e.name.to_ascii_lowercase().contains(&q)).collect()
    }
    // Double-click resolve: file -> extension -> highest-priority enabled
    // entry claiming it. Unknown extension refused; extension claimed
    // only by disabled entries refused as disabled.
    fn resolve_file(&self, file: &str) -> Result<LaunchPlan, Refuse> {
        if file.chars().any(|c| (c as u32) < 0x20) { return Err(Refuse::ControlChar); }
        let ext = file.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if ext.is_empty() || ext == file.to_ascii_lowercase() {
            return Err(Refuse::UnknownExtension(ext));
        }
        let claiming: Vec<&Entry> = self.entries.iter()
            .filter(|e| e.exts.contains(&ext)).collect();
        if claiming.is_empty() { return Err(Refuse::UnknownExtension(ext)); }
        let mut enabled: Vec<&Entry> = claiming.iter().cloned()
            .filter(|e| e.enabled).collect();
        if enabled.is_empty() { return Err(Refuse::DisabledOnly(ext)); }
        // Duplicate-extension conflict: highest priority wins, name breaks ties.
        enabled.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.name.cmp(&b.name)));
        self.plan(enabled[0], Some(file))
    }
    fn resolve_name(&self, name: &str) -> Result<LaunchPlan, Refuse> {
        let e = self.entries.iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Refuse::NotFound(name.to_string()))?;
        if !e.enabled { return Err(Refuse::DisabledOnly(e.name.clone())); }
        self.plan(e, None)
    }
    fn plan(&self, e: &Entry, file: Option<&str>) -> Result<LaunchPlan, Refuse> {
        // Guest agent validates before any launch plan is emitted.
        validate_guest_exe(&e.exe, &self.allowlist())?;
        let mut argv = vec![e.exe.clone()];
        for a in &e.args {
            argv.push(match file {
                Some(f) => a.replace("{file}", f),
                None => a.replace("{file}", "").trim_end().to_string(),
            });
        }
        argv.retain(|a| !a.is_empty());
        Ok(LaunchPlan {
            app: e.name.clone(), argv, workdir: e.workdir.clone(),
            icon: e.icon.clone(), mime: e.mime.clone(), placement: e.placement, window: e.window,
        })
    }
}

fn main() {
    let mut pass = 0; let mut fail = 0;
    let mut check = |name: &str, ok: bool, detail: String| {
        if ok { pass += 1; println!("PASS {} {}", name, detail); }
        else { fail += 1; println!("FAIL {} {}", name, detail); }
    };

    let entries = parse_catalog(CATALOG).expect("catalog parses");
    let cat = Catalog { entries };
    check("catalog_parse", cat.entries.len() == 5,
          format!("entries={}", cat.entries.len()));

    let menu = cat.menu();
    let names: Vec<&str> = menu.iter().map(|e| e.name.as_str()).collect();
    check("menu_entries", names == ["Notepad", "PaintMono", "WordPad", "WriterMono"],
          format!("menu={:?} disabled_excluded=LegacyViewer", names));

    let hits = cat.search("mono");
    check("name_search", hits.len() == 2,
          format!("q=mono hits={:?}", hits.iter().map(|e| e.name.as_str()).collect::<Vec<_>>()));
    check("name_search_none", cat.search("zzz").is_empty(), "q=zzz hits=0".into());

    // Double-click .txt -> Notepad, exact argv, no shell.
    let p = cat.resolve_file("C:\\Users\\mikal\\Documents\\note.txt").unwrap();
    check("double_click_txt",
          p.app == "Notepad"
          && p.argv == ["C:\\Windows\\System32\\notepad.exe",
                        "C:\\Users\\mikal\\Documents\\note.txt"]
          && p.workdir == "C:\\Users\\mikal"
          && p.placement == Placement::Guest && p.window == WindowMode::Rail && p.mime == "text/plain",
          format!("app={} argv={:?} cwd={} placement={:?} window={:?} icon={}",
                  p.app, p.argv, p.workdir, p.placement, p.window, p.icon));

    // Duplicate extension .docx: WordPad priority 20 beats WriterMono 5.
    let p = cat.resolve_file("C:\\Users\\mikal\\Documents\\report.docx").unwrap();
    check("duplicate_ext_priority", p.app == "WordPad",
          format!("ext=docx winner={} priority=20 loser=WriterMono priority=5", p.app));

    // Demand placement + Mono window via .png.
    let p = cat.resolve_file("C:\\Users\\mikal\\Pictures\\shot.PNG").unwrap();
    check("double_click_png_demand_mono",
          p.app == "PaintMono" && p.placement == Placement::Demand
          && p.window == WindowMode::Mono,
          format!("app={} placement={:?} window={:?}", p.app, p.placement, p.window));

    // Unknown extension refused, spawns nothing.
    let r = cat.resolve_file("C:\\Users\\mikal\\thing.zzz");
    check("unknown_ext_refused",
          r.unwrap_err() == Refuse::UnknownExtension("zzz".into()),
          "ext=zzz refused=UnknownExtension".into());

    // Extension claimed only by disabled app refused.
    let r = cat.resolve_file("C:\\Users\\mikal\\old.xyz");
    check("disabled_ext_refused",
          r.unwrap_err() == Refuse::DisabledOnly("xyz".into()),
          "ext=xyz refused=DisabledOnly app=LegacyViewer".into());

    // Disabled app by name refused; enabled by name exact argv with flag.
    let r = cat.resolve_name("LegacyViewer");
    check("disabled_name_refused", r.is_err(), "app=LegacyViewer refused".into());
    let p = cat.resolve_name("WriterMono").unwrap();
    check("resolve_name_argv",
          p.argv == ["C:\\RustyTree\\apps\\writer.exe", "--open"]
          && p.placement == Placement::Local,
          format!("app={} argv={:?} placement={:?}", p.app, p.argv, p.placement));

    // Guest-agent validation refusals, exact reasons.
    let allow = cat.allowlist();
    let cases: [(&str, Refuse); 7] = [
        ("notepad.exe", Refuse::RelativePath),
        ("\\\\evil\\share\\notepad.exe", Refuse::UncPath),
        ("C:\\Windows\\..\\Windows\\System32\\notepad.exe", Refuse::Traversal),
        ("C:\\Windows\\System32\\notepad.exe\u{1}", Refuse::ControlChar),
        ("D:\\Windows\\System32\\notepad.exe", Refuse::OutsideRoot),
        ("C:\\Windows\\System32\\calc.exe", Refuse::NotAllowlisted),
        ("C:\\Windows\\System32\\notepad.dll", Refuse::NotExe),
    ];
    let mut refused = 0;
    for (path, want) in &cases {
        if validate_guest_exe(path, &allow) == Err(want.clone()) { refused += 1; }
        else { println!("  guest_validate mismatch path={:?} want={:?}", path, want); }
    }
    check("guest_validate_refusals", refused == 7,
          format!("refused={}/7 relative/unc/traversal/control/outside-root/not-allowlisted/not-exe", refused));
    check("guest_validate_ok",
          validate_guest_exe("C:\\Windows\\System32\\notepad.exe", &allow).is_ok(),
          "allowlisted exe under C:\\ root accepted".into());

    println!("PASS={} FAIL={}", pass, fail);
    if fail > 0 { std::process::exit(1); }
}
