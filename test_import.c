// Freestanding test PE: NO CRT, NO ucrtbase/msvcrt. Imports only
// GetStdHandle + WriteFile from KERNEL32.dll and prints a line.
// Entry point is , called directly by nanokrnl; returning 0
// exits the process with code 0.
typedef unsigned long DWORD;
typedef void *HANDLE;
typedef int BOOL;
__declspec(dllimport) HANDLE __stdcall GetStdHandle(DWORD nStdHandle);
__declspec(dllimport) BOOL __stdcall WriteFile(HANDLE hFile, const void *lpBuffer, DWORD nNumberOfBytesToWrite, DWORD *lpNumberOfBytesWritten, void *lpOverlapped);
DWORD entry(void) {
    const char msg[] = "Hello from imported KERNEL32!\r\n";
    DWORD n = 0;
    HANDLE h = GetStdHandle((DWORD)-11);
    WriteFile(h, msg, sizeof(msg) - 1, &n, 0);
    return 0;
}
