use rustytree_mdop_weave::*;
use std::collections::BTreeMap;
use std::fs;

fn main() {
    // Container proof, membrane: manifest loads, isolated view,
    // UE-V round-trip between two roots. MED-V/RAIL dropped.
    let manifest = "\
name=WordPad
id={11111111-2222-3333-4444-555555555555}
version=1.0
entry=C:\\Program Files\\WordPad\\wordpad.exe
file=C:\\Program Files\\WordPad\\wordpad.exe:0:409600
file=C:\\Program Files\\WordPad\\help.chm:1:2097152
opaque=C:\\Program Files\\WordPad\\plugins
reg=HKEY_CURRENT_USER\\Software\\WordPad\\Theme=Olive
shortcut=Programs\\WordPad
fta=.rtf
setting=theme=classic
";
    let m = parse_manifest(manifest).expect("manifest");
    let user = BTreeMap::from([("theme".into(), "olive".into())]);
    assert_eq!(effective_settings(&m, &BTreeMap::new(), &user)["theme"], "olive");
    println!(
        "APPV: PASS (membrane) package={} files={} launch_bytes={} shortcuts={} fta={}",
        m.name,
        m.files.len(),
        launch_bytes(&m),
        m.shortcuts.len(),
        m.file_type_associations.len()
    );

    let base = std::env::temp_dir().join(format!("mdop-proof-{}", std::process::id()));
    let (a, b, store) = (base.join("root-a"), base.join("root-b"), base.join("store"));
    fs::create_dir_all(a.join("AppData/Roaming/WordPad")).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(
        a.join("registry.txt"),
        "HKEY_CURRENT_USER\\Software\\WordPad\\Theme=Olive\n",
    )
    .unwrap();
    fs::write(a.join("AppData/Roaming/WordPad/prefs.ini"), "font=Tahoma\n").unwrap();
    let t = SettingsTemplate {
        app: "WordPad".into(),
        registry_keys: vec!["HKEY_CURRENT_USER\\Software\\WordPad\\Theme".into()],
        roaming_files: vec!["WordPad/prefs.ini".into()],
        apply_on: "start".into(),
    };
    let captured = capture_settings(&t, "Mikal Walton", &a, &store).expect("capture");
    let applied = apply_settings(&t, "Mikal Walton", &store, &b).expect("apply");
    assert_eq!(captured, 2);
    assert_eq!(applied, 2);
    println!("UEV: PASS (membrane) captured={captured} applied={applied} profile=Mikal Walton");

    fs::remove_dir_all(&base).ok();
}
