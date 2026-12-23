#!/usr/bin/env python3
"""Guest argument marshalling for ABI stub calls, no QEMU, own code.

Pointer args that read as a NUL-terminated printable string in
mapped guest memory become Python str; other args stay ints.
String/bytes results are copied into guest memory and the guest
address returned (getenv/realpath/...), dest-buffer calls
(strcpy/sprintf/read/fread/...) write back into the guest dest
and return the C return value exact. exit/abort stop the guest.
"""
import re, struct


class StubMarshal:
    def _init_marshal(self):
        self.stub_arg_log = []
        self._guest_str_next = 0x61000000
        self._guest_exit = None
        self.stub_refused = []
        self._stub_secondary = None

    def _read_cstr(self, addr):
        if not isinstance(addr, int) or addr < 0x10000 or addr >= 0xF0000000:
            return None
        if (addr >> 12) not in self.mem.pages:
            return None
        out = bytearray()
        for i in range(8192):
            a = addr + i
            if (a >> 12) not in self.mem.pages:
                return None
            b = self.mem[a]
            if b == 0:
                return out.decode("ascii", "replace")
            if b not in (9, 10, 13) and not 0x20 <= b <= 0x7E:
                return None
            out.append(b)
        return None

    def _guest_bytes(self, addr, count):
        if isinstance(addr, int) and (addr >> 12) in self.mem.pages:
            return self.mem[addr:addr + count]
        return None

    def _write_guest(self, addr, data):
        if isinstance(addr, int) and addr >= 0x10000:
            if isinstance(data, str):
                data = data.encode() + b"\0"
            self.mem[addr:addr + len(data)] = data
            return True
        return False

    def _alloc_guest(self, data):
        if isinstance(data, str):
            data = data.encode() + b"\0"
        addr = self._guest_str_next
        self._guest_str_next += max(16, (len(data) + 15) & ~15)
        self.mem[addr:addr + len(data)] = data
        return addr

    @staticmethod
    def _format_guest(fmt, rest):
        out, idx, pos = [], 0, 0
        for m in re.finditer(r"%([-+ 0#]*)(\d+)?(?:\.(\d+))?([diuxXsc%])", fmt):
            out.append(fmt[pos:m.start()]); pos = m.end()
            spec = m.group(4)
            if spec == "%":
                out.append("%"); continue
            val = rest[idx] if idx < len(rest) else 0; idx += 1
            if spec == "s":
                piece = val if isinstance(val, str) else ""
            elif spec == "c":
                piece = chr(val & 0xFF) if isinstance(val, int) else str(val)[:1]
            elif spec in "di":
                piece = str(val if isinstance(val, int) else 0)
            elif spec == "u":
                piece = str((val & 0xFFFFFFFF) if isinstance(val, int) else 0)
            else:
                piece = format((val & 0xFFFFFFFF) if isinstance(val, int) else 0,
                               "x" if spec == "x" else "X")
            width = int(m.group(2)) if m.group(2) else 0
            if len(piece) < width:
                pad = "0" if "0" in m.group(1) and spec != "s" else " "
                piece = (piece.ljust(width) if "-" in m.group(1)
                         else piece.rjust(width, pad))
            out.append(piece)
        out.append(fmt[pos:])
        return "".join(out)

    def _trap_stub_common(self, addr, raw_args):
        lib, symbol = self.stubs[addr]
        self.traps += 1
        marshalled = []
        for a in raw_args:
            cstr = self._read_cstr(a)
            marshalled.append(cstr if cstr is not None else a)
        self.stub_calls.append(symbol)
        self.stub_arg_log.append(
            (symbol, tuple(str(x)[:48] for x in marshalled[:4])))
        if symbol in ("exit", "_exit", "abort"):
            self._guest_exit = raw_args[0] if raw_args else 0
            return self._guest_exit & 0xFFFFFFFF
        # Translate real guest signatures to answerer convention.
        call_args = list(marshalled)
        writeback = None  # (guest_addr, kind) kind: bytes|dest|dest-str
        if symbol == "read" and len(raw_args) >= 3:
            call_args = [raw_args[0], raw_args[2]]
            writeback = (raw_args[1], "bytes")
        elif symbol in ("recv", "recvfrom") and len(raw_args) >= 3:
            call_args = [raw_args[0], raw_args[2]]
            writeback = (raw_args[1], "bytes")
        elif symbol == "write" and len(raw_args) >= 3:
            data = self._guest_bytes(raw_args[1], raw_args[2])
            if data is None:
                data = (marshalled[1].encode()[:raw_args[2]]
                        if isinstance(marshalled[1], str) else b"")
            call_args = [raw_args[0], data]
        elif symbol in ("send", "sendto") and len(raw_args) >= 3:
            data = self._guest_bytes(raw_args[1], raw_args[2])
            if data is None:
                data = (marshalled[1].encode()[:raw_args[2]]
                        if isinstance(marshalled[1], str) else b"")
            call_args = [raw_args[0], data]
        elif symbol in ("memcpy", "memmove") and len(raw_args) >= 3:
            data = self._guest_bytes(raw_args[1], raw_args[2])
            if data is None:
                data = (marshalled[1].encode()[:raw_args[2]]
                        if isinstance(marshalled[1], str)
                        else bytes(raw_args[2]))
            call_args = [raw_args[0], data, raw_args[2]]
            writeback = (raw_args[0], "dest")
        elif symbol == "memset" and len(raw_args) >= 3:
            writeback = (raw_args[0], "dest")
        elif symbol in ("strcpy", "strcat", "strncpy", "strncat"):
            writeback = (raw_args[0], "dest-str")
        elif symbol == "fread" and len(raw_args) >= 4:
            writeback = (raw_args[0], "bytes")
        elif symbol == "fgets" and len(raw_args) >= 3:
            writeback = (raw_args[0], "bytes")
        elif symbol == "getcwd" and raw_args:
            writeback = (raw_args[0], "dest-str")
        # Compiler runtime helpers: exact arithmetic, remainder in
        # the secondary return register (MIPS $v1 / SPARC %o1).
        if symbol in (".div", ".udiv", ".rem", ".urem", ".mul", ".umul"):
            a, b = raw_args[0], raw_args[1]
            self.traps -= 0  # trap already counted
            if symbol in (".mul", ".umul"):
                return (a * b) & 0xFFFFFFFF
            if b == 0:
                self.stub_refused.append(symbol)
                return 0xFFFFFFFF
            if symbol in (".div", ".rem"):
                sa = a - 0x100000000 if a & 0x80000000 else a
                sb = b - 0x100000000 if b & 0x80000000 else b
                q = abs(sa) // abs(sb)
                if (sa < 0) != (sb < 0): q = -q
                rem = sa - q * sb
            else:
                q, rem = a // b, a % b
            self._stub_secondary = rem & 0xFFFFFFFF
            return (rem if symbol in (".rem", ".urem") else q) & 0xFFFFFFFF
        res = self.answerer.call(lib, symbol, *call_args)
        if not res["ok"]:
            self.stub_refused.append(symbol)
            return 0xFFFFFFFF
        val = res["result"]
        if symbol == "gettimeofday" and raw_args and raw_args[0] >= 0x10000:
            self.mem.write32(raw_args[0], 1798060000, "big")
            self.mem.write32(raw_args[0] + 4, 0, "big")
            return 0
        if symbol == "times" and raw_args and raw_args[0] >= 0x10000:
            for i in range(4):
                self.mem.write32(raw_args[0] + 4 * i, 100, "big")
            return 100
        if symbol in ("sprintf", "snprintf", "vsprintf") \
                and len(marshalled) >= 2 and isinstance(marshalled[1], str):
            text = self._format_guest(marshalled[1], marshalled[2:])
            self._write_guest(raw_args[0], text)
            return len(text)
        if symbol in ("printf", "vprintf") and marshalled \
                and isinstance(marshalled[0], str):
            return len(self._format_guest(marshalled[0], marshalled[1:]))
        if symbol in ("fprintf", "vfprintf") and len(marshalled) >= 2 \
                and isinstance(marshalled[1], str):
            return len(self._format_guest(marshalled[1], marshalled[2:]))
        if writeback is not None:
            dest, kind = writeback
            if kind == "dest":
                if isinstance(val, (bytes, bytearray)):
                    self._write_guest(dest, bytes(val))
                return dest & 0xFFFFFFFF
            if kind == "dest-str":
                if isinstance(val, str):
                    self._write_guest(dest, val)
                return dest & 0xFFFFFFFF
            if kind == "bytes":
                if isinstance(val, (bytes, bytearray, str)):
                    data = val.encode() if isinstance(val, str) else bytes(val)
                    self._write_guest(dest, data)
                    return len(data)
                return val & 0xFFFFFFFF if isinstance(val, int) else 0
        if val is None:
            return 0
        if isinstance(val, bool):
            return int(val)
        if isinstance(val, int):
            return val & 0xFFFFFFFF
        if isinstance(val, (str, bytes, bytearray)):
            return self._alloc_guest(val)
        if isinstance(val, float):
            return struct.unpack("<I", struct.pack("<f", val))[0]
        return 0x50000000 + len(self.stub_calls) * 16  # handle record

    def _exit_result(self):
        if self._guest_exit is None:
            return None
        return {"ok": True, "reason": "guest-exit",
                "exit_code": self._guest_exit, "regs": self.r,
                "executed": self.executed, "traps": self.traps,
                "stub_calls": self.stub_calls}
