/* Own glue: WRK cm value set/query closure proof. Links real
 * cmapi.o (CmSetValueKey/CmQueryValueKey) + cmsubs2.o
 * (CmpQueryKeyValueData) + cmvalue.o storage on the proven
 * query/flush closure. Unlike the create lane's rt_cm_set_value
 * own glue over cmvalue primitives, every set/query here goes
 * through the real Cm* entry points (own UserMode-deny
 * wrappers in cm-value-shims.c, plus own WIN64-branch
 * CmpFindValueByNameFromCache; cmtree.c does not compile).
 * Two process phases on a COPY of the SYSTEM hive (build
 * script copies it; original never written):
 *  create: create Select\RtValueXYZ, set inline DWORD,
 *    external SZ, default/unnamed, big-data 40000 (>0x3fd8),
 *    zero-size, odd type 0x1234 (Cm layer defines no type
 *    validation; Nt-layer caps not linked); query Basic/
 *    Full/Partial/FullAlign64/PartialAlign64 exact name/
 *    type/data/lengths/offsets; case-insensitive name match;
 *    overwrites inline<->external and big->small->big exact;
 *    same-value re-set; delete-then-query missing; exact
 *    negatives (missing 0xc0000034, bad class 0xc000000d,
 *    too-small 0xc0000023, overflow 0x80000005 with required
 *    length, UserMode 0xc0000022, deleted 0xc000017c); then
 *    CmFlushKey to disk (dirty -> 0, writes counted).
 *  verify: fresh process reopens the flushed hive file,
 *    re-queries every surviving value exact via
 *    CmQueryValueKey.
 * No log file in this membrane (FileTypes=0): primary-file
 * sync only, .LOG crash recovery not proven. Donor local/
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
NTSTATUS rt_cm_set_value_key(void*, PUNICODE_STRING, ULONG, void*,
                             ULONG, KPROCESSOR_MODE);
NTSTATUS rt_cm_query_value_key(void*, PUNICODE_STRING,
                               KEY_VALUE_INFORMATION_CLASS, void*,
                               ULONG, ULONG*, KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_value_key(void*, PUNICODE_STRING,
                                KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_key(void*, KPROCESSOR_MODE);
NTSTATUS rt_cm_flush_key(void*, KPROCESSOR_MODE);
extern unsigned long rt_lazy_flush_calls;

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
static PCM_KEY_CONTROL_BLOCK root_kcb;
static int failures, checks;
static void check(const char *what, NTSTATUS got, NTSTATUS want) {
    checks++;
    out_s(what); out_s(" status=0x"); out_hex((ULONG)got, 8);
    out_s(" want=0x"); out_hex((ULONG)want, 8);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}
static void check_true(const char *what, int cond) {
    checks++;
    out_s(what); out_s(cond ? " ok\n" : " MISMATCH\n");
    if (!cond) failures++;
}
static void check_ulong(const char *what, ULONG got, ULONG want) {
    checks++;
    out_s(what); out_s("="); out_dec(got);
    out_s(" want="); out_dec(want);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}

/* Real cmparse2.o inlines KeEnterCriticalRegion (KTHREAD at
 * gs:0x188); install a zeroed fake KTHREAD around Cm* calls
 * and restore after, same membrane shape as prior lanes. */
static unsigned char fake_thread[1024];
static unsigned long long gs188_read(void) {
    unsigned long long v;
    __asm__ volatile("movq %%gs:0x188, %0" : "=r"(v));
    return v;
}
static void gs188_write(unsigned long long v) {
    __asm__ volatile("movq %0, %%gs:0x188" :: "r"(v) : "memory");
}
#define GS_WRAP(expr) (__extension__ ({ \
    unsigned long long saved_ = gs188_read(); \
    NTSTATUS st_; \
    gs188_write((unsigned long long)fake_thread); \
    st_ = (expr); \
    gs188_write(saved_); \
    st_; }))

static NTSTATUS parse_key(const WCHAR *path, KPROCESSOR_MODE mode,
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
    return GS_WRAP(CmpParseKey(&root_body, CmpKeyObjectType,
                               &access, mode, 0, &complete,
                               &remaining, ctx, NULL, object));
}
static void make_ctx(CM_PARSE_CONTEXT *ctx) {
    memset(ctx, 0, sizeof *ctx);
    ctx->CreateOperation = TRUE;
}
static void make_us(UNICODE_STRING *us, const WCHAR *name) {
    int n = 0;
    while (name[n]) n++;
    us->Buffer = (WCHAR *)name;
    us->Length = us->MaximumLength = (USHORT)(n * 2);
}
static NTSTATUS set_value(PVOID body, const WCHAR *name, ULONG type,
                          void *data, ULONG size,
                          KPROCESSOR_MODE mode) {
    UNICODE_STRING us;
    make_us(&us, name);
    return GS_WRAP(rt_cm_set_value_key(body, &us, type, data,
                                       size, mode));
}
static unsigned char query_buf[70000];
static NTSTATUS query_value(PVOID body, const WCHAR *name,
                            KEY_VALUE_INFORMATION_CLASS class_,
                            ULONG length, PULONG result,
                            KPROCESSOR_MODE mode) {
    UNICODE_STRING us;
    make_us(&us, name);
    memset(query_buf, 0xA5, sizeof query_buf);
    return GS_WRAP(rt_cm_query_value_key(body, &us, class_,
                                         query_buf, length,
                                         result, mode));
}
static NTSTATUS delete_value(PVOID body, const WCHAR *name,
                             KPROCESSOR_MODE mode) {
    UNICODE_STRING us;
    make_us(&us, name);
    return GS_WRAP(rt_cm_delete_value_key(body, &us, mode));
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
/* Query Partial and verify type/data/resultlen exact. */
static void check_partial(PVOID body, const WCHAR *name,
                          const char *label, ULONG want_type,
                          const void *want, ULONG want_size) {
    ULONG result = 0;
    NTSTATUS st = query_value(body, name,
                              KeyValuePartialInformation,
                              sizeof query_buf, &result,
                              KernelMode);
    PKEY_VALUE_PARTIAL_INFORMATION info =
        (PKEY_VALUE_PARTIAL_INFORMATION)query_buf;
    check(label, st, 0);
    if (st != 0) return;
    check_ulong("  partial Type", info->Type, want_type);
    check_ulong("  partial DataLength", info->DataLength,
                want_size);
    check_ulong("  partial resultlen", result, 12 + want_size);
    check_true("  partial TitleIndex 0", info->TitleIndex == 0);
    check_true("  partial data exact",
               want_size == 0 ||
               memcmp(info->Data, want, want_size) == 0);
}

static int open_hive(const char *path) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root_node;
    g_file = CreateFileA(path, 0xC0000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&cmhive, 0, sizeof cmhive);
    rt_cm_init_cmhive(&cmhive);
    name.Buffer = wname; name.Length = 12; name.MaximumLength = 14;
    /* HiveFlags=0 non-volatile so HvSyncHive really writes;
     * FileTypes=0 no log file, primary sync only. */
    st = HvInitializeHive(&cmhive.Hive, HINIT_FILE, 0, 0, NULL,
                          my_alloc, my_free, my_setsize, my_write,
                          my_read, my_flush, 1, &name);
    check("HvInitializeHive non-volatile", st, 0);
    if (st != 0) return 1;
    cmhive.FileHandles[HFILE_TYPE_PRIMARY] = g_file;
    out_s("  hive version="); out_dec(cmhive.Hive.Version);
    out_s(" length="); out_dec(cmhive.Hive.BaseBlock->Length);
    out_s(" filesize="); out_dec(GetFileSize(g_file, 0));
    out_s(" dirty="); out_dec(cmhive.Hive.DirtyCount); out_s("\n");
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
static ULONG dword_val2 = 0x0BADF00D;
static WCHAR sz_val[] = L"RustyTreeUEV";
static WCHAR default_val[] = L"RtDefault";
static unsigned char big1[40000], big2[20000];

static void check_final_values(PVOID parent) {
    check_partial(parent, L"RtDword", "query RtDword Partial",
                  4, &dword_val, 4);
    check_partial(parent, L"RtString", "query RtString Partial",
                  1, sz_val, sizeof sz_val);
    check_partial(parent, L"", "query default Partial",
                  1, default_val, sizeof default_val);
    check_partial(parent, L"RtBig", "query RtBig Partial",
                  3, big2, 20000);
    check_partial(parent, L"RtEmpty", "query RtEmpty Partial",
                  3, NULL, 0);
}

int main(void) {
    NTSTATUS st;
    PVOID parent = NULL, objx = NULL;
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
        out_s("usage: cm-value-test <hivecopy> create|verify\n");
        return 2;
    }
    if (mode[0] == 'v') verify = 1;
    for (i = 0; i < 40000; i++)
        big1[i] = (unsigned char)(i * 31 + 7);
    for (i = 0; i < 20000; i++)
        big2[i] = (unsigned char)(i * 17 + 3);
    rc = open_hive(path);
    if (rc) return rc;

    if (verify) {
        st = parse_key(L"Select\\RtValueXYZ", KernelMode, NULL,
                       &parent);
        check("reopen Select\\RtValueXYZ after flush+exit", st, 0);
        if (st != 0) return 1;
        check_final_values(parent);
        result = 0;
        st = query_value(parent, L"RtOddType",
                         KeyValuePartialInformation,
                         sizeof query_buf, &result, KernelMode);
        check("verify deleted RtOddType still missing", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (parent) rt_cm_close_key_body(parent);
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm value set/query verify (flushed hive "
              "reopened, values exact via CmQueryValueKey)\n");
        return 0;
    }

    make_ctx(&ctx);
    st = parse_key(L"Select\\RtValueXYZ", KernelMode, &ctx,
                   &parent);
    check("create Select\\RtValueXYZ", st, 0);
    if (st != 0) return 1;
    check_true("create disposition REG_CREATED_NEW_KEY(1)",
               ctx.Disposition == REG_CREATED_NEW_KEY);

    /* missing value on empty key */
    result = 0xDEAD;
    st = query_value(parent, L"RtNope",
                     KeyValuePartialInformation,
                     sizeof query_buf, &result, KernelMode);
    check("query missing RtNope", st,
          STATUS_OBJECT_NAME_NOT_FOUND);

    /* sets through real CmSetValueKey */
    st = set_value(parent, L"RtDword", 4, &dword_val, 4,
                   KernelMode);
    check("CmSetValueKey RtDword inline", st, 0);
    st = set_value(parent, L"RtString", 1, sz_val, sizeof sz_val,
                   KernelMode);
    check("CmSetValueKey RtString external", st, 0);
    st = set_value(parent, L"", 1, default_val,
                   sizeof default_val, KernelMode);
    check("CmSetValueKey default unnamed", st, 0);
    st = set_value(parent, L"RtBig", 3, big1, 40000, KernelMode);
    check("CmSetValueKey RtBig 40000 big-data", st, 0);
    st = set_value(parent, L"RtEmpty", 3, NULL, 0, KernelMode);
    check("CmSetValueKey RtEmpty zero-size", st, 0);
    st = set_value(parent, L"RtOddType", 0x1234, &dword_val2, 4,
                   KernelMode);
    check("CmSetValueKey RtOddType type 0x1234", st, 0);

    /* all five classes exact on RtString (name 16 bytes,
     * data 26 bytes): Basic req 12+16=28; Full base 20+16=36
     * data offset align64 40 req 66; Partial req 12+26=38;
     * FullAlign64 same as Full on WIN64; PartialAlign64
     * req 8+26=34. */
    st = query_value(parent, L"RtString",
                     KeyValueBasicInformation, sizeof query_buf,
                     &result, KernelMode);
    check("CmQueryValueKey RtString Basic", st, 0);
    if (st == 0) {
        PKEY_VALUE_BASIC_INFORMATION info =
            (PKEY_VALUE_BASIC_INFORMATION)query_buf;
        check_ulong("basic Type", info->Type, 1);
        check_ulong("basic NameLength", info->NameLength, 16);
        check_true("basic name RtString",
                   name_eq(info->Name, info->NameLength,
                           "RtString"));
        check_true("basic TitleIndex 0", info->TitleIndex == 0);
        check_ulong("basic resultlen", result, 28);
    }
    st = query_value(parent, L"RtString",
                     KeyValueFullInformation, sizeof query_buf,
                     &result, KernelMode);
    check("CmQueryValueKey RtString Full", st, 0);
    if (st == 0) {
        PKEY_VALUE_FULL_INFORMATION info =
            (PKEY_VALUE_FULL_INFORMATION)query_buf;
        check_ulong("full Type", info->Type, 1);
        check_ulong("full DataLength", info->DataLength,
                    sizeof sz_val);
        check_ulong("full NameLength", info->NameLength, 16);
        check_true("full name RtString",
                   name_eq(info->Name, info->NameLength,
                           "RtString"));
        check_ulong("full DataOffset align64", info->DataOffset,
                    40);
        check_true("full data exact",
                   memcmp(query_buf + info->DataOffset, sz_val,
                          sizeof sz_val) == 0);
        check_ulong("full resultlen", result, 66);
    }
    check_partial(parent, L"RtString",
                  "CmQueryValueKey RtString Partial",
                  1, sz_val, sizeof sz_val);
    st = query_value(parent, L"RtString",
                     KeyValueFullInformationAlign64,
                     sizeof query_buf, &result, KernelMode);
    check("CmQueryValueKey RtString FullAlign64", st, 0);
    if (st == 0) {
        PKEY_VALUE_FULL_INFORMATION info =
            (PKEY_VALUE_FULL_INFORMATION)query_buf;
        check_ulong("full64 DataOffset", info->DataOffset, 40);
        check_true("full64 data exact",
                   memcmp(query_buf + info->DataOffset, sz_val,
                          sizeof sz_val) == 0);
        check_ulong("full64 resultlen", result, 66);
    }
    st = query_value(parent, L"RtString",
                     KeyValuePartialInformationAlign64,
                     sizeof query_buf, &result, KernelMode);
    check("CmQueryValueKey RtString PartialAlign64", st, 0);
    if (st == 0) {
        PKEY_VALUE_PARTIAL_INFORMATION_ALIGN64 info =
            (PKEY_VALUE_PARTIAL_INFORMATION_ALIGN64)query_buf;
        check_ulong("partial64 Type", info->Type, 1);
        check_ulong("partial64 DataLength", info->DataLength,
                    sizeof sz_val);
        check_true("partial64 data exact",
                   memcmp(info->Data, sz_val, sizeof sz_val) == 0);
        check_ulong("partial64 resultlen", result, 34);
    }

    /* other values exact + case-insensitive match */
    check_partial(parent, L"RtDword", "query RtDword Partial",
                  4, &dword_val, 4);
    check_partial(parent, L"rtdword",
                  "query rtdword lowercase Partial",
                  4, &dword_val, 4);
    st = query_value(parent, L"RTDWORD",
                     KeyValueBasicInformation, sizeof query_buf,
                     &result, KernelMode);
    check("query RTDWORD Basic", st, 0);
    if (st == 0) {
        PKEY_VALUE_BASIC_INFORMATION info =
            (PKEY_VALUE_BASIC_INFORMATION)query_buf;
        check_true("basic stored name case RtDword",
                   name_eq(info->Name, info->NameLength,
                           "RtDword"));
    }
    check_partial(parent, L"", "query default Partial",
                  1, default_val, sizeof default_val);
    st = query_value(parent, L"", KeyValueBasicInformation,
                     sizeof query_buf, &result, KernelMode);
    check("query default Basic", st, 0);
    if (st == 0) {
        PKEY_VALUE_BASIC_INFORMATION info =
            (PKEY_VALUE_BASIC_INFORMATION)query_buf;
        check_ulong("default basic NameLength",
                    info->NameLength, 0);
        check_ulong("default basic resultlen", result, 12);
    }
    check_partial(parent, L"RtBig", "query RtBig 40000 Partial",
                  3, big1, 40000);
    check_partial(parent, L"RtEmpty", "query RtEmpty Partial",
                  3, NULL, 0);
    check_partial(parent, L"RtOddType", "query RtOddType Partial",
                  0x1234, &dword_val2, 4);

    /* overwrites: inline->external->inline, external->inline
     * ->external, big->small->big, same-value re-set */
    st = set_value(parent, L"RtDword", 1, sz_val, sizeof sz_val,
                   KernelMode);
    check("overwrite RtDword inline->external SZ", st, 0);
    check_partial(parent, L"RtDword", "query RtDword as SZ",
                  1, sz_val, sizeof sz_val);
    st = set_value(parent, L"RtDword", 4, &dword_val, 4,
                   KernelMode);
    check("overwrite RtDword external->inline DWORD", st, 0);
    check_partial(parent, L"RtDword", "query RtDword restored",
                  4, &dword_val, 4);
    st = set_value(parent, L"RtDword", 4, &dword_val, 4,
                   KernelMode);
    check("re-set RtDword identical value", st, 0);
    {
        unsigned short tiny = 0x5752;
        st = set_value(parent, L"RtString", 3, &tiny, 2,
                       KernelMode);
        check("overwrite RtString external->inline 2B", st, 0);
        check_partial(parent, L"RtString",
                      "query RtString inline 2B", 3, &tiny, 2);
    }
    st = set_value(parent, L"RtString", 1, sz_val, sizeof sz_val,
                   KernelMode);
    check("overwrite RtString inline->external SZ", st, 0);
    st = set_value(parent, L"RtBig", 4, &dword_val2, 4,
                   KernelMode);
    check("overwrite RtBig big->small DWORD", st, 0);
    check_partial(parent, L"RtBig", "query RtBig small",
                  4, &dword_val2, 4);
    st = set_value(parent, L"RtBig", 3, big2, 20000, KernelMode);
    check("overwrite RtBig small->big 20000", st, 0);
    check_partial(parent, L"RtBig", "query RtBig 20000",
                  3, big2, 20000);

    /* delete-then-query missing */
    st = delete_value(parent, L"RtOddType", KernelMode);
    check("CmDeleteValueKey RtOddType", st, 0);
    st = query_value(parent, L"RtOddType",
                     KeyValuePartialInformation,
                     sizeof query_buf, &result, KernelMode);
    check("query deleted RtOddType", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    st = delete_value(parent, L"RtOddType", KernelMode);
    check("delete missing RtOddType again", st,
          STATUS_OBJECT_NAME_NOT_FOUND);

    /* exact negatives */
    st = query_value(parent, L"RtString",
                     (KEY_VALUE_INFORMATION_CLASS)99,
                     sizeof query_buf, &result, KernelMode);
    check("query bad class 99", st, STATUS_INVALID_PARAMETER);
    st = query_value(parent, L"RtString", MaxKeyValueInfoClass,
                     sizeof query_buf, &result, KernelMode);
    check("query MaxKeyValueInfoClass", st,
          STATUS_INVALID_PARAMETER);
    st = query_value(parent, L"RtString",
                     KeyValueBasicInformation, 8, &result,
                     KernelMode);
    check("query Basic tiny buffer", st,
          STATUS_BUFFER_TOO_SMALL);
    check_ulong("basic tiny resultlen required", result, 28);
    st = query_value(parent, L"RtString",
                     KeyValueBasicInformation, 12 + 10, &result,
                     KernelMode);
    check("query Basic short name space", st,
          STATUS_BUFFER_OVERFLOW);
    check_ulong("basic overflow resultlen required", result, 28);
    {
        PKEY_VALUE_BASIC_INFORMATION info =
            (PKEY_VALUE_BASIC_INFORMATION)query_buf;
        check_true("basic overflow NameLength still full 16",
                   info->NameLength == 16);
        check_true("basic overflow truncated name RtStr",
                   name_eq(info->Name, 10, "RtStr"));
    }
    st = query_value(parent, L"RtString",
                     KeyValueFullInformation, 10, &result,
                     KernelMode);
    check("query Full tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    check_ulong("full tiny resultlen required", result, 66);
    st = query_value(parent, L"RtString",
                     KeyValuePartialInformation, 8, &result,
                     KernelMode);
    check("query Partial tiny buffer", st,
          STATUS_BUFFER_TOO_SMALL);
    check_ulong("partial tiny resultlen required", result, 38);
    st = query_value(parent, L"RtString",
                     KeyValuePartialInformation, 12 + 10,
                     &result, KernelMode);
    check("query Partial short data space", st,
          STATUS_BUFFER_OVERFLOW);
    check_ulong("partial overflow resultlen required", result,
                38);
    {
        PKEY_VALUE_PARTIAL_INFORMATION info =
            (PKEY_VALUE_PARTIAL_INFORMATION)query_buf;
        check_true("partial overflow DataLength still full 26",
                   info->DataLength == sizeof sz_val);
        check_true("partial overflow truncated data exact",
                   memcmp(info->Data, sz_val, 10) == 0);
    }
    st = query_value(parent, L"RtString",
                     KeyValuePartialInformationAlign64, 4,
                     &result, KernelMode);
    check("query PartialAlign64 tiny buffer", st,
          STATUS_BUFFER_TOO_SMALL);
    check_ulong("partial64 tiny resultlen required", result, 34);
    st = set_value(parent, L"RtUser", 4, &dword_val, 4, UserMode);
    check("set UserMode deny", st, STATUS_ACCESS_DENIED);
    st = query_value(parent, L"RtDword",
                     KeyValuePartialInformation,
                     sizeof query_buf, &result, UserMode);
    check("query UserMode deny", st, STATUS_ACCESS_DENIED);
    st = query_value(parent, L"RtUser",
                     KeyValuePartialInformation,
                     sizeof query_buf, &result, KernelMode);
    check("UserMode set created nothing", st,
          STATUS_OBJECT_NAME_NOT_FOUND);

    /* deleted key: set/query fail closed */
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtValueXYZ\\RtDelXYZ", KernelMode,
                   &ctx, &objx);
    check("create RtDelXYZ leaf", st, 0);
    st = set_value(objx, L"RtLeaf", 4, &dword_val, 4, KernelMode);
    check("set RtLeaf on leaf", st, 0);
    st = GS_WRAP(rt_cm_delete_key(objx, KernelMode));
    check("CmDeleteKey RtDelXYZ", st, 0);
    st = set_value(objx, L"RtLeaf", 4, &dword_val2, 4,
                   KernelMode);
    check("set on deleted key", st, STATUS_KEY_DELETED);
    st = query_value(objx, L"RtLeaf", KeyValuePartialInformation,
                     sizeof query_buf, &result, KernelMode);
    check("query on deleted key", st, STATUS_KEY_DELETED);
    if (objx) { rt_cm_close_key_body(objx); objx = NULL; }

    /* flush to disk: dirty -> written -> clean */
    out_s("  pre-flush dirty="); out_dec(cmhive.Hive.DirtyCount);
    out_s(" lazyflush="); out_dec(rt_lazy_flush_calls); out_s("\n");
    check_true("pre-flush DirtyCount > 0",
               cmhive.Hive.DirtyCount > 0);
    st = GS_WRAP(rt_cm_flush_key(parent, KernelMode));
    check("CmFlushKey parent", st, 0);
    out_s("  post-flush dirty="); out_dec(cmhive.Hive.DirtyCount);
    out_s(" writecalls="); out_dec(g_write_calls);
    out_s(" writebytes="); out_dec(g_write_bytes);
    out_s(" setsize="); out_dec(g_setsize_calls);
    out_s(" flushcalls="); out_dec(g_flush_calls);
    out_s(" filesize="); out_dec(GetFileSize(g_file, 0));
    out_s("\n");
    check_true("post-flush DirtyCount 0",
               cmhive.Hive.DirtyCount == 0);
    check_true("flush really wrote via callback",
               g_write_calls > 0 && g_write_bytes > 0);
    check_true("flush really FlushFileBuffers via callback",
               g_flush_calls > 0);

    if (parent) rt_cm_close_key_body(parent);
    out_s("  notify="); out_dec(rt_cm_notify_count());
    out_s(" root refcount="); out_dec(root_kcb->RefCount);
    out_s("\n");
    check_true("root refcount back to 1", root_kcb->RefCount == 1);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm value set/query create (real CmSetValueKey/"
          "CmQueryValueKey all classes + CmFlushKey to disk)\n");
    return 0;
}
