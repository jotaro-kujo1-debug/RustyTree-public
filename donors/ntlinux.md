# ntlinux

- URL: https://github.com/nikitasadoviy-wq/ntlinux
- License: GPL-3.0
- Status: pattern_only
- Mapping: Norn driver-classification evidence only; no kernel driver execution, heart stays truth
- Blocker: analysis stage only, executes no drivers; GPL code never copied; kernel-mode execution goal refused host-side
- Pieces: ntinspect PE/.sys static analysis: imports/exports/relocs/strings/driver profile, NT kernel API import classification, .pdata runtime functions, Capstone disasm, CALL/IAT resolution
- Jobs: driver classification evidence shape, PE import/dependency closure analysis shape
