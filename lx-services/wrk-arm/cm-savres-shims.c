/* Own glue: WRK cm save/restore-key closure. The donor
 * tree DOES have save/restore: real CmSaveKey (incl.
 * NtSaveKeyEx minor-version arm + CmpSaveKeyByFileCopy),
 * CmRestoreKey, CmDumpKey, CmSaveMergedKeys,
 * CmpCreateTemporaryHive/CmpDestroyTemporaryHive,
 * CmpOverwriteHive, CmpShiftHiveFreeBins and
 * CmpLoadHiveVolatile/CmpRefreshHive in cmsavres.o, real
 * CmpCopyKeyPartial/CmpCopyTree/CmpCopyValue in
 * cmtrecpy.o, real CmpDeleteTree in cmtredel.o -- all
 * linked first time in this lane, on the proven load
 * closure. The loud stubs for the cmsavres/cmtrecpy
 * symbols in cm-enum-delete-shims.c are compiled out with
 * -DRT_CM_SAVRES_REAL in this lane only. This file
 * supplies only the callees those paths reach that prior
 * lanes left unlinked, own-implemented faithful to the
 * donor bodies in cminit.c/cmworker.c (those TUs
 * duplicate the proven KCB/security shims and drag in
 * boot/sysini closures, so they are not linked):
 *  - CmpInitializeHive: donor shape -- illegal-parm
 *    rejects, CMHIVE alloc + rt_cm_init_cmhive,
 *    FileHandles[PRIMARY/LOG/EXTERNAL] capture, real
 *    HvInitializeHive with per-hive file callbacks keyed
 *    off FileHandles[type] (PRIMARY, LOG and EXTERNAL all
 *    real file I/O on the captured handle; .LOG crash
 *    recovery still NOT proven -- the load lane truncates
 *    the log on open and never replays it, but real
 *    CmpOverwriteHive writes it during compress),
 *    security-cache init (rt_cm_security_init
 *    for file hives so copied security cells resolve in
 *    the real cache; CmpInitSecurityCache only for the
 *    volatile temp hive, matching donor), hive-list
 *    insert unless CM_DONT_ADD_TO_HIVE_LIST. No volume
 *    query: cluster 1 (donor non-primary arm; membrane
 *    files are regular files, sector <= HBLOCK_SIZE).
 *    CmCheckRegistry stays the counting stub from
 *    wrk-stubs.c (returns 0); hive validity is decided
 *    by real HvInitializeHive (bad signature ->
 *    STATUS_NOT_REGISTRY_FILE), never faked.
 *  - CmpFileRead/CmpFileWrite/CmpFileFlush/
 *    CmpFileSetSize: donor cmworker shape over
 *    FileHandles[type] with real Win32 file I/O on the
 *    handle the caller passed (save target / restore
 *    source). Unknown type or NULL handle -> FALSE.
 *  (CmpUnJoinClassOfTrust is a cmp.h macro over the
 *    TrustClassEntry self-list; no trust class is ever
 *    joined in this membrane.)
 *  - rt_cm_save_key/rt_cm_save_key_ex/rt_cm_restore_key:
 *    NtSaveKey/NtSaveKeyEx/NtRestoreKey-shaped wrappers
 *    (ntapi.c not linked): UserMode ->
 *    STATUS_PRIVILEGE_NOT_HELD (donor checks
 *    SeBackup/SeRestorePrivilege; membrane has no
 *    token, KernelMode caller is the system stand-in),
 *    illegal SaveEx format -> STATUS_INVALID_PARAMETER,
 *    REG_NO_COMPRESSION -> real CmDumpKey, read-only
 *    restore target -> STATUS_ACCESS_DENIED (donor
 *    NtRestoreKey pre-check), then real CmSaveKey/
 *    CmRestoreKey on the body's KCB.
 * Membrane adaptations, labelled exact: the SYSTEM hive
 * copy stands in as CmpMasterHive (see cm-load-shims.c),
 * so donor master-hive save/restore denial fires on
 * SYSTEM-copy keys and the proven subtree lives in the
 * mounted DEFAULT profile hive -- exactly the UE-V
 * profile-capture shape. Donor local/read-only, never
 * committed. Membrane only: not PC proof, not NK guest
 * proof, driver not ready, not fully built. */
#include "cmp.h"

void *CreateFileW(const unsigned short *, unsigned long,
                  unsigned long, void *, unsigned long,
                  unsigned long, void *);
int ReadFile(void *, void *, unsigned long, unsigned long *,
             void *);
int WriteFile(void *, const void *, unsigned long,
              unsigned long *, void *);
unsigned long SetFilePointer(void *, long, long *,
                             unsigned long);
int SetEndOfFile(void *);
int FlushFileBuffers(void *);
void ExitProcess(unsigned long);
BOOLEAN rt_cm_security_init(PCMHIVE cmhive);
VOID rt_cm_init_cmhive(PCMHIVE cmhive);

static ULONG rt_init_hive_calls;
ULONG rt_cm_savres_init_hive_calls(void) {
    return rt_init_hive_calls;
}

/* ---- per-hive file callbacks (primary + log + external) ---- */
static HANDLE rt_file_for(PHHIVE hive, ULONG type) {
    if (type >= HFILE_TYPE_MAX) return NULL;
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
BOOLEAN CmpFileSetSize(PHHIVE hive, ULONG type, ULONG size,
                       ULONG old_size) {
    HANDLE file = rt_file_for(hive, type);
    (void)old_size;
    if (!file) return FALSE;
    if (SetFilePointer(file, (long)size, 0, 0) == 0xFFFFFFFF)
        return FALSE;
    return SetEndOfFile(file) ? TRUE : FALSE;
}
BOOLEAN CmpFileWrite(PHHIVE hive, ULONG type,
                     PCMP_OFFSET_ARRAY array, ULONG count,
                     PULONG offset) {
    HANDLE file = rt_file_for(hive, type);
    ULONG i;
    if (!file) return FALSE;
    for (i = 0; i < count; i++) {
        unsigned long wrote = 0;
        if (SetFilePointer(file, (long)array[i].FileOffset, 0,
                           0) == 0xFFFFFFFF)
            return FALSE;
        if (!WriteFile(file, array[i].DataBuffer,
                       array[i].DataLength, &wrote, 0) ||
            wrote != array[i].DataLength)
            return FALSE;
        if (offset)
            *offset = array[i].FileOffset + array[i].DataLength;
    }
    return TRUE;
}
BOOLEAN CmpFileRead(PHHIVE hive, ULONG type, PULONG offset,
                    PVOID buffer, ULONG length) {
    HANDLE file = rt_file_for(hive, type);
    unsigned long got = 0;
    if (!file) return FALSE;
    if (SetFilePointer(file, (long)*offset, 0, 0) == 0xFFFFFFFF)
        return FALSE;
    if (!ReadFile(file, buffer, length, &got, 0) ||
        got != length)
        return FALSE;
    *offset += length;
    return TRUE;
}
BOOLEAN CmpFileFlush(PHHIVE hive, ULONG type,
                     PLARGE_INTEGER offset, ULONG length) {
    HANDLE file = rt_file_for(hive, type);
    (void)offset; (void)length;
    if (!file) return FALSE;
    return FlushFileBuffers(file) ? TRUE : FALSE;
}

/* ---- CmpInitializeHive (cminit.c shape) ---- */
NTSTATUS CmpInitializeHive(PCMHIVE *cm_hive, ULONG operation,
                           ULONG hive_flags, ULONG file_type,
                           PVOID hive_data, HANDLE primary,
                           HANDLE log, HANDLE external,
                           PUNICODE_STRING file_name,
                           ULONG check_flags) {
    PCMHIVE cmhive;
    NTSTATUS status;
    rt_init_hive_calls++;
    *cm_hive = NULL;
    if ((external && (primary || log)) || (log && !primary) ||
        ((operation == HINIT_MEMORY) && !hive_data) ||
        (log && (file_type != HFILE_TYPE_LOG)))
        return STATUS_INVALID_PARAMETER;
    cmhive = (PCMHIVE)ExAllocatePoolWithTag(0, sizeof(CMHIVE),
                                            0x4d5452);
    if (!cmhive) return STATUS_INSUFFICIENT_RESOURCES;
    memset(cmhive, 0, sizeof(CMHIVE));
    rt_cm_init_cmhive(cmhive);
    cmhive->FileHandles[HFILE_TYPE_PRIMARY] = primary;
    cmhive->FileHandles[HFILE_TYPE_LOG] = log;
    cmhive->FileHandles[HFILE_TYPE_EXTERNAL] = external;
    status = HvInitializeHive(&cmhive->Hive, operation,
                              hive_flags, file_type, hive_data,
                              rt_hive_alloc, rt_hive_free,
                              CmpFileSetSize, CmpFileWrite,
                              CmpFileRead, CmpFileFlush, 1,
                              file_name);
    if (!NT_SUCCESS(status)) {
        if (!(cmhive->Hive.HiveFlags & HIVE_HAS_BEEN_FREED))
            HvFreeHive(&cmhive->Hive);
        ExFreePoolWithTag(cmhive->ViewLock, 0x4d5452);
        ExFreePoolWithTag(cmhive, 0x4d5452);
        return status;
    }
    /* Donor inits an empty security cache here and lets
     * CmCheckRegistry build it; the membrane check is a
     * stub, so file hives get the real cache build the
     * load lane uses. Volatile temp hives (HINIT_CREATE)
     * keep the donor empty cache: copied security cells
     * are written out, not resolved through the cache. */
    if (operation == HINIT_FILE || operation == HINIT_MAPFILE ||
        operation == HINIT_MEMORY) {
        if (!rt_cm_security_init(cmhive)) {
            HvFreeHive(&cmhive->Hive);
            ExFreePoolWithTag(cmhive->ViewLock, 0x4d5452);
            ExFreePoolWithTag(cmhive, 0x4d5452);
            return STATUS_REGISTRY_CORRUPT;
        }
    } else {
        CmpInitSecurityCache(cmhive);
    }
    if (!(check_flags & CM_DONT_ADD_TO_HIVE_LIST)) {
        CmpLockHiveListExclusive();
        InsertTailList(&CmpHiveListHead, &cmhive->HiveList);
        CmpUnlockHiveList();
    }
    *cm_hive = cmhive;
    return STATUS_SUCCESS;
}

/* ---- NtSaveKey / NtSaveKeyEx / NtRestoreKey wrappers ---- */
static BOOLEAN rt_body_valid(PVOID object) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    return body && body->Type == KEY_BODY_TYPE &&
           body->KeyControlBlock;
}

NTSTATUS rt_cm_save_key(PVOID object, HANDLE file,
                        KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    if (!rt_body_valid(object) || !file || file == (HANDLE)-1)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    return CmSaveKey(body->KeyControlBlock, file, HSYS_MINOR);
}

NTSTATUS rt_cm_save_key_ex(PVOID object, HANDLE file,
                           ULONG format, KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    ULONG version;
    if (!rt_body_valid(object) || !file || file == (HANDLE)-1)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    if (format != REG_STANDARD_FORMAT &&
        format != REG_LATEST_FORMAT &&
        format != REG_NO_COMPRESSION)
        return STATUS_INVALID_PARAMETER;
    if (format == REG_NO_COMPRESSION)
        return CmDumpKey(body->KeyControlBlock, file);
    version = (format == REG_LATEST_FORMAT) ? HSYS_WHISTLER
                                            : HSYS_MINOR;
    return CmSaveKey(body->KeyControlBlock, file, version);
}

NTSTATUS rt_cm_restore_key(PVOID object, HANDLE file,
                           ULONG flags, KPROCESSOR_MODE mode) {
    PCM_KEY_BODY body = (PCM_KEY_BODY)object;
    if (!rt_body_valid(object) || !file || file == (HANDLE)-1)
        return STATUS_INVALID_PARAMETER;
    if (mode != KernelMode) return STATUS_PRIVILEGE_NOT_HELD;
    if (CmIsKcbReadOnly(body->KeyControlBlock))
        return STATUS_ACCESS_DENIED;
    return CmRestoreKey(body->KeyControlBlock, file, flags);
}

/* ---- cmsavres.o/cmtrecpy.o link surface ---- */
/* ENTER/EXIT_FLUSH_MODE counter (cmsubs3.c donor var). */
LONG CmpFlushStarveWriters;
/* SE_TCB_PRIVILEGE LUID (CmpRefreshHive privilege check;
 * membrane SeSinglePrivilegeCheck grants KernelMode only). */
LUID SeTcbPrivilege = { 7, 0 };

static VOID rt_RtlCopyUnicodeString(PUNICODE_STRING dst,
                                    PUNICODE_STRING src) {
    ULONG n = src->Length;
    if (n > dst->MaximumLength) n = dst->MaximumLength;
    if (n) memcpy(dst->Buffer, src->Buffer, n);
    dst->Length = (USHORT)n;
    if (dst->Length < dst->MaximumLength)
        dst->Buffer[dst->Length / sizeof(WCHAR)] = 0;
}
PVOID __imp_RtlCopyUnicodeString = (PVOID)rt_RtlCopyUnicodeString;

static NTSTATUS rt_RtlAppendUnicodeToString(PUNICODE_STRING dst,
                                            PUNICODE_STRING src) {
    if (dst->Length + src->Length > dst->MaximumLength)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy((UCHAR *)dst->Buffer + dst->Length, src->Buffer,
           src->Length);
    dst->Length = (USHORT)(dst->Length + src->Length);
    if (dst->Length < dst->MaximumLength)
        dst->Buffer[dst->Length / sizeof(WCHAR)] = 0;
    return STATUS_SUCCESS;
}
PVOID __imp_RtlAppendUnicodeToString =
    (PVOID)rt_RtlAppendUnicodeToString;

static VOID rt_RtlSetAllBits(PRTL_BITMAP bitmap) {
    ULONG i, words;
    if (!bitmap->Buffer) return;
    words = (bitmap->SizeOfBitMap + 31) / 32;
    for (i = 0; i < words; i++) bitmap->Buffer[i] = 0xFFFFFFFF;
}
PVOID __imp_RtlSetAllBits = (PVOID)rt_RtlSetAllBits;
