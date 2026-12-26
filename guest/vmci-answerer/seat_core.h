/* seat_core.h — portable dispatch core for the VMCI guest answerer.
 *
 * Wire protocol matches lx-services/vmci-seat (host client):
 *   frame:    service u32 LE, payload_len u32 LE, payload
 *   response: same service, payload = status i32 LE + data
 *   max payload 66560 bytes; oversize rejected before reading body.
 *
 * Services answered here:
 *   70  SVC_SEAT_PING  echo payload back, STATUS_OK
 *   1   SVC_REG_QUERY  payload = registry path bytes, no NUL,
 *                      e.g. "LXDirect\Version" (host test shape) or
 *                      "HKLM\SOFTWARE\...\ValueName" / "HKCU\...".
 *                      Split at last backslash: subkey \ value name.
 *                      No hive prefix defaults to HKLM. Trailing
 *                      backslash = default value. Response data is
 *                      the raw value bytes (string types: trailing
 *                      NUL stripped by the Windows layer).
 *   2   SVC_REG_SET    payload = type u32 LE, path_len u32 LE,
 *                      path bytes (same shape as service 1), then
 *                      raw value bytes. Types: REG_SZ 1,
 *                      REG_EXPAND_SZ 2, REG_BINARY 3, REG_DWORD 4,
 *                      REG_MULTI_SZ 7, REG_QWORD 11. DWORD must be
 *                      4 bytes, QWORD 8; string types get a
 *                      trailing NUL in the guest if missing.
 *                      Guest creates/opens the key
 *                      (RegCreateKeyEx) and RegSetValueEx.
 *                      Response: STATUS_OK, no data. Bad
 *                      type/length/path fails closed before the
 *                      registry layer is touched.
 *   3   SVC_EVENT_SIGNAL  payload = event name bytes, no NUL
 *                      (max 512, printable ASCII; backslash allowed
 *                      for Global\... names). Guest creates/opens
 *                      the named manual-reset event and SetEvent.
 *                      Response: STATUS_OK, no data.
 *   4   SVC_EVENT_WAIT_CHECK  same payload. Non-blocking check:
 *                      STATUS_OK = signaled, STATUS_WAIT_TIMEOUT
 *                      (258) = not yet (normal answer, not error).
 *                      Wait-check creates/opens the same retained
 *                      manual-reset event, so check-before-signal
 *                      answers 258 instead of not-found.
 *   5   SVC_CREATE_PROCESS  payload = command line bytes, UTF-8,
 *                      no NUL (max 32767 bytes). Guest spawns it
 *                      (CreateProcessA); response data is the new
 *                      pid as decimal text. Empty / oversize /
 *                      embedded NUL = STATUS_INVALID_PARAMETER,
 *                      fail closed, nothing spawned.
 *   71  SVC_WINDOW_LIST  empty payload; response data is text
 *                      lines "hwnd<TAB>pid<TAB>title\n" for visible
 *                      titled top-level windows (unity/rail stub
 *                      shape: guest stub reports window work, host
 *                      composes). Empty list = STATUS_OK, no data.
 *                      If the list would exceed the frame cap the
 *                      whole answer fails closed with
 *                      STATUS_BUFFER_TOO_SMALL — never a truncated
 *                      list the host could mistake for complete.
 *   72  SVC_SURFACE_LIST  empty payload; response data is text
 *                      lines "hwnd<TAB>pid<TAB>x<TAB>y<TAB>w<TAB>h
 *                      <TAB>format<TAB>shm_id<TAB>title\n" for the
 *                      same visible titled windows as service 71,
 *                      with real window geometry (GetWindowRect).
 *                      Stub: format is "BGRA8", shm_id is 0 (no
 *                      shared buffer yet; host falls back to
 *                      RAIL/dirty-rect). Oversize fails closed
 *                      STATUS_BUFFER_TOO_SMALL, never truncated.
 *   73  SVC_DOORBELL   payload = version u32 LE (1), since_seq
 *                      u32 LE (host's last seen seq, 0 = unknown),
 *                      name_len u32 LE, event name bytes (may be
 *                      empty = no event check; else same rules
 *                      as services 3/4). One poll answers both
 *                      halves the host compositor waits on: the
 *                      guest hashes its service-71 window list
 *                      (FNV-1a) and bumps a sequence number when
 *                      the hash changes, and wait-checks the
 *                      named event. Response 20 bytes, 5 u32 LE:
 *                      seq, flags, window_count, hash,
 *                      event_state. Flags: bit0 windows changed
 *                      vs since_seq (host should re-list 71/72),
 *                      bit1 event signaled, bit2 baseline (first
 *                      poll this answerer lifetime). event_state:
 *                      0 none asked, 1 not-yet, 2 signaled. Seq
 *                      starts at 1 and only moves on a real
 *                      window-list change, so a quiet desktop
 *                      polls unchanged forever. Answerer restart
 *                      resets seq: since_seq mismatch still sets
 *                      bit0, host re-lists, never stale. Bad
 *                      version/name/length fails closed before
 *                      the window/event layers are touched.
 *   74  SVC_INPUT      payload = 32 bytes: version u32 LE (1),
 *                      hwnd u64 LE (0 = current focus/pointer),
 *                      kind u32, x i32, y i32 (guest screen px),
 *                      code u32, flags u32. Kinds: 1 mouse move,
 *                      2 mouse button (code 0/1/2 = L/R/M),
 *                      3 mouse wheel (code = signed delta),
 *                      4 key (code = virtual-key 1..255).
 *                      Flags: bit0 down, bit1 up (button/key need
 *                      exactly one), bit2 extended key. Guest
 *                      injects via SendInput; response data is
 *                      u32 LE injected count. Bad version/kind/
 *                      code/flags/coords fails closed before
 *                      the input layer is touched.
 *   75  SVC_WINDOW_STATE payload = 36 bytes: version u32 LE
 *                      (1), hwnd u64 LE (nonzero, required),
 *                      op u32, x i32, y i32, w i32, h i32,
 *                      flags u32 (must be 0 in v1). Ops: 1 query
 *                      (no change), 2 move/resize (x/y/w/h =
 *                      new rect, w/h 1..65535), 3 minimize,
 *                      4 maximize, 5 restore, 6 close
 *                      (WM_CLOSE posted; app may prompt/refuse).
 *                      Non-move ops must carry zero geometry.
 *                      Guest DWM/win32k stays authoritative:
 *                      SetWindowPos (no z-order/activate steal)
 *                      / ShowWindow / PostMessage in the guest,
 *                      then the real state is re-read. Response
 *                      32 bytes: hwnd u64, state flags u32
 *                      (bit0 visible, bit1 minimized, bit2
 *                      maximized, bit3 foreground, bit4 closing
 *                      = close posted, snapshot is pre-close),
 *                      x/y/w/h i32 (GetWindowRect), pid u32.
 *                      Bad version/op/hw0/flags/geometry fails
 *                      closed before the window layer.
 *   30  SVC_GPU_QUERY_ADAPTER  payload = u32 LE version (1).
 *                      Response data is the 168-byte adapter
 *                      identity struct shared with lx-direct
 *                      gpu_dispatch: 10 u32 LE (vendor, device,
 *                      subsys, revision, luid_lo, luid_hi,
 *                      wddm_major, wddm_minor, vram_mb, flags)
 *                      + name[64] + driver[64], NUL-padded.
 *                      Guest view: Linux host owns the GTX 1060,
 *                      avgpu shape driver; DX work splits across
 *                      this seat later. Bad version/length fails
 *                      closed STATUS_INVALID_PARAMETER.
 *   76  SVC_GPU_ADAPTER_CAPS payload = 8 bytes: version u32
 *                      LE (1), caps_mask u32 (nonzero subset of
 *                      SEAT_GPU_CAP_*). Host avgpu adapter
 *                      identity + caps (SEAT-PLAN 76; service
 *                      30 stays the guest-asserted 168-byte
 *                      identity). Response 200 bytes: version,
 *                      struct_size, vendor, device, subsys,
 *                      revision, vram_mb, wddm_major/minor,
 *                      flags, caps_known_mask,
 *                      caps_unknown_mask, d3d_feature_level
 *                      (major<<8|minor), vulkan_api_version
 *                      (major<<22|minor<<12|patch),
 *                      shader_model (major<<8|minor),
 *                      ray_tracing, reserved[2], name[64],
 *                      driver[64]. Caps honesty: a caps value
 *                      counts only with its bit in
 *                      caps_known_mask; unknown caps are zero
 *                      with the bit in caps_unknown_mask, never
 *                      invented. No host probe is wired yet, so
 *                      every requested cap answers unknown.
 *                      Bad version/mask/length fails closed.
 *   77  SVC_GPU_SUBMIT payload = 24-byte header (version 1,
 *                      queue_id nonzero, submit_id nonzero,
 *                      packet_count 1..256, packets_len,
 *                      flags 0) + command packets (opcode u32,
 *                      payload_len u32 multiple of 4 <=4096,
 *                      payload). Opcodes: 1 NOP (0B), 2 CLEAR
 *                      (16B color_bgra/depth_milli 0..1000/
 *                      stencil 0..255/reserved 0), 3 DRAW
 *                      (24B vertex_count 1..16M/instance_count
 *                      1..65535/first_vertex/first_instance/
 *                      topology 1..5/reserved 0), 4 DISPATCH
 *                      (12B x/y/z 1..65535, product <=16M),
 *                      5 BARRIER (8B src/dst masks nonzero
 *                      subset 0x3F). Response 36 bytes:
 *                      version, struct_size, submit_id,
 *                      queue_id, validated_packets,
 *                      executed_packets, flags, packet_bytes,
 *                      checksum (FNV-1a32 of packet stream).
 *                      Execution honesty: no host Vulkan/D3D12
 *                      executor is wired yet, so packets run
 *                      on a Winlator-style dummy/software GPU
 *                      (64x64 in-memory framebuffer/state):
 *                      executed_packets=validated with
 *                      DUMMY_EXECUTED flag set, never a claim
 *                      of real GTX/Vulkan execution. Bad
 *                      header/packet/field fails closed.
 *   78  SVC_GPU_PRESENT payload = 32 bytes: version u32 (1),
 *                      frame_id nonzero, width/height
 *                      1..8192 (product <=7680*4320), format
 *                      (1 = BGRA8), checksum nonzero (FNV-1a32
 *                      of the dummy framebuffer), flags 0,
 *                      reserved 0. Response 40 bytes:
 *                      version, struct_size, frame_id,
 *                      width, height, flags,
 *                      presented_count, checksum, format,
 *                      reserved 0. Presentation honesty: no
 *                      host Wayland/Vulkan presenter is
 *                      wired yet, so the frame is recorded
 *                      in the dummy framebuffer state
 *                      (count bumps, last frame kept) and
 *                      flags say PRESENTED +
 *                      DUMMY_PRESENTED, never a claim of a
 *                      real Wayland/Vulkan present. Bad
 *                      version/id/dims/format/checksum/
 *                      flags fails closed, nothing recorded.
 *   80  SVC_REG_ENUM payload = 24-byte header (version u32
 *                      LE 1, kind u32: 1 subkeys / 2 values,
 *                      start_index u32, max_count u32 1..256,
 *                      reserved u32 0, path_len u32) + key path
 *                      bytes, no NUL, e.g.
 *                      "HKCU\Software\RustyTree" (hive prefix
 *                      optional, default HKLM as service 1;
 *                      bare "HKCU" = hive root; unknown HK*
 *                      hive, empty component, leading/trailing
 *                      backslash fail closed). One page of a
 *                      recursive walk: host pages start_index
 *                      += returned until HAS_MORE clears, so
 *                      UE-V capture can enumerate a whole tree
 *                      instead of named values only (services
 *                      1/2). Response 24-byte header: version,
 *                      kind, start_index, returned_count,
 *                      flags, reserved 0; then entries.
 *                      Subkey entry: name_len u32 + name bytes
 *                      (no NUL, no backslash). Value entry:
 *                      name_len u32, type u32 (verbatim guest
 *                      REG_* type), data_len u32, name bytes
 *                      (empty = default value), raw data bytes
 *                      exactly as stored (string NUL kept,
 *                      unlike service 1). Flags: bit0
 *                      HAS_MORE (a further entry exists past
 *                      this page, probed), bit1 VALIDATED.
 *                      Start past the end = STATUS_OK,
 *                      returned 0. Unknown key =
 *                      STATUS_OBJECT_NAME_NOT_FOUND. A page
 *                      whose entries exceed the frame cap
 *                      (one huge value) fails closed
 *                      STATUS_BUFFER_TOO_SMALL with no partial
 *                      page; host pages past that index or
 *                      fetches by name via service 1. Bad
 *                      version/kind/max/reserved/path fails
 *                      closed before the registry layer.
 *                      Membrane: harness fake + mingw build
 *                      only; PC guest run unproven.
 *   81  SVC_FENCE_ESTABLISH payload = version u32 LE (1) +
 *                      fence-root plan render() text (<=16384
 *                      total). Guest validates the plan exactly
 *                      as the host stub NK arm (hive-file/
 *                      key-root/ipc-root roots inside the fence,
 *                      object-dir/symlink/process-tag/token
 *                      present; malformed = STATUS_INVALID_
 *                      PARAMETER, no state touched), records
 *                      the fence key/ipc for this answerer
 *                      lifetime, and answers honestly: no NK
 *                      hive mount/object dirs are wired in the
 *                      guest answerer yet, so mount FAILED,
 *                      established=false, never faked true.
 *                      Response 24-byte header (version,
 *                      established, steps_ok, steps_total,
 *                      unwound, text_len) + arm render text,
 *                      same shape host parse_fence_establish_
 *                      result checks. A second establish (one
 *                      root/session/shell/profile) is refused
 *                      from the recorded state, established=
 *                      false. Membrane: guest run unproven.
 *   82  SVC_LOGON_ARM  payload = version u32 LE (1) + nk-logon
 *                      key=value config (<=4096 total, exact 8
 *                      keys). Plaintext password/defaultpassword
 *                      key, unknown/duplicate/missing key, bad
 *                      number/force/target = STATUS_INVALID_
 *                      PARAMETER, empty reply, password value
 *                      never echoed, no state touched. Semantic
 *                      refusals (nk-overlay target, bad user/
 *                      domain, secret-ref not lsa:DefaultPassword,
 *                      count 0, session 0, existing/recorded
 *                      session) answer STATUS_OK established=
 *                      false, validate FAILED + refusal line.
 *                      Valid arm: validate ok, fragment FAILED
 *                      (no SOFTWARE hive merge/LSA secret/
 *                      autologon wired in guest answerer yet),
 *                      established=false, session recorded so
 *                      a second arm hits the single-session
 *                      guard. Response header/text shape as
 *                      service 81. Membrane: guest run unproven.
 *   83  SVC_LOGOFF     payload = version u32 LE (1) + nk-logon
 *                      logoff key=value request (<=4096 total,
 *                      exact keys session/user/force).
 *                      Relevance plain: UE-V + NK arms + Wine
 *                      Mono + fences, one root/session/shell/
 *                      profile; LOG OFF requests session
 *                      lifecycle over the seat, and wiring
 *                      svc83 into the same guest state svc82
 *                      armed completes arm -> logoff on the
 *                      guest side toward one real session on
 *                      Linux. Session+user bound to the
 *                      svc82-armed session (session 0, no/bad
 *                      user, no session armed, wrong session,
 *                      wrong user refuse whole, change
 *                      nothing, no session-0 fallback);
 *                      plaintext password key, unknown/
 *                      duplicate/missing key, bad number/
 *                      force/version/oversize =
 *                      STATUS_INVALID_PARAMETER, empty reply,
 *                      password value never echoed, no state
 *                      touched. Accepted: steps validate ->
 *                      logoff-session -> disarm-session ok,
 *                      recorded session disarmed (re-arm via
 *                      svc82 works; a second lifecycle call
 *                      refuses no-session-armed, so logoff/
 *                      shutdown are exclusive both orders),
 *                      armed ForceAutoLogon warns the logoff
 *                      immediately re-logons. Response
 *                      24-byte header (version, logged_off,
 *                      steps_ok, steps_total, established=0,
 *                      text_len) + nk-logon logoff render
 *                      text, same shape host parse_logoff_
 *                      result checks. Membrane exact:
 *                      established=false always, ends no NK
 *                      guest session, guest run unproven.
 *   84  SVC_SHUTDOWN   same shape as 83 with shutdown verb/
 *                      steps (validate -> shutdown-session ->
 *                      disarm-session), shut_down header
 *                      field, armed ForceAutoLogon warns
 *                      autologon values persist across
 *                      shutdown into the next boot. Membrane
 *                      exact: established=false always,
 *                      powers nothing off, ends no NK guest
 *                      session, guest run unproven.
 *   85  SVC_CLIPBOARD  payload = version u32 LE (1) +
 *                      seat-clipboard key=value request
 *                      (<=66560 frame cap, exact key set per
 *                      verb arm/advertise/clear/request/
 *                      supply; supply bytes hex in data-hex).
 *                      Relevance plain: UE-V + NK arms +
 *                      Wine Mono + fences, one root/session/
 *                      shell/profile; the guest clipboard
 *                      service must speak the same svc85
 *                      wire as the host seat so one
 *                      profile's clipboard crosses the
 *                      fence, membrane exact. Full guest
 *                      mirror of the seat-clipboard state
 *                      machine (unlike svc83/84's shared
 *                      handler): first arm binds the one
 *                      session+user (session 0, empty/bad
 *                      user, second owner refused whole, no
 *                      session-0 fallback), advertisement is
 *                      allow-listed formats only
 *                      (CF_TEXT/CF_DIB/CF_UNICODETEXT/
 *                      CF_HDROP/PNG/FileContents, delayed
 *                      render, generation increments),
 *                      request issues the one outstanding
 *                      single-use ticket, supply records the
 *                      owner's bytes (lengths only in
 *                      replies, payload never echoed),
 *                      clear increments generation.
 *                      Semantic refusals answer STATUS_OK
 *                      accepted=0 with the refusal record
 *                      and change nothing (empty supply
 *                      consumes its ticket, as host);
 *                      malformed/bad-version/oversize/
 *                      plaintext-password-field/bad-hex =
 *                      STATUS_INVALID_PARAMETER, empty
 *                      reply, un-echoed, no state change,
 *                      ticket not consumed. Response
 *                      24-byte header (version, accepted,
 *                      generation, formats_count,
 *                      established=0, text_len) + render
 *                      text, same shape host
 *                      parse_clipboard_result checks.
 *                      Membrane exact: established=false
 *                      always, no real Wayland/X11/Windows
 *                      clipboard read or written; the guest
 *                      agent clipboard listener membrane
 *                      (clip_listener.c) drives these verbs
 *                      from an injected change source, no
 *                      real clipboard source wired yet,
 *                      guest run unproven.
 *   86  SVC_SHELL     payload = version u32 LE (1) + one
 *                      shell-merge record verbatim (<=4096
 *                      total; optionally enveloped
 *                      env|host|epoch|lsn|<record> /
 *                      env|guest|... per-origin epoch/LSN
 *                      idempotency 2026-12-24: replay
 *                      duplicate-lsn, stale-epoch and
 *                      bad-envelope refuse whole, LSN
 *                      commits only on inner accept,
 *                      snapshot shell envelope lines;
 *                      seat_shell_apply auto-envelopes
 *                      guest origination; bare legacy
 *                      records still apply unprotected),
 *                      total, printable ASCII):
 *                      win|id|group|title|focused|surface
 *                      (trailing |max:0|1|flash:0|1 guest
 *                      truth, flash:1 top+unfocused only
 *                      bad-flashing, snapshot flash=1;
 *                      trailing |tooltip:<text|-> after
 *                      any win form, real full-title
 *                      task-button hover text top only,
 *                      tooltip:- explicit none, absent
 *                      old-record none, malformed/
 *                      misplaced/non-top bad-win-tooltip
 *                      whole, snapshot tooltip= last),
 *                      win-remove|id, tray-add|id|tip
 *                      (optional owner suffix
 *                      |hwnd:<n>|uid:<n>|cb:<n>|ver:<0|3|4>,
 *                      bad-tray-owner refused),
 *                      tray-update|id|tip (same suffix,
 *                      plus trailing |hidden:0|1,
 *                      |icon:<ref|-> win field-13 exact,
 *                      |px:<-|16:<2048 lower hex>> real
 *                      guest 16x16 BGRA tray pixels
 *                      (2026-12-24, bad-tray-px whole,
 *                      snapshot px= before tooltip=)
 *                      and |tooltip:<text|-> real szTip
 *                      hover text, bad-tray-icon /
 *                      bad-tray-tooltip whole, markers
 *                      refuse icon/px/tooltip),
 *                      tray-remove|id,
 *                      or seat verbs snapshot (read merged
 *                      guest truth back), click|id,
 *                      tray-click|id (guest-focus /
 *                      guest-tray route, stale refused).
 *                      Focus sync both sides: click|id
 *                      queues a pending focus intent and
 *                      tray-click|tray:start a start
 *                      intent (deduped, cap 16,
 *                      intent-queue-full refused whole;
 *                      snapshot focus-pending line exact;
 *                      focused flags stay guest-originated,
 *                      a queued intent never fakes focus;
 *                      win/tray-remove purge pending for
 *                      the gone id). Snapshot ends with a
 *                      `shell binding state=...` line: this
 *                      seat's own svc82-armed record
 *                      (unarmed / armed-record-incomplete
 *                      session=<n> / armed sid+session+
 *                      profile, established=false), so
 *                      presenters fetch armed truth from
 *                      the seat and an env copy cannot
 *                      drift; byte-exact with Rust
 *                      vmci-seat SnapshotBinding. Guest
 *                      agent drains
 *                      via seat_shell_drain_intent below,
 *                      applies, next poll originates the
 *                      real new focus. Seat ring owns the
 *                      shared truth both taskbars paint;
 *                      host click crosses back through it,
 *                      no KDE flash/marker fallback.
 *                      Relevance plain: one Olive taskbar
 *                      both sides use -- guest window/tray
 *                      truth (ManagedShell-shaped
 *                      GroupedWindows + NotificationArea,
 *                      pattern credit only, no donor code)
 *                      crosses the same seat channel as
 *                      fence/logon/clipboard so the host
 *                      merge consumes real guest records,
 *                      not recorded stand-ins; presenter
 *                      paint boxes carry no truth. Full
 *                      guest mirror of host svc86 state:
 *                      duplicate/stale/unknown/zero-surface
 *                      refused exact as shell-merge
 *                      Host::apply_guest, bounded id/group/
 *                      title and win/tray counts, semantic
 *                      refusals STATUS_OK accepted=0 with
 *                      refusal record, malformed (bad
 *                      version/size, non-printable) =
 *                      STATUS_INVALID_PARAMETER empty
 *                      reply un-echoed no state touched.
 *                      Response 24-byte header (version,
 *                      accepted, wins_count, tray_count,
 *                      established=0, text_len) + render
 *                      text byte-exact with host
 *                      parse_shell_result. Membrane exact:
 *                      the guest shell agent
 *                      (shell_agent.c, RT_SHELL_AGENT=1)
 *                      may originate records into this
 *                      state via seat_shell_apply, but
 *                      no guest session is established,
 *                      established=false always, guest
 *                      run unproven.
 *   87  SVC_FRAME_INPUT payload = version u32 LE (1), verb
 *                      u32 (1 frame / 2 input / 3 poll-input /
 *                      4 snapshot / 5 pull-pixels), session
 *                      u32, sid_len u32, sid bytes, verb body.
 *                      Relevance plain: seat ring owns shared
 *                      truth both sides paint into; guest
 *                      frames copy to the host presenter and
 *                      host input routes back to the focused
 *                      guest window, both bound to the one
 *                      svc82-armed session + svc86 identity/
 *                      profile markers + window/focus truth
 *                      (binding gate exact mirror Rust
 *                      shell_session_binding, sid/session on
 *                      every record, refused whole, no
 *                      session-0 fallback). Frame body: hwnd/
 *                      seq u64, x/y i32, w/h, format (1 BGRA8
 *                      2 RGBA8), stride=w*4, dirty_count,
 *                      payload_kind (1 inline, 2 IVSHMEM-
 *                      shaped descriptor buffer_id/offset/
 *                      len u64, pixel bytes still ride the
 *                      container payload -- no real IVSHMEM/
 *                      GPU), FNV-1a32 checksum, reserved 0,
 *                      dirty rects, pixel bytes w*h*4 exact
 *                      (<=61440). Torn/stale/duplicate-
 *                      conflict refused exact; duplicate seq
 *                      identical idempotent. Input body:
 *                      hwnd/seq u64 + svc74 kind/x/y/code/
 *                      flags + reserved 0, focused bound
 *                      window only, queued for poll-input
 *                      drain. Pull-pixels: hwnd/seq +
 *                      expected checksum + reserved 0, reply
 *                      header+render+deposited bytes exact,
 *                      drift/unknown refuse whole empty tail.
 *                      Cursor verb 11 (guest->host shape):
 *                      hwnd/seq u64, shape u32 (standard
 *                      IDC_* codes SEAT_CURSOR_* only),
 *                      flags/reserved/reserved 0; unknown
 *                      shape refuses unknown-cursor-shape
 *                      whole, known window only, seq rules
 *                      as input; snapshot renders cursor
 *                      lines for live windows (closed
 *                      purged), accepted mouse-leave input
 *                      clears that hwnd's cursor. Key
 *                      release-all input kind 6 (x/y/code/
 *                      flags 0, keyboard focus-loss reset):
 *                      pressed VKs tracked per hwnd from
 *                      accepted kind=4 down/up, snapshot
 *                      keys-down lines (sorted codes, e =
 *                      extended, closed purged); kind 6 and
 *                      a tracked kind=4 up queue to a known
 *                      unfocused window (focus already
 *                      left), kind 6 clears pressed truth,
 *                      guest agent SendInput KEYUP all,
 *                      never foregrounds. Button release-
 *                      all input kind 7 (x/y/code/flags 0,
 *                      pointer/focus-loss reset): pressed
 *                      buttons tracked per hwnd from
 *                      accepted kind=2 down/up, snapshot
 *                      buttons-down lines (sorted codes
 *                      0..4, closed purged); kind 7 and a
 *                      tracked kind=2 up queue to a known
 *                      unfocused window, kind 7 clears
 *                      pressed truth (kind=5 leave alone
 *                      does not), guest agent SendInput
 *                      button-up all, never foregrounds. Key
 *                      repeat flag 16 (kind 4 down only,
 *                      host wl_keyboard repeat_info timer):
 *                      seat queues only for a VK already in
 *                      pressed truth (else refusal repeat-
 *                      not-pressed), pressed set unchanged,
 *                      guest SendInputs another KEYDOWN so
 *                      Windows raises WM_KEYDOWN repeat +
 *                      WM_CHAR; repeat+up shape refuses. Char-
                      text input kind 8 (code = Unicode
                      scalar 0x20..0x10FFFF except 0x7F and
                      surrogates, x/y/flags 0): composed/
                      non-ASCII text no VK carries, focused
                      gate exact, no pressed truth; guest
                      SendInputs KEYEVENTF_UNICODE down/up
                      per UTF-16 unit (wVk 0, wScan unit)
                      so Windows raises VK_PACKET/WM_CHAR.
 *                      Focus-request input kind 9
 *                      (x/y/code/flags 0, host wl_keyboard
 *                      enter / alt-tab focus gain): queues
 *                      to a known unfocused window (exempt
 *                      from focused gate like release-all;
 *                      unknown refuses), seat focused truth
 *                      unchanged (guest-originated only,
 *                      intent never fakes focus), guest
 *                      restore+raise+SetForegroundWindow
 *                      verified exact, next svc86 poll
 *                      originates real focus flip. Close-
 *                      request input kind 10 (x/y/code/
 *                      flags 0, host X button): queues
 *                      to a known unfocused window
 *                      (exempt like kind 9; unknown
 *                      refuses), seat window truth
 *                      unchanged, guest posts WM_CLOSE
 *                      (ask never force, app may
 *                      prompt/refuse), next svc86 poll
 *                      originates win-remove if gone.
 *                      Resize-request input kind 11
 *                      (x=width y=height 1..8192,
 *                      code/flags 0, host configure):
 *                      queues to a known unfocused
 *                      window (exempt like kind 9;
 *                      unknown refuses), seat geometry
 *                      truth unchanged, guest
 *                      SetWindowPos no-move/no-zorder/
 *                      no-activate (app may clamp),
 *                      frame/svc86 originates real
 *                      geometry; undrained tail resize
 *                      coalesces like hover move.
 *                      Response 24-byte header (version,
 *                      accepted, verb, established=0, count,
 *                      text_len) + render byte-exact Rust
 *                      answer_frame_input_with_state.
 *                      Malformed = STATUS_INVALID_PARAMETER
 *                      empty, no state touched (gen counts
 *                      structurally-valid records only, as
 *                      Rust). Membrane: container pattern
 *                      payload only, no real Windows window,
 *                      no Wayland/KWin surface, established=
 *                      false always, guest run unproven.
 *   79  SVC_DXG_FENCE payload 32B ver,op signal/wait-check,
 *                      fence_id,value u64,flags/res 0. Resp
 *                      40B completed monotonic, event_id=
 *                      fence_id, flags VALIDATED|NTSYNC_SHAPE
 *                      (+SIGNALED when completed>=value).
 *                      Shape only, no real /dev/ntsync yet.
 *   20  SVC_FILE_LIST  payload = directory path bytes, no NUL,
 *                      drive-absolute. Response lines
 *                      "name<TAB>size<TAB>is_dir\n" (FindFirstFile).
 *                      Oversize directory fails closed
 *                      STATUS_BUFFER_TOO_SMALL, no partial list.
 *   21  SVC_FILE_STAT  payload = path. Response 24 bytes:
 *                      size u64, mtime FILETIME u64, attrs u32,
 *                      is_dir u32 (GetFileAttributesEx).
 *   22  SVC_FILE_READ  payload = offset u64 LE, length u32 LE
 *                      (1..60000 chunk), path_len u32 LE, path.
 *                      Response = raw chunk (short at EOF, never
 *                      zero-padded). Host loops offset += got.
 *   23  SVC_FILE_WRITE payload = offset u64 LE, flags u32 LE
 *                      (bit0 create/truncate, else must exist),
 *                      path_len u32 LE, path, data chunk
 *                      (<=60000). Response = written u32 LE.
 *   File paths: max 1024, drive-absolute, no NUL/control
 *   chars, no ".." component: traversal fails closed in the
 *   core before the NTFS layer. Guest NT kernel is the
 *   filesystem manager (real NTFS ACLs/locks/case semantics);
 *   host asks over the seat. Two-table symbiosis design
 *   (windows-boot table / linux-boot table, canonical_id
 *   join) is documented in file_win.h.
 *   anything else      STATUS_NOT_IMPLEMENTED, fail closed.
 *
 * The registry lookup, window lister and process spawner are injected so the same
 * core runs in the Windows guest (real RegQueryValueEx /
 * EnumWindows / CreateProcessA) and in the Linux test harness (fakes). No socket
 * code here.
 */
#ifndef SEAT_CORE_H
#define SEAT_CORE_H

#include <stddef.h>
#include <stdint.h>

#define SEAT_MAX_FRAME 66560u
#define SEAT_PORT 27351u

#define SVC_REG_QUERY 1u
#define SVC_REG_SET 2u
#define SEAT_REG_SZ 1u
#define SEAT_REG_EXPAND_SZ 2u
#define SEAT_REG_BINARY 3u
#define SEAT_REG_DWORD 4u
#define SEAT_REG_MULTI_SZ 7u
#define SEAT_REG_QWORD 11u
#define SVC_EVENT_SIGNAL 3u
#define SVC_EVENT_WAIT_CHECK 4u
#define SEAT_MAX_EVENT_NAME 512u
#define SVC_CREATE_PROCESS 5u
#define SVC_FILE_LIST 20u
#define SVC_FILE_STAT 21u
#define SVC_FILE_READ 22u
#define SVC_FILE_WRITE 23u
#define SEAT_MAX_FILE_PATH 1024u
#define SEAT_FILE_CHUNK 60000u
#define SEAT_FILE_FLAG_CREATE 1u
#define SEAT_FILE_LIST 1u
#define SEAT_FILE_STAT 2u
#define SEAT_FILE_READ 3u
#define SEAT_FILE_WRITE 4u
#define SEAT_MAX_CMDLINE 32767u
#define SVC_GPU_QUERY_ADAPTER 30u
#define SEAT_GPU_VERSION 1u
#define SEAT_ADAPTER_SIZE 168u /* 10*u32 + name[64] + driver[64] */
#define SEAT_GPU_FLAG_HOST_PCI_IDENTITY 8u
#define SVC_GPU_ADAPTER_CAPS 76u
#define SEAT_GPU_CAPS_VERSION 1u
#define SEAT_GPU_CAPS_REQ_SIZE 8u
#define SEAT_GPU_CAPS_RESP_SIZE 200u
#define SEAT_GPU_CAP_D3D_FEATURE_LEVEL 1u
#define SEAT_GPU_CAP_VULKAN_API 2u
#define SEAT_GPU_CAP_SHADER_MODEL 4u
#define SEAT_GPU_CAP_RAY_TRACING 8u
#define SEAT_GPU_CAPS_ALL 15u
#define SEAT_GPU_FLAG_HOST_ANSWERED 16u
#define SVC_GPU_SUBMIT 77u
#define SEAT_GPU_SUBMIT_VERSION 1u
#define SEAT_GPU_SUBMIT_HDR_SIZE 24u
#define SEAT_GPU_SUBMIT_RESP_SIZE 36u
#define SEAT_GPU_SUBMIT_MAX_PACKETS 256u
#define SEAT_GPU_SUBMIT_MAX_PACKET_PAYLOAD 4096u
#define SEAT_GPU_OP_NOP 1u
#define SEAT_GPU_OP_CLEAR 2u
#define SEAT_GPU_OP_DRAW 3u
#define SEAT_GPU_OP_DISPATCH 4u
#define SEAT_GPU_OP_BARRIER 5u
#define SEAT_GPU_SUBMIT_VALIDATED 1u
#define SEAT_GPU_SUBMIT_EXECUTED 2u
#define SEAT_GPU_SUBMIT_EXECUTOR_UNAVAILABLE 4u
#define SEAT_GPU_SUBMIT_DUMMY_EXECUTED 8u
#define SVC_GPU_PRESENT 78u
#define SEAT_GPU_PRESENT_VERSION 1u
#define SEAT_GPU_PRESENT_REQ_SIZE 32u
#define SEAT_GPU_PRESENT_RESP_SIZE 40u
#define SEAT_GPU_PRESENT_FORMAT_BGRA8 1u
#define SEAT_GPU_PRESENT_MAX_DIM 8192u
#define SEAT_GPU_PRESENT_MAX_PIXELS 33177600u /* 7680*4320 */
#define SEAT_GPU_PRESENT_VALIDATED 1u
#define SEAT_GPU_PRESENT_PRESENTED 2u
#define SEAT_GPU_PRESENT_DUMMY_PRESENTED 4u
#define SEAT_GPU_PRESENT_PRESENTER_UNAVAILABLE 8u
#define SVC_REG_ENUM 80u
#define SEAT_REG_ENUM_VERSION 1u
#define SEAT_REG_ENUM_HDR_SIZE 24u
#define SEAT_REG_ENUM_SUBKEYS 1u
#define SEAT_REG_ENUM_VALUES 2u
#define SEAT_REG_ENUM_MAX_COUNT 256u
#define SEAT_REG_ENUM_MAX_NAME 1024u
#define SEAT_REG_ENUM_HAS_MORE 1u
#define SEAT_REG_ENUM_VALIDATED 2u
#define SEAT_REG_ENUM_FLAGS_KNOWN 3u
#define SVC_DXG_FENCE 79u
#define SEAT_DXG_FENCE_VERSION 1u
#define SEAT_DXG_FENCE_REQ_SIZE 32u
#define SEAT_DXG_FENCE_RESP_SIZE 40u
#define SEAT_DXG_FENCE_SIGNAL 1u
#define SEAT_DXG_FENCE_WAIT_CHECK 2u
#define SEAT_DXG_FENCE_VALIDATED 1u
#define SEAT_DXG_FENCE_SIGNALED 2u
#define SEAT_DXG_FENCE_NTSYNC_SHAPE 4u
#define SVC_FENCE_ESTABLISH 81u
#define SEAT_FENCE_ESTABLISH_VERSION 1u
#define SEAT_FENCE_ESTABLISH_MAX 16384u
#define SEAT_FENCE_ESTABLISH_HDR_SIZE 24u
#define SEAT_FENCE_ESTABLISH_STEPS 5u
#define SVC_LOGON_ARM 82u
#define SEAT_LOGON_ARM_VERSION 1u
#define SEAT_LOGON_ARM_MAX 4096u
#define SEAT_LOGON_ARM_HDR_SIZE 24u
#define SEAT_LOGON_ARM_STEPS 6u
#define SVC_LOGOFF 83u
#define SEAT_LOGOFF_VERSION 1u
#define SEAT_LOGOFF_MAX 4096u
#define SEAT_LOGOFF_HDR_SIZE 24u
#define SEAT_LOGOFF_STEPS 3u
#define SVC_SHUTDOWN 84u
#define SEAT_SHUTDOWN_VERSION 1u
#define SEAT_SHUTDOWN_MAX 4096u
#define SEAT_SHUTDOWN_HDR_SIZE 24u
#define SEAT_SHUTDOWN_STEPS 3u
#define SVC_CLIPBOARD 85u
#define SEAT_CLIPBOARD_VERSION 1u
/* Bounded by the seat frame cap, as host CLIPBOARD_MAX: a
 * supply payload hex-encoded past one frame refuses whole. */
#define SEAT_CLIPBOARD_MAX SEAT_MAX_FRAME
#define SEAT_CLIPBOARD_HDR_SIZE 24u
#define SEAT_CLIPBOARD_MAX_FORMATS 8u
#define SEAT_CLIPBOARD_MAX_RENDER 1048576u /* 1 MiB, host cap */
#define SVC_SHELL 86u
#define SEAT_SHELL_VERSION 1u
#define SEAT_SHELL_MAX 4096u
#define SEAT_SHELL_HDR_SIZE 24u
#define SEAT_SHELL_MAX_WINS 128u
#define SEAT_SHELL_MAX_TRAY 64u
#define SEAT_SHELL_MAX_ID 64u
#define SEAT_SHELL_MAX_GROUP 32u
#define SEAT_SHELL_MAX_TITLE 128u
#define SEAT_SHELL_MAX_PENDING 16u
#define SEAT_SHELL_MAX_PINS 64u
#define SEAT_SHELL_MAX_TOASTS 8u
#define SEAT_SHELL_MAX_JUMPS 64u
#define SEAT_SHELL_MAX_APPS 512u
#define SEAT_SHELL_MAX_ASSOCS 512u
/* Tray px payload value "16:<2048 hex>" length. */
#define SEAT_SHELL_TRAY_PX_LEN 2051u
#define SVC_FRAME_INPUT 87u
#define SEAT_FRAME_INPUT_VERSION 1u
#define SEAT_FRAME_INPUT_HDR_SIZE 24u
#define SEAT_FRAME_VERB_FRAME 1u
#define SEAT_FRAME_VERB_INPUT 2u
#define SEAT_FRAME_VERB_POLL_INPUT 3u
#define SEAT_FRAME_VERB_SNAPSHOT 4u
#define SEAT_FRAME_VERB_PULL_PIXELS 5u
#define SEAT_FRAME_VERB_FRAME_BEGIN 6u
#define SEAT_FRAME_VERB_FRAME_CHUNK 7u
#define SEAT_FRAME_VERB_FRAME_FINISH 8u
#define SEAT_FRAME_VERB_FRAME_ABORT 9u
#define SEAT_FRAME_VERB_PULL_CHUNK 10u
#define SEAT_FRAME_VERB_CURSOR 11u
/* Cursor shape codes: standard IDC_* only (0 hidden,
 * 1 default/IDC_ARROW, 2 text/IDC_IBEAM, 3 wait,
 * 4 crosshair, 5 vertical-text/IDC_UPARROW,
 * 6 nwse-resize, 7 nesw-resize, 8 ew-resize,
 * 9 ns-resize, 10 all-scroll/IDC_SIZEALL,
 * 11 not-allowed/IDC_NO, 12 pointer/IDC_HAND,
 * 13 progress/IDC_APPSTARTING, 14 help/IDC_HELP).
 * Unknown/custom refuses whole, never guessed. */
#define SEAT_CURSOR_HIDDEN 0u
#define SEAT_CURSOR_DEFAULT 1u
#define SEAT_CURSOR_TEXT 2u
#define SEAT_CURSOR_WAIT 3u
#define SEAT_CURSOR_CROSSHAIR 4u
#define SEAT_CURSOR_VERTICAL_TEXT 5u
#define SEAT_CURSOR_NWSE_RESIZE 6u
#define SEAT_CURSOR_NESW_RESIZE 7u
#define SEAT_CURSOR_EW_RESIZE 8u
#define SEAT_CURSOR_NS_RESIZE 9u
#define SEAT_CURSOR_ALL_SCROLL 10u
#define SEAT_CURSOR_NOT_ALLOWED 11u
#define SEAT_CURSOR_POINTER 12u
#define SEAT_CURSOR_PROGRESS 13u
#define SEAT_CURSOR_HELP 14u
#define SEAT_FRAME_NATIVE_MAX_DIM 8192u
#define SEAT_FRAME_NATIVE_MAX_PIXEL_BYTES 33177600u
#define SEAT_FRAME_CHUNK_MAX 61440u
#define SEAT_FRAME_FORMAT_BGRA8 1u
#define SEAT_FRAME_FORMAT_RGBA8 2u
#define SEAT_FRAME_PAYLOAD_INLINE 1u
#define SEAT_FRAME_PAYLOAD_IVSHMEM_SHAPED 2u
#define SEAT_FRAME_MAX_DIM 1024u
#define SEAT_FRAME_MAX_PIXEL_BYTES 61440u
#define SEAT_FRAME_MAX_DIRTY 16u
#define SEAT_FRAME_MAX_SURFACES 128u
#define SEAT_FRAME_MAX_QUEUED_INPUT 64u
#define SVC_SEAT_PING 70u
#define SVC_WINDOW_LIST 71u
#define SVC_SURFACE_LIST 72u
#define SVC_DOORBELL 73u
#define SEAT_DOORBELL_VERSION 1u
#define SEAT_DOORBELL_SIZE 20u
#define SEAT_DOORBELL_CHANGED 1u
#define SEAT_DOORBELL_EVENT_SIGNALED 2u
#define SEAT_DOORBELL_BASELINE 4u
#define SEAT_DOORBELL_EVENT_NONE 0u
#define SEAT_DOORBELL_EVENT_NOT_YET 1u
#define SEAT_DOORBELL_EVENT_SIGNALED_STATE 2u
#define SVC_INPUT 74u
#define SEAT_INPUT_VERSION 1u
#define SEAT_INPUT_SIZE 32u
#define SEAT_INPUT_MOUSE_MOVE 1u
#define SEAT_INPUT_MOUSE_BUTTON 2u
#define SEAT_INPUT_MOUSE_WHEEL 3u
#define SEAT_INPUT_KEY 4u
#define SEAT_INPUT_MOUSE_LEAVE 5u /* WM_MOUSELEAVE; code/flags 0, x/y last inside */
#define SEAT_INPUT_KEY_RELEASE_ALL 6u /* kbd focus loss; x/y/code/flags 0 */
#define SEAT_INPUT_BUTTON_RELEASE_ALL 7u /* ptr focus loss; x/y/code/flags 0 */
#define SEAT_INPUT_CHAR_TEXT 8u /* code=Unicode scalar, x/y/flags 0 */
#define SEAT_INPUT_FOCUS_REQUEST 9u /* host focus gain; x/y/code/flags 0, hwnd required */
#define SEAT_INPUT_CLOSE_REQUEST 10u /* host X button; x/y/code/flags 0, hwnd required */
#define SEAT_INPUT_RESIZE_REQUEST 11u /* host configure; x=w y=h 1..8192, code/flags 0, hwnd required */
#define SEAT_INPUT_MAXIMIZE_REQUEST 12u /* host configure maximized; x/y/code/flags 0, hwnd required */
#define SEAT_INPUT_UNMAXIMIZE_REQUEST 13u /* host configure unmaximized; x/y/code/flags 0, hwnd required */
#define SEAT_INPUT_FULLSCREEN_REQUEST 14u /* host configure fullscreen; x/y/code/flags 0, hwnd required */
#define SEAT_INPUT_UNFULLSCREEN_REQUEST 15u /* host configure unfullscreen; x/y/code/flags 0, hwnd required */
#define SEAT_INPUT_FLAG_DOWN 1u
#define SEAT_INPUT_FLAG_UP 2u
#define SEAT_INPUT_FLAG_EXTENDED 4u
#define SEAT_INPUT_FLAG_HORIZONTAL 8u /* wheel only */
#define SEAT_INPUT_FLAG_REPEAT 16u /* kind 4 down only: host-synthesized key repeat of a pressed VK */
/* Button code: 0 L 1 R 2 M 3 XBUTTON1 4 XBUTTON2. */
#define SVC_WINDOW_STATE 75u
#define SEAT_STATE_VERSION 1u
#define SEAT_STATE_REQ_SIZE 36u
#define SEAT_STATE_RESP_SIZE 32u
#define SEAT_STATE_QUERY 1u
#define SEAT_STATE_MOVE_RESIZE 2u
#define SEAT_STATE_MINIMIZE 3u
#define SEAT_STATE_MAXIMIZE 4u
#define SEAT_STATE_RESTORE 5u
#define SEAT_STATE_CLOSE 6u
#define SEAT_STATE_FLAG_VISIBLE 1u
#define SEAT_STATE_FLAG_MINIMIZED 2u
#define SEAT_STATE_FLAG_MAXIMIZED 4u
#define SEAT_STATE_FLAG_FOREGROUND 8u
#define SEAT_STATE_FLAG_CLOSING 16u
#define SEAT_STATE_FLAGS_KNOWN 31u

#define STATUS_OK ((int32_t)0)
#define STATUS_WAIT_TIMEOUT ((int32_t)258)
#define STATUS_NOT_IMPLEMENTED ((int32_t)0xC0000002u)
#define STATUS_INVALID_PARAMETER ((int32_t)0xC000000Du)
#define STATUS_BUFFER_TOO_SMALL ((int32_t)0xC0000023u)
#define STATUS_OBJECT_NAME_NOT_FOUND ((int32_t)0xC0000034u)
#define STATUS_NO_MORE_ENTRIES ((int32_t)0x8000001Au)

enum seat_hive {
    SEAT_HIVE_HKLM = 0,
    SEAT_HIVE_HKCU = 1,
    SEAT_HIVE_HKCR = 2,
    SEAT_HIVE_HKU = 3
};

/* Registry lookup: fill out[0..*out_len) with value bytes.
 * Return STATUS_OK, STATUS_OBJECT_NAME_NOT_FOUND on miss,
 * STATUS_BUFFER_TOO_SMALL if value exceeds out_cap (set *out_len
 * to needed size), or another NTSTATUS. */
typedef int32_t (*seat_reg_lookup_fn)(void *ctx, enum seat_hive hive,
                                      const char *subkey,
                                      const char *value_name,
                                      uint8_t *out, size_t out_cap,
                                      size_t *out_len);

/* Registry setter: create/open subkey under hive, set value.
 * data is raw value bytes (string NUL already ensured by core).
 * Return STATUS_OK or another NTSTATUS. */
typedef int32_t (*seat_reg_set_fn)(void *ctx, enum seat_hive hive,
                                   const char *subkey,
                                   const char *value_name,
                                   uint32_t type,
                                   const uint8_t *data, size_t data_len);

/* Registry enumeration, one entry at index under hive\subkey
 * (subkey "" = hive root). kind is SEAT_REG_ENUM_SUBKEYS
 * (name only; type/data_len set 0) or SEAT_REG_ENUM_VALUES
 * (name, verbatim type, raw data). name/data buffers are
 * core-sized; set name_len/data_len to the entry sizes.
 * Return STATUS_OK, STATUS_NO_MORE_ENTRIES past the end,
 * STATUS_OBJECT_NAME_NOT_FOUND for an unknown key,
 * STATUS_BUFFER_TOO_SMALL if the entry exceeds the buffers,
 * or another NTSTATUS. Request fully validated by core. */
typedef int32_t (*seat_reg_enum_fn)(void *ctx, enum seat_hive hive,
                                    const char *subkey,
                                    uint32_t kind, uint32_t index,
                                    char *name, size_t name_cap,
                                    size_t *name_len,
                                    uint32_t *type,
                                    uint8_t *data, size_t data_cap,
                                    size_t *data_len);

/* Window lister: fill out[0..*out_len) with
 * "hwnd<TAB>pid<TAB>title\n" lines (no NUL terminator).
 * Return STATUS_OK (empty list = *out_len 0),
 * STATUS_BUFFER_TOO_SMALL if the full list exceeds out_cap
 * (fail closed, no partial list), or another NTSTATUS. */
typedef int32_t (*seat_window_list_fn)(void *ctx,
                                       uint8_t *out, size_t out_cap,
                                       size_t *out_len);

/* Surface lister: same contract as window lister, lines carry
 * geometry + format + shm_id (see SVC_SURFACE_LIST above). */
typedef seat_window_list_fn seat_surface_list_fn;

/* Named event: signal != 0 sets the named manual-reset event,
 * signal == 0 is a non-blocking wait-check. Return STATUS_OK
 * (signaled / set done), STATUS_WAIT_TIMEOUT (wait-check, not
 * yet), or another NTSTATUS. Name is NUL-terminated, validated
 * by the core before this is called. */
typedef int32_t (*seat_event_fn)(void *ctx, int signal,
                                 const char *name);

/* One validated input event (service 74). */
struct seat_input_event {
    uint64_t hwnd;
    uint32_t kind;
    int32_t x, y;
    uint32_t code;
    uint32_t flags;
};

/* Input injector: SendInput in the guest. On success set
 * *injected to the count actually injected (>0) and return
 * STATUS_OK; on failure return an NTSTATUS. Event is fully
 * validated by the core before this is called. */
typedef int32_t (*seat_input_fn)(void *ctx,
                                 const struct seat_input_event *ev,
                                 uint32_t *injected);

/* One validated window-state request (service 75). */
struct seat_state_req {
    uint64_t hwnd;
    uint32_t op;
    int32_t x, y, w, h;
};
/* Real window state snapshot (service 75 response). */
struct seat_window_state {
    uint64_t hwnd;
    uint32_t flags;
    int32_t x, y, w, h;
    uint32_t pid;
};
/* Window-state layer: guest ShowWindow/SetWindowPos/WM_CLOSE,
 * then re-read real state into *state (close: pre-close
 * snapshot with CLOSING flag, WM_CLOSE is async and the app
 * may refuse). Request fully validated by the core first.
 * Return STATUS_OK or another NTSTATUS (dead hwnd =
 * STATUS_INVALID_HANDLE from the guest layer). */
typedef int32_t (*seat_state_fn)(void *ctx,
                                 const struct seat_state_req *req,
                                 struct seat_window_state *state);

/* Process spawner: cmdline is a NUL-terminated copy the spawner
 * may modify (CreateProcessA does). On success fill out with the
 * new pid as decimal text (no NUL), set *out_len, return
 * STATUS_OK. On failure return an NTSTATUS and spawn nothing
 * half-reported: *out_len stays 0. */
typedef int32_t (*seat_spawn_fn)(void *ctx, char *cmdline,
                                 uint8_t *out, size_t out_cap,
                                 size_t *out_len);

/* One validated file op (services 20-23). path is
 * NUL-terminated drive-absolute, core-validated. data/data_len
 * only for WRITE; offset/length only for READ/WRITE. */
struct seat_file_op {
    uint32_t kind;
    char path[SEAT_MAX_FILE_PATH + 1];
    uint64_t offset;
    uint32_t length;
    uint32_t flags;
    const uint8_t *data;
    size_t data_len;
};
typedef int32_t (*seat_file_fn)(void *ctx,
                                const struct seat_file_op *op,
                                uint8_t *out, size_t out_cap,
                                size_t *out_len);

/* Clipboard state query (service 85, in-process agent API,
 * not a seat service): read-only snapshot of the svc85 state
 * machine for the guest clipboard listener
 * (clip_listener.h). Payload bytes are never copied out,
 * only rendered format/generation/byte-count records;
 * established is always 0 (membrane records only, no real
 * clipboard touched). The pending ticket is visible only
 * inside the guest agent process so the listener can answer
 * a host delayed-render request with the svc85 supply verb;
 * on the wire the ticket stays single-use exactly as svc85
 * defines. Returns 0, or -1 on a NULL snapshot. */
struct seat_clipboard_snapshot {
    int armed;
    uint32_t session;
    uint64_t generation;
    size_t format_count;
    int pending;
    uint64_t pending_ticket;
    uint64_t pending_generation;
    char pending_format[24]; /* token, "" when not pending */
    /* Active virtual-file FileContents stream, if any:
     * the listener answers it chunk by chunk from the
     * guest source (paste-time fetch, per index). */
    int stream_active;
    uint64_t stream_ticket;
    uint64_t stream_generation;
    uint32_t stream_index;
    uint64_t stream_total;
    uint64_t stream_received;
    uint64_t stream_next_seq;
    /* Host->guest virtual-file writer: descriptor
     * origin + active host stream pull queue state. */
    int descriptor_host_origin;
    int host_stream_active;
    uint64_t host_stream_ticket;
    uint64_t host_stream_generation;
    uint32_t host_stream_index;
    uint64_t host_stream_total;
    uint64_t host_stream_received;
    uint64_t host_stream_drained;
    size_t host_stream_queued;
    int host_stream_finished;
    size_t rendered_count;
    struct {
        char format[24]; /* token */
        uint64_t generation;
        size_t bytes;
    } rendered[7];
    int established; /* always 0, never faked */
};
int seat_clipboard_query(struct seat_clipboard_snapshot *out);

/* In-process svc86 origination for the guest shell agent
 * (shell_agent.c, opt-in RT_SHELL_AGENT=1 in main_win.c):
 * applies one shell-merge record verbatim to the same
 * svc86 state host snapshot/click read over the wire.
 * Returns 1 accepted, 0 refused by svc86 state, -1
 * malformed. established=false always, membrane exact;
 * guest run only on Mikal exact yes. */
int seat_shell_apply(const char *record);

/* Drain one pending host->guest shell intent queued by
 * svc86 click|id (kind 1 focus, id = window id;
 * kind 4 restore first when the click target chain
 * is minimized; kind 5 minimize when the click is
 * the focused top window's task-button toggle,
 * 2026-12-24), dismiss|id (kind 3 dismiss, popup
 * id), task-minimize|id (kind 5 minimize) /
 * task-restore|id (kind 13 restore, min or max
 * truth else not-restorable) /
 * task-maximize|id (kind 12 maximize) /
 * task-close|id (kind 6 close),
 * tray-click|tray:start (kind 2 start, id =
 * "tray:start"), task-order|top-id[|top-id...]
 * (kind 17 task-order, id = joined drag order,
 * latest-wins, mirror Rust vmci-seat), or
 * tray-click|<icon id> (kind 7
 * tray; identity/profile markers refuse marker-tray),
 * FIFO. Returns kind >0 with id copied
 * NUL-terminated into id_out, 0 when none pending, -1
 * bad args (NULL/short cap; queue untouched). In-process
 * only, never on the wire: the host cannot drain its own
 * intent back. established=false always, membrane. */
int seat_shell_drain_intent(char *id_out, size_t cap);
/* Kind 7 owner snapshot (0s when icon originated
 * without owner suffix; apply then fails closed). */
int seat_shell_drain_intent_ex(char *id_out, size_t cap,
                               uint64_t *owner_hwnd,
                               uint32_t *uid,
                               uint32_t *callback,
                               uint32_t *version);

/* Drain one queued svc87 host->guest input record FIFO
 * for the in-process guest agent to apply (SendInput,
 * same kind/flags shape as svc74 seat_input_event).
 * Returns 1 with ev + seq filled exact, 0 when none
 * queued, -1 bad args (NULL ev/seq; queue untouched).
 * Shares the one queue with wire verb 3 poll-input:
 * whichever drains first takes the record, never both,
 * never replayed. In-process only; established=false
 * always, membrane, guest run only on Mikal exact yes. */
int seat_frame_drain_input(struct seat_input_event *ev,
                           uint64_t *seq);

/* Deposit one guest-originated frame in-process
 * (2026-12-25 weave): relevance plain -- seat ring
 * owns shared truth both sides paint into; svc87
 * frame deposit/pull + drained-input apply existed
 * but nothing in the guest ever originated a frame,
 * so the host presenter only painted deposits a
 * stub/test client made. The guest shell agent
 * captures real windows (shell_agent frame poll +
 * PrintWindow in shell_agent_win.c) and deposits
 * through here, which builds the exact svc87 verb 1
 * payload (inline BGRA8, full-frame dirty rect,
 * FNV-1a32 checksum) and runs the same
 * handle_frame_input binding/validation as the
 * wire: svc82-armed session + svc86 identity/
 * profile markers + known window, torn/stale/
 * duplicate rules unchanged, no side door.
 * pixel_len must be w*h*4 exact; past the inline
 * cap (or dim cap) it deposits native-size through
 * verbs 6-8 chunked in-process (2026-12-25 weave;
 * no real IVSHMEM surface in tree, existing wire
 * chunks instead), same gate. Returns 1 accepted (incl.
 * duplicate-identical idempotent), 0 refused whole
 * by svc87 state, -1 malformed args (nothing
 * touched). In-process only; established=false
 * always, membrane, guest run only Mikal exact yes. */
int seat_frame_deposit(uint32_t session, const char *sid,
                       uint64_t hwnd, uint64_t seq,
                       int32_t x, int32_t y,
                       uint32_t w, uint32_t h,
                       const uint8_t *pixels,
                       size_t pixel_len);

/* Deposit one guest-originated cursor shape in-process
 * (2026-12-25 weave): builds the exact svc87 verb 11
 * payload and runs the same handle_frame_input gate as
 * the wire. Returns 1 accepted (incl. duplicate
 * idempotent), 0 refused whole, -1 malformed args.
 * established=false always, membrane. */
int seat_cursor_deposit(uint32_t session, const char *sid,
                        uint64_t hwnd, uint64_t seq,
                        uint32_t shape);

/* In-process rendered-payload read for the host->guest
 * clipboard write (clip_listener.c): copies the recorded
 * supply bytes for one format at the current generation
 * into out, only when the armed session matches and the
 * generation is current. This never crosses the seat
 * wire (svc85 replies carry lengths only); it exists so
 * the guest agent can write a host-origin supply into
 * the real Windows clipboard through clip_source_write.
 * Returns 0 with *out_len set, -1 refused whole (not
 * armed, wrong session, stale generation, format not
 * rendered, unknown token, short cap; out wiped). */
/* Host-stream pull accessor: 0 ok, 1 would-block,
 * -1 refused/aborted. See seat_core.c. */
int seat_clipboard_host_stream_pull(
    uint32_t session, uint64_t generation,
    uint32_t index, uint64_t offset,
    uint8_t *out, size_t cap, size_t *out_len, int *eof);
int seat_clipboard_rendered_payload(uint32_t session,
                                    const char *format_token,
                                    uint64_t generation,
                                    uint8_t *out, size_t cap,
                                    size_t *out_len);

/* Stream callbacks. read_fn returns bytes read (0 = EOF, -1 = error).
 * write_fn returns 0 on success, -1 on error. */
typedef int (*seat_read_fn)(void *ctx, uint8_t *buf, size_t len);
typedef int (*seat_write_fn)(void *ctx, const uint8_t *buf, size_t len);

/* Dispatch one request. Writes response data (without status) to
 * out, sets *out_len, returns status. */
int32_t seat_dispatch(uint32_t service, const uint8_t *payload,
                      size_t payload_len,
                      seat_reg_lookup_fn reg_lookup, void *reg_ctx,
                      seat_reg_set_fn reg_set, void *reg_set_ctx,
                      seat_window_list_fn window_list, void *win_ctx,
                      seat_surface_list_fn surface_list, void *surf_ctx,
                      seat_event_fn event, void *event_ctx,
                      seat_spawn_fn spawn, void *spawn_ctx,
                      seat_input_fn input, void *input_ctx, seat_file_fn file, void *file_ctx,
                      seat_state_fn state, void *state_ctx,
                      seat_reg_enum_fn reg_enum, void *reg_enum_ctx,
                      uint8_t *out, size_t out_cap, size_t *out_len);

/* Serve frames until clean EOF between frames.
 * Returns 0 on clean EOF, -1 on oversize/truncated/IO error
 * (fail closed: no response is sent for a bad frame). */
int seat_serve(seat_read_fn read_fn, seat_write_fn write_fn, void *io_ctx,
               seat_reg_lookup_fn reg_lookup, void *reg_ctx,
               seat_reg_set_fn reg_set, void *reg_set_ctx,
               seat_window_list_fn window_list, void *win_ctx,
               seat_surface_list_fn surface_list, void *surf_ctx,
               seat_event_fn event, void *event_ctx,
               seat_spawn_fn spawn, void *spawn_ctx,
               seat_input_fn input, void *input_ctx,
               seat_file_fn file, void *file_ctx,
               seat_state_fn state, void *state_ctx,
               seat_reg_enum_fn reg_enum, void *reg_enum_ctx);

#endif
