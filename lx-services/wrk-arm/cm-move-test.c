/* Own glue: WRK cm move/compress closure proof.
 * Real CmMoveKey + CmCompressKey (cmapi.o, already linked
 * by the value/query lanes, never exercised) via own
 * NtCompactKeys/NtCompressKey-shaped wrappers in
 * cm-move-shims.c. Relevance, plain words: registry
 * truth is core to one root/session/shell/profile --
 * UE-V profile hive and fence profile need real NT
 * registry semantics answered by our arm, not stubs;
 * move/compress are remaining cm verbs.
 * Proven exact (container Wine, SYSTEM + DEFAULT hive
 * copies only): compact moves a stable key (with values,
 * big value, subkey) to a new cell at/past the donor
 * GrowOffset, contents exact via same body and reopened
 * path, parent subkey count exact; two-key compact moves
 * both to distinct new cells; volatile key compact is a
 * SUCCESS no-op (cell unchanged); root in array ->
 * STATUS_INVALID_PARAMETER recorded while the other key
 * still moves (donor continue-on-error); deleted entry
 * -> STATUS_KEY_DELETED pre-scan, nothing moves;
 * different-hive entry -> STATUS_INVALID_PARAMETER,
 * nothing moves; count 0 SUCCESS, huge count / NULL
 * array / NULL / wrong-type entry INVALID_PARAMETER,
 * UserMode STATUS_PRIVILEGE_NOT_HELD even count 0
 * (donor privilege-first order). Compress: mounted
 * DEFAULT hive bloated with big values then deleted
 * (free bins >= 25% precondition checked exact), real
 * CmCompressKey shrinks stable length, keeper key exact
 * via pre-existing body (remapped KCB) and reopened
 * path; second compress is the real HvAutoCompressCheck
 * no-op SUCCESS with length unchanged; non-root
 * INVALID_PARAMETER, deleted KEY_DELETED (wins over
 * non-root), UserMode PRIVILEGE_NOT_HELD (wins over
 * NULL), NULL/wrong-type INVALID_PARAMETER; master
 * SYSTEM root follows donor order exact for its measured
 * free-bin level (no-op SUCCESS below 25%, else
 * INVALID_PARAMETER). Two phases: create (move +
 * compress, flush/unload) and verify (fresh process,
 * reopen + remount, moved/compressed contents exact,
 * compressed file still small). Donor local/read-only,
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
NTSTATUS rt_cm_compact_keys(ULONG, void**, KPROCESSOR_MODE);
NTSTATUS rt_cm_compress_key(void*, KPROCESSOR_MODE);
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





#define MPARENT L"Select\\RtMoveXYZ"
#define MCHILD L"Select\\RtMoveXYZ\\RtMoveChildXYZ"
#define MGRAND L"Select\\RtMoveXYZ\\RtMoveChildXYZ\\RtMoveGrandXYZ"
#define MKEY2 L"Select\\RtMove2XYZ"
#define MDEL L"Select\\RtMoveDelXYZ"
#define MVOL L"Select\\RtMoveVolXYZ"
#define KEEP MOUNT L"\\RtKeepXYZ"
#define KEEPSUB MOUNT L"\\RtKeepXYZ\\RtKeepSubXYZ"

static unsigned char big_data[5000];
static unsigned char bloat_data[12000];
static ULONG big_checksum(const unsigned char *p, ULONG n) {
    ULONG i, sum = 0;
    for (i = 0; i < n; i++) sum += p[i] * (i + 1);
    return sum;
}
static HCELL_INDEX cell_of(PVOID body) {
    return ((PCM_KEY_BODY)body)->KeyControlBlock->KeyCell;
}
static PHHIVE hive_of(PVOID body) {
    return ((PCM_KEY_BODY)body)->KeyControlBlock->KeyHive;
}
static ULONG free_bin_space(PHHIVE hive) {
    ULONG total = 0;
    PLIST_ENTRY anchor = &hive->Storage[Stable].FreeBins;
    PLIST_ENTRY e = anchor->Flink;
    while (e != anchor) {
        PFREE_HBIN fb = CONTAINING_RECORD(e, FREE_HBIN, ListEntry);
        total += fb->Size;
        e = e->Flink;
    }
    return total;
}
static ULONG donor_grow_offset(ULONG stable_length) {
    ULONG off = stable_length + HBLOCK_SIZE;
    off &= (~(CM_VIEW_SIZE - 1));
    if (off) off -= HBLOCK_SIZE;
    return off;
}
static NTSTATUS compact(ULONG count, PVOID *objs,
                        KPROCESSOR_MODE mode) {
    return GS_WRAP(rt_cm_compact_keys(count, objs, mode));
}
static NTSTATUS compress(PVOID body, KPROCESSOR_MODE mode) {
    return GS_WRAP(rt_cm_compress_key(body, mode));
}
static void check_contents(PVOID body, ULONG want,
                           const char *tag) {
    NTSTATUS st;
    ULONG v, type, len;
    out_s(tag); out_s("\n");
    v = query_dword(body, L"RtVal", &st);
    check("  RtVal query", st, 0);
    check_ulong("  RtVal exact", v, want);
    st = query_partial(body, L"RtBig", &type, &len);
    check("  RtBig query", st, 0);
    check_ulong("  RtBig len", len, 5000);
    check_ulong("  RtBig checksum",
                big_checksum(
                    ((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
                        ->Data, 5000),
                big_checksum(big_data, 5000));
}
static void fill_key(PVOID body, ULONG want, const char *tag) {
    ULONG v = want;
    check(tag, set_value(body, L"RtVal", 4, &v, 4), 0);
    check("  set RtBig 5000B",
          set_value(body, L"RtBig", 3, big_data, 5000), 0);
}

int main(void) {
    NTSTATUS st;
    PVOID parent = NULL, child = NULL, grand = NULL,
          key2 = NULL, del = NULL, vol = NULL, tmp = NULL;
    PVOID mroot = NULL, keep = NULL, keepsub = NULL;
    PVOID objs[3];
    ULONG i, v;
    int rc, verify = 0, argc = 0;
    char *argv[8];
    char *p = GetCommandLineA();
    CM_KEY_BODY fake;
    CM_PARSE_CONTEXT ctx;
    HCELL_INDEX cell_before, cell_after, cell2_before;
    ULONG len_before, grow_off, free_before, keep_len0;
    PHHIVE user_hive;
    for (i = 0; i < 5000; i++)
        big_data[i] = (unsigned char)(i * 7 + 3);
    for (i = 0; i < 12000; i++)
        bloat_data[i] = (unsigned char)(i * 13 + 5);
    while (*p && argc < 8) {
        while (*p == ' ') p++;
        if (!*p) break;
        argv[argc++] = p;
        while (*p && *p != ' ') p++;
        if (*p) *p++ = 0;
    }
    if (argc < 4) {
        out_s("usage: cm-move-test <system> <user> "
              "create|verify\n");
        return 2;
    }
    if (argv[3][0] == 'v') verify = 1;
    widen(user_w, argv[2]);
    rc = open_system(argv[1]);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);
    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));

    if (verify) {
        void *f;
        unsigned long size;
        st = open_key(MCHILD, &child);
        check("verify open moved child", st, 0);
        if (st != 0) return 1;
        check_contents(child, 4242, "verify moved child:");
        rt_cm_close_key_body(child); child = NULL;
        st = open_key(MGRAND, &grand);
        check("verify open moved grandchild", st, 0);
        v = query_dword(grand, L"RtVal", &st);
        check("verify grandchild RtVal query", st, 0);
        check_ulong("verify grandchild RtVal", v, 777);
        rt_cm_close_key_body(grand); grand = NULL;
        st = open_key(MKEY2, &key2);
        check("verify open moved key2", st, 0);
        check_contents(key2, 5151, "verify moved key2:");
        rt_cm_close_key_body(key2); key2 = NULL;
        st = open_key(L"Select\\RtNeverXYZ", &tmp);
        check("verify never-existed absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (tmp) rt_cm_close_key_body(tmp); tmp = NULL;
        st = open_key(MDEL, &del);
        check("verify deleted key stays deleted", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (del) rt_cm_close_key_body(del);
        /* Compressed user hive file stayed small. */
        f = CreateFileA(argv[2], 0x80000000UL, 1, 0, 3,
                        0x80, 0);
        check_true("verify user hive reopen", f != (void *)-1);
        size = GetFileSize(f, 0);
        out_s("verify user hive size="); out_dec(size);
        out_s("\n");
        check_ulong("verify user hive size exact "
                    "(49152 stable + 4096 header)",
                    size, 53248);
        CloseHandle(f);
        st = load_key(MOUNT, user_w, 0, KernelMode);
        check("verify remount user hive", st, 0);
        if (st != 0) return 1;
        st = open_key(KEEP, &keep);
        check("verify open keeper", st, 0);
        check_contents(keep, 9090, "verify keeper:");
        rt_cm_close_key_body(keep); keep = NULL;
        st = open_key(KEEPSUB, &keepsub);
        check("verify open keeper sub", st, 0);
        v = query_dword(keepsub, L"RtVal", &st);
        check("verify keeper sub RtVal query", st, 0);
        check_ulong("verify keeper sub RtVal", v, 606);
        rt_cm_close_key_body(keepsub); keepsub = NULL;
        st = open_key(MOUNT L"\\RtBloat00", &tmp);
        check("verify bloat key absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        if (tmp) rt_cm_close_key_body(tmp);
        st = unload_key(MOUNT, 0, KernelMode);
        check("verify unload", st, 0);
        flush_system();
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures=");
                        out_dec(failures); out_s("\n");
                        return 1; }
        out_s("PASS cm move verify (moved + compressed "
              "contents persisted exact)\n");
        return 0;
    }

    /* --- CmMoveKey via NtCompactKeys shape, SYSTEM copy --- */
    st = create_key(MPARENT, &parent);
    check("create Select\\RtMoveXYZ", st, 0);
    st = create_key(MCHILD, &child);
    check("create RtMoveChildXYZ", st, 0);
    if (st != 0) return 1;
    fill_key(child, 4242, "child set RtVal=4242");
    st = create_key(MGRAND, &grand);
    check("create RtMoveGrandXYZ", st, 0);
    v = 777;
    check("grand set RtVal=777",
          set_value(grand, L"RtVal", 4, &v, 4), 0);
    rt_cm_close_key_body(grand); grand = NULL;
    st = create_key(MKEY2, &key2);
    check("create Select\\RtMove2XYZ", st, 0);
    fill_key(key2, 5151, "key2 set RtVal=5151");

    cell_before = cell_of(child);
    len_before = cmhive.Hive.Storage[Stable].Length;
    grow_off = donor_grow_offset(len_before);
    out_s("child cell before=0x"); out_hex(cell_before, 8);
    out_s(" stablelen="); out_dec(len_before);
    out_s(" growoffset="); out_dec(grow_off); out_s("\n");
    objs[0] = child;
    check("compact child", compact(1, objs, KernelMode), 0);
    cell_after = cell_of(child);
    out_s("child cell after=0x"); out_hex(cell_after, 8);
    out_s("\n");
    check_true("child cell moved", cell_after != cell_before);
    check_true("child cell at/past GrowOffset",
               (ULONG)cell_after >= grow_off);
    check_true("GrowOnly reset after compact",
               cmhive.GrowOnlyMode == FALSE &&
               cmhive.GrowOffset == 0);
    check_contents(child, 4242, "moved child same body:");
    st = open_key(MGRAND, &grand);
    check("open grandchild after move", st, 0);
    v = query_dword(grand, L"RtVal", &st);
    check("grandchild RtVal query", st, 0);
    check_ulong("grandchild RtVal exact", v, 777);
    rt_cm_close_key_body(grand); grand = NULL;
    /* Reopen child by path: parent index points at new cell. */
    st = open_key(MCHILD, &tmp);
    check("reopen child by path", st, 0);
    check_true("reopened child same KCB/cell",
               cell_of(tmp) == cell_after);
    rt_cm_close_key_body(tmp); tmp = NULL;
    check_ulong("parent cached SubKeyCount",
                ((PCM_KEY_BODY)parent)->KeyControlBlock
                    ->SubKeyCount, 1);

    /* Two-key compact: both move, distinct cells. */
    cell_before = cell_of(child);
    cell2_before = cell_of(key2);
    len_before = cmhive.Hive.Storage[Stable].Length;
    grow_off = donor_grow_offset(len_before);
    objs[0] = child; objs[1] = key2;
    check("compact child+key2", compact(2, objs, KernelMode), 0);
    check_true("child cell moved again",
               cell_of(child) != cell_before &&
               (ULONG)cell_of(child) >= grow_off);
    check_true("key2 cell moved",
               cell_of(key2) != cell2_before &&
               (ULONG)cell_of(key2) >= grow_off);
    check_true("moved cells distinct",
               cell_of(child) != cell_of(key2));
    check_contents(child, 4242, "twice-moved child:");
    check_contents(key2, 5151, "moved key2:");

    /* Root in array: INVALID_PARAMETER recorded, other key
     * still moves (donor continue-on-error, root first). */
    cell2_before = cell_of(key2);
    objs[0] = &root_body; objs[1] = key2;
    check("compact root+key2",
          compact(2, objs, KernelMode),
          STATUS_INVALID_PARAMETER);
    check_true("key2 still moved after root error",
               cell_of(key2) != cell2_before);
    check_true("root cell unchanged",
               root_kcb->KeyCell ==
               cmhive.Hive.BaseBlock->RootCell);
    check_contents(key2, 5151, "key2 after root-error compact:");

    /* Volatile key: real body no-op SUCCESS, cell unchanged. */
    memset(&ctx, 0, sizeof ctx);
    ctx.CreateOperation = TRUE;
    ctx.CreateOptions = REG_OPTION_VOLATILE;
    st = parse_key(MVOL, KernelMode, &ctx, &vol);
    check("create volatile RtMoveVolXYZ", st, 0);
    cell_before = cell_of(vol);
    check_true("volatile cell type",
               HvGetCellType(cell_before) == Volatile);
    objs[0] = vol;
    check("compact volatile no-op",
          compact(1, objs, KernelMode), 0);
    check_true("volatile cell unchanged",
               cell_of(vol) == cell_before);
    /* Delete the volatile key before flush: its parent
     * node would otherwise persist a volatile subkey
     * list cell into the hive file, and donor load
     * clears that via cmchek.c (not linked in this
     * membrane), so reopen missing-name search would
     * deref a dead volatile cell. Volatile persistence
     * across reopen is NOT proven here. */
    check("delete volatile RtMoveVolXYZ",
          GS_WRAP(rt_cm_delete_key(vol, KernelMode)), 0);
    rt_cm_close_key_body(vol); vol = NULL;

    /* Deleted entry pre-scan: nothing moves. */
    st = create_key(MDEL, &del);
    check("create RtMoveDelXYZ", st, 0);
    check("delete RtMoveDelXYZ",
          GS_WRAP(rt_cm_delete_key(del, KernelMode)), 0);
    cell_before = cell_of(child);
    objs[0] = child; objs[1] = del;
    check("compact child+deleted",
          compact(2, objs, KernelMode), STATUS_KEY_DELETED);
    check_true("child not moved on deleted pre-scan",
               cell_of(child) == cell_before);

    /* Wrapper negatives, donor order. */
    check("compact count 0", compact(0, NULL, KernelMode), 0);
    check("compact count 0 UserMode privilege first",
          compact(0, NULL, UserMode),
          STATUS_PRIVILEGE_NOT_HELD);
    objs[0] = child;
    check("compact UserMode denied",
          compact(1, objs, UserMode),
          STATUS_PRIVILEGE_NOT_HELD);
    check_true("child not moved on UserMode",
               cell_of(child) == cell_before);
    check("compact huge count",
          compact(0xFFFFFFFFUL, objs, KernelMode),
          STATUS_INVALID_PARAMETER);
    check("compact NULL array count 1",
          compact(1, NULL, KernelMode),
          STATUS_INVALID_PARAMETER);
    objs[0] = NULL;
    check("compact NULL entry",
          compact(1, objs, KernelMode),
          STATUS_INVALID_PARAMETER);
    memset(&fake, 0, sizeof fake);
    objs[0] = &fake;
    check("compact wrong-type entry",
          compact(1, objs, KernelMode),
          STATUS_INVALID_PARAMETER);
    check_true("child not moved on wrapper negatives",
               cell_of(child) == cell_before);

    /* --- CmCompressKey via NtCompressKey shape --- */
    rt_cm_close_key_body(parent); parent = NULL;
    st = create_key(PARENT, &parent);
    check("create Select\\RtUserXYZ", st, 0);
    rt_cm_close_key_body(parent); parent = NULL;
    st = load_key(MOUNT, user_w, 0, KernelMode);
    check("load user hive at SID mount", st, 0);
    if (st != 0) return 1;
    st = open_key(MOUNT, &mroot);
    check("open mounted root", st, 0);
    user_hive = hive_of(mroot);
    check_true("mounted root is loaded hive root",
               user_hive != &cmhive.Hive &&
               cell_of(mroot) ==
               user_hive->BaseBlock->RootCell);
    st = create_key(KEEP, &keep);
    check("create RtKeepXYZ in mounted hive", st, 0);
    fill_key(keep, 9090, "keeper set RtVal=9090");
    st = create_key(KEEPSUB, &keepsub);
    check("create RtKeepSubXYZ", st, 0);
    v = 606;
    check("keeper sub RtVal=606",
          set_value(keepsub, L"RtVal", 4, &v, 4), 0);
    rt_cm_close_key_body(keepsub); keepsub = NULL;

    /* Different-hive compact pre-scan: nothing moves. */
    cell_before = cell_of(child);
    cell2_before = cell_of(keep);
    objs[0] = child; objs[1] = keep;
    check("compact across hives",
          compact(2, objs, KernelMode),
          STATUS_INVALID_PARAMETER);
    check_true("neither moved across hives",
               cell_of(child) == cell_before &&
               cell_of(keep) == cell2_before);
    rt_cm_close_key_body(child); child = NULL;
    rt_cm_close_key_body(key2); key2 = NULL;

    /* Bloat mounted hive, then delete: free bins >= 25%. */
    keep_len0 = user_hive->Storage[Stable].Length;
    for (i = 0; i < 40; i++) {
        WCHAR path[256];
        const WCHAR *pre = MOUNT L"\\RtBloat";
        int n = 0;
        while (pre[n]) { path[n] = pre[n]; n++; }
        path[n++] = (WCHAR)('0' + (i / 10));
        path[n++] = (WCHAR)('0' + (i % 10));
        path[n] = 0;
        st = create_key(path, &tmp);
        if (st != 0) break;
        st = set_value(tmp, L"RtBloat", 3, bloat_data, 12000);
        if (st != 0) break;
        rt_cm_close_key_body(tmp); tmp = NULL;
    }
    check("create 40 bloat keys 12000B each", st, 0);
    len_before = user_hive->Storage[Stable].Length;
    out_s("user hive bloated stablelen=");
    out_dec(len_before); out_s("\n");
    check_true("user hive bloated (>400000)",
               len_before > 400000);
    for (i = 0; i < 40; i++) {
        WCHAR path[256];
        const WCHAR *pre = MOUNT L"\\RtBloat";
        int n = 0;
        while (pre[n]) { path[n] = pre[n]; n++; }
        path[n++] = (WCHAR)('0' + (i / 10));
        path[n++] = (WCHAR)('0' + (i % 10));
        path[n] = 0;
        st = open_key(path, &tmp);
        if (st != 0) break;
        st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
        rt_cm_close_key_body(tmp); tmp = NULL;
        if (st != 0) break;
    }
    check("delete 40 bloat keys", st, 0);
    free_before = free_bin_space(user_hive);
    out_s("user hive free bins="); out_dec(free_before);
    out_s(" level25="); out_dec(25 * (len_before / 100));
    out_s("\n");
    check_true("free bins at/over 25% compress level",
               free_before >= 25 * (len_before / 100));

    cell_before = cell_of(keep);
    check("compress mounted root",
          compress(mroot, KernelMode), 0);
    out_s("user hive compressed stablelen=");
    out_dec(user_hive->Storage[Stable].Length);
    out_s(" keeper cell 0x"); out_hex(cell_before, 8);
    out_s(" -> 0x"); out_hex(cell_of(keep), 8); out_s("\n");
    check_true("stable length shrank",
               user_hive->Storage[Stable].Length < len_before);
    check_true("stable length back near keeper size",
               user_hive->Storage[Stable].Length <
               keep_len0 + 131072);
    check_contents(keep, 9090,
                   "keeper via pre-existing body:");
    st = open_key(KEEPSUB, &keepsub);
    check("open keeper sub after compress", st, 0);
    v = query_dword(keepsub, L"RtVal", &st);
    check("keeper sub RtVal query", st, 0);
    check_ulong("keeper sub RtVal exact", v, 606);
    rt_cm_close_key_body(keepsub); keepsub = NULL;
    st = open_key(KEEP, &tmp);
    check("reopen keeper by path", st, 0);
    check_true("reopened keeper same KCB/cell",
               cell_of(tmp) == cell_of(keep));
    rt_cm_close_key_body(tmp); tmp = NULL;

    /* Second compress: real HvAutoCompressCheck no-op. */
    len_before = user_hive->Storage[Stable].Length;
    free_before = free_bin_space(user_hive);
    out_s("second compress free bins="); out_dec(free_before);
    out_s(" level25="); out_dec(25 * (len_before / 100));
    out_s("\n");
    check_true("free bins below 25% after compress",
               free_before < 25 * (len_before / 100));
    check("compress again no-op SUCCESS",
          compress(mroot, KernelMode), 0);
    check_ulong("length unchanged on no-op compress",
                user_hive->Storage[Stable].Length, len_before);
    check_contents(keep, 9090, "keeper after no-op compress:");

    /* Compress negatives, donor order. */
    check("compress non-root keeper",
          compress(keep, KernelMode),
          STATUS_INVALID_PARAMETER);
    check("compress deleted (wins over non-root)",
          compress(del, KernelMode), STATUS_KEY_DELETED);
    rt_cm_close_key_body(del); del = NULL;
    check("compress UserMode root",
          compress(mroot, UserMode),
          STATUS_PRIVILEGE_NOT_HELD);
    check("compress UserMode NULL privilege first",
          compress(NULL, UserMode),
          STATUS_PRIVILEGE_NOT_HELD);
    check("compress NULL body",
          compress(NULL, KernelMode),
          STATUS_INVALID_PARAMETER);
    memset(&fake, 0, sizeof fake);
    check("compress wrong-type body",
          compress(&fake, KernelMode),
          STATUS_INVALID_PARAMETER);

    /* Master SYSTEM root: donor order exact for measured
     * free-bin level (autocompress check before master
     * rejection in real CmCompressKey). */
    len_before = cmhive.Hive.Storage[Stable].Length;
    free_before = free_bin_space(&cmhive.Hive);
    out_s("system free bins="); out_dec(free_before);
    out_s(" level25="); out_dec(25 * (len_before / 100));
    out_s("\n");
    if (free_before < 25 * (len_before / 100)) {
        check("compress master below level: no-op SUCCESS",
              compress(&root_body, KernelMode), 0);
        check_ulong("system length unchanged",
                    cmhive.Hive.Storage[Stable].Length,
                    len_before);
    } else {
        check("compress master at level: rejected",
              compress(&root_body, KernelMode),
              STATUS_INVALID_PARAMETER);
    }

    st = open_key(L"Select\\RtNeverXYZ", &tmp);
    check("create never-existed absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    if (tmp) rt_cm_close_key_body(tmp); tmp = NULL;
    st = open_key(MDEL, &tmp);
    check("create deleted absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    if (tmp) rt_cm_close_key_body(tmp); tmp = NULL;
    rt_cm_close_key_body(keep); keep = NULL;
    rt_cm_close_key_body(mroot); mroot = NULL;
    st = unload_key(MOUNT, 0, KernelMode);
    check("unload user hive", st, 0);
    flush_system();
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm move create (move + compress semantics "
          "exact)\n");
    return 0;
}
