/* Own glue: WRK cm save/restore-key closure proof. Real
 * CmSaveKey/CmRestoreKey/CmDumpKey (cmsavres.o) + real
 * CmpCopyKeyPartial/CmpCopyTree (cmtrecpy.o) on the proven
 * load closure: a profile subtree created in the mounted
 * DEFAULT hive copy (Select\RtUserXYZ\<SID>\RtProfileXYZ,
 * the UE-V profile-capture shape) is saved to a hive file,
 * mutated, restored over itself and over a differently
 * named target, values/subkeys exact after restore.
 * Exact negatives: UserMode privilege (save/save-ex/
 * restore), illegal SaveEx format, save/restore over the
 * master (SYSTEM-copy) hive ACCESS_DENIED, restore
 * corrupt file NOT_REGISTRY_FILE, refresh+force combo
 * INVALID_PARAMETER, restore with open subkey no-force
 * CANNOT_DELETE then REG_FORCE_RESTORE success with the
 * open child marked deleted, save deleted key
 * KEY_DELETED. Saved file checked on disk: regf
 * signature, minor 3 standard / 5 latest. Two phases:
 * create (all of the above, flush, unload) and verify
 * (fresh process: remount, restored profile+target exact,
 * mutation-only subkey absent, unload). Donor
 * local/read-only, never committed. Membrane only:
 * container Wine proof is not PC proof, not NK guest
 * proof, driver not ready, not fully built. */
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
NTSTATUS rt_cm_save_key(void*, void*, KPROCESSOR_MODE);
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
static WCHAR user_w[512], corrupt_w[512], missing_w[512];
static char saved_path[512];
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


#define PROFILE MOUNT L"\\RtProfileXYZ"
#define TARGET MOUNT L"\\RtTargetXYZ"

static void *open_file_rw(const char *path, unsigned long disp) {
    return CreateFileA(path, 0xC0000000UL, 1, 0, disp, 0x80, 0);
}
static void check_saved_file(ULONG want_minor) {
    unsigned char hdr[64];
    unsigned long got = 0, size;
    void *f = open_file_rw(saved_path, 3);
    check_true("saved file reopen", f != (void *)-1);
    if (f == (void *)-1) return;
    size = GetFileSize(f, 0);
    out_s("  saved size="); out_dec(size); out_s("\n");
    check_true("saved size > 4096", size > 4096);
    check_true("saved header read",
               ReadFile(f, hdr, 64, &got, 0) && got == 64);
    check_true("saved regf signature",
               hdr[0] == 'r' && hdr[1] == 'e' && hdr[2] == 'g' &&
               hdr[3] == 'f');
    check_ulong("saved major", *(ULONG *)(hdr + 20), 1);
    check_ulong("saved minor", *(ULONG *)(hdr + 24), want_minor);
    check_ulong("saved seq1==seq2", *(ULONG *)(hdr + 4),
                *(ULONG *)(hdr + 8));
    CloseHandle(f);
}
static unsigned char big_data[5000];
static ULONG big_checksum(const unsigned char *p, ULONG n) {
    ULONG i, sum = 0;
    for (i = 0; i < n; i++) sum += p[i] * (i + 1);
    return sum;
}
static void check_profile_exact(PVOID profile, const char *tag) {
    NTSTATUS st;
    ULONG v, type, len;
    PVOID child = NULL, grand = NULL, tmp = NULL;
    out_s(tag); out_s("\n");
    v = query_dword(profile, L"RtDword", &st);
    check("  RtDword query", st, 0);
    check_ulong("  RtDword==4242", v, 4242);
    v = query_dword(profile, L"", &st);
    check("  default value query", st, 0);
    check_ulong("  default==31337", v, 31337);
    st = query_partial(profile, L"RtSz", &type, &len);
    check("  RtSz query", st, 0);
    check_ulong("  RtSz type", type, 1);
    check_ulong("  RtSz len", len, 18);
    check_true("  RtSz data exact",
               memcmp(((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                          ->Data,
                      L"hello-rt", 18) == 0);
    st = query_partial(profile, L"RtBin", &type, &len);
    check("  RtBin query", st, 0);
    check_ulong("  RtBin type", type, 3);
    check_ulong("  RtBin len", len, 8);
    check_true("  RtBin data exact",
               memcmp(((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                          ->Data,
                      "\xde\xad\xbe\xef\x01\x02\x03\x04", 8) == 0);
    st = query_partial(profile, L"RtBig", &type, &len);
    check("  RtBig query", st, 0);
    check_ulong("  RtBig len", len, 5000);
    check_ulong("  RtBig checksum",
                big_checksum(
                    ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                        ->Data,
                    5000),
                big_checksum(big_data, 5000));
    st = open_key(PROFILE L"\\RtChildXYZ", &child);
    check("  open RtChildXYZ", st, 0);
    if (child) {
        v = query_dword(child, L"RtChildVal", &st);
        check("  RtChildVal query", st, 0);
        check_ulong("  RtChildVal==111", v, 111);
        rt_cm_close_key_body(child);
    }
    st = open_key(PROFILE L"\\RtChildXYZ\\RtGrandXYZ", &grand);
    check("  open RtGrandXYZ", st, 0);
    if (grand) {
        v = query_dword(grand, L"RtGrandVal", &st);
        check("  RtGrandVal query", st, 0);
        check_ulong("  RtGrandVal==222", v, 222);
        rt_cm_close_key_body(grand);
    }
    st = open_key(PROFILE L"\\RtExtraXYZ", &tmp);
    check("  RtExtraXYZ absent", st, STATUS_OBJECT_NAME_NOT_FOUND);
    if (tmp) rt_cm_close_key_body(tmp);
}

int main(void) {
    NTSTATUS st;
    PVOID parent = NULL, profile = NULL, child = NULL,
          grand = NULL, target = NULL, tmp = NULL, master = NULL;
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
    if (argc < 7) {
        out_s("usage: cm-savres-test <system> <user> <saved> "
              "<corrupt> <missing> create|verify\n");
        return 2;
    }
    if (argv[6][0] == 'v') verify = 1;
    widen(user_w, argv[2]);
    widen(corrupt_w, argv[4]);
    widen(missing_w, argv[5]);
    for (i = 0; argv[3][i] && i < 500; i++)
        saved_path[i] = argv[3][i];
    saved_path[i] = 0;
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        st = load_key(MOUNT, user_w, 0, KernelMode);
        check("verify remount user hive", st, 0);
        if (st != 0) return 1;
        st = open_key(PROFILE, &profile);
        check("verify open restored profile", st, 0);
        check_profile_exact(profile, "verify profile exact:");
        rt_cm_close_key_body(profile); profile = NULL;
        st = open_key(TARGET, &target);
        check("verify open restored target", st, 0);
        v = query_dword(target, L"RtDword", &st);
        check("verify target RtDword query", st, 0);
        check_ulong("verify target RtDword==4242", v, 4242);
        st = open_key(TARGET L"\\RtJunkXYZ", &tmp);
        check("verify target junk absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (tmp) rt_cm_close_key_body(tmp);
        rt_cm_close_key_body(target); target = NULL;
        check_saved_file(5);
        st = unload_key(MOUNT, 0, KernelMode);
        check("verify unload", st, 0);
        flush_system();
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm savres verify (restored profile+target "
              "persisted exact)\n");
        return 0;
    }

    /* Mount profile hive, build the profile subtree. */
    st = create_key(PARENT, &parent);
    check("create Select\\RtUserXYZ", st, 0);
    if (st != 0) return 1;
    rt_cm_close_key_body(parent); parent = NULL;
    st = load_key(MOUNT, user_w, 0, KernelMode);
    check("load user hive at SID mount", st, 0);
    if (st != 0) return 1;
    st = create_key(PROFILE, &profile);
    check("create RtProfileXYZ in mounted hive", st, 0);
    if (st != 0) return 1;
    v = 4242;
    st = set_value(profile, L"RtDword", 4, &v, 4);
    check("set RtDword=4242", st, 0);
    v = 31337;
    st = set_value(profile, L"", 4, &v, 4);
    check("set default=31337", st, 0);
    st = set_value(profile, L"RtSz", 1, (void *)L"hello-rt", 18);
    check("set RtSz", st, 0);
    st = set_value(profile, L"RtBin", 3,
                   (void *)"\xde\xad\xbe\xef\x01\x02\x03\x04", 8);
    check("set RtBin", st, 0);
    st = set_value(profile, L"RtBig", 3, big_data, 5000);
    check("set RtBig 5000B", st, 0);
    st = create_key(PROFILE L"\\RtChildXYZ", &child);
    check("create RtChildXYZ", st, 0);
    v = 111;
    st = set_value(child, L"RtChildVal", 4, &v, 4);
    check("set RtChildVal=111", st, 0);
    rt_cm_close_key_body(child); child = NULL;
    st = create_key(PROFILE L"\\RtChildXYZ\\RtGrandXYZ", &grand);
    check("create RtGrandXYZ", st, 0);
    v = 222;
    st = set_value(grand, L"RtGrandVal", 4, &v, 4);
    check("set RtGrandVal=222", st, 0);
    rt_cm_close_key_body(grand); grand = NULL;

    /* Exact negatives before save. */
    {
        void *f = open_file_rw(saved_path, 2);
        check_true("saved file create", f != (void *)-1);
        st = GS_WRAP(rt_cm_save_key(profile, f, UserMode));
        check("save UserMode privilege", st,
              STATUS_PRIVILEGE_NOT_HELD);
        st = GS_WRAP(rt_cm_save_key_ex(profile, f, 0x8000,
                                       KernelMode));
        check("save-ex illegal format", st,
              STATUS_INVALID_PARAMETER);
        st = GS_WRAP(rt_cm_restore_key(profile, f, 0, UserMode));
        check("restore UserMode privilege", st,
              STATUS_PRIVILEGE_NOT_HELD);
        st = GS_WRAP(rt_cm_restore_key(
            profile, f, REG_REFRESH_HIVE | REG_FORCE_RESTORE,
            KernelMode));
        check("restore refresh+force combo", st,
              STATUS_INVALID_PARAMETER);
        CloseHandle(f);
    }
    st = open_key(L"Select", &master);
    check("open master Select", st, 0);
    {
        void *f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_key(master, f, KernelMode));
        check("save master-hive key", st, STATUS_ACCESS_DENIED);
        st = GS_WRAP(rt_cm_restore_key(master, f, 0, KernelMode));
        check("restore over master-hive key", st,
              STATUS_ACCESS_DENIED);
        CloseHandle(f);
    }
    rt_cm_close_key_body(master); master = NULL;

    /* Save standard format, check the file on disk. */
    {
        void *f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_key(profile, f, KernelMode));
        check("save profile (standard)", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    check_saved_file(3);
    out_s("  init-hive calls=");
    out_dec(rt_cm_savres_init_hive_calls()); out_s("\n");
    check_ulong("hive list still master+user (temp freed)",
                rt_cm_load_hive_list_count(), 2);

    /* Mutate the profile away from the saved state. */
    v = 9999;
    st = set_value(profile, L"RtDword", 4, &v, 4);
    check("mutate RtDword=9999", st, 0);
    {
        UNICODE_STRING us;
        make_us(&us, L"RtSz");
        st = GS_WRAP(rt_cm_delete_value_key(profile, &us,
                                            KernelMode));
        check("mutate delete RtSz", st, 0);
    }
    st = create_key(PROFILE L"\\RtExtraXYZ", &tmp);
    check("mutate create RtExtraXYZ", st, 0);
    v = 666;
    st = set_value(tmp, L"RtExtraVal", 4, &v, 4);
    check("mutate set RtExtraVal", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    st = open_key(PROFILE L"\\RtChildXYZ", &child);
    check("mutate open child", st, 0);
    v = 555;
    st = set_value(child, L"RtChildVal", 4, &v, 4);
    check("mutate RtChildVal=555", st, 0);
    st = open_key(PROFILE L"\\RtChildXYZ\\RtGrandXYZ", &grand);
    check("mutate open grand", st, 0);
    st = GS_WRAP(rt_cm_delete_key(grand, KernelMode));
    check("mutate delete RtGrandXYZ", st, 0);
    rt_cm_close_key_body(grand); grand = NULL;

    /* Restore with open subkey, no force: CANNOT_DELETE.
     * Then close and restore for real. */
    {
        void *f = open_file_rw(saved_path, 3);
        st = GS_WRAP(rt_cm_restore_key(profile, f, 0, KernelMode));
        check("restore with open subkey no-force", st,
              STATUS_CANNOT_DELETE);
        CloseHandle(f);
    }
    rt_cm_close_key_body(child); child = NULL;
    {
        void *f = open_file_rw(saved_path, 3);
        st = GS_WRAP(rt_cm_restore_key(profile, f, 0, KernelMode));
        check("restore profile over mutated", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    check_profile_exact(profile, "after restore exact:");

    /* Force restore with open subkey: child marked deleted. */
    st = open_key(PROFILE L"\\RtChildXYZ", &child);
    check("force open child", st, 0);
    {
        void *f = open_file_rw(saved_path, 3);
        st = GS_WRAP(rt_cm_restore_key(profile, f,
                                       REG_FORCE_RESTORE,
                                       KernelMode));
        check("force restore with open subkey", st, 0);
        CloseHandle(f);
    }
    v = 777;
    st = set_value(child, L"RtChildVal", 4, &v, 4);
    check("set on force-deleted child", st, STATUS_KEY_DELETED);
    rt_cm_close_key_body(child); child = NULL;
    check_profile_exact(profile, "after force restore exact:");

    /* SaveEx latest + no-compression dump, then latest again
     * so the saved file verify phase checks is minor 5. */
    {
        void *f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_key_ex(profile, f,
                                       REG_LATEST_FORMAT,
                                       KernelMode));
        check("save-ex latest", st, 0);
        CloseHandle(f);
    }
    check_saved_file(5);
    {
        void *f = open_file_rw(saved_path, 2);
        unsigned long size;
        st = GS_WRAP(rt_cm_save_key_ex(profile, f,
                                       REG_NO_COMPRESSION,
                                       KernelMode));
        check("save-ex no-compression non-root", st,
              STATUS_INVALID_PARAMETER);
        st = open_key(MOUNT, &tmp);
        check("open mounted root for dump", st, 0);
        st = GS_WRAP(rt_cm_save_key_ex(tmp, f,
                                       REG_NO_COMPRESSION,
                                       KernelMode));
        check("save-ex no-compression hive root (CmDumpKey)",
              st, 0);
        rt_cm_close_key_body(tmp); tmp = NULL;
        size = GetFileSize(f, 0);
        out_s("  dump size="); out_dec(size); out_s("\n");
        check_true("dump size > 0", size > 0);
        CloseHandle(f);
        f = open_file_rw(saved_path, 2);
        st = GS_WRAP(rt_cm_save_key_ex(profile, f,
                                       REG_LATEST_FORMAT,
                                       KernelMode));
        check("save-ex latest again", st, 0);
        CloseHandle(f);
    }
    check_saved_file(5);

    /* Restore over a differently named junk target: root
     * takes the target name, contents are the profile. */
    st = create_key(TARGET, &target);
    check("create RtTargetXYZ", st, 0);
    v = 1234;
    st = set_value(target, L"RtJunkVal", 4, &v, 4);
    check("set target junk value", st, 0);
    st = create_key(TARGET L"\\RtJunkXYZ", &tmp);
    check("create target junk subkey", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    {
        void *f = open_file_rw(saved_path, 3);
        st = GS_WRAP(rt_cm_restore_key(target, f, 0, KernelMode));
        check("restore over differently named target", st, 0);
        CloseHandle(f);
    }
    if (st != 0) return 1;
    v = query_dword(target, L"RtDword", &st);
    check("target RtDword query", st, 0);
    check_ulong("target RtDword==4242", v, 4242);
    st = open_key(TARGET L"\\RtChildXYZ\\RtGrandXYZ", &grand);
    check("target grand restored", st, 0);
    if (grand) rt_cm_close_key_body(grand);
    grand = NULL;
    st = open_key(TARGET L"\\RtJunkXYZ", &tmp);
    check("target junk subkey gone", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    if (tmp) rt_cm_close_key_body(tmp);
    tmp = NULL;

    /* Corrupt source + deleted-key negatives. */
    {
        char corrupt_path[512];
        void *f;
        for (i = 0; corrupt_w[i] && i < 500; i++)
            corrupt_path[i] = (char)corrupt_w[i];
        corrupt_path[i] = 0;
        f = open_file_rw(corrupt_path, 3);
        check_true("corrupt file open", f != (void *)-1);
        st = GS_WRAP(rt_cm_restore_key(profile, f, 0, KernelMode));
        check("restore corrupt file", st,
              STATUS_NOT_REGISTRY_FILE);
        CloseHandle(f);
    }
    st = create_key(MOUNT L"\\RtTempXYZ", &tmp);
    check("create RtTempXYZ", st, 0);
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtTempXYZ", st, 0);
    {
        void *f = open_file_rw(saved_path, 3);
        st = GS_WRAP(rt_cm_save_key(tmp, f, KernelMode));
        check("save deleted key", st, STATUS_KEY_DELETED);
        st = GS_WRAP(rt_cm_restore_key(tmp, f, 0, KernelMode));
        check("restore over deleted key", st,
              STATUS_CANNOT_DELETE);
        CloseHandle(f);
    }
    rt_cm_close_key_body(tmp); tmp = NULL;

    /* Flush, close, unload; verify phase reopens. */
    st = GS_WRAP(rt_cm_flush_key(profile, KernelMode));
    check("flush profile (CmFlushKey)", st, 0);
    rt_cm_close_key_body(profile); profile = NULL;
    rt_cm_close_key_body(target); target = NULL;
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
    out_s("PASS cm savres create (real CmSaveKey/CmRestoreKey, "
          "save/mutate/restore/force exact)\n");
    return 0;
}
