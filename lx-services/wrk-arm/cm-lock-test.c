/* Own glue: WRK cm lock-key-for-write closure proof.
 * Real CmLockKcbForWrite (cmapi.o, already linked by
 * the value/query lanes, never exercised) via own
 * NtLockRegistryKey-shaped wrapper in cm-lock-shims.c.
 * Relevance, plain words: registry truth and locking
 * are core to one root/session/shell/profile -- the
 * UE-V profile hive, NK arms and fences need a key
 * locked against writes exactly like Windows, or
 * profile/session state races while Windows apps run
 * natively on Linux under one coherent profile.
 * Proven exact (container Wine, SYSTEM hive copy
 * only): lock sets read-only + no-delay-close ExtFlags
 * bits (other bits preserved) and adds exactly one
 * artificial KCB refcount per call; second lock
 * succeeds again, another refcount, bits unchanged
 * (no unlock verb exists in the donor contract);
 * locked key blocks writes -- set-information
 * (write-time and user-flags) STATUS_ACCESS_DENIED
 * with values unchanged, real subkey create under the
 * locked parent STATUS_ACCESS_DENIED and the child
 * stays absent, while reads (value query, existing
 * child open) still succeed exact; sibling key stays
 * writable (set value + set-information exact) so the
 * lock is per-KCB, not global; UserMode
 * STATUS_PRIVILEGE_NOT_HELD (wins over NULL body,
 * donor privilege-first order), NULL/wrong-type body
 * STATUS_INVALID_PARAMETER, deleted key
 * STATUS_KEY_DELETED with no bits/refcount change;
 * closing the body does not clear the tag (artificial
 * refcount keeps the KCB, reopened body is the same
 * locked KCB and still blocks set-information).
 * Verify phase (fresh process, reopen flushed copy):
 * key/value/child persist exact and the lock tag does
 * NOT persist (in-memory only, donor semantics) --
 * set-information and subkey create succeed again.
 * Donor local/read-only, never committed. Membrane
 * only: container Wine proof is not PC proof, not NK
 * guest proof, driver not ready, RustyTree not fully
 * built. */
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
NTSTATUS rt_cm_lock_registry_key(void*, KPROCESSOR_MODE);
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




#define LKEY L"Select\\RtLockXYZ"
#define LCHILD L"Select\\RtLockXYZ\\Child"
#define LNEWCHILD L"Select\\RtLockXYZ\\NewChild"
#define LSIB L"Select\\RtLockSibXYZ"
#define LDEL L"Select\\RtLockDelXYZ"
#define LWT_SENTINEL 0x0123456789ABCDEFULL

static NTSTATUS lock_key(PVOID body, KPROCESSOR_MODE mode) {
    return GS_WRAP(rt_cm_lock_registry_key(body, mode));
}
static NTSTATUS set_lwt(PVOID body, unsigned long long v) {
    LARGE_INTEGER li; li.QuadPart = (LONGLONG)v;
    return GS_WRAP(rt_cm_set_information_key(
        body, KeyWriteTimeInformation, &li, sizeof li,
        KernelMode));
}
static NTSTATUS set_flags(PVOID body, ULONG v) {
    return GS_WRAP(rt_cm_set_information_key(
        body, KeyUserFlagsInformation, &v, sizeof v,
        KernelMode));
}
static PCM_KEY_CONTROL_BLOCK kcb_of(PVOID body) {
    return ((PCM_KEY_BODY)body)->KeyControlBlock;
}

int main(void) {
    NTSTATUS st;
    PVOID body = NULL, child = NULL, sib = NULL, del = NULL;
    PVOID tmp = NULL;
    int rc, verify = 0, argc = 0;
    char *argv[8];
    char *p = GetCommandLineA();
    CM_KEY_BODY fake;
    ULONG ext_before, ref_before, val;
    while (*p && argc < 8) {
        while (*p == ' ') p++;
        if (!*p) break;
        argv[argc++] = p;
        while (*p && *p != ' ') p++;
        if (*p) *p++ = 0;
    }
    if (argc < 3) {
        out_s("usage: cm-lock-test <system> create|verify\n");
        return 2;
    }
    if (argv[2][0] == 'v') verify = 1;
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        st = open_key(LKEY, &body);
        check("verify open RtLockXYZ", st, 0);
        if (st != 0) return 1;
        val = query_dword(body, L"Keep", &st);
        check("verify query Keep", st, 0);
        check_ulong("verify Keep value", val, 0x10C4);
        check_true("verify lock tag not persisted (read-only clear)",
                   !(kcb_of(body)->ExtFlags &
                     CM_KCB_READ_ONLY_KEY));
        check("verify set LWT succeeds (lock in-memory only)",
              set_lwt(body, LWT_SENTINEL), 0);
        check("verify set flags succeeds", set_flags(body, 0x5), 0);
        st = open_key(LCHILD, &child);
        check("verify open existing Child", st, 0);
        if (child) { rt_cm_close_key_body(child); child = NULL; }
        st = create_key(LNEWCHILD, &tmp);
        check("verify create NewChild succeeds after reopen",
              st, 0);
        if (tmp) { rt_cm_close_key_body(tmp); tmp = NULL; }
        rt_cm_close_key_body(body); body = NULL;
        st = open_key(LSIB, &sib);
        check("verify open sibling", st, 0);
        if (sib) {
            val = query_dword(sib, L"SibVal", &st);
            check("verify query SibVal", st, 0);
            check_ulong("verify SibVal value", val, 0x51B);
            rt_cm_close_key_body(sib); sib = NULL;
        }
        st = open_key(LDEL, &del);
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
        out_s("PASS cm lock verify (contents persist, lock "
              "tag in-memory only)\n");
        return 0;
    }

    st = create_key(LKEY, &body);
    check("create Select\\RtLockXYZ", st, 0);
    if (st != 0) return 1;
    val = 0x10C4;
    check("set Keep before lock",
          set_value(body, L"Keep", 4, &val, 4), 0);
    st = create_key(LCHILD, &child);
    check("create Child before lock", st, 0);
    if (child) { rt_cm_close_key_body(child); child = NULL; }
    check("set LWT sentinel before lock",
          set_lwt(body, LWT_SENTINEL), 0);
    check_true("initially not read-only",
               !(kcb_of(body)->ExtFlags & CM_KCB_READ_ONLY_KEY));

    /* Wrapper negatives, donor order: privilege first. */
    check("UserMode lock denied", lock_key(body, UserMode),
          STATUS_PRIVILEGE_NOT_HELD);
    check("UserMode wins over NULL body",
          lock_key(NULL, UserMode), STATUS_PRIVILEGE_NOT_HELD);
    check("NULL body", lock_key(NULL, KernelMode),
          STATUS_INVALID_PARAMETER);
    memset(&fake, 0, sizeof fake);
    check("wrong-type body", lock_key(&fake, KernelMode),
          STATUS_INVALID_PARAMETER);
    check_true("still not read-only after negatives",
               !(kcb_of(body)->ExtFlags & CM_KCB_READ_ONLY_KEY));

    /* The real lock: bits + exactly one artificial ref. */
    ext_before = kcb_of(body)->ExtFlags;
    ref_before = kcb_of(body)->RefCount;
    check("lock RtLockXYZ", lock_key(body, KernelMode), 0);
    check_true("read-only bit set",
               (kcb_of(body)->ExtFlags & CM_KCB_READ_ONLY_KEY) != 0);
    check_true("no-delay-close bit set",
               (kcb_of(body)->ExtFlags &
                CM_KCB_NO_DELAY_CLOSE) != 0);
    check_ulong("other ExtFlags bits preserved",
                kcb_of(body)->ExtFlags &
                    ~(ULONG)(CM_KCB_READ_ONLY_KEY |
                             CM_KCB_NO_DELAY_CLOSE),
                ext_before &
                    ~(ULONG)(CM_KCB_READ_ONLY_KEY |
                             CM_KCB_NO_DELAY_CLOSE));
    check_ulong("artificial refcount +1",
                kcb_of(body)->RefCount, ref_before + 1);

    /* Second lock: no unlock verb; succeeds, ref +1 again. */
    check("second lock succeeds", lock_key(body, KernelMode), 0);
    check_ulong("second artificial refcount +1",
                kcb_of(body)->RefCount, ref_before + 2);
    check_true("bits still set after second lock",
               (kcb_of(body)->ExtFlags &
                (CM_KCB_READ_ONLY_KEY |
                 CM_KCB_NO_DELAY_CLOSE)) ==
                   (CM_KCB_READ_ONLY_KEY |
                    CM_KCB_NO_DELAY_CLOSE));

    /* Locked key blocks writes, reads still exact. */
    check("set LWT on locked key denied",
          set_lwt(body, 0x0FEDCBA987654321ULL),
          STATUS_ACCESS_DENIED);
    check("set flags on locked key denied",
          set_flags(body, 0x5), STATUS_ACCESS_DENIED);
    val = query_dword(body, L"Keep", &st);
    check("query Keep on locked key", st, 0);
    check_ulong("Keep unchanged", val, 0x10C4);
    st = create_key(LNEWCHILD, &tmp);
    check("create subkey under locked parent denied", st,
          STATUS_ACCESS_DENIED);
    if (tmp) { rt_cm_close_key_body(tmp); tmp = NULL; }
    st = open_key(LNEWCHILD, &tmp);
    check("denied child stays absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    if (tmp) { rt_cm_close_key_body(tmp); tmp = NULL; }
    st = open_key(LCHILD, &child);
    check("open existing Child under locked parent", st, 0);
    if (child) { rt_cm_close_key_body(child); child = NULL; }

    /* Sibling stays writable: lock is per-KCB. */
    st = create_key(LSIB, &sib);
    check("create sibling", st, 0);
    val = 0x51B;
    check("set SibVal on sibling",
          set_value(sib, L"SibVal", 4, &val, 4), 0);
    check("set flags on sibling", set_flags(sib, 0x5), 0);
    check_true("sibling not read-only",
               !(kcb_of(sib)->ExtFlags & CM_KCB_READ_ONLY_KEY));
    rt_cm_close_key_body(sib); sib = NULL;

    /* Closing the body does not clear the tag: artificial
     * refcount keeps the same locked KCB alive. */
    {
        PCM_KEY_CONTROL_BLOCK locked_kcb = kcb_of(body);
        rt_cm_close_key_body(body); body = NULL;
        st = open_key(LKEY, &body);
        check("reopen locked key same process", st, 0);
        check_true("reopened body is same locked KCB",
                   body && kcb_of(body) == locked_kcb);
        check_true("tag survives body close",
                   body && (kcb_of(body)->ExtFlags &
                            CM_KCB_READ_ONLY_KEY) != 0);
        check("set LWT still denied after reopen",
              set_lwt(body, 0), STATUS_ACCESS_DENIED);
        rt_cm_close_key_body(body); body = NULL;
    }

    /* Deleted key: real body rejects, nothing changes. */
    st = create_key(LDEL, &del);
    check("create RtLockDelXYZ", st, 0);
    check("delete RtLockDelXYZ",
          GS_WRAP(rt_cm_delete_key(del, KernelMode)), 0);
    ext_before = kcb_of(del)->ExtFlags;
    ref_before = kcb_of(del)->RefCount;
    check("lock deleted key", lock_key(del, KernelMode),
          STATUS_KEY_DELETED);
    check_ulong("deleted ExtFlags unchanged",
                kcb_of(del)->ExtFlags, ext_before);
    check_ulong("deleted RefCount unchanged",
                kcb_of(del)->RefCount, ref_before);
    check("UserMode lock deleted: privilege wins",
          lock_key(del, UserMode), STATUS_PRIVILEGE_NOT_HELD);
    rt_cm_close_key_body(del); del = NULL;

    flush_system();
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm lock create (lock tag, write block, "
          "negatives exact)\n");
    return 0;
}
