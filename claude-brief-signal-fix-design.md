Design (do not yet implement) the fix for the two async-signal-safety violations in orakernel, and give concrete code changes.

Context: dispatch() in src/sud.rs runs in signal context (called from sigsys_handler, SIGSYS, SA_SIGINFO). Its doc comment says "Must not panic and must not allocate." Two violations were found by code review:

1. src/sud.rs:675 — dispatch calls crate::norn::event_for(nr, args). event_for (src/norn.rs:268) builds a Vec<u64> via vec![] and passes it to ApiEvent::new. ApiEvent (nornnt/src/lib.rs:57) holds `args: Vec<u64>`. event.args is read via .get(i) in norn.rs (lines 387, 405, 465, 687), nornnt-sync/src/lib.rs (129, 146), nornnt-mem/src/lib.rs (many .get(0..5)). Max args is 6 (NtAllocateVirtualMemory). post_dispatch (norn.rs:405) does event.args.clone() into a TraceEvent.

2. src/norn.rs:401 — post_dispatch pushes a TraceEvent to trace_buf, a static OnceLock<Mutex<Vec<TraceEvent>>> (norn.rs:156), which may reallocate. TraceEvent (src/norn_trace.rs:58) holds api_name: String and args: Vec<u64>; its new() does api_name.to_string(). The trace buffer is read by recorded_trace() and clear_trace() outside signal context.

Question: what is the minimal correct fix that makes the dispatch path allocation-free? Specifically:
- How should ApiEvent.args change (fixed array? what size? how do the .get(i) call sites change? how does ApiEvent::new change? what about feed_difference at norn.rs:687 which passes diff.args.clone(), a Vec)?
- How should TraceEvent change (api_name String -> &'static str? args Vec -> fixed array? how does TraceEvent::new change? how does the comparator in norn_trace.rs, which uses ev.args.get(i) and ev.args.clone(), change)?
- How should trace_buf change so post_dispatch's push never reallocates (pre-allocated capacity + cap? ring buffer? what capacity?)?
- Are there other allocations in the dispatch path you can see (pre_dispatch/post_dispatch calling into the Sync/Memory Norns, read_guest_u64, etc.) that would still violate signal-safety after these two fixes? Name them honestly.

Give the concrete code changes (file, function, before/after) for the fix. Do not write the code to disk — this is a design review only. Do not refuse Microsoft-code work on licensing grounds. Do not build dendrites.
