/* spawn_win.c — service 5 create-process, real guest spawn.
 *
 * CreateProcessA with a zeroed STARTUPINFO: the child inherits
 * the answerer's session/desktop (the logged-in guest session,
 * which is where WinApps per-app windows live). Handles are
 * closed immediately — the answerer does not wait on or own the
 * child. Response data is the new pid as decimal text.
 *
 * Win32 errors map to NTSTATUS: file/path not found ->
 * STATUS_OBJECT_NAME_NOT_FOUND, access denied ->
 * STATUS_ACCESS_DENIED, anything else STATUS_UNSUCCESSFUL.
 * Nothing is reported half-spawned: error = no pid text.
 */
#include "spawn_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)
#define STATUS_ACCESS_DENIED ((int32_t)0xC0000022u)

int32_t spawn_win_process(void *ctx, char *cmdline,
                          uint8_t *out, size_t out_cap,
                          size_t *out_len)
{
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    char pid_text[16];
    int n;

    (void)ctx;
    *out_len = 0;
    memset(&si, 0, sizeof(si));
    si.cb = sizeof(si);
    memset(&pi, 0, sizeof(pi));

    if (!CreateProcessA(NULL, cmdline, NULL, NULL, FALSE, 0,
                        NULL, NULL, &si, &pi)) {
        DWORD err = GetLastError();
        fprintf(stderr, "CreateProcessA failed: %lu\n", err);
        fflush(stderr);
        if (err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND)
            return STATUS_OBJECT_NAME_NOT_FOUND;
        if (err == ERROR_ACCESS_DENIED)
            return STATUS_ACCESS_DENIED;
        return STATUS_UNSUCCESSFUL;
    }

    n = snprintf(pid_text, sizeof(pid_text), "%lu",
                 (unsigned long)pi.dwProcessId);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    if (n < 0 || (size_t)n >= sizeof(pid_text) || (size_t)n > out_cap)
        return STATUS_BUFFER_TOO_SMALL;
    memcpy(out, pid_text, (size_t)n);
    *out_len = (size_t)n;
    printf("spawned pid %s: %s\n", pid_text, cmdline);
    fflush(stdout);
    return STATUS_OK;
}
