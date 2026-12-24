/* Own glue: enumerate/delete closure over real WRK cmapi.o
 * (CmEnumerateKey/CmEnumerateValueKey/CmDeleteValueKey),
 * cmapi2.o (CmDeleteKey), cmtredel.o (real CmpFreeKeyByCell:
 * parent unlink + value/security free), cmsubs2.o
 * (CmpQueryKeyData/CmpQueryKeyValueData). cmsubs.o/cmse.o/
 * cmsecache.o duplicate the proven KCB/security shims, so
 * their five helpers this lane calls are own-implemented
 * below, faithful to the donor bodies.
 *
 * Own pieces, labelled exact:
 *  - cmtree.c does not compile under clang (MSVC rvalue-address
 *    extension at lines 211/275), so the three cache helpers
 *    are own implementations of the donor's _WIN64 branches
 *    only: value list/index are never cached on WIN64
 *    (IndexCached/ValueCached always FALSE), data comes from
 *    real CmpGetValueData. The cached branch fails closed
 *    SearchFail instead of faking a cache hit.
 *  - CmpTryConvertKCBLockSharedToExclusive over the membrane
 *    push-lock word (wrk-stubs.c encoding): converts only a
 *    sole shared hold by this thread; anything else FALSE.
 *  - rt_cm_* wrappers: Cm* entry points take no processor
 *    mode (the Nt layer checks access); the membrane has no
 *    subject token, so UserMode is denied
 *    STATUS_ACCESS_DENIED here, KernelMode goes to the real
 *    Cm* function. No fake UserMode grant.
 *  - Every other symbol cmapi/cmsubs/cmse TUs reference but
 *    this lane never calls (load/unload/flush/rename/security
 *    method paths) is a loud stub: reaching one exits the
 *    process (code 6), it never returns fake success. Data
 *    symbols are zeroed; nothing in the exercised paths reads
 *    them (the run proves it: a loud exit would fail it).
 * Donor local/read-only, never committed. Membrane only: not
 * PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

void ExitProcess(unsigned long);

VALUE_SEARCH_RETURN_TYPE CmpGetValueListFromCache(
    PCM_KEY_CONTROL_BLOCK kcb, PCELL_DATA *list,
    BOOLEAN *index_cached, PHCELL_INDEX value_list_to_release) {
    HCELL_INDEX cell;
    *value_list_to_release = HCELL_NIL;
    *index_cached = FALSE;
    cell = CMP_GET_CACHED_CELL_INDEX(kcb->ValueCache.ValueList);
    *list = (PCELL_DATA)HvGetCell(kcb->KeyHive, cell);
    if (*list == NULL) return SearchFail;
    *value_list_to_release = cell;
    return SearchSuccess;
}

VALUE_SEARCH_RETURN_TYPE CmpGetValueKeyFromCache(
    PCM_KEY_CONTROL_BLOCK kcb, PCELL_DATA list, ULONG index,
    PPCM_CACHED_VALUE *containing_list, PCM_KEY_VALUE *value,
    BOOLEAN index_cached, BOOLEAN *value_cached,
    PHCELL_INDEX cell_to_release) {
    (void)containing_list;
    *cell_to_release = HCELL_NIL;
    *value = NULL;
    *value_cached = FALSE;
    if (index_cached) return SearchFail; /* never cached on WIN64 */
    *value = (PCM_KEY_VALUE)HvGetCell(kcb->KeyHive,
                                      list->u.KeyList[index]);
    if (*value == NULL) return SearchFail;
    *cell_to_release = list->u.KeyList[index];
    return SearchSuccess;
}

VALUE_SEARCH_RETURN_TYPE CmpGetValueDataFromCache(
    PCM_KEY_CONTROL_BLOCK kcb, PPCM_CACHED_VALUE containing_list,
    PCELL_DATA value_key, BOOLEAN value_cached,
    PUCHAR *data_pointer, PBOOLEAN allocated,
    PHCELL_INDEX cell_to_release) {
    ULONG data_size;
    (void)containing_list;
    *data_pointer = NULL;
    *allocated = FALSE;
    *cell_to_release = HCELL_NIL;
    if (value_cached) return SearchFail; /* never cached on WIN64 */
    if (!CmpGetValueData(kcb->KeyHive, &value_key->u.KeyValue,
                         &data_size, data_pointer, allocated,
                         cell_to_release))
        return SearchFail;
    return SearchSuccess;
}

BOOLEAN CmpTryConvertKCBLockSharedToExclusive(
    PCM_KEY_CONTROL_BLOCK kcb) {
    /* Membrane push-lock word: low16 shared depth, high16
     * exclusive depth (wrk-stubs.c). Sole shared hold converts;
     * already-exclusive-by-us is success; else fail. */
    ULONG_PTR *word = (ULONG_PTR *)&GET_KCB_HASH_ENTRY_LOCK(kcb);
    if (GET_KCB_HASH_ENTRY_OWNER(kcb) == KeGetCurrentThread() &&
        *word >= 0x10000)
        return TRUE;
    if (*word == 1) {
        *word = 0x10000;
        GET_KCB_HASH_ENTRY_OWNER(kcb) = KeGetCurrentThread();
        return TRUE;
    }
    return FALSE;
}


/* cmsubs.o/cmse.o/cmsecache.o duplicate the proven KCB/security
 * shims, so only the helpers cmtredel/cmapi2 actually call are
 * own-implemented here, faithful to the donor bodies:
 *  - CmpFlushNotifiesOnKeyBodyList: walks body list + fast
 *    array; no notify block can be registered in this membrane,
 *    so a non-NULL NotifyBlock is a loud failure, never a
 *    silently dropped notification.
 *  - CmpFreeKeyBody / CmpFreeSecurityDescriptor /
 *    CmpRemoveSecurityCellList: donor logic verbatim in effect
 *    (refcount 1 frees + unlinks, else decrement; node security
 *    pointer cleared). Created keys' security cells are
 *    self-linked (cm-create-shims.c), unlink is then a no-op
 *    write of self, exactly as donor code computes it.
 *  - CmpRemoveFromSecurityCache: real search of the hive
 *    security cache array; this membrane never populates it
 *    (SecurityCount 0), so not-found return is the real path. */
#ifndef RT_CM_NOTIFY_REAL
/* Notify lane defines RT_CM_NOTIFY_REAL and links the
 * cmsubs.c-shape version in cm-notify-shims.c that flushes
 * real notify blocks instead of loud-failing on them. */
VOID CmpFlushNotifiesOnKeyBodyList(PCM_KEY_CONTROL_BLOCK kcb,
                                   BOOLEAN lock_held) {
    PLIST_ENTRY entry;
    ULONG i;
    (void)lock_held;
    for (entry = kcb->KeyBodyListHead.Flink;
         entry != &kcb->KeyBodyListHead; entry = entry->Flink) {
        PCM_KEY_BODY body = CONTAINING_RECORD(entry, CM_KEY_BODY,
                                              KeyBodyList);
        if (body->NotifyBlock) ExitProcess(6);
    }
    for (i = 0; i < CMP_LOCK_FREE_KEY_BODY_ARRAY_SIZE; i++) {
        PCM_KEY_BODY body = kcb->KeyBodyArray[i];
        if (body && body->NotifyBlock) ExitProcess(6);
    }
}
#endif /* RT_CM_NOTIFY_REAL */

BOOLEAN CmpFreeKeyBody(PHHIVE hive, HCELL_INDEX cell) {
    PCELL_DATA key = (PCELL_DATA)HvGetCell(hive, cell);
    if (!key) return FALSE;
    if (!(key->u.KeyNode.Flags & KEY_HIVE_EXIT)) {
        if (key->u.KeyNode.Security != HCELL_NIL)
            HvFreeCell(hive, key->u.KeyNode.Security);
        if (key->u.KeyNode.ClassLength > 0)
            HvFreeCell(hive, key->u.KeyNode.Class);
    }
    HvReleaseCell(hive, cell);
    HvFreeCell(hive, cell);
    return TRUE;
}

#ifndef RT_CM_SECURITY_REAL
/* Security lane links real cmsecache.o/cmse.o versions. */
VOID CmpRemoveFromSecurityCache(PCMHIVE cmhive,
                                HCELL_INDEX security_cell) {
    ULONG i;
    for (i = 0; i < cmhive->SecurityCount; i++) {
        if (cmhive->SecurityCache[i].Cell == security_cell) {
            PCM_KEY_SECURITY_CACHE cached =
                cmhive->SecurityCache[i].CachedSecurity;
            RemoveEntryList(&cached->List);
            ExFreePoolWithTag(cached, 0x4d5452);
            memmove(&cmhive->SecurityCache[i],
                    &cmhive->SecurityCache[i + 1],
                    (cmhive->SecurityCount - i - 1) *
                        sizeof(CM_KEY_SECURITY_CACHE_ENTRY));
            cmhive->SecurityCount--;
            return;
        }
    }
}

VOID CmpRemoveSecurityCellList(PHHIVE hive, HCELL_INDEX cell) {
    PCM_KEY_SECURITY flink, blink, sec;
    sec = (PCM_KEY_SECURITY)HvGetCell(hive, cell);
    if (!sec) return;
    flink = (PCM_KEY_SECURITY)HvGetCell(hive, sec->Flink);
    if (!flink) { HvReleaseCell(hive, cell); return; }
    blink = (PCM_KEY_SECURITY)HvGetCell(hive, sec->Blink);
    if (!blink) {
        HvReleaseCell(hive, cell);
        HvReleaseCell(hive, sec->Flink);
        return;
    }
    flink->Blink = sec->Blink;
    blink->Flink = sec->Flink;
    CmpRemoveFromSecurityCache((PCMHIVE)hive, cell);
    HvReleaseCell(hive, sec->Blink);
    HvReleaseCell(hive, sec->Flink);
    HvReleaseCell(hive, cell);
}

VOID CmpFreeSecurityDescriptor(PHHIVE hive, HCELL_INDEX cell) {
    PCELL_DATA node = (PCELL_DATA)HvGetCell(hive, cell);
    PCELL_DATA security;
    HCELL_INDEX security_cell;
    if (!node) return;
    security_cell = node->u.KeyNode.Security;
    security = (PCELL_DATA)HvGetCell(hive, security_cell);
    if (!security) { HvReleaseCell(hive, cell); return; }
    if (security->u.KeySecurity.ReferenceCount == 1) {
        CmpRemoveSecurityCellList(hive, security_cell);
        HvFreeCell(hive, security_cell);
    } else {
        security->u.KeySecurity.ReferenceCount -= 1;
    }
    node->u.KeyNode.Security = HCELL_NIL;
    HvReleaseCell(hive, cell);
    HvReleaseCell(hive, security_cell);
}

#endif /* RT_CM_SECURITY_REAL */

static BOOLEAN rt_body_ok(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock != NULL;
}

NTSTATUS rt_cm_enumerate_key(PVOID object, ULONG index,
                             KEY_INFORMATION_CLASS class_,
                             PVOID info, ULONG length,
                             PULONG result_length,
                             KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object)) return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmEnumerateKey(((PCM_KEY_BODY)object)->KeyControlBlock,
                          index, class_, info, length, result_length);
}

NTSTATUS rt_cm_enumerate_value_key(PVOID object, ULONG index,
                                   KEY_VALUE_INFORMATION_CLASS class_,
                                   PVOID info, ULONG length,
                                   PULONG result_length,
                                   KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object)) return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmEnumerateValueKey(
        ((PCM_KEY_BODY)object)->KeyControlBlock,
        index, class_, info, length, result_length);
}

NTSTATUS rt_cm_delete_value_key(PVOID object, PUNICODE_STRING name,
                                KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object) || !name)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmDeleteValueKey(((PCM_KEY_BODY)object)->KeyControlBlock,
                            *name);
}

NTSTATUS rt_cm_delete_key(PVOID object, KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object)) return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmDeleteKey((PCM_KEY_BODY)object);
}

/* Loud fail-closed stubs for unreached TU-mates. Reaching one
 * is a membrane bug and must fail the run, never fake success. */
ULONG_PTR rt_loud(void) { ExitProcess(6); return 0; }
/* Asm trampolines: cmp.h declares these with assorted return
 * types, a C definition would conflict; the symbol just jumps
 * to the loud exit. */
#define LOUD(n) __asm__(".globl " #n "\n" #n ": jmp rt_loud\n");
LOUD(CmpAddToDelayedClose)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpAddToHiveFileList)
#endif
LOUD(CmpAllocateKeyControlBlock)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpCmdHiveClose)
#endif
#ifndef RT_CM_LOAD_REAL
LOUD(CmpCmdHiveOpen)
#endif
#ifndef RT_CM_SAVRES_REAL
LOUD(CmpCopyKeyPartial)
#endif
LOUD(CmpDelayDerefKeyControlBlock)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpDestroyHive)
#endif
#ifndef RT_CM_SAVRES_REAL
LOUD(CmpDestroyTemporaryHive)
#endif
LOUD(CmpDoQueueLateUnloadWorker)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpDropFileObjectForHive)
#endif
#ifndef RT_CM_VALUE_REAL
/* Value set/query lane defines RT_CM_VALUE_REAL and links the
 * own WIN64-branch CmpFindValueByNameFromCache in
 * cm-value-shims.c (real CmQueryValueKey reaches it). */
LOUD(CmpFindValueByNameFromCache)
#endif
LOUD(CmpFixHiveUsageCount)
#ifndef RT_CM_NOTIFY_REAL
LOUD(CmpFlushNotify)
#endif
LOUD(CmpForceForceFlush)
LOUD(CmpFreeKeyControlBlock)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpGetHiveName)
#endif
LOUD(CmpHoldLazyFlush)
LOUD(CmpInitializeDelayedCloseTable)
LOUD(CmpKCBLockForceAcquireAllowed)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpLinkHiveToMaster)
#endif
#ifndef RT_CM_SAVRES_REAL
LOUD(CmpOverwriteHive)
#endif
#ifndef RT_CM_LOAD_REAL
LOUD(CmpRemoveFromHiveFileList)
#endif
LOUD(CmpRunDownDelayDerefKCBEngine)
#ifndef RT_CM_LOAD_REAL
LOUD(CmpSetGlobalQuotaAllowed)
#endif
#ifndef RT_CM_SAVRES_REAL
LOUD(CmpShiftHiveFreeBins)
#endif
#ifndef RT_CM_SAVRES_REAL
LOUD(CmpSwitchStorageAndRebuildMappings)
#endif
LOUD(CmpTraceRoutine)
LOUD(CmpTryToLockHashEntryByIndexExclusive)
LOUD(CmpWmiDumpKcb)
LOUD(ExAcquireResourceExclusiveLite)
LOUD(ExAcquireResourceSharedLite)
LOUD(ExAcquireSharedStarveExclusive)
LOUD(ExIsResourceAcquiredExclusiveLite)
LOUD(ExRaiseDatatypeMisalignment)
LOUD(ExReleaseResourceLite)
#ifndef RT_CM_NOTIFY_REAL
LOUD(KeSetEvent)
#endif
LOUD(MmSecureVirtualMemory)
LOUD(MmUnsecureVirtualMemory)
#ifndef RT_CM_SECURITY_REAL
LOUD(ObAssignObjectSecurityDescriptor)
#endif
#ifndef RT_CM_LOAD_REAL
LOUD(ObOpenObjectByName)
#endif
#ifndef RT_CM_LOAD_REAL
LOUD(ObReferenceObjectByHandle)
#endif
#ifndef RT_CM_NOTIFY_REAL
LOUD(ObReferenceObjectSafe)
#endif
LOUD(PsGetProcessImageFileName)
LOUD(PsLookupProcessByProcessId)
#ifndef RT_CM_SECURITY_REAL
LOUD(SeAccessCheck)
#endif
#ifndef RT_CM_NOTIFY_REAL
LOUD(SeCaptureSubjectContext)
#endif
#ifndef RT_CM_LOAD_REAL
LOUD(SeCreateClientSecurity)
#endif
#ifndef RT_CM_SECURITY_REAL
LOUD(SeLockSubjectContext)
#endif
#ifndef RT_CM_SECURITY_REAL
LOUD(SeQuerySecurityDescriptorInfo)
#endif
#ifndef RT_CM_NOTIFY_REAL
LOUD(SeReleaseSubjectContext)
#endif
#ifndef RT_CM_SECURITY_REAL
LOUD(SeSetSecurityDescriptorInfo)
#endif
#ifndef RT_CM_LOAD_REAL
LOUD(SeTokenType)
#endif
#ifndef RT_CM_SECURITY_REAL
LOUD(SeUnlockSubjectContext)
#endif
#ifndef RT_CM_SECURITY_REAL
LOUD(SeValidSecurityDescriptor)
#endif

#ifndef RT_CM_SECURITY_REAL
LOUD(CmpBuildSecurityCellMappingArray)
#endif
#ifndef RT_CM_RENAME_REAL
/* Rename lane defines RT_CM_RENAME_REAL and links the own
 * helpers in cm-rename-shims.c (real CmRenameKey reaches
 * them). */
LOUD(CmpCheckKeyAccess)
LOUD(CmpComputeKcbConvKey)
LOUD(CmpDereferenceNameControlBlockWithLock)
LOUD(CmpDoAccessCheckOnSubtree)
LOUD(CmpGetNameControlBlock)
LOUD(CmpInsertKeyHash)
LOUD(CmpRemoveKeyHash)
LOUD(CmpSearchForOpenSubKeys)
#endif
#ifndef RT_CM_MOVE_REAL
/* Move/compress lane defines RT_CM_MOVE_REAL and links the
 * own cmsubs.c helpers in cm-move-shims.c (real CmMoveKey /
 * CmCompressKey reach them). */
LOUD(CmpCleanUpKCBCacheTable)
#endif
#ifndef RT_CM_SECURITY_REAL
LOUD(CmpDestroySecurityCache)
#endif
#ifndef RT_CM_MOVE_REAL
LOUD(CmpRebuildKcbCache)
LOUD(CmpSearchKeyControlBlockTree)
#endif

#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlAddAccessAllowedAce = (PVOID)rt_loud;
#endif
#ifndef RT_CM_VALUE_REAL
/* Value lane supplies a real RtlCompareMemory (identical
 * re-set reaches it via CmpCompareNewValueDataAgainstKCBCache). */
PVOID __imp_RtlCompareMemory = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlCreateAcl = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlCreateSecurityDescriptor = (PVOID)rt_loud;
#endif
PVOID __imp_RtlEqualUnicodeString = (PVOID)rt_loud;
#ifndef RT_CM_LOAD_REAL
PVOID __imp_RtlFreeUnicodeString = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlGetAce = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlInitializeSid = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlLengthRequiredSid = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlLengthSecurityDescriptor = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlSetDaclSecurityDescriptor = (PVOID)rt_loud;
#endif
#ifndef RT_CM_SECURITY_REAL
PVOID __imp_RtlSubAuthoritySid = (PVOID)rt_loud;
#endif
#ifndef RT_CM_LOAD_REAL
PVOID __imp_ZwClose = (PVOID)rt_loud;
#endif

/* Zeroed data referenced by unreached TU-mates. */
LIST_ENTRY CmpHiveListHead;
EX_PUSH_LOCK CmpLoadHiveLock;
ULONG CmpNoWrite;
ULONG CmpProfileLoaded;
ULONG CmpLazyFlushCount;
ULONG CmpLazyFlushHiveCount;
ULONG CmpWasSetupBoot;
ULONG CmpDelayedCloseSize;
PVOID MmHighestUserAddress;
ULONG64 MmUserProbeAddress;
