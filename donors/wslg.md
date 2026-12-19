# WSLg

- URL: https://learn.microsoft.com/en-us/windows/wsl/opensource
- License: MIT (microsoft/wslg)
- Status: pattern_only
- Mapping: secondary shell only; main shell apps stay native Wayland via membrane/avgpu
- Blocker: reverse direction (Linux GUI on Windows); Tiny10 has no RDP/TermService, WGC dropped
- Pieces: Weston compositor with RDP backend, RAIL/VAIL app remoting, clipboard, audio in/out, per-monitor DPI
- Jobs: secondary-shell window remoting shape, clipboard/audio/DPI door patterns
