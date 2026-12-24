# seat-clipboard — seat clipboard membrane

Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
root/session/shell/profile. Windows apps on Linux need one
clipboard shared with the one session/profile; format
advertisement + delayed render over the seat is how guest and
host agree what can be pasted without copying data up front,
moving RustyTree toward running Windows apps native-like on
Linux. This is the thread `donors/sync-suites.md` names best
next (seat clipboard agent membrane — format advertisement,
delayed render, format allow-list, fail-closed stale/unknown);
it rides the existing shell-merge / drawbridge records and the
svc82-84 session-binding shape. Arm off NK; NK upstream
untouched; own code, std-only, glue conventions only.

## Exact semantics

- **Session-bound.** Every request names session + user.
  Session 0 refused (services-only, no session-0 fallback,
  ever); empty/bad user refused. First `arm` wins and binds
  the clipboard to that one session+user; re-arm by the same
  owner is idempotent ok; arm by a different session or user
  is refused and changes nothing (mirrors nk-logon svc82-84
  binding). Wrong session/user on any verb is refused whole.
  Owner transfer / disarm on logoff is the svc85 seam, not
  faked here: a new session gets a new membrane instance.
- **Advertisement = formats only, no data** (delayed render,
  Windows `WM_RENDERFORMAT` shape). Allow-list:
  `CF_TEXT`=1, `CF_DIB`=8, `CF_UNICODETEXT`=13, `CF_HDROP`=15,
  registered `PNG`, `FileContents`, and
  `FileGroupDescriptorW` (by name; registered ids
  are runtime-assigned >= 0xC000, never fixed here).
  `CF_HDROP` seat payload is canonical, never raw
  DROPFILES: UTF-8 absolute paths verbatim (POSIX not
  `//`, drive `C:\...`/`C:/...`, UNC `\\server\share\...`),
  1..256 paths, each <=4096 bytes, one per LF-terminated
  line; relative/dot-component/control/CR/empty refuses
  whole (`BadFileList`, ticket consumed). No drive<->POSIX
  mapping claimed; edges convert (guest DROPFILES, host
  text/uri-list). Unknown
  token, duplicate, empty, or >8-format advertisement is
  refused whole and the generation does not move. Each
  successful advertisement replaces the set and increments
  the generation (first = 1; 0 = nothing ever advertised).
- **Delayed render, two-step.** `request_render` (same
  session+user, one advertised format, current generation)
  issues the one outstanding single-use ticket;
  `supply_render` records the owner's bytes for that ticket,
  cap 1 MiB (`MAX_RENDER_BYTES`). Refused fail-closed: stale
  generation, unadvertised format, render before any
  advertisement, second outstanding request, wrong/used/
  invalidated ticket, empty bytes, oversize bytes. Empty/
  oversize supply consumes the ticket (re-request to retry).
  Re-advertise or clear invalidates any outstanding ticket
  and drops recorded payloads, so nothing stale can be
  picked up.
- **Clear.** Owner clears the set, generation increments,
  renders refused until re-advertise.
- **Wire codec** mirrors svc82-84: version u32 LE = 1, then
  `key=value` lines, exact key set per verb
  (`arm`/`advertise`/`clear`/`request`/`supply`; supply bytes
  hex in `data-hex`). Malformed, oversize, unknown/duplicate/
  missing/extra key, bad number/hex, unknown verb/format is
  refused un-echoed (no input content in the error) with no
  state change. The svc85 seat wiring maps that to
  `STATUS_INVALID_PARAMETER` + empty reply, same as svc83/84.
  Payload bytes never appear in replies or state renders,
  only lengths.

## Run

```text
cargo test --offline
```

## Honest state: membrane, container only

Proven 2026-12-23: `cargo test --offline` 20/20 unit tests in
both clones (format ids/names/tokens exact; arm first-wins /
re-arm-same / different-owner, session-0 and empty-user
refusals; verbs before arm refused; advertise generation
increments; empty/duplicate/unknown/over-cap advertisement
refused unchanged; delayed render happy path for
CF_UNICODETEXT text and CF_HDROP file-list-shaped payload;
render before advertisement, stale generation, unadvertised
format refused; oversize/empty supply refused with ticket
consumed, at-cap accepted; clear increments generation and
refuses render until re-advertise; wrong session/user refused
on every verb unchanged; one outstanding ticket, no reuse;
re-advertise invalidates ticket and drops payloads; wire
round-trip all five verbs; malformed wire garbage/oversize/
unknown+duplicate+extra key/bad hex/bad version refused
un-echoed unchanged; established=false throughout).

svc85 seat wiring done 2026-12-23: vmci-seat answers svc85
with this membrane state (persistent across connections in
`StubNkSeat`), 24-byte header/render shape mirroring
svc83/84, semantic refusals STATUS_OK accepted=0,
malformed/bad-version/oversize/plaintext-password-field
STATUS_INVALID_PARAMETER un-echoed with no state change,
established=false always; request bounded by the seat frame
cap 66560 (supply past ~33 KiB hex-encoded refuses whole,
ticket not consumed). Proven in vmci-seat tests:
`clipboard_round_trip` + `svc85_clipboard_one_tcp_seat`.

Guest C svc85 parity done 2026-12-23: guest/vmci-answerer
seat_core speaks the same svc85 wire (full clipboard state
machine in C, unlike svc83/84's shared handler; same decode
order, refusal order/text, 24-byte header/render,
established=0 honest, payload never echoed, frame cap
66560). Relevance plain: UE-V + NK arms + Wine Mono +
fences, one root/session/shell/profile -- the guest
clipboard service must speak the same svc85 wire as the
host seat so one profile's clipboard crosses the fence,
membrane exact. Proven: guest harness 149 legs (40 svc85),
cross_e2e Rust vmci-seat <-> guest C svc85 round-trip
(arm/advertise/request/supply/clear + refusals, portable
and Wine legs), `seat-session clipboard` client verb.

Guest agent clipboard listener membrane done 2026-12-23:
guest/vmci-answerer `clip_listener.c` polls an injected
change source from the existing accept loop and translates
notifications into svc85 advertise/clear, answering an
outstanding host delayed-render ticket with svc85 supply;
read-only `seat_clipboard_query` snapshot (pending ticket,
rendered lengths, payload never copied out,
established=0). Relevance plain: one root/session/shell/
profile needs one clipboard, and the guest agent noticing
a copy and speaking svc85 is how that profile's clipboard
crosses the fence. Fail closed throughout (no source/arm
refusal = not started; malformed notification refused
un-sent; svc85 semantic refusals unchanged; render
error/empty/oversize consumes the ticket once via empty
supply; duplicate sequence deduped; stop/restart corrupts
nothing). Proven: guest harness 178 legs (29 listener).
Wire render text unchanged for host/guest parity.

Host Wayland data-control bridge done 2026-12-23:
lx-services/seat-clipboard-wayland portable core (host
selection advertise/clear + supply + guest-supply-to-host
through this same state, MIME allow-list
text/plain;charset=utf-8 + text/plain, sequence dedupe,
refuse-whole malformed/oversize/unknown-MIME) + real
zwlr_data_control_manager_v1 arm behind the `wayland`
feature (compiles, fails closed with no compositor in
container), wired into vmci-seat ClipboardState. Core
10/10, arm 11/11, vmci-seat 39/39, this crate 20/20.
Relevance plain: one root/session/shell/profile, the
guest clipboard meets the host clipboard through the seat,
not a second profile.

CF_HDROP <-> text/uri-list done 2026-12-23 (membrane):
canonical seat file list above validated in supply
(Rust + guest C parity, refusal text byte-identical);
guest clip_source advertises cf-hdrop and renders
DROPFILES -> canonical list, builder renders canonical
drive/UNC list -> wide DROPFILES (no SetClipboardData
caller yet, same as text write path); host bridge
accepts/offers text/uri-list (file:// only, percent
exact, drive/UNC refused at uri-list conversion, no
fake mapping). seat-clipboard 21/21, wayland core
13/13 arm 14/14, vmci-seat 40, guest harness 218 legs,
cross_e2e portable + Wine PASS. Research: Tavily tvly
absent in container; Microsoft Learn DROPFILES
(https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ns-shlobj_core-dropfiles)
+ Shell Clipboard Formats CF_HDROP fully-qualified
double-NUL list (https://learn.microsoft.com/en-us/windows/win32/shell/clipboard),
RFC 2483 text/uri-list CRLF/comment lines
(https://2rfc.net/2483); confidence high, unresolved:
real Explorer/compositor producer quirks unproven.

Shared-root mapping + host->guest write done 2026-12-23
(membrane): relevance plain -- UE-V + NK arms + Wine
Mono + fences, one root/session/shell/profile; file
copy/paste and host->guest clipboard writes through the
one seat clipboard so guest Windows apps and host Linux
apps feel like one machine under one shared root. Seat
payload stays verbatim; translation only at the edges
through an explicitly configured `SharedRoot` pair
(guest drive/UNC prefix <-> host POSIX prefix, nothing
hardcoded): only paths under the root translate,
outside-root/relative/dot/empty-component/control/
trailing-dot-space/Win32-invalid/case-colliding refuse
whole with exact `MapError` reason, guest prefix ASCII
case-insensitive, remainder verbatim, UNC + drive forms,
list translation refuse-whole. Host bridge translates
uri-list<->seat through the root (outside-root host copy
refused, ticket kept; guest drive copy under root pastes
as file:// URI, percent round-trip exact); guest C
mirrors the mapping (same accept/refuse decisions) and
writes host-origin supply into the real Windows
clipboard: new svc85 `host-supply` verb (no ticket -- a
ticket is answered by the guest listener rendering the
guest clipboard, found by Wine run), listener writes
once per generation/format-set, `clip_source_write`
validates/builds all blocks first (text shape,
DROPFILES with POSIX-under-root translated), sequence
guard never clobbers an unseen guest copy, one
OpenClipboard/EmptyClipboard/SetClipboardData-per-format
with GMEM_MOVEABLE globals allocated before the open
(system owns on success, freed on failure, set-failure
after empty reported exact as cleared, never success),
own-change sequence noted so the echo dedupes.
Config: host `ClipboardState::set_shared_root`, guest
`RT_CLIP_SHARED_GUEST` + `RT_CLIP_SHARED_HOST` env pair
(both or neither, bad pair = listener stopped).
Research: tvly absent in container; Microsoft Learn
SetClipboardData ownership/GMEM_MOVEABLE/owner window
(https://docs.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setclipboarddata),
confidence high, unresolved: real Explorer/guest
behavior. Proven: seat-clipboard 25/25, wayland core
15/15 arm 16/16, vmci-seat 41, guest harness 238 legs,
cross_e2e portable + Wine PASS, mingw PE32+ scratch
build; Wine/Xvfb run: host text supply written by the
real exe and read back `text=host` by a second Wine
process, CF_HDROP SetClipboardData accepted but Wine's
X11 driver does not enumerate/read it back (formats
13/16/1/7 only) -- Wine limit exact, not a guest proof.

Virtual-file FileContents streaming done 2026-12-23
(membrane): relevance plain -- UE-V + NK arms + Wine
Mono + fences, one root/session/shell/profile; clipboard
virtual files (Outlook/Explorer-style
FileGroupDescriptorW + FileContents) must cross the seat
so a Windows app copy pastes as real files on Linux and
vice versa, same desktop, no VM window as finished
shape. `FileGroupDescriptorW` joins the allow-list
(token `filegroupdescriptorw`); advertisement carries
formats only, descriptor is delayed-rendered at paste
time and validated exact (FILEGROUPDESCRIPTORW block,
592-byte FILEDESCRIPTORW entries, 1..64 files, relative
sanitized names -- no traversal/absolute/reserved-device/
Win32-invalid/trailing-dot-space/lone-surrogate,
duplicates + ASCII-case collisions + file-as-parent
refused, directory entries refused, FD_FILESIZE sizes
within 64 MiB/file and 128 MiB/generation caps). Bytes
move per index (FORMATETC lindex) over new svc85 verbs
`stream-begin` (generation/index/declared-total, total
must match descriptor size when declared),
`stream-chunk` (ticket/seq/offset/data-hex, <=16 KiB
raw, strict sequence+offset), `stream-finish`
(ticket/total exact, truncation aborts whole),
`stream-abort`; chunk/finish mismatch aborts the stream
whole and partial staged bytes must be discarded, core
retains only count + FNV-1a hash metadata, never a
whole-file buffer; FileContents never rides a plain
render ticket or host-supply. Host bridge materializes
chunks incrementally under an explicitly configured
seat-owned staging dir only (component-wise join,
symlink components and overwrite refused, temp+rename
on exact finish) and text/uri-list paste points at the
staged files; guest C seat_core mirrors the verbs/
refusals byte-exact, guest listener answers an active
stream chunk by chunk from clip_source (descriptor
render + per-index chunk producer; Win ops register both
formats, descriptor via GetClipboardData, FileContents
via OleGetClipboard IDataObject GetData
TYMED_ISTREAM|TYMED_HGLOBAL with sequential IStream
reads). Research: tvly absent in container
(`command -v tvly` empty), browser.search used;
Microsoft Learn Shell Clipboard Formats
(https://learn.microsoft.com/en-us/windows/win32/shell/clipboard)
-- FileContents per file, lindex zero-based descriptor
index, normally TYMED_ISTREAM; FORMATETC
(https://learn.microsoft.com/en-us/windows/win32/api/objidl/ns-objidl-formatetc)
-- lindex zero-based for CFSTR_FILECONTENTS;
FILEDESCRIPTORW layout cross-checked
(https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/UI/Shell/struct.FILEDESCRIPTORW.html).
Confidence high on format/lindex/layout; unresolved:
real Outlook/Explorer producer quirks (unknown-size
descriptors, TYMED_ISTORAGE, virtual folders -- folders
refused exact here), host->guest virtual-file write
needs a guest IDataObject writer pulling chunks from
the seat (not done, labeled), staging cleanup policy.
Proven: seat-clipboard 28/28, wayland core 17/17 arm
18/18, vmci-seat 42 (29 roundtrip + 10 tcp + 3 bin),
guest harness 257 legs, cross_e2e portable PASS with
stream legs. Wine/mingw: neither binary present in
container this lane (no x86_64-w64-mingw32-gcc, no wine;
Win ops syntax-checked against stub headers only), so
no Wine run claimed.

NOT proven / not done: no real compositor round-trip, no
host clipboard read or written on a real session; no
real guest/PC clipboard write, Explorer/Outlook paste,
or virtual-file producer; host->guest virtual-file
IDataObject write not done; nothing on a PC/VM. Next
seam: real compositor + guest/PC clipboard proof
(Mikal exact go-ahead), then host->guest virtual-file
writer + staging cleanup. No driver is ready to test
from this lane; RustyTree is not fully built.

No web search was needed for this lane: format ids and the
delayed-render shape are standard Win32 clipboard semantics
already named in `donors/sync-suites.md`, and the binding/
wire conventions were read from nk-logon svc82-84 in-tree.

Host->guest virtual-file writer + staging cleanup done
2026-12-23 (membrane): relevance plain -- does this move
RustyTree toward running Windows apps natively on Linux,
one root/session/shell/profile, UE-V+NK arms+Wine
Mono+fences, same desktop no VM window finished shape?
Yes: host copy of virtual files must paste into Windows
apps via a guest IDataObject writer pulling chunks from
the seat, and staged files need bounded cleanup, else
clipboard is one-way/leaky. Host supplies descriptor
(host-supply, origin recorded; guest-supplied descriptor
never host-streams) with declared sizes, then per-index
host-stream-begin/chunk/finish/abort into a bounded pull
queue (8x16KiB, full = exact backpressure refusal, stream
stays); guest host-stream-pull is sequential exact-offset
(split reads ok, empty-unfinished = would-block refusal
never fake EOF, EOF only after finish+exact drain which
records completion; wrong index/offset/mismatch aborts
whole and discards queue, no partial success). Guest C
seat_core mirrors verbs/reasons/replies byte-exact with
in-process pull accessor; listener installs virtual
writer once per generation (mixed text/hdrop+virtual
refused whole); clip_source_write_virtual validates +
sequence-guards; Win ops expose IDataObject
(EnumFormatEtc descriptor+contents, QueryGetData exact,
GetData descriptor HGLOBAL / FileContents
TYMED_ISTREAM sequential IStream pulling seat chunks,
TYMED_HGLOBAL whole-index exact or fail whole, Stat
declared size, Seek tell/stay only) via OleSetClipboard,
never flushed. Host bridge producer
(host_virtual_begin/pump/abort) validates regular
non-symlink host files, builds descriptor, pumps with
backpressure; staging cleanup policy (TTL/count/bytes,
default 3600s/256/256MiB) removes stale-generation/
expired/excess recorded files + orphan temps/unrecorded
generation files, symlink-safe component-wise, only the
seat-owned staging dir, bounded scan/removals, runs on
staging finish + advertise/clear. Research: tvly absent
in container (`command -v tvly` empty); no web search --
COM IDataObject/IStream + shell clipboard semantics are
the standard shapes already researched in-tree
(Microsoft Learn Shell Clipboard Formats / FORMATETC,
URLs above), confidence high on layout, unresolved real
Explorer/Outlook paste behavior. Proven: seat-clipboard
30/30, wayland core 19/19 arm 20/20, vmci-seat 43
(30 roundtrip + 10 tcp + 3 bin), guest harness 269 legs,
cross_e2e portable PASS with host-virtual legs, mingw
PE32+ build; Wine/Xvfb scratch IDataObject run: source
start, OleSetClipboard, OleGetClipboard, EnumFormatEtc,
GetData IStream Stat/Read/EOF, descriptor HGLOBAL PASS;
QueryGetData through Wine's clipboard proxy refused
(Wine proxy limit exact, GetData itself worked) -- not a
guest/PC proof. NOT proven: real compositor, real
guest/PC/Explorer/Outlook paste, established=false
always. Next seam: real compositor + guest/PC clipboard
proof (Mikal exact go-ahead). No driver ready to test;
RustyTree not fully built.
