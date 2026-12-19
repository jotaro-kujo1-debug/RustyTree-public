# Perfetto (google/perfetto)

- URL: https://github.com/google/perfetto
- License: Apache-2.0 (verified README/LICENSE via search 2026-12-13)
- Status: pattern_only
- Mapping: Chrome JSON exporter norn-fix/trace_export.py (original, flag-gated, Perfetto-UI-ingestible); no Perfetto code/dependency, native protobuf SDK deferred
- Blocker: Linux app tracing support reduced vs Android/Chromium; daemon/SDK weight not justified yet
- Pieces: trace recording/visualization/analysis, Android+Chromium default, ingests Chrome JSON, perf, pprof, systrace; trace_processor SQL over traces, protobuf trace format, per-producer sharded ring buffers
- Jobs: optional trace export format
