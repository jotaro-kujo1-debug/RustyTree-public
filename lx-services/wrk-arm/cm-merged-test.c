/* Own glue: WRK cm save-merged-keys closure proof. Real
 * CmSaveMergedKeys (cmsavres.o) + real CmpMergeKeyValues/
 * CmpCopySyncTree (cmtrecpy.o) on the proven save/restore
 * closure: a high-precedence profile subtree in the
 * mounted DEFAULT hive copy (the UE-V per-user virtual
 * tree) merged over a low-precedence base subtree in the
 * SYSTEM copy (the base tree), saved to a hive file,
 * restored over junk targets in the mounted hive, and
 * checked exact: high wins shared root/child values,
 * high-only and low-only values/subkeys both present,
 * big value exact; swapped precedence flips the shared
 * winner. Exact negatives: UserMode privilege, invalid
 * body/file, same-hive merge (both directions)
 * INVALID_PARAMETER, deleted high/low KEY_DELETED.
 * Merged files checked on disk: regf, major 1, seq1==seq2.
 * Two phases: create (above, flush, unload) and verify
 * (fresh process: remount, merged targets exact, unload).
 * Donor local/read-only, never committed. Membrane only:
 * container Wine proof is not PC proof, not NK guest
 * proof, driver not ready, RustyTree not fully built. */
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



#define HIGH MOUNT L"\\RtHighXYZ"
#define LOW L"Select\\RtLowXYZ"
#define MERGED MOUNT L"\\RtMergedXYZ"
#define MERGED2 MOUNT L"\\RtMerged2XYZ"

static void *open_file_rw(const char *path, unsigned long disp) {
    return CreateFileA(path, 0xC0000000UL, 1, 0, disp, 0x80, 0);
}
static void check_merged_file(const char *path, const char *tag) {
    unsigned char hdr[64];
    unsigned long got = 0, size;
    void *f = open_file_rw(path, 3);
    out_s(tag); out_s("\n");
    check_true("  merged file reopen", f != (void *)-1);
    if (f == (void *)-1) return;
    size = GetFileSize(f, 0);
    out_s("  merged size="); out_dec(size); out_s("\n");
    check_true("  merged size > 4096", size > 4096);
    check_true("  merged header read",
               ReadFile(f, hdr, 64, &got, 0) && got == 64);
    check_true("  merged regf signature",
               hdr[0] == 'r' && hdr[1] == 'e' && hdr[2] == 'g' &&
               hdr[3] == 'f');
    check_ulong("  merged major", *(ULONG *)(hdr + 20), 1);
    check_ulong("  merged minor", *(ULONG *)(hdr + 24), 3);
    check_ulong("  merged seq1==seq2", *(ULONG *)(hdr + 4),
                *(ULONG *)(hdr + 8));
    CloseHandle(f);
}
static unsigned char big_data[5000];
static ULONG big_checksum(const unsigned char *p, ULONG n) {
    ULONG i, sum = 0;
    for (i = 0; i < n; i++) sum += p[i] * (i + 1);
    return sum;
}
/* Exact merged-tree check on a restored target body.
 * shared_want is the precedence winner for RtShared and
 * RtBothXYZ\RtSharedChild. */
static void check_merged_exact(PVOID target, const WCHAR *root,
                               ULONG shared_want,
                               ULONG child_want,
                               ULONG default_want,
                               const char *tag) {
    NTSTATUS st;
    ULONG v, type, len;
    PVOID sub = NULL;
    WCHAR path[256];
    int n = 0, i;
    out_s(tag); out_s("\n");
    v = query_dword(target, L"RtShared", &st);
    check("  RtShared query", st, 0);
    check_ulong("  RtShared winner", v, shared_want);
    v = query_dword(target, L"RtHighOnly", &st);
    check("  RtHighOnly query", st, 0);
    check_ulong("  RtHighOnly==2222", v, 2222);
    v = query_dword(target, L"RtLowOnly", &st);
    check("  RtLowOnly query", st, 0);
    check_ulong("  RtLowOnly==4444", v, 4444);
    v = query_dword(target, L"", &st);
    check("  default query", st, 0);
    check_ulong("  default winner", v, default_want);
    st = query_partial(target, L"RtBig", &type, &len);
    check("  RtBig query", st, 0);
    check_ulong("  RtBig len", len, 5000);
    check_ulong("  RtBig checksum",
                big_checksum(
                    ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                        ->Data, 5000),
                big_checksum(big_data, 5000));
    st = query_partial(target, L"RtJunkVal", &type, &len);
    check("  junk value absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    /* subkeys by path under root */
    while (root[n]) { path[n] = root[n]; n++; }
    {
        const WCHAR *suffixes[3] = {
            L"\\RtBothXYZ", L"\\RtHighSubXYZ", L"\\RtLowSubXYZ"};
        const char *names[3] = {"  open RtBothXYZ",
                                "  open RtHighSubXYZ",
                                "  open RtLowSubXYZ"};
        for (i = 0; i < 3; i++) {
            int m = n, k = 0;
            while (suffixes[i][k]) path[m++] = suffixes[i][k++];
            path[m] = 0;
            st = open_key(path, &sub);
            check(names[i], st, 0);
            if (!sub) continue;
            if (i == 0) {
                v = query_dword(sub, L"RtSharedChild", &st);
                check("  RtSharedChild query", st, 0);
                check_ulong("  RtSharedChild winner", v,
                            child_want);
                v = query_dword(sub, L"RtHighChildOnly", &st);
                check("  RtHighChildOnly query", st, 0);
                check_ulong("  RtHighChildOnly==3333", v, 3333);
                v = query_dword(sub, L"RtLowChildOnly", &st);
                check("  RtLowChildOnly query", st, 0);
                check_ulong("  RtLowChildOnly==5555", v, 5555);
            } else if (i == 1) {
                v = query_dword(sub, L"RtHighSubVal", &st);
                check("  RtHighSubVal query", st, 0);
                check_ulong("  RtHighSubVal==6666", v, 6666);
            } else {
                v = query_dword(sub, L"RtLowSubVal", &st);
                check("  RtLowSubVal query", st, 0);
                check_ulong("  RtLowSubVal==7777", v, 7777);
            }
            rt_cm_close_key_body(sub); sub = NULL;
        }
    }
    /* junk subkey gone */
    {
        const WCHAR *suf = L"\\RtJunkXYZ";
        int m = n, k = 0;
        while (suf[k]) path[m++] = suf[k++];
        path[m] = 0;
        st = open_key(path, &sub);
        check("  RtJunkXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (sub) rt_cm_close_key_body(sub);
    }
}

int main(void) {
    NTSTATUS st;
    PVOID parent = NULL, high = NULL, low = NULL, sub = NULL,
          target = NULL, target2 = NULL, tmp = NULL;
    ULONG v, i;
    int rc, verify = 0;
    char *argv[8];
    int argc = 0;
    char *p = GetCommandLineA();
    for (i = 0; i < 5000; i++)
        big_data[i] = (unsigned char)(i * 7 + 3);
    while (*p && argc < 8) {
        while (*p == ' ') p++;
        if (!*p) break;
        argv[argc++] = p;
        while (*p && *p != ' ') p++;
        if (*p) *p++ = 0;
    }
    if (argc < 6) {
        out_s("usage: cm-merged-test <system> <user> <merged> "
              "<merged2> create|verify\n");
        return 2;
    }
    if (argv[5][0] == 'v') verify = 1;
    widen(user_w, argv[2]);
    for (i = 0; argv[3][i] && i < 500; i++)
        saved_path[i] = argv[3][i];
    saved_path[i] = 0;
    for (i = 0; argv[4][i] && i < 500; i++)
        saved2_path[i] = argv[4][i];
    saved2_path[i] = 0;
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        st = load_key(MOUNT, user_w, 0, KernelMode);
        check("verify remount user hive", st, 0);
        if (st != 0) return 1;
        st = open_key(MERGED, &target);
        check("verify open merged target", st, 0);
        check_merged_exact(target, MERGED, 1111, 111, 31337,
                           "verify merged exact (high wins):");
        rt_cm_close_key_body(target); target = NULL;
        st = open_key(MERGED2, &target2);
        check("verify open merged2 target", st, 0);
        check_merged_exact(target2, MERGED2, 9999, 888, 31338,
                           "verify merged2 exact (low-as-high wins):");
        rt_cm_close_key_body(target2); target2 = NULL;
        check_merged_file(saved_path, "verify merged file:");
        check_merged_file(saved2_path, "verify merged2 file:");
        st = unload_key(MOUNT, 0, KernelMode);
        check("verify unload", st, 0);
        flush_system();
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm merged verify (merged targets "
              "persisted exact)\n");
        return 0;
    }

    /* Mount profile hive; high tree in it, low tree in
     * the SYSTEM copy. */
    st = create_key(PARENT, &parent);
    check("create Select\\RtUserXYZ", st, 0);
    if (st != 0) return 1;
    rt_cm_close_key_body(parent); parent = NULL;
    st = load_key(MOUNT, user_w, 0, KernelMode);
    check("load user hive at SID mount", st, 0);
    if (st != 0) return 1;

    st = create_key(HIGH, &high);
    check("create RtHighXYZ in mounted hive", st, 0);
    if (st != 0) return 1;
    v = 1111; st = set_value(high, L"RtShared", 4, &v, 4);
    check("high RtShared=1111", st, 0);
    v = 2222; st = set_value(high, L"RtHighOnly", 4, &v, 4);
    check("high RtHighOnly=2222", st, 0);
    v = 31337; st = set_value(high, L"", 4, &v, 4);
    check("high default=31337", st, 0);
    st = set_value(high, L"RtBig", 3, big_data, 5000);
    check("high RtBig 5000B", st, 0);
    st = create_key(HIGH L"\\RtBothXYZ", &sub);
    check("create high RtBothXYZ", st, 0);
    v = 111; st = set_value(sub, L"RtSharedChild", 4, &v, 4);
    check("high RtSharedChild=111", st, 0);
    v = 3333; st = set_value(sub, L"RtHighChildOnly", 4, &v, 4);
    check("high RtHighChildOnly=3333", st, 0);
    rt_cm_close_key_body(sub); sub = NULL;
    st = create_key(HIGH L"\\RtHighSubXYZ", &sub);
    check("create RtHighSubXYZ", st, 0);
    v = 6666; st = set_value(sub, L"RtHighSubVal", 4, &v, 4);
    check("high RtHighSubVal=6666", st, 0);
    rt_cm_close_key_body(sub); sub = NULL;

    st = create_key(LOW, &low);
    check("create RtLowXYZ in SYSTEM copy", st, 0);
    if (st != 0) return 1;
    v = 9999; st = set_value(low, L"RtShared", 4, &v, 4);
    check("low RtShared=9999", st, 0);
    v = 4444; st = set_value(low, L"RtLowOnly", 4, &v, 4);
    check("low RtLowOnly=4444", st, 0);
    v = 31338; st = set_value(low, L"", 4, &v, 4);
    check("low default=31338", st, 0);
    st = create_key(LOW L"\\RtBothXYZ", &sub);
    check("create low RtBothXYZ", st, 0);
    v = 888; st = set_value(sub, L"RtSharedChild", 4, &v, 4);
    check("low RtSharedChild=888", st, 0);
    v = 5555; st = set_value(sub, L"RtLowChildOnly", 4, &v, 4);
    check("low RtLowChildOnly=5555", st, 0);
    rt_cm_close_key_body(sub); sub = NULL;
    st = create_key(LOW L"\\RtLowSubXYZ", &sub);
    check("create RtLowSubXYZ", st, 0);
    v = 7777; st = set_value(sub, L"RtLowSubVal", 4, &v, 4);
    check("low RtLowSubVal=7777", st, 0);
    rt_cm_close_key_body(sub); sub = NULL;

    /* Exact negatives. */
    {
        void *f = open_file_rw(saved_path, 2);
        check_true("merged file create", f != (void *)-1);
        st = GS_WRAP(rt_cm_save_merged_keys(high, low, f,
                                            UserMode));
        check("merged UserMode privilege", st,
              STATUS_PRIVILEGE_NOT_HELD);
        st = GS_WRAP(rt_cm_save_merged_keys(NULL, low, f,
                                            KernelMode));
        check("merged NULL high", st, STATUS_INVALID_PARAMETER);
        st = GS_WRAP(rt_cm_save_merged_keys(high, NULL, f,
                                            KernelMode));
        check("merged NULL low", st, STATUS_INVALID_PARAMETER);
        st = GS_WRAP(rt_cm_save_merged_keys(high, low, NULL,
                                            KernelMode));
        check("merged NULL file", st, STATUS_INVALID_PARAMETER);
        st = open_key(HIGH L"\\RtBothXYZ", &sub);
        check("open high child for same-hive", st, 0);
        st = GS_WRAP(rt_cm_save_merged_keys(high, sub, f,
                                            KernelMode));
        check("merged same hive (mounted)", st,
              STATUS_INVALID_PARAMETER);
        rt_cm_close_key_body(sub); sub = NULL;
        st = open_key(L"Select", &tmp);
        check("open Select for same-hive", st, 0);
        st = GS_WRAP(rt_cm_save_merged_keys(low, tmp, f,
                                            KernelMode));
        check("merged same hive (SYSTEM)", st,
              STATUS_INVALID_PARAMETER);
        rt_cm_close_key_body(tmp); tmp = NULL;
        CloseHandle(f);
    }
    st = create_key(MOUNT L"\\RtTempXYZ", &tmp);
    check("create RtTempXYZ", st, 0);
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtTempXYZ", st, 0);
    {
        void *f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_merged_keys(tmp, low, f,
                                            KernelMode));
        check("merged deleted high", st, STATUS_KEY_DELETED);
        CloseHandle(f);
    }
    rt_cm_close_key_body(tmp); tmp = NULL;
    st = create_key(L"Select\\RtTempLowXYZ", &tmp);
    check("create RtTempLowXYZ", st, 0);
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtTempLowXYZ", st, 0);
    {
        void *f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_merged_keys(high, tmp, f,
                                            KernelMode));
        check("merged deleted low", st, STATUS_KEY_DELETED);
        CloseHandle(f);
    }
    rt_cm_close_key_body(tmp); tmp = NULL;

    /* Merge high over low, check file, restore over junk. */
    {
        void *f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_merged_keys(high, low, f,
                                            KernelMode));
        check("save merged high-over-low", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    check_merged_file(saved_path, "merged file:");
    check_ulong("hive list still master+user (temp freed)",
                rt_cm_load_hive_list_count(), 2);

    st = create_key(MERGED, &target);
    check("create RtMergedXYZ junk target", st, 0);
    v = 1234; st = set_value(target, L"RtJunkVal", 4, &v, 4);
    check("set target junk value", st, 0);
    st = create_key(MERGED L"\\RtJunkXYZ", &tmp);
    check("create target junk subkey", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    {
        void *f = open_file_rw(saved_path, 3);
        st = GS_WRAP(rt_cm_restore_key(target, f, 0, KernelMode));
        check("restore merged over junk target", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    check_merged_exact(target, MERGED, 1111, 111, 31337,
                       "merged exact (high wins):");

    /* Swapped precedence: low tree as high. */
    {
        void *f = open_file_rw(saved2_path, 2);
        st = GS_WRAP(rt_cm_save_merged_keys(low, high, f,
                                            KernelMode));
        check("save merged low-as-high", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    check_merged_file(saved2_path, "merged2 file:");
    st = create_key(MERGED2, &target2);
    check("create RtMerged2XYZ junk target", st, 0);
    v = 1234; st = set_value(target2, L"RtJunkVal", 4, &v, 4);
    check("set target2 junk value", st, 0);
    st = create_key(MERGED2 L"\\RtJunkXYZ", &tmp);
    check("create target2 junk subkey", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    {
        void *f = open_file_rw(saved2_path, 3);
        st = GS_WRAP(rt_cm_restore_key(target2, f, 0, KernelMode));
        check("restore merged2 over junk target", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    check_merged_exact(target2, MERGED2, 9999, 888, 31338,
                       "merged2 exact (low-as-high wins):");

    /* Source trees untouched by the merge. */
    v = query_dword(high, L"RtShared", &st);
    check("high RtShared still query", st, 0);
    check_ulong("high RtShared still 1111", v, 1111);
    v = query_dword(low, L"RtShared", &st);
    check("low RtShared still query", st, 0);
    check_ulong("low RtShared still 9999", v, 9999);
    {
        ULONG type, len;
        st = query_partial(high, L"RtLowOnly", &type, &len);
        check("high gained no low value", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = query_partial(low, L"RtHighOnly", &type, &len);
        check("low gained no high value", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
    }

    /* Flush, close, unload; verify phase reopens. */
    st = GS_WRAP(rt_cm_flush_key(target, KernelMode));
    check("flush merged target (CmFlushKey)", st, 0);
    rt_cm_close_key_body(high); high = NULL;
    rt_cm_close_key_body(low); low = NULL;
    rt_cm_close_key_body(target); target = NULL;
    rt_cm_close_key_body(target2); target2 = NULL;
    st = unload_key(MOUNT, 0, KernelMode);
    check("unload user hive", st, 0);
    check_ulong("hive list after unload",
                rt_cm_load_hive_list_count(), 1);
    flush_system();
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm merged create (real CmSaveMergedKeys, "
          "precedence both ways exact)\n");
    return 0;
}
