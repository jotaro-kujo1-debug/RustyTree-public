/* Own glue: WRK cm registry-callback notify closure proof.
 * Links real cmhook.o (CmRegisterCallback/CmUnRegisterCallback/
 * CmpCallCallBacks/CmpInitCallback) on the proven value
 * closure; own Ex callback-block primitives, own
 * CmRegisterCallbackEx altitude dispatcher (WRK v1.2 has no
 * Ex/altitude model), own Nt-layer pre/post wrappers around
 * real CmSetValueKey/CmDeleteValueKey/CmDeleteKey mirroring
 * the donor ntapi.c sequence. Create/open invocation is the
 * real cmparse.c call site. Two phases on a COPY of the
 * SYSTEM hive: create (register/veto/order/unwind/recursion/
 * altitude collision/exact negatives, flush), verify (fresh
 * process reopens flushed copy: vetoed writes absent, allowed
 * writes exact). Donor local/read-only, never committed.
 * Membrane only: container Wine proof is not PC proof, not NK
 * guest proof, driver not ready, not fully built. */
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
NTSTATUS CmRegisterCallbackEx(PEX_CALLBACK_FUNCTION, PUNICODE_STRING,
                              PVOID, PVOID, PLARGE_INTEGER, PVOID);
NTSTATUS rt_cm_unregister_callback(LARGE_INTEGER);
NTSTATUS rt_cm_set_value_key_cb(PVOID, PUNICODE_STRING, ULONG, void*,
                                ULONG, KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_value_key_cb(PVOID, PUNICODE_STRING,
                                   KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_key_cb(PVOID, KPROCESSOR_MODE);
ULONG rt_cm_callback_count(void);
ULONG rt_cm_ex_callback_count(void);

/* ---- callback event recorder ---- */
#define MAX_EVENTS 512
typedef struct {
    ULONG ctx;
    ULONG class_;
    NTSTATUS post_status;
    ULONG type;
    ULONG data_size;
    ULONG data_dword;
    char name[48];
} EVENT;
static EVENT events[MAX_EVENTS];
static ULONG event_count;
static PVOID g_parent_body;
static int veto_a_set_guard, veto_b_set_guard2, veto_a_delete_guard;
static int veto_a_create_blocked, veto_ex320_set, veto_ex310_delete_key;
static NTSTATUS inner_status;
static int inner_done;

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
static int name_contains(const char *a, const char *sub) {
    int i, j;
    for (i = 0; a[i]; i++) {
        for (j = 0; sub[j] && a[i + j] == sub[j]; j++) ;
        if (!sub[j]) return 1;
    }
    return 0;
}

static NTSTATUS rec_cb(PVOID context, PVOID argument1, PVOID argument2) {
    ULONG ctx = (ULONG)(ULONG_PTR)context;
    REG_NOTIFY_CLASS class_ =
        (REG_NOTIFY_CLASS)(ULONG_PTR)argument1;
    EVENT *e;
    if (event_count >= MAX_EVENTS) return STATUS_SUCCESS;
    e = &events[event_count++];
    memset(e, 0, sizeof *e);
    e->ctx = ctx;
    e->class_ = (ULONG)class_;
    switch (class_) {
    case RegNtPreSetValueKey: {
        PREG_SET_VALUE_KEY_INFORMATION info = argument2;
        copy_name(e->name, info->ValueName);
        e->type = info->Type;
        e->data_size = info->DataSize;
        if (info->DataSize >= 4 && info->Data)
            e->data_dword = *(ULONG *)info->Data;
        if (ctx == 1 && veto_a_set_guard &&
            name_is(e->name, "RtGuard"))
            return STATUS_ACCESS_DENIED;
        if (ctx == 2 && veto_b_set_guard2 &&
            name_is(e->name, "RtGuard2"))
            return STATUS_ACCESS_DENIED;
        if (ctx == 4 && veto_ex320_set &&
            name_is(e->name, "RtExGuard"))
            return (NTSTATUS)0xC00000BB; /* NOT_SUPPORTED */
        if (ctx == 1 && name_is(e->name, "RtRecurse") &&
            !inner_done) {
            UNICODE_STRING us;
            ULONG v = 999;
            inner_done = 1;
            make_us(&us, L"RtInner");
            inner_status = rt_cm_set_value_key_cb(
                g_parent_body, &us, 4, &v, 4, KernelMode);
        }
        break;
    }
    case RegNtPreDeleteValueKey: {
        PREG_DELETE_VALUE_KEY_INFORMATION info = argument2;
        copy_name(e->name, info->ValueName);
        if (ctx == 1 && veto_a_delete_guard &&
            name_is(e->name, "RtGuard"))
            return STATUS_ACCESS_DENIED;
        break;
    }
    case RegNtPreDeleteKey:
        if (ctx == 3 && veto_ex310_delete_key)
            return STATUS_ACCESS_DENIED;
        break;
    case RegNtPreCreateKeyEx:
    case RegNtPreOpenKeyEx: {
        PREG_CREATE_KEY_INFORMATION info = argument2;
        copy_name(e->name, info->CompleteName);
        if (ctx == 1 && veto_a_create_blocked &&
            class_ == RegNtPreCreateKeyEx &&
            name_contains(e->name, "RtBlocked"))
            return STATUS_ACCESS_DENIED;
        break;
    }
    default: {
        /* post classes: REG_POST_OPERATION_INFORMATION */
        PREG_POST_OPERATION_INFORMATION info = argument2;
        if (info) e->post_status = info->Status;
        break;
    }
    }
    return STATUS_SUCCESS;
}

static ULONG count_events(ULONG ctx, ULONG class_,
                          const char *name) {
    ULONG i, n = 0;
    for (i = 0; i < event_count; i++)
        if (events[i].ctx == ctx && events[i].class_ == class_ &&
            (!name || name_is(events[i].name, name)))
            n++;
    return n;
}
static long first_event(ULONG ctx, ULONG class_, const char *name,
                        ULONG from) {
    ULONG i;
    for (i = from; i < event_count; i++)
        if (events[i].ctx == ctx && events[i].class_ == class_ &&
            (!name || name_is(events[i].name, name)))
            return (long)i;
    return -1;
}

static NTSTATUS set_value_cb(PVOID body, const WCHAR *name,
                             ULONG type, void *data, ULONG size,
                             KPROCESSOR_MODE mode) {
    UNICODE_STRING us;
    make_us(&us, name);
    return GS_WRAP(rt_cm_set_value_key_cb(body, &us, type, data,
                                          size, mode));
}
static NTSTATUS delete_value_cb(PVOID body, const WCHAR *name,
                                KPROCESSOR_MODE mode) {
    UNICODE_STRING us;
    make_us(&us, name);
    return GS_WRAP(rt_cm_delete_value_key_cb(body, &us, mode));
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

int main(void) {
    NTSTATUS st, qst;
    PVOID parent = NULL, objx = NULL, child = NULL;
    CM_PARSE_CONTEXT ctx;
    LARGE_INTEGER cookie_a, cookie_b, cookie_ex3, cookie_ex4,
        cookie_ex5, cookie_tmp;
    ULONG v, mark;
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
        out_s("usage: cm-callback-test <hivecopy> create|verify\n");
        return 2;
    }
    if (mode[0] == 'v') verify = 1;
    rc = open_hive(path);
    if (rc) return rc;

    if (verify) {
        st = parse_key(L"Select\\RtCallbackXYZ", KernelMode, NULL,
                       &parent);
        check("reopen Select\\RtCallbackXYZ after flush+exit", st,
              0);
        if (st != 0) return 1;
        v = query_dword(parent, L"RtGuard", &qst);
        check("verify RtGuard query", qst, 0);
        check_ulong("verify RtGuard==111 (vetoed 222 absent)", v,
                    111);
        v = query_dword(parent, L"RtEx", &qst);
        check("verify RtEx query", qst, 0);
        check_ulong("verify RtEx==5", v, 5);
        v = query_dword(parent, L"RtExGuard", &qst);
        check("verify RtExGuard absent (Ex veto)", qst,
              STATUS_OBJECT_NAME_NOT_FOUND);
        v = query_dword(parent, L"RtInner", &qst);
        check("verify RtInner query (recursion inner set)", qst,
              0);
        check_ulong("verify RtInner==999", v, 999);
        st = parse_key(L"Select\\RtBlockedXYZ", KernelMode, NULL,
                       &objx);
        check("verify RtBlockedXYZ absent (create veto)", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = parse_key(L"Select\\RtAllowedXYZ", KernelMode, NULL,
                       &objx);
        check("verify RtAllowedXYZ present", st, 0);
        if (objx) rt_cm_close_key_body(objx);
        if (parent) rt_cm_close_key_body(parent);
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm registry-callback verify (flushed hive "
              "reopened, vetoed writes absent, allowed exact)\n");
        return 0;
    }

    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));
    check_ulong("callback count after CmpInitCallback",
                rt_cm_callback_count(), 0);

    make_ctx(&ctx);
    st = parse_key(L"Select\\RtCallbackXYZ", KernelMode, &ctx,
                   &parent);
    check("create Select\\RtCallbackXYZ (no callbacks)", st, 0);
    if (st != 0) return 1;
    g_parent_body = parent;

    cookie_tmp.QuadPart = 0x1234;
    st = GS_WRAP(CmUnRegisterCallback(cookie_tmp));
    check("unregister bad cookie", st, STATUS_INVALID_PARAMETER);
    cookie_tmp.QuadPart = 0x5254434D000003E7LL;
    st = GS_WRAP(rt_cm_unregister_callback(cookie_tmp));
    check("unregister bad Ex cookie", st,
          STATUS_INVALID_PARAMETER);

    st = GS_WRAP(CmRegisterCallback(rec_cb, (PVOID)1, &cookie_a));
    check("CmRegisterCallback A", st, 0);
    check_ulong("callback count after A", rt_cm_callback_count(),
                1);

    v = 111;
    st = set_value_cb(parent, L"RtGuard", 4, &v, 4, KernelMode);
    check("set RtGuard=111 with A", st, 0);
    check_ulong("A PreSetValueKey RtGuard count",
                count_events(1, RegNtPreSetValueKey, "RtGuard"),
                1);
    check_ulong("A PostSetValueKey count",
                count_events(1, RegNtPostSetValueKey, NULL), 1);
    i1 = first_event(1, RegNtPreSetValueKey, "RtGuard", 0);
    check_true("A pre info Type==4 DataSize==4 Data==111",
               i1 >= 0 && events[i1].type == 4 &&
               events[i1].data_size == 4 &&
               events[i1].data_dword == 111);
    i2 = first_event(1, RegNtPostSetValueKey, NULL, 0);
    check_true("A post Status==0, post after pre",
               i2 > i1 && events[i2].post_status == 0);

    veto_a_set_guard = 1;
    mark = event_count;
    v = 222;
    st = set_value_cb(parent, L"RtGuard", 4, &v, 4, KernelMode);
    check("set RtGuard=222 vetoed by A", st,
          STATUS_ACCESS_DENIED);
    v = query_dword(parent, L"RtGuard", &qst);
    check_ulong("RtGuard still 111 after veto", v, 111);
    check_ulong("vetoing A got no post",
                count_events(1, RegNtPostSetValueKey, NULL), 1);
    check_true("veto pre recorded exactly once",
               event_count == mark + 1);
    veto_a_set_guard = 0;

    Sleep(20);
    st = GS_WRAP(CmRegisterCallback(rec_cb, (PVOID)2, &cookie_b));
    check("CmRegisterCallback B", st, 0);
    check_true("cookies A != B",
               cookie_a.QuadPart != cookie_b.QuadPart);
    check_ulong("callback count after B", rt_cm_callback_count(),
                2);

    mark = event_count;
    v = 7;
    st = set_value_cb(parent, L"RtOther", 4, &v, 4, KernelMode);
    check("set RtOther=7 with A+B", st, 0);
    i1 = first_event(1, RegNtPreSetValueKey, "RtOther", mark);
    i2 = first_event(2, RegNtPreSetValueKey, "RtOther", mark);
    i3 = first_event(2, RegNtPostSetValueKey, NULL, mark);
    i4 = first_event(1, RegNtPostSetValueKey, NULL, mark);
    check_true("pre order A,B post order B,A",
               i1 >= 0 && i1 < i2 && i2 < i3 && i3 < i4);

    veto_b_set_guard2 = 1;
    mark = event_count;
    v = 8;
    st = set_value_cb(parent, L"RtGuard2", 4, &v, 4, KernelMode);
    check("set RtGuard2 vetoed by B", st, STATUS_ACCESS_DENIED);
    v = query_dword(parent, L"RtGuard2", &qst);
    check("RtGuard2 absent after B veto", qst,
          STATUS_OBJECT_NAME_NOT_FOUND);
    i1 = first_event(1, RegNtPostSetValueKey, NULL, mark);
    check_true("unwind post to A with veto status",
               i1 >= 0 &&
               events[i1].post_status == STATUS_ACCESS_DENIED);
    check_true("vetoing B got no post",
               first_event(2, RegNtPostSetValueKey, NULL, mark) ==
                   -1);
    veto_b_set_guard2 = 0;

    veto_a_delete_guard = 1;
    st = delete_value_cb(parent, L"RtGuard", KernelMode);
    check("delete RtGuard vetoed by A", st,
          STATUS_ACCESS_DENIED);
    v = query_dword(parent, L"RtGuard", &qst);
    check_ulong("RtGuard still 111 after delete veto", v, 111);
    veto_a_delete_guard = 0;
    st = delete_value_cb(parent, L"RtOther", KernelMode);
    check("delete RtOther allowed", st, 0);
    check_ulong("A PreDeleteValueKey RtOther",
                count_events(1, RegNtPreDeleteValueKey, "RtOther"),
                1);
    check_true("A PostDeleteValueKey seen",
               count_events(1, RegNtPostDeleteValueKey, NULL) >= 1);
    v = query_dword(parent, L"RtOther", &qst);
    check("RtOther gone", qst, STATUS_OBJECT_NAME_NOT_FOUND);

    veto_a_create_blocked = 1;
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtBlockedXYZ", KernelMode, &ctx,
                   &objx);
    check("create RtBlockedXYZ vetoed (real cmparse pre)", st,
          STATUS_ACCESS_DENIED);
    check_true("A PreCreateKeyEx RtBlocked seen",
               first_event(1, RegNtPreCreateKeyEx, NULL, 0) >= 0);
    veto_a_create_blocked = 0;
    st = parse_key(L"Select\\RtBlockedXYZ", KernelMode, NULL,
                   &objx);
    check("open RtBlockedXYZ absent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    make_ctx(&ctx);
    st = parse_key(L"Select\\RtAllowedXYZ", KernelMode, &ctx,
                   &objx);
    check("create RtAllowedXYZ allowed", st, 0);
    check_true("A PostCreateKeyEx seen",
               count_events(1, RegNtPostCreateKeyEx, NULL) >= 1);
    if (objx) rt_cm_close_key_body(objx);
    objx = NULL;
    st = parse_key(L"Select\\RtAllowedXYZ", KernelMode, NULL,
                   &objx);
    check("open RtAllowedXYZ", st, 0);
    check_true("A PreOpenKeyEx+PostOpenKeyEx seen",
               count_events(1, RegNtPreOpenKeyEx, NULL) >= 1 &&
               count_events(1, RegNtPostOpenKeyEx, NULL) >= 1);
    if (objx) rt_cm_close_key_body(objx);
    objx = NULL;

    mark = event_count;
    v = 1;
    st = set_value_cb(parent, L"RtRecurse", 4, &v, 4, KernelMode);
    check("set RtRecurse (A sets RtInner inside callback)", st,
          0);
    check("inner set status", inner_status, 0);
    check_true("A suppressed for inner RtInner pre",
               first_event(1, RegNtPreSetValueKey, "RtInner",
                           mark) == -1);
    check_true("B saw inner RtInner pre+post",
               first_event(2, RegNtPreSetValueKey, "RtInner",
                           mark) >= 0 &&
               first_event(2, RegNtPostSetValueKey, NULL, mark) >=
                   0);
    v = query_dword(parent, L"RtInner", &qst);
    check_ulong("RtInner==999", v, 999);

    st = GS_WRAP(CmUnRegisterCallback(cookie_a));
    check("unregister A", st, 0);
    check_ulong("callback count after unregister A",
                rt_cm_callback_count(), 1);
    st = GS_WRAP(CmUnRegisterCallback(cookie_a));
    check("unregister A again", st, STATUS_INVALID_PARAMETER);
    mark = event_count;
    v = 9;
    st = set_value_cb(parent, L"RtAfterUnreg", 4, &v, 4,
                      KernelMode);
    check("set RtAfterUnreg", st, 0);
    check_true("A silent after unregister, B fires",
               first_event(1, RegNtPreSetValueKey, NULL, mark) ==
                   -1 &&
               first_event(2, RegNtPreSetValueKey,
                           "RtAfterUnreg", mark) >= 0);

    /* Ex altitude registration */
    {
        UNICODE_STRING alt;
        make_us(&alt, L"320000");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)4,
                                          &cookie_ex4, NULL));
        check("CmRegisterCallbackEx 320000", st, 0);
        make_us(&alt, L"330000.5");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)5,
                                          &cookie_ex5, NULL));
        check("CmRegisterCallbackEx 330000.5", st, 0);
        make_us(&alt, L"310000");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)3,
                                          &cookie_ex3, NULL));
        check("CmRegisterCallbackEx 310000", st, 0);
        check_ulong("Ex count", rt_cm_ex_callback_count(), 3);
        check_ulong("real count B+dispatcher",
                    rt_cm_callback_count(), 2);
        make_us(&alt, L"0320000");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("duplicate altitude 0320000 collision", st,
              (NTSTATUS)0xC01C0011);
        make_us(&alt, L"320000.0");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("duplicate altitude 320000.0 collision", st,
              (NTSTATUS)0xC01C0011);
        make_us(&alt, L"");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("empty altitude invalid", st,
              STATUS_INVALID_PARAMETER);
        make_us(&alt, L"32x000");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("non-digit altitude invalid", st,
              STATUS_INVALID_PARAMETER);
        make_us(&alt, L".5");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("leading-dot altitude invalid", st,
              STATUS_INVALID_PARAMETER);
        make_us(&alt, L"320000.");
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("trailing-dot altitude invalid", st,
              STATUS_INVALID_PARAMETER);
        make_us(&alt, L"340000");
        st = GS_WRAP(CmRegisterCallbackEx(NULL, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("NULL function invalid", st,
              STATUS_INVALID_PARAMETER);
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, NULL,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, NULL));
        check("NULL altitude invalid", st,
              STATUS_INVALID_PARAMETER);
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          NULL, NULL));
        check("NULL cookie invalid", st, STATUS_INVALID_PARAMETER);
        st = GS_WRAP(CmRegisterCallbackEx(rec_cb, &alt,
                                          (PVOID)0x1000, (PVOID)9,
                                          &cookie_tmp, (PVOID)1));
        check("non-NULL Reserved invalid", st,
              STATUS_INVALID_PARAMETER);
        check_ulong("Ex count unchanged after negatives",
                    rt_cm_ex_callback_count(), 3);
    }

    mark = event_count;
    v = 5;
    st = set_value_cb(parent, L"RtEx", 4, &v, 4, KernelMode);
    check("set RtEx=5 with Ex callbacks", st, 0);
    i1 = first_event(5, RegNtPreSetValueKey, "RtEx", mark);
    i2 = first_event(4, RegNtPreSetValueKey, "RtEx", mark);
    i3 = first_event(3, RegNtPreSetValueKey, "RtEx", mark);
    check_true("Ex pre order 330000.5,320000,310000",
               i1 >= 0 && i1 < i2 && i2 < i3);
    i1 = first_event(3, RegNtPostSetValueKey, NULL, mark);
    i2 = first_event(4, RegNtPostSetValueKey, NULL, mark);
    i3 = first_event(5, RegNtPostSetValueKey, NULL, mark);
    check_true("Ex post order 310000,320000,330000.5",
               i1 >= 0 && i1 < i2 && i2 < i3);

    veto_ex320_set = 1;
    mark = event_count;
    v = 6;
    st = set_value_cb(parent, L"RtExGuard", 4, &v, 4, KernelMode);
    check("set RtExGuard vetoed by Ex320000", st,
          (NTSTATUS)0xC00000BB);
    v = query_dword(parent, L"RtExGuard", &qst);
    check("RtExGuard absent after Ex veto", qst,
          STATUS_OBJECT_NAME_NOT_FOUND);
    check_true("Ex330000.5 saw pre, Ex310000 did not",
               first_event(5, RegNtPreSetValueKey, "RtExGuard",
                           mark) >= 0 &&
               first_event(3, RegNtPreSetValueKey, "RtExGuard",
                           mark) == -1);
    i1 = first_event(5, RegNtPostSetValueKey, NULL, mark);
    check_true("Ex unwind post only to Ex330000.5, veto status",
               i1 >= 0 &&
               events[i1].post_status == (NTSTATUS)0xC00000BB &&
               first_event(4, RegNtPostSetValueKey, NULL, mark) ==
                   -1 &&
               first_event(3, RegNtPostSetValueKey, NULL, mark) ==
                   -1);
    veto_ex320_set = 0;

    make_ctx(&ctx);
    st = parse_key(L"Select\\RtCallbackXYZ\\RtChild", KernelMode,
                   &ctx, &child);
    check("create RtChild", st, 0);
    veto_ex310_delete_key = 1;
    st = GS_WRAP(rt_cm_delete_key_cb(child, KernelMode));
    check("delete RtChild vetoed by Ex310000", st,
          STATUS_ACCESS_DENIED);
    st = parse_key(L"Select\\RtCallbackXYZ\\RtChild", KernelMode,
                   NULL, &objx);
    check("RtChild still present after delete veto", st, 0);
    if (objx) rt_cm_close_key_body(objx);
    objx = NULL;
    veto_ex310_delete_key = 0;
    mark = event_count;
    st = GS_WRAP(rt_cm_delete_key_cb(child, KernelMode));
    check("delete RtChild allowed", st, 0);
    check_true("Ex PreDeleteKey+PostDeleteKey seen",
               first_event(3, RegNtPreDeleteKey, NULL, mark) >= 0 &&
               first_event(3, RegNtPostDeleteKey, NULL, mark) >=
                   0);
    if (child) rt_cm_close_key_body(child);
    child = NULL;
    st = parse_key(L"Select\\RtCallbackXYZ\\RtChild", KernelMode,
                   NULL, &objx);
    check("RtChild gone", st, STATUS_OBJECT_NAME_NOT_FOUND);

    st = GS_WRAP(rt_cm_unregister_callback(cookie_ex4));
    check("unregister Ex320000", st, 0);
    check_ulong("Ex count after unregister",
                rt_cm_ex_callback_count(), 2);
    st = GS_WRAP(rt_cm_unregister_callback(cookie_ex4));
    check("unregister Ex320000 again", st,
          STATUS_INVALID_PARAMETER);
    mark = event_count;
    v = 10;
    st = set_value_cb(parent, L"RtExAfter", 4, &v, 4, KernelMode);
    check("set RtExAfter", st, 0);
    check_true("Ex320000 silent, Ex310000+Ex330000.5 fire",
               first_event(4, RegNtPreSetValueKey, NULL, mark) ==
                   -1 &&
               first_event(3, RegNtPreSetValueKey, "RtExAfter",
                           mark) >= 0 &&
               first_event(5, RegNtPreSetValueKey, "RtExAfter",
                           mark) >= 0);

    st = GS_WRAP(rt_cm_unregister_callback(cookie_b));
    check("unregister plain B via rt wrapper", st, 0);
    check_ulong("real count dispatcher only",
                rt_cm_callback_count(), 1);

    mark = event_count;
    v = 11;
    st = set_value_cb(parent, L"RtUserMode", 4, &v, 4, UserMode);
    check("UserMode set denied", st, STATUS_ACCESS_DENIED);
    check_true("no callback fired for UserMode deny",
               event_count == mark);

    st = GS_WRAP(rt_cm_flush_key(parent, KernelMode));
    check("CmFlushKey parent", st, 0);
    check_true("flush wrote to disk", g_write_calls > 0);
    if (parent) rt_cm_close_key_body(parent);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm registry-callback create (real cmhook "
          "register/unregister/notify/veto/unwind/recursion + "
          "own Ex altitude dispatcher, flushed)\n");
    return 0;
}
