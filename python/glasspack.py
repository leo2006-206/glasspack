"""Small archives of text-like files (logs, CSV, JSON, text) that can be read, searched and queried without unpacking them.

    import glasspack

    glasspack.pack("logs")                                  # logs.glass; the folder stays
    with glasspack.open("logs.glass") as a:
        for f in a.files():
            print(f.path, f.bytes)
        text = a.read_text("web/app.log")
        for m in a.grep("time(d )?out", "*.log"):           # one by one, however many there are
            print(m.file, m.line, m.text)
        for row in a.query("*.csv", where="status >= 500", select="path, ms"):
            print(row["path"], row["ms"])
        table = a.query("*.csv").pandas()
    glasspack.add("logs.glass", "today.log")                # or a.add("today.log")

Every function runs the program `glass`, which is installed together with this file. `glass help` in a shell explains the same things
at more length; an option such as --ignore-case is the argument ignore_case here.

Which files: `*globs` are names or patterns such as "*.log" or "web/**"; none means all of them. A pattern without a slash fits names in
every folder. A name wins over a pattern: "t.csv" is the file at the top if there is one, "**/t.csv" every file of that name. `file` is one name and never a pattern; leave it out if the archive holds only one file.
Limits: `threads` is a number, `memory` a size such as "2G".
Trouble: `glasspack.Error` has .code, .message and .fix. What the program has to say beside its answer (files that were skipped, for example) comes
as a Python warning of the class `glasspack.Note`; to silence it: warnings.simplefilter("ignore", glasspack.Note).
"""
from __future__ import annotations

import _thread, atexit, base64, csv, decimal, errno, io, itertools, json, os, re, shutil, signal, subprocess, sys, tempfile, threading, time, warnings
from typing import Any, BinaryIO, Callable, Generic, IO, Iterable, Iterator, NamedTuple, Sequence, TypeVar, Union

__version__ = "source"  # the wheel has the number from Cargo.toml here
__all__ = ["Archive", "Count", "Error", "File", "Line", "Match", "Note", "Results", "Rows",
           "add", "compact", "merge", "open", "pack", "remove", "unpack", "verify"]

Name = Union[str, bytes, "os.PathLike[str]", "os.PathLike[bytes]"]
Path = Union[str, "os.PathLike[str]", "os.PathLike[bytes]"]
Content = Union[bytes, bytearray, memoryview, BinaryIO]
T = TypeVar("T")


class Error(Exception):
    """What went wrong: `.code` (a fixed word, for programs), `.message`, and `.fix`, what to do about it, or None.
    `.files`: after `verify` and `unpack`, the files that are damaged. Some codes: no-file and no-match (nothing in the archive has that name or fits the pattern), no-column,
    where, pattern, exists (nothing is overwritten unasked), io (among them: no such archive or file on the disk), not-glass, damaged, unfinished (the end of the archive is not complete), newer (made by a later glasspack), changed, busy, memory.

        try:
            glasspack.open("logs.glass").read_bytes("app.lgo")
        except glasspack.Error as e:
            print(e.code, e.message, e.fix)             # no-file  the archive has no file app.lgo  did you mean app.log? ...
    """
    def __init__(self, code: str, message: str, fix: str | None = None, files: Sequence[str] = ()):
        super().__init__(f"{message} (fix: {fix})" if fix else message)
        self.code, self.message, self.fix, self.files = code, message, fix, list(files)

    def __reduce__(self): return Error, (self.code, self.message, self.fix, self.files)


class Note(UserWarning):
    """The class of the warnings with what the program says beside its answer.

        with warnings.catch_warnings(record=True) as notes:
            warnings.simplefilter("always", glasspack.Note)
            glasspack.pack("logs")
        print([str(n.message) for n in notes])          # which files were skipped, for example
    """


class File(NamedTuple):
    """An entry of an archive, from `Archive.files`. `type`: file, folder or link. `kind`: csv, tsv, json, text or binary, by what is in it; `target`: where a link leads.
    What a folder or link does not have is None. `lines` are line ends, as `wc` counts them. `modified` is UTC.

        File(path='web/app.log', type='file', kind='text', bytes=18, lines=3, modified='2026-12-25T04:29:50Z', target=None)
    """
    path: str
    type: str
    kind: str | None
    bytes: int | None
    lines: int | None
    modified: str
    target: str | None


class Count(NamedTuple):
    """What `Archive.wc` counts in one file; `words` is None with fast=True.

        sum(c.lines for c in a.wc("*.log"))
    """
    file: str
    lines: int
    words: int | None
    bytes: int


class Line(NamedTuple("Line", [("line", int), ("text", str)])):
    """A line of a file: its number, from 1, and its text without the line end (a "\\r" before it stays).
    Bytes that are not UTF-8 are U+FFFD in `text`; `raw` has the exact bytes.

        for line, text in a.head("app.log"): print(line, text)
    """
    _raw: bytes | None = None

    @property
    def raw(self) -> bytes:
        """The bytes of the line, exactly: line.raw.decode("latin-1")"""
        return self.text.encode() if self._raw is None else self._raw


class Match(NamedTuple("Match", [("file", str), ("line", int), ("text", str)])):
    """A line that `Archive.grep` found: file, number of the line, from 1, and its text without the line end (a "\\r" before it stays).
    Bytes that are not UTF-8 are U+FFFD in `text`; `raw` has the exact bytes. `context`: True for a line that only stands near a match.

        for file, line, text in a.grep("error"): print(file, line, text)
    """
    _raw: bytes | None = None
    context: bool = False

    def __repr__(self) -> str: return super().__repr__()[:-1] + (", context=True)" if self.context else ")")

    @property
    def raw(self) -> bytes:
        """The bytes of the line, exactly: match.raw.decode("latin-1")"""
        return self.text.encode() if self._raw is None else self._raw


# --- The system --------------------------------------------------------------------------------------------------------------------------
# What differs between operating systems, and nothing else here does.

if sys.platform == "win32":  # What each function promises stands beside the one for the other systems.
    _PROGRAM = "glass.exe"

    import ctypes, msvcrt
    from ctypes import wintypes as _w
    _system = ctypes.WinDLL("kernel32", use_last_error=True); _system.CreateFileW.restype = _system.GetStdHandle.restype = _w.HANDLE
    _system.CreateFileW.argtypes = [_w.LPCWSTR, _w.DWORD, _w.DWORD, ctypes.c_void_p, _w.DWORD, _w.DWORD, _w.HANDLE]
    _system.PeekNamedPipe.argtypes = [_w.HANDLE, ctypes.c_void_p, _w.DWORD, ctypes.c_void_p, ctypes.POINTER(_w.DWORD), ctypes.c_void_p]

    class _Overlapped(ctypes.Structure): _fields_ = [("internal", ctypes.c_size_t), ("high", ctypes.c_size_t), ("offset", _w.DWORD), ("offset_high", _w.DWORD), ("event", _w.HANDLE)]
    _system.LockFileEx.argtypes = [_w.HANDLE, _w.DWORD, _w.DWORD, _w.DWORD, _w.DWORD, ctypes.POINTER(_Overlapped)]

    def _popen(args: list[Any], **k: Any) -> subprocess.Popen[bytes]:
        try: args = [a if isinstance(a, str) else a.decode("utf-8", "surrogatepass") for a in args]
        except UnicodeDecodeError: raise Error("name", "Windows passes only text to a program, and this name is none", "give a pattern, with ? for each odd byte") from None
        alone = 0 if _system.GetConsoleCP() else subprocess.CREATE_NO_WINDOW  # a program with windows has no console: then none should open
        return subprocess.Popen(args, creationflags=alone, env={**os.environ, "GLASS_ENDS": "256"}, **k)

    def _which(name: str) -> str | None:  # not shutil.which: that looks into the current folder first
        if os.path.dirname(name): return shutil.which(name)
        for d in os.environ.get("PATH", "").split(os.pathsep):
            p = os.path.join(d.strip('"'), name if name.lower().endswith(".exe") else name + ".exe")
            if os.path.isabs(p) and os.path.isfile(p): return p
        return None

    def _in_command(word: bytes) -> int: return len(word) + word.count(b'"') + sum(map(len, re.findall(rb'\\+(?="|\Z)', word)))  # a quote gets a backslash, and backslashes before one are doubled, also before that which ends the word

    def _room(args: Sequence[bytes]) -> tuple[int, int]: return 32_000 - len(_program()) - sum(map(_in_command, args)) - 3 * len(args), 3  # of 32,767; a space and two quotes for each

    def _code(code: int) -> int: return code - 256 if 256 <= code <= 258 else -1 if code in (0, 1, 2) else code  # who ends a program from outside gives it any code, mostly 1: by itself it adds 256, as `_popen` asks

    def _scratch() -> IO[bytes]: return tempfile.TemporaryFile()

    def _looker(f: IO[bytes]) -> tuple[Callable[[int], bytes], Callable[[], None]]:
        # opened again: what is only a copy of `f` shares the place where the other process writes. O_TEMPORARY, or it cannot be opened while it is to be deleted
        fd = os.open(f.name, os.O_RDONLY | os.O_BINARY | os.O_TEMPORARY | os.O_NOINHERIT)
        def read(at: int) -> bytes: os.lseek(fd, at, os.SEEK_SET); return os.read(fd, 1 << 16)
        return read, lambda: os.close(fd)

    def _wait(f: IO[bytes]) -> None:
        h = msvcrt.get_osfhandle(f.fileno()); n = _w.DWORD(); wait = 0.001
        while _system.PeekNamedPipe(h, None, 0, None, ctypes.byref(n), None) and not n.value: time.sleep(wait); wait = min(wait * 1.5, 0.05)

    def _hold(path: bytes) -> IO[bytes] | None:
        h = _system.CreateFileW(os.fsdecode(path), 0x80000000, 7, None, 3, 0, None)  # to read; others may do what they like, also replace it
        if h is None or h == _w.HANDLE(-1).value: return None
        f = os.fdopen(msvcrt.open_osfhandle(h, os.O_RDONLY | os.O_BINARY), "rb"); _system.LockFileEx(h, 1, 0, 1, 0, ctypes.byref(_Overlapped(offset_high=1 << 30))); return f

    def _gone(e: OSError) -> bool: return isinstance(e, BrokenPipeError) or e.errno == errno.EINVAL

    def _stop(p: subprocess.Popen[bytes]) -> None: p.kill(); p.wait()

    def _killed(code: int) -> tuple[str, str | None] | None:
        if code == -1: return "another program", None
        code &= 0xffffffff
        if code < 0xc0000000: return None
        return {0xc000013a: ("Ctrl-C", None), 0xc0000017: ("Windows", "there was no memory left: give a smaller `memory`"), 0xc0000409: ("itself", "it may have been out of memory: give a smaller `memory`")}.get(code, (f"Windows, with the code 0x{code:X}", None))

else:
    _PROGRAM = "glass"

    def _popen(args: list[Any], **k: Any) -> subprocess.Popen[bytes]:
        """Starts the program with these words; a name or path is given in bytes."""
        return subprocess.Popen(args, **k)

    _in_command = len  # what a word takes in a command

    def _room(args: Sequence[bytes]) -> tuple[int, int]:
        """How many bytes there are for more words after these, and how many each takes beside its own. The system counts the environment too; the program itself is one of the words."""
        most = os.sysconf("SC_ARG_MAX"); used = sum(len(k) + len(v) + 10 for k, v in os.environb.items()) + sum(len(a) + 9 for a in args) + len(os.fsencode(_program())) * 2
        return min(most if most > 0 else 1 << 20, 1 << 20) - used - 8192, 9

    _which = shutil.which  # finds a program on the PATH, never in the current folder

    def _code(code: int) -> int:
        """What the program itself says with the code that it ended with; one that `_killed` knows if something else ended it."""
        return code

    def _scratch() -> IO[bytes]:
        """An empty file for this process and those it starts, which nobody else sees and which is gone when it is closed."""
        try: return os.fdopen(os.memfd_create("glass"), "w+b")
        except (AttributeError, OSError): return tempfile.TemporaryFile()

    def _looker(f: IO[bytes]) -> tuple[Callable[[int], bytes], Callable[[], None]]:
        """To look into such a file while another process writes to it: a function that gives some bytes from a place on, and leaves alone where the other one writes; and one that ends this, at any time, also after `f` was closed."""
        fd = os.dup(f.fileno()); return lambda at: os.pread(fd, 1 << 16, at), lambda: os.close(fd)

    def _wait(f: IO[bytes]) -> None:
        """Waits until there is something to read from this pipe, or its other end is closed. Reads nothing."""
        import select
        s = select.poll(); s.register(f, select.POLLIN); s.poll()

    def _hold(path: bytes) -> IO[bytes] | None:
        """Keeps others from changing the archive until this is closed, where files can be locked and nobody is at it. The same lock as in the program (`lock` in src/os)."""
        try:
            import fcntl
            f = io.open(path, "rb")
        except (ImportError, OSError): return None
        try: fcntl.flock(f, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except OSError: pass
        return f

    def _gone(e: OSError) -> bool:
        """Did writing to a pipe fail because nobody reads it any more?"""
        return isinstance(e, BrokenPipeError)

    def _stop(p: subprocess.Popen[bytes]) -> None:
        """Ends the program at once, whatever it is doing, and waits for that. macOS has no files without a name: there it deletes the one it was writing, if it is asked to end (SIGTERM) and not killed."""
        if sys.platform == "darwin":
            p.terminate()
            try: p.wait(5); return
            except subprocess.TimeoutExpired: pass
        p.kill(); p.wait()

    def _killed(code: int) -> tuple[str, str | None] | None:
        """If a program that ended with this code did not end by itself: what ended it, and advice."""
        return (f"signal {-code}", "it may have been out of memory: give a smaller `memory`" if code == -9 else None) if code < 0 else None


# --- The program ------------------------------------------------------------------------------------------------------------------------

_found: dict[str | None, str] = {}


def _program() -> str:
    """The program that was installed with this file. Without an installation: $GLASS, or else `glass` in the folder of this file, or on the PATH; the version must fit."""
    given = os.environ.get("GLASS") or None
    if given not in _found: _found[given] = _find(given)
    return _found[given]


def _find(given: str | None) -> str:
    here = os.path.dirname(os.path.abspath(__file__)); own = _installed(here)
    if own:
        paths, size = own; there = [p for p in paths if os.path.isfile(p)]; right = [p for p in there if size is None or os.path.getsize(p) == size]
        for p in right:
            if os.access(p, os.X_OK): return p
        if not given:
            if right: raise Error("no-program", f"{right[0]} may not be executed", f"chmod +x {right[0]}")
            what = f"{there[0]} is not the program that was installed with {__file__}: something else has replaced it" if there else f"the program that was installed with {__file__} is gone; it was {paths[0]}"
            raise Error("no-program", what, "install glasspack again, or set the environment variable GLASS to its program")
    beside = os.path.join(here, _PROGRAM); p = beside if not given and os.path.isfile(beside) and os.access(beside, os.X_OK) else _which(given or "glass")
    if not p:
        if given: raise Error("no-program", f"the environment variable GLASS names {given}, and there is no such program", "correct it, or unset it")
        raise Error("no-program", "the program glass was not found", "install the wheel, which holds it, or put the program beside glasspack.py, or set the environment variable GLASS to it")
    _fits(p, here); return p


def _installed(here: str) -> tuple[list[str], int | None] | None:
    """Where the wheel put the program, and its size, from the list that every installer keeps beside this file. None: it was not installed."""
    try: d = [x for x in os.listdir(here) if x.startswith("glasspack-") and x.endswith(".dist-info")]
    except OSError: return None  # inside a zip file, for example
    for x in d:
        try:
            with io.open(os.path.join(here, x, "RECORD"), encoding="utf-8", newline="") as f: rows = [r for r in csv.reader(f) if r]
        except OSError: continue
        if not any(r[0] == "glasspack.py" for r in rows): continue
        for r in rows:
            if re.search(r"(^|[/\\])(bin|Scripts)[/\\]glass(\.exe)?$", r[0]):
                end = os.path.basename(r[0].replace("\\", "/"))  # with --target the list may still name another place
                return [os.path.normpath(os.path.join(here, r[0])), os.path.join(here, "bin", end)], int(r[2]) if len(r) > 2 and r[2].isdigit() else None
    return None


def _fits(p: str, here: str) -> None:
    want = __version__
    if want == "source":
        try:
            with io.open(os.path.join(here, "..", "Cargo.toml"), encoding="utf-8") as f: want = (re.search(r'^version = "(.*)"', f.read(), re.M) or [""] * 2)[1]
        except OSError: want = ""
    def ask(*a: str) -> tuple[int, str]:
        try: r = subprocess.run([p, *a], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        except OSError as e: raise Error("no-program", f"{p} does not run: {e.strerror}", "set the environment variable GLASS to the program glass") from None
        return r.returncode, r.stdout.decode("utf-8", "replace").strip()
    code, said = ask("--version"); fix = "install the wheel, which holds both, or set the environment variable GLASS to the program that belongs to this file"
    if code or not re.fullmatch(r"glass \S+", said): raise Error("version", f"{p} is not the program glass that belongs to {__file__}", fix)
    if want and said != f"glass {want}": raise Error("version", f"{p} is version {said[6:]}, but {__file__} is {want}", fix)
    if ask("help", "merge")[0]: raise Error("version", f"{p} is an older glasspack than {__file__}", fix)


_live: set[_Run] = set()


@atexit.register
def _end() -> None:
    for r in list(_live): r.stop()


class _Later:
    """Holds Ctrl-C back while a process is being started or ended: in the middle of that nobody would know of the process.
    Also while Python loads a large module: it drops what is raised in some places there.
    `ending`: Python may be clearing up a loop that was left, where it would drop the exception; so it comes a moment after."""
    def __init__(self, ending: bool = False): self.ending = ending

    def __enter__(self) -> None:
        self.came: list[Any] = []; self.was = signal.getsignal(signal.SIGINT) if threading.current_thread() is threading.main_thread() else None
        if callable(self.was): signal.signal(signal.SIGINT, lambda *a: self.came.append(a))

    def __exit__(self, *_: object) -> None:
        if callable(self.was): signal.signal(signal.SIGINT, self.was)
        if not self.came: return
        if self.ending:
            try: t = threading.Timer(0.01, _thread.interrupt_main); t.daemon = True; return t.start()
            except RuntimeError: pass  # Python itself is ending
        self.was(*self.came[-1])


class _Run:
    """One run of the program: `start` it, `read` its answer, `finish`; and `stop` it in every case, which does nothing after `finish`. `owner`: the archive object, which ends it when it is closed. `one`: the exact name of the one file that is meant.
    `raw`: the answer is the bytes of a file, not records."""
    def __init__(self, args: Sequence[bytes], owner: Archive | None = None, one: bytes | None = None, feed: bool = False, raw: bool = False):
        self.args, self.owner, self.one, self.feeds, self.raw, self.stopped, self.pid = args, owner, one, feed, raw, False, os.getpid()

    def start(self) -> None:
        if self.owner: self.owner._check()
        exe = _program(); owner, one = self.owner, self.one
        self.err = _scratch()  # not a pipe: nobody reads it while the answer is read
        lock = None
        try:
            if one is not None and owner is not None and re.search(rb"[*?[{]", one):  # a name wins over a pattern, but if it is missing the program takes it for one
                lock = _hold(owner._path)  # so nobody may remove it between the question and the answer
                if one not in owner: raise Error("no-file", f"the archive has no file {_str(one)}", "one name is wanted here, not a pattern; .files() gives the names")
            with _Later():
                try: self.p = _popen([exe, *([] if self.raw else [b"--json"]), *self.args], stdin=subprocess.PIPE if self.feeds else subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=self.err, bufsize=0)
                except OSError as e:
                    if e.errno == errno.E2BIG or getattr(e, "winerror", 0) == 206: raise Error("usage", "so many names do not fit in one command of this system", "give the folder that they are in, or a pattern, or fewer at a time") from None
                    raise Error("no-program", f"{exe} does not run: {e.strerror}", "install glasspack again, or set the environment variable GLASS to its program") from None
                _live.add(self)
            if b"--progress=lines" in self.args: self.watch()
            if lock: _wait(self.p.stdout)  # once the answer begins, or has ended, the list of files was read
        except BaseException: self.stop(); self.err.close(); raise
        finally:
            if lock: lock.close()

    def read(self, n: int = 1 << 17) -> bytes:
        if self.stopped: raise ValueError("the archive was closed before all results were read")
        return self.p.stdout.read(n)

    def feed(self, content: Content) -> None:
        """Gives the program its standard input. If `content` fails in the middle the program is killed, for a part must not look like all of it."""
        out = self.p.stdin; read = getattr(content, "read", None); parts = iter((content,)) if read is None else iter(lambda: read(1 << 18), b"")
        try:
            for b in parts:
                if b is None: raise BlockingIOError("the file has nothing to read yet; open it so that reading waits")
                if isinstance(b, str): raise TypeError("the file gives text; open it in binary mode: open(path, 'rb')")
                b = memoryview(b).cast("B")
                if read is not None and not len(b): break
                while len(b): b = b[out.write(b):]
            out.close()
        except OSError as e:
            if not _gone(e): raise
            # it has ended, and says why

    def watch(self) -> None:
        """Prints how far it is on sys.stderr, as it comes: the program writes it to `err`, which is read when all is done."""
        self.done = threading.Event(); read, close = _looker(self.err)
        def look() -> None:
            at = 0
            try:
                while not self.done.wait(0.5):
                    text = read(at); text = text[:text.rfind(b"\n") + 1]; at += len(text)
                    for x in text.splitlines():
                        if x.startswith(b'{"progress":'): print(json.loads(x)["progress"], file=sys.stderr, flush=True)
            except (OSError, ValueError): pass  # nowhere to print it
            finally: close()
        self.watcher = threading.Thread(target=look, daemon=True); self.watcher.start()

    def finish(self, said: Iterable[str] = ()) -> None:
        """All of the answer was read: how did it go? `said`: what the caller was told already."""
        if self.stopped: raise ValueError("the archive was closed before all results were read")
        code = _code(self.p.wait()); self.err.seek(0); text = self.err.read().decode("utf-8", "replace"); self._close(); failed = None; notes = []
        if self.raw and (m := re.search(r"^error\[([\w-]+)\]: (.*?)(?:\n  fix: (.*?))?(?:\n  run: .*)?\Z", text.rstrip("\n"), re.M | re.S)):
            failed = Error(m[1], _words(m[2]), _words(m[3]) if m[3] else None); text = text[:m.start()]
        for x in text.split("\n"):
            if not x: continue
            try: r = json.loads(x)
            except ValueError: r = {"note": x}
            if not isinstance(r, dict): r = {"note": x}
            if "progress" in r: continue
            if "error" in r: failed = Error(r["error"], _words(r["message"]), _words(r["fix"]) if "fix" in r else None)
            elif "note" in r and not _ASKED.match(r["note"]) and not ("c1" in said and _UNNAMED.match(r["note"])) and not ("twice" in said and _TWICE.match(r["note"])): notes.append(_words(r["note"]))
        if not failed and code not in (0, 1):
            k = _killed(code); failed = Error("killed", f"the program glass was ended by {k[0]}", k[1]) if k else Error("failed", f"the program glass ended with {code}: {text.strip()[-500:]}")
        for n in notes:
            try: _warn(n)
            except Note:
                if not failed: raise
        if failed: raise failed

    def stop(self) -> None:
        """Ends it, whatever it is doing. In a process that was forked from this one it is not ours to end."""
        if self not in _live: return
        self.stopped = True
        with _Later(ending=True):
            if self.pid == os.getpid():
                _stop(self.p)  # before its standard input is closed: it must not take that for the end of the content
            self._close()

    def _close(self) -> None:
        if hasattr(self, "watcher"): self.done.set(); self.watcher.join()
        for f in (self.p.stdin, self.p.stdout, self.err):
            try:
                if f: f.close()
            except OSError: pass
        _live.discard(self)


# Notes that only repeat what the caller asked for, or what stands in the answer. The one about a replaced archive: the error without force=True says what that loses.
_ASKED = re.compile(r"stopped after |\d+ of \d+ (rows|different values) shown|no line matches; -i |no row meets the condition \(|\d+ lines? in \d+ files?$|\d+ of the same files ha|.* only in the archive that was replaced|.* (has \d+ lines?, so (there is no line|nothing stands) |ends at line \d+$|is empty$)|to have the skipped files in it, ", re.S)
_UNNAMED = re.compile(r"the first line of .* read as a row", re.S)
_TWICE = re.compile(r"several columns have the name .* several times in a row", re.S)
_SWITCH = "force|delete-originals|drop-unfinished|partial|fixed|word|invert|ignore-case|dry-run|fast|small"
_OPTION = "at|name|exclude|backend|threads|memory|output|on-conflict|prefix|limit|skip|width|context|after-context|before-context|where|select|sort|count-by|parse"


def _words(t: str) -> str:
    """Advice names arguments here, not options; a whole command stays one for the shell."""
    parts = re.split(r"(\bglass [a-z].*?(?:   |; |$))", t, flags=re.S)
    if len(parts) > 1: return "".join(p if k % 2 else _words(p) for k, p in enumerate(parts))
    t = re.sub(r"(?<![\w-])--header (yes|no)\b", lambda m: "header=" + str(m[1] == "yes"), t)
    t = re.sub(rf"(?<![\w-])--({_SWITCH})(?![\w-])", lambda m: m[1].replace("-", "_") + "=True", t)
    t = re.sub(rf"(?<![\w-])--({_OPTION})(?![\w-])", lambda m: m[1].replace("-", "_"), t)
    t = re.sub(r"--json leaves those out", "those are left out", t)
    return re.sub(r"(?<![\w-])-([Fo])\b", lambda m: "output" if m[1] == "o" else "fixed=True", t)


def _warn(text: str) -> None:
    n, f = 1, sys._getframe()
    while f and f.f_globals is globals(): n, f = n + 1, f.f_back
    warnings.warn(text, Note, stacklevel=n)


# --- Arguments ---------------------------------------------------------------------------------------------------------------------------

def _bytes(x: Name) -> bytes:
    """A name in an archive, or a pattern."""
    x = os.fspath(x) if not isinstance(x, (str, bytes)) else x
    return x if isinstance(x, bytes) else x.encode("utf-8", "surrogateescape")


def _str(b: bytes) -> str: return b.decode("utf-8", "surrogateescape")


def _disk(x: Any, what: str) -> bytes:
    if isinstance(x, (bytes, bytearray)) or not isinstance(x, (str, os.PathLike)): raise TypeError(f"{what} is a path, a str or a pathlib.Path, not {type(x).__name__}")
    b = os.fsencode(x)
    if not b: raise ValueError(f"{what} is empty")
    return b


def _number(x: Any, what: str, least: int | None = 0) -> int:
    if isinstance(x, bool) or not hasattr(x, "__index__"): raise TypeError(f"{what} is a whole number, not {type(x).__name__}")
    if least is not None and x < least: raise ValueError(f"{what} is {least} or more, not {x}")
    return x.__index__()


def _flags(**options: Any) -> list[bytes]:
    out = []
    for k, v in options.items():
        if v is None or v is False: continue
        o = b"--" + k.replace("_", "-").encode()
        if v is not True: o += b"=" + (v if isinstance(v, bytes) else str(v).encode("utf-8", "surrogateescape"))  # with =, for a value may begin with -
        out.append(o)
    return out


def _texts(**options: Any) -> list[bytes]:
    for k, v in options.items():
        if v is not None and not isinstance(v, str): raise TypeError(f"{k} is a str, not {type(v).__name__}")
    return _flags(**options)


def _limits(threads: int | None, memory: str | int | None) -> list[bytes]:
    if memory is not None and not isinstance(memory, str): memory = _number(memory, "memory", 1)
    if isinstance(memory, str) and not re.fullmatch(r"\s*[0-9.]+\s*[KMGT]?i?B?\s*", memory, re.I): raise ValueError(f"memory is a size such as '500M' or '2G', not {memory!r}")
    return _flags(threads=None if threads is None else _number(threads, "threads", 1), memory=memory)


def _globs(globs: Sequence[Name]) -> list[bytes]:
    for g in globs:
        if not isinstance(g, (str, bytes, os.PathLike)): raise TypeError(f"names and patterns are given one by one, as a.files('*.log', '*.csv'), or with a star: a.files(*names); not as {type(g).__name__}")
    return [_bytes(g) for g in globs]


def _several(x: Any, what: str) -> list[Any]:
    v = [x] if isinstance(x, (str, bytes, os.PathLike)) else list(x)
    if not v: raise ValueError(f"{what}: nothing is named")
    return v


def _columns(x: str | Iterable[str] | None, what: str) -> tuple[str | None, list[str]]:
    """As the program takes them, and their names."""
    if x is None: return None, []
    if isinstance(x, str): return x, [c.strip() for r in csv.reader([x], skipinitialspace=True) for c in r]
    names = list(x)
    if not names: raise ValueError(f"{what}: no column is named")
    for n in names:
        if not isinstance(n, str): raise TypeError(f"{what} is 'a, b' or a list of names, not of {type(n).__name__}")
    return ",".join('"' + n.replace('"', '""') + '"' for n in names), names


# --- Answers -----------------------------------------------------------------------------------------------------------------------------

def _float(s: str) -> float | decimal.Decimal | str:
    f = float(s)
    if len(s) < 17 and "e" not in s and "E" not in s or repr(f) == s: return f  # 15 digits always fit
    try:
        d = decimal.Decimal(s)  # written with as many digits the float gives the same text: then they came from one, as from "%.18e"
        return f if d == decimal.Decimal(repr(f)) or d == decimal.Decimal("%.*e" % (len(d.as_tuple().digits) - 1, f)) else d
    except (decimal.InvalidOperation, ValueError, OverflowError): return s


_plain = json.JSONDecoder()
_exact = json.JSONDecoder(parse_float=_float)
_long = json.JSONDecoder(parse_float=_float, parse_int=lambda s: int(s) if len(s) < 4000 else int(decimal.Decimal(s)))  # Python itself refuses very long ones
_text = json.JSONDecoder(parse_float=str, parse_int=str)


def _decode(data: bytes, how: json.JSONDecoder = _plain) -> list[dict[str, Any]]:
    """Lines of JSON, all at once, which is much faster than one by one."""
    s = "[" + data.decode("utf-8", "replace").rstrip("\n").replace("\n", ",") + "]"
    try: v = how.decode(s)
    except json.JSONDecodeError: raise Error("failed", f"the program glass gave an answer that cannot be read: {s[1:200]}") from None
    except ValueError: v = _long.decode(s)
    if how is _text and ("true" in s or "false" in s): v = [{k: _untrue(x) for k, x in r.items()} for r in v]
    return v


def _untrue(x: Any) -> Any:
    if x is True or x is False: return "true" if x else "false"
    if isinstance(x, list): return [_untrue(y) for y in x]
    return {k: _untrue(y) for k, y in x.items()} if isinstance(x, dict) else x


def _batches(args: Sequence[bytes], owner: Archive | None = None, one: bytes | None = None, how: json.JSONDecoder = _plain, content: Content | None = None,
             look: Callable[[bytes], None] | None = None) -> Iterator[list[dict[str, Any]]]:
    """Runs a command and gives its records as they come. Whoever stops asking ends the program. `look` sees the first record of each batch, as it was written."""
    run = _Run(args, owner, one, content is not None); held: list[bytes] = []
    try:
        run.start()
        if content is not None: run.feed(content)
        while b := run.read():
            k = b.rfind(b"\n") + 1
            if not k: held.append(b); continue
            held.append(b[:k]); data = b"".join(held); held = [b[k:]] if k < len(b) else []
            if look: look(data[:data.index(b"\n")])
            yield _decode(data, how)
        run.finish(getattr(look, "said", ()))
    finally: run.stop()
    if held: raise Error("failed", "the answer of the program glass ends in the middle of a line")


def _all(args: Sequence[bytes], owner: Archive | None = None, content: Content | None = None, out: list[dict[str, Any]] | None = None) -> list[dict[str, Any]]:
    """All records, added to those of `out`."""
    out = [] if out is None else out
    try:
        for b in _batches(args, owner, content=content): out += b
    except Error as e: e.files = [_named(r, k) for r in out if r.get("ok") is False for k in ("file", "archive") if k in r]; raise
    return out


def _many(args: Sequence[bytes], paths: Sequence[bytes]) -> list[dict[str, Any]]:
    """`verify` of a list that may be too long for one command: then in several runs, and the answer, or the error, is that of one. None gets one or two alone, for these can mean something else."""
    room, each = _room([*args, b"--json"]); parts: list[list[bytes]] = [[]]; left = room
    for p in paths:
        left -= _in_command(p) + each
        if left < 0 and len(parts[-1]) > 5: parts.append([]); left = room - _in_command(p) - each
        parts[-1].append(p)
    if len(parts) == 1: return _all([*args, *paths])
    while len(parts[-1]) < 3: parts[-1].insert(0, parts[-2].pop())
    out: list[dict[str, Any]] = []; errors: list[Error] = []
    for v in parts:
        try: _all([*args, *v], out=out)
        except Error as e:
            if not re.match(r"\d+ of \d+ archives? (is|are) not ok: ", e.message): raise
            errors.append(e)
    if not errors: return out
    # as `many` in src/main.rs says it
    bad = [r for r in out if not r["ok"]]; n = len(bad); it, are = ("it", "is") if n == 1 else ("they", "are"); blind = sum(r["error"] in ("memory", "io", "busy", "command", "command-not-allowed") for r in bad); files = [_named(r, "archive") for r in bad]
    said = f"{n} of {len(out)} archives {are} not ok: {', '.join(f.encode('utf-8', 'surrogateescape').decode('utf-8', 'replace') for f in files[:3])}" + (f", ... and {n - 3} more" if n > 3 else "") + ("" if not blind else f"; {blind} of them could not be looked at" if blind < n else f"; {it} could not be looked at, so nobody knows whether {it} {are} good")
    ways = [e.fix for e in errors if e.fix]; raise Error("damaged" if any(r["error"] == "damaged" for r in bad) else bad[0]["error"], said, next((w for w in ways if w.startswith("what is wrong")), ways[0] if ways else None), files)


def _named(r: dict[str, Any], key: str = "file") -> str:
    """A name that is not UTF-8 comes as os.fsdecode gives it, so that it can be used again."""
    b = r.get(key + "_base64"); return _str(base64.b64decode(b)) if b else r.get(key)  # type: ignore[return-value]


def _summary(records: list[dict[str, Any]]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for r in records: out.update({k: _named(r, k) for k in r if not k.endswith("_base64")})
    return out


class Results(Generic[T]):
    """Results one by one, while glasspack is still searching; memory stays small however many there are. For all of them at once: list(...).
    The search begins with the first result that is asked for; so does an error in it, such as a wrong pattern or column.
    Leaving a loop over `a.grep(...)` early ends the search. If the results have a name of their own, `.close()` or `with` ends it at once:

        with a.grep("error") as found:
            first = next(found, None)
    """
    def __init__(self, batches: Iterator[Any], each: Callable[[list[dict[str, Any]]], Iterable[T]], what: str):
        self._batches, self._items, self._what = batches, _one_by_one(batches, each), what


    def __iter__(self) -> Iterator[T]: return self._items
    def __next__(self) -> T: return next(self._items)
    def __enter__(self): return self
    def __exit__(self, *_: object) -> None: self.close()
    def __repr__(self) -> str: return f"<results of {self._what}: loop over them, or list(...) for all>"

    def close(self) -> None:
        """Ends the search, if it is still running."""
        self._items.close(); self._batches.close()  # type: ignore[attr-defined]


def _names_of_columns(header: bool | None) -> Callable[[bytes], None]:
    """Says it if whole rows of a CSV may not be what the caller thinks."""
    said: set[str] = set()
    def look(row: bytes) -> None:
        names = [k for k, _ in json.loads(row, object_pairs_hook=lambda p: p, parse_int=str)]; twice = [n for n in dict.fromkeys(names) if names.count(n) > 1] if len(set(names)) < len(names) else []
        if header is None and "c1" not in said and names and names == [f"c{i}" for i in range(1, len(names) + 1)]:
            said.add("c1"); _warn("the first line of a CSV file was read as a row, not as names of columns, so these are c1, c2, ...; header=True takes them from it, header=False says that there are none")
        if twice and "twice" not in said:
            said.add("twice"); _warn(f"several columns have the name {twice[0]!r}, and a row keeps only the last of them; for a CSV file header=False gives all, as c1, c2, ...")
    look.said = said  # type: ignore[attr-defined]
    return look


def _lines(batch: list[dict[str, Any]]) -> list[Line]:
    out = [Line(r["line"], r["text"]) for r in batch]
    for x, r in zip(out, batch):
        if "text_base64" in r: x._raw = base64.b64decode(r["text_base64"])
    return out


def _matches(batch: list[dict[str, Any]]) -> list[Match]:
    out = [Match(r["file"], r["line"], r["text"]) for r in batch]
    for k, r in enumerate(batch):
        if len(r) == 3: continue
        if "file_base64" in r: out[k] = Match(_named(r), r["line"], r["text"])
        if "text_base64" in r: out[k]._raw = base64.b64decode(r["text_base64"])
        if r.get("context"): out[k].context = True
    return out


def _one_by_one(batches: Iterator[Any], each: Callable[[list[dict[str, Any]]], Iterable[T]]) -> Iterator[T]:
    try:
        for b in batches: yield from each(b)
    finally: batches.close()  # type: ignore[attr-defined]  # said in words: since Python 3.12 the end of this generator alone does not end that one


def _same(batch: list[dict[str, Any]]) -> list[dict[str, Any]]: return batch


class Rows(Results["dict[str, Any]"]):
    """The rows of `Archive.query`, one by one, as dicts; or all of them at once with `.pandas()` or `.arrow()`; or only their number with `.count()`.

        frame = a.query("*.csv", where="ms > 100").pandas()
    """
    def __init__(self, archive: Archive, args: list[bytes], count: list[bytes] | None, names: list[str], how: json.JSONDecoder, look: Callable[[bytes], None] | None, columns: Callable[[], list[str]] | None = None):
        super().__init__(_batches(args, archive, how=how, look=look), _same, "query"); self._columns = columns; self._archive, self._count, self._names, self._begun = archive, count, names, False

    def __next__(self) -> dict[str, Any]: self._begun = True; return next(self._items)
    def __iter__(self) -> Iterator[dict[str, Any]]: self._begun = True; return self._items

    def _lists(self) -> dict[str, list[Any]]:
        if self._begun: raise ValueError("some of the rows were already taken; ask for a new query")
        self._begun = True; out: dict[str, list[Any]] = {}; n = 0
        try:
            for b in self._batches:
                here = dict.fromkeys(itertools.chain.from_iterable(b))
                for k in here:
                    if k not in out: out[k] = [None] * n
                for k, v in out.items(): v.extend([r.get(k) for r in b] if k in here else [None] * len(b))
                n += len(b)
        finally: self.close()
        if n: return out
        return {k: [] for k in self._names or (self._columns() if self._columns else [])}

    def _alike(self) -> dict[str, list[Any]]:
        """The same, but a column with a Decimal has no floats beside it, for Python does not add the two."""
        t = self._lists()
        for k, v in t.items():
            if decimal.Decimal in (kinds := set(map(type, v))) and float in kinds: t[k] = [decimal.Decimal(repr(x)) if type(x) is float else x for x in v]
        return t

    def pandas(self) -> Any:
        """All rows as a pandas DataFrame; needs pandas alone. Whole numbers that a float cannot hold stay exact: such a column with gaps is Int64, or object.

            a.query("*.csv", select="host, ms").pandas().groupby("host").ms.mean()
        """
        try:
            with _Later(): import pandas as pd  # a Ctrl-C while Python loads it would now and then be lost
        except ImportError as e: raise ImportError(f"Rows.pandas() needs pandas: {e}") from None
        def series(v: list[Any]) -> Any:
            s = pd.Series(v, dtype=None if v else object)
            if s.dtype.kind == "f" and any(type(x) is int and abs(x) > 1 << 53 for x in v):
                try: return pd.Series(v, dtype="Int64") if all(x is None or type(x) is int for x in v) else pd.Series(v, dtype=object)
                except (OverflowError, TypeError, ValueError): return pd.Series(v, dtype=object)
            return s
        return pd.DataFrame({k: series(v) for k, v in self._alike().items()})

    def arrow(self) -> Any:
        """All rows as a pyarrow Table; needs pyarrow. No digit is lost: long decimals are of a decimal type, and a column that no type of Arrow
        holds exactly (whole numbers over 64 bits, or values of several types) is text. Without rows the columns are there, of type null.

            a.query("*.csv").arrow().schema
        """
        try:
            with _Later(): import pyarrow as pa
        except ImportError as e: raise ImportError(f"Rows.arrow() needs pyarrow: {e}") from None
        def array(v: list[Any]) -> Any:
            try: return pa.array(v)
            except (pa.ArrowException, OverflowError, TypeError, ValueError): return pa.array([x if x is None or isinstance(x, str) else json.dumps(x, default=str) if isinstance(x, (dict, list, bool)) else str(x) for x in v], pa.string())
        t = self._alike(); return pa.table({k: array(v) for k, v in t.items()})

    def count(self) -> int:
        """The number of rows; none is read into Python.

            a.query("*.csv", where="status >= 500").count()
        """
        if self._count is None: raise ValueError("count() counts all rows, so it does not go with limit, skip, count_by, avg, std or percentile")
        self._archive._check(); return _all(self._count, self._archive)[0]["count"]


# --- An archive --------------------------------------------------------------------------------------------------------------------------

class Archive:
    """An archive, from `glasspack.open`. It can be used from several threads, and it sees what `glasspack.add`, `remove` and `compact` change; a loop that is
    running goes on with what was there when it began.

        with glasspack.open("logs.glass") as a:
            len(a), "web/app.log" in a          # number of files; is this one of them?
    """
    def __init__(self, path: Path, *, threads: int | None = None, memory: str | int | None = None):
        self._path = os.path.abspath(_disk(path, "the archive")); self._flags = _limits(threads, memory); self._memory = _limits(None, memory); self._closed = False
        self.path: str = os.fsdecode(path)
        self.info()  # so that what is no archive is an error now, not later

    def __repr__(self) -> str: return f"glasspack.open({self.path!r})" + (" (closed)" if self._closed else "")
    def __fspath__(self) -> str: return os.fsdecode(self._path)
    def __enter__(self) -> Archive: self._check(); return self
    def __exit__(self, *_: object) -> None: self.close()

    @property
    def closed(self) -> bool:
        """Was it closed?"""
        return self._closed

    def close(self) -> None:
        """Ends everything that still runs for it. Results that were not read to their end then raise an error."""
        self._closed = True
        for r in list(_live):
            if r.owner is self: r.stop()

    def _check(self) -> None:
        if self._closed: raise ValueError("the archive was closed")

    def _change(self, command: str, flags: list[bytes], *rest: bytes, content: Content | None = None) -> dict[str, Any]:
        """Runs a command that writes something. `close` does not end it, for half of the work helps nobody."""
        return _summary(_all(self._args(command, flags, *rest), content=content))

    def _args(self, command: str, flags: list[bytes], *rest: bytes, first: tuple[bytes, ...] = ()) -> list[bytes]:
        self._check(); return [command.encode(), *flags, *(self._memory if command in ("ls", "info") else self._flags), b"--", *first, self._path, *rest]

    def __len__(self) -> int: return self.info()["files"]
    def __bool__(self) -> bool: return True

    def __contains__(self, file: Name) -> bool:
        name = _bytes(file)
        if not name: return False
        try: found = _all(self._args("wc", _flags(fast=True), name), self)
        except Error as e:
            if e.code in ("no-file", "no-match", "glob"): return False
            raise
        return any(_bytes(_named(r)) == name.removeprefix(b"/") for r in found if "file" in r)  # it may have been taken for a pattern

    def files(self, *globs: Name, all: bool = False) -> list[File]:
        """The files that match, sorted by name; all=True: folders and links too. A name or pattern that fits nothing is an error.

            [f.path for f in a.files("*.csv") if f.lines > 1000]
        """
        r = _all(self._args("ls", _flags(long=True), *_globs(globs)), self)
        return [File(_named(x), x["type"], x.get("kind"), x.get("bytes"), x.get("lines"), x["modified"], _named(x, "target")) for x in r if all or x["type"] == "file"]

    def info(self) -> dict[str, Any]:
        """Sizes: files, bytes, packed, and the same for each kind of file.

            a.info()["bytes"] / a.info()["packed"]      # how many times smaller
        """
        return _summary(_all(self._args("info", []), self))

    def schema(self, *globs: Name, header: bool | None = None) -> list[dict[str, Any]]:
        """What the files hold: a dict for each column, with its type and examples, or for each shape of a line of text.
        `header`: whether CSV files begin with the names of the columns; without it glasspack looks.

            [(c["column"], c["types"]) for c in a.schema("*.csv")]
        """
        r = _all(self._args("schema", _flags(all=True, header=_yes(header)), *_globs(globs)), self)
        return [{k: _named(x, k) for k in x if not k.endswith("_base64")} for x in r]

    # one file

    def _one(self, file: Name | None) -> list[bytes]:
        self._check()
        if file is None: return []
        if not isinstance(file, (str, bytes, os.PathLike)): raise TypeError(f"file is the name of one file, not {type(file).__name__}")
        name = _bytes(file)
        if not name: raise ValueError("the name of the file is empty")
        return [name]

    def open(self, file: Name | None = None, mode: str = "rb", *, encoding: str | None = None, errors: str | None = None, newline: str | None = None) -> IO[Any]:
        """One file, to read from while it is unpacked: for csv, pandas.read_csv, and files larger than memory. It gives bytes, as mode "rb";
        with mode "r" text, UTF-8 if no other encoding is named. It goes forward only. Close it, or use `with`.

            with a.open("sales.csv", "r", newline="") as f:
                for row in csv.DictReader(f): ...
        """
        if mode not in ("rb", "r", "rt"): raise ValueError(f"mode is 'rb' for bytes or 'r' for text, not {mode!r}")
        if mode == "rb" and (encoding, errors, newline) != (None, None, None): raise ValueError("encoding, errors and newline are for text: mode 'r'")
        name = self._one(file); run = _Run(self._args("cat", [b"--one"], *name), self, *name, raw=True); f = io.BufferedReader(_Stream(run), 1 << 18)
        try:
            run.start()
            f.peek(1)  # so that a file that is not there is an error now
            return f if mode == "rb" else io.TextIOWrapper(f, encoding or "utf-8", errors, newline)
        except BaseException: f.close(); raise

    def read_bytes(self, file: Name | None = None) -> bytes:
        """All of one file, exactly.

            a.read_bytes("web/app.log")
        """
        name = self._one(file); run = _Run(self._args("cat", [b"--one"], *name), self, *name, raw=True)
        try: run.start(); b = run.p.stdout.read(); run.finish(); return b
        finally: run.stop()

    def read_text(self, file: Name | None = None, *, encoding: str = "utf-8", errors: str = "strict") -> str:
        """All of one file as text. Line ends stay as they are ("\\r\\n" too). For files that are not UTF-8: encoding="latin-1", or errors="replace".

            a.read_text("notes.txt").splitlines()
        """
        return self.read_bytes(file).decode(encoding, errors)

    def _lines(self, command: str, flag: bytes, name: list[bytes]) -> Results[Line]:
        return Results(_batches(self._args(command, [b"--one", flag], *name), self, *name), _lines, command)

    def head(self, file: Name | int | None = None, n: int | None = None) -> Results[Line]:
        """The first `n` lines of a file, 10 if not given; n=-5: all but the last 5. With one file in the archive a.head(5) is enough.

            for line, text in a.head("app.log", 3): print(text)
        """
        file, n = _shift(file, n); name = self._one(file)
        return self._lines("head", b"--lines=%d" % (10 if n is None else _number(n, "n", None)), name)

    def tail(self, file: Name | int | None = None, n: int | None = None) -> Results[Line]:
        """The last `n` lines of a file, 10 if not given. Everything from line 100 on: a.slice("app.log", 100).

            [text for _, text in a.tail("app.log", 3)]
        """
        file, n = _shift(file, n); name = self._one(file)
        return self._lines("tail", b"--lines=%d" % (10 if n is None else _number(n, "n")), name)

    def slice(self, file: Name | int | None = None, start: int | None = None, end: int | None = None) -> Results[Line]:
        """Lines `start` to `end` of a file, both included and counted from 1, as in `grep`; without them all lines. Negative numbers count from
        the end: a.slice("app.log", -20) is the last 20. With one file in the archive a.slice(100, 200) is enough.

            for line, text in a.slice("app.log", 100, 200): print(line, text)
        """
        if isinstance(file, int):
            if start is not None and end is not None: raise TypeError("the first argument is the name of the file")
            if start is not None: end = start
            file, start = None, file
        name = self._one(file); start = 1 if start is None else _number(start, "start", None); end = None if end is None else _number(end, "end", None)
        if start == 0 or end == 0: raise ValueError("lines are counted from 1, or from the end with -1")
        if end is not None and (start < 0) == (end < 0) and start > end: raise ValueError(f"start is after end: {start}, {end}")
        return self._lines("slice", b"--lines=%d:%s" % (start, b"" if end is None else b"%d" % end), name)

    # many files

    def wc(self, *globs: Name, fast: bool = False) -> list[Count]:
        """Lines, words and bytes of each file, as `wc` counts them. fast=True: without the words, from the index alone.

            {c.file: c.lines for c in a.wc("*.csv")}
        """
        try: found = _all(self._args("wc", _flags(fast=bool(fast)), *_globs(globs)), self)
        except Error as e:
            if e.code == "no-file" and not globs: return []  # an archive without files
            raise
        return [Count(_named(r), r["lines"], r.get("words"), r["bytes"]) for r in found if "file" in r]

    def grep(self, pattern: str, *globs: Name, ignore_case: bool = False, fixed: bool = False, word: bool = False, invert: bool = False,
             context: int = 0, before_context: int | None = None, after_context: int | None = None,
             limit: int | None = None, skip: int = 0, width: int | None = None) -> Results[Match]:
        """Every line that matches a regular expression, one by one. `fixed`: the pattern is plain text. `word`: only whole words. `invert`: lines that do
        not match. `context`: also so many lines around each match; those have .context True. `limit`: stop after so many matches of the whole
        search; `skip`: leave out the first ones. `width`: shorten longer lines to so many bytes around the match.
        The expressions are those of ripgrep, nearly Python's, but without look-around and back references. In a file with Windows line ends "$" stands
        after the "\\r": write "end\\r?$".

            for m in a.grep("error", "*.log", ignore_case=True): print(m.file, m.line, m.text)
        """
        if not isinstance(pattern, str): raise TypeError(f"pattern is a str, not {type(pattern).__name__}")
        flags = _how(ignore_case, fixed, word, invert) + _page(limit, skip) + _flags(
            context=_number(context, "context") or None, before_context=None if before_context is None else _number(before_context, "before_context"),
            after_context=None if after_context is None else _number(after_context, "after_context"), width=None if width is None else _number(width, "width", 40))
        args = self._args("grep", flags, *_globs(globs), first=(_bytes(pattern),))
        return Results(_batches(args, self), _matches, "grep")

    def count(self, pattern: str, *globs: Name, ignore_case: bool = False, fixed: bool = False, word: bool = False, invert: bool = False) -> dict[str, int]:
        """The number of matching lines in each file that has any. Arguments as for `grep`.

            a.count("error", "*.log")                   # {'app.log': 3, 'web/app.log': 12}
        """
        if not isinstance(pattern, str): raise TypeError(f"pattern is a str, not {type(pattern).__name__}")
        r = _all(self._args("grep", _flags(count=True) + _how(ignore_case, fixed, word, invert), *_globs(globs), first=(_bytes(pattern),)), self)
        return {_named(x): x["count"] for x in r}

    def query(self, *globs: Name, where: str | None = None, select: str | Iterable[str] | None = None, sort: str | None = None,
              count_by: str | Iterable[str] | None = None, avg: str | Iterable[str] | None = None, std: str | Iterable[str] | None = None, percentile: str | Iterable[str] | None = None,
              parse: str | None = None, header: bool | None = None, limit: int | None = None, skip: int = 0, text: bool = False) -> Rows:
        """Rows of CSV and JSON files, or of any text with `parse`, as dicts, one by one.

        `where`: "status >= 500 and path ~ '^/api'"; also in (1, 2), like 'a%', contains x, between 1 and 9, is null, not, ( ).
        `select`: columns, "path, ms" or a list of names; in JSON "a.b" and "list[0]"; for every row there are also _file, _line and _text (the
        whole line). `sort`: "ms", or "ms desc". `count_by`: columns; each of their values with how often it occurs, in `count`.
        `avg`, `std` (n - 1), `percentile`: of a column, "ms", or for the first two of several; "ms P50 P99.9", or a list of such. One row for all, or one for each group of
        `count_by`; the names are avg_ms, std_ms and P99.9_ms, which `sort` takes too. What is no number is left out, and a `Note` says how often.
        `parse`: takes lines apart, "took {ms} ms on {host}", where a part is one word, or all between quotes or brackets, '[{time}] "{request}"'; or, for all else, a regular expression with (?P<name>...).
        `header`: whether CSV files begin with the names of the columns; without it glasspack looks. A first line with a number, an empty name (as DataFrame.to_csv
        writes it for the index) or a name twice does not count as names: then they are c1, c2, ..., which a note says, and header=True is the cure. `limit`: only so many rows; `skip`: not the first ones.

        Values: a whole number is an int, however long; another number a float, or a decimal.Decimal if a float would lose digits (float(x) makes it one);
        true and false are bool, null and an empty field None, objects and lists dict and list. Everything else is str, as it stands there: 007, +3, .5, inf, NaN, and
        True, as Python writes it. 1.50 is 1.5.
        text=True leaves numbers, true and false as the text that is in the file: '1.50'. Bytes that are not UTF-8 come as U+FFFD.

            for row in a.query("*.csv", where="ms > 100", select=["host", "ms"]): print(row["host"], row["ms"])
            a.query("app.log", parse="took {ms} ms", sort="ms desc", limit=10).pandas()
            a.query("*.csv", count_by="host", avg="ms", percentile="ms P50 P99").pandas()
        """
        sel, names = _columns(select, "select"); by, groups = _columns(count_by, "count_by")
        if sel is not None and by is not None: raise ValueError("select does not go with count_by, whose columns are those of the rows")
        if parse is not None and header is not None: raise ValueError("header does not go with parse, which reads every file as lines of text")
        points = [percentile] if isinstance(percentile, str) else list(percentile or []); means, of_avg = _columns(avg, "avg"); devs, of_std = _columns(std, "std")
        for p in points:
            if not isinstance(p, str): raise TypeError(f"percentile is 'ms P50 P99' or a list of such, not of {type(p).__name__}")
        stats = _texts(avg=means, std=devs) + [b"--percentile=" + _bytes(p) for p in points]
        if stats and sel is not None: raise ValueError("select does not go with avg, std and percentile")
        what = _texts(where=where, parse=parse) + _flags(header=_yes(header)); page = _page(limit, skip); files = _globs(globs)
        args = self._args("query", what + _texts(select=sel, sort=sort, count_by=by) + stats + page, *files)
        count = None if page or stats or by is not None else self._args("query", what + _flags(count=True), *files)
        return Rows(self, args, count, names or groups and groups + ["count", *(f"avg_{n}" for n in of_avg), *(f"std_{n}" for n in of_std), *(n for p in points for n in _points(p))], _text if text else _exact, _names_of_columns(header) if sel is None and by is None and not stats and parse is None else None,
                    (lambda: self._tables(files, header)) if parse is None else None)

    def _tables(self, files: list[bytes], header: bool | None) -> list[str]:
        """The columns of CSV files, for an answer without rows. With a JSON file among them nobody knows them."""
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", Note); r = self.schema(*files, header=header)
        r = [x for x in r if x["kind"] != "text"]
        return [] if any(x["kind"] == "json" for x in r) else list(dict.fromkeys(x["column"] for x in r if "column" in x))

    def read_columns(self, *globs: Name, columns: str | Iterable[str] | None = None, where: str | None = None, sort: str | None = None,
                     parse: str | None = None, header: bool | None = None, limit: int | None = None, skip: int = 0, text: bool = False) -> dict[str, list[Any]]:
        """Columns as lists, all of the same length; a row without a value has None. Arguments and types of values as for `query`.

            c = a.read_columns("sales.csv", columns=["day", "total"]); plot(c["day"], c["total"])
        """
        _columns(columns, "columns")
        return self.query(*globs, where=where, select=columns, sort=sort, parse=parse, header=header, limit=limit, skip=skip, text=text)._lists()

    def compare(self, folder: Path) -> dict[str, Any]:
        """Compares every file of a folder with the archive, byte for byte, and checks the archive. A dict: `equal` (True or False), `same` (a number), `touched`
        (how many of these have another time or permissions), and names: `changed`, `new` (only in the folder), `missing` (only in the archive), `unread`.

            a.compare("logs")["equal"]
        """
        out: dict[str, Any] = {}; names: dict[str, list[str]] = {"changed": [], "new": [], "missing": [], "unread": []}
        for r in _all(self._args("verify", [], _disk(folder, "folder")), self):
            if "state" in r: names[r["state"]].append(_named(r))
            else: out = {"equal": r["equal"], "same": r["same"], "touched": r["touched"]}
        return {**out, **names}

    # the archive as a whole: the functions of the same names say more

    def verify(self) -> dict[str, Any]:
        """Reads everything and checks every checksum, as `glasspack.verify`. To compare with a folder: `compare`.

            a.verify()["ok"]
        """
        return _summary(_all(self._args("verify", []), self))

    def add(self, inputs: Path | Content | Iterable[Path | Content], *, at: str | None = None, name: str | None = None, exclude: Name | Iterable[Name] | None = None,
            fast: bool = False, small: bool = False, backend: str | None = None, force: bool = False, delete_originals: bool = False, drop_unfinished: bool = False, progress: bool = False) -> dict[str, Any]:
        """Adds files, folders or content to the archive. Arguments and answer are those of `glasspack.add`.

            a.add("today.log", at="2026/12")
        """
        paths, content, flags = _adding(inputs, at, name, exclude, fast, small, backend, force, delete_originals, drop_unfinished); return self._change("add", flags + _progress(progress), *paths, content=content)

    def unpack(self, output: Path | None = None, *, globs: Name | Iterable[Name] | None = None, partial: bool = False, progress: bool = False) -> dict[str, Any]:
        """Restores the files, or only those that match `globs`. Arguments and answer are those of `glasspack.unpack`.

            a.unpack("restored", globs="*.csv")
        """
        flags, some = _unpacking(output, globs, partial); return self._change("unpack", flags + _progress(progress), *some)

    list = files


def _points(p: str) -> list[str]:
    """"ms P50 P99" -> P50_ms, P99_ms: the names that the program gives them."""
    m = re.fullmatch(r"(.*?)((?:\s+[Pp][\d.]+)+)\s*", p); return [f"P{float(w[1:]):g}_{_columns(m[1], 'percentile')[1][0]}" for w in m[2].split()] if m else []


def _yes(x: bool | None) -> str | None:
    if x is not None and not isinstance(x, bool): raise TypeError(f"header is True, False or None, not {type(x).__name__}")
    return None if x is None else "yes" if x else "no"


def _how(ignore_case: bool, fixed: bool, word: bool, invert: bool) -> list[bytes]:
    return _flags(ignore_case=bool(ignore_case), fixed=bool(fixed), word=bool(word), invert=bool(invert))


def _progress(x: bool) -> list[bytes]: return _flags(progress="lines" if x else None)


def _page(limit: int | None, skip: int) -> list[bytes]:
    return _flags(limit=None if limit is None else _number(limit, "limit", 1), skip=_number(skip, "skip") or None)


def _shift(file: Any, n: int | None) -> tuple[Any, int | None]:
    """a.head(5): the archive holds one file, and 5 is the number."""
    if not isinstance(file, int): return file, n
    if n is not None: raise TypeError("the first argument is the name of the file")
    return None, file


class _Stream(io.RawIOBase):
    def __init__(self, run: _Run): self._run, self._end, self._error = run, False, None
    def readable(self) -> bool: return True

    def readinto(self, b: Any) -> int:
        if self._error: raise self._error
        if self._end: return 0
        if self._run.stopped: raise ValueError("the archive was closed before all of the file was read")
        n = self._run.p.stdout.readinto(b)
        if not n:  # an error in the archive must not look like the end of the file
            try: self._run.finish(); self._end = True
            except Exception as e: self._error = e; raise
        return n

    def close(self) -> None:
        if not self.closed: self._run.stop(); super().close()


# --- What needs no open archive -----------------------------------------------------------------------------------------------------------

def open(path: Path, *, threads: int | None = None, memory: str | int | None = None) -> Archive:
    """Opens an archive, to read, search and query it. `threads` and `memory` hold for everything that is asked of it.

        with glasspack.open("logs.glass") as a: print(len(a), "files")
    """
    return Archive(path, threads=threads, memory=memory)


def _inputs(inputs: Any, name: str | None, delete_originals: bool) -> tuple[list[bytes], Content | None]:
    many = [inputs] if isinstance(inputs, (str, os.PathLike, bytes, bytearray, memoryview)) or hasattr(inputs, "read") else list(inputs)
    if not many: raise ValueError("inputs: nothing is named")
    paths, content = [], None
    for x in many:
        if isinstance(x, (str, os.PathLike)): p = _disk(x, "an input"); paths.append(b"./-" if p == b"-" else p); continue
        if isinstance(x, io.TextIOBase): raise TypeError("the file is open as text; open it in binary mode: open(path, 'rb')")
        if not isinstance(x, (bytes, bytearray, memoryview)) and not hasattr(x, "read"): raise TypeError(f"an input is a path, or content: bytes or a file open in binary mode; not {type(x).__name__}")
        if content is not None: raise ValueError("only one of the inputs can be content; add the others with glasspack.add")
        content = x; paths.append(b"-")
    if content is None and name is not None: raise ValueError("name is only for content; a file goes in under its own name")
    if content is not None and delete_originals: raise ValueError("delete_originals is for files, and content has none")
    return paths, content


def _exclude(x: Name | Iterable[Name] | None) -> list[bytes]:
    if x is None: return []
    v = [x] if isinstance(x, (str, bytes, os.PathLike)) else list(x)  # an empty list leaves nothing out
    for g in v:
        if not isinstance(g, (str, bytes, os.PathLike)): raise TypeError(f"exclude is a name or pattern, or a list of them, not of {type(g).__name__}")
    return [b"--exclude=" + _bytes(g) for g in v]


def _adding(inputs: Any, at: str | None, name: str | None, exclude: Any, fast: bool, small: bool, backend: str | None, force: bool, delete_originals: bool, drop_unfinished: bool) -> tuple[list[bytes], Content | None, list[bytes]]:
    paths, content = _inputs(inputs, name, delete_originals)
    return paths, content, _flags(force=bool(force), delete_originals=bool(delete_originals), drop_unfinished=bool(drop_unfinished)) + _level(fast, small, backend) + _texts(at=at, name=name) + _exclude(exclude)


def _unpacking(output: Path | None, globs: Any, partial: bool) -> tuple[list[bytes], list[bytes]]:
    folder = None if output is None else _disk(output, "output")
    return _flags(output=b"./-" if folder == b"-" else folder, partial=bool(partial)), [] if globs is None else _globs(_several(globs, "globs"))


def _level(fast: bool, small: bool, backend: str | None) -> list[bytes]:
    if bool(fast) + bool(small) + (backend is not None) > 1: raise ValueError("only one of fast, small and backend")
    return _flags(fast=bool(fast), small=bool(small)) + _texts(backend=backend)


def pack(inputs: Path | Content | Iterable[Path | Content], output: Path | None = None, *, name: str | None = None, exclude: Name | Iterable[Name] | None = None, fast: bool = False, small: bool = False,
         backend: str | None = None, force: bool = False, delete_originals: bool = False, verify: bool = False, progress: bool = False, threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Packs a folder, a file, or several of them, into one archive; the originals stay.

    One folder is the archive: logs.glass holds what is in logs. One file gives app.log.glass. Several need `output`, and each goes in under its last name.
    `bytes`, or a file open in binary mode, are content: it needs `output`, and is called `name` in the archive ("stdin" if not given). If this Python is
    killed while it reads such a file, the archive holds what came until then.
    `exclude`: a name or pattern, or a list of them: what is left out, by its name in the archive. "*.tmp" fits in every folder, "web/cache" is one folder with all
    that is in it, and a name wins over a pattern: "tmp" is the one at the top if there is one, "**/tmp" every one.
    `fast`: pack in about two thirds of the time, for an archive about a tenth larger. `small`: the smallest archive, about a fifth smaller; packing takes 10
    to 15 times as long, and a search 10 times. Or a compressor by its name, `backend`: "zstd:1" to "zstd:19", "xz:0" to "xz:6", "small", "lz4" or "store".
    `force`: overwrite an existing archive, never anything else.
    `delete_originals`: once every file has been compared with the archive, delete it: the archive takes their place. What `exclude` left out stays; one that fits nothing is an error then, and else a `Note`.
    `verify`: read the new archive back from the disk and compare every file with its original; only then it gets its name. `delete_originals` compares too, right before it deletes.
    `progress`: from the third second on print a line every few seconds to sys.stderr: "packed 40%, 2.1 of 5.2 GB, about 8 s left".
    Returns a dict: archive, files, bytes, packed, skipped_or_changed; with `exclude` also excluded, excluded_folders (how many were left out); with `delete_originals` also deleted, deleted_bytes, kept; with `verify` also verified (how many files are the same as their originals) and, if some are longer now than when they were packed, grown (how many more these are), and, if another program has some open to write, in_use (how many more these are; macOS does not tell).

        glasspack.pack("logs")                                    # logs.glass
        glasspack.pack(["app.log", "conf"], "all.glass", small=True)
        glasspack.pack("site", exclude=["*.tmp", "web/cache"])
        glasspack.pack(response.content, "page.glass", name="page.json")
    """
    paths, content = _inputs(inputs, name, delete_originals)
    if output is None and (content is not None or len(paths) > 1): raise ValueError("several inputs, or content, need the name of the archive: output")
    flags = _flags(output=None if output is None else _disk(output, "output"), force=bool(force), delete_originals=bool(delete_originals), verify=bool(verify)) + _level(fast, small, backend) + _texts(name=name) + _exclude(exclude)
    return _summary(_all([b"pack", *flags, *_progress(progress), *_limits(threads, memory), b"--", *paths], content=content))


def add(archive: Path, inputs: Path | Content | Iterable[Path | Content], *, at: str | None = None, name: str | None = None, exclude: Name | Iterable[Name] | None = None, fast: bool = False, small: bool = False,
        backend: str | None = None, force: bool = False, delete_originals: bool = False, drop_unfinished: bool = False, progress: bool = False, threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Adds files and folders to an archive, or content (see `pack`); files that are there already unchanged are skipped.

    Each goes in under its last name; "logs/." stands for what is in the folder logs. `at`: a folder of the archive to put them into.
    `force`: files that changed take the place of the version in the archive; without it they are an error. `delete_originals`: delete the files on the disk
    afterwards, once compared. `exclude`: what is left out, as for `pack`, by the name it would have in the archive; what the archive has already stays. `fast`, `small`, `backend`, `progress`: as for `pack`; without them what is added is packed like most of the archive. Only one at a time can change an archive; the others get an error with the code busy after 0.2 seconds.
    An archive whose end is not complete, for it was cut or a change was interrupted, is refused with the code unfinished; `drop_unfinished` adds to its last complete state instead, and what was at the end is gone.
    Returns a dict: archive, files, replaced, unchanged, bytes, packed, skipped_or_changed; and as `pack` with `exclude` and `delete_originals`.

        glasspack.add("logs.glass", "today.log", at="2026/12")
        glasspack.add("logs.glass", b"done\\n", name="state.txt")
    """
    paths, content, flags = _adding(inputs, at, name, exclude, fast, small, backend, force, delete_originals, drop_unfinished)
    return _summary(_all([b"add", *flags, *_progress(progress), *_limits(threads, memory), b"--", _disk(archive, "the archive"), *paths], content=content))


def unpack(archive: Path, output: Path | None = None, *, globs: Name | Iterable[Name] | None = None, partial: bool = False, progress: bool = False,
           threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Restores the files, or only those that match `globs`, a name or pattern or a list of them.

    `output`: a folder to make, or one that is there; no file in it is ever overwritten. Without it: a new folder in the current one, with the name of the
    archive without .glass; or, from app.log.glass with only app.log in it, that file. `progress`: as for `pack`. Returns a dict: folder, files, bytes.
    From a damaged archive the good files are restored, and then an `Error` with the code damaged names the others in `.files`.
    `partial`: of those the good parts are written too, as NAME.partial: whole lines of text, and zeros in place of what is lost in others. The `Error` comes all the same.

        glasspack.unpack("logs.glass", "restored", globs="*.csv")
    """
    flags, some = _unpacking(output, globs, partial)
    return _summary(_all([b"unpack", *flags, *_progress(progress), *_limits(threads, memory), b"--", _disk(archive, "the archive"), *some]))


def verify(archive: Path | Iterable[Path], *, threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Reads everything and checks every checksum. Returns a dict (ok, files, bytes); damage is an `Error`, whose `.files` names the damaged files.
    Of a folder all archives in it and in its folders are checked, by their names that end in .glass; of a list each one. The dict has then also
    `archives`, how many there were; one that is not good does not stop the others, and `.files` of the `Error` names the archives that are not.
    To compare with a folder: glasspack.open(archive).compare(folder).

        glasspack.verify("logs.glass")["ok"]
        glasspack.verify("backup")["archives"]                    # all in this folder
    """
    one = isinstance(archive, (str, os.PathLike, bytes, bytearray)); paths = [_disk(archive, "the archive")] if one else [_disk(a, "an archive") for a in archive]  # type: ignore[union-attr]
    if not paths: raise ValueError("no archive was given")
    dirs = sum(map(os.path.isdir, paths))
    if 0 < dirs < len(paths): raise ValueError("a list has archives or folders with archives, not both; to compare with a folder: open(archive).compare(folder)")
    out = _many([b"verify", *_limits(threads, memory), b"--"], paths)
    return _summary(out) if one and not dirs else {"ok": True, "archives": len(out), "files": sum(r["files"] for r in out), "bytes": sum(r["bytes"] for r in out)}


def remove(archive: Path, globs: Name | Iterable[Name], *, dry_run: bool = False, drop_unfinished: bool = False, threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Takes files off the list of an archive: names, folders with all that is in them, or patterns. Their bytes stay until `compact`.
    A name wins over a pattern; if one of them fits nothing, nothing at all is removed. `drop_unfinished`: as for `add`.

    Returns a dict: archive, files, folders, links, bytes, spare (what `compact` would give back). dry_run=True changes nothing, and gives archive and `names`.

        glasspack.remove("logs.glass", ["web", "*.tmp"], dry_run=True)["names"]
    """
    args = [b"rm", *_flags(dry_run=bool(dry_run), drop_unfinished=bool(drop_unfinished)), *_limits(threads, memory), b"--", _disk(archive, "the archive"), *_globs(_several(globs, "globs"))]; r = _all(args)
    return {"archive": os.fsdecode(archive), "names": [_named(x) for x in r]} if dry_run else _summary(r)


def merge(archives: Iterable[Path], output: Path, *, on_conflict: str = "error", prefix: Iterable[str] | None = None, force: bool = False,
          threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Joins archives into a new one, without packing anything again; the old ones stay.

    `on_conflict`: a name that several have, with different content: "error", "keep-first" or "keep-last". `prefix`: a folder for each archive, in their
    order, to put its files into; "" for the top. `force`: overwrite an existing archive. Returns a dict.

        glasspack.merge(["mon.glass", "tue.glass"], "week.glass", prefix=["mon", "tue"])
    """
    many = [_disk(x, "an archive") for x in _several(archives, "archives")]
    if on_conflict not in ("error", "keep-first", "keep-last"): raise ValueError(f"on_conflict is 'error', 'keep-first' or 'keep-last', not {on_conflict!r}")
    into = [] if prefix is None else [prefix] if isinstance(prefix, str) else list(prefix)
    if prefix is not None and len(into) != len(many): raise ValueError(f"prefix names a folder for each archive: {len(many)}, not {len(into)}")
    flags = _flags(output=_disk(output, "output"), force=bool(force), on_conflict=None if on_conflict == "error" else on_conflict) + [f for p in into for f in _texts(prefix=p)]
    return _summary(_all([b"merge", *flags, *_limits(threads, memory), b"--", *many]))


def compact(archive: Path, output: Path | None = None, *, drop_unfinished: bool = False, threads: int | None = None, memory: str | int | None = None) -> dict[str, Any]:
    """Gives back the space of files that were removed or replaced, and joins the small blocks of many adds. The new archive takes the place of the old
    one when it is complete; with `output` it is written there, and the old one stays. Returns a dict: archive, before, after (bytes), changed.
    It also repairs a damaged list of files, if all else is good; a `Note` says so. An archive whose end is not complete, for it was cut or a change was interrupted, is refused with the
    code unfinished; `drop_unfinished` gives up that end, and nothing else, and a `Note` names the files that were in it.

        glasspack.compact("logs.glass")["after"]
    """
    return _summary(_all([b"compact", *_flags(output=None if output is None else _disk(output, "output"), drop_unfinished=bool(drop_unfinished)), *_limits(threads, memory), b"--", _disk(archive, "the archive")]))
