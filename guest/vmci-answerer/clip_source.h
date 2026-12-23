/* clip_source.h — real guest clipboard change source core.
 *
 * Relevance, plain: this moves RustyTree toward Windows
 * apps running native-like on Linux under one
 * root/session/shell/profile, because the guest clipboard
 * must report real changes through the seat (svc85)
 * instead of a fake injected source, so host and guest
 * share one clipboard truth. UE-V + NK arms + Wine Mono +
 * fences shape; arms off NK, NK upstream untouched.
 *
 * Shape: clip_listener.c already speaks svc85 from an
 * injected poll/render pair. This is that pair, driven by
 * the real Windows clipboard through a small ops vtable
 * (clip_source_win.c: message-only HWND_MESSAGE window
 * registered with AddClipboardFormatListener,
 * WM_CLIPBOARDUPDATE sets a dirty flag,
 * GetClipboardSequenceNumber polled as fallback/dedupe,
 * OpenClipboard + CF_UNICODETEXT read for delayed
 * render). The portable core here owns every decision —
 * sequence dedupe, dirty/sequence coalescing, fail-closed
 * examination, UTF-16LE -> UTF-8 conversion — so the
 * Linux harness tests the exact logic with fake ops,
 * same pattern as the registry/window/spawn callbacks.
 * No new thread: start/poll/render/stop all run on the
 * accept-loop thread that created the message-only
 * window, and the window's queued WM_CLIPBOARDUPDATE
 * messages are pumped (PeekMessage) inside poll, between
 * seat connections. A change is therefore noticed at the
 * next poll, coalesced to the latest sequence number;
 * sequence comparison (not the message) is the truth, so
 * a late or missed message cannot lose or duplicate a
 * change. Membrane exact: established=false always (the
 * listener/svc85 layer owns that flag), payload bytes
 * never logged or echoed, no host Wayland/X11 clipboard
 * touched, CF_HDROP deferred (never advertised, render
 * refused), not proven in a guest or on a PC/VM.
 *
 * Exact semantics:
 * - Sequence numbers are the Windows DWORD counter,
 *   zero-extended. 0 means no WINSTA_ACCESSCLIPBOARD
 *   access (Microsoft docs): poll fails closed (-1,
 *   listener REFUSED, state unchanged) and retries next
 *   poll; the sequence is never consumed on failure.
 *   Comparison is equality only, never greater-than, so
 *   DWORD wrap is handled except the 2^32-change alias.
 * - First poll after init: current text (if any) is
 *   emitted once as CHANGED cf-unicodetext so the host
 *   learns the clipboard the guest already holds; empty
 *   or non-text baselines silently (no clear churn).
 * - A sequence change (dirty message or poll fallback,
 *   coalesced to one event at the latest sequence):
 *   text available -> CHANGED cf-unicodetext (the only
 *   format advertised; CF_HDROP/CF_DIB/PNG are not
 *   renderable yet and are never advertised); no text
 *   after text was advertised -> CLEARED once; repeated
 *   non-text/empty changes update the sequence silently
 *   (seat already clear, no generation churn). Seat
 *   "clear" therefore means "no advertised format", not
 *   literally an empty Windows clipboard.
 * - Examination opens the clipboard (OpenClipboard) and
 *   captures the sequence number while it is held, so
 *   the event sequence names the state actually examined.
 *   OpenClipboard failure (another window holds it) =
 *   poll -1, sequence not consumed, retry next poll.
 * - Render (delayed, on host ticket): only
 *   cf-unicodetext; any other token =
 *   STATUS_NOT_IMPLEMENTED. OpenClipboard/lock failure,
 *   vanished text, or a sequence that moved since the
 *   advertisement (stale generation) fail closed with an
 *   error status, which the listener answers with the
 *   empty supply that consumes the ticket exactly once.
 *   Supply bytes are UTF-8, no terminator: one trailing
 *   U+0000 terminator from CF_UNICODETEXT is stripped,
 *   embedded U+0000 is preserved as a 0x00 byte (the
 *   svc85 hex supply is length-carried), a valid
 *   surrogate pair becomes its codepoint, a lone
 *   surrogate becomes U+FFFD. Oversize for the caller's
 *   cap (one svc85 frame hex-encoded, enforced by the
 *   listener) = STATUS_BUFFER_TOO_SMALL whole, never
 *   truncated, partial output wiped.
 * - Own-change echo: this source is read-only — it never
 *   calls SetClipboardData, and the svc85 supply path
 *   writes only the seat record, never the Windows
 *   clipboard — so a supply cannot retrigger
 *   WM_CLIPBOARDUPDATE. clip_source_note_own_change() is
 *   the seam for a future host->guest write path: record
 *   the sequence after writing and the echo dedupes.
 * - Stop/start: stop unregisters/destroys the window
 *   (ops stop) and clears the dirty flag; the sequence
 *   dedupe and advertised-text state survive, so restart
 *   with the same sequence emits nothing and a change
 *   made while stopped is emitted once after restart.
 */
#ifndef CLIP_SOURCE_H
#define CLIP_SOURCE_H

#include "clip_listener.h"

#include <stddef.h>
#include <stdint.h>

/* Ops over the real clipboard (clip_source_win.c) or a
 * fake (harness). All called on one thread.
 * start/stop: create/destroy the listener window;
 *   0 ok, -1 fail closed (nothing registered).
 * pump_dirty: drain queued window messages; 1 if a
 *   WM_CLIPBOARDUPDATE arrived since the last pump,
 *   0 if none, -1 on error. Clears the flag it reports.
 * sequence: GetClipboardSequenceNumber; 0 = no access.
 * examine: OpenClipboard, capture sequence while held,
 *   report CF_UNICODETEXT availability, CloseClipboard.
 *   0 ok, -1 open failure (nothing examined).
 * read_text: OpenClipboard, capture sequence while held,
 *   copy CF_UNICODETEXT UTF-16 units (terminator
 *   included when present) into units[0..cap), close.
 *   Returns CLIP_READ_OK (*units_out = total units,
 *   <= cap), CLIP_READ_NO_TEXT (format absent/vanished),
 *   CLIP_READ_TOO_SMALL (*units_out = total units > cap,
 *   only cap units copied, caller refuses whole), or
 *   CLIP_READ_ERROR (open/lock failure). The clipboard
 *   handle is system-owned: copied while locked and
 *   open, never freed, never used after close. */
enum clip_read_result {
    CLIP_READ_OK = 0,
    CLIP_READ_NO_TEXT = 1,
    CLIP_READ_TOO_SMALL = 2,
    CLIP_READ_ERROR = -1
};

struct clip_source_ops {
    int (*start)(void *ctx);
    void (*stop)(void *ctx);
    int (*pump_dirty)(void *ctx);
    uint32_t (*sequence)(void *ctx);
    int (*examine)(void *ctx, uint32_t *seq_out,
                   int *has_text_out);
    int (*read_text)(void *ctx, uint16_t *units,
                     size_t cap_units, size_t *units_out,
                     uint32_t *seq_out);
};

struct clip_source {
    const struct clip_source_ops *ops;
    void *ctx;
    int started;
    int have_seq;
    uint32_t last_seq;
    int dirty_pending;
    int emitted_text; /* last event advertised text */
};

void clip_source_init(struct clip_source *s,
                      const struct clip_source_ops *ops,
                      void *ctx);

/* Start the ops window and begin reporting. Dedupe state
 * from a previous run survives (restart semantics).
 * Returns 0 running, -1 refused (bad ops, already
 * started, or ops start failure; nothing registered). */
int clip_source_start(struct clip_source *s);

/* Stop reporting and unregister the window. Sequence
 * dedupe and advertised-text state survive for restart. */
void clip_source_stop(struct clip_source *s);

/* Record a sequence number this agent itself caused (a
 * future host->guest clipboard write), so its
 * WM_CLIPBOARDUPDATE echo dedupes instead of
 * re-advertising. The current source never writes the
 * Windows clipboard, so nothing calls this yet. */
void clip_source_note_own_change(struct clip_source *s,
                                 uint32_t seq);

/* clip_poll_fn / clip_render_fn pair for
 * clip_listener_start, ctx = struct clip_source. */
int clip_source_poll(void *ctx, struct clip_change_event *ev);
int32_t clip_source_render(void *ctx, const char *format_token,
                           uint8_t *out, size_t cap,
                           size_t *out_len);

/* UTF-16 units -> UTF-8, exact bounds. One trailing
 * U+0000 terminator stripped; embedded U+0000 kept as
 * 0x00; surrogate pair -> codepoint; lone surrogate ->
 * U+FFFD. STATUS_OK with *out_len set (0 for empty /
 * terminator-only), STATUS_BUFFER_TOO_SMALL whole when
 * cap is short (partial output wiped, *out_len 0),
 * STATUS_INVALID_PARAMETER on NULL arguments. */
int32_t clip_utf16_to_utf8(const uint16_t *units, size_t n_units,
                           uint8_t *out, size_t cap,
                           size_t *out_len);

#endif
