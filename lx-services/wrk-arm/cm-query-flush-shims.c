/* Own glue: query/flush closure over real WRK cmapi.o
 * (CmQueryKey/CmFlushKey) + cmsubs2.o (CmpQueryKeyData/
 * CmpQueryKeyDataFromCache) + hivesync.o (HvSyncHive/
 * HvHiveWillShrink), on the proven enumerate/delete closure
 * (cmapi2/cmtredel/cmparse/cmparse2/cmindex/cmvalue/cmname/
 * hive*.o, own KCB/Ob/Se/cache shims). No new donor TU is
 * linked: CmQueryKey/CmFlushKey already live in cmapi.o.
 *
 * Own pieces, labelled exact:
 *  - rt_cm_query_key: CmQueryKey takes no processor mode (the
 *    Nt layer checks access); the membrane has no subject
 *    token, so UserMode is denied STATUS_ACCESS_DENIED here,
 *    KernelMode goes to the real CmQueryKey. No fake grant.
 *  - rt_cm_flush_key: same UserMode deny; KernelMode follows
 *    the real NtFlushKey locking shape (registry lock + KCB
 *    shared lock, deleted KCB -> STATUS_KEY_DELETED, then
 *    real CmFlushKey(kcb, FALSE)). CmFlushKey itself calls
 *    real HvSyncHive, which writes through the hive file
 *    callbacks the test supplies (primary file only; this
 *    membrane hive has no log file, FileTypes=0, so crash
 *    recovery via .LOG is NOT proven here).
 * Donor local/read-only, never committed. Membrane only: not
 * PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

static BOOLEAN rt_body_ok(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock != NULL;
}

NTSTATUS rt_cm_query_key(PVOID object,
                         KEY_INFORMATION_CLASS class_,
                         PVOID info, ULONG length,
                         PULONG result_length,
                         KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object) || !result_length)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmQueryKey(((PCM_KEY_BODY)object)->KeyControlBlock,
                      class_, info, length, result_length);
}

NTSTATUS rt_cm_flush_key(PVOID object, KPROCESSOR_MODE mode) {
    PCM_KEY_CONTROL_BLOCK kcb;
    NTSTATUS status;
    if (!rt_body_ok(object)) return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    kcb = ((PCM_KEY_BODY)object)->KeyControlBlock;
    CmpLockRegistry();
    CmpLockKCBShared(kcb);
    if (kcb->Delete)
        status = STATUS_KEY_DELETED;
    else
        status = CmFlushKey(kcb, FALSE);
    CmpUnlockKCB(kcb);
    CmpUnlockRegistry();
    return status;
}
