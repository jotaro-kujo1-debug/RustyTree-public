/* Test stand-in ONLY: spawns argv[1] with argv[2..], waits,
 * propagates exit code. This is NOT WinPriv and proves nothing
 * about WinPriv; it only exercises rt_launch's descendant-watch
 * injection mechanism against a generic parent that owns target
 * creation, the shape WinPriv has. Real WinPriv run is a
 * guest/PC step, still unproven. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    char cmd[4096] = "";
    int i;
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    DWORD code = 0;
    if (argc < 2) return 2;
    /* Skip leading /switch args like WinPrivCmd would consume. */
    i = 1;
    while (i < argc && argv[i][0] == '/') i++;
    if (i >= argc) return 2;
    for (; i < argc; i++) {
        if (cmd[0]) strcat(cmd, " ");
        strcat(cmd, argv[i]);
    }
    memset(&si, 0, sizeof(si)); si.cb = sizeof(si);
    if (!CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("spawn_parent: CreateProcess '%s' failed %lu\n", cmd, GetLastError());
        return 1;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    return (int)code;
}
