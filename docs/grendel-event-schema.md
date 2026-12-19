# Grendel Event Schema — Norn/Grendel Staging Harness

Design artifact from the Norn/Grendel architecture discussion (2026-12-01).
The first concrete artifact for the staging harness: the struct a single Grendel is,
and the stream format the pack gets delivered in. Everything else (the Norn's input
layer, the drive response, the genome update) hangs off this.

## Core: The Grendel

```rust
struct Grendel {
    id: u64,
    t_offset: f64,            // seconds from pack start (the clock)
    kind: GrendelKind,
    target: Target,
    payload: Payload,
    depends_on: Vec<u64>,     // must land before this one
    reversible: bool,
}

enum GrendelKind {
    FileWrite,
    FileDelete,
    ApiChange,
    RegistryWrite,
    ServiceStart,
    ServiceStop,
    DriverLoad,
    DriverUnload,
    HidDeviceAdded,
    HidDeviceRemoved,
}

struct Target {
    path: Option<String>,         // C:\Windows\System32\...
    module: Option<String>,       // kernel32.dll, svchost.exe
    device: Option<DeviceId>,     // for HID events
}

struct Payload {
    before: Option<[u8; 32]>,    // SHA-256 of pre-state
    after: Option<[u8; 32]>,     // SHA-256 of post-state
    api_sig: Option<String>,     // new/changed function signature
    device_pattern: Option<DevicePattern>,
}

struct DevicePattern {
    vendor_id: u16,
    product_id: u16,
    report_rate_hz: u16,
    report_size: u8,
    button_count: u8,
    axes: u8,
}
```

## The Pack

```rust
struct GrendelPack {
    id: String,              // "KB5040386"
    source: PackSource,
    total: usize,
    duration: f64,           // total seconds the pack spans
    grendels: Vec<Grendel>,  // topologically sorted
}

enum PackSource {
    WindowsUpdate,
    Manual,
    StagingReplay,           // synthetic, from historical log
}
```

## The Sensory Stream (separate from the Grendel stream)

```rust
struct SensoryEvent {
    t: f64,
    kind: SensoryKind,
    data: SensoryData,
}

enum SensoryKind {
    HidReport,          // raw HID report (mouse, keyboard, etc.)
    ScreenFrame,        // downsampled frame hash
    AudioLevel,
    SystemLoad,
}

enum SensoryData {
    Hid { device: DeviceId, report: Vec<u8> },
    Frame { hash: [u8; 32] },
    Audio { level: f32 },
    Load { cpu: f32, mem: f32 },
}
```

The Norn's input layer reads **both streams in parallel**. The Grendel stream is "what's
happening to the system." The sensory stream is "what the world looks and sounds like."
Prediction error is computed against both.

## Timing Model

`duration` is the key field. A real Windows Update servicing pass takes **3–15 minutes**.
Each Grendel's `t_offset` is its position in that window. For staging replays, extract the
actual timestamps from the servicing log (`C:\Windows\Logs\DISM\dism.log` or the CBS log).
For synthetic packs, synthesize:

- File writes: 0.5–2s apart (real I/O cadence)
- Service restarts: 5–10s after the file they depend on
- Driver loads: 2–5s after the driver file write
- HID device add: 1–3s after the driver load

This is what gives the Norn's "sustained vs transient" distinction something to bite on.
A single `FileWrite` at `t=0.0` is transient — one spike, error decays. A `DriverLoad` at
`t=3.2` followed by `HidDeviceAdded` at `t=5.1` is a **sustained pattern** — the Norn's
error doesn't resolve until it learns "driver load → new device → new input stream."

## Delta Parsing (the "how do you actually build the pack" part)

```
Windows Update CAB
    ↓
Extract .mum files (XML manifests)
    ↓
Parse <component> elements:
    - name, publicKeyToken, version
    - <dependency> elements → edges in the graph
    ↓
Topological sort → Grendel ordering
    ↓
For each component, map to GrendelKind:
    - .dll/.exe file → FileWrite (target.path, payload.before/after)
    - .sys file → DriverLoad
    - .inf with [Install] section → ServiceStart
    - .mof with WMI class change → ApiChange
    - .inf with [Install.HW] section → HidDeviceAdded
    ↓
Assign t_offset from servicing log (or synthesize)
    ↓
GrendelPack
```

The `.mum` format is the dependency graph. Each `<component>` has a `<dependency>` list.
That's your topological sort input. No simulation framework needed — it's a CAB extraction
+ XML parse + topo sort + a timer.

## The Cursor Mechanism (concrete)

No "cursor moved" event. The Norn's input layer subscribes to the **raw HID report stream**
(via a minifilter on the mouse driver, or in staging, a replayed capture of raw reports).
The Norn's learned model of "normal" is:

- Report rate: ~125 Hz (8ms interval)
- Delta magnitude: typically 1–50 units per report
- Direction changes: ~2–5 per second during active use, ~0.1 during idle

Prediction error = deviation from the learned distribution. A user actively working produces
a different jerk spectrum than idle fidgeting. The Norn doesn't get a "cursor velocity"
scalar — it gets the raw deltas and the network learns the distribution itself. Same as it
learns what a mouse *is* from raw HID reports. No abstraction layer.

## What This Gives You

| Problem | Solved by |
|---------|-----------|
| "How do you parse a delta?" | `.mum` XML → topo sort → Grendel list |
| "What's the timing model?" | `t_offset` per Grendel, `duration` per pack |
| "What does 'the Norn watches' mean?" | Two input streams: Grendel stream + Sensory stream |
| "How does the cursor work?" | Raw HID reports, no explicit "moved" event, prediction error against learned distribution |
| "How does a new device show up?" | `HidDeviceAdded` Grendel + sustained sensory error (no existing pattern matches the new report stream) |

The first thing to build is the `.mum` parser + topo sort. That's maybe 200 lines of Rust.
Everything else is a timer and a ring buffer.

## Gotcha: The .mum Format Isn't One Thing (2026-12-01)

- **Windows 7 and earlier** (package-based servicing): one `.mum` per package,
  `<assembly>` + `<file>` elements. Straightforward.
- **Windows 10/11** (component-based servicing, CBS): `.mum` files per component with
  `<component>` + `<dependency>` elements. This is the one you want.
- **Delta updates** (the common case since ~2016): the `.mum` describes the *target* state,
  not the diff. The actual delta is in a separate `.cab` with a proprietary delta format
  (not just "here's the new file"). To get `payload.before` you have to hash the
  currently-installed file. To get `payload.after` you have to *apply* the delta in a
  sandbox and hash the result.

So the parser is: CAB extract → XML parse → topo sort → **for each file in the delta,
hash current state (before) and apply-in-sandbox (after)**. That last step is not "just a
parser" — it's a mini-servicing-stack. Shortcut for staging: use full-component CABs
(which ship occasionally, and which you can also synthesize by just copying the target
file). For real-world replay you'll hit the delta format.

The topo sort part is genuinely 200 lines. The delta-apply-and-hash part is where the
first weekend goes.
