# LX GPU probe — read-only PC identity for the seat (membrane)

Plain shape: seat GPU service (`lx-services/gpu/`) answers GTX 1060
identity only when host env carries the real device id — never
guessed, 3GB (1c02) and 6GB (1c03) cards differ. This probe reads
that identity on Mikal's PC and prints it. Read-only: sysfs files,
`lspci -nn`, `vulkaninfo --summary`, `nvidia-smi` query. Writes
nothing, binds nothing, changes no config.

Run on PC (after git pull):

```bash
bash lx-services/gpu-probe/gpu-probe.sh
```

Output: `RT_GPU_DEVICE_ID=xxxx`, `RT_GPU_VRAM_MB=`, `RT_GPU_NAME=`
env lines for the seat, plus identity JSON (bdf, vendor/device/
subsystem/revision, name, VRAM, Vulkan deviceName/vendorID/deviceID/
driver/apiVersion, and whether Vulkan device id agrees with PCI).
Paste output back; seat launch exports the env lines.

Fail closed: no display-class PCI device → dummy note, exit 3,
seat keeps Lavapipe 1414:008c dummy. Vulkan/PCI disagreement is
reported in JSON (`vulkan_device_id_agrees: false`), not hidden.

Tests use fixture data (GTX 1060 3GB sysfs/lspci/vulkaninfo/
nvidia-smi captures + no-GPU fixture), no PC touched:

```bash
python3 lx-services/gpu-probe/test_probe.py
```

Blockers: membrane until run on Mikal's PC — real device id, VRAM,
Vulkan driver/api still unproven there. Host Venus answering is a
separate proof; probe only reads identity.
