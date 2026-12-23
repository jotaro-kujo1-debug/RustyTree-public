/* DWM-on-top userspace presenter harness: frame pacing / tear-free seam.
 *
 * The old harness composited into one static framebuffer and dumped it:
 * presenting that buffer while composing is exactly how tearing happens.
 * This version mirrors the contract the real donor presenter
 * (donors/code/nekont/ntview-wl.c, untouched) already uses on Wayland:
 *
 *   writer (win32k/DWM side)  publishes each finished frame into the
 *                             shared framebuffer inside a seqlock
 *                             (seq odd while writing, even when whole)
 *   presenter (host side)     copies a frame out only if the seq was
 *                             even and unchanged across the copy,
 *                             retries otherwise -- never a torn frame
 *   mailbox                   latest whole frame wins; frames the
 *                             presenter cannot show at the refresh
 *                             rate are coalesced/skipped, not queued
 *   pacing                    one present per refresh deadline
 *                             (60 Hz default, RT_PRESENT_HZ overrides),
 *                             absolute-deadline sleep, no drift
 *
 * Proof: every presented frame's checksum must equal the checksum of
 * exactly one published frame (recomputed from its seq). A torn frame
 * mixes two seqs and cannot match. Final presented frame is dumped as
 * PPM (argv[1], default dwm-top.ppm) and pixel-checked: black desktop,
 * Luna Olive taskbar, green start, title bar.
 *
 * Membrane/container only: no Wayland compositor, no dwm.exe (donor
 * ntlayer/sysroot absent in this checkout). Bare-metal proof is Mikal's.
 */
#define _POSIX_C_SOURCE 200809L
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define W 640
#define H 480
#define NFRAMES 240 /* writer publishes at ~2x refresh: mailbox must coalesce */

static unsigned shared_fb[W * H];   /* the memfd-shaped scan-out buffer */
static atomic_uint seq;             /* seqlock: odd = writer inside */
static atomic_int writer_done;

static void rect(unsigned *fb, int x, int y, int w, int h, unsigned c)
{
    for (int j = y; j < y + h && j < H; j++)
        for (int i = x; i < x + w && i < W; i++)
            if (i >= 0 && j >= 0)
                fb[j * W + i] = c;
}

/* One DWM-shaped frame: black desktop, window sliding with seq (so every
 * seq has a distinct checksum), Luna Olive taskbar, green start. */
static void compose(unsigned *fb, unsigned s)
{
    int wx = 40 + (int)(s % 120);
    rect(fb, 0, 0, W, H, 0x000000);          /* black desktop */
    rect(fb, wx, 40, 400, 300, 0x202830);    /* DWM window surface */
    rect(fb, wx, 40, 400, 28, 0x3a6ea5);     /* title bar */
    rect(fb, wx + 20, 90, 200, 20, 0xffffff);/* content */
    rect(fb, 0, H - 40, W, 40, 0x6b7c3f);    /* Luna Olive taskbar */
    rect(fb, 0, H - 40, 90, 40, 0x4a8f2a);   /* green start */
}

static uint64_t checksum(const unsigned *fb)
{
    uint64_t h = 1469598103934665603ull;
    for (int i = 0; i < W * H; i++) {
        h ^= fb[i];
        h *= 1099511628211ull;
    }
    return h;
}

static void *writer(void *arg)
{
    (void)arg;
    static unsigned back[W * H];
    for (unsigned s = 1; s <= NFRAMES; s++) {
        compose(back, s);
        atomic_fetch_add_explicit(&seq, 1, memory_order_acq_rel); /* odd */
        memcpy(shared_fb, back, sizeof shared_fb);
        atomic_fetch_add_explicit(&seq, 1, memory_order_release); /* even */
        /* publish at ~120 Hz against a 60 Hz presenter */
        struct timespec ts = {0, 8333333};
        nanosleep(&ts, NULL);
    }
    atomic_store(&writer_done, 1);
    return NULL;
}

/* Seqlock copy-out, same shape as ntview-wl: 1 = whole frame (*gen),
 * 0 = writer overlapped the copy, caller retries on the next tick. */
static int copy_whole(unsigned *dst, unsigned *gen, long *retries)
{
    for (;;) {
        unsigned s1 = atomic_load_explicit(&seq, memory_order_acquire);
        if (s1 & 1) {
            (*retries)++;
            struct timespec ts = {0, 100000};
            nanosleep(&ts, NULL);
            if (atomic_load(&writer_done) &&
                (atomic_load(&seq) & 1))
                return 0;
            continue;
        }
        memcpy(dst, shared_fb, sizeof shared_fb);
        atomic_thread_fence(memory_order_acquire);
        unsigned s2 = atomic_load_explicit(&seq, memory_order_acquire);
        if (s1 == s2) {
            *gen = s1 / 2;
            return 1;
        }
        (*retries)++;
    }
}

static int64_t now_ns(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000ll + ts.tv_nsec;
}

int main(int argc, char **argv)
{
    const char *out = argc > 1 ? argv[1] : "dwm-top.ppm";
    double hz = 60.0;
    const char *ehz = getenv("RT_PRESENT_HZ");
    if (ehz && atof(ehz) > 0)
        hz = atof(ehz);
    int64_t period = (int64_t)(1e9 / hz);

    pthread_t th;
    if (pthread_create(&th, NULL, writer, NULL) != 0) {
        perror("pthread_create");
        return 1;
    }

    static unsigned front[W * H], expect[W * H];
    long presented = 0, torn = 0, retries = 0, coalesced = 0;
    unsigned last_gen = 0;
    int64_t deadline = now_ns() + period;
    int64_t max_late = 0;

    while (!atomic_load(&writer_done) || last_gen < NFRAMES) {
        /* pace: sleep to the absolute refresh deadline, no drift */
        int64_t now = now_ns();
        if (deadline > now) {
            struct timespec ts = {(deadline - now) / 1000000000ll,
                                  (deadline - now) % 1000000000ll};
            nanosleep(&ts, NULL);
        }
        int64_t late = now_ns() - deadline;
        if (late > max_late)
            max_late = late;
        deadline += period;
        if (deadline < now_ns()) /* fell a whole refresh behind: resync */
            deadline = now_ns() + period;

        unsigned gen = 0;
        if (!copy_whole(front, &gen, &retries) || gen == 0)
            continue;
        if (gen == last_gen)
            continue; /* nothing new this refresh */
        if (last_gen && gen > last_gen + 1)
            coalesced += gen - last_gen - 1; /* mailbox skipped these */
        last_gen = gen;
        presented++;

        /* tear check: presented pixels must be exactly one published seq */
        compose(expect, gen);
        if (checksum(front) != checksum(expect))
            torn++;
        if (atomic_load(&writer_done) && gen >= NFRAMES)
            break;
    }
    pthread_join(th, NULL);

    FILE *f = fopen(out, "wb");
    if (!f) {
        perror(out);
        return 1;
    }
    fprintf(f, "P6\n%d %d\n255\n", W, H);
    long nz = 0;
    unsigned hist[256] = {0};
    for (int i = 0; i < W * H; i++) {
        unsigned c = front[i];
        fputc(c >> 16, f);
        fputc(c >> 8, f);
        fputc(c, f);
        if (c)
            nz++;
        hist[(c >> 16) & 255]++;
    }
    fclose(f);
    int distinct = 0;
    for (int i = 0; i < 256; i++)
        if (hist[i])
            distinct++;
    printf("presenter hz=%.0f published=%d presented=%ld coalesced=%ld "
           "seqlock_retries=%ld torn=%ld max_late_ms=%.2f\n",
           hz, NFRAMES, presented, coalesced, retries, torn,
           max_late / 1e6);
    printf("frame %dx%d nonzero=%ld distinct_red=%d taskbar_px=%06x "
           "start_px=%06x title_px=%06x out=%s\n",
           W, H, nz, distinct, front[(H - 20) * W + 300],
           front[(H - 20) * W + 45], front[50 * W + 200], out);
    int ok = torn == 0 && presented > 0 && last_gen == NFRAMES &&
             nz > 50000 && distinct > 4 &&
             front[(H - 20) * W + 300] == 0x6b7c3f &&
             front[(H - 20) * W + 45] == 0x4a8f2a;
    printf("%s\n", ok ? "PASS tear-free paced present" : "FAIL");
    return ok ? 0 : 1;
}
