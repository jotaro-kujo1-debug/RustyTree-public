# WinBoat

- URL: https://github.com/winboat-org/winboat
- License: MIT
- Status: pattern_only
- Mapping: secondary shell only; Linux main shell, Wine membrane and avgpu stay primary, Norns decide escalation, Tiny10 heart stays truth
- Blocker: beta; makes full Windows VM primary, contrary to canonical shape; Tiny10 has no RDP/TermService/RemoteApp; privileged container, NET_ADMIN, whole-home share, default credentials, cert-ignore and password-in-argv refused; needs KVM, Docker/Podman, FreeRDP 3
- Pieces: Electron setup/dashboard over dockur/windows Docker/Podman compose, Go guest server: apps/health/version/metrics/RDP status/icon, loopback bearer auth, FreeRDP RemoteApp individual windows or full desktop, sound/mic/scale/multimon/smartcard, QMP control, USB passthrough, home shared into guest, OEM guest-agent seeding
- Jobs: secondary-shell install/launcher UX shape, heart app discovery and health/metrics shape, fallback individual-window remoting shape
