# lx-stdio — stdio relay for seat create-process

Create-process (lx-direct service 5) spawns with null stdio today,
named honestly in its MANIFEST. This relay closes that gap, WSL
interop shape flipped: the side that creates the process owns its
pipes; the asking side polls chunks over the ring and gets stdout,
stderr, and the exit code back byte-identical. In WSL, `/init`
marshals fds 0/1/2 and relays output/exit to the launcher; here
the seat marshals and the guest stub polls.

## Protocol (payloads <= 240, ring slot cap; chunk data <= 200)

Service numbers **20-23**, deliberately clear of the 6-11 range
already claimed by the files/window/gpu prototypes (collision
named in the wave commit; renumbering is integration's call, this
lane picked unclaimed numbers instead of adding another claim).

| Service | Number | Request | Reply |
|---|---|---|---|
| stdio-poll | 20 | pid u32 LE + stream u8 (1=out, 2=err) | flags u8 + seq u32 LE + exit i32 LE + chunk <=200 |
| stdin-write | 21 | pid u32 LE + bytes <=200 | written u32 LE |
| stdin-close | 22 | pid u32 LE | empty |
| stdio-wait | 23 | pid u32 LE | flags u8 + exit i32 LE |

Flags: bit0 EOF (stream drained), bit1 EXITED (exit field valid,
-1 = killed by signal). Seq is per-stream, increments per chunk,
so the guest detects loss/reorder instead of corrupting output.
Empty chunk with EOF clear means "nothing yet", never faked bytes.
Wait is nonblocking and reaps only after exit **and** both streams
drained to EOF, so an early wait poll cannot lose output.

## Backpressure (bounded everywhere, no drops)

- Output: bounded queue per stream, 64 chunks x 200B = 12,800B
  max buffered. Reader thread blocks when full, OS pipe fills,
  child blocks on write. Guest polling drains. A child printing
  forever costs capped RAM, not unbounded.
- Stdin: bounded queue, 32 x 200B. Full returns
  `STATUS_BUFFER_TOO_SMALL` (0xC0000023); guest retries. Dispatch
  never blocks on a child that is not reading.
- Caps: 16 children max (`STATUS_INSUFFICIENT_RESOURCES` beyond).
- Fail closed: unknown pid `STATUS_NOT_FOUND`, bad stream /
  malformed / oversize `STATUS_INVALID_PARAMETER` (rejected,
  never truncated), unknown service `STATUS_NOT_IMPLEMENTED`.

## Seat integration (glue, seat owner's files)

1. Create-process spawns with `Stdio::piped()` x3 instead of null
   and hands the `Child` to `StdioRelay::register_child` (returns
   the same pid service 5 already replies with). Allowlist/root
   checks unchanged; this crate never widens what may launch.
2. Dispatch arms `20..=23 => self.stdio.dispatch(service, data)`.
3. Guest side: lxstub/driver poll loop or the `drain()` helper
   here over `lx_direct::call` as transport closure.

## Proof (membrane, container, 2026-12-21)

`bash test-stdio.sh` -> **PASS=6 FAIL=0**, real children:

- Binary stdout incl NUL/0xFF + stderr line relayed
  byte-identical, exit code 7.
- 100,000 bytes through the 12,800B queue: backpressure to the
  child pipe, no deadlock, no loss, pattern alignment checked.
- Stdin round trip through `/bin/cat` incl NUL, close -> EOF.
- Stdin full queue signals `BUFFER_TOO_SMALL`, not drop/buffer.
- Wait before drain keeps child registered; after drain reaps;
  pid then `NOT_FOUND`.
- Fail-closed matrix: unknown pid/service, bad stream, oversize.

## Blockers, honest

- Not wired into lx-direct seat dispatch or create-process spawn
  (other lanes' files; glue steps above). Guest stub has no
  stdio poll commands yet.
- Polling transport: guest must poll per chunk (200B/ring round
  trip). Fine for console output, wrong for bulk; bulk stays
  junctions/SMB. Doorbell lane would cut poll latency, not chunk
  count. Larger chunks need a ring slot format change (v3).
- No TTY/pty: pipes only, so child sees non-tty stdout (buffering
  behavior differs from a console). Console shape is win32k/conhost
  territory, named not faked.
- Exit code -1 for signal death; no NTSTATUS translation table yet.
- PC proof pending: real guest launch -> seat child -> output and
  exit code back in the guest.
