/* Own glue: WRK cm query/flush closure proof. Links real
 * cmapi.o (CmQueryKey/CmFlushKey) + cmsubs2.o
 * (CmpQueryKeyData/CmpQueryKeyDataFromCache) + hivesync.o
 * (HvSyncHive) on the proven enumerate/delete closure.
 * Two process phases on a COPY of the SYSTEM hive (build
 * script copies it; original never written):
 *  create: non-volatile hive, real file write/setsize/flush
 *    callbacks, create Select\RtQueryXYZ + RtChildA/
 *    RtLongerChildName + RtDword/RtString/RtBig through the
 *    proven create/set-value lane, query every supported
 *    KEY_INFORMATION_CLASS exact (Basic/Node/Full/Name/
 *    Cached/Flags), exact negatives (bad class 0xc000000d,
 *    too-small 0xc0000023, overflow 0x80000005 with required
 *    length, UserMode 0xc0000022, deleted 0xc000017c), then
 *    CmFlushKey to disk (dirty -> 0, write callbacks counted),
 *    set RtAfterFlush, flush again.
 *  verify: fresh process reopens the flushed hive file from
 *    disk, opens the key/children, re-queries Full exact,
 *    reads all four values back exact.
 * No log file in this membrane (FileTypes=0): primary-file
 * sync only, .LOG crash recovery not proven. Hive neither
 * grew nor shrank this run (stable length == base length),
 * so the set-size callback was not exercised. Lazy-flush
 * timer is counted, not armed; explicit CmFlushKey writes. Donor local/
 * read-only, never committed. Membrane only: container Wine
 * proof is not PC proof, not NK guest proof, driver not
 * ready, not fully built. */
#include "cmp.h"

void *VirtualAlloc(void*, unsigned long long, unsigned long, unsigned long);
int VirtualFree(void*, unsigned long long, unsigned long);
void *CreateFileA(const char*, unsigned long, unsigned long, void*,
                  unsigned long, unsigned long, void*);
int ReadFile(void*, void*, unsigned long, unsigned long*, void*);
unsigned long SetFilePointer(void*, long, long*, unsigned long);
int SetEndOfFile(void*);
int FlushFileBuffers(void*);
unsigned long GetFileSize(void*, unsigned long*);
int CloseHandle(void*);
void *GetStdHandle(unsigned long);
int WriteFile(void*, const void*, unsigned long, unsigned long*, void*);
void ExitProcess(unsigned long);
char *GetCommandLineA(void);
void rt_cm_parse_init(void);
void rt_cm_init_cmhive(void*);
long rt_cm_registry_lock_depth(void);
void rt_cm_close_key_body(void*);
unsigned long rt_cm_notify_count(void);
unsigned long rt_cm_free_key_by_cell_count(void);
NTSTATUS rt_cm_set_value(void*, PUNICODE_STRING, ULONG, void*, ULONG,
                         KPROCESSOR_MODE);

static int my_strlen(const char *s){int n=0;while(s[n])n++;return n;}
static void out_s(const char *s){unsigned long w;
    WriteFile(GetStdHandle((unsigned long)-11),s,my_strlen(s),&w,0);}
static void out_hex(unsigned long long v,int digits){char b[20];int i;
    const char *h="0123456789abcdef";
    for(i=digits-1;i>=0;i--){b[i]=h[v&15];v>>=4;} b[digits]=0; out_s(b);}
static void out_dec(unsigned long long v){char b[24];int i=23;b[i]=0;
    if(!v)b[--i]='0'; while(v){b[--i]=(char)('0'+v%10);v/=10;} out_s(b+i);}
void *memset(void *d, int c, unsigned long long n){
    unsigned char *p=d; while(n--)*p++=(unsigned char)c; return d;}
void *memcpy(void *d, const void *s, unsigned long long n){
    unsigned char *p=d; const unsigned char *q=s; while(n--)*p++=*q++; return d;}
int memcmp(const void *a, const void *b, unsigned long long n){
    const unsigned char *p=a,*q=b; while(n--){if(*p!=*q)return *p-*q;p++;q++;} return 0;}
void *memmove(void *d, const void *s, unsigned long long n){
    unsigned char *p=d; const unsigned char *q=s;
    if(p<q){while(n--)*p++=*q++;} else {p+=n;q+=n;while(n--)*--p=*--q;} return d;}

static void *g_file;
static PVOID my_alloc(ULONG len, BOOLEAN io, ULONG tag) {
    (void)io; (void)tag;
    return VirtualAlloc(0, len ? len : 1, 0x3000, 4);
}
static VOID my_free(PVOID p, ULONG quota) {
    (void)quota; VirtualFree(p, 0, 0x8000);
}
static unsigned long g_write_calls, g_write_bytes, g_setsize_calls,
    g_flush_calls;
static BOOLEAN my_setsize(PHHIVE h, ULONG type, ULONG size, ULONG old) {
    (void)h; (void)old;
    if (type != HFILE_TYPE_PRIMARY) return FALSE;
    if (SetFilePointer(g_file, (long)size, 0, 0) == 0xFFFFFFFF)
        return FALSE;
    if (!SetEndOfFile(g_file)) return FALSE;
    g_setsize_calls++;
    return TRUE;
}
static BOOLEAN my_write(PHHIVE h, ULONG type, PCMP_OFFSET_ARRAY a,
                        ULONG n, PULONG off) {
    ULONG i;
    (void)h;
    if (type != HFILE_TYPE_PRIMARY) return FALSE;
    for (i = 0; i < n; i++) {
        unsigned long wrote = 0;
        if (SetFilePointer(g_file, (long)a[i].FileOffset, 0, 0) ==
            0xFFFFFFFF)
            return FALSE;
        if (!WriteFile(g_file, a[i].DataBuffer, a[i].DataLength,
                       &wrote, 0) || wrote != a[i].DataLength)
            return FALSE;
        g_write_calls++;
        g_write_bytes += a[i].DataLength;
        if (off) *off = a[i].FileOffset + a[i].DataLength;
    }
    return TRUE;
}
static BOOLEAN my_read(PHHIVE h, ULONG type, PULONG off, PVOID buf, ULONG len) {
    unsigned long got = 0;
    (void)h;
    if (type != HFILE_TYPE_PRIMARY) return FALSE;
    if (SetFilePointer(g_file, (long)*off, 0, 0) == 0xFFFFFFFF) return FALSE;
    BOOLEAN ok=ReadFile(g_file, buf, len, &got, 0) && got == len;
    if (ok) *off += len;
    return ok;
}
static BOOLEAN my_flush(PHHIVE h, ULONG type, PLARGE_INTEGER off, ULONG len) {
    (void)h; (void)off; (void)len;
    if (type != HFILE_TYPE_PRIMARY) return FALSE;
    if (!FlushFileBuffers(g_file)) return FALSE;
    g_flush_calls++;
    return TRUE;
}
void KeBugCheckEx(ULONG code, ULONG_PTR a, ULONG_PTR b, ULONG_PTR c, ULONG_PTR d) {
    out_s("KeBugCheckEx code=0x"); out_hex(code, 8);
    out_s(" a=0x"); out_hex(a, 16); out_s("\n"); (void)b;(void)c;(void)d;
    ExitProcess(3);
}
ULONG __cdecl DbgPrint(PCH fmt, ...) { (void)fmt; return 0; }
ULONG wrk_exception_code(void) { return 0; }
void *wrk_exception_info(void) { return NULL; }
int wrk_abnormal_termination(void) { return 0; }
BOOLEAN wrk_interlockedbittestandset(LONG *p, LONG bit) {
    LONG old = *p; *p |= (1L << bit); return (BOOLEAN)((old >> bit) & 1);
}
BOOLEAN wrk_interlockedbittestandreset(LONG *p, LONG bit) {
    LONG old = *p; *p &= ~(1L << bit); return (BOOLEAN)((old >> bit) & 1);
}
BOOLEAN wrk_interlockedbittestandset64(LONG64 *p, LONG64 bit) {
    LONG64 old = *p; *p |= (1LL << bit); return (BOOLEAN)((old >> bit) & 1);
}
BOOLEAN wrk_interlockedbittestandreset64(LONG64 *p, LONG64 bit) {
    LONG64 old = *p; *p &= ~(1LL << bit); return (BOOLEAN)((old >> bit) & 1);
}

static CMHIVE cmhive;
static CM_KEY_BODY root_body;
static int failures;
static void check(const char *what, NTSTATUS got, NTSTATUS want) {
    out_s(what); out_s(" status=0x"); out_hex((ULONG)got, 8);
    out_s(" want=0x"); out_hex((ULONG)want, 8);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}
static void check_true(const char *what, int cond) {
    out_s(what); out_s(cond ? " ok\n" : " MISMATCH\n");
    if (!cond) failures++;
}

/* Real cmparse2.o inlines KeEnterCriticalRegion, which reads
 * the KTHREAD pointer at gs:0x188 and decrements
 * KernelApcDisable at +0x1b6. Under Wine gs is the TEB and
 * that slot is not a KTHREAD. Install a zeroed fake KTHREAD
 * there for the duration of each CmpParseKey call and restore
 * the original qword after (single-threaded membrane; the
 * slot sits in the unused GDI batch area, no GDI here). */
static unsigned char fake_thread[1024];
static unsigned long long gs188_read(void) {
    unsigned long long v;
    __asm__ volatile("movq %%gs:0x188, %0" : "=r"(v));
    return v;
}
static void gs188_write(unsigned long long v) {
    __asm__ volatile("movq %0, %%gs:0x188" :: "r"(v) : "memory");
}
static NTSTATUS parse_key_inner(const WCHAR *path, KPROCESSOR_MODE mode,
                          PCM_PARSE_CONTEXT ctx, PVOID *object) {
    WCHAR complete_buf[256], remain_buf[256];
    UNICODE_STRING complete, remaining;
    ACCESS_STATE access;
    int n = 0;
    while (path[n] && n < 250) {
        complete_buf[n] = path[n]; remain_buf[n] = path[n]; n++;
    }
    complete.Buffer = complete_buf;
    complete.Length = complete.MaximumLength = (USHORT)(n * 2);
    remaining.Buffer = remain_buf;
    remaining.Length = remaining.MaximumLength = (USHORT)(n * 2);
    memset(&access, 0, sizeof access);
    access.RemainingDesiredAccess = KEY_ALL_ACCESS;
    access.OriginalDesiredAccess = KEY_ALL_ACCESS;
    *object = NULL;
    return CmpParseKey(&root_body, CmpKeyObjectType, &access, mode, 0,
                       &complete, &remaining, ctx, NULL, object);
}
static NTSTATUS parse_key(const WCHAR *path, KPROCESSOR_MODE mode,
                          PCM_PARSE_CONTEXT ctx, PVOID *object) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = parse_key_inner(path, mode, ctx, object);
    gs188_write(saved);
    return st;
}
static void make_ctx(CM_PARSE_CONTEXT *ctx, ULONG options) {
    memset(ctx, 0, sizeof *ctx);
    ctx->CreateOperation = TRUE;
    ctx->CreateOptions = options;
}
static NTSTATUS set_value(PVOID body, const WCHAR *name, ULONG type,
                          void *data, ULONG size, KPROCESSOR_MODE mode) {
    UNICODE_STRING us; int n = 0;
    while (name[n]) n++;
    us.Buffer = (WCHAR *)name;
    us.Length = us.MaximumLength = (USHORT)(n * 2);
    {
        unsigned long long saved = gs188_read();
        NTSTATUS st;
        gs188_write((unsigned long long)fake_thread);
        st = rt_cm_set_value(body, &us, type, data, size, mode);
        gs188_write(saved);
        return st;
    }
}
static NTSTATUS query_value(PCM_KEY_BODY body, const char *name,
                            PCM_KEY_VALUE *out_val) {
    WCHAR wbuf[128]; int n = 0;
    UNICODE_STRING us;
    HCELL_INDEX cell;
    PCM_KEY_NODE node;
    while (name[n] && n < 127) { wbuf[n] = (WCHAR)(unsigned char)name[n]; n++; }
    us.Buffer = wbuf; us.Length = (USHORT)(n * 2);
    us.MaximumLength = (USHORT)(n * 2);
    node = (PCM_KEY_NODE)HvGetCell(body->KeyControlBlock->KeyHive,
                                   body->KeyControlBlock->KeyCell);
    if (!node) return (NTSTATUS)0xC000014CL;
    cell = CmpFindValueByName(body->KeyControlBlock->KeyHive, node, &us);
    HvReleaseCell(body->KeyControlBlock->KeyHive,
                  body->KeyControlBlock->KeyCell);
    if (cell == (HCELL_INDEX)-1) return STATUS_OBJECT_NAME_NOT_FOUND;
    *out_val = (PCM_KEY_VALUE)HvGetCell(body->KeyControlBlock->KeyHive, cell);
    return 0;
}
static int value_data_eq(PCM_KEY_VALUE val, ULONG want_type,
                         const void *want, ULONG want_size) {
    ULONG realsize = 0; PVOID buf = NULL; BOOLEAN alloc = 0;
    HCELL_INDEX rel = (HCELL_INDEX)-1;
    BOOLEAN ok = CmpGetValueData(&cmhive.Hive, val, &realsize,
                                 &buf, &alloc, &rel);
    out_s("  type="); out_dec(val->Type);
    out_s(" realsize="); out_dec(realsize); out_s("\n");
    return ok && val->Type == want_type && realsize == want_size &&
           buf && memcmp(buf, want, want_size) == 0;
}

NTSTATUS rt_cm_delete_key(void*, KPROCESSOR_MODE);
NTSTATUS rt_cm_query_key(void*, KEY_INFORMATION_CLASS, void*,
                         ULONG, ULONG*, KPROCESSOR_MODE);
NTSTATUS rt_cm_flush_key(void*, KPROCESSOR_MODE);
extern unsigned long rt_lazy_flush_calls;

static unsigned char big_data[5000];
static unsigned char big_expect[5000];
static unsigned char query_buf[8192];

static NTSTATUS query_key(PVOID body, KEY_INFORMATION_CLASS class_,
                          ULONG length, PULONG result,
                          KPROCESSOR_MODE mode) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    memset(query_buf, 0xA5, sizeof query_buf);
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_query_key(body, class_, query_buf, length, result,
                         mode);
    gs188_write(saved);
    return st;
}
static NTSTATUS flush_key(PVOID body, KPROCESSOR_MODE mode) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_flush_key(body, mode);
    gs188_write(saved);
    return st;
}
static NTSTATUS delete_key(PVOID body, KPROCESSOR_MODE mode) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_delete_key(body, mode);
    gs188_write(saved);
    return st;
}
static int name_eq(const WCHAR *name, ULONG name_len,
                   const char *want) {
    int n = 0, i;
    while (want[n]) n++;
    if (name_len != (ULONG)n * 2) return 0;
    for (i = 0; i < n; i++)
        if (name[i] != (WCHAR)(unsigned char)want[i]) return 0;
    return 1;
}
static void out_name(const WCHAR *name, ULONG name_len) {
    ULONG i;
    for (i = 0; i < name_len / 2; i++) {
        char c = name[i] < 128 ? (char)name[i] : '?';
        char b[2]; b[0] = c; b[1] = 0; out_s(b);
    }
}
static void check_ulong(const char *what, ULONG got, ULONG want) {
    out_s(what); out_s("="); out_dec(got);
    out_s(" want="); out_dec(want);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}

static PCM_KEY_CONTROL_BLOCK root_kcb;
static int open_hive(const char *path) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root_node;
    /* read+write, share read; copy made by build script */
    g_file = CreateFileA(path, 0xC0000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&cmhive, 0, sizeof cmhive);
    rt_cm_init_cmhive(&cmhive);
    name.Buffer = wname; name.Length = 12; name.MaximumLength = 14;
    /* HiveFlags=0: NOT volatile, so HvSyncHive really writes.
     * FileTypes=0: no log file, primary sync only. */
    st = HvInitializeHive(&cmhive.Hive, HINIT_FILE, 0, 0, NULL,
                          my_alloc, my_free, my_setsize, my_write,
                          my_read, my_flush, 1, &name);
    check("HvInitializeHive non-volatile", st, 0);
    if (st != 0) return 1;
    /* Real CmLoadHive sets FileHandles[PRIMARY]; HvpDoWriteHive
     * refuses to write when it is NULL. Our file callbacks use
     * g_file directly and FileObject stays NULL, so the donor
     * takes the direct FileWrite path, never Cc. */
    cmhive.FileHandles[HFILE_TYPE_PRIMARY] = g_file;
    out_s("  baseblock seq1="); out_dec(cmhive.Hive.BaseBlock->Sequence1);
    out_s(" seq2="); out_dec(cmhive.Hive.BaseBlock->Sequence2);
    out_s(" length="); out_dec(cmhive.Hive.BaseBlock->Length);
    out_s(" filesize="); out_dec(GetFileSize(g_file, 0));
    out_s(" dirty="); out_dec(cmhive.Hive.DirtyCount);
    out_s(" stablelen="); out_dec(cmhive.Hive.Storage[Stable].Length); out_s("\n");
    rt_cm_parse_init();
    root_node = (PCM_KEY_NODE)HvGetCell(&cmhive.Hive,
                                        cmhive.Hive.BaseBlock->RootCell);
    root_kcb = CmpCreateKeyControlBlock(&cmhive.Hive,
                                        cmhive.Hive.BaseBlock->RootCell,
                                        root_node, NULL, 0, &name);
    check_true("root KCB created", root_kcb != NULL);
    if (!root_kcb) return 1;
    memset(&root_body, 0, sizeof root_body);
    root_body.Type = KEY_BODY_TYPE;
    root_body.KeyControlBlock = root_kcb;
    return 0;
}

static ULONG dword_val = 0x52545359;
static WCHAR sz_val[] = L"RustyTreeUEV";
static ULONG after_val = 0xA57E12;

static void check_values(PVOID parent, int with_after) {
    PCM_KEY_VALUE val = NULL;
    NTSTATUS st;
    st = query_value(parent, "RtDword", &val);
    check("read RtDword", st, 0);
    if (st == 0) check_true("RtDword type4 data exact",
                            value_data_eq(val, 4, &dword_val, 4));
    st = query_value(parent, "RtString", &val);
    check("read RtString", st, 0);
    if (st == 0) check_true("RtString type1 data exact",
                            value_data_eq(val, 1, sz_val,
                                          sizeof sz_val));
    st = query_value(parent, "RtBig", &val);
    check("read RtBig", st, 0);
    if (st == 0) check_true("RtBig type3 5000 data exact",
                            value_data_eq(val, 3, big_expect, 5000));
    if (with_after) {
        st = query_value(parent, "RtAfterFlush", &val);
        check("read RtAfterFlush", st, 0);
        if (st == 0) check_true("RtAfterFlush type4 data exact",
                                value_data_eq(val, 4, &after_val, 4));
    }
}

static void check_full(PVOID parent, ULONG want_values,
                       ULONG want_max_value_name) {
    ULONG result = 0;
    NTSTATUS st = query_key(parent, KeyFullInformation,
                            sizeof query_buf, &result, KernelMode);
    PKEY_FULL_INFORMATION info = (PKEY_FULL_INFORMATION)query_buf;
    check("CmQueryKey KeyFullInformation", st, 0);
    if (st != 0) return;
    out_s("  full subkeys="); out_dec(info->SubKeys);
    out_s(" values="); out_dec(info->Values);
    out_s(" maxnamelen="); out_dec(info->MaxNameLen);
    out_s(" maxclasslen="); out_dec(info->MaxClassLen);
    out_s(" maxvaluenamelen="); out_dec(info->MaxValueNameLen);
    out_s(" maxvaluedatalen="); out_dec(info->MaxValueDataLen);
    out_s(" classlen="); out_dec(info->ClassLength);
    out_s(" lastwrite="); out_hex(info->LastWriteTime.QuadPart, 16);
    out_s(" resultlen="); out_dec(result); out_s("\n");
    check_ulong("full SubKeys", info->SubKeys, 2);
    check_ulong("full Values", info->Values, want_values);
    /* RtLongerChildName = 17 chars = 34 bytes */
    check_ulong("full MaxNameLen", info->MaxNameLen, 34);
    check_ulong("full MaxClassLen", info->MaxClassLen, 0);
    check_ulong("full MaxValueNameLen", info->MaxValueNameLen,
                want_max_value_name);
    check_ulong("full MaxValueDataLen", info->MaxValueDataLen, 5000);
    check_ulong("full ClassLength", info->ClassLength, 0);
    check_true("full ClassOffset -1 (no class)",
               info->ClassOffset == (ULONG)-1);
    check_true("full TitleIndex 0", info->TitleIndex == 0);
    check_true("full LastWriteTime nonzero",
               info->LastWriteTime.QuadPart != 0);
    check_ulong("full resultlen", result,
                FIELD_OFFSET(KEY_FULL_INFORMATION, Class));
}

int main(void) {
    NTSTATUS st;
    PVOID parent = NULL, child_a = NULL, child_b = NULL, objx = NULL;
    CM_PARSE_CONTEXT ctx;
    ULONG result = 0;
    int i, rc, verify = 0;
    char *cmd = GetCommandLineA(), *path = cmd, *mode;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    mode = path;
    while (*mode && *mode != ' ') mode++;
    if (*mode == ' ') { *mode = 0; mode++; }
    while (*mode == ' ') mode++;
    if (!*path || !*mode) {
        out_s("usage: cm-query-flush-test <hivecopy> create|verify\n");
        return 2;
    }
    if (mode[0] == 'v') verify = 1;
    for (i = 0; i < 5000; i++)
        big_data[i] = big_expect[i] = (unsigned char)(i * 31 + 7);
    rc = open_hive(path);
    if (rc) return rc;

    if (verify) {
        /* fresh process, flushed file reopened from disk */
        st = parse_key(L"Select\\RtQueryXYZ", KernelMode, NULL,
                       &parent);
        check("reopen Select\\RtQueryXYZ after flush+exit", st, 0);
        if (st != 0) return 1;
        st = parse_key(L"Select\\RtQueryXYZ\\RtChildA", KernelMode,
                       NULL, &child_a);
        check("reopen RtChildA", st, 0);
        st = parse_key(L"Select\\RtQueryXYZ\\RtLongerChildName",
                       KernelMode, NULL, &child_b);
        check("reopen RtLongerChildName", st, 0);
        /* 4 values incl RtAfterFlush; longest name 12 chars */
        check_full(parent, 4, 24);
        check_values(parent, 1);
        st = query_key(parent, KeyBasicInformation,
                       sizeof query_buf, &result, KernelMode);
        check("verify CmQueryKey Basic", st, 0);
        if (st == 0) {
            PKEY_BASIC_INFORMATION info =
                (PKEY_BASIC_INFORMATION)query_buf;
            out_s("  basic name=");
            out_name(info->Name, info->NameLength); out_s("\n");
            check_true("verify basic name RtQueryXYZ",
                       name_eq(info->Name, info->NameLength,
                               "RtQueryXYZ"));
        }
        if (child_a) rt_cm_close_key_body(child_a);
        if (child_b) rt_cm_close_key_body(child_b);
        if (parent) rt_cm_close_key_body(parent);
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm query/flush verify (flushed hive reopened "
              "from disk, key/children/values exact)\n");
        return 0;
    }

    /* create phase setup through proven create/set-value lane */
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtQueryXYZ", KernelMode, &ctx, &parent);
    check("create Select\\RtQueryXYZ", st, 0);
    if (st != 0) return 1;
    check_true("create disposition REG_CREATED_NEW_KEY(1)",
               ctx.Disposition == REG_CREATED_NEW_KEY);
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtQueryXYZ\\RtChildA", KernelMode, &ctx,
                   &child_a);
    check("create RtChildA", st, 0);
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtQueryXYZ\\RtLongerChildName",
                   KernelMode, &ctx, &child_b);
    check("create RtLongerChildName", st, 0);
    st = set_value(parent, L"RtDword", 4, &dword_val, 4, KernelMode);
    check("set RtDword", st, 0);
    st = set_value(parent, L"RtString", 1, sz_val, sizeof sz_val,
                   KernelMode);
    check("set RtString", st, 0);
    st = set_value(parent, L"RtBig", 3, big_data, 5000, KernelMode);
    check("set RtBig 5000", st, 0);
    check_values(parent, 0);

    /* KeyBasicInformation: name + last-write */
    st = query_key(parent, KeyBasicInformation, sizeof query_buf,
                   &result, KernelMode);
    check("CmQueryKey KeyBasicInformation", st, 0);
    if (st == 0) {
        PKEY_BASIC_INFORMATION info =
            (PKEY_BASIC_INFORMATION)query_buf;
        out_s("  basic name=");
        out_name(info->Name, info->NameLength);
        out_s(" namelen="); out_dec(info->NameLength);
        out_s(" lastwrite="); out_hex(info->LastWriteTime.QuadPart, 16);
        out_s(" resultlen="); out_dec(result); out_s("\n");
        check_true("basic name RtQueryXYZ",
                   name_eq(info->Name, info->NameLength, "RtQueryXYZ"));
        check_ulong("basic resultlen", result,
                    FIELD_OFFSET(KEY_BASIC_INFORMATION, Name) + 20);
        check_true("basic TitleIndex 0", info->TitleIndex == 0);
        check_true("basic LastWriteTime nonzero",
                   info->LastWriteTime.QuadPart != 0);
    }
    /* KeyNodeInformation */
    st = query_key(parent, KeyNodeInformation, sizeof query_buf,
                   &result, KernelMode);
    check("CmQueryKey KeyNodeInformation", st, 0);
    if (st == 0) {
        PKEY_NODE_INFORMATION info =
            (PKEY_NODE_INFORMATION)query_buf;
        out_s("  node name=");
        out_name(info->Name, info->NameLength);
        out_s(" classlen="); out_dec(info->ClassLength);
        out_s(" resultlen="); out_dec(result); out_s("\n");
        check_true("node name RtQueryXYZ",
                   name_eq(info->Name, info->NameLength, "RtQueryXYZ"));
        check_ulong("node ClassLength", info->ClassLength, 0);
        check_true("node ClassOffset -1 (no class)",
                   info->ClassOffset == (ULONG)-1);
        check_ulong("node resultlen", result,
                    FIELD_OFFSET(KEY_NODE_INFORMATION, Name) + 20);
    }
    /* KeyFullInformation: counts + max lengths (3 values,
     * longest value name RtString = 8 chars = 16 bytes) */
    check_full(parent, 3, 16);
    /* KeyNameInformation: full path via CmpConstructName shim */
    st = query_key(parent, KeyNameInformation, sizeof query_buf,
                   &result, KernelMode);
    check("CmQueryKey KeyNameInformation", st, 0);
    if (st == 0) {
        PKEY_NAME_INFORMATION info =
            (PKEY_NAME_INFORMATION)query_buf;
        out_s("  nameinfo=");
        out_name(info->Name, info->NameLength);
        out_s(" namelen="); out_dec(info->NameLength);
        out_s(" resultlen="); out_dec(result); out_s("\n");
        check_true("nameinfo full path exact (NameBlock uppercase)",
                   name_eq(info->Name, info->NameLength,
                           "\\SYSTEM\\SELECT\\RTQUERYXYZ"));
        check_ulong("nameinfo resultlen", result,
                    FIELD_OFFSET(KEY_NAME_INFORMATION, Name) +
                        info->NameLength);
    }
    /* KeyCachedInformation: KCB cache view */
    st = query_key(parent, KeyCachedInformation, sizeof query_buf,
                   &result, KernelMode);
    check("CmQueryKey KeyCachedInformation", st, 0);
    if (st == 0) {
        PKEY_CACHED_INFORMATION info =
            (PKEY_CACHED_INFORMATION)query_buf;
        out_s("  cached subkeys="); out_dec(info->SubKeys);
        out_s(" values="); out_dec(info->Values);
        out_s(" maxnamelen="); out_dec(info->MaxNameLen);
        out_s(" maxvaluenamelen="); out_dec(info->MaxValueNameLen);
        out_s(" maxvaluedatalen="); out_dec(info->MaxValueDataLen);
        out_s(" namelen="); out_dec(info->NameLength);
        out_s(" resultlen="); out_dec(result); out_s("\n");
        check_ulong("cached SubKeys", info->SubKeys, 2);
        check_ulong("cached Values", info->Values, 3);
        check_ulong("cached MaxValueNameLen",
                    info->MaxValueNameLen, 16);
        check_ulong("cached MaxValueDataLen",
                    info->MaxValueDataLen, 5000);
        check_ulong("cached NameLength", info->NameLength, 20);
        check_ulong("cached resultlen", result,
                    sizeof(KEY_CACHED_INFORMATION));
    }
    /* KeyFlagsInformation */
    st = query_key(parent, KeyFlagsInformation, sizeof query_buf,
                   &result, KernelMode);
    check("CmQueryKey KeyFlagsInformation", st, 0);
    if (st == 0) {
        PKEY_FLAGS_INFORMATION info =
            (PKEY_FLAGS_INFORMATION)query_buf;
        check_ulong("flags UserFlags", info->UserFlags, 0);
        check_ulong("flags resultlen", result,
                    sizeof(KEY_FLAGS_INFORMATION));
    }
    /* child basic name exact */
    st = query_key(child_b, KeyBasicInformation, sizeof query_buf,
                   &result, KernelMode);
    check("CmQueryKey child Basic", st, 0);
    if (st == 0) {
        PKEY_BASIC_INFORMATION info =
            (PKEY_BASIC_INFORMATION)query_buf;
        check_true("child basic name RtLongerChildName",
                   name_eq(info->Name, info->NameLength,
                           "RtLongerChildName"));
    }

    /* exact negatives */
    result = 0xDEAD;
    st = query_key(parent, (KEY_INFORMATION_CLASS)99,
                   sizeof query_buf, &result, KernelMode);
    check("query bad class 99", st, STATUS_INVALID_PARAMETER);
    st = query_key(parent, MaxKeyInfoClass, sizeof query_buf,
                   &result, KernelMode);
    check("query MaxKeyInfoClass", st, STATUS_INVALID_PARAMETER);
    st = query_key(parent, KeyBasicInformation, 8, &result,
                   KernelMode);
    check("query Basic tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    check_ulong("basic tiny resultlen required", result,
                FIELD_OFFSET(KEY_BASIC_INFORMATION, Name) + 20);
    st = query_key(parent, KeyBasicInformation,
                   FIELD_OFFSET(KEY_BASIC_INFORMATION, Name) + 10,
                   &result, KernelMode);
    check("query Basic short name space", st, STATUS_BUFFER_OVERFLOW);
    check_ulong("basic overflow resultlen required", result,
                FIELD_OFFSET(KEY_BASIC_INFORMATION, Name) + 20);
    {
        PKEY_BASIC_INFORMATION info =
            (PKEY_BASIC_INFORMATION)query_buf;
        check_true("basic overflow NameLength still full 20",
                   info->NameLength == 20);
        check_true("basic overflow truncated name RtQue",
                   name_eq(info->Name, 10, "RtQue"));
    }
    st = query_key(parent, KeyFullInformation, 10, &result,
                   KernelMode);
    check("query Full tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    check_ulong("full tiny resultlen required", result,
                FIELD_OFFSET(KEY_FULL_INFORMATION, Class));
    st = query_key(parent, KeyNameInformation, 2, &result,
                   KernelMode);
    check("query Name tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    check_ulong("name tiny resultlen required", result,
                FIELD_OFFSET(KEY_NAME_INFORMATION, Name) + 50);
    st = query_key(parent, KeyNameInformation,
                   FIELD_OFFSET(KEY_NAME_INFORMATION, Name) + 10,
                   &result, KernelMode);
    check("query Name short space", st, STATUS_BUFFER_OVERFLOW);
    check_ulong("name overflow resultlen required", result,
                FIELD_OFFSET(KEY_NAME_INFORMATION, Name) + 50);
    st = query_key(parent, KeyCachedInformation, 10, &result,
                   KernelMode);
    check("query Cached tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    check_ulong("cached tiny resultlen required", result,
                sizeof(KEY_CACHED_INFORMATION));
    st = query_key(parent, KeyFlagsInformation, 2, &result,
                   KernelMode);
    check("query Flags tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    check_ulong("flags tiny resultlen required", result,
                sizeof(KEY_FLAGS_INFORMATION));
    st = query_key(parent, KeyBasicInformation, sizeof query_buf,
                   &result, UserMode);
    check("query UserMode deny", st, STATUS_ACCESS_DENIED);
    st = flush_key(parent, UserMode);
    check("flush UserMode deny", st, STATUS_ACCESS_DENIED);

    /* deleted key: query/flush fail closed, Name still filled */
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtQueryXYZ\\RtDelXYZ", KernelMode, &ctx,
                   &objx);
    check("create RtDelXYZ leaf", st, 0);
    st = delete_key(objx, KernelMode);
    check("CmDeleteKey RtDelXYZ", st, 0);
    st = query_key(objx, KeyBasicInformation, sizeof query_buf,
                   &result, KernelMode);
    check("query deleted key Basic", st, STATUS_KEY_DELETED);
    st = query_key(objx, KeyNameInformation, sizeof query_buf,
                   &result, KernelMode);
    check("query deleted key Name", st, STATUS_KEY_DELETED);
    {
        PKEY_NAME_INFORMATION info =
            (PKEY_NAME_INFORMATION)query_buf;
        out_s("  deleted nameinfo=");
        out_name(info->Name, info->NameLength); out_s("\n");
        check_true("deleted nameinfo still filled exact",
                   name_eq(info->Name, info->NameLength,
                           "\\SYSTEM\\SELECT\\RTQUERYXYZ\\RTDELXYZ"));
    }
    st = flush_key(objx, KernelMode);
    check("flush deleted key", st, STATUS_KEY_DELETED);
    if (objx) { rt_cm_close_key_body(objx); objx = NULL; }

    /* flush to disk: dirty -> written -> clean */
    out_s("  pre-flush dirty="); out_dec(cmhive.Hive.DirtyCount);
    out_s(" seq1="); out_dec(cmhive.Hive.BaseBlock->Sequence1);
    out_s(" seq2="); out_dec(cmhive.Hive.BaseBlock->Sequence2);
    out_s("\n");
    check_true("pre-flush DirtyCount > 0",
               cmhive.Hive.DirtyCount > 0);
    out_s("  lazyflush calls="); out_dec(rt_lazy_flush_calls);
    out_s(" (timer not armed in membrane; explicit flush writes)\n");
    check_true("CmpLazyFlush called on dirty marking",
               rt_lazy_flush_calls > 0);
    st = flush_key(parent, KernelMode);
    check("CmFlushKey parent", st, 0);
    out_s("  post-flush dirty="); out_dec(cmhive.Hive.DirtyCount);
    out_s(" writecalls="); out_dec(g_write_calls);
    out_s(" writebytes="); out_dec(g_write_bytes);
    out_s(" setsize="); out_dec(g_setsize_calls);
    out_s(" flushcalls="); out_dec(g_flush_calls);
    out_s(" seq1="); out_dec(cmhive.Hive.BaseBlock->Sequence1);
    out_s(" seq2="); out_dec(cmhive.Hive.BaseBlock->Sequence2);
    out_s(" filesize="); out_dec(GetFileSize(g_file, 0)); out_s("\n");
    check_true("post-flush DirtyCount 0",
               cmhive.Hive.DirtyCount == 0);
    check_true("flush really wrote via callback",
               g_write_calls > 0 && g_write_bytes > 0);
    check_true("flush really FlushFileBuffers via callback",
               g_flush_calls > 0);
    st = flush_key(parent, KernelMode);
    check("CmFlushKey clean hive again", st, 0);

    /* second dirty+flush round survives too */
    st = set_value(parent, L"RtAfterFlush", 4, &after_val, 4,
                   KernelMode);
    check("set RtAfterFlush after first flush", st, 0);
    check_true("dirty again after set", cmhive.Hive.DirtyCount > 0);
    st = flush_key(parent, KernelMode);
    check("CmFlushKey second round", st, 0);
    check_true("post second flush DirtyCount 0",
               cmhive.Hive.DirtyCount == 0);
    out_s("  final writecalls="); out_dec(g_write_calls);
    out_s(" writebytes="); out_dec(g_write_bytes);
    out_s(" seq1="); out_dec(cmhive.Hive.BaseBlock->Sequence1);
    out_s(" seq2="); out_dec(cmhive.Hive.BaseBlock->Sequence2);
    out_s(" filesize="); out_dec(GetFileSize(g_file, 0)); out_s("\n");

    if (child_a) rt_cm_close_key_body(child_a);
    if (child_b) rt_cm_close_key_body(child_b);
    if (parent) rt_cm_close_key_body(parent);
    out_s("  notify="); out_dec(rt_cm_notify_count());
    out_s(" root refcount="); out_dec(root_kcb->RefCount); out_s("\n");
    check_true("root refcount back to 1", root_kcb->RefCount == 1);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm query/flush create (real CmQueryKey all "
          "classes + CmFlushKey/HvSyncHive to disk)\n");
    return 0;
}
