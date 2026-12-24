# seat-clipboard-wayland — host Wayland data-control bridge for svc85

Relevance, plain: UE-V + NK arms + Wine Mono + fences, one
root/session/shell/profile. The clipboard is part of the one
profile/session the user sees: the guest Windows clipboard
must meet the host Linux clipboard through the seat, not a
second profile. This crate is the host side of that meeting
point, moving RustyTree toward Windows apps running
native-like on Linux with one clipboard truth. Arm off NK;
NK upstream untouched; own code.

## Shape

- **Portable core** (`src/lib.rs`, std-only, default build):
  offer/selection state machine over protocol-shaped events,
  mirroring the guest clip_source split. The bridge owns no
  clipboard truth: every verb takes the shared svc85
  `SeatClipboard` (the same instance vmci-seat answers svc85
  with) plus the armed session+user.
  - Host selection changed -> MIME set validated whole,
    then advertised through svc85 (`text/plain;charset=utf-8`
    -> CF_UNICODETEXT, `text/plain` -> CF_TEXT,
    `text/uri-list` -> CF_HDROP). Unknown,
    duplicate, or empty MIME set refused whole, nothing
    changes, sequence not consumed. Exact-duplicate sequence
    deduped (no generation move); older sequence stale-refused.
  - Host selection cleared -> svc85 clear, same sequence rules.
  - Host offer bytes -> answer the outstanding guest
    delayed-render ticket: UTF-8 -> CF_UNICODETEXT
    (UTF-16LE + NUL) or CF_TEXT (ASCII + NUL);
    text/uri-list -> canonical CF_HDROP seat list
    (RFC 2483 CRLF/LF, `#` comments ignored, file://
    empty/localhost authority only, percent-decoding
    exact, non-file/query/fragment/relative refused
    whole). Malformed / empty / oversize refused whole
    before the ticket is touched, so the caller may
    re-receive.
  - Guest supply offered to host: `guest_offer_mimes` +
    `answer_host_send` (source `send` event). Advertised but
    not supplied -> svc85 delayed-render ticket issued,
    caller retries after supply. CF_HDROP offered as
    text/uri-list only, never plain text; POSIX seat
    paths percent-encode exact, guest drive/UNC paths
    refuse whole at conversion (verbatim in seat, no
    fake drive<->POSIX mapping).
  - Payload bytes never appear in renders or errors, only
    lengths. `established=false` always.
- **Real protocol arm** (`src/wayland_arm.rs`, feature
  `wayland`): binds `zwlr_data_control_manager_v1`
  (wlr-data-control-unstable-v1) via wayland-client +
  wayland-protocols-wlr. Selection event -> core advertise,
  offer `receive` over a bounded pipe read -> core supply,
  `set_selection` source `send` -> core answer. Opt-in and
  fail-closed: no compositor / no `wl_seat` / no manager
  global is an honest error, never a fake success. Default
  build stays dependency-free and offline; the feature build
  needs the wayland crates.

Container check 2026-12-23: wayland-client 1.22 present,
ext-data-control-v1 staging XML present at
`/usr/share/wayland-protocols/staging/ext-data-control/`
(same verbs as wlr-data-control; wlr binding used because
wayland-protocols-wlr 0.3.12 is available offline, no
ext-data-control Rust binding is). No search was needed:
protocol shape read from the in-container XML and the
binding crate, conventions from seat-clipboard/vmci-seat
in-tree.

## Run

```text
cargo test --offline                      # core, 15/15
cargo test --offline --features wayland   # core + arm, 16/16
```

## Honest state: membrane, container only

Proven 2026-12-23 in container: core 10/10 (host selection
advertises through svc85 state; host supply answers guest
ticket UTF-16LE exact; CF_TEXT ASCII-only; guest supply
offered to host round-trip with delayed-render ticket;
sequence dedupe/stale; unknown/duplicate/empty MIME refused
whole unchanged; malformed/oversize supply refused with
ticket kept; host clear + wrong-owner refusal; host-send
refusals + bad guest payload; established=false, payload
never echoed). Arm 11/11 with `--features wayland`: real
binding compiles against wayland-client 0.31 /
wayland-protocols-wlr 0.3 and `connect` fails closed with
no compositor in the container. Wired into vmci-seat
`ClipboardState` (bridge metadata beside the one svc85
state; host selection/supply/send methods), vmci-seat
39/39, seat-clipboard 20/20.

CF_HDROP <-> text/uri-list done 2026-12-23 (membrane):
core 13/13, arm 14/14 (fetch receives the MIME the
ticket names, uri-list included), vmci-seat 40,
seat-clipboard 21/21. Translation table exact: host
file:///home/... <-> seat `/home/...` verbatim;
guest `C:\...`/`\\server\share\...` verbatim in seat,
refused at uri-list conversion until shared-root
mapping exists. Research sources in seat-clipboard
README (Microsoft Learn DROPFILES/CF_HDROP, RFC 2483).

Shared-root edge translation done 2026-12-23 (membrane):
`set_shared_root(Option<SharedRoot>)` explicit config;
with a root, host uri-list paths under the host root land
in the seat as guest drive/UNC paths and guest drive/UNC
paths under the guest root paste to the host as file://
URIs (percent round-trip exact); outside-root either way
refuses whole with exact SharedRoot reason, ticket kept
on host supply. No root = previous verbatim-only
behavior. Core 15/15, arm 16/16.

Virtual-file staging done 2026-12-23 (membrane):
`set_staging_dir(Option<PathBuf>)` explicit seat-owned
staging dir (absolute, existing, non-symlink, canonical);
guest FileGroupDescriptorW+FileContents advertisement
offers text/uri-list, paste first delayed-renders the
descriptor, then `VirtualStreamNeeded` indexes stream
per index through svc85 and chunks are written
incrementally (temp file, exact-finish rename, never
overwrite, symlink components refused, abort/mismatch
discards partial whole); uri-list paste then points at
the real staged files. No staging dir = no
materialization claimed. Core 17/17, arm 18/18.

NOT proven / not done: no real compositor round-trip (no
compositor in container; a host offer carrying MIME types
outside the allow-list is refused whole until the list
grows), no host clipboard read or written on a real
session, nothing on a PC/VM, `established=false` even after
a successful bind. Next seam: real compositor + guest/PC
clipboard proof. No driver is ready to test from this
lane; RustyTree is not fully built.

Host->guest virtual producer + staging cleanup done
2026-12-23 (membrane): host_virtual_begin validates host
files whole (absolute regular non-symlink, caps,
sanitized descriptor names), advertises
descriptor+contents and host-supplies descriptor;
host_virtual_pump fills the bounded seat pull queue
(WaitingPull on backpressure/drain, Complete only after
every index finished+drained exact; shrink/generation
move aborts whole). staging_cleanup policy
(set_staging_policy TTL/count/bytes, default
3600s/256/256MiB): stale-generation/expired/excess
recorded + orphan temp/unrecorded generation files
removed oldest-first, symlink-safe, only seat-owned
staging dir, bounded; runs on staging finish and
svc85 advertise/clear. Core 19/19, arm 20/20.
established=false; no compositor/PC proof.
