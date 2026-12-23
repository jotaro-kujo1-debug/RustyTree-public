/* Own glue: full CmpParseKey closure proof. Links real WRK
 * cmparse.o (CmpParseKey/CmpDoOpen/CmpCacheLookup) + cmindex.o +
 * cmvalue.o + cmname.o on hive*.o, with own KCB-cache/Ob/Se
 * shims (cm-parse-key-shims.c). Parses/opens through CmpParseKey
 * itself (not own path splitting), queries values through the
 * returned key body, and checks fail-closed paths: missing key
 * and missing value 0xc0000034, wrong object type 0xc0000024,
 * UserMode access 0xc0000022, create 0xc0000002 (not implemented
 * in this read-only membrane, never fake success).
 * Donor local/read-only, never committed. Membrane only: container
 * Wine proof is not PC proof, not NK guest proof. */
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
long rt_cm_registry_lock_depth(void);
void rt_cm_close_key_body(void*);

static int my_strlen(const char *s){int n=0;while(s[n])n++;return n;}
static void out_s(const char *s){unsigned long w;
    WriteFile(GetStdHandle((unsigned long)-11),s,my_strlen(s),&w,0);}
static void out_n(const char *s,int n){unsigned long w;
    WriteFile(GetStdHandle((unsigned long)-11),s,n,&w,0);}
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

/* One real CmpParseKey open (or create-context) relative to the
 * hive-root key body. RemainingName buffer is caller-owned. */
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
    access.RemainingDesiredAccess = KEY_READ;
    access.OriginalDesiredAccess = KEY_READ;
    *object = NULL;
    return CmpParseKey(&root_body, CmpKeyObjectType, &access, mode, 0,
                       &complete, &remaining, ctx, NULL, object);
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
    if (cell == (HCELL_INDEX)-1) return STATUS_OBJECT_NAME_NOT_FOUND;
    *out_val = (PCM_KEY_VALUE)HvGetCell(body->KeyControlBlock->KeyHive, cell);
    return 0;
}

int main(void) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root_node;
    PCM_KEY_CONTROL_BLOCK root_kcb;
    PVOID obj1=NULL, obj2=NULL, obj3=NULL, objx=NULL;
    PCM_KEY_VALUE val;
    char *cmd = GetCommandLineA(), *path = cmd;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    if (!*path) { out_s("usage: cm-parse-key-test <hive>\n"); return 2; }
    g_file = CreateFileA(path, 0x80000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&cmhive, 0, sizeof cmhive);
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
    out_s(" convkey=0x"); out_hex(root_kcb->ConvKey, 8);
    out_s(" refcount="); out_dec(root_kcb->RefCount); out_s("\n");

    /* 1: CmpParseKey open Select, query Current through the body */
    st = parse_key(L"Select", KernelMode, NULL, &obj1);
    check("CmpParseKey Select", st, 0);
    if (st == 0) {
        PCM_KEY_BODY body = (PCM_KEY_BODY)obj1;
        out_s("  cell=0x"); out_hex((ULONG)body->KeyControlBlock->KeyCell, 8);
        out_s(" levels="); out_dec(body->KeyControlBlock->TotalLevels);
        out_s(" refcount="); out_dec(body->KeyControlBlock->RefCount);
        out_s(" reglock="); out_dec((ULONG)rt_cm_registry_lock_depth());
        out_s("\n");
        check_true("Select body type/parent",
                   body->Type == KEY_BODY_TYPE &&
                   body->KeyControlBlock->ParentKcb == root_kcb);
        st = query_value(body, "Current", &val);
        check("query Select\\Current via body", st, 0);
        if (st == 0) {
            ULONG realsize = 0; PVOID buf = NULL; BOOLEAN alloc = 0;
            HCELL_INDEX rel = (HCELL_INDEX)-1;
            BOOLEAN ok = CmpGetValueData(&cmhive.Hive, val, &realsize,
                                         &buf, &alloc, &rel);
            out_s("  type="); out_dec(val->Type);
            out_s(" realsize="); out_dec(realsize);
            out_s(" data=0x"); out_hex(buf ? *(ULONG*)buf : 0xdeadbeef, 8);
            out_s("\n");
            check_true("Select\\Current == REG_DWORD 1",
                       ok && val->Type == 4 && realsize == 4 && buf &&
                       *(ULONG*)buf == 1);
        }
        st = query_value(body, "NoSuchValueXYZ", &val);
        check("query Select\\NoSuchValueXYZ (missing)", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
    }

    /* 2: second open of Select hits the KCB cache (same KCB) */
    st = parse_key(L"select", KernelMode, NULL, &obj2);
    check("CmpParseKey select (cache hit)", st, 0);
    if (st == 0 && obj1) {
        check_true("cache hit same KCB, refcount>=2",
                   ((PCM_KEY_BODY)obj2)->KeyControlBlock ==
                   ((PCM_KEY_BODY)obj1)->KeyControlBlock &&
                   ((PCM_KEY_BODY)obj2)->KeyControlBlock->RefCount >= 2);
    }

    /* 3: two-component parse, intermediate KCB, string value */
    st = parse_key(L"Setup", KernelMode, NULL, &obj3);
    check("CmpParseKey Setup", st, 0);
    if (st == 0) {
        st = query_value((PCM_KEY_BODY)obj3, "CmdLine", &val);
        check("query Setup\\CmdLine via body", st, 0);
        if (st == 0) {
            ULONG realsize = 0; PVOID buf = NULL; BOOLEAN alloc = 0;
            HCELL_INDEX rel = (HCELL_INDEX)-1;
            BOOLEAN ok = CmpGetValueData(&cmhive.Hive, val, &realsize,
                                         &buf, &alloc, &rel);
            int i;
            out_s("  type="); out_dec(val->Type);
            out_s(" realsize="); out_dec(realsize); out_s(" text=");
            if (buf) for (i = 0; i + 1 < (int)realsize; i += 2)
                out_n((char*)buf + i, 1);
            out_s("\n");
            check_true("Setup\\CmdLine REG_SZ nonempty",
                       ok && val->Type == 1 && realsize > 0 && buf);
        }
    }
    st = parse_key(L"ControlSet001\\Control", KernelMode, NULL, &objx);
    check("CmpParseKey ControlSet001\\Control", st, 0);
    if (st == 0) {
        PCM_KEY_BODY body = (PCM_KEY_BODY)objx;
        out_s("  cell=0x"); out_hex((ULONG)body->KeyControlBlock->KeyCell, 8);
        out_s(" levels="); out_dec(body->KeyControlBlock->TotalLevels);
        out_s("\n");
        check_true("Control levels==3, parent chain to root",
                   body->KeyControlBlock->TotalLevels == 3 &&
                   body->KeyControlBlock->ParentKcb &&
                   body->KeyControlBlock->ParentKcb->ParentKcb == root_kcb);
        rt_cm_close_key_body(objx);
    }

    /* 4: fail closed, exact NTSTATUS, no fake success */
    st = parse_key(L"Select\\NoSuchKeyXYZ", KernelMode, NULL, &objx);
    check("CmpParseKey Select\\NoSuchKeyXYZ (missing)", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    check_true("missing key object NULL", objx == NULL);
    st = parse_key(L"NoSuchKeyXYZ", KernelMode, NULL, &objx);
    check("CmpParseKey NoSuchKeyXYZ (missing at root)", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    {
        WCHAR p[] = L"Select";
        UNICODE_STRING complete = { 12, 14, p }, remaining = { 12, 14, p };
        ACCESS_STATE access;
        memset(&access, 0, sizeof access);
        access.RemainingDesiredAccess = KEY_READ;
        objx = NULL;
        st = CmpParseKey(&root_body, (PVOID)0x1234, &access, KernelMode, 0,
                         &complete, &remaining, NULL, NULL, &objx);
        check("CmpParseKey wrong ObjectType", st,
              STATUS_OBJECT_TYPE_MISMATCH);
    }
    st = parse_key(L"Select", UserMode, NULL, &objx);
    check("CmpParseKey Select UserMode (no SD grant)", st,
          STATUS_ACCESS_DENIED);
    {
        CM_PARSE_CONTEXT ctx;
        memset(&ctx, 0, sizeof ctx);
        ctx.CreateOperation = TRUE;
        st = parse_key(L"Select\\BrandNewKeyXYZ", KernelMode, &ctx, &objx);
        check("CmpParseKey create missing (read-only membrane)", st,
              STATUS_NOT_IMPLEMENTED);
        check_true("create object NULL", objx == NULL);
    }
    check_true("registry lock balanced (depth 0)",
               rt_cm_registry_lock_depth() == 0);

    if (obj1) rt_cm_close_key_body(obj1);
    if (obj2) rt_cm_close_key_body(obj2);
    if (obj3) rt_cm_close_key_body(obj3);
    out_s("  root refcount after closes="); out_dec(root_kcb->RefCount);
    out_s("\n");
    check_true("root refcount back to 1", root_kcb->RefCount == 1);

    if (failures) { out_s("FAIL failures="); out_dec(failures); out_s("\n"); return 1; }
    out_s("PASS cm parse key (CmpParseKey+CmpDoOpen+KCB cache, query via body)\n");
    return 0;
}
