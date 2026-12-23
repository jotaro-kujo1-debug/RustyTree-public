//! Per-app windows, WinApps shape: each Windows app launches as its
//! own KDE window via FreeRDP RemoteApp against the pod's fixed
//! loopback RDP port. Shape/idea from WinApps (per-app RemoteApp
//! windows, menu entries); no WinApps code copied.
//!
//! Config (no credentials in code, ever):
//!   ~/.config/rustytree-bridge/bridge.conf   key=value lines:
//!     user=<windows user>            (required to launch)
//!     freerdp=<binary>               (default: xfreerdp)
//!     rdp=127.0.0.1:8005             (loopback enforced)
//!   ~/.config/rustytree-bridge/apps.conf     one app per line:
//!     Name | C:\path\to\app.exe | icon-name
//! Password: $RT_BRIDGE_PASSWORD if set, else FreeRDP prompts.
//! Keyring integration is NOT wired yet; that placeholder is named
//! honestly rather than faked.

use std::path::PathBuf;

pub const DEFAULT_RDP: &str = "127.0.0.1:8005";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub exe: String,
    pub icon: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub user: Option<String>,
    pub freerdp: String,
    pub rdp: String,
    pub dir: PathBuf,
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = std::env::var("RT_BRIDGE_CONFIG") {
        return PathBuf::from(d);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config/rustytree-bridge")
}

pub fn load_config() -> Config {
    let dir = config_dir();
    let mut cfg = Config {
        user: None,
        freerdp: "xfreerdp".to_string(),
        rdp: DEFAULT_RDP.to_string(),
        dir: dir.clone(),
    };
    if let Ok(text) = std::fs::read_to_string(dir.join("bridge.conf")) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                match (k.trim(), v.trim()) {
                    ("user", v) if !v.is_empty() => cfg.user = Some(v.to_string()),
                    ("freerdp", v) if !v.is_empty() => cfg.freerdp = v.to_string(),
                    ("rdp", v) if !v.is_empty() => cfg.rdp = v.to_string(),
                    _ => {}
                }
            }
        }
    }
    cfg
}

/// Built-in starter apps, used when no apps.conf exists yet. These
/// are manifest entries only; nothing is claimed installed.
pub fn default_apps() -> Vec<App> {
    vec![
        App { name: "Notepad".into(), exe: r"C:\Windows\System32\notepad.exe".into(), icon: "accessories-text-editor".into() },
        App { name: "Paint".into(), exe: r"C:\Windows\System32\mspaint.exe".into(), icon: "applications-graphics".into() },
        App { name: "File Explorer".into(), exe: r"C:\Windows\explorer.exe".into(), icon: "system-file-manager".into() },
        App { name: "Command Prompt".into(), exe: r"C:\Windows\System32\cmd.exe".into(), icon: "utilities-terminal".into() },
    ]
}

pub fn parse_apps(text: &str) -> Vec<App> {
    let mut apps = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').map(|p| p.trim()).collect();
        if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            apps.push(App {
                name: parts[0].to_string(),
                exe: parts[1].to_string(),
                icon: parts.get(2).filter(|s| !s.is_empty()).unwrap_or(&"application-x-executable").to_string(),
            });
        }
    }
    apps
}

pub fn load_apps(cfg: &Config) -> Vec<App> {
    match std::fs::read_to_string(cfg.dir.join("apps.conf")) {
        Ok(text) => {
            let apps = parse_apps(&text);
            if apps.is_empty() { default_apps() } else { apps }
        }
        Err(_) => default_apps(),
    }
}

pub fn find_app<'a>(apps: &'a [App], query: &str) -> Option<&'a App> {
    apps.iter().find(|a| a.name.eq_ignore_ascii_case(query))
}

/// FreeRDP RemoteApp argv. Loopback is enforced by the caller via
/// rt_pod::is_loopback; here we refuse to build for non-loopback too.
pub fn remoteapp_argv(cfg: &Config, app: &App) -> Result<Vec<String>, String> {
    let host = cfg.rdp.rsplit_once(':').map(|(h, _)| h).unwrap_or(&cfg.rdp);
    if !matches!(host.trim_matches(|c| c == '[' || c == ']'), "127.0.0.1" | "::1" | "localhost") {
        return Err(format!("REFUSED: RDP address {} is not loopback. Nothing launched.", cfg.rdp));
    }
    let user = cfg.user.as_deref().ok_or_else(|| {
        "REFUSED: no Windows user configured. Set user=<name> in bridge.conf. Nothing launched.".to_string()
    })?;
    let mut argv = vec![
        cfg.freerdp.clone(),
        format!("/v:{}", cfg.rdp),
        format!("/u:{user}"),
        format!("/app:program:{}", app.exe),
        format!("/wm-class:rustytree-{}", slug(&app.name)),
        "/cert:ignore".to_string(),
        "+clipboard".to_string(),
    ];
    // Password only from the environment, never from a file in the
    // repo and never hardcoded. Absent = FreeRDP prompts in its own
    // window. Keyring lookup is a named TODO, not a fake.
    if let Ok(pw) = std::env::var("RT_BRIDGE_PASSWORD") {
        if !pw.is_empty() {
            argv.push(format!("/p:{pw}"));
        }
    }
    Ok(argv)
}

pub fn slug(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

/// .desktop entry that launches through rt-bridge, so the guard and
/// loopback checks run on every menu click too.
pub fn desktop_entry(app: &App, bridge_bin: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={} (RustyTree)\nExec={} launch \"{}\"\nIcon={}\nCategories=Utility;\nTerminal=false\n",
        app.name, bridge_bin, app.name, app.icon
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config { user: Some("mikal".into()), freerdp: "xfreerdp".into(), rdp: DEFAULT_RDP.into(), dir: PathBuf::from("/nonexistent") }
    }

    #[test]
    fn parse_manifest() {
        let apps = parse_apps("# c\nNotepad | C:\\Windows\\System32\\notepad.exe | editor\nBad line\nPaint|C:\\mspaint.exe|\n");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].icon, "editor");
        assert_eq!(apps[1].icon, "application-x-executable");
    }

    #[test]
    fn argv_shape_loopback() {
        let app = &default_apps()[0];
        let argv = remoteapp_argv(&cfg(), app).unwrap();
        assert!(argv.iter().any(|a| a == "/v:127.0.0.1:8005"));
        assert!(argv.iter().any(|a| a.starts_with("/app:program:")));
        assert!(!argv.iter().any(|a| a.contains("0.0.0.0")));
    }

    #[test]
    fn argv_refuses_non_loopback_and_no_user() {
        let app = &default_apps()[0];
        let mut c = cfg();
        c.rdp = "0.0.0.0:8005".into();
        assert!(remoteapp_argv(&c, app).is_err());
        let mut c = cfg();
        c.user = None;
        assert!(remoteapp_argv(&c, app).is_err());
    }

    #[test]
    fn desktop_entry_shape() {
        let e = desktop_entry(&default_apps()[0], "/home/mikal/.local/bin/rt-bridge");
        assert!(e.contains("Name=Notepad (RustyTree)"));
        assert!(e.contains("launch \"Notepad\""));
    }
}
