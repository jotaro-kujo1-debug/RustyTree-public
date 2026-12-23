/* file_win.c — real Win32 file ops for seat services 20-23.
 * Guest NT kernel / NTFS is the filesystem manager; host asks.
 * Path was validated by seat_core (drive-absolute, no "..").
 * See file_win.h for the two-table symbiosis design. */
#include "file_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define STATUS_ACCESS_DENIED ((int32_t)0xC0000022u)
#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)

static int32_t map_err(DWORD e)
{
    switch (e) {
    case ERROR_FILE_NOT_FOUND:
    case ERROR_PATH_NOT_FOUND:
    case ERROR_INVALID_NAME:
        return STATUS_OBJECT_NAME_NOT_FOUND;
    case ERROR_ACCESS_DENIED:
    case ERROR_SHARING_VIOLATION:
    case ERROR_LOCK_VIOLATION:
        return STATUS_ACCESS_DENIED;
    default:
        return STATUS_UNSUCCESSFUL;
    }
}

static void put_u32le(uint8_t *p, uint32_t v)
{
    p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8);
    p[2] = (uint8_t)(v >> 16); p[3] = (uint8_t)(v >> 24);
}
static void put_u64le(uint8_t *p, uint64_t v)
{
    put_u32le(p, (uint32_t)v);
    put_u32le(p + 4, (uint32_t)(v >> 32));
}

static int32_t op_list(const char *path, uint8_t *out, size_t out_cap,
                       size_t *out_len)
{
    /* "<dir>\*" search; lines name<TAB>size<TAB>is_dir\n.
     * Oversize directory fails closed, never a partial list
     * the host could mistake for complete (same rule as 71). */
    char pattern[SEAT_MAX_FILE_PATH + 3];
    WIN32_FIND_DATAA fd;
    HANDLE h;
    size_t n = 0;
    size_t plen = strlen(path);
    if (plen > 0 && path[plen - 1] == '\\')
        snprintf(pattern, sizeof(pattern), "%s*", path);
    else
        snprintf(pattern, sizeof(pattern), "%s\\*", path);
    h = FindFirstFileA(pattern, &fd);
    if (h == INVALID_HANDLE_VALUE)
        return map_err(GetLastError());
    do {
        char line[MAX_PATH + 64];
        int ll;
        if (strcmp(fd.cFileName, ".") == 0 ||
            strcmp(fd.cFileName, "..") == 0)
            continue;
        ll = snprintf(line, sizeof(line), "%s\t%llu\t%u\n",
                      fd.cFileName,
                      (unsigned long long)
                          (((uint64_t)fd.nFileSizeHigh << 32) |
                           fd.nFileSizeLow),
                      (fd.dwFileAttributes &
                       FILE_ATTRIBUTE_DIRECTORY) ? 1u : 0u);
        if (ll < 0 || (size_t)ll >= sizeof(line) ||
            n + (size_t)ll > out_cap) {
            FindClose(h);
            *out_len = 0;
            return STATUS_BUFFER_TOO_SMALL;
        }
        memcpy(out + n, line, (size_t)ll);
        n += (size_t)ll;
    } while (FindNextFileA(h, &fd));
    FindClose(h);
    *out_len = n;
    return STATUS_OK;
}

static int32_t op_stat(const char *path, uint8_t *out, size_t out_cap,
                       size_t *out_len)
{
    /* Response 24 bytes: size u64, mtime FILETIME u64,
     * attrs u32, is_dir u32. */
    WIN32_FILE_ATTRIBUTE_DATA ad;
    uint64_t size;
    if (out_cap < 24)
        return STATUS_BUFFER_TOO_SMALL;
    if (!GetFileAttributesExA(path, GetFileExInfoStandard, &ad))
        return map_err(GetLastError());
    size = ((uint64_t)ad.nFileSizeHigh << 32) | ad.nFileSizeLow;
    put_u64le(out, size);
    put_u64le(out + 8,
              ((uint64_t)ad.ftLastWriteTime.dwHighDateTime << 32) |
                  ad.ftLastWriteTime.dwLowDateTime);
    put_u32le(out + 16, ad.dwFileAttributes);
    put_u32le(out + 20,
              (ad.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ? 1u : 0u);
    *out_len = 24;
    return STATUS_OK;
}

static int32_t op_read(const struct seat_file_op *op, uint8_t *out,
                       size_t out_cap, size_t *out_len)
{
    HANDLE h = CreateFileA(op->path, GENERIC_READ,
                           FILE_SHARE_READ | FILE_SHARE_WRITE |
                               FILE_SHARE_DELETE,
                           NULL, OPEN_EXISTING,
                           FILE_ATTRIBUTE_NORMAL, NULL);
    LARGE_INTEGER off;
    DWORD got = 0;
    uint32_t want = op->length;
    if (h == INVALID_HANDLE_VALUE)
        return map_err(GetLastError());
    if (want > out_cap)
        want = (uint32_t)out_cap;
    off.QuadPart = (LONGLONG)op->offset;
    if (!SetFilePointerEx(h, off, NULL, FILE_BEGIN) ||
        !ReadFile(h, out, want, &got, NULL)) {
        DWORD e = GetLastError();
        CloseHandle(h);
        return map_err(e);
    }
    CloseHandle(h);
    *out_len = got; /* short read at EOF is honest, not padded */
    return STATUS_OK;
}

static int32_t op_write(const struct seat_file_op *op, uint8_t *out,
                        size_t out_cap, size_t *out_len)
{
    /* Flags bit0 = create/truncate first (offset must then be
     * where writing starts, normally 0); without it the file
     * must exist. Response: written u32 LE. */
    HANDLE h;
    LARGE_INTEGER off;
    DWORD wrote = 0;
    if (out_cap < 4)
        return STATUS_BUFFER_TOO_SMALL;
    h = CreateFileA(op->path, GENERIC_WRITE, FILE_SHARE_READ, NULL,
                    (op->flags & SEAT_FILE_FLAG_CREATE)
                        ? CREATE_ALWAYS
                        : OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL, NULL);
    if (h == INVALID_HANDLE_VALUE)
        return map_err(GetLastError());
    off.QuadPart = (LONGLONG)op->offset;
    if (!SetFilePointerEx(h, off, NULL, FILE_BEGIN) ||
        !WriteFile(h, op->data, (DWORD)op->data_len, &wrote, NULL) ||
        wrote != op->data_len) {
        DWORD e = GetLastError();
        CloseHandle(h);
        return wrote != op->data_len && e == ERROR_SUCCESS
                   ? STATUS_UNSUCCESSFUL
                   : map_err(e);
    }
    CloseHandle(h);
    put_u32le(out, wrote);
    *out_len = 4;
    return STATUS_OK;
}

int32_t file_win_op(void *ctx, const struct seat_file_op *op,
                    uint8_t *out, size_t out_cap, size_t *out_len)
{
    (void)ctx;
    *out_len = 0;
    switch (op->kind) {
    case SEAT_FILE_LIST: return op_list(op->path, out, out_cap, out_len);
    case SEAT_FILE_STAT: return op_stat(op->path, out, out_cap, out_len);
    case SEAT_FILE_READ: return op_read(op, out, out_cap, out_len);
    case SEAT_FILE_WRITE: return op_write(op, out, out_cap, out_len);
    default: return STATUS_NOT_IMPLEMENTED;
    }
}
