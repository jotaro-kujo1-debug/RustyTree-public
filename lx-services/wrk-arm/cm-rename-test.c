/* Own glue: WRK CmRenameKey closure proof. Links real cmapi.o
 * CmRenameKey (in the proven callback closure) with own
 * helpers in cm-rename-shims.c replacing the loud stubs, and
 * the RegNtPreRenameKey/RegNtPostRenameKey notify path via
 * real cmhook.o. Two phases on a COPY of the SYSTEM hive:
 * create (rename with open child, veto/order/unregister,
 * invalid-name/UserMode/collision/same-name/root/deleted
 * exact negatives, KCB+child ConvKey rehash, flush), verify
 * (fresh process reopens flushed copy: final name + child
 * exact, old names absent). Donor local/read-only, never
 * committed. Membrane only: container Wine proof is not PC
 * proof, not NK guest proof, driver not ready, not fully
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
void Sleep(unsigned long);
VOID CmpInitCallback(VOID);
NTSTATUS rt_cm_rename_key_cb(PVOID, PUNICODE_STRING, KPROCESSOR_MODE);
ULONG rt_cm_callback_count(void);

/* ---- callback event recorder ---- */
#define MAX_EVENTS 256
typedef struct {
    ULONG ctx;
    ULONG class_;
    NTSTATUS post_status;
    PVOID object;
    char name[48];
} EVENT;
static EVENT events[MAX_EVENTS];
static ULONG event_count;
static int veto_a_vetoed_name;

static void copy_name(char *dst, PUNICODE_STRING us) {
    ULONG i, n = us ? us->Length / 2 : 0;
    if (n > 47) n = 47;
    for (i = 0; i < n; i++)
        dst[i] = (char)(us->Buffer[i] & 0x7F);
    dst[n] = 0;
}
static int name_is(const char *a, const char *b) {
    int i = 0;
    while (a[i] && b[i]) { if (a[i] != b[i]) return 0; i++; }
    return a[i] == b[i];
}
static NTSTATUS rec_cb(PVOID context, PVOID argument1,
                       PVOID argument2) {
    ULONG ctx = (ULONG)(ULONG_PTR)context;
    REG_NOTIFY_CLASS class_ =
        (REG_NOTIFY_CLASS)(ULONG_PTR)argument1;
    EVENT *e;
    if (event_count >= MAX_EVENTS) return STATUS_SUCCESS;
    e = &events[event_count++];
    memset(e, 0, sizeof *e);
    e->ctx = ctx;
    e->class_ = (ULONG)class_;
    if (class_ == RegNtPreRenameKey) {
        PREG_RENAME_KEY_INFORMATION info = argument2;
        e->object = info->Object;
        copy_name(e->name, info->NewName);
        if (ctx == 1 && veto_a_vetoed_name &&
            name_is(e->name, "RtVetoedXYZ"))
            return STATUS_ACCESS_DENIED;
    } else if (class_ == RegNtPostRenameKey) {
        PREG_POST_OPERATION_INFORMATION info = argument2;
        e->object = info->Object;
        e->post_status = info->Status;
    }
    return STATUS_SUCCESS;
}
static long first_event(ULONG ctx, ULONG class_, ULONG from) {
    ULONG i;
    for (i = from; i < event_count; i++)
        if (events[i].ctx == ctx && events[i].class_ == class_)
            return (long)i;
    return -1;
}
static NTSTATUS rename_key(PVOID body, const WCHAR *name,
                           KPROCESSOR_MODE mode) {
    UNICODE_STRING us;
    make_us(&us, name);
    return GS_WRAP(rt_cm_rename_key_cb(body, &us, mode));
}
static ULONG query_dword(PVOID body, const WCHAR *name,
                         NTSTATUS *st_out) {
    ULONG result = 0;
    NTSTATUS st = query_value(body, name,
                              KeyValuePartialInformation,
                              sizeof query_buf, &result,
                              KernelMode);
    *st_out = st;
    if (st != 0) return 0;
    return *(ULONG *)((PKEY_VALUE_PARTIAL_INFORMATION)query_buf)
        ->Data;
}
/* Expected ConvKey: 37-chain over uppercase components. */
static ULONG expected_conv(const char *path) {
    ULONG conv = 0;
    int i;
    for (i = 0; path[i]; i++) {
        char c = path[i];
        if (c == '\\') continue;
        if (c >= 'a' && c <= 'z') c = (char)(c - 'a' + 'A');
        conv = 37 * conv + (ULONG)(unsigned char)c;
    }
    return conv;
}

int main(void) {
    NTSTATUS st, qst;
    PVOID key = NULL, child = NULL, objx = NULL;
    CM_PARSE_CONTEXT ctx;
    LARGE_INTEGER cookie_a, cookie_b;
    ULONG v, mark, child_conv_before;
    long i1, i2, i3, i4;
    int rc, verify = 0;
    char *cmd = GetCommandLineA(), *path = cmd, *mode;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    mode = path;
    while (*mode && *mode != ' ') mode++;
    if (*mode == ' ') { *mode = 0; mode++; }
    while (*mode == ' ') mode++;
    if (!*path || !*mode) {
        out_s("usage: cm-rename-test <hivecopy> create|verify\n");
        return 2;
    }
    if (mode[0] == 'v') verify = 1;
    rc = open_hive(path);
    if (rc) return rc;

    if (verify) {
        st = parse_key(L"Select\\RtFinalXYZ", KernelMode, NULL,
                       &key);
        check("reopen Select\\RtFinalXYZ after flush+exit", st, 0);
        if (st != 0) return 1;
        v = query_dword(key, L"RtVal", &qst);
        check("verify RtVal query", qst, 0);
        check_ulong("verify RtVal==4242", v, 4242);
        st = parse_key(L"Select\\RtFinalXYZ\\RtChild", KernelMode,
                       NULL, &child);
        check("reopen RtFinalXYZ\\RtChild", st, 0);
        if (st == 0) {
            v = query_dword(child, L"RtChildVal", &qst);
            check_ulong("verify RtChildVal==77", v, 77);
            rt_cm_close_key_body(child);
        }
        st = parse_key(L"Select\\RtRenameXYZ", KernelMode, NULL,
                       &objx);
        check("verify RtRenameXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = parse_key(L"Select\\RtRenamedXYZ", KernelMode, NULL,
                       &objx);
        check("verify RtRenamedXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = parse_key(L"Select\\RtSiblingXYZ", KernelMode, NULL,
                       &objx);
        check("verify RtSiblingXYZ present", st, 0);
        if (objx) rt_cm_close_key_body(objx);
        if (key) rt_cm_close_key_body(key);
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm rename verify (flushed hive reopened, "
              "renamed key+child exact, old names absent)\n");
        return 0;
    }

    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtRenameXYZ", KernelMode, &ctx, &key);
    check("create Select\\RtRenameXYZ", st, 0);
    if (st != 0) return 1;
    v = 4242;
    st = set_value(key, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=4242", st, 0);
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtRenameXYZ\\RtChild", KernelMode,
                   &ctx, &child);
    check("create RtRenameXYZ\\RtChild", st, 0);
    if (st != 0) return 1;
    v = 77;
    st = set_value(child, L"RtChildVal", 4, &v, 4, KernelMode);
    check("set RtChildVal=77", st, 0);
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtSiblingXYZ", KernelMode, &ctx,
                   &objx);
    check("create Select\\RtSiblingXYZ", st, 0);
    if (objx) rt_cm_close_key_body(objx);
    objx = NULL;
    child_conv_before =
        ((PCM_KEY_BODY)child)->KeyControlBlock->ConvKey;
    check_ulong("child ConvKey before rename",
                child_conv_before,
                expected_conv("SYSTEM\\Select\\RtRenameXYZ\\"
                              "RtChild"));

    st = GS_WRAP(CmRegisterCallback(rec_cb, (PVOID)1, &cookie_a));
    check("CmRegisterCallback A", st, 0);
    Sleep(20);
    st = GS_WRAP(CmRegisterCallback(rec_cb, (PVOID)2, &cookie_b));
    check("CmRegisterCallback B", st, 0);
    check_ulong("callback count A+B", rt_cm_callback_count(), 2);

    /* Invalid names: exact status, no callback fires. */
    mark = event_count;
    st = rename_key(key, L"", KernelMode);
    check("rename empty name", st, STATUS_INVALID_PARAMETER);
    st = rename_key(key, L"Rt\\Bad", KernelMode);
    check("rename backslash name", st, STATUS_INVALID_PARAMETER);
    {
        static WCHAR long_name[258];
        UNICODE_STRING us;
        int i;
        for (i = 0; i < 257; i++) long_name[i] = L'A';
        long_name[257] = 0;
        make_us(&us, long_name);
        st = GS_WRAP(rt_cm_rename_key_cb(key, &us, KernelMode));
        check("rename 257-char name (>512 bytes)", st,
              STATUS_INVALID_PARAMETER);
        us.Buffer = (WCHAR *)L"Ab";
        us.Length = 3;
        us.MaximumLength = 4;
        st = GS_WRAP(rt_cm_rename_key_cb(key, &us, KernelMode));
        check("rename odd-length name", st,
              STATUS_INVALID_PARAMETER);
    }
    st = rename_key(key, L"RtUserXYZ", UserMode);
    check("rename UserMode denied", st, STATUS_ACCESS_DENIED);
    check_true("no callback for invalid/UserMode renames",
               event_count == mark);

    /* Veto: A vetoes, B never sees pre, nobody sees post. */
    veto_a_vetoed_name = 1;
    mark = event_count;
    st = rename_key(key, L"RtVetoedXYZ", KernelMode);
    check("rename RtVetoedXYZ vetoed by A", st,
          STATUS_ACCESS_DENIED);
    check_true("veto: A pre only, B silent, no post",
               event_count == mark + 1 &&
               events[mark].ctx == 1 &&
               events[mark].class_ == RegNtPreRenameKey &&
               name_is(events[mark].name, "RtVetoedXYZ") &&
               events[mark].object == key);
    veto_a_vetoed_name = 0;
    st = parse_key(L"Select\\RtRenameXYZ", KernelMode, NULL,
                   &objx);
    check("RtRenameXYZ still present after veto", st, 0);
    if (objx) rt_cm_close_key_body(objx);
    objx = NULL;

    /* Allowed rename with child open: order, info, rehash. */
    mark = event_count;
    st = rename_key(key, L"RtRenamedXYZ", KernelMode);
    check("rename RtRenameXYZ -> RtRenamedXYZ", st, 0);
    i1 = first_event(1, RegNtPreRenameKey, mark);
    i2 = first_event(2, RegNtPreRenameKey, mark);
    i3 = first_event(2, RegNtPostRenameKey, mark);
    i4 = first_event(1, RegNtPostRenameKey, mark);
    check_true("pre order A,B post order B,A",
               i1 >= 0 && i1 < i2 && i2 < i3 && i3 < i4);
    check_true("pre NewName exact, object exact",
               i1 >= 0 && name_is(events[i1].name, "RtRenamedXYZ") &&
               events[i1].object == key);
    check_true("post Status==0, object exact",
               i4 >= 0 && events[i4].post_status == 0 &&
               events[i4].object == key);
    check_ulong("renamed KCB ConvKey",
                ((PCM_KEY_BODY)key)->KeyControlBlock->ConvKey,
                expected_conv("SYSTEM\\Select\\RtRenamedXYZ"));
    check_true("renamed NameBlock exact uppercase",
               ((PCM_KEY_BODY)key)->KeyControlBlock->NameBlock &&
               ((PCM_KEY_BODY)key)->KeyControlBlock->NameBlock
                       ->NameLength == 24 &&
               ((PCM_KEY_BODY)key)->KeyControlBlock->NameBlock
                       ->Name[2] == L'R');
    check_ulong("child KCB ConvKey rehashed",
                ((PCM_KEY_BODY)child)->KeyControlBlock->ConvKey,
                expected_conv("SYSTEM\\Select\\RtRenamedXYZ\\"
                              "RtChild"));
    check_true("child ConvKey changed",
               ((PCM_KEY_BODY)child)->KeyControlBlock->ConvKey !=
                   child_conv_before);
    st = parse_key(L"Select\\RtRenameXYZ", KernelMode, NULL,
                   &objx);
    check("old name RtRenameXYZ absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    st = parse_key(L"Select\\RtRenamedXYZ", KernelMode, NULL,
                   &objx);
    check("open RtRenamedXYZ", st, 0);
    if (st == 0) {
        v = query_dword(objx, L"RtVal", &qst);
        check_ulong("RtVal==4242 after rename", v, 4242);
        rt_cm_close_key_body(objx);
        objx = NULL;
    }
    st = parse_key(L"Select\\RtRenamedXYZ\\RtChild", KernelMode,
                   NULL, &objx);
    check("open RtRenamedXYZ\\RtChild", st, 0);
    if (st == 0) {
        v = query_dword(objx, L"RtChildVal", &qst);
        check_ulong("RtChildVal==77 after rename", v, 77);
        rt_cm_close_key_body(objx);
        objx = NULL;
    }
    st = parse_key(L"Select\\RtRenameXYZ\\RtChild", KernelMode,
                   NULL, &objx);
    check("old child path absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);

    /* Collision and same-name: STATUS_CANNOT_DELETE exact,
     * post sees it. */
    mark = event_count;
    st = rename_key(key, L"RtSiblingXYZ", KernelMode);
    check("rename onto sibling", st, STATUS_CANNOT_DELETE);
    i1 = first_event(1, RegNtPostRenameKey, mark);
    check_true("collision post Status exact",
               i1 >= 0 &&
               events[i1].post_status == STATUS_CANNOT_DELETE);
    st = rename_key(key, L"RtRenamedXYZ", KernelMode);
    check("rename to same name", st, STATUS_CANNOT_DELETE);
    st = parse_key(L"Select\\RtRenamedXYZ", KernelMode, NULL,
                   &objx);
    check("RtRenamedXYZ intact after collisions", st, 0);
    if (objx) rt_cm_close_key_body(objx);
    objx = NULL;

    /* Root of hive: ACCESS_DENIED exact, post sees it. */
    mark = event_count;
    st = rename_key(&root_body, L"RtRootXYZ", KernelMode);
    check("rename hive root", st, STATUS_ACCESS_DENIED);
    i1 = first_event(1, RegNtPostRenameKey, mark);
    check_true("root post Status exact",
               i1 >= 0 &&
               events[i1].post_status == STATUS_ACCESS_DENIED);

    /* Deleted key: STATUS_KEY_DELETED exact. */
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtDelXYZ", KernelMode, &ctx, &objx);
    check("create Select\\RtDelXYZ", st, 0);
    st = GS_WRAP(rt_cm_delete_key(objx, KernelMode));
    check("delete RtDelXYZ", st, 0);
    st = rename_key(objx, L"RtDelRenamedXYZ", KernelMode);
    check("rename deleted key", st, STATUS_KEY_DELETED);
    rt_cm_close_key_body(objx);
    objx = NULL;

    /* Unregister stops notification; final rename persists. */
    st = GS_WRAP(CmUnRegisterCallback(cookie_a));
    check("unregister A", st, 0);
    mark = event_count;
    st = rename_key(key, L"RtFinalXYZ", KernelMode);
    check("rename RtRenamedXYZ -> RtFinalXYZ", st, 0);
    check_true("A silent after unregister, B fires pre+post",
               first_event(1, RegNtPreRenameKey, mark) == -1 &&
               first_event(2, RegNtPreRenameKey, mark) >= 0 &&
               first_event(2, RegNtPostRenameKey, mark) >= 0);
    st = GS_WRAP(CmUnRegisterCallback(cookie_b));
    check("unregister B", st, 0);
    check_ulong("callback count final", rt_cm_callback_count(),
                0);

    st = GS_WRAP(rt_cm_flush_key(key, KernelMode));
    check("CmFlushKey renamed key", st, 0);
    check_true("flush wrote to disk", g_write_calls > 0);
    if (child) rt_cm_close_key_body(child);
    if (key) rt_cm_close_key_body(key);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm rename create (real CmRenameKey + pre/post "
          "callback veto/order, collision/root/deleted exact, "
          "child rehash, flushed)\n");
    return 0;
}
