/* seat_tcp_linux.c — portable Linux loopback TCP wrapper around
 * the guest seat_core.c dispatch, so the real guest C core can
 * talk to the host Rust seat client (rope-launch --seat-tcp /
 * seat-arm-probe) in container/Actions without Wine or a guest.
 *
 * Membrane only: loopback socket, not PC, not vsock/VMCI, not
 * an NK guest. No Windows layer is linked: every injected
 * callback is NULL, so services needing registry/windows/
 * events/spawn/input/file/state answer STATUS_NOT_IMPLEMENTED
 * fail-closed from the core. Services 70 (ping), 81
 * (fence-establish), 82 (logon-arm), 83 (logoff), 84
 * (shutdown) and 85 (clipboard) need no callback and answer
 * from seat_core.c itself, established=false (83/84 end no
 * guest session and power nothing off; 85 records membrane
 * clipboard state only, no real clipboard touched). The
 * guest clipboard listener membrane (clip_listener.c) is
 * polled from this same accept loop between connections;
 * the real change source is Windows-only (clip_source_win.c
 * in main_win.c, RT_CLIP_LISTEN opt-in), so here it stays
 * stopped and fail-closed, established=false.
 *
 * Usage: seat_tcp_linux --tcp <port> [--once]
 *   port 0 = ephemeral; the bound port is printed as
 *   "listening TCP 127.0.0.1:<port>" (flushed) for scripts.
 *   --once = serve one connection, then exit (rc of seat_serve).
 */
#define _GNU_SOURCE
#include "seat_core.h"
#include "clip_listener.h"

#include <arpa/inet.h>
#include <netinet/in.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int sock_read(void *ctx, uint8_t *buf, size_t len)
{
    int fd = *(int *)ctx;
    ssize_t n = recv(fd, buf, len, 0);
    if (n < 0)
        return -1;
    return (int)n; /* 0 = peer closed */
}

static int sock_write(void *ctx, const uint8_t *buf, size_t len)
{
    int fd = *(int *)ctx;
    size_t sent = 0;
    while (sent < len) {
        ssize_t n = send(fd, buf + sent, len - sent, MSG_NOSIGNAL);
        if (n <= 0)
            return -1;
        sent += (size_t)n;
    }
    return 0;
}

int main(int argc, char **argv)
{
    int once = 0, i, listener, rc = 0;
    static struct clip_listener clip_lst;
    long port = -1;
    struct sockaddr_in addr;
    socklen_t alen = sizeof(addr);

    for (i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--once") == 0) {
            once = 1;
        } else if (strcmp(argv[i], "--tcp") == 0 && i + 1 < argc) {
            char *end = NULL;
            port = strtol(argv[++i], &end, 10);
            if (!end || *end != '\0' || port < 0 || port > 65535) {
                fprintf(stderr, "bad --tcp port\n");
                return 2;
            }
        } else {
            fprintf(stderr, "usage: %s --tcp <port> [--once]\n",
                    argv[0]);
            return 2;
        }
    }
    if (port < 0) {
        fprintf(stderr, "usage: %s --tcp <port> [--once]\n", argv[0]);
        return 2;
    }
    signal(SIGPIPE, SIG_IGN);

    listener = socket(AF_INET, SOCK_STREAM, 0);
    if (listener < 0) {
        perror("socket");
        return 1;
    }
    memset(&addr, 0, sizeof(addr));
    addr.sin_family = AF_INET;
    addr.sin_port = htons((unsigned short)port);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK); /* 127.0.0.1 only */
    if (bind(listener, (struct sockaddr *)&addr, sizeof(addr)) != 0 ||
        listen(listener, 4) != 0) {
        perror("bind/listen loopback");
        close(listener);
        return 1;
    }
    if (getsockname(listener, (struct sockaddr *)&addr, &alen) != 0) {
        perror("getsockname");
        close(listener);
        return 1;
    }
    printf("listening TCP 127.0.0.1:%u (loopback membrane; guest "
           "seat_core.c, no Windows layer)\n",
           ntohs(addr.sin_port));
    clip_listener_init(&clip_lst);
    printf("clipboard listener membrane: Windows source "
           "not linked here, stopped, established=false\n");
    fflush(stdout);

    for (;;) {
        int conn = accept(listener, NULL, NULL);
        if (conn < 0) {
            perror("accept");
            rc = 1;
            break;
        }
        rc = seat_serve(sock_read, sock_write, &conn,
                        NULL, NULL, NULL, NULL, NULL, NULL,
                        NULL, NULL, NULL, NULL, NULL, NULL,
                        NULL, NULL, NULL, NULL, NULL, NULL,
                        NULL, NULL);
        printf("connection served, rc=%d\n", rc);
        fflush(stdout);
        close(conn);
        /* Same loop, one listener step between connections:
         * stopped here (Windows source not linked), so
         * this consumes nothing and changes no state. */
        (void)clip_listener_poll(&clip_lst, NULL);
        if (once)
            break;
        rc = 0;
    }
    close(listener);
    return rc ? 1 : 0;
}
