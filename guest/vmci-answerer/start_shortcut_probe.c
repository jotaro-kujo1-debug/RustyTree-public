/* start_shortcut_probe.c — test fixture: write one
 * real .lnk into the user Start Menu Programs folder
 * (CSIDL_PROGRAMS) via IShellLinkA/IPersistFile, so
 * the shell agent launch enumeration has a genuine
 * shortcut to resolve under Wine. Container proof
 * only, membrane established=false; never run in a
 * real guest.
 * Usage: start_shortcut_probe <name> <target> [args]
 * Prints the .lnk path written. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv)
{
    char dir[MAX_PATH], path[MAX_PATH];
    WCHAR wide[MAX_PATH];
    IShellLinkA *link = NULL;
    IPersistFile *file = NULL;
    int rc = 1;

    if (argc < 3 || argc > 4) {
        fprintf(stderr,
                "usage: %s <name> <target> [args]\n",
                argv[0]);
        return 2;
    }
    if (FAILED(CoInitializeEx(NULL,
                              COINIT_APARTMENTTHREADED)))
        return 1;
    if (SHGetFolderPathA(NULL, CSIDL_PROGRAMS, NULL,
                         SHGFP_TYPE_CURRENT, dir) != S_OK)
        goto out;
    if (snprintf(path, sizeof(path), "%s\\%s.lnk", dir,
                 argv[1]) >= (int)sizeof(path))
        goto out;
    if (CoCreateInstance(&CLSID_ShellLink, NULL,
                         CLSCTX_INPROC_SERVER,
                         &IID_IShellLinkA,
                         (void **)&link) != S_OK)
        goto out;
    if (link->lpVtbl->SetPath(link, argv[2]) != S_OK)
        goto out;
    if (argc == 4 &&
        link->lpVtbl->SetArguments(link, argv[3]) != S_OK)
        goto out;
    if (link->lpVtbl->QueryInterface(
            link, &IID_IPersistFile,
            (void **)&file) != S_OK)
        goto out;
    if (MultiByteToWideChar(CP_ACP, 0, path, -1, wide,
                            MAX_PATH) == 0)
        goto out;
    if (file->lpVtbl->Save(file, wide, TRUE) != S_OK)
        goto out;
    printf("shortcut written %s -> %s established=false\n",
           path, argv[2]);
    fflush(stdout);
    rc = 0;
out:
    if (file)
        file->lpVtbl->Release(file);
    if (link)
        link->lpVtbl->Release(link);
    CoUninitialize();
    return rc;
}
