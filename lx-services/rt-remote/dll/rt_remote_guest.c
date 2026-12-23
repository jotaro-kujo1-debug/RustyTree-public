/* RT-Remote guest DLL stub, own code. Guest side: presents the
   LXSS-provider shape (guest thinks host is its LXCore/LXSS provider)
   and answers NT-only truth. Membrane stub, not a genuine DLL. */
#include <stdint.h>
#include <string.h>

#define RT_EXPORT __declspec(dllexport)

RT_EXPORT int RtRemoteVersion(void) { return 1; }

RT_EXPORT int RtRemoteRoute(int kind) {
    switch (kind) {
    case 1: case 2: case 3: case 4: return 0; /* host-local */
    case 5: case 6: case 7: case 8: return 1; /* guest NT truth */
    default: return -1;
    }
}

RT_EXPORT int RtRemoteFrameSize(int payload_len) {
    if (payload_len < 0 || payload_len > 64 * 1024) return -1;
    return 14 + payload_len;
}

RT_EXPORT uint32_t RtRemoteCaps(void) { return 0x1fu; }

/* Guest registry truth stub: one exact key/value cell, fail closed. */
static char cell_key[128];
static char cell_val[128];

RT_EXPORT int RtRemoteGuestRegistrySet(const char *key, const char *val) {
    if (!key || !val || strlen(key) >= sizeof(cell_key) || strlen(val) >= sizeof(cell_val))
        return -1;
    strcpy(cell_key, key);
    strcpy(cell_val, val);
    return 0;
}

RT_EXPORT int RtRemoteGuestRegistryGet(const char *key, char *out, int out_len) {
    if (!key || !out || out_len <= 0) return -1;
    if (strcmp(key, cell_key) != 0) return -2;
    if ((int)strlen(cell_val) + 1 > out_len) return -3;
    strcpy(out, cell_val);
    return (int)strlen(cell_val);
}

/* Cloudpaging disposition -> route: 1 isolated=guest, 2 integrated=local,
   3 install=install store; -1 unknown, fail closed. */
RT_EXPORT int RtRemoteDispositionRoute(int disposition) {
    switch (disposition) {
    case 1: return 1;
    case 2: return 0;
    case 3: return 2;
    default: return -1;
    }
}
