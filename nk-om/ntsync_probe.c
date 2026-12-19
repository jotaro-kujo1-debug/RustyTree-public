/* NTsync selection probe: event/mutex/semaphore, 5 cycles.
   Holds objects open briefly each cycle so the harness can capture
   lsof /dev/ntsync while Wine is running. Selection itself is proven
   by the harness (device fd held by wineserver/wine), not by this
   probe alone: sync working via fallback must not count as NTsync. */
#include <windows.h>
#include <stdio.h>

int main(void)
{
    int fails = 0;
    for (int i = 0; i < 5; i++) {
        HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
        HANDLE mu = CreateMutexA(NULL, FALSE, NULL);
        HANDLE sem = CreateSemaphoreA(NULL, 1, 2, NULL);
        int ok = ev && mu && sem;
        if (ok) ok = WaitForSingleObject(mu, 1000) == WAIT_OBJECT_0;
        if (ok) ok = ReleaseMutex(mu);
        if (ok) ok = WaitForSingleObject(sem, 1000) == WAIT_OBJECT_0;
        if (ok) ok = ReleaseSemaphore(sem, 1, NULL);
        if (ok) ok = SetEvent(ev);
        if (ok) ok = WaitForSingleObject(ev, 1000) == WAIT_OBJECT_0;
        printf("ntsync cycle=%d ok=%d err=%lu\n", i, ok, GetLastError());
        fflush(stdout);
        if (!ok) fails++;
        Sleep(400); /* hold objects for lsof capture */
        if (ev) CloseHandle(ev);
        if (mu) CloseHandle(mu);
        if (sem) CloseHandle(sem);
    }
    printf("ntsync_probe cycles=5 fails=%d\n", fails);
    fflush(stdout);
    return fails ? 1 : 0;
}
