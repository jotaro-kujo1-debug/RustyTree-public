/* Friday proof caller: dlopen the adapter .so, call unixlib table.
   Not a Wine run. Wine 12 link is the next step. */
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef int32_t (*entry_t)(void *);
struct insert_params { uint32_t granted; uint32_t attributes; uint64_t *handle_out; };
struct query_params { uint64_t handle; uint32_t info_class; uint8_t *buffer; uint32_t length; uint32_t *return_length; };
struct close_params { uint64_t handle; };

int main(int argc, char **argv) {
    void *lib = dlopen(argv[1], RTLD_NOW);
    if (!lib) { printf("dlopen fail: %s\n", dlerror()); return 1; }
    entry_t *table = (entry_t *)dlsym(lib, "__wine_unix_call_funcs");
    if (!table) { printf("no table\n"); return 1; }
    int32_t st = table[0](NULL); /* NK_OM_INIT */
    printf("init status=0x%08x\n", (uint32_t)st);
    uint64_t handle = UINT64_MAX;
    struct insert_params ip = { 0x1f0001, 0x02, &handle };
    st = table[1](&ip);
    printf("insert status=0x%08x handle=%llu\n", (uint32_t)st, (unsigned long long)handle);
    uint8_t buf[64]; uint32_t ret = 0;
    struct query_params qp = { handle, 0, buf, 56, &ret };
    st = table[2](&qp);
    uint32_t granted; memcpy(&granted, buf + 4, 4);
    printf("query basic status=0x%08x ret=%u granted=0x%x\n", (uint32_t)st, ret, granted);
    qp.info_class = 1; qp.length = 0;
    st = table[2](&qp);
    printf("query name short status=0x%08x ret=%u\n", (uint32_t)st, ret);
    qp.info_class = 2;
    st = table[2](&qp);
    printf("query class2 status=0x%08x (not supported, Wine fallback)\n", (uint32_t)st);
    struct close_params cp = { handle };
    st = table[3](&cp);
    printf("close status=0x%08x\n", (uint32_t)st);
    st = table[3](&cp);
    printf("close again status=0x%08x (invalid handle)\n", (uint32_t)st);
    return 0;
}
