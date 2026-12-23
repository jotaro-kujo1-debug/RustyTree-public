/* test_lxbar.c - membrane test for BAR selection. Resource lists
 * are hand-built shapes of what PnP hands a START_DEVICE IRP for
 * an ivshmem PDO; no guest, no driver load, no BAR touched. */
#include <stdio.h>
#include "rt_lxbar.h"

static int checks, failures;
#define CHECK(cond, name) do { \
    checks++; \
    if (!(cond)) { failures++; printf("FAIL %s\n", name); } \
    else printf("ok %s\n", name); \
} while (0)

int main(void)
{
    struct rt_lxbar_pick pick;
    rt_status st;

    /* ivshmem-doorbell shape: BAR0 regs, BAR1 MSI-X, interrupt,
     * BAR2 shared memory 1 MiB. Pick must be BAR2, index 3. */
    const struct rt_lxbar_resource doorbell[] = {
        { RT_CM_MEMORY, 0x80, 0xfebf0000ULL, 256 },
        { RT_CM_MEMORY, 0x80, 0xfebf1000ULL, 8192 },
        { 2 /* interrupt */, 0, 0, 0 },
        { RT_CM_MEMORY, 0x80, 0x80000000ULL, 1048576 },
    };
    st = rt_lxbar_select(doorbell, 4, &pick);
    CHECK(st == RT_STATUS_SUCCESS && pick.index == 3 &&
          pick.start == 0x80000000ULL && pick.length == 1048576,
          "doorbell shape picks BAR2");

    /* ivshmem-plain shape: no MSI-X BAR. */
    const struct rt_lxbar_resource plain[] = {
        { RT_CM_MEMORY, 0x80, 0xfebf0000ULL, 256 },
        { RT_CM_MEMORY, 0x80, 0x90000000ULL, 131072 },
    };
    st = rt_lxbar_select(plain, 2, &pick);
    CHECK(st == RT_STATUS_SUCCESS && pick.index == 1 &&
          pick.length == 131072, "plain shape picks BAR2");

    /* Exactly ring size is enough; one byte under is not. */
    const struct rt_lxbar_resource exact[] = {
        { RT_CM_MEMORY, 0, 0x100000ULL, RT_LXRING_SHM_SIZE },
    };
    CHECK(rt_lxbar_select(exact, 1, &pick) == RT_STATUS_SUCCESS,
          "exact ring size accepted");
    const struct rt_lxbar_resource under[] = {
        { RT_CM_MEMORY, 0, 0x100000ULL, RT_LXRING_SHM_SIZE - 1 },
    };
    CHECK(rt_lxbar_select(under, 1, &pick) ==
          RT_STATUS_NOT_IMPLEMENTED, "under ring size: no candidate");

    /* Only registers present: no shared memory, fail closed. */
    const struct rt_lxbar_resource regs_only[] = {
        { RT_CM_MEMORY, 0x80, 0xfebf0000ULL, 256 },
    };
    CHECK(rt_lxbar_select(regs_only, 1, &pick) ==
          RT_STATUS_NOT_IMPLEMENTED, "regs only: NOT_IMPLEMENTED");

    /* Two large memory resources: ambiguous, never guess. */
    const struct rt_lxbar_resource two_large[] = {
        { RT_CM_MEMORY, 0, 0x80000000ULL, 1048576 },
        { RT_CM_MEMORY, 0, 0x90000000ULL, 1048576 },
    };
    st = rt_lxbar_select(two_large, 2, &pick);
    CHECK(st == RT_STATUS_INVALID_PARAMETER && pick.start == 0,
          "two large: ambiguous, pick cleared");

    /* Read-only / write-only / unaligned / zero-start large
     * resources are not ring candidates. */
    const struct rt_lxbar_resource bad[] = {
        { RT_CM_MEMORY, RT_CM_MEM_READ_ONLY, 0x80000000ULL, 1048576 },
        { RT_CM_MEMORY, RT_CM_MEM_WRITE_ONLY, 0x90000000ULL, 1048576 },
        { RT_CM_MEMORY, 0, 0xa0000800ULL, 1048576 },
        { RT_CM_MEMORY, 0, 0, 1048576 },
    };
    CHECK(rt_lxbar_select(bad, 4, &pick) == RT_STATUS_NOT_IMPLEMENTED,
          "ro/wo/unaligned/zero excluded");

    /* MemoryLarge length decoding, all three scales + invalid. */
    CHECK(rt_lxbar_memory_length(RT_CM_MEMORY, 0, 4096) == 4096,
          "plain length passthrough");
    CHECK(rt_lxbar_memory_length(RT_CM_MEMORY_LARGE,
          RT_CM_MEM_LARGE_40, 4096) == (4096ULL << 8),
          "large40 shift 8");
    CHECK(rt_lxbar_memory_length(RT_CM_MEMORY_LARGE,
          RT_CM_MEM_LARGE_48, 16) == (16ULL << 16),
          "large48 shift 16");
    CHECK(rt_lxbar_memory_length(RT_CM_MEMORY_LARGE,
          RT_CM_MEM_LARGE_64, 1) == (1ULL << 32),
          "large64 shift 32");
    CHECK(rt_lxbar_memory_length(RT_CM_MEMORY_LARGE, 0, 4096) == 0,
          "large no scale invalid");
    CHECK(rt_lxbar_memory_length(2, 0, 4096) == 0,
          "non-memory length invalid");

    /* A decoded MemoryLarge BAR2 is selectable. */
    const struct rt_lxbar_resource large[] = {
        { RT_CM_MEMORY, 0x80, 0xfebf0000ULL, 256 },
        { RT_CM_MEMORY_LARGE, RT_CM_MEM_LARGE_40, 0x100000000ULL,
          rt_lxbar_memory_length(RT_CM_MEMORY_LARGE,
                                 RT_CM_MEM_LARGE_40, 4096) },
    };
    st = rt_lxbar_select(large, 2, &pick);
    CHECK(st == RT_STATUS_SUCCESS && pick.index == 1 &&
          pick.length == (4096ULL << 8), "memorylarge BAR2 picked");

    CHECK(rt_lxbar_select(NULL, 1, &pick) ==
          RT_STATUS_INVALID_PARAMETER, "null list invalid");
    CHECK(rt_lxbar_select(plain, 0, &pick) ==
          RT_STATUS_INVALID_PARAMETER, "empty list invalid");
    CHECK(rt_lxbar_select(plain, 2, NULL) ==
          RT_STATUS_INVALID_PARAMETER, "null pick invalid");

    printf("lxbar: %d checks, %d failures\n", checks, failures);
    return failures ? 1 : 0;
}
