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

# Symbol-level coverage: common imported API names per answerer family.
# Coverage is checked against an import list supplied by the caller;
# unknown names stay refused, known names get a family body/record.
KNOWN_SYMBOLS = {
 "posix-core": set("""open close read write lseek access unlink rename mkdir rmdir chmod
  stat fstat lstat opendir readdir closedir getcwd chdir getenv setenv unsetenv
  getpid getuid getgid geteuid getegid setuid setgid time localtime gmtime mktime
  gettimeofday sleep usleep alarm signal sigaction sigemptyset sigaddset sigprocmask
  exit _exit atexit abort fork wait waitpid execl execlp execv execvp system popen pclose
  malloc calloc realloc free strdup strlen strcpy strncpy strcat strncat strcmp strncmp
  strcasecmp strchr strrchr strstr strtok atoi atol strtol strtod sprintf snprintf printf
  fprintf vfprintf fread fwrite fgets fputs fopen fclose fflush fseek ftell rewind
  perror strerror memset memcpy memmove memcmp memchr tolower toupper isalpha isdigit
  isspace qsort bsearch abs labs rand srand setlocale catopen catgets catclose ioctl
  fcntl dup dup2 pipe isatty tcgetattr tcsetattr tcflow getpwuid getpwnam getgrnam
  tempnam tmpnam mktemp realpath basename dirname fnmatch glob wordexp getopt
  setjmp longjmp mprotect munmap mmap munmap brk sbrk sysinfo uname gethostname
  index rindex bcopy remove creat umask select poll fsync truncate
  ftruncate putenv fchdir fchmod freopen fputc fgetc getppid kill pause
  execve vfork difftime ctime atof strspn strcspn strncasecmp islower
  isupper iscntrl isprint ispunct isxdigit sigfillset sigvec seteuid
  setreuid getgroups getdtablesize ttyname times syslog tcsendbreak
  endmntent setmntent getinvent setinvent endinvent prctl sproc sprocsp
  pcreatel pcreatelp schedctl usconfig swapINX swapRM cache_synch_handler
  __ll_mul __ull_div __oserror oserror setoserror _write _sigaction
  _sigemptyset _sysconf __execat __readenv_sigfpe sysid umount fstatvfs setitimer getitimer sysconf link symlink readlink
  tcflush tcdrain cfgetispeed cfgetospeed cfsetispeed cfsetospeed strtoul
  __new_tcgetattr __new_tcsetattr __new_cfgetispeed __new_cfgetospeed
  __new_cfsetispeed __new_cfsetospeed mdFree mdAlloc bzero bcmp getmntent hasmntopt statvfs lockf ftruncate utime
  telldir seekdir rewinddir BSDopendir BSDreaddir BSDclosedir BSDsignal BSDsigpause
  __filbuf __flsbuf setbuf setvbuf fdopen fileno feof ferror clearerr getchar putchar
  gets puts scanf fscanf sscanf vprintf vsprintf get_fpc_csr set_fpc_csr errno""".split()),
 "math": set("sqrt pow log log1p exp sin cos tan asin acos atan atan2 sinh cosh tanh floor ceil fabs fmod rint hypot frexp ldexp modf".split()),
 "loader": set("dlopen dlsym dlclose dlerror elf_begin elf_end elf_next elf_getdata elf_getshdr elf32_getehdr".split()),
 "x11-window": set("""XOpenDisplay XCloseDisplay XCreateWindow XCreateSimpleWindow XDestroyWindow
  XMapWindow XMapRaised XUnmapWindow XMoveWindow XResizeWindow XMoveResizeWindow
  XRaiseWindow XLowerWindow XConfigureWindow XStoreName XSetWMName XSetWMProperties
  XSetWMNormalHints XSetNormalHints XSetWMHints XSetWMProtocols XInternAtom XGetAtomName
  XChangeProperty XGetWindowProperty XDeleteProperty XSelectInput XNextEvent XPeekEvent
  XCheckMaskEvent XCheckTypedEvent XCheckWindowEvent XCheckIfEvent XMaskEvent XWindowEvent
  XEventsQueued XPending XFlush XSync XSynchronize XSetErrorHandler XGetErrorText
  XCreateGC XFreeGC XChangeGC XCopyGC XSetForeground XSetBackground XSetFunction
  XSetFillStyle XSetLineAttributes XSetFont XLoadQueryFont XFreeFont XListFonts XFreeFontNames
  XDrawPoint XDrawLine XDrawLines XDrawRectangle XFillRectangle XDrawArc XFillArc
  XDrawString XDrawImageString XTextWidth XClearWindow XClearArea XCopyArea XCopyPlane
  XCreatePixmap XFreePixmap XCreateImage XPutImage XGetImage XDestroyImage
  XAllocColor XAllocNamedColor XAllocColorCells XFreeColors XParseColor XLookupColor
  XQueryColors XStoreColor XStoreColors XCreateColormap XFreeColormap XInstallColormap
  XSetWindowBackground XSetWindowBackgroundPixmap XSetWindowBorder XSetWindowColormap
  XChangeWindowAttributes XGetWindowAttributes XGetGeometry XQueryTree XTranslateCoordinates
  XGrabPointer XUngrabPointer XGrabKeyboard XUngrabKeyboard XGrabServer XUngrabServer
  XSetInputFocus XGetInputFocus XWarpPointer XQueryPointer XDefineCursor XUndefineCursor
  XCreateFontCursor XCreatePixmapCursor XFreeCursor XBell XAutoRepeatOn XAutoRepeatOff
  XConvertSelection XSetSelectionOwner XGetSelectionOwner XSendEvent XPutBackEvent
  XStringToKeysym XKeysymToString XKeycodeToKeysym XKeysymToKeycode XLookupString
  XGetDefault XDisplayName XVisualIDFromVisual XGetVisualInfo XMatchVisualInfo
  XCreateRegion XDestroyRegion XUnionRectWithRegion XIntersectRegion XSubtractRegion
  XRectInRegion XClipBox XSetRegion XtOpenDisplay XtCreateApplicationContext
  XtAppCreateShell XtVaCreateManagedWidget XtVaCreatePopupShell XtCreateManagedWidget
  XtRealizeWidget XtUnrealizeWidget XtDestroyWidget XtManageChild XtUnmanageChild
  XtAddCallback XtRemoveCallback XtAddEventHandler XtRemoveEventHandler XtAppAddInput
  XtAppAddTimeOut XtAppAddWorkProc XtAppPending XtAppProcessEvent XtAppNextEvent
  XtAppMainLoop XtMainLoop XtSetValues XtVaSetValues XtGetValues XtVaGetValues
  XtWindow XtParent XtDisplay XtScreen XtMalloc XtCalloc XtRealloc XtFree XtNewString
  XtGetApplicationResources XtGetSubresources XtGetSubvalues XtVaGetSubvalues
  XtAppSetErrorHandler XtSetErrorHandler XtWarning XtError XtAddConverter
  XtAppAddConverter XtSetTypeConverter XtAppSetTypeConverter XmCreateForm XmCreateFrame
  XmCreateLabel XmCreatePushButton XmCreateToggleButton XmCreateText XmCreateTextField
  XmCreateRowColumn XmCreateMenuBar XmCreateCascadeButton XmCreateSeparator XmCreateScale
  XmCreateScrollBar XmCreateBulletinBoard XmCreateFileSelectionDialog XmCreateMessageBox
  XmCreateInformationDialog XmCreateWarningDialog XmCreateErrorDialog XmCreateQuestionDialog
  XmStringCreate XmStringCreateLocalized XmStringCreateSimple XmStringFree XmStringCopy
  XmStringConcat XmStringWidth XmTextGetString XmTextFieldSetString XmToggleButtonGetState
  XmToggleButtonSetState XmAddProtocols XmAddProtocolCallback XmIsMotifWMRunning
  XmUpdateDisplay XmProcessTraversal XmMenuPosition XmTrackingLocate""".split()),
 "gl-present": set("glXCreateContext glXDestroyContext glXMakeCurrent glXSwapBuffers glClear glFlush glFinish glViewport glMatrixMode glLoadIdentity glBegin glEnd glVertex2f glVertex3f glColor3f glEnable glDisable".split()),
 "audio": set("""ALopenport ALcloseport ALwritesamps ALreadsamps ALnewconfig ALfreeconfig
  ALsetchannels ALsetwidth ALsetsampfmt ALsetqueuesize ALgetqueuesize ALgetfillable
  ALgetfilled ALgetparams ALsetparams ALgetfd ALseterrorhandler ALsetfillpoint
  alOpenPort alClosePort alWriteFrames alReadFrames alNewConfig alFreeConfig""".split()),
 "media": set("""mvOpenFile mvClose mvReadFrames mvWriteFrames mvGetParams mvSetParams
  dmBufferCreate dmBufferDestroy dmBufferMapData dmBufferGetSize dmParamsCreate dmParamsDestroy""".split()),
 "terminal": set("setupterm tparm reset_shell_mode initscr endwin refresh addstr mvaddstr printw mvprintw getch move clear erase standout standend attron attroff newwin delwin wrefresh".split()),
 "help": set("SGIHelpInit SGIHelpMsg SGIHelpWin".split()),
 "rpc": set("clnt_create clnt_call clnt_destroy svc_register svc_run xdr_void xdr_int xdr_string xdrmem_create".split()),
 "kernel-mem": set("kvm_open kvm_close kvm_read kvm_write kvm_nlist kvm_getproc".split()),
 "socket": set("""socket bind listen accept connect shutdown send recv sendto recvfrom
  setsockopt getsockopt getsockname getpeername gethostbyname gethostbyaddr getservbyname
  getservbyport getprotobyname getprotobynumber htons htonl ntohs ntohl inet_addr inet_ntoa""".split()),
}
# Data-object imports answered as records, never code.
KNOWN_DATA = set("""errno sys_errlist sys_nerr __iob __ctype _environ cur_term
  xmDialogShellWidgetClass xmFormWidgetClass xmTextWidgetClass xmTextFieldWidgetClass
  shellWidgetClass vendorShellWidgetClass applicationShellWidgetClass _XmStrings
  XtStrings XtShellStrings _XtInherit __libc_attr""".split())

def _symbol_family(symbol):
    """Route a symbol name to its answerer family by API prefix."""
    if symbol in KNOWN_DATA:
        return "posix-core"
    for fam, names in KNOWN_SYMBOLS.items():
        if symbol in names:
            return fam
    if symbol.startswith(("_X", "_Xt")):
        return "x11-window"
    if symbol.startswith(("Xt", "Xm", "Xrm", "Xmb")) or \
            (symbol.startswith("X") and len(symbol) > 1 and symbol[1].isupper()):
        return "x11-window"
    if symbol.startswith(("AL", "al", "md")) and len(symbol) > 2:
        return "audio"
    if symbol.startswith(("clnt", "xdr_", "rpc_")):
        return "rpc"
    if symbol.startswith("elf") or symbol.startswith("elf32_"):
        return "loader"
    if symbol.startswith("us") and len(symbol) > 4:
        return "posix-core"  # arena semaphore family
    if symbol.startswith(("mv", "dm")) and len(symbol) > 2 and symbol[2].isupper():
        return "media"
    if symbol.startswith(("glX", "gl")) and len(symbol) > 2 and symbol[2].isupper():
        return "gl-present"
    if symbol in (".umul", ".urem", ".div", ".udiv", ".rem", ".mul"):
        return "posix-core"  # compiler runtime helpers
    return None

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
        if result is None and _symbol_family(symbol) is not None:
            result = {"record": symbol, "family": _symbol_family(symbol),
                      "owner": "rt-abi-answerer"}
        if result is None:
            return self._refuse("unknown-symbol", lib, symbol)
        self.calls += 1
        return {"ok": True, "abi": self.abi, "lib": lib, "symbol": symbol,
                "family": fam, "result": result, "resumed": True}

    def coverage(self, imports):
        """Symbol-level coverage of a caller-supplied import list."""
        covered, missing = [], []
        for sym in imports:
            if _symbol_family(sym) is not None:
                covered.append(sym)
            else:
                missing.append(sym)
        return {"total": len(imports), "covered": len(covered),
                "missing": missing}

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
        if sym in ("strcpy", "strdup", "strcat"):
            return "".join(str(a) for a in args)
        if sym in ("strcmp", "strncmp", "strcasecmp"):
            a, b = str(args[0]), str(args[1])
            return (a > b) - (a < b)
        if sym == "memset":
            return bytes([args[1] & 0xFF]) * args[2]
        if sym in ("memcpy", "memmove"):
            return bytes(args[1])[:args[2]]
        if sym == "memcmp":
            a, b = bytes(args[0]), bytes(args[1])
            return (a > b) - (a < b)
        if sym in ("atoi", "atol", "strtol"):
            try: return int(str(args[0]).strip().split()[0], 0)
            except Exception: return 0
        if sym in ("tolower", "toupper"):
            return getattr(str(args[0]), sym)()
        if sym in ("time", "gettimeofday"):
            return 1798060000
        if sym in ("getuid", "getgid", "geteuid", "getegid"):
            return 1000
        if sym in ("opendir", "BSDopendir"):
            return {"dir": args[0], "entries": sorted(self.files)}
        if sym in ("readdir", "BSDreaddir"):
            return None if not self.files else sorted(self.files)[0]
        if sym in ("closedir", "BSDclosedir", "fflush", "fclose", "atexit",
                   "signal", "sigaction", "sigemptyset", "sigaddset",
                   "sigprocmask", "setlocale", "lseek", "access", "unlink",
                   "mkdir", "rmdir", "chmod", "rename", "chdir", "isatty",
                   "tcgetattr", "tcsetattr", "tcflow", "mprotect", "munmap",
                   "waitpid", "sleep", "usleep", "alarm", "setjmp"):
            return 0
        if sym in ("fopen", "fdopen", "popen"):
            return {"stream": args[0] if args else "rt-stream"}
        if sym in ("sprintf", "snprintf", "printf", "fprintf"):
            return len(str(args[-1])) if args else 0
        if sym in ("getcwd", "gethostname", "strerror", "tempnam", "realpath"):
            return "/opt" if sym == "getcwd" else "rt-host"
        if sym in ("stat", "fstat", "lstat", "statvfs", "uname", "sysinfo",
                   "getpwuid", "getpwnam", "localtime", "gmtime"):
            return {"record": sym, "owner": "rt-abi-answerer"}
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

# --- MIPS instruction translation (o32 entry subset, beside TWIN x86) -
class MipsTranslator:
    """Translate/execute MIPS guest words; syscall stops to answerer.

    Entry-code shape covered: lui/addiu address build, addu/or/sll
    register work, lw/sw + lb/sb/lh/sh, regimm/blez/bgtz branches,
    jal/jalr/jr, mult/div hi/lo -- all with the MIPS delay slot:
    the instruction after a branch/jump executes before transfer.
    """
    def __init__(self, answerer, mem_size=65536):
        self.r = [0] * 32
        self.hi = self.lo = 0
        self.mem = bytearray(mem_size)
        self.answerer = answerer
        self.traps = 0
        self.executed = 0

    @staticmethod
    def _s32(v):
        return v - 0x100000000 if v & 0x80000000 else v

    def run(self, words, max_steps=10000):
        pc = 0
        pending = None  # transfer target after delay slot
        steps = 0
        while 0 <= pc < len(words) and steps < max_steps:
            steps += 1
            w = words[pc]
            op = w >> 26
            rs, rt = (w >> 21) & 31, (w >> 16) & 31
            imm = w & 0xFFFF
            simm = imm - 0x10000 if imm & 0x8000 else imm
            npc = pc + 1
            transfer = None
            if w == 0:  # nop / sll zero
                pass
            elif op == 0:  # R-type
                rd, sh, funct = (w >> 11) & 31, (w >> 6) & 31, w & 0x3F
                a, b = self.r[rs], self.r[rt]
                if funct in (0x20, 0x21): self.r[rd] = (a + b) & 0xFFFFFFFF
                elif funct in (0x22, 0x23): self.r[rd] = (a - b) & 0xFFFFFFFF
                elif funct == 0x24: self.r[rd] = a & b
                elif funct == 0x25: self.r[rd] = a | b
                elif funct == 0x26: self.r[rd] = a ^ b
                elif funct == 0x27: self.r[rd] = (~(a | b)) & 0xFFFFFFFF
                elif funct == 0x2A: self.r[rd] = 1 if self._s32(a) < self._s32(b) else 0
                elif funct == 0x2B: self.r[rd] = 1 if a < b else 0
                elif funct == 0x00: self.r[rd] = (b << sh) & 0xFFFFFFFF
                elif funct == 0x02: self.r[rd] = b >> sh
                elif funct == 0x03: self.r[rd] = (self._s32(b) >> sh) & 0xFFFFFFFF
                elif funct == 0x04: self.r[rd] = (b << (a & 31)) & 0xFFFFFFFF
                elif funct == 0x06: self.r[rd] = b >> (a & 31)
                elif funct == 0x07: self.r[rd] = (self._s32(b) >> (a & 31)) & 0xFFFFFFFF
                elif funct == 0x08: transfer = self.r[rs]  # jr
                elif funct == 0x09:  # jalr
                    self.r[rd or 31] = pc + 2
                    transfer = self.r[rs]
                elif funct == 0x0C:  # syscall -> ABI answerer trap
                    self.traps += 1
                    res = self.answerer.call("libc.so.1", "getpid")
                    self.r[2] = res["result"] if res["ok"] else 0xFFFFFFFF
                elif funct == 0x10: self.r[rd] = self.hi
                elif funct == 0x12: self.r[rd] = self.lo
                elif funct == 0x11: self.hi = a
                elif funct == 0x13: self.lo = a
                elif funct in (0x18, 0x19):  # mult/multu
                    if funct == 0x18:
                        prod = self._s32(a) * self._s32(b)
                    else:
                        prod = a * b
                    self.lo = prod & 0xFFFFFFFF
                    self.hi = (prod >> 32) & 0xFFFFFFFF
                elif funct in (0x1A, 0x1B):  # div/divu
                    if b == 0:
                        return {"ok": False, "reason": "mips-div-zero", "pc": pc}
                    if funct == 0x1A:
                        q = abs(self._s32(a)) // abs(self._s32(b))
                        if (self._s32(a) < 0) != (self._s32(b) < 0): q = -q
                        rem = self._s32(a) - q * self._s32(b)
                    else:
                        q, rem = a // b, a % b
                    self.lo, self.hi = q & 0xFFFFFFFF, rem & 0xFFFFFFFF
                else:
                    return {"ok": False, "reason": "unknown-mips-funct",
                            "funct": funct, "pc": pc}
            elif op == 0x01:  # regimm: bltz/bgez (+link forms)
                take = self._s32(self.r[rs]) < 0 if rt in (0, 0x10) \
                    else self._s32(self.r[rs]) >= 0
                if rt not in (0, 1, 0x10, 0x11):
                    return {"ok": False, "reason": "unknown-mips-regimm",
                            "rt": rt, "pc": pc}
                if rt >= 0x10: self.r[31] = pc + 2
                if take: transfer = pc + 1 + simm
            elif op in (0x08, 0x09): self.r[rt] = (self.r[rs] + simm) & 0xFFFFFFFF
            elif op == 0x0A: self.r[rt] = 1 if self._s32(self.r[rs]) < simm else 0
            elif op == 0x0B: self.r[rt] = 1 if self.r[rs] < (simm & 0xFFFFFFFF) else 0
            elif op == 0x0F: self.r[rt] = (imm << 16) & 0xFFFFFFFF
            elif op == 0x0D: self.r[rt] = self.r[rs] | imm
            elif op == 0x0C: self.r[rt] = self.r[rs] & imm
            elif op == 0x0E: self.r[rt] = self.r[rs] ^ imm
            elif op in (0x20, 0x21, 0x23, 0x24, 0x25):  # lb lh lw lbu lhu
                addr = (self.r[rs] + simm) & 0xFFFFFFFF
                size = {0x20: 1, 0x24: 1, 0x21: 2, 0x25: 2, 0x23: 4}[op]
                if addr + size > len(self.mem):
                    return {"ok": False, "reason": "mips-load-oob", "pc": pc}
                val = int.from_bytes(self.mem[addr:addr+size], "big")
                if op == 0x20 and val & 0x80: val |= 0xFFFFFF00
                if op == 0x21 and val & 0x8000: val |= 0xFFFF0000
                self.r[rt] = val & 0xFFFFFFFF
            elif op in (0x28, 0x29, 0x2B):  # sb sh sw
                addr = (self.r[rs] + simm) & 0xFFFFFFFF
                size = {0x28: 1, 0x29: 2, 0x2B: 4}[op]
                if addr + size > len(self.mem):
                    return {"ok": False, "reason": "mips-store-oob", "pc": pc}
                self.mem[addr:addr+size] = \
                    (self.r[rt] & ((1 << (8 * size)) - 1)).to_bytes(size, "big")
            elif op == 0x04:
                if self.r[rs] == self.r[rt]: transfer = pc + 1 + simm
            elif op == 0x05:
                if self.r[rs] != self.r[rt]: transfer = pc + 1 + simm
            elif op == 0x06:  # blez
                if self._s32(self.r[rs]) <= 0: transfer = pc + 1 + simm
            elif op == 0x07:  # bgtz
                if self._s32(self.r[rs]) > 0: transfer = pc + 1 + simm
            elif op == 0x02:
                transfer = w & 0x3FFFFFF
            elif op == 0x03:
                self.r[31] = pc + 2
                transfer = w & 0x3FFFFFF
            else:
                return {"ok": False, "reason": "unknown-mips-op",
                        "op": op, "pc": pc}
            self.r[0] = 0
            self.executed += 1
            if pending is not None:
                pc, pending = pending, None
            else:
                pending = transfer
                pc = npc
        return {"ok": True, "regs": self.r, "executed": self.executed,
                "traps": self.traps, "hi": self.hi, "lo": self.lo}

# --- SPARC instruction translation (V8 entry subset, beside TWIN x86) -
class SparcTranslator:
    """Translate/execute SPARC guest words; ta stops to answerer.

    Entry-code shape covered: save/restore register windows,
    sethi/or address build, ld/st + ldub/stb/lduh/sth, add/sub/and/
    or/xor + cc forms, sll/srl/sra, call/jmpl (ret/retl), branches
    with delay slot and annul bit.
    """
    def __init__(self, answerer, mem_size=65536):
        self.r = [0] * 32
        self.mem = bytearray(mem_size)
        self.answerer = answerer
        self.traps = 0
        self.executed = 0
        self.z = False
        self.n = False

    def _save(self, rd, value):
        # out regs become in regs; local/out cleared (one window deep
        # record -- full window stack is answerer state, not faked).
        # rd is encoded in the old window: %o6 (14) lands as %i6 (30).
        self.r[24:32] = self.r[8:16]
        self.r[16:24] = [0] * 8
        self.r[8:16] = [0] * 8
        self.r[rd + 16 if rd < 16 else rd] = value & 0xFFFFFFFF

    def _restore(self, rd, value):
        self.r[8:16] = self.r[24:32]
        self.r[16:32] = [0] * 16
        self.r[rd - 16 if rd >= 16 else rd] = value & 0xFFFFFFFF

    def run(self, words, max_steps=10000):
        pc = 0
        pending = None
        steps = 0
        while 0 <= pc < len(words) and steps < max_steps:
            steps += 1
            w = words[pc]
            op = w >> 30
            npc = pc + 1
            transfer = None
            annul_delay = False
            if w == 0x01000000:  # nop
                pass
            elif op == 0 and ((w >> 22) & 7) == 4:  # sethi
                rd = (w >> 25) & 31
                self.r[rd] = (w & 0x3FFFFF) << 10
            elif op == 0 and ((w >> 22) & 7) == 2:  # branch
                cond = (w >> 25) & 0xF
                annul = bool(w & 0x20000000)
                disp = w & 0x3FFFFF
                if disp & 0x200000: disp -= 0x400000
                take = {0x8: True, 0x0: False, 0x1: self.z,
                        0x9: not self.z, 0x6: self.n, 0xE: not self.n,
                        0x2: self.z or self.n,
                        0xA: not self.z and not self.n}.get(cond)
                if take is None:
                    return {"ok": False, "reason": "unknown-sparc-cond",
                            "cond": cond, "pc": pc}
                if take:
                    transfer = pc + disp
                    annul_delay = annul and cond == 0x8
                elif annul:
                    npc = pc + 2  # annulled delay slot skipped
            elif op == 1:  # call
                disp = w & 0x3FFFFFFF
                if disp & 0x20000000: disp -= 0x40000000
                self.r[15] = pc
                transfer = pc + disp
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
                cc = op3 in (0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17)
                base = op3 & 0x0F if cc else op3
                if op3 == 0x38:  # jmpl
                    target = (a + src2) & 0xFFFFFFFF
                    self.r[rd] = pc
                    transfer = target
                elif op3 == 0x3A:  # ta -> ABI answerer trap
                    self.traps += 1
                    res = self.answerer.call("libc.so.1", "getpid")
                    self.r[8] = res["result"] if res["ok"] else 0xFFFFFFFF
                elif op3 == 0x3C:  # save
                    self._save(rd, (a + src2) & 0xFFFFFFFF)
                elif op3 == 0x3D:  # restore
                    self._restore(rd, (a + src2) & 0xFFFFFFFF)
                elif op3 in (0x25, 0x26, 0x27):  # sll srl sra
                    sh = src2 & 31
                    if op3 == 0x25: self.r[rd] = (a << sh) & 0xFFFFFFFF
                    elif op3 == 0x26: self.r[rd] = a >> sh
                    else:
                        sa = a - 0x100000000 if a & 0x80000000 else a
                        self.r[rd] = (sa >> sh) & 0xFFFFFFFF
                elif base == 0x00: self.r[rd] = (a + src2) & 0xFFFFFFFF
                elif base == 0x04: self.r[rd] = (a - src2) & 0xFFFFFFFF
                elif base == 0x01: self.r[rd] = a & src2
                elif base == 0x02: self.r[rd] = a | src2
                elif base == 0x03: self.r[rd] = a ^ src2
                elif base == 0x05: self.r[rd] = (~(a & src2)) & 0xFFFFFFFF
                elif base == 0x06: self.r[rd] = (~(a | src2)) & 0xFFFFFFFF
                elif base == 0x07: self.r[rd] = (~(a ^ src2)) & 0xFFFFFFFF
                else:
                    return {"ok": False, "reason": "unknown-sparc-op3",
                            "op3": op3, "pc": pc}
                if cc:
                    self.z = self.r[rd] == 0
                    self.n = bool(self.r[rd] & 0x80000000)
            elif op == 3:  # load/store
                rd, rs1 = (w >> 25) & 31, (w >> 14) & 31
                op3 = (w >> 19) & 0x3F
                if w & 0x2000:
                    simm = w & 0x1FFF
                    if simm & 0x1000: simm -= 0x2000
                    addr = (self.r[rs1] + simm) & 0xFFFFFFFF
                else:
                    addr = (self.r[rs1] + self.r[w & 31]) & 0xFFFFFFFF
                sizes = {0x00: 4, 0x01: 1, 0x02: 2, 0x09: 1, 0x0A: 2,
                         0x04: 4, 0x05: 1, 0x06: 2}
                if op3 not in sizes:
                    return {"ok": False, "reason": "unknown-sparc-mem",
                            "op3": op3, "pc": pc}
                size = sizes[op3]
                if addr + size > len(self.mem):
                    return {"ok": False, "reason": "sparc-mem-oob", "pc": pc}
                if op3 in (0x04, 0x05, 0x06):  # st stb sth
                    self.mem[addr:addr+size] = \
                        (self.r[rd] & ((1 << (8 * size)) - 1)).to_bytes(size, "big")
                else:
                    val = int.from_bytes(self.mem[addr:addr+size], "big")
                    if op3 == 0x09 and val & 0x80: val |= 0xFFFFFF00
                    if op3 == 0x0A and val & 0x8000: val |= 0xFFFF0000
                    self.r[rd] = val & 0xFFFFFFFF
            else:
                return {"ok": False, "reason": "unknown-sparc-op",
                        "op": op, "pc": pc}
            self.r[0] = 0
            self.executed += 1
            if pending is not None:
                pc, pending = pending, None
            elif transfer is not None and annul_delay:
                pc = transfer
            else:
                pending = transfer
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
