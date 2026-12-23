/* RustyTree NT adapter — guest-side oracle arm.
 *
 * Extracted core of the pasted external design, reshaped to our seat:
 * the NT kernel inside OUR pod is the authority for hard questions;
 * this adapter is a thin protocol decoder in the guest. It does NOT
 * replace wineserver and does NOT speak Wine's server protocol
 * (310 requests, version 998, SCM_RIGHTS fd passing — see README).
 * It speaks the RustyTree seat line protocol:
 *
 *   request:  "<service> <arg>\n"
 *   reply:    "OK source=guest:nt-adapter result=<...>\n"
 *             "ERR <reason>\n"          (fail closed)
 *
 * Services (candidate set routed by the seat when adapter present):
 *   reg-create <Key\Path>            -> result=handle=<n>
 *   reg-set    <handle> <Name>=<Val> -> result=status=0
 *   reg-query  <handle> <Name>       -> result=value=<Val>
 *   event-create                     -> result=handle=<n>
 *   event-signal <handle>            -> result=status=0
 *   event-wait   <handle> <ms>       -> result=wait=0|258 (timeout)
 *
 * Transport: TCP loopback only (127.0.0.1:9527 default). In the pod
 * this is reached via QEMU hostfwd/vsock from the host seat; never
 * LAN. Guest build: x86_64-w64-mingw32-gcc (real Reg and Event calls
 * against the guest NT kernel). Host build: fake in-memory backend
 * for container tests — membrane, not guest proof.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

#ifdef _WIN32
#include <winsock2.h>
#include <windows.h>
#else
#include <unistd.h>
#include <pthread.h>
#include <arpa/inet.h>
#include <sys/socket.h>
#include <time.h>
typedef int SOCKET;
#define INVALID_SOCKET (-1)
#define closesocket close
#endif

#define MAX_HANDLES 256
#define MAX_REG 64

/* ---- backend ---- */
#ifdef _WIN32
static HANDLE handles[MAX_HANDLES];
static int handle_kind[MAX_HANDLES]; /* 1=key 2=event */
#else
struct fake_key { char path[256]; char names[MAX_REG][64]; char vals[MAX_REG][256]; int n; };
struct fake_event { int signaled; pthread_mutex_t mu; pthread_cond_t cv; };
static void *handles[MAX_HANDLES];
static int handle_kind[MAX_HANDLES];
#endif
static int hnext = 1;

static int alloc_handle(void *h, int kind) {
    if (hnext >= MAX_HANDLES) return 0;
    handles[hnext] = h; handle_kind[hnext] = kind;
    return hnext++;
}

static void widen(const char *in, wchar_t *out, size_t cap) {
    size_t i = 0;
    for (; in[i] && i + 1 < cap; i++) out[i] = (wchar_t)(unsigned char)in[i];
    out[i] = 0;
}

static int be_reg_create(const char *path) {
#ifdef _WIN32
    wchar_t wpath[512]; widen(path, wpath, 512);
    HKEY k;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, wpath, 0, NULL, 0,
                        KEY_ALL_ACCESS, NULL, &k, NULL) != ERROR_SUCCESS)
        return 0;
    return alloc_handle((void *)k, 1);
#else
    struct fake_key *k = calloc(1, sizeof *k);
    snprintf(k->path, sizeof k->path, "%s", path);
    return alloc_handle(k, 1);
#endif
}

static int be_reg_set(int h, const char *name, const char *val) {
    if (h <= 0 || h >= hnext || handle_kind[h] != 1) return -1;
#ifdef _WIN32
    wchar_t wn[128], wv[512]; widen(name, wn, 128); widen(val, wv, 512);
    return RegSetValueExW((HKEY)handles[h], wn, 0, REG_SZ,
                          (const BYTE *)wv,
                          (DWORD)((wcslen(wv) + 1) * sizeof(wchar_t)))
               == ERROR_SUCCESS ? 0 : -1;
#else
    struct fake_key *k = handles[h];
    for (int i = 0; i < k->n; i++)
        if (!strcmp(k->names[i], name)) {
            snprintf(k->vals[i], sizeof k->vals[i], "%s", val); return 0;
        }
    if (k->n >= MAX_REG) return -1;
    snprintf(k->names[k->n], 64, "%s", name);
    snprintf(k->vals[k->n], 256, "%s", val);
    k->n++;
    return 0;
#endif
}

static int be_reg_query(int h, const char *name, char *out, size_t cap) {
    if (h <= 0 || h >= hnext || handle_kind[h] != 1) return -1;
#ifdef _WIN32
    wchar_t wn[128], wv[512]; widen(name, wn, 128);
    DWORD len = sizeof wv, type = 0;
    if (RegQueryValueExW((HKEY)handles[h], wn, NULL, &type,
                         (BYTE *)wv, &len) != ERROR_SUCCESS)
        return -1;
    size_t i = 0;
    for (; wv[i] && i + 1 < cap; i++) out[i] = (char)wv[i];
    out[i] = 0;
    return 0;
#else
    struct fake_key *k = handles[h];
    for (int i = 0; i < k->n; i++)
        if (!strcmp(k->names[i], name)) {
            snprintf(out, cap, "%s", k->vals[i]); return 0;
        }
    return -1;
#endif
}

static int be_event_create(void) {
#ifdef _WIN32
    HANDLE e = CreateEventW(NULL, TRUE, FALSE, NULL); /* manual-reset */
    return e ? alloc_handle((void *)e, 2) : 0;
#else
    struct fake_event *e = calloc(1, sizeof *e);
    pthread_mutex_init(&e->mu, NULL);
    pthread_cond_init(&e->cv, NULL);
    return alloc_handle(e, 2);
#endif
}

static int be_event_signal(int h) {
    if (h <= 0 || h >= hnext || handle_kind[h] != 2) return -1;
#ifdef _WIN32
    return SetEvent((HANDLE)handles[h]) ? 0 : -1;
#else
    struct fake_event *e = handles[h];
    pthread_mutex_lock(&e->mu);
    e->signaled = 1;
    pthread_cond_broadcast(&e->cv);
    pthread_mutex_unlock(&e->mu);
    return 0;
#endif
}

/* returns 0 signaled, 258 timeout (WAIT_TIMEOUT), -1 error */
static int be_event_wait(int h, int ms) {
    if (h <= 0 || h >= hnext || handle_kind[h] != 2) return -1;
#ifdef _WIN32
    DWORD r = WaitForSingleObject((HANDLE)handles[h], (DWORD)ms);
    return r == WAIT_OBJECT_0 ? 0 : r == WAIT_TIMEOUT ? 258 : -1;
#else
    struct fake_event *e = handles[h];
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    ts.tv_sec += ms / 1000;
    ts.tv_nsec += (long)(ms % 1000) * 1000000L;
    if (ts.tv_nsec >= 1000000000L) { ts.tv_sec++; ts.tv_nsec -= 1000000000L; }
    pthread_mutex_lock(&e->mu);
    int rc = 0;
    while (!e->signaled && rc == 0)
        rc = pthread_cond_timedwait(&e->cv, &e->mu, &ts);
    int r = e->signaled ? 0 : 258;
    pthread_mutex_unlock(&e->mu);
    return r;
#endif
}

/* ---- seat line protocol ---- */
static void handle_line(char *line, char *reply, size_t cap) {
    char svc[64] = {0};
    char *arg = "";
    if (sscanf(line, "%63s", svc) != 1) {
        snprintf(reply, cap, "ERR empty\n"); return;
    }
    char *sp = strchr(line, ' ');
    if (sp) arg = sp + 1;

    if (!strcmp(svc, "reg-create")) {
        int h = be_reg_create(arg);
        if (h) snprintf(reply, cap, "OK source=guest:nt-adapter result=handle=%d\n", h);
        else snprintf(reply, cap, "ERR reg-create failed\n");
    } else if (!strcmp(svc, "reg-set")) {
        int h; char nv[512];
        if (sscanf(arg, "%d %511s", &h, nv) != 2) { snprintf(reply, cap, "ERR bad arg\n"); return; }
        char *eq = strchr(nv, '=');
        if (!eq) { snprintf(reply, cap, "ERR bad arg\n"); return; }
        *eq = 0;
        if (be_reg_set(h, nv, eq + 1) == 0)
            snprintf(reply, cap, "OK source=guest:nt-adapter result=status=0\n");
        else snprintf(reply, cap, "ERR reg-set failed\n");
    } else if (!strcmp(svc, "reg-query")) {
        int h; char name[128], val[512];
        if (sscanf(arg, "%d %127s", &h, name) != 2) { snprintf(reply, cap, "ERR bad arg\n"); return; }
        if (be_reg_query(h, name, val, sizeof val) == 0)
            snprintf(reply, cap, "OK source=guest:nt-adapter result=value=%s\n", val);
        else snprintf(reply, cap, "ERR reg-query failed\n");
    } else if (!strcmp(svc, "event-create")) {
        int h = be_event_create();
        if (h) snprintf(reply, cap, "OK source=guest:nt-adapter result=handle=%d\n", h);
        else snprintf(reply, cap, "ERR event-create failed\n");
    } else if (!strcmp(svc, "event-signal")) {
        int h = atoi(arg);
        if (be_event_signal(h) == 0)
            snprintf(reply, cap, "OK source=guest:nt-adapter result=status=0\n");
        else snprintf(reply, cap, "ERR event-signal failed\n");
    } else if (!strcmp(svc, "event-wait")) {
        int h, ms;
        if (sscanf(arg, "%d %d", &h, &ms) != 2) { snprintf(reply, cap, "ERR bad arg\n"); return; }
        int r = be_event_wait(h, ms);
        if (r >= 0) snprintf(reply, cap, "OK source=guest:nt-adapter result=wait=%d\n", r);
        else snprintf(reply, cap, "ERR event-wait failed\n");
    } else {
        snprintf(reply, cap, "ERR unknown-service %s\n", svc);
    }
}

int main(int argc, char **argv) {
    int port = argc > 1 ? atoi(argv[1]) : 9527;
#ifdef _WIN32
    WSADATA wsa; WSAStartup(MAKEWORD(2, 2), &wsa);
#endif
    SOCKET ls = socket(AF_INET, SOCK_STREAM, 0);
    if (ls == INVALID_SOCKET) { perror("socket"); return 1; }
    int one = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, (const char *)&one, sizeof one);
    struct sockaddr_in a = {0};
    a.sin_family = AF_INET;
    a.sin_port = htons((uint16_t)port);
    a.sin_addr.s_addr = htonl(0x7f000001); /* 127.0.0.1 only, never LAN */
    if (bind(ls, (struct sockaddr *)&a, sizeof a) != 0) { perror("bind"); return 1; }
    if (listen(ls, 4) != 0) { perror("listen"); return 1; }
    printf("nt-adapter listening 127.0.0.1:%d backend=%s\n", port,
#ifdef _WIN32
           "guest-nt"
#else
           "fake-host"
#endif
    );
    fflush(stdout);
    for (;;) {
        SOCKET c = accept(ls, NULL, NULL);
        if (c == INVALID_SOCKET) continue;
        char buf[4096]; size_t used = 0;
        for (;;) {
            int n = recv(c, buf + used, (int)(sizeof buf - 1 - used), 0);
            if (n <= 0) break;
            used += (size_t)n; buf[used] = 0;
            char *nl;
            while ((nl = strchr(buf, '\n')) != NULL) {
                *nl = 0;
                char reply[1024];
                handle_line(buf, reply, sizeof reply);
                send(c, reply, (int)strlen(reply), 0);
                size_t rest = used - (size_t)(nl - buf) - 1;
                memmove(buf, nl + 1, rest);
                used = rest; buf[used] = 0;
            }
            if (used >= sizeof buf - 1) break;
        }
        closesocket(c);
    }
}
