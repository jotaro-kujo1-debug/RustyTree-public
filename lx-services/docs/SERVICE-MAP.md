# Service map — every question number, plain words

A **service** is one kind of question Windows can ask the seat
(the Linux program holding the real answers) over the ring (the
shared strip of memory). Each service has a number. Windows writes
the number plus up to 240 bytes of detail in a ring slot; the seat
writes back a status code (see
[ERRORS-AND-TEST-ORDER.md](ERRORS-AND-TEST-ORDER.md)) plus up to
240 bytes of answer. Oversize questions are refused, never cut
short silently.

**Live** means the seat answers it today. **Prototype** means the
code exists and passes its own tests in the container (membrane:
proven in tests, not yet on the PC), but the seat does not answer
that number yet — asking it today gets a plain refusal
(`STATUS_NOT_IMPLEMENTED`, "not built yet"), never a fake answer.

## Live at the seat today

Checked against `lx-direct/src/lib.rs` at commit `c44d9d4`.

| # | Name | Plain meaning |
|---|---|---|
| 1 | registry-query | Read one registry value. The registry is Windows' settings database. |
| 2 | registry-set | Write one registry value. Writing clears the answer cache (below), so no stale answer is ever served after a change. |
| 3 | event-signal | Set a named signal to "go." Programs waiting on that name wake up. |
| 4 | event-wait-check | Ask "has this signal fired yet?" Answer is yes (0) or not yet (258, wait timeout — that is a normal answer, not an error). |
| 5 | create-process | "Start this program." The seat starts it on the Linux side and replies with the real process number (pid). Default is deny: only programs on the allow list (a named list of permitted programs) inside the one root folder may start. Anything else is refused and no pid is invented. |
| 10 | window-register-class | "I am about to make windows of this kind." The seat hands back a class tag (atom). |
| 11 | window-create | "Make a window." The seat hands back the window handle (HWND — Windows' name tag for a window). Linux owns drawing it. |
| 12 | window-show | Show or hide a window by its handle. |
| 13 | window-destroy | Close a window for good. |
| 14 | window-post | Put a message (click, key, paint request) in a window's mailbox. |
| 15 | window-get-message | Take the next message out of a program's mailbox. Empty mailbox is a plain "nothing there," not an error. |
| 20 | file-open | Open a file in your one profile. Only profile paths are accepted; `C:\Windows`, other users, and registry hive files (the files the registry itself lives in) are refused. |
| 21 | file-read | Read the next chunk of an open file (up to 200 bytes per trip; big files take several trips). |
| 22 | file-write | Write a chunk to an open file. |
| 23 | file-close | Close an open file. Closing twice is refused plainly. |
| 30 | gpu-query-adapter | "What graphics card do I have?" The seat answers one identity: your GTX 1060 once the PC probe has read its real ID, otherwise an honest dummy software adapter. The ID is never guessed — the 3GB and 6GB cards differ. |
| 31 | gpu-get-capsets | "What graphics features can I use?" Lists capability sets (capsets), including Venus, the path that turns Windows graphics calls into Linux Vulkan (the modern graphics language your card speaks natively). |
| 101 | nt-query-version (reverse) | Reverse means the seat asks Windows a question instead: "what Windows version are you?" Windows answers with its real version. |
| 102 | window-input (reverse) | The seat sends your mouse and keyboard input into Windows, addressed to the window that owns it. |

Every live request passes a security check first (right session,
service on the allow list) and is written to an audit log — one
plain line per decision, allow and deny both. Repeated identical
registry reads may be answered from the Norn cache: a small memory
of recent answers, labeled provisional (temporary, not gospel),
thrown away the moment anything changes.

## Built and tested, not live at the seat yet

These numbers are claimed by prototype code. They collide with
each other in places — that is known, named here, and gets sorted
in one renumbering pass when each piece is wired into the seat.
Until then the seat refuses these numbers plainly.

| # | Name | Plain meaning | Where |
|---|---|---|---|
| 20–23 | stdio-poll / stdin-write / stdin-close / stdio-wait | Carry a started program's printed output, error output, typed input, and exit code back to whoever asked. Today create-process (5) starts programs with no output relay; this closes that gap. Numbers collide with live file services 20–23, so wiring means renumbering. | `lx-services/stdio/` |
| 24 | file-list | List what is in a profile folder. | `lx-services/files/` |
| 25 | file-delete | Delete a profile file. Refused while another open handle holds it without delete sharing. | `lx-services/files/` |
| 26 | file-rename | Rename or move a profile file. | `lx-services/files/` |
| 27 | file-stat | Ask a file's size, kind, and times without opening it. | `lx-services/files/` |
| 20–28 | registry-deep (enum keys/values, query/set/delete value, delete key, notify, create key) | The deep registry door: list everything under a key, watch a key for changes, delete keys. Services 1–2 are the shallow door (one value in, one value out); this is the full door, same brain behind both. Numbers collide with live file services; wiring means renumbering. | `lx-services/registry-deep/` |
| 103 | registry-notify push (reverse, proposed) | Seat tells Windows "that key changed" instead of Windows asking over and over. | `lx-services/registry-deep/` |

## Dead numbers — do not use

Early prototypes used 6–11 for windows/files/graphics before the
numbers collided. Those claims are dead. The seat refuses 6–9
plainly, and that refusal is tested. If any document says window
is 6–11, file is 6–9, or graphics is 6–7, the document is stale;
this map is the current truth.

## Driver question numbers (inside Windows)

The guest driver (`RustyTreeLX.sys`) takes orders from Windows
programs through IOCTLs — numbered control requests, Windows'
way of asking a driver to do something:

| Code | Plain meaning |
|---|---|
| 0x900 | Create-process: forward a launch request to the seat (service 5). |
| 0x901 | Query: report whether the ring device was found. "No ring" is an honest answer, not a failure. |
| 0x902 | Dispatch: forward any service number plus detail over the ring. |
| 0x903 | Query PnP state (new driver form only): started or not, interrupt connected or not. PnP is Plug and Play, Windows' device setup system; the new form uses it so the doorbell interrupt (a hardware tap on the shoulder instead of asking "anything yet?" over and over) can connect. |
