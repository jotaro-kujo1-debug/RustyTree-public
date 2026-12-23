/* Proof harness: prints version before/after loading the shim.
 * Exit 0 only if after-load answers match RT_SHIM_VERSION_LIE
 * expectation passed as argv[1] "major.minor.build.sp". */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

typedef LONG (WINAPI *RtlGetVersion_t)(PRTL_OSVERSIONINFOW);

static void print_all(const char *tag) {
    OSVERSIONINFOEXW ex;
    RTL_OSVERSIONINFOEXW rex;
    RtlGetVersion_t rtl = (RtlGetVersion_t)GetProcAddress(
        GetModuleHandleA("ntdll.dll"), "RtlGetVersion");
    memset(&ex, 0, sizeof(ex));
    ex.dwOSVersionInfoSize = sizeof(ex);
    GetVersionExW((LPOSVERSIONINFOW)&ex);
    memset(&rex, 0, sizeof(rex));
    rex.dwOSVersionInfoSize = sizeof(rex);
    if (rtl) rtl((PRTL_OSVERSIONINFOW)&rex);
    printf("%s GetVersion=%08lx GetVersionExW=%lu.%lu.%lu sp%u RtlGetVersion=%lu.%lu.%lu sp%u\n",
           tag, (unsigned long)GetVersion(),
           ex.dwMajorVersion, ex.dwMinorVersion, ex.dwBuildNumber,
           ex.wServicePackMajor,
           rex.dwMajorVersion, rex.dwMinorVersion, rex.dwBuildNumber,
           rex.wServicePackMajor);
    fflush(stdout);
}

int main(int argc, char **argv) {
    unsigned maj, min, build, sp;
    OSVERSIONINFOEXW ex;
    HMODULE dll;
    if (argc < 2 || sscanf(argv[1], "%u.%u.%u.%u", &maj, &min, &build, &sp) != 4) {
        printf("usage: test_versionlie major.minor.build.sp\n");
        return 2;
    }
    print_all("before");
    dll = LoadLibraryA("rt_versionlie.dll");
    if (!dll) { printf("LoadLibrary failed %lu\n", GetLastError()); return 1; }
    print_all("after ");
    memset(&ex, 0, sizeof(ex));
    ex.dwOSVersionInfoSize = sizeof(ex);
    GetVersionExW((LPOSVERSIONINFOW)&ex);
    if (ex.dwMajorVersion == maj && ex.dwMinorVersion == min &&
        ex.dwBuildNumber == build && ex.wServicePackMajor == sp) {
        printf("PASS version lie %u.%u.%u sp%u\n", maj, min, build, sp);
        return 0;
    }
    printf("FAIL expected %u.%u.%u sp%u\n", maj, min, build, sp);
    return 1;
}
