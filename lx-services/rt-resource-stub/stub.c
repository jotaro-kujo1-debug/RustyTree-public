/* Own stub: looks like the donor (transplanted .rsrc), code only waits on
 * a loopback channel and answers CALL frames from the Linux side.
 * Frame shape reused from rt-remote: RTR1 | opcode u16 | seq u32 | len u32.
 * CALL=6 CALL_RESULT=7 ERROR=8. No BRU/ResHacker code. */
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

int main(int argc, char **argv){
    if(argc < 2){ fprintf(stderr, "usage: stub <port>\n"); return 2; }
    int port = atoi(argv[1]);
    WSADATA wsa; if(WSAStartup(MAKEWORD(2,2), &wsa)) return 3;
    SOCKET ls = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    int one = 1; setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, (char*)&one, sizeof(one));
    struct sockaddr_in a; memset(&a, 0, sizeof(a));
    a.sin_family = AF_INET; a.sin_port = htons((unsigned short)port);
    a.sin_addr.s_addr = inet_addr("127.0.0.1");
    if(bind(ls, (struct sockaddr*)&a, sizeof(a)) || listen(ls, 1)) return 4;
    printf("stub-listening port=%d\n", port); fflush(stdout);
    SOCKET c = accept(ls, NULL, NULL); if(c == INVALID_SOCKET) return 5;
    for(;;){
        char hdr[14];
        if(recvn(c, hdr, 14)) break;
        if(memcmp(hdr, "RTR1", 4)){ send_frame(c, 8, 0, "error bad-magic"); break; }
        unsigned op = get16(hdr+4), seq = get32(hdr+6), len = get32(hdr+10);
        if(len > 65536){ send_frame(c, 8, seq, "error oversize"); break; }
        char payload[65537]; payload[len] = 0;
        if(len && recvn(c, payload, len)) break;
        if(op != 6){ send_frame(c, 8, seq, "error unknown-opcode"); continue; }
        char out[256];
        if(!strcmp(payload, "ping")){
            send_frame(c, 7, seq, "pong-stub");
        } else if(!strncmp(payload, "add ", 4)){
            long x, y; char extra;
            if(sscanf(payload+4, "%ld %ld %c", &x, &y, &extra) == 2){
                snprintf(out, sizeof(out), "sum=%ld", x+y);
                send_frame(c, 7, seq, out);
            } else send_frame(c, 8, seq, "error bad-add");
        } else if(!strcmp(payload, "version-resource")){
            HRSRC r = FindResourceA(NULL, MAKEINTRESOURCEA(1), RT_VERSION);
            DWORD sz = r ? SizeofResource(NULL, r) : 0;
            HRSRC ic = FindResourceA(NULL, MAKEINTRESOURCEA(1), RT_GROUP_ICON);
            HRSRC st = FindResourceA(NULL, MAKEINTRESOURCEA(7), RT_STRING);
            snprintf(out, sizeof(out), "version-resource size=%lu icon-group=%s string-block=%s",
                     (unsigned long)sz, ic ? "present" : "missing", st ? "present" : "missing");
            send_frame(c, r ? 7 : 8, seq, out);
        } else if(!strcmp(payload, "quit")){
            send_frame(c, 7, seq, "bye-stub");
            break;
        } else {
            send_frame(c, 8, seq, "error unknown-call");
        }
    }
    closesocket(c); closesocket(ls); WSACleanup();
    printf("stub-done\n"); fflush(stdout);
    return 0;
}
