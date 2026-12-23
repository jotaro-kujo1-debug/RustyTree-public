/* event_win.c — services 3/4 named event signal/wait-check.
 *
 * Real guest named manual-reset events: CreateEventA creates or
 * opens by name, SetEvent signals, WaitForSingleObject(h, 0) is
 * the non-blocking check (WAIT_OBJECT_0 = signaled, WAIT_TIMEOUT
 * = status 258, a normal not-yet answer). Handles are retained
 * in a small table for the answerer's lifetime, mirroring the
 * nk-object event table: a wait-check before any signal creates
 * the unsignaled event and answers 258, and a later signal on
 * the same name sticks until the answerer exits. Manual-reset,
 * so wait-check never consumes the signal.
 *
 * Names are session-local unless the caller passes a Global\
 * prefix (core allows backslash). Win32 errors map to NTSTATUS:
 * access denied -> STATUS_ACCESS_DENIED, else
 * STATUS_UNSUCCESSFUL. Table full -> STATUS_BUFFER_TOO_SMALL,
 * fail closed, nothing signaled half-way.
 */
#include "event_win.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define STATUS_UNSUCCESSFUL ((int32_t)0xC0000001u)
#define STATUS_ACCESS_DENIED ((int32_t)0xC0000022u)
#define EVENT_TABLE_MAX 64

static struct {
    char name[SEAT_MAX_EVENT_NAME + 1];
    HANDLE handle;
} event_table[EVENT_TABLE_MAX];
static int event_count = 0;

static int32_t map_error(DWORD err)
{
    if (err == ERROR_ACCESS_DENIED)
        return STATUS_ACCESS_DENIED;
    return STATUS_UNSUCCESSFUL;
}

static HANDLE event_handle(const char *name, int32_t *status)
{
    int i;
    HANDLE h;

    for (i = 0; i < event_count; i++)
        if (strcmp(event_table[i].name, name) == 0)
            return event_table[i].handle;
    if (event_count >= EVENT_TABLE_MAX) {
        *status = STATUS_BUFFER_TOO_SMALL;
        return NULL;
    }
    h = CreateEventA(NULL, TRUE, FALSE, name);
    if (!h) {
        DWORD err = GetLastError();
        fprintf(stderr, "CreateEventA(%s) failed: %lu\n", name, err);
        fflush(stderr);
        *status = map_error(err);
        return NULL;
    }
    strcpy(event_table[event_count].name, name);
    event_table[event_count].handle = h;
    event_count++;
    return h;
}

int32_t event_win_event(void *ctx, int signal, const char *name)
{
    int32_t status = STATUS_OK;
    HANDLE h;

    (void)ctx;
    h = event_handle(name, &status);
    if (!h)
        return status;
    if (signal) {
        if (!SetEvent(h)) {
            DWORD err = GetLastError();
            fprintf(stderr, "SetEvent(%s) failed: %lu\n", name, err);
            fflush(stderr);
            return map_error(err);
        }
        printf("event signaled: %s\n", name);
        fflush(stdout);
        return STATUS_OK;
    }
    switch (WaitForSingleObject(h, 0)) {
    case WAIT_OBJECT_0:
        return STATUS_OK;
    case WAIT_TIMEOUT:
        return STATUS_WAIT_TIMEOUT;
    default: {
        DWORD err = GetLastError();
        fprintf(stderr, "WaitForSingleObject(%s) failed: %lu\n",
                name, err);
        fflush(stderr);
        return map_error(err);
    }
    }
}
