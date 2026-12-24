/* Own glue: WRK cm lock-key-for-write closure.
 * Relevance, plain words: registry truth and locking
 * are core to one root/session/shell/profile -- the
 * UE-V profile hive, NK arms and fences need a key
 * that can be locked against writes exactly like
 * Windows, or profile/session state races while
 * Windows apps run natively on Linux under one
 * coherent profile. Shell direction note (Mikal
 * 2026-12-23): the shell behaves like DWM, not a WDM
 * driver; this lane builds no driver, registry arm
 * only.
 *
 * The donor tree DOES have it: real CmLockKcbForWrite
 * in cmapi.o (already linked by the value/query
 * lanes, never exercised; CmReplaceKey and
 * CmRenameValueKey remain declaration-only,
 * untouched). This file adds only the
 * NtLockRegistryKey-shaped wrapper (ntapi.c not
 * linked), mirroring that layer's contract and
 * order: privilege first -- anything but KernelMode
 * -> STATUS_PRIVILEGE_NOT_HELD (donor checks
 * PreviousMode plus SeLockMemoryPrivilege before
 * referencing the handle; membrane has no subject
 * token, no fake UserMode grant), even for a NULL
 * body, exactly as donor order. NULL/wrong-type
 * body -> STATUS_INVALID_PARAMETER (donor references
 * the handle with KEY_WRITE against the key object
 * type; wrapper rejects instead of faulting).
 * Everything else is the real donor body's own
 * semantics, not reimplemented: deleted KCB ->
 * STATUS_KEY_DELETED; otherwise it tags the KCB
 * read-only plus no-delay-close and adds one
 * artificial refcount so the tag stays in memory,
 * then returns SUCCESS. There is no unlock verb in
 * the donor contract: a second lock succeeds again
 * and adds another refcount, and the read-only tag
 * is in-memory only (nothing is written to the hive
 * cell), so it does not persist across a fresh
 * process/reopen. Write blocking itself lives in
 * the consumers of the tag (donor Nt layer and parse
 * path check CmIsKcbReadOnly), proven in the test
 * through the set-information wrapper and real
 * subkey create under a locked parent. Donor
 * local/read-only, never committed. Membrane only:
 * container Wine proof is not PC proof, not NK
 * guest proof, driver not ready, RustyTree not
 * fully built. */
#include "cmp.h"

NTSTATUS rt_cm_lock_registry_key(PVOID object,
                                 KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    if (!body || body->Type != KEY_BODY_TYPE ||
        !body->KeyControlBlock)
        return STATUS_INVALID_PARAMETER;
    CmpLockRegistry();
    {
        NTSTATUS status = CmLockKcbForWrite(body->KeyControlBlock);
        CmpUnlockRegistry();
        return status;
    }
}
