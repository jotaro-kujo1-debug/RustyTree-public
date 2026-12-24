/* Own glue: WRK cm set-information-key closure proof.
 * Real CmSetLastWriteTimeKey + CmSetKeyUserFlags
 * (cmapi.o, already linked by the value/query lanes,
 * never exercised) via own NtSetInformationKey-shaped
 * wrapper in cm-setinfo-shims.c. Relevance, plain
 * words: registry truth is core to one
 * root/session/shell/profile -- UE-V profile hive
 * semantics need exact NtSetInformationKey-class
 * behavior (last-write-time + user flags) answered by
 * the NK/WRK arm, not faked, so Windows apps see one
 * coherent registry on Linux.
 * Proven exact (container Wine, SYSTEM hive copy only):
 * set last-write-time sentinel/zero/max read back exact
 * via KeyBasicInformation; set user flags 0/0x5/0xF/0
 * read back exact via KeyFlagsInformation, node/KCB
 * flag bits 12-15 packed with low bits preserved;
 * SetKeyUserFlags bumps LastWriteTime to system time
 * (window-checked, sentinel gone); invalid flag bits
 * STATUS_INVALID_PARAMETER with flags/time unchanged;
 * class/length contract (STATUS_INVALID_INFO_CLASS /
 * STATUS_INFO_LENGTH_MISMATCH, validated before body
 * and mode, donor Nt order); UserMode/NULL/wrong-type/
 * NULL-info/read-only-KCB negatives; deleted key
 * STATUS_KEY_DELETED both classes, deleted wins over
 * invalid flags (real body order). Two phases: create
 * (set, read back, flush) and verify (fresh process,
 * reopen, both persist exact). Donor local/read-only,
 * never committed. Membrane only: container Wine proof
 * is not PC proof, not NK guest proof, driver not
 * ready, RustyTree not fully built. */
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
NTSTATUS rt_cm_set_information_key(void*,
                                    KEY_SET_INFORMATION_CLASS,
                                    void*, ULONG,
                                    KPROCESSOR_MODE);
NTSTATUS rt_cm_query_key(void*, KEY_INFORMATION_CLASS, void*,
                         ULONG, ULONG*, KPROCESSOR_MODE);
void GetSystemTimeAsFileTime(void*);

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




#define SKEY L"Select\\RtSetInfoXYZ"
#define SKEY2 L"Select\\RtSetInfo2XYZ"
#define SDEL L"Select\\RtSetInfoDelXYZ"
#define LWT_SENTINEL 0x0123456789ABCDEFULL
#define LWT_SENTINEL2 0x0FEDCBA987654321ULL
#define LWT_FLOOR 0x01C0000000000000ULL

static NTSTATUS set_info(PVOID body, ULONG class_, void *info,
                         ULONG len, KPROCESSOR_MODE mode) {
    return GS_WRAP(rt_cm_set_information_key(
        body, (KEY_SET_INFORMATION_CLASS)class_, info, len, mode));
}
static NTSTATUS set_lwt(PVOID body, unsigned long long v) {
    LARGE_INTEGER li; li.QuadPart = (LONGLONG)v;
    return set_info(body, KeyWriteTimeInformation, &li,
                    sizeof li, KernelMode);
}
static NTSTATUS set_flags(PVOID body, ULONG v) {
    return set_info(body, KeyUserFlagsInformation, &v,
                    sizeof v, KernelMode);
}
static unsigned long long query_lwt(PVOID body, NTSTATUS *st_out) {
    ULONG result = 0;
    NTSTATUS st = GS_WRAP(rt_cm_query_key(
        body, KeyBasicInformation, query_buf, sizeof query_buf,
        &result, KernelMode));
    *st_out = st;
    if (st != 0) return 0;
    return (unsigned long long)
        ((PKEY_BASIC_INFORMATION)query_buf)->LastWriteTime.QuadPart;
}
static ULONG query_flags(PVOID body, NTSTATUS *st_out) {
    ULONG result = 0;
    NTSTATUS st = GS_WRAP(rt_cm_query_key(
        body, KeyFlagsInformation, query_buf, sizeof query_buf,
        &result, KernelMode));
    *st_out = st;
    if (st != 0) return 0xFFFFFFFF;
    check_ulong("  flags resultlen", result, 4);
    return ((PKEY_FLAGS_INFORMATION)query_buf)->UserFlags;
}
static void check_lwt(const char *tag, PVOID body,
                      unsigned long long want) {
    NTSTATUS st;
    unsigned long long got = query_lwt(body, &st);
    check(tag, st, 0);
    checks++;
    out_s("  LastWriteTime=0x"); out_hex(got, 16);
    out_s(" want=0x"); out_hex(want, 16);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}
static void check_flags(const char *tag, PVOID body, ULONG want) {
    NTSTATUS st;
    ULONG got = query_flags(body, &st);
    check(tag, st, 0);
    check_ulong("  UserFlags", got, want);
}
static unsigned long long now_ft(void) {
    LARGE_INTEGER li; GetSystemTimeAsFileTime(&li);
    return (unsigned long long)li.QuadPart;
}

int main(void) {
    NTSTATUS st;
    PVOID body = NULL, body2 = NULL, del = NULL;
    ULONG i, flags_v;
    int rc, verify = 0, argc = 0;
    char *argv[8];
    char *p = GetCommandLineA();
    LARGE_INTEGER li;
    CM_KEY_BODY fake;
    USHORT node_flags_before;
    unsigned long long t0, t1, got;
    (void)i;
    while (*p && argc < 8) {
        while (*p == ' ') p++;
        if (!*p) break;
        argv[argc++] = p;
        while (*p && *p != ' ') p++;
        if (*p) *p++ = 0;
    }
    if (argc < 3) {
        out_s("usage: cm-setinfo-test <system> create|verify\n");
        return 2;
    }
    if (argv[2][0] == 'v') verify = 1;
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        st = open_key(SKEY, &body);
        check("verify open RtSetInfoXYZ", st, 0);
        if (st != 0) return 1;
        /* Create phase ended: flags 0x5, then LWT sentinel
         * set last -- both must persist exact. */
        check_lwt("verify LWT persisted", body, LWT_SENTINEL);
        check_flags("verify UserFlags persisted", body, 0x5);
        rt_cm_close_key_body(body); body = NULL;
        st = open_key(SKEY2, &body2);
        check("verify open RtSetInfo2XYZ", st, 0);
        if (st != 0) return 1;
        /* Create phase ended: LWT sentinel2, then flags
         * 0xF -- flags persist exact, LWT is the bumped
         * system time (not sentinel2, sane window). */
        check_flags("verify2 UserFlags persisted", body2, 0xF);
        got = query_lwt(body2, &st);
        check("verify2 query LWT", st, 0);
        check_true("verify2 LWT bumped past sentinel2",
                   got != LWT_SENTINEL2 && got > LWT_FLOOR);
        check_true("verify2 LWT not in future",
                   got <= now_ft() + 600000000ULL);
        rt_cm_close_key_body(body2); body2 = NULL;
        st = open_key(SDEL, &del);
        check("verify deleted key stays deleted", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (del) rt_cm_close_key_body(del);
        check_true("HvSyncHive SYSTEM copy (verify)",
                   HvSyncHive(&cmhive.Hive));
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm setinfo verify (write-time + user "
              "flags persisted exact)\n");
        return 0;
    }

    st = create_key(SKEY, &body);
    check("create Select\\RtSetInfoXYZ", st, 0);
    if (st != 0) return 1;
    check_flags("initial UserFlags", body, 0);
    node_flags_before =
        ((PCM_KEY_BODY)body)->KeyControlBlock->Flags;
    check_ulong("initial KCB user-flag bits",
                (node_flags_before >> 12) & 0xF, 0);

    /* Last-write-time exact: sentinel, zero, max. */
    check("set LWT sentinel", set_lwt(body, LWT_SENTINEL), 0);
    check_lwt("read LWT sentinel", body, LWT_SENTINEL);
    check("set LWT zero", set_lwt(body, 0), 0);
    check_lwt("read LWT zero", body, 0);
    check("set LWT max",
          set_lwt(body, 0x7FFFFFFFFFFFFFFFULL), 0);
    check_lwt("read LWT max", body, 0x7FFFFFFFFFFFFFFFULL);
    check("set LWT sentinel again",
          set_lwt(body, LWT_SENTINEL), 0);
    check_flags("LWT set leaves UserFlags", body, 0);

    /* User flags exact + LWT bump to system time. */
    t0 = now_ft();
    check("set flags 0x5", set_flags(body, 0x5), 0);
    t1 = now_ft();
    check_flags("read flags 0x5", body, 0x5);
    got = query_lwt(body, &st);
    check("query LWT after flags", st, 0);
    check_true("flags set bumped LWT to system time",
               got >= t0 && got <= t1 + 10000000ULL);
    check_ulong("KCB user-flag bits packed 0x5",
                (((PCM_KEY_BODY)body)->KeyControlBlock->Flags
                 >> 12) & 0xF, 0x5);
    check_ulong("KCB low flag bits preserved",
                ((PCM_KEY_BODY)body)->KeyControlBlock->Flags
                    & 0x0FFF,
                node_flags_before & 0x0FFF);
    check("set flags 0xF", set_flags(body, 0xF), 0);
    check_flags("read flags 0xF", body, 0xF);
    check("set flags 0", set_flags(body, 0), 0);
    check_flags("read flags 0", body, 0);
    check_ulong("KCB flags back to initial",
                ((PCM_KEY_BODY)body)->KeyControlBlock->Flags,
                node_flags_before);

    /* Invalid flag bits: real body rejects, nothing moves. */
    check("set LWT sentinel pre-invalid",
          set_lwt(body, LWT_SENTINEL), 0);
    check("set flags 0x10 invalid", set_flags(body, 0x10),
          STATUS_INVALID_PARAMETER);
    check("set flags 0x80000000 invalid",
          set_flags(body, 0x80000000UL),
          STATUS_INVALID_PARAMETER);
    check("set flags 0xFFFFFFF5 invalid",
          set_flags(body, 0xFFFFFFF5UL),
          STATUS_INVALID_PARAMETER);
    check_flags("flags unchanged after invalid", body, 0);
    check_lwt("LWT unchanged after invalid flags", body,
              LWT_SENTINEL);

    /* Class/length contract, donor Nt order: validated
     * before body and mode. */
    li.QuadPart = (LONGLONG)LWT_SENTINEL2;
    flags_v = 0x5;
    check("class 2 invalid",
          set_info(body, 2, &li, 8, KernelMode),
          STATUS_INVALID_INFO_CLASS);
    check("class 99 invalid",
          set_info(body, 99, &li, 8, KernelMode),
          STATUS_INVALID_INFO_CLASS);
    check("class -1 invalid",
          set_info(body, 0xFFFFFFFFUL, &li, 8, KernelMode),
          STATUS_INVALID_INFO_CLASS);
    check("invalid class beats NULL body + UserMode",
          set_info(NULL, 99, &li, 8, UserMode),
          STATUS_INVALID_INFO_CLASS);
    check("write-time length 0",
          set_info(body, KeyWriteTimeInformation, &li, 0,
                   KernelMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check("write-time length 7",
          set_info(body, KeyWriteTimeInformation, &li, 7,
                   KernelMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check("write-time length 9",
          set_info(body, KeyWriteTimeInformation, &li, 9,
                   KernelMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check("flags length 0",
          set_info(body, KeyUserFlagsInformation, &flags_v, 0,
                   KernelMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check("flags length 3",
          set_info(body, KeyUserFlagsInformation, &flags_v, 3,
                   KernelMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check("flags length 8",
          set_info(body, KeyUserFlagsInformation, &flags_v, 8,
                   KernelMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check("length mismatch beats UserMode",
          set_info(body, KeyWriteTimeInformation, &li, 7,
                   UserMode),
          STATUS_INFO_LENGTH_MISMATCH);
    check_lwt("LWT unchanged after class/length negatives",
              body, LWT_SENTINEL);
    check_flags("flags unchanged after class/length negatives",
                body, 0);

    /* Wrapper negatives. */
    check("write-time UserMode denied",
          set_info(body, KeyWriteTimeInformation, &li, 8,
                   UserMode),
          STATUS_ACCESS_DENIED);
    check("flags UserMode denied",
          set_info(body, KeyUserFlagsInformation, &flags_v, 4,
                   UserMode),
          STATUS_ACCESS_DENIED);
    check("NULL body",
          set_info(NULL, KeyWriteTimeInformation, &li, 8,
                   KernelMode),
          STATUS_INVALID_PARAMETER);
    memset(&fake, 0, sizeof fake);
    check("wrong-type body",
          set_info(&fake, KeyWriteTimeInformation, &li, 8,
                   KernelMode),
          STATUS_INVALID_PARAMETER);
    check("NULL info write-time",
          set_info(body, KeyWriteTimeInformation, NULL, 8,
                   KernelMode),
          STATUS_INVALID_PARAMETER);
    check("NULL info flags",
          set_info(body, KeyUserFlagsInformation, NULL, 4,
                   KernelMode),
          STATUS_INVALID_PARAMETER);
    check_lwt("LWT unchanged after wrapper negatives", body,
              LWT_SENTINEL);

    /* Read-only KCB: donor Nt pre-check. Membrane sets
     * the bit on own KCB, clears it after. */
    ((PCM_KEY_BODY)body)->KeyControlBlock->ExtFlags |=
        CM_KCB_READ_ONLY_KEY;
    check("write-time read-only KCB denied",
          set_lwt(body, LWT_SENTINEL2), STATUS_ACCESS_DENIED);
    check("flags read-only KCB denied", set_flags(body, 0x5),
          STATUS_ACCESS_DENIED);
    ((PCM_KEY_BODY)body)->KeyControlBlock->ExtFlags &=
        ~CM_KCB_READ_ONLY_KEY;
    check_lwt("LWT unchanged after read-only negatives", body,
              LWT_SENTINEL);

    /* Final persisted state key 1: flags 0x5 then LWT
     * sentinel last (flags would bump LWT). */
    check("final set flags 0x5", set_flags(body, 0x5), 0);
    check("final set LWT sentinel",
          set_lwt(body, LWT_SENTINEL), 0);
    check_flags("final flags 0x5", body, 0x5);
    check_lwt("final LWT sentinel", body, LWT_SENTINEL);
    rt_cm_close_key_body(body); body = NULL;

    /* Key 2: LWT sentinel2 then flags 0xF (LWT bumped). */
    st = create_key(SKEY2, &body2);
    check("create Select\\RtSetInfo2XYZ", st, 0);
    if (st != 0) return 1;
    check("key2 set LWT sentinel2",
          set_lwt(body2, LWT_SENTINEL2), 0);
    check_lwt("key2 read LWT sentinel2", body2, LWT_SENTINEL2);
    t0 = now_ft();
    check("key2 set flags 0xF", set_flags(body2, 0xF), 0);
    t1 = now_ft();
    check_flags("key2 read flags 0xF", body2, 0xF);
    got = query_lwt(body2, &st);
    check("key2 query LWT after flags", st, 0);
    check_true("key2 LWT bumped to system time",
               got >= t0 && got <= t1 + 10000000ULL);
    rt_cm_close_key_body(body2); body2 = NULL;

    /* Deleted key: real bodies reject; deleted wins over
     * invalid flags (body checks Delete first). */
    st = create_key(SDEL, &del);
    check("create RtSetInfoDelXYZ", st, 0);
    check("delete RtSetInfoDelXYZ",
          GS_WRAP(rt_cm_delete_key(del, KernelMode)), 0);
    check("write-time on deleted key",
          set_lwt(del, LWT_SENTINEL), STATUS_KEY_DELETED);
    check("flags on deleted key", set_flags(del, 0x5),
          STATUS_KEY_DELETED);
    check("invalid flags on deleted key: deleted wins",
          set_flags(del, 0x10), STATUS_KEY_DELETED);
    rt_cm_close_key_body(del); del = NULL;

    flush_system();
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm setinfo create (write-time + user flags "
          "semantics exact)\n");
    return 0;
}
