// Extended test: GetModuleFileNameW (NULL module = this image) + FindFirstFileW.
// Freestanding, NO CRT. Entry point is `entry`.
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
__declspec(dllimport) DWORD __stdcall GetModuleFileNameW(HANDLE hModule, WCHAR *lpFilename, DWORD nSize);

static char outbuf[2048];
static int outlen = 0;
static void putc2(char c) { if (outlen < 2040) outbuf[outlen++] = c; }
static void puts2(const char *s) { while (*s) putc2(*s++); }
static void putu32(DWORD v) {
    char tmp[12]; int n = 0;
    if (v == 0) { putc2('0'); return; }
    while (v > 0) { tmp[n++] = (char)('0' + (v % 10)); v /= 10; }
    while (n > 0) putc2(tmp[--n]);
}
static void puthex(ULONGLONG v) {
    char tmp[20]; int n = 0;
    puts2("0x");
    if (v == 0) { putc2('0'); return; }
    while (v > 0) { DWORD d = (DWORD)(v & 0xF); tmp[n++] = (char)(d < 10 ? '0' + d : 'a' + (d - 10)); v >>= 4; }
    while (n > 0) putc2(tmp[--n]);
}
static void putwname(const WCHAR *w) {
    while (*w && outlen < 2000) { WCHAR c = *w++; putc2(c < 0x80 ? (char)c : '?'); }
}
static void flush(void) {
    DWORD n = 0; HANDLE h = GetStdHandle((DWORD)-11);
    WriteFile(h, outbuf, (DWORD)outlen, &n, 0); outlen = 0;
}

DWORD entry(void) {
    WIN32_FIND_DATAW fd;
    WCHAR modpath[260];
    int fail = 0;
    int count = 0;

    // GetModuleFileNameW(NULL) = this image's path. Must be non-zero,
    // null-terminated.
    DWORD n = GetModuleFileNameW((HANDLE)0, modpath, 260);
    if (n == 0) {
        puts2("FAIL: GetModuleFileNameW returned 0 err=");
        putu32(GetLastError());
        puts2("\r\n");
        fail = 1;
    } else {
        puts2("OK: GetModuleFileNameW len=");
        putu32(n);
        puts2(" path=");
        putwname(modpath);
        // null-termination check: char at index n must be 0.
        puts2(" nulterm=");
        putu32((DWORD)(modpath[n] == 0 ? 1 : 0));
        puts2("\r\n");
        if (modpath[n] != 0) fail = 1;
    }
    // FindFirstFileW on a real dir.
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
        puts2("\r\n");
        count = 1;
        int i;
        for (i = 0; i < 2; i++) {
            if (FindNextFileW(h, &fd)) { count++; }
            else break;
        }
        BOOL closed = FindClose(h);
        puts2("OK: FindClose=");
        putu32((DWORD)closed);
        puts2(" count=");
        putu32((DWORD)count);
        puts2("\r\n");
        if (!closed || count < 2) fail = 1;
    }
    // Bad dir: INVALID + err 2.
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
    puts2(fail ? "RESULT: FAIL\r\n" : "RESULT: PASS\r\n");
    flush();
    return fail ? 1 : 0;
}
