/* Own glue: security/notify/free shims so the real WRK
 * cmparse2.o (CmpDoCreate/CmpDoCreateChild) links and runs in
 * container Wine, plus rt_cm_set_value: own set-value glue over
 * the real cmvalue.o primitives (CmpSetValueDataNew,
 * CmpAddValueToList, CmpFreeValueData) and cmname.o CmpCopyName.
 * CmSetValueKey/cmapi.o itself is NOT linked (80-symbol closure);
 * this is the smallest real slice, labelled as such.
 *
 * Membrane semantics, exact:
 *  - CmpCheckCreateAccess: KernelMode caller granted its desired
 *    + additional access; UserMode denied STATUS_ACCESS_DENIED.
 *    No DACL is evaluated here (no subject token exists in this
 *    membrane), so no fake UserMode grant.
 *  - SeAssignSecurity: inherits by copying the parent's
 *    self-relative descriptor (length parsed from its SID/ACL
 *    offsets); an explicit non-self-relative descriptor fails
 *    closed STATUS_NOT_IMPLEMENTED. No ACL inheritance editing.
 *  - CmpAssignSecurityDescriptorWrapper: allocates a real 'ks'
 *    security cell in the hive, points the node at it, and
 *    builds the KCB CachedSecurity copy. It does not insert the
 *    cell into the hive security-cell list (no dedup/refcount
 *    sharing across keys in this membrane).
 *  - CmpReportNotify: counts calls; no notify blocks can be
 *    registered in this membrane, so nothing is delivered.
 *  - CmpFreeKeyByCell: frees the security cell (if any) and the
 *    key cell; subkey-index unlink is not done (only reached on
 *    create failure paths before/without a successful add).
 *  - rt_cm_set_value limits (membrane, not NT): value name
 *    >1024 bytes or data >1MiB -> STATUS_INVALID_PARAMETER;
 *    UserMode -> STATUS_ACCESS_DENIED; deleted KCB ->
 *    STATUS_KEY_DELETED. Existing-value update frees old
 *    external data and stores new data via the real primitives.
 * Donor local/read-only, never committed. Membrane only: not PC
 * proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

void ExitProcess(unsigned long);
VOID ObDereferenceObjectDeferDelete(PVOID object);
/* Direct push-lock entry points: the ExAcquirePushLock* macros
 * inline KeEnterCriticalRegion (KTHREAD via gs:0x188, absent
 * under Wine); own glue takes the lock without it. The real
 * cmparse2.o still enters critical regions internally, so the
 * test installs a fake KTHREAD pointer at gs:0x188 around
 * CmpParseKey calls (saved/restored, membrane only). */


static ULONG rt_notify_count;
static ULONG rt_free_key_by_cell_count;
ULONG rt_cm_notify_count(void) { return rt_notify_count; }
ULONG rt_cm_free_key_by_cell_count(void) {
    return rt_free_key_by_cell_count;
}

/* CMHIVE fields HvInitializeHive does not set (real CmLoadHive
 * does): ViewLock guarded mutex (Count=1 = unowned) and the
 * list heads. Without ViewLock, HvpReleaseCellMapped faults
 * in KeAcquireGuardedMutex(NULL) on the first cell allocation. */
void GetSystemTimeAsFileTime(void*);
/* KeQuerySystemTime is a macro reading the kernel shared-data
 * page (0xfffff78000000014), unmapped under Wine. The create
 * build shadows amd64.h in its own OUT dir and redefines the
 * macro to this: real current FILETIME from kernel32. */
VOID rt_ke_query_system_time(PVOID current) {
    GetSystemTimeAsFileTime(current);
}

VOID rt_cm_init_cmhive(PCMHIVE cmhive) {
    ULONG i;
    PKGUARDED_MUTEX view_lock =
        (PKGUARDED_MUTEX)ExAllocatePoolWithTag(0, sizeof(KGUARDED_MUTEX),
                                               0x4d5452);
    memset(view_lock, 0, sizeof(KGUARDED_MUTEX));
    view_lock->Count = 1;
    cmhive->ViewLock = view_lock;
    /* NotifyList is NULL-terminated in the donor (cmnotify.c
     * walks Flink to NULL, CmpNotifyChangeKey inserts with
     * Flink=NULL at the tail), not a circular list head. */
    cmhive->NotifyList.Flink = NULL;
    cmhive->NotifyList.Blink = NULL;
    InitializeListHead(&cmhive->HiveList);
    InitializeListHead(&cmhive->LRUViewListHead);
    InitializeListHead(&cmhive->PinViewListHead);
    InitializeListHead(&cmhive->TrustClassEntry);
    /* Donor cminit.c init; real CmCompressKey walks/inserts
     * these remap lists (move/compress lane). */
    InitializeListHead(&cmhive->KcbConvertListHead);
    InitializeListHead(&cmhive->KnodeConvertListHead);
    for (i = 0; i < CmpSecHashTableSize; i++)
        InitializeListHead(&cmhive->SecurityHash[i]);
}

static PVOID rt_alloc2(ULONG n) {
    return ExAllocatePoolWithTag(0, n ? n : 1, 0x4d5452);
}
static VOID rt_free2(PVOID p) { if (p) ExFreePoolWithTag(p, 0x4d5452); }

/* Length of a self-relative security descriptor, parsed from
 * its component offsets. 0 if not self-relative / malformed. */
static ULONG rt_sd_length(PSECURITY_DESCRIPTOR sd) {
    SECURITY_DESCRIPTOR_RELATIVE *r =
        (SECURITY_DESCRIPTOR_RELATIVE *)sd;
    ULONG offs[4], len = sizeof(SECURITY_DESCRIPTOR_RELATIVE), i;
    if (!sd) return 0;
    if (!(r->Control & SE_SELF_RELATIVE)) return 0;
    offs[0] = r->Owner; offs[1] = r->Group;
    offs[2] = r->Sacl;  offs[3] = r->Dacl;
    for (i = 0; i < 4; i++) {
        ULONG end;
        if (!offs[i]) continue;
        if (offs[i] < sizeof(SECURITY_DESCRIPTOR_RELATIVE) ||
            offs[i] > 65536) return 0;
        if (i < 2) { /* SID: revision, subauth count, 6 auth, subs */
            UCHAR *sid = (UCHAR *)sd + offs[i];
            end = offs[i] + 8 + 4 * (ULONG)sid[1];
        } else {     /* ACL: revision, sbz, size(USHORT), count... */
            USHORT *acl = (USHORT *)((UCHAR *)sd + offs[i]);
            if (acl[1] < 8) return 0;
            end = offs[i] + acl[1];
        }
        if (end > len) len = end;
    }
    return len;
}

#ifndef RT_CM_SECURITY_REAL
/* Security lane links real cmse.o CmpCheckCreateAccess. */
BOOLEAN CmpCheckCreateAccess(PUNICODE_STRING name,
                             PSECURITY_DESCRIPTOR desc,
                             PACCESS_STATE access,
                             KPROCESSOR_MODE mode,
                             ACCESS_MASK additional,
                             PNTSTATUS status) {
    (void)name; (void)desc;
    if (mode == KernelMode) {
        access->PreviouslyGrantedAccess |=
            access->RemainingDesiredAccess | additional;
        access->RemainingDesiredAccess = 0;
        *status = STATUS_SUCCESS;
        return TRUE;
    }
    *status = STATUS_ACCESS_DENIED;
    return FALSE;
}

#endif /* RT_CM_SECURITY_REAL */

NTSTATUS SeAssignSecurity(PSECURITY_DESCRIPTOR parent,
                          PSECURITY_DESCRIPTOR explicit_desc,
                          PSECURITY_DESCRIPTOR *new_desc,
                          BOOLEAN container,
                          PSECURITY_SUBJECT_CONTEXT subject,
                          PGENERIC_MAPPING mapping,
                          POOL_TYPE pool) {
    PSECURITY_DESCRIPTOR src = explicit_desc ? explicit_desc : parent;
    ULONG len;
    (void)container; (void)subject; (void)mapping; (void)pool;
    *new_desc = NULL;
    len = rt_sd_length(src);
    if (!len) return STATUS_NOT_IMPLEMENTED;
    *new_desc = (PSECURITY_DESCRIPTOR)rt_alloc2(len);
    if (!*new_desc) return STATUS_INSUFFICIENT_RESOURCES;
    memcpy(*new_desc, src, len);
    return STATUS_SUCCESS;
}
NTSTATUS SeDeassignSecurity(PSECURITY_DESCRIPTOR *desc) {
    if (desc && *desc) { rt_free2(*desc); *desc = NULL; }
    return STATUS_SUCCESS;
}

#ifndef RT_CM_SECURITY_REAL
/* Security lane links real cmse.o wrapper. */
NTSTATUS CmpAssignSecurityDescriptorWrapper(
    PVOID object, PSECURITY_DESCRIPTOR desc) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    PCM_KEY_CONTROL_BLOCK kcb;
    PCM_KEY_NODE node;
    PCM_KEY_SECURITY ks;
    PCM_KEY_SECURITY_CACHE cache;
    HCELL_INDEX cell;
    ULONG len, storage;
    if (!body || !body->KeyControlBlock) return STATUS_INVALID_PARAMETER;
    kcb = body->KeyControlBlock;
    len = rt_sd_length(desc);
    if (!len) return STATUS_NOT_IMPLEMENTED;
    node = (PCM_KEY_NODE)HvGetCell(kcb->KeyHive, kcb->KeyCell);
    if (!node) return STATUS_INSUFFICIENT_RESOURCES;
    storage = HvGetCellType(kcb->KeyCell);
    cell = HvAllocateCell(kcb->KeyHive,
                          FIELD_OFFSET(CM_KEY_SECURITY, Descriptor) + len,
                          storage, kcb->KeyCell);
    if (cell == HCELL_NIL) return STATUS_INSUFFICIENT_RESOURCES;
    ks = (PCM_KEY_SECURITY)HvGetCell(kcb->KeyHive, cell);
    if (!ks) { HvFreeCell(kcb->KeyHive, cell);
               return STATUS_INSUFFICIENT_RESOURCES; }
    ks->Signature = CM_KEY_SECURITY_SIGNATURE;
    ks->Reserved = 0;
    ks->Flink = cell;
    ks->Blink = cell;
    ks->ReferenceCount = 1;
    ks->DescriptorLength = len;
    memcpy(&ks->Descriptor, desc, len);
    HvReleaseCell(kcb->KeyHive, cell);
    if (!HvMarkCellDirty(kcb->KeyHive, kcb->KeyCell, FALSE)) {
        HvFreeCell(kcb->KeyHive, cell);
        return STATUS_NO_LOG_SPACE;
    }
    node->Security = cell;
    HvReleaseCell(kcb->KeyHive, kcb->KeyCell);
    cache = (PCM_KEY_SECURITY_CACHE)rt_alloc2(
        sizeof(CM_KEY_SECURITY_CACHE) + len);
    if (!cache) return STATUS_INSUFFICIENT_RESOURCES;
    memset(cache, 0, sizeof(CM_KEY_SECURITY_CACHE) + len);
    cache->Cell = cell;
    cache->DescriptorLength = len;
    memcpy(&cache->Descriptor, desc, len);
    rt_free2(kcb->CachedSecurity);
    kcb->CachedSecurity = cache;
    return STATUS_SUCCESS;
}

#endif /* RT_CM_SECURITY_REAL */

#ifndef RT_CM_NOTIFY_REAL
/* Notify lane defines RT_CM_NOTIFY_REAL and links the real
 * cmnotify.o CmpReportNotify instead of this counting stub. */
VOID CmpReportNotify(PCM_KEY_CONTROL_BLOCK kcb, PHHIVE hive,
                     HCELL_INDEX cell, ULONG mask) {
    (void)kcb; (void)hive; (void)cell; (void)mask;
    rt_notify_count++;
}
#endif /* RT_CM_NOTIFY_REAL */

#ifndef RT_CM_FREEKEY_REAL
/* Enum/delete lane defines RT_CM_FREEKEY_REAL and links the
 * real cmtredel.o CmpFreeKeyByCell (parent unlink + value/
 * security free) instead of this create-failure-path shim. */
NTSTATUS CmpFreeKeyByCell(PHHIVE hive, HCELL_INDEX cell, BOOLEAN unlink) {
    PCM_KEY_NODE node;
    (void)unlink;
    rt_free_key_by_cell_count++;
    node = (PCM_KEY_NODE)HvGetCell(hive, cell);
    if (!node) return STATUS_INVALID_PARAMETER;
    if (node->Security != HCELL_NIL) {
        HCELL_INDEX sec = node->Security;
        node->Security = HCELL_NIL;
        HvReleaseCell(hive, cell);
        HvFreeCell(hive, sec);
    } else {
        HvReleaseCell(hive, cell);
    }
    HvFreeCell(hive, cell);
    return STATUS_SUCCESS;
}
#endif /* RT_CM_FREEKEY_REAL */

LONG_PTR FASTCALL ObfDereferenceObject(PVOID object) {
    ObDereferenceObjectDeferDelete(object);
    return 0;
}

/* Set (create or replace) a value on an open key body, in the
 * loaded hive, via real cmvalue/cmname primitives. */
NTSTATUS rt_cm_set_value(PVOID object, PUNICODE_STRING name,
                         ULONG type, PVOID data, ULONG size,
                         KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    PCM_KEY_CONTROL_BLOCK kcb;
    PHHIVE hive;
    PCM_KEY_NODE node;
    HCELL_INDEX existing, value_cell;
    PCM_KEY_VALUE value;
    ULONG storage;
    NTSTATUS status = STATUS_SUCCESS;
    if (!body || body->Type != KEY_BODY_TYPE || !body->KeyControlBlock)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (!name || name->Length > 1024 || size > 1024 * 1024 ||
        (size && !data))
        return STATUS_INVALID_PARAMETER;
    kcb = body->KeyControlBlock;
    if (kcb->Delete) return STATUS_KEY_DELETED;
    hive = kcb->KeyHive;
    storage = HvGetCellType(kcb->KeyCell);

    CmpLockRegistryExclusive();
    ExfAcquirePushLockShared(&((PCMHIVE)hive)->FlusherLock);
    node = (PCM_KEY_NODE)HvGetCell(hive, kcb->KeyCell);
    if (!node) { status = STATUS_INSUFFICIENT_RESOURCES; goto out; }
    if (!HvMarkCellDirty(hive, kcb->KeyCell, FALSE)) {
        status = STATUS_NO_LOG_SPACE; goto out;
    }
    existing = CmpFindValueByName(hive, node, name);
    if (existing != HCELL_NIL) {
        value = (PCM_KEY_VALUE)HvGetCell(hive, existing);
        if (!value) { status = STATUS_INSUFFICIENT_RESOURCES; goto out; }
        if (!HvMarkCellDirty(hive, existing, FALSE)) {
            status = STATUS_NO_LOG_SPACE; goto out;
        }
        if (!(value->DataLength & CM_KEY_VALUE_SPECIAL_SIZE) &&
            value->Data != HCELL_NIL)
            CmpFreeValueData(hive, value->Data, value->DataLength);
        if (size > CM_KEY_VALUE_SMALL) {
            status = CmpSetValueDataNew(hive, data, size, storage,
                                        existing, &value->Data);
            if (!NT_SUCCESS(status)) goto out;
            value->DataLength = size;
        } else {
            ULONG temp = 0;
            if (size) memcpy(&temp, data, size);
            value->Data = (HCELL_INDEX)temp;
            value->DataLength = size + CM_KEY_VALUE_SPECIAL_SIZE;
        }
        value->Type = type;
        HvReleaseCell(hive, existing);
    } else {
        ULONG index = node->ValueList.Count;
        if (node->ValueList.Count != 0 &&
            !HvMarkCellDirty(hive, node->ValueList.List, FALSE)) {
            status = STATUS_NO_LOG_SPACE; goto out;
        }
        value_cell = HvAllocateCell(hive, CmpHKeyValueSize(hive, name),
                                    storage, HCELL_NIL);
        if (value_cell == HCELL_NIL) {
            status = STATUS_INSUFFICIENT_RESOURCES; goto out;
        }
        value = (PCM_KEY_VALUE)HvGetCell(hive, value_cell);
        if (!value) {
            HvFreeCell(hive, value_cell);
            status = STATUS_INSUFFICIENT_RESOURCES; goto out;
        }
        value->Signature = CM_KEY_VALUE_SIGNATURE;
        value->NameLength = CmpCopyName(hive, value->Name, name);
        value->Flags = (value->NameLength < name->Length)
                           ? VALUE_COMP_NAME : 0;
        value->Spare = 0;
        if (size > CM_KEY_VALUE_SMALL) {
            status = CmpSetValueDataNew(hive, data, size, storage,
                                        value_cell, &value->Data);
            if (!NT_SUCCESS(status)) {
                HvFreeCell(hive, value_cell); goto out;
            }
            value->DataLength = size;
        } else {
            ULONG temp = 0;
            if (size) memcpy(&temp, data, size);
            value->Data = (HCELL_INDEX)temp;
            value->DataLength = size + CM_KEY_VALUE_SPECIAL_SIZE;
        }
        value->Type = type;
        HvReleaseCell(hive, value_cell);
        status = CmpAddValueToList(hive, value_cell, index, storage,
                                    &node->ValueList);
        if (!NT_SUCCESS(status)) {
            CmpFreeValue(hive, value_cell);
            status = STATUS_INSUFFICIENT_RESOURCES; goto out;
        }
    }
    if (node->MaxValueNameLen < name->Length) {
        node->MaxValueNameLen = name->Length;
        kcb->KcbMaxValueNameLen = (USHORT)name->Length;
    }
    if (node->MaxValueDataLen < size) {
        node->MaxValueDataLen = size;
        kcb->KcbMaxValueDataLen = size;
    }
    kcb->ValueCache.Count = node->ValueList.Count;
    kcb->ValueCache.ValueList = (ULONG_PTR)node->ValueList.List;
    HvReleaseCell(hive, kcb->KeyCell);
    node = NULL;
    CmpReportNotify(kcb, hive, kcb->KeyCell, REG_NOTIFY_CHANGE_LAST_SET);
    status = STATUS_SUCCESS;
out:
    if (node) HvReleaseCell(hive, kcb->KeyCell);
    ExfReleasePushLock(&((PCMHIVE)hive)->FlusherLock);
    CmpUnlockRegistry();
    return status;
}
