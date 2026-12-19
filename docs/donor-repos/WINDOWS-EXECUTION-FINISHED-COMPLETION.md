# "Windows side thinks execution finished" — completion semantics

Written 2026-12-14. Relevance: RustyTree strings/arms — when may the
membrane/supervisor treat a Windows-side execution as finished, and
when is that inference a lie. Grounded in the arm lifecycle already
live-proven (PENDING -> ACK -> PROCESSING -> COMPLETED, ACK never
COMPLETED) and the ALPC cancel finding of the same day.

## The core distinction

Windows has no single "finished" signal. Each subsystem declares
completion in its own currency, and most of them mean less than they
look like:

| Signal | Windows means | Does NOT mean |
|---|---|---|
| Process spawn (NKVC spawn frame) | image loaded, PID exists | app ready, window up, work done |
| ALPC `LPC_REPLY` with MessageContext | that one request completed | the caller's operation succeeded semantically |
| ALPC RELEASE datagram, type 0, no context (rpcrt4 cancel, payload type 4) | sender is done with this; fire-and-forget, no reply exists | peer agreed, peer even read it |
| NK ack `served_by_nk` + payload + hash | NK answered the named door from truth | membrane consumed it, app opened |
| Service `SERVICE_RUNNING` | SCM start accepted | service finished initializing (TermService sits here) |
| Process exit + status (NKVC exit frame) | that process ended, with that status | its children/work ended; status 0x42b dwm exit is a restart, not success |
| Window presented, pixels read back | photons for that frame | input works, app responsive next frame |
| LogonUI/dwm alive, Please wait | session shell started | logon finished; userinit/explorer are the completion witnesses |

## Rules for RustyTree

1. **ACK is not COMPLETED.** An arm completes only after the payload
   is consumed and the consuming side proves it (arm gate live-proven
   2026-12-14: Acked heart=0 -> Completed heart=1 after consumption).
2. **Spawn is not running, running is not finished.** Session-complete
   requires the named witnesses (userinit + explorer correlated), not
   LogonUI/dwm presence.
3. **A cancel datagram is the sender finishing, unilaterally.**
   rpcrt4's RELEASE type-0 send expects no reply; inventing one
   (NK's old IOCP-only request classification) crashed the client at
   `rpcrt4+0x48a8c` because dispatch dereferences MessageContext on
   `LPC_REPLY` with no null check. Completion semantics are part of
   the wire contract: if Windows sent no context, no reply may be
   manufactured.
4. **Exit status is evidence, not verdict.** Correlate PID/image/
   status; a respawn loop (dwm 0xc0000602 x8 in the rejected-flag
   boot) is non-completion repeated, not eight completions.
5. **Never cache completion.** Handles, tokens, identity, and
   finished-state are authority; Norns cache the shape of how an app
   finishes (which witnesses to wait for), never that it finished.
6. **Timeout is not completion.** A cap expiring with the guest alive
   (1500s Please wait) records "not finished, still alive" — the
   honest state — never a synthetic done.

## What "finished" requires per door

- Registry door: served payload + hash + membrane consumption.
- Program launch: process alive + window presented + input probe, or
  clean exit with expected status for console tools.
- Logon: userinit + explorer correlated spawn, then pixels/input.
- File open (shared root): app consumed the mapped path (title/
  pixels) or exited with status; path delivery alone is ACK.

Grade: semantics card, no new mechanism. Items 1-2 live-proven;
item 3 boot-proven 2026-12-14 (esp-alpcctx3, 1100s: rpcrt4 crash
x0, cancel as datagram, inbox ctx0 replies 0).
