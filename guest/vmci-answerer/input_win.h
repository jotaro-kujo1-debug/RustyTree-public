/* input_win.h — real SendInput injection for the Windows guest. */
#ifndef INPUT_WIN_H
#define INPUT_WIN_H
#include "seat_core.h"
int32_t input_win_inject(void *ctx, const struct seat_input_event *ev,
                         uint32_t *injected);
#endif
