/* rt_launch.exe - WinPriv+version guest launcher, our own code.
 *
 * Relevance: UE-V+NK arms+Wine Mono+fences, one
 * root/session/shell/profile. This is the in-guest applier that
 * makes appcompat plan lies real inside the target process:
 * WinPriv (registry/file/admin lies, target+descendants) has no
 * version switch, rt_versionlie.dll (../version-lie) has the
 * version lie but nothing loaded it into the target. This
 * launcher is that missing verb. Arm off NK; NK upstream
 * untouched; genuine DLLs untouched underneath.
 *
 * Usage:
 *   rt_launch [--winpriv <WinPrivCmd.exe>]
 *             [--winpriv-switch <arg>]...      (repeatable)
 *             [--version-lie <NAME>]           (or RT_SHIM_VERSION_LIE)
 *             [--dll <rt_versionlie.dll>]      (or RT_VERSIONLIE_DLL,
 *                                               default: beside rt_launch)
 *             [--winpriv-versionlie=fail|watch] (default fail)
 *             -- <target.exe> [args...]
 *   RT_WINPRIV_CMD supplies the WinPrivCmd path if --winpriv absent.
 *
 * Modes, stated exact:
 *  - No WinPriv: target created CREATE_SUSPENDED, rt_versionlie.dll
 *    injected (remote LoadLibraryA thread) and verified present in
 *    the target module list, only then resumed. No race: the
 *    target entry point has not run before the lie is installed.
 *  - WinPriv, no version-lie: WinPrivCmd [switches] target args,
 *    wait, propagate exit code. WinPriv applies its lies itself.
 *  - WinPriv + version-lie: WinPriv owns target creation and gives
 *    no PID contract in anything we have verified, so by DEFAULT
 *    this fails closed (exit 93, nothing launched) rather than
 *    run the target unlied and claim both applied.
 *    --winpriv-versionlie=watch opts into the unproven mechanism:
 *    launch WinPrivCmd, poll its descendant tree for the target
 *    exe name, inject rt_versionlie.dll into that descendant.
 *    UNPROVEN with real WinPriv (not in container; guest/PC step)
 *    and racy by construction: the target runs before injection,
 *    so version reads in its earliest startup can beat the lie.
 *    If no descendant is found/injected before WinPrivCmd exits
 *    or the watch timeout, WinPrivCmd (and the descendant, if
 *    found) is terminated and exit is 92 - never silent success.
 *  - Version-lie requested but DLL missing/uninjectable: target
 *    is not run (missing DLL is checked before any launch), or
 *    is terminated before resume. Nonzero exit, never unlied.
 *  - Unknown lie name: passed through; rt_versionlie.dll is inert
 *    for unknown names by its own contract. Launcher does not
 *    invent a version and does not second-guess the name.
 *  - Same-bitness only: LoadLibraryA address is taken from this
 *    process's kernel32 (system DLL bases are shared per boot for
 *    same-bitness processes). A Wow64 mismatch fails closed.
 *
 * Exit codes: target/WinPrivCmd exit code propagated verbatim.
 * Launcher's own failures: 90 usage, 91 dll/winpriv missing,
 * 92 injection failed, 93 winpriv+lie fail-closed, 94 create
 * failed. (A target may itself exit 90-94; stderr line says
 * which side produced the code.)
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <tlhelp32.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define EX_USAGE 90
#define EX_MISSING 91
#define EX_INJECT 92
#define EX_FAILCLOSED 93
#define EX_CREATE 94
#define WATCH_TIMEOUT_MS 10000

static const char *base_name(const char *p) {
    const char *b = p, *s;
    for (s = p; *s; s++)
        if (*s == '\\' || *s == '/') b = s + 1;
    return b;
}

static int file_exists(const char *p) {
    DWORD a = GetFileAttributesA(p);
    return a != INVALID_FILE_ATTRIBUTES && !(a & FILE_ATTRIBUTE_DIRECTORY);
}

/* Windows command-line quoting (CommandLineToArgvW rules). */
static char *quote_arg(const char *arg) {
    size_t len = strlen(arg), i, o = 0;
    int need = (len == 0);
    char *out;
    for (i = 0; i < len; i++)
        if (arg[i] == ' ' || arg[i] == '\t' || arg[i] == '"') need = 1;
    out = malloc(len * 2 + 3);
    if (!need) { memcpy(out, arg, len + 1); return out; }
    out[o++] = '"';
    for (i = 0; i < len; i++) {
        size_t bs = 0;
        while (i < len && arg[i] == '\\') { bs++; i++; }
        if (i == len) {           /* trailing backslashes double */
            while (bs--) { out[o++] = '\\'; out[o++] = '\\'; }
            break;
        }
        if (arg[i] == '"') {      /* backslashes before quote double */
            while (bs--) { out[o++] = '\\'; out[o++] = '\\'; }
            out[o++] = '\\'; out[o++] = '"';
        } else {
            while (bs--) out[o++] = '\\';
            out[o++] = arg[i];
        }
    }
    out[o++] = '"'; out[o] = '\0';
    return out;
}

static char *build_cmdline(char **argv, int argc) {
    size_t cap = 1, o = 0;
    char *out = malloc(1);
    int i;
    out[0] = '\0';
    for (i = 0; i < argc; i++) {
        char *q = quote_arg(argv[i]);
        size_t ql = strlen(q);
        if (cap < o + ql + 2) { cap = (o + ql + 2) * 2; out = realloc(out, cap); }
        if (i) out[o++] = ' ';
        memcpy(out + o, q, ql); o += ql; out[o] = '\0';
        free(q);
    }
    return out;
}

/* Is dll_base present in pid's module list? -1 = cannot snapshot. */
static int module_present(DWORD pid, const char *dll_base) {
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid);
    MODULEENTRY32 me;
    int found = 0;
    if (snap == INVALID_HANDLE_VALUE) return -1;
    me.dwSize = sizeof(me);
    if (Module32First(snap, &me)) {
        do {
            if (_stricmp(me.szModule, dll_base) == 0) { found = 1; break; }
        } while (Module32Next(snap, &me));
    }
    CloseHandle(snap);
    return found;
}

/* Inject dll_path into process hproc/pid via remote LoadLibraryA.
 * Returns 1 only if the DLL is verified in the module list. */
static int inject_dll(HANDLE hproc, DWORD pid, const char *dll_path) {
    SIZE_T n = strlen(dll_path) + 1;
    void *remote;
    HANDLE th;
    FARPROC loadlib;
    BOOL self_wow = FALSE, tgt_wow = FALSE;
    IsWow64Process(GetCurrentProcess(), &self_wow);
    if (!IsWow64Process(hproc, &tgt_wow) || self_wow != tgt_wow) {
        fprintf(stderr, "rt_launch: bitness mismatch (self wow64=%d target wow64=%d), fail closed\n",
                self_wow, tgt_wow);
        return 0;
    }
    loadlib = GetProcAddress(GetModuleHandleA("kernel32.dll"), "LoadLibraryA");
    if (!loadlib) return 0;
    remote = VirtualAllocEx(hproc, NULL, n, MEM_COMMIT | MEM_RESERVE,
                            PAGE_READWRITE);
    if (!remote) return 0;
    if (!WriteProcessMemory(hproc, remote, dll_path, n, NULL)) {
        VirtualFreeEx(hproc, remote, 0, MEM_RELEASE);
        return 0;
    }
    th = CreateRemoteThread(hproc, NULL, 0,
                            (LPTHREAD_START_ROUTINE)loadlib, remote, 0, NULL);
    if (!th) {
        VirtualFreeEx(hproc, remote, 0, MEM_RELEASE);
        return 0;
    }
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    VirtualFreeEx(hproc, remote, 0, MEM_RELEASE);
    /* LoadLibraryA's HMODULE truncates in the thread exit code on
     * x64, so verify by module list, not by exit code. */
    return module_present(pid, base_name(dll_path)) == 1;
}

static int wait_exit(HANDLE hproc) {
    DWORD code = 0;
    WaitForSingleObject(hproc, INFINITE);
    if (!GetExitCodeProcess(hproc, &code)) return EX_CREATE;
    return (int)code;
}

/* Find a descendant of root_pid whose exe base name matches.
 * Returns pid or 0. */
static DWORD find_descendant(DWORD root_pid, const char *exe_base) {
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    PROCESSENTRY32 pe;
    DWORD pids[4096], parents[4096];
    char names[4096][MAX_PATH];
    int count = 0, i, changed;
    char in_tree[4096];
    DWORD found = 0;
    if (snap == INVALID_HANDLE_VALUE) return 0;
    pe.dwSize = sizeof(pe);
    if (Process32First(snap, &pe)) {
        do {
            if (count < 4096) {
                pids[count] = pe.th32ProcessID;
                parents[count] = pe.th32ParentProcessID;
                strncpy(names[count], pe.szExeFile, MAX_PATH - 1);
                names[count][MAX_PATH - 1] = '\0';
                count++;
            }
        } while (Process32Next(snap, &pe));
    }
    CloseHandle(snap);
    memset(in_tree, 0, sizeof(in_tree));
    for (i = 0; i < count; i++)
        if (pids[i] == root_pid) in_tree[i] = 1;
    do {
        changed = 0;
        for (i = 0; i < count; i++) {
            int j;
            if (in_tree[i]) continue;
            for (j = 0; j < count; j++)
                if (in_tree[j] && parents[i] == pids[j]) {
                    in_tree[i] = 1; changed = 1; break;
                }
        }
    } while (changed);
    for (i = 0; i < count; i++)
        if (in_tree[i] && pids[i] != root_pid &&
            _stricmp(names[i], exe_base) == 0) { found = pids[i]; break; }
    return found;
}

int main(int argc, char **argv) {
    const char *winpriv = getenv("RT_WINPRIV_CMD");
    const char *lie = getenv("RT_SHIM_VERSION_LIE");
    const char *dll = getenv("RT_VERSIONLIE_DLL");
    const char *watch_mode = "fail";
    char *switches[64];
    int nswitches = 0, i, target_i = -1;
    char dll_default[MAX_PATH];
    char **cmd_argv;
    char *cmdline;
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    int lie_requested;

    for (i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--") == 0) { target_i = i + 1; break; }
        else if (strcmp(argv[i], "--winpriv") == 0 && i + 1 < argc)
            winpriv = argv[++i];
        else if (strcmp(argv[i], "--winpriv-switch") == 0 && i + 1 < argc &&
                 nswitches < 64)
            switches[nswitches++] = argv[++i];
        else if (strcmp(argv[i], "--version-lie") == 0 && i + 1 < argc)
            lie = argv[++i];
        else if (strcmp(argv[i], "--dll") == 0 && i + 1 < argc)
            dll = argv[++i];
        else if (strncmp(argv[i], "--winpriv-versionlie=", 21) == 0)
            watch_mode = argv[i] + 21;
        else {
            fprintf(stderr, "rt_launch: unknown/incomplete arg '%s'\n", argv[i]);
            return EX_USAGE;
        }
    }
    if (target_i < 0 || target_i >= argc) {
        fprintf(stderr, "usage: rt_launch [--winpriv <WinPrivCmd.exe>] "
                "[--winpriv-switch <arg>]... [--version-lie <NAME>] "
                "[--dll <rt_versionlie.dll>] "
                "[--winpriv-versionlie=fail|watch] -- <target.exe> [args...]\n");
        return EX_USAGE;
    }
    if (strcmp(watch_mode, "fail") != 0 && strcmp(watch_mode, "watch") != 0) {
        fprintf(stderr, "rt_launch: --winpriv-versionlie must be fail|watch\n");
        return EX_USAGE;
    }
    if (nswitches > 0 && (!winpriv || !*winpriv)) {
        fprintf(stderr, "rt_launch: --winpriv-switch without WinPrivCmd "
                "(--winpriv/RT_WINPRIV_CMD), fail closed\n");
        return EX_USAGE;
    }
    lie_requested = (lie && *lie);
    if (lie_requested)
        SetEnvironmentVariableA("RT_SHIM_VERSION_LIE", lie);

    if (winpriv && *winpriv && !file_exists(winpriv)) {
        fprintf(stderr, "rt_launch: WinPrivCmd '%s' not found, target not run\n",
                winpriv);
        return EX_MISSING;
    }
    if (lie_requested) {
        if (!dll || !*dll) {
            char self[MAX_PATH], *slash;
            GetModuleFileNameA(NULL, self, MAX_PATH);
            slash = strrchr(self, '\\');
            if (slash) *slash = '\0'; else strcpy(self, ".");
            snprintf(dll_default, MAX_PATH, "%s\\rt_versionlie.dll", self);
            dll = dll_default;
        }
        if (!file_exists(dll)) {
            fprintf(stderr, "rt_launch: version-lie '%s' requested but DLL "
                    "'%s' not found, target not run (fail closed)\n", lie, dll);
            return EX_MISSING;
        }
    }
    if (winpriv && *winpriv && lie_requested &&
        strcmp(watch_mode, "fail") == 0) {
        fprintf(stderr, "rt_launch: WinPriv + version-lie '%s': WinPriv owns "
                "target creation, no verified PID contract, so the DLL "
                "cannot be placed reliably; fail closed, nothing launched. "
                "Opt into the unproven descendant-watch with "
                "--winpriv-versionlie=watch\n", lie);
        return EX_FAILCLOSED;
    }

    memset(&si, 0, sizeof(si)); si.cb = sizeof(si);
    memset(&pi, 0, sizeof(pi));

    if (winpriv && *winpriv) {
        /* WinPrivCmd [switches] target [args...] */
        int n = 1 + nswitches + (argc - target_i), k = 0;
        cmd_argv = malloc(sizeof(char *) * n);
        cmd_argv[k++] = (char *)winpriv;
        for (i = 0; i < nswitches; i++) cmd_argv[k++] = switches[i];
        for (i = target_i; i < argc; i++) cmd_argv[k++] = argv[i];
        cmdline = build_cmdline(cmd_argv, n);
        if (!CreateProcessA(winpriv, cmdline, NULL, NULL, TRUE, 0,
                            NULL, NULL, &si, &pi)) {
            fprintf(stderr, "rt_launch: CreateProcess WinPrivCmd failed %lu\n",
                    GetLastError());
            return EX_CREATE;
        }
        if (lie_requested) { /* watch mode, unproven, see header */
            DWORD deadline = GetTickCount() + WATCH_TIMEOUT_MS;
            DWORD child = 0;
            int injected = 0;
            fprintf(stderr, "rt_launch: watch mode UNPROVEN with real "
                    "WinPriv; polling descendants of pid %lu for %s\n",
                    pi.dwProcessId, base_name(argv[target_i]));
            while ((LONG)(deadline - GetTickCount()) > 0) {
                if (WaitForSingleObject(pi.hProcess, 0) == WAIT_OBJECT_0)
                    break;
                child = find_descendant(pi.dwProcessId,
                                        base_name(argv[target_i]));
                if (child) {
                    HANDLE hc = OpenProcess(PROCESS_ALL_ACCESS, FALSE, child);
                    if (hc) {
                        injected = inject_dll(hc, child, dll);
                        CloseHandle(hc);
                    }
                    break;
                }
                Sleep(10);
            }
            if (!injected) {
                fprintf(stderr, "rt_launch: watch injection failed "
                        "(child pid %lu), terminating, not claiming lie\n",
                        child);
                if (child) {
                    HANDLE hc = OpenProcess(PROCESS_TERMINATE, FALSE, child);
                    if (hc) { TerminateProcess(hc, EX_INJECT); CloseHandle(hc); }
                }
                TerminateProcess(pi.hProcess, EX_INJECT);
                wait_exit(pi.hProcess);
                return EX_INJECT;
            }
            fprintf(stderr, "rt_launch: rt_versionlie.dll injected into "
                    "descendant pid %lu (watch mode, unproven)\n", child);
        }
        i = wait_exit(pi.hProcess);
        CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
        return i;
    }

    /* Direct: suspended create, inject if lie, then resume. */
    cmdline = build_cmdline(argv + target_i, argc - target_i);
    if (!CreateProcessA(NULL, cmdline, NULL, NULL, TRUE,
                        lie_requested ? CREATE_SUSPENDED : 0,
                        NULL, NULL, &si, &pi)) {
        fprintf(stderr, "rt_launch: CreateProcess target '%s' failed %lu\n",
                argv[target_i], GetLastError());
        return EX_CREATE;
    }
    if (lie_requested) {
        if (!inject_dll(pi.hProcess, pi.dwProcessId, dll)) {
            fprintf(stderr, "rt_launch: injection of '%s' into pid %lu "
                    "failed, terminating target before resume "
                    "(fail closed, not run unlied)\n", dll, pi.dwProcessId);
            TerminateProcess(pi.hProcess, EX_INJECT);
            wait_exit(pi.hProcess);
            CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
            return EX_INJECT;
        }
        fprintf(stderr, "rt_launch: rt_versionlie.dll injected into pid %lu, "
                "lie '%s', resuming\n", pi.dwProcessId, lie);
        ResumeThread(pi.hThread);
    }
    i = wait_exit(pi.hProcess);
    CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
    return i;
}
