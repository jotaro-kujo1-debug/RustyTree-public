/* Own glue: CmNotifyChangeKey closure over the real WRK
 * cmnotify.o (CmpNotifyChangeKey/CmpReportNotify/
 * CmpReportNotifyHelper/CmpPostNotify/CmpFlushNotify/
 * CmpNotifyTriggerCheck, newly linked; the counting
 * CmpReportNotify stub in cm-create-shims.c and the loud
 * CmpFlushNotify/KeSetEvent/Se* stubs in
 * cm-enum-delete-shims.c are compiled out with
 * -DRT_CM_NOTIFY_REAL in this lane only) on the proven
 * rename closure (cmhook/cmparse/cmparse2/cmindex/cmvalue/
 * cmname/cmapi/cmapi2/cmtredel/cmsubs2 + hive*.o), so every
 * real report site in the linked TUs now delivers: value
 * set/delete (cmapi.o LAST_SET), subkey create (cmparse2.o
 * NAME), subkey delete (cmapi2.o NAME), rename/delete/close
 * flush-notifies (STATUS_NOTIFY_CLEANUP post).
 *
 * The invocation point lives in the donor Nt layer
 * (ntapi.c NtNotifyChangeMultipleKeys, not linked), so
 * rt_cm_notify_change_key mirrors its single-key sequence:
 * filter legality first (CompletionFilter outside
 * REG_LEGAL_CHANGE_FILTER = STATUS_INVALID_PARAMETER; 0 is
 * legal and never signals), body validation (membrane
 * stand-in for ObReferenceObjectByHandle(KEY_NOTIFY)),
 * UserMode denied STATUS_ACCESS_DENIED (no subject token
 * in this membrane, same as prior lanes; no fake grant --
 * real NT allows UserMode with KEY_NOTIFY, that path is
 * NOT wired here), master post block allocation, event
 * clear, registry lock + hash-entry shared + hive lock +
 * post-list lock, deleted check, real CmpNotifyChangeKey,
 * unlock in reverse. KernelMode asynchronous is the donor
 * PostAsyncKernel form (event signalled by real
 * CmpPostNotify, work item NULL); synchronous is
 * PostSynchronous. PostAsyncUser/APC is not wired:
 * KeInsertQueueApc/KeRemoveQueueApc/ExQueueWorkItem are
 * loud fail-closed stubs, never fake delivery.
 *
 * Membrane adaptations, labelled exact:
 *  - Sync wait: single thread cannot block in
 *    KeWaitForSingleObject and mutate from the same thread,
 *    so a pending sync post is retained and reaped by
 *    rt_cm_notify_sync_poll (status once real CmpPostNotify
 *    poked the system event) or rt_cm_notify_sync_cancel
 *    (donor wait-abort cleanup shape). An immediately
 *    satisfied sync arm (NotifyPending) returns
 *    STATUS_NOTIFY_ENUM_DIR at once, as the donor wait
 *    would. One retained sync post at a time; a second
 *    concurrent sync arm fails STATUS_INVALID_PARAMETER.
 *  - Async event: the caller's Win32 event handle is
 *    wrapped in an own RT_EVENT object; KeSetEvent on it
 *    SetEvents the handle and counts the post, and the
 *    donor ObDereferenceObject after signalling frees the
 *    wrapper (parse-shims deref frees non-key-body
 *    objects). KeSetEvent on a sync KEVENT sets
 *    SignalState. Async without an event is rejected
 *    STATUS_INVALID_PARAMETER (donor allows event-less
 *    kernel async with a work item; neither is observable
 *    here, so no silent arm).
 *  - CmpAllocatePostBlock/CmpFreePostBlock: declared in
 *    cmp.h, defined in no WRK config TU in tree, so own
 *    implementations of the shape ntapi/cmnotify use
 *    (post block + union, sync KEVENT, async-user KAPC
 *    storage, PostKeyBody wrapper dereferenced on free).
 *  - CmpCheckNotifyAccess: cmse.c duplicates the proven
 *    security shims and its security-cache lookup can never
 *    hit in this membrane, so own version: real node
 *    security-cell signature read, then grant only the
 *    kernel subject marker SeCaptureSubjectContext stamps
 *    (registration is KernelMode-only here). No DACL is
 *    evaluated and no UserMode grant is faked. Note the
 *    donor CmpNotifyTriggerCheck bypasses this check for
 *    PostAsyncKernel and runs it for PostSynchronous;
 *    both paths are exercised.
 *  - CmpFlushNotifiesOnKeyBodyList: own implementation of
 *    the cmsubs.c donor body (cmsubs.c duplicates proven
 *    KCB shims, not linked), replacing the enum/delete
 *    lane version that loud-failed on any NotifyBlock.
 *    LockHeld=FALSE branch: membrane bodies carry no
 *    refcount, so ObReferenceObjectSafe is validation only
 *    and no deref is owed (net effect identical, single
 *    thread). Fast-array FLUSH sentinel swap/restore kept.
 *  - KeRaiseIrql/KeLowerIrql inline to CR8 intrinsics;
 *    own __readcr8/__writecr8 keep the IRQL byte in a
 *    global. PsGetCurrentThread()->PostBlockList lives in
 *    the test's fake ETHREAD; rt_cm_notify_init_thread
 *    initializes that list head at the real offset.
 *  - rt_cm_close_key_body_notify mirrors cmclose.c:
 *    registry lock, real CmpFlushNotify (cleanup post +
 *    notify-block free + hive-list unlink), then the
 *    proven body close. Plain rt_cm_close_key_body on an
 *    armed body would dangle the hive notify list and is
 *    not used for armed bodies in this lane.
 *  - ATTRIBUTES/SECURITY report site is cmse.c
 *    CmKeyObjectSecurityMethod (not linked); filter
 *    exactness for those bits is proven negatively (no
 *    signal on LAST_SET/NAME events), not by a security
 *    change. Rename reports no NAME to a parent watcher
 *    in WRK (CmRenameKey has no CmpReportNotify); the
 *    renamed key's own watchers get the flush-notifies
 *    cleanup. Both labelled donor semantics, not gaps
 *    papered over.
 * Donor local/read-only, never committed. Membrane only:
 * not PC proof, not NK guest proof, driver not ready. */
#include "cmp.h"
#undef ObCreateObject

void ExitProcess(unsigned long);
int SetEvent(void *);
int ResetEvent(void *);

EX_PUSH_LOCK CmpPostLock;

static ULONG rt_post_signals;
ULONG rt_cm_notify_post_signals(void) { return rt_post_signals; }

/* ---- IRQL byte behind the CR8 intrinsics ---- */
static unsigned long long rt_irql;
unsigned long long __readcr8(void) { return rt_irql; }
void __writecr8(unsigned long long v) { rt_irql = v; }
ULONG rt_cm_notify_irql(void) { return (ULONG)rt_irql; }

/* ---- loud fail-closed for unreached async-user paths ---- */
ULONG_PTR rt_notify_loud(void) { ExitProcess(6); return 0; }
#define NLOUD(n) __asm__(".globl " #n "\n" #n ": jmp rt_notify_loud\n");
NLOUD(KeInsertQueueApc)
NLOUD(KeRemoveQueueApc)
NLOUD(ExQueueWorkItem)

PVOID ExAllocatePoolWithQuotaTag(POOL_TYPE pool, SIZE_T size,
                                 ULONG tag) {
    return ExAllocatePoolWithTag(pool, size, tag);
}

/* ---- subject context: kernel marker only ---- */
#define RT_KERNEL_SUBJECT ((PVOID)(ULONG_PTR)0x52544b53) /* 'RTKS' */
VOID SeCaptureSubjectContext(PSECURITY_SUBJECT_CONTEXT ctx) {
    memset(ctx, 0, sizeof(*ctx));
    ctx->ClientToken = RT_KERNEL_SUBJECT;
}
VOID SeReleaseSubjectContext(PSECURITY_SUBJECT_CONTEXT ctx) {
    if (ctx->ClientToken != RT_KERNEL_SUBJECT &&
        ctx->ClientToken != NULL)
        ExitProcess(6);
    memset(ctx, 0, sizeof(*ctx));
}

BOOLEAN rt_cm_is_kernel_subject(PSECURITY_SUBJECT_CONTEXT ctx) {
    return ctx && ctx->ClientToken == RT_KERNEL_SUBJECT;
}

#ifndef RT_CM_SECURITY_REAL
/* Security lane links real cmse.o CmpCheckNotifyAccess. */
BOOLEAN CmpCheckNotifyAccess(PCM_NOTIFY_BLOCK notify_block,
                             PHHIVE hive, PCM_KEY_NODE node) {
    PCM_KEY_SECURITY security;
    if (!notify_block || !hive || !node) return FALSE;
    if (node->Security == HCELL_NIL) return FALSE;
    security = (PCM_KEY_SECURITY)HvGetCell(hive, node->Security);
    if (!security) return FALSE;
    if (security->Signature != CM_KEY_SECURITY_SIGNATURE) {
        HvReleaseCell(hive, node->Security);
        return FALSE;
    }
    HvReleaseCell(hive, node->Security);
    return notify_block->SubjectContext.ClientToken ==
           RT_KERNEL_SUBJECT;
}

#endif /* RT_CM_SECURITY_REAL */

/* ---- post blocks (own glue, cmp.h shape) ---- */
PCM_POST_BLOCK CmpAllocatePostBlock(POST_BLOCK_TYPE type,
                                    ULONG flags,
                                    PCM_KEY_BODY key_body,
                                    PCM_POST_BLOCK master) {
    PCM_POST_BLOCK post;
    (void)master;
    post = (PCM_POST_BLOCK)ExAllocatePoolWithTag(
        NonPagedPool, sizeof(CM_POST_BLOCK), CM_POSTBLOCK_TAG);
    if (!post) return NULL;
    memset(post, 0, sizeof(*post));
    InitializeListHead(&post->NotifyList);
    InitializeListHead(&post->ThreadList);
    InitializeListHead(&post->CancelPostList);
    post->NotifyType = (ULONG)type | flags;
    post->u = (PCM_POST_BLOCK_UNION)ExAllocatePoolWithTag(
        NonPagedPool, sizeof(CM_POST_BLOCK_UNION),
        CM_POSTBLOCK_TAG);
    if (!post->u) {
        ExFreePoolWithTag(post, CM_POSTBLOCK_TAG);
        return NULL;
    }
    memset(post->u, 0, sizeof(*post->u));
    if (type == PostSynchronous) {
        post->u->Sync.SystemEvent = (PKEVENT)ExAllocatePoolWithTag(
            NonPagedPool, sizeof(KEVENT), CM_POSTBLOCK_TAG);
        if (!post->u->Sync.SystemEvent) goto fail;
        memset(post->u->Sync.SystemEvent, 0, sizeof(KEVENT));
        post->u->Sync.Status = STATUS_PENDING;
    } else if (type == PostAsyncUser) {
        post->u->AsyncUser.Apc = (PKAPC)ExAllocatePoolWithTag(
            NonPagedPool, sizeof(KAPC), CM_POSTBLOCK_TAG);
        if (!post->u->AsyncUser.Apc) goto fail;
        memset(post->u->AsyncUser.Apc, 0, sizeof(KAPC));
    }
    if (key_body) {
        post->PostKeyBody = (PCM_POST_KEY_BODY)
            ExAllocatePoolWithTag(NonPagedPool,
                                  sizeof(CM_POST_KEY_BODY),
                                  CM_POSTBLOCK_TAG);
        if (!post->PostKeyBody) goto fail;
        memset(post->PostKeyBody, 0, sizeof(CM_POST_KEY_BODY));
        InitializeListHead(&post->PostKeyBody->KeyBodyList);
        post->PostKeyBody->KeyBody = key_body;
    }
    return post;
fail:
    CmpFreePostBlock(post);
    return NULL;
}

VOID CmpFreePostBlock(PCM_POST_BLOCK post) {
    if (!post) return;
    if (post->PostKeyBody) {
        ObDereferenceObjectDeferDelete(post->PostKeyBody->KeyBody);
        ExFreePoolWithTag(post->PostKeyBody, CM_POSTBLOCK_TAG);
        post->PostKeyBody = NULL;
    }
    if (post->u) {
        if (PostBlockType(post) == PostSynchronous)
            ExFreePoolWithTag(post->u->Sync.SystemEvent,
                              CM_POSTBLOCK_TAG);
        else if (PostBlockType(post) == PostAsyncUser)
            ExFreePoolWithTag(post->u->AsyncUser.Apc,
                              CM_POSTBLOCK_TAG);
        ExFreePoolWithTag(post->u, CM_POSTBLOCK_TAG);
    }
    ExFreePoolWithTag(post, CM_POSTBLOCK_TAG);
}

/* ---- events ---- */
#define RT_EVENT_MAGIC 0x52544576 /* 'RTEv' */
typedef struct _RT_EVENT {
    ULONG Magic;
    ULONG Reserved;
    void *Win32Event;
} RT_EVENT;

LONG KeSetEvent(PKEVENT event, KPRIORITY increment, BOOLEAN wait) {
    RT_EVENT *rt = (RT_EVENT *)event;
    (void)increment; (void)wait;
    if (!event) ExitProcess(6);
    if (rt->Magic == RT_EVENT_MAGIC) {
        rt_post_signals++;
        if (!SetEvent(rt->Win32Event)) ExitProcess(6);
        return 0;
    }
    {
        LONG prev = event->Header.SignalState;
        event->Header.SignalState = 1;
        rt_post_signals++;
        return prev;
    }
}

/* ---- flush-notifies on a KCB (own glue, cmsubs.c shape) ---- */
#define RT_FAST_FLUSH ((PVOID)(ULONG_PTR)2)
VOID CmpFlushNotifiesOnKeyBodyList(PCM_KEY_CONTROL_BLOCK kcb,
                                   BOOLEAN lock_held) {
    ULONG i;
again:
    if (!IsListEmpty(&kcb->KeyBodyListHead)) {
        PLIST_ENTRY entry = kcb->KeyBodyListHead.Flink;
        while (entry != &kcb->KeyBodyListHead) {
            PCM_KEY_BODY body = CONTAINING_RECORD(
                entry, CM_KEY_BODY, KeyBodyList);
            if (body->Type != KEY_BODY_TYPE) ExitProcess(6);
            if (body->NotifyBlock) {
                CmpFlushNotify(body, lock_held);
                if (body->NotifyBlock) ExitProcess(6);
                goto again;
            }
            entry = entry->Flink;
        }
    }
    for (i = 0; i < CMP_LOCK_FREE_KEY_BODY_ARRAY_SIZE; i++) {
        PCM_KEY_BODY body = kcb->KeyBodyArray[i];
        if (body && (PVOID)body != RT_FAST_FLUSH &&
            (PVOID)body != (PVOID)(ULONG_PTR)1) {
            if (InterlockedCompareExchangePointer(
                    (PVOID *)&kcb->KeyBodyArray[i], RT_FAST_FLUSH,
                    body) == body) {
                if (body->Type != KEY_BODY_TYPE) ExitProcess(6);
                if (body->NotifyBlock) {
                    CmpFlushNotify(body, lock_held);
                    if (body->NotifyBlock) ExitProcess(6);
                }
                InterlockedCompareExchangePointer(
                    (PVOID *)&kcb->KeyBodyArray[i], body,
                    RT_FAST_FLUSH);
            }
        }
    }
}

BOOLEAN ObReferenceObjectSafe(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock != NULL;
}

VOID CmpLockTwoHashEntriesShared(ULONG a, ULONG b) {
    ULONG ia = GET_HASH_INDEX(a), ib = GET_HASH_INDEX(b);
    if (ia <= ib) {
        CmpLockHashEntryByIndexShared(ia);
        if (ib != ia) CmpLockHashEntryByIndexShared(ib);
    } else {
        CmpLockHashEntryByIndexShared(ib);
        CmpLockHashEntryByIndexShared(ia);
    }
}

void rt_cm_notify_init_thread(void *fake_thread) {
    PETHREAD thread = (PETHREAD)fake_thread;
    InitializeListHead(&thread->PostBlockList);
}

/* ---- NtNotifyChangeKey-shaped wrapper (own glue) ---- */
static PCM_POST_BLOCK rt_sync_post;

NTSTATUS rt_cm_notify_change_key(PVOID object, ULONG filter,
                                 BOOLEAN watch_tree,
                                 BOOLEAN asynchronous,
                                 void *win32_event,
                                 KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    PCM_POST_BLOCK post;
    RT_EVENT *rt_event = NULL;
    NTSTATUS status;
    ULONG conv;
    if (filter != (filter & REG_LEGAL_CHANGE_FILTER))
        return STATUS_INVALID_PARAMETER;
    if (!body || body->Type != KEY_BODY_TYPE ||
        !body->KeyControlBlock)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    if (asynchronous && !win32_event)
        return STATUS_INVALID_PARAMETER;
    if (!asynchronous && rt_sync_post)
        return STATUS_INVALID_PARAMETER;
    post = CmpAllocateMasterPostBlock(
        asynchronous ? PostAsyncKernel : PostSynchronous);
    if (!post) return STATUS_INSUFFICIENT_RESOURCES;
    if (asynchronous) {
        RT_EVENT *rt = (RT_EVENT *)ExAllocatePoolWithTag(
            NonPagedPool, sizeof(RT_EVENT), CM_POSTBLOCK_TAG);
        if (!rt) {
            CmpFreePostBlock(post);
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        rt_event = rt;
        rt->Magic = RT_EVENT_MAGIC;
        rt->Reserved = 0;
        rt->Win32Event = win32_event;
        if (!ResetEvent(win32_event)) ExitProcess(6);
        post->u->AsyncKernel.Event = (PKEVENT)rt;
        post->u->AsyncKernel.WorkItem = NULL;
        post->u->AsyncKernel.QueueType = DelayedWorkQueue;
    }
    conv = body->KeyControlBlock->ConvKey;
    CmpLockRegistry();
    CmpLockTwoHashEntriesShared(conv, conv);
    if (body->KeyControlBlock->Delete) {
        CmpUnlockTwoHashEntries(conv, conv);
        CmpUnlockRegistry();
        if (asynchronous)
            ExFreePoolWithTag(post->u->AsyncKernel.Event,
                              CM_POSTBLOCK_TAG);
        CmpFreePostBlock(post);
        return STATUS_KEY_DELETED;
    }
    CmLockHive((PCMHIVE)body->KeyControlBlock->KeyHive);
    LOCK_POST_LIST();
    status = CmpNotifyChangeKey(body, post, filter, watch_tree,
                                NULL, 0, post);
    UNLOCK_POST_LIST();
    CmUnlockHive((PCMHIVE)body->KeyControlBlock->KeyHive);
    CmpUnlockTwoHashEntries(conv, conv);
    CmpUnlockRegistry();
    if (!NT_SUCCESS(status)) {
        /* CmpNotifyChangeKey freed the post block (donor
         * contract); our async event wrapper was only
         * referenced from it, so free the wrapper here --
         * the back end never saw it. */
        if (rt_event)
            ExFreePoolWithTag(rt_event, CM_POSTBLOCK_TAG);
        return status;
    }
    if (asynchronous) return status; /* PENDING, or SUCCESS if
                                        NotifyPending posted it */
    if (status == STATUS_SUCCESS) {
        /* NotifyPending: already posted, wait satisfied. */
        NTSTATUS posted = post->u->Sync.Status;
        CmpLockRegistry();
        LOCK_POST_LIST();
        if (post->NotifyList.Flink)
            RemoveEntryList(&post->NotifyList);
        RemoveEntryList(&post->ThreadList);
        UNLOCK_POST_LIST();
        CmpUnlockRegistry();
        CmpFreePostBlock(post);
        return posted;
    }
    rt_sync_post = post;
    return STATUS_PENDING;
}

NTSTATUS rt_cm_notify_sync_poll(void) {
    PCM_POST_BLOCK post = rt_sync_post;
    NTSTATUS status;
    if (!post) return STATUS_INVALID_PARAMETER;
    if (!post->u->Sync.SystemEvent->Header.SignalState)
        return STATUS_PENDING;
    status = post->u->Sync.Status;
    CmpLockRegistry();
    LOCK_POST_LIST();
    if (post->NotifyList.Flink)
        RemoveEntryList(&post->NotifyList);
    RemoveEntryList(&post->ThreadList);
    UNLOCK_POST_LIST();
    CmpUnlockRegistry();
    rt_sync_post = NULL;
    CmpFreePostBlock(post);
    return status;
}

NTSTATUS rt_cm_notify_sync_cancel(void) {
    PCM_POST_BLOCK post = rt_sync_post;
    if (!post) return STATUS_INVALID_PARAMETER;
    CmpLockRegistry();
    LOCK_POST_LIST();
    if (post->NotifyList.Flink)
        RemoveEntryList(&post->NotifyList);
    RemoveEntryList(&post->ThreadList);
    UNLOCK_POST_LIST();
    CmpUnlockRegistry();
    rt_sync_post = NULL;
    CmpFreePostBlock(post);
    return STATUS_NOTIFY_CLEANUP;
}

void rt_cm_close_key_body(void *);
NTSTATUS rt_cm_close_key_body_notify(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    if (!body || body->Type != KEY_BODY_TYPE ||
        !body->KeyControlBlock)
        return STATUS_INVALID_PARAMETER;
    if (body->NotifyBlock) {
        CmpLockRegistry();
        CmpFlushNotify(body, FALSE);
        CmpUnlockRegistry();
        if (body->NotifyBlock) ExitProcess(6);
    }
    rt_cm_close_key_body(object);
    return STATUS_SUCCESS;
}
