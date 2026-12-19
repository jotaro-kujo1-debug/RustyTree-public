typedef unsigned long DWORD;
typedef void *HANDLE;
typedef int BOOL;
__declspec(dllimport) BOOL __stdcall WriteFile(HANDLE hFile, const void *lpBuffer, DWORD nNumberOfBytesToWrite, DWORD *lpNumberOfBytesWritten, void *lpOverlapped);
DWORD entry(void) {
    const char msg[] = "Hello fd1 direct!\r\n";
    DWORD n = 0;
    WriteFile((HANDLE)1, msg, sizeof(msg) - 1, &n, 0);
    return 0;
}
