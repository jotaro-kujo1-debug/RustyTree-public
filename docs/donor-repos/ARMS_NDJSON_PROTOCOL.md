# Arms protocol: unix socket grant TTL PID / named pipe NDJSON
Pattern from tieline/1 (MIT/Apache-2.0, carded) applied to
NanoKernel paired subsystem arms. Original design, no code.
Relevance: Windows apps main Linux shell, active heart.

## Transport
- Linux arm: AF_UNIX stream, dir 0700, socket 0600 under
  $XDG_RUNTIME_DIR/rustytree/<arm>-<pid>.sock
- Windows/heart arm: named pipe \\.\pipe\rustytree-<arm>-<pid>
  (heart side) bridged by broker; raw HANDLEs never cross.
- Frame: one UTF-8 JSON line, \n terminated, 256KiB bound,
  oversize = close + journal. No partial-frame execution.

## Auth / grants
- SO_PEERCRED (Linux) / pipe client PID+session (Windows)
  checked every connect; PID binding in grant.
- GrantTable per resource/door: {door_id, mode RO|RW,
  pid, uid/sid, expiry_ttl, token_hash} constant-time
  token compare. Expired/revoked = synchronous escalation
  to heart truth, never cached-answer reuse.
- Consent yes 30s, revalidation 30s separate, safe-word
  stop <=50ms (numeric contract, mechanism only).

## Messages
Request  {"id":N,"op":"door","door":"<exact-key>",
          "epoch":"<heart-epoch>","cursor":C,
          "max_bytes":B,"token":"...","params":{}}
Response {"id":N,"ok":true,"data":{},"cursor":C2,
          "truncated":false,"epoch":"..."}
Event    {"event":"knock|invalidate|demote","seq":S,
          "cursor":C,"data":{}}
- Cursor deltas only, never full history resend.
- wait/push events, in-flight cancel by id.
- Epoch mismatch = refuse + revalidate vs heart oracle.
- State-changing ops journal-before-signal; idempotency
  key = id+epoch+door hash; replay = same answer or refuse.

## Falsifiers
Grant without PID/TTL, frame >bound executed, epoch-less
answer served, shared object signalled pre-journal,
raw HANDLE in frame: all defects, demote door.
