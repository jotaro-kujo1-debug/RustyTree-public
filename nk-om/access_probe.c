#include <windows.h>
#include <winternl.h>
#include <stdio.h>
#include <string.h>

/* RustyTree live access-check probe: NtAccessCheck (wineserver ->
   Rust evaluator -> wineserver final) vs NtAccessCheckAndAuditAlarm.
   5 cycles, fails=0. Bogus-handle leg must produce no
   "rustytree access_check" wineserver log line between markers. */

typedef NTSTATUS (WINAPI *NtAccessCheck_t)(PSECURITY_DESCRIPTOR,HANDLE,ACCESS_MASK,
    PGENERIC_MAPPING,PPRIVILEGE_SET,PULONG,PULONG,PNTSTATUS);
typedef NTSTATUS (WINAPI *NtAccessCheckAndAuditAlarm_t)(PUNICODE_STRING,HANDLE,
    PUNICODE_STRING,PUNICODE_STRING,PSECURITY_DESCRIPTOR,ACCESS_MASK,
    PGENERIC_MAPPING,BOOLEAN,PACCESS_MASK,PNTSTATUS,PBOOLEAN);
typedef NTSTATUS (WINAPI *NtOpenProcessToken_t)(HANDLE,ACCESS_MASK,PHANDLE);
typedef NTSTATUS (WINAPI *NtDuplicateToken_t)(HANDLE,ACCESS_MASK,POBJECT_ATTRIBUTES,
    BOOLEAN,TOKEN_TYPE,PHANDLE);
typedef NTSTATUS (WINAPI *NtQueryInformationToken_t)(HANDLE,TOKEN_INFORMATION_CLASS,
    PVOID,ULONG,PULONG);
typedef NTSTATUS (WINAPI *NtSetInformationToken_t)(HANDLE,TOKEN_INFORMATION_CLASS,
    PVOID,ULONG);
typedef NTSTATUS (WINAPI *NtQueryInformationProcess_t)(HANDLE,int,PVOID,ULONG,PULONG);
typedef NTSTATUS (WINAPI *NtQueryObject_t)(HANDLE,int,PVOID,ULONG,PULONG);

static int fails = 0;
static int mismatches = 0;
static void check(const char *name, int cond, unsigned long a, unsigned long b)
{
    if (!cond) { printf("FAIL %s a=%08lx b=%08lx\n", name, a, b); fails++; }
}

static BYTE user_sid[64]; static ULONG user_sid_len;
static BYTE everyone_sid[] = {1,1,0,0,0,0,0,1,0,0,0,0};
static BYTE admins_sid[] = {1,2,0,0,0,0,0,5,32,0,0,0,0x20,0x02,0,0};
static BYTE label_sid[] = {1,1,0,0,0,0,0,16,0,0x30,0,0}; /* S-1-16-12288 */

static int ace(BYTE *out, BYTE type, BYTE flags, ULONG mask, const BYTE *sid, ULONG sid_len)
{
    int size = 8 + sid_len;
    out[0] = type; out[1] = flags;
    memcpy(out + 2, &size, 2);
    memcpy(out + 4, &mask, 4);
    memcpy(out + 8, sid, sid_len);
    return size;
}
static int acl(BYTE *out, BYTE *aces, int aces_len, int count)
{
    int size = 8 + aces_len;
    out[0] = 2; out[1] = 0;
    memcpy(out + 2, &size, 2);
    memcpy(out + 4, &count, 2);
    out[6] = out[7] = 0;
    memcpy(out + 8, aces, aces_len);
    return size;
}
/* dacl/sacl NULL => absent */
static int make_sd(BYTE *out, BYTE *dacl, int dacl_len, BYTE *sacl, int sacl_len)
{
    BYTE *p = out + 20;
    USHORT control = 0x8000;
    ULONG off;
    memset(out, 0, 20);
    out[0] = 1;
    if (dacl) control |= 0x0004;
    if (sacl) control |= 0x0010;
    memcpy(out + 2, &control, 2);
    off = (ULONG)(p - out); memcpy(out + 4, &off, 4);
    memcpy(p, user_sid, user_sid_len); p += user_sid_len;
    off = (ULONG)(p - out); memcpy(out + 8, &off, 4);
    memcpy(p, admins_sid, sizeof(admins_sid)); p += sizeof(admins_sid);
    if (sacl) {
        off = (ULONG)(p - out); memcpy(out + 12, &off, 4);
        memcpy(p, sacl, sacl_len); p += sacl_len;
    }
    if (dacl) {
        off = (ULONG)(p - out); memcpy(out + 16, &off, 4);
        memcpy(p, dacl, dacl_len); p += dacl_len;
    }
    return (int)(p - out);
}

int main(void)
{
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    NtAccessCheck_t pAC = (NtAccessCheck_t)GetProcAddress(ntdll, "NtAccessCheck");
    NtAccessCheckAndAuditAlarm_t pAA =
        (NtAccessCheckAndAuditAlarm_t)GetProcAddress(ntdll, "NtAccessCheckAndAuditAlarm");
    NtOpenProcessToken_t pOPT = (NtOpenProcessToken_t)GetProcAddress(ntdll, "NtOpenProcessToken");
    NtDuplicateToken_t pDT = (NtDuplicateToken_t)GetProcAddress(ntdll, "NtDuplicateToken");
    NtQueryInformationToken_t pQT = (NtQueryInformationToken_t)GetProcAddress(ntdll, "NtQueryInformationToken");
    NtSetInformationToken_t pST = (NtSetInformationToken_t)GetProcAddress(ntdll, "NtSetInformationToken");
    NtQueryObject_t pQO = (NtQueryObject_t)GetProcAddress(ntdll, "NtQueryObject");
    HANDLE token = NULL, dup = NULL;
    OBJECT_ATTRIBUTES attr;
    SECURITY_QUALITY_OF_SERVICE qos;
    GENERIC_MAPPING mapping = {0x00120089, 0x00120116, 0x001200A0, 0x001F01FF};
    BYTE buf[256]; ULONG retlen = 0;
    TOKEN_USER *tu;
    int cycle;

    if (!pAC || !pAA || !pOPT || !pDT) { printf("missing exports\n"); return 1; }
    check("open_token", pOPT(GetCurrentProcess(),
          TOKEN_DUPLICATE|TOKEN_QUERY|TOKEN_ADJUST_DEFAULT, &token) == 0, 0, 0);
    {
        BYTE label[64]; TOKEN_MANDATORY_LABEL *tml = (TOKEN_MANDATORY_LABEL *)label;
        static BYTE medium_sid[] = {1,1,0,0,0,0,0,16,0,0x20,0,0};
        tml->Label.Sid = medium_sid;
        tml->Label.Attributes = 0x60;
        check("set_primary_integrity_medium",
              pST(token, TokenIntegrityLevel, tml, sizeof(*tml)) == 0, 0, 0);
    }
    memset(&attr, 0, sizeof(attr));
    attr.Length = sizeof(attr);
    qos.Length = sizeof(qos);
    qos.ImpersonationLevel = SecurityImpersonation;
    qos.ContextTrackingMode = SECURITY_STATIC_TRACKING;
    qos.EffectiveOnly = FALSE;
    attr.SecurityQualityOfService = &qos;
    check("dup_token", pDT(token, TOKEN_QUERY|TOKEN_ADJUST_DEFAULT, &attr, FALSE,
                           TokenImpersonation, &dup) == 0, 0, 0);
    CloseHandle(token);
    check("query_user", pQT(dup, TokenUser, buf, sizeof(buf), &retlen) == 0, retlen, 0);
    tu = (TOKEN_USER *)buf;
    user_sid_len = GetLengthSid(tu->User.Sid);
    memcpy(user_sid, tu->User.Sid, user_sid_len);
    /* Lower dup token integrity to medium (8192) for MIC leg. */
    {
        BYTE label[64]; TOKEN_MANDATORY_LABEL *tml = (TOKEN_MANDATORY_LABEL *)label;
        static BYTE medium_sid[] = {1,1,0,0,0,0,0,16,0,0x20,0,0};
        tml->Label.Sid = medium_sid;
        tml->Label.Attributes = 0x60;
        check("set_integrity_medium",
              pST(dup, TokenIntegrityLevel, tml, sizeof(*tml)) == 0, 0, 0);
    }

    for (cycle = 0; cycle < 5; cycle++) {
        BYTE aces[256], dacl[256], sacl[256], sd[512];
        int aces_len, dacl_len, sacl_len;
        ULONG granted = 0, granted2 = 0, priv_len;
        NTSTATUS status = 0, status2 = 0, ret, ret2;
        BYTE priv_buf[64];
        PRIVILEGE_SET *privs = (PRIVILEGE_SET *)priv_buf;
        UNICODE_STRING subsystem, typename, objectname;
        BOOLEAN onclose = TRUE;
        ULONG handles_before = 0, handles_after = 0;

        { BYTE obi[64]; memset(obi,0,sizeof(obi)); pQO(dup, 0, obi, sizeof(obi), &retlen); handles_before = *(ULONG*)(obi+8); }
        RtlInitUnicodeString(&subsystem, L"RustyTree");
        RtlInitUnicodeString(&typename, L"File");
        RtlInitUnicodeString(&objectname, L"probe");

#define RUN_BOTH(sdptr, desired) do { \
        priv_len = sizeof(priv_buf); granted = 0xdead; status = 0xdead; \
        ret = pAC(sdptr, dup, desired, &mapping, privs, &priv_len, &granted, &status); \
        granted2 = 0xdead; status2 = 0xdead; onclose = TRUE; \
        ret2 = pAA(&subsystem, NULL, &typename, &objectname, sdptr, desired, \
                   &mapping, FALSE, &granted2, &status2, &onclose); \
        if (granted != granted2 || status != status2) mismatches++; \
    } while (0)

        /* allow */
        aces_len = ace(aces, 0, 0, 1, everyone_sid, sizeof(everyone_sid));
        dacl_len = acl(dacl, aces, aces_len, 1);
        make_sd(sd, dacl, dacl_len, NULL, 0);
        RUN_BOTH(sd, 1);
        check("allow_ret", ret == 0 && ret2 == 0, ret, ret2);
        check("allow", status == 0 && granted == 1, status, granted);

        /* deny write, allow read|write */
        aces_len = ace(aces, 1, 0, 2, everyone_sid, sizeof(everyone_sid));
        aces_len += ace(aces + aces_len, 0, 0, 3, everyone_sid, sizeof(everyone_sid));
        dacl_len = acl(dacl, aces, aces_len, 2);
        make_sd(sd, dacl, dacl_len, NULL, 0);
        RUN_BOTH(sd, 3);
        check("deny", status == (NTSTATUS)0xC0000022 && granted == 0, status, granted);
        RUN_BOTH(sd, 1);
        check("deny_read_ok", status == 0 && granted == 1, status, granted);

        /* null DACL */
        make_sd(sd, NULL, 0, NULL, 0);
        RUN_BOTH(sd, 3);
        check("null_dacl", status == 0 && granted == 3, status, granted);

        /* empty DACL */
        dacl_len = acl(dacl, aces, 0, 0);
        make_sd(sd, dacl, dacl_len, NULL, 0);
        RUN_BOTH(sd, 1);
        check("empty_dacl", status == (NTSTATUS)0xC0000022 && granted == 0, status, granted);

        /* MIC no-write-up: label high, token medium */
        aces_len = ace(aces, 0, 0, 3, everyone_sid, sizeof(everyone_sid));
        dacl_len = acl(dacl, aces, aces_len, 1);
        aces_len = ace(aces, 0x11, 0, 1, label_sid, sizeof(label_sid));
        sacl_len = acl(sacl, aces, aces_len, 1);
        make_sd(sd, dacl, dacl_len, sacl, sacl_len);
        RUN_BOTH(sd, 1);
        check("mic_read_ok", status == 0 && granted == 1, status, granted);
        RUN_BOTH(sd, 3);
        check("mic_write_denied", status == (NTSTATUS)0xC0000022 && granted == 0, status, granted);

        /* audit ACE matched: honest NOT_IMPLEMENTED, result filled */
        aces_len = ace(aces, 0, 0, 1, everyone_sid, sizeof(everyone_sid));
        dacl_len = acl(dacl, aces, aces_len, 1);
        aces_len = ace(aces, 0x02, 0x40, 1, everyone_sid, sizeof(everyone_sid));
        sacl_len = acl(sacl, aces, aces_len, 1);
        make_sd(sd, dacl, dacl_len, sacl, sacl_len);
        granted2 = 0; status2 = 0xdead; onclose = TRUE;
        ret2 = pAA(&subsystem, NULL, &typename, &objectname, sd, 1,
                   &mapping, FALSE, &granted2, &status2, &onclose);
        check("audit_honest", ret2 == (NTSTATUS)0xC0000002 && granted2 == 1 &&
              status2 == 0 && onclose == FALSE, ret2, granted2);

        /* bogus handle: wineserver denies before translator */
        printf("BOGUS_BEGIN cycle=%d\n", cycle); fflush(stdout);
        fprintf(stderr, "BOGUS_BEGIN cycle=%d\n", cycle); fflush(stderr);
        priv_len = sizeof(priv_buf); granted = 0xdead; status = 0xdead;
        ret = pAC(sd, (HANDLE)(ULONG_PTR)0x1234, 1, &mapping, privs, &priv_len,
                  &granted, &status);
        fprintf(stderr, "BOGUS_END cycle=%d\n", cycle); fflush(stderr);
        printf("BOGUS_END cycle=%d\n", cycle); fflush(stdout);
        check("bogus_handle", ret == (NTSTATUS)0xC0000008, ret, 0);

        { BYTE obi[64]; memset(obi,0,sizeof(obi)); pQO(dup, 0, obi, sizeof(obi), &retlen); handles_after = *(ULONG*)(obi+8); }
        check("handle_baseline", handles_before == handles_after,
              handles_before, handles_after);
        printf("cycle=%d fails=%d mismatches=%d handles=%lu\n",
               cycle, fails, mismatches, handles_after);
        fflush(stdout);
    }
    CloseHandle(dup);
    printf("access_probe fails=%d mismatches=%d cycles=5\n", fails, mismatches);
    return fails ? 1 : 0;
}
