# rt-resource-stub — resource-transplant stub + symbiosis router (membrane)

Mikal idea 2026-12-23: BRU.EXE (BatchResourceUpdater, shipped inside 7TSP)
plus ResHacker swap resources inside PE files — use that pattern to make
stubs: versions of applications that look like the app (icon, version,
manifest, dialog, menu, strings) while their code only waits and answers
calls from the Linux side.

Mikal correction 2026-12-23 10:56 PST: the headless kernel must do some of
the work too — symbiosis. Windows still hosts the program kind of, Linux
answers some. So the stub is not Linux-only: it hosts the session and
routes each call three ways.

Pattern credit only: BatchResourceUpdater / ResHacker / 7TSP. No donor code
or binaries; everything here is own code. Donor is an own mingw PE, not a
genuine Microsoft binary. Kernel role is a labelled stand-in process, not
NK and not Windows.

## Pieces

- `donor.c` + `donor.rc` — donor-shape PE with rich resources via windres:
  icon (generated own ICO), RT_VERSION 1.2.3.4, RT_MANIFEST, string table,
  menu, dialog, RCDATA payload.
- `transplant.py` — own PE resource inventory (type/id/lang/size/sha256 per
  leaf) and `.rsrc` section transplant: donor `.rsrc` raw bytes copied
  wholesale into a new appended section in the stub, every resource data
  entry RVA patched by the section move delta, data-directory[2], section
  count, SizeOfImage set. Directory structure and leaf bytes byte-identical.
- `stub.c` — resource-face stub + three-way symbiosis router, one session,
  rt-remote frames (`RTR1`, CALL=6, CALL_RESULT=7, ERROR=8). Every call is
  classified exactly one way and the reply is prefixed with its route:
  - `route=stub-local` — ping/add/version-resource/icon-resource/counters/
    quit, answered inside the stub from transplanted resources
    (FindResource). Never crosses the stub->kernel wire
    (`kernel_wire_frames=0` after stub-local calls, asserted).
  - `route=linux` — file-read/time-now/process-info. The stub callbacks
    `linux:...` over the same session (seq 0x9000+n); the Linux side
    answers with real local file/time/process truth. Kernel role is never
    hit (`data_requests` unchanged across Linux calls, asserted).
  - `route=headless-kernel` — reg-set/reg-get/object-create/object-query/
    security-grant/security-check/win32k-create-window/kernel-counters,
    forwarded over a second loopback connection to the kernel-role process
    owning persistent registry/object/security/win32k truth. Role down:
    exact `error kernel-down fail-closed`, LINUX and STUB-LOCAL calls keep
    working on the same session; role restarted: reconnect resumes state.
  - `route=refused` — unknown call/opcode, exact ERROR, no route taken.
  Counters per route plus `kernel_wire_frames` via stub-local `counters`.
- `kernel_role.py` — headless-kernel-role stand-in (labelled, not NK, not
  Windows). Persistent JSON state in the work dir: registry values,
  objects, security grants, win32k windows/HWND counter, data-request
  counter. Kill + restart on the same state file resumes the same truth.
  `kernel-counters` is a meta query, deliberately not counted as a data
  request, so no-hit proofs are exact.
- `client.py` — Linux side: inventory equality, then one session proving
  all three routes, state coherence (kernel role sets registry value,
  Linux client reads it back via the stub), no-cross-wire proofs,
  kernel-down fail-closed, reconnect/resume.

## Run

`./build.sh` — artifacts + kernel-role state in
`$RT_RESOURCE_STUB_WORK` (default `~/workspace/.rt-resource-stub`), never
committed. PASS=36 FAIL=0 both clones at landing: inventory 8 leaves
identical; counters final linux=4 headless-kernel=12 stub-local=7
refused=3 kernel_wire_frames=13; registry value `symbiosis-exact` survives
kernel-role kill/restart; HWND counter resumes 0x30001 -> 0x30002.

## Limits exact

Membrane loopback only, stub run under container Wine, kernel role is a
stand-in process (not NK, not a Windows kernel, no genuine registry/object
manager/win32k), own donor not a genuine app, no PC/guest/seat. Linux file
reads are confined to the work dir. Transplant limits: stub needs >=40
bytes header padding for the appended section header (checked, refused
otherwise) and must not already carry resources (refused). Named resource
ids are inventoried; this donor uses numeric ids. Signed genuine binaries
would lose Authenticode validity after transplant — not addressed here.
Not driver-ready, not fully built.

## Next

Real headless guest kernel answerer over the seat channel replacing
`kernel_role.py`, genuine app resource inventory into the stub; guest side
only with Mikal's exact PC yes.
