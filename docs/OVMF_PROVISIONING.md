# NK UEFI boot lane — reuse the upstream harness

## Decision

Do not build a second firmware manager or QEMU boot harness in RustyTree. The upstream NK project already owns the complete UEFI boot path:

- Repository: https://github.com/jgarzik/nk
- Verified upstream commit: `d629c20b38ddab86c138699ca2a3c8fb646415df`
- Boot contract: `doc/BOOT.md`
- Image construction: `tools/mkesp.py`
- QEMU boot/judging: `tools/boot_test.py`
- Canonical smoke target: `make check`

At the verified commit, `doc/BOOT.md` specifies the removable-media fallback path `\\EFI\\BOOT\\BOOTX64.EFI` (nkload) and `\\NK\\nkkrnl.exe` (kernel). `tools/mkesp.py` builds that FAT ESP. `tools/boot_test.py` attaches it to QEMU q35 using OVMF CODE/VARS pflash, copies the VARS template to a per-scenario writable `vars.fd`, captures serial output, and judges the boot result. No NVRAM boot entry is required for this fallback path.

## OVMF provisioning

The upstream harness currently expects these Ubuntu/Debian x86_64 package paths:

- `/usr/share/OVMF/OVMF_CODE_4M.fd`
- `/usr/share/OVMF/OVMF_VARS_4M.fd`

Install the distro packages (do not download or build firmware manually):

```sh
sudo apt-get update
sudo apt-get install -y ovmf qemu-system-x86 mtools dosfstools
```

The upstream boot harness already makes a writable VARS copy per scenario. Do not create a shared writable VARS file or patch the NK boot harness to add a duplicate firmware path.

## RustyTree entry point

With the upstream NK repository checked out at `../nk`:

```sh
bash tools/run-nk-uefi-smoke.sh
```

Or point it at another checkout:

```sh
NK_SOURCE=/path/to/nk bash tools/run-nk-uefi-smoke.sh
```

The wrapper validates the exact firmware files and QEMU binary, records the NK commit, then delegates to `KEEP=1 make -C "$NK_SOURCE" check`. NK remains responsible for building its loader/kernel, constructing the ESP, launching QEMU, and interpreting the serial transcript. The resulting logs remain under the NK checkout's `target/qemu/`.

## Evidence already available

Upstream commit `d629c20b38ddab86c138699ca2a3c8fb646415df` has successful GitHub Actions CI run [49187245267](https://github.com/jgarzik/nk/actions/runs/49187245267). The run's `check-x64`, `boot-x64 (1)`, `boot-x64 (2)`, `boot-x64 (3)`, `boot-x64 (4)`, and `gate-arm` jobs all completed successfully. The four x86_64 boot shards use the upstream OVMF/QEMU harness. This is evidence that upstream NK boots in its own CI environment; it is not evidence that RustyTree has launched NK in Jotaro's environment or connected its adapter to a live NK guest.

## Acceptance boundary

1. Run the wrapper in the actual RustyTree/Jotaro environment and attach its exact NK commit, command, and `target/qemu/x86_64/serial.log` evidence.
2. Require the boot judge's PASS result; distinguish firmware-hang retries from NK bugchecks.
3. Only after standalone NK boot is reproduced locally should the RustyTree NK adapter/VM-aware Norn transport be connected to that guest.
4. Keep adapter unit tests and live NK boot as separate test tiers. A passing adapter suite is not a guest boot; upstream CI is not a local RustyTree integration result.
