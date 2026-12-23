/* Own glue: WRK hive*.o set + pool/file callback stubs, HvLoadHive
 * (via HINIT_FILE) on a real hive file, walk root cell to subkeys/values.
 * No CRT: Win32 file/console only, so clang-MSVC objects link clean.
 * Donor source stays local/read-only, never committed. Membrane only. */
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
    if (type != HFILE_TYPE_PRIMARY) return FALSE; /* no log file */
    if (SetFilePointer(g_file, (long)*off, 0, 0) == 0xFFFFFFFF) return FALSE;
    BOOLEAN ok=ReadFile(g_file, buf, len, &got, 0) && got == len;
    if (ok) *off += len; /* callback contract: advance offset */
    return ok;
}
static BOOLEAN my_flush(PHHIVE h, ULONG type, PLARGE_INTEGER off, ULONG len) {
    (void)h; (void)type; (void)off; (void)len; return TRUE;
}

void KeBugCheckEx(ULONG code, ULONG_PTR a, ULONG_PTR b, ULONG_PTR c, ULONG_PTR d) {
    out_s("KeBugCheckEx code=0x"); out_hex(code, 8);
    out_s(" a=0x"); out_hex(a, 16); out_s(" b=0x"); out_hex(b, 16);
    out_s(" c=0x"); out_hex(c,16); out_s(" d=0x"); out_hex(d,16); out_s("\n"); ExitProcess(3);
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
/* compiler intrinsics hive*.o may reference */
void *memset(void *d, int c, unsigned long long n){
    unsigned char *p=d; while(n--)*p++=(unsigned char)c; return d;}
void *memcpy(void *d, const void *s, unsigned long long n){
    unsigned char *p=d; const unsigned char *q=s; while(n--)*p++=*q++; return d;}
int memcmp(const void *a, const void *b, unsigned long long n){
    const unsigned char *p=a,*q=b; while(n--){if(*p!=*q)return *p-*q;p++;q++;} return 0;}

static void print_key_name(PCM_KEY_NODE node) {
    int i;
    if (node->Flags & KEY_COMP_NAME) out_n((char*)node->Name, node->NameLength);
    else for (i = 0; i < node->NameLength / 2; i++)
        out_n((char*)&node->Name[i], 1);
}

int main(void) {
    static HHIVE hive;
    UNICODE_STRING name;
    WCHAR wname[] = L"SYSTEM";
    NTSTATUS st;
    PCM_KEY_NODE root;
    char *cmd = GetCommandLineA(), *path = cmd;
    /* skip program name, take rest as hive path */
    while (*path && *path != ' ') path++;
    while (*path == ' ') path++;
    if (!*path) { out_s("usage: hive-load-test <hive>\n"); return 2; }
    g_file = CreateFileA(path, 0x80000000UL, 1, 0, 3, 0x80, 0);
    if (g_file == (void*)-1) { out_s("open failed\n"); return 2; }
    memset(&hive, 0, sizeof hive);
    name.Buffer = wname; name.Length = 12; name.MaximumLength = 14;
    st = HvInitializeHive(&hive, HINIT_FILE, HIVE_VOLATILE, 0, NULL,
                          my_alloc, my_free, my_setsize, my_write,
                          my_read, my_flush, 1, &name);
    out_s("HvInitializeHive(HINIT_FILE->HvLoadHive) status=0x");
    out_hex((ULONG)st, 8); out_s("\n");
    if (st != 0 && st != (NTSTATUS)0x40000009L) return 1;
    out_s("baseblock sig="); out_n((char*)&hive.BaseBlock->Signature, 4);
    out_s(" major="); out_dec(hive.BaseBlock->Major);
    out_s(" minor="); out_dec(hive.BaseBlock->Minor);
    out_s(" rootcell=0x"); out_hex(hive.BaseBlock->RootCell, 8);
    out_s(" length="); out_dec(hive.BaseBlock->Length); out_s("\n");
    root = (PCM_KEY_NODE)HvGetCell(&hive, hive.BaseBlock->RootCell);
    out_s("root sig=0x"); out_hex(root->Signature, 4); out_s(" name=");
    print_key_name(root);
    out_s(" subkeys_stable="); out_dec(root->SubKeyCounts[0]);
    out_s(" values="); out_dec(root->ValueList.Count); out_s("\n");
    if (root->SubKeyCounts[0] && root->SubKeyLists[0] != (HCELL_INDEX)-1) {
        PCM_KEY_INDEX idx = (PCM_KEY_INDEX)HvGetCell(&hive, root->SubKeyLists[0]);
        ULONG i;
        out_s("subkeylist sig=0x"); out_hex(idx->Signature, 4);
        out_s(" count="); out_dec(idx->Count); out_s("\n");
        for (i = 0; i < idx->Count && i < 16; i++) {
            HCELL_INDEX cell;
            PCM_KEY_NODE sub;
            if (idx->Signature == CM_KEY_INDEX_ROOT) {
                PCM_KEY_INDEX subidx = (PCM_KEY_INDEX)HvGetCell(&hive, idx->List[i]);
                if (!subidx->Count) continue;
                cell = (subidx->Signature == CM_KEY_FAST_LEAF ||
                        subidx->Signature == CM_KEY_HASH_LEAF)
                     ? ((PCM_INDEX)subidx->List)[0].Cell : subidx->List[0];
            } else if (idx->Signature == CM_KEY_FAST_LEAF ||
                       idx->Signature == CM_KEY_HASH_LEAF)
                cell = ((PCM_INDEX)idx->List)[i].Cell;
            else cell = idx->List[i];
            sub = (PCM_KEY_NODE)HvGetCell(&hive, cell);
            out_s("  subkey["); out_dec(i); out_s("] sig=0x");
            out_hex(sub->Signature, 4); out_s(" name=");
            print_key_name(sub);
            out_s(" subkeys="); out_dec(sub->SubKeyCounts[0]);
            out_s(" values="); out_dec(sub->ValueList.Count); out_s("\n");
            if (sub->ValueList.Count && sub->ValueList.List != (HCELL_INDEX)-1) {
                HCELL_INDEX *vlist = (HCELL_INDEX*)HvGetCell(&hive, sub->ValueList.List);
                ULONG v;
                for (v = 0; v < sub->ValueList.Count && v < 8; v++) {
                    PCM_KEY_VALUE val = (PCM_KEY_VALUE)HvGetCell(&hive, vlist[v]);
                    int k;
                    out_s("    value sig=0x"); out_hex(val->Signature, 4);
                    out_s(" name=");
                    if (val->Flags & 1) out_n((char*)val->Name, val->NameLength);
                    else for (k = 0; k < val->NameLength / 2; k++)
                        out_n((char*)&val->Name[k], 1);
                    out_s(" type="); out_dec(val->Type);
                    out_s(" datalen=0x"); out_hex(val->DataLength, 8);
                    out_s(" data=0x"); out_hex((ULONG)val->Data, 8);
                    out_s("\n");
                }
            }
        }
    }
    out_s("PASS hive loaded and queried\n");
    return 0;
}
void *memmove(void *d, const void *s, unsigned long long n){
    unsigned char *p=d; const unsigned char *q=s;
    if(p<q){while(n--)*p++=*q++;} else {p+=n;q+=n;while(n--)*--p=*--q;} return d;}
