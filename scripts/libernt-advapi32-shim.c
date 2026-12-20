/* RustyTree LiberNT win32k arm shim.
   LiberNT advapi32.dll lacks InitiateShutdownW; Open-Shell
   StartMenuDLL.dll import snap fails 0xc0000139 without it
   (verified 2026-12-20, only missing named import).
   The generated advapi32.def forwards every LiberNT export to
   advapi32_real.dll; this file answers shutdown honestly:
   not supported in the Linux userspace arm. No fake success. */
#include <windows.h>

DWORD WINAPI InitiateShutdownW(LPWSTR machine, LPWSTR message,
                               DWORD timeout, DWORD flags, DWORD reason)
{
    (void)machine; (void)message; (void)timeout;
    (void)flags; (void)reason;
    return ERROR_NOT_SUPPORTED;
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID reserved)
{
    (void)inst; (void)reason; (void)reserved;
    return TRUE;
}
