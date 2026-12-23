/* win_list.h — real window lister for the Windows guest. */
#ifndef WIN_LIST_H
#define WIN_LIST_H
#include "seat_core.h"
int32_t win_list_windows(void *ctx, uint8_t *out, size_t out_cap,
                         size_t *out_len);
/* Service 72: same windows, surface metadata lines
 * "hwnd<TAB>pid<TAB>x<TAB>y<TAB>w<TAB>h<TAB>BGRA8<TAB>0<TAB>title".
 * shm_id 0 = stub, no shared buffer yet. */
int32_t win_list_surfaces(void *ctx, uint8_t *out, size_t out_cap,
                          size_t *out_len);
#endif
