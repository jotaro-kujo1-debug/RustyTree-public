# vmci-answerer — Windows guest seat answerer (membrane)

Guest half of `lx-services/vmci-seat`: host forwards kernel-bound
calls over VMware VMCI sockets, the guest NT kernel answers like a
wineserver. Shipped shape: VMware hosts Windows, WinApps paints
per-app windows, this channel is how host pieces ask the guest
seat questions and get real NT answers.

## Honest state: membrane, container only

Proven in container: portable core compiles for Linux and for
Windows (mingw cross-compile, PE32+ x86-64 exe); Linux harness
passes ping echo, registry hit/miss, HKCU prefix parse, malformed
payload, unknown-service fail-closed, oversize reject, truncated
frame fail-closed, window-list hit/empty/oversize-fail-closed
(fake lister), create-process hit/empty/NUL/oversize/error
(fake spawner, invalid payloads never reach the spawner); same core over a real loopback TCP socket
answers a Python wire client with the exact vmci-seat framing.

NOT proven: the exe has never run in a Windows guest, never bound
a real VMCI socket, never answered over VMCI. No PC proof yet.

## Protocol (matches lx-services/vmci-seat)

Frame `service u32 LE, len u32 LE, payload`; response payload
`status i32 LE, data`; max frame 66560, oversize rejected from
the header. vsock/VMCI port **27351**.

- Service **70** ping: echoes payload, `STATUS_OK`.
- Service **1** registry query: payload is raw path bytes, no NUL
  (host test shape `LXDirect\Version`). Split at last backslash:
  subkey `\` value name; trailing backslash = default value.
  Optional hive prefix `HKLM\` / `HKCU\` / `HKCR\` / `HKU\` (or
  long `HKEY_...` forms); no prefix defaults to HKLM. Answered by
  real `RegOpenKeyExA(KEY_READ)` + `RegQueryValueExA`, read-only.
  Response data is raw value bytes; `REG_SZ`/`REG_EXPAND_SZ`
  trailing NUL stripped. Miss = `STATUS_OBJECT_NAME_NOT_FOUND`
  (0xC0000034).
- Service **2** registry set: payload `type u32 LE, path_len
  u32 LE, path bytes, raw value bytes` (path shape as service 1).
  Types REG_SZ/EXPAND_SZ/BINARY/DWORD/MULTI_SZ/QWORD; DWORD=4
  bytes, QWORD=8, string trailing NUL ensured. Guest
  `RegCreateKeyExA(KEY_SET_VALUE)` + `RegSetValueExA`. Bad
  type/length/path = `STATUS_INVALID_PARAMETER`, nothing written.
- Service **3** event signal / **4** event wait-check: payload
  is the event name bytes, no NUL, max 512 printable ASCII
  (backslash allowed for `Global\...`). Guest creates/opens a
  named manual-reset event (`CreateEventA`), retains the handle,
  `SetEvent` on signal; wait-check is non-blocking
  (`WaitForSingleObject(h, 0)`): `STATUS_OK` = signaled,
  258 `STATUS_WAIT_TIMEOUT` = not yet (normal answer).
  Check-before-signal creates the unsignaled event and answers
  258. Bad name = `STATUS_INVALID_PARAMETER`, fail closed.
- Service **5** create-process: payload is command-line bytes,
  UTF-8, no NUL, max 32767 bytes. Guest spawns it with
  `CreateProcessA` (zeroed `STARTUPINFO`, child inherits the
  answerer's session/desktop, handles closed at once — the
  answerer does not wait on the child). Response data is the new
  pid as decimal text. Empty / oversize / embedded NUL =
  `STATUS_INVALID_PARAMETER`, nothing spawned. Spawn failure maps
  Win32 errors to NTSTATUS (not-found =
  `STATUS_OBJECT_NAME_NOT_FOUND`, access denied =
  `STATUS_ACCESS_DENIED`, else `STATUS_UNSUCCESSFUL`), no pid
  text. Host only sends this when explicitly asked
  (`seat-ping --spawn <cmdline...>`).
- Service **71** window list: empty payload; response data is
  `hwnd<TAB>pid<TAB>title\n` lines for visible titled top-level
  windows (`EnumWindows`/`GetWindowTextA`/
  `GetWindowThreadProcessId`, tabs/newlines in titles flattened).
  Empty list = `STATUS_OK`, no data. List exceeding the frame
  cap fails closed `STATUS_BUFFER_TOO_SMALL`, never truncated.
  Non-empty payload = `STATUS_INVALID_PARAMETER`.
- Service **72** surface list stub: empty payload; response
  data is `hwnd<TAB>pid<TAB>x<TAB>y<TAB>w<TAB>h<TAB>format
  <TAB>shm_id<TAB>title\n` lines for the service-71 windows
  with real geometry (`GetWindowRect`). Stub: format `BGRA8`,
  `shm_id` 0 (no shared buffer yet; host falls back to
  RAIL/dirty-rect). Oversize fails closed
  `STATUS_BUFFER_TOO_SMALL`, never truncated. Non-empty
  payload = `STATUS_INVALID_PARAMETER`.
- Service **73** doorbell poll: payload version u32=1,
  since_seq u32 (host's last seq, 0 = unknown), name_len u32,
  event name bytes (empty = no event check). Guest hashes the
  service-71 window list (FNV-1a), bumps seq only on a real
  change, wait-checks the named event. Response 20 bytes:
  seq, flags (bit0 changed vs since_seq, bit1 event signaled,
  bit2 baseline first poll), window_count, hash, event_state
  (0 none / 1 not-yet / 2 signaled). Quiet desktop polls
  unchanged; answerer restart resets seq and the mismatch
  still sets bit0. Bad version/name/length =
  `STATUS_INVALID_PARAMETER`, nothing touched. Host re-lists
  71/72 only when bit0 is set.
- Service **74** input injection stub: 32-byte payload
  (version u32=1, hwnd u64, kind u32, x/y i32 guest screen px,
  code u32, flags u32). Kinds: 1 mouse move, 2 mouse button
  (code 0/1/2 = L/R/M), 3 wheel (code = signed delta), 4 key
  (code = virtual-key 1..255); flags bit0 down / bit1 up
  (exactly one for button/key), bit2 extended key. Guest
  injects with real `SendInput` (button/wheel move first in
  the same batch; absolute coords mapped over the virtual
  desktop). hwnd 0 = current focus/pointer; nonzero must be a
  real window (`IsWindow`, else `STATUS_INVALID_HANDLE`) and
  is foregrounded best-effort. Response is u32 LE injected
  count; short SendInput = `STATUS_UNSUCCESSFUL`. Bad
  version/kind/code/flags/coords =
  `STATUS_INVALID_PARAMETER`, nothing injected. Host sends
  only on explicit `--input-move X Y` (seat-listen-tcp).
- Service **75** window state: 36-byte payload (version u32=1,
  hwnd u64 nonzero, op u32, x/y/w/h i32, flags u32=0). Ops:
  1 query, 2 move/resize (w/h 1..65535), 3 minimize,
  4 maximize, 5 restore, 6 close (WM_CLOSE posted; app may
  prompt/refuse). Non-move ops carry zero geometry. Guest
  DWM/win32k authoritative: `SetWindowPos`
  (SWP_NOZORDER|SWP_NOACTIVATE) / `ShowWindow`, then state
  re-read. Response 32 bytes: hwnd u64, flags u32 (visible /
  minimized / maximized / foreground / closing), x/y/w/h i32,
  pid u32. Close reply is pre-close snapshot + closing flag.
  Dead hwnd = `STATUS_INVALID_HANDLE`; bad version/op/hw0/
  geometry = `STATUS_INVALID_PARAMETER`, nothing touched.
  Host proof query is non-destructive (first surface window).
- Service **30** GPU adapter identity: payload u32 LE version 1;
  response is the 168-byte adapter struct shared with lx-direct
  (10 u32 LE + name[64] + driver[64]): NVIDIA GeForce GTX 1060
  3GB (vendor 0x10DE, device 0x1C02, 3072MB, WDDM 3.1),
  driver `avgpu_umd.dll`. Guest view: Linux host owns the GTX,
  avgpu shape; DX split across the seat later. Bad version or
  length = `STATUS_INVALID_PARAMETER`, fail closed.
- Service **76** GPU adapter caps: 8-byte payload (version
  u32=1, caps_mask nonzero subset of D3D-FL/Vulkan/shader/
  ray-tracing bits); response 200 bytes host avgpu identity
  (GTX 1060 3GB, 0x10DE:0x1C02, 3072MB, WDDM 3.1) + caps
  known/unknown masks + caps fields. Every cap answers
  explicit unknown (known mask 0, values 0) until a host
  probe is wired in; never an invented feature level.
  Service 30 stays the guest-asserted 168-byte identity.
  Bad version/mask/length = `STATUS_INVALID_PARAMETER`.
- Service **77** GPU submit: 24-byte header (version 1,
  queue_id, submit_id, packet_count 1..256, packets_len,
  flags 0) + NOP/CLEAR/DRAW/DISPATCH/BARRIER command
  packets (exact payload sizes, field ranges fail-closed).
  Response 36 bytes: validated/executed counts, flags,
  packet_bytes, FNV-1a32 checksum of the packet stream.
  No host executor wired yet: packets dummy-execute on a
  Winlator-style software GPU (static 64x64 framebuffer),
  executed=validated with DUMMY_EXECUTED flag, never a
  claim of real GTX/Vulkan execution. Bad header/packet/field =
  `STATUS_INVALID_PARAMETER`.
- Service **78** GPU present: 32-byte payload (version 1,
  frame_id nonzero, width/height 1..8192 product
  <=7680*4320, format 1=BGRA8, checksum nonzero, flags/
  reserved 0). Response 40 bytes: frame_id, dims, flags,
  presented_count, checksum, format. No host Wayland/Vulkan
  presenter wired yet: frame is recorded in the dummy
  framebuffer state shared with 77 (count bumps, last frame
  kept), flags PRESENTED + DUMMY_PRESENTED, never a claim
  of a real Wayland/Vulkan present. Bad version/id/dims/
  format/checksum/flags = `STATUS_INVALID_PARAMETER`,
  nothing recorded.
- Service **80** registry enumeration: 24-byte header
  (version 1, kind 1 subkeys / 2 values, start_index,
  max_count 1..256, reserved 0, path_len) + key path
  (`HKCU\Software\RustyTree`; bare hive = root, unknown
  HK hive / empty component fail closed). Response 24-byte
  header (version, kind, start, returned, flags HAS_MORE|
  VALIDATED, reserved) + entries: subkey name_len+name;
  value name_len+type+data_len+name+raw data verbatim
  (string NUL kept). Host pages start += returned until
  HAS_MORE clears: recursive UE-V capture walk instead of
  named values only. Guest answers from the real registry
  (`RegEnumKeyExA`/`RegEnumValueA` in `reg_win.c`); page
  over frame cap fails whole `STATUS_BUFFER_TOO_SMALL`.
  Membrane: harness fake tree + mingw build only, PC guest
  run unproven.
- Services **81/82/83/84** NK arm answerer: 81
  fence-establish (version 1 + fence-root plan text), 82
  logon-arm (version 1 + nk-logon key=value config,
  plaintext password key refused un-echoed), 83 logoff and
  84 shutdown (version 1 + nk-logon session/user/force
  request). Relevance plain: UE-V + NK arms + Wine Mono +
  fences, one root/session/shell/profile; LOG OFF/SHUT DOWN
  rows request session lifecycle over svc83/84, and wiring
  them into the same guest state svc82 armed completes one
  session lifecycle (arm -> logoff/shutdown) on the guest
  side toward one real session on Linux. Guest validates
  exactly as the host stub NK arms, records the arm
  (session+user+ForceAutoLogon) for the answerer lifetime
  (duplicate fence / second logon session refused), and
  answers `established=false` honestly: mount (81) /
  fragment (82) FAILED, no NK hive mount, SOFTWARE merge,
  LSA secret or autologon wired in the guest answerer yet.
  Svc83/84 are session+user bound to the svc82-armed session
  (session 0, no/bad user, no session armed, wrong
  session/user refuse whole and change nothing; malformed/
  bad-version/oversize/plaintext = INVALID_PARAMETER,
  un-echoed); accepted logoff/shutdown disarms the recorded
  session (re-arm via svc82 works, second lifecycle call
  refuses no-session-armed, logoff/shutdown exclusive both
  orders, armed ForceAutoLogon warns). Response is the host
  24-byte header + render text shape (83/84 header:
  logged_off/shut_down, steps, established=0). Membrane
  exact: `established=false` always, 83/84 end no NK guest
  session and power nothing off. Proof: harness (206 legs: 149 through svc85, 29 clipboard listener, 28 clipboard source)
  + mingw build + cross-implementation E2E (`cross_e2e.sh`:
  host Rust rope-launch `--seat-tcp` refuses launch at
  svc82, seat-arm-probe sends svc82 then svc81 on one
  connection, seat-session drives svc82->svc83,
  re-arm->svc84 and the svc85 clipboard round-trip with
  exact refusals, all `established=false`; portable
  `seat_tcp_linux` wrapper in Actions, real mingw exe
  under Wine with `CROSS_E2E_WINE=1`). PC guest run
  unproven, not fully built, no driver-ready claim.
- Service **85** clipboard: version 1 + seat-clipboard
  key=value request (verb arm/advertise/clear/request/
  supply/host-supply, exact key set per verb, supply
  bytes hex).
  Relevance plain: UE-V + NK arms + Wine Mono + fences, one
  root/session/shell/profile; the guest clipboard service
  must speak the same svc85 wire as the host seat so one
  profile's clipboard crosses the fence, membrane exact.
  Full clipboard state machine in `seat_core.c` (unlike
  svc83/84's shared handler): first arm binds the one
  session+user (session 0 / empty/bad user / second owner
  refused whole, no session-0 fallback), advertisement is
  allow-listed formats only (CF_TEXT/CF_DIB/CF_UNICODETEXT/
  CF_HDROP/PNG/FileContents/FileGroupDescriptorW,
  delayed render + per-index FileContents streaming,
  generation
  increments), request issues the one outstanding
  single-use ticket, supply records the owner's bytes
  (payload never echoed, lengths only), clear increments
  generation. Semantic refusals STATUS_OK accepted=0 with
  the refusal record, unchanged (empty supply consumes its
  ticket); malformed/bad-version/oversize/plaintext-
  password-field/bad-hex = INVALID_PARAMETER, empty reply,
  un-echoed, no state change. Response 24-byte header
  (version, accepted, generation, formats_count,
  established=0, text_len) + render text, same shape host
  `parse_clipboard_result` checks; `seat-session clipboard`
  is the Rust client. Membrane exact: `established=false`
  always, no real Wayland/X11/Windows clipboard read or
  written. PC guest run unproven.
- Guest agent clipboard listener membrane
  (`clip_listener.c`): relevance plain — Windows apps on
  Linux under one root/session/shell/profile need one
  clipboard, so the guest agent noticing a copy and
  speaking svc85 is how that one profile's clipboard
  crosses the fence toward the Linux side. Injected
  change source (same callback pattern as registry/
  window/spawn): one poll step from the existing accept
  loop answers an outstanding host delayed-render ticket
  with the svc85 supply verb, else consumes one change
  notification and translates it to svc85 advertise
  (formats only) or clear. Every state change goes
  through the svc85 wire, so binding/generation/ticket/
  refusal semantics stay the seat state machine's;
  `seat_clipboard_query` is a read-only in-process
  snapshot (pending ticket, rendered format/generation/
  bytes, payload never copied out, established=0).
  Fail closed: no source/bad session/user/arm refusal =
  listener does not start; malformed notification refused
  whole un-sent; unknown/duplicate/over-cap formats
  refused by svc85 accepted=0 unchanged; render error/
  empty/oversize-for-one-frame answers empty supply,
  consuming the ticket exactly once with the refusal
  recorded, rendered records unchanged; duplicate
  sequence numbers deduped; stop consumes/clears/
  disarms nothing, restart re-arms same owner and dedupe
  survives. Both mains poll it between connections; the
  real change source below is wired in `main_win.c`
  behind the `RT_CLIP_LISTEN=1` opt-in, and the Linux
  portable wrapper stays stopped (no Windows clipboard).
  Membrane exact: `established=false` always, no
  Wayland/X11 clipboard touched. PC guest run unproven,
  not fully built, no driver-ready claim.
- Real guest clipboard change source (`clip_source.c` +
  `clip_source_win.c`): relevance plain — this moves
  RustyTree toward Windows apps running native-like on
  Linux under one root/session/shell/profile, because
  the guest clipboard must report real changes through
  the seat (svc85) instead of a fake injected source, so
  host and guest share one clipboard truth. Message-only
  window (`HWND_MESSAGE` parent) registered with
  `AddClipboardFormatListener`; `WM_CLIPBOARDUPDATE`
  sets a dirty flag pumped (`PeekMessage`) inside the
  existing accept-loop poll (no new thread; start/poll/
  render/stop on the accept-loop thread), and
  `GetClipboardSequenceNumber` is polled as fallback and
  dedupe truth, so a change is noticed at the next poll
  coalesced to the latest sequence, never lost or
  duplicated. Examination opens the clipboard and
  captures the sequence while held; text available
  advertises `cf-unicodetext` and/or `cf-hdrop` (file
  list examination + DROPFILES render to the canonical
  seat list, 2026-12-23), neither after advertised
  clears once, repeat non-text/empty updates the
  sequence silently. Delayed render reads
  `CF_UNICODETEXT` under `OpenClipboard`/`GlobalLock`,
  copies out before close (handle system-owned, never
  freed), converts UTF-16LE to UTF-8 supply bytes (one
  terminator stripped, embedded NUL kept as 0x00, valid
  surrogate pair to codepoint, lone surrogate to
  U+FFFD), oversize for one frame refused whole.
  Fail closed: sequence 0 (no WINSTA_ACCESSCLIPBOARD),
  OpenClipboard held by another window, lock failure,
  vanished text, or sequence moved since advertisement
  (stale generation) = no event / empty supply per
  listener semantics, sequence never consumed on
  examination failure, ticket consumed exactly once on
  render failure; payload never logged/echoed;
  `established=false` always. Own-change echo: the
  source is read-only (never `SetClipboardData`; svc85
  supply writes only the seat record), so supply cannot
  retrigger `WM_CLIPBOARDUPDATE`;
  `clip_source_note_own_change` is the seam for a future
  host->guest write. Stop unregisters/destroys the
  window; sequence dedupe survives restart, a change
  while stopped emits once after restart. Wiring:
  `RT_CLIP_LISTEN=1` opt-in in `main_win.c` accept loop
  (connect mode does not start it); owner defaults to
  the real guest session/user, `RT_CLIP_SESSION` /
  `RT_CLIP_USER` override to match the svc82-armed
  logical owner; session 0/bad override/arm refusal =
  listener stopped, seat unaffected. Research
  (2026-12-23, Tavily `tvly` absent in container, web
  search + Microsoft Learn primary pages; confidence
  high on API contracts, unresolved: whether
  `IsClipboardFormatAvailable(CF_UNICODETEXT)` reports
  system-synthesized text in every owner shape, delayed-
  render sequence timing in a real guest, message-only
  listener behavior in session 0 / locked desktop):
  AddClipboardFormatListener posts WM_CLIPBOARDUPDATE
  on change, RemoveClipboardFormatListener ends it
  (https://learn.microsoft.com/en-us/windows/desktop/api/Winuser/nf-winuser-addclipboardformatlistener,
  https://learn.microsoft.com/en-us/windows/desktop/api/Winuser/nf-winuser-removeclipboardformatlistener,
  https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-clipboardupdate);
  sequence increments per change/emptying, delayed
  render increments only when rendered, 0 = no
  WINSTA_ACCESSCLIPBOARD access
  (https://learn.microsoft.com/nl-nl/windows/win32/api/winuser/nf-winuser-getclipboardsequencenumber);
  OpenClipboard fails while another window holds it,
  close after every open
  (https://docs.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-openclipboard);
  GetClipboardData needs the clipboard open, handle is
  system-owned, copy immediately, data untrusted,
  implicit format conversion applies
  (https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getclipboarddata);
  message-only windows receive only messages posted to
  them, never visible/enumerated/broadcast
  (https://devblogs.microsoft.com/oldnewthing/20171218-00/?p=97595/);
  listener-vs-sequence-poll shape
  (http://devblogs.microsoft.com/oldnewthing/20110919-00/?p=9613/).
  Decisions taken from research: dirty flag only wakes
  the sequence check (posted message, pump required);
  sequence captured while clipboard held; equality-only
  sequence compare (DWORD wrap); copy-under-lock before
  close. Proof: harness 28 source legs (sequence once/
  no-retrigger, dirty coalesce, poll fallback,
  OpenClipboard fail+retry, sequence 0, non-text clear/
  suppress/no-supply, surrogate/NUL/terminator exact,
  oversize whole, stale-generation render refused,
  own-change echo, restart dedupe, listener integration
  advertise/supply/empty-supply/clear) + mingw PE32+
  build + Wine membrane round-trip 2026-12-23
  (`RT_CLIP_LISTEN=1 RT_CLIP_SESSION=1
  RT_CLIP_USER=mikal`, scratch setter put real text on
  the Wine clipboard: advertise generation=1, ticket=1,
  supply rendered bytes=7 UTF-8, ticket=2,
  established=false). Membrane exact: Wine/container
  only, never run in a Windows guest or on Mikal's PC,
  no real Wayland clipboard yet. CF_HDROP done
  2026-12-23 (membrane): examine CF_HDROP, render
  DROPFILES (pFiles honored, fWide required, ANSI
  refused, double-NUL fully-qualified paths, relative/
  dot/control/lone-surrogate refused whole) to the
  canonical seat list; builder renders canonical
  drive/UNC list to wide DROPFILES for the future
  write path (no SetClipboardData caller yet, POSIX
  refused, no fake mapping); svc85 C parity validates
  the canonical list (bad-file-list refusal byte-
  identical to host). Harness 218 legs, cross_e2e
  portable + Wine PASS, mingw PE32+ clean. Research:
  Microsoft Learn DROPFILES + Shell Clipboard Formats,
  RFC 2483 (URLs in seat-clipboard README), tvly absent.
  Shared-root mapping + host->guest write done
  2026-12-23 (membrane): relevance plain -- UE-V + NK
  arms + Wine Mono + fences, one root/session/shell/
  profile; file copy/paste and host->guest writes
  through the one seat clipboard so guest and host feel
  like one machine under one shared root. C mapping
  mirrors seat-clipboard SharedRoot (same accept/refuse:
  outside-root OBJECT_NAME_NOT_FOUND, ambiguous
  INVALID_PARAMETER, case-colliding refused whole);
  config `RT_CLIP_SHARED_GUEST` + `RT_CLIP_SHARED_HOST`
  env pair, both or neither, bad pair stops listener.
  svc85 `host-supply` verb (no ticket) records host
  bytes; listener writes each generation/format-set
  once via `clip_source_write` (validate/build all
  blocks first, sequence guard, DROPFILES from canonical
  list with POSIX-under-root translated) and the real
  `SetClipboardData` caller in clip_source_win.c
  (globals allocated GMEM_MOVEABLE before
  OpenClipboard(message-only owner)/EmptyClipboard,
  system owns on success, freed on failure,
  set-failure-after-empty = cleared exact, own-change
  sequence noted). Harness 238 legs, cross_e2e portable
  + Wine PASS, mingw PE32+ scratch clean. Wine/Xvfb
  proof: host text written by real exe, read back
  `text=host` second process; CF_HDROP set accepted but
  Wine X11 driver does not enumerate it (13/16/1/7
  only) -- Wine limit, guest Explorer paste unproven.
  Research: Microsoft Learn SetClipboardData
  (https://docs.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setclipboarddata),
  tvly absent. Virtual-file streaming done 2026-12-23
  (membrane): seat_core stream-begin/chunk/finish/abort
  parity with host (descriptor validation, seq/offset/
  total guards, abort whole), listener answers active
  streams chunk by chunk, clip_source advertises
  descriptor+contents formats only and renders descriptor
  at paste time + per-index chunks; Win ops register both
  formats, OleGetClipboard IDataObject TYMED_ISTREAM|
  TYMED_HGLOBAL sequential reads (mingw/Wine absent in
  container this lane: stub-header syntax check only, no
  Wine run claimed). Harness 257 legs, cross_e2e
  portable PASS with stream legs. Next seam: real
  guest/PC clipboard proof
  (Mikal exact go-ahead). Not driver-ready, not fully
  built.
- Service **86** shell-merge guest records (2026-12-23,
  membrane): version 1 + one shell-merge record verbatim
  (win|id|group|title|focused|surface, win-remove|id,
  tray-add|id|tip, tray-update|id|tip, tray-remove|id) or
  seat verbs snapshot/click|id/tray-click|id, <=4096
  printable ASCII, bounded fields/counts. Relevance
  plain: one Olive taskbar both sides use -- guest
  window/tray truth (ManagedShell-shaped GroupedWindows +
  NotificationArea, pattern credit only, no donor code)
  crosses the same seat channel as fence/logon/clipboard
  so the host merge consumes real guest records, not
  recorded stand-ins; presenter paint boxes carry no
  truth. Full guest mirror of host svc86: duplicate/
  stale/unknown/zero-surface refused exact as shell-merge
  Host::apply_guest, semantic refusals STATUS_OK
  accepted=0, malformed STATUS_INVALID_PARAMETER empty
  un-echoed, snapshot grouped taskbar + id-sorted lines,
  click routes guest-focus/guest-tray. Response 24-byte
  header (version, accepted, wins, tray, established=0,
  text_len) + render byte-exact with Rust. Proof: harness
  295 legs (269 + 26 svc86), cross_e2e shell leg (19
  seat-session calls vs guest C), Rust-vs-C identical
  sequence output diff clean, mingw PE32+ builds. Membrane
  exact: stub/recorded agent feeds the state, not a real
  guest ManagedShell agent, established=false always, no
  real guest window/tray touched, guest run unproven.
  Next seam: real ManagedShell agent in guest originates
  records (Mikal exact yes for any guest run). Not
  driver-ready, not fully built.
- Guest **shell agent** originates svc86 (2026-12-23,
  membrane): `shell_agent.c` portable diff core +
  `shell_agent_win.c` real Win32 source (EnumWindows
  visible titled top-level windows, GetForegroundWindow
  focus, process-image basename group, token SID +
  session id + profile directory identity, Shell_TrayWnd
  Start marker), wired in `main_win.c` behind
  `RT_SHELL_AGENT=1` (`RT_SHELL_SESSION` logical-session
  override, same shape as `RT_CLIP_SESSION`), polled at
  start and between connections beside the clipboard
  listener. Records are the existing svc86 grammar
  verbatim; identity/Start/profile ride as reserved
  tray markers (`tray:identity` sid+session,
  `tray:profile`, `tray:start`) so presenter taskbar
  reconstruction stays byte-exact; surface is the hwnd
  folded nonzero until RAIL assigns real ids. Session 0,
  bad SID, empty profile, duplicate hwnd, overflow, or
  source error refuse the whole poll with zero records;
  sink refusal stops the poll and the next poll retries
  from last accepted truth. Proof: harness 317 legs
  (295 + 22 agent), `test_shell_agent.sh` 16 legs
  (probe origination exact, session-0/bad-SID refused,
  records -> Rust stub seat -> dwm-top presenter
  validation exact, clicks route, stale/duplicate
  refused, mingw PE32+ cross-compile clean; Wine leg
  SKIP this run -- system wine vanished from the
  container mid-lane, labelled exact, not claimed).
  Render label updated both implementations + presenter:
  "guest shell agent may originate records, no
  established guest session". Membrane exact:
  established=false always, no guest/PC run, presenter
  renders markers as tray tiles until it lifts them
  (next seam), driver not ready, not fully built.
  Guest run only on Mikal exact yes.
- Focus/taskbar sync both sides (2026-12-23,
  membrane): Focus/taskbar sync both sides done 2026-12-23
  (membrane): relevance plain -- the seat ring owns
  shared shell truth both sides paint into; guest
  taskbar/focus truth shows as pressed/focused state on
  the host Olive taskbar and host click/focus crosses
  back through the seat to the guest, no KDE
  flash/marker fallback, one root/session/shell in the
  ring-between-rings plan. svc86 click|id queues a
  pending focus intent, tray-click|tray:start a start
  intent and tray-click|<icon> a kind-7 tray intent
  (identity/profile markers refuse marker-tray; tray
  origination carries Shell_NotifyIcon owner suffix
  |hwnd:<n>|uid:<n>|cb:<n>|ver:<0|3|4> on tray-add/
  update, bad-tray-owner refused, kind-7 pending
  snapshots the owner and Win32 apply posts the real
  callback -- classic wParam=uid/lParam=WM_LBUTTONUP,
  VERSION_4 lParam low=event high=uid; legacy icons
  without owner fail closed, never faked; explorer
  tray enumeration wired 2026-12-24 -- agent scrapes
  the Explorer tray/overflow ToolbarWindow32 buttons
  (TB_GETBUTTON cross-process + dwData TrayItem parse,
  portable parser harness-proven, Wine Explorer has no
  toolbar so zero icons there exact, real-guest run
  unproven), Wine owner-window proof in
  test_shell_agent.sh) in seat state
  (deduped, cap 16,
  intent-queue-full refused whole, snapshot
  focus-pending line exact, win/tray-remove purge
  pending; focused flags stay guest-originated, a queued
  intent never fakes focus). Guest agent drains
  in-process (seat_shell_drain_intent), portable
  shell_agent_apply_intent parses exact, Win32 apply
  (shell_agent_win_apply: restore/raise/
  SetForegroundWindow verified vs GetForegroundWindow,
  VK_LWIN tap for Start) labelled unproven in a real
  guest; next poll originates the real new focus.
  Presenter lifts identity/session/profile/Start markers
  out of the tray (identity strip above taskbar, guest
  Start pressed inset on host Start button, never tray
  tiles), group click flips pressed paint + queues
  intent, menu open queues guest Start intent once.
  Proof: harness 333 legs (317 + 16 sync: drain FIFO,
  bad intent never calls, closed-loop click->apply->
  poll originates focus diff, start intent, queue-full),
  vmci-seat 47 tests (33 roundtrip + 11 tcp + 3 bin),
  shell-merge PASS=15 FAIL=0, test_shell_agent.sh
  PASS=23 FAIL=1 (Wine notepad-window leg fails in this
  container on clean HEAD too, pre-existing, labelled
  exact; markers/pending/click legs pass, mingw clean),
  test-menu-launch.sh 644 legs (640 + 4 sync). established=false always, no PC/VM/guest
  run, driver not ready, not fully built. Next seam:
  established one-user session binding these records to
  the svc82-armed session, then frame/input ring; guest
  run only Mikal exact yes.
  - Anything else: `STATUS_NOT_IMPLEMENTED` (0xC0000002),
  fail closed. Malformed registry payload:
  `STATUS_INVALID_PARAMETER`.

## Files

- `seat_core.h/.c` — portable framing + dispatch, no sockets,
  registry lookup, window lister and spawner injected.
- `clip_listener.h/.c` — guest agent clipboard listener
  membrane: injected change source, svc85 verbs for every
  state change, polled from the existing accept loop.
- `clip_source.h/.c` — real change source core: sequence
  dedupe/coalescing, fail-closed examine/render,
  UTF-16LE -> UTF-8, over injected clipboard ops.
- `clip_source_win.h/.c` — Windows ops: message-only
  format-listener window, sequence number, OpenClipboard
  CF_UNICODETEXT read. Wired in `main_win.c` behind
  `RT_CLIP_LISTEN=1`.
- `shell_agent.h/.c` — guest shell agent origination core:
  identity + window diff to svc86 records, fail-closed,
  injected source/sink. `shell_agent_win.h/.c` — real
  Win32 source, wired in `main_win.c` behind
  `RT_SHELL_AGENT=1`. `shell_agent_probe.c` +
  `test_shell_agent.sh` — fixture origination -> Rust
  stub seat -> presenter validation chain (+ Wine leg
  when present).
- `win_list.c` — real window lister (service 71) + surface lister (72).
- `spawn_win.c` — real process spawner (service 5).
- `event_win.c` — real named manual-reset events (services 3/4).
- `input_win.c` — real SendInput injection (service 74).
- `state_win.c` — real window state query/move/min/max/close (75).
- `main_win.c` — Winsock VMCI listener. Address family from
  `VMCISock_GetAFValue()` in `vsocklib.dll` (VMware Tools); if the
  DLL or export is missing it fails closed with a clear message,
  no guessed AF value. Binds `sockaddr_vm` CID ANY, port 27351.
  `--tcp <port>` = loopback-only TCP test mode, `--once` = one
  connection then exit.
- `reg_win.c` — real registry lookup/set/enumerate (services 1/2/80).
- `test_harness.c` — Linux harness, fake registry map.
- `seat_tcp_linux.c` — portable loopback TCP wrapper around
  `seat_core.c` (NULL callbacks; 70/81/82/83/84/85 answer,
  rest NOT_IMPLEMENTED) for container/Actions cross-impl
  E2E.
- `cross_e2e.sh` — Rust rope/probe/seat-session <-> guest C
  core regression (svc82+svc81 established=false, rope
  refuses launch; svc83 logoff + svc84 shutdown lifecycle
  accepted/refused exact, established=false, exclusive;
  svc85 clipboard arm/advertise/request/supply/clear
  round-trip + refusals exact, established=false).
- `build.sh` — harness + tests, then mingw exe.

## Guest install steps (PC proof, not done yet)

1. VMware Tools installed in guest, VMCI device present. Check in
   guest: `C:\Program Files\Common Files\VMware\Drivers\vmci\`
   exists and `vsocklib.dll` is loadable (answerer prints the VMCI
   address family + local CID on start; missing DLL = clear
   error, nothing bound).
2. Copy `vmci-answerer.exe` into the guest, run it (console).
   Expect: `listening VMCI port 27351`. No Windows Firewall rule
   needed: VMCI does not traverse the guest NIC.
3. Host: CID from `vmci0.id` in the .vmx, `vmci-seat`
   `connect_vsock(cid)`, `ping()` must echo `rt-seat`, then a
   service 1 registry query (e.g.
   `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\CurrentBuild`)
   must answer with the real guest value.
4. Only then is this heart-backed. Until then: membrane.

Isolation note: keep `vmci0.unrestricted = "false"` in the .vmx
so the guest talks to the host only, not other VMs (see
lx-services/vmci-seat README).

Host->guest virtual-file writer done 2026-12-23
(membrane): seat_core host-stream-begin/chunk/finish/
abort/pull mirror Rust byte-exact (bounded 8x16KiB pull
queue, backpressure/would-block exact, abort discards),
snapshot + seat_clipboard_host_stream_pull accessor;
listener virtual writer installs once per generation
(mixed formats refused whole); clip_source_write_virtual
validates descriptor + sequence guard; Win ops
IDataObject (EnumFormatEtc, QueryGetData, GetData
descriptor HGLOBAL / FileContents TYMED_ISTREAM
sequential pull IStream + TYMED_HGLOBAL exact) via
OleSetClipboard. Harness 295 legs (incl. 26 svc86), mingw PE32+ builds,
Wine scratch IDataObject run PASS except QueryGetData
through Wine's clipboard proxy (exact limit). No guest/
PC/Explorer proof; established=false.

Tray hidden/overflow (2026-12-24): shell_agent_tray
hidden flag; Win32 enumeration marks
NotifyIconOverflowWindow toolbar icons hidden=1 and
main TrayNotifyWnd toolbar icons hidden=0 unless the
TBBUTTON fsState carries TBSTATE_HIDDEN (0x08,
Microsoft commctrl.h); core originates trailing
|hidden:<0|1> on real-icon tray-add/update, flip
updates, bad hidden value refuses whole poll. Guest C
seat_core mirrors svc86 hidden parse/snapshot exact.
Harness 425 PASS (was 414), mingw guest exe compiles.
Membrane, established=false, no real guest run (Wine
Explorer has no tray toolbar, zero icons there exact),
not driver-ready, not fully built.

Tray icon-ref (2026-12-24): shell_agent_tray icon_ref;
Explorer TrayItem parse derives win-<exe group> when
hIcon (raw+24) present + szExeName basename real,
else none; core originates trailing |icon:<ref|->
always on real-icon tray-add/update, bad shape
refuses whole poll. Guest C seat_core mirrors svc86
icon parse/snapshot/detail exact Rust vmci-seat.
Harness 446 PASS (was 435), shell-agent PASS=38 incl
Wine (zero tray icons there exact), mingw compiles.
Membrane, established=false, no real guest run, not
driver-ready, not fully built.

Task-button toggle (2026-12-24): seat_core click|id on
the focused top window queues minimize kind 5 (detail
route=guest-minimize-toggle minimize-pending=N), exact
Rust vmci-seat mirror; guest agent drain/apply kind 5
already existed (ShowWindow SW_MINIMIZE verified), min/
focused truth re-originates from the agent poll.
Harness 446 PASS, cross_e2e PASS. Membrane,
established=false, no real guest run, not driver-ready,
not fully built.

Guest launcher truth (2026-12-24): shell agent poll
also enumerates user + common Start Menu Programs
.lnk files (CSIDL_PROGRAMS/CSIDL_COMMON_PROGRAMS
recursive walk, IShellLinkA/IPersistFile target/
args/workdir, env expanded, unresolvable skipped)
into a guest-local launch registry, id derived in
core from target exe basename (notepad.exe ->
notepad, catalog convention); exact duplicates
dedupe, conflicting duplicate/relative target/
overflow skip counted (launch=/launch_skipped= in
poll log), refused poll clears registry. Kind 11
drain routes to shell_agent_apply_launch +
ShellExecuteA open of the exact registered target;
unknown/stale/marker/bad id refuses, launch fn
uncalled, path never invented and never crosses the
seat (guest is authority for its own exe paths;
seat carries launch|<id>|guest byte-exact). App
id+name seat origination for host catalog is the
next seam (svc86 tray cap 64 wrong vehicle, needs
own app table). Proof container: guest C harness
477 PASS (was 470), test_shell_agent.sh PASS=47
FAIL=0 SKIP=0 incl Wine leg (real .lnk written by
start_shortcut_probe, enumerated, launch|notepad|
guest opens real notepad window originated back,
unknown id applied=0 no window, launched window
closed), mingw guest exe compiles (-lshell32
-luuid added). Membrane, established=false, no real
guest run, not driver-ready, not fully built.

Task menu Maximize (2026-12-24 weave): guest agent
originates maximized truth (IsZoomed, top only) as
svc86 win 13-field trailing max:0|1 whenever grab/min/
max record rides, flip re-originates remove+add;
seat_core queues task-maximize as pending kind 12
(already-minimized/already-maximized/bad-maximized
refuse whole, win-remove purges, snapshot max=1 +
ids maximize:...); agent drains/applies kind 12
ShowWindow SW_MAXIMIZE verified IsZoomed exact, next
poll originates max:1, never faked. Proof container:
guest C harness 488 PASS RESULT PASS all, cross_e2e
Rust<->C PASS, mingw guest exe compiles. Membrane,
established=false, no real guest run, not
driver-ready, not fully built.

Task menu Restore-from-maximized (2026-12-24 weave):
seat_core queues task-restore as pending kind 13
(min or max guest truth required, neither
not-restorable / owned / stale / marker refuse whole,
win-remove purges, snapshot ids task-restore:...);
agent drains/applies kind 13 ShowWindow SW_RESTORE
verified not-IsZoomed and not-IsIconic, next poll
originates clearing max/min truth (max flip
re-originates remove+add, no max:1), never faked.
Proof container: guest C harness 507 PASS RESULT
PASS all, cross_e2e Rust<->C PASS, mingw guest exe
compiles. Membrane, established=false, no real
guest run, not driver-ready, not fully built.

Tray tooltip (2026-12-24 weave): relevance plain --
one Olive taskbar both sides paint into; a guest tray
icon's hover text is guest truth the host tray must
show exact, never the exe label dressed as tooltip.
shell_agent_tray tooltip from Explorer TrayItem
szIconText only (empty = none, tip label keeps its exe
fallback), core sanitize ('|' -> '/', control -> '?',
trim, lone '-' none) originates trailing
|tooltip:<text|-> always after icon on real-icon
tray-add/update, change/clear updates exact.
seat_core mirrors svc86 tooltip parse/snapshot/detail
exact Rust vmci-seat (bad-tray-tooltip whole, markers
refuse, absent keeps, tooltip:- clears, snapshot
tooltip= last). Proof container: guest C harness 518
PASS (was 507), test_shell_agent PASS=48 incl Wine,
cross_e2e Rust<->C PASS, mingw guest exe compiles.
Membrane, established=false, no real guest run, not
driver-ready, not fully built.

Window attention/flashing (2026-12-24 weave):
relevance plain -- one Olive taskbar both sides paint
into; a guest app flashing its taskbar button
(FlashWindowEx / SetForegroundWindow denied) is guest
attention truth the host button must show, or the user
never sees the guest wants him. Research Microsoft
Learn RegisterShellHookWindow (HSHELL_FLASH lParam =
window that needs to be flashed, message id from
RegisterWindowMessage("SHELLHOOK")) + FLASHWINFO
(flashing stops on foreground):
https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registershellhookwindow
shell_agent_win hidden shell-hook window pumps
HSHELL_FLASH into a hwnd set, cleared on
WINDOWACTIVATED/RUDEAPPACTIVATED/WINDOWDESTROYED +
foreground prune; registration failure originates
none, never invented. Agent core originates trailing
|flash:1 after |max:0|1 (14-field win, top+unfocused
only, focused/owned flashing refuses whole poll,
clear re-originates remove+add without it).
seat_core mirrors svc86 flash parse/snapshot/detail
exact Rust vmci-seat (bad-flashing whole, snapshot
flash=1). Proof container: guest C harness 527 PASS
(was 518), test_shell_agent PASS=49 incl Wine (hook
window created under Wine, poll lands; no real flash
observed there), cross_e2e Rust<->C PASS, mingw guest
exe compiles. Membrane, established=false, no real
guest run, not driver-ready, not fully built.

Task-button tooltip (2026-12-24 weave): relevance
plain -- one Olive taskbar both sides paint into;
hovering a guest window's host task button shows that
window's real full title from guest seat truth, never
stale/marker/exe-label. Agent core always carries
trailing |tooltip:<text|-> on win records (top only
text = sanitized/trimmed full title, owned/popup and
empty/lone-"-" titles tooltip:- explicit none, never
exe/group; title change/clear re-originates
remove+add). seat_core mirrors svc86 parse/snapshot/
detail exact Rust vmci-seat (absent old-record none,
malformed/misplaced/non-top bad-win-tooltip whole,
snapshot tooltip= last). Proof container: guest C
harness 535 PASS (was 527), test_shell_agent
PASS=50 incl Wine (was 49; presenter validates
tooltip snapshot exact), cross_e2e Rust<->C PASS,
mingw guest exe compiles.
Membrane, established=false, no real guest run, not
driver-ready, not fully built.

Tray icon pixels (2026-12-24 weave): relevance plain --
seat ring owns shared truth both sides paint into;
guest tray icons painted from win-<exe> catalog
icon-ref show wrong art when the real tray icon
differs, so real guest pixels cross the seat.
Trailing |px:<-|16:<2048 lowercase hex>> after icon,
before tooltip on real-icon tray-add/update: exactly
16x16 BGRA top-down row-major, 1024 bytes (32x32
hex/base64 exceeds the 4096 svc86 record cap, so 16
only), '-' none, absent keeps, px:- clears, markers
refuse, malformed/dimension/length mismatch refuses
bad-tray-px whole, snapshot px= before tooltip=,
icon-ref stays fallback identity, pixels never
fabricated. shell_agent_tray px always carried;
shell_agent_tray_px_from_bgra converts an HICON-like
16x16 BGRA buffer (stride padding skipped, other
shapes refuse whole). Explorer TrayItem hIcon is an
Explorer-process handle, so enumeration alone cannot
extract: px stays empty (px:-) until an in-Explorer/
owner helper feeds the buffer, labelled exact.
seat_core mirrors svc86 px parse/snapshot/detail
exact Rust vmci-seat. Proof container: guest C
harness 560 PASS RESULT PASS all (synthesized BGRA
pattern), test_shell_agent PASS=26 FAIL=0 SKIP=1
(Wine leg skipped, mingw guest exe cross-compiles),
cross_e2e Rust<->C PASS. Membrane, established=false,
no real guest HICON/guest run, not driver-ready,
not fully built.

Pinned / quick-launch origination (2026-12-24):
shell_agent_win enumerates the real per-user pinned
folder (%AppData%\Microsoft\Internet Explorer\Quick
Launch\User Pinned\TaskBar .lnk files, name-sorted
order; Taskband registry order not parsed yet)
beside Start Programs, core merges Start+pinned
duplicates, originates pin-add/update/remove after
identity/profile markers; kind 14/15 pin/unpin
creates/deletes the real pinned shortcut
(shell_agent_win_pin), next poll re-originates
truth. seat_core mirrors svc86 pin grammar/snapshot
exact. Proof container: guest harness RESULT PASS
all (574 PASS), test_shell_agent PASS=56 FAIL=0
(Wine leg included), mingw guest exe compiles.
Membrane, established=false, no real guest run,
not driver-ready, not fully built.

Guest toast origination (2026-12-24 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; a guest notification is shell
truth, so the guest arm originates it in the exact
host grammar the plasma toast stack already paints,
never a host-only notification list, under one
root/session/shell/profile. shell_agent core takes
toast truth from its source (id toast:<slug>, owner
hwnd, title), validates slug/owner-current-top/
title/cap-8/dup whole-poll fail-closed, originates
toast-remove before owner win-remove and toast-add
(re-add updates in place) after windows +
identity/profile markers + pins. seat_core svc86
accepts toast-add/toast-remove exact (bad-toast/
bad-toast-owner/stale-toast/too-many-toasts,
win-remove cascades owned toasts), snapshot
`toasts [id@owner,...]` stack order + per-toast
title lines; Rust vmci-seat + shell-merge mirror
exact, shell_bridge snapshot_records emits
toast-add records into shell-state, menu-launch
presenter validates + lists toast lines.
Win32 source is the notification-listener seam:
balloon/toast windows do not expose the owning app
hwnd and UserNotificationListener needs package
identity + consent, so shell_agent_win honestly
originates zero toasts until a listener with owner
truth feeds the set, labelled exact, never an
invented owner. Proof container: guest harness
592 PASS FAIL=0 (was 574), test_shell_agent
PASS=37 FAIL=0 SKIP=1 (Wine absent this container,
mingw guest exe cross-compiles), vmci-seat 52+12+3
(was 51+12+3), shell-merge PASS=42 (was 41),
plasma 296/0, shell_bridge 380/0 (was 378),
weston-nest 31/0. Membrane, established=false,
QML unrendered, no PC/VM/guest run, not
driver-ready, not fully built. Next seam:
nested-wsl puller truth to seat/plasma Olive
paint. (Taskbar middle/shift-click new-instance
completed host-side same night: pinned middle +
Shift+right menu classification, plasma 299/0.)

Taskbar Jump List origination (2026-12-24 weave):
guest shell agent originates jump-add/jump-remove
per-app pinned/recent/task destinations after
identity/profile markers (cap 64, order 0..15,
re-add updates in place, bad section/dup key refuse
whole poll); seat_core svc86 mirror + snapshot
jumps segment/pipe lines; host jump| queues kind
16 by key only, shell_agent_apply_jump executes the
originated target (Win32 ShellExecuteA), stale key
refuses fn uncalled. Win32 source honestly zero:
AutomaticDestinations are per-AppUserModelID-hash
compound files, no proven catalog app-id mapping
yet, labelled exact. Proof container: harness 605
PASS FAIL=0, test_shell_agent PASS=69 FAIL=0
SKIP=0 (Wine leg ran, jumps [] in wine snapshot),
vmci-seat 53+12+3, shell-merge 43/0, plasma 312/0,
shell_bridge 383/0, weston-nest 32/0. Membrane,
established=false, QML unrendered, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
nested-wsl puller truth to seat/plasma Olive paint.

Task-order guest C mirror (2026-12-25 weave):
seat_core svc86 accepts host task-order|top-ids
exact mirror Rust vmci-seat (grammar/stale/
not-task refuse whole, kind 17 joined order
latest-wins, snapshot task-order:<joined>,
win-remove purge, drain kind 17). shell_agent
apply fails closed -- no Explorer taskbar reorder
apply wired, guest repaint never claimed. Proof
container: harness 619 PASS (605+14), mingw
compile clean, vmci-seat cargo 69 passed.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Guest C svc87 mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both sides paint
into; guest frames must reach the host presenter and
host input must route back to the focused guest
window under the one armed session, but the guest C
answerer refused svc87 NOT_IMPLEMENTED, so the ring
only existed host-side. seat_core now mirrors
answer_frame_input_with_state exact: binding gate
(svc82 record + svc86 identity/profile markers,
unarmed/incomplete/missing/malformed/mismatch refuse
whole), frame deposit (geometry/format/dirty/torn/
stale/duplicate-conflict refuse, duplicate identical
idempotent, hwnd-sorted surfaces, pixel bytes kept),
input (svc74 validation, focused bound window only,
queue + poll-input drain, duplicate idempotent),
snapshot, pull-pixels (seq/checksum exact or
pixel-drift/unknown-surface whole, deposited bytes
tail exact), render/header byte-exact, malformed
INVALID empty. Proof container: guest C harness 645
PASS (619+26 svc87 legs), mingw guest exe compile
clean. Membrane, established=false, container
pattern payload only, no real Windows window/
IVSHMEM/GPU/Wayland/KWin, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest
shell agent originates real window frames + applies
drained input in guest (Mikal exact yes for guest
run).

Guest C svc86 catalog mirror (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; the guest Start Menu app table
must originate over the seat or host Start paints a
list the guest never said, and the C answerer
refused app| unknown-record while Rust vmci-seat
accepted it (3884df5). seat_core now mirrors the
Rust app|/app-remove| arm exact: 10-field shape +
start 0|1 (bad-app-record), id slug (bad-id), icon
sha '-' or 64 lower hex (bad-icon-sha256), sides
exactly guest (bad-sides), preferred guest
(preferred-not-in-sides), clean name/icon-ref/
profile-ref/save-ref (bad-<what>), cap 512
(too-many-apps, re-add at cap updates in place),
app-remove stale-app / shape unknown-record.
Snapshot apps segment + pipe lines after jumps,
byte-exact Rust. No assoc state on this seat yet,
no assoc cascade, labelled exact. Limit labelled:
snapshot render buffer stays 70000, so a worst-case
512 max-field catalog snapshot fails closed
STATUS_BUFFER_TOO_SMALL (same pre-existing tray-px
class); grammar/cap parity is exact, render
capacity is not. Proof container: guest C harness
668 PASS (645+23 catalog legs) FAIL=0, mingw guest
exe compile clean. Membrane, established=false, no
live guest origination, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: assoc
origination mirror (catalog now present both sides,
assoc cascade becomes wireable) or drained-close
apply.

Assoc origination mirror (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; guest file-association truth must
originate over the seat or host double-click resolves
a list the guest never said, and this answerer
refused assoc| unknown-record while the Rust seat
accepted it. seat_core now mirrors the Rust svc86
assoc|/assoc-remove| arm exact (grammar/refusal
order, enabled naming guest catalog truth or
stale-app, disabled may name none, cap 512, re-add
in place, app-remove cascade, snapshot assocs
segment + assoc| lines byte-exact). Proof container:
guest C harness 691 PASS, mingw guest exe compile
clean. Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built.

Focus/maximize guest flip mirror (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
faces paint into, one taskbar; Rust vmci-seat +
shell-merge accepted guest focus|id (241480b) and
maximize|id / unmaximize|id (41741b3) but this C
answerer refused them unknown-record, so the guest
face kept painting pressed/max= truth from win-add
only after applying a host click/task-maximize.
seat_core now mirrors both Rust arms exact: focus
empty-id / field-too-long / stale-window / already-
focused (sole focused, not minimized) refuse whole,
target sole focused, minimized clears, flashing
stops; maximize/unmaximize empty-id / field-too-
long / stale-window / not-task-window, then already-
minimized before already-maximized, unmaximize
not-restorable; detail lines byte-exact Rust. Proof
container: guest C harness 710 PASS (691+19 flip
legs) FAIL=0, mingw guest exe compile clean,
vmci-seat cargo 73 passed (58+12+3), shell-merge
PASS=50 FAIL=0. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: guest agent originates flips live /
drained-close apply (Mikal exact yes for guest run).

Agent originates focus flip live (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
faces paint into, one taskbar; svc86 accepts guest
focus|id on all three faces, but the agent still
originated a focus-only poll diff as win-remove+win
pairs, tearing down both windows for a pressed-state
flip. shell_agent_poll now originates one focus|id
when the window set is identical and every field
except focused matches prev, exactly one cur focused
window, target not minimized/flashing (seat focus|
clears both, originating otherwise would diverge);
focused folds into prev, remove/add loops keep every
window. Focus lost or any other field changed falls
through to remove+add exact; refusal leaves prev
untouched for retry. Proof container: guest C harness
713 PASS (710+3 flip legs: closed-loop poll now 1
record, flip back 1, repoll silent, restore 1),
mingw guest exe compile clean, test_shell_agent.sh
PASS=59 FAIL=10 identical at clean HEAD 910575b
(presenter legs pre-existing, labelled exact).
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: agent
originates maximize/minimize flips live same shape /
drained-close apply (Mikal exact yes for guest run).

Agent originates maximize flip live (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
faces paint into, one taskbar; svc86 accepts guest
maximize|id / unmaximize|id on all three faces, but
the agent still originated a maximized-only poll diff
as win-remove+win, tearing the window down for a max=
flip. shell_agent_poll now originates one maximize|id
/ unmaximize|id per differing top window when the
window set is identical and every field except
maximized matches prev (geometry included, so seat
geom truth never goes stale; minimized maximize
target or non-top flip falls through remove+add
exact, seat would refuse those flips whole);
maximized folds into prev per accepted record,
refusal keeps accepted flips folded for retry.
Proof container: guest C harness 718 PASS (713+5:
closed-loop maximize 1 record, snapshot max=1,
repoll silent, unmaximize 1, min-clear remove+add
fallthrough; fs6 capture legs now exact sole
maximize|/unmaximize| records), mingw guest exe
compile clean. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: agent originates minimize/restore flips
live same shape / drained-close apply (Mikal exact
yes for guest run).

Agent originates minimize flip live (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
faces paint into, one taskbar; svc86 accepts guest
minimize|id / restore|id on all three faces (no
kind/already refusal, sets minimized only), but the
agent still originated a minimized-only poll diff as
win-remove+win, tearing the window down for a min=
flip. shell_agent_poll now originates one minimize|id
/ restore|id per differing window when the window set
is identical and every field except minimized matches
prev (geometry/focused included, so seat truth never
goes stale; any other field changed falls through
remove+add exact); minimized folds into prev per
accepted record, refusal keeps accepted flips folded
for retry. Flip family complete: focus/maximize/
minimize all originate live. Proof container: guest
C harness 722 PASS (718+4: closed-loop minimize 1
record, snapshot min=1, repoll silent, restore 1;
fs6 capture leg now exact sole restore| record),
mingw guest exe compile clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained-
close apply / agent originates catalog+assoc live
(Mikal exact yes for guest run).

Agent originates catalog+assoc live (2026-12-25
weave): relevance plain -- seat ring owns shared
truth both faces paint into, one catalog; svc86
accepted guest app|/assoc| on all three faces but
the agent never originated them, so host Start
painted a list the guest never said (drained-close
apply already wired: guest kind 6 drain posts
WM_CLOSE post-only, nested apply_close, so this
beat took the catalog+assoc seam). shell_agent_poll
now diffs catalog truth from the real Start
enumeration launch registry (id from target exe
basename, shortcut name trimmed nonempty or no
originate, Programs start=1 / pinned-only start=0
merged OR on duplicates, icon-ref id, sha '-',
profile-ref sanitized profile directory, save-ref
save:<id> naming convention only) and assoc truth
from the source assoc set exact seat grammar
(enabled naming no catalog app / bad mime / dup
key refuse whole poll zero records, disabled may
name none), after identity/profile markers + pins:
assoc-remove gone, app-remove gone with prev assoc
cascade mirror, app add/update, assoc add/update,
unchanged repoll silent. Win32 assoc source
honestly zero until UserChoice/ProgId mapping to
catalog app id + mime is proven (toast/jump seam
precedent), fixture/harness sources prove the path.
Proof container: guest C harness 731 PASS (722+9
catalog/assoc legs incl. seat closed loop),
mingw guest exe compile clean, probe fixture
app|/assoc| exact. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully
built. Next seam: Win32 assoc enumeration
(UserChoice/ProgId mapping) / drained tray/start
guest run (Mikal exact yes).

Win32 assoc enumeration (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one catalog; catalog+assoc origination landed
but the Win32 source still originated zero assocs, so
host file associations painted nothing the guest
chose. shell_agent_win_read now enumerates per-user
HKCU Explorer FileExts UserChoice ProgId (fallback
HKCR ext default ProgId), reads ProgId shell-open
command + HKCR Content Type, env-expands, and maps
through new portable shell_agent_assoc_map: command
exe basename derives exact as catalog id, must name a
named launch-registry entry (enabled stale-app would
refuse whole poll), ext/mime lowercased exact seat
grammar, prio 0 enabled 1 (default handler); quoted
and unquoted commands exact, unmapped/nameless/bad
mime/ext/non-exe skip, never invented, one bad entry
never refuses the poll. Extensions with no FileExts
key do not originate (bounded per-user truth).
Proof container: guest C harness 734 PASS (731+3
mapper legs) FAIL=0, mingw guest exe compile clean.
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
tray/start guest run (Mikal exact yes) / Jump List
AutomaticDestinations app-id mapping.

Jump List AutomaticDestinations app-id mapping
(2026-12-25 weave): relevance plain -- seat ring
owns shared truth both faces paint into, one
catalog; jump-add origination landed but the Win32
source originated zero jumps, so the host Olive
right-click Jump List painted nothing the guest
pinned or opened. shell_agent_win_read now
enumerates per-user AutomaticDestinations compound
files, maps the filename AppID back to catalog
truth through new portable
shell_agent_jump_appid_map (CRC-64 poly
0x92C64265D32139A4 reflected-table shape, init
all-ones, uppercase UTF-16LE; candidate raw +
KNOWNFOLDERID-normalized forms of every named
launch-registry target; exactly one distinct
catalog id or skip -- explicit-AppUserModelID and
unmapped files never invented), reads the DestList
stream via structured storage (StgOpenStorage) and
parses it portable (v1..4, pin status -> pinned/
recent, order sequential per section cap 16, label
basename, target exact, malformed file skips exact
never whole poll, merged 32/64-bit lists dedupe +
renumber). Research: Hexacorn appid_calc
(hexacorn.com/blog/2013/04/30/jumplists-file-names-
and-appid-calculator + tools/appid_calc.pl, poly +
normalization, confidence high -- verified against
published Notepad x64 9b9cdc69c1c24e2b / x86
918e0ecb43d17e23 and explicit-ID values) and libyal
Jump lists format (github.com/libyal/dtformats,
DestList layout, confidence high); unresolved:
explicit AppUserModelID strings are not enumerated
yet, CustomDestinations tasks not read, DestList
order taken as paint order. Proof container: guest
C harness 741 PASS (734+7 mapper/DestList legs)
FAIL=0, mingw guest exe compile clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
tray/start guest run (Mikal exact yes) / explicit
AppUserModelID enumeration for jump mapping.

Explicit AppUserModelID jump mapping (2026-12-25
weave): relevance plain -- seat ring owns shared
truth both faces paint into, one catalog; apps that
set an explicit AppUserModelID hash that string
(not the exe path) into their AutomaticDestinations
filename, so those Jump Lists still skipped
unmapped after the path-candidate mapper landed.
Launch entries now carry app_user_model_id from the
shortcut System.AppUserModel.ID property
(PKEY_AppUserModel_ID via IPropertyStore in
resolve_lnk, VT_LPWSTR 1..128 exact or none, never
truncated); core keeps exact AUMID shape only
(1..128 printable ASCII, no spaces), Start+pinned
duplicates fill from whichever shortcut carries it,
mapper hashes it as one more candidate requiring
exactly one distinct catalog id (same explicit ID
on two apps = ambiguous skip, bad shape never maps
even at its own hash). Pin creation writes the same
property back (SetValue+Commit before Save, failure
refuses pin whole) so a pin never splits identity
from its Start shortcut. Research: Microsoft Learn
MsiShortcutProperty System.AppUserModel.ID on
shortcuts (https://learn.microsoft.com/en-us/archive/blogs/windows_installer_team/windows-7-taskbar-support-with-the-msishortcutproperty-table),
confidence high on property contract; unresolved:
Wine shortcut-property persistence, process/window
explicit IDs with no shortcut carrying them (still
skip exact), CustomDestinations tasks. Proof
container: guest C harness 744 PASS (741+3 explicit
aumid exact/ambiguous/bad-shape) FAIL=0, mingw
guest exe PE32+ compile clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
tray/start guest run (Mikal exact yes) /
CustomDestinations task entries.

CustomDestinations task entries (2026-12-25
weave): relevance plain -- seat ring owns shared
truth both faces paint into, one catalog;
AutomaticDestinations pinned/recent originated but
the app's own Tasks never did, so host Olive
right-click painted no guest task verbs.
shell_agent_win_read now also enumerates per-user
CustomDestinations flat files (same AppID filename
mapping, .customDestinations-ms suffix accepted,
missing Automatic folder no longer skips Custom,
1MiB whole-file cap, one bad file skips that file
only) parsed by new portable
shell_agent_jump_custom_parse: header version 2 +
categories (0 custom name+entries walked, not
emitted -- seat grammar has no custom section and
mapping to recent would lie; 1 known frequent/
recent identifier only; 2 user tasks emitted
section task order sequential cap 16), footer
0xbabffbab per category, entry Shell Link CLSID +
MS-SHLLINK shortcut (bare shortcut also accepted,
both framings documented) walked exact by section
sizes (header/IDList/LinkInfo/StringData/
ExtraData, no per-entry length exists). Label is
System.Title (PKEY_Title) from the property-store
ExtraData block -- Microsoft requires that display
name on task links, description is tooltip only
and never the label; no title = separator skipped,
indirect "@dll,-id" title skipped unresolved in
portable core, never painted raw. Target is the
LinkInfo local path (unicode offsets win, suffix
appended exact), arguments carried as
"\"<path>\" <args>" and kind-16 Win32 apply splits
exe/args exact (malformed quoted shape refuses,
plain pinned/recent targets unchanged). Research:
libyal Jump lists format section 3 (github.com/
libyal/dtformats, header/category/footer/entry
shape, confidence high), Microsoft Learn
SHARDAPPIDINFOLINK System.Title requirement
(learn.microsoft.com/en-us/windows/win32/api/
shlobj_core/ns-shlobj_core-shardappidinfolink,
confidence high); tvly absent in container.
Unresolved: CLSID-prefix vs bare-shortcut framing
in a real guest file (both accepted, other shell
objects refuse whole file), property-store title
layout against a real guest file, custom-category
destinations have no seat section yet. Proof
container: guest C harness 748 PASS (744+4 custom
task/footer/truncated/version) FAIL=0, mingw guest
exe PE32+ compile clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
tray/start guest run (Mikal exact yes) / custom-
category seat section.

Custom-category seat section (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
faces paint into, one catalog; CustomDestinations
type-0 custom categories were walked but never
emitted, so an app's own named destination groups
never reached the host Olive right-click. Seat
grammar now carries section custom on every face
(guest agent parse/validate/kind-16 apply, guest C
seat_core, vmci-seat svc86, shell-merge, plasma
paint/route + seat.js, shell_bridge, nested vsock,
dwm-top menu-launch): order sequential across
custom categories cap 16, label
"<category>: <System.Title or target basename>"
so category truth paints exact, never mapped to
recent; unnamed/oversize/indirect-title/no-target
entries skip exact; paint rank Pinned, Recent,
Custom, Tasks; click stays key-only
jump|<app>|custom|<order>. Proof container: guest
C harness 748 PASS FAIL=0 (custom fixture now
Pinned: Doc + Recent docs: b.txt basename fallback
+ task in one file), mingw guest exe PE32+ compile
clean, vmci-seat cargo 73 passed (58+12+3),
shell-merge PASS=50 FAIL=0, plasma 320/0,
shell_bridge 427/0, nested seat_vsock 668/0.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam:
drained tray/start guest run (Mikal exact yes) /
drained-close apply.

Guest applies drained svc87 input (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
faces paint into; host pointer/key/wheel queued svc87
verb 2 but only wire verb 3 poll-input ever drained
it, so queued input never reached a real guest
window. seat_frame_drain_input now pops the same
queue FIFO in-process (bad args -1 queue untouched,
empty 0, record exact hwnd/seq/kind/x/y/code/flags);
main_win frame_input_drain_apply runs beside intent
drain between connections under the same
RT_SHELL_AGENT gate (agent off = records stay queued
exact, never applied/faked) and applies each through
input_win_inject, the real SendInput path svc74
already uses (kind/flags shape identical). Refused
record (dead hwnd, short SendInput) logs exact
status/injected, does not block the queue, never
retried/replayed. Wire verb 3 shares the one queue:
whichever drains first takes the record, never both.
Proof container: guest C harness 754 PASS (748+6
wheel/key queue, bad-args, FIFO exact, empty, wire
poll 0 after) FAIL=0; mingw absent in container so
guest exe NOT compiled here, main_win apply unrun.
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
tray/start/input guest run (Mikal exact yes) /
live presenter pull/paint loop.

Guest frame origination (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; svc87 deposit/pull-pixels, host
presenter paint, and drained-input SendInput all
existed, but nothing in the guest originated a
frame, so the host Olive face only painted stub
deposits. After a landed shell poll, the agent now
captures each current non-minimized window
(shell_agent_frame_poll portable core;
shell_agent_win_capture PrintWindow
PW_RENDERFULLCONTENT=2 full-window into a reusable
32bpp top-down DIB, -lgdi32), downscales BGRA
nearest to the svc87 inline cap (61440 bytes,
dims <=1024, integer divisor aspect kept, alpha
forced opaque -- PrintWindow alpha is not
transparency truth), and deposits via new
seat_frame_deposit, which builds the exact svc87
verb 1 payload and runs the same binding gate as
the wire (svc82 session + svc86 identity/profile
markers + known window). Geometry deposited is
the scaled size at the real window x/y (native
size waits for IVSHMEM, labelled membrane).
Unchanged capture deposits nothing, seq advances
only on accepted change, blank all-zero capture
refuses that window (PrintWindow failure shape,
never zero placeholder), minimized skips, one
window's refusal never blocks the rest or advances
its seq, no identity = zero captures. Research:
tvly absent; web search Microsoft Q&A PrintWindow
PW_RENDERFULLCONTENT shape + Chromium
snapshot_win.cc (flag undocumented, Win8.1+,
DirectComposition content; blank/white success
possible on GPU windows -- hence blank refusal),
confidence high on flag value/shape, unresolved:
real-guest capture quality per app class, DPI
scaling of GetWindowRect vs DIB, layered-window
alpha. Proof container: guest C harness 766 PASS
FAIL=0 (fit native/1080p/wide-strip/zero, no-
identity zero captures, stale+unknown refuse,
scaled 128x96 deposit seq3, unchanged silent,
blank refused seq held, changed seq4, wire
snapshot surface exact, malformed deposit -1),
cross_e2e portable PASS, capture fn stub-header
syntax check clean; mingw absent in container so
guest exe NOT compiled here, PrintWindow unrun.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam:
drained tray/start/input/frame guest run (Mikal
exact yes) / native-size IVSHMEM frame transport.

Native chunked frame transport (2026-12-25 weave):
agent frame poll deposits native size (downscale
only past 8192 dim / 33177600 byte cap) through
seat_frame_deposit verbs 6-8 chunked in-process,
same svc87 binding gate; seat_core mirrors Rust
verbs 6-10 exact (begin/chunk/finish/abort/
pull-chunk, heap surface pixels, staging per hwnd,
surface replaced only at finish, verb 5 native
refuses frame-too-large-for-pull). No real IVSHMEM
surface exists in tree, existing wire chunks
instead, labelled exact. Proof container: guest C
harness 769 PASS (766+3 native wire legs, 256x192
native deposit), cross_e2e portable PASS; mingw
absent, guest exe NOT compiled here, PrintWindow
unrun. Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
drained tray/start/input/frame guest run (Mikal
exact yes) / dwm-top+shell_bridge native mirror.

Horizontal wheel (2026-12-25 weave): svc87/svc74
kind=3 flags=8 SEAT_INPUT_FLAG_HORIZONTAL accepted
both seat_core validators (other bits refuse whole),
input_win SendInput MOUSEEVENTF_HWHEEL (0x1000) for
flags&8, delta positive = right. Proof container:
harness 772 PASS (769+3), input_win stub-header
syntax clean; mingw absent, guest exe NOT compiled
here, SendInput unrun. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully
built. Next seam: drained guest run (Mikal exact
yes).

X buttons (2026-12-25 weave): button code 3/4 =
XBUTTON1/2 accepted both seat_core validators
(svc87 queue + svc74 inject; code 5+ refuses whole),
input_win SendInput MOUSEEVENTF_XDOWN/XUP with
mouseData 1/2. Host faces: window-host BTN_SIDE/
BTN_EXTRA (0x113/0x114) map code 3/4 real pointer
both modes + registry hook hwnd,x,y[,code];
dwm_top RT_FRAME_POINTER=x,y[,code]; shell_bridge
presenter routes code 4, refuses code 5; vmci-seat
encode code<=4. Proof container: harness 776 PASS
(772+4) FAIL=0, input_win stub-header syntax clean,
shell_bridge 434/0, plasma 320/0, vmci-seat
60+12+3, window-host 94/0 weston SKIP, dwm_top X
legs PASS in full menu suite PASS=665 FAIL=33
(shell-taskbar malformed-snapshot legs, unrelated
to pointer code; prior recorded 670/21); mingw
absent, guest exe NOT compiled here, SendInput
unrun. Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
drained guest run (Mikal exact yes).

Mouse-leave (2026-12-25 weave): relevance plain -- seat
ring owns shared truth both faces paint into; host
pointer leaving a guest surface never crossed, so guest
hover state stuck and WM_MOUSELEAVE never fired. Input
kind=5 mouse-leave (code/flags pinned 0, x/y last inside
pos) accepted both seat_core validators (svc87 queue +
svc74 inject; code/flags nonzero refuse whole), vmci-seat
INPUT_MOUSE_LEAVE + mouse_leave constructor, bridge
_valid_input_event kind 5, window-host real wl_pointer
leave queues kind=5 both registry and frame modes
(focused/binding gates refuse exact like other input;
unfocused hover leave refused, labelled), hooks
,leave suffix both modes; dwm_top RT_FRAME_POINTER
=x,y,leave records kind=5, presenter routes it bound,
bad suffix rc=1. Guest input_win posts WM_MOUSELEAVE
(0x02a3) direct -- SendInput cannot synthesize it --
and never foregrounds (leave must not steal focus
back); hwnd 0 = foreground, dead/none fail closed.
Proof container: harness 780 PASS (776+4), shell_bridge
435/0, plasma 320/0, vmci-seat 61+12+3, window-host
97/0 weston SKIP (real leave unrun live), dwm_top
compile clean + direct scripted ,leave record exact /
bad suffix rc=1 (full menu suite killed by timeout
this beat, leave legs in suite for next run), input_win
stub-header syntax clean; mingw absent, guest exe NOT
compiled here, PostMessage unrun. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
guest run (Mikal exact yes) / hover move coalescing.

Hover move + coalescing (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into; host pointer motion only queued while a button
was held, so guest hover/tooltips/menus never saw the
mouse, and uncoalesced motion would fill the 64-deep
svc87 queue and starve clicks. Window-host ptr_enter +
ptr_motion now queue kind=1 hover (same-pos coalesced
host-side, unfocused live hover suppressed+counted,
leave resets); seat queue (vmci-seat + guest C mirror
exact) replaces an undrained tail move same hwnd in
place -- input-coalesced detail, newer seq/pos wins,
order kept, full queue still accepts coalescable move,
button/key/wheel tail breaks it. Bridge + window-host
reply validators accept input-coalesced exact kind=1
only. dwm_top RT_FRAME_POINTER=x,y,move records kind=1;
hooks ,move both window-host modes. Proof container:
harness 784 PASS (780+4), shell_bridge 436/0, plasma
320/0, vmci-seat 61+12+3, dwm_top compile clean +
,move leg in menu suite. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully built.
Next seam: drained guest run (Mikal exact yes) /
cursor shape guest->host.

Cursor shape guest->host (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into; host hover/input crossed guest-ward but guest
cursor shape never crossed back, host always default
arrow over guest windows. svc87 verb 11 cursor:
hwnd/seq + shape code standard IDC_* only (0 hidden,
1 default .. 14 help), unknown/custom refuses whole
unknown-cursor-shape, known window only, seq stale/
duplicate rules as input, snapshot cursor lines for
live windows (closed purged), accepted mouse-leave
clears. Guest agent cursor poll (GetCursorInfo +
WindowFromPoint root, IDC handle match exact, custom
refuses, desktop deposits default reset) deposits via
seat_cursor_deposit same gate. Host: bridge snapshot
cursor parse + pixel-file header cursor= + presenter
shape-only rewrite / leave / close reset; window-host
wp_cursor_shape_manager_v1 set_shape enter-serial
(hidden set_cursor NULL), reset leave/close/focus-loss,
no-manager labelled refused; dwm_top header validate/
report + leave reset. Proof container: harness 798
PASS (784+14), shell_bridge 440/0, vmci-seat 61+12+3,
mingw guest exe compiles, window-host build clean.
Membrane, established=false, no PC/VM/guest run,
set_shape unrun live (weston headless no enter), not
driver-ready, not fully built. Next seam: drained
guest run (Mikal exact yes).

Key release-all (2026-12-25 weave): relevance plain --
seat ring owns shared truth both faces paint into;
cursor got leave/close/focus-loss reset but keyboard
had none: wl_keyboard leave queued nothing, a key
held through focus loss stayed down in the guest
forever (SendInput state global), enter held-keys
array ignored. svc87 input kind 6 release-all
(x/y/code/flags 0): seat tracks pressed VKs per hwnd
from accepted kind=4 down/up (extended kept),
snapshot keys-down lines sorted codes e=extended
live windows only (closed purged), kind 6 clears;
kind 6 + tracked kind=4 up exempt from focused gate
(known window only, focus already left), untracked
up/down still refuse unfocused exact. Guest
input_win tracks pressed VKs press-order from
successful injects, kind 6 KEYUPs all reverse order
one batch, injected=released (0 honest), never
foregrounds, short SendInput keeps set. svc74 kind 6
same shape, injected cap 255/0-ok exception. Host:
window-host held evdev set, kbd leave queues kind 6,
kbd enter syncs held array down, snapshot keys-down
parse+log, hook states 2 release/3 enter; bridge
kind=6 valid + frame-key kind=6 route + keys-down
parse/lines; dwm_top RT_FRAME_KEY=release-all.
Proof container: harness 810 PASS (798+12),
shell_bridge 445/0, plasma 320/0, vmci-seat cargo
61+12+3, mingw guest exe compiles, window-host build
clean + suite PASS=183 FAIL=30 (28 pre-existing
live-seat legs fail identical family at HEAD in this
container, svc86 snapshot seat-bad-snapshot; my 2 new
live legs fail same root unknown-window, grep legs
pass), dwm menu PASS=670 FAIL=38 (binding/
malformed-snapshot family, my 2 release-all legs
PASS). Membrane,
established=false, no PC/VM/guest run, real
wl_keyboard leave/enter unrun live (weston headless
no seat), not driver-ready, not fully built. Next
seam: drained guest run (Mikal exact yes) / key
repeat (kbd_repeat ignored, client-side timer).

Button release-all (2026-12-25 weave): svc87/svc74
input kind 7 (x/y/code/flags 0) pointer/focus-loss
reset, mirror of kind 6; seat_core pressed buttons
per hwnd from accepted kind=2 down/up, snapshot
buttons-down sorted live only (closed purged), kind
7 clears (kind=5 leave alone does not), kind 7 +
tracked kind=2 up exempt focused gate; input_win
tracks pressed buttons from successful kind=2
injects, kind 7 SendInputs button-up all reverse
press order (XUP for XBUTTON1/2), honest released
count, clears only on full success, never
foregrounds. Proof container: harness 824 PASS
RESULT PASS all, mingw guest exe compiles,
vmci-seat cargo 61+12+3, shell_bridge 450/0.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam:
drained guest run (Mikal exact yes) / key repeat.

Key repeat (2026-12-25 weave): relevance plain --
seat ring owns shared truth both faces paint into;
wl_keyboard repeat_info was ignored host-side, so a
held key queued one down and never repeated in the
guest (no WM_KEYDOWN repeat, no WM_CHAR stream).
Flag 16 on kind=4 down only, both seat_core
validators (repeat+up refuses whole); svc87 queues
repeat only for a VK in pressed truth (refusal
repeat-not-pressed), pressed set unchanged; guest
input_win re-KEYDOWNs via SendInput, repeat of an
untracked VK refuses before foreground steal. Host
window-host stores repeat_info rate/delay, timers
the most-recent repeatable held evdev (modifiers/
locks/meta excluded), bridge + dwm_top carry
flags=17 records bound. Proof container: harness
832 PASS (824+8), mingw guest exe compiles,
shell_bridge 451/0, vmci-seat cargo 61+12+3,
window-host build clean + suite PASS=190 FAIL=36
(pre-existing live-seat family from pull seq1;
+4 new live repeat legs fail same root). Membrane,
established=false, no PC/VM/guest run, real
repeat_info timer unrun live (weston headless no
seat), SendInput unrun, not driver-ready, not
fully built. Next seam: drained guest run (Mikal
exact yes) / char-text input kind.

Char-text (2026-12-25 weave): relevance plain --
seat ring owns shared truth both faces paint into;
kind=4 VKs cannot carry composed/non-ASCII text, so
typed characters with no VK never reached the guest.
Input kind 8 code = Unicode scalar (0x20..0x10FFFF
except 0x7F/surrogates, controls ride kind=4),
x/y/flags 0, focused gate exact, no pressed truth;
guest input_win SendInputs KEYEVENTF_UNICODE down/up
per UTF-16 unit (wVk=0, wScan=unit, surrogate pair
non-BMP; Microsoft KEYBDINPUT docs: UNICODE combines
only with KEYUP, VK_PACKET -> WM_CHAR). Host faces:
bridge frame-key kind=8, dwm_top RT_FRAME_KEY=
char:<cp>, window-host RT_WINDOW_HOST_CHAR_TEST hook
(real xkb/text-input decode not in tree, scripted
labelled). Proof container: harness 838 PASS
(832+6), mingw guest exe compiles, shell_bridge
452/0, plasma 320/0, vmci-seat cargo 61+12+3,
window-host build clean + suite PASS=193 FAIL=40
(pre-existing live-seat family; +5 new live char
legs fail same root unknown-window, grep legs pass).
Membrane, established=false, no PC/VM/guest run,
SendInput unrun, not driver-ready, not fully built.
Next seam: drained guest run (Mikal exact yes) /
real xkb keymap + text-input decode host-side.

Focus-request (2026-12-25 weave): relevance plain --
seat ring owns shared truth both faces paint into;
host focus gain (KDE click/alt-tab, wl_keyboard
enter) never reached the guest, so guest focus truth
went stale and later keys refused unfocused. Input
kind 9 x/y/code/flags 0, hwnd required: queues to a
known unfocused window (seat-exempt like release-all,
unknown/bad shape refuse whole), seat focused truth
unchanged (guest-originated only, intent never fakes
focus); guest input_win restore+raise+
SetForegroundWindow verified exact (foreground-lock
refusal honest STATUS_UNSUCCESSFUL), next svc86 poll
originates the real flip. Host faces: bridge
frame-key kind=9, dwm_top RT_FRAME_KEY=focus,
window-host kbd-enter origination +
RT_WINDOW_HOST_FOCUS_TEST hook. Proof: harness 846
PASS, mingw PE32+ clean. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully
built.

Close-request (2026-12-25 weave): relevance plain --
seat ring owns shared truth both faces paint into;
host X button (xdg_toplevel close / popup done)
printed "-> WM_CLOSE to guest" and queued nothing,
so the guest window never heard it. Input kind 10
x/y/code/flags 0, hwnd required: queues to a known
unfocused window (seat-exempt like focus-request,
unknown/bad shape refuse whole), seat window truth
unchanged (intent never fakes close); guest
input_win PostMessage WM_CLOSE exact (ask, never
force; app may prompt/refuse, post failure honest
STATUS_UNSUCCESSFUL), next svc86 poll originates
win-remove only when really gone. Host faces:
bridge frame-key kind=10, dwm_top RT_FRAME_KEY=
close, window-host toplevel-close/popup-done
origination + RT_WINDOW_HOST_CLOSE_TEST hook.
Proof: harness 854 PASS, mingw PE32+ clean.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Resize-request (2026-12-25 weave): relevance plain --
seat ring owns shared truth both faces paint into;
host toplevel configure (KWin drag-resize/maximize)
printed size and queued nothing, so guest window
kept old size while host surface changed. Input
kind 11 x=width y=height 1..8192 (frame native max
dim), code/flags 0, hwnd required: queues to a
known unfocused window (seat-exempt like
close-request, unknown/bad shape refuse whole),
undrained tail resize coalesces like hover move,
seat geometry truth unchanged (intent never fakes
size); guest input_win SetWindowPos SWP_NOMOVE|
NOZORDER|NOACTIVATE exact (app min/max may clamp,
failure honest STATUS_UNSUCCESSFUL), next frame/
svc86 poll originates real geometry. Host faces:
bridge frame-key kind=11, dwm_top RT_FRAME_KEY=
resize:WxH, window-host configure origination
(size differing from frame truth + last queued
only, no loop) + RT_WINDOW_HOST_RESIZE_TEST hook.
Proof: harness 864 PASS, mingw PE32+ clean.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Maximize/unmaximize-request (2026-12-25 weave):
relevance plain -- seat ring owns shared truth
both faces paint into; host toplevel configure
maximized state was ignored (states array
dropped), so KWin maximize resized host surface
while guest IsZoomed/svc86 max= stayed 0 and
restore geometry was lost. Input kind 12/13
x/y/code/flags 0, hwnd required: queues to a
known unfocused window (seat-exempt like
resize-request, unknown/bad shape refuse whole),
seat maximized truth unchanged (intent never
fakes max); guest input_win ShowWindow
SW_MAXIMIZE / SW_RESTORE verified IsZoomed /
not-IsZoomed+not-IsIconic exact (same verify as
shell-agent pending kind 12/13, distinct
channel), failure honest STATUS_UNSUCCESSFUL,
next svc86 poll originates max= flip. Host
faces: bridge frame-key kind=12/13, dwm_top
RT_FRAME_KEY=maximize/unmaximize, window-host
configure states parse + flip origination
(first-configure maximized queues, unmaximize
only after presenter saw maximized, flip
suppresses kind=11 that configure) +
RT_WINDOW_HOST_MAXIMIZE_TEST hook. Proof:
harness 872 PASS, mingw PE32+ clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Fullscreen/unfullscreen-request (2026-12-25 weave):
relevance plain -- seat ring owns shared truth
both faces paint into; host fullscreen is window
truth in that ring, but configure fullscreen
state was dropped, so KWin fullscreen resized
host surface while guest kept caption/border and
windowed rect. Input kind 14/15 x/y/code/flags
0, hwnd required: queues to a known unfocused
window (seat-exempt like maximize-request,
unknown/bad shape refuse whole), seat truth
unchanged. Kind 14/15 collision checked: shell
pending pin/unpin 14/15 is svc86 shell-intent
channel, distinct from svc87 input (same as
maximize vs task pending 12). Guest input_win
saves style+placement per hwnd, strips
WS_CAPTION|WS_THICKFRAME|WS_MINIMIZEBOX|
WS_MAXIMIZEBOX|WS_SYSMENU via SetWindowLongPtr
GWL_STYLE, SetWindowPos covers
MonitorFromWindow rcMonitor, verified
GetWindowRect == rcMonitor exact; unfullscreen
restores saved style+placement, verified
not-fullscreen; no saved entry / verify miss
honest STATUS_UNSUCCESSFUL. Sources:
https://learn.microsoft.com/en-us/windows/win32/gdi/positioning-objects-on-multiple-display-monitors
https://learn.microsoft.com/en-us/answers/questions/1241629/how-to-remove-windows-caption-and-border-in-wpf-pr
Limit exact: no svc86 fs= truth field yet (not
small: shell-agent/seat/Rust/plasma parsers), so
fullscreen truth is not originated guest->host;
intent/apply never fakes it. Host faces: bridge
frame-key kind=14/15, dwm_top
RT_FRAME_KEY=fullscreen/unfullscreen,
window-host configure states parse + flip
origination (first-configure fullscreen queues,
unfullscreen only after presenter saw fullscreen,
flip suppresses kind=11 that configure) +
RT_WINDOW_HOST_FULLSCREEN_TEST hook. Proof:
harness 880 PASS, mingw PE32+ clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Guest fullscreen truth fs= (2026-12-25 weave):
relevance plain -- seat ring owns shared window
truth both faces paint into (windows, focus,
taskbar, clipboard, files, profile, input), one
root/session/shell/profile, Windows apps native
on Linux, no VM finished shape, no Wine runtime.
Kind14/15 could ask, but a guest window going
fullscreen itself never told the host presenter.
Shell agent now detects top + not-minimized +
caption/thickframe stripped + rect==rcMonitor
exact (kind14 apply shape / borderless apps;
captioned maximized and smaller borderless never
read fs), originates fullscreen|id /
unfullscreen|id flip on change (geometry-changing
entry falls through win-remove+win carrying
15-field |flash:0|1|fs:0|1 after max), seat_core
svc86 stores fs truth, snapshot fs=1 after
flash=1, reply fs=0|1, already-fullscreen /
not-fullscreen / already-minimized /
not-task-window / bad-fullscreen refuse whole,
minimize clears fs. Proof: harness 899 PASS
(880+19), mingw PE32+ clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: host
presenter fs= consumption echo guard (same beat,
window-host) then frame/input ring.
