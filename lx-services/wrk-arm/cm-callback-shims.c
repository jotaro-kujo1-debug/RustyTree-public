/* Own glue: registry-callback notify closure over the real
 * WRK cmhook.o (CmRegisterCallback/CmUnRegisterCallback/
 * CmpCallCallBacks/CmpInitCallback, linked for the first time;
 * the parse shims' stub is compiled out with
 * -DRT_CM_CALLBACK_REAL in this lane only). Create/open
 * pre/post invocation is the real cmparse.c call site; the
 * set/delete-value/delete-key invocation points live in the
 * donor Nt layer (ntapi.c, not linked), so own wrappers below
 * mirror its exact sequence around the real Cm* entry points:
 * pre via CmpCallCallBacks(Wind=TRUE, PostType, Object) gated
 * on CmAreCallbacksRegistered(), veto status propagates and
 * the operation is not executed, post via
 * CmPostCallbackNotification with REG_POST_OPERATION_
 * INFORMATION{Object,Status}, post return disregarded. The
 * unwind post for callbacks invoked before a veto is the real
 * CmpCallCallBacks behaviour, not reimplemented here.
 *
 * WRK v1.2 has no CmRegisterCallbackEx (Vista+ altitude
 * model; verified absent from the donor tree and headers).
 * Own glue, labelled exact:
 *  - Ex callback-block primitives (ExAllocateCallBack,
 *    ExFreeCallBack, ExInitializeCallBack,
 *    ExCompareExchangeCallBack, ExReferenceCallBackBlock,
 *    ExDereferenceCallBackBlock, ExWaitForCallBacks,
 *    ExGetCallBackBlockRoutine/Context): real EX_FAST_REF
 *    pointer masking and EX_RUNDOWN_REF count/active-bit
 *    semantics, single-threaded membrane (no SMP fast-ref
 *    refcount batching; RefCnt bits preserved, never used).
 *  - CmRegisterCallbackEx: altitude table (max 32) dispatched
 *    through ONE real CmRegisterCallback registration made on
 *    first Ex registration. Pre notifications run highest
 *    altitude first, post lowest first (minifilter convention;
 *    Microsoft docs confirm altitude ordering and
 *    STATUS_FLT_INSTANCE_ALTITUDE_COLLISION=0xc01c0011 on
 *    duplicate altitude, direction not stated there — labelled
 *    unresolved, this lane proves our order, not Windows').
 *    Duplicate altitude by numeric value (leading zeros and
 *    fraction ignored as value) fails closed
 *    STATUS_FLT_INSTANCE_ALTITUDE_COLLISION. Malformed
 *    altitude (empty, non-digit, second dot, no digit before
 *    or after dot, integer part >9999999), NULL
 *    Function/Altitude/Cookie, or non-NULL Reserved fail
 *    closed STATUS_INVALID_PARAMETER. Driver pointer is
 *    stored, not validated (no driver object in membrane).
 *    Cookie is a tagged counter, distinct from real
 *    time-based cookies. The dispatcher stays registered
 *    after the last Ex unregister (CmpCallBackCount stays
 *    >=1, dispatcher no-ops on an empty table). Recursion
 *    suppression is the real cmhook per-callback thread check
 *    at dispatcher granularity: a registry operation issued
 *    from inside an Ex callback gets no Ex notifications
 *    (plain CmRegisterCallback callbacks still fire).
 *    STATUS_CALLBACK_BYPASS is not honoured: it propagates
 *    as an exact veto status and the operation is skipped.
 *  - rt_cm_unregister_callback: Ex cookies are removed from
 *    the altitude table; any other cookie goes to the real
 *    CmUnRegisterCallback (bad cookie = its exact
 *    STATUS_INVALID_PARAMETER). Real Windows unregisters
 *    both kinds through CmUnRegisterCallback; the membrane
 *    split is labelled, the real symbol stays linked.
 *  - rt_cm_set_value_key_cb / rt_cm_delete_value_key_cb /
 *    rt_cm_delete_key_cb: UserMode denied
 *    STATUS_ACCESS_DENIED (no subject token, same as prior
 *    lanes), KernelMode runs pre -> real Cm* -> post. The Nt
 *    layer's CmIsKcbReadOnly pre-check is not mirrored (this
 *    hive is writable; Cm* deleted-key checks still apply).
 *    Query/enumerate/rename/set-information callback paths
 *    are not wired in this lane.
 * Donor local/read-only, never committed. Membrane only: not
 * PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

void Sleep(unsigned long);

#define RT_STATUS_FLT_ALTITUDE_COLLISION ((NTSTATUS)0xC01C0011)

/* ---- Ex callback-block primitives (own glue) ---- */

VOID ExInitializeCallBack(PEX_CALLBACK callback) {
    callback->RoutineBlock.Object = NULL;
}

PEX_CALLBACK_ROUTINE_BLOCK ExAllocateCallBack(
    PEX_CALLBACK_FUNCTION function, PVOID context) {
    PEX_CALLBACK_ROUTINE_BLOCK block =
        (PEX_CALLBACK_ROUTINE_BLOCK)ExAllocatePoolWithTag(
            PagedPool, sizeof(EX_CALLBACK_ROUTINE_BLOCK), 'bcXR');
    if (!block) return NULL;
    memset(block, 0, sizeof *block);
    block->Function = function;
    block->Context = context;
    return block;
}

VOID ExFreeCallBack(PEX_CALLBACK_ROUTINE_BLOCK block) {
    if (block) ExFreePoolWithTag(block, 'bcXR');
}

static PEX_CALLBACK_ROUTINE_BLOCK rt_fast_ref_block(PEX_CALLBACK cb) {
    return (PEX_CALLBACK_ROUTINE_BLOCK)(
        (ULONG_PTR)cb->RoutineBlock.Object & ~(ULONG_PTR)0xF);
}

BOOLEAN ExCompareExchangeCallBack(PEX_CALLBACK callback,
                                  PEX_CALLBACK_ROUTINE_BLOCK new_block,
                                  PEX_CALLBACK_ROUTINE_BLOCK old_block) {
    ULONG_PTR current = (ULONG_PTR)callback->RoutineBlock.Object;
    if (rt_fast_ref_block(callback) != old_block) return FALSE;
    callback->RoutineBlock.Object =
        (PVOID)((ULONG_PTR)new_block | (current & 0xF));
    return TRUE;
}

PEX_CALLBACK_ROUTINE_BLOCK ExReferenceCallBackBlock(
    PEX_CALLBACK callback) {
    PEX_CALLBACK_ROUTINE_BLOCK block = rt_fast_ref_block(callback);
    if (!block) return NULL;
    if (block->RundownProtect.Count & EX_RUNDOWN_ACTIVE)
        return NULL;
    block->RundownProtect.Count += EX_RUNDOWN_COUNT_INC;
    return block;
}

VOID ExDereferenceCallBackBlock(PEX_CALLBACK callback,
                                PEX_CALLBACK_ROUTINE_BLOCK block) {
    (void)callback;
    if (block) block->RundownProtect.Count -= EX_RUNDOWN_COUNT_INC;
}

VOID ExWaitForCallBacks(PEX_CALLBACK_ROUTINE_BLOCK block) {
    if (!block) return;
    block->RundownProtect.Count |= EX_RUNDOWN_ACTIVE;
    while (block->RundownProtect.Count != EX_RUNDOWN_ACTIVE)
        Sleep(1);
}

PEX_CALLBACK_FUNCTION ExGetCallBackBlockRoutine(
    PEX_CALLBACK_ROUTINE_BLOCK block) {
    return block ? block->Function : NULL;
}

PVOID ExGetCallBackBlockContext(PEX_CALLBACK_ROUTINE_BLOCK block) {
    return block ? block->Context : NULL;
}

/* ---- CmRegisterCallbackEx altitude dispatcher (own glue) ---- */

#define RT_EX_MAX_CALLBACKS 32
#define RT_EX_COOKIE_TAG 0x5254434D00000000ULL

typedef struct _RT_EX_CALLBACK {
    BOOLEAN Used;
    ULONG64 AltitudeKey; /* integer * 1000000 + fraction */
    LARGE_INTEGER Cookie;
    PEX_CALLBACK_FUNCTION Function;
    PVOID Context;
    PVOID Driver;
} RT_EX_CALLBACK;

static RT_EX_CALLBACK rt_ex_table[RT_EX_MAX_CALLBACKS];
static ULONG rt_ex_count;
static ULONG64 rt_ex_cookie_counter;
static BOOLEAN rt_ex_dispatcher_registered;
static LARGE_INTEGER rt_ex_dispatcher_cookie;

ULONG rt_cm_ex_callback_count(void) { return rt_ex_count; }
ULONG rt_cm_callback_count(void) { return CmpCallBackCount; }

static BOOLEAN rt_is_pre_class(REG_NOTIFY_CLASS type) {
    switch (type) {
    case RegNtPreDeleteKey:
    case RegNtPreSetValueKey:
    case RegNtPreDeleteValueKey:
    case RegNtPreSetInformationKey:
    case RegNtPreRenameKey:
    case RegNtPreEnumerateKey:
    case RegNtPreEnumerateValueKey:
    case RegNtPreQueryKey:
    case RegNtPreQueryValueKey:
    case RegNtPreQueryMultipleValueKey:
    case RegNtPreCreateKey:
    case RegNtPreOpenKey:
    case RegNtPreKeyHandleClose:
    case RegNtPreCreateKeyEx:
    case RegNtPreOpenKeyEx:
        return TRUE;
    default:
        return FALSE;
    }
}

static REG_NOTIFY_CLASS rt_post_class(REG_NOTIFY_CLASS type) {
    switch (type) {
    case RegNtPreDeleteKey: return RegNtPostDeleteKey;
    case RegNtPreSetValueKey: return RegNtPostSetValueKey;
    case RegNtPreDeleteValueKey: return RegNtPostDeleteValueKey;
    case RegNtPreSetInformationKey:
        return RegNtPostSetInformationKey;
    case RegNtPreRenameKey: return RegNtPostRenameKey;
    case RegNtPreEnumerateKey: return RegNtPostEnumerateKey;
    case RegNtPreEnumerateValueKey:
        return RegNtPostEnumerateValueKey;
    case RegNtPreQueryKey: return RegNtPostQueryKey;
    case RegNtPreQueryValueKey: return RegNtPostQueryValueKey;
    case RegNtPreQueryMultipleValueKey:
        return RegNtPostQueryMultipleValueKey;
    case RegNtPreCreateKey: return RegNtPostCreateKey;
    case RegNtPreOpenKey: return RegNtPostOpenKey;
    case RegNtPreKeyHandleClose: return RegNtPostKeyHandleClose;
    case RegNtPreCreateKeyEx: return RegNtPostCreateKeyEx;
    case RegNtPreOpenKeyEx: return RegNtPostOpenKeyEx;
    default: return type;
    }
}

static PVOID rt_pre_object(REG_NOTIFY_CLASS type, PVOID argument2) {
    if (!argument2) return NULL;
    if (type == RegNtPreCreateKeyEx || type == RegNtPreOpenKeyEx ||
        type == RegNtPreCreateKey || type == RegNtPreOpenKey)
        return ((PREG_CREATE_KEY_INFORMATION)argument2)->RootObject;
    /* every other pre information struct has Object first */
    return *(PVOID *)argument2;
}

static NTSTATUS rt_ex_dispatch(PVOID context, PVOID argument1,
                               PVOID argument2) {
    REG_NOTIFY_CLASS type =
        (REG_NOTIFY_CLASS)(ULONG_PTR)argument1;
    ULONG order[RT_EX_MAX_CALLBACKS];
    ULONG n = 0, i, j;
    (void)context;
    for (i = 0; i < RT_EX_MAX_CALLBACKS; i++)
        if (rt_ex_table[i].Used) order[n++] = i;
    /* insertion sort ascending by altitude key */
    for (i = 1; i < n; i++) {
        ULONG v = order[i];
        j = i;
        while (j > 0 && rt_ex_table[order[j - 1]].AltitudeKey >
                            rt_ex_table[v].AltitudeKey) {
            order[j] = order[j - 1];
            j--;
        }
        order[j] = v;
    }
    if (rt_is_pre_class(type)) {
        NTSTATUS status = STATUS_SUCCESS;
        ULONG invoked_mask = 0;
        for (i = n; i-- > 0;) {
            RT_EX_CALLBACK *e = &rt_ex_table[order[i]];
            status = e->Function(e->Context, argument1, argument2);
            if (!NT_SUCCESS(status)) {
                /* The dispatcher is the vetoing callback at the
                 * real vector level, so CmpCallCallBacks will
                 * not call it back with the post class; unwind
                 * the Ex callbacks that already saw pre here,
                 * ascending, mirroring the real unwind shape
                 * (REG_POST_OPERATION_INFORMATION{Object,
                 * veto status}, vetoing callback gets no post). */
                REG_POST_OPERATION_INFORMATION post;
                REG_NOTIFY_CLASS post_type = rt_post_class(type);
                post.Object = rt_pre_object(type, argument2);
                post.Status = status;
                for (j = 0; j < n; j++) {
                    RT_EX_CALLBACK *u = &rt_ex_table[order[j]];
                    if (invoked_mask & (1UL << order[j]))
                        u->Function(u->Context,
                                    (PVOID)(ULONG_PTR)post_type,
                                    &post);
                }
                return status;
            }
            invoked_mask |= (1UL << order[i]);
        }
        return STATUS_SUCCESS;
    }
    /* post (normal completion, or real unwind after a plain
     * callback later in the vector vetoed): all, ascending */
    for (i = 0; i < n; i++) {
        RT_EX_CALLBACK *e = &rt_ex_table[order[i]];
        e->Function(e->Context, argument1, argument2);
    }
    return STATUS_SUCCESS;
}

static BOOLEAN rt_parse_altitude(PUNICODE_STRING altitude,
                                 ULONG64 *key) {
    ULONG i, chars, int_digits = 0, frac_digits = 0;
    ULONG64 int_part = 0, frac_part = 0;
    BOOLEAN seen_dot = FALSE;
    if (!altitude || !altitude->Buffer) return FALSE;
    if (altitude->Length == 0 || (altitude->Length & 1))
        return FALSE;
    chars = altitude->Length / sizeof(WCHAR);
    for (i = 0; i < chars; i++) {
        WCHAR c = altitude->Buffer[i];
        if (c == L'.') {
            if (seen_dot || int_digits == 0) return FALSE;
            seen_dot = TRUE;
            continue;
        }
        if (c < L'0' || c > L'9') return FALSE;
        if (!seen_dot) {
            int_part = int_part * 10 + (ULONG64)(c - L'0');
            if (int_part > 9999999) return FALSE;
            int_digits++;
        } else {
            if (frac_digits < 6)
                frac_part = frac_part * 10 + (ULONG64)(c - L'0');
            frac_digits++;
        }
    }
    if (int_digits == 0) return FALSE;
    if (seen_dot && frac_digits == 0) return FALSE;
    while (frac_digits < 6) {
        frac_part *= 10;
        frac_digits++;
    }
    *key = int_part * 1000000 + frac_part;
    return TRUE;
}

NTSTATUS CmRegisterCallbackEx(PEX_CALLBACK_FUNCTION function,
                              PUNICODE_STRING altitude,
                              PVOID driver, PVOID context,
                              PLARGE_INTEGER cookie,
                              PVOID reserved) {
    ULONG64 key;
    ULONG i;
    NTSTATUS status;
    if (!function || !altitude || !cookie || reserved)
        return STATUS_INVALID_PARAMETER;
    if (!rt_parse_altitude(altitude, &key))
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < RT_EX_MAX_CALLBACKS; i++)
        if (rt_ex_table[i].Used &&
            rt_ex_table[i].AltitudeKey == key)
            return RT_STATUS_FLT_ALTITUDE_COLLISION;
    if (!rt_ex_dispatcher_registered) {
        status = CmRegisterCallback(rt_ex_dispatch, NULL,
                                    &rt_ex_dispatcher_cookie);
        if (!NT_SUCCESS(status)) return status;
        rt_ex_dispatcher_registered = TRUE;
    }
    for (i = 0; i < RT_EX_MAX_CALLBACKS; i++) {
        if (!rt_ex_table[i].Used) {
            rt_ex_table[i].Used = TRUE;
            rt_ex_table[i].AltitudeKey = key;
            rt_ex_table[i].Function = function;
            rt_ex_table[i].Context = context;
            rt_ex_table[i].Driver = driver;
            rt_ex_table[i].Cookie.QuadPart = (LONGLONG)(
                RT_EX_COOKIE_TAG | (++rt_ex_cookie_counter));
            *cookie = rt_ex_table[i].Cookie;
            rt_ex_count++;
            return STATUS_SUCCESS;
        }
    }
    return STATUS_INSUFFICIENT_RESOURCES;
}

NTSTATUS rt_cm_unregister_callback(LARGE_INTEGER cookie) {
    ULONG i;
    if (((ULONG64)cookie.QuadPart & 0xFFFFFFFF00000000ULL) ==
        RT_EX_COOKIE_TAG) {
        for (i = 0; i < RT_EX_MAX_CALLBACKS; i++) {
            if (rt_ex_table[i].Used &&
                rt_ex_table[i].Cookie.QuadPart == cookie.QuadPart) {
                memset(&rt_ex_table[i], 0, sizeof rt_ex_table[i]);
                rt_ex_count--;
                return STATUS_SUCCESS;
            }
        }
        return STATUS_INVALID_PARAMETER;
    }
    return CmUnRegisterCallback(cookie);
}

/* ---- Nt-layer pre/post wrappers (own glue, ntapi sequence) ---- */

static BOOLEAN rt_body_ok(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock != NULL;
}

NTSTATUS rt_cm_set_value_key_cb(PVOID object, PUNICODE_STRING name,
                                ULONG type, PVOID data, ULONG size,
                                KPROCESSOR_MODE mode) {
    NTSTATUS status = STATUS_SUCCESS;
    if (!rt_body_ok(object) || !name)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (CmAreCallbacksRegistered()) {
        REG_SET_VALUE_KEY_INFORMATION info;
        info.Object = object;
        info.ValueName = name;
        info.TitleIndex = 0;
        info.Type = type;
        info.Data = data;
        info.DataSize = size;
        status = CmpCallCallBacks(RegNtPreSetValueKey, &info, TRUE,
                                  RegNtPostSetValueKey, object);
    }
    if (NT_SUCCESS(status)) {
        status = CmSetValueKey(
            ((PCM_KEY_BODY)object)->KeyControlBlock, name, type,
            data, size);
        CmPostCallbackNotification(RegNtPostSetValueKey, object,
                                   status);
    }
    return status;
}

NTSTATUS rt_cm_delete_value_key_cb(PVOID object,
                                   PUNICODE_STRING name,
                                   KPROCESSOR_MODE mode) {
    NTSTATUS status = STATUS_SUCCESS;
    if (!rt_body_ok(object) || !name)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (CmAreCallbacksRegistered()) {
        REG_DELETE_VALUE_KEY_INFORMATION info;
        info.Object = object;
        info.ValueName = name;
        status = CmpCallCallBacks(RegNtPreDeleteValueKey, &info,
                                  TRUE, RegNtPostDeleteValueKey,
                                  object);
    }
    if (NT_SUCCESS(status)) {
        status = CmDeleteValueKey(
            ((PCM_KEY_BODY)object)->KeyControlBlock, *name);
        CmPostCallbackNotification(RegNtPostDeleteValueKey, object,
                                   status);
    }
    return status;
}

NTSTATUS rt_cm_delete_key_cb(PVOID object, KPROCESSOR_MODE mode) {
    NTSTATUS status = STATUS_SUCCESS;
    if (!rt_body_ok(object)) return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (CmAreCallbacksRegistered()) {
        REG_DELETE_KEY_INFORMATION info;
        info.Object = object;
        status = CmpCallCallBacks(RegNtPreDeleteKey, &info, TRUE,
                                  RegNtPostDeleteKey, object);
    }
    if (NT_SUCCESS(status)) {
        status = CmDeleteKey((PCM_KEY_BODY)object);
        CmPostCallbackNotification(RegNtPostDeleteKey, object,
                                   status);
    }
    return status;
}
