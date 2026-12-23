# rt-resource-stub — resource-transplant waiting stub (membrane)

Mikal idea 2026-12-23: BRU.EXE (BatchResourceUpdater, shipped inside 7TSP)
plus ResHacker swap resources inside PE files — use that pattern to make
stubs: versions of applications that look like the app (icon, version,
manifest, dialog, menu, strings) while their code only waits and answers
calls from the Linux side.

Pattern credit only: BatchResourceUpdater / ResHacker / 7TSP. No donor code
or binaries; everything here is own code. Donor is an own mingw PE, not a
genuine Microsoft binary.

## Pieces

- `donor.c` + `donor.rc` — donor-shape PE with rich resources via windres:
  icon (generated own ICO), RT_VERSION 1.2.3.4, RT_MANIFEST, string table,
  menu, dialog, RCDATA payload.
- `transplant.py` — own PE resource inventory (type/id/lang/size/sha256 per
  leaf) and `.rsrc` section transplant: donor `.rsrc` raw bytes copied
  wholesale into a new appended section in the stub, every resource data
  entry RVA patched by the section move delta, data-directory[2], section
  count, SizeOfImage set. Directory structure and leaf bytes byte-identical.
- `stub.c` — stub PE, no resources of its own before transplant. Entry waits
  on loopback TCP, answers rt-remote-shape frames (`RTR1`, CALL=6,
  CALL_RESULT=7, ERROR=8): `ping`, `add a b`, `version-resource` (proves
  transplanted RT_VERSION/RT_GROUP_ICON/RT_STRING readable at runtime via
  FindResource), `quit`; unknown call/opcode refused with ERROR.
- `client.py` — Linux side: donor vs stub inventory equality, version /
  manifest / RCDATA presence, then CALL frames to the stub under Wine.

## Limits exact

Membrane loopback only, stub run under container Wine, own donor not a
genuine app, no PC/guest/seat. Transplant limits: stub needs >=40 bytes
header padding for the appended section header (checked, refused otherwise)
and must not already carry resources (refused). Named resource ids are
inventoried; this donor uses numeric ids. Signed genuine binaries would lose
Authenticode validity after transplant — not addressed here.

## Next

Genuine app resource inventory -> stub waiting on the seat channel; guest
side only with Mikal's exact PC yes.
