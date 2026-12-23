/* Own glue: WRK cm enumerate/delete closure proof. Links real
 * cmapi.o (CmEnumerateKey/CmEnumerateValueKey/CmDeleteValueKey)
 * + cmapi2.o (CmDeleteKey) + cmtredel.o (real CmpFreeKeyByCell)
 * + cmsubs2.o on the proven
 * create/set-value closure (cmparse/cmparse2/cmindex/cmvalue/
 * cmname/hive*.o, own KCB/Ob/Se shims). Setup creates
 * Select\RtEnumXYZ + RtChildA/RtChildB + RtDword/RtString/
 * RtBig through that lane, then enumerates subkeys/values
 * exact, deletes a value and both leaves and the parent, and
 * checks reopen = 0xc0000034. Negatives exact: index end
 * 0x8000001a, tiny buffer 0xc0000023, missing value 0xc0000034,
 * UserMode deny 0xc0000022 (own rt_cm_* wrapper, Cm* takes no
 * mode), delete-with-subkeys/root 0xc0000121, enumerate deleted
 * body 0xc000017c. In-memory only: hive file never written.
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

NTSTATUS rt_cm_enumerate_key(void*, ULONG, KEY_INFORMATION_CLASS,
                             void*, ULONG, ULONG*, KPROCESSOR_MODE);
NTSTATUS rt_cm_enumerate_value_key(void*, ULONG,
                                   KEY_VALUE_INFORMATION_CLASS,
                                   void*, ULONG, ULONG*,
                                   KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_value_key(void*, PUNICODE_STRING,
                                KPROCESSOR_MODE);
NTSTATUS rt_cm_delete_key(void*, KPROCESSOR_MODE);

static unsigned char big_data[5000];
static unsigned char big_expect[5000];
static unsigned char enum_buf[8192];

/* All Cm* calls read KeGetCurrentThread (gs:0x188) via KCB
 * lock macros; install fake KTHREAD like parse_key does. */
static NTSTATUS enum_key(PVOID body, ULONG index, ULONG length,
                         PULONG result, KPROCESSOR_MODE mode) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_enumerate_key(body, index, KeyBasicInformation,
                             enum_buf, length, result, mode);
    gs188_write(saved);
    return st;
}
static NTSTATUS enum_value(PVOID body, ULONG index,
                           KEY_VALUE_INFORMATION_CLASS class_,
                           ULONG length, PULONG result,
                           KPROCESSOR_MODE mode) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_enumerate_value_key(body, index, class_, enum_buf,
                                   length, result, mode);
    gs188_write(saved);
    return st;
}
static NTSTATUS delete_value(PVOID body, const WCHAR *name,
                             KPROCESSOR_MODE mode) {
    UNICODE_STRING us; int n = 0;
    unsigned long long saved;
    NTSTATUS st;
    while (name[n]) n++;
    us.Buffer = (WCHAR *)name;
    us.Length = us.MaximumLength = (USHORT)(n * 2);
    saved = gs188_read();
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_delete_value_key(body, &us, mode);
    gs188_write(saved);
    return st;
}
static NTSTATUS delete_key(PVOID body, KPROCESSOR_MODE mode) {
    unsigned long long saved = gs188_read();
    NTSTATUS st;
    gs188_write((unsigned long long)fake_thread);
    st = rt_cm_delete_key(body, mode);
    gs188_write(saved);
    return st;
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
static void out_name(const WCHAR *name, ULONG name_len) {
    ULONG i;
    for (i = 0; i < name_len / 2; i++) {
        char c = name[i] < 128 ? (char)name[i] : '?';
        char b[2]; b[0] = c; b[1] = 0; out_s(b);
    }
}

int main(void) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root_node;
    PCM_KEY_CONTROL_BLOCK root_kcb;
    PVOID parent = NULL, child_a = NULL, child_b = NULL, objx = NULL;
    CM_PARSE_CONTEXT ctx;
    ULONG result = 0, dword_val = 0x52545359;
    WCHAR sz_val[] = L"RustyTreeUEV";
    int i, seen_a, seen_b;
    char *cmd = GetCommandLineA(), *path = cmd;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    if (!*path) { out_s("usage: cm-enum-delete-test <hive>\n"); return 2; }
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

    /* setup: Select\RtEnumXYZ + RtChildA/RtChildB + 3 values,
     * through the proven create/set-value lane */
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtEnumXYZ", KernelMode, &ctx, &parent);
    check("create Select\\RtEnumXYZ", st, 0);
    if (st != 0) return 1;
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtEnumXYZ\\RtChildA", KernelMode, &ctx,
                   &child_a);
    check("create RtChildA", st, 0);
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtEnumXYZ\\RtChildB", KernelMode, &ctx,
                   &child_b);
    check("create RtChildB", st, 0);
    st = set_value(parent, L"RtDword", 4, &dword_val, 4, KernelMode);
    check("set RtDword", st, 0);
    st = set_value(parent, L"RtString", 1, sz_val, sizeof sz_val,
                   KernelMode);
    check("set RtString", st, 0);
    for (i = 0; i < 5000; i++)
        big_data[i] = big_expect[i] = (unsigned char)(i * 31 + 7);
    st = set_value(parent, L"RtBig", 3, big_data, 5000, KernelMode);
    check("set RtBig 5000", st, 0);

    /* enumerate subkeys: exact set {RtChildA,RtChildB}, then end */
    seen_a = seen_b = 0;
    for (i = 0; i < 2; i++) {
        PKEY_BASIC_INFORMATION info =
            (PKEY_BASIC_INFORMATION)enum_buf;
        st = enum_key(parent, i, sizeof enum_buf, &result, KernelMode);
        check("CmEnumerateKey subkey", st, 0);
        if (st != 0) break;
        out_s("  subkey["); out_dec(i); out_s("]=");
        out_name(info->Name, info->NameLength);
        out_s(" resultlen="); out_dec(result); out_s("\n");
        if (name_eq(info->Name, info->NameLength, "RtChildA")) seen_a++;
        if (name_eq(info->Name, info->NameLength, "RtChildB")) seen_b++;
        check_true("resultlen == header+name",
                   result == FIELD_OFFSET(KEY_BASIC_INFORMATION, Name) +
                                 info->NameLength);
    }
    check_true("subkeys exactly RtChildA+RtChildB once each",
               seen_a == 1 && seen_b == 1);
    st = enum_key(parent, 2, sizeof enum_buf, &result, KernelMode);
    check("CmEnumerateKey index2 end", st, STATUS_NO_MORE_ENTRIES);
    st = enum_key(parent, 99, sizeof enum_buf, &result, KernelMode);
    check("CmEnumerateKey index99", st, STATUS_NO_MORE_ENTRIES);
    st = enum_key(parent, 0, 8, &result, KernelMode);
    check("CmEnumerateKey tiny buffer", st, STATUS_BUFFER_TOO_SMALL);
    out_s("  tiny resultlen="); out_dec(result); out_s("\n");
    st = enum_key(parent, 0, sizeof enum_buf, &result, UserMode);
    check("enumerate key UserMode deny", st, STATUS_ACCESS_DENIED);

    /* enumerate values full: exact names/types/data */
    {
        int seen_dword = 0, seen_string = 0, seen_big = 0;
        for (i = 0; i < 3; i++) {
            PKEY_VALUE_FULL_INFORMATION info =
                (PKEY_VALUE_FULL_INFORMATION)enum_buf;
            st = enum_value(parent, i, KeyValueFullInformation,
                            sizeof enum_buf, &result, KernelMode);
            check("CmEnumerateValueKey full", st, 0);
            if (st != 0) break;
            out_s("  value["); out_dec(i); out_s("]=");
            out_name(info->Name, info->NameLength);
            out_s(" type="); out_dec(info->Type);
            out_s(" datalen="); out_dec(info->DataLength);
            out_s(" dataoff="); out_dec(info->DataOffset);
            out_s(" resultlen="); out_dec(result); out_s("\n");
            if (name_eq(info->Name, info->NameLength, "RtDword")) {
                seen_dword++;
                check_true("RtDword type4 data exact",
                           info->Type == 4 && info->DataLength == 4 &&
                           memcmp(enum_buf + info->DataOffset,
                                  &dword_val, 4) == 0);
            } else if (name_eq(info->Name, info->NameLength,
                               "RtString")) {
                seen_string++;
                check_true("RtString type1 data exact",
                           info->Type == 1 &&
                           info->DataLength == sizeof sz_val &&
                           memcmp(enum_buf + info->DataOffset, sz_val,
                                  sizeof sz_val) == 0);
            } else if (name_eq(info->Name, info->NameLength,
                               "RtBig")) {
                seen_big++;
                check_true("RtBig type3 5000 data exact",
                           info->Type == 3 && info->DataLength == 5000 &&
                           memcmp(enum_buf + info->DataOffset,
                                  big_expect, 5000) == 0);
            }
        }
        check_true("values exactly RtDword+RtString+RtBig once each",
                   seen_dword == 1 && seen_string == 1 && seen_big == 1);
    }
    st = enum_value(parent, 3, KeyValueFullInformation,
                    sizeof enum_buf, &result, KernelMode);
    check("CmEnumerateValueKey index3 end", st,
          STATUS_NO_MORE_ENTRIES);
    st = enum_value(parent, 0, KeyValueBasicInformation, 4, &result,
                    KernelMode);
    check("CmEnumerateValueKey tiny buffer", st,
          STATUS_BUFFER_TOO_SMALL);
    st = enum_value(parent, 0, KeyValueFullInformation,
                    sizeof enum_buf, &result, UserMode);
    check("enumerate value UserMode deny", st, STATUS_ACCESS_DENIED);

    /* delete value RtString, enumerate shows it gone */
    st = delete_value(parent, L"RtString", UserMode);
    check("delete value UserMode deny", st, STATUS_ACCESS_DENIED);
    st = delete_value(parent, L"RtString", KernelMode);
    check("CmDeleteValueKey RtString", st, 0);
    st = delete_value(parent, L"RtString", KernelMode);
    check("delete RtString again missing", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    st = delete_value(parent, L"NoSuchValueXYZ", KernelMode);
    check("delete missing value", st, STATUS_OBJECT_NAME_NOT_FOUND);
    {
        int seen_dword = 0, seen_big = 0, seen_string = 0;
        for (i = 0; i < 2; i++) {
            PKEY_VALUE_BASIC_INFORMATION info =
                (PKEY_VALUE_BASIC_INFORMATION)enum_buf;
            st = enum_value(parent, i, KeyValueBasicInformation,
                            sizeof enum_buf, &result, KernelMode);
            check("enumerate values after delete", st, 0);
            if (st != 0) break;
            out_s("  after-del value["); out_dec(i); out_s("]=");
            out_name(info->Name, info->NameLength);
            out_s(" type="); out_dec(info->Type); out_s("\n");
            if (name_eq(info->Name, info->NameLength, "RtDword"))
                seen_dword++;
            if (name_eq(info->Name, info->NameLength, "RtBig"))
                seen_big++;
            if (name_eq(info->Name, info->NameLength, "RtString"))
                seen_string++;
        }
        check_true("after delete exactly RtDword+RtBig, no RtString",
                   seen_dword == 1 && seen_big == 1 && seen_string == 0);
    }
    st = enum_value(parent, 2, KeyValueBasicInformation,
                    sizeof enum_buf, &result, KernelMode);
    check("value index2 end after delete", st, STATUS_NO_MORE_ENTRIES);

    /* delete key negatives, then leaves, then parent */
    st = delete_key(parent, UserMode);
    check("delete key UserMode deny", st, STATUS_ACCESS_DENIED);
    st = delete_key(parent, KernelMode);
    check("delete parent with subkeys", st, STATUS_CANNOT_DELETE);
    st = delete_key(&root_body, KernelMode);
    check("delete root", st, STATUS_CANNOT_DELETE);
    st = delete_key(child_a, KernelMode);
    check("CmDeleteKey RtChildA leaf", st, 0);
    st = parse_key(L"Select\\RtEnumXYZ\\RtChildA", KernelMode, NULL,
                   &objx);
    check("open deleted RtChildA", st, STATUS_OBJECT_NAME_NOT_FOUND);
    check_true("deleted child object NULL", objx == NULL);
    st = enum_key(parent, 0, sizeof enum_buf, &result, KernelMode);
    check("enumerate subkeys after child delete", st, 0);
    if (st == 0) {
        PKEY_BASIC_INFORMATION info =
            (PKEY_BASIC_INFORMATION)enum_buf;
        out_s("  remaining subkey=");
        out_name(info->Name, info->NameLength); out_s("\n");
        check_true("remaining subkey is RtChildB",
                   name_eq(info->Name, info->NameLength, "RtChildB"));
    }
    st = enum_key(parent, 1, sizeof enum_buf, &result, KernelMode);
    check("subkey index1 end after child delete", st,
          STATUS_NO_MORE_ENTRIES);
    /* enumerate on the deleted child's still-open body */
    st = enum_key(child_a, 0, sizeof enum_buf, &result, KernelMode);
    check("enumerate deleted key body", st, STATUS_KEY_DELETED);
    st = enum_value(child_a, 0, KeyValueBasicInformation,
                    sizeof enum_buf, &result, KernelMode);
    check("enumerate values deleted key body", st, STATUS_KEY_DELETED);
    st = delete_key(child_a, KernelMode);
    check("delete already-deleted key (real CmDeleteKey)", st, 0);

    st = delete_key(child_b, KernelMode);
    check("CmDeleteKey RtChildB leaf", st, 0);
    st = delete_key(parent, KernelMode);
    check("CmDeleteKey RtEnumXYZ (values freed by CmpFreeKeyByCell)",
          st, 0);
    st = parse_key(L"Select\\RtEnumXYZ", KernelMode, NULL, &objx);
    check("open deleted RtEnumXYZ", st, STATUS_OBJECT_NAME_NOT_FOUND);
    check_true("deleted parent object NULL", objx == NULL);
    /* parent index no longer lists it: Select still opens, and
     * recreating the same name is a fresh created disposition */
    make_ctx(&ctx, 0);
    st = parse_key(L"Select\\RtEnumXYZ", KernelMode, &ctx, &objx);
    check("recreate RtEnumXYZ after delete", st, 0);
    check_true("recreate disposition REG_CREATED_NEW_KEY(1)",
               ctx.Disposition == REG_CREATED_NEW_KEY);
    if (objx) { delete_key(objx, KernelMode);
                rt_cm_close_key_body(objx); objx = NULL; }

    if (child_a) rt_cm_close_key_body(child_a);
    if (child_b) rt_cm_close_key_body(child_b);
    if (parent) rt_cm_close_key_body(parent);
    out_s("  notify="); out_dec(rt_cm_notify_count());
    out_s(" root refcount="); out_dec(root_kcb->RefCount); out_s("\n");
    check_true("root refcount back to 1", root_kcb->RefCount == 1);
    check_true("registry lock balanced final (depth 0)",
               rt_cm_registry_lock_depth() == 0);

    if (failures) { out_s("FAIL failures="); out_dec(failures);
                    out_s("\n"); return 1; }
    out_s("PASS cm enumerate/delete (real CmEnumerateKey/"
          "CmEnumerateValueKey/CmDeleteValueKey/CmDeleteKey/"
          "CmpFreeKeyByCell)\n");
    return 0;
}
