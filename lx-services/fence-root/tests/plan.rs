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

#[test]
fn arm_establishes_ordered_and_unwinds_on_partial_failure() {
    let p = fence_root::plan("mikal", "oldgame", 1, "/tmp/profile").unwrap();
    let payload = fence_root::encode_arm_request(&p).unwrap();
    let mut arm = fence_root::StubNkArm::default();
    let r = arm.establish(&payload).unwrap();
    assert!(r.established);
    assert_eq!(r.steps.iter().map(|s| s.name).collect::<Vec<_>>(),
        vec!["mount", "dirs", "symlinks", "tag", "token"]);
    assert_eq!(r.steps[1].nk_status, "partial");
    assert_eq!(r.steps[4].nk_status, "partial");
    // Duplicate mount fails closed, unwinds nothing new.
    let r2 = arm.establish(&payload).unwrap();
    assert!(!r2.established && !r2.steps[0].ok);

    // Fault at token: prior four unwind in reverse, state clean.
    let mut arm2 = fence_root::StubNkArm { fail_at: Some("token"), ..Default::default() };
    let r3 = arm2.establish(&payload).unwrap();
    assert!(!r3.established);
    assert_eq!(r3.unwound, vec!["untag", "remove-symlinks", "remove-dirs", "unload-hive"]);
    assert!(arm2.mounted.is_empty() && arm2.dirs.is_empty() && arm2.tags.is_empty());

    // Bad payloads fail closed.
    assert!(arm2.establish(b"").is_err());
    assert!(arm2.establish(&[9,0,0,0,65]).is_err());
}
