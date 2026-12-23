/* Own glue: CmRenameKey closure over the real WRK cmapi.o
 * CmRenameKey (already linked by prior lanes, never exercised:
 * its eight helpers below were loud stubs in
 * cm-enum-delete-shims.c, compiled out with
 * -DRT_CM_RENAME_REAL in this lane only) plus the rename
 * registry-callback notify path. The invocation point lives in
 * the donor Nt layer (ntapi.c NtRenameKey, not linked), so
 * rt_cm_rename_key_cb mirrors its exact sequence: validate
 * name (empty / >REG_MAX_KEY_NAME_LENGTH / odd length /
 * backslash = STATUS_INVALID_PARAMETER, before any callback),
 * pre via CmpCallCallBacks(RegNtPreRenameKey, Wind=TRUE,
 * RegNtPostRenameKey, body) gated on CmAreCallbacksRegistered(),
 * veto propagates and the rename is not executed, then
 * exclusive registry lock, CmpFlushNotifiesOnKeyBodyList,
 * CmIsKcbReadOnly = STATUS_ACCESS_DENIED, real CmRenameKey,
 * unlock, post via CmPostCallbackNotification (return
 * disregarded, post sees the exact operation status).
 * UserMode is denied STATUS_ACCESS_DENIED before callbacks
 * (no subject token in this membrane, same as prior lanes;
 * no fake grant). ObReferenceObjectByHandle(KEY_WRITE) has no
 * membrane equivalent: the body is validated directly.
 *
 * Own helpers, labelled exact (cmsubs.c/cmse.c duplicate the
 * proven KCB/security shims, so they are not linked):
 *  - CmpCheckKeyAccess: real node + 'ks' security-cell reads
 *    (missing cell/signature/descriptor = donor's
 *    STATUS_INSUFFICIENT_RESOURCES shape); KernelMode granted
 *    (SeAccessCheck kernel-mode semantics), UserMode
 *    STATUS_ACCESS_DENIED (no token to check a DACL against).
 *  - CmpDoAccessCheckOnSubtree: real iterative subtree walk
 *    via CmpFindSubKeyByNumber, access-checking every node,
 *    donor stack shape (CMP_MAX_REGISTRY_DEPTH bound).
 *  - CmpGetNameControlBlock / CmpDereferenceNameControlBlock-
 *    WithLock: membrane NameBlocks are uncompressed uppercase
 *    and uninterned (cm-parse-key-shims.c layout), so get
 *    allocates that exact layout (NameUpCase computed exactly,
 *    name-only ConvKey 37-chain) and deref decrements/frees.
 *    No name hash table exists in this membrane.
 *  - CmpComputeKcbConvKey: parent ConvKey + 37-chain over the
 *    NameBlock, compressed and uncompressed branches.
 *  - CmpInsertKeyHash / CmpRemoveKeyHash: real CmpCacheTable
 *    bucket insert (duplicate ConvKey+cell+hive returns the
 *    existing KCB, FakeKey cell++ quirk kept) and unlink
 *    (not-found is a loud failure, never silent).
 *  - CmpSearchForOpenSubKeys: SearchAndRehash (the rename
 *    call) collects descendant KCBs from the real hash table
 *    and rehashes each whose ConvKey changed, shallowest
 *    first so parent ConvKeys are final; SearchIfExist /
 *    SearchAndCount / SearchAndTagNoDelayClose scan the same
 *    way; SearchAndDeref (restore path, save/restore lane)
 *    marks each non-read-only descendant Delete, flushes its
 *    notifies, unlinks it from the hash and nils its cell
 *    (donor cmsubs.c shape), counting only read-only
 *    descendants it could not dereference.
 *    Donor's CmpCleanUpKCBCacheTable pre-pass has no
 *    membrane counterpart: no delayed close, KCBs clean up
 *    immediately at refcount 0 (cm-parse-key-shims.c).
 * Donor local/read-only, never committed. Membrane only: not
 * PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

void ExitProcess(unsigned long);

PCM_KEY_CONTROL_BLOCK CmpInsertKeyHash(PCM_KEY_HASH key_hash,
                                       BOOLEAN fake_key);
VOID CmpRemoveKeyHash(PCM_KEY_HASH key_hash);
VOID CmpDereferenceNameControlBlockWithLock(
    PCM_NAME_CONTROL_BLOCK ncb);

/* ---- access checks (own glue, cmse.c shape) ---- */

#ifndef RT_CM_SECURITY_REAL
/* Security lane links real cmse.o access checks. */
NTSTATUS CmpCheckKeyAccess(PHHIVE hive, HCELL_INDEX node_cell,
                           KPROCESSOR_MODE previous_mode,
                           ACCESS_MASK desired_access) {
    PCM_KEY_NODE node;
    PCM_KEY_SECURITY security;
    HCELL_INDEX security_cell;
    (void)desired_access;
    node = (PCM_KEY_NODE)HvGetCell(hive, node_cell);
    if (!node) return STATUS_INSUFFICIENT_RESOURCES;
    security_cell = node->Security;
    HvReleaseCell(hive, node_cell);
    security = (PCM_KEY_SECURITY)HvGetCell(hive, security_cell);
    if (!security) return STATUS_INSUFFICIENT_RESOURCES;
    if (security->Signature != CM_KEY_SECURITY_SIGNATURE ||
        security->DescriptorLength <
            sizeof(SECURITY_DESCRIPTOR_RELATIVE) ||
        security->DescriptorLength > 65536) {
        HvReleaseCell(hive, security_cell);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    HvReleaseCell(hive, security_cell);
    if (previous_mode != KernelMode)
        return STATUS_ACCESS_DENIED;
    return STATUS_SUCCESS;
}

typedef struct _RT_CHECK_ENTRY {
    HCELL_INDEX Cell;
    ULONG ChildIndex;
    BOOLEAN CellChecked;
} RT_CHECK_ENTRY;

NTSTATUS CmpDoAccessCheckOnSubtree(PHHIVE hive, HCELL_INDEX cell,
                                   KPROCESSOR_MODE previous_mode,
                                   ACCESS_MASK desired_access,
                                   BOOLEAN check_root) {
    RT_CHECK_ENTRY *stack;
    LONG index;
    NTSTATUS status = STATUS_INSUFFICIENT_RESOURCES;
    stack = (RT_CHECK_ENTRY *)ExAllocatePoolWithTag(
        PagedPool, sizeof(RT_CHECK_ENTRY) * CMP_MAX_REGISTRY_DEPTH,
        'kcTR');
    if (!stack) return status;
    stack[0].Cell = cell;
    stack[0].ChildIndex = 0;
    stack[0].CellChecked = !check_root;
    index = 0;
    while (index >= 0) {
        PCM_KEY_NODE node;
        if (!stack[index].CellChecked) {
            stack[index].CellChecked = TRUE;
            status = CmpCheckKeyAccess(hive, stack[index].Cell,
                                       previous_mode,
                                       desired_access);
            if (!NT_SUCCESS(status)) break;
        }
        node = (PCM_KEY_NODE)HvGetCell(hive, stack[index].Cell);
        if (!node) {
            status = STATUS_INSUFFICIENT_RESOURCES;
            break;
        }
        if (stack[index].ChildIndex <
            (ULONG)(node->SubKeyCounts[Stable] +
                    node->SubKeyCounts[Volatile])) {
            HCELL_INDEX sub = CmpFindSubKeyByNumber(
                hive, node, stack[index].ChildIndex);
            HvReleaseCell(hive, stack[index].Cell);
            if (sub == HCELL_NIL) {
                status = STATUS_INSUFFICIENT_RESOURCES;
                break;
            }
            stack[index].ChildIndex++;
            index++;
            if (index == CMP_MAX_REGISTRY_DEPTH) {
                status = STATUS_INSUFFICIENT_RESOURCES;
                break;
            }
            stack[index].Cell = sub;
            stack[index].ChildIndex = 0;
            stack[index].CellChecked = FALSE;
        } else {
            HvReleaseCell(hive, stack[index].Cell);
            index--;
        }
    }
    ExFreePoolWithTag(stack, 'kcTR');
    return status;
}

#endif /* RT_CM_SECURITY_REAL */

/* ---- name control block (own glue, membrane layout) ---- */

PCM_NAME_CONTROL_BLOCK CmpGetNameControlBlock(
    PUNICODE_STRING node_name, PBOOLEAN name_upcase) {
    PCM_NAME_CONTROL_BLOCK ncb;
    ULONG i, chars, conv = 0;
    *name_upcase = TRUE;
    chars = node_name->Length / sizeof(WCHAR);
    for (i = 0; i < chars; i++) {
        WCHAR c = node_name->Buffer[i];
        if (c != OBJ_NAME_PATH_SEPARATOR) {
            ULONG up = (ULONG)CmUpcaseUnicodeChar(c);
            if (up != (ULONG)c) *name_upcase = FALSE;
            conv = 37 * conv + up;
        }
    }
    ncb = (PCM_NAME_CONTROL_BLOCK)ExAllocatePoolWithTag(
        PagedPool,
        FIELD_OFFSET(CM_NAME_CONTROL_BLOCK, Name) +
            node_name->Length,
        CM_NAME_TAG);
    if (!ncb) return NULL;
    memset(ncb, 0,
           FIELD_OFFSET(CM_NAME_CONTROL_BLOCK, Name) +
               node_name->Length);
    ncb->Compressed = FALSE;
    ncb->RefCount = 1;
    ncb->ConvKey = conv;
    ncb->NameLength = node_name->Length;
    for (i = 0; i < chars; i++)
        ncb->Name[i] = CmUpcaseUnicodeChar(node_name->Buffer[i]);
    return ncb;
}

VOID CmpDereferenceNameControlBlockWithLock(
    PCM_NAME_CONTROL_BLOCK ncb) {
    if (!ncb) ExitProcess(6);
    if (ncb->RefCount == 0) ExitProcess(6);
    if (--ncb->RefCount == 0)
        ExFreePoolWithTag(ncb, CM_NAME_TAG);
}

/* ---- KCB hash (own glue, cmsubs.c shape) ---- */

ULONG CmpComputeKcbConvKey(PCM_KEY_CONTROL_BLOCK kcb) {
    ULONG conv = kcb->ParentKcb ? kcb->ParentKcb->ConvKey : 0;
    ULONG i, count = kcb->NameBlock->NameLength;
    if (kcb->NameBlock->Compressed) {
        PUCHAR u = (PUCHAR)kcb->NameBlock->Name;
        for (i = 0; i < count; i++)
            conv = 37 * conv +
                   (ULONG)CmUpcaseUnicodeChar((WCHAR)u[i]);
    } else {
        for (i = 0; i < count / sizeof(WCHAR); i++)
            conv = 37 * conv + (ULONG)CmUpcaseUnicodeChar(
                                   kcb->NameBlock->Name[i]);
    }
    return conv;
}

PCM_KEY_CONTROL_BLOCK CmpInsertKeyHash(PCM_KEY_HASH key_hash,
                                       BOOLEAN fake_key) {
    ULONG index = GET_HASH_INDEX(key_hash->ConvKey);
    PCM_KEY_HASH current;
    if (fake_key) key_hash->KeyCell++;
    current = CmpCacheTable[index].Entry;
    while (current) {
        if (key_hash->ConvKey == current->ConvKey &&
            key_hash->KeyCell == current->KeyCell &&
            key_hash->KeyHive == current->KeyHive)
            return CONTAINING_RECORD(current,
                                     CM_KEY_CONTROL_BLOCK, KeyHash);
        current = current->NextHash;
    }
    key_hash->NextHash = CmpCacheTable[index].Entry;
    CmpCacheTable[index].Entry = key_hash;
    return NULL;
}

VOID CmpRemoveKeyHash(PCM_KEY_HASH key_hash) {
    ULONG index = GET_HASH_INDEX(key_hash->ConvKey);
    PCM_KEY_HASH *prev = &CmpCacheTable[index].Entry;
    while (*prev) {
        if (*prev == key_hash) {
            *prev = key_hash->NextHash;
            key_hash->NextHash = NULL;
            return;
        }
        prev = &(*prev)->NextHash;
    }
    ExitProcess(6); /* not in table: membrane bug, fail loud */
}

static BOOLEAN rt_is_descendant(PCM_KEY_CONTROL_BLOCK kcb,
                                PCM_KEY_CONTROL_BLOCK ancestor) {
    PCM_KEY_CONTROL_BLOCK parent = kcb;
    ULONG diff;
    if (kcb->TotalLevels <= ancestor->TotalLevels) return FALSE;
    diff = kcb->TotalLevels - ancestor->TotalLevels;
    while (diff-- > 0) {
        parent = parent->ParentKcb;
        if (!parent) return FALSE;
    }
    return parent == ancestor;
}

ULONG CmpSearchForOpenSubKeys(PCM_KEY_CONTROL_BLOCK kcb,
                              SUBKEY_SEARCH_TYPE search_type,
                              BOOLEAN reg_lock_held_ex,
                              PVOID search_context) {
    PCM_KEY_CONTROL_BLOCK found[256];
    ULONG i, n = 0, count = 0;
    (void)reg_lock_held_ex;
    (void)search_context;
    for (i = 0; i < CmpHashTableSize; i++) {
        PCM_KEY_HASH current = CmpCacheTable[i].Entry;
        while (current) {
            PCM_KEY_CONTROL_BLOCK sub = CONTAINING_RECORD(
                current, CM_KEY_CONTROL_BLOCK, KeyHash);
            if (rt_is_descendant(sub, kcb)) {
                if (search_type == SearchIfExist) return 1;
                if (n < 256) found[n++] = sub;
                count++;
            }
            current = sub->NextHash;
        }
    }
    if (search_type == SearchAndDeref) {
        count = 0;
        for (i = 0; i < n; i++) {
            if (CmIsKcbReadOnly(found[i])) { count++; continue; }
            CmpFlushNotifiesOnKeyBodyList(found[i], TRUE);
            if (found[i]->ParentKcb)
                CmpCleanUpSubKeyInfo(found[i]->ParentKcb);
            found[i]->Delete = TRUE;
            CmpRemoveKeyHash(&found[i]->KeyHash);
            found[i]->KeyCell = HCELL_NIL;
        }
        return count;
    }
    if (search_type == SearchAndTagNoDelayClose) {
        for (i = 0; i < n; i++)
            found[i]->ExtFlags |= CM_KCB_NO_DELAY_CLOSE;
        return count;
    }
    if (search_type != SearchAndRehash) return count;
    /* Rehash shallowest first: a descendant's ConvKey chains
     * through its parent, so parents must be final first.
     * Collection above avoids mutating buckets mid-scan. */
    count = 0;
    for (;;) {
        PCM_KEY_CONTROL_BLOCK best = NULL;
        ULONG best_at = 0;
        for (i = 0; i < n; i++) {
            if (found[i] &&
                (!best ||
                 found[i]->TotalLevels < best->TotalLevels)) {
                best = found[i];
                best_at = i;
            }
        }
        if (!best) break;
        found[best_at] = NULL;
        {
            ULONG conv = CmpComputeKcbConvKey(best);
            if (conv != best->ConvKey) {
                CmpRemoveKeyHash(&best->KeyHash);
                best->ConvKey = conv;
                CmpInsertKeyHash(&best->KeyHash, FALSE);
                count++;
            }
        }
    }
    return count;
}

/* ---- NtRenameKey-shaped wrapper (own glue, ntapi sequence) ---- */

NTSTATUS rt_cm_rename_key_cb(PVOID object, PUNICODE_STRING new_name,
                             KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    NTSTATUS status = STATUS_SUCCESS;
    ULONG i;
    if (!body || body->Type != KEY_BODY_TYPE ||
        !body->KeyControlBlock || !new_name || !new_name->Buffer)
        return STATUS_INVALID_PARAMETER;
    if (new_name->Length > REG_MAX_KEY_NAME_LENGTH ||
        new_name->Length == 0 ||
        (new_name->Length & (sizeof(WCHAR) - 1)) != 0)
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < new_name->Length / sizeof(WCHAR); i++)
        if (new_name->Buffer[i] == OBJ_NAME_PATH_SEPARATOR)
            return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (CmAreCallbacksRegistered()) {
        REG_RENAME_KEY_INFORMATION info;
        info.Object = body;
        info.NewName = new_name;
        status = CmpCallCallBacks(RegNtPreRenameKey, &info, TRUE,
                                  RegNtPostRenameKey, body);
    }
    if (NT_SUCCESS(status)) {
        CmpLockRegistryExclusive();
        CmpFlushNotifiesOnKeyBodyList(body->KeyControlBlock, TRUE);
        if (CmIsKcbReadOnly(body->KeyControlBlock))
            status = STATUS_ACCESS_DENIED;
        else
            status = CmRenameKey(body->KeyControlBlock, *new_name,
                                 mode);
        CmpUnlockRegistry();
        CmPostCallbackNotification(RegNtPostRenameKey, body,
                                   status);
    }
    return status;
}
