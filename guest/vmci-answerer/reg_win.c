/* reg_win.c — services 1/2/80 answered by the real guest registry.
 * Query is KEY_READ; set creates/opens the key (KEY_SET_VALUE)
 * and RegSetValueEx — the guest NT registry is the truth. */
#include "reg_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <string.h>

static HKEY hive_key(enum seat_hive hive)
{
    switch (hive) {
    case SEAT_HIVE_HKCU: return HKEY_CURRENT_USER;
    case SEAT_HIVE_HKCR: return HKEY_CLASSES_ROOT;
    case SEAT_HIVE_HKU:  return HKEY_USERS;
    case SEAT_HIVE_HKLM:
    default:             return HKEY_LOCAL_MACHINE;
    }
}

int32_t reg_win_lookup(void *ctx, enum seat_hive hive,
                       const char *subkey, const char *value_name,
                       uint8_t *out, size_t out_cap, size_t *out_len)
{
    HKEY key;
    DWORD type = 0, size;
    LONG rc;
    (void)ctx;
    *out_len = 0;

    rc = RegOpenKeyExA(hive_key(hive), subkey, 0, KEY_READ, &key);
    if (rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND)
        return STATUS_OBJECT_NAME_NOT_FOUND;
    if (rc != ERROR_SUCCESS)
        return STATUS_INVALID_PARAMETER;

    size = (DWORD)out_cap;
    rc = RegQueryValueExA(key, value_name, NULL, &type, out, &size);
    RegCloseKey(key);
    if (rc == ERROR_MORE_DATA) {
        *out_len = size;
        return STATUS_BUFFER_TOO_SMALL;
    }
    if (rc == ERROR_FILE_NOT_FOUND)
        return STATUS_OBJECT_NAME_NOT_FOUND;
    if (rc != ERROR_SUCCESS)
        return STATUS_INVALID_PARAMETER;

    /* String values: strip the trailing NUL so the host gets the
     * plain bytes its test shape expects ("10.0.19045"). Other
     * types (DWORD, BINARY, ...) go back raw. */
    if ((type == REG_SZ || type == REG_EXPAND_SZ) &&
        size > 0 && out[size - 1] == 0)
        size--;
    *out_len = size;
    return STATUS_OK;
}

int32_t reg_win_set(void *ctx, enum seat_hive hive,
                    const char *subkey, const char *value_name,
                    uint32_t type, const uint8_t *data,
                    size_t data_len)
{
    HKEY key;
    LONG rc;
    (void)ctx;
    rc = RegCreateKeyExA(hive_key(hive), subkey, 0, NULL,
                         REG_OPTION_NON_VOLATILE, KEY_SET_VALUE,
                         NULL, &key, NULL);
    if (rc == ERROR_ACCESS_DENIED)
        return (int32_t)0xC0000022u; /* STATUS_ACCESS_DENIED */
    if (rc != ERROR_SUCCESS)
        return STATUS_INVALID_PARAMETER;
    rc = RegSetValueExA(key, value_name, 0, (DWORD)type, data,
                        (DWORD)data_len);
    RegCloseKey(key);
    if (rc == ERROR_ACCESS_DENIED)
        return (int32_t)0xC0000022u;
    if (rc != ERROR_SUCCESS)
        return STATUS_INVALID_PARAMETER;
    return STATUS_OK;
}

/* Service 80: one subkey/value entry at index, real guest
 * registry (RegEnumKeyExA / RegEnumValueA). Key opened per
 * entry: enumeration is a capture walk, not a hot path, and
 * no handle state crosses frames. Value data is verbatim
 * (string NUL kept) so UE-V capture round-trips types. */
int32_t reg_win_enum(void *ctx, enum seat_hive hive,
                     const char *subkey, uint32_t kind,
                     uint32_t index, char *name, size_t name_cap,
                     size_t *name_len, uint32_t *type,
                     uint8_t *data, size_t data_cap,
                     size_t *data_len)
{
    HKEY key;
    LONG rc;
    DWORD nlen, dlen, dtype = 0;
    int root = subkey[0] == '\0';
    (void)ctx;
    *name_len = 0;
    *data_len = 0;
    *type = 0;
    if (root) {
        key = hive_key(hive);
    } else {
        rc = RegOpenKeyExA(hive_key(hive), subkey, 0, KEY_READ, &key);
        if (rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND)
            return STATUS_OBJECT_NAME_NOT_FOUND;
        if (rc == ERROR_ACCESS_DENIED)
            return (int32_t)0xC0000022u; /* STATUS_ACCESS_DENIED */
        if (rc != ERROR_SUCCESS)
            return STATUS_INVALID_PARAMETER;
    }
    nlen = (DWORD)name_cap + 1; /* room for NUL the API writes */
    if (kind == SEAT_REG_ENUM_SUBKEYS) {
        rc = RegEnumKeyExA(key, index, name, &nlen, NULL, NULL,
                           NULL, NULL);
        dlen = 0;
    } else {
        dlen = (DWORD)data_cap;
        rc = RegEnumValueA(key, index, name, &nlen, NULL, &dtype,
                           data, &dlen);
    }
    if (!root)
        RegCloseKey(key);
    if (rc == ERROR_NO_MORE_ITEMS)
        return STATUS_NO_MORE_ENTRIES;
    if (rc == ERROR_MORE_DATA)
        return STATUS_BUFFER_TOO_SMALL;
    if (rc == ERROR_ACCESS_DENIED)
        return (int32_t)0xC0000022u;
    if (rc != ERROR_SUCCESS)
        return STATUS_INVALID_PARAMETER;
    *name_len = nlen;
    *type = (uint32_t)dtype;
    *data_len = kind == SEAT_REG_ENUM_VALUES ? dlen : 0;
    return STATUS_OK;
}
