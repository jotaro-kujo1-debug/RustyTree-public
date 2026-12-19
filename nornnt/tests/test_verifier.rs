//! Verifier tests: invariants approve good decisions, reject bad ones.

use nornnt::{ApiEvent, NornDecision, Verifier};

fn event() -> ApiEvent {
    ApiEvent::new("NtCreateMutant", &[0, 0x1000, 0, 0], 1234, 0)
}

#[test]
fn empty_verifier_approves_everything() {
    let v = Verifier::new();
    let e = event();
    assert!(v.check(&e, &NornDecision::PassThrough));
    assert!(v.check(&e, &NornDecision::Synthesize(42)));
}

#[test]
fn no_zero_handle_rejects_synthesize_zero() {
    let mut v = Verifier::new();
    v.add(Verifier::no_zero_handle());
    let e = event();
    assert!(v.check(&e, &NornDecision::Synthesize(42)));
    assert!(!v.check(&e, &NornDecision::Synthesize(0)));
    assert_eq!(v.failed(&e, &NornDecision::Synthesize(0)), vec!["no-zero-handle"]);
}

#[test]
fn no_cross_subsystem_reroute() {
    let mut v = Verifier::new();
    v.add(Verifier::no_cross_subsystem_reroute("sync"));
    let e = event();
    assert!(v.check(&e, &NornDecision::Reroute("sync")));
    assert!(!v.check(&e, &NornDecision::Reroute("mem")));
}

#[test]
fn custom_invariant_never_modify_security_descriptor_arg() {
    // For NtCreateMutant, args[1] is the ObjectAttributes pointer, which
    // carries the security descriptor. A Norn must never rewrite it.
    let mut v = Verifier::new();
    v.add(nornnt::verifier::Invariant::new(
        "no-security-descriptor-rewrite",
        |event, decision| match decision {
            NornDecision::ModifyArgs(new_args) => {
                new_args.get(1) == event.args.get(1)
            }
            _ => true,
        },
    ));
    let e = event();
    // Rewriting args[0] (access) is fine; rewriting args[1] is not.
    assert!(v.check(&e, &NornDecision::ModifyArgs(vec![0x1F0001, 0x1000, 0, 0])));
    assert!(!v.check(&e, &NornDecision::ModifyArgs(vec![0, 0x2000, 0, 0])));
}
