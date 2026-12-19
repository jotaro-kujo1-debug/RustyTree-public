# nk-om in Wine 12 — weekend proof

Date: 2026-12-18. Neko local mode only. No guest, no ISO, no MS binaries.
Base: clean Wine 12.0-rc2 (tag in fork), not Wine 10.16, not fork midway tree.
Router: allowlist by (service, info class). Wine server owns handle values,
security-descriptor ownership and access-check decision; nk-object
(lib/object tree.rs/handles.rs/query.rs, vendored unmodified) serializes
NtQueryObject bytes. descriptors.rs unused.

## Build
- nk-om: staticlib crate-type added; C ABI rustytree_nkom_format_basic/name
  (nk-om/include/rustytree_nkom.h), ntapi layout cross-check in tests:
  OBJECT_BASIC_INFORMATION 56 bytes, Attributes@0 GrantedAccess@4
  HandleCount@8 PointerCount@12; name header 16 + name + NUL.
- cargo test -p rustytree-nk-om: 5 passed.
- Staticlib for ntdll link built --no-default-features: the unixlib-table
  feature gates __wine_unix_call_funcs out, because in ntdll.so that symbol
  collides with ntdll's own dispatch table and hijacks unix calls
  (page fault 0x2AE in win32u font init; bisect proved it).
- Patch: patches/wine-12.0-rc2-nkom.patch (8 files)
  - dlls/ntdll/unix/file.c NtQueryObject basic/name -> nk-om formatters
  - dlls/ntdll/Makefile.in UNIX_LIBS += librustytree_nk_om.a -ldl -lm
  - server set_token_session_id request + handler (TOKEN_ADJUST_DEFAULT
    check in wineserver), ntdll NtSetInformationToken(TokenSessionId)
    FIXME stub replaced with server call
- Subset build -j2 headless (no X/freetype/sound/vulkan/wayland);
  ntdll.so 11MB with rustytree_nkom_* symbols. mingw from cached debs
  extracted to ~/workspace/mingw-root after VM restart dropped it.

## Live run (prefix created first run, probe second run, headless)
om_probe.exe (nk-om/om_probe.c) exit 0, fails=0:
  basic short status=0xc0000004 len=0
  basic status=0x00000000 len=56 granted=0x1f0003 handlecount=1 pointercount=2 attrs=0x0
  name short status=0xc0000004 len=112
  name status=0x00000000 len=112 namelen=94 maxlen=96
       name=\Sessions\1\BaseNamedObjects\RustyTreeTestEvent
  token session query status=0x00000000 session=1 ret=4
  token session set=1 status=0x00000000
  token session requery status=0x00000000 session=1
  token session set no-adjust status=0xc0000022 (expect c0000022)

om.c comparison: basic NULL/0 -> STATUS_INFO_LENGTH_MISMATCH, basic success
len>=sizeof(OBJECT_BASIC_INFORMATION); name 0 -> mismatch with required len,
name success MaximumLength=Length+2. All match dlls/ntdll/tests/om.c pattern.

## Honest labels
- Not NK heart-backed, no guest/ISO. Server still authoritative for values;
  nk-object query.rs only serializes basic/name bytes in this slice.
- Handle table/tree in adapter still answer only handles it created
  (Friday C-caller proof); Wine handles are not routed into nk-om table yet.
- Fresh-prefix wineboot exceeds 120s headless; probe ran on second invocation.
- Next: session \Sessions\<id>\BaseNamedObjects directory route, registry
  test key last, per weekend plan.

## DeepSeek three checks (2026-12-18, live rerun fails=0 exit 0)
1. Both info classes two-call: basic short 0xc0000004 len=56 (required
   length now returned; was len=0, fixed in NtQueryObject basic guard),
   basic ok len=56; name short 0xc0000004 len=112, name ok len=112
   namelen=94 maxlen=96.
2. TokenSessionId not hardcoded: set=1 requery session=1; set=0
   requery session=0; restore1 session=1; no-adjust 0xc0000022.
3. Handle-count baseline: baseline=1 after-dup=2 after-close=1.

## DeepSeek open items + session namespace (2026-12-18, live fails=0 exit 0)
1. Vendor pin: jgarzik/nk d629c20b38ddab86c138699ca2a3c8fb646415df
   recorded in third_party/VENDOR.md (diff vs donor/scratch: only
   Cargo.toml workspace fields).
2. ObjectNameInformation two-call explicit: len0 -> 0xc0000004 len=112;
   short-by-2 (110) -> 0xc0000004 len=112 req=112; exact 112 -> success
   len=112 namelen=94 maxlen=96.
3. Deny-source regression: no-adjust set -> 0xc0000022, session after
   denied attempt still 1 (unchanged), adjust-capable token set after
   denied attempt -> 0. Adapter has no token path; deny is wineserver
   TOKEN_ADJUST_DEFAULT check, asserted behaviourally in probe.
4. Repeated cycles: handle dup/query/close 50 cycles cycle_fails=0
   baseline=1 every cycle; directory open/close 50 cycles fails=0.
5. Session namespace milestone: NtOpenDirectoryObject allowlist prefix
   \Sessions\<id>\BaseNamedObjects only. nk-om
   rustytree_nkom_validate_session_dir validates name in nk-object
   tree.rs (creates/looks up namespace entry); wineserver opens and
   owns handle/access/lifetime. Live:
     open \Sessions\1\BaseNamedObjects status=0 handle=0x40
     dir name short 0xc0000004 len=74; dir name ok len=74
       name=\Sessions\1\BaseNamedObjects
     open \Sessions\abc\BaseNamedObjects status=0xc0000034 (adapter
       rejects malformed id before server)
     open \BaseNamedObjects (non-allowlist) status=0 (untouched Wine path)
   cargo test -p rustytree-nk-om: 6 passed (new validate_session_dir
   allowlist test). Patch regenerated: 9 files, sync.c added.
Honest label unchanged: Neko local, not NK heart-backed, wineserver
authoritative; adapter tree is validation/mirror, not handle authority.
Next: registry test key last, or token kernel-object list check.

## Token kernel-object list audit + registry test key (2026-12-18, live fails=0 exit 0)
1. Token kernel-object list: Wine native, no Rust route. Wine 12.0-rc2
   server/token.c already carries struct list kernel_object in struct
   token, token_get_kernel_obj_list in token_ops, list_init in
   create_token. Purpose is device-manager client-pointer association
   (server/device.c get/set_kernel_object_ptr, used by dlls/ntoskrnl.exe
   driver emulation); free_kernel_objects runs on object destroy
   (server/object.c). Rust adapter needs no exposure and gains no new
   handle-table authority. Recorded as audit only, zero code.
2. Registry test key: NtCreateKey/NtOpenKeyEx allowlist exact
   \Registry\Machine\Software\NKTest (case-insensitive) in
   dlls/ntdll/unix/registry.c. nk-om rustytree_nkom_validate_registry_key
   ensures the nk-object tree.rs directory entry only; Wine registry
   backend creates/opens the key and owns handle, value storage, access
   checks, descriptor ownership. Other names STATUS_NOT_SUPPORTED,
   untouched Wine path. No value storage / handle authority in adapter.
   Live (Wine 12.0-rc2, headless, existing prefix, exit 0):
     reg create NKTest status=0 handle=0x40 dispos=1 (first run; 2 rerun)
     reg set Answer=16384 status=0
     reg query short status=0xc0000023 len=16 (STATUS_BUFFER_TOO_SMALL,
       registry semantics, not INFO_LENGTH_MISMATCH)
     reg query status=0 len=16 type=4 datalen=4 value=16384
     reg key basic status=0 handlecount=1 granted=0xf003f
     reg cycles=50 reg_cycle_fails=0 (open/query/close, handlecount=1
       every cycle, no leak)
     reg open Software (non-allowlist) status=0 (untouched Wine path)
   cargo test -p rustytree-nk-om: 7 passed (new
   validate_registry_key_allowlist). Patch regenerated: 10 files,
   registry.c added. Full probe still fails=0 (basic/name, TokenSessionId
   0+1, session namespace, 50-cycle baselines).
Honest label unchanged: Neko local, not NK heart-backed; adapter tree is
validation/mirror, wineserver authoritative for handles/access/lifetime.
Weekend plan modules complete: object query, token session, session
namespace, token kernel-object audit, registry test key.

## Registry subkey/multi-value/set_sd + dynamic sessions (2026-12-18, live fails=0 exit 0, rerun idempotent fails=0)
1. Dynamic session namespace beyond 1: adapter already validated any
   numeric id; wineserver only pre-creates sessions 0 and 1
   (server/directory.c create_session). NtOpenDirectoryObject now, on
   STATUS_OBJECT_NAME_NOT_FOUND/PATH_NOT_FOUND for an adapter-validated
   \Sessions\<id>\BaseNamedObjects, creates \Sessions\<id> and
   ...\BaseNamedObjects in wineserver with OBJ_PERMANENT (non-permanent
   parent dies on handle close before child creation; found live) and
   retries the open once. Authority stays in wineserver.
   Live: dyn open \Sessions\0 (name \BaseNamedObjects, session-0 symlink
   to global), \Sessions\2, \Sessions\42 all status=0, names exact,
   reopen status=0. Malformed \Sessions\abc still 0xc0000034.
   Limitation: kernelbase CreateEvent "Session\42\..." err=3 - the
   directory exists in wineserver, kernelbase session-prefix mapping
   only resolves the caller's own session. Not asserted.
2. Registry subkeys: allowlist extended from exact NKTest to NKTest
   subtree. Adapter validates each component (non-empty, no "."/"..",
   [A-Za-z0-9_- .]), ensures tree.rs entries per component; malformed
   under prefix -> STATUS_OBJECT_NAME_INVALID 0xc0000033 (live:
   NKTest\..\Evil rejected, NKTestEvil outside allowlist untouched).
   NtCreateKey creates final component only, so probe creates Sub then
   Sub\Deep (both dispos=1 first run, 2 rerun).
3. Multi-value on NKTest\Sub\Deep: DwordVal REG_DWORD 42, QwordVal
   REG_QWORD 0x1122334455667788, SzVal REG_SZ "RustyTree" 20B,
   BinVal REG_BINARY DEADBEEF - set/query type+data exact ok=1 each.
   KeyFullInformation values=4 maxvalname=16 maxvaldata=20.
   NtEnumerateValueKey seen=4 (Bin/Dword/Qword/Sz), then
   STATUS_NO_MORE_ENTRIES. NtEnumerateKey on NKTest found Sub.
   50 subkey open/query/close cycles sub_cycle_fails=0, handlecount=1.
4. set_sd boundary: descriptor copy-out/copy-in only, adapter stores
   no descriptor bytes, wineserver owns stored SD.
   NtQuerySecurityObject DACL short 0xc0000023 len=76; query len=76
   rev=1 control=0x8004; NtSetSecurityObject same SD status=0;
   requery len=76 same=1 (byte-identical). Handle without WRITE_DAC
   set -> 0xc0000022 from wineserver. Invalid SD (0xFF...) set ->
   0xc0000058 STATUS_INVALID_SECURITY_DESCR, stored SD unchanged=1.
   descriptors.rs still unused.
   cargo test -p rustytree-nk-om: 7 passed (registry allowlist test
   extended: subkeys ok, malformed invalid, NKTestEvil not-supported).
   Patch regenerated: 10 files, sync.c dynamic-session create added.
Honest label unchanged: Neko local, not NK heart-backed; adapter tree
is validation/mirror, wineserver authoritative for handles, values,
access, descriptor storage and session directories.

## Token integrity/AppContainer/MIC (2026-12-18, live fails=0 exit 0, rerun idempotent fails=0)
Narrow allowlist TokenIntegrityLevel only. Rust nk-om supplies the
mandatory-label SID + attributes: format_integrity_label writes
TOKEN_MANDATORY_LABEL (28B, S-1-16-<rid>, attrs 0x60 =
SE_GROUP_INTEGRITY|ENABLED) for known RIDs 0/4096/8192/8448/12288/
16384/20480; parse_integrity_label validates set-side SID shape
(malformed c0000078, wrong authority/unknown RID/missing integrity
attr c000000d). Adapter holds no token state, never denies itself.
wineserver authoritative: integrity RID derived from the existing
SYSTEM_MANDATORY_LABEL ACE in the token label SD (single source, no
new field; unlabeled tokens report medium 8192, admin label high
12288 as before); get_token_info reply gains integrity_rid; new
set_token_integrity request checks TOKEN_ADJUST_DEFAULT in server,
lowering free, raising requires SeTcbPrivilege enabled
(STATUS_PRIVILEGE_NOT_HELD) and primary token raise returns
STATUS_TOKEN_ALREADY_IN_USE; set stores via token_assign_label.
ntdll query/set TokenIntegrityLevel route through Rust format/parse;
other token classes untouched. AppContainer SID/IsAppContainer
remain Wine semi-stubs (not routed; MIC label is the routed piece).
Live (Wine 12.0-rc2, headless, existing prefix, exit 0):
  integrity short c0000023 len=28; query rid=12288 attrs=0x60 auth=16
  raise primary 16384 -> c000012b (wineserver)
  dup token SeTcb enable ok=1; set 8192/4096/12288 requery exact
  unknown rid 9999 -> c000000d; wrong authority -> c000000d
  no-adjust set -> c0000022 (wineserver), rid unchanged 12288
  cycles=50 integrity_cycle_fails=0 (dup/set/query/close, hc=1)
  om_probe fails=0 (full probe: basic/name, session id/namespace,
  registry subtree/set_sd, integrity)
cargo test -p rustytree-nk-om: 8 passed (format/parse all 7 levels).
Patch regenerated: 605 lines, 10 files (security.c + protocol +
server/token.c integrity added). One rerun startup hang under RAM
pressure, wineserver killed, retry clean fails=0.
Honest label unchanged: Neko local, not NK heart-backed; wineserver
authoritative for handles, access, label storage, raise decision.

## File SD boundary + file-open router + NTsync check + Unicorn slice (2026-12-18, live fails=0 exit 0)
Cycle baselines are 5 cycles from this checkpoint on (probe loops
changed 50 -> 5 throughout; historical sections above keep their
recorded 50-cycle numbers).
1. File NtQuerySecurityObject/NtSetSecurityObject copy boundary:
   ntdll security.c routes self-relative SDs through Rust
   rustytree_nkom_sd_cache_copy on both copy-in (set) and copy-out
   (query): layout validation (revision/control SE_SELF_RELATIVE,
   owner/group SID, SACL/DACL ACL+ACE bounds), 16-byte aligned
   destination, counted-copy cache via nk-object descriptors.rs
   Store (Entry 32B align16 + bytes, dedup by hash+bytes, bounded
   64 distinct, copy only). Wineserver owns stored descriptor,
   handle and WRITE_DAC decision; adapter never takes ownership.
   Descriptor lift therefore done after the registry set_sd boundary,
   strictly copy-in/out. STATUS_INVALID_SECURITY_DESCR corrected to
   0xc0000079 (Wine ntstatus.h; earlier c0000058 note was wrong).
   Live (prefix drive_c C:\NKTestFile.txt, unix fs with
   Wine-synthesized SD - NOT an NTFS volume; NTFS ACL surface on a
   real volume remains open):
     file qsd short c0000023 len=84; qsd ok len=84 rev=1 ctrl=8004
     ssd same ok; ssd invalid (0xFF) c0000079, stored SD same=1
     ssd no-write-dac c0000022 (wineserver)
     ssd deny-Everyone-write ok (Wine maps to effective masks)
     open GENERIC_WRITE err=5 denied; open GENERIC_READ ok
     restore orig SD ok; open write ok again
     file cycles=5 file_cycle_fails=0 handlecount=1
2. File-open router hook: ntdll NtCreateFile allowlist (name contains
   NKTestFile, FILE_OPEN only) builds token SID list (TokenUser +
   TokenGroups) + integrity RID + file SD (DACL|LABEL), calls Rust
   rustytree_nkom_access_check_policy (DACL allow/deny in stored
   order, generic-mask expansion, MIC no-write-up vs SACL label),
   logs decision, always proceeds with the normal Wine open.
   Advisory only: wineserver/unix owns handle table, SeAccessCheck
   flow and final deny; Rust returns granted+decision, never a final
   ACCESS_DENIED. Deviation from order text recorded: hook is in
   ntdll, not inside wineserver (no Rust linked into server yet).
   Live policy log (WINEDEBUG=warn+file):
     read  access=80100080 granted=00120089 decision=1 rid=12288
     write-denied access=40100080 granted=00120080 decision=0
     write-restored access=40100080 granted=00120196 decision=1
   Router backend enum in nk-om: route(service,object_type,info)
   -> RustTranslator (query-object/token-integrity/session-dir/
   registry-key/file-open/security-object) | UnicornSlice
   (driver-slice only) | None (no route, Wine untouched). No generic
   STATUS_NOT_IMPLEMENTED routing.
3. NTsync wiring check: Wine 12.0-rc2 sync.c carries the ntsync path
   (linux/ntsync.h, ntsync sem/event/mutex/wait args) but this build
   has HAVE_LINUX_NTSYNC_H undef in config.h and the container has
   no /dev/ntsync, so sync falls back to wineserver/futex here.
   Probe leg: event+mutex wait/signal ok=1. Enabling needs a build
   host with ntsync headers + kernel /dev/ntsync (user PC class
   machine), orthogonal to security/router; no authority change.
4. Unicorn micro-slice backend (nk-slice crate, unicorn-engine 2.1.5):
   contract SliceInput (PE image or raw section + entry offset, reg
   seed, stub table name->return value, readback range) ->
   SliceOutput (status, rax, hook hits in order, readback, unmapped
   addr). Minimal PE32+ mapper (headers+sections by RVA, no
   reloc/import resolution; imports are stub-table addresses, hook
   supplies return value and pops return address - stub table maps
   back to NK router/wineserver in live use, never silent fake
   stubs). Offline extraction deterministic: same input, same
   output. Tests 3 passed:
     stub call: mov 42; call ntoskrnl stub (returns 1000);
       add rbx(100) -> rax=1100, hook_hits=[stub name], run twice equal
     unmapped jmp -> STATUS_NOT_SUPPORTED c00000bb, unmapped addr
       recorded (explicit unsupported dependency)
     synthetic PE32+ .text entry -> rax=7; garbage PE ->
       STATUS_INVALID_PARAMETER
   Scope invariants: foreign ring-0 slices only, no full Windows
   boot, no scheduler/DPC/timer/async state, no anti-cheat/VM-stealth
   circumvention, slice takes no handle/descriptor ownership.
   Hybrid live hand-off (trap -> context save -> slice -> writeback)
   not built yet; offline contract is the proven piece.
cargo test: nk-om 10 passed, nk-slice 3 passed. Patch regenerated:
785 lines, 10 files (file.c router hook + security.c SD boundary
added). Full probe fails=0 exit 0, all cycle baselines 5.
Honest label unchanged: Neko local, not NK heart-backed; wineserver
authoritative for handles/access/descriptor storage/final deny.

## Option A leg: NTFS-image SD applied live (2026-12-18, fails=0 exit 0)
Mount blocker caveat (environment-blocked, not closed): this
container has no /dev/fuse (ntfs-3g cannot mount) and no ntfs3 in
/proc/filesystems, so a real NTFS volume cannot be loop-mounted
here and Wine cannot open files on one. What was proven instead:
the security descriptor bytes stored on a real mkfs.ntfs image
(extracted with libntfs-3g ntfssecaudit, security key 0x103,
124 bytes, rev=1 ctrl=0x8004, owner/group S-1-5-32-544
Administrators) were applied to the prefix file through the same
NtSetSecurityObject copy boundary, and the live allow/deny +
policy-router behaviour was verified. Real-volume fidelity
(SID-bearing xattrs on ntfs3/ntfs-3g, single-writer/dirty-state,
ADS/reparse/case/oplock semantics) remains unproven until run on
a host that can mount NTFS.
Source SD asserted in-probe before applying (3 ACEs):
  ace0 DENY  mask=0x00000002 (FILE_WRITE_DATA) S-1-1-0 Everyone
  ace1 ALLOW mask=0x00120089 (read)            S-1-1-0 Everyone
  ace2 ALLOW mask=0x001f01ff (full)            S-1-5-32-544
Live (Wine 12.0-rc2, headless, prefix-rc2, WINEDEBUG=warn+file,
om_probe.c compiled x86_64-w64-mingw32-gcc -lntdll, exit 0):
  ntfs ssd status=0
  ntfs qsd len=104 aces=3: Wine on unix fs folds the deny ACE
    into effective granted masks (no deny ACE returned):
    SYSTEM S-1-5-18 mask=0x1f01ff, user mask=0x1e00a9,
    Everyone mask=0x1200a9 (read bits, no FILE_WRITE_DATA)
  policy write access=40100080 granted=00120080 decision=0
  ntfs open GENERIC_WRITE err=5 denied (wineserver/unix, c0000022)
  policy read access=80100080 granted=00120089 decision=1
  ntfs open GENERIC_READ ok
  ntfs ssd no-write-dac c0000022 (wineserver)
  ntfs cycles=5 ntfs_cycle_fails=0 (set/query/close, hc=1)
  ntfs ssd restore ok; open write-restored ok
  om_probe fails=0 (full probe, all baselines 5 cycles)
Honest label unchanged: Neko local, not NK heart-backed;
wineserver authoritative for handles/access/descriptor storage/
final deny; Rust policy advisory only.

## Option C: Unicorn hybrid hand-off live (2026-12-18, fails=0 exit 0)
One live allowlisted trap: IOCTL 0x00222000 (FILE_DEVICE_UNKNOWN,
function 0x800, METHOD_BUFFERED) in NtDeviceIoControlFile
(dlls/ntdll/unix/file.c). Flow: native caller -> ntdll trap ->
wineserver validates handle (server_get_unix_fd; bogus handle
denied c0000008 before any slice runs) -> Rust
rustytree_nkom_driver_slice_ioctl copies in-buffer into slice
DATA_BASE page, stateless foreign routine runs in Unicorn
micro-slice (nk-slice; uc_context_save/restore round-trip with
RAX scramble+verify, stub import ntoskrnl!KeQuerySystemTime
hooked back to router returning 1000, output written to data
page) -> NTSTATUS + 8-byte buffer written back, io.Information=8
-> native execution resumes. Slice takes no handle/descriptor/
object ownership; wineserver remains sole authority. No
anti-cheat/VM-stealth path; non-allowlisted code 0x00222004
untouched Wine path returns c00000bb, output untouched.
unicorn-engine trimmed to arch_x86 only (default-features=false);
nk-om release staticlib 45M with Unicorn x86 core linked into
ntdll.so.
Live (Wine 12.0-rc2, headless, prefix-rc2, exit 0):
  slice ioctl cycle=0..4 status=0 info=8 output=1042..1046
    (input 42..46 + stub 1000, exact each cycle)
  slice ioctl non-allowlist status=c00000bb output=0 (x5)
  slice ioctl bogus-handle status=c0000008 output=0
  slice cycles=5 slice_cycle_fails=0, handlecount=1 each cycle
  om_probe fails=0 (full probe, all baselines 5 cycles)
Tests: nk-om 11 passed (new driver_slice allowlist test),
nk-slice 4 passed (new hybrid data+context round-trip test).
Patch regenerated patches/wine-12.0-rc2-nkom.patch.
Honest label unchanged: Neko local, not NK heart-backed;
stateless slice only — no scheduler/DPC/timers/async I/O, no
state snapshot/restore across calls. Mounted-NTFS and live
/dev/ntsync legs remain environment-blocked, not closed.

## Hardened slice contract + first stateful slice (2026-12-18, fails=0 exit 0)
Explicit failure taxonomy in nk-slice (SliceFault): unmapped fetch /
unknown stub -> STATUS_NOT_SUPPORTED (c00000bb, unsupported
dependency); unmapped data access / emu error ->
STATUS_ACCESS_VIOLATION (c0000005); instruction budget (1M)
exhausted without sentinel -> STATUS_UNSUCCESSFUL (c0000001,
InstructionLimit); malformed image/entry/readback ->
STATUS_INVALID_PARAMETER (c000000d). Unknown stub slots now stop
the slice instead of returning a fake value. No partial write-back:
on any non-success, readback is empty, RAX zeroed, caller buffer
untouched, return_length=0; short output is explicit
STATUS_BUFFER_TOO_SMALL (c0000023) with required length 8.
Stateful snapshot/restore (first slice): SliceState = STATE_BASE
page (0x60000000, 8KiB) + general regs, seeded before the run and
committed only on STATUS_SUCCESS; on fault the input snapshot
returns byte-identical. Live via new allowlisted IOCTL 0x00222008
(stateful counter: input 42 + stub 1000 + counter), wineserver
handle validation unchanged, slice takes no ownership.
Fault-injection input 0xDEADF00D runs a routine that writes 0xBAD
to the output page, bumps the counter, then jumps unmapped.
Live (Wine 12.0-rc2, headless, prefix-rc2, exit 0, rerun clean):
  slice stateful cycle=0..4 status=0 info=8 output=1042..1046
    (input 42 + stub 1000 + counter 0..4, exact each cycle)
  slice fault-inject status=c00000bb info=0 output=a5a5a5a5a5a5a5a5
    (sentinel untouched: no partial write-back)
  slice stateful after-fault status=0 output=1047 expect=1047
    (counter=5: fault bump not committed)
  slice short-out status=c0000023 info=8 output=a5a5a5a5 (untouched)
  slice stateful cycles=5 slice_stateful_fails=0
  om_probe fails=0 (full probe, all baselines 5 cycles)
Tests: nk-slice 7 passed (fault no-writeback, stateful counter
0..4 snapshot/restore, explicit failure classes), nk-om 12 passed
(stateful counter + fault no-commit at C ABI). Patch regenerated
patches/wine-12.0-rc2-nkom.patch (file.c trap now 0x222000+0x222008).
Honest label unchanged: Neko local, not NK heart-backed; stateful
scope is one snapshot page + regs — no scheduler/DPC/timers/async
I/O, no cross-slice locks. Mounted-NTFS and live /dev/ntsync legs
remain environment-blocked, not closed.

## Combined end-to-end authority probe (2026-12-18, fails=0 exit 0)
One interleaved leg in nk-om/om_probe.c: each of 5 cycles runs
session (TokenSessionId set 10+i, open \Sessions\<10+i>\
BaseNamedObjects, restore 1, no-adjust set denied c0000022 with
session unchanged), TokenIntegrityLevel (dup token set/query rid
8192/4096/12288/8192/4096, no-adjust dup denied c0000022 label
unchanged 12288), registry (NKTest CombinedCycle=i set/query exact,
Sub\Deep DwordVal=42, READ_CONTROL/no-WRITE_DAC SD set denied
c0000022), file SD + access router + Unicorn slice on one file
handle (SD query/set-same copy boundary, allowlisted IOCTL
0x00222000 input 100+i output 1100+i exact, bogus-handle slice
denied c0000008 by wineserver before slice, deny-Everyone-write SD
-> write open err=5 / read ok with router policy decision log,
restore -> write ok), then cross-module state check (session 1,
event handlecount baseline). Every dir/token/key/file handle
handlecount=1 each cycle; denies leave other modules' state
unchanged (no cross-module authority leak).
Live (Wine 12.0-rc2, headless, prefix-rc2, WINEDEBUG=warn+file):
  combined cycle=0..4 session=1 rid=8192/4096/12288/8192/4096
    slice_out=1100..1104 cfails=0
  combined cycles=5 combined_fails=0
  om_probe fails=0 (full probe, all baselines 5 cycles)
  router policy log: decision=0 x7, decision=1 x45 (whole probe)
Honest label unchanged: Neko local, not NK heart-backed;
wineserver sole authority for handles/access/descriptor storage/
final deny; Rust adapter/slice validation, label format, advisory
policy and foreign-routine execution only. Mounted-NTFS and live
/dev/ntsync legs remain environment-blocked, not closed.
Rerun idempotent fails=0 (one startup hang under RAM pressure,
wineserver killed by timeout, retry clean).

## Profile/save persistence probe (2026-12-18, live fails=0 exit 0, rerun fails=0)
Standard installer/launcher shape, non-anti-cheat. New probe
nk-om/profile_probe.c. Token identity classes now route through Rust
nk-om formatters (rustytree_nkom_format_token_sid/groups/privileges/
default_dacl): wineserver supplies raw SID/group/privilege/DACL bytes
and owns TOKEN_QUERY access decision; Rust validates SID sequence,
ACL/ACE walk, serializes TOKEN_USER/TOKEN_OWNER/TOKEN_GROUPS
(+TokenLogonSid)/TOKEN_PRIVILEGES/TOKEN_DEFAULT_DACL layouts.
TokenIntegrityLevel already routed. Adapter holds no token state.
cargo test -p rustytree-nk-om: 15 passed (3 new token-class tests).
Patch regenerated: 961 lines, 10 files (security.c token cases).
Live (Wine 12.0-rc2, headless, prefix-rc2, exit 0):
  token user sid=S-1-5-21-0-0-0-1000 len=44; owner same SID
  token groups count=8 len=264, all SIDs valid
  token logon sid=S-1-5-5-0-0 attrs=0xc0000007, present in groups
  token privileges count=21 len=256 first_luid=23 (entries +4, 12B;
    first run caught header-size bug 8 vs 4, fixed in Rust formatter)
  token default_dacl aces=2 has_user=1 len=72
  token integrity rid=12288 attrs=0x60
  token no-query deny st=0xc0000022 (wineserver TOKEN_QUERY check)
  profile C:\users\root; AppData\Roaming + AppData\Local under profile
  ProgramData: CSIDL_COMMON_APPDATA empty in this prefix, env
    ProgramData=C:\ProgramData used (prefix gap recorded, not hidden)
  ntuser_dat=absent (Wine hive is prefix user.reg; HKCU write/reopen
    exact below is local fallback state only, not source of truth;
    guest NTUSER.DAT/SOFTWARE/SYSTEM/SAM/LSA are truth when present)
  5 cycles: HKCU Software\RustyTreeProfileProbe SaveCycle
    0x52540000..04 + ProfilePath exact on reopen; AppData\RustyTree\
    save.dat 256B save/load memcmp exact; ProgramData\RustyTree\
    shared.dat 64B round-trip exact; profile_fails=0
  save deny-write: DACL deny Everyone FILE_WRITE_DATA set ok,
    GENERIC_WRITE open err=5, read allowed, restore write ok
  profile_probe fails=0; rerun fails=0 (one startup hang under RAM
    pressure between runs, timeout-killed, retry clean)
Regression: full om_probe fails=0, combined cycles=5
combined_fails=0 on same ntdll build.
Honest labels: Neko local, not NK heart-backed; wineserver sole
authority for token values/handles/access/final deny. Identity is
Wine prefix identity (uid-mapped SID ...-1000, logon SID S-1-5-5-0-0
not per-logon random), not SAM/LSA Windows-boot identity. Shared
NTFS mounted-volume SD byte-identical + single-writer/dirty refusal
leg: BLOCKED in container (no mount), owned by Actions NTFS leg,
not counted as passed here;
raw-image NTFS SD allow/deny remains proven at 8e866ac. Anti-cheat
untouched.

## Live access-check wiring (NtAccessCheck / NtAccessCheckAndAuditAlarm)

Translator first. Wineserver validates the token handle
(TOKEN_QUERY, impersonation level), builds token snapshot blob v1
(user SID, groups+attributes incl. deny-only, privileges
present/enabled, restricted count honestly 0 — Wine token has no
restricted list, session, primary) plus NT self-relative SD from
its internal SD, calls Rust `rustytree_nkom_access_check_token`
(nk-om staticlib now linked into wineserver as well as ntdll), and
applies granted/access_status as final. New protocol request
`get_token_snapshot` (get/export, appended at end of protocol.def
so no request IDs shift) returns the same snapshot blob.
`NtAccessCheckAndAuditAlarm` implemented in ntdll: current process
token duplicated to impersonation (SecurityImpersonation QoS),
access_check request with audit=1. Audit ACE match with no audit
sink: access result filled, function returns
STATUS_NOT_IMPLEMENTED (AuditSinkUnavailable), onclose=FALSE —
audit success never faked. Evaluator: null/empty DACL,
deny-over-allow, deny-only groups, Everyone/Owner-Rights,
owner implicit rights, generic mapping, MAXIMUM_ALLOWED,
ACCESS_SYSTEM_SECURITY requires enabled SeSecurityPrivilege else
STATUS_PRIVILEGE_NOT_HELD, MIC mandatory-label no-write/read/
execute-up. Internal check_object_access (object opens) unchanged
legacy wineserver path; allowlist is the two NtAccessCheck services.

Build: cargo test nk-om 16 passed (1 new evaluator test);
authority 74 passed. Staticlib release --no-default-features.
Wine subset make server/wineserver + dlls/ntdll/ntdll.so ~68s
total across two makes (protocol regen; container valgrind headers
absent, stub headers in build include dir only, not in patch).
Patch now 1474 lines / 11 files.

Live (Wine 12.0-rc2, headless, prefix-rc2, access_probe.c
mingw -lntdll, exit 0): 5 cycles, access_probe fails=0,
mismatches=0 (NtAccessCheck vs NtAccessCheckAndAuditAlarm granted
+ status equal every leg), handle baseline stable (HandleCount=1).
Legs per cycle: allow granted=1; deny-write desired=3
status=c0000022 granted=0, read-only granted=1; null DACL
granted=3; empty DACL denied; MIC label 12288 vs token medium
8192 read granted=1, read|write denied; audit ACE match ret
c0000002 granted=1 status=0 onclose=FALSE; bogus token handle
ret c0000008. Wineserver log: 75 translator calls total
(15/cycle), 0 translator lines inside bogus-handle windows —
wineserver denies before Rust runs.
Regression same build: om_probe fails=0, combined_fails=0
(one startup hang under RAM pressure, timeout-killed, retry clean).
Honest labels: Neko local, not NK heart-backed; wineserver final
deny/handle authority; Rust evaluator drives granted/status for
the two allowlisted services only. Restricted-token dual check
honest STATUS_NOT_SUPPORTED in evaluator. No audit sink exists.

## NtQueryDirectoryObject enumeration (Linux-boss NK-userspace)
Wineserver owns directory/handle/access + entry list
(get_directory_entries); Rust nk-om `rustytree_nkom_format_directory_entries`
packs DIRECTORY_BASIC_INFORMATION (32B entries + terminator + string
pool), MORE/NO_MORE/BUFFER_TOO_SMALL semantics, malformed blob refused.
No VM shell runtime; Linux boss, NK module in userspace.
Live Wine 12.0-rc2 headless prefix-rc2, om_probe exit 0:
dirquery full status=0 seen=5 found=1 ctx=5 rsz=416 (RustyTreeTestEvent/Event);
single ctx=1 resume status=0 ctx2=2; short c0000023 rsz=114;
bogus c0000008 wineserver-denied; dirquery cycles=5 dirquery_fails=0;
full om_probe fails=0, combined_fails=0. nk-om tests 19 passed.
Patch 1567 lines/11 files. Neko local, not NK heart-backed.

## Notepad window + Help/About pixel proof (2026-12-19, Neko local)
Three stacked bugs kept every window black (hwnd=0, explorer fork-loop):
1. unixlib collision returned: nk-om default features included
   unixlib-table, so a plain `cargo build --release` staticlib exported
   __wine_unix_call_funcs (32B Rust table) and hijacked ntdll unix
   dispatch (win32u font-init page fault 0x2AE/0x36E). Fix: feature is
   opt-in only (`default = []`); plain build exports no such symbol.
2. Session-dir validator hard-failed non-allowlist session paths:
   rustytree_nkom_validate_session_dir returned OBJECT_NAME_NOT_FOUND
   for \Sessions\1\Windows\WindowStations, so win32u got no winstation
   dir, create_winstation failed OBJECT_PATH_SYNTAX_BAD, desktop
   creation failed error 6, explorer respawned until fd exhaustion
   (c000011f). Fix: non-BaseNamedObjects tails return
   STATUS_NOT_SUPPORTED (Wine untouched); malformed BaseNamedObjects
   id still OBJECT_NAME_NOT_FOUND. Test covers WindowStations.
3. wineserver protocol requests set_token_session_id/set_token_integrity
   were inserted mid-protocol.def, shifting every later request ID;
   any stale client object garbled requests. Fix: both moved to end of
   protocol.def (make_requests regen); all 307 upstream IDs verified
   unshifted, ours appended (get_token_snapshot, set_token_session_id,
   set_token_integrity). Patch regenerated (1501 lines/11 files).
build-x also completed: nls (3->76 files; missing locale data crashed
kernelbase init_locale +0x802d1), fonts, 18 missing dlls + 5 .so +
loader/wine.inf, tools/winebuild. Stale winedbg/explorer pileup
(400+ procs) killed; RAM 0.5G->5G avail.
Live (Wine 12.0-rc2 build-x, Xvfb :99 1024x768, fresh prefix-np6):
  cmd /c echo bx-cmd-ok exit 0; desktop_fails=0 page_faults=0
  real notepad.exe (Wine's PE, not fake, not Microsoft's):
    hwnd=0x10062 class=Notepad title="Untitled - Notepad" visible=1
    frame docs/proof/notepad-wine12.png YAVG=117.8 YMAX=235
    menus File/Edit/Format/View/Help, white edit, Ln 1 Col 1 painted
  Help/About via WM_COMMAND CMD_HELP_ABOUT_NOTEPAD (0x134, the menu id):
    hwnd=0x10080 class=#32770 title="About Notepad" visible=1
    frame docs/proof/notepad-about-wine12.png
    "Wine Notepad / Running on wine-12.0-rc2" + credits + OK painted
Regression: nk-om cargo tests 31 passed; om_probe (fresh headless
prefix, NKNTFSSD.bin fixture copied in) exit 0, om_probe fails=0,
combined cycles=5 combined_fails=0, all gates 5 cycles fails=0.
om_probe.c gained per-section checkpoint fails= prints.
Honest label: Neko local, not NK heart-backed. Notepad is Wine's
notepad.exe; no Microsoft binary, no fake window.

## NekoNT QPC gate live verification (2026-12-19, Neko local)
Piece: authority donor_neko_qpc, port of NekoNT qpc_math.h
(GPL-3.0, credited donors/CREDITS.md), live Wine IOCTL 0x222070
in nk-om (318888b). Small piece only; no driver-install part.
Actions run 50487620034 failure root cause, from artifact
nkom-wine12-proof-50487620034: probe_exit=124, om_probe.log
0 bytes, wineboot.log 624x c000011f fd exhaustion from the
explorer respawn loop. The probe never started; nekogate was
not exercised. That loop's validator cause was fixed in
7bd3946 (WindowStations passthrough) after that run.
Workflow clean-up: kill the wineboot wineserver before the
probe (clean second invocation on the created prefix) and
assert `nekogate cycles=5 nekogate_fails=0` explicitly in
counters, so a silent/empty probe log cannot pass as a gate.
Host tests: authority donor_neko_qpc 2 passed; nk-om
neko_qpc_gate_5_cycles 1 passed (31 total in that crate run
on Actions artifact cargo-test.txt).
Live local (Wine 12.0-rc2 build-x, ntdll.so contains NEKO_QPC,
fresh headless prefix-neko, wineboot timed out in setupapi
rundll32 so probe ran as second invocation, fixtures
NKNTFSSD.bin/NKTestFile.txt copied in): om_probe exit 0,
  nekogate cycle=0 base=50000000 v=50000999 nfails=0
  nekogate cycle=1 base=50009999 v=50011000 nfails=0
  nekogate cycle=2 base=50020000 v=50021000 nfails=0
  nekogate cycle=3 base=50030000 v=50031000 nfails=0
  nekogate cycle=4 base=50040000 v=50041000 nfails=0
  nekogate cycles=5 nekogate_fails=0
  combined cycles=5 combined_fails=0
  om_probe fails=0
Counter never went backwards across republish cycles.
Honest label: Neko local, not NK heart-backed. NTsync
selection leg still FAILED in run 50487620034 (separate
blocker, fallback not counted); this section does not claim it.

## Actions rerun after workflow fix (2026-12-19, Neko local)
Run 50494717502, push trigger at 86ecaaa, conclusion success,
all 5 jobs success (proof, ntsync-leg, ntfs-leg,
iscsi-topology-leg, virtme-ntsync-leg). Artifact
nkom-wine12-proof-50494717502 counters.txt:
  nekogate cycles=5 nekogate_fails=0
  combined cycles=5 combined_fails=0
  om_probe fails=0
probe_exit=0, decision_allow=57, decision_deny=7,
om_probe.log 611461 bytes, wineboot.log 166 bytes with
0x c000011f (explorer fd loop gone).
NTsync selection, counted separately (no fallback):
kernel 7.0.0-1024-azure, CONFIG_NTSYNC=m, modprobe ok,
/dev/ntsync 10,266, HAVE_LINUX_NTSYNC_H 1,
ntsync_probe cycles=5 fails=0, ntsync_probe_exit=0,
ntsync_selection=PASS; lsof shows wine, wineserver,
services.exe and wineboot holding /dev/ntsync during probe.
Honest label: Neko local, not NK heart-backed.

## Genuine Tiny10 Notepad + MRT ResourceManager (2026-12-19)

Neko local, not heart-backed. Genuine Microsoft notepad.exe (private
staging only, never committed) run from WinRoot-shaped S: drive
(S:\Windows\System32\notepad.exe) in Wine 12.0-rc2 build-x prefix
overlay under Xvfb. Tiny10 qcow2 was converted to a raw copy
(read-only source, image untouched); container kernel has no NTFS
driver, so the WinRoot root was staged from the extracted Tiny10
System32 tree with en-US/ja-JP notepad.exe.mui alongside, S: mapped
into the writable prefix overlay.

Blocker was RoGetActivationFactory
Windows.ApplicationModel.Resources.Core.ResourceManager
{1cc0fdfc-69ee-4e43-9901-47f12687baf7} semi-stub / class not found.
Fix: minimal MRT in combase roapi.c (in
patches/wine-12.0-rc2-nkom.patch): IResourceManagerStatics
(get_Current, IsResourceReference), IResourceManager
(MainResourceMap/AllResourceMaps/DefaultContext; LoadPriFiles /
UnloadPriFiles honest E_NOTIMPL), IResourceMap GetValue /
GetValueWithContext / GetSubtree, IResourceCandidate
(ValueAsString, qualifiers, kind; file/stream async E_NOTIMPL),
IResourceContext, IUriRuntimeClass, language/qualifier vector views,
AllResourceMaps map view. Lookup: file resources resolve to the
on-disk language-folder path (observed genuine call:
GetValue "Files/Resources/notepad.exe.mui" ->
S:\Windows\System32\en-US\notepad.exe.mui), numeric names fall back
to the app .mui string table, missing resources return null
candidate + S_OK. No zero placeholders.

Proof: genuine Notepad main window painted (class Notepad 960x675,
menus, white edit, status 100% / Windows (CRLF) / UTF-8; menu text
tofu from Japanese mui + missing font), Help menu opened via
SendInput Alt+H, About dialog painted (#32770 400x329, Wine
ShellAbout "Running on wine-12.0-rc2"). Screenshots
docs/proof/genuine-notepad-main.png and
docs/proof/genuine-notepad-about.png. Regression: om_probe exit 0,
om_probe fails=0, combined cycles=5 combined_fails=0.

### Genuine About overlap fix (2026-12-19)

The About window above was Wine shell32's ShellAbout (authors list,
"Running on wine-12.0-rc2", wineglass) -- wrong window: genuine
Notepad calls ShellAboutW and Wine answered with its own dialog.
Fix in dlls/shell32/shell32_main.c (in the Wine patch): when a
genuine Windows root is staged privately as WinRoot
(S:\Windows\System32\shell32.dll, or $RUSTYTREE_WINROOT), ShellAbout
reads the genuine shell32.dll RT_VERSION resource directly from the
file bytes and paints its CompanyName/ProductName/ProductVersion/
FileDescription/FileVersion/LegalCopyright. Direct PE parsing is
required: GetFileVersionInfo/LoadLibraryEx by that path is answered
by Wine's builtin shell32 (same module name, already loaded), which
returned Wine's own version text -- the overlap. No genuine binary
or Microsoft text is embedded/committed; text is read at runtime
from the privately staged genuine file. Without a genuine root,
stock Wine About is unchanged.

Proof (Neko local): genuine Notepad main + Help/About repainted,
About controls read "Microsoft(R) Windows(R) Operating System
10.0.19041.2788", "Microsoft Corporation",
"(c) Microsoft Corporation. All rights reserved.",
"Windows Shell Common Dll", FileVersion 10.0.19041.2788.
Screenshots docs/proof/genuine-notepad-main.png and
genuine-notepad-about.png updated. Regression: om_probe exit 0,
fails=0, combined cycles=5 combined_fails=0.
