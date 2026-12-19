# ntsync

- URL: https://docs.kernel.org/userspace-api/ntsync.html
- License: GPL-2.0 kernel driver; uAPI documented
- Status: pattern_only
- Mapping: membrane sync backend
- Blocker: needs host kernel support; container has no /dev/ntsync proof yet
- Pieces: /dev/ntsync char device, semaphore/mutex/event ioctls, wait-any/wait-all semantics
- Jobs: NT sync semantics at membrane speed, synchronous heart escalation event
