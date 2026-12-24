/* Own glue: WRK cm query-multiple-value closure.
 * Relevance, plain words: registry truth is core to one
 * root/session/shell/profile -- UE-V profile hive reads
 * need exact multi-value query semantics answered by the
 * NK/WRK arm, not faked, so Windows apps see one
 * coherent registry on Linux.
 *
 * The donor tree DOES have it: real
 * CmQueryMultipleValueKey in cmapi.o (already linked by
 * the value/query lanes, never exercised). This file
 * adds only the NtQueryMultipleValueKey-shaped wrapper
 * (ntapi.c not linked), mirroring that layer's contract:
 * UserMode -> STATUS_ACCESS_DENIED (membrane has no
 * subject token / KEY_QUERY_VALUE grant, same shape as
 * rt_cm_query_value_key; no fake UserMode grant),
 * EntryCount > 0x10000 -> STATUS_INSUFFICIENT_RESOURCES
 * (donor Nt layer's anti-overflow cap), NULL body /
 * entries / buffer-length, NULL value buffer with a
 * nonzero length, and NULL ValueName (or NULL name
 * buffer with nonzero length) -> STATUS_INVALID_PARAMETER
 * (the real Cm body dereferences ValueName unchecked in
 * KernelMode; the Nt layer probes it, so the wrapper
 * must reject it instead of faulting). Empty name is
 * the default value and is legal. Everything else --
 * alignment, overflow/required-length accounting,
 * missing-value break, deleted-key rejection -- is the
 * real donor body's own semantics, not reimplemented.
 * Registry callbacks (RegNtPre/PostQueryMultipleValueKey)
 * are not fired by this wrapper, same as the value lane;
 * not proven here. Donor local/read-only, never
 * committed. Membrane only: container Wine proof is not
 * PC proof, not NK guest proof, driver not ready,
 * RustyTree not fully built. */
#include "cmp.h"

NTSTATUS rt_cm_query_multiple_value_key(
    PVOID object, PKEY_VALUE_ENTRY entries, ULONG entry_count,
    PVOID value_buffer, PULONG buffer_length,
    PULONG required_length, KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    ULONG i;
    if (!body || body->Type != KEY_BODY_TYPE ||
        !body->KeyControlBlock || !buffer_length)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (entry_count > 0x10000)
        return STATUS_INSUFFICIENT_RESOURCES;
    if (entry_count && !entries)
        return STATUS_INVALID_PARAMETER;
    if (!value_buffer && *buffer_length)
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < entry_count; i++) {
        if (!entries[i].ValueName ||
            (!entries[i].ValueName->Buffer &&
             entries[i].ValueName->Length))
            return STATUS_INVALID_PARAMETER;
    }
    return CmQueryMultipleValueKey(body->KeyControlBlock,
                                   entries, entry_count,
                                   value_buffer, buffer_length,
                                   required_length);
}
