# dxgkrnl.elf — the .elf bouncer

The hands. The `.sys` stub is the body, SUD is the brain, and this `.elf`
is the part that goes out and does GPU work.

Data flow:

```
Windows DLLs -> SUD -> dxgkrnl.sys STUB (dxgkrnl-stub) -> SUD (decides + routes)
    -> dxgkrnl.elf (this crate) -> DXVK (D3D->Vulkan) -> Vulkan/Mesa/DRM -> GPU
    -> present lands on Wayland
```

The norn is **not** a layer here. It is oracle-only (an optional advisor
for the learned cache). SUD does the deciding and routing. This crate does
the executing.

## What the .elf does

1. **Speaks D3DKMT.** It implements the miniport DDI table (the 4-function
   DOD minimum and the 13-function full-WDDM set, plus the core path:
   QueryAdapterInfo, CreateDevice, CreateContext, CreateAllocation,
   BuildPagingBuffer, Render, Patch, SubmitCommand, SubmitCommandVirtual,
   Present, PresentDisplayOnly, SetVidPnSourceAddress, CommitVidPn,
   CreateCpuEvent, SignalMonitoredFence, QueryCurrentFence). The table is
   the same function-pointer-table shape as `dxgkrnl-stub`'s `DdiTable`,
   but the handlers here are real: they create adapters/devices/contexts/
   allocations, enqueue work, and present. dxgkrnl NULL-checks before
   calling, so unimplemented slots are tolerated.
2. **Routes to a graphics backend.** The `GraphicsBackend` trait is the
   routing contract. `SoftwareBackend` is the working, testable backend
   (render is recorded, present hands pixels to the `PresentSink`).
   `VulkanBackend` dlopens `libvulkan.so.1` and tries to bring up a real
   Vulkan device + `VkFence` as the completion signal source. When there
   is no Vulkan device (this container has a loader but no ICD — the
   lavapipe that worked on 2026-11-26 is gone after the VM replacement),
   it returns a `VulkanError` with the exact reason (here:
   `vkCreateInstance` rc=-9, `VK_ERROR_INCOMPATIBLE_DRIVER`) and the
   engine falls back to the software completion engine. DXVK itself is the user-mode D3D
   driver (its `d3d11.dll`/`dxgi.dll` are loaded by the Windows app via
   the PE loader); the `.elf` is the kernel side that DXVK's D3DKMT
   calls land on. The `.elf` does not load DXVK's Windows DLLs.
3. **Emulates the interrupt → DPC → fence-signal loop.** This is the
   hardest part and the single biggest risk (from the DDI review).
   Submit/Render/Present are fire-and-forget; completion comes later.
   The `CompletionEngine` runs the whole loop: a submitted packet is
   completed in FIFO order, the fence value advances, an interrupt is
   raised (`DxgkCbNotifyInterrupt`), the DPC runs (`DxgkDdiDpcRoutine`),
   and the fence is signaled (`DxgkCbSignalEvent`), which releases the
   CPU waiters. Ordering is enforced (interrupt before DPC before
   signal) and recorded, so tests can assert it. No lost wakeups: the
   fence value is the single source of truth, guarded by a `Mutex`, and
   waiters use the standard predicate-check + `Condvar` pattern (check
   the value under the lock, only wait if it has not reached the target,
   re-check after waking). A `TdrWatchdog` reports a stalled fence; TDR
   recovery is unwired in LiberNT's dxgkrnl, so the watchdog only
   reports — it cannot recover.
4. **Presents on Wayland.** `PresentSink` is the present target. The
   crate defines the trait; the orakernel integration wires
   `wayland::present_bitmap` as the sink (the crate cannot depend on the
   orakernel lib — that would be circular). `RecordingSink` (tests)
   captures every present call so tests can assert the exact pixel bytes
   landed. Present copies the allocation's BGRA pixels to the sink.

## What is NOT done here

- **No real Vulkan device in this container.** `VulkanBackend` is real
  code (dlopen + instance + device enum + fence), but it reports
  unavailable here because there is no ICD. The fence loop is proven
  by the software completion engine, which drives the same
  interrupt → DPC → signal chain. On the user's box (GTX 1060 + a real
  Vulkan ICD), the `VulkanBackend` becomes the completion source.
- **WDK byte-exactness.** The `wdk` module defines the `DXGKARG_*`
  structs from the WDK DDI spec. `d3dkmddi.h` is NOT in the checkout,
  so byte-exactness against the real header is a verification step, not
  something this crate can prove. The core logic takes typed Rust args;
  the `wdk` layer is only the translation from a raw struct pointer.
  Do not trust the WDK layouts against a real `.sys` until they are
  checked against `d3dkmddi.h`.
- **No DXVK DLL loading.** The `.elf` does not load DXVK's Windows
  DLLs (`d3d11.dll`/`dxgi.dll` are PE files, loaded by the app via the
  PE loader). Loading them is blocked upstream on the
  `NtApphelpCacheControl` (SSN 0x4c) shim gap (see dxvk-test/RESULTS.md).
  That is a separate lane.
- **No TDR recovery.** The watchdog reports a stall; recovery is unwired
  (LiberNT vidsch.c:1997). The `.elf` must not let the fence stall in
  the first place.

## Tests

`cargo test` in this crate: **25/25 pass.** The fence loop is proven by
real runs: in-order completion, no lost wakeups (both directions), the
interrupt → DPC → signal ordering, present landing the exact pixels,
the full submit → present → fence path, the TDR watchdog reporting a
stall (and not recovering), and the Vulkan backend reporting its failure
honestly with the engine falling back to software. See `cargo test` output.
