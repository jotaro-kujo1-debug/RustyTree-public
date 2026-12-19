# Graphics — separate subsystem

Graphics is kept separate from the GUI module (`src/graphics.rs` owns
the backend trait; `src/gui.rs` owns windows and the message loop).
Rationale: window management and frame presentation fail for
different reasons and are tested separately.

## Order of work

1. **Basic GUI output first**: software-rendered frames presented
   through the window backend (`GraphicsBackend::present_frame`,
   RGBA8). This is the only graphics path until a window backend
   exists.
2. **Direct3D API → backend mapping**: D3D9/D3D11 device creation,
   swap-chain presentation (`IDXGISwapChain::Present`), render-target
   and depth-stencil setup, shader compilation. Scope list lives in
   `graphics::D3D_SCOPE`. Each entry is a stub until a backend can
   serve it.
3. **Custom backend as an open option**: a translation backend (e.g.
   Vulkan/wgpu) remains an open design option; no choice is made yet.

## Rule: no performance claims without measurements

No performance claims (frame time, CPU overhead, parity with Wine or
native Windows) may be made without CPU-overhead / frame-time
measurements against established solutions. No such measurements
exist; the graphics module contains no benchmarks and no claims.

## Current status

Stubs only (`present_frame_stub` returns NotImplemented). No backend,
no measurements, no claims.
