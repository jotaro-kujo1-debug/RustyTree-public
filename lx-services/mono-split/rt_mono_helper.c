/* rt_mono_helper.dll -- own-code native helper for mono-split.
 * Stands in for the native half a managed app P/Invokes into.
 * Not a genuine Windows DLL; membrane only. */
#include <string.h>
#include <stdio.h>

struct split_packet {
    int a;
    int b;
    int result;
};

/* Marshaled struct + caller buffer pointer: mutate both in place. */
__declspec(dllexport) int __cdecl rt_mutate(struct split_packet *p,
                                             char *buf, int buf_len)
{
    if (!p || !buf || buf_len < 32)
        return -1;
    p->result = p->a * p->b + 42;
    int n = snprintf(buf, (size_t)buf_len, "native-wrote:%d", p->a + p->b);
    return n;
}

typedef int (__cdecl *split_callback)(const unsigned char *data, int len);

/* Reverse P/Invoke: call back into managed code with pointer+length,
 * return whatever the delegate computed. */
__declspec(dllexport) int __cdecl rt_call_back(split_callback cb)
{
    static const unsigned char msg[] = "callback-bytes";
    if (!cb)
        return -1;
    return cb(msg, (int)(sizeof(msg) - 1));
}
