typedef unsigned long DWORD;
typedef void *HANDLE;
typedef int BOOL;
__declspec(dllimport) HANDLE __stdcall GetStdHandle(DWORD nStdHandle);
__declspec(dllimport) BOOL __stdcall WriteFile(HANDLE hFile, const void *lpBuffer, DWORD nNumberOfBytesToWrite, DWORD *lpNumberOfBytesWritten, void *lpOverlapped);
DWORD entry(void) {
    DWORD n = 0;
    HANDLE h = GetStdHandle((DWORD)-11);
    if (h == (HANDLE)1) {
        const char m[] = "GSH returned 1\r\n";
        WriteFile((HANDLE)1, m, sizeof(m) - 1, &n, 0);
    } else if (h == (HANDLE)-1) {
        const char m[] = "GSH returned INVALID\r\n";
        WriteFile((HANDLE)1, m, sizeof(m) - 1, &n, 0);
    } else if (h == (HANDLE)0) {
        const char m[] = "GSH returned 0\r\n";
        WriteFile((HANDLE)1, m, sizeof(m) - 1, &n, 0);
    } else {
        const char m[] = "GSH returned other\r\n";
        WriteFile((HANDLE)1, m, sizeof(m) - 1, &n, 0);
    }
    return 0;
}
