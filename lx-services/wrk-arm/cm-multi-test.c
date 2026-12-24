/* Own glue: WRK cm query-multiple-value closure proof.
 * Real CmQueryMultipleValueKey (cmapi.o, already linked
 * by the value lanes, never exercised) via own
 * NtQueryMultipleValueKey-shaped wrapper in
 * cm-multi-shims.c. Relevance, plain words: registry
 * truth is core to one root/session/shell/profile --
 * UE-V profile hive reads need exact multi-value query
 * semantics answered by the NK/WRK arm, not faked, so
 * Windows apps see one coherent registry on Linux.
 * Proven exact (container Wine, SYSTEM hive copy only):
 * mixed types/sizes incl. default value, zero-length,
 * unaligned lengths with ULONG-aligned DataOffsets,
 * duplicate and case-insensitive names, 20000 B
 * big-data value checksum; exact-fit success;
 * buffer-too-small STATUS_BUFFER_OVERFLOW with exact
 * used/required lengths and unfilled entries untouched;
 * NULL buffer + zero length overflow sizing; missing
 * value STATUS_OBJECT_NAME_NOT_FOUND with lengths
 * untouched and earlier entries filled; zero entries;
 * deleted key STATUS_KEY_DELETED; wrapper negatives
 * (UserMode, NULL body/entries/length/name, oversized
 * entry count). Two phases: create (set values, query,
 * flush) and verify (fresh process, reopen, re-query
 * exact). Donor local/read-only, never committed.
 * Membrane only: container Wine proof is not PC proof,
 * not NK guest proof, driver not ready, RustyTree not
 * fully built. */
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
BOOLEAN rt_cm_security_init(void*);
void rt_cm_init_cmhive(void*);
long rt_cm_registry_lock_depth(void);
void rt_cm_close_key_body(void*);
NTSTATUS rt_cm_set_value_key(void*, PUNICODE_STRING, ULONG, void*,
                             ULONG, KPROCESSOR_MODE);
NTSTATUS rt_cm_query_value_key(void*, PUNICODE_STRING,
                               KEY_VALUE_INFORMATION_CLASS, void*,
                               ULONG, ULONG*, KPROCESSOR_MODE);
NTSTATUS rt_cm_flush_key(void*, KPROCESSOR_MODE);
NTSTATUS rt_cm_notify_change_key(PVOID, ULONG, BOOLEAN, BOOLEAN,
                                 void *, KPROCESSOR_MODE);
NTSTATUS rt_cm_close_key_body_notify(PVOID);
void rt_cm_notify_init_thread(void *);
void *CreateEventA(void *, int, int, const char *);
unsigned long WaitForSingleObject(void *, unsigned long);
VOID CmpInitCallback(VOID);
void rt_cm_load_init(PVOID, PCMHIVE);
ULONG rt_cm_load_hive_list_count(void);
ULONG rt_cm_load_hive_file_count(void);
ULONG rt_cm_load_quota_calls(void);
ULONG rt_cm_load_hive_open_calls(void);
NTSTATUS rt_cm_load_key(PUNICODE_STRING, PUNICODE_STRING, ULONG,
                        KPROCESSOR_MODE);
NTSTATUS rt_cm_unload_key(PUNICODE_STRING, ULONG, KPROCESSOR_MODE);
NTSTATUS rt_cm_save_merged_keys(void*, void*, void*,
                                KPROCESSOR_MODE);
NTSTATUS rt_cm_save_key_ex(void*, void*, ULONG, KPROCESSOR_MODE);
NTSTATUS rt_cm_restore_key(void*, void*, ULONG, KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_key(void*, KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_value_key(void*, PUNICODE_STRING, KPROCESSOR_MODE);
ULONG rt_cm_savres_init_hive_calls(void);
NTSTATUS rt_cm_query_multiple_value_key(void*, void*, ULONG,
                                        void*, ULONG*, ULONG*,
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
static unsigned long g_write_calls;
static BOOLEAN my_setsize(PHHIVE h, ULONG type, ULONG size, ULONG old) {
    (void)h; (void)old;
    if (type != HFILE_TYPE_PRIMARY) return FALSE;
    if (SetFilePointer(g_file, (long)size, 0, 0) == 0xFFFFFFFF)
        return FALSE;
    return SetEndOfFile(g_file) ? TRUE : FALSE;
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
    return FlushFileBuffers(g_file) ? TRUE : FALSE;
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

static unsigned char fake_thread[8192];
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
static void make_us(UNICODE_STRING *us, const WCHAR *name) {
    int n = 0;
    while (name[n]) n++;
    us->Buffer = (WCHAR *)name;
    us->Length = us->MaximumLength = (USHORT)(n * 2);
}
static NTSTATUS create_key(const WCHAR *path, PVOID *body) {
    CM_PARSE_CONTEXT ctx;
    memset(&ctx, 0, sizeof ctx);
    ctx.CreateOperation = TRUE;
    return parse_key(path, KernelMode, &ctx, body);
}
static NTSTATUS open_key(const WCHAR *path, PVOID *body) {
    return parse_key(path, KernelMode, NULL, body);
}
static NTSTATUS set_value(PVOID body, const WCHAR *name, ULONG type,
                          void *data, ULONG size) {
    UNICODE_STRING us;
    make_us(&us, name);
    return GS_WRAP(rt_cm_set_value_key(body, &us, type, data,
                                       size, KernelMode));
}
static unsigned char query_buf[70000];
static ULONG query_dword(PVOID body, const WCHAR *name,
                         NTSTATUS *st_out) {
    UNICODE_STRING us;
    ULONG result = 0;
    NTSTATUS st;
    make_us(&us, name);
    memset(query_buf, 0xA5, sizeof query_buf);
    st = GS_WRAP(rt_cm_query_value_key(
        body, &us, KeyValuePartialInformation, query_buf,
        sizeof query_buf, &result, KernelMode));
    *st_out = st;
    if (st != 0) return 0;
    check_ulong("  partial Type",
                ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)->Type, 4);
    check_ulong("  partial DataLength",
                ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                    ->DataLength, 4);
    check_ulong("  partial resultlen", result, 16);
    return *(ULONG *)((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
        ->Data;
}
static NTSTATUS query_partial(PVOID body, const WCHAR *name,
                              ULONG *type_out, ULONG *len_out) {
    UNICODE_STRING us;
    ULONG result = 0;
    NTSTATUS st;
    make_us(&us, name);
    memset(query_buf, 0xA5, sizeof query_buf);
    st = GS_WRAP(rt_cm_query_value_key(
        body, &us, KeyValuePartialInformation, query_buf,
        sizeof query_buf, &result, KernelMode));
    if (st == 0) {
        *type_out = ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)->Type;
        *len_out = ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                       ->DataLength;
    }
    return st;
}
static NTSTATUS load_key(const WCHAR *target, const WCHAR *source,
                         ULONG flags, KPROCESSOR_MODE mode) {
    UNICODE_STRING t, s;
    make_us(&t, target);
    make_us(&s, source);
    return GS_WRAP(rt_cm_load_key(&t, &s, flags, mode));
}
static NTSTATUS unload_key(const WCHAR *target, ULONG flags,
                           KPROCESSOR_MODE mode) {
    UNICODE_STRING t;
    make_us(&t, target);
    return GS_WRAP(rt_cm_unload_key(&t, flags, mode));
}
/* ASCII argv path -> wide buffer (paths here are ASCII). */
static WCHAR user_w[512];
static char saved_path[512], saved2_path[512];
static void widen(WCHAR *dst, const char *src) {
    int i = 0;
    while (src[i] && i < 500) { dst[i] = (WCHAR)(unsigned char)src[i]; i++; }
    dst[i] = 0;
}

#define MOUNT L"Select\\RtUserXYZ\\S-1-5-21-100-200-300-1001"
#define PARENT L"Select\\RtUserXYZ"

static int open_system(const char *path) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root_node;
    g_file = CreateFileA(path, 0xC0000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&cmhive, 0, sizeof cmhive);
    rt_cm_init_cmhive(&cmhive);
    name.Buffer = wname; name.Length = 12; name.MaximumLength = 14;
    st = HvInitializeHive(&cmhive.Hive, HINIT_FILE, 0, 0, NULL,
                          my_alloc, my_free, my_setsize, my_write,
                          my_read, my_flush, 1, &name);
    check("HvInitializeHive SYSTEM copy", st, 0);
    if (st != 0) return 1;
    cmhive.FileHandles[HFILE_TYPE_PRIMARY] = g_file;
    rt_cm_parse_init();
    check_true("rt_cm_security_init SYSTEM",
               rt_cm_security_init(&cmhive));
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
    rt_cm_load_init(&root_body, &cmhive);
    check_ulong("hive list count (master only)",
                rt_cm_load_hive_list_count(), 1);
    return 0;
}
static void flush_system(void) {
    /* Membrane master is the SYSTEM copy; donor master is
     * volatile and never flushed, CmFlushKey(master) would
     * flush every other hive instead. Sync the copy
     * directly so link-node changes persist to verify. */
    check_true("HvSyncHive SYSTEM copy", HvSyncHive(&cmhive.Hive));
    check_true("SYSTEM copy written", g_write_calls > 0);
}




#define MKEY L"Select\\RtMultiXYZ"
#define MDEL L"Select\\RtMultiDelXYZ"
static unsigned char mbuf[21000];
static unsigned char big_data[20000];
static ULONG big_checksum(const unsigned char *p, ULONG n) {
    ULONG h = 2166136261UL, i;
    for (i = 0; i < n; i++) { h ^= p[i]; h *= 16777619UL; }
    return h;
}
static NTSTATUS multi(PVOID body, const WCHAR **names, ULONG count,
                      void *buf, ULONG *buflen, ULONG *req,
                      KEY_VALUE_ENTRY *entries,
                      KPROCESSOR_MODE mode) {
    UNICODE_STRING us[8];
    ULONG i;
    for (i = 0; i < count && i < 8; i++) {
        make_us(&us[i], names[i]);
        entries[i].ValueName = &us[i];
        entries[i].DataLength = 0xDDDDDDDD;
        entries[i].DataOffset = 0xCCCCCCCC;
        entries[i].Type = 0xEEEEEEEE;
    }
    return GS_WRAP(rt_cm_query_multiple_value_key(
        body, entries, count, buf, buflen, req, mode));
}
static void check_entry(const char *tag, KEY_VALUE_ENTRY *e,
                        ULONG off, ULONG len, ULONG type) {
    out_s(tag); out_s("\n");
    check_ulong("  DataOffset", e->DataOffset, off);
    check_ulong("  DataLength", e->DataLength, len);
    check_ulong("  Type", e->Type, type);
}
static void check_untouched(const char *tag, KEY_VALUE_ENTRY *e) {
    out_s(tag); out_s("\n");
    check_ulong("  DataOffset sentinel", e->DataOffset, 0xCCCCCCCC);
    check_ulong("  DataLength sentinel", e->DataLength, 0xDDDDDDDD);
    check_ulong("  Type sentinel", e->Type, 0xEEEEEEEE);
}

/* Exact multi-query semantics against the planted values.
 * Query A order/lengths: RtOdd 5, RtDword 4, default 20,
 * RtEmpty 0, RtQword 8 -> offsets 0,8,12,32,32 used=req=40.
 * Query B: RtSz 30, RtMulti 18, RtCustom 7, RtBig 20000
 * -> offsets 0,32,52,60 used=req=20060. */
static void check_queries(PVOID body, const char *tag) {
    static const WCHAR *names_a[5] = { L"RtOdd", L"RtDword", L"",
                                       L"RtEmpty", L"RtQword" };
    static const WCHAR *names_b[4] = { L"RtSz", L"RtMulti",
                                       L"RtCustom", L"RtBig" };
    KEY_VALUE_ENTRY e[8];
    ULONG buflen, req;
    NTSTATUS st;
    out_s(tag); out_s("\n");

    memset(mbuf, 0xA5, sizeof mbuf);
    buflen = sizeof mbuf; req = 0xBEEF;
    st = multi(body, names_a, 5, mbuf, &buflen, &req, e, KernelMode);
    check("multi A mixed types/sizes", st, 0);
    check_ulong("  A BufferLength used", buflen, 40);
    check_ulong("  A RequiredLength", req, 40);
    check_entry("  A RtOdd", &e[0], 0, 5, 3);
    check_true("  A RtOdd bytes exact",
               mbuf[0] == 1 && mbuf[1] == 2 && mbuf[2] == 3 &&
               mbuf[3] == 4 && mbuf[4] == 5);
    check_true("  A alignment padding untouched",
               mbuf[5] == 0xA5 && mbuf[6] == 0xA5 && mbuf[7] == 0xA5);
    check_entry("  A RtDword", &e[1], 8, 4, 4);
    check_ulong("  A RtDword value", *(ULONG *)(mbuf + 8),
                0x11223344);
    check_entry("  A default", &e[2], 12, 20, 1);
    check_true("  A default bytes exact",
               memcmp(mbuf + 12, L"RtDefault", 20) == 0);
    check_entry("  A RtEmpty", &e[3], 32, 0, 3);
    check_entry("  A RtQword", &e[4], 32, 8, 11);
    check_true("  A RtQword value exact",
               *(unsigned long long *)(mbuf + 32) ==
               0x1122334455667788ULL);

    memset(mbuf, 0xA5, sizeof mbuf);
    buflen = sizeof mbuf; req = 0xBEEF;
    st = multi(body, names_b, 4, mbuf, &buflen, &req, e, KernelMode);
    check("multi B incl 20000B big-data value", st, 0);
    check_ulong("  B BufferLength used", buflen, 20060);
    check_ulong("  B RequiredLength", req, 20060);
    check_entry("  B RtSz", &e[0], 0, 30, 2);
    check_true("  B RtSz bytes exact",
               memcmp(mbuf, L"RtExpand%PATH%", 30) == 0);
    check_entry("  B RtMulti", &e[1], 32, 18, 7);
    check_true("  B RtMulti bytes exact",
               memcmp(mbuf + 32, L"one\0two\0", 18) == 0);
    check_entry("  B RtCustom", &e[2], 52, 7, 0x1234);
    check_true("  B RtCustom bytes exact",
               memcmp(mbuf + 52, "RtCust!", 7) == 0);
    check_entry("  B RtBig", &e[3], 60, 20000, 3);
    check_ulong("  B RtBig checksum",
                big_checksum(mbuf + 60, 20000),
                big_checksum(big_data, 20000));

    /* Exact fit, then one byte short. */
    buflen = 40; req = 0xBEEF;
    st = multi(body, names_a, 5, mbuf, &buflen, &req, e, KernelMode);
    check("multi A exact-fit 40", st, 0);
    check_ulong("  exact-fit used", buflen, 40);
    check_ulong("  exact-fit required", req, 40);
    buflen = 39; req = 0xBEEF;
    st = multi(body, names_a, 5, mbuf, &buflen, &req, e, KernelMode);
    check("multi A 39 too small", st, STATUS_BUFFER_OVERFLOW);
    check_ulong("  39 used (qword unfilled)", buflen, 32);
    check_ulong("  39 required exact", req, 40);
    check_entry("  39 RtEmpty still filled", &e[3], 32, 0, 3);
    check_untouched("  39 RtQword untouched", &e[4]);

    /* Overflow mid-list: later entries never filled even
     * though RtEmpty would fit; required still full. */
    buflen = 20; req = 0xBEEF;
    st = multi(body, names_a, 5, mbuf, &buflen, &req, e, KernelMode);
    check("multi A 20 overflow mid-list", st,
          STATUS_BUFFER_OVERFLOW);
    check_ulong("  20 used", buflen, 12);
    check_ulong("  20 required exact", req, 40);
    check_entry("  20 RtDword filled", &e[1], 8, 4, 4);
    check_untouched("  20 default untouched", &e[2]);
    check_untouched("  20 RtEmpty untouched", &e[3]);
    check_untouched("  20 RtQword untouched", &e[4]);

    /* NULL buffer, zero length: pure sizing call. */
    buflen = 0; req = 0xBEEF;
    st = multi(body, names_a, 5, NULL, &buflen, &req, e, KernelMode);
    check("multi A NULL/0 sizing", st, STATUS_BUFFER_OVERFLOW);
    check_ulong("  sizing used", buflen, 0);
    check_ulong("  sizing required exact", req, 40);
    check_untouched("  sizing first untouched", &e[0]);

    /* RequiredLength optional (NULL) both ways. */
    buflen = sizeof mbuf;
    st = multi(body, names_a, 5, mbuf, &buflen, NULL, e, KernelMode);
    check("multi A NULL required success", st, 0);
    check_ulong("  NULL-required used", buflen, 40);
    buflen = 4;
    st = multi(body, names_a, 5, mbuf, &buflen, NULL, e, KernelMode);
    check("multi A NULL required overflow", st,
          STATUS_BUFFER_OVERFLOW);
    check_ulong("  NULL-required overflow used", buflen, 0);

    /* Missing value: break, lengths untouched, earlier
     * entry filled, missing/later untouched. */
    {
        static const WCHAR *names_m[3] = { L"RtDword",
                                           L"RtMissingXYZ",
                                           L"RtQword" };
        buflen = 0xDEAD; req = 0xBEEF;
        st = multi(body, names_m, 3, mbuf, &buflen, &req, e,
                   KernelMode);
        check("multi missing middle", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        check_ulong("  missing BufferLength untouched", buflen,
                    0xDEAD);
        check_ulong("  missing RequiredLength untouched", req,
                    0xBEEF);
        check_entry("  missing earlier filled", &e[0], 0, 4, 4);
        check_untouched("  missing entry untouched", &e[1]);
        check_untouched("  missing later untouched", &e[2]);
        buflen = 0xDEAD; req = 0xBEEF;
        st = multi(body, names_m + 1, 1, mbuf, &buflen, &req, e,
                   KernelMode);
        check("multi missing only", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        check_ulong("  missing-only lengths untouched", buflen,
                    0xDEAD);
        check_untouched("  missing-only untouched", &e[0]);
    }

    /* Zero entries: success, both lengths zeroed. */
    buflen = 123; req = 0xBEEF;
    st = multi(body, names_a, 0, mbuf, &buflen, &req, e, KernelMode);
    check("multi zero entries", st, 0);
    check_ulong("  zero used", buflen, 0);
    check_ulong("  zero required", req, 0);
    buflen = 0; req = 0xBEEF;
    st = GS_WRAP(rt_cm_query_multiple_value_key(
        body, NULL, 0, NULL, &buflen, &req, KernelMode));
    check("multi zero entries NULL arrays", st, 0);
    check_ulong("  zero-NULL used", buflen, 0);
    check_ulong("  zero-NULL required", req, 0);

    /* Duplicate + case-insensitive names. */
    {
        static const WCHAR *names_d[2] = { L"rtdword", L"RTDWORD" };
        buflen = sizeof mbuf; req = 0xBEEF;
        st = multi(body, names_d, 2, mbuf, &buflen, &req, e,
                   KernelMode);
        check("multi duplicate case-insensitive", st, 0);
        check_ulong("  dup used", buflen, 8);
        check_entry("  dup first", &e[0], 0, 4, 4);
        check_entry("  dup second", &e[1], 4, 4, 4);
        check_ulong("  dup second value", *(ULONG *)(mbuf + 4),
                    0x11223344);
    }
}

int main(void) {
    NTSTATUS st;
    PVOID body = NULL, del = NULL;
    ULONG i, buflen, req;
    int rc, verify = 0, argc = 0;
    char *argv[8];
    char *p = GetCommandLineA();
    static const unsigned char odd[5] = { 1, 2, 3, 4, 5 };
    ULONG dword_v = 0x11223344;
    unsigned long long qword_v = 0x1122334455667788ULL;
    for (i = 0; i < 20000; i++)
        big_data[i] = (unsigned char)(i * 7 + 3);
    while (*p && argc < 8) {
        while (*p == ' ') p++;
        if (!*p) break;
        argv[argc++] = p;
        while (*p && *p != ' ') p++;
        if (*p) *p++ = 0;
    }
    if (argc < 3) {
        out_s("usage: cm-multi-test <system> create|verify\n");
        return 2;
    }
    if (argv[2][0] == 'v') verify = 1;
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        st = open_key(MKEY, &body);
        check("verify open RtMultiXYZ", st, 0);
        if (st != 0) return 1;
        check_queries(body, "verify multi exact (fresh process):");
        rt_cm_close_key_body(body); body = NULL;
        st = open_key(MDEL, &del);
        check("verify deleted key stays deleted", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (del) rt_cm_close_key_body(del);
        /* Verify phase is read-only; sync must still succeed
         * but no writes are expected. */
        check_true("HvSyncHive SYSTEM copy (verify)",
                   HvSyncHive(&cmhive.Hive));
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm multi verify (multi-value semantics "
              "persisted exact)\n");
        return 0;
    }

    st = create_key(MKEY, &body);
    check("create Select\\RtMultiXYZ", st, 0);
    if (st != 0) return 1;
    check("set default REG_SZ",
          set_value(body, L"", 1, (void *)L"RtDefault", 20), 0);
    check("set RtDword", set_value(body, L"RtDword", 4,
                                   &dword_v, 4), 0);
    check("set RtOdd", set_value(body, L"RtOdd", 3,
                                 (void *)odd, 5), 0);
    check("set RtQword", set_value(body, L"RtQword", 11,
                                   &qword_v, 8), 0);
    check("set RtEmpty", set_value(body, L"RtEmpty", 3,
                                   (void *)odd, 0), 0);
    check("set RtSz", set_value(body, L"RtSz", 2,
                                (void *)L"RtExpand%PATH%", 30), 0);
    check("set RtMulti", set_value(body, L"RtMulti", 7,
                                   (void *)L"one\0two\0", 18), 0);
    check("set RtCustom", set_value(body, L"RtCustom", 0x1234,
                                    (void *)"RtCust!", 7), 0);
    check("set RtBig 20000B", set_value(body, L"RtBig", 3,
                                        big_data, 20000), 0);
    check_queries(body, "create multi exact:");

    /* Wrapper negatives (Nt-layer contract). */
    {
        static const WCHAR *one[1] = { L"RtDword" };
        KEY_VALUE_ENTRY e[1];
        CM_KEY_BODY fake;
        UNICODE_STRING badname;
        buflen = 64; req = 0xBEEF;
        st = multi(body, one, 1, mbuf, &buflen, &req, e, UserMode);
        check("multi UserMode denied", st, STATUS_ACCESS_DENIED);
        buflen = 64;
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            NULL, e, 1, mbuf, &buflen, &req, KernelMode));
        check("multi NULL body", st, STATUS_INVALID_PARAMETER);
        memset(&fake, 0, sizeof fake);
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            &fake, e, 1, mbuf, &buflen, &req, KernelMode));
        check("multi wrong-type body", st,
              STATUS_INVALID_PARAMETER);
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            body, NULL, 1, mbuf, &buflen, &req, KernelMode));
        check("multi NULL entries count 1", st,
              STATUS_INVALID_PARAMETER);
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            body, e, 1, mbuf, NULL, &req, KernelMode));
        check("multi NULL buffer-length", st,
              STATUS_INVALID_PARAMETER);
        buflen = 64;
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            body, e, 1, NULL, &buflen, &req, KernelMode));
        check("multi NULL buffer nonzero length", st,
              STATUS_INVALID_PARAMETER);
        e[0].ValueName = NULL;
        buflen = 64;
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            body, e, 1, mbuf, &buflen, &req, KernelMode));
        check("multi NULL ValueName", st,
              STATUS_INVALID_PARAMETER);
        badname.Buffer = NULL;
        badname.Length = badname.MaximumLength = 4;
        e[0].ValueName = &badname;
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            body, e, 1, mbuf, &buflen, &req, KernelMode));
        check("multi NULL name buffer nonzero length", st,
              STATUS_INVALID_PARAMETER);
        buflen = 64;
        st = GS_WRAP(rt_cm_query_multiple_value_key(
            body, e, 0x10001, mbuf, &buflen, &req, KernelMode));
        check("multi entry count over Nt cap", st,
              STATUS_INSUFFICIENT_RESOURCES);
    }

    /* Deleted key: real Cm body rejects KEY_DELETED. */
    st = create_key(MDEL, &del);
    check("create RtMultiDelXYZ", st, 0);
    check("set del RtDword", set_value(del, L"RtDword", 4,
                                       &dword_v, 4), 0);
    st = GS_WRAP(rt_cm_delete_key(del, KernelMode));
    check("delete RtMultiDelXYZ", st, 0);
    {
        static const WCHAR *one[1] = { L"RtDword" };
        KEY_VALUE_ENTRY e[1];
        buflen = 64; req = 0xBEEF;
        st = multi(del, one, 1, mbuf, &buflen, &req, e, KernelMode);
        check("multi on deleted key", st, STATUS_KEY_DELETED);
        check_ulong("  deleted lengths untouched", buflen, 64);
        check_untouched("  deleted entry untouched", &e[0]);
    }
    rt_cm_close_key_body(del); del = NULL;
    rt_cm_close_key_body(body); body = NULL;
    flush_system();
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm multi create (multi-value semantics exact)\n");
    return 0;
}
