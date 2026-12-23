/* Own glue: executive/Ob/Se/KCB-cache shims so the real WRK
 * cmparse.o (CmpParseKey/CmpDoOpen/CmpCacheLookup) links and runs
 * in container Wine. Single-threaded membrane semantics, real
 * where feasible:
 *  - KCB cache: real hash table (CmpCacheTable), ConvKey chain
 *    (37*parent+upcase), NameBlock (uppercase, uncompressed),
 *    refcounts, parent references, fake-key ExtFlag, hash
 *    insert/remove, cleanup frees nameblock/hint/parent ref.
 *  - Registry lock: real shared-depth counter, balanced
 *    acquire/release, underflow is a loud failure.
 *  - ObCreateObject: zeroed body allocation, type checked.
 *    ObCheckObjectAccess: KernelMode caller granted its desired
 *    access; UserMode denied STATUS_ACCESS_DENIED (no security
 *    descriptor exists in this membrane, so no fake grant).
 *  - Callbacks: by default CmpCallBackCount is 0, so the stub
 *    CmpCallCallBacks returns SUCCESS with none registered and
 *    fails closed STATUS_NOT_IMPLEMENTED if any were. With
 *    RT_CM_CALLBACK_REAL the real cmhook.o provides
 *    CmpCallCallBacks/CmpCallBackCount and the stub is compiled
 *    out (cm-callback-shims.c supplies the Ex primitives).
 *  - Create: by default CmpDoCreate/CmpDoCreateChild fail closed
 *    STATUS_NOT_IMPLEMENTED (read-only parse membrane). With
 *    RT_CM_CREATE_REAL the real cmparse2.o provides them and
 *    cm-create-shims.c provides the security/notify/free shims;
 *    no fake create success either way.
 *  - CachedSecurity: filled from the node's real in-hive 'ks'
 *    security cell (descriptor copied), so CmpDoCreate's parent
 *    descriptor is the hive's own, not invented.
 *  - Delayed close: not implemented; KCBs clean up immediately
 *    at refcount 0 (DelayedCloseIndex stays at the not-queued
 *    sentinel), so no negative-cache retention across opens.
 *  - SeSinglePrivilegeCheck: KernelMode TRUE (donor), UserMode
 *    FALSE (no token here, no fake grant).
 * Donor local/read-only, never committed. Membrane only: not PC
 * proof, not NK guest proof. */
#include "cmp.h"
#undef ObCreateObject

void *VirtualAlloc(void*, unsigned long long, unsigned long, unsigned long);
int VirtualFree(void*, unsigned long long, unsigned long);
void ExitProcess(unsigned long);
unsigned long GetCurrentProcessId(void);

#define RT_HASH_SIZE 64
#define RT_NOT_DELAYED_CLOSE 0xFFF

ULONG CmpHashTableSize = RT_HASH_SIZE;
PCM_KEY_HASH_TABLE_ENTRY CmpCacheTable;
#ifndef RT_CM_CALLBACK_REAL
ULONG CmpCallBackCount;
#endif
BOOLEAN CmpNoMasterCreates = TRUE;
ERESOURCE CmpRegistryLock;
EX_PUSH_LOCK CmpHiveListHeadLock;
static LONG rt_registry_depth;
static CMHIVE rt_master_hive;
PCMHIVE CmpMasterHive = &rt_master_hive;
/* Sized for CmpKeyObjectType->TypeInfo field reads in
 * cmparse2.o (GenericMapping/PoolType); zeroed, membrane only. */
static unsigned char rt_key_object_type_storage[1024];
POBJECT_TYPE CmpKeyObjectType = (POBJECT_TYPE)&rt_key_object_type_storage;
static WCHAR rt_symlink_name[] = L"SymbolicLinkValue";
UNICODE_STRING CmSymbolicLinkValueName = {
    sizeof(rt_symlink_name) - sizeof(WCHAR),
    sizeof(rt_symlink_name), rt_symlink_name };
LUID SeBackupPrivilege = { 17, 0 };
LUID SeRestorePrivilege = { 18, 0 };

void rt_cm_parse_init(void) {
    if (!CmpCacheTable)
        CmpCacheTable = (PCM_KEY_HASH_TABLE_ENTRY)
            VirtualAlloc(0, RT_HASH_SIZE * sizeof(CM_KEY_HASH_TABLE_ENTRY),
                         0x3000, 4);
}
LONG rt_cm_registry_lock_depth(void) { return rt_registry_depth; }

void DbgBreakPoint(void) { ExitProcess(3); }

VOID CmpLockRegistry(VOID) { rt_registry_depth++; }
VOID CmpLockRegistryExclusive(VOID) { rt_registry_depth++; }
VOID CmpUnlockRegistry(VOID) {
    if (--rt_registry_depth < 0) ExitProcess(4);
}
ULONG ExIsResourceAcquiredSharedLite(PERESOURCE r) {
    (void)r; return rt_registry_depth > 0 ? 1 : 0;
}

static PVOID rt_alloc(ULONG n) {
    return ExAllocatePoolWithTag(0, n ? n : 1, 0x4d5452);
}
static VOID rt_free(PVOID p) { if (p) ExFreePoolWithTag(p, 0x4d5452); }

VOID InitializeKCBKeyBodyList(PCM_KEY_CONTROL_BLOCK kcb) {
    InitializeListHead(&kcb->KeyBodyListHead);
    kcb->KeyBodyArray[0] = kcb->KeyBodyArray[1] = NULL;
    kcb->KeyBodyArray[2] = kcb->KeyBodyArray[3] = NULL;
}

VOID EnlistKeyBodyWithKCB(PCM_KEY_BODY body, ULONG mode) {
    PCM_KEY_CONTROL_BLOCK kcb = body->KeyControlBlock;
    ULONG i;
    (void)mode;
    for (i = 0; i < CMP_LOCK_FREE_KEY_BODY_ARRAY_SIZE; i++)
        if (!kcb->KeyBodyArray[i]) { kcb->KeyBodyArray[i] = body; return; }
    InsertTailList(&kcb->KeyBodyListHead, &body->KeyBodyList);
}
static VOID rt_unlist_key_body(PCM_KEY_BODY body) {
    PCM_KEY_CONTROL_BLOCK kcb = body->KeyControlBlock;
    ULONG i;
    for (i = 0; i < CMP_LOCK_FREE_KEY_BODY_ARRAY_SIZE; i++)
        if (kcb->KeyBodyArray[i] == body) {
            kcb->KeyBodyArray[i] = NULL; return;
        }
    RemoveEntryList(&body->KeyBodyList);
}

BOOLEAN CmpReferenceKeyControlBlock(PCM_KEY_CONTROL_BLOCK kcb) {
    if (!kcb || kcb->RefCount == 0xFFFF) return FALSE;
    kcb->RefCount++;
    return TRUE;
}
VOID CmpRemoveFromDelayedClose(PCM_KEY_CONTROL_BLOCK kcb) {
    kcb->DelayedCloseIndex = RT_NOT_DELAYED_CLOSE;
}
VOID CmpRemoveKeyControlBlock(PCM_KEY_CONTROL_BLOCK kcb) {
    PCM_KEY_HASH *prev;
    if (!CmpCacheTable) return;
    prev = &CmpCacheTable[GET_HASH_INDEX(kcb->ConvKey)].Entry;
    while (*prev) {
        if (*prev == &kcb->KeyHash) {
            *prev = kcb->NextHash; kcb->NextHash = NULL; return;
        }
        prev = &(*prev)->NextHash;
    }
}
VOID CmpCleanUpSubKeyInfo(PCM_KEY_CONTROL_BLOCK kcb) {
    /* Donor semantics (cmsubs.c): drop hint flags, then refresh
     * cached SubKeyCount from the node; invalid if no node.
     * Zeroing it made KeyCachedInformation report 0 subkeys
     * after child creates. */
    PCM_KEY_NODE node;
    if (!kcb) return;
    if (kcb->ExtFlags & CM_KCB_SUBKEY_HINT) rt_free(kcb->IndexHint);
    kcb->ExtFlags &= ~(CM_KCB_NO_SUBKEY | CM_KCB_SUBKEY_ONE |
                       CM_KCB_SUBKEY_HINT);
    if (kcb->KeyCell == HCELL_NIL || !kcb->KeyHive) {
        kcb->ExtFlags |= CM_KCB_INVALID_CACHED_INFO;
        return;
    }
    node = (PCM_KEY_NODE)HvGetCell(kcb->KeyHive, kcb->KeyCell);
    if (!node) {
        kcb->ExtFlags |= CM_KCB_INVALID_CACHED_INFO;
        return;
    }
    kcb->ExtFlags &= ~CM_KCB_INVALID_CACHED_INFO;
    kcb->SubKeyCount =
        node->SubKeyCounts[Stable] + node->SubKeyCounts[Volatile];
    HvReleaseCell(kcb->KeyHive, kcb->KeyCell);
}
VOID CmpCleanUpKcbValueCache(PCM_KEY_CONTROL_BLOCK kcb) {
    /* ValueCache here only ever holds node-copied Count/List cell
     * references, never an owned allocation. */
    kcb->ValueCache.Count = 0;
    kcb->ValueCache.ValueList = 0;
    kcb->ExtFlags &= ~CM_KCB_SYM_LINK_FOUND;
}
static VOID rt_destroy_kcb(PCM_KEY_CONTROL_BLOCK kcb) {
    PCM_KEY_CONTROL_BLOCK parent = kcb->ParentKcb;
    CmpRemoveKeyControlBlock(kcb);
    CmpCleanUpSubKeyInfo(kcb);
    CmpCleanUpKcbValueCache(kcb);
#ifndef RT_CM_SECURITY_REAL
    rt_free(kcb->CachedSecurity);
#endif
    rt_free(kcb->NameBlock);
    rt_free(kcb);
    if (parent) CmpDereferenceKeyControlBlockWithLock(parent, FALSE);
}
VOID CmpDereferenceKeyControlBlockWithLock(PCM_KEY_CONTROL_BLOCK kcb,
                                           BOOLEAN reg_held_ex) {
    (void)reg_held_ex;
    if (!kcb) return;
    if (kcb->RefCount == 0) ExitProcess(5);
    if (--kcb->RefCount == 0) rt_destroy_kcb(kcb);
}
VOID CmpDereferenceKeyControlBlock(PCM_KEY_CONTROL_BLOCK kcb) {
    if (!kcb) return;
    CmpLockKCBExclusive(kcb);
    if (kcb->RefCount == 0) ExitProcess(5);
    if (--kcb->RefCount == 0) {
        CmpUnlockKCB(kcb);
        rt_destroy_kcb(kcb);
    } else {
        CmpUnlockKCB(kcb);
    }
}
VOID CmpCleanUpKcbCacheWithLock(PCM_KEY_CONTROL_BLOCK kcb,
                                BOOLEAN reg_held_ex) {
    (void)reg_held_ex;
    if (kcb) rt_destroy_kcb(kcb);
}
VOID CmpLockTwoHashEntriesExclusive(ULONG a, ULONG b) {
    ULONG ia = GET_HASH_INDEX(a), ib = GET_HASH_INDEX(b);
    if (ia <= ib) {
        CmpLockHashEntryByIndexExclusive(ia);
        if (ib != ia) CmpLockHashEntryByIndexExclusive(ib);
    } else {
        CmpLockHashEntryByIndexExclusive(ib);
        CmpLockHashEntryByIndexExclusive(ia);
    }
}
VOID CmpUnlockTwoHashEntries(ULONG a, ULONG b) {
    ULONG ia = GET_HASH_INDEX(a), ib = GET_HASH_INDEX(b);
    CmpUnlockHashEntryByIndex(ia);
    if (ib != ia) CmpUnlockHashEntryByIndex(ib);
}

static ULONG rt_convkey(PCM_KEY_CONTROL_BLOCK parent,
                        PUNICODE_STRING name, PUNICODE_STRING stripped) {
    ULONG conv = parent ? parent->ConvKey : 0;
    ULONG i;
    *stripped = *name;
    while (stripped->Length > 0 && stripped->Buffer[0] == L'\\') {
        stripped->Buffer++;
        stripped->Length -= sizeof(WCHAR);
        stripped->MaximumLength -= sizeof(WCHAR);
    }
    for (i = 0; i < stripped->Length / sizeof(WCHAR); i++)
        if (stripped->Buffer[i] != L'\\')
            conv = 37 * conv + (ULONG)CmUpcaseUnicodeChar(stripped->Buffer[i]);
    return conv;
}
static BOOLEAN rt_name_equal(PCM_KEY_CONTROL_BLOCK kcb,
                             PUNICODE_STRING name) {
    ULONG i;
    if (!kcb->NameBlock || kcb->NameBlock->Compressed) return FALSE;
    if (kcb->NameBlock->NameLength != name->Length) return FALSE;
    for (i = 0; i < name->Length / sizeof(WCHAR); i++)
        if (kcb->NameBlock->Name[i] !=
            CmUpcaseUnicodeChar(name->Buffer[i])) return FALSE;
    return TRUE;
}

#ifdef RT_CM_SECURITY_REAL
/* Security lane: CachedSecurity is owned by the real hive
 * security cache (cmsecache.o); link the KCB to the cache
 * entry for the node's security cell, adding it to the
 * cache first if the load-time rebuild did not cover it. */
static VOID rt_fill_cached_security(PCM_KEY_CONTROL_BLOCK kcb,
                                    PCM_KEY_NODE node) {
    ULONG index;
    PCMHIVE cmhive;
    if (!kcb || !node || kcb->CachedSecurity) return;
    if (node->Security == HCELL_NIL) return;
    cmhive = (PCMHIVE)kcb->KeyHive;
    if (!CmpFindSecurityCellCacheIndex(cmhive, node->Security,
                                       &index)) {
        if (!NT_SUCCESS(CmpAddSecurityCellToCache(
                cmhive, node->Security, FALSE, NULL)))
            return;
        if (!CmpFindSecurityCellCacheIndex(cmhive, node->Security,
                                           &index))
            return;
    }
    kcb->CachedSecurity = cmhive->SecurityCache[index].CachedSecurity;
}
#else
static VOID rt_fill_cached_security(PCM_KEY_CONTROL_BLOCK kcb,
                                    PCM_KEY_NODE node) {
    PCM_KEY_SECURITY ks;
    PCM_KEY_SECURITY_CACHE cache;
    if (!kcb || !node || kcb->CachedSecurity) return;
    if (node->Security == HCELL_NIL) return;
    ks = (PCM_KEY_SECURITY)HvGetCell(kcb->KeyHive, node->Security);
    if (!ks || ks->Signature != CM_KEY_SECURITY_SIGNATURE) return;
    if (ks->DescriptorLength < sizeof(SECURITY_DESCRIPTOR_RELATIVE) ||
        ks->DescriptorLength > 65536) return;
    cache = (PCM_KEY_SECURITY_CACHE)rt_alloc(
        sizeof(CM_KEY_SECURITY_CACHE) + ks->DescriptorLength);
    if (!cache) return;
    memset(cache, 0, sizeof(CM_KEY_SECURITY_CACHE) + ks->DescriptorLength);
    cache->Cell = node->Security;
    cache->DescriptorLength = ks->DescriptorLength;
    memcpy(&cache->Descriptor, &ks->Descriptor, ks->DescriptorLength);
    kcb->CachedSecurity = cache;
    HvReleaseCell(kcb->KeyHive, node->Security);
}

#endif /* RT_CM_SECURITY_REAL */

PCM_KEY_CONTROL_BLOCK CmpCreateKeyControlBlock(
    PHHIVE hive, HCELL_INDEX cell, PCM_KEY_NODE node,
    PCM_KEY_CONTROL_BLOCK parent, ULONG control_flags,
    PUNICODE_STRING key_name) {
    UNICODE_STRING name;
    ULONG conv, i;
    PCM_KEY_HASH cur;
    PCM_KEY_CONTROL_BLOCK kcb;
    BOOLEAN fake = (control_flags & CMP_CREATE_KCB_FAKE) ? TRUE : FALSE;
    rt_cm_parse_init();
    if (!CmpCacheTable || !node || !key_name) return NULL;
    if ((hive->HiveFlags & HIVE_IS_UNLOADING) &&
        ((PCMHIVE)hive)->CreatorOwner != KeGetCurrentThread())
        return NULL;
    conv = rt_convkey(parent, key_name, &name);
    if (name.Length == 0) return NULL;
    cur = CmpCacheTable[GET_HASH_INDEX(conv)].Entry;
    while (cur) {
        kcb = CONTAINING_RECORD(cur, CM_KEY_CONTROL_BLOCK, KeyHash);
        if (kcb->ConvKey == conv && kcb->ParentKcb == parent &&
            !kcb->Delete && rt_name_equal(kcb, &name)) {
            if (!CmpReferenceKeyControlBlock(kcb)) return NULL;
            if ((kcb->ExtFlags & CM_KCB_KEY_NON_EXIST) && !fake) {
                kcb->ExtFlags = CM_KCB_INVALID_CACHED_INFO;
                kcb->KeyHive = hive;
                kcb->KeyCell = cell;
            }
            if (!(kcb->ExtFlags & (CM_KCB_NO_SUBKEY | CM_KCB_SUBKEY_ONE |
                                   CM_KCB_SUBKEY_HINT))) {
                kcb->SubKeyCount =
                    node->SubKeyCounts[Stable] + node->SubKeyCounts[Volatile];
                kcb->ExtFlags &= ~CM_KCB_INVALID_CACHED_INFO;
            }
            kcb->KcbLastWriteTime = node->LastWriteTime;
            kcb->KcbMaxNameLen = (USHORT)node->MaxNameLen;
            kcb->KcbMaxValueNameLen = (USHORT)node->MaxValueNameLen;
            kcb->KcbMaxValueDataLen = node->MaxValueDataLen;
            rt_fill_cached_security(kcb, node);
            return kcb;
        }
        cur = cur->NextHash;
    }
    kcb = (PCM_KEY_CONTROL_BLOCK)rt_alloc(sizeof(CM_KEY_CONTROL_BLOCK));
    if (!kcb) return NULL;
    memset(kcb, 0, sizeof(*kcb));
    InitializeKCBKeyBodyList(kcb);
    kcb->RefCount = 1;
    kcb->KeyHive = hive;
    kcb->KeyCell = cell;
    kcb->ConvKey = conv;
    kcb->DelayedCloseIndex = RT_NOT_DELAYED_CLOSE;
    kcb->NameBlock = (PCM_NAME_CONTROL_BLOCK)
        rt_alloc(sizeof(CM_NAME_CONTROL_BLOCK) + name.Length);
    if (!kcb->NameBlock) { rt_free(kcb); return NULL; }
    memset(kcb->NameBlock, 0, sizeof(CM_NAME_CONTROL_BLOCK) + name.Length);
    kcb->NameBlock->Compressed = FALSE;
    kcb->NameBlock->RefCount = 1;
    kcb->NameBlock->ConvKey = conv;
    kcb->NameBlock->NameLength = name.Length;
    for (i = 0; i < name.Length / sizeof(WCHAR); i++)
        kcb->NameBlock->Name[i] = CmUpcaseUnicodeChar(name.Buffer[i]);
    if (parent) {
        if (!CmpReferenceKeyControlBlock(parent)) {
            rt_free(kcb->NameBlock); rt_free(kcb); return NULL;
        }
        kcb->ParentKcb = parent;
        kcb->TotalLevels = parent->TotalLevels + 1;
    } else {
        kcb->ParentKcb = NULL;
        kcb->TotalLevels = 1;
    }
    kcb->ValueCache.Count = node->ValueList.Count;
    kcb->ValueCache.ValueList = (ULONG_PTR)node->ValueList.List;
    kcb->Flags = node->Flags;
    kcb->ExtFlags = fake ? CM_KCB_KEY_NON_EXIST : 0;
    kcb->SubKeyCount =
        node->SubKeyCounts[Stable] + node->SubKeyCounts[Volatile];
    kcb->KcbLastWriteTime = node->LastWriteTime;
    kcb->KcbMaxNameLen = (USHORT)node->MaxNameLen;
    kcb->KcbMaxValueNameLen = (USHORT)node->MaxValueNameLen;
    kcb->KcbMaxValueDataLen = node->MaxValueDataLen;
    rt_fill_cached_security(kcb, node);
    kcb->NextHash = CmpCacheTable[GET_HASH_INDEX(conv)].Entry;
    CmpCacheTable[GET_HASH_INDEX(conv)].Entry = &kcb->KeyHash;
    return kcb;
}

PUNICODE_STRING CmpConstructName(PCM_KEY_CONTROL_BLOCK kcb) {
    PCM_KEY_CONTROL_BLOCK chain[64];
    ULONG depth = 0, total = 0, i;
    PUNICODE_STRING out;
    PWCHAR p;
    while (kcb && depth < 64) {
        chain[depth++] = kcb;
        total += kcb->NameBlock ? kcb->NameBlock->NameLength : 0;
        total += sizeof(WCHAR);
        kcb = kcb->ParentKcb;
    }
    out = (PUNICODE_STRING)rt_alloc(sizeof(UNICODE_STRING) + total + 2);
    if (!out) return NULL;
    out->Buffer = (PWCHAR)(out + 1);
    out->Length = 0;
    out->MaximumLength = (USHORT)(total + 2);
    p = out->Buffer;
    for (i = depth; i-- > 0;) {
        ULONG n = chain[i]->NameBlock ?
            chain[i]->NameBlock->NameLength / sizeof(WCHAR) : 0;
        ULONG j;
        *p++ = L'\\';
        for (j = 0; j < n; j++) *p++ = chain[i]->NameBlock->Name[j];
    }
    *p = 0;
    out->Length = (USHORT)((p - out->Buffer) * sizeof(WCHAR));
    return out;
}

#ifndef RT_CM_CALLBACK_REAL
NTSTATUS CmpCallCallBacks(REG_NOTIFY_CLASS type, PVOID arg, BOOLEAN wind,
                          REG_NOTIFY_CLASS post, PVOID object) {
    (void)type; (void)arg; (void)wind; (void)post; (void)object;
    if (CmpCallBackCount == 0) return STATUS_SUCCESS;
    return STATUS_NOT_IMPLEMENTED;
}
#endif /* RT_CM_CALLBACK_REAL */
#ifndef RT_CM_CREATE_REAL
NTSTATUS CmpDoCreate(PHHIVE hive, HCELL_INDEX cell,
                     PACCESS_STATE access, PUNICODE_STRING name,
                     KPROCESSOR_MODE mode, PCM_PARSE_CONTEXT ctx,
                     PCM_KEY_CONTROL_BLOCK parent, PCMHIVE origin,
                     PVOID *object) {
    (void)hive; (void)cell; (void)access; (void)name; (void)mode;
    (void)ctx; (void)parent; (void)origin;
    *object = NULL;
    return STATUS_NOT_IMPLEMENTED;
}
NTSTATUS CmpDoCreateChild(PHHIVE hive, HCELL_INDEX parent_cell,
                          PSECURITY_DESCRIPTOR desc,
                          PACCESS_STATE access, PUNICODE_STRING name,
                          KPROCESSOR_MODE mode, PCM_PARSE_CONTEXT ctx,
                          PCM_KEY_CONTROL_BLOCK parent, USHORT flags,
                          PHCELL_INDEX key_cell, PVOID *object) {
    (void)hive; (void)parent_cell; (void)desc; (void)access; (void)name;
    (void)mode; (void)ctx; (void)parent; (void)flags;
    *key_cell = HCELL_NIL;
    *object = NULL;
    return STATUS_NOT_IMPLEMENTED;
}
#endif /* RT_CM_CREATE_REAL */

NTSTATUS ObCreateObject(KPROCESSOR_MODE mode, POBJECT_TYPE type,
                        POBJECT_ATTRIBUTES attrs, KPROCESSOR_MODE probe,
                        PVOID parse_ctx, ULONG body_size,
                        ULONG paged_charge, ULONG nonpaged_charge,
                        PVOID *object) {
    (void)mode; (void)attrs; (void)probe; (void)parse_ctx;
    (void)paged_charge; (void)nonpaged_charge;
    *object = NULL;
    if (type != CmpKeyObjectType) return STATUS_OBJECT_TYPE_MISMATCH;
    *object = rt_alloc(body_size);
    if (!*object) return STATUS_INSUFFICIENT_RESOURCES;
    memset(*object, 0, body_size);
    return STATUS_SUCCESS;
}
BOOLEAN ObCheckObjectAccess(PVOID object, PACCESS_STATE access,
                            BOOLEAN type_mutex_held,
                            KPROCESSOR_MODE mode, PNTSTATUS status) {
    (void)object; (void)type_mutex_held;
    if (mode == KernelMode) {
        access->PreviouslyGrantedAccess |= access->RemainingDesiredAccess;
        access->RemainingDesiredAccess = 0;
        *status = STATUS_SUCCESS;
        return TRUE;
    }
    *status = STATUS_ACCESS_DENIED;
    return FALSE;
}
VOID ObDereferenceObjectDeferDelete(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    if (!body) return;
    if (body->Type == KEY_BODY_TYPE && body->KeyControlBlock) {
        PCM_KEY_CONTROL_BLOCK kcb = body->KeyControlBlock;
        rt_unlist_key_body(body);
        rt_free(body);
        CmpDereferenceKeyControlBlock(kcb);
    } else {
        rt_free(body);
    }
}
void rt_cm_close_key_body(PVOID object) {
    ObDereferenceObjectDeferDelete(object);
}
HANDLE PsGetCurrentProcessId(VOID) {
    return (HANDLE)(ULONG_PTR)GetCurrentProcessId();
}
BOOLEAN SeSinglePrivilegeCheck(LUID privilege, KPROCESSOR_MODE mode) {
    /* Donor semantics: a KernelMode caller holds the
     * privilege (NtUnloadKey's BACKUP_RESTORE open and
     * CmLoadKey's restore check rely on it); UserMode has
     * no token in this membrane, so never granted. */
    (void)privilege;
    return mode == KernelMode ? TRUE : FALSE;
}
static NTSTATUS rt_RtlAppendUnicodeStringToString(
    PUNICODE_STRING dst, PUNICODE_STRING src) {
    if (dst->Length + src->Length > dst->MaximumLength)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(dst->Buffer + dst->Length / sizeof(WCHAR), src->Buffer,
           src->Length);
    dst->Length += src->Length;
    return STATUS_SUCCESS;
}
PVOID __imp_RtlAppendUnicodeStringToString =
    (PVOID)rt_RtlAppendUnicodeStringToString;
