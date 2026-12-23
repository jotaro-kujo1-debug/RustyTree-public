/* Own-code PE used as the real binary sliced by rt-slice.
   Built by build.sh into the work dir, never committed. */
#include <stdio.h>
#include <string.h>

static const unsigned char rdata_blob[65536] = {
    [0] = 0x52, [1] = 0x54, [65535] = 0x53
};
static unsigned char data_blob[32768] = { 0x44 };

static unsigned long long fold(const unsigned char *p, unsigned long n) {
    unsigned long long h = 1469598103934665603UL;
    for (unsigned long i = 0; i < n; i++) {
        h ^= p[i];
        h *= 1099511628211UL;
    }
    return h;
}

int main(void) {
    for (unsigned long i = 0; i < sizeof(data_blob); i++)
        data_blob[i] = (unsigned char)(i * 31u + 7u);
    unsigned long long a = fold(rdata_blob, sizeof(rdata_blob));
    unsigned long long b = fold(data_blob, sizeof(data_blob));
    printf("slice_app rdata=%016llx data=%016llx\n", a, b);
    return (a == b) ? 1 : 0;
}
