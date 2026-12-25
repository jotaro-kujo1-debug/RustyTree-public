# rt-slice — headless guest slice host (membrane)

Shape (Mikal, 2026-12-23): headless Windows guest does Studio+Server,
the guest hosts the app, the Linux host running the headless Windows
uses the app, all on loopback.

Own code only. Cloudpaging is the pattern (slice, place fragments,
demand-fetch on touch); no Numecent code or product.

## What runs

`./build.sh` builds a real own-code PE (`slice_app.c`, mingw PE32+,
artifact in the work dir, never committed), then the Rust membrane:

- **Studio role**: parses PE sections, slices the file into 4 KiB
  fragments, emits a placement manifest — headers host-local,
  `.rdata` guest-hosted (executes guest-side, bytes never move),
  `.text`/`.data` demand-fetched on touch, everything else untouched.
  Placement policy is synthetic and labelled.
- **Server role**: a headless guest-role process (no window) binds
  `127.0.0.1:0` and serves `PAGE_FAULT`/`PAGE_DATA` binary frames,
  guest-exec records, and fail-closed errors. It is a role stand-in,
  **not** a real Windows guest.
- **Host client role**: places host-local fragments with zero wire,
  guest-execs one guest-hosted fragment (checksum only crosses),
  demand-fetches the touched demand fragments, verifies per-fragment
  checksums, reassembles the touched subset byte-exact against the
  original PE, and caches fragments. A second run fetches zero bytes.
  Corrupt fragments (fault-injected) and unknown fragment ids are
  refused, never cached or placed.

## Limits

Membrane processes on loopback. No real headless Windows, no PC,
synthetic placement/touch policy, host-local residency simulated from
the same file. Not fully built, no driver ready.

## Next

Placement decision now rides the seat as svc92 (2026-12-24,
membrane, shell_bridge SlicePlaceStub): svc88 catalog + svc89
side decision under the bound one-user session names
host-local / guest-warm / managed, the one-copy root, and the
slice source; host consumes only the validated seat answer.
This crate's fragment fetch/policy is still synthetic and not
driven by svc92 yet. Same slice protocol over the seat channel
to a real guest agent (exact PC/VM yes first), fragment source
from a real packaged app, touch policy driven by actual page
faults from the trap seam.
