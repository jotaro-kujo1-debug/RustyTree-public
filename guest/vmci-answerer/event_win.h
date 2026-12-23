/* event_win.h — real named events for the Windows guest. */
#ifndef EVENT_WIN_H
#define EVENT_WIN_H
#include "seat_core.h"
int32_t event_win_event(void *ctx, int signal, const char *name);
#endif
