/* Own glue: WRK cm create/set-value closure proof. Links real
 * cmparse.o + cmparse2.o (CmpDoCreate/CmpDoCreateChild) +
 * cmindex.o + cmvalue.o + cmname.o on hive*.o, own KCB/Ob/Se
 * shims (cm-parse-key-shims.c with RT_CM_CREATE_REAL +
 * cm-create-shims.c). Creates a subkey through CmpParseKey
 * itself, sets values via rt_cm_set_value (own glue over real
 * cmvalue primitives; CmSetValueKey/cmapi.o not linked), closes
 * every body so the KCB is destroyed, then reopens through
 * CmpParseKey and queries the values back from the hive cells.
 * Negatives exact: create under missing parent 0xc0000034,
 * duplicate create = opened-existing disposition 2, UserMode
 * create/set 0xc0000022, stable child under volatile key
 * 0xc0000181, oversize value name/data 0xc000000d (membrane
 * limits, labelled in cm-create-shims.c). In-memory only: the
 * hive file is never written (write callback refuses).
 * Donor local/read-only, never committed. Membrane only:
 * container Wine proof is not PC proof, not NK guest proof,
 * driver not ready, not fully built. */
#include "cmp.h"

void *VirtualAlloc(void*, unsigned long long, unsigned long, unsigned long);
int VirtualFree(void*, unsigned long long, unsigned long);
void *CreateFileA(const char*, unsigned long, unsigned long, void*,
                  unsigned long, unsigned long, void*);
int ReadFile(void*, void*, unsigned long, unsigned long*, void*);
unsigned long SetFilePointer(void*, long, long*, unsigned long);
void *GetStdHandle(unsigned long);
int WriteFile(void*, const void*, unsigned long, unsigned long*, void*);
void ExitProcess(unsigned long);
char *GetCommandLineA(void);
void rt_cm_parse_init(void);
void rt_cm_init_cmhive(void*);
long rt_cm_registry_lock_depth(void);
void rt_cm_close_key_body(void*);
unsigned long rt_cm_notify_count(void);
unsigned long rt_cm_free_key_by_cell_count(void);
NTSTATUS rt_cm_set_value(void*, PUNICODE_STRING, ULONG, void*, ULONG,
                         KPROCESSOR_MODE);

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
static BOOLEAN my_setsize(PHHIVE h, ULONG type, ULONG size, ULONG old) {
    (void)h; (void)type; (void)size; (void)old; return TRUE;
}
static BOOLEAN my_write(PHHIVE h, ULONG type, PCMP_OFFSET_ARRAY a,
                        ULONG n, PULONG off) {
    (void)h; (void)type; (void)a; (void)n; (void)off; return FALSE;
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
    (void)h; (void)type; (void)off; (void)len; return TRUE;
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
static int failures;
static void check(const char *what, NTSTATUS got, NTSTATUS want) {
    out_s(what); out_s(" status=0x"); out_hex((ULONG)got, 8);
    out_s(" want=0x"); out_hex((ULONG)want, 8);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}
static void check_true(const char *what, int cond) {
    out_s(what); out_s(cond ? " ok\n" : " MISMATCH\n");
    if (!cond) failures++;
}

/* Real cmparse2.o inlines KeEnterCriticalRegion, which reads
 * the KTHREAD pointer at gs:0x188 and decrements
 * KernelApcDisable at +0x1b6. Under Wine gs is the TEB and
 * that slot is not a KTHREAD. Install a zeroed fake KTHREAD
 * there for the duration of each CmpParseKey call and restore
 * the original qword after (single-threaded membrane; the
 * slot sits in the unused GDI batch area, no GDI here). */
static unsigned char fake_thread[1024];
static unsigned long long gs188_read(void) {
    unsigned long long v;
    __asm__ volatile("movq %%gs:0x188, %0" : "=r"(v));
    return v;
}
static void gs188_write(unsigned long long v) {
    __asm__ volatile("movq %0, %%gs:0x188" :: "r"(v) : "memory");
}
static NTSTATUS parse_key_inner(const WCHAR *path, KPROCESSOR_MODE mode,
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
    return CmpParseKey(&root_body, CmpKeyObjectType, &access, mode, 0,
                       &complete, &remaining, ctx, NULL, object);
}
static NTSTATUS parse_key(const WCHAR *path, KPROCESSOR_MODE mode,
                          PCM_PARSE_CONTEXT ctx, PVOID *object) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = parse_key_inner(path, mode, ctx, object);
    gs188_write(saved);
    return st;
}
static void make_ctx(CM_PARSE_CONTEXT *ctx, ULONG options) {
    memset(ctx, 0, sizeof *ctx);
    ctx->CreateOperation = TRUE;
    ctx->CreateOptions = options;
}
static NTSTATUS set_value(PVOID body, const WCHAR *name, ULONG type,
                          void *data, ULONG size, KPROCESSOR_MODE mode) {
    UNICODE_STRING us; int n = 0;
    while (name[n]) n++;
    us.Buffer = (WCHAR *)name;
    us.Length = us.MaximumLength = (USHORT)(n * 2);
    {
        unsigned long long saved = gs188_read();
        NTSTATUS st;
        gs188_write((unsigned long long)fake_thread);
        st = rt_cm_set_value(body, &us, type, data, size, mode);
        gs188_write(saved);
        return st;
    }
}
static NTSTATUS query_value(PCM_KEY_BODY body, const char *name,
                            PCM_KEY_VALUE *out_val) {
    WCHAR wbuf[128]; int n = 0;
    UNICODE_STRING us;
    HCELL_INDEX cell;
    PCM_KEY_NODE node;
    while (name[n] && n < 127) { wbuf[n] = (WCHAR)(unsigned char)name[n]; n++; }
    us.Buffer = wbuf; us.Length = (USHORT)(n * 2);
    us.MaximumLength = (USHORT)(n * 2);
    node = (PCM_KEY_NODE)HvGetCell(body->KeyControlBlock->KeyHive,
                                   body->KeyControlBlock->KeyCell);
    if (!node) return (NTSTATUS)0xC000014CL;
    cell = CmpFindValueByName(body->KeyControlBlock->KeyHive, node, &us);
    HvReleaseCell(body->KeyControlBlock->KeyHive,
                  body->KeyControlBlock->KeyCell);
    if (cell == (HCELL_INDEX)-1) return STATUS_OBJECT_NAME_NOT_FOUND;
    *out_val = (PCM_KEY_VALUE)HvGetCell(body->KeyControlBlock->KeyHive, cell);
    return 0;
}
static int value_data_eq(PCM_KEY_VALUE val, ULONG want_type,
                         const void *want, ULONG want_size) {
    ULONG realsize = 0; PVOID buf = NULL; BOOLEAN alloc = 0;
    HCELL_INDEX rel = (HCELL_INDEX)-1;
    BOOLEAN ok = CmpGetValueData(&cmhive.Hive, val, &realsize,
                                 &buf, &alloc, &rel);
    out_s("  type="); out_dec(val->Type);
    out_s(" realsize="); out_dec(realsize); out_s("\n");
    return ok && val->Type == want_type && realsize == want_size &&
           buf && memcmp(buf, want, want_size) == 0;
}

static unsigned char big_data[5000];
static unsigned char big_expect[5000];

int main(void) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root_node, select_node;
    PCM_KEY_CONTROL_BLOCK root_kcb;
    PVOID created = NULL, dup = NULL, vol = NULL, objx = NULL;
    PCM_KEY_VALUE val;
    CM_PARSE_CONTEXT ctx;
    HCELL_INDEX created_cell = HCELL_NIL, found_cell;
    ULONG dword_val = 0x52545359, dword_val2 = 0x12345678;
    WCHAR sz_val[] = L"RustyTreeUEV";
    int i;
    char *cmd = GetCommandLineA(), *path = cmd;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    if (!*path) { out_s("usage: cm-create-value-test <hive>\n"); return 2; }
    g_file = CreateFileA(path, 0x80000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&cmhive, 0, sizeof cmhive);
    rt_cm_init_cmhive(&cmhive);
    name.Buffer = wname; name.Length = 12; name.MaximumLength = 14;
    st = HvInitializeHive(&cmhive.Hive, HINIT_FILE, HIVE_VOLATILE, 0, NULL,
                          my_alloc, my_free, my_setsize, my_write,
                          my_read, my_flush, 1, &name);
    check("HvInitializeHive", st, 0);
    if (st != 0) return 1;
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
    out_s("  root cell=0x"); out_hex((ULONG)root_kcb->KeyCell, 8);
    out_s(" cachedsec="); out_dec(root_kcb->CachedSecurity ? 1 : 0);
    out_s(" desclen=");
    out_dec(root_kcb->CachedSecurity ?
            root_kcb->CachedSecurity->DescriptorLength : 0);
    out_s("\n");

    out_s("  flat="); out_dec(cmhive.Hive.Flat);
    out_s(" flags=0x"); out_hex(cmhive.Hive.HiveFlags,8);
    out_s(" version="); out_dec(cmhive.Hive.Version);
    out_s(" stablelen="); out_dec(cmhive.Hive.Storage[Stable].Length);
    out_s(" volatilelen="); out_dec(cmhive.Hive.Storage[Volatile].Length);
    out_s("\n  probe HvAllocateCell 64 stable...\n");
    {
        unsigned long long saved = gs188_read();
        HCELL_INDEX probe;
        gs188_write((unsigned long long)fake_thread);
        probe = HvAllocateCell(&cmhive.Hive, 64, Stable, HCELL_NIL);
        gs188_write(saved);
        out_s("  probe cell=0x"); out_hex((ULONG)probe,8); out_s("\n");
        if (probe != HCELL_NIL) {
            saved = gs188_read();
            gs188_write((unsigned long long)fake_thread);
            HvFreeCell(&cmhive.Hive, probe);
            gs188_write(saved);
        }
    }
    {
        unsigned long long saved = gs188_read();
        HCELL_INDEX probe;
        gs188_write((unsigned long long)fake_thread);
        probe = HvAllocateCell(&cmhive.Hive, 64, Volatile, HCELL_NIL);
        gs188_write(saved);
        out_s("  probe volatile cell=0x"); out_hex((ULONG)probe,8);
        out_s(" volatilelen="); out_dec(cmhive.Hive.Storage[Volatile].Length);
        out_s("\n");
        check_true("probe volatile alloc+getcell",
                   probe != HCELL_NIL &&
                   HvGetCell(&cmhive.Hive, probe) != NULL);
        if (probe != HCELL_NIL) {
            saved = gs188_read();
            gs188_write((unsigned long long)fake_thread);
            HvFreeCell(&cmhive.Hive, probe);
            gs188_write(saved);
        }
    }
    /* 1: create Select\RtCreatedXYZ through CmpParseKey */
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtCreatedXYZ", KernelMode, &ctx, &created);
    check("CmpParseKey create Select\\RtCreatedXYZ", st, 0);
    out_s("  disposition="); out_dec(ctx.Disposition); out_s("\n");
    check_true("disposition REG_CREATED_NEW_KEY(1)",
               ctx.Disposition == REG_CREATED_NEW_KEY);
    if (st != 0) return 1;
    created_cell = ((PCM_KEY_BODY)created)->KeyControlBlock->KeyCell;
    out_s("  created cell=0x"); out_hex((ULONG)created_cell, 8);
    out_s(" levels=");
    out_dec(((PCM_KEY_BODY)created)->KeyControlBlock->TotalLevels);
    out_s(" notify="); out_dec(rt_cm_notify_count()); out_s("\n");
    {
        PCM_KEY_NODE node = (PCM_KEY_NODE)HvGetCell(&cmhive.Hive,
                                                    created_cell);
        check_true("created node in hive, security cell assigned",
                   node && node->Signature == CM_KEY_NODE_SIGNATURE &&
                   node->Security != HCELL_NIL &&
                   node->ValueList.Count == 0);
        if (node) HvReleaseCell(&cmhive.Hive, created_cell);
    }
    /* in-hive index proof, independent of KCB cache */
    {
        PVOID sel = NULL;
        UNICODE_STRING child;
        WCHAR child_name[] = L"RtCreatedXYZ";
        st = parse_key(L"Select", KernelMode, NULL, &sel);
        check("CmpParseKey open Select (parent)", st, 0);
        select_node = (PCM_KEY_NODE)HvGetCell(
            &cmhive.Hive,
            ((PCM_KEY_BODY)sel)->KeyControlBlock->KeyCell);
        child.Buffer = child_name;
        child.Length = child.MaximumLength = 24;
        found_cell = CmpFindSubKeyByName(&cmhive.Hive, select_node, &child);
        out_s("  CmpFindSubKeyByName cell=0x");
        out_hex((ULONG)found_cell, 8); out_s("\n");
        check_true("parent index contains created cell",
                   found_cell == created_cell);
        rt_cm_close_key_body(sel);
    }

    /* 2: set values: inline DWORD, external SZ, big binary */
    st = set_value(created, L"RtDword", 4, &dword_val, 4, KernelMode);
    check("set RtDword REG_DWORD inline", st, 0);
    st = set_value(created, L"RtString", 1, sz_val, sizeof sz_val,
                   KernelMode);
    check("set RtString REG_SZ external", st, 0);
    for (i = 0; i < 5000; i++)
        big_data[i] = big_expect[i] = (unsigned char)(i * 31 + 7);
    st = set_value(created, L"RtBig", 3, big_data, 5000, KernelMode);
    check("set RtBig REG_BINARY 5000 (big-data path)", st, 0);
    /* replace existing inline DWORD, then read in place */
    st = set_value(created, L"RtDword", 4, &dword_val2, 4, KernelMode);
    check("replace RtDword existing", st, 0);
    st = query_value((PCM_KEY_BODY)created, "RtDword", &val);
    check("query RtDword before close", st, 0);
    if (st == 0)
        check_true("RtDword == 0x12345678",
                   value_data_eq(val, 4, &dword_val2, 4));

    /* 3: duplicate create = opened existing, same KCB */
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtCreatedXYZ", KernelMode, &ctx, &dup);
    check("duplicate create Select\\RtCreatedXYZ", st, 0);
    out_s("  disposition="); out_dec(ctx.Disposition); out_s("\n");
    check_true("disposition REG_OPENED_EXISTING_KEY(2), same KCB",
               ctx.Disposition == REG_OPENED_EXISTING_KEY && dup &&
               ((PCM_KEY_BODY)dup)->KeyControlBlock ==
               ((PCM_KEY_BODY)created)->KeyControlBlock);
    make_ctx(&ctx, 0);
    st = parse_key(L"Select", KernelMode, &ctx, &objx);
    check("create existing Select", st, 0);
    check_true("existing Select disposition opened(2)",
               ctx.Disposition == REG_OPENED_EXISTING_KEY);
    if (objx) rt_cm_close_key_body(objx); objx = NULL;

    /* 4: negatives, exact statuses, no fake success */
    make_ctx(&ctx, 0);
    st = parse_key(L"NoSuchParentXYZ\\ChildXYZ", KernelMode, &ctx, &objx);
    check("create under missing parent", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    check_true("missing-parent object NULL", objx == NULL);
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtUserModeXYZ", UserMode, &ctx, &objx);
    check("create UserMode (no SD grant)", st, STATUS_ACCESS_DENIED);
    check_true("UserMode create object NULL", objx == NULL);
    st = set_value(created, L"RtUserModeVal", 4, &dword_val, 4, UserMode);
    check("set value UserMode", st, STATUS_ACCESS_DENIED);
    {
        static WCHAR long_name[600];
        UNICODE_STRING us;
        for (i = 0; i < 599; i++) long_name[i] = L'A';
        long_name[599] = 0;
        us.Buffer = long_name;
        us.Length = us.MaximumLength = 599 * 2;
        {
            unsigned long long saved = gs188_read();
            gs188_write((unsigned long long)fake_thread);
            st = rt_cm_set_value(created, &us, 4, &dword_val, 4, KernelMode);
            gs188_write(saved);
        }
        check("set oversize value name 1198B (membrane limit)", st,
              STATUS_INVALID_PARAMETER);
        st = set_value(created, L"RtTooBig", 3, big_data,
                       1024 * 1024 + 1, KernelMode);
        check("set oversize value data 1MiB+1 (membrane limit)", st,
              STATUS_INVALID_PARAMETER);
    }
    /* volatile child, then stable child under it must fail exact */
    make_ctx(&ctx, REG_OPTION_VOLATILE);
    st = parse_key(L"Select\\RtVolatileXYZ", KernelMode, &ctx, &vol);
    check("create volatile Select\\RtVolatileXYZ", st, 0);
    check_true("volatile disposition created(1)",
               ctx.Disposition == REG_CREATED_NEW_KEY);
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtVolatileXYZ\\StableChild", KernelMode,
                   &ctx, &objx);
    check("stable child under volatile", st,
          STATUS_CHILD_MUST_BE_VOLATILE);
    check_true("stable-under-volatile object NULL", objx == NULL);
    check_true("registry lock balanced (depth 0)",
               rt_cm_registry_lock_depth() == 0);

    /* 5: close every created/volatile body (KCB destroyed), then
     * reopen from the hive through CmpParseKey and query back */
    if (dup) rt_cm_close_key_body(dup); dup = NULL;
    if (created) rt_cm_close_key_body(created); created = NULL;
    if (vol) rt_cm_close_key_body(vol); vol = NULL;
    st = parse_key(L"Select\\RtCreatedXYZ", KernelMode, NULL, &objx);
    check("reopen Select\\RtCreatedXYZ after close", st, 0);
    if (st == 0) {
        PCM_KEY_BODY body = (PCM_KEY_BODY)objx;
        out_s("  reopened cell=0x");
        out_hex((ULONG)body->KeyControlBlock->KeyCell, 8);
        out_s(" values=");
        {
            PCM_KEY_NODE node = (PCM_KEY_NODE)HvGetCell(
                &cmhive.Hive, body->KeyControlBlock->KeyCell);
            out_dec(node ? node->ValueList.Count : 999);
            if (node) HvReleaseCell(&cmhive.Hive,
                                    body->KeyControlBlock->KeyCell);
        }
        out_s("\n");
        check_true("reopened same cell as created",
                   body->KeyControlBlock->KeyCell == created_cell);
        st = query_value(body, "RtDword", &val);
        check("query RtDword after reopen", st, 0);
        if (st == 0)
            check_true("RtDword read back 0x12345678",
                       value_data_eq(val, 4, &dword_val2, 4));
        st = query_value(body, "RtString", &val);
        check("query RtString after reopen", st, 0);
        if (st == 0)
            check_true("RtString read back RustyTreeUEV",
                       value_data_eq(val, 1, sz_val, sizeof sz_val));
        st = query_value(body, "RtBig", &val);
        check("query RtBig after reopen", st, 0);
        if (st == 0)
            check_true("RtBig read back 5000 bytes exact",
                       value_data_eq(val, 3, big_expect, 5000));
        st = query_value(body, "RtUserModeVal", &val);
        check("query denied value absent", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
        rt_cm_close_key_body(objx); objx = NULL;
    }
    out_s("  notify="); out_dec(rt_cm_notify_count());
    out_s(" freeKeyByCell="); out_dec(rt_cm_free_key_by_cell_count());
    out_s(" root refcount="); out_dec(root_kcb->RefCount); out_s("\n");
    check_true("root refcount back to 1", root_kcb->RefCount == 1);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);

    if (failures) { out_s("FAIL failures="); out_dec(failures); out_s("\n"); return 1; }
    out_s("PASS cm create/set-value (CmpDoCreate real, values read back after reopen)\n");
    return 0;
}
