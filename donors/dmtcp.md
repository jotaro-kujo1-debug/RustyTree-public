# DMTCP

- URL: https://github.com/dmtcp/dmtcp
- License: LGPL-3.0-or-later (some Apache-2.0 parts)
- Status: pattern_only
- Mapping: Pacer coordinator pattern only
- Blocker: Linux user binaries; interposition fragile Wine/GPU; pattern only
- Pieces: coordinator tells clients checkpoint, LD_PRELOAD interposition, no kernel module, dmtcp_launch/command/restart, plugins dmtcp_checkpoint
- Jobs: cooperative checkpoint coordinator pattern, distributed continuation shape
