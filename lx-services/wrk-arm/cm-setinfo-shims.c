/* Own glue: WRK cm set-information-key closure.
 * Relevance, plain words: registry truth is core to one
 * root/session/shell/profile -- UE-V profile hive
 * semantics need exact NtSetInformationKey-class
 * behavior (last-write-time + user flags) answered by
 * the NK/WRK arm, not faked, so Windows apps see one
 * coherent registry on Linux.
 *
 * The donor tree DOES have them: real
 * CmSetLastWriteTimeKey + CmSetKeyUserFlags in cmapi.o
 * (already linked by the value/query lanes, never
 * exercised). This file adds only the
 * NtSetInformationKey-shaped wrapper (ntapi.c not
 * linked), mirroring that layer's contract and order:
 * class/length validated first (unknown class ->
 * STATUS_INVALID_INFO_CLASS, wrong length for the
 * class -> STATUS_INFO_LENGTH_MISMATCH; 8 B write-time,
 * 4 B user-flags), NULL info -> STATUS_INVALID_PARAMETER
 * (the Nt layer probes it; the wrapper rejects instead
 * of faulting), NULL/wrong-type body ->
 * STATUS_INVALID_PARAMETER, UserMode ->
 * STATUS_ACCESS_DENIED (membrane has no subject token /
 * KEY_SET_VALUE grant, same shape as the value lanes;
 * no fake UserMode grant), read-only KCB ->
 * STATUS_ACCESS_DENIED (donor Nt layer's CmIsKcbReadOnly
 * pre-check). Everything else -- deleted-key rejection
 * (checked before flag validity in the real body),
 * user-flags valid mask 0xF, node/KCB cache sync,
 * SetKeyUserFlags bumping LastWriteTime to system time,
 * dirty-cell marking so flush persists both -- is the
 * real donor bodies' own semantics, not reimplemented.
 * Registry callbacks (RegNtPre/PostSetInformationKey)
 * are not fired by this wrapper, same as the value
 * lane; not proven here. Donor local/read-only, never
 * committed. Membrane only: container Wine proof is not
 * PC proof, not NK guest proof, driver not ready,
 * RustyTree not fully built. */
#include "cmp.h"

NTSTATUS rt_cm_set_information_key(
    PVOID object, KEY_SET_INFORMATION_CLASS class_,
    PVOID info, ULONG length, KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    LARGE_INTEGER write_time;
    ULONG user_flags;
    switch (class_) {
    case KeyWriteTimeInformation:
        if (length != sizeof(KEY_WRITE_TIME_INFORMATION))
            return STATUS_INFO_LENGTH_MISMATCH;
        if (!info) return STATUS_INVALID_PARAMETER;
        write_time = *(PLARGE_INTEGER)info;
        break;
    case KeyUserFlagsInformation:
        if (length != sizeof(KEY_USER_FLAGS_INFORMATION))
            return STATUS_INFO_LENGTH_MISMATCH;
        if (!info) return STATUS_INVALID_PARAMETER;
        user_flags = *(PULONG)info;
        break;
    default:
        return STATUS_INVALID_INFO_CLASS;
    }
    if (!body || body->Type != KEY_BODY_TYPE ||
        !body->KeyControlBlock)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (CmIsKcbReadOnly(body->KeyControlBlock))
        return STATUS_ACCESS_DENIED;
    if (class_ == KeyWriteTimeInformation)
        return CmSetLastWriteTimeKey(body->KeyControlBlock,
                                     &write_time);
    return CmSetKeyUserFlags(body->KeyControlBlock, user_flags);
}
