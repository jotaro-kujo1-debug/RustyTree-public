/* Own glue: WRK cm save-merged-keys closure.
 * Relevance, plain words: RustyTree runs Windows apps
 * natively on Linux under one root/session/shell/profile;
 * UE-V profile semantics need a per-user virtual hive
 * merged over a base hive with the user tree winning
 * duplicates, answered by our registry arm off NK (NK
 * upstream untouched). CmSaveMergedKeys is exactly that
 * merge verb, so closing it moves that shape forward.
 *
 * The donor tree DOES have it: real CmSaveMergedKeys in
 * cmsavres.o (already linked by the save/restore lane,
 * 5991e58, but never exercised), real CmpMergeKeyValues
 * and CmpCopySyncTree (CmpMergeTrees macro) in
 * cmtrecpy.o, real CmpCreateTemporaryHive/
 * CmpDestroyTemporaryHive in cmsavres.o. This file adds
 * only the NtSaveMergedKeys-shaped wrapper (ntapi.c not
 * linked): UserMode -> STATUS_PRIVILEGE_NOT_HELD (donor
 * checks SeBackupPrivilege; membrane has no token,
 * KernelMode caller is the system stand-in, same shape
 * as rt_cm_save_key), invalid body/file ->
 * STATUS_INVALID_PARAMETER, then real CmSaveMergedKeys
 * on the two bodies' KCBs. Same-hive, deleted-key and
 * NOLAZY-dirty rejection are the real donor body's own
 * checks, not reimplemented here. Donor local/read-only,
 * never committed. Membrane only: container Wine proof
 * is not PC proof, not NK guest proof, driver not
 * ready, RustyTree not fully built. */
#include "cmp.h"

static BOOLEAN rt_merged_body_valid(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock;
}

NTSTATUS rt_cm_save_merged_keys(PVOID high_object,
                                PVOID low_object, HANDLE file,
                                KPROCESSOR_MODE mode) {
    PCM_KEY_BODY high = (PCM_KEY_BODY)high_object;
    PCM_KEY_BODY low = (PCM_KEY_BODY)low_object;
    if (!rt_merged_body_valid(high_object) ||
        !rt_merged_body_valid(low_object) ||
        !file || file == (HANDLE)-1)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    return CmSaveMergedKeys(high->KeyControlBlock,
                            low->KeyControlBlock, file);
}
