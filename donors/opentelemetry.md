# OpenTelemetry

- URL: https://github.com/open-telemetry
- License: Apache-2.0 spec/SDKs/collector (verified via search 2026-12-13)
- Status: pattern_only
- Mapping: naming/attribute discipline only if external export ever needed; collector/SDK not adopted (weight, network surface) - local Chrome JSON first
- Blocker: collector is a daemon with network export; RustyTree telemetry stays local by default
- Pieces: vendor-neutral traces/metrics/logs APIs+SDKs, OTLP wire protocol, collector receive/process/export pipeline, semantic conventions
- Jobs: telemetry naming/export shape
