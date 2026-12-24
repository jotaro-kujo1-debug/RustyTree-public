/* clip_listener.h — guest agent clipboard listener membrane.
 *
 * Relevance, plain: RustyTree runs Windows apps native-like
 * on Linux under one root/session/shell/profile, and the
 * clipboard is part of that one profile: what a Windows app
 * copies in the guest session has to be what the Linux side
 * pastes, and the other way round. svc85 already carries
 * the format advertisement and delayed-render agreement
 * across the seat; this listener is the guest agent half
 * that notices the guest clipboard changed and speaks
 * svc85 (arm/advertise/clear/supply) so the one profile's
 * clipboard crosses the fence. UE-V + NK arms + Wine Mono +
 * fences shape; arms off NK, NK upstream untouched.
 *
 * Membrane exact: the change source is injected, exactly
 * like the registry/window/spawn callbacks in seat_core.h.
 * No real Windows clipboard API is called here, no
 * Wayland/X11 clipboard is read or written, and
 * established=false in every outcome. The harness drives a
 * fake source and the real source core over fake ops; the
 * real source (clip_source.c + clip_source_win.c:
 * message-only clipboard-format listener window +
 * sequence-number poll in the guest session) is wired
 * into main_win.c behind the RT_CLIP_LISTEN opt-in.
 * CF_HDROP file lists ride the same advertise/supply
 * path (canonical seat list). Shared-root mapping +
 * host->guest write done 2026-12-23 (membrane).
 * Nothing here has run in a guest or on a
 * PC/VM.
 *
 * Shape: the agent loop that already serves seat
 * connections calls clip_listener_poll() between
 * connections (main_win.c / seat_tcp_linux.c); there is no
 * parallel listener thread. One poll does one step, in
 * this order:
 *   1. If the host left a delayed-render ticket outstanding
 *      (svc85 request), render that one format from the
 *      source and answer with the svc85 supply verb.
 *   2. Else consume at most one change notification from
 *      the source and translate it: changed -> svc85
 *      advertise (formats only, delayed render), cleared
 *      -> svc85 clear.
 * All state changes go through the svc85 wire via
 * seat_dispatch, so binding, generation, ticket and
 * refusal semantics are the seat state machine's, never a
 * second copy. Payload bytes travel only inside the
 * supply verb's hex; outcomes and logs carry lengths only.
 *
 * Fail closed: no source, bad session/user, or an svc85
 * arm refusal means the listener does not start. A
 * malformed notification (bad kind, oversize or
 * wire-unsafe format list) is refused whole before
 * anything is sent. Unknown/duplicate/over-cap formats
 * are refused by svc85 itself, accepted=0, state
 * unchanged. A render that errors, is empty, or cannot
 * fit one seat frame hex-encoded is answered with an
 * empty supply, which consumes the ticket exactly once
 * with the svc85 empty-payload refusal recorded, so a
 * stuck ticket never blocks the next paste; rendered
 * records are unchanged. Duplicate notifications (same
 * source sequence number) are skipped without moving the
 * generation. Stop only stops polling: it consumes no
 * notification, clears nothing, and disarms nothing, so
 * stop/restart cannot corrupt the seat state; restart
 * re-arms the same owner (svc85 idempotent) and the
 * sequence dedupe survives.
 */
#ifndef CLIP_LISTENER_H
#define CLIP_LISTENER_H

#include "seat_core.h"

#include <stddef.h>
#include <stdint.h>

#define CLIP_LISTENER_MAX_USER 128u
#define CLIP_LISTENER_MAX_FORMATS_CSV 255u

enum clip_change_kind {
    CLIP_CHANGE_NONE = 0,
    CLIP_CHANGE_CHANGED = 1, /* formats_csv names the new set */
    CLIP_CHANGE_CLEARED = 2  /* clipboard emptied */
};

/* One clipboard change notification from the source.
 * seq is the source sequence number (Windows
 * GetClipboardSequenceNumber shape): it changes on every
 * real change, so a re-delivered notification carries the
 * same seq and is deduped. formats_csv is the svc85 token
 * list ("cf-unicodetext,cf-hdrop") for CHANGED, ignored
 * for CLEARED. */
struct clip_change_event {
    uint32_t kind;
    uint64_t seq;
    char formats_csv[CLIP_LISTENER_MAX_FORMATS_CSV + 1];
};

/* Change source, injected. poll returns 1 with one event
 * filled, 0 when nothing changed, -1 on source error.
 * render produces the delayed-render bytes for one
 * advertised format token into out[0..cap): STATUS_OK
 * with *out_len set, STATUS_BUFFER_TOO_SMALL when the
 * payload exceeds cap, or another NTSTATUS. The listener
 * caps cap at what fits one svc85 frame hex-encoded, so
 * BUFFER_TOO_SMALL is the honest oversize answer. */
typedef int (*clip_poll_fn)(void *ctx,
                            struct clip_change_event *ev);
typedef int32_t (*clip_render_fn)(void *ctx,
                                  const char *format_token,
                                  uint8_t *out, size_t cap,
                                  size_t *out_len);

/* Host->guest write callback, injected like poll/render:
 * entries are seat-payload records (token + host-bridge
 * supply bytes) for one generation; the writer validates,
 * builds, and writes the real guest clipboard
 * (clip_source_write). STATUS_OK only when written. */
struct clip_write_entry;
/* Virtual-file chunk source, injected: bytes of virtual
 * file `index` at exact `offset` into out[0..cap)
 * (cap = 16 KiB stream chunk cap). STATUS_OK with
 * *out_len (0 only at EOF) and *eof set when the file
 * ends at offset+*out_len; any other status aborts the
 * stream whole. Called only while a svc85 stream is
 * active (paste-time fetch, never at advertisement). */
typedef int32_t (*clip_stream_fn)(void *ctx, uint32_t index,
                                  uint64_t offset,
                                  uint8_t *out, size_t cap,
                                  size_t *out_len, int *eof);
typedef int32_t (*clip_write_fn)(void *ctx,
                                 const struct clip_write_entry *entries,
                                 size_t count);
/* Host->guest virtual-file pull, injected into the
 * virtual writer: sequential bytes of index at exact
 * offset from the seat host-stream queue. STATUS_OK
 * with *out_len>0, or eof with empty out only after
 * finish+exact drain; STATUS_TIMEOUT (0x102) =
 * would-block, never fake EOF; other = aborted. */
typedef int32_t (*clip_pull_fn)(void *ctx, uint32_t index,
                                uint64_t offset,
                                uint8_t *out, size_t cap,
                                size_t *out_len, int *eof);
/* Virtual writer: install a guest IDataObject for the
 * host-supplied descriptor; FileContents GetData
 * pulls chunks via pull/pull_ctx at paste time. */
typedef int32_t (*clip_virtual_write_fn)(
    void *ctx, const uint8_t *descriptor,
    size_t descriptor_len, clip_pull_fn pull,
    void *pull_ctx);

enum clip_listener_outcome_kind {
    CLIP_LISTENER_STOPPED = 0,  /* not running, source untouched */
    CLIP_LISTENER_IDLE = 1,     /* running, nothing to do */
    CLIP_LISTENER_DUPLICATE = 2,/* same seq re-delivered, skipped */
    CLIP_LISTENER_ADVERTISED = 3,
    CLIP_LISTENER_CLEARED = 4,
    CLIP_LISTENER_SUPPLIED = 5, /* ticket answered with bytes */
    CLIP_LISTENER_REFUSED = 6,  /* fail closed, state unchanged
                                   (empty-supply ticket consume
                                   is the one recorded refusal) */
    CLIP_LISTENER_WRITTEN = 7,  /* host-origin supply written
                                   to the guest clipboard once */
    CLIP_LISTENER_STREAMED = 8  /* virtual-file stream
                                   answered chunk by chunk
                                   and finished exact */
};

/* One poll step's result. Lengths and ids only, payload
 * bytes never appear here; established is always 0. */
struct clip_listener_outcome {
    int kind;
    uint64_t generation;
    uint64_t ticket;
    size_t bytes;
    int established;
};

struct clip_listener {
    int running;
    uint32_t session;
    char user[CLIP_LISTENER_MAX_USER + 1];
    clip_poll_fn poll;
    clip_render_fn render;
    void *ctx;
    int have_seq;
    uint64_t last_seq;
    uint64_t generation;
    /* Host->guest writer (optional; NULL = seat records
     * only, exactly as before). supplied_generation is
     * the generation this listener itself supplied from
     * the guest clipboard (never written back: no echo);
     * attempted_generation is the last host generation a
     * write was attempted for (once per generation, a
     * refusal is not retried until a new host copy). */
    clip_write_fn write;
    void *write_ctx;
    clip_virtual_write_fn virtual_write;
    void *virtual_write_ctx;
    uint64_t pull_generation;
    clip_stream_fn stream;
    void *stream_ctx;
    int have_supplied;
    uint64_t supplied_generation;
    int have_attempted;
    uint64_t attempted_generation;
    /* Format mask of the last write attempt at
     * attempted_generation (bit0 cf-unicodetext, bit1
     * cf-text, bit2 cf-hdrop): host formats arrive one
     * host-supply at a time, so a generation is written
     * again (all rendered formats, one atomic set) when
     * its rendered set grows, never retried unchanged. */
    int attempted_mask;
};

void clip_listener_init(struct clip_listener *l);

/* Start listening for session+user over the injected
 * source: validates arguments, then binds through the
 * svc85 arm verb (first arm wins; same owner re-arm is
 * idempotent; a different armed owner refuses). Returns 0
 * running, -1 refused and not running, seat state
 * unchanged. Starting an already-running listener
 * refuses; stop first. */
int clip_listener_start(struct clip_listener *l,
                        uint32_t session, const char *user,
                        clip_poll_fn poll,
                        clip_render_fn render, void *ctx);

/* Stop polling. Consumes nothing, clears nothing,
 * disarms nothing; seat state and seq dedupe survive for
 * a restart with the same owner. */
void clip_listener_stop(struct clip_listener *l);

/* Install the host->guest writer (clip_source_write over
 * the real source in main_win.c). Poll order: pending
 * host ticket first, then a host-origin rendered supply
 * at the current generation is written once, then guest
 * change notifications. Guards: listener running, armed
 * session matches, generation current, generation not
 * supplied by this listener and not already attempted.
 * Returns 0 installed, -1 refused (NULL listener/fn). */
int clip_listener_set_writer(struct clip_listener *l,
                             clip_write_fn write, void *ctx);

/* Install the virtual-file chunk source
 * (clip_source_stream_chunk over the real source in
 * main_win.c). Without it an active svc85 stream is
 * aborted whole on poll, never faked. Returns 0
 * installed, -1 refused (NULL listener/fn). */
int clip_listener_set_virtual_writer(
    struct clip_listener *l,
    clip_virtual_write_fn write, void *ctx);
int clip_listener_set_stream(struct clip_listener *l,
                             clip_stream_fn stream, void *ctx);

/* One listener step (see header shape). Fills *outcome
 * when non-NULL. Returns the outcome kind, or -1 on a
 * NULL listener. */
int clip_listener_poll(struct clip_listener *l,
                       struct clip_listener_outcome *outcome);

#endif
