/* Own glue: WRK CmNotifyChangeKey closure proof. Links real
 * cmnotify.o (CmpNotifyChangeKey/CmpReportNotify/
 * CmpPostNotify/CmpFlushNotify) on the proven rename
 * closure, with own NtNotifyChangeKey-shaped wrapper in
 * cm-notify-shims.c. Two phases on a COPY of the SYSTEM
 * hive: create (async PostAsyncKernel + sync PostSynchronous
 * arms, NAME/LAST_SET/ATTRIBUTES/SECURITY filter exactness,
 * single-key vs subtree, subkey create/delete, value
 * set/delete, rename/delete/close cleanup, NotifyPending
 * immediate re-arm, filter retained on re-arm, invalid
 * filter/body/UserMode/deleted exact negatives, unrelated
 * key silence, flush), verify (fresh process reopens
 * flushed copy: final values exact, deleted keys absent).
 * Donor local/read-only, never committed. Membrane only:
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
NTSTATUS rt_cm_notify_change_key(PVOID, ULONG, BOOLEAN, BOOLEAN,
                                 void *, KPROCESSOR_MODE);
NTSTATUS rt_cm_notify_sync_poll(void);
NTSTATUS rt_cm_notify_sync_cancel(void);
NTSTATUS rt_cm_close_key_body_notify(PVOID);
void rt_cm_notify_init_thread(void *);
ULONG rt_cm_notify_post_signals(void);
ULONG rt_cm_notify_irql(void);
void *CreateEventA(void *, int, int, const char *);
unsigned long WaitForSingleObject(void *, unsigned long);


/* ---- notify helpers ---- */
static NTSTATUS arm(PVOID body, ULONG filter, BOOLEAN tree,
                    void *event) {
    return GS_WRAP(rt_cm_notify_change_key(body, filter, tree,
                                           TRUE, event,
                                           KernelMode));
}
static int signalled(void *event) {
    return WaitForSingleObject(event, 0) == 0;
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
static NTSTATUS create_key(const WCHAR *path, PVOID *body) {
    CM_PARSE_CONTEXT ctx;
    make_ctx(&ctx);
    return parse_key(path, KernelMode, &ctx, body);
}
static NTSTATUS open_key(const WCHAR *path, PVOID *body) {
    return parse_key(path, KernelMode, NULL, body);
}

int main(void) {
    NTSTATUS st, qst;
    PVOID w = NULL, child = NULL, grand = NULL, sib = NULL,
          other = NULL, tmp = NULL, tmp2 = NULL;
    PVOID w_last = NULL, w_name = NULL, w_tree = NULL,
          w_attr = NULL, w_ret = NULL, w_pend = NULL,
          w_sync = NULL, w_ren = NULL, w_sel = NULL,
          w_del = NULL, w_close = NULL, ren = NULL,
          ren_child = NULL, del = NULL;
    void *ev = CreateEventA(0, 1, 0, 0);
    ULONG v, signals_before;
    int rc, verify = 0;
    char *cmd = GetCommandLineA(), *path = cmd, *mode;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    mode = path;
    while (*mode && *mode != ' ') mode++;
    if (*mode == ' ') { *mode = 0; mode++; }
    while (*mode == ' ') mode++;
    if (!*path || !*mode) {
        out_s("usage: cm-notify-test <hivecopy> create|verify\n");
        return 2;
    }
    if (mode[0] == 'v') verify = 1;
    rc = open_hive(path);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);

    if (verify) {
        st = open_key(L"Select\\RtNotifyXYZ", &w);
        check("reopen Select\\RtNotifyXYZ after flush+exit", st, 0);
        if (st != 0) return 1;
        v = query_dword(w, L"RtFinal", &qst);
        check("verify RtFinal query", qst, 0);
        check_ulong("verify RtFinal==31337", v, 31337);
        st = open_key(L"Select\\RtNotifyXYZ\\RtChild\\RtGrand",
                      &grand);
        check("reopen RtChild\\RtGrand", st, 0);
        if (grand) rt_cm_close_key_body(grand);
        st = open_key(L"Select\\RtNotifyRen2XYZ", &ren);
        check("reopen RtNotifyRen2XYZ", st, 0);
        if (ren) {
            v = query_dword(ren, L"RtRenVal", &qst);
            check_ulong("verify RtRenVal==999", v, 999);
            rt_cm_close_key_body(ren);
        }
        st = open_key(L"Select\\RtNotifyRenXYZ", &tmp);
        check("verify RtNotifyRenXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = open_key(L"Select\\RtNotifyDelXYZ", &tmp);
        check("verify RtNotifyDelXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = open_key(L"Select\\RtNotifyXYZ\\RtSub1", &tmp);
        check("verify RtSub1 absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        rt_cm_close_key_body(w);
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm notify verify (flushed hive reopened, "
              "final values exact, deleted/renamed-old absent)\n");
        return 0;
    }

    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));
    st = create_key(L"Select\\RtNotifyXYZ", &w);
    check("create Select\\RtNotifyXYZ", st, 0);
    if (st != 0) return 1;
    st = create_key(L"Select\\RtNotifyXYZ\\RtChild", &child);
    check("create RtChild", st, 0);
    st = create_key(L"Select\\RtNotifyXYZ\\RtChild\\RtGrand",
                    &grand);
    check("create RtGrand", st, 0);
    st = create_key(L"Select\\RtNotifySibXYZ", &sib);
    check("create Select\\RtNotifySibXYZ", st, 0);
    st = create_key(L"Select\\RtOtherXYZ", &other);
    check("create Select\\RtOtherXYZ", st, 0);
    v = 1;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=1", st, 0);

    /* Exact negatives before any arm. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_last);
    check("open watcher body w_last", st, 0);
    st = arm(w_last, 0x10, FALSE, ev);
    check("arm filter 0x10 illegal", st, STATUS_INVALID_PARAMETER);
    st = arm(w_last, 0xFFFFFFFF, FALSE, ev);
    check("arm filter all-bits illegal", st,
          STATUS_INVALID_PARAMETER);
    st = arm(w_last, REG_NOTIFY_CHANGE_NAME | 0x20, FALSE, ev);
    check("arm filter NAME|0x20 illegal", st,
          STATUS_INVALID_PARAMETER);
    check_true("no NotifyBlock after illegal filters",
               ((PCM_KEY_BODY)w_last)->NotifyBlock == NULL);
    st = arm(NULL, REG_NOTIFY_CHANGE_NAME, FALSE, ev);
    check("arm NULL body", st, STATUS_INVALID_PARAMETER);
    {
        CM_KEY_BODY bad;
        memset(&bad, 0, sizeof bad);
        st = arm(&bad, REG_NOTIFY_CHANGE_NAME, FALSE, ev);
        check("arm bad-type body", st, STATUS_INVALID_PARAMETER);
    }
    st = GS_WRAP(rt_cm_notify_change_key(
        w_last, REG_NOTIFY_CHANGE_NAME, FALSE, TRUE, ev,
        UserMode));
    check("arm UserMode denied (no token membrane)", st,
          STATUS_ACCESS_DENIED);
    st = GS_WRAP(rt_cm_notify_change_key(
        w_last, REG_NOTIFY_CHANGE_NAME, FALSE, TRUE, NULL,
        KernelMode));
    check("arm async without event", st,
          STATUS_INVALID_PARAMETER);
    check_true("no NotifyBlock after negatives",
               ((PCM_KEY_BODY)w_last)->NotifyBlock == NULL);
    check_true("event unsignalled after negatives", !signalled(ev));

    /* Filter 0 is legal, arms, never signals; close cleans up. */
    st = arm(w_last, 0, TRUE, ev);
    check("arm filter 0 legal pending", st, STATUS_PENDING);
    v = 2;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=2 under filter-0 watch", st, 0);
    check_true("filter 0 not signalled", !signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_last));
    check("close filter-0 watcher", st, 0);
    check_true("close cleanup signalled filter-0 watcher",
               signalled(ev));
    w_last = NULL;

    /* LAST_SET single-key. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_last);
    check("open w_last again", st, 0);
    st = arm(w_last, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("arm LAST_SET single", st, STATUS_PENDING);
    v = 3;
    st = set_value(child, L"RtChildVal", 4, &v, 4, KernelMode);
    check("set child value", st, 0);
    check_true("LAST_SET single: child set silent",
               !signalled(ev));
    st = create_key(L"Select\\RtNotifyXYZ\\RtSub1", &tmp);
    check("create RtSub1", st, 0);
    check_true("LAST_SET single: subkey create silent",
               !signalled(ev));
    v = 4;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=4", st, 0);
    check_true("LAST_SET single: own set signalled",
               signalled(ev));
    st = arm(w_last, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("re-arm LAST_SET", st, STATUS_PENDING);
    check_true("re-arm cleared event", !signalled(ev));
    st = delete_value(w, L"RtVal", KernelMode);
    check("delete RtVal", st, 0);
    check_true("LAST_SET: value delete signalled", signalled(ev));
    st = arm(w_last, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("re-arm LAST_SET 2", st, STATUS_PENDING);
    v = 5;
    st = set_value(sib, L"RtSibVal", 4, &v, 4, KernelMode);
    check("set sibling value", st, 0);
    check_true("LAST_SET: unrelated sibling silent",
               !signalled(ev));
    v = 6;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=6", st, 0);
    check_true("LAST_SET: own set signalled again",
               signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_last));
    check("close w_last", st, 0);
    w_last = NULL;

    /* NAME single-key. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_name);
    check("open w_name", st, 0);
    st = arm(w_name, REG_NOTIFY_CHANGE_NAME, FALSE, ev);
    check("arm NAME single", st, STATUS_PENDING);
    v = 7;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=7", st, 0);
    check_true("NAME single: value set silent", !signalled(ev));
    st = create_key(L"Select\\RtNotifyXYZ\\RtSub2", &tmp2);
    check("create RtSub2", st, 0);
    check_true("NAME single: subkey create signalled",
               signalled(ev));
    st = arm(w_name, REG_NOTIFY_CHANGE_NAME, FALSE, ev);
    check("re-arm NAME", st, STATUS_PENDING);
    st = GS_WRAP(rt_cm_delete_key(tmp2, KernelMode));
    check("delete RtSub2", st, 0);
    rt_cm_close_key_body(tmp2); tmp2 = NULL;
    check_true("NAME single: subkey delete signalled",
               signalled(ev));
    st = arm(w_name, REG_NOTIFY_CHANGE_NAME, FALSE, ev);
    check("re-arm NAME 2", st, STATUS_PENDING);
    st = create_key(L"Select\\RtNotifyXYZ\\RtChild\\RtGrandSub",
                    &tmp2);
    check("create RtGrandSub", st, 0);
    check_true("NAME single: grandchild create silent",
               !signalled(ev));
    st = GS_WRAP(rt_cm_delete_key(tmp2, KernelMode));
    check("delete RtGrandSub", st, 0);
    rt_cm_close_key_body(tmp2); tmp2 = NULL;
    check_true("NAME single: grandchild delete silent",
               !signalled(ev));
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtSub1", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    check_true("NAME single: RtSub1 delete signalled",
               signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_name));
    check("close w_name", st, 0);
    w_name = NULL;

    /* Subtree NAME|LAST_SET. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_tree);
    check("open w_tree", st, 0);
    st = arm(w_tree,
             REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
             TRUE, ev);
    check("arm NAME|LAST_SET subtree", st, STATUS_PENDING);
    v = 8;
    st = set_value(grand, L"RtGrandVal", 4, &v, 4, KernelMode);
    check("set grandchild value", st, 0);
    check_true("subtree: grandchild set signalled", signalled(ev));
    st = arm(w_tree,
             REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
             TRUE, ev);
    check("re-arm subtree", st, STATUS_PENDING);
    st = create_key(
        L"Select\\RtNotifyXYZ\\RtChild\\RtGrand\\RtDeep", &tmp);
    check("create RtDeep", st, 0);
    check_true("subtree: deep create signalled", signalled(ev));
    st = arm(w_tree,
             REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
             TRUE, ev);
    check("re-arm subtree 2", st, STATUS_PENDING);
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtDeep", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    check_true("subtree: deep delete signalled", signalled(ev));
    st = arm(w_tree,
             REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
             TRUE, ev);
    check("re-arm subtree 3", st, STATUS_PENDING);
    v = 9;
    st = set_value(sib, L"RtSibVal", 4, &v, 4, KernelMode);
    check("set sibling value 2", st, 0);
    st = create_key(L"Select\\RtNotifySibXYZ\\RtSibSub", &tmp);
    check("create RtSibSub", st, 0);
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtSibSub", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    v = 10;
    st = set_value(other, L"RtOtherVal", 4, &v, 4, KernelMode);
    check("set other value", st, 0);
    check_true("subtree: unrelated keys silent", !signalled(ev));
    v = 11;
    st = set_value(child, L"RtChildVal", 4, &v, 4, KernelMode);
    check("set child value 2", st, 0);
    check_true("subtree: child set signalled", signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_tree));
    check("close w_tree", st, 0);
    w_tree = NULL;

    /* ATTRIBUTES|SECURITY: no signal on NAME/LAST_SET events
     * (security-method report site cmse.c not linked). */
    st = open_key(L"Select\\RtNotifyXYZ", &w_attr);
    check("open w_attr", st, 0);
    st = arm(w_attr,
             REG_NOTIFY_CHANGE_ATTRIBUTES |
                 REG_NOTIFY_CHANGE_SECURITY,
             TRUE, ev);
    check("arm ATTRIBUTES|SECURITY subtree", st, STATUS_PENDING);
    v = 12;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=12", st, 0);
    st = create_key(L"Select\\RtNotifyXYZ\\RtSub3", &tmp);
    check("create RtSub3", st, 0);
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtSub3", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    check_true("ATTRIBUTES|SECURITY silent on set/create/delete",
               !signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_attr));
    check("close w_attr", st, 0);
    check_true("close cleanup signalled attr watcher",
               signalled(ev));
    w_attr = NULL;

    /* Filter/watch-tree retained on re-arm (donor: existing
     * NotifyBlock is not updated). */
    st = open_key(L"Select\\RtNotifyXYZ", &w_ret);
    check("open w_ret", st, 0);
    st = arm(w_ret, REG_NOTIFY_CHANGE_NAME, FALSE, ev);
    check("arm w_ret NAME single", st, STATUS_PENDING);
    st = create_key(L"Select\\RtNotifyXYZ\\RtSub4", &tmp);
    check("create RtSub4", st, 0);
    check_true("w_ret create signalled", signalled(ev));
    st = arm(w_ret, REG_NOTIFY_CHANGE_LAST_SET, TRUE, ev);
    check("re-arm w_ret LAST_SET subtree (retained NAME)",
          st, STATUS_PENDING);
    v = 13;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=13", st, 0);
    check_true("retained NAME filter: value set silent",
               !signalled(ev));
    st = create_key(L"Select\\RtNotifyXYZ\\RtSub5", &tmp2);
    check("create RtSub5", st, 0);
    check_true("retained NAME filter: create signalled",
               signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_ret));
    check("close w_ret", st, 0);
    w_ret = NULL;
    st = GS_WRAP(rt_cm_delete_key(tmp, KernelMode));
    check("delete RtSub4", st, 0);
    rt_cm_close_key_body(tmp); tmp = NULL;
    st = GS_WRAP(rt_cm_delete_key(tmp2, KernelMode));
    check("delete RtSub5", st, 0);
    rt_cm_close_key_body(tmp2); tmp2 = NULL;

    /* NotifyPending: change with no post armed is delivered
     * immediately on re-arm. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_pend);
    check("open w_pend", st, 0);
    st = arm(w_pend, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("arm w_pend LAST_SET", st, STATUS_PENDING);
    v = 14;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=14", st, 0);
    check_true("w_pend signalled", signalled(ev));
    v = 15;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=15 (no post armed)", st, 0);
    st = arm(w_pend, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("re-arm after pending change returns SUCCESS", st, 0);
    check_true("pending change signalled at once", signalled(ev));
    v = 16;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=16 (pending again)", st, 0);
    st = GS_WRAP(rt_cm_notify_change_key(
        w_pend, REG_NOTIFY_CHANGE_LAST_SET, FALSE, FALSE, NULL,
        KernelMode));
    check("sync arm on pending returns ENUM_DIR", st,
          STATUS_NOTIFY_ENUM_DIR);
    st = GS_WRAP(rt_cm_close_key_body_notify(w_pend));
    check("close w_pend", st, 0);
    w_pend = NULL;

    /* Synchronous PostSynchronous arm/poll/cancel. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_sync);
    check("open w_sync", st, 0);
    st = GS_WRAP(rt_cm_notify_change_key(
        w_sync, REG_NOTIFY_CHANGE_LAST_SET, FALSE, FALSE, NULL,
        KernelMode));
    check("sync arm LAST_SET single", st, STATUS_PENDING);
    st = GS_WRAP(rt_cm_notify_sync_poll());
    check("sync poll before change", st, STATUS_PENDING);
    v = 17;
    st = set_value(child, L"RtChildVal", 4, &v, 4, KernelMode);
    check("set child value 3", st, 0);
    st = GS_WRAP(rt_cm_notify_sync_poll());
    check("sync poll after child set (single silent)", st,
          STATUS_PENDING);
    v = 18;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=18", st, 0);
    st = GS_WRAP(rt_cm_notify_sync_poll());
    check("sync poll after own set", st, STATUS_NOTIFY_ENUM_DIR);
    st = GS_WRAP(rt_cm_notify_sync_poll());
    check("sync poll after reap", st, STATUS_INVALID_PARAMETER);
    st = GS_WRAP(rt_cm_notify_change_key(
        w_sync, REG_NOTIFY_CHANGE_LAST_SET, FALSE, FALSE, NULL,
        KernelMode));
    check("sync re-arm", st, STATUS_PENDING);
    st = open_key(L"Select\\RtNotifyXYZ", &tmp);
    check("open second sync body", st, 0);
    st = GS_WRAP(rt_cm_notify_change_key(
        tmp, REG_NOTIFY_CHANGE_LAST_SET, FALSE, FALSE, NULL,
        KernelMode));
    check("second concurrent sync arm rejected", st,
          STATUS_INVALID_PARAMETER);
    rt_cm_close_key_body(tmp); tmp = NULL;
    st = GS_WRAP(rt_cm_notify_sync_cancel());
    check("sync cancel", st, STATUS_NOTIFY_CLEANUP);
    v = 19;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=19 after cancel", st, 0);
    st = GS_WRAP(rt_cm_notify_sync_poll());
    check("sync poll after cancel", st, STATUS_INVALID_PARAMETER);
    st = GS_WRAP(rt_cm_close_key_body_notify(w_sync));
    check("close w_sync", st, 0);
    w_sync = NULL;

    /* Rename: own watchers get flush cleanup, parent subtree
     * watcher gets no NAME (WRK CmRenameKey reports none). */
    st = create_key(L"Select\\RtNotifyRenXYZ", &ren);
    check("create RtNotifyRenXYZ", st, 0);
    st = create_key(L"Select\\RtNotifyRenXYZ\\RtRenChild",
                    &ren_child);
    check("create RtRenChild", st, 0);
    v = 999;
    st = set_value(ren, L"RtRenVal", 4, &v, 4, KernelMode);
    check("set RtRenVal=999", st, 0);
    st = open_key(L"Select\\RtNotifyRenXYZ", &w_ren);
    check("open w_ren", st, 0);
    st = arm(w_ren,
             REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
             TRUE, ev);
    check("arm w_ren subtree", st, STATUS_PENDING);
    st = open_key(L"Select", &w_sel);
    check("open Select watcher", st, 0);
    {
        void *ev_sel = CreateEventA(0, 1, 0, 0);
        st = arm(w_sel, REG_NOTIFY_CHANGE_NAME, TRUE, ev_sel);
        check("arm Select NAME subtree", st, STATUS_PENDING);
        st = rename_key(ren, L"RtNotifyRen2XYZ", KernelMode);
        check("rename RtNotifyRenXYZ -> RtNotifyRen2XYZ", st, 0);
        check_true("rename: own watcher cleanup-signalled",
                   signalled(ev));
        check_true("rename: NotifyBlock flushed",
                   ((PCM_KEY_BODY)w_ren)->NotifyBlock == NULL);
        check_true("rename: parent NAME watcher silent (WRK)",
                   !signalled(ev_sel));
        st = GS_WRAP(rt_cm_close_key_body_notify(w_sel));
        check("close Select watcher", st, 0);
        check_true("close cleanup signalled Select watcher",
                   signalled(ev_sel));
        CloseHandle(ev_sel);
    }
    w_sel = NULL;
    st = arm(w_ren, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("re-arm w_ren after rename", st, STATUS_PENDING);
    v = 1000;
    st = set_value(ren, L"RtRenVal2", 4, &v, 4, KernelMode);
    check("set RtRenVal2 after rename", st, 0);
    check_true("post-rename set signalled", signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(w_ren));
    check("close w_ren", st, 0);
    w_ren = NULL;

    /* Delete watched key: own watcher cleanup + parent NAME. */
    st = create_key(L"Select\\RtNotifyDelXYZ", &del);
    check("create RtNotifyDelXYZ", st, 0);
    st = open_key(L"Select\\RtNotifyDelXYZ", &w_del);
    check("open w_del", st, 0);
    st = arm(w_del,
             REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
             TRUE, ev);
    check("arm w_del subtree", st, STATUS_PENDING);
    st = open_key(L"Select", &w_sel);
    check("open Select watcher 2", st, 0);
    {
        void *ev_sel = CreateEventA(0, 1, 0, 0);
        st = arm(w_sel, REG_NOTIFY_CHANGE_NAME, FALSE, ev_sel);
        check("arm Select NAME single", st, STATUS_PENDING);
        st = GS_WRAP(rt_cm_delete_key(del, KernelMode));
        check("delete RtNotifyDelXYZ", st, 0);
        check_true("delete: own watcher cleanup-signalled",
                   signalled(ev));
        check_true("delete: parent NAME watcher signalled",
                   signalled(ev_sel));
        st = GS_WRAP(rt_cm_close_key_body_notify(w_sel));
        check("close Select watcher 2", st, 0);
        CloseHandle(ev_sel);
    }
    w_sel = NULL;
    st = arm(w_del, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("arm on deleted key", st, STATUS_KEY_DELETED);
    st = GS_WRAP(rt_cm_close_key_body_notify(w_del));
    check("close w_del", st, 0);
    w_del = NULL;
    rt_cm_close_key_body(del); del = NULL;

    /* Close with armed post: cleanup, then no dangling post. */
    st = open_key(L"Select\\RtNotifyXYZ", &w_close);
    check("open w_close", st, 0);
    st = arm(w_close, REG_NOTIFY_CHANGE_LAST_SET, FALSE, ev);
    check("arm w_close", st, STATUS_PENDING);
    st = GS_WRAP(rt_cm_close_key_body_notify(w_close));
    check("close armed w_close", st, 0);
    check_true("close armed: cleanup signalled", signalled(ev));
    w_close = NULL;
    signals_before = rt_cm_notify_post_signals();
    v = 20;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=20 after close", st, 0);
    check_ulong("no post after close (signals unchanged)",
                rt_cm_notify_post_signals(), signals_before);

    v = 31337;
    st = set_value(w, L"RtFinal", 4, &v, 4, KernelMode);
    check("set RtFinal=31337", st, 0);
    st = GS_WRAP(rt_cm_flush_key(w, KernelMode));
    check("CmFlushKey watched key", st, 0);
    check_true("flush wrote to disk", g_write_calls > 0);
    out_s("  post_signals=");
    out_dec(rt_cm_notify_post_signals());
    out_s(" irql="); out_dec(rt_cm_notify_irql()); out_s("\n");
    check_ulong("irql restored 0", rt_cm_notify_irql(), 0);
    if (ren_child) rt_cm_close_key_body(ren_child);
    if (ren) rt_cm_close_key_body(ren);
    if (grand) rt_cm_close_key_body(grand);
    if (child) rt_cm_close_key_body(child);
    if (sib) rt_cm_close_key_body(sib);
    if (other) rt_cm_close_key_body(other);
    if (w) rt_cm_close_key_body(w);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(ev);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm notify create (real CmpNotifyChangeKey/"
          "CmpReportNotify/CmpPostNotify, filter/subtree/"
          "pending/sync/rename/delete/close exact, flushed)\n");
    return 0;
}
