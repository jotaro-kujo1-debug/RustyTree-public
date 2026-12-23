/* Own glue: value set/query closure over real WRK cmapi.o
 * (CmSetValueKey/CmQueryValueKey, already in the enumerate/
 * delete + query/flush closure) + cmsubs2.o
 * (CmpQueryKeyValueData) + cmvalue.o (small/external/big-data
 * storage), on the proven query/flush closure. No new donor
 * TU is linked: both entry points already live in cmapi.o.
 * This replaces the create lane's rt_cm_set_value own glue
 * over cmvalue primitives with the real CmSetValueKey entry
 * point for this lane; the older lanes keep their glue.
 *
 * Own pieces, labelled exact:
 *  - rt_cm_set_value_key / rt_cm_query_value_key: Cm* entry
 *    points take no processor mode (the Nt layer checks
 *    access); the membrane has no subject token, so UserMode
 *    is denied STATUS_ACCESS_DENIED here, KernelMode goes to
 *    the real Cm* function. No fake UserMode grant. The Cm
 *    layer itself defines no value-type validation and no
 *    name/data size cap (those live in the Nt layer, not
 *    linked here); storage classes it does define: inline
 *    <=4 bytes, external cell, big-data list >0x3fd8 bytes
 *    on this hive version.
 *  - CmpFindValueByNameFromCache: cmtree.c does not compile
 *    under clang (MSVC rvalue-address extension), so this is
 *    an own implementation of the donor's WIN64 behaviour
 *    only, same as the enumerate/delete cache helpers: the
 *    value list/index are never cached on WIN64
 *    (IndexCached/ValueCached always FALSE), so it walks the
 *    real value list cells via the own
 *    CmpGetValueListFromCache/CmpGetValueKeyFromCache helpers
 *    and compares each stored name case-insensitively
 *    (compressed names via real cmname.o
 *    CmpCompareCompressedName). Not found (including an
 *    empty value list) returns SearchFail, which the real
 *    CmQueryValueKey maps to STATUS_OBJECT_NAME_NOT_FOUND.
 *    The enumerate/delete shims' loud stub for this symbol
 *    is compiled out with -DRT_CM_VALUE_REAL in this lane
 *    only; other lanes keep the loud stub.
 * Donor local/read-only, never committed. Membrane only: not
 * PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

static BOOLEAN rt_body_ok(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock != NULL;
}

NTSTATUS rt_cm_set_value_key(PVOID object, PUNICODE_STRING name,
                             ULONG type, PVOID data, ULONG size,
                             KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object) || !name)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmSetValueKey(((PCM_KEY_BODY)object)->KeyControlBlock,
                         name, type, data, size);
}

NTSTATUS rt_cm_query_value_key(PVOID object, PUNICODE_STRING name,
                               KEY_VALUE_INFORMATION_CLASS class_,
                               PVOID info, ULONG length,
                               PULONG result_length,
                               KPROCESSOR_MODE mode) {
    if (!rt_body_ok(object) || !name || !result_length)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    return CmQueryValueKey(
        ((PCM_KEY_BODY)object)->KeyControlBlock, *name, class_,
        info, length, result_length);
}

/* Real RtlCompareMemory semantics: length of the matching
 * prefix. Reached by real CmSetValueKey's identical-value
 * cache compare; the loud __imp_ stub is compiled out with
 * -DRT_CM_VALUE_REAL in this lane only. */
static SIZE_T rt_rtl_compare_memory(const void *a, const void *b,
                                    SIZE_T length) {
    const unsigned char *pa = (const unsigned char *)a;
    const unsigned char *pb = (const unsigned char *)b;
    SIZE_T i = 0;
    while (i < length && pa[i] == pb[i]) i++;
    return i;
}
PVOID __imp_RtlCompareMemory = (PVOID)rt_rtl_compare_memory;

VALUE_SEARCH_RETURN_TYPE CmpFindValueByNameFromCache(
    PCM_KEY_CONTROL_BLOCK kcb, PUNICODE_STRING name,
    PPCM_CACHED_VALUE *containing_list, ULONG *index,
    PCM_KEY_VALUE *value, BOOLEAN *value_cached,
    PHCELL_INDEX cell_to_release) {
    PCELL_DATA list = NULL;
    BOOLEAN index_cached = FALSE;
    HCELL_INDEX list_to_release = HCELL_NIL;
    ULONG current;
    VALUE_SEARCH_RETURN_TYPE ret;

    *containing_list = NULL;
    *value = NULL;
    *value_cached = FALSE;
    *cell_to_release = HCELL_NIL;
    if (kcb->ValueCache.Count == 0) return SearchFail;
    ret = CmpGetValueListFromCache(kcb, &list, &index_cached,
                                   &list_to_release);
    if (ret != SearchSuccess) return ret;
    for (current = 0; current < kcb->ValueCache.Count; current++) {
        UNICODE_STRING candidate;
        LONG result;
        if (*cell_to_release != HCELL_NIL) {
            HvReleaseCell(kcb->KeyHive, *cell_to_release);
            *cell_to_release = HCELL_NIL;
        }
        ret = CmpGetValueKeyFromCache(kcb, list, current,
                                      containing_list, value,
                                      index_cached, value_cached,
                                      cell_to_release);
        if (ret != SearchSuccess) break;
        if ((*value)->Flags & VALUE_COMP_NAME) {
            result = CmpCompareCompressedName(
                name, (*value)->Name, (*value)->NameLength, 0);
        } else {
            candidate.Length = (*value)->NameLength;
            candidate.MaximumLength = candidate.Length;
            candidate.Buffer = (*value)->Name;
            result = RtlCompareUnicodeString(name, &candidate,
                                             TRUE);
        }
        if (result == 0) {
            *index = current;
            if (list_to_release != HCELL_NIL)
                HvReleaseCell(kcb->KeyHive, list_to_release);
            return SearchSuccess;
        }
    }
    if (*cell_to_release != HCELL_NIL) {
        HvReleaseCell(kcb->KeyHive, *cell_to_release);
        *cell_to_release = HCELL_NIL;
    }
    *value = NULL;
    if (list_to_release != HCELL_NIL)
        HvReleaseCell(kcb->KeyHive, list_to_release);
    return SearchFail;
}
