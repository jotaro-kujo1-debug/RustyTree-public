use fence_root::plan;

#[test]
fn box_layout_matches_sandboxie_shape() {
    let p = plan("mikal", "oldgame", 1, "/home/mikal/.rustytree/boxes").unwrap();
    assert_eq!(p.file_root, "/home/mikal/.rustytree/boxes/mikal/oldgame");
    assert_eq!(p.hive_file, "/home/mikal/.rustytree/boxes/mikal/oldgame/RegHive");
    assert_eq!(p.key_root, r"\REGISTRY\USER\RustyTree_mikal_oldgame");
    assert_eq!(p.ipc_root, r"\RustyTree\mikal\oldgame\Session_1");
    assert!(p.object_dirs.contains(&p.ipc_root));
    let r = p.render();
    assert!(r.contains("trap ZwLoadKey/ZwUnloadKey nk=implemented"));
    assert!(r.contains("trap KeServiceDescriptorTable nk=absent"));
    assert!(r.contains("trap FltRegisterFilter nk=absent"));
    assert!(r.contains("trap ZwCreateDirectoryObject nk=partial"));
    assert!(r.contains("trap SeFilterToken nk=partial"));
    assert_eq!(p.gaps().len(), 7);
}

#[test]
fn escapes_fail_closed() {
    for bad in ["..", "a/b", r"a\b", "", "a:b", "%USER%"] {
        assert!(plan(bad, "box", 1, "/tmp/x").is_err(), "user {bad:?}");
        assert!(plan("mikal", bad, 1, "/tmp/x").is_err(), "box {bad:?}");
    }
    assert!(plan("mikal", "box", 0, "/tmp/x").is_err());
    assert!(plan("mikal", "box", 1, "/tmp/../etc").is_err());
    assert!(plan("mikal", "box", 1, "").is_err());
}
