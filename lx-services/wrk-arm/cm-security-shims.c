/* Own glue: WRK cm key-security closure. Links the real
 * cmse.o (CmpSecurityMethod Set/Query/Assign,
 * CmpSetSecurityDescriptorInfo, CmpQuerySecurityDescriptorInfo,
 * CmpAssignSecurityDescriptor, CmpGetKeySecurity,
 * CmpHiveRootSecurityDescriptor, CmpFreeSecurityDescriptor,
 * CmpInsert/RemoveSecurityCellList, CmpCheckCreateAccess,
 * CmpCheckNotifyAccess, CmpCheckKeyAccess,
 * CmpDoAccessCheckOnSubtree) and real cmsecache.o
 * (CmpInitSecurityCache, CmpRebuildSecurityCache,
 * CmpAddSecurityCellToCache, CmpFindSecurityCellCacheIndex,
 * CmpFindMatchingDescriptorCell, CmpAssignSecurityToKcb,
 * CmpRemoveFromSecurityCache, CmpDestroySecurityCache,
 * CmpSecConvKey) on the proven notify closure. The own
 * duplicates of those helpers in cm-create-shims.c,
 * cm-enum-delete-shims.c, cm-rename-shims.c and
 * cm-notify-shims.c are compiled out with
 * -DRT_CM_SECURITY_REAL in this lane only, as are the loud
 * Se/Rtl security stubs in cm-enum-delete-shims.c and the
 * CmpRebuildSecurityCache stub in wrk-stubs.c.
 *
 * WRK has no CmQueryKeySecurity/CmSetKeySecurity symbols:
 * key security goes through the object security method
 * (CmpSecurityMethod, registered as the key type's
 * SecurityProcedure), reached from NtQuerySecurityObject /
 * NtSetSecurityObject in the Ob layer (not linked).
 * rt_cm_query_key_security / rt_cm_set_key_security mirror
 * that entry: body type validation (wrong type =
 * STATUS_OBJECT_TYPE_MISMATCH, the Ob reference shape),
 * SECURITY_INFORMATION legality (query: OWNER|GROUP|DACL|
 * SACL only; set: plus PROTECTED/UNPROTECTED DACL/SACL;
 * zero or outside bits = STATUS_INVALID_PARAMETER),
 * modification descriptor validation
 * (STATUS_INVALID_SECURITY_DESCR), UserMode denied
 * STATUS_ACCESS_DENIED (no subject token in this membrane,
 * same as prior lanes; no fake grant -- real NT allows
 * UserMode with READ_CONTROL/WRITE_DAC/WRITE_OWNER, that
 * path is NOT wired here), then the real CmpSecurityMethod
 * with the key generic mapping. Deleted keys get the real
 * method's STATUS_KEY_DELETED. A successful set reports
 * REG_NOTIFY_CHANGE_ATTRIBUTES|SECURITY through the real
 * cmnotify.o (the report site the notify lane could only
 * prove negatively). WRK cmhook has no RegNt security
 * callback class (verified in donor cmhook.c/headers), so
 * no pre/post callback fires for security operations;
 * the test asserts that donor shape exactly.
 *
 * Own Se/Rtl pieces, labelled exact (real semantics, no
 * zero placeholders, fail closed):
 *  - RtlCreateSecurityDescriptor / RtlCreateAcl /
 *    RtlAddAccessAllowedAce / RtlGetAce /
 *    RtlSetDaclSecurityDescriptor / RtlInitializeSid /
 *    RtlLengthRequiredSid / RtlSubAuthoritySid /
 *    RtlLengthSecurityDescriptor (self-relative length,
 *    the form every cmse caller stores) / SeLengthSid /
 *    RtlValidSid: field-exact NT shapes, exact failure
 *    statuses (UNKNOWN_REVISION, BUFFER_TOO_SMALL,
 *    ALLOTTED_SPACE_EXCEEDED, INVALID_SID/ACL,
 *    INVALID_SECURITY_DESCR on self-relative set-dacl).
 *  - SeValidSecurityDescriptor: revision, self-relative
 *    offset bounds, SID and ACL/ACE walk validation.
 *    Object ACEs are size-checked only (their SID offset
 *    depends on flags); unknown ACE types are invalid.
 *  - SeQuerySecurityDescriptorInfo: builds the requested
 *    parts as a self-relative descriptor (Owner, Group,
 *    Dacl, Sacl order), control bits carried only for
 *    requested parts, *Length = needed on
 *    STATUS_BUFFER_TOO_SMALL.
 *  - SeSetSecurityDescriptorInfo: merges requested parts
 *    from the modification descriptor (absolute or
 *    self-relative) over the object's current descriptor,
 *    PROTECTED/UNPROTECTED info bits override the stored
 *    protected flags, generic ACE masks are mapped
 *    through the supplied generic mapping, owner set to
 *    NULL is STATUS_INVALID_SECURITY_DESCR, result is a
 *    newly allocated self-relative descriptor (old one
 *    not freed, the cmse contract). No inheritance
 *    propagation to subkeys (real NT does that in the
 *    Ob/Se layer above the security method, not here).
 *  - SeAccessCheck: KernelMode caller granted (real NT
 *    kernel-mode bypass); the membrane kernel subject
 *    marker (SeCaptureSubjectContext in cm-notify-shims.c)
 *    granted as the kernel subject it is; any other
 *    subject has no token SIDs in this membrane, so a
 *    present non-NULL DACL denies STATUS_ACCESS_DENIED
 *    and a NULL/absent DACL grants, both exact for a
 *    subject with no SIDs. No DACL is evaluated against
 *    invented SIDs.
 *  - SeLock/UnlockSubjectContext: token lock, single
 *    thread membrane, nothing to lock.
 *  - ObAssignObjectSecurityDescriptor: membrane bodies
 *    have no object header; the cmse wrapper passes NULL
 *    (security method owns the descriptor), accepted;
 *    non-NULL fails closed STATUS_NOT_IMPLEMENTED.
 *  - rt_cm_security_init: real CmpInitSecurityCache +
 *    cmchek2-shaped security-list walk into the real
 *    cache over the loaded hive (the
 *    hive-load step this membrane otherwise skips), plus
 *    the key type generic mapping (KEY_READ/WRITE/
 *    EXECUTE/ALL_ACCESS) the parse shims leave zeroed.
 *    After this, KCB CachedSecurity is cache-owned
 *    (cm-parse-key-shims.c RT_CM_SECURITY_REAL branch).
 * Donor local/read-only, never committed. Membrane only:
 * not PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

void ExitProcess(unsigned long);
BOOLEAN rt_cm_is_kernel_subject(PSECURITY_SUBJECT_CONTEXT ctx);

/* ---- SID / ACL / SD parsing (own glue) ---- */

static ULONG rt_sid_length(PSID sid) {
    return 8 + 4 * (ULONG)((UCHAR *)sid)[1];
}
static BOOLEAN rt_sid_valid(PSID sid, ULONG avail) {
    UCHAR *s = (UCHAR *)sid;
    if (!sid || avail < 8) return FALSE;
    if (s[0] != SID_REVISION) return FALSE;
    if (s[1] > SID_MAX_SUB_AUTHORITIES) return FALSE;
    if (rt_sid_length(sid) > avail) return FALSE;
    return TRUE;
}
static BOOLEAN rt_acl_valid(PACL acl, ULONG avail) {
    ULONG off;
    USHORT i;
    if (!acl || avail < sizeof(ACL)) return FALSE;
    if (acl->AclRevision < ACL_REVISION1 ||
        acl->AclRevision > ACL_REVISION4)
        return FALSE;
    if (acl->AclSize < sizeof(ACL) || acl->AclSize > avail)
        return FALSE;
    off = sizeof(ACL);
    for (i = 0; i < acl->AceCount; i++) {
        PACE_HEADER ace;
        if (off + sizeof(ACE_HEADER) > acl->AclSize)
            return FALSE;
        ace = (PACE_HEADER)((UCHAR *)acl + off);
        if (ace->AceSize < sizeof(ACE_HEADER) ||
            off + ace->AceSize > acl->AclSize)
            return FALSE;
        if (ace->AceType > 9) return FALSE;
        if (ace->AceType == ACCESS_ALLOWED_ACE_TYPE ||
            ace->AceType == ACCESS_DENIED_ACE_TYPE ||
            ace->AceType == SYSTEM_AUDIT_ACE_TYPE) {
            if (ace->AceSize < 8 + 8) return FALSE;
            if (!rt_sid_valid((PSID)((UCHAR *)ace + 8),
                              ace->AceSize - 8))
                return FALSE;
        }
        off += ace->AceSize;
    }
    return TRUE;
}

typedef struct _RT_SD_PARTS {
    USHORT Control;
    PSID Owner;
    PSID Group;
    PACL Sacl;
    PACL Dacl;
} RT_SD_PARTS;

/* Resolve components of an absolute or self-relative SD.
 * length bounds self-relative offsets when nonzero. */
static BOOLEAN rt_sd_parts(PSECURITY_DESCRIPTOR sd, ULONG length,
                           RT_SD_PARTS *parts) {
    memset(parts, 0, sizeof *parts);
    if (!sd) return FALSE;
    if (((PISECURITY_DESCRIPTOR)sd)->Revision !=
        SECURITY_DESCRIPTOR_REVISION)
        return FALSE;
    parts->Control = ((PISECURITY_DESCRIPTOR)sd)->Control;
    if (parts->Control & SE_SELF_RELATIVE) {
        SECURITY_DESCRIPTOR_RELATIVE *r =
            (SECURITY_DESCRIPTOR_RELATIVE *)sd;
        ULONG offs[4];
        PVOID *dst[4];
        int i;
        if (length && length < sizeof(SECURITY_DESCRIPTOR_RELATIVE))
            return FALSE;
        offs[0] = r->Owner; offs[1] = r->Group;
        offs[2] = r->Sacl;  offs[3] = r->Dacl;
        dst[0] = (PVOID *)&parts->Owner;
        dst[1] = (PVOID *)&parts->Group;
        dst[2] = (PVOID *)&parts->Sacl;
        dst[3] = (PVOID *)&parts->Dacl;
        for (i = 0; i < 4; i++) {
            if (!offs[i]) continue;
            if (offs[i] < sizeof(SECURITY_DESCRIPTOR_RELATIVE))
                return FALSE;
            if (length && offs[i] >= length) return FALSE;
            *dst[i] = (UCHAR *)sd + offs[i];
        }
    } else {
        parts->Owner = ((PISECURITY_DESCRIPTOR)sd)->Owner;
        parts->Group = ((PISECURITY_DESCRIPTOR)sd)->Group;
        parts->Sacl = ((PISECURITY_DESCRIPTOR)sd)->Sacl;
        parts->Dacl = ((PISECURITY_DESCRIPTOR)sd)->Dacl;
    }
    return TRUE;
}
static ULONG rt_part_avail(PSECURITY_DESCRIPTOR sd, ULONG length,
                           PVOID part) {
    if (!length) return 65536;
    if ((UCHAR *)part < (UCHAR *)sd) return 0;
    if ((ULONG)((UCHAR *)part - (UCHAR *)sd) >= length) return 0;
    return length - (ULONG)((UCHAR *)part - (UCHAR *)sd);
}

BOOLEAN SeValidSecurityDescriptor(ULONG length,
                                  PSECURITY_DESCRIPTOR sd) {
    RT_SD_PARTS parts;
    if (!sd || length < sizeof(SECURITY_DESCRIPTOR_RELATIVE))
        return FALSE;
    if (!rt_sd_parts(sd, length, &parts)) return FALSE;
    if (parts.Owner &&
        !rt_sid_valid(parts.Owner,
                      rt_part_avail(sd, length, parts.Owner)))
        return FALSE;
    if (parts.Group &&
        !rt_sid_valid(parts.Group,
                      rt_part_avail(sd, length, parts.Group)))
        return FALSE;
    if ((parts.Control & SE_DACL_PRESENT) && parts.Dacl &&
        !rt_acl_valid(parts.Dacl,
                      rt_part_avail(sd, length, parts.Dacl)))
        return FALSE;
    if ((parts.Control & SE_SACL_PRESENT) && parts.Sacl &&
        !rt_acl_valid(parts.Sacl,
                      rt_part_avail(sd, length, parts.Sacl)))
        return FALSE;
    return TRUE;
}

/* ---- Rtl security primitives (own glue) ---- */

static NTSTATUS rt_RtlCreateSecurityDescriptor(
    PSECURITY_DESCRIPTOR sd, ULONG revision) {
    if (!sd) return STATUS_INVALID_PARAMETER;
    if (revision != SECURITY_DESCRIPTOR_REVISION)
        return STATUS_UNKNOWN_REVISION;
    memset(sd, 0, sizeof(SECURITY_DESCRIPTOR));
    ((PISECURITY_DESCRIPTOR)sd)->Revision =
        SECURITY_DESCRIPTOR_REVISION;
    return STATUS_SUCCESS;
}
static NTSTATUS rt_RtlCreateAcl(PACL acl, ULONG size,
                                ULONG revision) {
    if (!acl) return STATUS_INVALID_PARAMETER;
    if (revision < ACL_REVISION1 || revision > ACL_REVISION4)
        return STATUS_UNKNOWN_REVISION;
    if (size < sizeof(ACL)) return STATUS_BUFFER_TOO_SMALL;
    if (size > 65535) return STATUS_INVALID_PARAMETER;
    acl->AclRevision = (UCHAR)revision;
    acl->Sbz1 = 0;
    acl->AclSize = (USHORT)size;
    acl->AceCount = 0;
    acl->Sbz2 = 0;
    return STATUS_SUCCESS;
}
static NTSTATUS rt_RtlAddAccessAllowedAce(PACL acl, ULONG revision,
                                          ACCESS_MASK mask,
                                          PSID sid) {
    ULONG ace_size, off;
    USHORT i;
    PACCESS_ALLOWED_ACE ace;
    if (!acl || !sid) return STATUS_INVALID_PARAMETER;
    if (revision < ACL_REVISION1 || revision > ACL_REVISION4)
        return STATUS_UNKNOWN_REVISION;
    if (!rt_sid_valid(sid, 65536)) return STATUS_INVALID_SID;
    if (!rt_acl_valid(acl, acl->AclSize)) return STATUS_INVALID_ACL;
    ace_size = (8 + rt_sid_length(sid) + 3) & ~3UL;
    off = sizeof(ACL);
    for (i = 0; i < acl->AceCount; i++)
        off += ((PACE_HEADER)((UCHAR *)acl + off))->AceSize;
    if (off + ace_size > acl->AclSize)
        return STATUS_ALLOTTED_SPACE_EXCEEDED;
    ace = (PACCESS_ALLOWED_ACE)((UCHAR *)acl + off);
    ace->Header.AceType = ACCESS_ALLOWED_ACE_TYPE;
    ace->Header.AceFlags = 0;
    ace->Header.AceSize = (USHORT)ace_size;
    ace->Mask = mask;
    memcpy(&ace->SidStart, sid, rt_sid_length(sid));
    acl->AceCount++;
    return STATUS_SUCCESS;
}
static NTSTATUS rt_RtlGetAce(PACL acl, ULONG index, PVOID *ace) {
    ULONG off;
    if (!acl || !ace) return STATUS_INVALID_PARAMETER;
    if (index >= acl->AceCount) return STATUS_INVALID_PARAMETER;
    off = sizeof(ACL);
    while (index--)
        off += ((PACE_HEADER)((UCHAR *)acl + off))->AceSize;
    *ace = (UCHAR *)acl + off;
    return STATUS_SUCCESS;
}
static NTSTATUS rt_RtlSetDaclSecurityDescriptor(
    PSECURITY_DESCRIPTOR sd, BOOLEAN present, PACL dacl,
    BOOLEAN defaulted) {
    PISECURITY_DESCRIPTOR isd = (PISECURITY_DESCRIPTOR)sd;
    if (!sd) return STATUS_INVALID_PARAMETER;
    if (isd->Control & SE_SELF_RELATIVE)
        return STATUS_INVALID_SECURITY_DESCR;
    if (present) {
        isd->Control |= SE_DACL_PRESENT;
        isd->Dacl = dacl;
        if (defaulted) isd->Control |= SE_DACL_DEFAULTED;
        else isd->Control &= ~SE_DACL_DEFAULTED;
    } else {
        isd->Control &= ~(SE_DACL_PRESENT | SE_DACL_DEFAULTED);
        isd->Dacl = NULL;
    }
    return STATUS_SUCCESS;
}
static NTSTATUS rt_RtlInitializeSid(PSID sid,
                                    PSID_IDENTIFIER_AUTHORITY auth,
                                    UCHAR sub_count) {
    if (!sid || !auth) return STATUS_INVALID_PARAMETER;
    if (sub_count > SID_MAX_SUB_AUTHORITIES)
        return STATUS_INVALID_PARAMETER;
    memset(sid, 0, 8 + 4 * (ULONG)sub_count);
    ((PISID)sid)->Revision = SID_REVISION;
    ((PISID)sid)->SubAuthorityCount = sub_count;
    memcpy(&((PISID)sid)->IdentifierAuthority, auth,
           sizeof(SID_IDENTIFIER_AUTHORITY));
    return STATUS_SUCCESS;
}
static ULONG rt_RtlLengthRequiredSid(ULONG sub_count) {
    return 8 + 4 * sub_count;
}
static PULONG rt_RtlSubAuthoritySid(PSID sid, ULONG index) {
    return &((PISID)sid)->SubAuthority[index];
}
static ULONG rt_RtlLengthSecurityDescriptor(
    PSECURITY_DESCRIPTOR sd) {
    RT_SD_PARTS parts;
    ULONG len = sizeof(SECURITY_DESCRIPTOR_RELATIVE);
    if (!rt_sd_parts(sd, 0, &parts)) return len;
    if (parts.Owner) len += rt_sid_length(parts.Owner);
    if (parts.Group) len += rt_sid_length(parts.Group);
    if ((parts.Control & SE_DACL_PRESENT) && parts.Dacl)
        len += parts.Dacl->AclSize;
    if ((parts.Control & SE_SACL_PRESENT) && parts.Sacl)
        len += parts.Sacl->AclSize;
    return len;
}
/* SeLengthSid is a header macro over the SID count byte. */
BOOLEAN RtlValidSid(PSID sid) { return rt_sid_valid(sid, 65536); }

PVOID __imp_RtlCreateSecurityDescriptor =
    (PVOID)rt_RtlCreateSecurityDescriptor;
PVOID __imp_RtlCreateAcl = (PVOID)rt_RtlCreateAcl;
PVOID __imp_RtlAddAccessAllowedAce =
    (PVOID)rt_RtlAddAccessAllowedAce;
PVOID __imp_RtlGetAce = (PVOID)rt_RtlGetAce;
PVOID __imp_RtlSetDaclSecurityDescriptor =
    (PVOID)rt_RtlSetDaclSecurityDescriptor;
PVOID __imp_RtlInitializeSid = (PVOID)rt_RtlInitializeSid;
PVOID __imp_RtlLengthRequiredSid = (PVOID)rt_RtlLengthRequiredSid;
PVOID __imp_RtlSubAuthoritySid = (PVOID)rt_RtlSubAuthoritySid;
PVOID __imp_RtlLengthSecurityDescriptor =
    (PVOID)rt_RtlLengthSecurityDescriptor;

/* ---- Se query/set (own glue) ---- */

static ULONG rt_acl_part_length(USHORT control, USHORT present_bit,
                                PACL acl) {
    return ((control & present_bit) && acl) ? acl->AclSize : 0;
}

NTSTATUS SeQuerySecurityDescriptorInfo(
    PSECURITY_INFORMATION info, PSECURITY_DESCRIPTOR out,
    PULONG length, PSECURITY_DESCRIPTOR *object_sd) {
    RT_SD_PARTS parts;
    SECURITY_DESCRIPTOR_RELATIVE *r;
    ULONG needed, off;
    if (!info || !length || !object_sd || !*object_sd)
        return STATUS_INVALID_PARAMETER;
    if (*info & ~(OWNER_SECURITY_INFORMATION |
                  GROUP_SECURITY_INFORMATION |
                  DACL_SECURITY_INFORMATION |
                  SACL_SECURITY_INFORMATION))
        return STATUS_INVALID_PARAMETER;
    if (!rt_sd_parts(*object_sd, 0, &parts))
        return STATUS_INVALID_SECURITY_DESCR;
    needed = sizeof(SECURITY_DESCRIPTOR_RELATIVE);
    if ((*info & OWNER_SECURITY_INFORMATION) && parts.Owner)
        needed += rt_sid_length(parts.Owner);
    if ((*info & GROUP_SECURITY_INFORMATION) && parts.Group)
        needed += rt_sid_length(parts.Group);
    if (*info & DACL_SECURITY_INFORMATION)
        needed += rt_acl_part_length(parts.Control,
                                     SE_DACL_PRESENT, parts.Dacl);
    if (*info & SACL_SECURITY_INFORMATION)
        needed += rt_acl_part_length(parts.Control,
                                     SE_SACL_PRESENT, parts.Sacl);
    if (*length < needed) {
        *length = needed;
        return STATUS_BUFFER_TOO_SMALL;
    }
    if (!out) return STATUS_INVALID_PARAMETER;
    memset(out, 0, needed);
    r = (SECURITY_DESCRIPTOR_RELATIVE *)out;
    r->Revision = SECURITY_DESCRIPTOR_REVISION;
    r->Control = SE_SELF_RELATIVE;
    off = sizeof(SECURITY_DESCRIPTOR_RELATIVE);
    if (*info & OWNER_SECURITY_INFORMATION) {
        r->Control |= parts.Control & SE_OWNER_DEFAULTED;
        if (parts.Owner) {
            r->Owner = off;
            memcpy((UCHAR *)out + off, parts.Owner,
                   rt_sid_length(parts.Owner));
            off += rt_sid_length(parts.Owner);
        }
    }
    if (*info & GROUP_SECURITY_INFORMATION) {
        r->Control |= parts.Control & SE_GROUP_DEFAULTED;
        if (parts.Group) {
            r->Group = off;
            memcpy((UCHAR *)out + off, parts.Group,
                   rt_sid_length(parts.Group));
            off += rt_sid_length(parts.Group);
        }
    }
    if (*info & DACL_SECURITY_INFORMATION) {
        r->Control |= parts.Control &
            (SE_DACL_PRESENT | SE_DACL_DEFAULTED |
             SE_DACL_AUTO_INHERITED | SE_DACL_PROTECTED);
        if ((parts.Control & SE_DACL_PRESENT) && parts.Dacl) {
            r->Dacl = off;
            memcpy((UCHAR *)out + off, parts.Dacl,
                   parts.Dacl->AclSize);
            off += parts.Dacl->AclSize;
        }
    }
    if (*info & SACL_SECURITY_INFORMATION) {
        r->Control |= parts.Control &
            (SE_SACL_PRESENT | SE_SACL_DEFAULTED |
             SE_SACL_AUTO_INHERITED | SE_SACL_PROTECTED);
        if ((parts.Control & SE_SACL_PRESENT) && parts.Sacl) {
            r->Sacl = off;
            memcpy((UCHAR *)out + off, parts.Sacl,
                   parts.Sacl->AclSize);
            off += parts.Sacl->AclSize;
        }
    }
    *length = needed;
    return STATUS_SUCCESS;
}

static VOID rt_map_generic_acl(PACL acl, PGENERIC_MAPPING mapping) {
    ULONG off;
    USHORT i;
    if (!acl || !mapping) return;
    off = sizeof(ACL);
    for (i = 0; i < acl->AceCount; i++) {
        PACE_HEADER ace = (PACE_HEADER)((UCHAR *)acl + off);
        if (ace->AceType == ACCESS_ALLOWED_ACE_TYPE ||
            ace->AceType == ACCESS_DENIED_ACE_TYPE ||
            ace->AceType == SYSTEM_AUDIT_ACE_TYPE) {
            PACCESS_MASK mask =
                (PACCESS_MASK)((UCHAR *)ace + sizeof(ACE_HEADER));
            ACCESS_MASK m = *mask;
            if (m & GENERIC_READ) m |= mapping->GenericRead;
            if (m & GENERIC_WRITE) m |= mapping->GenericWrite;
            if (m & GENERIC_EXECUTE) m |= mapping->GenericExecute;
            if (m & GENERIC_ALL) m |= mapping->GenericAll;
            m &= ~(GENERIC_READ | GENERIC_WRITE |
                   GENERIC_EXECUTE | GENERIC_ALL);
            *mask = m;
        }
        off += ace->AceSize;
    }
}

NTSTATUS SeSetSecurityDescriptorInfo(
    PVOID object_type, PSECURITY_INFORMATION info,
    PSECURITY_DESCRIPTOR modification,
    PSECURITY_DESCRIPTOR *object_sd, POOL_TYPE pool,
    PGENERIC_MAPPING mapping) {
    RT_SD_PARTS old_parts, mod_parts, new_parts;
    SECURITY_DESCRIPTOR_RELATIVE *r;
    PSECURITY_DESCRIPTOR result;
    ULONG needed, off;
    (void)object_type;
    if (!info || !modification || !object_sd || !*object_sd)
        return STATUS_INVALID_PARAMETER;
    if (*info & ~(OWNER_SECURITY_INFORMATION |
                  GROUP_SECURITY_INFORMATION |
                  DACL_SECURITY_INFORMATION |
                  SACL_SECURITY_INFORMATION |
                  PROTECTED_DACL_SECURITY_INFORMATION |
                  PROTECTED_SACL_SECURITY_INFORMATION |
                  UNPROTECTED_DACL_SECURITY_INFORMATION |
                  UNPROTECTED_SACL_SECURITY_INFORMATION))
        return STATUS_INVALID_PARAMETER;
    if (!rt_sd_parts(*object_sd, 0, &old_parts) ||
        !rt_sd_parts(modification, 0, &mod_parts))
        return STATUS_INVALID_SECURITY_DESCR;
    new_parts = old_parts;
    if (*info & OWNER_SECURITY_INFORMATION) {
        if (!mod_parts.Owner)
            return STATUS_INVALID_SECURITY_DESCR;
        new_parts.Owner = mod_parts.Owner;
        new_parts.Control = (USHORT)(
            (new_parts.Control & ~SE_OWNER_DEFAULTED) |
            (mod_parts.Control & SE_OWNER_DEFAULTED));
    }
    if (*info & GROUP_SECURITY_INFORMATION) {
        new_parts.Group = mod_parts.Group;
        new_parts.Control = (USHORT)(
            (new_parts.Control & ~SE_GROUP_DEFAULTED) |
            (mod_parts.Control & SE_GROUP_DEFAULTED));
    }
    if (*info & DACL_SECURITY_INFORMATION) {
        new_parts.Dacl = mod_parts.Dacl;
        /* PROTECTED/AUTO_INHERITED are preserved from the
         * object unless the PROTECTED/UNPROTECTED info
         * bits below say otherwise; the modification
         * descriptor's copies are ignored. */
        new_parts.Control = (USHORT)(
            (new_parts.Control &
             ~(SE_DACL_PRESENT | SE_DACL_DEFAULTED)) |
            (mod_parts.Control &
             (SE_DACL_PRESENT | SE_DACL_DEFAULTED)));
    }
    if (*info & SACL_SECURITY_INFORMATION) {
        new_parts.Sacl = mod_parts.Sacl;
        new_parts.Control = (USHORT)(
            (new_parts.Control &
             ~(SE_SACL_PRESENT | SE_SACL_DEFAULTED)) |
            (mod_parts.Control &
             (SE_SACL_PRESENT | SE_SACL_DEFAULTED)));
    }
    if (*info & PROTECTED_DACL_SECURITY_INFORMATION)
        new_parts.Control |= SE_DACL_PROTECTED;
    if (*info & UNPROTECTED_DACL_SECURITY_INFORMATION)
        new_parts.Control &= ~SE_DACL_PROTECTED;
    if (*info & PROTECTED_SACL_SECURITY_INFORMATION)
        new_parts.Control |= SE_SACL_PROTECTED;
    if (*info & UNPROTECTED_SACL_SECURITY_INFORMATION)
        new_parts.Control &= ~SE_SACL_PROTECTED;
    needed = sizeof(SECURITY_DESCRIPTOR_RELATIVE);
    if (new_parts.Owner) needed += rt_sid_length(new_parts.Owner);
    if (new_parts.Group) needed += rt_sid_length(new_parts.Group);
    needed += rt_acl_part_length(new_parts.Control,
                                 SE_DACL_PRESENT, new_parts.Dacl);
    needed += rt_acl_part_length(new_parts.Control,
                                 SE_SACL_PRESENT, new_parts.Sacl);
    result = (PSECURITY_DESCRIPTOR)ExAllocatePoolWithTag(
        pool, needed, 'dSeR');
    if (!result) return STATUS_INSUFFICIENT_RESOURCES;
    memset(result, 0, needed);
    r = (SECURITY_DESCRIPTOR_RELATIVE *)result;
    r->Revision = SECURITY_DESCRIPTOR_REVISION;
    r->Control = (USHORT)(new_parts.Control | SE_SELF_RELATIVE);
    off = sizeof(SECURITY_DESCRIPTOR_RELATIVE);
    if (new_parts.Owner) {
        r->Owner = off;
        memcpy((UCHAR *)result + off, new_parts.Owner,
               rt_sid_length(new_parts.Owner));
        off += rt_sid_length(new_parts.Owner);
    }
    if (new_parts.Group) {
        r->Group = off;
        memcpy((UCHAR *)result + off, new_parts.Group,
               rt_sid_length(new_parts.Group));
        off += rt_sid_length(new_parts.Group);
    }
    if ((new_parts.Control & SE_DACL_PRESENT) && new_parts.Dacl) {
        r->Dacl = off;
        memcpy((UCHAR *)result + off, new_parts.Dacl,
               new_parts.Dacl->AclSize);
        if (*info & DACL_SECURITY_INFORMATION)
            rt_map_generic_acl((PACL)((UCHAR *)result + off),
                               mapping);
        off += new_parts.Dacl->AclSize;
    }
    if ((new_parts.Control & SE_SACL_PRESENT) && new_parts.Sacl) {
        r->Sacl = off;
        memcpy((UCHAR *)result + off, new_parts.Sacl,
               new_parts.Sacl->AclSize);
        if (*info & SACL_SECURITY_INFORMATION)
            rt_map_generic_acl((PACL)((UCHAR *)result + off),
                               mapping);
        off += new_parts.Sacl->AclSize;
    }
    *object_sd = result;
    return STATUS_SUCCESS;
}

/* ---- Se access check / subject lock (own glue) ---- */

VOID SeLockSubjectContext(PSECURITY_SUBJECT_CONTEXT ctx) {
    (void)ctx;
}
VOID SeUnlockSubjectContext(PSECURITY_SUBJECT_CONTEXT ctx) {
    (void)ctx;
}

BOOLEAN SeAccessCheck(PSECURITY_DESCRIPTOR sd,
                      PSECURITY_SUBJECT_CONTEXT subject,
                      BOOLEAN subject_locked,
                      ACCESS_MASK desired,
                      ACCESS_MASK previously_granted,
                      PPRIVILEGE_SET *privileges,
                      PGENERIC_MAPPING mapping,
                      KPROCESSOR_MODE mode,
                      PACCESS_MASK granted, PNTSTATUS status) {
    RT_SD_PARTS parts;
    ACCESS_MASK want = desired;
    (void)subject_locked;
    if (privileges) *privileges = NULL;
    if (mapping) {
        if (want & GENERIC_READ) want |= mapping->GenericRead;
        if (want & GENERIC_WRITE) want |= mapping->GenericWrite;
        if (want & GENERIC_EXECUTE) want |= mapping->GenericExecute;
        if (want & GENERIC_ALL) want |= mapping->GenericAll;
        want &= ~(GENERIC_READ | GENERIC_WRITE |
                  GENERIC_EXECUTE | GENERIC_ALL);
    }
    if (mode == KernelMode || rt_cm_is_kernel_subject(subject)) {
        *granted = previously_granted | want;
        *status = STATUS_SUCCESS;
        return TRUE;
    }
    if (!rt_sd_parts(sd, 0, &parts)) {
        *granted = previously_granted;
        *status = STATUS_INVALID_SECURITY_DESCR;
        return FALSE;
    }
    if (!(parts.Control & SE_DACL_PRESENT) || !parts.Dacl) {
        *granted = previously_granted | want;
        *status = STATUS_SUCCESS;
        return TRUE;
    }
    /* No token SIDs exist in this membrane: no ACE can match
     * this subject, so a present DACL grants nothing. */
    *granted = previously_granted;
    *status = STATUS_ACCESS_DENIED;
    return FALSE;
}

NTSTATUS ObAssignObjectSecurityDescriptor(
    PVOID object, PSECURITY_DESCRIPTOR sd, POOL_TYPE pool) {
    (void)object; (void)pool;
    if (sd) return STATUS_NOT_IMPLEMENTED;
    return STATUS_SUCCESS;
}

/* ---- init + Nt-shaped wrappers (own glue) ---- */

static GENERIC_MAPPING rt_key_generic_mapping = {
    KEY_READ, KEY_WRITE, KEY_EXECUTE, KEY_ALL_ACCESS
};

BOOLEAN rt_cm_security_init(PCMHIVE cmhive) {
    PHHIVE hive = &cmhive->Hive;
    PCM_KEY_NODE root;
    HCELL_INDEX anchor, next, last = 0;
    ULONG guard = 0;
    CmpKeyObjectType->TypeInfo.GenericMapping =
        rt_key_generic_mapping;
    CmpKeyObjectType->TypeInfo.PoolType = PagedPool;
    CmpInitSecurityCache(cmhive);
    /* Initial cache build mirrors cmchek2.c
     * CmpValidateHiveSecurityDescriptors (not linked):
     * walk the circular security-cell list from the root,
     * Blink-check, SeValidSecurityDescriptor, real
     * CmpAddSecurityCellToCache(BuildUp=TRUE), then real
     * CmpAdjustSecurityCacheSize. CmpRebuildSecurityCache
     * is the refresh path and assumes a populated cache
     * (PreviousCount>0); calling it empty faults in the
     * donor's reusable-cell search, so it is not the
     * load-time entry. Fail closed on any inconsistency;
     * no self-heal SD reset in this membrane. */
    if (!HvIsCellAllocated(hive, hive->BaseBlock->RootCell))
        return FALSE;
    root = (PCM_KEY_NODE)HvGetCell(hive,
                                   hive->BaseBlock->RootCell);
    if (!root) return FALSE;
    anchor = next = root->Security;
    HvReleaseCell(hive, hive->BaseBlock->RootCell);
    do {
        PCM_KEY_SECURITY cell;
        if (++guard > 1000000) return FALSE;
        if (!HvIsCellAllocated(hive, next)) return FALSE;
        cell = (PCM_KEY_SECURITY)HvGetCell(hive, next);
        if (!cell) return FALSE;
        if (cell->Signature != CM_KEY_SECURITY_SIGNATURE) {
            HvReleaseCell(hive, next);
            return FALSE;
        }
        if (next != anchor && cell->Blink != last) {
            HvReleaseCell(hive, next);
            return FALSE;
        }
        if (!SeValidSecurityDescriptor(cell->DescriptorLength,
                                       &cell->Descriptor)) {
            HvReleaseCell(hive, next);
            return FALSE;
        }
        last = next;
        next = cell->Flink;
        HvReleaseCell(hive, last);
        if (!NT_SUCCESS(CmpAddSecurityCellToCache(cmhive, last,
                                                  TRUE, NULL)))
            return FALSE;
    } while (next != anchor);
    CmpAdjustSecurityCacheSize(cmhive);
    return TRUE;
}

ULONG rt_cm_security_cache_count(PCMHIVE cmhive) {
    return cmhive->SecurityCount;
}

NTSTATUS rt_cm_query_key_security(PVOID object,
                                  SECURITY_INFORMATION info,
                                  PSECURITY_DESCRIPTOR out,
                                  PULONG length,
                                  KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    PSECURITY_DESCRIPTOR object_sd = NULL;
    if (!body || !length) return STATUS_INVALID_PARAMETER;
    if (body->Type != KEY_BODY_TYPE)
        return STATUS_OBJECT_TYPE_MISMATCH;
    if (!body->KeyControlBlock) return STATUS_INVALID_PARAMETER;
    if (info == 0 ||
        (info & ~(OWNER_SECURITY_INFORMATION |
                  GROUP_SECURITY_INFORMATION |
                  DACL_SECURITY_INFORMATION |
                  SACL_SECURITY_INFORMATION)))
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmpSecurityMethod(object, QuerySecurityDescriptor,
                             &info, out, length, &object_sd,
                             PagedPool, &rt_key_generic_mapping);
}

NTSTATUS rt_cm_set_key_security(PVOID object,
                                SECURITY_INFORMATION info,
                                PSECURITY_DESCRIPTOR modification,
                                ULONG modification_length,
                                KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    PSECURITY_DESCRIPTOR object_sd = NULL;
    if (!body || !modification) return STATUS_INVALID_PARAMETER;
    if (body->Type != KEY_BODY_TYPE)
        return STATUS_OBJECT_TYPE_MISMATCH;
    if (!body->KeyControlBlock) return STATUS_INVALID_PARAMETER;
    if (info == 0 ||
        (info & ~(OWNER_SECURITY_INFORMATION |
                  GROUP_SECURITY_INFORMATION |
                  DACL_SECURITY_INFORMATION |
                  SACL_SECURITY_INFORMATION |
                  PROTECTED_DACL_SECURITY_INFORMATION |
                  PROTECTED_SACL_SECURITY_INFORMATION |
                  UNPROTECTED_DACL_SECURITY_INFORMATION |
                  UNPROTECTED_SACL_SECURITY_INFORMATION)))
        return STATUS_INVALID_PARAMETER;
    if (!SeValidSecurityDescriptor(modification_length,
                                   modification))
        return STATUS_INVALID_SECURITY_DESCR;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmpSecurityMethod(object, SetSecurityDescriptor,
                             &info, modification, NULL, &object_sd,
                             PagedPool, &rt_key_generic_mapping);
}
