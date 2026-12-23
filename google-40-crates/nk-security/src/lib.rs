#![no_std]

use nk_ntabi::NtStatus;
use nk_pod::Pod;

pub const SID_MAX_SUB_AUTHORITIES: usize = 8;
pub const MAX_TOKEN_GROUPS: usize = 16;
pub const MAX_ACL_ACES: usize = 32;

/// 32-bit Windows `ACCESS_MASK` bitflags.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessMask(pub u32);

unsafe impl Pod for AccessMask {}

impl AccessMask {
    pub const NONE: Self = Self(0x0000_0000);
    pub const DELETE: Self = Self(0x0001_0000);
    pub const READ_CONTROL: Self = Self(0x0002_0000);
    pub const WRITE_DAC: Self = Self(0x0004_0000);
    pub const WRITE_OWNER: Self = Self(0x0008_0000);
    pub const SYNCHRONIZE: Self = Self(0x0010_0000);
    pub const STANDARD_RIGHTS_ALL: Self = Self(0x001F_0000);
    pub const GENERIC_ALL: Self = Self(0x1000_0000);
    pub const GENERIC_EXECUTE: Self = Self(0x2000_0000);
    pub const GENERIC_WRITE: Self = Self(0x4000_0000);
    pub const GENERIC_READ: Self = Self(0x8000_0000);
    pub const MAXIMUM_ALLOWED: Self = Self(0x0200_0000);

    #[inline]
    pub const fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Generic-to-specific access mapping (`GENERIC_MAPPING`).
#[derive(Debug, Clone, Copy)]
pub struct GenericMapping {
    pub generic_read: AccessMask,
    pub generic_write: AccessMask,
    pub generic_execute: AccessMask,
    pub generic_all: AccessMask,
}

impl GenericMapping {
    pub const fn map(&self, mask: AccessMask) -> AccessMask {
        let mut out = mask.0 & 0x00FF_FFFF;
        if (mask.0 & AccessMask::GENERIC_READ.0) != 0 {
            out |= self.generic_read.0;
        }
        if (mask.0 & AccessMask::GENERIC_WRITE.0) != 0 {
            out |= self.generic_write.0;
        }
        if (mask.0 & AccessMask::GENERIC_EXECUTE.0) != 0 {
            out |= self.generic_execute.0;
        }
        if (mask.0 & AccessMask::GENERIC_ALL.0) != 0 {
            out |= self.generic_all.0;
        }
        AccessMask(out)
    }
}

/// Windows Security Identifier (`SID`), e.g. `S-1-5-18` (LocalSystem) or `S-1-5-32-544` (Administrators).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sid {
    pub revision: u8,
    pub sub_authority_count: u8,
    pub identifier_authority: [u8; 6],
    pub sub_authorities: [u32; SID_MAX_SUB_AUTHORITIES],
}

impl Sid {
    pub const fn new(authority: u8, subs: &[u32]) -> Self {
        let mut arr = [0u32; SID_MAX_SUB_AUTHORITIES];
        let count = if subs.len() > SID_MAX_SUB_AUTHORITIES {
            SID_MAX_SUB_AUTHORITIES
        } else {
            subs.len()
        };
        let mut i = 0;
        while i < count {
            arr[i] = subs[i];
            i += 1;
        }
        Self {
            revision: 1,
            sub_authority_count: count as u8,
            identifier_authority: [0, 0, 0, 0, 0, authority],
            sub_authorities: arr,
        }
    }

    /// `S-1-1-0` (Everyone / World)
    pub const fn everyone() -> Self {
        Self::new(1, &[0])
    }

    /// `S-1-5-18` (NT AUTHORITY\SYSTEM)
    pub const fn local_system() -> Self {
        Self::new(5, &[18])
    }

    /// `S-1-5-32-544` (BUILTIN\Administrators)
    pub const fn administrators() -> Self {
        Self::new(5, &[32, 544])
    }

    /// `S-1-5-21-1000-1000-1000-1001` (Default interactive user)
    pub const fn default_user() -> Self {
        Self::new(5, &[21, 1000, 1000, 1000, 1001])
    }
}

/// Access Control Entry (`ACE`) inside a Discretionary ACL (`DACL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ace {
    AccessAllowed { sid: Sid, mask: AccessMask },
    AccessDenied { sid: Sid, mask: AccessMask },
}

/// Discretionary Access Control List (`ACL`).
#[derive(Debug, Clone, Copy)]
pub struct Acl {
    pub aces: [Option<Ace>; MAX_ACL_ACES],
    pub count: usize,
}

impl Acl {
    pub const fn empty() -> Self {
        Self {
            aces: [None; MAX_ACL_ACES],
            count: 0,
        }
    }

    pub fn add_ace(&mut self, ace: Ace) -> Result<(), NtStatus> {
        if self.count >= MAX_ACL_ACES {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        self.aces[self.count] = Some(ace);
        self.count += 1;
        Ok(())
    }
}

/// Windows `SECURITY_DESCRIPTOR` (`SD`).
#[derive(Debug, Clone, Copy)]
pub struct SecurityDescriptor {
    pub owner: Sid,
    pub group: Sid,
    pub dacl: Option<Acl>,
}

impl SecurityDescriptor {
    /// Permissive default SD granting `GENERIC_ALL` to `LocalSystem`, `Administrators`, and `Everyone`.
    pub const fn permissive_default() -> Self {
        let mut dacl = Acl::empty();
        dacl.aces[0] = Some(Ace::AccessAllowed {
            sid: Sid::local_system(),
            mask: AccessMask::GENERIC_ALL,
        });
        dacl.aces[1] = Some(Ace::AccessAllowed {
            sid: Sid::administrators(),
            mask: AccessMask::GENERIC_ALL,
        });
        dacl.aces[2] = Some(Ace::AccessAllowed {
            sid: Sid::everyone(),
            mask: AccessMask::GENERIC_ALL,
        });
        dacl.count = 3;

        Self {
            owner: Sid::administrators(),
            group: Sid::administrators(),
            dacl: Some(dacl),
        }
    }
}

/// Windows NT Privilege Bitmask (`LUID` well-known privileges 2..=35).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivilegeSet(pub u64);

impl PrivilegeSet {
    pub const NONE: Self = Self(0);
    pub const SE_CREATE_TOKEN: u32 = 2;
    pub const SE_ASSIGN_PRIMARY_TOKEN: u32 = 3;
    pub const SE_LOCK_MEMORY: u32 = 4;
    pub const SE_INCREASE_QUOTA: u32 = 5;
    pub const SE_TCB: u32 = 7;
    pub const SE_SECURITY: u32 = 8;
    pub const SE_TAKE_OWNERSHIP: u32 = 9;
    pub const SE_LOAD_DRIVER: u32 = 10;
    pub const SE_SYSTEMTIME: u32 = 12;
    pub const SE_BACKUP: u32 = 17;
    pub const SE_RESTORE: u32 = 18;
    pub const SE_SHUTDOWN: u32 = 19;
    pub const SE_DEBUG: u32 = 20;
    pub const SE_IMPERSONATE: u32 = 29;
    pub const SE_CREATE_GLOBAL: u32 = 30;

    #[inline]
    pub const fn has(self, priv_luid: u32) -> bool {
        if priv_luid >= 64 {
            false
        } else {
            (self.0 & (1u64 << priv_luid)) != 0
        }
    }

    #[inline]
    pub const fn with(self, priv_luid: u32) -> Self {
        if priv_luid >= 64 {
            self
        } else {
            Self(self.0 | (1u64 << priv_luid))
        }
    }

    pub const fn admin_defaults() -> Self {
        Self::NONE
            .with(Self::SE_DEBUG)
            .with(Self::SE_IMPERSONATE)
            .with(Self::SE_CREATE_GLOBAL)
            .with(Self::SE_ASSIGN_PRIMARY_TOKEN)
            .with(Self::SE_INCREASE_QUOTA)
            .with(Self::SE_LOAD_DRIVER)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenType {
    Primary,
    Impersonation,
}

/// NT Access Token (`TOKEN`) attached to an `EPROCESS` or impersonating `ETHREAD`.
#[derive(Debug, Clone, Copy)]
pub struct Token {
    pub token_type: TokenType,
    pub session_id: u32,
    pub user: Sid,
    pub groups: [Option<Sid>; MAX_TOKEN_GROUPS],
    pub group_count: usize,
    pub enabled_privileges: PrivilegeSet,
}

impl Token {
    pub const fn system_token(session_id: u32) -> Self {
        let mut groups = [None; MAX_TOKEN_GROUPS];
        groups[0] = Some(Sid::administrators());
        groups[1] = Some(Sid::everyone());
        Self {
            token_type: TokenType::Primary,
            session_id,
            user: Sid::local_system(),
            groups,
            group_count: 2,
            enabled_privileges: PrivilegeSet(u64::MAX),
        }
    }

    pub const fn default_admin_user(session_id: u32) -> Self {
        let mut groups = [None; MAX_TOKEN_GROUPS];
        groups[0] = Some(Sid::administrators());
        groups[1] = Some(Sid::everyone());
        Self {
            token_type: TokenType::Primary,
            session_id,
            user: Sid::default_user(),
            groups,
            group_count: 2,
            enabled_privileges: PrivilegeSet::admin_defaults(),
        }
    }

    pub fn matches_sid(&self, sid: &Sid) -> bool {
        if &self.user == sid {
            return true;
        }
        for grp in self.groups[..self.group_count].iter().flatten() {
            if grp == sid {
                return true;
            }
        }
        false
    }
}

/// `SeAccessCheck`: evaluates `desired_access` against `sd` using `token` and `mapping`.
pub fn se_access_check(
    sd: &SecurityDescriptor,
    token: &Token,
    desired_access: AccessMask,
    mapping: &GenericMapping,
) -> Result<AccessMask, NtStatus> {
    let mapped_desired = mapping.map(desired_access);

    // Owner implicitly receives READ_CONTROL and WRITE_DAC
    let mut implicit_owner_rights = 0u32;
    if token.matches_sid(&sd.owner) {
        implicit_owner_rights |= AccessMask::READ_CONTROL.0 | AccessMask::WRITE_DAC.0;
    }

    // No DACL (NULL DACL) grants full requested access per NT specification
    let Some(dacl) = &sd.dacl else {
        return Ok(mapped_desired);
    };

    let mut remaining = mapped_desired.0 & !implicit_owner_rights;
    let mut granted = mapped_desired.0 & implicit_owner_rights;

    for ace in dacl.aces[..dacl.count].iter().flatten() {
        match ace {
            Ace::AccessDenied { sid, mask } => {
                if token.matches_sid(sid) {
                    let mapped_ace = mapping.map(*mask).0;
                    if (remaining & mapped_ace) != 0 {
                        return Err(NtStatus::STATUS_ACCESS_DENIED);
                    }
                }
            }
            Ace::AccessAllowed { sid, mask } => {
                if token.matches_sid(sid) {
                    let mapped_ace = mapping.map(*mask).0;
                    granted |= remaining & mapped_ace;
remaining &= !mapped_ace;
if remaining == 0 {
return Ok(AccessMask(granted));
}
}
}
}
}
if remaining == 0 {
Ok(AccessMask(granted))
} else {
Err(NtStatus::STATUS_ACCESS_DENIED)
}
}

