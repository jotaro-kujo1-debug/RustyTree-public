/* rt_lxbar.c - see rt_lxbar.h. Portable, no allocation. */
#include "rt_lxbar.h"

uint64_t rt_lxbar_memory_length(uint32_t type, uint32_t flags,
                                uint64_t raw_length)
{
    if (type == RT_CM_MEMORY)
        return raw_length;
    if (type != RT_CM_MEMORY_LARGE)
        return 0;
    switch (flags & (RT_CM_MEM_LARGE_40 | RT_CM_MEM_LARGE_48 |
                     RT_CM_MEM_LARGE_64)) {
    case RT_CM_MEM_LARGE_40: return raw_length << 8;
    case RT_CM_MEM_LARGE_48: return raw_length << 16;
    case RT_CM_MEM_LARGE_64: return raw_length << 32;
    default: return 0; /* large with no/ambiguous scale: invalid */
    }
}

static int is_candidate(const struct rt_lxbar_resource *r)
{
    if (r->type != RT_CM_MEMORY && r->type != RT_CM_MEMORY_LARGE)
        return 0;
    if (r->flags & (RT_CM_MEM_READ_ONLY | RT_CM_MEM_WRITE_ONLY))
        return 0; /* ring is read/write both ways */
    if (r->start == 0 || (r->start & 0xfffu) != 0)
        return 0; /* PCI BARs are page-aligned, never at 0 */
    if (r->length < RT_LXRING_SHM_SIZE)
        return 0; /* BAR0 registers / MSI-X BAR live below this */
    return 1;
}

rt_status rt_lxbar_select(const struct rt_lxbar_resource *res,
                          uint32_t count,
                          struct rt_lxbar_pick *pick)
{
    uint32_t i, found = 0;
    if (!res || !count || !pick)
        return RT_STATUS_INVALID_PARAMETER;
    pick->index = 0;
    pick->start = 0;
    pick->length = 0;
    for (i = 0; i < count; i++) {
        if (!is_candidate(&res[i]))
            continue;
        found++;
        pick->index = i;
        pick->start = res[i].start;
        pick->length = res[i].length;
    }
    if (found == 0)
        return RT_STATUS_NOT_IMPLEMENTED; /* no shared-memory BAR */
    if (found > 1) {
        pick->index = 0;
        pick->start = 0;
        pick->length = 0;
        return RT_STATUS_INVALID_PARAMETER; /* ambiguous, no guess */
    }
    return RT_STATUS_SUCCESS;
}
