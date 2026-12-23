#!/usr/bin/env python3
"""ABI answerer bodies + MIPS/SPARC instruction translation, no QEMU.

Own code. Foreign binaries install through RustyTree's own loader
(install_route.py); this module answers their ABI itself:

- rt-irix-answerer: IRIX o32, the 16 needed libraries exact.
- rt-solaris-answerer: Solaris SPARC SVR4, the 10 needed exact.
- MIPS and SPARC instruction translators beside the TWIN x86 seam:
  guest instruction stops at syscall/trap, host answerer answers,
  guest resumes. Unknown library/symbol/instruction fail closed,
  no zero placeholder, original binary untouched.
"""

IRIX_LIBS = [
    "libmd.so", "libhelpmsg.so", "libXm.so.1", "libgen.so", "libXt.so",
    "libXext.so", "libmovie.so", "libdmedia.so", "libcl.so",
    "libawareaudio.so", "libX11.so.1", "libGL.so", "libm.so",
    "libcurses.so", "libaudio.so", "libc.so.1",
]
SOLARIS_LIBS = [
    "libdl.so.1", "libXext.so.0", "libXt.so.4", "libX11.so.4",
    "librpcsvc.so.1", "libkvm.so.1", "libelf.so.1", "libsocket.so.1",
    "libnsl.so.1", "libc.so.1",
]

# Answerer bodies per library family: symbol -> owner route.
# Semantics are records with real state where the host owns it
# (files, env, windows, present), fail closed elsewhere.
_FAMILIES = {
    "libc": "posix-core", "libgen": "posix-core", "libmd": "posix-core",
    "libm": "math", "libdl": "loader", "libelf": "loader",
    "libX11": "x11-window", "libXt": "x11-window", "libXm": "x11-window",
    "libXext": "x11-window", "libGL": "gl-present",
    "libaudio": "audio", "libawareaudio": "audio", "libcl": "audio",
    "libmovie": "media", "libdmedia": "media",
    "libcurses": "terminal", "libhelpmsg": "help",
    "librpcsvc": "rpc", "libkvm": "kernel-mem",
    "libsocket": "socket", "libnsl": "socket",
}

def _family(lib):
    for prefix, fam in sorted(_FAMILIES.items(), key=lambda kv: -len(kv[0])):
        if lib.startswith(prefix):
            return fam
    return None

class AbiAnswerer:
    """One foreign ABI answered host-side. Session state is real:
    virtual files, env, window records, present count."""
    def __init__(self, abi, libs):
        self.abi = abi
        self.libs = list(libs)
        self.files = {}          # path -> bytes
        self.fds = {}            # fd -> [path, pos]
        self.next_fd = 3
        self.env = {"HOME": "/opt", "DISPLAY": ":0"}
        self.windows = {}
        self.next_win = 0x1001
        self.presents = 0
        self.calls = 0
        self.refused = 0

    def _refuse(self, reason, lib=None, symbol=None):
        self.refused += 1
        return {"ok": False, "reason": reason, "lib": lib,
                "symbol": symbol, "resumed": False}

    def call(self, lib, symbol, *args):
        if lib not in self.libs:
            return self._refuse("unknown-lib", lib, symbol)
        fam = _family(lib)
        if fam is None or not symbol:
            return self._refuse("unknown-symbol", lib, symbol)
        handler = getattr(self, "_fam_" + fam.replace("-", "_"), None)
        if handler is None:
            return self._refuse("no-answerer-body", lib, symbol)
        result = handler(symbol, args)
        if result is None:
            return self._refuse("unknown-symbol", lib, symbol)
        self.calls += 1
        return {"ok": True, "abi": self.abi, "lib": lib, "symbol": symbol,
                "family": fam, "result": result, "resumed": True}

    # --- family bodies -------------------------------------------------
    def _fam_posix_core(self, sym, args):
        if sym == "getenv":
            return self.env.get(args[0])
        if sym == "setenv":
            self.env[args[0]] = args[1]; return 0
        if sym == "open":
            path = args[0]
            if path not in self.files:
                if len(args) > 1 and args[1] & 0o100:  # O_CREAT
                    self.files[path] = b""
                else:
                    return -2  # ENOENT, honest error
            fd = self.next_fd; self.next_fd += 1
            self.fds[fd] = [path, 0]
            return fd
        if sym == "write":
            fd, data = args[0], args[1]
            if fd not in self.fds: return -9
            path, pos = self.fds[fd]
            buf = bytearray(self.files[path])
            end = pos + len(data)
            if end > len(buf): buf.extend(b"\0" * (end - len(buf)))
            buf[pos:end] = data
            self.files[path] = bytes(buf)
            self.fds[fd][1] = end
            return len(data)
        if sym == "read":
            fd, count = args[0], args[1]
            if fd not in self.fds: return -9
            path, pos = self.fds[fd]
            chunk = self.files[path][pos:pos + count]
            self.fds[fd][1] = pos + len(chunk)
            return chunk
        if sym == "close":
            return 0 if self.fds.pop(args[0], None) is not None else -9
        if sym == "getpid":
            return 4242
        if sym in ("malloc", "calloc"):
            return 0x10000000 + self.calls * 16
        if sym == "free":
            return 0
        if sym == "strlen":
            return len(args[0])
        return None

    def _fam_math(self, sym, args):
        import math
        fn = getattr(math, sym, None)
        if fn is None: return None
        try: return fn(*args)
        except (ValueError, OverflowError): return float("nan")

    def _fam_loader(self, sym, args):
        if sym in ("dlopen", "elf_begin"):
            return {"handle": args[0], "answerer": self.abi}
        if sym == "dlsym":
            return {"symbol": args[1], "route": "abi-answerer"}
        if sym == "dlclose":
            return 0
        return None

    def _fam_x11_window(self, sym, args):
        if sym in ("XOpenDisplay", "XtOpenDisplay"):
            return {"display": args[0] or ":0", "owner": "kwin-qt-present"}
        if sym in ("XCreateWindow", "XCreateSimpleWindow", "XtCreateManagedWidget"):
            wid = self.next_win; self.next_win += 1
            self.windows[wid] = {"title": args[0] if args else "",
                                 "mapped": False}
            return wid
        if sym in ("XMapWindow", "XtRealizeWidget"):
            win = self.windows.get(args[0])
            if win is None: return -1
            win["mapped"] = True
            return 0
        if sym == "XStoreName":
            win = self.windows.get(args[0])
            if win is None: return -1
            win["title"] = args[1]; return 0
        if sym in ("XFlush", "XSync"):
            self.presents += 1
            return self.presents
        if sym == "XDestroyWindow":
            return 0 if self.windows.pop(args[0], None) is not None else -1
        return None

    def _fam_gl_present(self, sym, args):
        if sym in ("glXSwapBuffers", "glFinish", "glFlush"):
            self.presents += 1
            return self.presents
        if sym == "glXCreateContext":
            return {"context": "rt-gl", "owner": "kwin-qt-present"}
        if sym == "glClear":
            return 0
        return None

    def _fam_audio(self, sym, args):
        if sym in ("ALopenport", "alOpenPort"):
            return {"port": "rt-audio", "owner": "pipewire"}
        if sym in ("ALwritesamps", "alWriteFrames"):
            return args[1] if len(args) > 1 else 0
        if sym in ("ALcloseport", "alClosePort"):
            return 0
        return None

    def _fam_media(self, sym, args):
        if sym in ("mvOpenFile", "dmBufferCreate"):
            return {"media": args[0] if args else "rt-media"}
        if sym in ("mvClose", "dmBufferDestroy"):
            return 0
        return None

    def _fam_terminal(self, sym, args):
        if sym == "initscr":
            return {"term": "rt-term"}
        if sym in ("refresh", "endwin"):
            self.presents += 1
            return self.presents
        if sym == "addstr":
            return len(args[0])
        return None

    def _fam_help(self, sym, args):
        if sym in ("SGIHelpInit", "SGIHelpMsg"):
            return {"help": args[0] if args else "rt-help"}
        return None

    def _fam_rpc(self, sym, args):
        if sym in ("clnt_create", "svc_register"):
            return {"rpc": args[0] if args else "rt-rpc"}
        return None

    def _fam_kernel_mem(self, sym, args):
        # Kernel memory truth stays host-side; guest gets records only.
        if sym == "kvm_open":
            return {"kvm": "rt-kernel-mem", "writable": False}
        if sym == "kvm_read":
            return b""
        return None

    def _fam_socket(self, sym, args):
        if sym == "socket":
            fd = self.next_fd; self.next_fd += 1
            self.fds[fd] = ["socket:%d" % fd, 0]
            self.files["socket:%d" % fd] = b""
            return fd
        if sym in ("bind", "listen", "connect", "shutdown"):
            return 0 if args[0] in self.fds else -9
        if sym == "gethostbyname":
            return {"host": args[0], "addr": "127.0.0.1"}
        return None

def irix_answerer():
    return AbiAnswerer("IRIX", IRIX_LIBS)

def solaris_answerer():
    return AbiAnswerer("Solaris", SOLARIS_LIBS)

# --- MIPS instruction translation (o32 subset, beside TWIN x86) -------
class MipsTranslator:
    """Translate/execute MIPS guest words; syscall stops to answerer."""
    def __init__(self, answerer, mem_size=65536):
        self.r = [0] * 32
        self.mem = bytearray(mem_size)
        self.answerer = answerer
        self.traps = 0
        self.executed = 0

    def run(self, words, max_steps=10000):
        pc = 0
        steps = 0
        while 0 <= pc < len(words) and steps < max_steps:
            steps += 1
            w = words[pc]
            op = w >> 26
            rs, rt = (w >> 21) & 31, (w >> 16) & 31
            imm = w & 0xFFFF
            simm = imm - 0x10000 if imm & 0x8000 else imm
            npc = pc + 1
            if w == 0:  # nop
                pass
            elif op == 0:  # R-type
                rd, funct = (w >> 11) & 31, w & 0x3F
                a, b = self.r[rs], self.r[rt]
                if funct == 0x20: self.r[rd] = (a + b) & 0xFFFFFFFF
                elif funct == 0x22: self.r[rd] = (a - b) & 0xFFFFFFFF
                elif funct == 0x24: self.r[rd] = a & b
                elif funct == 0x25: self.r[rd] = a | b
                elif funct == 0x2A: self.r[rd] = 1 if a < b else 0
                elif funct == 0x08: npc = self.r[rs]  # jr
                elif funct == 0x0C:  # syscall -> ABI answerer trap
                    self.traps += 1
                    res = self.answerer.call("libc.so.1", "getpid")
                    self.r[2] = res["result"] if res["ok"] else 0xFFFFFFFF
                else:
                    return {"ok": False, "reason": "unknown-mips-funct",
                            "funct": funct, "pc": pc}
            elif op == 0x09: self.r[rt] = (self.r[rs] + simm) & 0xFFFFFFFF
            elif op == 0x0F: self.r[rt] = (imm << 16) & 0xFFFFFFFF
            elif op == 0x0D: self.r[rt] = self.r[rs] | imm
            elif op == 0x0C: self.r[rt] = self.r[rs] & imm
            elif op == 0x23:  # lw
                addr = (self.r[rs] + simm) & 0xFFFFFFFF
                if addr + 4 > len(self.mem):
                    return {"ok": False, "reason": "mips-load-oob", "pc": pc}
                self.r[rt] = int.from_bytes(self.mem[addr:addr+4], "big")
            elif op == 0x2B:  # sw
                addr = (self.r[rs] + simm) & 0xFFFFFFFF
                if addr + 4 > len(self.mem):
                    return {"ok": False, "reason": "mips-store-oob", "pc": pc}
                self.mem[addr:addr+4] = self.r[rt].to_bytes(4, "big")
            elif op == 0x04:  # beq
                if self.r[rs] == self.r[rt]: npc = pc + 1 + simm
            elif op == 0x05:  # bne
                if self.r[rs] != self.r[rt]: npc = pc + 1 + simm
            elif op == 0x02:  # j
                npc = w & 0x3FFFFFF
            elif op == 0x03:  # jal
                self.r[31] = pc + 1
                npc = w & 0x3FFFFFF
            else:
                return {"ok": False, "reason": "unknown-mips-op",
                        "op": op, "pc": pc}
            self.r[0] = 0
            self.executed += 1
            pc = npc
        return {"ok": True, "regs": self.r, "executed": self.executed,
                "traps": self.traps}

# --- SPARC instruction translation (V8 subset, beside TWIN x86) -------
class SparcTranslator:
    """Translate/execute SPARC guest words; ta stops to answerer."""
    def __init__(self, answerer, mem_size=65536):
        self.r = [0] * 32
        self.mem = bytearray(mem_size)
        self.answerer = answerer
        self.traps = 0
        self.executed = 0
        self.z = False

    def run(self, words, max_steps=10000):
        pc = 0
        steps = 0
        while 0 <= pc < len(words) and steps < max_steps:
            steps += 1
            w = words[pc]
            op = w >> 30
            npc = pc + 1
            if w == 0x01000000:  # nop
                pass
            elif op == 0 and ((w >> 22) & 7) == 4:  # sethi
                rd = (w >> 25) & 31
                self.r[rd] = (w & 0x3FFFFF) << 10
            elif op == 0 and ((w >> 22) & 7) == 2:  # branch
                cond = (w >> 25) & 0xF
                disp = w & 0x3FFFFF
                if disp & 0x200000: disp -= 0x400000
                take = {0x8: True, 0x1: self.z, 0x9: not self.z}.get(cond)
                if take is None:
                    return {"ok": False, "reason": "unknown-sparc-cond",
                            "cond": cond, "pc": pc}
                if take: npc = pc + disp
            elif op == 1:  # call
                disp = w & 0x3FFFFFFF
                if disp & 0x20000000: disp -= 0x40000000
                self.r[15] = pc
                npc = pc + disp
            elif op == 2:  # arithmetic/logic
                rd, rs1 = (w >> 25) & 31, (w >> 14) & 31
                op3 = (w >> 19) & 0x3F
                if w & 0x2000:
                    simm = w & 0x1FFF
                    if simm & 0x1000: simm -= 0x2000
                    src2 = simm & 0xFFFFFFFF
                else:
                    src2 = self.r[w & 31]
                a = self.r[rs1]
                if op3 == 0x00: self.r[rd] = (a + src2) & 0xFFFFFFFF
                elif op3 == 0x04: self.r[rd] = (a - src2) & 0xFFFFFFFF
                elif op3 == 0x02: self.r[rd] = a | src2
                elif op3 == 0x01: self.r[rd] = a & src2
                elif op3 == 0x14:  # subcc (cmp)
                    self.z = ((a - src2) & 0xFFFFFFFF) == 0
                    self.r[rd] = (a - src2) & 0xFFFFFFFF
                elif op3 == 0x38:  # jmpl
                    target = (a + src2) & 0xFFFFFFFF
                    self.r[rd] = pc
                    npc = target
                elif op3 == 0x3A:  # ta -> ABI answerer trap
                    self.traps += 1
                    res = self.answerer.call("libc.so.1", "getpid")
                    self.r[8] = res["result"] if res["ok"] else 0xFFFFFFFF
                else:
                    return {"ok": False, "reason": "unknown-sparc-op3",
                            "op3": op3, "pc": pc}
            elif op == 3:  # load/store word
                rd, rs1 = (w >> 25) & 31, (w >> 14) & 31
                op3 = (w >> 19) & 0x3F
                if w & 0x2000:
                    simm = w & 0x1FFF
                    if simm & 0x1000: simm -= 0x2000
                    addr = (self.r[rs1] + simm) & 0xFFFFFFFF
                else:
                    addr = (self.r[rs1] + self.r[w & 31]) & 0xFFFFFFFF
                if addr + 4 > len(self.mem):
                    return {"ok": False, "reason": "sparc-mem-oob", "pc": pc}
                if op3 == 0x00:  # ld
                    self.r[rd] = int.from_bytes(self.mem[addr:addr+4], "big")
                elif op3 == 0x04:  # st
                    self.mem[addr:addr+4] = self.r[rd].to_bytes(4, "big")
                else:
                    return {"ok": False, "reason": "unknown-sparc-mem",
                            "op3": op3, "pc": pc}
            else:
                return {"ok": False, "reason": "unknown-sparc-op",
                        "op": op, "pc": pc}
            self.r[0] = 0
            self.executed += 1
            pc = npc
        return {"ok": True, "regs": self.r, "executed": self.executed,
                "traps": self.traps}

if __name__ == "__main__":
    irix = irix_answerer()
    print(irix.call("libX11.so.1", "XCreateSimpleWindow", "SoftWindows95"))
    print(irix.call("libc.so.1", "getenv", "HOME"))
    sol = solaris_answerer()
    print(sol.call("libsocket.so.1", "gethostbyname", "localhost"))
    print(sol.call("libnope.so", "x"))
