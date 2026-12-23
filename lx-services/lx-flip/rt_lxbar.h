/* rt_lxbar.h - pick the ivshmem shared-memory BAR out of a PnP
 * translated resource list. Own code, portable (Linux test +
 * guest driver), no WDM types here so the selection logic is
 * membrane-testable without a guest.
 *
 * Relevance: guest driver ring BAR is the missing wire between
 * the guest agent/driver and the host seat; without BAR2 mapped
 * every forward dispatch fails closed and guest Windows apps
 * cannot reach the Linux host seat.
 *
 * Interface facts (QEMU ivshmem spec, docs/specs/ivshmem-spec):
 * vendor 1af4 device 1110; BAR0 = 256-byte registers, BAR1 =
 * MSI-X table/PBA (doorbell variant only), BAR2 = shared memory
 * object, size a power of two chosen at guest start. Microsoft
 * WDM: IRP_MN_START_DEVICE carries AllocatedResourcesTranslated;
 * CmResourceTypeMemory entries are mapped with MmMapIoSpace and
 * unmapped with MmUnmapIoSpace on stop/remove.
 *
 * Selection rule, fail closed, never guess: a candidate is a
 * read/write memory resource, page-aligned nonzero start, length
 * at least the ring size. BAR0 (256) and the MSI-X BAR are below
 * ring size and excluded by that rule alone. Exactly one
 * candidate must remain; zero or more than one is an error, not
 * a guess at the largest. */
#ifndef RT_LXBAR_H
#define RT_LXBAR_H

#include "rt_lxring.h"

/* CM_PARTIAL_RESOURCE_DESCRIPTOR.Type values (wdm.h facts). */
#define RT_CM_MEMORY       3u
#define RT_CM_MEMORY_LARGE 7u
/* CM memory Flags bits (wdm.h facts). */
#define RT_CM_MEM_READ_ONLY   0x0001u
#define RT_CM_MEM_WRITE_ONLY  0x0002u
#define RT_CM_MEM_LARGE_40    0x0200u
#define RT_CM_MEM_LARGE_48    0x0400u
#define RT_CM_MEM_LARGE_64    0x0800u

struct rt_lxbar_resource {
    uint32_t type;   /* RT_CM_* */
    uint32_t flags;  /* CM memory flags */
    uint64_t start;  /* translated physical start */
    uint64_t length; /* decoded length in bytes */
};

struct rt_lxbar_pick {
    uint32_t index;  /* index into the resource array */
    uint64_t start;
    uint64_t length;
};

/* Decode a CmResourceTypeMemoryLarge length field: the stored
 * Length40/48/64 value is shifted by 8/16/32 per the large flag.
 * Plain memory length passes through. Unknown large flag or a
 * non-memory type returns 0 (invalid, fail closed). */
uint64_t rt_lxbar_memory_length(uint32_t type, uint32_t flags,
                                uint64_t raw_length);

/* Pick the one shared-memory BAR candidate.
 * SUCCESS: exactly one candidate, *pick filled.
 * NOT_IMPLEMENTED: no candidate (no BAR2-sized memory resource).
 * INVALID_PARAMETER: null/empty input, or ambiguous (>1). */
rt_status rt_lxbar_select(const struct rt_lxbar_resource *res,
                          uint32_t count,
                          struct rt_lxbar_pick *pick);

#endif
