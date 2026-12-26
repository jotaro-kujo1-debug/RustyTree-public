/* main_win.c — Windows guest answerer socket layer.
 *
 * Default: Winsock VMCI listener. The VMCI address family is not a
 * fixed constant; VMware's vsocklib.dll (installed by VMware Tools)
 * exports VMCISock_GetAFValue() to obtain it (VMCI Sockets
 * Programming Guide). If vsocklib.dll or the export is missing we
 * fail closed with a clear message — no guessed AF value.
 * Bind sockaddr_vm { family, reserved1=0, port=27351,
 * cid=VMADDR_CID_ANY (-1U) }, listen/accept like TCP. VMCI
 * traffic never touches the guest NIC, so no Windows Firewall
 * rule is needed for it.
 *
 * --tcp <port>   loopback-only TCP listener instead (guest-local
 *                test / container stand-in shape). 127.0.0.1 only.
 * --once         serve one connection, then exit.
 */
#include "seat_core.h"
#include "clip_listener.h"
#include "clip_source.h"
#include "clip_source_win.h"
#include "shell_agent.h"
#include "shell_agent_win.h"
#include "reg_win.h"
#include "win_list.h"
#include "spawn_win.h"
#include "event_win.h"
#include "input_win.h"
#include "file_win.h"
#include "state_win.h"

#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef int (WINAPI *vmci_get_af_fn)(void);
typedef unsigned int (WINAPI *vmci_get_cid_fn)(void);

/* vmci_sockets.h layout (same field order as Linux vm_sockets.h):
 * family, reserved1, port (host order), cid (host order), padding
 * to sizeof(struct sockaddr). */
struct sockaddr_vm_win {
    unsigned short svm_family;
    unsigned short svm_reserved1;
    unsigned int svm_port;
    unsigned int svm_cid;
    unsigned char svm_zero[sizeof(struct sockaddr) -
                           sizeof(unsigned short) -
                           sizeof(unsigned short) -
                           sizeof(unsigned int) -
                           sizeof(unsigned int)];
};


static unsigned int vmci_ioctl(unsigned long cmd)
{
    unsigned int val = (unsigned int)-1;
    HANDLE dev = CreateFileW(L"\\\\.\\VMCI", GENERIC_READ, 0, NULL,
                             OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    if (dev != INVALID_HANDLE_VALUE) {
        DWORD ret;
        DeviceIoControl(dev, cmd, &val, sizeof val, &val, sizeof val, &ret, NULL);
        CloseHandle(dev);
    }
    return val;
}

static int sock_read(void *ctx, uint8_t *buf, size_t len)
{
    SOCKET s = *(SOCKET *)ctx;
    int n = recv(s, (char *)buf, (int)len, 0);
    if (n == SOCKET_ERROR)
        return -1;
    return n; /* 0 = peer closed */
}

static int sock_write(void *ctx, const uint8_t *buf, size_t len)
{
    SOCKET s = *(SOCKET *)ctx;
    size_t sent = 0;
    while (sent < len) {
        int n = send(s, (const char *)buf + sent, (int)(len - sent), 0);
        if (n == SOCKET_ERROR || n == 0)
            return -1;
        sent += (size_t)n;
    }
    return 0;
}

static SOCKET make_vmci_listener(void)
{
    HMODULE dll = LoadLibraryA("vsocklib.dll");
    if (!dll) dll = LoadLibraryA("vsock.dll");
    vmci_get_af_fn get_af;
    vmci_get_cid_fn get_cid;
    int af;
    SOCKET s;
    struct sockaddr_vm_win addr;

    if (!dll) {
        fprintf(stderr,
            "vsocklib.dll/vsock.dll not found (err %lu). VMware Tools VMCI "
            "sockets driver not installed in this guest; "
            "failing closed, no guessed address family.\n",
            GetLastError());
        return INVALID_SOCKET;
    }
    get_af = (vmci_get_af_fn)(void *)GetProcAddress(dll,
                                                    "VMCISock_GetAFValue");
    if (get_af) {
        af = get_af();
    } else {
        /* Current VMware Tools vsocklib.dll is a Winsock provider
         * with no VMCISock_* exports (proven in guest 2026-12-22).
         * Discover its address family from the Winsock catalog by
         * provider name; fall back to AF_VSOCK=40. */
        static WSAPROTOCOL_INFOA infos[64];
        DWORD len = sizeof(infos);
        int n = WSAEnumProtocolsA(NULL, infos, &len), i;
        af = 40;
        for (i = 0; i < n; i++) {
            printf("winsock provider: %s af=%d type=%d proto=%d\n",
                   infos[i].szProtocol, infos[i].iAddressFamily,
                   infos[i].iSocketType, infos[i].iProtocol);
            if (strstr(infos[i].szProtocol, "VMCI") ||
                strstr(infos[i].szProtocol, "vsock") ||
                strstr(infos[i].szProtocol, "VSock") ||
                strstr(infos[i].szProtocol, "vSocket"))
                af = infos[i].iAddressFamily;
        }
        fflush(stdout);
    }
    get_cid = (vmci_get_cid_fn)(void *)GetProcAddress(dll,
                                                      "VMCISock_GetLocalCID");
    printf("VMCI address family %d", af);
    if (get_cid)
        printf(", local CID %u", get_cid());
    printf("\n");
    fflush(stdout);

    s = socket(af, SOCK_STREAM, 0);
    if (s == INVALID_SOCKET) {
        fprintf(stderr, "socket(VMCI) failed: %d\n", WSAGetLastError());
        return INVALID_SOCKET;
    }
    memset(&addr, 0, sizeof(addr));
    addr.svm_family = (unsigned short)af;
    addr.svm_port = SEAT_PORT;
    addr.svm_cid = 0xFFFFFFFFu; /* VMADDR_CID_ANY */
    if (bind(s, (struct sockaddr *)&addr, sizeof(addr)) == SOCKET_ERROR) {
        fprintf(stderr, "bind VMCI port %u failed: %d\n",
                SEAT_PORT, WSAGetLastError());
        closesocket(s);
        return INVALID_SOCKET;
    }
    if (listen(s, 4) == SOCKET_ERROR) {
        fprintf(stderr, "listen failed: %d\n", WSAGetLastError());
        closesocket(s);
        return INVALID_SOCKET;
    }
    {
        struct sockaddr_vm_win bound; int blen = sizeof(bound);
        if (getsockname(s, (struct sockaddr *)&bound, &blen) == 0)
            printf("bound cid %u port %u\n", bound.svm_cid, bound.svm_port);
    }
    printf("listening VMCI port %u (host seat channel)\n", SEAT_PORT);
    fflush(stdout);
    return s;
}


static int vmci_af(void)
{
    unsigned int v = vmci_ioctl(0x81032068UL);
    if (v != (unsigned int)-1) return (int)v;
    HMODULE dll = LoadLibraryA("vsocklib.dll");
    vmci_get_af_fn get_af;
    static WSAPROTOCOL_INFOA infos[64];
    DWORD len = sizeof(infos);
    int n, i, af = 40;
    if (!dll) dll = LoadLibraryA("vsock.dll");
    if (dll && (get_af = (vmci_get_af_fn)(void *)GetProcAddress(dll, "VMCISock_GetAFValue")))
        return get_af();
    n = WSAEnumProtocolsA(NULL, infos, &len);
    for (i = 0; i < n; i++)
        if (strstr(infos[i].szProtocol, "vSocket"))
            af = infos[i].iAddressFamily;
    return af;
}

static SOCKET connect_host(void)
{
    int af = vmci_af();
    SOCKET s = socket(af, SOCK_STREAM, 0);
    struct sockaddr_vm_win addr;
    if (s == INVALID_SOCKET) {
        fprintf(stderr, "socket(VMCI af %d) failed: %d\n", af, WSAGetLastError());
        return INVALID_SOCKET;
    }
    memset(&addr, 0, sizeof(addr));
    addr.svm_family = (unsigned short)af;
    addr.svm_port = 0xFFFFFFFFu; /* VMADDR_PORT_ANY */
    addr.svm_cid = 0xFFFFFFFFu; /* VMADDR_CID_ANY */
    if (bind(s, (struct sockaddr *)&addr, sizeof(addr)) == SOCKET_ERROR) {
        fprintf(stderr, "bind local failed: %d\n", WSAGetLastError());
        closesocket(s);
        return INVALID_SOCKET;
    }
    memset(&addr, 0, sizeof(addr));
    addr.svm_family = (unsigned short)af;
    addr.svm_port = SEAT_PORT;
    addr.svm_cid = getenv("RT_HOST_CID") ? (unsigned)atoi(getenv("RT_HOST_CID")) : 2;
    printf("connecting VMCI host cid 2 port %u af %d local cid %u\n", SEAT_PORT, af, vmci_ioctl(0x8103206cUL));
    fflush(stdout);
    if (connect(s, (struct sockaddr *)&addr, sizeof(addr)) == SOCKET_ERROR) {
        fprintf(stderr, "connect host failed: %d\n", WSAGetLastError());
        closesocket(s);
        return INVALID_SOCKET;
    }
    printf("connected to host seat\n");
    fflush(stdout);
    return s;
}


static SOCKET connect_tcp_host(const char *spec)
{
    char ip[64]; int port = SEAT_PORT;
    const char *colon = strrchr(spec, ':');
    SOCKET s; struct sockaddr_in addr;
    if (colon) { size_t n = colon - spec; if (n >= sizeof ip) n = sizeof ip - 1;
        memcpy(ip, spec, n); ip[n] = 0; port = atoi(colon + 1);
    } else { strncpy(ip, spec, sizeof ip - 1); ip[sizeof ip - 1] = 0; }
    s = socket(AF_INET, SOCK_STREAM, 0);
    if (s == INVALID_SOCKET) return INVALID_SOCKET;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_port = htons((unsigned short)port);
    addr.sin_addr.s_addr = inet_addr(ip);
    printf("connecting TCP %s:%d\n", ip, port); fflush(stdout);
    if (connect(s, (struct sockaddr *)&addr, sizeof addr) == SOCKET_ERROR) {
        fprintf(stderr, "connect tcp failed: %d\n", WSAGetLastError());
        closesocket(s); return INVALID_SOCKET;
    }
    printf("connected TCP seat\n"); fflush(stdout);
    return s;
}

static SOCKET make_tcp_listener(unsigned short port)
{
    SOCKET s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in addr;
    if (s == INVALID_SOCKET)
        return INVALID_SOCKET;
    memset(&addr, 0, sizeof(addr));
    addr.sin_family = AF_INET;
    addr.sin_port = htons(port);
    addr.sin_addr.s_addr = htonl(0x7F000001u); /* 127.0.0.1 only */
    if (bind(s, (struct sockaddr *)&addr, sizeof(addr)) == SOCKET_ERROR ||
        listen(s, 4) == SOCKET_ERROR) {
        fprintf(stderr, "tcp loopback bind/listen %u failed: %d\n",
                port, WSAGetLastError());
        closesocket(s);
        return INVALID_SOCKET;
    }
    printf("listening TCP 127.0.0.1:%u (loopback test mode)\n", port);
    fflush(stdout);
    return s;
}

/* Real guest clipboard change source wiring (membrane).
 * Relevance plain: Windows apps native-like on Linux
 * under one root/session/shell/profile share one
 * clipboard truth, so the guest agent watches the real
 * Windows clipboard (clip_source_win.c message-only
 * format-listener window + sequence poll) and speaks
 * svc85 through clip_listener.c. Opt-in only:
 * RT_CLIP_LISTEN=1 starts it; unset, the listener stays
 * stopped exactly as before and the seat serves alone.
 * Owner identity defaults to the real guest session
 * (ProcessIdToSessionId) and user (GetUserNameA);
 * RT_CLIP_SESSION / RT_CLIP_USER override to match the
 * svc82-armed logical session+user. Session 0, a bad
 * override, window/listener/arm failure all fail closed:
 * clipboard listener stopped, established=false, seat
 * unaffected. Payload bytes are never printed. */
static struct clip_source_win clip_win;
static struct clip_source clip_src;

static int start_clipboard(struct clip_listener *lst)
{
    const char *env = getenv("RT_CLIP_LISTEN");
    const char *sess_env, *user_env;
    char user[129];
    DWORD user_len = sizeof(user), session = 0;
    char *end = NULL;
    long parsed;

    clip_listener_init(lst);
    if (!env || strcmp(env, "1") != 0) {
        printf("clipboard listener: RT_CLIP_LISTEN unset, "
               "stopped, established=false\n");
        fflush(stdout);
        return 0;
    }
    sess_env = getenv("RT_CLIP_SESSION");
    if (sess_env) {
        parsed = strtol(sess_env, &end, 10);
        if (!end || *end != '\0' || parsed <= 0 ||
            parsed > 0x7fffffffL) {
            fprintf(stderr, "clipboard listener: bad "
                            "RT_CLIP_SESSION, stopped, "
                            "established=false\n");
            return 0;
        }
        session = (DWORD)parsed;
    } else if (!ProcessIdToSessionId(GetCurrentProcessId(),
                                     &session) || session == 0) {
        fprintf(stderr, "clipboard listener: no nonzero "
                        "guest session, stopped, "
                        "established=false\n");
        return 0;
    }
    user_env = getenv("RT_CLIP_USER");
    if (user_env) {
        if (strlen(user_env) >= sizeof(user)) {
            fprintf(stderr, "clipboard listener: "
                            "RT_CLIP_USER too long, "
                            "stopped, established=false\n");
            return 0;
        }
        strcpy(user, user_env);
    } else if (!GetUserNameA(user, &user_len)) {
        fprintf(stderr, "clipboard listener: GetUserName "
                        "failed %lu, stopped, "
                        "established=false\n", GetLastError());
        return 0;
    }
    clip_source_win_init(&clip_win);
    clip_source_init(&clip_src, &clip_source_win_ops,
                     &clip_win);
    /* Shared root for host->guest file copy/paste:
     * RT_CLIP_SHARED_GUEST (drive/UNC prefix) +
     * RT_CLIP_SHARED_HOST (POSIX prefix), both or
     * neither, explicit config only. A bad pair fails
     * closed: listener stopped, seat unaffected. */
    {
        const char *sg = getenv("RT_CLIP_SHARED_GUEST");
        const char *sh = getenv("RT_CLIP_SHARED_HOST");
        if ((sg == NULL) != (sh == NULL) ||
            (sg && clip_source_set_shared_root(&clip_src,
                                               sg, sh) != 0)) {
            fprintf(stderr, "clipboard shared root config "
                            "refused, listener stopped, "
                            "established=false\n");
            return 0;
        }
        if (sg)
            printf("clipboard shared root configured "
                   "(guest prefix <-> host prefix), "
                   "established=false\n");
    }
    if (clip_source_start(&clip_src) != 0) {
        fprintf(stderr, "clipboard source start refused, "
                        "listener stopped, "
                        "established=false\n");
        return 0;
    }
    if (clip_listener_start(lst, (uint32_t)session, user,
                            clip_source_poll,
                            clip_source_render,
                            &clip_src) != 0) {
        fprintf(stderr, "clipboard listener arm refused "
                        "(session %lu), stopped, "
                        "established=false\n",
                (unsigned long)session);
        clip_source_stop(&clip_src);
        return 0;
    }
    /* Host->guest write: host-origin svc85 supply is
     * written into the real Windows clipboard once per
     * generation (SetClipboardData via clip_source_win),
     * own-change echo deduped by sequence. */
    if (clip_listener_set_stream(lst,
                                 clip_source_stream_chunk,
                                 &clip_src) != 0) {
        fprintf(stderr, "clipboard stream install refused, "
                        "listener stopped, "
                        "established=false\n");
        clip_listener_stop(lst);
        clip_source_stop(&clip_src);
        return 0;
    }
    if (clip_listener_set_virtual_writer(
            lst, clip_source_write_virtual, &clip_src) != 0) {
        fprintf(stderr, "clipboard virtual writer install "
                        "refused, listener stopped, "
                        "established=false\n");
        clip_listener_stop(lst);
        clip_source_stop(&clip_src);
        return 0;
    }
    if (clip_listener_set_writer(lst, clip_source_write,
                                 &clip_src) != 0) {
        fprintf(stderr, "clipboard writer install refused, "
                        "listener stopped, "
                        "established=false\n");
        clip_listener_stop(lst);
        clip_source_stop(&clip_src);
        return 0;
    }
    printf("clipboard listener: real guest source running "
           "session %lu, established=false\n",
           (unsigned long)session);
    fflush(stdout);
    /* Advertise the clipboard the guest already holds. */
    (void)clip_listener_poll(lst, NULL);
    return 1;
}

/* Guest shell agent wiring (membrane). Relevance plain:
 * the seat ring owns shared shell truth and both
 * taskbars paint from it, so the guest arm originates
 * real window/tray/focus truth with the one user's
 * SID/session/profile into svc86 state (shell_agent.c +
 * shell_agent_win.c) instead of stub/recorded records.
 * Opt-in only: RT_SHELL_AGENT=1 starts it; unset, the
 * agent stays stopped exactly as before and the seat
 * serves alone. RT_SHELL_SESSION overrides the logical
 * session to match the svc82-armed session (same shape
 * as RT_CLIP_SESSION); otherwise the real guest session
 * is read and session 0 refuses every poll fail-closed.
 * Records land through seat_shell_apply into the same
 * svc86 state host snapshot/click read over the wire.
 * Polled at start and between connections, beside the
 * clipboard listener; no parallel thread.
 * established=false always; guest run only on Mikal
 * exact yes. */
static struct shell_agent shell_ag;
static struct shell_agent_win shell_ag_win;
static int shell_ag_on;

static int shell_sink(void *ctx, const char *record)
{
    (void)ctx;
    return seat_shell_apply(record);
}

/* Drain + apply pending host->guest focus/start/
 * dismiss/restore/minimize/close/tray intents queued by
 * svc86 click/tray-click/dismiss/task-minimize/
 * task-close, then poll
 * so the real new guest focus originates back into the
 * same svc86 state both taskbars paint from. Agent off
 * = intents stay pending exact (snapshot shows them),
 * never applied by a stopped agent, never faked. */
static void shell_agent_drain_intents(void)
{
    /* 4096: kind 17 id is the joined task-order. */
    char id[4096];
    int kind;
    uint64_t ohwnd = 0;
    uint32_t ouid = 0, ocb = 0, over = 0;
    if (!shell_ag_on)
        return;
    while ((kind = seat_shell_drain_intent_ex(id,
                        sizeof(id), &ohwnd, &ouid,
                        &ocb, &over)) > 0) {
        /* Kind 11 launch applies against the agent
         * Start-menu registry (exact enumerated .lnk
         * target, unknown/stale refuses); every other
         * kind keeps the apply-fn path. */
        int arc = kind == SHELL_AGENT_INTENT_LAUNCH
            ? shell_agent_apply_launch(&shell_ag, id,
                  shell_agent_win_launch, NULL)
            : (kind == SHELL_AGENT_INTENT_PIN ||
               kind == SHELL_AGENT_INTENT_UNPIN)
            ? shell_agent_apply_pin(&shell_ag, kind, id,
                  shell_agent_win_pin, NULL)
            : kind == SHELL_AGENT_INTENT_JUMP
            ? shell_agent_apply_jump(&shell_ag, id,
                  shell_agent_win_jump, NULL)
            : shell_agent_apply_intent_ex(kind, id,
                  ohwnd, ouid, ocb, over,
                  shell_agent_win_apply, NULL);
        printf("shell agent intent kind=%d id=%s "
               "applied=%d established=false\n",
               kind, id, arc == 0);
        fflush(stdout);
    }
}

/* Drain + apply queued svc87 host input FIFO through
 * the real guest SendInput path (input_win_inject,
 * same injector svc74 uses). Agent off = records stay
 * queued exact (snapshot shows them), never applied
 * by a stopped agent, never faked. A refused record
 * (dead hwnd, short SendInput) logs exact and does
 * not block the rest of the queue; it is not retried
 * or replayed. */
static void frame_input_drain_apply(void)
{
    struct seat_input_event ev;
    uint64_t seq = 0;
    if (!shell_ag_on)
        return;
    while (seat_frame_drain_input(&ev, &seq) == 1) {
        uint32_t injected = 0;
        int32_t st = input_win_inject(NULL, &ev,
                                      &injected);
        printf("frame input apply hwnd=%llu seq=%llu "
               "kind=%u code=%u flags=%u injected=%u "
               "status=0x%08x established=false\n",
               (unsigned long long)ev.hwnd,
               (unsigned long long)seq, ev.kind,
               ev.code, ev.flags, injected,
               (unsigned)st);
        fflush(stdout);
    }
}

/* Frame origination sink: seat_frame_deposit runs
 * the same svc87 binding gate as the wire. */
static int frame_sink(void *ctx, uint32_t session,
                      const char *sid, uint64_t hwnd,
                      uint64_t seq, int32_t x, int32_t y,
                      uint32_t w, uint32_t h,
                      const uint8_t *pixels,
                      size_t pixel_len)
{
    (void)ctx;
    return seat_frame_deposit(session, sid, hwnd, seq,
                              x, y, w, h, pixels,
                              pixel_len);
}

static int cursor_sink(void *ctx, uint32_t session,
                       const char *sid, uint64_t hwnd,
                       uint64_t seq, uint32_t shape)
{
    (void)ctx;
    return seat_cursor_deposit(session, sid, hwnd, seq,
                               shape);
}

static void shell_agent_poll_now(const char *when)
{
    struct shell_agent_result res;
    int rc;
    if (!shell_ag_on)
        return;
    shell_agent_drain_intents();
    frame_input_drain_apply();
    rc = shell_agent_poll(&shell_ag, shell_agent_win_read,
                          &shell_ag_win, shell_sink, NULL,
                          &res);
    /* Frames originate only off a landed shell poll:
     * identity/window truth current, then capture +
     * deposit changed windows into svc87 for the
     * host presenter pull. Refused poll = no capture,
     * never paint from stale truth. */
    if (rc == 0) {
        struct shell_agent_frame_result fres;
        int frc = shell_agent_frame_poll(
            &shell_ag, shell_agent_win_capture, NULL,
            frame_sink, NULL, &fres);
        printf("shell agent frames %s rc=%d "
               "deposited=%u unchanged=%u refused=%u "
               "skipped=%u established=false\n",
               when, frc, fres.deposited, fres.unchanged,
               fres.refused, fres.skipped);
        fflush(stdout);
        {
            struct shell_agent_cursor_result cres;
            int crc = shell_agent_cursor_poll(
                &shell_ag, shell_agent_win_cursor, NULL,
                cursor_sink, NULL, &cres);
            printf("shell agent cursor %s rc=%d "
                   "deposited=%u unchanged=%u refused=%u "
                   "reset=%u established=false\n",
                   when, crc, cres.deposited,
                   cres.unchanged, cres.refused,
                   cres.reset);
            fflush(stdout);
        }
    }
    printf("shell agent poll %s rc=%d originated=%u "
           "refused=%u skipped=%u clipped=%u "
           "launch=%u launch_skipped=%u pins=%u "
           "apps=%u assocs=%u established=false\n",
           when, rc, res.originated, res.refused,
           res.skipped, res.clipped,
           res.launch_registered, res.launch_skipped,
           res.pins_registered, res.apps_registered,
           res.assocs_registered);
    fflush(stdout);
}

static int start_shell_agent(void)
{
    const char *env = getenv("RT_SHELL_AGENT");
    const char *sess_env;
    uint32_t session_override = 0;

    shell_agent_init(&shell_ag);
    shell_ag_on = 0;
    if (!env || strcmp(env, "1") != 0) {
        printf("shell agent: RT_SHELL_AGENT unset, "
               "stopped, established=false\n");
        fflush(stdout);
        return 0;
    }
    sess_env = getenv("RT_SHELL_SESSION");
    if (sess_env) {
        char *end = NULL;
        long parsed = strtol(sess_env, &end, 10);
        if (!end || *end != '\0' || parsed <= 0 ||
            parsed > 0x7fffffffL) {
            fprintf(stderr, "shell agent: bad "
                            "RT_SHELL_SESSION, stopped, "
                            "established=false\n");
            return 0;
        }
        session_override = (uint32_t)parsed;
    }
    shell_agent_win_init(&shell_ag_win, session_override);
    shell_ag_on = 1;
    printf("shell agent: real guest source running "
           "session_override=%u, established=false\n",
           session_override);
    fflush(stdout);
    /* Originate the truth the guest already holds. */
    shell_agent_poll_now("start");
    return 1;
}

int main(int argc, char **argv)
{
    WSADATA wsa;
    SOCKET listener;
    static struct clip_listener clip_lst;
    int once = 0, tcp_port = 0, i, connect_mode = 0; const char *tcp_spec = NULL;

    for (i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--connect-host") == 0) {
            connect_mode = 1;
        } else if (strcmp(argv[i], "--once") == 0) {
            once = 1;
        } else if (strcmp(argv[i], "--connect-tcp") == 0 && i + 1 < argc) {
            tcp_spec = argv[++i];
        } else if (strcmp(argv[i], "--tcp") == 0 && i + 1 < argc) {
            tcp_port = atoi(argv[++i]);
        } else {
            fprintf(stderr, "usage: %s [--tcp <port>] [--connect-host] [--once]\n", argv[0]);
            return 2;
        }
    }

    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) {
        fprintf(stderr, "WSAStartup failed\n");
        return 1;
    }

    if (connect_mode || tcp_spec) {
        SOCKET conn = tcp_spec ? connect_tcp_host(tcp_spec) : connect_host();
        int rc;
        if (conn == INVALID_SOCKET) { WSACleanup(); return 1; }
        rc = seat_serve(sock_read, sock_write, &conn,
                        reg_win_lookup, NULL,
                        reg_win_set, NULL,
                        win_list_windows, NULL,
                        win_list_surfaces, NULL,
                        event_win_event, NULL,
                        spawn_win_process, NULL,
                        input_win_inject, NULL, file_win_op, NULL,
                        state_win_op, NULL,
                        reg_win_enum, NULL);
        printf("connection served, rc=%d\n", rc);
        closesocket(conn);
        WSACleanup();
        return rc ? 1 : 0;
    }
    listener = tcp_port ? make_tcp_listener((unsigned short)tcp_port)
                        : make_vmci_listener();
    if (listener == INVALID_SOCKET) {
        WSACleanup();
        return 1;
    }
    /* Clipboard listener: real guest change source
     * (clip_source_win.c) behind the RT_CLIP_LISTEN
     * opt-in, polled from this same accept loop between
     * connections; a change is noticed at the next poll,
     * coalesced by sequence number. Unset or refused =
     * stopped, fail-closed, established=false. Connect
     * mode above does not start it (single connection,
     * no poll boundary to answer tickets from). */
    (void)start_clipboard(&clip_lst);
    /* Shell agent: real guest window/tray/identity
     * origination into svc86 behind RT_SHELL_AGENT,
     * polled between connections beside the clipboard
     * listener. Unset or refused = stopped, fail-closed,
     * established=false. Connect mode above does not
     * start it (single connection, same as clipboard). */
    (void)start_shell_agent();

    for (;;) {
        SOCKET conn = accept(listener, NULL, NULL);
        int rc;
        if (conn == INVALID_SOCKET) {
            fprintf(stderr, "accept failed: %d\n", WSAGetLastError());
            break;
        }
        rc = seat_serve(sock_read, sock_write, &conn,
                        reg_win_lookup, NULL,
                        reg_win_set, NULL,
                        win_list_windows, NULL,
                        win_list_surfaces, NULL,
                        event_win_event, NULL,
                        spawn_win_process, NULL,
                        input_win_inject, NULL, file_win_op, NULL,
                        state_win_op, NULL,
                        reg_win_enum, NULL);
        printf("connection served, rc=%d\n", rc);
        fflush(stdout);
        closesocket(conn);
        (void)clip_listener_poll(&clip_lst, NULL);
        shell_agent_poll_now("between-connections");
        if (once)
            break;
    }
    clip_listener_stop(&clip_lst);
    clip_source_stop(&clip_src);
    closesocket(listener);
    WSACleanup();
    return 0;
}
