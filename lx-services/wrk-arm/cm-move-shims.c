/* Own glue: WRK cm move/compress closure.
 * Relevance, plain words: registry truth is core to one
 * root/session/shell/profile -- UE-V profile hive and
 * fence profile need real NT registry semantics answered
 * by our arm, not stubs; move/compress are remaining cm
 * verbs (NtCompactKeys / NtCompressKey), so Windows apps
 * see one coherent registry on Linux.
 *
 * The donor tree DOES have them: real CmMoveKey +
 * CmCompressKey in cmapi.o (already linked by the
 * value/query lanes, never exercised; CmReplaceKey and
 * CmRenameValueKey remain declaration-only, untouched).
 * This file adds only the NtCompactKeys/NtCompressKey-
 * shaped wrappers (ntapi.c not linked), mirroring that
 * layer's contract and order:
 *  - privilege first: UserMode -> STATUS_PRIVILEGE_NOT_HELD
 *    (donor SeBackupPrivilege check; membrane has no
 *    subject token, no fake UserMode grant), even for
 *    count 0 / NULL body, exactly as donor order.
 *  - compact: count 0 -> SUCCESS no-op; count at/over the
 *    donor cap -> STATUS_INVALID_PARAMETER; NULL array /
 *    NULL or wrong-type entry -> STATUS_INVALID_PARAMETER
 *    (donor probes/references handles; wrapper rejects
 *    instead of faulting); pre-scan in donor order:
 *    deleted entry -> STATUS_KEY_DELETED, entry in a
 *    different hive than the first ->
 *    STATUS_INVALID_PARAMETER, nothing moved on either;
 *    then donor GrowOnly setup (GrowOffset from stable
 *    length, HBLOCK/CM_VIEW_SIZE rounding verbatim),
 *    CmMoveKey per entry, first error recorded and the
 *    rest still moved, GrowOnly reset after.
 *  - compress: NULL/wrong-type body ->
 *    STATUS_INVALID_PARAMETER; deleted ->
 *    STATUS_KEY_DELETED (before the root check, donor
 *    order); non-root -> STATUS_INVALID_PARAMETER; else
 *    real CmCompressKey(hive) -- including its own
 *    HvAutoCompressCheck no-op (free bins under 25% of
 *    stable length -> SUCCESS, nothing rewritten) and
 *    master-hive rejection, both real donor semantics.
 * Everything else -- cell duplication, parent index
 * rewrite, KCB cache rebuild, volatile no-op, symlink /
 * root rejection in CmMoveKey, hive shift/overwrite/
 * storage switch in CmCompressKey -- is the real donor
 * bodies' own semantics, not reimplemented.
 *
 * Three cmsubs.c helpers the real bodies call are
 * own-implemented below because cmsubs.o duplicates the
 * proven KCB/security shims and cannot link (same reason
 * as the enum/delete lane): CmpRebuildKcbCache,
 * CmpCleanUpKCBCacheTable, CmpSearchKeyControlBlockTree.
 * Each follows the donor body over the membrane's real
 * CmpCacheTable hash: rebuild refreshes subkey/value
 * cache + last-write/max lens from the (new) node;
 * cleanup/search walk every bucket, kick RefCount==0
 * KCBs via CmpRemoveFromDelayedClose +
 * CmpCleanUpKcbCacheWithLock, apply the worker with
 * DONE/ERROR/DELETE/CONTINUE semantics. Membrane delta,
 * labelled exact: no delayed-close queue exists here
 * (KCBs destroy immediately at refcount 0, parse lane),
 * so the donor delayed-close rundown call is omitted and
 * RefCount==0 entries are not expected in the table;
 * the walk still handles them if present. Hash-entry
 * locking is the membrane push-lock macro, single
 * thread. Donor local/read-only, never committed.
 * Membrane only: container Wine proof is not PC proof,
 * not NK guest proof, driver not ready, RustyTree not
 * fully built. */
#include "cmp.h"

unsigned long SetFilePointer(void *, long, long *, unsigned long);
int SetEndOfFile(void *);

/* Real CmpDoFileSetSize (cmwrapr.c shape): set EOF on
 * FileHandles[type], PRIMARY rounded up to
 * CM_FILE_GROW_INCREMENT, NULL handle success (donor
 * returns TRUE there; NTSTATUS success here).
 * Prior lanes stubbed it return-0; compress needs the
 * shrink truncation HvWriteHive requests, else the
 * primary file keeps its bloated size with a stale tail.
 * Membrane Win32 file I/O on the real handle. */
NTSTATUS CmpDoFileSetSize(PHHIVE hive, ULONG file_type,
                         ULONG file_size, ULONG old_file_size) {
    HANDLE file;
    ULONG size = file_size;
    (void)old_file_size;
    if (file_type >= HFILE_TYPE_MAX)
        return STATUS_INVALID_PARAMETER;
    file = ((PCMHIVE)hive)->FileHandles[file_type];
    if (file == NULL) return STATUS_SUCCESS;
    if (file_type == HFILE_TYPE_PRIMARY)
        size = ROUND_UP(file_size, CM_FILE_GROW_INCREMENT);
    if (SetFilePointer(file, (long)size, 0, 0) == 0xFFFFFFFF)
        return STATUS_REGISTRY_IO_FAILED;
    return SetEndOfFile(file) ? STATUS_SUCCESS
                              : STATUS_REGISTRY_IO_FAILED;
}

static int rt_body_ok(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock;
}

NTSTATUS rt_cm_compact_keys(ULONG count, PVOID *objects,
                            KPROCESSOR_MODE mode) {
    NTSTATUS status = STATUS_SUCCESS;
    PHHIVE key_hive = NULL;
    PCMHIVE cm_hive;
    ULONG i;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    if (count == 0) return STATUS_SUCCESS;
    if (count >= (((ULONG)0xFFFFFFFF) / sizeof(PCM_KEY_BODY)))
        return STATUS_INVALID_PARAMETER;
    if (!objects) return STATUS_INVALID_PARAMETER;
    for (i = 0; i < count; i++) {
        PCM_KEY_CONTROL_BLOCK kcb;
        if (!rt_body_ok(objects[i]))
            return STATUS_INVALID_PARAMETER;
        kcb = ((PCM_KEY_BODY)objects[i])->KeyControlBlock;
        if (kcb->Delete) return STATUS_KEY_DELETED;
        if (i > 0) {
            if (key_hive != kcb->KeyHive)
                return STATUS_INVALID_PARAMETER;
        } else {
            key_hive = kcb->KeyHive;
        }
    }
    cm_hive = (PCMHIVE)CONTAINING_RECORD(key_hive, CMHIVE, Hive);
    cm_hive->GrowOnlyMode = TRUE;
    cm_hive->GrowOffset = key_hive->Storage[Stable].Length;
    cm_hive->GrowOffset += HBLOCK_SIZE;
    cm_hive->GrowOffset &= (~(CM_VIEW_SIZE - 1));
    if (cm_hive->GrowOffset) cm_hive->GrowOffset -= HBLOCK_SIZE;
    for (i = 0; i < count; i++) {
        NTSTATUS status2 = CmMoveKey(
            ((PCM_KEY_BODY)objects[i])->KeyControlBlock);
        if (!NT_SUCCESS(status2) && NT_SUCCESS(status))
            status = status2;
    }
    cm_hive->GrowOnlyMode = FALSE;
    cm_hive->GrowOffset = 0;
    return status;
}

NTSTATUS rt_cm_compress_key(PVOID object, KPROCESSOR_MODE mode) {
    PCM_KEY_CONTROL_BLOCK kcb;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    if (!rt_body_ok(object)) return STATUS_INVALID_PARAMETER;
    kcb = ((PCM_KEY_BODY)object)->KeyControlBlock;
    if (kcb->Delete) return STATUS_KEY_DELETED;
    if (kcb->KeyCell != kcb->KeyHive->BaseBlock->RootCell)
        return STATUS_INVALID_PARAMETER;
    return CmCompressKey(kcb->KeyHive);
}

/* Own cmsubs.c helpers, donor semantics (see header). */

VOID CmpRebuildKcbCache(PCM_KEY_CONTROL_BLOCK kcb) {
    PCM_KEY_NODE node;
    node = (PCM_KEY_NODE)HvGetCell(kcb->KeyHive, kcb->KeyCell);
    if (node == NULL) return;
    CmpCleanUpSubKeyInfo(kcb);
    CmpCleanUpKcbValueCache(kcb);
    CmpSetUpKcbValueCache(kcb, node->ValueList.Count,
                          node->ValueList.List);
    kcb->KcbLastWriteTime = node->LastWriteTime;
    kcb->KcbMaxNameLen = (USHORT)node->MaxNameLen;
    kcb->KcbMaxValueNameLen = (USHORT)node->MaxValueNameLen;
    kcb->KcbMaxValueDataLen = node->MaxValueDataLen;
    HvReleaseCell(kcb->KeyHive, kcb->KeyCell);
}

VOID CmpCleanUpKCBCacheTable(PCM_KEY_CONTROL_BLOCK kcb,
                             BOOLEAN reg_lock_held_ex) {
    ULONG i;
    PCM_KEY_HASH *current;
    PCM_KEY_CONTROL_BLOCK cur_kcb;
    BOOLEAN cache_changed;
    (void)reg_lock_held_ex;
    if (!CmpCacheTable) return;
    /* Donor also runs down the delayed-close engine first;
     * membrane has no delayed-close queue (see header). */
    do {
        cache_changed = FALSE;
        for (i = 0; i < CmpHashTableSize; i++) {
            CmpLockHashEntryByIndexExclusive(i);
            current = &(CmpCacheTable[i].Entry);
            while (*current) {
                cur_kcb = CONTAINING_RECORD(
                    *current, CM_KEY_CONTROL_BLOCK, KeyHash);
                if ((cur_kcb->RefCount == 0) &&
                    ((kcb == NULL) ||
                     (kcb->KeyHive == cur_kcb->KeyHive))) {
                    CmpRemoveFromDelayedClose(cur_kcb);
                    CmpCleanUpKcbCacheWithLock(cur_kcb,
                                               reg_lock_held_ex);
                    cache_changed = TRUE;
                    current = &(CmpCacheTable[i].Entry);
                    continue;
                }
                current = &(cur_kcb->NextHash);
            }
            CmpUnlockHashEntryByIndex(i);
            if (cache_changed) break;
        }
    } while (cache_changed);
}

BOOLEAN CmpSearchKeyControlBlockTree(
    PKCB_WORKER_ROUTINE worker, PVOID context1, PVOID context2) {
    PCM_KEY_CONTROL_BLOCK current;
    PCM_KEY_HASH *prev;
    ULONG worker_result;
    ULONG i;
    if (!CmpCacheTable) return TRUE;
    for (i = 0; i < CmpHashTableSize; i++) {
        CmpLockHashEntryByIndexExclusive(i);
        prev = &(CmpCacheTable[i].Entry);
        while (*prev) {
            current = CONTAINING_RECORD(
                *prev, CM_KEY_CONTROL_BLOCK, KeyHash);
            if (current->RefCount == 0) {
                CmpRemoveFromDelayedClose(current);
                CmpCleanUpKcbCacheWithLock(current, FALSE);
                prev = &(CmpCacheTable[i].Entry);
                continue;
            }
            worker_result = worker(current, context1, context2);
            if (worker_result == KCB_WORKER_DONE) {
                CmpUnlockHashEntryByIndex(i);
                return TRUE;
            } else if (worker_result == KCB_WORKER_ERROR) {
                CmpUnlockHashEntryByIndex(i);
                return FALSE;
            } else if (worker_result == KCB_WORKER_DELETE) {
                *prev = current->NextHash;
                continue;
            } else {
                prev = &current->NextHash;
            }
        }
        CmpUnlockHashEntryByIndex(i);
    }
    return TRUE;
}
