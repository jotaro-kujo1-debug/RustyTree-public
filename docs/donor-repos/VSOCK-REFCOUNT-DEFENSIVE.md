# vsock refcount — defensive pattern only

No exploit, no kernel touching. Container has no /dev/kvm or
/dev/vhost-vsock; no vsock byte proven here (heart_transport.py).
Defensive rules for membraned/heart/NK transport when vsock lands:
- One owner per socket/connection; refcount via Arc/file descriptor
  ownership, close exactly once, shutdown before close on teardown.
- Hold reference across async callback/queue delivery; never use
  connection after peer disconnect/epoch change; generation tag on
  every message, stale generation dropped.
- Bounded queues, backpressure, timeouts; disconnect = fail closed,
  fall back TCP only in auto mode with reason, strict vsock refuses.
- Validate CID/port/peer identity, length-prefix bounds before alloc,
  no trusting guest-supplied counts (hostile-memory validation).
- Reconnect creates new generation; old handles never reused as
  authority. Norns cache knowledge, not connection authority.
