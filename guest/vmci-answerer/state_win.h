/* state_win.h — real window state for the Windows guest (75). */
#ifndef STATE_WIN_H
#define STATE_WIN_H
#include "seat_core.h"
int32_t state_win_op(void *ctx, const struct seat_state_req *req,
                     struct seat_window_state *state);
#endif
