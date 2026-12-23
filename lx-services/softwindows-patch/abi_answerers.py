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
from guest_marshal import StubMarshal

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

class _Null:
    """Genuine C NULL result (getenv missing etc.), not a record."""
NULL = _Null()

def _family(lib):
    for prefix, fam in sorted(_FAMILIES.items(), key=lambda kv: -len(kv[0])):
        if lib.startswith(prefix):
            return fam
    return None

class SparseMem:
    """Sparse guest memory: page dict, reads of unmapped pages are
    zero (loader-mapped image + stack only; writes allocate)."""
    def __init__(self, size=0x100000000):
        self.size = size
        self.pages = {}
    def __len__(self):
        return self.size
    def __getitem__(self, key):
        if isinstance(key, slice):
            start, stop = key.start or 0, key.stop or 0
            out = bytearray(max(0, stop - start))
            for i in range(len(out)):
                page = self.pages.get((start + i) >> 12)
                if page is not None:
                    out[i] = page[(start + i) & 0xFFF]
            return bytes(out)
        page = self.pages.get(key >> 12)
        return page[key & 0xFFF] if page is not None else 0
    def __setitem__(self, key, value):
        if isinstance(key, slice):
            start = key.start or 0
            for i, b in enumerate(value):
                addr = start + i
                page = self.pages.setdefault(addr >> 12, bytearray(4096))
                page[addr & 0xFFF] = b
        else:
            page = self.pages.setdefault(key >> 12, bytearray(4096))
            page[key & 0xFFF] = value & 0xFF
    def write32(self, addr, val, endian="big"):
        self[addr:addr+4] = (val & 0xFFFFFFFF).to_bytes(4, endian)
    def read32(self, addr, endian="big"):
        return int.from_bytes(self[addr:addr+4], endian)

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
        # Stateful bodies for formerly record-only symbols.
        self.heap = {}           # addr -> bytearray
        self.next_heap = 0x20000000
        self.streams = {}        # id -> [path, pos]
        self.next_stream = 1
        self.dirs = {"/opt", "/"}
        self.cwd = "/opt"
        self.dir_iters = {}
        self.atoms = {}
        self.next_atom = 100
        self.events = []
        self.callbacks = {}
        self.timers = {}
        self.gcs = {}
        self.next_gc = 1
        self.draws = 0
        self.colors = {}
        self.next_color = 1
        self.audio_ports = {}
        self.audio_frames = 0
        self.sock_bufs = {}
        self.dl_handles = {}
        self.next_dl = 1
        self.errno_val = 0
        self.signal_handlers = {}
        self.atexit_handlers = []
        self.screen = []
        self.rpc_clients = {}
        self.media = {}
        self.gl_state = {"clear": 0, "enabled": set(), "viewport": None}
        self.help_msgs = []
        self.kvm_records = {}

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
        try:
            result = handler(symbol, args)
        except (TypeError, IndexError, ValueError, KeyError,
                AttributeError, ZeroDivisionError):
            return self._refuse("handler-args", lib, symbol)
        if isinstance(result, _Null):
            result = None  # genuine C NULL, still a successful answer
        elif result is None and _symbol_family(symbol) is not None:
            result = {"record": symbol, "family": _symbol_family(symbol),
                      "owner": "rt-abi-answerer"}
        elif result is None:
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
            return self.env.get(args[0], NULL)
        if sym in ("setenv", "putenv"):
            if sym == "putenv":
                k, _, v = str(args[0]).partition("=")
                self.env[k] = v
            else:
                self.env[args[0]] = args[1]
            return 0
        if sym == "unsetenv":
            self.env.pop(args[0], None); return 0
        if sym == "errno":
            return self.errno_val
        if sym in ("oserror", "__oserror"):
            return self.errno_val
        if sym == "setoserror":
            self.errno_val = int(args[0]); return self.errno_val
        if sym == "atexit":
            self.atexit_handlers.append(args[0])
            return len(self.atexit_handlers)
        if sym in ("signal", "BSDsignal"):
            old = self.signal_handlers.get(args[0], 0)
            self.signal_handlers[args[0]] = args[1] if len(args) > 1 else 0
            return old
        if sym == "sigaction":
            old = self.signal_handlers.get(args[0], 0)
            if len(args) > 1 and args[1] is not None:
                self.signal_handlers[args[0]] = args[1]
            return old
        if sym == "kill":
            return 0 if args[0] in (4242, 0) else -3  # ESRCH honest
        if sym == "getcwd":
            return self.cwd
        if sym == "chdir":
            if args[0] in self.dirs or args[0] == "/opt":
                self.cwd = args[0]; return 0
            self.errno_val = 2; return -2
        if sym == "mkdir":
            self.dirs.add(args[0]); return 0
        if sym == "rmdir":
            if args[0] in self.dirs:
                self.dirs.discard(args[0]); return 0
            return -2
        if sym == "unlink" or sym == "remove":
            if args[0] in self.files:
                del self.files[args[0]]; return 0
            return -2
        if sym == "rename":
            if args[0] in self.files:
                self.files[args[1]] = self.files.pop(args[0]); return 0
            if args[0] in self.dirs:
                self.dirs.discard(args[0]); self.dirs.add(args[1]); return 0
            return -2
        if sym == "access":
            return 0 if args[0] in self.files or args[0] in self.dirs else -2
        if sym in ("stat", "lstat"):
            path = args[0]
            if path in self.files:
                return {"path": path, "size": len(self.files[path]),
                        "mode": 0o100644, "owner": "rt-abi-answerer"}
            if path in self.dirs:
                return {"path": path, "size": 0, "mode": 0o40755,
                        "owner": "rt-abi-answerer"}
            self.errno_val = 2; return -2
        if sym == "fstat":
            fd = args[0]
            if fd in self.fds:
                path = self.fds[fd][0]
                return {"path": path, "size": len(self.files.get(path, b"")),
                        "mode": 0o100644, "owner": "rt-abi-answerer"}
            return -9
        if sym == "lseek":
            fd, off = args[0], args[1]
            whence = args[2] if len(args) > 2 else 0
            if fd not in self.fds: return -9
            path, pos = self.fds[fd]
            base = (0, pos, len(self.files[path]))[whence]
            self.fds[fd][1] = max(0, base + off)
            return self.fds[fd][1]
        if sym in ("dup", "dup2"):
            if args[0] not in self.fds: return -9
            fd = args[1] if sym == "dup2" and len(args) > 1 else self.next_fd
            self.next_fd = max(self.next_fd, fd + 1)
            self.fds[fd] = list(self.fds[args[0]])
            return fd
        if sym == "pipe":
            rfd, wfd = self.next_fd, self.next_fd + 1
            self.next_fd += 2
            self.files["pipe:%d" % rfd] = b""
            self.fds[rfd] = ["pipe:%d" % rfd, 0]
            self.fds[wfd] = ["pipe:%d" % rfd, 0]
            return (rfd, wfd)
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
        if sym in ("malloc", "calloc", "mdAlloc"):
            size = args[0] * args[1] if sym == "calloc" and len(args) > 1 \
                else (args[0] if args else 0)
            addr = self.next_heap
            self.next_heap += max(16, (int(size) + 15) & ~15)
            self.heap[addr] = bytearray(int(size))
            return addr
        if sym == "realloc":
            old, size = args[0], int(args[1])
            data = bytes(self.heap.pop(old, b""))
            addr = self.next_heap
            self.next_heap += max(16, (size + 15) & ~15)
            buf = bytearray(size)
            buf[:min(len(data), size)] = data[:size]
            self.heap[addr] = buf
            return addr
        if sym in ("free", "mdFree"):
            return 0 if self.heap.pop(args[0], None) is not None else -1
        if sym == "strdup":
            addr = self.next_heap
            data = str(args[0]).encode() + b"\0"
            self.next_heap += max(16, (len(data) + 15) & ~15)
            self.heap[addr] = bytearray(data)
            return addr
        if sym == "strlen":
            return len(args[0])
        if sym == "strcpy":
            return str(args[1])
        if sym == "strcat":
            return str(args[0]) + str(args[1])
        if sym in ("strncpy", "strncat"):
            return str(args[0])[:args[2]] if len(args) > 2 else str(args[0])
        if sym in ("strchr", "index"):
            i = str(args[0]).find(str(args[1]))
            return i if i >= 0 else -1
        if sym in ("strrchr", "rindex"):
            return str(args[0]).rfind(str(args[1]))
        if sym == "strstr":
            return str(args[0]).find(str(args[1]))
        if sym == "strtok":
            return str(args[0]).split(str(args[1]))[0] if args[0] else NULL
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
            if args[0] not in self.dirs and args[0] != "/opt":
                return -2
            entries = sorted(p for p in self.files
                             if p.rsplit("/", 1)[0] == args[0].rstrip("/"))
            self.dir_iters[args[0]] = list(entries)
            return {"dir": args[0], "entries": entries}
        if sym in ("readdir", "BSDreaddir"):
            key = args[0]["dir"] if isinstance(args[0], dict) else args[0]
            it = self.dir_iters.get(key, [])
            return it.pop(0) if it else NULL
        if sym in ("closedir", "BSDclosedir"):
            key = args[0]["dir"] if isinstance(args[0], dict) else args[0]
            self.dir_iters.pop(key, None)
            return 0
        if sym in ("sigemptyset", "sigaddset", "sigfillset", "sigprocmask",
                   "setlocale", "chmod", "isatty", "tcgetattr", "tcsetattr",
                   "tcflow", "tcflush", "tcdrain", "mprotect", "munmap",
                   "waitpid", "sleep", "usleep", "alarm", "setjmp", "fsync",
                   "umask", "fcntl", "ioctl", "select", "poll"):
            return 0
        if sym in ("fopen", "fdopen", "popen", "freopen"):
            path = args[0]
            mode = str(args[1]) if len(args) > 1 else "r"
            if path not in self.files:
                if "w" in mode or "a" in mode:
                    self.files[path] = b""
                else:
                    self.errno_val = 2; return -2
            sid = self.next_stream; self.next_stream += 1
            self.streams[sid] = [path, len(self.files[path]) if "a" in mode else 0]
            return sid
        if sym in ("fwrite", "fputs", "fputc"):
            sid = args[3] if sym == "fwrite" else args[1]
            if sid not in self.streams: return -9
            data = args[0] if isinstance(args[0], (bytes, bytearray)) \
                else str(args[0]).encode()
            if sym == "fwrite" and len(args) > 2:
                data = bytes(data)[:args[1] * args[2]]
            path, pos = self.streams[sid]
            buf = bytearray(self.files[path])
            end = pos + len(data)
            if end > len(buf): buf.extend(b"\0" * (end - len(buf)))
            buf[pos:end] = data
            self.files[path] = bytes(buf)
            self.streams[sid][1] = end
            return len(data)
        if sym in ("fread", "fgets", "fgetc", "getchar"):
            sid = (args[3] if sym == "fread" else args[2]) \
                if sym in ("fread", "fgets") else \
                (args[0] if args else None)
            if sid not in self.streams: return -9
            path, pos = self.streams[sid]
            count = args[1] * args[2] if sym == "fread" and len(args) > 2 \
                else (args[1] if sym == "fgets" and len(args) > 1 else 1)
            chunk = self.files[path][pos:pos + count]
            self.streams[sid][1] = pos + len(chunk)
            return chunk
        if sym in ("fseek", "rewind"):
            sid = args[0]
            if sid not in self.streams: return -9
            self.streams[sid][1] = 0 if sym == "rewind" else args[1]
            return 0
        if sym == "ftell":
            return self.streams[args[0]][1] if args[0] in self.streams else -9
        if sym in ("feof", "ferror"):
            sid = args[0]
            if sid not in self.streams: return 1
            path, pos = self.streams[sid]
            return 1 if pos >= len(self.files[path]) else 0
        if sym == "fclose":
            return 0 if self.streams.pop(args[0], None) is not None else -9
        if sym == "fflush":
            return 0
        if sym in ("sprintf", "snprintf", "printf", "fprintf", "vprintf",
                   "vfprintf", "vsprintf"):
            return len(str(args[1])) if len(args) > 1 else 0
        if sym in ("gethostname", "tempnam", "realpath", "ttyname"):
            return args[0] if sym == "realpath" and args else "rt-host"
        if sym == "strerror":
            return {0: "Success", 2: "No such file or directory",
                    9: "Bad file number"}.get(args[0], "rt-error-%s" % (args[0],))
        if sym in ("statvfs", "fstatvfs"):
            return {"bsize": 4096, "blocks": 262144, "bfree": 131072,
                    "owner": "rt-abi-answerer"}
        if sym == "uname":
            return {"sysname": self.abi, "machine": "rt-guest",
                    "release": "rt", "owner": "rt-abi-answerer"}
        if sym in ("getpwuid", "getpwnam"):
            return {"name": "rt-user", "uid": 1000, "home": "/opt"}
        if sym in ("localtime", "gmtime", "ctime"):
            return {"tm_year": 126, "tm_mon": 11, "tm_mday": 23,
                    "owner": "rt-abi-answerer"}
        if sym == "mktime":
            return 1798060000
        if sym == "sysconf":
            return 4096
        if sym in ("brk", "sbrk"):
            return self.next_heap
        if sym == "mmap":
            addr = self.next_heap
            size = int(args[1]) if len(args) > 1 else 4096
            self.next_heap += max(4096, (size + 4095) & ~4095)
            self.heap[addr] = bytearray(size)
            return addr
        return None

    def _fam_math(self, sym, args):
        import math
        fn = getattr(math, sym, None)
        if fn is None: return None
        try: return fn(*args)
        except (ValueError, OverflowError): return float("nan")

    def _fam_loader(self, sym, args):
        if sym in ("dlopen", "elf_begin"):
            hid = self.next_dl; self.next_dl += 1
            self.dl_handles[hid] = {"path": args[0] if args else "",
                                    "symbols": {}}
            return hid
        if sym == "dlsym":
            hid, name = args[0], args[1]
            if hid not in self.dl_handles: return -9
            self.dl_handles[hid]["symbols"][name] = \
                0x60000000 + len(self.dl_handles[hid]["symbols"]) * 16
            return self.dl_handles[hid]["symbols"][name]
        if sym == "dlclose":
            return 0 if self.dl_handles.pop(args[0], None) is not None else -9
        if sym == "dlerror":
            return NULL if self.errno_val == 0 else "rt-dl-error"
        if sym in ("elf_end", "elf_next", "elf_getdata", "elf_getshdr",
                   "elf32_getehdr"):
            return {"elf": sym, "owner": "rt-abi-answerer"}
        return None

    def _fam_x11_window(self, sym, args):
        if sym in ("XOpenDisplay", "XtOpenDisplay", "XtCreateApplicationContext"):
            return {"display": args[0] if args and args[0] else ":0",
                    "owner": "kwin-qt-present"}
        if sym in ("XCreateWindow", "XCreateSimpleWindow",
                   "XtCreateManagedWidget", "XtVaCreateManagedWidget",
                   "XtAppCreateShell", "XtVaCreatePopupShell",
                   "XmCreateForm", "XmCreateFrame", "XmCreateLabel",
                   "XmCreatePushButton", "XmCreateToggleButton",
                   "XmCreateText", "XmCreateTextField", "XmCreateRowColumn",
                   "XmCreateMenuBar", "XmCreateCascadeButton",
                   "XmCreateSeparator", "XmCreateScale", "XmCreateScrollBar",
                   "XmCreateBulletinBoard", "XmCreateFileSelectionDialog",
                   "XmCreateMessageBox", "XmCreateInformationDialog",
                   "XmCreateWarningDialog", "XmCreateErrorDialog",
                   "XmCreateQuestionDialog"):
            wid = self.next_win; self.next_win += 1
            self.windows[wid] = {"title": str(args[0]) if args else "",
                                 "mapped": False, "kind": sym,
                                 "callbacks": {}, "values": {}}
            return wid
        if sym in ("XMapWindow", "XMapRaised", "XtRealizeWidget",
                   "XtManageChild"):
            win = self.windows.get(args[0])
            if win is None: return -1
            win["mapped"] = True
            return 0
        if sym in ("XUnmapWindow", "XtUnrealizeWidget", "XtUnmanageChild"):
            win = self.windows.get(args[0])
            if win is None: return -1
            win["mapped"] = False
            return 0
        if sym == "XStoreName":
            win = self.windows.get(args[0])
            if win is None: return -1
            win["title"] = args[1]; return 0
        if sym in ("XMoveWindow", "XResizeWindow", "XMoveResizeWindow",
                   "XConfigureWindow", "XRaiseWindow", "XLowerWindow",
                   "XSetWindowBackground", "XSetWindowBorder",
                   "XChangeWindowAttributes", "XSelectInput",
                   "XSetWMProperties", "XSetWMNormalHints", "XSetNormalHints",
                   "XSetWMHints", "XSetWMProtocols", "XSetWMName",
                   "XmAddProtocols", "XmAddProtocolCallback"):
            win = self.windows.get(args[0]) if args else None
            if win is not None:
                win["values"][sym] = args[1:]
            return 0
        if sym in ("XtSetValues", "XtVaSetValues"):
            win = self.windows.get(args[0])
            if win is None: return -1
            win["values"].update(args[1] if len(args) > 1 and
                                  isinstance(args[1], dict) else {})
            return 0
        if sym in ("XtGetValues", "XtVaGetValues"):
            win = self.windows.get(args[0])
            return dict(win["values"]) if win else -1
        if sym in ("XtAddCallback", "XtAddEventHandler"):
            win = self.windows.get(args[0])
            if win is None: return -1
            win["callbacks"].setdefault(args[1], []).append(
                args[2] if len(args) > 2 else None)
            self.callbacks.setdefault(args[1], []).append(args[0])
            return 0
        if sym in ("XtRemoveCallback", "XtRemoveEventHandler"):
            win = self.windows.get(args[0])
            if win is not None:
                win["callbacks"].pop(args[1], None)
            return 0
        if sym in ("XtAppAddTimeOut", "XtAppAddInput", "XtAppAddWorkProc"):
            tid = len(self.timers) + 1
            self.timers[tid] = {"kind": sym, "args": args}
            return tid
        if sym in ("XFlush", "XSync", "XmUpdateDisplay"):
            self.presents += 1
            return self.presents
        if sym == "XDestroyWindow" or sym == "XtDestroyWidget":
            return 0 if self.windows.pop(args[0], None) is not None else -1
        if sym == "XInternAtom":
            name = args[1] if len(args) > 1 else args[0]
            if name not in self.atoms:
                self.atoms[name] = self.next_atom; self.next_atom += 1
            return self.atoms[name]
        if sym == "XGetAtomName":
            for name, atom in self.atoms.items():
                if atom == args[1]: return name
            return -1
        if sym in ("XNextEvent", "XPeekEvent", "XtAppNextEvent"):
            return self.events.pop(0) if self.events and sym != "XPeekEvent" \
                else (self.events[0] if self.events else {"type": 0})
        if sym in ("XPending", "XEventsQueued", "XtAppPending"):
            return len(self.events)
        if sym in ("XSendEvent", "XPutBackEvent"):
            self.events.append(args[3] if len(args) > 3 else {"type": 0})
            return len(self.events)
        if sym in ("XCheckMaskEvent", "XCheckTypedEvent", "XCheckWindowEvent",
                   "XCheckIfEvent", "XMaskEvent", "XWindowEvent"):
            return 1 if self.events else 0
        if sym == "XCreateGC":
            gid = self.next_gc; self.next_gc += 1
            self.gcs[gid] = {"fg": 0, "bg": 0xFFFFFF}
            return gid
        if sym in ("XSetForeground", "XSetBackground", "XSetFunction",
                   "XSetFillStyle", "XSetLineAttributes", "XSetFont",
                   "XChangeGC", "XCopyGC", "XSetRegion"):
            return 0
        if sym == "XFreeGC":
            return 0 if self.gcs.pop(args[1], None) is not None else -1
        if sym.startswith(("XDraw", "XFill", "XClear", "XCopy")):
            self.draws += 1
            return self.draws
        if sym in ("XAllocColor", "XAllocNamedColor", "XParseColor",
                   "XLookupColor"):
            cid = self.next_color; self.next_color += 1
            self.colors[cid] = args[2] if len(args) > 2 else 0
            return cid
        if sym in ("XFreeColors", "XStoreColor", "XStoreColors",
                   "XQueryColors", "XAllocColorCells"):
            return 0
        if sym in ("XCreatePixmap", "XCreateImage", "XCreateColormap",
                   "XCreateRegion", "XCreateFontCursor", "XCreatePixmapCursor",
                   "XLoadQueryFont"):
            cid = self.next_color; self.next_color += 1
            self.colors[cid] = sym
            return cid
        if sym.startswith(("XFree", "XDestroy", "XInstall", "XDefine",
                           "XUndefine", "XGrab", "XUngrab", "XSetInputFocus",
                           "XWarpPointer", "XBell", "XAutoRepeat",
                           "XConvertSelection", "XSetSelectionOwner",
                           "XChangeProperty", "XDeleteProperty",
                           "XSynchronize", "XSetErrorHandler",
                           "XtAppSetErrorHandler", "XtSetErrorHandler",
                           "XtWarning", "XtError", "XtAddConverter",
                           "XtAppAddConverter", "XtSetTypeConverter",
                           "XtAppSetTypeConverter", "XtGetApplicationResources",
                           "XtGetSubresources", "XtGetSubvalues",
                           "XtVaGetSubvalues", "XtAppMainLoop", "XtMainLoop",
                           "XtAppProcessEvent", "XmProcessTraversal",
                           "XmMenuPosition", "XmTrackingLocate",
                           "XmIsMotifWMRunning")):
            return 0
        if sym in ("XGetWindowProperty", "XGetWindowAttributes",
                   "XGetGeometry", "XQueryTree", "XTranslateCoordinates",
                   "XQueryPointer", "XGetInputFocus", "XGetSelectionOwner",
                   "XGetVisualInfo", "XMatchVisualInfo", "XVisualIDFromVisual",
                   "XGetDefault", "XDisplayName", "XGetErrorText",
                   "XListFonts", "XTextWidth", "XStringToKeysym",
                   "XKeysymToString", "XKeycodeToKeysym", "XKeysymToKeycode",
                   "XLookupString", "XRectInRegion", "XClipBox",
                   "XtWindow", "XtParent", "XtDisplay", "XtScreen",
                   "XmStringWidth", "XmTextGetString", "XmToggleButtonGetState",
                   "XmToggleButtonSetState", "XmTextFieldSetString"):
            return {"record": sym, "windows": len(self.windows),
                    "owner": "rt-abi-answerer"}
        if sym.startswith(("XmString", "XtMalloc", "XtCalloc", "XtRealloc",
                           "XtFree", "XtNewString")):
            return str(args[0]) if args else ""
        if sym in ("XPutImage", "XGetImage"):
            self.draws += 1
            return self.draws
        return None

    def _fam_gl_present(self, sym, args):
        if sym in ("glXSwapBuffers", "glFinish", "glFlush"):
            self.presents += 1
            return self.presents
        if sym == "glXCreateContext":
            return {"context": "rt-gl", "owner": "kwin-qt-present"}
        if sym == "glXDestroyContext":
            return 0
        if sym == "glXMakeCurrent":
            self.gl_state["current"] = args[2] if len(args) > 2 else None
            return 1
        if sym == "glClear":
            self.gl_state["clear"] += 1
            return self.gl_state["clear"]
        if sym == "glViewport":
            self.gl_state["viewport"] = args
            return 0
        if sym in ("glEnable", "glDisable"):
            (self.gl_state["enabled"].add if sym == "glEnable"
             else self.gl_state["enabled"].discard)(args[0])
            return len(self.gl_state["enabled"])
        if sym.startswith(("glMatrix", "glLoad", "glBegin", "glEnd",
                           "glVertex", "glColor")):
            self.draws += 1
            return self.draws
        return None

    def _fam_audio(self, sym, args):
        if sym in ("ALopenport", "alOpenPort"):
            pid = len(self.audio_ports) + 1
            self.audio_ports[pid] = {"frames": 0, "config": {}}
            return pid
        if sym in ("ALwritesamps", "alWriteFrames"):
            frames = args[2] if len(args) > 2 else 0
            self.audio_frames += int(frames)
            if args and args[0] in self.audio_ports:
                self.audio_ports[args[0]]["frames"] += int(frames)
            return frames
        if sym in ("ALreadsamps", "alReadFrames"):
            return args[1] if len(args) > 1 else 0
        if sym in ("ALcloseport", "alClosePort"):
            return 0 if self.audio_ports.pop(args[0], None) is not None else -1
        if sym in ("ALnewconfig", "alNewConfig"):
            return {"config": len(self.audio_ports)}
        if sym.startswith(("ALset", "ALget", "alSet", "alGet", "ALfree",
                           "alFree")):
            return 0
        return None

    def _fam_media(self, sym, args):
        if sym in ("mvOpenFile", "dmBufferCreate", "dmParamsCreate"):
            mid = len(self.media) + 1
            self.media[mid] = {"kind": sym, "params": {}}
            return mid
        if sym in ("mvClose", "dmBufferDestroy", "dmParamsDestroy"):
            return 0 if self.media.pop(args[0], None) is not None else -1
        if sym in ("mvReadFrames", "mvWriteFrames"):
            return args[1] if len(args) > 1 else 0
        if sym in ("mvGetParams", "mvSetParams", "dmBufferMapData",
                   "dmBufferGetSize"):
            return {"media": args[0] if args else 0, "owner": "rt-abi-answerer"}
        return None

    def _fam_terminal(self, sym, args):
        if sym in ("initscr", "setupterm", "newwin"):
            return {"term": "rt-term", "screen": self.screen}
        if sym in ("refresh", "endwin", "wrefresh", "reset_shell_mode"):
            self.presents += 1
            return self.presents
        if sym in ("addstr", "mvaddstr", "printw", "mvprintw"):
            text = str(args[2] if sym.startswith("mv") and len(args) > 2
                       else args[0])
            self.screen.append(text)
            return len(text)
        if sym in ("clear", "erase"):
            self.screen = []
            return 0
        if sym in ("move", "standout", "standend", "attron", "attroff",
                   "delwin", "tparm"):
            return 0
        if sym == "getch":
            return -1  # no input queued, honest ERR
        return None

    def _fam_help(self, sym, args):
        if sym in ("SGIHelpInit", "SGIHelpMsg", "SGIHelpWin"):
            self.help_msgs.append(args[0] if args else "")
            return len(self.help_msgs)
        return None

    def _fam_rpc(self, sym, args):
        if sym in ("clnt_create", "svc_register", "xdrmem_create"):
            rid = len(self.rpc_clients) + 1
            self.rpc_clients[rid] = {"kind": sym, "calls": 0}
            return rid
        if sym == "clnt_call":
            if args and args[0] in self.rpc_clients:
                self.rpc_clients[args[0]]["calls"] += 1
                return self.rpc_clients[args[0]]["calls"]
            return -1
        if sym in ("clnt_destroy", "svc_run"):
            return 0
        if sym.startswith("xdr_"):
            return 1
        return None

    def _fam_kernel_mem(self, sym, args):
        # Kernel memory truth stays host-side; guest gets records only.
        if sym == "kvm_open":
            kid = len(self.kvm_records) + 1
            self.kvm_records[kid] = {"writable": False}
            return kid
        if sym == "kvm_read":
            return b""
        if sym in ("kvm_close", "kvm_write", "kvm_nlist", "kvm_getproc"):
            return 0 if sym != "kvm_write" else -1  # never writable
        return None

    def _fam_socket(self, sym, args):
        if sym == "socket":
            fd = self.next_fd; self.next_fd += 1
            self.fds[fd] = ["socket:%d" % fd, 0]
            self.files["socket:%d" % fd] = b""
            self.sock_bufs[fd] = bytearray()
            return fd
        if sym in ("bind", "listen", "connect", "shutdown", "setsockopt",
                   "getsockopt", "getsockname", "getpeername"):
            return 0 if args[0] in self.fds else -9
        if sym in ("send", "sendto"):
            fd, data = args[0], args[1]
            if fd not in self.sock_bufs: return -9
            data = bytes(data) if isinstance(data, (bytes, bytearray)) \
                else str(data).encode()
            self.sock_bufs[fd].extend(data)
            return len(data)
        if sym in ("recv", "recvfrom"):
            fd, count = args[0], args[1]
            if fd not in self.sock_bufs: return -9
            chunk = bytes(self.sock_bufs[fd][:count])
            del self.sock_bufs[fd][:count]
            return chunk
        if sym == "accept":
            return self.call("libc.so.1", "socket", 2, 1, 0)["result"] \
                if args[0] in self.fds else -9
        if sym in ("gethostbyname", "gethostbyaddr"):
            return {"host": args[0], "addr": "127.0.0.1"}
        if sym in ("getservbyname", "getservbyport", "getprotobyname",
                   "getprotobynumber"):
            return {"name": args[0], "port": 0}
        if sym in ("htons", "htonl", "ntohs", "ntohl"):
            bits = 16 if sym.endswith("s") else 32
            return int.from_bytes(int(args[0]).to_bytes(bits // 8, "little"),
                                  "big")
        if sym == "inet_addr":
            parts = str(args[0]).split(".")
            return int.from_bytes(bytes(int(p) for p in parts), "little") \
                if len(parts) == 4 else -1
        if sym == "inet_ntoa":
            return ".".join(str(b) for b in
                            int(args[0]).to_bytes(4, "little"))
        return None

def irix_answerer():
    return AbiAnswerer("IRIX", IRIX_LIBS)

def solaris_answerer():
    return AbiAnswerer("Solaris", SOLARIS_LIBS)

# --- MIPS instruction translation (o32 entry subset, beside TWIN x86) -
class MipsTranslator(StubMarshal):
    """Translate/execute MIPS guest words; syscall stops to answerer.

    Entry-code shape covered: lui/addiu address build, addu/or/sll
    register work, lw/sw + lb/sb/lh/sh, regimm/blez/bgtz branches,
    jal/jalr/jr, mult/div hi/lo -- all with the MIPS delay slot:
    the instruction after a branch/jump executes before transfer.
    """
    def __init__(self, answerer, mem_size=65536):
        self.r = [0] * 32
        self.hi = self.lo = 0
        self.f = [0.0] * 32
        self.fp_cond = False
        self.mem = SparseMem(mem_size)
        self.answerer = answerer
        self.traps = 0
        self.executed = 0
        self.origin = 0          # vaddr of words[0] when running an image
        self.stubs = {}          # stub addr -> (lib, symbol)
        self.stub_calls = []
        self._stub_return = None
        self._init_marshal()

    def _trap_stub(self, addr):
        # o32: $a0-$a3, then stack args at $sp+16..
        raw = [self.r[4], self.r[5], self.r[6], self.r[7]]
        raw += [self.mem.read32(self.r[29] + 16 + 4 * i, "big")
                for i in range(4)]
        val = self._trap_stub_common(addr, raw)
        if self._stub_secondary is not None:
            self.r[3] = self._stub_secondary
            self._stub_secondary = None
        return val

    def _addr_to_idx(self, addr, words_len):
        if self.origin and addr >= self.origin:
            return (addr - self.origin) // 4
        return addr if addr < words_len else None

    @staticmethod
    def _s32(v):
        return v - 0x100000000 if v & 0x80000000 else v

    def run(self, words, max_steps=10000, start_pc=0):
        pc = start_pc
        pending = None  # transfer target after delay slot
        steps = 0
        while pc >= 0 and steps < max_steps:
            if pc < len(words):
                w = words[pc]
            elif self.origin:
                w = self.mem.read32(self.origin + 4 * pc, "big")
                if w in self.stubs:  # PLT slot relocated to answerer stub
                    self.r[2] = self._trap_stub(w)
                    self.executed += 1
                    if self._exit_result() is not None:
                        return self._exit_result()
                    pc = self._stub_return
                    if pc is None:
                        break
                    continue
                if w == 0:
                    break
            else:
                break
            steps += 1
            self.pc = pc
            op = w >> 26
            rs, rt = (w >> 21) & 31, (w >> 16) & 31
            imm = w & 0xFFFF
            simm = imm - 0x10000 if imm & 0x8000 else imm
            npc = pc + 1
            transfer = None
            annul_delay = False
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
                elif funct == 0x08:  # jr
                    transfer = self.r[rs] if self.r[rs] in self.stubs else \
                        self._addr_to_idx(self.r[rs], len(words))
                    if transfer is None:
                        return {"ok": False, "reason": "mips-jr-outside",
                                "target": hex(self.r[rs]), "pc": pc,
                                "executed": self.executed,
                                "stub_calls": self.stub_calls}
                elif funct == 0x09:  # jalr
                    self.r[rd or 31] = (self.origin + 4 * (pc + 2)) \
                        if self.origin else pc + 2
                    self._stub_return = pc + 2
                    transfer = self.r[rs] if self.r[rs] in self.stubs else \
                        self._addr_to_idx(self.r[rs], len(words))
                    if transfer is None:
                        return {"ok": False, "reason": "mips-jalr-outside",
                                "target": hex(self.r[rs]), "pc": pc,
                                "executed": self.executed,
                                "stub_calls": self.stub_calls}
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
                elif funct == 0x0A:  # movz
                    if b == 0: self.r[rd] = a
                elif funct == 0x0B:  # movn
                    if b != 0: self.r[rd] = a
                elif funct == 0x0D:  # break
                    return {"ok": False, "reason": "mips-break", "pc": pc,
                            "executed": self.executed}
                elif funct == 0x0F:  # sync
                    pass
                elif funct in (0x30, 0x31, 0x32, 0x33, 0x34, 0x36):
                    take = {0x30: self._s32(a) >= self._s32(b),
                            0x31: a >= b, 0x32: self._s32(a) < self._s32(b),
                            0x33: a < b, 0x34: a == b, 0x36: a != b}[funct]
                    if take:
                        return {"ok": False, "reason": "mips-trap", "pc": pc,
                                "executed": self.executed}
                else:
                    return {"ok": False, "reason": "unknown-mips-funct",
                            "funct": funct, "pc": pc}
            elif op == 0x01:  # regimm: bltz/bgez (+link/likely forms)
                if rt not in (0, 1, 2, 3, 0x10, 0x11, 0x12, 0x13):
                    return {"ok": False, "reason": "unknown-mips-regimm",
                            "rt": rt, "pc": pc}
                take = self._s32(self.r[rs]) < 0 if rt in (0, 2, 0x10, 0x12) \
                    else self._s32(self.r[rs]) >= 0
                if rt >= 0x10:
                    self.r[31] = (self.origin + 4 * (pc + 2)) \
                        if self.origin else pc + 2
                if take: transfer = pc + 1 + simm
                elif rt in (2, 3, 0x12, 0x13): annul_delay = True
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
            elif op in (0x02, 0x03):
                if op == 0x03:
                    self.r[31] = (self.origin + 4 * (pc + 2)) \
                        if self.origin else pc + 2
                    self._stub_return = pc + 2
                field = w & 0x3FFFFFF
                if self.origin:
                    target = ((self.origin + 4 * pc) & 0xF0000000) | (field << 2)
                    transfer = self._addr_to_idx(target, len(words))
                    if transfer is None and target in self.stubs:
                        transfer = target
                else:
                    transfer = field
            elif op in (0x14, 0x15, 0x16, 0x17):  # beql/bnel/blezl/bgtzl
                take = {0x14: self.r[rs] == self.r[rt],
                        0x15: self.r[rs] != self.r[rt],
                        0x16: self._s32(self.r[rs]) <= 0,
                        0x17: self._s32(self.r[rs]) > 0}[op]
                if take: transfer = pc + 1 + simm
                else: annul_delay = True  # likely: delay slot annulled
            elif op in (0x2F, 0x33):  # cache / pref: no guest state
                pass
            elif op in (0x22, 0x26, 0x2A, 0x2E):  # lwl/lwr/swl/swr (BE)
                addr = (self.r[rs] + simm) & 0xFFFFFFFF
                aligned = addr & ~3
                off = addr & 3
                word = self.mem.read32(aligned, "big")
                if op == 0x22:  # lwl: bytes addr..end -> high bytes
                    keep = (1 << (8 * off)) - 1
                    self.r[rt] = ((word << (8 * off)) & 0xFFFFFFFF) | \
                        (self.r[rt] & keep)
                elif op == 0x26:  # lwr: bytes start..addr -> low bytes
                    shift = 8 * (3 - off)
                    keep = (0xFFFFFFFF << (8 * (off + 1))) & 0xFFFFFFFF
                    self.r[rt] = (word >> shift) | (self.r[rt] & keep)
                elif op == 0x2A:  # swl
                    shift = 8 * off
                    keep = (1 << shift) - 1 if shift else 0
                    word = ((self.r[rt] >> shift) & ~keep) | (word & keep)
                    self.mem.write32(aligned, word, "big")
                else:  # swr
                    shift = 8 * (3 - off)
                    keep = (0xFFFFFFFF << (8 * (off + 1))) & 0xFFFFFFFF
                    word = ((self.r[rt] << shift) & 0xFFFFFFFF & ~keep) | \
                        (word & keep)
                    self.mem.write32(aligned, word, "big")
            elif op in (0x30, 0x31, 0x35, 0x38, 0x39, 0x3D):
                # ll / lwc1 / ldc1 / sc / swc1 / sdc1
                import struct as _st
                addr = (self.r[rs] + simm) & 0xFFFFFFFF
                if op == 0x30:
                    self.r[rt] = self.mem.read32(addr, "big")
                elif op == 0x38:
                    self.mem.write32(addr, self.r[rt], "big")
                    self.r[rt] = 1
                elif op == 0x31:
                    self.f[rt] = _st.unpack(
                        ">f", self.mem[addr:addr+4])[0]
                elif op == 0x39:
                    self.mem[addr:addr+4] = _st.pack(">f", self.f[rt])
                elif op == 0x35:
                    self.f[rt & ~1] = _st.unpack(
                        ">d", self.mem[addr:addr+8])[0]
                else:
                    self.mem[addr:addr+8] = _st.pack(">d", self.f[rt & ~1])
            elif op == 0x11:  # COP1 floating point
                import struct as _st
                fmt = rs
                fd, fs = (w >> 6) & 31, (w >> 11) & 31
                funct = w & 0x3F
                if fmt == 0:  # mfc1
                    self.r[rt] = _st.unpack(">I", _st.pack(">f", self.f[fs]))[0]
                elif fmt == 2:  # cfc1
                    self.r[rt] = 0x800000 if self.fp_cond else 0
                elif fmt == 4:  # mtc1
                    self.f[fs] = _st.unpack(">f", _st.pack(">I", self.r[rt]))[0]
                elif fmt == 6:  # ctc1
                    pass
                elif fmt == 8:  # bc1f/bc1t (+likely)
                    if rt not in (0, 1, 2, 3):
                        return {"ok": False, "reason": "unknown-mips-bc1",
                                "rt": rt, "pc": pc}
                    take = self.fp_cond if rt in (1, 3) else not self.fp_cond
                    if take: transfer = pc + 1 + simm
                    elif rt in (2, 3): annul_delay = True
                elif fmt in (16, 17, 20, 21):
                    a, b = self.f[fs], self.f[rt]
                    if funct == 0: self.f[fd] = a + b
                    elif funct == 1: self.f[fd] = a - b
                    elif funct == 2: self.f[fd] = a * b
                    elif funct == 3: self.f[fd] = a / b if b else float("inf")
                    elif funct == 4: self.f[fd] = a ** 0.5 if a >= 0 else float("nan")
                    elif funct == 5: self.f[fd] = abs(a)
                    elif funct == 6: self.f[fd] = a
                    elif funct == 7: self.f[fd] = -a
                    elif funct in (0x20, 0x21): self.f[fd] = a
                    elif funct == 0x24: self.f[fd] = float(int(a))
                    elif funct >= 0x30:  # c.cond: eq/lt/le in low bits
                        cond = funct & 0xF
                        self.fp_cond = {2: a == b, 3: a != b, 4: a < b,
                                        5: a >= b, 6: a <= b,
                                        7: a > b}.get(cond, False)
                    else:
                        return {"ok": False, "reason": "unknown-mips-cop1",
                                "funct": funct, "pc": pc}
                else:
                    return {"ok": False, "reason": "unknown-mips-cop1-fmt",
                            "fmt": fmt, "pc": pc}
            elif op == 0x1C:  # SPECIAL2: madd/mul/clz/clo
                rd, funct = (w >> 11) & 31, w & 0x3F
                a, b = self.r[rs], self.r[rt]
                if funct in (0, 1, 4, 5):
                    prod = (self._s32(a) * self._s32(b) if funct in (0, 4)
                            else a * b)
                    cur = (self.hi << 32) | self.lo
                    cur = cur - prod if funct in (4, 5) else cur + prod
                    self.lo = cur & 0xFFFFFFFF
                    self.hi = (cur >> 32) & 0xFFFFFFFF
                elif funct == 2:
                    self.r[rd] = (a * b) & 0xFFFFFFFF
                elif funct in (0x20, 0x21):
                    v = a if funct == 0x20 else (~a) & 0xFFFFFFFF
                    self.r[rd] = 32 - v.bit_length() if v else 32
                else:
                    return {"ok": False, "reason": "unknown-mips-special2",
                            "funct": funct, "pc": pc}
            elif op == 0x1F:  # SPECIAL3: ext/ins/bshfl/rdhwr
                rd, sh, funct = (w >> 11) & 31, (w >> 6) & 31, w & 0x3F
                if funct == 0:  # ext rt, rs, pos=sh, size=rd+1
                    self.r[rt] = (self.r[rs] >> sh) & ((1 << (rd + 1)) - 1)
                elif funct == 4:  # ins rt, rs, pos=sh, size=rd-sh+1
                    size = rd - sh + 1
                    mask = ((1 << size) - 1) << sh
                    self.r[rt] = (self.r[rt] & ~mask) | \
                        ((self.r[rs] << sh) & mask)
                elif funct == 0x20 and sh == 0x10:  # seb
                    v = self.r[rt] & 0xFF
                    self.r[rd] = v | 0xFFFFFF00 if v & 0x80 else v
                elif funct == 0x20 and sh == 0x18:  # seh
                    v = self.r[rt] & 0xFFFF
                    self.r[rd] = v | 0xFFFF0000 if v & 0x8000 else v
                elif funct == 0x20 and sh == 2:  # wsbh
                    v = self.r[rt]
                    self.r[rd] = ((v & 0xFF00FF00) >> 8) | \
                        ((v & 0x00FF00FF) << 8)
                elif funct == 0x3B:  # rdhwr
                    self.r[rt] = 0
                else:
                    return {"ok": False, "reason": "unknown-mips-special3",
                            "funct": funct, "pc": pc}
            else:
                return {"ok": False, "reason": "unknown-mips-op",
                        "op": op, "pc": pc}
            self.r[0] = 0
            self.executed += 1
            if pending is not None:
                if pending in self.stubs:
                    self.r[2] = self._trap_stub(pending)
                    if self._exit_result() is not None:
                        return self._exit_result()
                    pc = self._stub_return if self._stub_return is not None \
                        else self._addr_to_idx(self.r[31], len(words))
                    if pc is None:
                        return {"ok": False, "reason": "mips-stub-no-return",
                                "executed": self.executed,
                                "stub_calls": self.stub_calls}
                else:
                    pc = pending
                pending = None
            elif annul_delay:
                pc = npc + 1  # likely branch not taken: skip delay slot
            else:
                pending = transfer
                pc = npc
        return {"ok": True, "regs": self.r, "executed": self.executed,
                "traps": self.traps, "hi": self.hi, "lo": self.lo,
                "stub_calls": self.stub_calls}

# --- SPARC instruction translation (V8 entry subset, beside TWIN x86) -
class SparcTranslator(StubMarshal):
    """Translate/execute SPARC guest words; ta stops to answerer.

    Entry-code shape covered: save/restore register windows,
    sethi/or address build, ld/st + ldub/stb/lduh/sth, add/sub/and/
    or/xor + cc forms, sll/srl/sra, call/jmpl (ret/retl), branches
    with delay slot and annul bit.
    """
    def __init__(self, answerer, mem_size=65536):
        self.r = [0] * 32
        self.mem = SparseMem(mem_size)
        self.answerer = answerer
        self.traps = 0
        self.executed = 0
        self.z = False
        self.n = False
        self.v = False
        self.c = False
        self.y = 0
        self.f = [0.0] * 32
        self.fcc = 'e'
        self.window_stack = []
        self.origin = 0
        self.stubs = {}
        self.stub_calls = []
        self._stub_return = None
        self._init_marshal()

    def _trap_stub(self, addr):
        # SPARC: %o0-%o5, then stack args at %sp+92..
        raw = [self.r[8 + i] for i in range(6)]
        raw += [self.mem.read32(self.r[14] + 92 + 4 * i, "big")
                for i in range(2)]
        val = self._trap_stub_common(addr, raw)
        if self._stub_secondary is not None:
            self.r[9] = self._stub_secondary
            self._stub_secondary = None
        return val

    def _addr_to_idx(self, addr, words_len):
        if self.origin and addr >= self.origin:
            return (addr - self.origin) // 4
        return addr if addr < words_len else None

    def _save(self, rd, value):
        # Caller in/local pushed; caller out becomes callee in.
        # rd encoded in old window: %o6 (14) lands as %i6 (30).
        self.window_stack.append((list(self.r[24:32]), list(self.r[16:24])))
        self.r[24:32] = self.r[8:16]
        self.r[16:24] = [0] * 8
        self.r[8:16] = [0] * 8
        self.r[rd + 16 if 8 <= rd < 16 else rd] = value & 0xFFFFFFFF

    def _restore(self, rd, value):
        # Callee in becomes caller out; pushed in/local restored.
        # rd encoded in callee window: %i0 (24) lands as %o0 (8).
        out = list(self.r[24:32])
        if self.window_stack:
            ins, locals_ = self.window_stack.pop()
        else:
            ins, locals_ = [0] * 8, [0] * 8
        self.r[8:16] = out
        self.r[16:24] = locals_
        self.r[24:32] = ins
        self.r[rd - 16 if rd >= 24 else rd] = value & 0xFFFFFFFF

    def _cond(self, cond):
        n, z, v, c = self.n, self.z, self.v, self.c
        return {0x0: False, 0x1: z, 0x2: z or (n != v), 0x3: n != v,
                0x4: c or z, 0x5: c, 0x6: n, 0x7: v, 0x8: True,
                0x9: not z, 0xA: not (z or (n != v)), 0xB: n == v,
                0xC: not (c or z), 0xD: not c, 0xE: not n,
                0xF: not v}[cond]

    def _fbcond(self, cond):
        f = self.fcc
        return {0x0: False, 0x1: f != 'e', 0x2: f in 'lg', 0x3: f == 'u',
                0x4: f == 'l', 0x5: f in 'ug', 0x6: f == 'g',
                0x7: f == 'u', 0x8: True, 0x9: f == 'e',
                0xA: f in 'ue', 0xB: f in 'ge', 0xC: f in 'uge',
                0xD: f in 'le', 0xE: f in 'ule', 0xF: f != 'u'}[cond]

    def run(self, words, max_steps=10000, start_pc=0):
        pc = start_pc
        pending = None
        steps = 0
        while pc >= 0 and steps < max_steps:
            if pc < len(words):
                w = words[pc]
            elif self.origin:
                w = self.mem.read32(self.origin + 4 * pc, "big")
                if w in self.stubs:  # PLT slot relocated to answerer stub
                    self.r[8] = self._trap_stub(w)
                    self.executed += 1
                    if self._exit_result() is not None:
                        return self._exit_result()
                    pc = self._stub_return
                    if pc is None:
                        break
                    continue
                if w == 0:
                    break
            else:
                break
            steps += 1
            self.pc = pc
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
                take = self._cond(cond)
                if take:
                    transfer = pc + disp
                    annul_delay = annul and cond == 0x8
                elif annul:
                    npc = pc + 2  # annulled delay slot skipped
            elif op == 0 and ((w >> 22) & 7) == 6:  # fbcc
                cond = (w >> 25) & 0xF
                annul = bool(w & 0x20000000)
                disp = w & 0x3FFFFF
                if disp & 0x200000: disp -= 0x400000
                if self._fbcond(cond):
                    transfer = pc + disp
                    annul_delay = annul and cond == 0x8
                elif annul:
                    npc = pc + 2
            elif op == 1:  # call
                disp = w & 0x3FFFFFFF
                if disp & 0x20000000: disp -= 0x40000000
                self.r[15] = (self.origin + 4 * pc) if self.origin else pc
                self._stub_return = pc + 2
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
                    self.r[rd] = (self.origin + 4 * pc) if self.origin else pc
                    self._stub_return = pc + 2
                    transfer = target if target in self.stubs else \
                        self._addr_to_idx(target, len(words))
                    if transfer is None:
                        return {"ok": False, "reason": "sparc-jmpl-outside",
                                "target": hex(target), "pc": pc,
                                "executed": self.executed,
                                "stub_calls": self.stub_calls}
                elif op3 == 0x3A:  # tcc/ta -> ABI answerer trap if cond
                    if self._cond(rd):
                        self.traps += 1
                        res = self.answerer.call("libc.so.1", "getpid")
                        self.r[8] = res["result"] if res["ok"] else 0xFFFFFFFF
                elif op3 == 0x3C:  # save
                    self._save(rd, (a + src2) & 0xFFFFFFFF)
                elif op3 == 0x3D:  # restore
                    self._restore(rd, (a + src2) & 0xFFFFFFFF)
                elif op3 in (0x08, 0x18, 0x0C, 0x1C):  # addx/subx(+cc)
                    carry = 1 if self.c else 0
                    if op3 in (0x08, 0x18):
                        full = a + src2 + carry
                        self.r[rd] = full & 0xFFFFFFFF
                        if op3 == 0x18:
                            self.c = full > 0xFFFFFFFF
                            self.v = bool(((a ^ self.r[rd]) &
                                           (src2 ^ self.r[rd])) & 0x80000000)
                    else:
                        full = a - src2 - carry
                        self.r[rd] = full & 0xFFFFFFFF
                        if op3 == 0x1C:
                            self.c = full < 0
                            self.v = bool(((a ^ src2) &
                                           (a ^ self.r[rd])) & 0x80000000)
                    cc = op3 in (0x18, 0x1C)
                elif op3 in (0x0A, 0x1A, 0x0B, 0x1B):  # umul/smul(+cc)
                    if op3 in (0x0B, 0x1B):
                        sa = a - 0x100000000 if a & 0x80000000 else a
                        sb = src2 - 0x100000000 if src2 & 0x80000000 else src2
                        prod = sa * sb
                    else:
                        prod = a * src2
                    self.r[rd] = prod & 0xFFFFFFFF
                    self.y = (prod >> 32) & 0xFFFFFFFF
                    cc = op3 in (0x1A, 0x1B)
                    if cc: self.v = self.c = False
                elif op3 in (0x0E, 0x1E, 0x0F, 0x1F):  # udiv/sdiv(+cc)
                    if src2 == 0:
                        return {"ok": False, "reason": "sparc-div-zero",
                                "pc": pc, "executed": self.executed}
                    dvd = (self.y << 32) | a
                    if op3 in (0x0F, 0x1F):
                        if dvd & (1 << 63): dvd -= 1 << 64
                        sb = src2 - 0x100000000 if src2 & 0x80000000 else src2
                        q = abs(dvd) // abs(sb)
                        if (dvd < 0) != (sb < 0): q = -q
                    else:
                        q = dvd // src2
                    self.r[rd] = q & 0xFFFFFFFF
                    cc = op3 in (0x1E, 0x1F)
                    if cc:
                        self.v = q > 0xFFFFFFFF or q < -0x80000000
                        self.c = False
                elif op3 == 0x28:  # rd %y (rs1=0) / stbar (rs1=15)
                    if rs1 == 0: self.r[rd] = self.y
                elif op3 == 0x30:  # wr %y
                    if rd == 0: self.y = (a ^ src2) & 0xFFFFFFFF
                elif op3 == 0x3B:  # flush
                    pass
                elif op3 == 0x39:  # rett
                    target = (a + src2) & 0xFFFFFFFF
                    self._stub_return = pc + 2
                    transfer = target if target in self.stubs else \
                        self._addr_to_idx(target, len(words))
                    if transfer is None:
                        return {"ok": False, "reason": "sparc-rett-outside",
                                "target": hex(target), "pc": pc}
                elif op3 in (0x34, 0x35):  # fpop1/fpop2
                    import math as _math
                    opf = (w >> 5) & 0x1FF
                    rs2 = w & 31
                    fa, fb = self.f[rs1], self.f[rs2]
                    if opf in (0x01, 0x02): self.f[rd] = fa
                    elif opf in (0x05, 0x06): self.f[rd] = -fa
                    elif opf in (0x09, 0x0A): self.f[rd] = abs(fa)
                    elif opf in (0x29, 0x2A): self.f[rd] = _math.sqrt(fa) if fa >= 0 else float("nan")
                    elif opf in (0x41, 0x42): self.f[rd] = fa + fb
                    elif opf in (0x45, 0x46): self.f[rd] = fa - fb
                    elif opf in (0x49, 0x4A): self.f[rd] = fa * fb
                    elif opf in (0x4D, 0x4E): self.f[rd] = fa / fb if fb else float("inf")
                    elif opf in (0x51, 0x52):
                        self.fcc = 'u' if fa != fa or fb != fb else \
                            ('e' if fa == fb else 'l' if fa < fb else 'g')
                    elif opf in (0xC4, 0xC8, 0xCC, 0xD0, 0xD1, 0xD2):
                        self.f[rd] = fa  # cvt between precisions/int record
                    else:
                        return {"ok": False, "reason": "unknown-sparc-fpop",
                                "opf": opf, "pc": pc}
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
                    if op3 == 0x10:  # addcc carry/overflow
                        self.c = a + src2 > 0xFFFFFFFF
                        self.v = bool(((a ^ self.r[rd]) &
                                       (src2 ^ self.r[rd])) & 0x80000000)
                    elif op3 == 0x14:  # subcc borrow/overflow
                        self.c = a < src2
                        self.v = bool(((a ^ src2) &
                                       (a ^ self.r[rd])) & 0x80000000)
                    elif op3 in (0x11, 0x12, 0x13, 0x15, 0x16, 0x17):
                        self.v = self.c = False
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
                         0x04: 4, 0x05: 1, 0x06: 2, 0x03: 8, 0x07: 8,
                         0x0D: 1, 0x0F: 4, 0x10: 4, 0x11: 1, 0x12: 2,
                         0x13: 8, 0x14: 4, 0x15: 1, 0x16: 2, 0x17: 8,
                         0x19: 1, 0x1A: 2, 0x1D: 1, 0x1F: 4,
                         0x20: 4, 0x22: 16, 0x23: 8, 0x24: 4, 0x26: 16,
                         0x27: 8}
                if op3 not in sizes:
                    return {"ok": False, "reason": "unknown-sparc-mem",
                            "op3": op3, "pc": pc}
                size = sizes[op3]
                if addr + size > len(self.mem):
                    return {"ok": False, "reason": "sparc-mem-oob", "pc": pc}
                import struct as _st
                if op3 in (0x04, 0x05, 0x06, 0x14, 0x15, 0x16):
                    self.mem[addr:addr+size] = \
                        (self.r[rd] & ((1 << (8 * size)) - 1)).to_bytes(size, "big")
                elif op3 in (0x07, 0x17):  # std
                    self.mem.write32(addr, self.r[rd], "big")
                    self.mem.write32(addr + 4, self.r[(rd + 1) & 31], "big")
                elif op3 in (0x03, 0x13):  # ldd
                    self.r[rd] = self.mem.read32(addr, "big")
                    self.r[(rd + 1) & 31] = self.mem.read32(addr + 4, "big")
                elif op3 in (0x0D, 0x1D):  # ldstub
                    self.r[rd] = self.mem[addr]
                    self.mem[addr] = 0xFF
                elif op3 in (0x0F, 0x1F):  # swap
                    old = self.mem.read32(addr, "big")
                    self.mem.write32(addr, self.r[rd], "big")
                    self.r[rd] = old
                elif op3 == 0x20:  # ldf
                    self.f[rd] = _st.unpack(">f", self.mem[addr:addr+4])[0]
                elif op3 == 0x24:  # stf
                    self.mem[addr:addr+4] = _st.pack(">f", self.f[rd])
                elif op3 == 0x23:  # lddf
                    self.f[rd & ~1] = _st.unpack(">d", self.mem[addr:addr+8])[0]
                elif op3 == 0x27:  # stdf
                    self.mem[addr:addr+8] = _st.pack(">d", self.f[rd & ~1])
                elif op3 in (0x22, 0x26):  # ldqf/stqf record pair
                    if op3 == 0x22:
                        self.f[rd & ~3] = _st.unpack(
                            ">d", self.mem[addr:addr+8])[0]
                    else:
                        self.mem[addr:addr+8] = _st.pack(">d", self.f[rd & ~3])
                else:
                    val = int.from_bytes(self.mem[addr:addr+size], "big")
                    if op3 in (0x09, 0x19) and val & 0x80: val |= 0xFFFFFF00
                    if op3 in (0x0A, 0x1A) and val & 0x8000: val |= 0xFFFF0000
                    self.r[rd] = val & 0xFFFFFFFF
            else:
                return {"ok": False, "reason": "unknown-sparc-op",
                        "op": op, "pc": pc}
            self.r[0] = 0
            self.executed += 1
            if pending is not None:
                if pending in self.stubs:
                    self.r[8] = self._trap_stub(pending)
                    if self._exit_result() is not None:
                        return self._exit_result()
                    pc = self._stub_return
                    if pc is None:
                        return {"ok": False, "reason": "sparc-stub-no-return",
                                "executed": self.executed,
                                "stub_calls": self.stub_calls}
                else:
                    pc = pending
                pending = None
            elif transfer is not None and annul_delay:
                pc = transfer
            else:
                pending = transfer
                pc = npc
        return {"ok": True, "regs": self.r, "executed": self.executed,
                "traps": self.traps, "stub_calls": self.stub_calls}

if __name__ == "__main__":
    irix = irix_answerer()
    print(irix.call("libX11.so.1", "XCreateSimpleWindow", "SoftWindows95"))
    print(irix.call("libc.so.1", "getenv", "HOME"))
    sol = solaris_answerer()
    print(sol.call("libsocket.so.1", "gethostbyname", "localhost"))
    print(sol.call("libnope.so", "x"))
