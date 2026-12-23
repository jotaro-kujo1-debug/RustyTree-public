/* RT-Remote host DLL stub, own code. Host side of the protocol:
   route table + frame sizing, callable from .NET via P/Invoke and
   from native host code. Membrane stub, not a genuine DLL. */
#include <stdint.h>

#define RT_EXPORT __declspec(dllexport)

RT_EXPORT int RtRemoteVersion(void) { return 1; }

/* CallKind -> Route: 0 = host-local (Linux-capable), 1 = guest (NT-only),
   -1 = unknown kind, fail closed. Mirrors rt-remote/src/lib.rs route(). */
RT_EXPORT int RtRemoteRoute(int kind) {
    switch (kind) {
    case 1: /* FileRead */
    case 2: /* FileWrite */
    case 3: /* Time */
    case 4: /* Process */
        return 0;
    case 5: /* Registry */
    case 6: /* Win32kWindow */
    case 7: /* ObjectSecurity */
    case 8: /* Driver */
        return 1;
    default:
        return -1;
    }
}

/* Wire frame size for a payload: 14-byte header + payload, -1 oversize. */
RT_EXPORT int RtRemoteFrameSize(int payload_len) {
    if (payload_len < 0 || payload_len > 64 * 1024) return -1;
    return 14 + payload_len;
}

RT_EXPORT uint32_t RtRemoteCaps(void) { return 0x1fu; }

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
