/* file_win.h — guest NTFS manager for seat file services 20-23.
 *
 * Filesystem symbiosis, two tables (design, code comments only
 * until the tables themselves land):
 *
 *   One headless guest VM manages the shared filesystem. The
 *   same backing tree is described by TWO mapping tables, one
 *   per boot personality:
 *
 *   Windows-boot table (guest NT view, this file answers it):
 *     canonical_id | NT path                 | owner | state
 *     user-home    | C:\Users\<user>         | guest | clean
 *     shared-docs  | C:\Users\Public\Docs    | guest | clean
 *     seat-proof   | C:\Users\Public\RustyTreeSeatProof.txt
 *
 *   Linux-boot table (host view of the SAME canonical ids):
 *     canonical_id | Linux path              | owner | state
 *     user-home    | /home/<user>            | host  | clean
 *     shared-docs  | /home/<user>/Docs       | host  | clean
 *     seat-proof   | (guest-only until synced)
 *
 *   Rules the tables will enforce when they land:
 *   - A canonical_id has exactly one writer at a time (owner
 *     column); the other side reads through the seat or a
 *     junction/tsclient mount, never a second unsynced copy.
 *   - Boot personality picks which table is authoritative for
 *     path spelling; canonical_id is the join key, so a file
 *     created under Windows boot appears under Linux boot at
 *     its mapped path with no rename guessing.
 *   - state dirty = written since last sync; sync walks dirty
 *     ids only. Conflict = both sides dirty: keep both, suffix
 *     the loser, never silent overwrite.
 *   - Today: junctions + \\tsclient\home already give one-copy
 *     symbiosis for the home tree, and services 20-23 let the
 *     host ask the guest NT kernel (real NTFS semantics:
 *     ACLs, locks, case-insensitivity, ADS) instead of a
 *     reimplementation guessing. That is the membrane.
 */
#ifndef FILE_WIN_H
#define FILE_WIN_H

#include "seat_core.h"

int32_t file_win_op(void *ctx, const struct seat_file_op *op,
                    uint8_t *out, size_t out_cap, size_t *out_len);

#endif
