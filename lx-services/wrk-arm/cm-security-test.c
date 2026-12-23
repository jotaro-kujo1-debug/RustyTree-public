/* Own glue: WRK cm key-security closure proof. Links real
 * cmse.o + cmsecache.o on the proven notify closure, with
 * own Se/Rtl security helpers and NtQuery/SetSecurityObject-
 * shaped wrappers in cm-security-shims.c. Two phases on a
 * COPY of the SYSTEM hive: create (inherited SD query,
 * DACL/owner/group/SACL set+query exact, generic mapping,
 * protected/unprotected, NULL DACL, same-size and shared-
 * descriptor refcount paths, SECURITY notify delivery,
 * callback no-fire donor shape, HiveRoot SD, Rtl helper
 * negatives, invalid/UserMode/deleted/wrong-type exact
 * negatives, rename under real access check, flush),
 * verify (fresh process, security cache rebuild over the
 * flushed copy, final SD exact). Donor local/read-only,
 * never committed. Membrane only: container Wine proof is
 * not PC proof, not NK guest proof, driver not ready, not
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
ULONG rt_cm_security_cache_count(void*);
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
    check_true("rt_cm_security_init rebuild cache",
               rt_cm_security_init(&cmhive));
    out_s("  security cache count=");
    out_dec(rt_cm_security_cache_count(&cmhive)); out_s("\n");
    check_true("security cache non-empty",
               rt_cm_security_cache_count(&cmhive) > 0);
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
NTSTATUS rt_cm_query_key_security(PVOID, ULONG, PVOID, PULONG,
                                  KPROCESSOR_MODE);
NTSTATUS rt_cm_set_key_security(PVOID, ULONG, PVOID, ULONG,
                                KPROCESSOR_MODE);
PVOID CmpHiveRootSecurityDescriptor(VOID);
NTSTATUS rt_cm_unregister_callback(LARGE_INTEGER);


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


/* ---- SD builder/parser helpers (own, byte-exact) ---- */
static ULONG make_sid(UCHAR *buf, UCHAR auth_last,
                      const ULONG *subs, UCHAR n) {
    UCHAR i;
    memset(buf, 0, 8 + 4 * n);
    buf[0] = 1; buf[1] = n; buf[7] = auth_last;
    for (i = 0; i < n; i++)
        memcpy(buf + 8 + 4 * i, &subs[i], 4);
    return 8 + 4 * n;
}
static UCHAR sid_system[64], sid_admins[64], sid_world[64],
    sid_user[64], sid_group[64];
static ULONG len_system, len_admins, len_world, len_user, len_group;
static void init_sids(void) {
    static const ULONG s_sys[] = {18};
    static const ULONG s_adm[] = {32, 544};
    static const ULONG s_wld[] = {0};
    static const ULONG s_usr[] = {21, 100, 200, 300, 1001};
    static const ULONG s_grp[] = {21, 100, 200, 300, 513};
    len_system = make_sid(sid_system, 5, s_sys, 1);
    len_admins = make_sid(sid_admins, 5, s_adm, 2);
    len_world = make_sid(sid_world, 1, s_wld, 1);
    len_user = make_sid(sid_user, 5, s_usr, 5);
    len_group = make_sid(sid_group, 5, s_grp, 5);
}
typedef struct _RT_ACE_SPEC {
    UCHAR Type, Flags;
    ULONG Mask;
    const UCHAR *Sid;
    ULONG SidLen;
} RT_ACE_SPEC;
static ULONG build_acl(UCHAR *buf, const RT_ACE_SPEC *aces, ULONG n) {
    ULONG off = 8, i;
    memset(buf, 0, 1024);
    buf[0] = 2; /* ACL_REVISION */
    for (i = 0; i < n; i++) {
        ULONG ace_size = (8 + aces[i].SidLen + 3) & ~3UL;
        buf[off] = aces[i].Type;
        buf[off + 1] = aces[i].Flags;
        memcpy(buf + off + 2, &ace_size, 2);
        memcpy(buf + off + 4, &aces[i].Mask, 4);
        memcpy(buf + off + 8, aces[i].Sid, aces[i].SidLen);
        off += ace_size;
    }
    memcpy(buf + 2, &off, 2); /* AclSize */
    memcpy(buf + 4, &n, 2);   /* AceCount */
    return off;
}
/* Absolute SD: header + owner/group/sacl/dacl components.
 * present flags: 1 owner, 2 group, 4 dacl-present (acl may
 * be NULL for NULL DACL), 8 sacl-present. */
static ULONG build_sd_abs(UCHAR *buf, ULONG present,
                          const UCHAR *owner, ULONG owner_len,
                          const UCHAR *group, ULONG group_len,
                          const UCHAR *dacl, ULONG dacl_len,
                          const UCHAR *sacl, ULONG sacl_len) {
    PISECURITY_DESCRIPTOR sd = (PISECURITY_DESCRIPTOR)buf;
    ULONG off = sizeof(SECURITY_DESCRIPTOR);
    memset(buf, 0, 4096);
    sd->Revision = 1;
    if (present & 1) {
        sd->Owner = (PSID)(buf + off);
        memcpy(buf + off, owner, owner_len); off += owner_len;
    }
    if (present & 2) {
        sd->Group = (PSID)(buf + off);
        memcpy(buf + off, group, group_len); off += group_len;
    }
    if (present & 8) {
        sd->Control |= SE_SACL_PRESENT;
        if (sacl) {
            sd->Sacl = (PACL)(buf + off);
            memcpy(buf + off, sacl, sacl_len); off += sacl_len;
        }
    }
    if (present & 4) {
        sd->Control |= SE_DACL_PRESENT;
        if (dacl) {
            sd->Dacl = (PACL)(buf + off);
            memcpy(buf + off, dacl, dacl_len); off += dacl_len;
        }
    }
    return off;
}
static UCHAR sd_buf[4096], acl_buf[1024], sacl_buf[1024];
static UCHAR query_sd[8192];

static NTSTATUS query_sec(PVOID body, ULONG info, ULONG buf_len,
                          PULONG result, KPROCESSOR_MODE mode) {
    *result = buf_len;
    memset(query_sd, 0xA5, sizeof query_sd);
    return GS_WRAP(rt_cm_query_key_security(body, info, query_sd,
                                            result, mode));
}
static NTSTATUS set_sec(PVOID body, ULONG info, UCHAR *mod,
                        ULONG mod_len, KPROCESSOR_MODE mode) {
    return GS_WRAP(rt_cm_set_key_security(body, info, mod,
                                          mod_len, mode));
}
/* Parse query_sd (self-relative) component pointers. */
static SECURITY_DESCRIPTOR_RELATIVE *q_hdr(void) {
    return (SECURITY_DESCRIPTOR_RELATIVE *)query_sd;
}
static const UCHAR *q_part(ULONG off) {
    return off ? query_sd + off : NULL;
}
static ULONG sid_len_at(const UCHAR *sid) {
    return 8 + 4 * (ULONG)sid[1];
}
static void check_sid(const char *label, const UCHAR *got,
                      const UCHAR *want, ULONG want_len) {
    check_true(label, got && sid_len_at(got) == want_len &&
               memcmp(got, want, want_len) == 0);
}
static void check_acl(const char *label, const UCHAR *acl,
                      const RT_ACE_SPEC *want, ULONG n) {
    ULONG off = 8, i;
    USHORT count, size;
    check_true(label, acl != NULL);
    if (!acl) return;
    memcpy(&size, acl + 2, 2);
    memcpy(&count, acl + 4, 2);
    check_ulong("  acl AceCount", count, n);
    for (i = 0; i < n && i < count; i++) {
        USHORT ace_size;
        ULONG mask;
        memcpy(&ace_size, acl + off + 2, 2);
        memcpy(&mask, acl + off + 4, 4);
        check_ulong("  ace Type", acl[off], want[i].Type);
        check_ulong("  ace Flags", acl[off + 1], want[i].Flags);
        check_ulong("  ace Mask", mask, want[i].Mask);
        check_sid("  ace Sid exact", acl + off + 8,
                  want[i].Sid, want[i].SidLen);
        off += ace_size;
    }
    check_ulong("  acl AclSize consumed", off, size);
}

/* Rtl helpers via the __imp_ pointers cmse.o references. */
extern PVOID __imp_RtlCreateAcl, __imp_RtlAddAccessAllowedAce,
    __imp_RtlGetAce, __imp_RtlCreateSecurityDescriptor,
    __imp_RtlSetDaclSecurityDescriptor, __imp_RtlInitializeSid,
    __imp_RtlLengthRequiredSid, __imp_RtlSubAuthoritySid,
    __imp_RtlLengthSecurityDescriptor;
typedef NTSTATUS (*PFN3)(PVOID, ULONG, ULONG);
typedef NTSTATUS (*PFN2)(PVOID, ULONG);
typedef NTSTATUS (*PFN_ADDACE)(PVOID, ULONG, ULONG, PVOID);
typedef NTSTATUS (*PFN_GETACE)(PVOID, ULONG, PVOID *);
typedef NTSTATUS (*PFN_SETDACL)(PVOID, int, PVOID, int);
typedef NTSTATUS (*PFN_INITSID)(PVOID, PVOID, UCHAR);
typedef ULONG (*PFN_ULONG1)(ULONG);
typedef PULONG (*PFN_SUBAUTH)(PVOID, ULONG);
typedef ULONG (*PFN_LENSD)(PVOID);

static ULONG cb_count;
static NTSTATUS rec_cb(PVOID ctx, PVOID arg1, PVOID arg2) {
    (void)ctx; (void)arg1; (void)arg2;
    cb_count++;
    return STATUS_SUCCESS;
}

#define INFO_ALL (OWNER_SECURITY_INFORMATION | \
                  GROUP_SECURITY_INFORMATION | \
                  DACL_SECURITY_INFORMATION | \
                  SACL_SECURITY_INFORMATION)

static void check_final_sd(PVOID body, const char *label) {
    static const RT_ACE_SPEC want_dacl[3] = {0};
    RT_ACE_SPEC dacl[3], sacl[1];
    ULONG result = 0;
    NTSTATUS st;
    dacl[0].Type = 0; dacl[0].Flags = CONTAINER_INHERIT_ACE;
    dacl[0].Mask = KEY_ALL_ACCESS;
    dacl[0].Sid = sid_system; dacl[0].SidLen = len_system;
    dacl[1].Type = 0;
    dacl[1].Flags = CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE;
    dacl[1].Mask = KEY_READ | KEY_SET_VALUE;
    dacl[1].Sid = sid_user; dacl[1].SidLen = len_user;
    dacl[2].Type = 1; dacl[2].Flags = 0;
    dacl[2].Mask = KEY_SET_VALUE;
    dacl[2].Sid = sid_world; dacl[2].SidLen = len_world;
    sacl[0].Type = 2; sacl[0].Flags = SUCCESSFUL_ACCESS_ACE_FLAG;
    sacl[0].Mask = KEY_SET_VALUE;
    sacl[0].Sid = sid_world; sacl[0].SidLen = len_world;
    (void)want_dacl;
    st = query_sec(body, INFO_ALL, sizeof query_sd, &result,
                   KernelMode);
    check(label, st, 0);
    if (st != 0) return;
    check_true("  final control self-relative+dacl+sacl+protected",
               (q_hdr()->Control & SE_SELF_RELATIVE) &&
               (q_hdr()->Control & SE_DACL_PRESENT) &&
               (q_hdr()->Control & SE_SACL_PRESENT) &&
               (q_hdr()->Control & SE_DACL_PROTECTED));
    check_sid("  final owner exact", q_part(q_hdr()->Owner),
              sid_user, len_user);
    check_sid("  final group exact", q_part(q_hdr()->Group),
              sid_group, len_group);
    check_acl("  final dacl present", q_part(q_hdr()->Dacl),
              dacl, 3);
    check_acl("  final sacl present", q_part(q_hdr()->Sacl),
              sacl, 1);
}

int main(void) {
    NTSTATUS st;
    PVOID w = NULL, child = NULL, child2 = NULL, sib = NULL,
          del = NULL, tmp = NULL, watch_sec = NULL,
          watch_last = NULL;
    void *ev = CreateEventA(0, 1, 0, 0);
    ULONG result, v, mod_len, acl_len, sacl_len, full_len;
    int rc, verify = 0;
    char *cmd = GetCommandLineA(), *path = cmd, *mode;
    RT_ACE_SPEC aces[4];
    LARGE_INTEGER cookie;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    mode = path;
    while (*mode && *mode != ' ') mode++;
    if (*mode == ' ') { *mode = 0; mode++; }
    while (*mode == ' ') mode++;
    if (!*path || !*mode) {
        out_s("usage: cm-security-test <hivecopy> create|verify\n");
        return 2;
    }
    if (mode[0] == 'v') verify = 1;
    init_sids();
    rc = open_hive(path);
    if (rc) return rc;
    rt_cm_notify_init_thread(fake_thread);

    if (verify) {
        st = open_key(L"Select\\RtSecXYZ", &w);
        check("reopen Select\\RtSecXYZ after flush+exit", st, 0);
        if (st != 0) return 1;
        check_final_sd(w, "verify final SD query all");
        v = query_dword(w, L"RtVal", &st);
        check("verify RtVal query", st, 0);
        check_ulong("verify RtVal==4242", v, 4242);
        st = open_key(L"Select\\RtSecXYZ\\RtSecChild", &child);
        check("reopen RtSecChild", st, 0);
        if (child) rt_cm_close_key_body(child);
        st = open_key(L"Select\\RtSecSib2XYZ", &sib);
        check("reopen RtSecSib2XYZ (renamed)", st, 0);
        if (sib) rt_cm_close_key_body(sib);
        st = open_key(L"Select\\RtSecSibXYZ", &tmp);
        check("verify RtSecSibXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = open_key(L"Select\\RtSecXYZ\\RtSecChild2", &tmp);
        check("verify RtSecChild2 absent (deleted)", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        st = open_key(L"Select\\RtSecDelXYZ", &tmp);
        check("verify RtSecDelXYZ absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        rt_cm_close_key_body(w);
        check_true("registry lock balanced final (depth 0)",
                   rt_cm_registry_lock_depth() == 0);
        CloseHandle(g_file);
        out_s("checks="); out_dec(checks); out_s("\n");
        if (failures) { out_s("FAIL failures="); out_dec(failures);
                        out_s("\n"); return 1; }
        out_s("PASS cm security verify (cache rebuilt over "
              "flushed hive, final SD exact)\n");
        return 0;
    }

    GS_WRAP((CmpInitCallback(), STATUS_SUCCESS));
    st = create_key(L"Select\\RtSecXYZ", &w);
    check("create Select\\RtSecXYZ", st, 0);
    if (st != 0) return 1;
    st = create_key(L"Select\\RtSecXYZ\\RtSecChild", &child);
    check("create RtSecChild", st, 0);
    st = create_key(L"Select\\RtSecSibXYZ", &sib);
    check("create Select\\RtSecSibXYZ", st, 0);

    /* Inherited SD query. */
    st = query_sec(w, INFO_ALL, sizeof query_sd, &result,
                   KernelMode);
    check("query inherited SD all", st, 0);
    full_len = result;
    out_s("  inherited SD length="); out_dec(full_len);
    out_s(" control=0x"); out_hex(q_hdr()->Control, 4);
    out_s("\n");
    check_true("inherited owner present", q_hdr()->Owner != 0);
    check_true("inherited dacl present",
               (q_hdr()->Control & SE_DACL_PRESENT) &&
               q_hdr()->Dacl != 0);
    st = query_sec(w, INFO_ALL, 10, &result, KernelMode);
    check("query buffer 10 too small", st,
          STATUS_BUFFER_TOO_SMALL);
    check_ulong("  needed length exact", result, full_len);
    st = query_sec(w, OWNER_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query owner only", st, 0);
    check_true("  owner-only: no dacl bit/offset",
               !(q_hdr()->Control & SE_DACL_PRESENT) &&
               q_hdr()->Dacl == 0 && q_hdr()->Owner != 0);
    check_ulong("  owner-only length",
                result, 20 + sid_len_at(q_part(q_hdr()->Owner)));

    /* Exact negatives. */
    st = query_sec(w, 0, sizeof query_sd, &result, KernelMode);
    check("query info 0", st, STATUS_INVALID_PARAMETER);
    st = query_sec(w, 0x10, sizeof query_sd, &result, KernelMode);
    check("query info 0x10 illegal", st, STATUS_INVALID_PARAMETER);
    st = query_sec(w, PROTECTED_DACL_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query protected-dacl info illegal", st,
          STATUS_INVALID_PARAMETER);
    st = GS_WRAP(rt_cm_query_key_security(w, INFO_ALL, query_sd,
                                          NULL, KernelMode));
    check("query NULL length", st, STATUS_INVALID_PARAMETER);
    st = query_sec(NULL, INFO_ALL, sizeof query_sd, &result,
                   KernelMode);
    check("query NULL body", st, STATUS_INVALID_PARAMETER);
    {
        CM_KEY_BODY bad;
        memset(&bad, 0, sizeof bad);
        bad.Type = 0x1234;
        bad.KeyControlBlock =
            ((PCM_KEY_BODY)w)->KeyControlBlock;
        st = query_sec(&bad, INFO_ALL, sizeof query_sd, &result,
                       KernelMode);
        check("query wrong-type body", st,
              STATUS_OBJECT_TYPE_MISMATCH);
        mod_len = build_sd_abs(sd_buf, 1, sid_user, len_user,
                               NULL, 0, NULL, 0, NULL, 0);
        st = set_sec(&bad, OWNER_SECURITY_INFORMATION, sd_buf,
                     mod_len, KernelMode);
        check("set wrong-type body", st,
              STATUS_OBJECT_TYPE_MISMATCH);
    }
    st = query_sec(w, INFO_ALL, sizeof query_sd, &result,
                   UserMode);
    check("query UserMode denied (no token membrane)", st,
          STATUS_ACCESS_DENIED);
    st = set_sec(w, OWNER_SECURITY_INFORMATION, sd_buf, mod_len,
                 UserMode);
    check("set UserMode denied (no token membrane)", st,
          STATUS_ACCESS_DENIED);
    st = set_sec(w, 0, sd_buf, mod_len, KernelMode);
    check("set info 0", st, STATUS_INVALID_PARAMETER);
    st = set_sec(w, 0x10, sd_buf, mod_len, KernelMode);
    check("set info 0x10 illegal", st, STATUS_INVALID_PARAMETER);
    st = set_sec(w, OWNER_SECURITY_INFORMATION, NULL, 0,
                 KernelMode);
    check("set NULL modification", st, STATUS_INVALID_PARAMETER);
    sd_buf[0] = 2; /* bad revision */
    st = set_sec(w, OWNER_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set bad-revision SD", st,
          STATUS_INVALID_SECURITY_DESCR);
    sd_buf[0] = 1;
    st = set_sec(w, OWNER_SECURITY_INFORMATION, sd_buf, 10,
                 KernelMode);
    check("set truncated SD", st, STATUS_INVALID_SECURITY_DESCR);
    mod_len = build_sd_abs(sd_buf, 0, NULL, 0, NULL, 0,
                           NULL, 0, NULL, 0);
    st = set_sec(w, OWNER_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set owner NULL", st, STATUS_INVALID_SECURITY_DESCR);

    /* Set DACL with generic mapping + inheritance flags. */
    aces[0].Type = 1; aces[0].Flags = 0;
    aces[0].Mask = KEY_ALL_ACCESS;
    aces[0].Sid = sid_world; aces[0].SidLen = len_world;
    aces[1].Type = 0; aces[1].Flags = CONTAINER_INHERIT_ACE;
    aces[1].Mask = KEY_ALL_ACCESS;
    aces[1].Sid = sid_system; aces[1].SidLen = len_system;
    aces[2].Type = 0; aces[2].Flags = 0;
    aces[2].Mask = GENERIC_READ | GENERIC_WRITE;
    aces[2].Sid = sid_admins; aces[2].SidLen = len_admins;
    aces[3].Type = 0;
    aces[3].Flags = CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE;
    aces[3].Mask = KEY_READ | KEY_SET_VALUE;
    aces[3].Sid = sid_user; aces[3].SidLen = len_user;
    acl_len = build_acl(acl_buf, aces, 4);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(w, DACL_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set DACL 4 aces", st, 0);
    aces[2].Mask = KEY_READ | KEY_WRITE; /* generic mapped */
    st = query_sec(w, DACL_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query DACL after set", st, 0);
    check_acl("  dacl present", q_part(q_hdr()->Dacl), aces, 4);

    /* SECURITY notify delivery on set; LAST_SET silent. */
    st = open_key(L"Select\\RtSecXYZ", &watch_sec);
    check("open security watcher", st, 0);
    st = open_key(L"Select\\RtSecXYZ", &watch_last);
    check("open last-set watcher", st, 0);
    st = arm(watch_sec, REG_NOTIFY_CHANGE_SECURITY, FALSE, ev);
    check("arm SECURITY watcher", st, STATUS_PENDING);
    {
        void *ev2 = CreateEventA(0, 1, 0, 0);
        st = arm(watch_last, REG_NOTIFY_CHANGE_LAST_SET, FALSE,
                 ev2);
        check("arm LAST_SET watcher", st, STATUS_PENDING);
        aces[0].Type = 0; aces[0].Flags = CONTAINER_INHERIT_ACE;
        aces[0].Mask = KEY_ALL_ACCESS;
        aces[0].Sid = sid_system; aces[0].SidLen = len_system;
        aces[1].Type = 0; aces[1].Flags = 0;
        aces[1].Mask = KEY_READ;
        aces[1].Sid = sid_user; aces[1].SidLen = len_user;
        acl_len = build_acl(acl_buf, aces, 2);
        mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                               acl_buf, acl_len, NULL, 0);
        st = set_sec(w, DACL_SECURITY_INFORMATION, sd_buf,
                     mod_len, KernelMode);
        check("set DACL 2 aces (notify)", st, 0);
        check_true("SECURITY watcher signalled on set",
                   signalled(ev));
        check_true("LAST_SET watcher silent on security set",
                   !signalled(ev2));
        st = GS_WRAP(rt_cm_close_key_body_notify(watch_last));
        check("close last-set watcher", st, 0);
        watch_last = NULL;
        CloseHandle(ev2);
    }
    st = arm(watch_sec, REG_NOTIFY_CHANGE_SECURITY, FALSE, ev);
    check("re-arm SECURITY watcher", st, STATUS_PENDING);

    /* Owner + group set; notify fires again. */
    mod_len = build_sd_abs(sd_buf, 3, sid_user, len_user,
                           sid_group, len_group, NULL, 0,
                           NULL, 0);
    st = set_sec(w, OWNER_SECURITY_INFORMATION |
                    GROUP_SECURITY_INFORMATION,
                 sd_buf, mod_len, KernelMode);
    check("set owner+group", st, 0);
    check_true("SECURITY watcher signalled on owner set",
               signalled(ev));
    st = GS_WRAP(rt_cm_close_key_body_notify(watch_sec));
    check("close security watcher", st, 0);
    watch_sec = NULL;
    st = query_sec(w, OWNER_SECURITY_INFORMATION |
                      GROUP_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query owner+group", st, 0);
    check_sid("  owner exact", q_part(q_hdr()->Owner),
              sid_user, len_user);
    check_sid("  group exact", q_part(q_hdr()->Group),
              sid_group, len_group);

    /* Protected DACL, then unprotect-only set. */
    aces[0].Type = 0; aces[0].Flags = CONTAINER_INHERIT_ACE;
    aces[0].Mask = KEY_ALL_ACCESS;
    aces[0].Sid = sid_system; aces[0].SidLen = len_system;
    acl_len = build_acl(acl_buf, aces, 1);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(w, DACL_SECURITY_INFORMATION |
                    PROTECTED_DACL_SECURITY_INFORMATION,
                 sd_buf, mod_len, KernelMode);
    check("set DACL protected", st, 0);
    st = query_sec(w, DACL_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query protected DACL", st, 0);
    check_true("  SE_DACL_PROTECTED set",
               (q_hdr()->Control & SE_DACL_PROTECTED) != 0);
    st = set_sec(w, UNPROTECTED_DACL_SECURITY_INFORMATION,
                 sd_buf, mod_len, KernelMode);
    check("set unprotected-dacl only", st, 0);
    st = query_sec(w, DACL_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query unprotected DACL", st, 0);
    check_true("  SE_DACL_PROTECTED cleared, dacl kept",
               !(q_hdr()->Control & SE_DACL_PROTECTED) &&
               q_hdr()->Dacl != 0);

    /* SACL set/query exact. */
    aces[0].Type = 2; aces[0].Flags = SUCCESSFUL_ACCESS_ACE_FLAG;
    aces[0].Mask = KEY_SET_VALUE;
    aces[0].Sid = sid_world; aces[0].SidLen = len_world;
    sacl_len = build_acl(sacl_buf, aces, 1);
    mod_len = build_sd_abs(sd_buf, 8, NULL, 0, NULL, 0,
                           NULL, 0, sacl_buf, sacl_len);
    st = set_sec(w, SACL_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set SACL audit ace", st, 0);
    st = query_sec(w, SACL_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query SACL", st, 0);
    check_true("  SE_SACL_PRESENT set",
               (q_hdr()->Control & SE_SACL_PRESENT) != 0);
    check_acl("  sacl present", q_part(q_hdr()->Sacl), aces, 1);

    /* NULL DACL set/query, then final DACL. */
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           NULL, 0, NULL, 0);
    st = set_sec(w, DACL_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set NULL DACL", st, 0);
    st = query_sec(w, DACL_SECURITY_INFORMATION,
                   sizeof query_sd, &result, KernelMode);
    check("query NULL DACL", st, 0);
    check_true("  dacl present bit, offset 0",
               (q_hdr()->Control & SE_DACL_PRESENT) &&
               q_hdr()->Dacl == 0);

    /* Final SD: protected DACL 3 aces (SACL/owner/group
     * already final). */
    aces[0].Type = 0; aces[0].Flags = CONTAINER_INHERIT_ACE;
    aces[0].Mask = KEY_ALL_ACCESS;
    aces[0].Sid = sid_system; aces[0].SidLen = len_system;
    aces[1].Type = 0;
    aces[1].Flags = CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE;
    aces[1].Mask = KEY_READ | KEY_SET_VALUE;
    aces[1].Sid = sid_user; aces[1].SidLen = len_user;
    aces[2].Type = 1; aces[2].Flags = 0;
    aces[2].Mask = KEY_SET_VALUE;
    aces[2].Sid = sid_world; aces[2].SidLen = len_world;
    acl_len = build_acl(acl_buf, aces, 3);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(w, DACL_SECURITY_INFORMATION |
                    PROTECTED_DACL_SECURITY_INFORMATION,
                 sd_buf, mod_len, KernelMode);
    check("set final DACL protected", st, 0);
    check_final_sd(w, "query final SD all");

    /* Same-size set (cache-index path): flip deny mask and
     * back, descriptor length unchanged. */
    aces[2].Mask = KEY_SET_VALUE | KEY_CREATE_SUB_KEY;
    acl_len = build_acl(acl_buf, aces, 3);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(w, DACL_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set same-size DACL (mask flip)", st, 0);
    aces[2].Mask = KEY_SET_VALUE;
    acl_len = build_acl(acl_buf, aces, 3);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(w, DACL_SECURITY_INFORMATION, sd_buf, mod_len,
                 KernelMode);
    check("set same-size DACL (mask back)", st, 0);
    check_final_sd(w, "query final SD after same-size sets");

    /* Shared descriptor: child2 inherits final SD (matching
     * cell, refcount++), then diverges (refcount>1 path),
     * parent unchanged, child2 deleted. */
    st = create_key(L"Select\\RtSecXYZ\\RtSecChild2", &child2);
    check("create RtSecChild2 (inherits final SD)", st, 0);
    check_final_sd(child2, "query child2 inherited SD");
    aces[0].Type = 0; aces[0].Flags = 0;
    aces[0].Mask = KEY_READ;
    aces[0].Sid = sid_world; aces[0].SidLen = len_world;
    acl_len = build_acl(acl_buf, aces, 1);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(child2, DACL_SECURITY_INFORMATION, sd_buf,
                 mod_len, KernelMode);
    check("set child2 DACL (shared-cell diverge)", st, 0);
    check_final_sd(w, "query parent SD unchanged after diverge");
    st = GS_WRAP(rt_cm_delete_key(child2, KernelMode));
    check("delete RtSecChild2", st, 0);
    rt_cm_close_key_body(child2); child2 = NULL;

    /* No registry callback class for security in WRK. */
    st = GS_WRAP(CmRegisterCallback(rec_cb, NULL, &cookie));
    check("register callback", st, 0);
    cb_count = 0;
    acl_len = build_acl(acl_buf, aces, 1);
    mod_len = build_sd_abs(sd_buf, 4, NULL, 0, NULL, 0,
                           acl_buf, acl_len, NULL, 0);
    st = set_sec(sib, DACL_SECURITY_INFORMATION, sd_buf,
                 mod_len, KernelMode);
    check("set sibling DACL under callback", st, 0);
    st = query_sec(sib, INFO_ALL, sizeof query_sd, &result,
                   KernelMode);
    check("query sibling SD under callback", st, 0);
    check_ulong("callback count (no security class in WRK)",
                cb_count, 0);
    st = GS_WRAP(rt_cm_unregister_callback(cookie));
    check("unregister callback", st, 0);

    /* Rename under real CmpCheckKeyAccess/CmpDoAccessCheck. */
    st = rename_key(sib, L"RtSecSib2XYZ", KernelMode);
    check("rename RtSecSibXYZ -> RtSecSib2XYZ", st, 0);

    /* Deleted key negatives. */
    st = create_key(L"Select\\RtSecDelXYZ", &del);
    check("create RtSecDelXYZ", st, 0);
    st = GS_WRAP(rt_cm_delete_key(del, KernelMode));
    check("delete RtSecDelXYZ", st, 0);
    st = query_sec(del, INFO_ALL, sizeof query_sd, &result,
                   KernelMode);
    check("query deleted key", st, STATUS_KEY_DELETED);
    mod_len = build_sd_abs(sd_buf, 1, sid_user, len_user,
                           NULL, 0, NULL, 0, NULL, 0);
    st = set_sec(del, OWNER_SECURITY_INFORMATION, sd_buf,
                 mod_len, KernelMode);
    check("set deleted key", st, STATUS_KEY_DELETED);
    rt_cm_close_key_body(del); del = NULL;

    /* Real CmpHiveRootSecurityDescriptor via Rtl helpers. */
    {
        PVOID root_sd;
        PISECURITY_DESCRIPTOR isd;
        RT_ACE_SPEC want[4];
        static const ULONG s_restr[] = {12};
        UCHAR sid_restr[64];
        ULONG len_restr = make_sid(sid_restr, 5, s_restr, 1);
        root_sd = CmpHiveRootSecurityDescriptor();
        check_true("CmpHiveRootSecurityDescriptor non-null",
                   root_sd != NULL);
        isd = (PISECURITY_DESCRIPTOR)root_sd;
        check_true("  root SD dacl present",
                   (isd->Control & SE_DACL_PRESENT) &&
                   isd->Dacl != NULL);
        want[0].Type = 0; want[0].Flags = CONTAINER_INHERIT_ACE;
        want[0].Mask = KEY_ALL_ACCESS;
        want[0].Sid = sid_system; want[0].SidLen = len_system;
        want[1].Type = 0; want[1].Flags = CONTAINER_INHERIT_ACE;
        want[1].Mask = KEY_ALL_ACCESS;
        want[1].Sid = sid_admins; want[1].SidLen = len_admins;
        want[2].Type = 0; want[2].Flags = CONTAINER_INHERIT_ACE;
        want[2].Mask = KEY_READ;
        want[2].Sid = sid_world; want[2].SidLen = len_world;
        want[3].Type = 0; want[3].Flags = CONTAINER_INHERIT_ACE;
        want[3].Mask = KEY_READ;
        want[3].Sid = sid_restr; want[3].SidLen = len_restr;
        check_acl("  root SD dacl present",
                  (const UCHAR *)isd->Dacl, want, 4);
        ExFreePoolWithTag(root_sd, 0);
    }

    /* Rtl helper exact negatives. */
    {
        UCHAR acl_small[32], sd_small[64], sid_buf[64];
        SID_IDENTIFIER_AUTHORITY nt_auth = SECURITY_NT_AUTHORITY;
        PVOID ace = NULL;
        PFN3 create_acl = (PFN3)__imp_RtlCreateAcl;
        PFN_ADDACE add_ace =
            (PFN_ADDACE)__imp_RtlAddAccessAllowedAce;
        PFN_GETACE get_ace = (PFN_GETACE)__imp_RtlGetAce;
        PFN2 create_sd = (PFN2)__imp_RtlCreateSecurityDescriptor;
        PFN_SETDACL set_dacl =
            (PFN_SETDACL)__imp_RtlSetDaclSecurityDescriptor;
        PFN_INITSID init_sid = (PFN_INITSID)__imp_RtlInitializeSid;
        PFN_ULONG1 req_sid =
            (PFN_ULONG1)__imp_RtlLengthRequiredSid;
        PFN_SUBAUTH sub_auth = (PFN_SUBAUTH)__imp_RtlSubAuthoritySid;
        PFN_LENSD len_sd = (PFN_LENSD)__imp_RtlLengthSecurityDescriptor;
        st = create_acl(acl_small, sizeof acl_small, 99);
        check("RtlCreateAcl revision 99", st,
              STATUS_UNKNOWN_REVISION);
        st = create_acl(acl_small, 4, ACL_REVISION);
        check("RtlCreateAcl size 4", st, STATUS_BUFFER_TOO_SMALL);
        st = create_acl(acl_small, sizeof acl_small, ACL_REVISION);
        check("RtlCreateAcl ok", st, 0);
        st = add_ace(acl_small, ACL_REVISION, KEY_ALL_ACCESS,
                     sid_system);
        check("RtlAddAccessAllowedAce system", st, 0);
        st = add_ace(acl_small, ACL_REVISION, KEY_ALL_ACCESS,
                     sid_user);
        check("RtlAddAccessAllowedAce overflow", st,
              STATUS_ALLOTTED_SPACE_EXCEEDED);
        st = get_ace(acl_small, 0, &ace);
        check("RtlGetAce 0", st, 0);
        check_true("  ace mask exact",
                   ace && *(ULONG *)((UCHAR *)ace + 4) ==
                   KEY_ALL_ACCESS);
        st = get_ace(acl_small, 1, &ace);
        check("RtlGetAce 1 out of range", st,
              STATUS_INVALID_PARAMETER);
        st = create_sd(sd_small, 99);
        check("RtlCreateSecurityDescriptor revision 99", st,
              STATUS_UNKNOWN_REVISION);
        st = create_sd(sd_small, SECURITY_DESCRIPTOR_REVISION);
        check("RtlCreateSecurityDescriptor ok", st, 0);
        st = set_dacl(sd_small, TRUE, (PACL)acl_small, FALSE);
        check("RtlSetDaclSecurityDescriptor ok", st, 0);
        check_ulong("RtlLengthSecurityDescriptor abs dacl-only",
                    len_sd(sd_small), 20 + sizeof acl_small);
        ((PISECURITY_DESCRIPTOR)sd_small)->Control |=
            SE_SELF_RELATIVE;
        st = set_dacl(sd_small, TRUE, (PACL)acl_small, FALSE);
        check("RtlSetDacl on self-relative", st,
              STATUS_INVALID_SECURITY_DESCR);
        st = init_sid(sid_buf, &nt_auth, 16);
        check("RtlInitializeSid count 16", st,
              STATUS_INVALID_PARAMETER);
        st = init_sid(sid_buf, &nt_auth, 2);
        check("RtlInitializeSid count 2", st, 0);
        *sub_auth(sid_buf, 0) = 32;
        *sub_auth(sid_buf, 1) = 544;
        check_sid("  built admins SID exact", sid_buf,
                  sid_admins, len_admins);
        check_ulong("RtlLengthRequiredSid(2)", req_sid(2), 16);
    }

    /* Value + flush for persistence. */
    v = 4242;
    st = set_value(w, L"RtVal", 4, &v, 4, KernelMode);
    check("set RtVal=4242", st, 0);
    st = GS_WRAP(rt_cm_flush_key(w, KernelMode));
    check("flush RtSecXYZ", st, 0);
    out_s("  lazy flush calls="); out_dec(rt_lazy_flush_calls);
    out_s(" write calls="); out_dec(g_write_calls);
    out_s(" write bytes="); out_dec(g_write_bytes); out_s("\n");
    check_true("flush wrote to hive copy", g_write_calls > 0);
    if (child) rt_cm_close_key_body(child);
    if (sib) rt_cm_close_key_body(sib);
    rt_cm_close_key_body(w);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);
    CloseHandle(g_file);
    out_s("checks="); out_dec(checks); out_s("\n");
    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm security create (real cmse/cmsecache, "
          "SD set/query exact, flushed)\n");
    return 0;
}
