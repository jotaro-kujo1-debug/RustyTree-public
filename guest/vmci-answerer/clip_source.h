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
 * render). CF_HDROP file lists ride the same path:
 * examination reports CF_HDROP availability, delayed
 * render copies the DROPFILES global and the portable
 * core converts it to the canonical seat file list
 * (UTF-8 absolute guest paths verbatim, one per
 * LF-terminated line; raw DROPFILES never crosses the
 * seat). The portable core here owns every decision —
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
 * touched, not proven in a guest or on a PC/VM. File
 * copy/paste between guest Windows apps and host Linux
 * apps through the one seat clipboard is the point:
 * the unified shell feels like one machine.
 *
 * Exact semantics:
 * - Sequence numbers are the Windows DWORD counter,
 *   zero-extended. 0 means no WINSTA_ACCESSCLIPBOARD
 *   access (Microsoft docs): poll fails closed (-1,
 *   listener REFUSED, state unchanged) and retries next
 *   poll; the sequence is never consumed on failure.
 *   Comparison is equality only, never greater-than, so
 *   DWORD wrap is handled except the 2^32-change alias.
 * - First poll after init: current text and/or file list
 *   (if any) is emitted once as CHANGED so the host
 *   learns the clipboard the guest already holds; empty
 *   or unrenderable baselines silently (no clear churn).
 * - A sequence change (dirty message or poll fallback,
 *   coalesced to one event at the latest sequence):
 *   text and/or CF_HDROP available -> CHANGED with
 *   cf-unicodetext and/or cf-hdrop (CF_DIB/PNG are not
 *   renderable yet and are never advertised); neither
 *   after something was advertised -> CLEARED once;
 *   repeated unrenderable/empty changes update the
 *   sequence silently (seat already clear, no generation
 *   churn). Seat "clear" therefore means "no advertised
 *   format", not literally an empty Windows clipboard.
 * - Examination opens the clipboard (OpenClipboard) and
 *   captures the sequence number while it is held, so
 *   the event sequence names the state actually examined.
 *   OpenClipboard failure (another window holds it) =
 *   poll -1, sequence not consumed, retry next poll.
 * - Render (delayed, on host ticket): cf-unicodetext
 *   (UTF-8 supply) and cf-hdrop (canonical seat file
 *   list from DROPFILES: pFiles offset honored, fWide
 *   required -- ANSI lists refuse NOT_IMPLEMENTED, no
 *   codepage guessed; double-NUL terminated fully
 *   qualified paths, absolute only, relative/dot-
 *   component/control/lone-surrogate refused whole);
 *   any other token = STATUS_NOT_IMPLEMENTED.
 *   OpenClipboard/lock failure,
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
 *   truncated, partial output wiped. Supply-side render
 *   clip_file_list_to_dropfiles() builds a wide
 *   DROPFILES block from a canonical seat list (drive/
 *   UNC paths only; POSIX refuses, no fake mapping).
 * - Host->guest write (2026-12-23, membrane):
 *   clip_source_write() validates/builds text + DROPFILES
 *   blocks (POSIX list entries translated through the
 *   configured shared root, outside-root refused whole)
 *   and calls ops write_formats (real SetClipboardData
 *   in clip_source_win.c, one open/empty/set-all).
 *   Sequence guard: an unseen guest change is never
 *   clobbered. Own-change echo: success notes the new
 *   sequence via clip_source_note_own_change() so the
 *   WM_CLIPBOARDUPDATE echo dedupes; guest-origin supply
 *   is never written back (listener generation tracking).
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
 *   report CF_UNICODETEXT + CF_HDROP availability,
 *   CloseClipboard. 0 ok, -1 open failure.
 * read_hdrop: OpenClipboard, capture sequence while held,
 *   copy the CF_HDROP global (DROPFILES bytes) into
 *   bytes[0..cap), close. Same result codes as read_text
 *   (CLIP_READ_NO_TEXT = format absent/vanished).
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

/* Host->guest write result from the ops layer:
 * OK: every format set, *seq_out is the new clipboard
 *   sequence (captured while still open).
 * REFUSED: nothing changed (alloc/open failure before
 *   EmptyClipboard); retry is a new host copy.
 * CLEARED: EmptyClipboard happened but a SetClipboardData
 *   failed; the guest clipboard is now empty, the core
 *   does not note the sequence so the next poll
 *   advertises the clear and seat truth stays honest.
 *   Win32 has no clipboard transaction; this is stated
 *   exact, never reported as success. */
enum clip_write_result {
    CLIP_WRITE_OK = 0,
    CLIP_WRITE_REFUSED = -1,
    CLIP_WRITE_CLEARED = -2
};

/* One built clipboard block for the ops write: Win32
 * format id + exact bytes (CF_UNICODETEXT UTF-16LE+NUL,
 * CF_TEXT ASCII+NUL, CF_HDROP wide DROPFILES). */
struct clip_write_block {
    uint32_t format;
    const uint8_t *bytes;
    size_t len;
};

/* One seat-payload entry for clip_source_write: svc85
 * token + recorded supply bytes in host-bridge form
 * (cf-unicodetext UTF-16LE+NUL, cf-text ASCII+NUL,
 * cf-hdrop canonical seat file list). */
struct clip_write_entry {
    const char *token;
    const uint8_t *bytes;
    size_t len;
};

struct clip_source_ops {
    int (*start)(void *ctx);
    void (*stop)(void *ctx);
    int (*pump_dirty)(void *ctx);
    uint32_t (*sequence)(void *ctx);
    int (*examine)(void *ctx, uint32_t *seq_out,
                   int *has_text_out, int *has_hdrop_out);
    int (*read_text)(void *ctx, uint16_t *units,
                     size_t cap_units, size_t *units_out,
                     uint32_t *seq_out);
    int (*read_hdrop)(void *ctx, uint8_t *bytes,
                      size_t cap, size_t *bytes_out,
                      uint32_t *seq_out);
    /* write_formats: one OpenClipboard(hwnd) +
     * EmptyClipboard + SetClipboardData per block +
     * CloseClipboard, atomically as far as Win32 allows
     * (all globals allocated/copied before the open, so
     * alloc failure changes nothing). System owns each
     * global on SetClipboardData success (never freed);
     * on failure the caller frees it. Returns enum
     * clip_write_result. */
    int (*write_formats)(void *ctx,
                         const struct clip_write_block *blocks,
                         size_t count, uint32_t *seq_out);
    /* Virtual files: examine_virtual reports
     * FileGroupDescriptorW+FileContents availability
     * (both registered formats present); read_descriptor
     * copies the descriptor HGLOBAL; read_virtual_chunk
     * reads FileContents for one index at an exact offset
     * (IStream sequential read in the Win ops, seek by
     * reopen+skip only forward from the cached stream).
     * Same result codes as read_text; *eof_out set when
     * the file ends at offset+*bytes_out. NULL ops =
     * virtual files never advertised, fail closed. */
    int (*examine_virtual)(void *ctx, int *has_virtual_out);
    int (*read_descriptor)(void *ctx, uint8_t *bytes,
                           size_t cap, size_t *bytes_out,
                           uint32_t *seq_out);
    int (*read_virtual_chunk)(void *ctx, uint32_t index,
                              uint64_t offset, uint8_t *bytes,
                              size_t cap, size_t *bytes_out,
                              int *eof_out, uint32_t *seq_out);
    /* write_virtual: OleSetClipboard IDataObject for
     * the host descriptor, FileContents pulled via
     * pull at paste time. clip_write_result shape.
     * NULL = virtual write refused exact. */
    int (*write_virtual)(void *ctx,
                         const uint8_t *descriptor,
                         size_t descriptor_len,
                         clip_pull_fn pull, void *pull_ctx,
                         uint32_t *seq_out);
};

/* Shared-root config (mirror seat-clipboard SharedRoot):
 * guest drive/UNC prefix <-> host POSIX prefix, explicit
 * input only, nothing hardcoded. Normalized at init:
 * guest backslash separators, no trailing separator
 * (drive root keeps it); host no trailing '/'. */
#define CLIP_SHARED_ROOT_MAX 1024u
struct clip_shared_root {
    int configured;
    char guest[CLIP_SHARED_ROOT_MAX + 1];
    char host[CLIP_SHARED_ROOT_MAX + 1];
};

struct clip_source {
    const struct clip_source_ops *ops;
    void *ctx;
    int started;
    int have_seq;
    uint32_t last_seq;
    int dirty_pending;
    int emitted; /* bit0 text, bit1 hdrop: last advertised */
    struct clip_shared_root root;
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
 * host->guest clipboard write), so its
 * WM_CLIPBOARDUPDATE echo dedupes instead of
 * re-advertising. The current source never writes the
 * Windows clipboard, so nothing calls this yet. */
void clip_source_note_own_change(struct clip_source *s,
                                 uint32_t seq);

/* Validate + normalize a shared-root pair (mirror
 * seat-clipboard SharedRoot::new, same refusals).
 * 0 ok configured, -1 refused whole (root unconfigured). */
int clip_shared_root_init(struct clip_shared_root *root,
                          const char *guest, const char *host);

/* Guest drive/UNC path under the root -> host POSIX
 * path; host POSIX path under the root -> guest path.
 * STATUS_OK with *out_len (no terminator written),
 * STATUS_OBJECT_NAME_NOT_FOUND outside the root,
 * STATUS_INVALID_PARAMETER ambiguous/unconfigured,
 * STATUS_BUFFER_TOO_SMALL short cap. Refused whole,
 * partial output wiped, path never echoed. Same
 * accept/refuse decisions as the Rust mapping. */
int32_t clip_guest_to_host(const struct clip_shared_root *root,
                           const uint8_t *path, size_t len,
                           uint8_t *out, size_t cap,
                           size_t *out_len);
int32_t clip_host_to_guest(const struct clip_shared_root *root,
                           const uint8_t *path, size_t len,
                           uint8_t *out, size_t cap,
                           size_t *out_len);

/* Set the source's shared root for host->guest file
 * writes. 0 ok, -1 refused (bad pair; previous root
 * unchanged). NULL guest/host clears the root. */
int clip_source_set_shared_root(struct clip_source *s,
                                const char *guest,
                                const char *host);

/* Host->guest clipboard write (clip_write_fn shape for
 * clip_listener_set_writer, ctx = struct clip_source):
 * validate + build every block first (text shape,
 * DROPFILES from the canonical list with POSIX paths
 * translated through the shared root, drive/UNC
 * verbatim, outside-root/ambiguous/case-colliding
 * refused whole), sequence guard (started, sequence
 * known and unchanged since the last emitted event, so
 * an unseen guest copy is never clobbered), then one
 * ops write_formats. Success notes the own-change
 * sequence so the WM_CLIPBOARDUPDATE echo dedupes and
 * updates the advertised bits. Any failure is an error
 * status, never a partial success claim. */
int32_t clip_source_write(void *ctx,
                          const struct clip_write_entry *entries,
                          size_t count);

/* Host->guest virtual-file write (clip_virtual_write_fn
 * shape, ctx = struct clip_source): descriptor
 * validated exact, sequence guard as clip_source_write,
 * then ops write_virtual (IDataObject). Success notes
 * own-change sequence; failure never partial success. */
int32_t clip_source_write_virtual(
    void *ctx, const uint8_t *descriptor,
    size_t descriptor_len, clip_pull_fn pull,
    void *pull_ctx);

/* clip_poll_fn / clip_render_fn pair for
 * clip_listener_start, ctx = struct clip_source. */
int clip_source_poll(void *ctx, struct clip_change_event *ev);
int32_t clip_source_render(void *ctx, const char *format_token,
                           uint8_t *out, size_t cap,
                           size_t *out_len);

/* Virtual-file chunk producer (clip_stream_fn shape for
 * clip_listener_set_stream, ctx = struct clip_source):
 * sequence guard (clipboard moved since advertisement =
 * error, stream aborts), bounded chunk, exact offset.
 * Relevance plain: UE-V + NK arms + Wine Mono + fences,
 * one root/session/shell/profile; clipboard virtual
 * files cross the seat so a Windows copy pastes as real
 * files on Linux. */
int32_t clip_source_stream_chunk(void *ctx, uint32_t index,
                                 uint64_t offset, uint8_t *out,
                                 size_t cap, size_t *out_len,
                                 int *eof);

/* FileGroupDescriptorW block validation (mirror
 * seat-clipboard parse: exact block, sanitized relative
 * names, no duplicates/case collisions/directory
 * entries, size caps). STATUS_OK or
 * STATUS_INVALID_PARAMETER whole. */
int32_t clip_descriptor_validate(const uint8_t *bytes,
                                 size_t len);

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

/* DROPFILES block -> canonical seat file list (UTF-8
 * absolute paths verbatim, one per LF-terminated line).
 * pFiles offset honored (>= 20, inside the block, even
 * for wide); fWide (offset 16) must be nonzero, ANSI
 * refuses STATUS_NOT_IMPLEMENTED. Double-NUL terminated
 * list must end inside the block (nonzero trailing bytes
 * refuse); at least one path, at most 256, each at most
 * 4096 UTF-8 bytes, absolute drive/UNC/POSIX only, no
 * dot components, no control, no lone surrogate: any
 * violation refuses whole, partial output wiped.
 * STATUS_BUFFER_TOO_SMALL when cap is short. */
int32_t clip_dropfiles_to_file_list(const uint8_t *bytes,
                                    size_t len,
                                    uint8_t *out, size_t cap,
                                    size_t *out_len);

/* Canonical seat file list -> wide DROPFILES block
 * (pFiles=20, pt=0, fNC=0, fWide=1, UTF-16LE paths,
 * double-NUL terminated) for the host->guest clipboard
 * write. Drive/UNC paths only; a POSIX path
 * refuses STATUS_NOT_IMPLEMENTED (no fake mapping),
 * malformed list STATUS_INVALID_PARAMETER, short cap
 * STATUS_BUFFER_TOO_SMALL whole, partial wiped. */
int32_t clip_file_list_to_dropfiles(const uint8_t *bytes,
                                    size_t len,
                                    uint8_t *out, size_t cap,
                                    size_t *out_len);

#endif
