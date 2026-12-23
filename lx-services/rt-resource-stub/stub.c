/* Own stub + three-way symbiosis router (membrane).
 * Mikal correction 2026-12-23: headless kernel must do some work too,
 * symbiosis — Windows still hosts the program kind of, Linux answers some.
 * Stub carries transplanted resource face, hosts the one session, and
 * classifies every CALL exactly one way:
 *   STUB-LOCAL ping/add/version-resource/icon-resource/counters/quit:
 *     answered inside stub from transplanted resources, never crosses
 *     stub->kernel wire.
 *   LINUX file-read/time-now/process-info: stub callbacks "linux:..." over
 *     same session (seq 0x9000+n), Linux side answers real local truth,
 *     kernel role never hit.
 *   HEADLESS-KERNEL reg/object/security/win32k/kernel-counters calls:
 *     forwarded to headless-kernel-role process (stand-in, not NK/Windows)
 *     owning persistent truth; role down = exact ERROR fail-closed while
 *     LINUX/STUB-LOCAL keep working; reconnect resumes.
 *   REFUSED anything else.
 * Counters per route + kernel_wire_frames via stub-local "counters".
 * Frames rt-remote shape: RTR1|op u16|seq u32|len u32, CALL=6 RESULT=7
 * ERROR=8. No BRU/ResHacker code. */
#include <winsock2.h>
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>

static int recvn(SOCKET s, void *buf, int n){
    char *p = buf; int got = 0;
    while(got < n){ int r = recv(s, p+got, n-got, 0); if(r <= 0) return -1; got += r; }
    return 0;
}
static void put16(char *p, unsigned v){ p[0]=v&0xff; p[1]=(v>>8)&0xff; }
static void put32(char *p, unsigned v){ p[0]=v&0xff; p[1]=(v>>8)&0xff; p[2]=(v>>16)&0xff; p[3]=(v>>24)&0xff; }
static unsigned get16(const char *p){ return (unsigned char)p[0] | ((unsigned char)p[1]<<8); }
static unsigned get32(const char *p){ return (unsigned char)p[0] | ((unsigned char)p[1]<<8) | ((unsigned char)p[2]<<16) | ((unsigned)(unsigned char)p[3]<<24); }
static int send_frame(SOCKET s, unsigned op, unsigned seq, const char *payload){
    char hdr[14]; int len = (int)strlen(payload);
    memcpy(hdr, "RTR1", 4); put16(hdr+4, op); put32(hdr+6, seq); put32(hdr+10, len);
    if(send(s, hdr, 14, 0) != 14) return -1;
    if(len && send(s, payload, len, 0) != len) return -1;
    return 0;
}
static int recv_frame(SOCKET s, unsigned *op, unsigned *seq, char *payload, int cap){
    char hdr[14];
    if(recvn(s, hdr, 14)) return -1;
    if(memcmp(hdr, "RTR1", 4)) return -2;
    *op = get16(hdr+4); *seq = get32(hdr+6);
    unsigned len = get32(hdr+10);
    if(len > 65536 || (int)len >= cap) return -3;
    payload[len] = 0;
    if(len && recvn(s, payload, len)) return -1;
    return 0;
}
static long cnt_linux, cnt_kernel, cnt_stub, cnt_refused, cnt_kernel_wire;
static int kernel_port;
static SOCKET kernel_sock = INVALID_SOCKET;
static int kernel_connect(void){
    if(kernel_sock != INVALID_SOCKET) return 0;
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if(s == INVALID_SOCKET) return -1;
    struct sockaddr_in a; memset(&a, 0, sizeof(a));
    a.sin_family = AF_INET; a.sin_port = htons((unsigned short)kernel_port);
    a.sin_addr.s_addr = inet_addr("127.0.0.1");
    if(connect(s, (struct sockaddr*)&a, sizeof(a))){ closesocket(s); return -1; }
    kernel_sock = s; return 0;
}
/* Forward to kernel role; -1 = unreachable (fail closed). One reconnect
 * retry covers a role that died between calls. */
static int kernel_call(unsigned seq, const char *payload, char *out, int cap){
    for(int attempt = 0; attempt < 2; attempt++){
        if(kernel_connect()) return -1;
        cnt_kernel_wire++;
        unsigned rop, rseq;
        if(send_frame(kernel_sock, 6, seq, payload) == 0 &&
           recv_frame(kernel_sock, &rop, &rseq, out, cap) == 0 && rseq == seq)
            return (int)rop;
        closesocket(kernel_sock); kernel_sock = INVALID_SOCKET;
    }
    return -1;
}
static int starts(const char *s, const char *pre){ return !strncmp(s, pre, strlen(pre)); }
static int is_kernel_call(const char *p){
    return starts(p,"reg-set ")||starts(p,"reg-get ")||starts(p,"object-create ")||
           starts(p,"object-query ")||starts(p,"security-grant ")||
           starts(p,"security-check ")||starts(p,"win32k-create-window ")||
           !strcmp(p,"kernel-counters");
}
static int is_linux_call(const char *p){
    return starts(p,"file-read ")||!strcmp(p,"time-now")||!strcmp(p,"process-info");
}
int main(int argc, char **argv){
    if(argc < 3){ fprintf(stderr, "usage: stub <port> <kernel-port>\n"); return 2; }
    int port = atoi(argv[1]); kernel_port = atoi(argv[2]);
    WSADATA wsa; if(WSAStartup(MAKEWORD(2,2), &wsa)) return 3;
    SOCKET ls = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    int one = 1; setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, (char*)&one, sizeof(one));
    struct sockaddr_in a; memset(&a, 0, sizeof(a));
    a.sin_family = AF_INET; a.sin_port = htons((unsigned short)port);
    a.sin_addr.s_addr = inet_addr("127.0.0.1");
    if(bind(ls, (struct sockaddr*)&a, sizeof(a)) || listen(ls, 1)) return 4;
    printf("stub-listening port=%d kernel_port=%d\n", port, kernel_port); fflush(stdout);
    SOCKET c = accept(ls, NULL, NULL); if(c == INVALID_SOCKET) return 5;
    unsigned linux_seq = 0x9000;
    static char payload[65537], out[65537], kout[65537], reply[65537];
    for(;;){
        unsigned op, seq;
        int rr = recv_frame(c, &op, &seq, payload, sizeof(payload));
        if(rr == -2){ send_frame(c, 8, 0, "error bad-magic"); break; }
        if(rr) break;
        if(op != 6){ cnt_refused++; send_frame(c, 8, seq, "route=refused error unknown-opcode"); continue; }
        if(!strcmp(payload, "ping")){
            cnt_stub++; send_frame(c, 7, seq, "route=stub-local pong-stub");
        } else if(starts(payload, "add ")){
            long x, y; char extra;
            if(sscanf(payload+4, "%ld %ld %c", &x, &y, &extra) == 2){
                cnt_stub++; snprintf(out, sizeof(out), "route=stub-local sum=%ld", x+y);
                send_frame(c, 7, seq, out);
            } else { cnt_refused++; send_frame(c, 8, seq, "route=refused error bad-add"); }
        } else if(!strcmp(payload, "version-resource")){
            cnt_stub++;
            HRSRC r = FindResourceA(NULL, MAKEINTRESOURCEA(1), RT_VERSION);
            DWORD sz = r ? SizeofResource(NULL, r) : 0;
            HRSRC ic = FindResourceA(NULL, MAKEINTRESOURCEA(1), RT_GROUP_ICON);
            HRSRC st = FindResourceA(NULL, MAKEINTRESOURCEA(7), RT_STRING);
            snprintf(out, sizeof(out), "route=stub-local version-resource size=%lu icon-group=%s string-block=%s",
                     (unsigned long)sz, ic?"present":"missing", st?"present":"missing");
            send_frame(c, r?7:8, seq, out);
        } else if(!strcmp(payload, "icon-resource")){
            cnt_stub++;
            HRSRC ic = FindResourceA(NULL, MAKEINTRESOURCEA(1), RT_GROUP_ICON);
            DWORD sz = ic ? SizeofResource(NULL, ic) : 0;
            snprintf(out, sizeof(out), "route=stub-local icon-resource size=%lu", (unsigned long)sz);
            send_frame(c, ic?7:8, seq, out);
        } else if(!strcmp(payload, "counters")){
            cnt_stub++;
            snprintf(out, sizeof(out), "route=stub-local counters linux=%ld headless-kernel=%ld stub-local=%ld refused=%ld kernel_wire_frames=%ld",
                     cnt_linux, cnt_kernel, cnt_stub, cnt_refused, cnt_kernel_wire);
            send_frame(c, 7, seq, out);
        } else if(is_linux_call(payload)){
            char cb[1024]; snprintf(cb, sizeof(cb), "linux:%s", payload);
            unsigned cseq = linux_seq++;
            if(send_frame(c, 6, cseq, cb)){ cnt_refused++; send_frame(c, 8, seq, "route=refused error linux-callback-send"); continue; }
            unsigned rop, rseq;
            if(recv_frame(c, &rop, &rseq, reply, sizeof(reply)) || rseq != cseq){
                cnt_refused++; send_frame(c, 8, seq, "route=refused error linux-callback-lost"); break;
            }
            if(rop == 7){ cnt_linux++; snprintf(out, sizeof(out), "route=linux %s", reply); send_frame(c, 7, seq, out); }
            else { cnt_refused++; snprintf(out, sizeof(out), "route=refused %s", reply); send_frame(c, 8, seq, out); }
        } else if(is_kernel_call(payload)){
            int rop = kernel_call(seq, payload, kout, sizeof(kout));
            if(rop < 0){ cnt_refused++; send_frame(c, 8, seq, "route=headless-kernel error kernel-down fail-closed"); }
            else { cnt_kernel++; snprintf(out, sizeof(out), "route=headless-kernel %s", kout); send_frame(c, (unsigned)rop, seq, out); }
        } else if(!strcmp(payload, "quit")){
            cnt_stub++; send_frame(c, 7, seq, "route=stub-local bye-stub"); break;
        } else { cnt_refused++; send_frame(c, 8, seq, "route=refused error unknown-call"); }
    }
    if(kernel_sock != INVALID_SOCKET) closesocket(kernel_sock);
    closesocket(c); closesocket(ls); WSACleanup();
    printf("stub-done linux=%ld headless-kernel=%ld stub-local=%ld refused=%ld kernel_wire_frames=%ld\n",
           cnt_linux, cnt_kernel, cnt_stub, cnt_refused, cnt_kernel_wire);
    fflush(stdout);
    return 0;
}
