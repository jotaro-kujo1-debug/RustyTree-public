//! UE-V settings-location template parsing (subset, hand-rolled).
//!
//! Real shape (Microsoft UE-V 2.1 SP1 schema reference; see README
//! for citation): root `SettingsLocationTemplate`, then `Name`,
//! `ID`, `Version`, `Processes`, `Settings`. Inside `Settings`:
//! `Registry` = Path (+Recursive attr) + zero/more Name + Exclude;
//! `File` = Root (KnownFolder GUID | EnvironmentVariable |
//! RegistryEntry) + Path + FileMask(s) + Exclude. Registry paths
//! in shipped templates are HKCU-relative (`Software\Adobe\...`);
//! this parser also accepts explicit `HKCU\` /
//! `HKEY_CURRENT_USER\` prefixes and normalizes to `HKCU\...`.
//!
//! Fail-closed exclusions: anything machine-wide or system-owned
//! (HKLM, Program Files, AppData\Local / LocalLow, Windows /
//! SystemRoot, unknown KnownFolder GUIDs, RegistryEntry roots)
//! lands in `Template::rejected` with a reason and is never
//! captured or applied. Only HKCU registry + AppData\Roaming
//! files cross the bridge — that is the per-user profile contract.

/// FOLDERID_RoamingAppData
pub const GUID_ROAMING_APPDATA: &str = "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}";
/// FOLDERID_LocalAppData (named only so rejection is precise)
pub const GUID_LOCAL_APPDATA: &str = "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistrySetting {
    /// Normalized `HKCU\...`
    pub path: String,
    pub recursive: bool,
    /// Empty = all values at the path (UE-V "All Settings").
    pub names: Vec<String>,
    pub exclude_paths: Vec<String>,
    pub exclude_names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSetting {
    /// Path relative to AppData\Roaming, `\`-separated, no leading
    /// separator, no `..`. Empty = the Roaming root itself.
    pub rel: String,
    pub recursive: bool,
    /// Empty = all files. Glob `*`/`?`, case-insensitive.
    pub masks: Vec<String>,
    pub exclude_rels: Vec<String>,
    pub exclude_masks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    pub raw: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub id: String,
    pub version: u32,
    pub registry: Vec<RegistrySetting>,
    pub files: Vec<FileSetting>,
    pub rejected: Vec<Rejected>,
}

// ---------- exclusion / normalization (also reused on apply) ----------

/// Normalize a registry path to `HKCU\...`, or explain rejection.
pub fn normalize_registry_path(raw: &str) -> Result<String, String> {
    let p = raw.trim().trim_matches('\\').replace('/', "\\");
    if p.is_empty() {
        return Err("empty registry path".into());
    }
    if p.chars().any(|c| (c as u32) < 0x20) {
        return Err("control character in registry path".into());
    }
    let upper = p.to_ascii_uppercase();
    for hive in ["HKEY_LOCAL_MACHINE", "HKLM", "HKEY_CLASSES_ROOT", "HKCR", "HKEY_USERS", "HKU", "HKEY_CURRENT_CONFIG", "HKCC"] {
        if upper == hive || upper.starts_with(&format!("{hive}\\")) {
            return Err(format!("machine/system hive {hive} is not per-user profile data"));
        }
    }
    let rest = if let Some(r) = strip_prefix_ci(&p, "HKEY_CURRENT_USER\\") {
        r
    } else if let Some(r) = strip_prefix_ci(&p, "HKCU\\") {
        r
    } else if upper == "HKCU" || upper == "HKEY_CURRENT_USER" {
        return Err("bare HKCU root would capture the whole user hive".into());
    } else {
        p.as_str() // UE-V shipped shape: HKCU-relative
    };
    let rest = rest.trim_matches('\\');
    if rest.is_empty() {
        return Err("empty registry path under HKCU".into());
    }
    if rest.split('\\').any(|c| c == ".." || c.is_empty()) {
        return Err("registry path has empty or .. component".into());
    }
    Ok(format!("HKCU\\{rest}"))
}

/// Normalize a file path that claims to be under AppData\Roaming
/// (literal form) to a Roaming-relative path, or reject.
pub fn normalize_roaming_literal(raw: &str) -> Result<String, String> {
    let p = raw.trim().replace('/', "\\");
    let lower = p.to_ascii_lowercase();
    for (needle, why) in [
        ("program files", "Program Files is machine-wide, not profile data"),
        ("appdata\\locallow", "AppData\\LocalLow is excluded (non-roaming)"),
        ("appdata\\local\\", "AppData\\Local is excluded (non-roaming)"),
        ("appdata\\local", "AppData\\Local is excluded (non-roaming)"),
        ("%systemroot%", "SystemRoot is a system path"),
        ("\\windows\\", "Windows system path"),
        ("system32", "Windows system path"),
    ] {
        if lower.contains(needle) {
            return Err(why.into());
        }
    }
    if lower.starts_with("%appdata%\\") {
        return clean_rel(&p["%appdata%\\".len()..]);
    }
    if let Some(idx) = lower.find("appdata\\roaming\\") {
        return clean_rel(&p[idx + "appdata\\roaming\\".len()..]);
    }
    if lower.ends_with("appdata\\roaming") {
        return Ok(String::new());
    }
    Err("file path is not under AppData\\Roaming".into())
}

/// Validate a Roaming-relative path (template Path under a Roaming
/// root, or a package files/ entry on apply).
pub fn clean_rel(raw: &str) -> Result<String, String> {
    let p = raw.trim().replace('/', "\\").trim_matches('\\').to_string();
    if p.is_empty() {
        return Ok(p);
    }
    let lower = p.to_ascii_lowercase();
    if lower.contains("appdata\\locallow") || lower.starts_with("locallow\\") {
        return Err("AppData\\LocalLow is excluded (non-roaming)".into());
    }
    if p.contains(':') {
        return Err("drive-absolute file path is not Roaming-relative".into());
    }
    for c in p.split('\\') {
        if c == ".." || c.is_empty() {
            return Err("file path has empty or .. component (traversal)".into());
        }
        if c.chars().any(|ch| (ch as u32) < 0x20) {
            return Err("control character in file path".into());
        }
    }
    Ok(p)
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Case-insensitive glob with `*` and `?` (UE-V FileMask shape).
pub fn mask_matches(mask: &str, name: &str) -> bool {
    let (m, n): (Vec<char>, Vec<char>) = (
        mask.to_ascii_lowercase().chars().collect(),
        name.to_ascii_lowercase().chars().collect(),
    );
    fn go(m: &[char], n: &[char]) -> bool {
        match m.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| go(&m[1..], &n[i..])),
            Some('?') => !n.is_empty() && go(&m[1..], &n[1..]),
            Some(c) => n.first() == Some(c) && go(&m[1..], &n[1..]),
        }
    }
    go(&m, &n)
}

// ---------- hand-rolled XML subset ----------

#[derive(Debug)]
struct Node {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.tag.eq_ignore_ascii_case(tag))
    }
    fn children_named<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.tag.eq_ignore_ascii_case(tag))
    }
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    fn bool_attr(&self, name: &str) -> bool {
        matches!(self.attr(name), Some(v) if v.eq_ignore_ascii_case("true") || v == "1")
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Tiny XML tree parser: elements, attributes, text, comments,
/// declarations, self-closing tags. No DTD/entities beyond the
/// five predefined (UE-V templates don't use external DTDs).
/// Malformed input is an error, never a partial template.
fn parse_xml(xml: &str) -> Result<Node, String> {
    let bytes = xml.as_bytes();
    let mut pos = 0usize;
    let mut stack: Vec<Node> = vec![Node { tag: "#root".into(), attrs: vec![], text: String::new(), children: vec![] }];
    while pos < bytes.len() {
        if bytes[pos] == b'<' {
            if xml[pos..].starts_with("<!--") {
                let end = xml[pos..].find("-->").ok_or("unterminated comment")? + pos + 3;
                pos = end;
            } else if xml[pos..].starts_with("<?") || xml[pos..].starts_with("<!") {
                let end = xml[pos..].find('>').ok_or("unterminated declaration")? + pos + 1;
                pos = end;
            } else if xml[pos..].starts_with("</") {
                let end = xml[pos..].find('>').ok_or("unterminated close tag")? + pos;
                let tag = xml[pos + 2..end].trim().to_string();
                let node = stack.pop().ok_or("close tag without open")?;
                if !node.tag.eq_ignore_ascii_case(&tag) {
                    return Err(format!("mismatched close tag </{tag}> for <{}>", node.tag));
                }
                stack.last_mut().ok_or("unbalanced tags")?.children.push(node);
                pos = end + 1;
            } else {
                let end = find_tag_end(xml, pos)?;
                let inside = &xml[pos + 1..end];
                let self_closing = inside.trim_end().ends_with('/');
                let inside = inside.trim_end().trim_end_matches('/');
                let (tag, attrs) = parse_tag(inside)?;
                let node = Node { tag, attrs, text: String::new(), children: vec![] };
                if self_closing {
                    stack.last_mut().ok_or("unbalanced tags")?.children.push(node);
                } else {
                    stack.push(node);
                }
                pos = end + 1;
            }
        } else {
            let next = xml[pos..].find('<').map(|i| i + pos).unwrap_or(bytes.len());
            let text = unescape(xml[pos..next].trim());
            if !text.is_empty() {
                let top = stack.last_mut().ok_or("text outside root")?;
                if !top.text.is_empty() {
                    top.text.push(' ');
                }
                top.text.push_str(&text);
            }
            pos = next;
        }
    }
    if stack.len() != 1 {
        return Err(format!("unclosed element <{}>", stack.last().unwrap().tag));
    }
    let mut root = stack.pop().unwrap();
    if root.children.len() != 1 {
        return Err("template must have exactly one root element".into());
    }
    Ok(root.children.remove(0))
}

fn find_tag_end(xml: &str, pos: usize) -> Result<usize, String> {
    let mut in_quote: Option<u8> = None;
    for (i, &b) in xml.as_bytes()[pos..].iter().enumerate() {
        match in_quote {
            Some(q) if b == q => in_quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => in_quote = Some(b),
            None if b == b'>' => return Ok(pos + i),
            None => {}
        }
    }
    Err("unterminated tag".into())
}

fn parse_tag(inside: &str) -> Result<(String, Vec<(String, String)>), String> {
    let mut parts = inside.trim().splitn(2, char::is_whitespace);
    let tag = parts.next().unwrap_or("").to_string();
    if tag.is_empty() {
        return Err("empty tag".into());
    }
    // Strip namespace prefix; UE-V templates use a default xmlns.
    let tag = tag.rsplit(':').next().unwrap().to_string();
    let mut attrs = Vec::new();
    let rest = parts.next().unwrap_or("");
    let mut s = rest;
    while !s.trim().is_empty() {
        s = s.trim_start();
        let eq = s.find('=').ok_or("attribute without =")?;
        let name = s[..eq].trim().to_string();
        let after = s[eq + 1..].trim_start();
        let quote = after.chars().next().ok_or("attribute without value")?;
        if quote != '"' && quote != '\'' {
            return Err("attribute value must be quoted".into());
        }
        let close = after[1..].find(quote).ok_or("unterminated attribute")? + 1;
        attrs.push((name, unescape(&after[1..close])));
        s = &after[close + 1..];
    }
    Ok((tag, attrs))
}

pub fn parse_template(xml: &str) -> Result<Template, String> {
    let root = parse_xml(xml)?;
    if !root.tag.eq_ignore_ascii_case("SettingsLocationTemplate") {
        return Err(format!("root element is <{}>, want SettingsLocationTemplate", root.tag));
    }
    let mut t = Template::default();
    // Name/ID/Version: first at template level (also inside a
    // suite's Common/Application, first one wins).
    fn walk_meta(n: &Node, t: &mut Template) {
        for c in &n.children {
            match c.tag.to_ascii_lowercase().as_str() {
                "name" if t.name.is_empty() => t.name = c.text.clone(),
                "id" if t.id.is_empty() => t.id = c.text.clone(),
                "version" if t.version == 0 => t.version = c.text.trim().parse().unwrap_or(0),
                "settings" | "registry" | "file" | "processes" | "author" => {}
                _ => walk_meta(c, t),
            }
        }
    }
    walk_meta(&root, &mut t);

    fn walk_settings(n: &Node, t: &mut Template) {
        for c in &n.children {
            match c.tag.to_ascii_lowercase().as_str() {
                "registry" => convert_registry(c, t),
                "file" => convert_file(c, t),
                _ => walk_settings(c, t),
            }
        }
    }
    walk_settings(&root, &mut t);
    Ok(t)
}

fn convert_registry(n: &Node, t: &mut Template) {
    let Some(path_node) = n.child("Path") else {
        t.rejected.push(Rejected { raw: "Registry".into(), reason: "Registry without Path".into() });
        return;
    };
    let raw = path_node.text.trim().to_string();
    match normalize_registry_path(&raw) {
        Ok(path) => {
            let mut setting = RegistrySetting {
                path,
                recursive: path_node.bool_attr("Recursive"),
                names: n.children_named("Name").map(|c| c.text.trim().to_string()).collect(),
                exclude_paths: vec![],
                exclude_names: vec![],
            };
            for ex in n.children_named("Exclude") {
                if let Some(p) = ex.child("Path") {
                    if let Ok(np) = normalize_registry_path(p.text.trim()) {
                        setting.exclude_paths.push(np);
                    }
                }
                setting.exclude_names.extend(ex.children_named("Name").map(|c| c.text.trim().to_string()));
            }
            t.registry.push(setting);
        }
        Err(reason) => t.rejected.push(Rejected { raw, reason }),
    }
}

fn convert_file(n: &Node, t: &mut Template) {
    let path_node = n.child("Path");
    let raw_path = path_node.map(|p| p.text.trim().to_string()).unwrap_or_default();
    let recursive = path_node.map(|p| p.bool_attr("Recursive")).unwrap_or(false);
    let root = n.child("Root");
    let rel: Result<String, String> = match root {
        Some(r) => {
            if let Some(kf) = r.child("KnownFolder") {
                let guid = kf.text.trim();
                if guid.eq_ignore_ascii_case(GUID_ROAMING_APPDATA) {
                    clean_rel(&raw_path)
                } else if guid.eq_ignore_ascii_case(GUID_LOCAL_APPDATA) {
                    Err("KnownFolder LocalAppData is excluded (non-roaming)".into())
                } else {
                    Err(format!("unknown KnownFolder GUID {guid} (fail closed)"))
                }
            } else if let Some(ev) = r.child("EnvironmentVariable") {
                match ev.text.trim().to_ascii_lowercase().as_str() {
                    "appdata" => clean_rel(&raw_path),
                    "localappdata" => Err("EnvironmentVariable LocalAppData is excluded (non-roaming)".into()),
                    // Path under %UserProfile% must itself start
                    // at AppData\Roaming to cross the bridge.
                    "userprofile" => normalize_roaming_literal(&raw_path),
                    "programfiles" | "programfiles(x86)" | "programdata" => {
                        Err("Program Files/ProgramData root is machine-wide".into())
                    }
                    "systemroot" | "windir" => Err("SystemRoot/Windows root is a system path".into()),
                    other => Err(format!("unsupported EnvironmentVariable root {other} (fail closed)")),
                }
            } else if r.child("RegistryEntry").is_some() {
                Err("RegistryEntry file root not resolved by bridge (fail closed)".into())
            } else {
                Err("File Root with no KnownFolder/EnvironmentVariable/RegistryEntry".into())
            }
        }
        None => normalize_roaming_literal(&raw_path),
    };
    match rel {
        Ok(rel) => {
            let mut setting = FileSetting {
                rel,
                recursive,
                masks: n.children_named("FileMask").map(|c| c.text.trim().to_string()).collect(),
                exclude_rels: vec![],
                exclude_masks: vec![],
            };
            for ex in n.children_named("Exclude") {
                if let Some(p) = ex.child("Path") {
                    if let Ok(r) = clean_rel(p.text.trim()) {
                        setting.exclude_rels.push(r);
                    }
                }
                setting.exclude_masks.extend(ex.children_named("FileMask").map(|c| c.text.trim().to_string()));
            }
            t.files.push(setting);
        }
        Err(reason) => t.rejected.push(Rejected {
            raw: if raw_path.is_empty() { "File".into() } else { raw_path },
            reason,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<SettingsLocationTemplate xmlns="https://schemas.microsoft.com/UserExperienceVirtualization/2012/SettingsLocationTemplate">
  <Name>Example App</Name><ID>ExampleApp</ID><Version>3</Version>
  <Processes><Process><Filename>example.exe</Filename></Process></Processes>
  <Settings>
    <Registry><Path Recursive="true">Software\Example\Settings</Path></Registry>
    <Registry><Path>HKCU\Software\Example\Window</Path><Name>Width</Name><Name>Height</Name></Registry>
    <Registry><Path>HKEY_CURRENT_USER\Software\Example\Recent</Path><Name>LastFile</Name></Registry>
    <File><Root><EnvironmentVariable>AppData</EnvironmentVariable></Root>
      <Path Recursive="true">Example</Path><FileMask>*.json</FileMask></File>
    <File><Root><KnownFolder>{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}</KnownFolder></Root>
      <Path>Example\cache.dat</Path></File>
  </Settings>
</SettingsLocationTemplate>"#;

    #[test]
    fn parses_typical_template() {
        let t = parse_template(SAMPLE).unwrap();
        assert_eq!((t.name.as_str(), t.id.as_str(), t.version), ("Example App", "ExampleApp", 3));
        assert_eq!(t.registry.len(), 3);
        assert_eq!(t.registry[0].path, r"HKCU\Software\Example\Settings");
        assert!(t.registry[0].recursive && t.registry[0].names.is_empty());
        assert_eq!(t.registry[1].names, vec!["Width", "Height"]);
        assert_eq!(t.registry[2].path, r"HKCU\Software\Example\Recent");
        assert_eq!(t.files.len(), 2);
        assert_eq!(t.files[0].rel, "Example");
        assert_eq!(t.files[0].masks, vec!["*.json"]);
        assert_eq!(t.files[1].rel, r"Example\cache.dat");
        assert!(t.rejected.is_empty(), "{:?}", t.rejected);
    }

    #[test]
    fn exclusions_fail_closed_with_reasons() {
        let xml = r#"<SettingsLocationTemplate><Name>X</Name><ID>X</ID><Version>1</Version><Settings>
          <Registry><Path>HKLM\Software\Bad</Path></Registry>
          <Registry><Path>HKEY_LOCAL_MACHINE\Software\Bad</Path></Registry>
          <File><Path>C:\Program Files\Bad\a.txt</Path></File>
          <File><Root><EnvironmentVariable>LocalAppData</EnvironmentVariable></Root><Path>Bad</Path></File>
          <File><Path>C:\Users\u\AppData\LocalLow\Bad\a.txt</Path></File>
          <File><Root><EnvironmentVariable>SystemRoot</EnvironmentVariable></Root><Path>System32\a.txt</Path></File>
          <File><Root><KnownFolder>{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}</KnownFolder></Root><Path>Bad</Path></File>
          <File><Path>C:\Users\u\AppData\Roaming\Good\a.txt</Path></File>
        </Settings></SettingsLocationTemplate>"#;
        let t = parse_template(xml).unwrap();
        assert!(t.registry.is_empty());
        assert_eq!(t.files.len(), 1);
        assert_eq!(t.files[0].rel, r"Good\a.txt");
        assert_eq!(t.rejected.len(), 7, "{:?}", t.rejected);
        assert!(t.rejected.iter().all(|r| !r.reason.is_empty()));
    }

    #[test]
    fn traversal_and_bare_hkcu_rejected() {
        assert!(normalize_registry_path("HKCU").is_err());
        assert!(clean_rel(r"..\evil").is_err());
        assert!(clean_rel(r"a\..\..\evil").is_err());
        assert!(normalize_roaming_literal(r"%AppData%\App\cfg").unwrap() == r"App\cfg");
    }

    #[test]
    fn malformed_xml_is_error_not_partial() {
        assert!(parse_template("<SettingsLocationTemplate><Settings></SettingsLocationTemplate>").is_err());
        assert!(parse_template("<NotATemplate/>").is_err());
        assert!(parse_template("not xml at all").is_err());
    }

    #[test]
    fn masks() {
        assert!(mask_matches("*.JSON", "cfg.json"));
        assert!(mask_matches("app?.dat", "app1.dat"));
        assert!(!mask_matches("*.json", "cfg.xml"));
        assert!(mask_matches("*", "anything"));
    }
}
