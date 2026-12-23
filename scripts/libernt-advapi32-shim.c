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

/* LiberNT advapi32 also lacks EnumDynamicTimeZoneInformation;
   kernel32_test.exe snap fails 0xc0000139 before main
   (verified 2026-12-20). Enumerate Time Zones registry keys
   like Windows/Wine: ERROR_NO_MORE_ITEMS ends the loop. */
DWORD WINAPI EnumDynamicTimeZoneInformation(DWORD index,
                                            DYNAMIC_TIME_ZONE_INFORMATION *dtzi)
{
    HKEY zones, sub;
    WCHAR keyname[128];
    DWORD size, type;
    LSTATUS ret;
    struct { LONG bias; LONG std_bias; LONG dlt_bias;
             SYSTEMTIME std_date; SYSTEMTIME dlt_date; } tzi;
    if (!dtzi) return ERROR_INVALID_PARAMETER;
    ret = RegOpenKeyExW(HKEY_LOCAL_MACHINE,
        L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones",
        0, KEY_ENUMERATE_SUB_KEYS, &zones);
    if (ret) return ret;
    size = sizeof(keyname) / sizeof(WCHAR);
    ret = RegEnumKeyExW(zones, index, keyname, &size, NULL, NULL, NULL, NULL);
    RegCloseKey(zones);
    if (ret) return ret;
    {
        WCHAR path[512];
        lstrcpyW(path, L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones\\");
        lstrcatW(path, keyname);
        ret = RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, 0, KEY_QUERY_VALUE, &sub);
    }
    if (ret) return ret;
    memset(dtzi, 0, sizeof(*dtzi));
    lstrcpynW(dtzi->TimeZoneKeyName, keyname, 128);
    size = sizeof(dtzi->StandardName);
    RegQueryValueExW(sub, L"Std", NULL, &type, (BYTE *)dtzi->StandardName, &size);
    size = sizeof(dtzi->DaylightName);
    RegQueryValueExW(sub, L"Dlt", NULL, &type, (BYTE *)dtzi->DaylightName, &size);
    size = sizeof(tzi);
    if (RegQueryValueExW(sub, L"TZI", NULL, &type, (BYTE *)&tzi, &size) == ERROR_SUCCESS
        && size >= sizeof(tzi)) {
        dtzi->Bias = tzi.bias;
        dtzi->StandardBias = tzi.std_bias;
        dtzi->DaylightBias = tzi.dlt_bias;
        dtzi->StandardDate = tzi.std_date;
        dtzi->DaylightDate = tzi.dlt_date;
    }
    dtzi->DynamicDaylightTimeDisabled = FALSE;
    RegCloseKey(sub);
    return ERROR_SUCCESS;
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID reserved)
{
    (void)inst; (void)reason; (void)reserved;
    return TRUE;
}
