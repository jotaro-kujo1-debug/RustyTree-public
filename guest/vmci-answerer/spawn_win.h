/* spawn_win.h — real process spawner for the Windows guest. */
#ifndef SPAWN_WIN_H
#define SPAWN_WIN_H
#include "seat_core.h"
int32_t spawn_win_process(void *ctx, char *cmdline,
                          uint8_t *out, size_t out_cap,
                          size_t *out_len);
#endif
