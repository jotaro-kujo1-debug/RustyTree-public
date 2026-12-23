# lx-bench — ring service latency/throughput

Plain words: this measures how long each seat service takes to
answer over the shared-memory ring, and how many answers per
second one client gets. Real ring, real seat — security gate,
norn cache, NK registry/object brain, window/file/GPU services
all in the path. Every timed reply is checked for the right
status and payload, so a fast-but-wrong path cannot pass.

## Run

```bash
bash lx-services/bench/run.sh          # n=20000 per service
bash lx-services/bench/run.sh 5000     # smaller
bash lx-services/bench/test-bench.sh   # smoke, PASS/FAIL count
```

## Numbers (container, 2026-12-21, n=20000, warmup 1000)

Single client (ring contract is SPSC), host threads both ends,
hot spin path. Membrane: seat-side cost only. The guest crossing
(ivshmem BAR + driver poll/MSI) is unmeasured until PC guest
load — do not quote these as guest numbers.

| service | calls/op | p50 ns | mean ns | p95 ns | p99 ns | ops/sec | MB/sec |
|---|---|---|---|---|---|---|---|
| reg-query-hot | 1 | 1973 | 2192 | 2134 | 6610 | 440147 | - |
| reg-query-miss | 1 | 2524 | 4073 | 2704 | 14121 | 240922 | - |
| reg-set | 1 | 1943 | 2496 | 2905 | 10025 | 389654 | - |
| event-wait-signaled | 1 | 1693 | 3156 | 1793 | 5849 | 309959 | - |
| event-signal-idempotent | 1 | 1702 | 3317 | 1813 | 5848 | 294142 | - |
| gpu-query-adapter | 1 | 1452 | 1678 | 1613 | 5538 | 567575 | 95.4 |
| gpu-get-capsets | 1 | 1452 | 2870 | 1592 | 5448 | 337592 | - |
| window-post+get | 2 | 2674 | 4561 | 5057 | 7862 | 215179 | 10.3 |
| window-get-empty | 1 | 1251 | 1552 | 1923 | 5789 | 614149 | - |
| file-read-200B | 1 | 3495 | 5164 | 4207 | 10726 | 191137 | 38.2 |
| file-write-228B | 1 | 3936 | 5465 | 4086 | 11448 | 180589 | 41.2 |
| unknown-service | 1 | 1071 | 2638 | 1202 | 4857 | 368617 | - |
| reverse-nt-version | 1 | 11297 | 12347 | 13881 | 41402 | 80512 | - |
| baseline-dispatch-inprocess | 1 | 491 | 596 | 561 | 2734 | 1499659 | - |
| baseline-unix-socket-echo-16B | 1 | 9584 | 10435 | 11177 | 24777 | 95149 | 1.5 |

Caveat on mean/max/ops: this container has a shared CPU quota
and parallel lanes were running; both full runs hit ~25 ms
throttle stalls (max column in raw output), which drag mean and
ops/sec down. p50/p95 were stable across runs (smoke n=2000:
reg-query-hot p50 1382 ns, socket echo p50 10005 ns). Re-run on
an idle box / Mikal's PC for clean throughput.

## What the numbers say

- Ring round trip ≈ 1.1–2.0 µs p50 for state services, versus
  9.6 µs for the Unix socket echo it replaced (~5–6x), and
  0.49 µs for in-process dispatch with no ring/thread. Ring +
  thread wake is roughly 1–1.5 µs of the total.
- Fail-closed is the cheapest path: unknown service 1.07 µs p50.
- File chunks are slot-bound: 200 B read 3.5 µs / 38 MB/s,
  228 B write 3.9 µs / 41 MB/s. Control/save files only; bulk
  stays on junctions/SMB, as designed.
- Reverse channel is the slow leg: 11.3 µs p50.
  `serve_reverse` has no spin phase (futex sleep immediately),
  unlike the forward seat/client pair. Named fix for the
  lx-direct owner: mirror the bounded spin there. Not edited
  here (bench lane owns only this directory).
- reg-query-hot is the norn provisional path after promotion;
  reg-query-miss is seat truth. Hot is faster, and mutation
  invalidation is covered by lx-direct's own tests.

## Files

- `src/main.rs` — bench harness, depends on real `lx-direct`
- `run.sh` — full run, `test-bench.sh` — smoke (PASS=17)
- Output: markdown table + `BENCH <service> p50_ns=...` lines,
  `BENCH PASS` only when all 21 correctness checks held
