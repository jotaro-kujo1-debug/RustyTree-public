/* Own glue: WRK cm parse/query arm over a real hive.
 * Links cmindex.o (CmpFindSubKeyByName) + cmvalue.o
 * (CmpFindValueByName, CmpGetValueData) + cmname.o on the hive*.o set.
 * Path splitting is own glue; each component lookup, hash/compare and
 * value-data resolution run in real WRK cm code. Full CmpParseKey
 * (cmparse.o) is NOT linked: its closure needs KCB cache, Ob, Se,
 * callbacks (see build-cm-parse-query.sh probe). Fail closed:
 * missing key/value returns STATUS_OBJECT_NAME_NOT_FOUND 0xc0000034,
 * never fake success. Donor local/read-only, never committed.
 * Membrane only: not PC proof. */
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

#define STATUS_OBJECT_NAME_NOT_FOUND ((NTSTATUS)0xC0000034L)
static HHIVE hive;
static int failures;

/* Parse a backslash path from the hive root, one real
 * CmpFindSubKeyByName per component. Fail closed. */
static NTSTATUS parse_path(const char *path, PCM_KEY_NODE *out_node,
                           HCELL_INDEX *out_cell) {
    PCM_KEY_NODE node = (PCM_KEY_NODE)HvGetCell(&hive, hive.BaseBlock->RootCell);
    HCELL_INDEX cell = hive.BaseBlock->RootCell;
    const char *p = path;
    while (*p) {
        WCHAR wbuf[128]; int n = 0;
        UNICODE_STRING us;
        while (*p && *p != '\\') {
            if (n >= 127) return (NTSTATUS)0xC0000106L; /* NAME_TOO_LONG */
            wbuf[n++] = (WCHAR)(unsigned char)*p++;
        }
        if (*p == '\\') p++;
        if (!n) continue;
        us.Buffer = wbuf; us.Length = (USHORT)(n * 2);
        us.MaximumLength = (USHORT)(n * 2);
        cell = CmpFindSubKeyByName(&hive, node, &us);
        if (cell == (HCELL_INDEX)-1) return STATUS_OBJECT_NAME_NOT_FOUND;
        node = (PCM_KEY_NODE)HvGetCell(&hive, cell);
        if (!node || node->Signature != CM_KEY_NODE_SIGNATURE)
            return (NTSTATUS)0xC000014CL; /* REGISTRY_CORRUPT */
    }
    *out_node = node; *out_cell = cell;
    return 0;
}

static NTSTATUS query_value(PCM_KEY_NODE node, const char *name,
                            PCM_KEY_VALUE *out_val) {
    WCHAR wbuf[128]; int n = 0;
    UNICODE_STRING us;
    HCELL_INDEX cell;
    while (name[n] && n < 127) { wbuf[n] = (WCHAR)(unsigned char)name[n]; n++; }
    us.Buffer = wbuf; us.Length = (USHORT)(n * 2);
    us.MaximumLength = (USHORT)(n * 2);
    cell = CmpFindValueByName(&hive, node, &us);
    if (cell == (HCELL_INDEX)-1) return STATUS_OBJECT_NAME_NOT_FOUND;
    *out_val = (PCM_KEY_VALUE)HvGetCell(&hive, cell);
    return 0;
}

static void check(const char *what, NTSTATUS got, NTSTATUS want) {
    out_s(what); out_s(" status=0x"); out_hex((ULONG)got, 8);
    out_s(" want=0x"); out_hex((ULONG)want, 8);
    if (got == want) out_s(" ok\n");
    else { out_s(" MISMATCH\n"); failures++; }
}

int main(void) {
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE node; HCELL_INDEX cell; PCM_KEY_VALUE val;
    char *cmd = GetCommandLineA(), *path = cmd;
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    if (!*path) { out_s("usage: cm-parse-query-test <hive>\n"); return 2; }
    g_file = CreateFileA(path, 0x80000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&hive, 0, sizeof hive);
    name.Buffer = wname; name.Length = 12; name.MaximumLength = 14;
    st = HvInitializeHive(&hive, HINIT_FILE, HIVE_VOLATILE, 0, NULL,
                          my_alloc, my_free, my_setsize, my_write,
                          my_read, my_flush, 1, &name);
    check("HvInitializeHive", st, 0);
    if (st != 0) return 1;

    /* 1: parse Select, query Current (inline REG_DWORD) */
    st = parse_path("Select", &node, &cell);
    check("parse Select", st, 0);
    out_s("  cell=0x"); out_hex((ULONG)cell, 8);
    out_s(" values="); out_dec(node->ValueList.Count); out_s("\n");
    st = query_value(node, "Current", &val);
    check("query Select\\Current", st, 0);
    if (st == 0) {
        ULONG realsize = 0; PVOID buf = NULL; BOOLEAN alloc = 0;
        HCELL_INDEX rel = (HCELL_INDEX)-1;
        BOOLEAN ok = CmpGetValueData(&hive, val, &realsize, &buf, &alloc, &rel);
        out_s("  type="); out_dec(val->Type);
        out_s(" realsize="); out_dec(realsize);
        out_s(" data=0x"); out_hex(buf ? *(ULONG*)buf : 0xdeadbeef, 8);
        out_s(" allocated="); out_dec(alloc); out_s("\n");
        if (!ok || val->Type != 4 || realsize != 4 || !buf ||
            *(ULONG*)buf != 1) { out_s("  VALUE MISMATCH\n"); failures++; }
    }

    /* 2: case-insensitive parse + non-inline string data via Setup\CmdLine */
    st = parse_path("setup", &node, &cell);
    check("parse setup (case-insensitive)", st, 0);
    st = query_value(node, "CmdLine", &val);
    check("query Setup\\CmdLine", st, 0);
    if (st == 0) {
        ULONG realsize = 0; PVOID buf = NULL; BOOLEAN alloc = 0;
        HCELL_INDEX rel = (HCELL_INDEX)-1;
        BOOLEAN ok = CmpGetValueData(&hive, val, &realsize, &buf, &alloc, &rel);
        int i;
        out_s("  type="); out_dec(val->Type);
        out_s(" realsize="); out_dec(realsize); out_s(" text=");
        if (buf) for (i = 0; i + 1 < (int)realsize; i += 2)
            out_n((char*)buf + i, 1);
        out_s("\n");
        if (!ok || val->Type != 1 || realsize == 0 || !buf)
            { out_s("  VALUE MISMATCH\n"); failures++; }
    }

    /* 3: deeper parse, two components */
    st = parse_path("ControlSet001\\Control", &node, &cell);
    check("parse ControlSet001\\Control", st, 0);
    if (st == 0) {
        out_s("  cell=0x"); out_hex((ULONG)cell, 8);
        out_s(" subkeys="); out_dec(node->SubKeyCounts[0]);
        out_s(" values="); out_dec(node->ValueList.Count); out_s("\n");
    }

    /* 4: fail closed, exact NTSTATUS, no fake success */
    st = parse_path("Select\\NoSuchKeyXYZ", &node, &cell);
    check("parse Select\\NoSuchKeyXYZ (missing)", st,
          STATUS_OBJECT_NAME_NOT_FOUND);
    st = parse_path("Select", &node, &cell);
    if (st == 0) {
        st = query_value(node, "NoSuchValueXYZ", &val);
        check("query Select\\NoSuchValueXYZ (missing)", st,
              STATUS_OBJECT_NAME_NOT_FOUND);
    }

    if (failures) { out_s("FAIL failures="); out_dec(failures); out_s("\n"); return 1; }
    out_s("PASS cm parse/query (CmpFindSubKeyByName+CmpFindValueByName+CmpGetValueData)\n");
    return 0;
}
