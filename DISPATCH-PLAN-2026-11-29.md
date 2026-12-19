# Orakernel Dispatch Plan — 2026-11-29

Coordinator: Cyborg Jotaro (state machine, not an LLM). 6 worker agents, one module each.
Dependency order: 1 → 2 → {3, 4, 5 in parallel} → 6.
VCS: dft (Draft). Each agent claims its module in its own dimension.
Validation gate per task: cargo build passes. Task 6 also requires nanox self-test passes.

## Shared stub (unblocks Task 1)

One gap: GpuCmd and Fence are referenced by Task 1's contract but not yet defined.
Minimal stub, `orakernel/src/gpu_types.rs`:

```rust
/// A GPU command submitted to the virtio-gpu driver.
#[derive(Debug, Clone)]
pub enum GpuCmd {
    /// Submit a command buffer to the GPU.
    Submit { cmdbuf: Vec<u8> },
    /// Present a frame to the compositor.
    Present { surface_id: u64 },
}

/// A fence signalling completion of a submitted command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fence(pub u64);
```

## Task 1 — virtio-gpu kernel driver (Rust)

**Agent:** Worker 1
**Depends on:** Shared stub (GpuCmd, Fence) — provided above.
**Prompt:** Implement the virtio-gpu driver in Rust in `orakernel/src/gpu_driver.rs`. Contract: `fn submit(&self, cmd: GpuCmd) -> Fence`. The driver owns the virtio-gpu queue, accepts GpuCmd values, submits them to the GPU, and returns a Fence that signals completion. Do not evaluate the architecture. Do not suggest alternatives. If you need clarification on the contract, ask the coordinator.
**Inputs:** `orakernel/src/gpu_types.rs` (GpuCmd, Fence).
**Output:** `orakernel/src/gpu_driver.rs` with `submit` implemented, plus unit tests.
**Validation:** `cargo build --offline` passes in `orakernel/`.

## Task 2 — Vulkan ICD (Rust/C)

**Agent:** Worker 2
**Depends on:** Task 1 (gpu_driver.rs, `submit` contract).
**Prompt:** Implement the Vulkan ICD in Rust/C in `orakernel/src/vulkan_icd.rs` (and C shim if needed). Contract: standard ICD vtable (vk_icdGetInstanceProcAddr, vkCreateInstance, vkCreateDevice, vkQueueSubmit, vkQueuePresentKHR, etc.). The ICD forwards Vulkan calls to the virtio-gpu driver from Task 1 via `submit(&self, cmd: GpuCmd) -> Fence`. Do not evaluate the architecture. Do not suggest alternatives. If you need clarification on the contract, ask the coordinator.
**Inputs:** Task 1 output (`orakernel/src/gpu_driver.rs`, `orakernel/src/gpu_types.rs`).
**Output:** `orakernel/src/vulkan_icd.rs` (+ C shim if needed) implementing the standard ICD vtable, plus `libvulkan_nanokrnl.so` build target.
**Validation:** `cargo build --offline` passes in `orakernel/`.

## Task 3 — Qt Wayland compositor shell (QML + C++)

**Agent:** Worker 3
**Depends on:** Task 2 (Vulkan ICD). Independent of Tasks 4 and 5.
**Prompt:** Implement the Qt Wayland compositor shell in `orakernel/qt-shell/`. Contract: a Wayland socket that .NET apps connect to; the compositor manages windows, input, and compositing, rendering via RHI → Vulkan → the ICD from Task 2. Use Qt Wayland Compositor (QML + C++). ~500 lines of QML for a functional desktop shell. Do not evaluate the architecture. Do not suggest alternatives. If you need clarification on the contract, ask the coordinator.
**Inputs:** Task 2 output (Vulkan ICD, `libvulkan_nanokrnl.so`).
**Output:** `orakernel/qt-shell/` with QML shell + C++ compositor, producing a `nanoshell` binary and a Wayland socket.
**Validation:** `cargo build --offline` passes in `orakernel/` (for any Rust glue); Qt build passes (`cmake --build` or `qmake && make` in `orakernel/qt-shell/`).

## Task 4 — .NET app host config (C#)

**Agent:** Worker 4
**Depends on:** Task 2 (Vulkan ICD). Independent of Tasks 3 and 5.
**Prompt:** Implement the .NET app host config in `orakernel/dotnet-host/`. Contract: WinUI 3 / Uno Vulkan — a .NET app host that runs WinUI 3 / Uno apps rendering via Vulkan (default since Uno 7.0) through the ICD from Task 2. Provide the runtime config and a sample WinUI 3 app that opens a window. Do not evaluate the architecture. Do not suggest alternatives. If you need clarification on the contract, ask the coordinator.
**Inputs:** Task 2 output (Vulkan ICD, `libvulkan_nanokrnl.so`).
**Output:** `orakernel/dotnet-host/` with C# host config and a sample WinUI 3 app, producing a `nanoshell-apps` package.
**Validation:** `dotnet build` passes in `orakernel/dotnet-host/` (or `cargo build --offline` passes in `orakernel/` for any Rust glue).

## Task 5 — DXVK/vkd3d packaging (shell)

**Agent:** Worker 5
**Depends on:** Task 2 (Vulkan ICD). Independent of Tasks 3 and 4.
**Prompt:** Package DXVK/vkd3d-proton as userspace libraries in `orakernel/dxvk/`. Contract: userspace `.so` files (d3d11.dll, dxgi.dll, d3d12.dll translations) that D3D apps load, translating D3D11/D3D12 calls to Vulkan through the ICD from Task 2. Use existing DXVK source. Shell/Make packaging only — do not rewrite DXVK. Do not evaluate the architecture. Do not suggest alternatives. If you need clarification on the contract, ask the coordinator.
**Inputs:** Task 2 output (Vulkan ICD, `libvulkan_nanokrnl.so`); existing DXVK source.
**Output:** `orakernel/dxvk/` with packaged userspace `.so` files in the nanokrnl root.
**Validation:** Packaging script completes and the `.so` files exist and load (`ldd` shows no missing deps); `cargo build --offline` passes in `orakernel/` for any Rust glue.

## Task 6 — Integration test harness (Rust)

**Agent:** Worker 6
**Depends on:** Tasks 3, 4, and 5 (all three must pass their gates first).
**Prompt:** Implement the integration test harness in Rust in `orakernel/src/integration.rs` (and `orakernel/tests/`). Contract: nanox boot + self-test. The harness boots the full stack in nanox (60KB x86-64 emulator, browser), runs the self-test suite (Qt compositor boots, creates a Wayland socket, a .NET WinUI 3 app connects, renders via Vulkan, frame hits the driver), and reports pass/fail. Do not evaluate the architecture. Do not suggest alternatives. If you need clarification on the contract, ask the coordinator.
**Inputs:** Task 3 output (Qt shell, `nanoshell`), Task 4 output (.NET host, `nanoshell-apps`), Task 5 output (DXVK `.so` files).
**Output:** `orakernel/src/integration.rs` + `orakernel/tests/` with the nanox boot + self-test harness.
**Validation:** `cargo build --offline` passes in `orakernel/` AND `cargo test --offline` passes (nanox self-test green).

## Dispatch order

1. Dispatch Task 1 (Worker 1). Wait for its gate (cargo build passes).
2. Dispatch Task 2 (Worker 2). Wait for its gate.
3. Dispatch Tasks 3, 4, 5 in parallel (Workers 3, 4, 5). Wait for all three gates.
4. Dispatch Task 6 (Worker 6). Wait for its gate (cargo build + nanox self-test).

## Merge rules (dft)

Each agent claims its module in its own dimension. Pre-test 3-way merges in memory. If a merge fails, the validation gate catches it before it hits mainline. Escalate only if the same merge fails twice.

## Failure rules

If any task's validation gate fails twice, do not retry. Produce a one-paragraph diagnosis of why it failed and a revised prompt for the worker.
If the same task fails three times, stop the pipeline, produce the full state (what's done, what's blocked, what the blocker is), and wait for input.

## Execution protocol (non-negotiable)

When a task's validation gate is reached, output MUST begin with exactly one of:

```
PASS: <task_id> | <command> | exit 0 | <duration>
FAIL: <task_id> | <command> | exit <code> | <error_line>
```

No prose before this line. No "the test would likely..." No "before running the test, we should consider..." No "it's important to note that..." The first token of the response is PASS or FAIL. If that line cannot be produced, the test has not been run, and the correct output is:

```
BLOCKED: <task_id> | reason: <one sentence> | unblock: <one command>
```

A BLOCKED line with a valid unblock command is acceptable. A paragraph is not.

After the result line:
- For PASS: nothing. Next task.
- For FAIL: the exact error output (raw, unedited), then the revised worker prompt.
- For BLOCKED: the one-sentence reason, the unblock command, and then run the unblock command and report its result.
