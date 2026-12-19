//! Stitch: Wine executes, Rust wrapper catches STATUS_NOT_IMPLEMENTED,
//! NK answers. Fused from boundary-arms/wrappers (donor fuse route).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub session: u32,
    pub integrity_rid: u32,
    pub epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(u32), // NTSTATUS
    NotImplemented,
}

pub fn finish_semantics(principal: &Principal, verdict: Verdict) -> u32 {
    if principal.session == 0 {
        return 0xC000_0022; // STATUS_ACCESS_DENIED, fail closed
    }
    match verdict {
        Verdict::Allow => 0,
        Verdict::Deny(status) => status,
        Verdict::NotImplemented => 0xC000_0002,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_zero_fails_closed() {
        let p = Principal { session: 0, integrity_rid: 0, epoch: 1 };
        assert_eq!(finish_semantics(&p, Verdict::Allow), 0xC000_0022);
    }
    #[test]
    fn session_one_allow() {
        let p = Principal { session: 1, integrity_rid: 16384, epoch: 1 };
        assert_eq!(finish_semantics(&p, Verdict::Allow), 0);
    }
}

/// Only STATUS_NOT_IMPLEMENTED wakes the stitch. Half-working FIXME
/// paths stay in Wine untouched.
pub fn stitch_wakes(ntstatus: u32) -> bool {
    ntstatus == 0xC000_0002
}

#[cfg(test)]
mod stitch_tests {
    use super::*;
    #[test]
    fn only_not_implemented_wakes() {
        assert!(stitch_wakes(0xC000_0002));
        assert!(!stitch_wakes(0));
        assert!(!stitch_wakes(0xC000_0022));
    }
}
