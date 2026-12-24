#!/usr/bin/env python3
"""NET-to-.NET sandwich channel, membrane only, established=false.

Relevance plain: joins host-side Mono/.NET to guest-side genuine .NET
authority so managed apps, registry/profile truth, and UE-V packages
cross one channel instead of three separate stubs. That moves
RustyTree toward Windows apps running native-like on Linux, one root.

Shape (Mikal): RAIL + guest-side .NET + host-side .NET. Host asks,
guest answers, never flipped. Mono is the inner managed house on the
Linux/WSL side; genuine .NET in guest Windows is authority for Mono
holes (WPF/WCF/registry/profile). Nested WSL2 kernel is writer for
shared state; this channel carries the asks, it is not the writer.

Glue, not a new candidate: frame bytes are the nested-wsl-bridge
record exactly (magic RTNW, ver, kind, session u16, seq u64,
payload_len u32, payload, FNV-1a checksum, 64KiB cap). New kinds:
  4 registry ask        host -> guest
  5 registry answer     guest -> host
  6 UE-V apply          host -> guest (payload = settings package)
  7 UE-V capture        guest -> host (payload = captured package;
                        empty-payload kind 7 host -> guest = capture ask)
  8 callback invocation guest -> host (managed event -> Mono delegate,
                        the mono-split reverse-callback shape)
  9 callback result     host -> guest
Payload fields (kinds 4/5/8/9): first byte op/status, then fields,
each u16-LE length + UTF-8 bytes. Registry value kinds sz/dword/
binary (binary as hex), same vocabulary as dotnet-talk/Agent.cs.
UE-V package bytes are dotnet-talk's deterministic
"name|type|value\\n" lines, carried raw.

Session binding: endpoint is bound to one session; drift, torn,
checksum, oversize, replayed/out-of-order seq, and malformed payload
refuse whole, nothing written. Guest-authority side here is a
LABELLED STUB (in-memory dict). It is not genuine guest .NET, not
Wine, not a PC run. C# twin: lx-services/mono-split/SandwichChannel.cs
must match the golden frames in test_dotnet_sandwich.py byte-exact.
"""
import struct

from nested_wsl_bridge import (
    KIND_CALLBACK, KIND_CALLBACK_RESULT, KIND_REG_ANSWER, KIND_REG_ASK,
    KIND_UEV_APPLY, KIND_UEV_CAPTURE, MAX_PAYLOAD, decode, encode,
)

OP_QUERY, OP_SET, OP_DELETE = 1, 2, 3
ST_OK, ST_NOT_FOUND, ST_REFUSED = 0, 1, 2
VALUE_KINDS = ("sz", "dword", "binary")
UEV_KEY = "Software\\RustyTree\\UevTalkTest"
MAX_FIELD = 8192


def pack_fields(fields):
    out = b""
    for f in fields:
        b = f.encode("utf-8") if isinstance(f, str) else bytes(f)
        if len(b) > MAX_FIELD:
            raise ValueError("field too large")
        out += struct.pack("<H", len(b)) + b
    return out


def unpack_fields(buf, offset=0):
    fields, pos = [], offset
    while pos < len(buf):
        if pos + 2 > len(buf):
            raise ValueError("torn field header")
        (n,) = struct.unpack_from("<H", buf, pos)
        pos += 2
        if n > MAX_FIELD or pos + n > len(buf):
            raise ValueError("torn field body")
        fields.append(buf[pos:pos + n].decode("utf-8"))
        pos += n
    return fields


def _check_value(kind, value):
    if kind not in VALUE_KINDS:
        raise ValueError("bad value kind")
    if kind == "dword":
        int(value)  # raises on garbage
    if kind == "binary":
        if len(value) % 2:
            raise ValueError("odd binary hex")
        bytes.fromhex(value)


def registry_ask_payload(op, key, name, kind="", value=""):
    if op not in (OP_QUERY, OP_SET, OP_DELETE):
        raise ValueError("bad registry op")
    if op == OP_SET:
        _check_value(kind, value)
    return bytes([op]) + pack_fields([key, name, kind, value])


def registry_answer_payload(status, kind="", value=""):
    return bytes([status]) + pack_fields([kind, value])


def callback_payload(callback_id, method, arg):
    return pack_fields([callback_id, method, arg])


def callback_result_payload(status, result):
    return bytes([status]) + pack_fields([result])


def parse_uev_package(pkg: bytes):
    """Parse whole package or raise; caller writes only on success."""
    if len(pkg) > MAX_PAYLOAD:
        raise ValueError("package too large")
    entries = []
    seen = set()
    for line in pkg.decode("utf-8").split("\n"):
        if not line:
            continue
        parts = line.split("|", 2)
        if len(parts) != 3 or not parts[0] or parts[0] in seen:
            raise ValueError("malformed uev line")
        _check_value(parts[1], parts[2])
        seen.add(parts[0])
        entries.append((parts[0], parts[1], parts[2]))
    if not entries:
        raise ValueError("empty uev package")
    return entries


def build_uev_package(entries) -> bytes:
    return "".join(f"{n}|{t}|{v}\n" for n, t, v in entries).encode("utf-8")


class _BoundEndpoint:
    established = False
    label = "stub"

    def __init__(self, session):
        self.session = session
        self.last_seq = 0
        self.refused = 0

    def _validate(self, raw, allowed_kinds):
        try:
            kind, session, seq, payload = decode(raw)
            if session != self.session:
                raise ValueError("session drift")
            if kind not in allowed_kinds:
                raise ValueError("bad kind for endpoint")
            if seq <= self.last_seq:
                raise ValueError("seq replay/out-of-order")
        except ValueError:
            self.refused += 1
            raise
        return kind, seq, payload

    def _commit_seq(self, seq):
        self.last_seq = seq


class GuestAuthorityStub(_BoundEndpoint):
    """LABELLED STUB for genuine guest .NET authority. In-memory only."""

    label = "guest-authority-stub (not genuine .NET)"

    def __init__(self, session):
        super().__init__(session)
        self.registry = {}   # (key, name) -> (kind, value)
        self.uev_entries = []

    def handle(self, raw: bytes) -> bytes:
        kind, seq, payload = self._validate(
            raw, (KIND_REG_ASK, KIND_UEV_APPLY, KIND_UEV_CAPTURE))
        try:
            if kind == KIND_REG_ASK:
                answer = self._registry(payload)
                self._commit_seq(seq)
                return encode(KIND_REG_ANSWER, self.session, seq, answer)
            if kind == KIND_UEV_APPLY:
                entries = parse_uev_package(payload)  # whole or nothing
                self.uev_entries = entries
                for name, vkind, value in entries:
                    self.registry[(UEV_KEY, name)] = (vkind, value)
                self._commit_seq(seq)
                return encode(KIND_UEV_CAPTURE, self.session, seq,
                              build_uev_package(self.uev_entries))
            # capture ask: empty payload only
            if payload:
                raise ValueError("capture ask must be empty")
            self._commit_seq(seq)
            return encode(KIND_UEV_CAPTURE, self.session, seq,
                          build_uev_package(self.uev_entries))
        except ValueError:
            self.refused += 1
            raise

    def _registry(self, payload):
        if not payload:
            raise ValueError("torn registry ask")
        op = payload[0]
        fields = unpack_fields(payload, 1)
        if len(fields) != 4:
            raise ValueError("registry ask field count")
        key, name, vkind, value = fields
        if not key or not name:
            raise ValueError("empty key/name")
        if op == OP_QUERY:
            hit = self.registry.get((key, name))
            if hit is None:
                return registry_answer_payload(ST_NOT_FOUND)
            return registry_answer_payload(ST_OK, hit[0], hit[1])
        if op == OP_SET:
            _check_value(vkind, value)  # validate before any write
            self.registry[(key, name)] = (vkind, value)
            return registry_answer_payload(ST_OK, vkind, value)
        if op == OP_DELETE:
            if self.registry.pop((key, name), None) is None:
                return registry_answer_payload(ST_NOT_FOUND)
            return registry_answer_payload(ST_OK)
        raise ValueError("bad registry op")


class HostCallbackStub(_BoundEndpoint):
    """Host Mono side: managed callback invocation -> delegate shape.

    Handlers are plain callables arg->result, standing in for the
    mono-split reverse-P/Invoke delegate. Unknown method fails closed
    with ST_REFUSED, never fake success.
    """

    label = "host-mono-callback-stub"

    def __init__(self, session, handlers=None):
        super().__init__(session)
        self.handlers = dict(handlers or {})

    def handle(self, raw: bytes) -> bytes:
        kind, seq, payload = self._validate(raw, (KIND_CALLBACK,))
        try:
            fields = unpack_fields(payload)
            if len(fields) != 3:
                raise ValueError("callback field count")
            _cb_id, method, arg = fields
            fn = self.handlers.get(method)
            if fn is None:
                self._commit_seq(seq)
                return encode(KIND_CALLBACK_RESULT, self.session, seq,
                              callback_result_payload(ST_REFUSED,
                                                      "unknown callback"))
            result = fn(arg)
            self._commit_seq(seq)
            return encode(KIND_CALLBACK_RESULT, self.session, seq,
                          callback_result_payload(ST_OK, str(result)))
        except ValueError:
            self.refused += 1
            raise


if __name__ == "__main__":
    print("dotnet-sandwich membrane established=false "
          "guest=stub host-asks guest-answers")
