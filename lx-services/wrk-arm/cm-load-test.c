/* Own glue: WRK cm load/unload-key closure proof. Real
 * CmLoadKey/CmUnloadKey (cmapi.o) + CmpCreateLinkNode
 * (cmparse.o) mount a second real hive (copy of the
 * DEFAULT default-profile hive, NTUSER-style fragment)
 * under Select\RtUserXYZ\<SID> in a copy of the SYSTEM
 * hive (membrane master stand-in, see cm-load-shims.c),
 * then query/set through the mounted hive, flush, unload,
 * remount, verify persistence. Exact negatives: UserMode
 * privilege, illegal flags, missing file, corrupt file,
 * mount over existing subkey, double-load same file/same
 * spot (donor already-loaded SUCCESS), unload with open
 * child (CANNOT_DELETE), unload non-mounted key, unload
 * master root, unload after unload (name gone). NAME
 * notify on the parent fires on mount. Two phases:
 * create (all of the above, final unload, flush SYSTEM
 * copy) and verify (fresh process: mount point absent in
 * flushed SYSTEM copy, remount user hive copy, values
 * exact, unload). Donor local/read-only, never committed.
 * Membrane only: container Wine proof is not PC proof, not
 * NK guest proof, driver not ready, not fully built. */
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
static WCHAR user_w[512], corrupt_w[512], missing_w[512];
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

int main(void) {
    NTSTATUS st;
    PVOID parent = NULL, existing = NULL, watch = NULL,
          mounted = NULL, child = NULL, tmp = NULL;
    void *ev = CreateEventA(0, 1, 0, 0);
    ULONG v;
    int rc, verify = 0;
    char *argv[8];
    int argc = 0;
    char *p = GetCommandLineA();
    while (*p && argc < 8) {
        while (*p == ' ') p++;
        if (!*p) break;
        argv[argc++] = p;
        while (*p && *p != ' ') p++;
        if (*p) *p++ = 0;
    }
    if (argc < 6) {
        out_s("usage: cm-load-test <system> <user> <corrupt> "
              "<missing> create|verify\n");
        return 2;
    }
    if (argv[5][0] == 'v') verify = 1;
    widen(user_w, argv[2]);
    widen(corrupt_w, argv[3]);
    widen(missing_w, argv[4]);
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        st = open_key(MOUNT, &tmp);
        check("verify mount point absent after unload+flush",
              st, STATUS_OBJECT_NAME_NOT_FOUND);
        st = open_key(PARENT, &parent);
        check("verify parent persisted", st, 0);
        if (parent) rt_cm_close_key_body(parent);
        st = load_key(MOUNT, user_w, 0, KernelMode);
        check("verify remount user hive", st, 0);
        if (st != 0) return 1;
        check_ulong("verify hive list count",
                    rt_cm_load_hive_list_count(), 2);
        check_ulong("verify hive file list count",
                    rt_cm_load_hive_file_count(), 1);
        st = open_key(MOUNT L"\\RtLoadXYZ", &child);
        check("verify open mounted child", st, 0);
        v = query_dword(child, L"RtVal", &st);
        check("verify RtVal query", st, 0);
        check_ulong("verify RtVal==7777", v, 7777);
        v = query_dword(child, L"RtVal2", &st);
        check("verify RtVal2 query", st, 0);
        check_ulong("verify RtVal2==8888", v, 8888);
        rt_cm_close_key_body(child); child = NULL;
        st = unload_key(MOUNT, 0, KernelMode);
        check("verify unload", st, 0);
        check_ulong("verify hive list after unload",
                    rt_cm_load_hive_list_count(), 1);
        check_ulong("verify hive file list after unload",
                    rt_cm_load_hive_file_count(), 0);
        flush_system();
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm load verify (remount persisted values, "
              "unload clean)\n");
        return 0;
    }

    /* Parent + existing subkey (mount-over-existing target). */
    st = create_key(PARENT, &parent);
    check("create Select\\RtUserXYZ", st, 0);
    if (st != 0) return 1;
    st = create_key(PARENT L"\\RtExistingXYZ", &existing);
    check("create RtExistingXYZ", st, 0);
    rt_cm_close_key_body(existing); existing = NULL;
    rt_cm_close_key_body(parent); parent = NULL;

    /* Exact negatives before mount. */
    st = load_key(MOUNT, user_w, 0, UserMode);
    check("load UserMode privilege", st,
          STATUS_PRIVILEGE_NOT_HELD);
    st = load_key(MOUNT, user_w, 0x80000000UL, KernelMode);
    check("load illegal flags", st, STATUS_INVALID_PARAMETER);
    st = load_key(MOUNT, missing_w, 0, KernelMode);
    check("load missing hive file", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    st = load_key(MOUNT, corrupt_w, 0, KernelMode);
    check("load corrupt hive file", st,
          STATUS_NOT_REGISTRY_FILE);
    st = load_key(PARENT L"\\RtExistingXYZ", user_w, 0,
                  KernelMode);
    check("load over existing subkey", st, STATUS_ACCESS_DENIED);
    st = open_key(PARENT L"\\RtExistingXYZ", &tmp);
    check("existing subkey still openable", st, 0);
    if (tmp) { rt_cm_close_key_body(tmp); tmp = NULL; }
    check_ulong("hive list still master only",
                rt_cm_load_hive_list_count(), 1);
    check_ulong("hive file list still empty",
                rt_cm_load_hive_file_count(), 0);
    st = unload_key(PARENT L"\\RtExistingXYZ", 0, KernelMode);
    check("unload non-mounted key", st,
          STATUS_INVALID_PARAMETER);
    st = unload_key(L"", 0, KernelMode);
    check("unload master root", st, STATUS_INVALID_PARAMETER);
    st = unload_key(MOUNT, 0, UserMode);
    check("unload UserMode privilege", st,
          STATUS_PRIVILEGE_NOT_HELD);
    st = unload_key(MOUNT, 0, KernelMode);
    check("unload not-yet-mounted", st,
          STATUS_OBJECT_NAME_NOT_FOUND);

    /* NAME watcher on parent subtree, then mount. */
    st = open_key(PARENT, &watch);
    check("open parent watcher", st, 0);
    st = GS_WRAP(rt_cm_notify_change_key(
        watch, REG_NOTIFY_CHANGE_NAME, TRUE, TRUE, ev,
        KernelMode));
    check("arm NAME watcher on parent", st, STATUS_PENDING);
    st = load_key(MOUNT, user_w, REG_NO_LAZY_FLUSH, KernelMode);
    check("load user hive at SID mount", st, 0);
    if (st != 0) return 1;
    check_true("NAME watcher signalled on mount",
               WaitForSingleObject(ev, 0) == 0);
    st = GS_WRAP(rt_cm_close_key_body_notify(watch));
    check("close parent watcher", st, 0);
    watch = NULL;
    check_ulong("hive list count after mount",
                rt_cm_load_hive_list_count(), 2);
    check_ulong("hive file list count after mount",
                rt_cm_load_hive_file_count(), 1);
    check_true("quota-allowed reached by CmLoadKey",
               rt_cm_load_quota_calls() > 0);
    out_s("  hive open calls=");
    out_dec(rt_cm_load_hive_open_calls()); out_s("\n");

    /* Double-load same file, same spot: donor already-loaded
     * SUCCESS, still one mounted hive. */
    st = load_key(MOUNT, user_w, 0, KernelMode);
    check("double-load same file/same spot", st, 0);
    check_ulong("hive list count after double-load",
                rt_cm_load_hive_list_count(), 2);
    check_ulong("hive file list after double-load",
                rt_cm_load_hive_file_count(), 1);

    /* Query/set through the mounted hive. */
    st = open_key(MOUNT, &mounted);
    check("open mounted root", st, 0);
    check_true("mounted root KCB hive != master",
               ((PCM_KEY_BODY)mounted)->KeyControlBlock->KeyHive !=
                   &cmhive.Hive);
    check_true("mounted root KEY_HIVE_ENTRY flag",
               (((PCM_KEY_BODY)mounted)->KeyControlBlock->Flags &
                KEY_HIVE_ENTRY) != 0);
    v = 1111;
    st = set_value(mounted, L"RtRootVal", 4, &v, 4);
    check("set RtRootVal on mounted root", st, 0);
    st = create_key(MOUNT L"\\RtLoadXYZ", &child);
    check("create child in mounted hive", st, 0);
    v = 7777;
    st = set_value(child, L"RtVal", 4, &v, 4);
    check("set RtVal=7777 in mounted hive", st, 0);
    v = query_dword(child, L"RtVal", &st);
    check("query RtVal in mounted hive", st, 0);
    check_ulong("RtVal==7777", v, 7777);
    st = GS_WRAP(rt_cm_flush_key(child, KernelMode));
    check("flush mounted child (CmFlushKey)", st, 0);

    /* Unload with open child/root bodies: CANNOT_DELETE. */
    st = unload_key(MOUNT, 0, KernelMode);
    check("unload with open subkeys", st, STATUS_CANNOT_DELETE);
    rt_cm_close_key_body(child); child = NULL;
    rt_cm_close_key_body(mounted); mounted = NULL;
    st = unload_key(MOUNT, 0, KernelMode);
    check("unload after closing subkeys", st, 0);
    check_ulong("hive list after unload",
                rt_cm_load_hive_list_count(), 1);
    check_ulong("hive file list after unload",
                rt_cm_load_hive_file_count(), 0);
    st = open_key(MOUNT, &tmp);
    check("mount point gone after unload", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    st = unload_key(MOUNT, 0, KernelMode);
    check("unload again (gone)", st,
          STATUS_OBJECT_NAME_NOT_FOUND);

    /* Remount: persistence of flushed + unload-flushed data. */
    st = load_key(MOUNT, user_w, 0, KernelMode);
    check("remount user hive", st, 0);
    if (st != 0) return 1;
    st = open_key(MOUNT, &mounted);
    check("reopen mounted root", st, 0);
    v = query_dword(mounted, L"RtRootVal", &st);
    check("query RtRootVal after remount", st, 0);
    check_ulong("RtRootVal==1111", v, 1111);
    st = open_key(MOUNT L"\\RtLoadXYZ", &child);
    check("reopen mounted child", st, 0);
    v = query_dword(child, L"RtVal", &st);
    check("query RtVal after remount", st, 0);
    check_ulong("RtVal==7777 after remount", v, 7777);
    v = 8888;
    st = set_value(child, L"RtVal2", 4, &v, 4);
    check("set RtVal2=8888 (unload flush persists)", st, 0);
    rt_cm_close_key_body(child); child = NULL;
    rt_cm_close_key_body(mounted); mounted = NULL;
    st = unload_key(MOUNT, 0, KernelMode);
    check("final unload (flushes RtVal2)", st, 0);
    flush_system();
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm load create (real CmLoadKey/CmUnloadKey, "
          "mount/query/set/flush/unload/remount exact)\n");
    return 0;
}
