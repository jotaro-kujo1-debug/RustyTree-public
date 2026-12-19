// Freestanding test PE for FindFirstFileW/FindNextFileW/FindClose (real).
// NO CRT. Imports only KERNEL32.dll. Entry point is `entry`.
// Prints via WriteFile to stdout. Returns 0 on PASS, 1 on FAIL.
typedef unsigned long DWORD;
typedef void *HANDLE;
typedef int BOOL;
typedef unsigned short WCHAR;
typedef long long LONGLONG;
typedef unsigned long long ULONGLONG;

typedef struct {
    DWORD dwFileAttributes;
    LONGLONG ftCreationTime;
    LONGLONG ftLastAccessTime;
    LONGLONG ftLastWriteTime;
    DWORD nFileSizeHigh;
    DWORD nFileSizeLow;
    DWORD dwReserved0;
    DWORD dwReserved1;
    WCHAR cFileName[260];
    WCHAR cAlternateFileName[14];
} WIN32_FIND_DATAW;

__declspec(dllimport) HANDLE __stdcall GetStdHandle(DWORD nStdHandle);
__declspec(dllimport) BOOL __stdcall WriteFile(HANDLE hFile, const void *lpBuffer, DWORD nNumberOfBytesToWrite, DWORD *lpNumberOfBytesWritten, void *lpOverlapped);
__declspec(dllimport) HANDLE __stdcall FindFirstFileW(const WCHAR *lpFileName, WIN32_FIND_DATAW *lpFindFileData);
__declspec(dllimport) BOOL __stdcall FindNextFileW(HANDLE hFindFile, WIN32_FIND_DATAW *lpFindFileData);
__declspec(dllimport) BOOL __stdcall FindClose(HANDLE hFindFile);
__declspec(dllimport) DWORD __stdcall GetLastError(void);

static char outbuf[2048];
static int outlen = 0;

static void putc2(char c) {
    if (outlen < 2040) outbuf[outlen++] = c;
}
static void puts2(const char *s) {
    while (*s) putc2(*s++);
}
static void putu32(DWORD v) {
    char tmp[12];
    int n = 0;
    if (v == 0) { putc2('0'); return; }
    while (v > 0) { tmp[n++] = (char)('0' + (v % 10)); v /= 10; }
    while (n > 0) putc2(tmp[--n]);
}
static void puthex(ULONGLONG v) {
    char tmp[20];
    int n = 0;
    puts2("0x");
    if (v == 0) { putc2('0'); return; }
    while (v > 0) {
        DWORD d = (DWORD)(v & 0xF);
        tmp[n++] = (char)(d < 10 ? '0' + d : 'a' + (d - 10));
        v >>= 4;
    }
    while (n > 0) putc2(tmp[--n]);
}
static void putwname(const WCHAR *w) {
    // ASCII-only copy of a UTF-16 name.
    while (*w && outlen < 2000) {
        WCHAR c = *w++;
        putc2(c < 0x80 ? (char)c : '?');
    }
}
static void flush(void) {
    DWORD n = 0;
    HANDLE h = GetStdHandle((DWORD)-11);
    WriteFile(h, outbuf, (DWORD)outlen, &n, 0);
    outlen = 0;
}

DWORD entry(void) {
    WIN32_FIND_DATAW fd;
    int count = 0;
    int fail = 0;

    // 1. Real directory with a wildcard: must return a valid handle.
    HANDLE h = FindFirstFileW(L"C:\\Windows\\System32\\*.exe", &fd);
    if (h == (HANDLE)(ULONGLONG)-1) {
        puts2("FAIL: FindFirstFileW *.exe INVALID err=");
        putu32(GetLastError());
        puts2("\r\n");
        fail = 1;
    } else {
        puts2("OK: FindFirstFileW handle=");
        puthex((ULONGLONG)h);
        puts2(" first=");
        putwname(fd.cFileName);
        puts2(" size=");
        putu32(fd.nFileSizeLow);
        puts2("\r\n");
        count = 1;
        // 2. Enumerate a few more.
        int i;
        for (i = 0; i < 3; i++) {
            if (FindNextFileW(h, &fd)) {
                puts2("OK: FindNextFileW #");
                putu32((DWORD)(i + 2));
                puts2(" = ");
                putwname(fd.cFileName);
                puts2("\r\n");
                count++;
            } else {
                puts2("INFO: FindNextFileW stop err=");
                putu32(GetLastError());
                puts2("\r\n");
                break;
            }
        }
        // 3. Close.
        BOOL closed = FindClose(h);
        puts2("OK: FindClose=");
        putu32((DWORD)closed);
        puts2("\r\n");
        if (!closed) fail = 1;
    }
    // 4. Non-existent directory: must be INVALID_HANDLE_VALUE, err 2.
    HANDLE h2 = FindFirstFileW(L"C:\\NoSuchDirXYZ\\*.exe", &fd);
    if (h2 == (HANDLE)(ULONGLONG)-1) {
        puts2("OK: FindFirstFileW bad-dir INVALID err=");
        putu32(GetLastError());
        puts2("\r\n");
    } else {
        puts2("FAIL: FindFirstFileW bad-dir returned a handle\r\n");
        FindClose(h2);
        fail = 1;
    }
    puts2("RESULT: count=");
    putu32((DWORD)count);
    puts2(fail ? " FAIL\r\n" : " PASS\r\n");
    flush();
    return fail ? 1 : 0;
}
