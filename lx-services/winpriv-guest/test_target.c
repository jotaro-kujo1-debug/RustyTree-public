/* Proof target: prints version answers, loads nothing itself.
 * If rt_versionlie.dll answers differ, the launcher injected it.
 * --exit N sets the process exit code (propagation check). */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef LONG (WINAPI *RtlGetVersion_t)(PRTL_OSVERSIONINFOW);

int main(int argc, char **argv) {
    OSVERSIONINFOEXW ex;
    RTL_OSVERSIONINFOEXW rex;
    RtlGetVersion_t rtl;
    int i, code = 0;
    for (i = 1; i + 1 < argc; i++) {
        if (strcmp(argv[i], "--exit") == 0) code = atoi(argv[i + 1]);
        /* Models an app that reads version after startup; used by
         * the descendant-watch test. Does not make watch race-free. */
        if (strcmp(argv[i], "--sleep-ms") == 0) Sleep(atoi(argv[i + 1]));
    }
    /* Resolved after --sleep-ms: models an app resolving version
     * entry points after startup. A pointer resolved BEFORE
     * watch-mode injection keeps the real answer (observed:
     * RtlGetVersion=10.0.19045 while GetVersionExW lied) - that
     * is a stated watch-mode limit, not hidden. */
    rtl = (RtlGetVersion_t)GetProcAddress(
        GetModuleHandleA("ntdll.dll"), "RtlGetVersion");
    memset(&ex, 0, sizeof(ex));
    ex.dwOSVersionInfoSize = sizeof(ex);
    GetVersionExW((LPOSVERSIONINFOW)&ex);
    memset(&rex, 0, sizeof(rex));
    rex.dwOSVersionInfoSize = sizeof(rex);
    if (rtl) rtl((PRTL_OSVERSIONINFOW)&rex);
    printf("target GetVersionExW=%lu.%lu.%lu sp%u RtlGetVersion=%lu.%lu.%lu sp%u exit=%d\n",
           ex.dwMajorVersion, ex.dwMinorVersion, ex.dwBuildNumber,
           ex.wServicePackMajor,
           rex.dwMajorVersion, rex.dwMinorVersion, rex.dwBuildNumber,
           rex.wServicePackMajor, code);
    fflush(stdout);
    return code;
}
