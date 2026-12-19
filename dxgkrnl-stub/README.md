# dxgkrnl-stub

The dxgkrnl.sys STUB (the body) for RustyTree. Thin by design: PCI ID,
DriverEntry, and DDI entry points as shells that forward to the norn
(.brn, the brain). This crate does NO GPU work.

## Data flow

```
Windows DLLs -> SUD -> dxgkrnl.sys STUB -> norn (.brn) -> dxgkrnl.elf
  -> DXVK -> Vulkan -> GPU
```

SUD traps strays (anything bypassing the norn -> elf path).

## Layers

- `.sys` (this crate, the body): PCI ID, `DriverEntry`, DDI shells.
- `.brn` (the norn, the brain): DDI logic, fault reactions, VidMm policy.
  Learns via a fixed-step Hebbian weight table (`WeightTable`).
- `.elf` (the hands, NOT here): executes GPU work via DXVK.
- SUD (immune system): fixed boundary, traps strays.

## The miniport contract

One WDK function-pointer table (`DRIVER_INITIALIZATION_DATA` /
`KMDDOD_INITIALIZATION_DATA`), copied at registration, NULL-tolerant.
DOD (display-only) needs 4 functions; full WDDM needs 13. The table is
`DdiTable` (`new_dod()` / `new_full()`). Every shell forwards to the norn
registered for the device handle; no norn attached returns
`STATUS_NOT_IMPLEMENTED` (fail loudly, not silently).

## The compile (learning)

The weight table IS the compile. One integer per (situation, response).
Success: +1. Failure: -1. Clamped to [0, 100]. Decision: highest weight.
Caching a weight is compiling. Next boot is a relink, not a recompile.

## Biggest risk

The interrupt -> DPC -> fence-signal completion loop. Submit/Render/
Present are fire-and-forget; completion comes later via
`DxgkCbNotifyInterrupt` -> DPC -> `DxgkCbSignalEvent`. `signal_fence`
models that half. The .elf must emulate the whole loop from a Vulkan
fence with correct ordering and no lost wakeups, or the scheduler stalls
and TDR fires — and TDR recovery is unwired in LiberNT's dxgkrnl.

## What is NOT built here

- The `.elf` bouncer and DXVK wiring.
- Real VidMm policy (the norn's weight table is the seed, not the policy).
- Byte-exact WDK `d3dkmddi.h` arg structs (the DDI args pointer is opaque
  in the stub; the .elf interprets it).
- Real hardware probing (the PCI ID is a placeholder stub ID).

## Build / test

```
cargo check -p dxgkrnl-stub
cargo test -p dxgkrnl-stub
```
