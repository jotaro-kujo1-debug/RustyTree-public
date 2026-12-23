/* rt_versionlie.dll — the version-lie arm, our own code.
 *
 * Relevance: arm off NK, NK untouched. The launch plan decides the
 * lie (appcompat SDB / __COMPAT_LAYER -> version-lie(WINXPSP3)),
 * WinPriv applies registry/file/admin lies in-process, but WinPriv
 * has no version switch — that action was reported unmapped. This
 * DLL fills exactly that gap: loaded into the target process, it
 * patches the import address tables of the process's modules so
 * version calls answer the planned version. Pattern only from the
 * old seam literature (FX!32 jackets / WABI core-DLL replacement):
 * intercept at the import seam, genuine DLLs untouched underneath.
 * No donor code.
 *
 * Contract: env RT_SHIM_VERSION_LIE=<name> (same tag nk-stack
 * already emits). Names: WIN95 WIN98 WIN2000 WINXPSP2 WINXPSP3
 * VISTARTM VISTASP1 VISTASP2 WIN7RTM WIN7SP1 WIN8 WIN81 WIN10.
 * Unknown/absent name = no patching, DLL inert (fail closed:
 * never invent a version).
 *
 * Patched imports (kernel32): GetVersion, GetVersionExA/W,
 * GetProcAddress (so RtlGetVersion lookups also get the lie).
 * Limits, stated not faked: modules loaded after install keep
 * their own IATs until RtVersionLieInstall is called again;
 * direct ntdll RtlGetVersion importers are patched too (ntdll
 * import table entries named RtlGetVersion). VerifyVersionInfo
 * is not intercepted in v1.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <tlhelp32.h>
#include <string.h>

typedef struct {
    const char *name;
    DWORD major, minor, build, platform;
    WORD sp_major, sp_minor;
} Lie;

static const Lie kLies[] = {
    {"WIN95",     4, 0,  950,  VER_PLATFORM_WIN32_WINDOWS, 0, 0},
    {"WIN98",     4, 10, 2222, VER_PLATFORM_WIN32_WINDOWS, 0, 0},
    {"WIN2000",   5, 0,  2195, VER_PLATFORM_WIN32_NT,      4, 0},
    {"WINXPSP2",  5, 1,  2600, VER_PLATFORM_WIN32_NT,      2, 0},
    {"WINXPSP3",  5, 1,  2600, VER_PLATFORM_WIN32_NT,      3, 0},
    {"VISTARTM",  6, 0,  6000, VER_PLATFORM_WIN32_NT,      0, 0},
    {"VISTASP1",  6, 0,  6001, VER_PLATFORM_WIN32_NT,      1, 0},
    {"VISTASP2",  6, 0,  6002, VER_PLATFORM_WIN32_NT,      2, 0},
    {"WIN7RTM",   6, 1,  7600, VER_PLATFORM_WIN32_NT,      0, 0},
    {"WIN7SP1",   6, 1,  7601, VER_PLATFORM_WIN32_NT,      1, 0},
    {"WIN8",      6, 2,  9200, VER_PLATFORM_WIN32_NT,      0, 0},
    {"WIN81",     6, 3,  9600, VER_PLATFORM_WIN32_NT,      0, 0},
    {"WIN10",     10, 0, 19045, VER_PLATFORM_WIN32_NT,     0, 0},
};

static const Lie *g_lie = NULL;
static HMODULE g_self = NULL;

typedef DWORD (WINAPI *GetVersion_t)(void);
typedef BOOL (WINAPI *GetVersionExA_t)(LPOSVERSIONINFOA);
typedef BOOL (WINAPI *GetVersionExW_t)(LPOSVERSIONINFOW);
typedef LONG (WINAPI *RtlGetVersion_t)(PRTL_OSVERSIONINFOW);
typedef FARPROC (WINAPI *GetProcAddress_t)(HMODULE, LPCSTR);

static GetVersion_t    real_GetVersion;
static GetVersionExA_t real_GetVersionExA;
static GetVersionExW_t real_GetVersionExW;
static RtlGetVersion_t real_RtlGetVersion;
static GetProcAddress_t real_GetProcAddress;

static DWORD WINAPI hook_GetVersion(void) {
    return (g_lie->build << 16) | (g_lie->minor << 8) | g_lie->major;
}

static BOOL WINAPI hook_GetVersionExA(LPOSVERSIONINFOA info) {
    if (!info || info->dwOSVersionInfoSize < sizeof(OSVERSIONINFOA))
        return real_GetVersionExA(info);
    info->dwMajorVersion = g_lie->major;
    info->dwMinorVersion = g_lie->minor;
    info->dwBuildNumber = g_lie->build;
    info->dwPlatformId = g_lie->platform;
    if (info->dwOSVersionInfoSize >= sizeof(OSVERSIONINFOEXA)) {
        OSVERSIONINFOEXA *ex = (OSVERSIONINFOEXA *)info;
        ex->wServicePackMajor = g_lie->sp_major;
        ex->wServicePackMinor = g_lie->sp_minor;
    }
    return TRUE;
}

static BOOL WINAPI hook_GetVersionExW(LPOSVERSIONINFOW info) {
    if (!info || info->dwOSVersionInfoSize < sizeof(OSVERSIONINFOW))
        return real_GetVersionExW(info);
    info->dwMajorVersion = g_lie->major;
    info->dwMinorVersion = g_lie->minor;
    info->dwBuildNumber = g_lie->build;
    info->dwPlatformId = g_lie->platform;
    if (info->dwOSVersionInfoSize >= sizeof(OSVERSIONINFOEXW)) {
        OSVERSIONINFOEXW *ex = (OSVERSIONINFOEXW *)info;
        ex->wServicePackMajor = g_lie->sp_major;
        ex->wServicePackMinor = g_lie->sp_minor;
    }
    return TRUE;
}

static LONG WINAPI hook_RtlGetVersion(PRTL_OSVERSIONINFOW info) {
    LONG st = real_RtlGetVersion(info);
    if (st == 0 && info) {
        info->dwMajorVersion = g_lie->major;
        info->dwMinorVersion = g_lie->minor;
        info->dwBuildNumber = g_lie->build;
        info->dwPlatformId = g_lie->platform;
        if (info->dwOSVersionInfoSize >= sizeof(RTL_OSVERSIONINFOEXW)) {
            RTL_OSVERSIONINFOEXW *ex = (RTL_OSVERSIONINFOEXW *)info;
            ex->wServicePackMajor = g_lie->sp_major;
            ex->wServicePackMinor = g_lie->sp_minor;
        }
    }
    return st;
}

static FARPROC WINAPI hook_GetProcAddress(HMODULE mod, LPCSTR name) {
    if (name && (ULONG_PTR)name > 0xFFFF) {
        if (strcmp(name, "GetVersion") == 0) return (FARPROC)hook_GetVersion;
        if (strcmp(name, "GetVersionExA") == 0) return (FARPROC)hook_GetVersionExA;
        if (strcmp(name, "GetVersionExW") == 0) return (FARPROC)hook_GetVersionExW;
        if (strcmp(name, "RtlGetVersion") == 0) return (FARPROC)hook_RtlGetVersion;
    }
    return real_GetProcAddress(mod, name);
}

struct Hook { const char *name; void *fn; };
static const struct Hook kHooks[] = {
    {"GetVersion",    (void *)hook_GetVersion},
    {"GetVersionExA", (void *)hook_GetVersionExA},
    {"GetVersionExW", (void *)hook_GetVersionExW},
    {"RtlGetVersion", (void *)hook_RtlGetVersion},
    {"GetProcAddress",(void *)hook_GetProcAddress},
};

/* Patch one module's IAT. Returns entries patched. */
static int patch_module(HMODULE mod) {
    BYTE *base = (BYTE *)mod;
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)base;
    IMAGE_NT_HEADERS *nt;
    IMAGE_DATA_DIRECTORY *dir;
    IMAGE_IMPORT_DESCRIPTOR *imp;
    int patched = 0;
    if (!mod || mod == g_self || dos->e_magic != IMAGE_DOS_SIGNATURE)
        return 0;
    nt = (IMAGE_NT_HEADERS *)(base + dos->e_lfanew);
    if (nt->Signature != IMAGE_NT_SIGNATURE) return 0;
    dir = &nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT];
    if (!dir->VirtualAddress) return 0;
    imp = (IMAGE_IMPORT_DESCRIPTOR *)(base + dir->VirtualAddress);
    for (; imp->Name; imp++) {
        IMAGE_THUNK_DATA *thunk =
            (IMAGE_THUNK_DATA *)(base + imp->FirstThunk);
        IMAGE_THUNK_DATA *orig = imp->OriginalFirstThunk
            ? (IMAGE_THUNK_DATA *)(base + imp->OriginalFirstThunk)
            : thunk;
        for (; orig->u1.AddressOfData; orig++, thunk++) {
            IMAGE_IMPORT_BY_NAME *by_name;
            size_t i;
            if (IMAGE_SNAP_BY_ORDINAL(orig->u1.Ordinal)) continue;
            by_name = (IMAGE_IMPORT_BY_NAME *)(base + orig->u1.AddressOfData);
            for (i = 0; i < sizeof(kHooks) / sizeof(kHooks[0]); i++) {
                if (strcmp((const char *)by_name->Name, kHooks[i].name) == 0 &&
                    (void *)thunk->u1.Function != kHooks[i].fn) {
                    DWORD old_prot;
                    if (VirtualProtect(&thunk->u1.Function,
                                       sizeof(thunk->u1.Function),
                                       PAGE_READWRITE, &old_prot)) {
                        thunk->u1.Function = (ULONG_PTR)kHooks[i].fn;
                        VirtualProtect(&thunk->u1.Function,
                                       sizeof(thunk->u1.Function),
                                       old_prot, &old_prot);
                        patched++;
                    }
                }
            }
        }
    }
    return patched;
}

/* Returns IAT entries patched, 0 = inert (no/unknown lie). */
__declspec(dllexport) int WINAPI RtVersionLieInstall(void) {
    char buf[64];
    DWORD n;
    HANDLE snap;
    MODULEENTRY32 me;
    int patched = 0;
    size_t i;

    if (!g_lie) {
        n = GetEnvironmentVariableA("RT_SHIM_VERSION_LIE", buf, sizeof(buf));
        if (n == 0 || n >= sizeof(buf)) return 0;
        buf[strcspn(buf, ",")] = '\0'; /* first name wins */
        for (i = 0; i < sizeof(kLies) / sizeof(kLies[0]); i++)
            if (_stricmp(buf, kLies[i].name) == 0) g_lie = &kLies[i];
        if (!g_lie) return 0;
        /* Real entry points, resolved before any patching. */
        {
            HMODULE k32 = GetModuleHandleA("kernel32.dll");
            HMODULE ntdll = GetModuleHandleA("ntdll.dll");
            real_GetProcAddress = (GetProcAddress_t)
                GetProcAddress(k32, "GetProcAddress");
            real_GetVersion = (GetVersion_t)
                real_GetProcAddress(k32, "GetVersion");
            real_GetVersionExA = (GetVersionExA_t)
                real_GetProcAddress(k32, "GetVersionExA");
            real_GetVersionExW = (GetVersionExW_t)
                real_GetProcAddress(k32, "GetVersionExW");
            real_RtlGetVersion = (RtlGetVersion_t)
                real_GetProcAddress(ntdll, "RtlGetVersion");
        }
    }
    snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, GetCurrentProcessId());
    if (snap == INVALID_HANDLE_VALUE) return 0;
    me.dwSize = sizeof(me);
    if (Module32First(snap, &me)) {
        do { patched += patch_module(me.hModule); }
        while (Module32Next(snap, &me));
    }
    CloseHandle(snap);
    return patched;
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID reserved) {
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH) {
        g_self = inst;
        RtVersionLieInstall();
    }
    return TRUE;
}
