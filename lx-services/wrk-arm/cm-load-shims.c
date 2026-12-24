/* Own glue: WRK cm load/unload-key closure. The donor tree
 * DOES have load-key: real CmLoadKey/CmUnloadKey/
 * CmUnloadKeyEx in cmapi.o (already linked), real
 * CmpCreateLinkNode/CmpDoOpen exit-stepping in cmparse.o,
 * real CmFlushKey/CmpDoFlushAll in cmapi.o, real
 * CmpDestroySecurityCache in cmsecache.o, real
 * CmpFreeKeyByCell in cmtredel.o, real CmpReportNotify/
 * CmpFlushNotify in cmnotify.o. This file supplies only
 * the callees those paths reach that prior lanes left as
 * loud stubs (compiled out with -DRT_CM_LOAD_REAL in this
 * lane only), own-implemented faithful to the donor bodies
 * in cmworker.c/cmsysini.c/cminit.c/cmhvlist.c/cmmapvw.c
 * (those TUs duplicate the proven KCB/security shims and
 * drag in boot/sysini closures, so they are not linked):
 *  - CmpCmdHiveOpen: open the existing hive file exclusive
 *    (share 0, so a second load of the same file fails
 *    STATUS_SHARING_VIOLATION and real CmLoadKey's
 *    already-loaded check decides), allocate CMHIVE,
 *    HvInitializeHive HINIT_FILE primary-only (FileType=0;
 *    crash recovery via log is NOT proven), plus a real
 *    "<hive>.LOG" file opened CREATE_ALWAYS beside the
 *    hive copy into FileHandles[LOG] (donor loaded hives
 *    carry a log handle; real CmpOverwriteHive in the
 *    move/compress lane writes the compressed hive to
 *    the log before the primary and fails
 *    STATUS_REGISTRY_IO_FAILED without it -- the log is
 *    truncated on open and never replayed here), per-hive
 *    file callbacks keyed off FileHandles[type], security
 *    cache build (rt_cm_security_init), FileUserName
 *    capture for the already-loaded compare, hive-list
 *    insert. Missing file -> STATUS_OBJECT_NAME_NOT_FOUND,
 *    corrupt -> whatever real HvInitializeHive returns
 *    (STATUS_NOT_REGISTRY_FILE for bad signature). No
 *    impersonation retry: SeCreateClientSecurity stamps an
 *    empty context (no token in this membrane) and an
 *    access-denied open stays denied, never faked.
 *  - CmpLinkHiveToMaster: donor shape -- ParseContext
 *    CreateLink + ChildHive, ObOpenObjectByName, NAME
 *    notify on the linked root, close handle.
 *  - ObOpenObjectByName/ObReferenceObjectByHandle/ZwClose:
 *    membrane handle = own wrapper holding one key body;
 *    open routes to real CmpParseKey from the registered
 *    root body (RootDirectory must be NULL, name relative
 *    to that root); reference clones the body with a KCB
 *    reference + enlist so ObDereferenceObject on the
 *    clone cannot free the handle's body. UserMode open
 *    denied STATUS_ACCESS_DENIED (no token, no fake grant).
 *  - CmpDestroyHive: donor shape -- link cell from the
 *    mounted root node's Parent, real CmpFreeKeyByCell in
 *    the master hive under its flusher lock, hive-list
 *    remove.
 *  - CmpAddToHiveFileList/CmpRemoveFromHiveFileList/
 *    CmpGetHiveName: own in-memory hive-file list (the
 *    donor writes \Registry\...\Control\HiveList values;
 *    this membrane has no such key path, so entries are
 *    kept in a list the test can count/inspect -- labelled
 *    limit, the add/remove/get-name semantics and the
 *    mounted-root name construction are real).
 *  - CmpCmdHiveClose: close every FileHandles entry.
 *  - CmpDestroyHiveViewList/CmpDropFileObjectForHive: no
 *    mapped views / file object exist in this membrane
 *    (HINIT_FILE, not MAPFILE); verify that shape and
 *    loud-fail if it ever stops being true.
 *  - CmpSetGlobalQuotaAllowed: no quota subsystem here;
 *    count the call so the test can prove CmLoadKey
 *    reached it, apply nothing (labelled).
 *  - rt_cm_load_key/rt_cm_unload_key: NtLoadKeyEx/
 *    NtUnloadKey2-shaped wrappers (ntapi.c not linked):
 *    illegal load flags -> STATUS_INVALID_PARAMETER,
 *    UserMode -> STATUS_PRIVILEGE_NOT_HELD (donor checks
 *    SeRestorePrivilege; membrane has no token, KernelMode
 *    caller is the logon/system stand-in), unload follows
 *    the donor locking sequence (registry shared +
 *    LOCK_HIVE_LOAD + two hash entries, CANNOT_DELETE
 *    retry under exclusive) into real CmUnloadKey.
 * Membrane adaptations, labelled exact: the SYSTEM hive
 * copy stands in as CmpMasterHive (real NT master is a
 * separate volatile \Registry hive; link nodes must live
 * in the master, so the mount parent lives in the SYSTEM
 * copy here) and CmpNoMasterCreates is cleared (donor
 * clears it during sysini linking; here parent-key creates
 * and the link create share the master copy). Mount path
 * is relative to the SYSTEM root, standing in for
 * \Registry\User\<SID>. Donor local/read-only, never
 * committed. Membrane only: not PC proof, not NK guest
 * proof, driver not ready, not fully built. */
#include "cmp.h"
#undef ObCreateObject
#undef ObReferenceObjectByHandle

extern BOOLEAN CmpNoMasterCreates;

void *CreateFileW(const unsigned short *, unsigned long,
                  unsigned long, void *, unsigned long,
                  unsigned long, void *);
int ReadFile(void *, void *, unsigned long, unsigned long *,
             void *);
unsigned long SetFilePointer(void *, long, long *,
                             unsigned long);
int SetEndOfFile(void *);
int FlushFileBuffers(void *);
int CloseHandle(void *);
unsigned long GetLastError(void);
void ExitProcess(unsigned long);
VOID ObDereferenceObjectDeferDelete(PVOID object);
BOOLEAN rt_cm_security_init(PCMHIVE cmhive);
VOID rt_cm_init_cmhive(PCMHIVE cmhive);

static PCM_KEY_BODY rt_root_body;
static ULONG rt_quota_calls;
static ULONG rt_hive_open_calls;
ULONG rt_cm_load_quota_calls(void) { return rt_quota_calls; }
ULONG rt_cm_load_hive_open_calls(void) {
    return rt_hive_open_calls;
}

VOID rt_cm_load_init(PVOID root_body, PCMHIVE master) {
    rt_root_body = (PCM_KEY_BODY)root_body;
    CmpMasterHive = master;
    CmpNoMasterCreates = FALSE;
    InitializeListHead(&CmpHiveListHead);
    InsertTailList(&CmpHiveListHead, &master->HiveList);
}
ULONG rt_cm_load_hive_list_count(void) {
    PLIST_ENTRY e;
    ULONG n = 0;
    for (e = CmpHiveListHead.Flink; e != &CmpHiveListHead;
         e = e->Flink)
        n++;
    return n;
}

/* ---- per-hive file callbacks (primary + log + external;
 * external is the CmDumpKey/CmSaveKey target handle) ---- */
static HANDLE rt_hive_file(PHHIVE hive, ULONG type) {
    if (type >= HFILE_TYPE_MAX)
        return NULL;
    return ((PCMHIVE)hive)->FileHandles[type];
}
static PVOID rt_hive_alloc(ULONG len, BOOLEAN io, ULONG tag) {
    (void)io; (void)tag;
    return ExAllocatePoolWithTag(0, len ? len : 1, 0x4d5452);
}
static VOID rt_hive_free(PVOID p, ULONG quota) {
    (void)quota;
    if (p) ExFreePoolWithTag(p, 0x4d5452);
}
static BOOLEAN rt_hive_setsize(PHHIVE h, ULONG type, ULONG size,
                               ULONG old) {
    HANDLE file = rt_hive_file(h, type);
    (void)old;
    if (!file) return FALSE;
    if (SetFilePointer(file, (long)size, 0, 0) == 0xFFFFFFFF)
        return FALSE;
    return SetEndOfFile(file) ? TRUE : FALSE;
}
static BOOLEAN rt_hive_write(PHHIVE h, ULONG type,
                             PCMP_OFFSET_ARRAY a, ULONG n,
                             PULONG off) {
    ULONG i;
    int WriteFile(void *, const void *, unsigned long,
                  unsigned long *, void *);
    HANDLE file = rt_hive_file(h, type);
    if (!file) return FALSE;
    for (i = 0; i < n; i++) {
        unsigned long wrote = 0;
        if (SetFilePointer(file, (long)a[i].FileOffset, 0, 0) ==
            0xFFFFFFFF)
            return FALSE;
        if (!WriteFile(file, a[i].DataBuffer,
                       a[i].DataLength, &wrote, 0) ||
            wrote != a[i].DataLength)
            return FALSE;
        if (off) *off = a[i].FileOffset + a[i].DataLength;
    }
    return TRUE;
}
static BOOLEAN rt_hive_read(PHHIVE h, ULONG type, PULONG off,
                            PVOID buf, ULONG len) {
    unsigned long got = 0;
    HANDLE file = rt_hive_file(h, type);
    if (!file) return FALSE;
    if (SetFilePointer(file, (long)*off, 0, 0) == 0xFFFFFFFF)
        return FALSE;
    if (!ReadFile(file, buf, len, &got, 0) ||
        got != len)
        return FALSE;
    *off += len;
    return TRUE;
}
static BOOLEAN rt_hive_flush(PHHIVE h, ULONG type,
                             PLARGE_INTEGER off, ULONG len) {
    HANDLE file = rt_hive_file(h, type);
    (void)off; (void)len;
    if (!file) return FALSE;
    return FlushFileBuffers(file) ? TRUE : FALSE;
}

/* ---- security client context: empty, no token ---- */
TOKEN_TYPE SeTokenType(PACCESS_TOKEN token) {
    /* Empty membrane context: no token was captured, so
     * SeDeleteClientSecurity's deref arm is a NULL deref
     * (no-op in the parse shims). A real token here would
     * be a membrane bug. */
    if (token != NULL) ExitProcess(6);
    return TokenPrimary;
}
NTSTATUS SeCreateClientSecurity(PETHREAD thread,
                                PSECURITY_QUALITY_OF_SERVICE qos,
                                BOOLEAN remote,
                                PSECURITY_CLIENT_CONTEXT ctx) {
    (void)thread; (void)qos; (void)remote;
    memset(ctx, 0, sizeof(*ctx));
    return STATUS_SUCCESS;
}

/* ---- hive open/close (cmworker.c shape) ---- */
NTSTATUS CmpCmdHiveOpen(POBJECT_ATTRIBUTES file_attrs,
                        PSECURITY_CLIENT_CONTEXT impersonation,
                        PBOOLEAN allocate, PCMHIVE *new_hive,
                        ULONG check_flags) {
    PUNICODE_STRING name = file_attrs->ObjectName;
    WCHAR path[512];
    ULONG chars, i;
    HANDLE file;
    PCMHIVE cmhive;
    NTSTATUS status;
    (void)impersonation; (void)check_flags;
    rt_hive_open_calls++;
    *new_hive = NULL;
    chars = name->Length / sizeof(WCHAR);
    if (chars == 0 || chars >= 512)
        return STATUS_INVALID_PARAMETER;
    for (i = 0; i < chars; i++) path[i] = name->Buffer[i];
    path[chars] = 0;
    /* Existing file only: this lane mounts a real hive
     * fragment, it does not create one (Allocate out
     * FALSE, donor existing-hive arm). Share 0: hive files
     * are held exclusive, so double-load hits the donor
     * already-loaded check instead of opening twice. */
    file = CreateFileW(path, 0xC0000000UL, 0, 0, 3, 0x80, 0);
    if (file == (HANDLE)-1) {
        ULONG err = GetLastError();
        if (err == 2 || err == 3)
            return STATUS_OBJECT_NAME_NOT_FOUND;
        if (err == 32 || err == 33)
            return STATUS_SHARING_VIOLATION;
        if (err == 5)
            return STATUS_ACCESS_DENIED;
        return STATUS_REGISTRY_IO_FAILED;
    }
    cmhive = (PCMHIVE)ExAllocatePoolWithTag(0, sizeof(CMHIVE),
                                            0x4d5452);
    if (!cmhive) {
        CloseHandle(file);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    memset(cmhive, 0, sizeof(CMHIVE));
    rt_cm_init_cmhive(cmhive);
    cmhive->FileHandles[HFILE_TYPE_PRIMARY] = file;
    /* Real log handle beside the hive copy (see header):
     * "<path>.LOG", CREATE_ALWAYS, exclusive like primary.
     * Failure is honest REGISTRY_IO_FAILED, never a fake
     * handle; CmpCmdHiveClose closes it with the rest. */
    if (chars + 5 < 512) {
        WCHAR log_path[512];
        HANDLE log_file;
        for (i = 0; i < chars; i++) log_path[i] = path[i];
        log_path[chars] = '.'; log_path[chars + 1] = 'L';
        log_path[chars + 2] = 'O'; log_path[chars + 3] = 'G';
        log_path[chars + 4] = 0;
        log_file = CreateFileW(log_path, 0xC0000000UL, 0, 0,
                               2, 0x80, 0);
        if (log_file == (HANDLE)-1) {
            CloseHandle(file);
            ExFreePoolWithTag(cmhive->ViewLock, 0x4d5452);
            ExFreePoolWithTag(cmhive, 0x4d5452);
            return STATUS_REGISTRY_IO_FAILED;
        }
        cmhive->FileHandles[HFILE_TYPE_LOG] = log_file;
    }
    status = HvInitializeHive(&cmhive->Hive, HINIT_FILE, 0, 0,
                              NULL, rt_hive_alloc, rt_hive_free,
                              rt_hive_setsize, rt_hive_write,
                              rt_hive_read, rt_hive_flush, 1,
                              name);
    if (!NT_SUCCESS(status)) {
        if (!(cmhive->Hive.HiveFlags & HIVE_HAS_BEEN_FREED))
            HvFreeHive(&cmhive->Hive);
        if (cmhive->FileHandles[HFILE_TYPE_LOG])
            CloseHandle(cmhive->FileHandles[HFILE_TYPE_LOG]);
        CloseHandle(file);
        ExFreePoolWithTag(cmhive->ViewLock, 0x4d5452);
        ExFreePoolWithTag(cmhive, 0x4d5452);
        return status;
    }
    if (!rt_cm_security_init(cmhive)) {
        HvFreeHive(&cmhive->Hive);
        if (cmhive->FileHandles[HFILE_TYPE_LOG])
            CloseHandle(cmhive->FileHandles[HFILE_TYPE_LOG]);
        CloseHandle(file);
        ExFreePoolWithTag(cmhive->ViewLock, 0x4d5452);
        ExFreePoolWithTag(cmhive, 0x4d5452);
        return STATUS_REGISTRY_CORRUPT;
    }
    cmhive->FileUserName.Buffer =
        (PWCHAR)ExAllocatePoolWithTag(0, name->Length, 0x4d5452);
    if (cmhive->FileUserName.Buffer) {
        memcpy(cmhive->FileUserName.Buffer, name->Buffer,
               name->Length);
        cmhive->FileUserName.Length = name->Length;
        cmhive->FileUserName.MaximumLength = name->Length;
    }
    CmpLockHiveListExclusive();
    InsertTailList(&CmpHiveListHead, &cmhive->HiveList);
    CmpUnlockHiveList();
    *allocate = FALSE;
    *new_hive = cmhive;
    return STATUS_SUCCESS;
}

VOID CmpCmdHiveClose(PCMHIVE cmhive) {
    ULONG i;
    for (i = 0; i < HFILE_TYPE_MAX; i++) {
        if (cmhive->FileHandles[i] != NULL) {
            CloseHandle(cmhive->FileHandles[i]);
            cmhive->FileHandles[i] = NULL;
        }
    }
    if (cmhive->FileUserName.Buffer) {
        ExFreePoolWithTag(cmhive->FileUserName.Buffer, 0x4d5452);
        cmhive->FileUserName.Buffer = NULL;
        cmhive->FileUserName.Length = 0;
        cmhive->FileUserName.MaximumLength = 0;
    }
}

VOID CmpDestroyHiveViewList(PCMHIVE cmhive) {
    /* HINIT_FILE membrane: no mapped views are ever
     * created (cmmapvw.c list stays empty). Loud if not. */
    if (!IsListEmpty(&cmhive->LRUViewListHead) ||
        !IsListEmpty(&cmhive->PinViewListHead))
        ExitProcess(6);
}
VOID CmpDropFileObjectForHive(PCMHIVE cmhive) {
    if (cmhive->FileObject != NULL) ExitProcess(6);
}
VOID CmpSetGlobalQuotaAllowed(VOID) { rt_quota_calls++; }

/* ---- Ob handle membrane ---- */
typedef struct _RT_KEY_HANDLE {
    ULONG Magic;
    PCM_KEY_BODY Body;
} RT_KEY_HANDLE;
#define RT_KEY_HANDLE_MAGIC 0x4c44484bUL

NTSTATUS ObOpenObjectByName(POBJECT_ATTRIBUTES attrs,
                            POBJECT_TYPE type,
                            KPROCESSOR_MODE mode,
                            PACCESS_STATE access_state,
                            ACCESS_MASK desired,
                            PVOID parse_ctx,
                            PHANDLE handle) {
    WCHAR complete_buf[256], remain_buf[256];
    UNICODE_STRING complete, remaining;
    ACCESS_STATE access;
    PVOID object = NULL;
    NTSTATUS status;
    ULONG n, i;
    RT_KEY_HANDLE *wrapper;
    (void)access_state;
    *handle = NULL;
    if (type != CmpKeyObjectType)
        return STATUS_OBJECT_TYPE_MISMATCH;
    if (!rt_root_body || !attrs || !attrs->ObjectName)
        return STATUS_INVALID_PARAMETER;
    if (attrs->RootDirectory != NULL)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    n = attrs->ObjectName->Length / sizeof(WCHAR);
    if (n >= 256) return STATUS_NAME_TOO_LONG;
    for (i = 0; i < n; i++) {
        complete_buf[i] = attrs->ObjectName->Buffer[i];
        remain_buf[i] = attrs->ObjectName->Buffer[i];
    }
    complete.Buffer = complete_buf;
    complete.Length = complete.MaximumLength = (USHORT)(n * 2);
    remaining.Buffer = remain_buf;
    remaining.Length = remaining.MaximumLength = (USHORT)(n * 2);
    memset(&access, 0, sizeof access);
    access.RemainingDesiredAccess = desired;
    access.OriginalDesiredAccess = desired;
    status = CmpParseKey(rt_root_body, CmpKeyObjectType, &access,
                         mode, attrs->Attributes, &complete,
                         &remaining, parse_ctx, NULL, &object);
    if (!NT_SUCCESS(status)) return status;
    wrapper = (RT_KEY_HANDLE *)ExAllocatePoolWithTag(
        0, sizeof(RT_KEY_HANDLE), 0x4d5452);
    if (!wrapper) {
        ObDereferenceObjectDeferDelete(object);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    wrapper->Magic = RT_KEY_HANDLE_MAGIC;
    wrapper->Body = (PCM_KEY_BODY)object;
    *handle = (HANDLE)wrapper;
    return STATUS_SUCCESS;
}

NTSTATUS ObReferenceObjectByHandle(HANDLE handle,
                                   ACCESS_MASK desired,
                                   POBJECT_TYPE type,
                                   KPROCESSOR_MODE mode,
                                   PVOID *object,
                                   POBJECT_HANDLE_INFORMATION info) {
    RT_KEY_HANDLE *wrapper = (RT_KEY_HANDLE *)handle;
    PCM_KEY_BODY clone;
    (void)desired; (void)info;
    *object = NULL;
    if (!wrapper || wrapper->Magic != RT_KEY_HANDLE_MAGIC)
        return STATUS_INVALID_HANDLE;
    if (type != CmpKeyObjectType)
        return STATUS_OBJECT_TYPE_MISMATCH;
    if (mode != KernelMode) return STATUS_ACCESS_DENIED;
    clone = (PCM_KEY_BODY)ExAllocatePoolWithTag(
        0, sizeof(CM_KEY_BODY), 0x4d5452);
    if (!clone) return STATUS_INSUFFICIENT_RESOURCES;
    memset(clone, 0, sizeof(CM_KEY_BODY));
    clone->Type = KEY_BODY_TYPE;
    clone->KeyControlBlock = wrapper->Body->KeyControlBlock;
    if (!CmpReferenceKeyControlBlock(clone->KeyControlBlock)) {
        ExFreePoolWithTag(clone, 0x4d5452);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    EnlistKeyBodyWithKCB(clone, 0);
    *object = clone;
    return STATUS_SUCCESS;
}

static NTSTATUS rt_zw_close(HANDLE handle) {
    RT_KEY_HANDLE *wrapper = (RT_KEY_HANDLE *)handle;
    if (!wrapper || wrapper->Magic != RT_KEY_HANDLE_MAGIC)
        return STATUS_INVALID_HANDLE;
    wrapper->Magic = 0;
    ObDereferenceObjectDeferDelete(wrapper->Body);
    ExFreePoolWithTag(wrapper, 0x4d5452);
    return STATUS_SUCCESS;
}
PVOID __imp_ZwClose = (PVOID)rt_zw_close;

static VOID rt_RtlFreeUnicodeString(PUNICODE_STRING s) {
    if (s && s->Buffer) {
        ExFreePoolWithTag(s->Buffer, 0x4d5452);
        s->Buffer = NULL;
        s->Length = 0;
        s->MaximumLength = 0;
    }
}
PVOID __imp_RtlFreeUnicodeString = (PVOID)rt_RtlFreeUnicodeString;

/* Mounted-root name record: donor KCBs survive in the
 * delayed-close cache, so CmpGetHiveName finds the root
 * KCB after CmLoadKey closes its handle; membrane KCBs
 * die at refcount 0, so LinkHive records the constructed
 * (upper-case, leading-separator) name for the hive and
 * CmpGetHiveName falls back to it on a cache miss. */
static PCMHIVE rt_linked_hive;
static WCHAR rt_linked_name[256];
static USHORT rt_linked_name_len;

/* ---- link / destroy (cmsysini.c / cminit.c shape) ---- */
NTSTATUS CmpLinkHiveToMaster(PUNICODE_STRING link_name,
                             HANDLE root_dir, PCMHIVE cmhive,
                             BOOLEAN allocate,
                             PSECURITY_DESCRIPTOR sd) {
    OBJECT_ATTRIBUTES attrs;
    HANDLE key_handle;
    CM_PARSE_CONTEXT ctx;
    NTSTATUS status;
    PCM_KEY_BODY key_body;
    memset(&ctx, 0, sizeof ctx);
    ctx.CreateLink = TRUE;
    ctx.ChildHive.KeyHive = &cmhive->Hive;
    ctx.CreateOperation = TRUE;
    ctx.ChildHive.KeyCell =
        allocate ? HCELL_NIL : cmhive->Hive.BaseBlock->RootCell;
    memset(&attrs, 0, sizeof attrs);
    attrs.Length = sizeof attrs;
    attrs.ObjectName = link_name;
    attrs.Attributes = OBJ_CASE_INSENSITIVE | OBJ_KERNEL_HANDLE;
    attrs.RootDirectory = root_dir;
    attrs.SecurityDescriptor = sd;
    status = ObOpenObjectByName(&attrs, CmpKeyObjectType,
                                KernelMode, NULL,
                                KEY_READ | KEY_WRITE, &ctx,
                                &key_handle);
    if (!NT_SUCCESS(status)) return status;
    cmhive->Hive.DirtyFlag = FALSE;
    {
        ULONG i, n = link_name->Length / sizeof(WCHAR);
        if (n + 1 < 256) {
            rt_linked_name[0] = L'\\';
            for (i = 0; i < n; i++)
                rt_linked_name[i + 1] =
                    CmUpcaseUnicodeChar(link_name->Buffer[i]);
            rt_linked_name[n + 1] = 0;
            rt_linked_name_len = (USHORT)((n + 1) * sizeof(WCHAR));
            rt_linked_hive = cmhive;
        }
    }
    status = ObReferenceObjectByHandle(key_handle, 0,
                                       CmpKeyObjectType,
                                       KernelMode,
                                       (PVOID *)&key_body, NULL);
    if (NT_SUCCESS(status)) {
        CmpReportNotify(key_body->KeyControlBlock,
                        key_body->KeyControlBlock->KeyHive,
                        key_body->KeyControlBlock->KeyCell,
                        REG_NOTIFY_CHANGE_NAME);
        ObDereferenceObjectDeferDelete(key_body);
    }
    rt_zw_close(key_handle);
    return STATUS_SUCCESS;
}

LOGICAL CmpDestroyHive(PHHIVE hive, HCELL_INDEX cell) {
    PCELL_DATA cell_data;
    HCELL_INDEX link_cell;
    NTSTATUS status;
    cell_data = HvGetCell(hive, cell);
    if (cell_data == NULL) return FALSE;
    link_cell = cell_data->u.KeyNode.Parent;
    HvReleaseCell(hive, cell);
    CmpLockHiveFlusherExclusive(CmpMasterHive);
    status = CmpFreeKeyByCell((PHHIVE)CmpMasterHive, link_cell,
                              TRUE);
    CmpUnlockHiveFlusher(CmpMasterHive);
    if (NT_SUCCESS(status)) {
        CmpLockHiveListExclusive();
        CmpRemoveEntryList(&((PCMHIVE)hive)->HiveList);
        CmpUnlockHiveList();
        return TRUE;
    }
    return FALSE;
}

/* ---- hive file list (cmhvlist.c semantics, own store) ---- */
typedef struct _RT_HIVE_FILE_ENTRY {
    LIST_ENTRY List;
    UNICODE_STRING HivePath;
    UNICODE_STRING FilePath;
} RT_HIVE_FILE_ENTRY;
static LIST_ENTRY rt_hive_file_list;
static BOOLEAN rt_hive_file_list_init;

BOOLEAN CmpGetHiveName(PCMHIVE cmhive, PUNICODE_STRING hive_name) {
    /* Name of the mounted root: walk KCB cache for the KCB
     * whose hive/cell is this hive's root, construct its
     * path (donor walks link node -> parent chain in the
     * master hive; the KCB chain is the same path). */
    ULONG i;
    hive_name->Buffer = NULL;
    hive_name->Length = 0;
    hive_name->MaximumLength = 0;
    /* Recorded link name first: the KCB-chain construction
     * includes the membrane master root name (\SYSTEM\...)
     * which the donor \Registry root does not contribute,
     * so cache construction would not match the add entry. */
    if (rt_linked_hive == cmhive && rt_linked_name_len) {
        hive_name->Buffer = (PWCHAR)ExAllocatePoolWithTag(
            0, rt_linked_name_len + sizeof(WCHAR), 0x4d5452);
        if (!hive_name->Buffer) return FALSE;
        memcpy(hive_name->Buffer, rt_linked_name,
               rt_linked_name_len);
        hive_name->Buffer[rt_linked_name_len / sizeof(WCHAR)] = 0;
        hive_name->Length = rt_linked_name_len;
        hive_name->MaximumLength =
            (USHORT)(rt_linked_name_len + sizeof(WCHAR));
        return TRUE;
    }
    for (i = 0; i < CmpHashTableSize; i++) {
        PCM_KEY_HASH cur = CmpCacheTable[i].Entry;
        while (cur) {
            PCM_KEY_CONTROL_BLOCK kcb = CONTAINING_RECORD(
                cur, CM_KEY_CONTROL_BLOCK, KeyHash);
            if (kcb->KeyHive == &cmhive->Hive &&
                kcb->KeyCell == cmhive->Hive.BaseBlock->RootCell &&
                !kcb->Delete) {
                PUNICODE_STRING name = CmpConstructName(kcb);
                if (!name) return FALSE;
                *hive_name = *name;
                /* CmpConstructName allocates header+buffer in
                 * one block with Buffer right after; move to
                 * a plain buffer so RtlFreeUnicodeString
                 * shape (free Buffer only) is exact. */
                hive_name->Buffer =
                    (PWCHAR)ExAllocatePoolWithTag(
                        0, name->Length + sizeof(WCHAR), 0x4d5452);
                if (!hive_name->Buffer) {
                    ExFreePoolWithTag(name, 0x4d5452);
                    return FALSE;
                }
                memcpy(hive_name->Buffer, name->Buffer,
                       name->Length);
                hive_name->Buffer[name->Length / sizeof(WCHAR)] =
                    0;
                hive_name->MaximumLength =
                    (USHORT)(name->Length + sizeof(WCHAR));
                ExFreePoolWithTag(name, 0x4d5452);
                return TRUE;
            }
            cur = cur->NextHash;
        }
    }
    if (rt_linked_hive == cmhive && rt_linked_name_len) {
        hive_name->Buffer = (PWCHAR)ExAllocatePoolWithTag(
            0, rt_linked_name_len + sizeof(WCHAR), 0x4d5452);
        if (!hive_name->Buffer) return FALSE;
        memcpy(hive_name->Buffer, rt_linked_name,
               rt_linked_name_len);
        hive_name->Buffer[rt_linked_name_len / sizeof(WCHAR)] = 0;
        hive_name->Length = rt_linked_name_len;
        hive_name->MaximumLength =
            (USHORT)(rt_linked_name_len + sizeof(WCHAR));
        return TRUE;
    }
    return FALSE;
}

static BOOLEAN rt_us_copy(PUNICODE_STRING dst,
                          PUNICODE_STRING src) {
    dst->Buffer = (PWCHAR)ExAllocatePoolWithTag(
        0, src->Length + sizeof(WCHAR), 0x4d5452);
    if (!dst->Buffer) return FALSE;
    memcpy(dst->Buffer, src->Buffer, src->Length);
    dst->Buffer[src->Length / sizeof(WCHAR)] = 0;
    dst->Length = src->Length;
    dst->MaximumLength = (USHORT)(src->Length + sizeof(WCHAR));
    return TRUE;
}

NTSTATUS CmpAddToHiveFileList(PCMHIVE cmhive) {
    UNICODE_STRING hive_path;
    RT_HIVE_FILE_ENTRY *entry;
    if (!rt_hive_file_list_init) {
        InitializeListHead(&rt_hive_file_list);
        rt_hive_file_list_init = TRUE;
    }
    if (!CmpGetHiveName(cmhive, &hive_path))
        return STATUS_NO_MEMORY;
    entry = (RT_HIVE_FILE_ENTRY *)ExAllocatePoolWithTag(
        0, sizeof(RT_HIVE_FILE_ENTRY), 0x4d5452);
    if (!entry) {
        rt_RtlFreeUnicodeString(&hive_path);
        return STATUS_NO_MEMORY;
    }
    memset(entry, 0, sizeof(*entry));
    entry->HivePath = hive_path;
    if (!rt_us_copy(&entry->FilePath, &cmhive->FileUserName)) {
        rt_RtlFreeUnicodeString(&entry->HivePath);
        ExFreePoolWithTag(entry, 0x4d5452);
        return STATUS_NO_MEMORY;
    }
    InsertTailList(&rt_hive_file_list, &entry->List);
    return STATUS_SUCCESS;
}

VOID CmpRemoveFromHiveFileList(PUNICODE_STRING entry_name) {
    PLIST_ENTRY e;
    if (!rt_hive_file_list_init) return;
    for (e = rt_hive_file_list.Flink; e != &rt_hive_file_list;
         e = e->Flink) {
        RT_HIVE_FILE_ENTRY *entry =
            CONTAINING_RECORD(e, RT_HIVE_FILE_ENTRY, List);
        if (entry->HivePath.Length == entry_name->Length) {
            ULONG i, same = 1;
            for (i = 0; i < entry_name->Length / sizeof(WCHAR);
                 i++)
                if (CmUpcaseUnicodeChar(entry->HivePath.Buffer[i]) !=
                    CmUpcaseUnicodeChar(entry_name->Buffer[i]))
                    same = 0;
            if (!same) continue;
            RemoveEntryList(e);
            rt_RtlFreeUnicodeString(&entry->HivePath);
            rt_RtlFreeUnicodeString(&entry->FilePath);
            ExFreePoolWithTag(entry, 0x4d5452);
            return;
        }
    }
}
ULONG rt_cm_load_hive_file_count(void) {
    PLIST_ENTRY e;
    ULONG n = 0;
    if (!rt_hive_file_list_init) return 0;
    for (e = rt_hive_file_list.Flink; e != &rt_hive_file_list;
         e = e->Flink)
        n++;
    return n;
}

/* ---- NtLoadKeyEx / NtUnloadKey2 shaped wrappers ---- */
NTSTATUS rt_cm_load_key(PUNICODE_STRING target,
                        PUNICODE_STRING source, ULONG flags,
                        KPROCESSOR_MODE mode) {
    OBJECT_ATTRIBUTES key, file;
    if (!target || !target->Buffer || !source || !source->Buffer)
        return STATUS_INVALID_PARAMETER;
    if (flags & ~REG_NO_LAZY_FLUSH)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    memset(&key, 0, sizeof key);
    key.Length = sizeof key;
    key.ObjectName = target;
    key.Attributes = OBJ_CASE_INSENSITIVE | OBJ_KERNEL_HANDLE;
    memset(&file, 0, sizeof file);
    file.Length = sizeof file;
    file.ObjectName = source;
    file.Attributes = OBJ_CASE_INSENSITIVE | OBJ_KERNEL_HANDLE;
    return CmLoadKey(&key, &file, flags, NULL);
}

NTSTATUS rt_cm_unload_key(PUNICODE_STRING target, ULONG flags,
                          KPROCESSOR_MODE mode) {
    OBJECT_ATTRIBUTES attrs;
    HANDLE key_handle;
    PCM_KEY_BODY key_body = NULL;
    CM_PARSE_CONTEXT ctx;
    NTSTATUS status;
    ULONG conv1, conv2, control = 0;
    BOOLEAN try_again;
    if (!target || !target->Buffer)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    if (target->Length == 0) {
        /* \Registry root stand-in: the master root body. */
        PCM_KEY_BODY clone = (PCM_KEY_BODY)ExAllocatePoolWithTag(
            0, sizeof(CM_KEY_BODY), 0x4d5452);
        if (!clone) return STATUS_INSUFFICIENT_RESOURCES;
        memset(clone, 0, sizeof(CM_KEY_BODY));
        clone->Type = KEY_BODY_TYPE;
        clone->KeyControlBlock = rt_root_body->KeyControlBlock;
        if (!CmpReferenceKeyControlBlock(clone->KeyControlBlock)) {
            ExFreePoolWithTag(clone, 0x4d5452);
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        EnlistKeyBodyWithKCB(clone, 0);
        key_body = clone;
        status = STATUS_SUCCESS;
    } else {
        memset(&ctx, 0, sizeof ctx);
        ctx.CreateOptions = REG_OPTION_BACKUP_RESTORE;
        /* Donor NtUnloadKey2 sets CreateOperation=TRUE;
         * with KernelMode privilege that makes CmpParseKey
         * CREATE a missing mount point, then CmUnloadKey
         * rejects it, leaving a regular key behind (proven
         * in this lane's first run). Membrane unload is
         * open-only: missing mount -> OBJECT_NAME_NOT_FOUND,
         * nothing created. Labelled deviation. */
        ctx.CreateOperation = FALSE;
        memset(&attrs, 0, sizeof attrs);
        attrs.Length = sizeof attrs;
        attrs.ObjectName = target;
        attrs.Attributes = OBJ_CASE_INSENSITIVE |
                           OBJ_KERNEL_HANDLE;
        status = ObOpenObjectByName(&attrs, CmpKeyObjectType,
                                    KernelMode, NULL, KEY_WRITE,
                                    &ctx, &key_handle);
        if (NT_SUCCESS(status)) {
            status = ObReferenceObjectByHandle(
                key_handle, KEY_WRITE, CmpKeyObjectType,
                KernelMode, (PVOID *)&key_body, NULL);
            rt_zw_close(key_handle);
        }
        if (!NT_SUCCESS(status)) return status;
    }
    try_again = (flags != REG_FORCE_UNLOAD) ? TRUE : FALSE;
    CmpLockRegistry();
    LOCK_HIVE_LOAD();
    conv1 = conv2 = key_body->KeyControlBlock->ConvKey;
    if (key_body->KeyControlBlock->ParentKcb != NULL)
        conv2 = key_body->KeyControlBlock->ParentKcb->ConvKey;
    CmpLockTwoHashEntriesExclusive(conv1, conv2);
    control |= CM_UNLOAD_KCB_LOCKED;
    if (key_body->KeyControlBlock->Delete) {
        status = STATUS_KEY_DELETED;
    } else if (IsHiveFrozen(
                   (PCMHIVE)key_body->KeyControlBlock->KeyHive)) {
        status = STATUS_TOO_LATE;
    } else {
        CmpReportNotify(key_body->KeyControlBlock,
                        key_body->KeyControlBlock->KeyHive,
                        key_body->KeyControlBlock->KeyCell,
                        REG_NOTIFY_CHANGE_LAST_SET);
        CmpFlushNotify(key_body,
                       (flags == REG_FORCE_UNLOAD) ? TRUE : FALSE);
        if (CmIsKcbReadOnly(key_body->KeyControlBlock)) {
            status = STATUS_ACCESS_DENIED;
        } else {
            status = CmUnloadKey(key_body->KeyControlBlock, flags,
                                 control);
            if (status == STATUS_CANNOT_DELETE && try_again) {
                CmpUnlockTwoHashEntries(conv1, conv2);
                UNLOCK_HIVE_LOAD();
                CmpUnlockRegistry();
                CmpLockRegistryExclusive();
                LOCK_HIVE_LOAD();
                CmpLockTwoHashEntriesExclusive(conv1, conv2);
                control |= CM_UNLOAD_REG_LOCKED_EX;
                if (!key_body->KeyControlBlock->Delete &&
                    !IsHiveFrozen((PCMHIVE)
                        key_body->KeyControlBlock->KeyHive) &&
                    !CmIsKcbReadOnly(key_body->KeyControlBlock))
                    status = CmUnloadKey(
                        key_body->KeyControlBlock, flags, control);
            }
        }
    }
    if (status != STATUS_SUCCESS) {
        CmpUnlockTwoHashEntries(conv1, conv2);
        UNLOCK_HIVE_LOAD();
        CmpUnlockRegistry();
    }
    if (NT_SUCCESS(status)) {
        /* Hive freed by CmUnloadKey; keep the membrane KCB
         * teardown from touching it (donor delayed-close
         * owns this in NT; CreateLinkNode cleanup shape). */
        key_body->KeyControlBlock->KeyCell = HCELL_NIL;
    }
    ObDereferenceObjectDeferDelete(key_body);
    return status;
}
