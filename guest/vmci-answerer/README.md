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
