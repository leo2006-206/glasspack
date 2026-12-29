"""python3 python/test_glasspack.py [CLASS[.TEST]]   Tests of glasspack.py, against plain Python on the same files. Needs the program in $GLASS, and nothing but the standard library;
what needs pandas or pyarrow is skipped without them. The tests of the wheel need uv, on the PATH or in $UV; $GLASS_WHEEL names a wheel to test, else one is made around $GLASS.
With $GLASS_BUILD=1 it is also built from the source, as `pip install FOLDER` does, which takes a minute.
Everything happens in a new folder in $GLASS_TMP, or in the usual place for temporary files."""
import ast, atexit, collections, contextlib, csv, ctypes, decimal, faulthandler, gc, glob, inspect, io, json, os, pathlib, pickle, random, re, shutil, signal, stat, statistics, struct, subprocess, sys, tempfile, textwrap, threading, time, typing, unittest, warnings, zipfile
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE); sys.dont_write_bytecode = True
import glasspack, backend
WINDOWS, MACOS, LINUX = (sys.platform == x for x in ("win32", "darwin", "linux"))
if not WINDOWS: import fcntl, pty, resource, termios
if not os.environ.get("GLASS"): sys.exit("name the program: GLASS=.../glass python3 " + sys.argv[0])
EXE = os.environ["GLASS"] = os.path.abspath(os.environ["GLASS"]); TMP = os.path.realpath(tempfile.mkdtemp(prefix="glass-python-", dir=os.environ.get("GLASS_TMP"))); atexit.register(shutil.rmtree, TMP, True); POPEN = subprocess.Popen  # some tests put another in its place


def put(p, b):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f: f.write(b if isinstance(b, (bytes, bytearray)) else b.encode("utf-8", "surrogateescape"))
def get(p):
    with open(p, "rb") as f: return f.read()
def tree(d): return {os.path.relpath(os.path.join(r, f), d).replace(os.sep, "/"): get(os.path.join(r, f)) for r, _, v in os.walk(d) for f in v if not os.path.islink(os.path.join(r, f))}
def lines(b): return b.split(b"\n")[:-1] if b.endswith(b"\n") else b.split(b"\n") if b else []

# --- What differs between systems ---
PROGRAM, SCRIPTS = ("glass.exe", "Scripts") if WINDOWS else ("glass", "bin")
PYTHON = "python.exe" if WINDOWS else "python"
NEEDED = {k: os.environ[k] for k in ("SYSTEMROOT", "TEMP", "TMP", "USERPROFILE") if k in os.environ} if WINDOWS else {}  # without these no program starts there
ODD, SAID = ("\udcff", "\ufffd") if LINUX else ("ÿ", "ÿ")  # in the name of a file: a byte that is no text, and how it is printed. Other disks take only text: there it is a letter
def possible(name):
    """Can a file be called so here?"""
    if LINUX: return True
    try: name.encode()
    except UnicodeEncodeError: return False
    return not WINDOWS or not re.search(r'[\x00-\x1f\\\\:*?"<>|]|[. ](/|$)', name)
def processes():
    """The number of each process, and of the one that started it. Linux: dead ones that nobody waited for too."""
    if LINUX:
        for p in glob.glob("/proc/[0-9]*/stat"):
            try: yield int(p.split("/")[2]), int(get(p).rsplit(b")", 1)[1].split()[1])
            except OSError: continue
    elif MACOS:
        p = POPEN(["ps", "-axo", "pid=,ppid="], stdout=subprocess.PIPE)
        for l in p.communicate()[0].splitlines():
            if int(l.split()[0]) != p.pid: yield tuple(map(int, l.split()))
    else:
        from ctypes import wintypes as w
        class Entry(ctypes.Structure): _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD), ("heap", ctypes.c_size_t), ("module", w.DWORD), ("threads", w.DWORD), ("parent", w.DWORD), ("priority", w.LONG), ("flags", w.DWORD), ("exe", w.WCHAR * 260)]
        k = ctypes.WinDLL("kernel32"); k.CreateToolhelp32Snapshot.restype = w.HANDLE; h = w.HANDLE(k.CreateToolhelp32Snapshot(2, 0)); e = Entry(size=ctypes.sizeof(Entry)); more = k.Process32FirstW(h, ctypes.byref(e))
        while more: yield e.pid, e.parent; more = k.Process32NextW(h, ctypes.byref(e))
        k.CloseHandle(h)
def children():
    """Processes started from here that are still there."""
    return [a for a, b in processes() if b == os.getpid()]
def fds():
    """Files that are open here. Windows does not tell."""
    if LINUX: return sorted(os.readlink(f"/proc/self/fd/{f}") for f in os.listdir("/proc/self/fd") if os.path.lexists(f"/proc/self/fd/{f}"))
    return sorted(os.listdir("/dev/fd")) if MACOS else []


def end_all():
    """Says where every thread is, and ends the tests with all that they started: a program that is left would hold their output, and who reads that would wait on."""
    faulthandler.dump_traceback(); every, mine = list(processes()), [os.getpid()]
    for p in mine: mine += [a for a, b in every if b == p and a not in mine]
    for p in mine[1:]:
        with contextlib.suppress(OSError): os.kill(p, signal.SIGTERM if WINDOWS else signal.SIGKILL)
    os._exit(1)
class Limited(unittest.TestCase):
    """A test that hangs ends all of it after five minutes, and says in which line it waited: else the whole job stops, and nobody learns why."""
    LIMIT = 300
    def run(self, result=None):
        t = threading.Timer(self.LIMIT, end_all); t.daemon = True; t.start(); faulthandler.dump_traceback_later(self.LIMIT + 30, exit=True)  # the second is for a thread that lets no other one run, and for what comes between two tests
        try: return super().run(result)
        finally: t.cancel(); t.join(); faulthandler.dump_traceback_later(self.LIMIT + 30, exit=True)


class Case(Limited):
    maxDiff = 2000
    def setUp(self):
        self.d = tempfile.mkdtemp(dir=TMP); self.before = (children(), fds()); warnings.simplefilter("error", glasspack.Note)  # a note that no test expects is a fault
    def tearDown(self):
        gc.collect(); self.assertEqual((children(), fds()), self.before, "a process or an open file was left"); self.assertFalse(glasspack._live)
    def make(self, files, name="s", **k):
        for n, b in files.items(): put(os.path.join(self.d, name, n), b)
        os.makedirs(os.path.join(self.d, name), exist_ok=True); glasspack.pack(os.path.join(self.d, name), force=True, **k); return glasspack.open(os.path.join(self.d, name + ".glass"))
    def fails(self, code, f, *a, **k):
        with self.assertRaises(glasspack.Error) as e: f(*a, **k)
        self.assertEqual(e.exception.code, code, e.exception); return e.exception
    def notes(self, f, *a, **k):
        with warnings.catch_warnings(record=True) as w: warnings.simplefilter("always", glasspack.Note); r = f(*a, **k)
        return r, [str(x.message) for x in w]


class Reading(Case):
    NAMES = ["a.log", "-v", "--help", "*.log", "x[1].txt", "x1.txt", "[*].log", "{a,b}.txt", "a?b", "ab.csv", "sp ace.txt", "é/ü.log", "new\nline.txt", "q'\"$.csv", "back\\slash", "deep/er/file.json", "deep/a.log", "odd\udcff.log", "odd\udcfe[1].log", "tab\t.txt", ".hidden", "a.glass:b", "~", "%s", "-"]
    NAMES = [n for n in NAMES if possible(n)]
    def content(self, d):
        k = d.randrange(9)
        if k == 0: return b""
        if k == 1: return b"\n" * d.randrange(1, 5)
        if k == 2: return b"no end"
        if k == 3: return b"".join(b"%d win\r\n" % i for i in range(d.randrange(1, 40)))
        if k == 4: return bytes(d.choice(b"ab\xff\xe9\n \r\xc3\xa9") for _ in range(d.randrange(1, 400)))
        if k == 5: return b"x" * d.randrange(1, 300_000) + b"\n" + "ä€😀".encode() * d.randrange(1, 9)
        if k == 6: return b"\xef\xbb\xbfbom\nline\n"
        if k == 7: return "".join(f"2026-12-{d.randrange(1, 28):02} took {d.randrange(10**d.randrange(1, 25))} ms\n" for _ in range(d.randrange(1, 3000))).encode()
        return "a\u2028b\x0bc\x0cd\x85e\x1cf\n".encode() * 3 + b"end"
    def test_random_folders(self):
        for seed in range(12):
            d = random.Random(seed); files = {n: self.content(d) for n in d.sample(self.NAMES, d.randrange(1, len(self.NAMES)))}
            with self.subTest(seed=seed):
                a = self.make(files, f"r{seed}", threads=d.choice([1, 4]))
                self.assertEqual(len(a), len(files)); self.assertEqual([f.path for f in a.files()], sorted(files, key=lambda n: n.encode("utf-8", "surrogateescape"))); self.assertEqual([f.path for f in a.list()], [f.path for f in a.files()])
                for f in a.files(): self.assertEqual((f.type, f.bytes, f.lines, f.target), ("file", len(files[f.path]), files[f.path].count(b"\n"), None), f)
                for n in self.NAMES:
                    self.assertEqual(n in a, n in files, n)
                    if n not in files:
                        for f in (a.read_bytes, a.read_text, a.open, lambda n: list(a.head(n)), lambda n: list(a.tail(n)), lambda n: list(a.slice(n))): self.assertIn(self.fails("no-file", f, n).code, "no-file")
                        continue
                    b = files[n]; want = [(i, l) for i, l in enumerate(lines(b), 1)]; raw = lambda r: [(x.line, x.raw) for x in r]; k = d.randrange(1, 12)
                    self.assertEqual(a.read_bytes(n), b); self.assertEqual(a.read_bytes(n.encode("utf-8", "surrogateescape")), b); self.assertEqual(a.read_text(n, encoding="latin-1"), b.decode("latin-1")); self.assertEqual(a.read_text(n, errors="replace"), b.decode("utf-8", "replace"))
                    with a.open(n) as f: self.assertEqual(f.read(5) + f.read(), b)
                    with a.open(n, "r", errors="replace") as f, io.TextIOWrapper(io.BytesIO(b), "utf-8", "replace") as g: self.assertEqual(f.readlines(), g.readlines())
                    self.assertEqual(raw(a.head(n)), want[:10]); self.assertEqual(raw(a.head(n, k)), want[:k]); self.assertEqual(raw(a.head(n, n=-k)), want[:-k]); self.assertEqual(raw(a.head(n, 0)), [])
                    self.assertEqual(raw(a.tail(n, k)), want[-k:]); self.assertEqual(raw(a.tail(n, 0)), []); self.assertEqual(raw(a.slice(n)), want); self.assertEqual(raw(a.slice(n, k)), want[k - 1:]); self.assertEqual(raw(a.slice(n, 2, k + 2)), want[1:k + 2]); self.assertEqual(raw(a.slice(n, -k)), want[-k:]); self.assertEqual(raw(a.slice(n, 2, -2)), want[1:-1])
                    self.assertEqual([x.text for x in a.slice(n)], [l.decode("utf-8", "replace") for _, l in want])
                words = {c.file: c for c in a.wc()}; self.assertEqual({n: (c.lines, c.bytes) for n, c in words.items()}, {n: (b.count(b"\n"), len(b)) for n, b in files.items()}); self.assertEqual([c._replace(words=None) for c in a.wc()], a.wc(fast=True))
                self.assertEqual(a.compare(os.path.join(self.d, f"r{seed}"))["equal"], True); r = glasspack.unpack(a, os.path.join(self.d, f"u{seed}")); self.assertEqual(tree(r["folder"]), files); self.assertEqual((r["files"], r["bytes"]), (len(files), sum(map(len, files.values())))); self.assertEqual(glasspack.verify(a)["ok"], True)
    def test_words(self):
        b = "one two\n three\tfour \n\nfünf\n".encode(); self.assertEqual(self.make({"a": b}).wc("a"), [glasspack.Count("a", 4, 5, len(b))])
    def test_one_file_needs_no_name(self):
        a = self.make({"app.log": "".join(f"{i}\n" for i in range(1, 101))}); self.assertEqual(a.read_text()[:4], "1\n2\n"); self.assertEqual(next(a.head()), (1, "1"))
        self.assertEqual([x.text for x in a.head(2)], ["1", "2"]); self.assertEqual([x.text for x in a.head(n=2)], ["1", "2"]); self.assertEqual([x.text for x in a.tail(2)], ["99", "100"]); self.assertEqual([x.line for x in a.slice(98)], [98, 99, 100]); self.assertEqual([x.line for x in a.slice(3, 4)], [3, 4]); self.assertEqual([x.line for x in a.slice(-2)], [99, 100]); self.assertEqual([x.line for x in a.slice(3, end=4)], [3, 4])
        with a.open() as f: self.assertEqual(f.readline(), b"1\n")
        b = self.make({"x": "1\n", "y": "2\n"}, "two"); self.fails("which", b.read_bytes); self.assertEqual(b.read_text("x"), "1\n")
    def test_folders_and_links(self):
        os.makedirs(f"{self.d}/s/sub/empty"); os.symlink("a.txt", f"{self.d}/s/link"); a = self.make({"a.txt": "x\n", "sub/b.txt": "y\n"}); self.assertEqual(len(a), 2); self.assertEqual([f.path for f in a.files()], ["a.txt", "sub/b.txt"])
        self.assertEqual([(f.path, f.type, f.target, f.bytes) for f in a.files(all=True)], [("a.txt", "file", None, 2), ("link", "link", "a.txt", None), ("sub", "folder", None, None), ("sub/b.txt", "file", None, 2), ("sub/empty", "folder", None, None)])
        for n in ("sub", "link", "sub/", "", "nope"): self.assertNotIn(n, a)
        self.assertIn(b"a.txt", a); self.assertTrue(a); self.assertEqual([f.path for f in a.files("sub")], ["sub/b.txt"]); self.fails("no-match", a.files, "a.txt", "nope")
        e = self.make({}, "none"); self.assertEqual((len(e), bool(e), e.files(), e.wc(), list(e.grep("x"))), (0, True, [], [], []))
    def test_text_that_is_not_utf8(self):
        a = self.make({"l1.txt": "é\nü".encode("latin-1")})
        with self.assertRaises(UnicodeDecodeError): a.read_text("l1.txt")
        self.assertEqual(a.read_text("l1.txt", encoding="latin-1"), "é\nü"); self.assertEqual(a.read_text("l1.txt", errors="replace"), "\ufffd\n\ufffd"); m = next(a.grep("^", "l1.txt")); print(m.text, file=io.TextIOWrapper(io.BytesIO(), "utf-8")); self.assertEqual(m.raw.decode("latin-1"), "é")
        with a.open("l1.txt", "r", encoding="latin-1") as f: self.assertEqual(f.read(), "é\nü")
    def test_a_stream_for_csv(self):
        rows = [{"id": str(i), "t": f"say \"{i}\"\r\nor, not"} for i in range(5000)]; s = io.StringIO(newline=""); w = csv.DictWriter(s, ["id", "t"]); w.writeheader(); w.writerows(rows); a = self.make({"t.csv": s.getvalue()})
        with a.open("t.csv", "r", newline="") as f: self.assertEqual(list(csv.DictReader(f)), rows)


class Searching(Case):
    def setUp(self):
        super().setUp(); d = random.Random(5); word = ["error", "Error", "ok", "time.out", "timeXout", "é", "[x]", "err", "errors", "\u2028", "--all", "a\tb"]
        self.f = {f"{k}/{i}.{e}": "".join(" ".join(d.choice(word) for _ in range(d.randrange(5))) + d.choice(["\n", "\n", "\r\n"]) for _ in range(400)).encode() for k in ("p", "q") for i, e in enumerate(["log", "txt"])}; self.f[f"odd{ODD}.log"] = b"error \xff here\nok\n"; self.a = self.make(self.f)
    def want(self, rx, names=None, flags=0, invert=False):
        r = re.compile(rx, flags); return sorted((n, i, l) for n, b in self.f.items() if names is None or names(n) for i, l in enumerate(lines(b), 1) if bool(r.search(l.decode("utf-8", "replace"))) != invert)
    def test_grep_is_re(self):
        got = lambda *g, **k: sorted((m.file, m.line, m.raw) for m in self.a.grep(*g, **k)); log = lambda n: n.endswith(".log")
        self.assertEqual(got("err"), self.want("err")); self.assertEqual(got("time.out", "*.log"), self.want("time.out", log)); self.assertEqual(got("time.out", fixed=True), self.want(r"time\.out")); self.assertEqual(got("ERR", ignore_case=True), self.want("err", flags=re.I)); self.assertEqual(got("err", word=True), self.want(r"\berr\b"))
        self.assertEqual(got("err", invert=True), self.want("err", invert=True)); self.assertEqual(got("--all", "p/**", fixed=True), self.want("--all", lambda n: n[0] == "p")); self.assertEqual(got("é.*x", "p/0.log", "q/1.txt"), self.want("é.*x", lambda n: n in ("p/0.log", "q/1.txt"))); self.assertEqual(got("nothing"), [])
        self.assertEqual(self.a.count("err", "*.log"), dict(collections.Counter(n for n, _, _ in self.want("err", log)))); self.assertEqual(self.a.count("nothing"), {}); self.assertEqual(self.a.count("ERR", ignore_case=True, word=True), dict(collections.Counter(n for n, _, _ in self.want(r"\berr\b", flags=re.I)))); self.assertEqual(sum(self.a.count("err", invert=True).values()), len(self.want("err", invert=True)))
    def test_limit_skip_width_context(self):
        every = list(self.a.grep("error")); self.assertEqual(list(self.a.grep("error", limit=7)), every[:7]); self.assertEqual(list(self.a.grep("error", limit=7, skip=5)), every[5:12]); self.assertEqual(list(self.a.grep("error", skip=len(every) - 1)), every[-1:])
        n = "p/0.log"; l = lines(self.f[n]); hit = [i for i, x in enumerate(l) if b"[x]" in x]
        for k, (before, after) in (({"context": 2}, (2, 2)), ({"before_context": 1}, (1, 0)), ({"after_context": 3}, (0, 3)), ({"before_context": 0, "after_context": 1}, (0, 1))):
            near = sorted({j for i in hit for j in range(max(0, i - before), min(len(l), i + after + 1))}); self.assertEqual([(m.line, m.raw, m.context) for m in self.a.grep("[x]", n, fixed=True, **k)], [(j + 1, l[j], j not in hit) for j in near])
        b = self.make({"long.txt": "a" * 5000 + "needle" + "b" * 5000 + "\n"}, "long"); self.assertEqual(len(next(b.grep("needle")).text), 10006); m, n = self.notes(lambda: list(b.grep("needle", width=60))); self.assertIn("needle", m[0].text); self.assertLess(len(m[0].raw), 100); self.assertIn("shortened", n[0])
    def test_many(self):
        n = 200_000; b = "".join(f"line {i}\n" for i in range(n)); a = self.make({"b.log": b}, "big"); self.assertEqual([m.line for m in a.grep("line")], list(range(1, n + 1))); self.assertEqual(sum(1 for _ in a.slice("b.log")), n); self.assertEqual(sum(a.count("9$").values()), n // 10)


class Asking(Case):
    def setUp(self):
        super().setUp(); d = random.Random(6); self.rows = [{"id": i, "ms": d.randrange(4000) / 4, "host": f"h{d.randrange(3)}", "note": d.choice([None, "é \"q\"", "a, b", "x\ny"])} for i in range(3000)]; s = io.StringIO(newline=""); w = csv.DictWriter(s, list(self.rows[0]), lineterminator="\n"); w.writeheader(); w.writerows(self.rows)
        self.a = self.make({"t.csv": s.getvalue(), "in/t.jsonl": "".join(json.dumps(r) + "\n" for r in self.rows), "app.log": "".join(f"job {r['id']} took {r['ms']} ms\n" for r in self.rows)})
    def test_rows(self):
        for f in ("t.csv", "*.jsonl"):
            with self.subTest(f):
                q = lambda **k: list(self.a.query(f, **k)); some = [r for r in self.rows if r["ms"] > 500 and r["host"] == "h1"]; self.assertEqual(q(), self.rows); self.assertEqual(q(where="ms > 500 and host = 'h1'"), some); self.assertEqual(q(select=["ms", "id"]), [{"ms": r["ms"], "id": r["id"]} for r in self.rows]); self.assertEqual(q(select="ms, id"), q(select=("ms", "id")))
                self.assertEqual(q(limit=5, skip=3), self.rows[3:8]); self.assertEqual([r["ms"] for r in q(sort="ms desc")], sorted((r["ms"] for r in self.rows), reverse=True)); self.assertEqual({r["host"]: r["count"] for r in q(count_by=["host"])}, collections.Counter(r["host"] for r in self.rows)); self.assertEqual(q(count_by="host", sort="count desc", limit=1)[0]["count"], max(collections.Counter(r["host"] for r in self.rows).values()))
                x = self.a.query(f, where="ms > 500"); self.assertEqual(x.count(), sum(r["ms"] > 500 for r in self.rows)); self.assertEqual(next(x)["id"], next(r["id"] for r in self.rows if r["ms"] > 500)); x.close(); self.assertEqual(self.a.read_columns(f), {k: [r[k] for r in self.rows] for k in self.rows[0]})
                self.assertEqual(self.a.read_columns(f, columns="id", where="ms > 500", sort="id desc", limit=4), {"id": [r["id"] for r in self.rows if r["ms"] > 500][::-1][:4]}); self.assertEqual(self.a.read_columns(f, columns=["id", "ms"], where="ms < 0"), {"id": [], "ms": []})
        self.assertEqual([r["n"] for r in self.a.query("app.log", parse="job {n} took {ms} ms", where="ms > 500")], [r["id"] for r in self.rows if r["ms"] > 500]); self.assertEqual(self.a.query("app.log", parse="job {n} took").count(), 3000); self.assertEqual(next(self.a.query("in/t.jsonl", select="_file, _line, _text")), {"_file": "in/t.jsonl", "_line": 1, "_text": json.dumps(self.rows[0])})
        for k in ({"limit": 3}, {"skip": 1}, {"count_by": "host"}):
            with self.assertRaises(ValueError): self.a.query("t.csv", **k).count()
        self.assertIn("host", self.fails("no-column", lambda: list(self.a.query("t.csv", select="hsot"))).fix)
    def test_values(self):
        big = 12345678901234567890123; j = [{"a": big, "b": 0.1, "c": True, "d": None, "e": [1, {"f": 2.5, "g": False}], "h": "007", "i": "ü\u2028\ud83d"}, {"a": -1, "b": 1e300}]; a = self.make({"v.jsonl": "".join(json.dumps(r) + "\n" for r in j), "v.csv": f"n,x\n1,1.50\n{big},0.12345678901234567890\n007,1e999\n-0,true\n3,\n+5,12345678901234567.5\n", "digits.jsonl": '{"a": %s}\n{"a": 2}\n' % ("7" * 9000)}, "v")
        self.assertEqual(list(a.query("v.jsonl")), j); r = a.read_columns("v.csv"); D = decimal.Decimal; self.assertEqual(r["n"][:3], [1, big, "007"]); self.assertEqual(r["x"], [1.5, D("0.12345678901234567890"), D("1e999"), True, None, D("12345678901234567.5")]); self.assertEqual([type(x) for x in r["x"][:2]], [float, D])
        t = a.read_columns("v.csv", text=True); self.assertEqual(t, {"n": ["1", str(big), "007", "-0", "3", "+5"], "x": ["1.50", "0.12345678901234567890", "1e999", "true", None, "12345678901234567.5"]}); self.assertEqual(next(a.query("v.jsonl", text=True))["e"], ["1", {"f": "2.5", "g": "false"}])
        x = a.read_columns("digits.jsonl")["a"]; self.assertEqual((x[0] % 10**9, x[0] // 10**8999, x[1]), (777777777, 7, 2))
    def found(self, text, name="a.csv", **k):
        """The rows, and what was said."""
        self.k = getattr(self, "k", 0) + 1; a = self.make({name: text}, f"f{self.k}"); return self.notes(lambda: list(a.query(name, **k)))
    def test_found_by_a_tester(self):
        # a first line that does not look like names is a row, and that is said
        for text in (",v\n0,1\n1,2\n", "country,2020,2021\nfr,1,2\n", "a,a,b\n1,2,3\n"):
            r, n = self.found(text); self.assertEqual((list(r[0])[:2], len(r), len(n)), (["c1", "c2"], text.count("\n"), 1)); self.assertIn("header=True", n[0]); self.assertEqual(self.found(text, header=False), (r, []))
        self.assertEqual(self.found("country,2020,2021\nfr,1,2\n", header=True), ([{"country": "fr", "2020": 1, "2021": 2}], [])); r, n = self.found("a,a,b\n1,2,3\n", header=True); self.assertEqual((len(n), "'a'" in n[0]), (1, True)); self.assertEqual(self.found(",v\n0,1\n", header=True)[1], []); self.assertEqual(self.found("a,b\n1,2\n"), ([{"a": 1, "b": 2}], []))
        # and also where no whole rows come, from the program itself
        a = self.make({"p.csv": ",v\n0,1\n", "n.csv": "1,2\n3,4\n"}, "unnamed"); many = lambda f: self.notes(f)[1]
        self.assertEqual([len(many(lambda: a.query(g, **q).count())) for g, q in (("p.csv", {}), ("p.csv", {"header": True}), ("p.csv", {"header": False}), ("n.csv", {}), ("p.csv", {"where": "c1 = 0"}))], [1, 0, 0, 0, 0]); self.assertIn("header=True", many(lambda: a.query("p.csv").count())[0]); self.assertEqual(len(many(lambda: list(a.query("p.csv", select="_line")))), 1)
        # a float that was written with more digits than it needs is a float
        d = random.Random(9); x = [d.uniform(-1, 1) * 10**d.randrange(-30, 30) for _ in range(3000)]
        for f in ("%.18e", "%.17g", "%.25f", "%r"):
            w = [f % v for v in x]; r = [v["x"] for v in self.found("x\n" + "\n".join(w) + "\n")[0]]; self.assertEqual(r, [int(v) if re.fullmatch(r"-?\d+", v) else float(v) if type(y) is float else decimal.Decimal(v) for v, y in zip(w, r)]); self.assertFalse(f != "%.25f" and decimal.Decimal in map(type, r), f)
        # advice
        a = self.make({"a.log": "x (y\r\n"}); e = self.fails("no-file", a.read_bytes, "nope"); self.assertEqual(e.fix, e.fix.strip()); self.assertIn("fixed=True", self.fails("pattern", lambda: list(a.grep("("))).fix); self.assertEqual(len(list(a.grep(r"y\r?$"))), 1)
        try: import pandas
        except ImportError: return
        a = self.make({"d.csv": "id,v\n1,0.1\n2,0.12345678901234567890\n3,4\n4,\n"}, "dec"); v = a.query("d.csv").pandas().v; self.assertEqual(v.dropna().sum(), decimal.Decimal("4.2234567890123456789")); self.assertEqual(v[0], decimal.Decimal("0.1"))
    def test_messages_in_python(self):
        a = self.make({"app.log": "1\n2\n", **({"new\nline": "1\n"} if possible("new\nline") else {}), "web/x.log": "3\n", "web/t.csv": "id,s\n1,2\n"}, "msg")
        # one file is asked for, so a folder is an error, as before; many files can be named by their folder
        for f in (a.head, a.tail, a.slice): self.assertIn("web is a folder", str(self.fails("no-file", lambda: list(f("web")))))
        for f in (a.read_bytes, a.read_text): self.fails("no-file", f, "web")
        with self.assertRaises(glasspack.Error): a.open("web").read()
        self.assertEqual({c.file: c.lines for c in a.wc("web")}, {"web/x.log": 1, "web/t.csv": 2}); self.assertNotIn("web", a); self.assertIn("web/x.log", a)
        # lines past the end are an empty list without a word; the command proposed for a shell does not get into `fix`
        for f in filter(possible, ("app.log", "new\nline")): self.assertEqual(self.notes(lambda: list(a.slice(f, 5, 9))), ([], [])); self.assertEqual(self.notes(lambda: len(list(a.slice(f, 1, 9))))[1], [])
        for f in (a.read_bytes, lambda n: list(a.head(n)), lambda n: list(a.grep("x", n))):
            with self.assertRaises(glasspack.Error) as e: f("app.lgo")
            self.assertEqual(e.exception.fix, "did you mean app.log?"); self.assertNotIn("run:", str(e.exception))
        self.assertNotIn("the shell takes", self.fails("where", lambda: list(a.query("web/t.csv", where="id"))).fix); self.assertEqual(self.fails("no-match", glasspack.unpack, a, globs="sub/").fix, "a folder to unpack into belongs to output")
        d = tempfile.mkdtemp(dir=self.d); here = os.getcwd(); os.chdir(d)
        try: self.assertEqual(glasspack.unpack(a, "-", globs="app.log")["files"], 1); self.assertEqual(sorted(tree("./-")), ["app.log"]); self.assertIn("glass pack", self.fails("io", glasspack.add, "new.glass", "-").fix)
        finally: os.chdir(here)
    def test_found_by_the_review(self):
        # a name is one file, also if others in folders are called so; and it need not be UTF-8
        odd = f"caf{ODD}.csv"; a = self.make({"t.csv": "ms\n1\n2\n", "web/t.csv": "ms\n7\n8\n9\n", odd: "ms\n4\n"}, "same"); self.assertEqual({f.path: a.query(f.path).count() for f in a.files()}, {"t.csv": 2, "web/t.csv": 3, odd: 1})
        self.assertEqual(sum(len(list(a.grep("ms", f.path))) for f in a.files()), 3); self.assertEqual(a.query("**/t.csv").count(), 5); self.assertEqual([f.path for f in a.files("t.csv")], ["t.csv"]); self.assertEqual(a.count("ms", odd), {odd: 1}); self.fails("name", a.files, "")
        with tempfile.TemporaryDirectory(dir=self.d) as d: glasspack.unpack(a, d, globs="t.csv"); self.assertEqual(list(tree(d)), ["t.csv"])
        # without rows the columns are there
        a = self.make({"a.csv": "id,ms\n1,2\n", "j.jsonl": '{"x":1}\n', "l.log": "took 5 ms\n"}, "none"); self.assertEqual(a.read_columns("a.csv", where="ms > 5"), {"id": [], "ms": []}); self.assertEqual(a.read_columns("j.jsonl", where="x > 5"), {}); self.assertEqual(self.notes(a.read_columns, "*.csv", "*.jsonl", where="ms > 5")[0], {}); self.assertEqual(a.read_columns("*.log", parse="took {n} ms", where="n > 5"), {})
        self.assertEqual(self.notes(a.read_columns, "a.csv", header=False, limit=1, skip=5)[0], {"c1": [], "c2": []}); self.assertEqual({f.kind for f in a.files()}, {"csv", "json", "text"})
        # what is said once is not said again, and what was not said before is
        a = self.make({"t.csv": "id,name,name\n1,x,y\n", "p.csv": 'v\n"1,234.50"\n'}, "twice"); self.assertEqual(len(self.notes(lambda: list(a.query("t.csv", header=True)))[1]), 1); n = self.notes(lambda: list(a.query("t.csv", header=True, select="name")))[1]; self.assertEqual(len(n), 1); self.assertIn("header=False", n[0])
        self.assertIn("written like", self.notes(lambda: list(a.query("p.csv", where="v > 5")))[1][0]); self.fails("where", lambda: list(a.query("t.csv", header=True, where="id < name")))
    def test_numbers_are_those_of_python(self):
        d = random.Random(8); x = [d.choice([d.uniform(-1, 1), d.uniform(-1, 1) * 10**d.randrange(-300, 300), d.randrange(10**d.randrange(1, 40)), round(d.uniform(0, 1000), 2)]) for _ in range(5000)]; a = self.make({"n.jsonl": "".join(json.dumps({"x": v}) + "\n" for v in x)}, "n"); y = a.read_columns("*.jsonl")["x"]; self.assertEqual(y, x); self.assertEqual(list(map(type, y)), list(map(type, x)))
    def test_columns_with_odd_names(self):
        a = self.make({"a.csv": 'id,"size, MB","say ""x""",-y\n1,2,3,-4\n'}, "m"); self.assertEqual(list(a.query("a.csv", select=["id", "size, MB", 'say "x"'])), [{"id": 1, "size, MB": 2, 'say "x"': 3}]); self.assertEqual(list(a.query("a.csv", where="-y < 0", select="-y")), [{"-y": -4}]); self.assertEqual(a.read_columns(columns='"size, MB"', where="id > 5"), {"size, MB": []}); self.assertEqual(a.query("a.csv", header=False).count(), 2)
    def test_schema_and_info(self):
        s = {c["column"]: c["types"] for c in self.a.schema("t.csv")}; self.assertEqual((s["id"], s["ms"], s["host"]), (["integer"], ["number"], ["text"])); self.assertTrue(all("shape" in x for x in self.a.schema("app.log"))); i = self.a.info(); self.assertEqual((i["files"], i["packed"]), (3, os.path.getsize(self.a))); self.assertEqual(sum(k["files"] for k in i["kinds"]), 3)
    def test_pandas(self):
        try: import pandas as pd
        except ImportError: self.skipTest("pandas is not installed")
        for f in ("t.csv", "*.jsonl"): pd.testing.assert_frame_equal(self.a.query(f).pandas(), pd.DataFrame(self.rows))
        self.assertEqual(list(self.a.query("t.csv", where="ms < 0", select="id, ms").pandas().columns), ["id", "ms"]); q = self.a.query("t.csv"); next(q)
        with self.assertRaises(ValueError): q.pandas()
        q.close(); big = 2**60 + 1; a = self.make({"g.jsonl": f'{{"a":{big},"b":{big},"c":1,"d":{2**70}}}\n{{"b":0.5,"d":1}}\n{{"a":3,"c":2}}\n'}, "g"); t = a.query("g.jsonl").pandas(); self.assertEqual((str(t.a.dtype), t.a[0], t.b[0], t.d[0], str(t.c.dtype)), ("Int64", big, big, 2**70, "float64"))
    def test_arrow(self):
        try: import pyarrow
        except ImportError:
            with self.assertRaisesRegex(ImportError, "needs pyarrow"): self.a.query("t.csv").arrow()
            self.skipTest("pyarrow is not installed, so .arrow() itself is NOT TESTED")
        t = self.a.query("t.csv").arrow(); self.assertEqual(t.to_pylist(), self.rows); self.assertEqual([str(x) for x in t.schema.types], ["int64", "double", "string", "string"]); a = self.make({"m.jsonl": '{"a":1,"b":%d}\n{"a":"x","b":[1]}\n' % 2**70}, "m"); self.assertEqual(a.query("*.jsonl").arrow().to_pydict(), {"a": ["1", "x"], "b": [str(2**70), "[1]"]}); self.assertEqual(a.query("*.jsonl", where="a = 7", select="a").arrow().column_names, ["a"])
        big = 2**60 + 1; D = decimal.Decimal; long = ["0.12345678901234567890", "12345678901234567890.5"]; rows = f'{{"i":{big},"h":{2**70},"f":{big},"d":{long[0]},"m":1,"only":"\u00e4","n":{{"x":1}}}}\n{{"i":-1,"h":1,"f":0.5,"d":{long[1]},"m":0.25,"n":{{"x":2}}}}\n'
        a = self.make({"e.jsonl": rows.encode(), "l.csv": b"name,x\ncaf\xe9,1\n", f"odd{ODD}.csv": "name,x\nb,2\n", "none.csv": "p,q\n"}, "e"); t = a.query("e.jsonl").arrow(); d = t.to_pydict()
        self.assertEqual(d["i"], [big, -1]); self.assertEqual(str(t.schema.field("i").type), "int64"); self.assertEqual(d["h"], [str(2**70), "1"]); self.assertEqual(d["f"], [str(big), "0.5"]); self.assertEqual(d["d"], [D(x) for x in long]); self.assertTrue(str(t.schema.field("d").type).startswith("decimal")); self.assertEqual(d["m"], [1, 0.25]); self.assertEqual(d["only"], ["ä", None]); self.assertEqual(d["n"], [{"x": 1}, {"x": 2}])
        self.assertEqual(a.query("l.csv", "odd?.csv", select="_file, name, x").arrow().to_pydict(), {"_file": ["l.csv", f"odd{SAID}.csv"], "name": ["caf\ufffd", "b"], "x": [1, 2]}); e = a.query("e.jsonl", where="i = 5", select=["i", "d"]).arrow(); self.assertEqual((e.num_rows, e.column_names), (0, ["i", "d"]))
        q = a.query("e.jsonl"); next(q); self.assertRaises(ValueError, q.arrow); q.close()
        try: import pandas
        except ImportError: return
        pandas.testing.assert_frame_equal(self.a.query("t.csv").arrow().to_pandas(), self.a.query("t.csv").pandas())


class Changing(Case):
    def test_pack(self):
        put(f"{self.d}/app.log", "one\n"); put(f"{self.d}/-", "dash\n"); put(f"{self.d}/-x", "x\n"); put(f"{self.d}/c/a", "a\n"); was = os.getcwd(); os.chdir(self.d); self.addCleanup(os.chdir, was)
        r = glasspack.pack("app.log"); self.assertEqual((r["archive"], r["files"], r["bytes"], r["skipped_or_changed"]), ("app.log.glass", 1, 4, 0)); r = glasspack.pack(["app.log", "-", "-x", "c"], "all.glass", backend="xz:6", threads=2, memory="500M"); a = glasspack.open("all.glass"); self.assertEqual({f.path: a.read_bytes(f.path) for f in a.files()}, {"app.log": b"one\n", "-": b"dash\n", "-x": b"x\n", "c/a": b"a\n"}); self.assertEqual(a.info()["backend"], "xz:6")
        self.assertIn("force=True", self.fails("exists", glasspack.pack, "c", "all.glass").fix); glasspack.pack("c", "all.glass", force=True); self.assertEqual(len(a), 1); self.fails("exists", glasspack.pack, "c", "app.log", force=True); os.chdir(was); self.assertEqual(len(a), 1); os.chdir(self.d)
        r = glasspack.pack("c", "gone.glass", delete_originals=True); self.assertEqual((r["deleted"], r["kept"], os.path.exists("c")), (1, 0, False)); self.assertEqual(glasspack.unpack("app.log.glass", "out")["files"], 1)
    def test_content(self):
        big = os.urandom(3_000_000) + b"\nend"; p = f"{self.d}/c.glass"; put(f"{self.d}/f", big)
        class Slow(io.RawIOBase):
            def __init__(s): s.b = io.BytesIO(big)
            def readable(s): return True
            def readinto(s, b): return s.b.readinto(memoryview(b)[:random.randrange(1, 9999)])
        for c in (big, bytearray(big), memoryview(big), io.BytesIO(big), Slow(), open(f"{self.d}/f", "rb"), b"", io.BytesIO()):
            self.assertEqual(glasspack.pack(c, p, name="in/x.bin", force=True)["files"], 1); self.assertEqual(glasspack.open(p).read_bytes("in/x.bin"), big if not isinstance(c, (bytes, io.BytesIO)) or c == big or isinstance(c, io.BytesIO) and c.getbuffer().nbytes else b"")
            if hasattr(c, "close"): c.close()
        with open(f"{self.d}/f", "rb") as f: f.read(1000); glasspack.pack(f, p, force=True); self.assertEqual(glasspack.open(p).read_bytes("stdin"), big[1000:])
        self.assertEqual(glasspack.add(p, b"more\n", name="m.txt", at="2026/12", backend="store")["files"], 1); self.assertEqual(glasspack.open(p).read_text("2026/12/m.txt"), "more\n"); glasspack.pack([f"{self.d}/f", b"x"], p, name="y", force=True); self.assertEqual([f.path for f in glasspack.open(p).files()], ["f", "y"])
    def test_levels(self):
        """fast and small are names for a backend; what is added goes on with that of the archive, unless told."""
        os.mkdir(f"{self.d}/l"); text = "".join(f"2026-12-25 host{i % 5} took {i * 7919 % 9000} ms\n" for i in range(20_000)); f = open(f"{self.d}/l/a.log", "w", newline="\n"); f.write(text); f.close(); size = {}
        for name, level in (("fast", {"fast": True}), ("default", {}), ("small", {"small": True}), ("off", {"fast": False, "small": False})):
            p = f"{self.d}/{name}.glass"; size[name] = glasspack.pack(f"{self.d}/l", p, **level)["packed"]; a = glasspack.open(p); self.assertEqual(a.read_text("a.log"), text); self.assertEqual(a.info()["backend"], {"fast": "zstd:3", "small": "small"}.get(name, "zstd:9")); self.assertEqual(a.count("host3 "), {"a.log": 4000})
        self.assertEqual(size["off"], size["default"]); self.assertLess(size["small"], size["default"]); self.assertLess(size["default"], size["fast"])
        p = f"{self.d}/small.glass"; glasspack.add(p, b"more\n", name="b"); glasspack.add(p, b"more and more\n" * 9, name="c", fast=True); self.assertEqual([b["backend"] for b in glasspack.open(p).info()["backends"]], ["small", "zstd:3"])
    def test_content_that_fails(self):
        """Half of the content must never look like all of it."""
        class Bad(io.RawIOBase):
            n = 0
            def __init__(s, e): s.e = e
            def readable(s): return True
            def read(s, k=-1):
                s.n += 1
                if s.n < 20: return b"x" * 100_000
                if s.e is None or isinstance(s.e, str): return s.e
                raise s.e
        p = f"{self.d}/b.glass"
        for bad, error in ((RuntimeError("no"), RuntimeError), (KeyboardInterrupt(), KeyboardInterrupt), (None, BlockingIOError), ("text", TypeError)):
            with self.assertRaises(error): glasspack.pack(Bad(bad), p)
            self.assertEqual(os.listdir(self.d), [])
        glasspack.pack(b"1", p); b = get(p)
        with self.assertRaises(RuntimeError): glasspack.add(p, Bad(RuntimeError("no")), name="z")
        self.assertEqual(get(p), b); self.fails("exists", glasspack.pack, io.BytesIO(bytes(9_000_000)), p)
    def test_add_remove_compact_merge(self):
        a = self.make({f"{i}.log": f"line {i}\n" * 3000 for i in range(6)}); p = a.path; put(f"{self.d}/new/7.log", "seven\n"); r = glasspack.add(a, f"{self.d}/new/7.log", at="n"); self.assertEqual((r["files"], r["replaced"], r["unchanged"]), (1, 0, 0)); self.assertEqual(a.read_text("n/7.log"), "seven\n"); self.assertEqual(glasspack.add(p, f"{self.d}/new/7.log", at="n")["unchanged"], 1)
        put(f"{self.d}/new/7.log", "other\n"); self.assertIn("force=True", str(self.fails("exists", glasspack.add, p, f"{self.d}/new/7.log", at="n"))); self.assertEqual(glasspack.add(p, [f"{self.d}/new/7.log"], at="n", force=True)["replaced"], 1); self.assertEqual(a.read_text("n/7.log"), "other\n")
        self.assertEqual(glasspack.remove(p, ["n", "0*"], dry_run=True), {"archive": p, "names": ["0.log", "n", "n/7.log"]}); self.assertEqual(len(a), 7); self.fails("no-match", glasspack.remove, p, ["0.log", "nope"]); r = glasspack.remove(p, ["n", "0*"]); self.assertEqual((r["files"], len(a), "0.log" in a), (2, 5, False)); r = glasspack.compact(p, f"{self.d}/small.glass"); self.assertTrue(r["changed"] and r["after"] < r["before"]); self.assertIn("another name with output", self.fails("exists", glasspack.compact, p, f"{self.d}/small.glass").fix)
        r = glasspack.compact(a); self.assertEqual((r["archive"], r["after"]), (os.path.abspath(p), os.path.getsize(p))); self.assertEqual(glasspack.compact(a)["changed"], False); self.assertEqual([f.path for f in a.files()], [f"{i}.log" for i in range(1, 6)]); self.assertEqual(a.read_text("3.log"), "line 3\n" * 3000)
        b = self.make({"1.log": "different\n" + "".join(f"{i * 7919 % 10007}\n" for i in range(3000)), "9.log": "nine\n"}, "b"); m = f"{self.d}/m.glass"; self.assertIn("on_conflict", self.fails("conflict", glasspack.merge, [a, b], m).fix); glasspack.merge([a, b], m, on_conflict="keep-last"); self.assertEqual(glasspack.open(m).read_text("1.log")[:10], "different\n"); self.assertIn("is not used", self.notes(glasspack.merge, [a, b], m, on_conflict="keep-first", force=True)[1][0]); self.assertEqual(glasspack.open(m).read_text("1.log"), "line 1\n" * 3000); self.fails("exists", glasspack.merge, [a], m)
        glasspack.merge((x for x in (a, b)), m, prefix=["", "-b"], force=True); self.assertEqual(glasspack.open(m).read_text("-b/9.log"), "nine\n"); self.assertEqual(len(glasspack.open(m)), 7); self.assertEqual(glasspack.unpack(m, f"{self.d}/u", globs=["-b", "2.log"])["files"], 3); self.assertEqual(glasspack.unpack(m, f"{self.d}/u2", globs="9.log")["files"], 1)
    def test_names_and_patterns_when_removing(self):
        star = "+" if WINDOWS else "*"; a = self.make({"x[1].txt": "a", "x1.txt": "b", star: "c", "-f": "d"}); glasspack.remove(a, "x[1].txt"); self.assertEqual({f.path for f in a.files()}, {"x1.txt", star, "-f"}); glasspack.remove(a, [star, "-f"]); self.assertEqual([f.path for f in a.files()], ["x1.txt"])
    def test_changed_while_it_is_read(self):
        """A loop goes on with what was there; the next call sees the new state."""
        n = 60_000; b = "".join(f"line {i} of many\n" for i in range(n)); a = self.make({"a.log": b, "b.log": "line b\n"}); put(f"{self.d}/c.log", "line c\n"); g = a.grep("line"); f = a.open("a.log"); r = a.query("a.log", parse="line {i} of"); got, first, row = [next(g)], f.read(10), next(r)
        glasspack.add(a, f"{self.d}/c.log"); self.assertEqual((len(a), a.count("line")["c.log"]), (3, 1)); glasspack.remove(a, "a.log"); glasspack.compact(a); self.assertEqual([x.path for x in a.files()], ["b.log", "c.log"]); self.assertEqual(len(got + list(g)), n + 1); self.assertEqual(first + f.read(), b.encode()); f.close(); self.assertEqual(row["i"] + sum(x["i"] for x in r), n * (n - 1) // 2)
    def test_compare(self):
        a = self.make({"same": "1", "other": "2", f"gone{ODD}": "3"}); s = f"{self.d}/s"; put(f"{s}/other", "x"); os.remove(f"{s}/gone{ODD}"); put(f"{s}/new", "n"); r = a.compare(s); self.assertEqual((r["equal"], r["same"], r["changed"], r["new"], r["missing"], r["unread"]), (False, 1, ["other"], ["new"], [f"gone{ODD}"], []))
    def test_methods_that_change(self):
        """a.verify, a.add and a.unpack are the functions of the same names."""
        a = self.make({"a.log": "one\n", "b.csv": "x\n1\n"}); put(f"{self.d}/new", "n\n"); self.assertEqual({k: v for k, v in a.verify().items() if k != "archive"}, {k: v for k, v in glasspack.verify(a.path).items() if k != "archive"}); self.assertTrue(a.verify()["ok"])
        r = a.add(f"{self.d}/new", at="in"); self.assertEqual((r["files"], a.read_text("in/new"), len(a)), (1, "n\n", 3)); self.assertEqual(a.add(b"two\n", name="c", small=True)["files"], 1); self.assertEqual(a.add([f"{self.d}/new"], at="in")["unchanged"], 1); self.fails("exists", a.add, b"three", name="c"); self.assertEqual(a.add(b"three", name="c", force=True)["replaced"], 1); self.assertEqual(a.read_text("c"), "three")
        self.assertEqual(a.unpack(f"{self.d}/u")["files"], 4); self.assertEqual(tree(f"{self.d}/u"), {f.path: a.read_bytes(f.path) for f in a.files()}); self.assertEqual(a.unpack(f"{self.d}/v", globs=["*.csv", "c"])["files"], 2); self.fails("exists", a.unpack, f"{self.d}/v", globs="c"); self.assertEqual(a.add(f"{self.d}/new", delete_originals=True)["deleted"], 1); self.assertFalse(os.path.exists(f"{self.d}/new"))
        for f in ("verify", "add", "unpack"):
            of = lambda f: {k: (p.kind, p.default) for k, p in inspect.signature(f).parameters.items() if k not in ("self", "archive", "threads", "memory")}; self.assertEqual(of(getattr(glasspack.Archive, f)), of(getattr(glasspack, f)))
        self.assertEqual(glasspack.open(a.path, threads=1, memory="300M").verify()["files"], 5); b = bytearray(get(a)); b[(int.from_bytes(b[-32:-24], "little") + int.from_bytes(b[-56:-48], "little")) // 2] ^= 1; put(f"{self.d}/bad.glass", b); self.assertTrue(self.fails("damaged", glasspack.open(f"{self.d}/bad.glass").verify).files)
        a.close()
        for f in (a.verify, lambda: a.add(b"x"), lambda: a.unpack(f"{self.d}/w")): self.assertRaises(ValueError, f)
    def test_verify_many(self):
        """A folder or a list of archives; `pack` with `verify`."""
        d = f"{self.d}/all"; os.makedirs(f"{d}/in"); put(f"{self.d}/one.log", "x\n" * 50); os.makedirs(f"{self.d}/none")
        for n in ("a", "in/b", "c"): r = glasspack.pack(f"{self.d}/one.log", f"{d}/{n}.glass", verify=True); self.assertEqual(r["verified"], 1)
        self.assertNotIn("verified", glasspack.pack(f"{self.d}/one.log", f"{self.d}/plain.glass")); want = {"ok": True, "archives": 3, "files": 3, "bytes": 300}
        self.assertEqual(glasspack.verify(d), want); self.assertEqual(glasspack.verify([f"{d}/a.glass", f"{d}/in/b.glass", pathlib.Path(d) / "c.glass"]), want); self.assertEqual(glasspack.verify([d])["archives"], 3); self.assertEqual(glasspack.verify([f"{d}/a.glass"]), {"ok": True, "archives": 1, "files": 1, "bytes": 100})
        self.assertNotIn("archives", glasspack.verify(f"{d}/a.glass")); self.assertRaises(ValueError, glasspack.verify, []); self.assertRaises(ValueError, glasspack.verify, [f"{d}/a.glass", d]); self.assertRaises(TypeError, glasspack.verify, 5); self.fails("not-glass", glasspack.verify, f"{self.d}/none")
        b = bytearray(get(f"{d}/in/b.glass")); b[12] ^= 0x40; put(f"{d}/in/b.glass", b); e = self.fails("damaged", glasspack.verify, d); self.assertEqual([os.path.basename(x) for x in e.files], ["b.glass"]); self.assertIn("1 of 3", e.message)
    @unittest.skipIf(WINDOWS, "a pipe")
    def test_verify_with_delete_originals(self):
        """57. "with `verify` also verified", says the text of `pack`; not if `delete_originals` stands beside it, and then nothing says whether anything was compared."""
        put(f"{self.d}/s/a.log", "x\n"); r = glasspack.pack(f"{self.d}/s", verify=True, delete_originals=True); self.assertEqual(r.get("verified"), 1, r)
        put(f"{self.d}/t/a.log", "x\n"); os.mkfifo(f"{self.d}/t/pipe"); r, n = self.notes(glasspack.pack, f"{self.d}/t", verify=True, delete_originals=True); self.assertEqual((r["files"], r.get("verified")), (1, 1), (r, n))
    def test_verify_very_many(self):
        """58. A list as long as that of the user who asked for this (37,766 archives) does not fit in a command line; then the error says that glasspack does not run, and to install it again."""
        put(f"{self.d}/one.log", "x\n"); a = f"{self.d}/{'n' * 60}.glass"; glasspack.pack(f"{self.d}/one.log", a); self.assertEqual(glasspack.verify([a] * 40_000), {"ok": True, "archives": 40_000, "files": 40_000, "bytes": 80_000})
    def test_lists_in_parts(self):
        """58. What several runs say of a long list is what one run says of it: good ones, bad ones, some that nobody could look at, and folders; and all notes come."""
        d = f"{self.d}/p"; put(f"{self.d}/one.log", "x\n"); names = [f"{d}/{i:02}.glass" for i in range(20)]; room = glasspack._room; runs = []; was = glasspack._popen; self.addCleanup(setattr, glasspack, "_room", room); self.addCleanup(setattr, glasspack, "_popen", was); glasspack._popen = lambda args, **k: runs.append(len(args)) or was(args, **k); os.makedirs(d)
        for n in names: glasspack.pack(f"{self.d}/one.log", n)
        def both(v, **k):
            got = []
            for f in (room, lambda args: (len(names[0]) * 7, 3)):
                glasspack._room = f; runs.clear()
                try: r, n = self.notes(glasspack.verify, v, **k); got.append((r, n))
                except glasspack.Error as e: got.append((e.code, e.message, e.fix, e.files))
                self.assertEqual(len(runs) > 1, f is not room, (len(v), runs))
            self.assertEqual(got[0], got[1]); return got[0]
        self.assertEqual(both(names)[0]["archives"], 20); self.assertEqual(both([*names, names[0]])[0]["archives"], 21); self.assertIn("20 of 20 archives are not ok", both(names, memory="10M")[1]); os.remove(names[2]); self.assertIn("1 of 20 archives is not ok", both(names)[1]); os.remove(names[17]); both(names); both([*names[:2], *names[3:]])
        b = bytearray(get(names[9])); b[12] ^= 0x40; put(names[9], b); self.assertEqual(both(names)[0], "damaged"); put(names[14], "none"); put(names[15], get(names[0]) + b"rest"); r = both(names); self.assertEqual(r[3], [names[i] for i in (2, 9, 14, 15, 17)]); self.assertIn("... and 2 more; 2 of them could not be looked at", r[1])
        for i in range(12): os.makedirs(f"{self.d}/f/{i:02}{'n' * 60}/in"); shutil.copy(names[0], f"{self.d}/f/{i:02}{'n' * 60}/in/a.glass")
        self.assertEqual(both(sorted(glob.glob(f"{self.d}/f/*")))[0]["archives"], 12)
    @unittest.skipIf(WINDOWS or sys.platform == "darwin", "names that are not text exist only on Linux")
    def test_lists_in_parts_with_a_name_that_is_no_text(self):
        """65. The answer of several runs has the raw name in its message, and `print(e)`, or the traceback, ends with a UnicodeEncodeError; that of one run has U+FFFD there. `.files` has the name that can be used."""
        put(f"{self.d}/one.log", "x\n"); names = [f"{self.d}/{i}.glass" for i in range(12)]; [glasspack.pack(f"{self.d}/one.log", n) for n in names]; bad = os.fsdecode(os.fsencode(self.d) + b"/b\xff.glass"); put(bad, "none"); room = glasspack._room; self.addCleanup(setattr, glasspack, "_room", room); got = []
        for f in (room, lambda args: (len(names[0]) * 7, 3)): glasspack._room = f; e = self.fails("not-glass", glasspack.verify, [*names, bad]); got.append((e.message, e.files))
        got[0][0].encode(); self.assertEqual(got[1], got[0]); got[1][0].encode()
    @unittest.skipUnless(WINDOWS, "the command line of Windows")
    def test_many_folders_with_a_space_and_a_backslash(self):
        """66. As `glob.glob("*/")` gives them: `my folder\\`. In quotes the backslash at the end is written twice, and nobody counts that: thousands of them do not fit, and `verify`, which "takes a list of any length", says that so many names do not fit."""
        put(f"{self.d}/one.log", "x\n"); os.makedirs(f"{self.d}/a b"); glasspack.pack(f"{self.d}/one.log", f"{self.d}/a b/x.glass"); was = os.getcwd(); os.chdir(self.d); self.addCleanup(os.chdir, was); self.assertEqual(glasspack.verify(["a b\\"] * 12_000)["archives"], 12_000)
    @unittest.skipUnless(WINDOWS, "the command line of Windows")
    def test_as_long_as_windows_counts(self):
        """66. Whatever is in a word: it never takes more in the command line than is counted for it."""
        r = random.Random(66)
        for _ in range(20_000): w = "".join(r.choice('\\\\\\" \ta\u00e9\u65e5\U0001f600') for _ in range(r.randrange(12))); self.assertLessEqual(len(subprocess.list2cmdline([w]).encode("utf-16-le")) // 2, glasspack._in_command(w.encode()) + 2, repr(w))
    def test_a_test_that_hangs_is_ended(self):
        """70. With the line in which it waited."""
        code = f"import sys, time; sys.argv[1:] = ['Hangs']; exec(open({os.path.abspath(__file__)!r}, encoding='utf-8').read().rsplit('if __name__', 1)[0], globals())\nclass Hangs(Limited):\n    LIMIT = 1\n    def test_it(self): waits_here()\ndef waits_here(): time.sleep(60)\nunittest.main()"
        start = time.time(); p = subprocess.run([sys.executable, "-c", code.replace("exec(open(", "__file__ = " + repr(os.path.abspath(__file__)) + "; exec(open(", 1)], capture_output=True, text=True, env={**os.environ, "GLASS_TMP": self.d}); self.assertNotEqual(p.returncode, 0); self.assertIn("waits_here", p.stderr); self.assertLess(time.time() - start, 30)
    def test_review_a_test_that_hangs_leaves_no_program(self):
        """73. A test that hangs mostly waits for a program that it started. That one goes on, and holds the output of the tests: whoever reads it, as GitHub does, waits for good all the same."""
        waits = "import time; time.sleep(20)"; code = f"import sys, time; sys.argv[1:] = ['Hangs']; __file__ = {os.path.abspath(__file__)!r}; exec(open(__file__, encoding='utf-8').read().rsplit('if __name__', 1)[0], globals())\nclass Hangs(Limited):\n    LIMIT = 1\n    def test_it(self): subprocess.run([sys.executable, '-c', {waits!r}])\nunittest.main()"
        start = time.time(); p = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, env={**os.environ, "GLASS_TMP": self.d}); self.assertIn("test_it", p.stderr); self.assertLess(time.time() - start, 12, "the limit was 1 s")
    def test_the_tests_leave_nothing(self):
        """The line that deletes the folder of these tests had got behind a comment: each run left 730 MB."""
        code = f"import sys; sys.argv[1:] = ['One']; __file__ = {os.path.abspath(__file__)!r}; exec(open(__file__, encoding='utf-8').read().rsplit('if __name__', 1)[0], globals())\nclass One(Case):\n    def test_it(self): self.make({{'a.log': 'x'}}); print(TMP)\nunittest.main()"
        d = f"{self.d}/tmp"; os.mkdir(d); p = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, env={**os.environ, "GLASS_TMP": d}); self.assertEqual(p.returncode, 0, p.stderr); self.assertIn("glass-python-", p.stdout); self.assertEqual(os.listdir(d), [])
    def test_exchange_says_what_it_did_not_test(self):
        """scripts/exchange.py without the right to make links: the last line says so, and on GitHub, where nobody reads it, that is an error."""
        script = os.path.join(HERE, "..", "scripts", "exchange.py"); env = {k: v for k, v in os.environ.items() if k not in ("GLASS_NO_LINKS", "GITHUB_ACTIONS")}; os.makedirs(f"{self.d}/none")
        def go(**more): p = subprocess.run([sys.executable, script, "check", EXE, f"{self.d}/none"], env={**env, **more}, capture_output=True, text=True); return p.returncode, p.stdout.splitlines()[-1:], p.stderr
        self.assertEqual(go(GLASS_NO_LINKS="1"), (1, ["0 differences; links were NOT tested: this user may not make them here"], "")); c, o, e = go(GLASS_NO_LINKS="1", GITHUB_ACTIONS="true"); self.assertEqual((c, o), (1, [])); self.assertIn("links would go untested", e)
        if not WINDOWS: self.assertEqual(go(GITHUB_ACTIONS="true"), (1, ["0 differences"], ""))
        for _ in range(100):  # Windows lists a program that has ended for a moment longer, and `tearDown` looks
            if children() == self.before[0]: break
            time.sleep(0.05)
    def test_too_many_names(self):
        """58. Other lists cannot be taken apart: then this is said, and not that glasspack does not run."""
        e = self.fails("usage", glasspack.pack, [f"{'n' * 200}{i}" for i in range(40_000)], f"{self.d}/o.glass"); self.assertIn("so many names do not fit in one command", e.message); self.assertIn("folder", e.fix)
    def test_boolean(self): self.assertEqual([c["types"] for c in self.make({"a.jsonl": '{"a":true}\n{"a":false}\n'}).schema("a.jsonl")], [["boolean"]])
    def test_compact_repairs(self):
        """A damaged list of files: reading works, changing does not, `compact` repairs it in place, and not if a block is damaged too."""
        a = self.make({"a.log": "one\n" * 500, "b.csv": "x\n1\n"}); good = get(a); p = f"{self.d}/bad.glass"; b = bytearray(good); b[-60] ^= 1; put(p, b); bad, n = self.notes(glasspack.open, p); self.assertIn("second copy", n[0])
        self.assertEqual(self.notes(bad.read_text, "a.log")[0], "one\n" * 500); self.assertIn(f"glass compact {p}", self.fails("damaged", glasspack.verify, p).fix.replace('"', "")); self.fails("damaged", glasspack.add, p, b"x", name="n"); self.assertEqual(get(p), bytes(b))
        r, n = self.notes(glasspack.compact, bad); self.assertTrue(r["changed"]); self.assertEqual(n, ["the list of files was damaged and is good again; every file was checked and is good"]); self.assertTrue(glasspack.verify(p)["ok"]); self.assertEqual(bad.read_text("a.log"), "one\n" * 500); self.assertEqual(glasspack.compact(p)["changed"], False)
        b[(int.from_bytes(good[-32:-24], "little") + int.from_bytes(good[-56:-48], "little")) // 2] ^= 1; put(p, b); self.fails("damaged", glasspack.compact, p); self.assertEqual(get(p), bytes(b))
    def test_exclude(self):
        for n in ("a.log", "b.tmp", "in/c.tmp", "in/d", "in/a.log"): put(f"{self.d}/s/{n}", n)
        p = f"{self.d}/s.glass"; r = glasspack.pack(f"{self.d}/s", exclude="*.tmp"); a = glasspack.open(p); self.assertEqual((r["excluded"], r["excluded_folders"], [f.path for f in a.files()]), (2, 0, ["a.log", "in/a.log", "in/d"])); r, n = self.notes(glasspack.pack, f"{self.d}/s", force=True, exclude=["a.log", b"*.no", "in/d"]); self.assertEqual((r["excluded"], len(n)), (2, 2)); self.assertIn('exclude "**/a.log"' if WINDOWS else "exclude '**/a.log'", n[0]); self.assertNotIn("--exclude", "".join(n))
        self.assertEqual(a.add(f"{self.d}/s/.", exclude=(x for x in ["*.tmp", "in"]))["files"], 1); self.assertNotIn("excluded", a.add(f"{self.d}/s/.", exclude=[])); self.fails("no-match", glasspack.pack, f"{self.d}/s", f"{self.d}/t.glass", delete_originals=True, exclude="*.no"); r = self.notes(glasspack.pack, f"{self.d}/s", f"{self.d}/t.glass", delete_originals=True, exclude="*.tmp")[0]; self.assertEqual((r["deleted"], r["kept"], sorted(tree(f"{self.d}/s"))), (3, 0, ["b.tmp", "in/c.tmp"]))
        self.assertRaises(TypeError, glasspack.pack, "s", exclude=5); self.assertRaises(TypeError, glasspack.pack, "s", exclude=[5]); self.fails("name", glasspack.pack, f"{self.d}/s", force=True, exclude="")
    def test_damage(self):
        a = self.make({"a.bin": os.urandom(3_000_000), "b.txt": "fine\n"}); b = bytearray(get(a)); b[1_000_000] ^= 1; put(a.path, b); e = self.fails("damaged", glasspack.verify, a); self.assertEqual(e.files, ["a.bin"]); self.assertEqual(pickle.loads(pickle.dumps(e)).files, ["a.bin"]); self.assertEqual(str(pickle.loads(pickle.dumps(e))), str(e)); self.fails("damaged", a.read_bytes, "a.bin"); self.assertEqual(a.read_text("b.txt"), "fine\n")
        with self.assertRaises(glasspack.Error), a.open("a.bin") as f:
            while f.read(1 << 16): pass
        put(a.path, b[:-7]); self.fails("not-glass", glasspack.open, a.path)
    def test_notes(self):
        if not WINDOWS:  # which has no such permissions, and no pipes in a folder
            put(f"{self.d}/s/a", "x\n"); put(f"{self.d}/s/no", "x\n"); os.chmod(f"{self.d}/s/no", 0); os.mkfifo(f"{self.d}/s/pipe"); 
            if os.getuid() == 0: self.skipTest("root may read everything")
            r, n = self.notes(glasspack.pack, f"{self.d}/s"); self.assertEqual((len(glasspack.open(r["archive"])), r["skipped_or_changed"]), (1, 2)); self.assertEqual((len(n), [w for w in ("no", "pipe") if not any(w in x for x in n)]), (2, []))
            with warnings.catch_warnings(record=True) as w: warnings.simplefilter("always"); glasspack.pack(f"{self.d}/s", force=True)
            self.assertEqual({x.filename for x in w}, {__file__})  # they point at the line of the caller
        a = self.make({"b": bytes(range(256)) * 9, "c": "é\n"}, "t"); _, n = self.notes(lambda: list(a.grep("nothing"))); self.assertEqual(n, ["1 file is not text and was left out"])
        with self.assertRaises(glasspack.Note): list(a.grep("x"))  # and as errors they leave nothing behind
        g, n = self.notes(lambda: list(a.grep(r"\(x\|y\)", "c"))); self.assertIn("without a backslash", n[0])


class Errors(Case):
    def test_before_anything_runs(self):
        a = self.make({"a.csv": "x,y\n1,2\n", "b": "b"}); ran = []; was = glasspack.subprocess.Popen; glasspack.subprocess.Popen = lambda *x, **k: ran.append(x); self.addCleanup(setattr, glasspack.subprocess, "Popen", was); text = io.StringIO("x"); f = open(f"{self.d}/s/b")
        for error, call in ((TypeError, lambda: a.grep(5)), (TypeError, lambda: a.grep("x", ["*.log"])), (TypeError, lambda: a.grep("x", limit="5")), (ValueError, lambda: a.grep("x", limit=0)), (ValueError, lambda: a.grep("x", skip=-1)), (TypeError, lambda: a.grep("x", limit=True)), (TypeError, lambda: a.grep("x", limit=1.5)), (ValueError, lambda: a.grep("x", width=5)), (TypeError, lambda: a.grep("x", fixed_strings=True)), (TypeError, lambda: a.count(None)),
                (TypeError, lambda: a.read_bytes(["a.csv"])), (ValueError, lambda: a.read_bytes("")), (ValueError, lambda: a.open("b", "w")), (ValueError, lambda: a.open("b", encoding="utf-8")), (TypeError, lambda: a.head("b", "5")), (ValueError, lambda: a.tail("b", -5)), (ValueError, lambda: a.slice("b", 0)), (ValueError, lambda: a.slice("b", 5, 2)), (TypeError, lambda: a.head(5, 5)), (TypeError, lambda: a.slice(1, 2, 3)),
                (TypeError, lambda: a.query("*.csv", where=5)), (TypeError, lambda: a.query(select=[1])), (ValueError, lambda: a.query(select=[])), (ValueError, lambda: a.query(select="x", count_by="y")), (TypeError, lambda: a.query(header="yes")), (ValueError, lambda: a.query(parse="{x}", header=True)), (TypeError, lambda: a.read_columns(columns=5)), (ValueError, lambda: a.read_columns(columns=[])), (TypeError, lambda: a.compare(None)),
                (TypeError, lambda: glasspack.open(None)), (TypeError, lambda: glasspack.open(b"x")), (ValueError, lambda: glasspack.open("")), (ValueError, lambda: glasspack.open("x", threads=0)), (ValueError, lambda: glasspack.open("x", memory="lots")), (ValueError, lambda: glasspack.open("x", memory=0)), (ValueError, lambda: glasspack.pack([])), (ValueError, lambda: glasspack.pack(["a", "b"])), (ValueError, lambda: glasspack.pack(b"x")), (TypeError, lambda: glasspack.pack(5)), (TypeError, lambda: glasspack.pack([5], "o")), (TypeError, lambda: glasspack.pack(text, "o")), (TypeError, lambda: glasspack.pack(f, "o")), (ValueError, lambda: glasspack.pack("a", name="x")), (ValueError, lambda: glasspack.pack([b"1", b"2"], "o")), (ValueError, lambda: glasspack.pack(b"1", "o", delete_originals=True)), (TypeError, lambda: glasspack.pack("a", backend=5)), (ValueError, lambda: glasspack.pack("a", fast=True, small=True)), (ValueError, lambda: glasspack.pack("a", small=True, backend="xz:6")), (ValueError, lambda: glasspack.add("a.glass", "a", fast=True, backend="zstd:9")),
                (ValueError, lambda: glasspack.add("a.glass", [])), (ValueError, lambda: glasspack.remove("a.glass", [])), (ValueError, lambda: glasspack.unpack("a.glass", globs=[])), (ValueError, lambda: glasspack.merge([], "o")), (ValueError, lambda: glasspack.merge(["a"], "o", on_conflict="keep")), (ValueError, lambda: glasspack.merge(["a", "b"], "o", prefix="x")), (TypeError, lambda: glasspack.merge(["a"], None))):
            with self.assertRaises(error, msg=inspect.getsource(call)) as e: call()
            self.assertNotIsInstance(e.exception, glasspack.Error)
        self.assertEqual(ran, []); f.close()
    def test_of_the_program(self):
        a = self.make({"app.log": "x\n", "b.csv": "x,y\n1,2\n"}); p = f"{self.d}/plain"; put(p, "text")
        for code, f in (("io", lambda: glasspack.open("/nowhere.glass")), ("not-glass", lambda: glasspack.open(p)), ("no-file", lambda: a.read_bytes("nope")), ("no-match", lambda: list(a.grep("x", "*.nope"))), ("where", lambda: list(a.query("*.csv", where="x >"))), ("no-column", lambda: list(a.query("*.csv", where="z > 1"))), ("io", lambda: glasspack.pack(f"{self.d}/none"))): e = self.fails(code, f); self.assertTrue(e.message)
        self.assertIn("app.log", self.fails("no-file", a.read_bytes, "app.lo").fix); self.assertRaises(glasspack.Error, lambda: list(a.grep("(")))
        with self.assertRaises(ValueError): a.read_bytes("a\0b")
    def test_closed(self):
        a = self.make({"a.log": "line\n" * 300_000, "b": "x"})
        with a: g = a.grep("line"); f = a.open("a.log"); q = a.query("a.log", parse="{x}"); h = a.head("b"); next(g); next(q); f.read(5); self.assertEqual(len(children()) - len(self.before[0]), 3)
        self.assertEqual(children(), self.before[0]); self.assertTrue(a.closed)
        for c in (lambda: list(g), lambda: list(q), lambda: f.read(), lambda: list(h), lambda: len(a), lambda: a.read_bytes("b"), lambda: a.grep("x"), lambda: a.__enter__(), lambda: q.count()):
            with self.assertRaises(ValueError): c()
        f.close(); a.close(); self.assertIn("closed", repr(a))
    def test_a_program_that_dies(self):
        a = self.make({"a.log": "line\n" * 300_000}); g = a.grep("line"); next(g); next(iter(glasspack._live)).p.kill(); self.fails("killed", lambda: list(g))
        with self.assertRaises(glasspack.Error), a.open("a.log") as f: f.read(9); next(iter(glasspack._live)).p.kill(); f.read()


class Leaving(Case):
    """No process, no open file and no temporary file stays: `tearDown` looks."""
    def setUp(self): super().setUp(); self.a = self.make({"a.log": "".join(f"line {i}\n" for i in range(300_000)), "s.txt": "small\n", "t.csv": "x,y\n" + "1,2\n" * 200_000}); self.tmp = os.listdir(tempfile.gettempdir())
    def gone(self): self.assertEqual(children(), self.before[0])
    def test_loops_left_early(self):
        for make in (lambda: self.a.grep("line"), lambda: self.a.query("t.csv"), lambda: self.a.slice("a.log")):
            for _ in make(): break
            self.gone()
            with self.assertRaises(ZeroDivisionError):
                for _ in make(): 1 / 0
            self.gone()
            with make() as r: next(r); self.assertEqual(len(children()) - len(self.before[0]), 1)
            self.gone(); self.assertEqual(list(r), []); r = make(); next(r); r.close(); self.gone(); make(); r = make(); next(r); del r; self.gone()
        f = self.a.open("a.log"); f.read(3); del f; self.gone()
        with self.a.open("a.log", "r") as f: f.readline()
        self.gone()
    @unittest.skipIf(WINDOWS, "Ctrl-C goes to a whole console there, and to this test too; the next test sends it from within")
    def test_ctrl_c(self):
        code = textwrap.dedent("""
            import sys, os; sys.path.insert(0, HERE); sys.dont_write_bytecode = True; import glasspack; a = glasspack.open(ARCHIVE); kept = a.grep("line"); next(kept)
            try:
                print("go", flush=True)
                while True: WORK
            except KeyboardInterrupt:
                kept.close(); print(len(glasspack._live), KIDS, flush=True)""").replace("HERE", repr(HERE)).replace("ARCHIVE", repr(self.a.path)).replace("KIDS", 'open(f"/proc/self/task/{os.getpid()}/children").read().split()' if LINUX else '__import__("subprocess").run(["pgrep", "-P", str(os.getpid())], capture_output=True, text=True).stdout.split()')
        for work in ("list(a.grep('line'))", "a.read_bytes('a.log')", "a.query('t.csv').pandas()" if "pandas" in sys.modules else "a.read_columns('t.csv')", "a.read_bytes('s.txt')", "glasspack.verify(a)", "sum(map(len, a.slice('a.log')))", "len(a)"):  # no generator of the test's own: the next test
            p = subprocess.Popen([sys.executable, "-c", code.replace("WORK", work)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); self.assertEqual(p.stdout.readline(), "go\n"); time.sleep(random.uniform(0.02, 0.15)); p.send_signal(signal.SIGINT); out, err = p.communicate(timeout=20); self.assertEqual((out, err), ("0 []\n", ""), work)
    def test_ctrl_c_while_a_large_module_is_loaded(self):
        """`test_ctrl_c` meets that moment about once in 60 runs, so the repair could go and nothing failed: here a module that drops the exception, as pandas and pyarrow do somewhere, gets it for certain."""
        for name, f in (("pandas", "pandas"), ("pyarrow", "arrow")):
            put(f"{self.d}/{name}.py", "import signal\ntry: signal.raise_signal(signal.SIGINT)\nexcept KeyboardInterrupt: pass\n")
            code = f"import sys; sys.path[:0] = [{self.d!r}, {HERE!r}]; sys.dont_write_bytecode = True; import glasspack; r = glasspack.open({self.a.path!r}).query('t.csv')\ntry: r.{f}(); print('lost')\nexcept KeyboardInterrupt: print('came')\nexcept AttributeError: print('lost')"
            p = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, timeout=20); self.assertEqual((p.stdout, p.stderr), ("came\n", ""), name)
    def test_ctrl_c_in_a_generator_of_the_caller(self):
        """Python keeps that one, and what it loops over, until the exception was dealt with; then nothing may be left."""
        def work(x): raise KeyboardInterrupt
        try: sum(work(x) for x in self.a.slice("a.log")); self.fail()
        except KeyboardInterrupt: pass
        self.gone(); self.assertFalse(glasspack._live)
    def test_ctrl_c_while_a_loop_is_cleared_up(self):
        """It is not lost there: Python drops what is raised in a finalizer."""
        was = subprocess.Popen.wait
        def wait(p, *a, **k): signal.raise_signal(signal.SIGINT); return was(p, *a, **k)
        g = self.a.grep("line"); next(g); subprocess.Popen.wait = wait
        try:
            with self.assertRaises(KeyboardInterrupt): del g; time.sleep(5)
        finally: subprocess.Popen.wait = was
        self.gone()
    def test_the_end_of_python(self):
        code = f"import sys; sys.path.insert(0, {HERE!r}); sys.dont_write_bytecode = True; import glasspack; a = glasspack.open({self.a.path!r}); g = a.grep('line'); next(g); f = a.open('a.log'); print(*[r.p.pid for r in glasspack._live])"; p = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True); self.assertEqual(p.stderr, ""); self.assertEqual(len(p.stdout.split()), 2)
        there = {a for a, _ in processes()}
        for x in p.stdout.split(): self.assertNotIn(int(x), there)
    @unittest.skipIf(WINDOWS, "no fork")
    def test_fork(self):
        """A process that was forked while a loop is running must not end it for the other one."""
        g = self.a.grep("line"); next(g); sys.stdout.flush(); pid = os.fork()
        if not pid: del g; [r.stop() for r in list(glasspack._live)]; os._exit(0)
        os.waitpid(pid, 0); self.assertEqual(sum(1 for _ in g), 299_999)
    def test_two_threads(self):
        bad = []; want = [m.line for m in self.a.grep("9999")]
        def work(k):
            try:
                for i in range(40):
                    if self.a.read_bytes("s.txt") != b"small\n" or [m.line for m in self.a.grep("9999")] != want or next(self.a.slice("a.log", 1000 + i)).text != f"line {999 + i}" or (k and "s.txt" not in self.a): bad.append(i)
            except BaseException as e: bad.append(e)
        t = [threading.Thread(target=work, args=(k,)) for k in range(4)]; [x.start() for x in t]; [x.join() for x in t]; self.assertEqual(bad, [])
    def test_thousands_of_calls(self):
        a = self.make({"s.txt": "small\n", "x[1]": "y"}, "little")
        for i in range(2000): self.assertEqual(a.read_bytes("s.txt"), b"small\n")
        for i in range(300): self.assertEqual(next(a.grep("small")).line, 1); self.assertEqual(a.read_bytes("x[1]"), b"y")
        self.gone(); self.assertEqual([x for x in os.listdir(tempfile.gettempdir()) if x not in self.tmp and x.startswith("tmp")], [])
    @unittest.skipUnless(WINDOWS, "test_memory asks the same elsewhere")
    def test_memory_on_windows(self):
        """A million results, and never many of them at once: the most memory that the process ever had, as Windows counts it."""
        code = f"""if 1:
            import ctypes, sys; from ctypes import wintypes as w; sys.path.insert(0, {HERE!r}); sys.dont_write_bytecode = True; import glasspack; a = glasspack.open({self.a.path!r})
            class Memory(ctypes.Structure): _fields_ = [("size", w.DWORD), ("faults", w.DWORD), *[(f"n{{i}}", ctypes.c_size_t) for i in range(8)]]
            k = ctypes.WinDLL("kernel32", use_last_error=True); k.GetCurrentProcess.restype = w.HANDLE; k.K32GetProcessMemoryInfo.argtypes = [w.HANDLE, ctypes.c_void_p, w.DWORD]
            def m():
                x = Memory(size=ctypes.sizeof(Memory)); assert k.K32GetProcessMemoryInfo(k.GetCurrentProcess(), ctypes.byref(x), x.size); return x.n0
            next(a.grep('line')); b = m(); n = sum(1 for _ in a.grep('.')) + sum(1 for _ in a.query('t.csv')) + sum(1 for _ in a.slice('a.log')); print(n, (m() - b) >> 20)"""
        r = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True); self.assertEqual(r.returncode, 0, r.stderr); n, mb = map(int, r.stdout.split()); self.assertEqual(n, 1_000_002); self.assertLess(mb, 12)
    @unittest.skipIf(WINDOWS, "Python does not tell its memory there")
    def test_memory(self):
        """A million results, and never many of them at once."""
        code = f"import sys, resource; sys.path.insert(0, {HERE!r}); sys.dont_write_bytecode = True; import glasspack; a = glasspack.open({self.a.path!r}); m = lambda: resource.getrusage(resource.RUSAGE_SELF).ru_maxrss; next(a.grep('line')); b = m(); n = sum(1 for _ in a.grep('.')) + sum(1 for _ in a.query('t.csv')) + sum(1 for _ in a.slice('a.log')); print(n, (m() - b) // {1 << 20 if MACOS else 1024})"
        n, mb = map(int, subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, check=True).stdout.split()); self.assertEqual(n, 1_000_002); self.assertLess(mb, 12)


class Names(Case):
    PUBLIC = {"Archive", "Count", "Error", "File", "Line", "Match", "Note", "Results", "Rows", "add", "compact", "merge", "open", "pack", "remove", "unpack", "verify"}
    METHODS = {"files", "list", "info", "schema", "read_bytes", "read_text", "open", "head", "tail", "slice", "wc", "grep", "count", "query", "read_columns", "compare", "verify", "add", "unpack", "close", "closed"}
    def test_nothing_else_is_loaded(self):
        code = f"import sys; sys.path.insert(0, {HERE!r}); sys.dont_write_bytecode = True; import glasspack; print([m for m in ('pandas', 'numpy', 'pyarrow') if m in sys.modules])"; self.assertEqual(subprocess.run([sys.executable, "-c", code], capture_output=True, text=True).stdout, "[]\n")
    def test_documented(self):  # since 3.13 Python itself takes the indentation out of a docstring
        self.assertEqual(set(glasspack.__all__), self.PUBLIC); self.assertEqual({n for n in vars(glasspack.Archive) if n[0] != "_"}, self.METHODS); self.assertIs(glasspack.Archive.list, glasspack.Archive.files)
        for o in [getattr(glasspack, n) for n in self.PUBLIC] + [getattr(glasspack.Archive, n) for n in self.METHODS - {"close", "closed"}] + [glasspack.Rows.pandas, glasspack.Rows.arrow, glasspack.Rows.count]:
            self.assertRegex(o.__doc__ or "", r"\n\n +\S" if sys.version_info < (3, 13) else r"\n\n *\S", f"{o}: no example"); f = o if inspect.isfunction(o) else None
            if f: h = typing.get_type_hints(f, vars(glasspack)); self.assertEqual(set(inspect.signature(f).parameters) - {"self"} | {"return"}, set(h), f)
    def test_python_3_10(self):
        for f in ("glasspack.py", "backend.py"):
            s = get(f"{HERE}/{f}").decode(); ast.parse(s, feature_version=(3, 10))
            for x in ast.walk(ast.parse(s)):  # before 3.12 the quote of an f-string could not stand inside it
                if isinstance(x, ast.JoinedStr):
                    t = ast.get_source_segment(s, x) or ""; q = re.match(r"[a-zA-Z]*(\"\"\"|'''|\"|')", t)
                    if q and len(q[1]) == 1:
                        for v in x.values:
                            if isinstance(v, ast.FormattedValue): self.assertNotIn(q[1], ast.get_source_segment(s, v.value) or "", f"{f}: {t}")
            imported = {(n.names[0].name if isinstance(n, ast.Import) else n.module).split(".")[0] for n in ast.walk(ast.parse(s)) if isinstance(n, (ast.Import, ast.ImportFrom))}; self.assertLessEqual(imported - {"pandas", "pyarrow"}, sys.stdlib_module_names)
    def test_words_of_the_advice(self):
        for a, b in (("choose another name with -o", "choose another name with output"), ("to replace it: --force   or choose", "to replace it: force=True   or choose"), ("give a larger --memory, or --on-conflict keep-first", "give a larger memory, or on_conflict keep-first"), ("--header yes", "header=True"), ("see: glass ls x -o --force", "see: glass ls x -o --force"), ("a--force x-o", "a--force x-o")): self.assertEqual(glasspack._words(a), b)


UV = os.environ.get("UV") or shutil.which("uv"); OLD = "glass.bat" if WINDOWS else "glass"
class MustHaves(Case):
    """Damaged archives, statistics, and progress."""
    def test_damage_gives_the_good_files(self):
        d = random.Random(40); files = {f"d{i % 3}/f{i}.bin": d.randbytes(700_000) for i in range(20)} | {"note.txt": b"fine\n", f"odd{ODD}.bin": d.randbytes(700_000)}; a = self.make(files); whole = bytearray(get(a))
        for k, at in enumerate((0.1, 0.5, 0.95)):
            b = bytearray(whole); i = int(len(b) * at); b[i] ^= 1; bad = f"{self.d}/bad{k}.glass"; put(bad, b); lost = self.fails("damaged", glasspack.verify, bad).files; self.assertTrue(lost and len(lost) < len(files))
            for j, f in enumerate((lambda o: glasspack.unpack(bad, o), lambda o: glasspack.open(bad).unpack(o))):
                o = f"{self.d}/o{k}{j}"; e = self.fails("damaged", f, o); self.assertEqual(sorted(e.files), sorted(lost)); self.assertEqual(tree(o), {n: c for n, c in files.items() if n not in lost})
            good = next(n for n in files if n not in lost); self.assertEqual(glasspack.unpack(bad, f"{self.d}/one{k}", globs=good)["files"], 1)
            e = self.fails("damaged", glasspack.unpack, bad, f"{self.d}/none{k}", globs=lost[0]); self.assertFalse(os.path.exists(f"{self.d}/none{k}"))
    def test_good_parts(self):
        lines = [b"%d %s\n" % (k, random.Random(k).randbytes(40).hex().encode()) for k in range(120_000)]; a = self.make({"a.log": b"".join(lines), "b.txt": b"fine\n"}); b = bytearray(get(a)); b[len(b) // 3] ^= 1; bad = f"{self.d}/bad.glass"; put(bad, b)
        for k, f in enumerate((lambda o: glasspack.unpack(bad, o, partial=True), lambda o: glasspack.open(bad).unpack(o, partial=True))):
            o = f"{self.d}/p{k}"; e = self.fails("damaged", f, o); self.assertEqual(e.files, ["a.log"]); t = tree(o); self.assertEqual(sorted(t), ["a.log.partial", "b.txt"]); got = t["a.log.partial"].splitlines(True); self.assertTrue(20_000 < len(got) < len(lines)); self.assertLessEqual(set(got), set(lines)); self.assertEqual(got, sorted(got, key=lambda x: int(x.split()[0])))
        self.assertIn("partial=True", self.fails("damaged", glasspack.unpack, bad, f"{self.d}/q").fix)
    def test_unfinished(self):
        a = self.make({"a.log": "one\n"}); glasspack.add(a, b"two\n", name="b.log"); whole = get(a)
        for change in (lambda **k: glasspack.add(a, b"x\n", name="c.log", **k), lambda **k: a.add(b"x\n", name="c.log", **k), lambda **k: glasspack.remove(a, "a.log", **k)):
            put(a.path, whole[:-9]); e = self.fails("unfinished", change); self.assertIn("drop_unfinished=True", e.fix); self.assertIn("b.log", e.message); self.assertEqual(get(a), whole[:-9]); self.notes(change, drop_unfinished=True); self.assertEqual(glasspack.verify(a)["ok"], True); self.assertNotIn("b.log", [f.path for f in a.files()])
        put(a.path, whole[:-9]); self.fails("unfinished", glasspack.verify, a); self.fails("unfinished", glasspack.unpack, a, f"{self.d}/old"); self.assertEqual(tree(f"{self.d}/old"), {"a.log": b"one\n"})

    def test_drop_unfinished(self):
        a = self.make({"a.log": "one\n"}); glasspack.add(a, b"two\n", name="b.log"); whole = get(a); put(a.path, whole[:-9]); e = self.fails("unfinished", glasspack.verify, a); self.assertIn("b.log", e.message); self.assertIn("--drop-unfinished", e.fix)
        self.fails("unfinished", glasspack.compact, a); self.assertEqual(get(a), whole[:-9]); n = self.notes(glasspack.compact, a, f"{self.d}/new.glass", drop_unfinished=True)[1]; self.assertIn("b.log", n[0]); self.assertEqual(get(a), whole[:-9]); r, n = self.notes(glasspack.compact, a, drop_unfinished=True); self.assertTrue(r["changed"]); self.assertIn("b.log", n[0]); self.assertEqual([f.path for f in a.files()], ["a.log"]); self.assertTrue(glasspack.verify(a)["ok"])
    def test_program_beside(self):
        """The program is found in the folder of glasspack.py, before the PATH and after $GLASS; never in the current folder."""
        top = self.d.replace("\\", "/"); d, w, bin = f"{top}/lib", f"{top}/work", f"{top}/bin"; here = os.path.dirname(os.path.abspath(glasspack.__file__)); put(f"{d}/glasspack.py", get(f"{here}/glasspack.py")); os.makedirs(w); os.makedirs(bin)
        def found(**env): p = subprocess.run([sys.executable, "-c", f"import sys; sys.path.insert(0, {d!r}); import glasspack\ntry: print(glasspack._program())\nexcept glasspack.Error as e: print(e.code)"], cwd=w, env={**NEEDED, "PATH": f"{bin}{os.pathsep}/nowhere", **env}, capture_output=True, text=True); return p.stdout.strip().replace("\\", "/") or p.stderr
        self.assertEqual(found(), "no-program"); shutil.copy(EXE, f"{w}/{PROGRAM}"); self.assertEqual(found(), "no-program"); shutil.copy(EXE, f"{bin}/{PROGRAM}"); self.assertEqual(found(), f"{bin}/{PROGRAM}")
        shutil.copy(EXE, f"{d}/{PROGRAM}"); self.assertEqual(found(), f"{d}/{PROGRAM}"); self.assertEqual(found(GLASS=f"{w}/{PROGRAM}"), f"{w}/{PROGRAM}")
        if not WINDOWS: os.chmod(f"{d}/{PROGRAM}", 0o644); self.assertEqual(found(), f"{bin}/{PROGRAM}")
        os.remove(f"{d}/{PROGRAM}"); os.mkdir(f"{d}/{PROGRAM}"); self.assertEqual(found(), f"{bin}/{PROGRAM}")
    def test_statistics(self):
        d = random.Random(5); rows = [(d.choice("abc"), d.choice(["", "n/a"]) if d.random() < .1 else round(d.gauss(50, 20), 3)) for _ in range(5000)]; a = self.make({"t.csv": "host,ms\n" + "".join(f"{h},{x}\n" for h, x in rows), "l.log": "took 5 ms\ntook 6 ms\n", "none.csv": "host,ms\n"})
        def check(r, v):
            v = sorted(v); self.assertAlmostEqual(r["avg_ms"], statistics.fmean(v), 10); self.assertAlmostEqual(r["std_ms"], statistics.stdev(v), 10); q = statistics.quantiles(v, n=100, method="inclusive"); self.assertAlmostEqual(r["P50_ms"], q[49], 10); self.assertAlmostEqual(r["P99_ms"], q[98], 10); self.assertEqual(r["P100_ms"], v[-1])
        ask = dict(avg="ms", std=["ms"], percentile=["ms P50 P99", "ms P100"]); (r,), said = self.notes(lambda: list(a.query("t.csv", **ask))); check(r, [x for _, x in rows if type(x) is float]); self.assertEqual(len(said), 1); self.assertIn("rows were left out", said[0])
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", glasspack.Note); g = list(a.query("t.csv", count_by="host", sort="P50_ms", **ask)); self.assertEqual(sorted(r["host"] for r in g), ["a", "b", "c"]); self.assertEqual([r["P50_ms"] for r in g], sorted(r["P50_ms"] for r in g))
            for r in g: v = [x for h, x in rows if h == r["host"]]; self.assertEqual(r["count"], len(v)); check(r, [x for x in v if type(x) is float])
        self.assertEqual(list(a.query("l.log", parse="took {ms} ms", avg="ms")), [{"avg_ms": 5.5}]); self.assertEqual(list(a.query("none.csv", avg="ms", percentile="ms P50")), [{"avg_ms": None, "P50_ms": None}])
        self.assertEqual(list(a.query("none.csv", count_by="host", avg="ms", percentile="ms p50 P99.90")._lists()), ["host", "count", "avg_ms", "P50_ms", "P99.9_ms"])
        self.assertIn("P50", self.fails("percentile", list, a.query("t.csv", percentile="ms P101")).fix)
        with self.assertRaises(ValueError): a.query("t.csv", select="ms", avg="ms")
        with self.assertRaises(ValueError): a.query("t.csv", avg="ms").count()
        with self.assertRaises(TypeError): a.query("t.csv", percentile=50)


class Progress(Case):
    def test_progress(self):
        d = random.Random(3); src = f"{self.d}/s"
        for i in range(16): put(f"{src}/f{i}.txt", "".join(f"{d.randrange(1 << 62):x} {d.randrange(1 << 50):x}\n" for _ in range(30000)))
        put(f"{self.d}/glasspack/config.toml", '[commands]\n"sh slow.sh" = "sh slow.sh -d"\n'); put(f"{self.d}/slow.sh", "sleep 0.25; exec gzip -1 $1"); old, here = os.environ.get("XDG_CONFIG_HOME"), os.getcwd(); os.environ["XDG_CONFIG_HOME"] = self.d; os.chdir(self.d)
        try:
            for on in (True, False):
                with contextlib.redirect_stderr(io.StringIO()) as e: r = glasspack.pack(src, f"{self.d}/{on}.glass", backend="cmd:sh slow.sh", threads=1, progress=on)
                self.assertEqual(r["files"], 16)
                if on: self.assertRegex(e.getvalue(), r"^(packed \d+%, [\d.]+ of [\d.]+ MB(, about \d+ s left|, finishing)?\n)+$")
                else: self.assertEqual(e.getvalue(), "")
            a = glasspack.open(f"{self.d}/True.glass"); a.unpack(f"{self.d}/o", progress=True); self.assertEqual(tree(f"{self.d}/o"), tree(src)); self.assertEqual(a.add(b"x", name="x", progress=True)["files"], 1)
        finally:
            os.chdir(here); os.environ.pop("XDG_CONFIG_HOME") if old is None else os.environ.update(XDG_CONFIG_HOME=old)


@unittest.skipUnless(UV, "uv is not here, so the wheel is NOT TESTED")
class Wheel(Case):
    @classmethod
    def setUpClass(c):
        c.w = os.environ.get("GLASS_WHEEL")
        if not c.w: exe = os.path.join(tempfile.mkdtemp(dir=TMP), PROGRAM); shutil.copy(EXE, exe); c.w = os.path.join(TMP, "wheel", backend.wheel(os.path.join(TMP, "wheel"), exe))
        c.v = os.path.join(TMP, "venv"); c.uv("venv", "-q", c.v); c.uv("pip", "install", "-q", "--offline", "--no-index", "--python", c.v, c.w)
    @classmethod
    def uv(c, *a):
        r = subprocess.run([UV, *a], capture_output=True, text=True, env={**os.environ, "UV_OFFLINE": "1", "UV_CACHE_DIR": os.path.join(TMP, "uv"), "UV_LINK_MODE": "copy", "CARGO_NET_OFFLINE": "true"})
        if r.returncode: raise AssertionError(r.stderr)
    def old(self):
        """A folder with another program called glasspack."""
        if WINDOWS: put(f"{self.d}/old/glass.bat", "@if not \"%1\"==\"--version\" exit /b 2\r\n@echo glass 0.0.9\r\n"); return f"{self.d}/old{os.pathsep}{os.environ['PATH']}"
        put(f"{self.d}/old/glass", "#!/bin/sh\n[ \"$1\" = --version ] || exit 2\necho glass 0.0.9\n"); os.chmod(f"{self.d}/old/glass", 0o755); return f"{self.d}/old:/usr/bin:/bin"
    def run_in(self, python, code, env=None, path=None):
        r = subprocess.run([python, "-c", "import warnings, glasspack\ntry:\n " + code + "\nexcept glasspack.Error as e: print(e.code, e)"], capture_output=True, text=True, cwd=self.d, env={**NEEDED, "PATH": path or self.old(), "HOME": self.d, "PYTHONDONTWRITEBYTECODE": "1", **(env or {})}); self.assertEqual(r.returncode, 0, r.stderr); return r.stdout.strip().replace("\\", "/")
    def copy(self): v = f"{self.d}/v"; shutil.copytree(self.v, v, symlinks=True); return v
    WORK = "print(glasspack.pack(b'x\\n', 'a.glass', name='n', force=True)['files'], glasspack.open('a.glass').read_text(), glasspack._program(), glasspack.__version__)"
    def test_what_is_in_it(self):
        with zipfile.ZipFile(self.w) as z: self.assertIsNone(z.testzip()); n = z.namelist(); i = {x.filename: x for x in z.infolist()}; m = z.read(next(x for x in n if x.endswith("METADATA"))).decode(); tag = z.read(next(x for x in n if x.endswith("/WHEEL"))).decode()
        v = backend.cargo("version"); self.assertEqual(sorted(n), sorted(["glasspack.py", f"glasspack-{v}.data/scripts/{PROGRAM}", f"glasspack-{v}.dist-info/METADATA", f"glasspack-{v}.dist-info/WHEEL", f"glasspack-{v}.dist-info/RECORD", *[f"glasspack-{v}.dist-info/licenses/{x}" for x in backend.LICENSES]])); self.assertIn(f"Version: {v}\n", m); self.assertTrue(i[f"glasspack-{v}.data/scripts/{PROGRAM}"].external_attr >> 16 & stat.S_IXUSR); self.assertIn(re.search(r"py3-none-\w+", self.w)[0], tag)
        if sys.platform == "linux": self.assertLessEqual(int(re.search(r"manylinux_2_(\d+)_", self.w)[1]), int(os.confstr("CS_GNU_LIBC_VERSION").split(".")[1]))  # never newer than the system it was built on
    def test_it_finds_its_own_program(self):
        """The environment is not activated, and an old glasspack is earlier on the PATH."""
        v = self.v.replace("\\", "/"); out = self.run_in(f"{v}/{SCRIPTS}/{PYTHON}", self.WORK); self.assertEqual(out.split(), ["1", "x", f"{v}/{SCRIPTS}/{PROGRAM}", backend.cargo("version")]); self.assertEqual(subprocess.run([f"{v}/{SCRIPTS}/{PROGRAM}", "--version"], capture_output=True, text=True).stdout, f"glass {backend.cargo('version')}\n"); self.assertIn(f"{v}/{SCRIPTS}/{PROGRAM}", self.run_in(f"{v}/{SCRIPTS}/{PYTHON}", self.WORK, {"GLASS": f"{self.d}/old/{OLD}"}))
    def test_target(self):
        top = self.d.replace("\\", "/"); self.uv("pip", "install", "-q", "--offline", "--no-index", "--python", self.v, "--target", f"{self.d}/t", self.w); self.assertIn(f"{top}/t/bin/{PROGRAM}", self.run_in(sys.executable, self.WORK, {"PYTHONPATH": f"{self.d}/t"})); os.rename(f"{self.d}/t", f"{self.d}/moved"); self.assertIn(f"{top}/moved/bin/{PROGRAM}", self.run_in(sys.executable, self.WORK, {"PYTHONPATH": f"{self.d}/moved"}))
    @unittest.skipIf(WINDOWS, "no permission to run there; the messages are the same code")
    def test_program_that_is_not_right(self):
        v = self.copy(); py = f"{v}/bin/python"; exe = f"{v}/bin/glass"; os.chmod(exe, 0o644); out = self.run_in(py, self.WORK); self.assertTrue(out.startswith("no-program") and f"chmod +x {exe}" in out, out); os.chmod(exe, 0o755); self.assertIn("1 x", " ".join(self.run_in(py, self.WORK).split()))
        shutil.copy(f"{self.d}/old/glass", exe + "2"); os.replace(exe + "2", exe); out = self.run_in(py, self.WORK); self.assertIn("something else has replaced it", out); os.remove(exe); out = self.run_in(py, self.WORK); self.assertIn("is gone", out); self.assertIn("1 x", " ".join(self.run_in(py, self.WORK, {"GLASS": EXE}).split())); self.assertIn("version 0.0.9", self.run_in(py, self.WORK, {"GLASS": f"{self.d}/old/glass"})); self.assertIn("there is no such program", self.run_in(py, self.WORK, {"GLASS": "/nowhere"}))
    def test_program_replaced_or_gone(self):
        """On every system: the program that was installed is another one now, or is not there. test_program_that_is_not_right asks more, but not on Windows."""
        v = self.copy(); py, exe = f"{v}/{SCRIPTS}/{PYTHON}", f"{v}/{SCRIPTS}/{PROGRAM}"; os.replace(exe, exe + ".old"); put(exe, "something else\n"); out = self.run_in(py, self.WORK); self.assertTrue(out.startswith("no-program") and "something else has replaced it" in out, out); os.remove(exe); out = self.run_in(py, self.WORK); self.assertTrue(out.startswith("no-program") and "is gone" in out, out)
        self.assertEqual(self.run_in(py, self.WORK, {"GLASS": EXE}).split()[:2], ["1", "x"]); os.replace(exe + ".old", exe); self.assertEqual(self.run_in(py, self.WORK).split()[:2], ["1", "x"])
    @unittest.skipUnless(os.environ.get("GLASS_BUILD"), "not built from the source: GLASS_BUILD=1 does that")
    def test_from_the_source(self):
        best = os.path.dirname(HERE); was = sorted(tree(best)); v = f"{self.d}/v"; self.uv("venv", "-q", v); self.uv("pip", "install", "-q", "--offline", "--no-index", "--python", v, best); self.assertEqual(sorted(tree(best)), was, "something was left in the folder"); self.assertIn(f"{v}/{SCRIPTS}/{PROGRAM}".replace("\\", "/"), self.run_in(f"{v}/{SCRIPTS}/{PYTHON}", self.WORK))
    def test_the_file_alone(self):
        os.makedirs(f"{self.d}/m"); shutil.copy(f"{HERE}/glasspack.py", f"{self.d}/m"); env = {"PYTHONPATH": f"{self.d}/m"}; self.assertIn("older glasspack", self.run_in(sys.executable, self.WORK, {**env, "GLASS": f"{self.d}/old/{OLD}"} if WINDOWS else env)); self.assertIn("was not found", self.run_in(sys.executable, self.WORK, env, path=self.d))
        if WINDOWS: self.assertIn("was not found", self.run_in(sys.executable, self.WORK, env, path=self.old()))  # a .bat is not taken from the PATH: cmd would read the names of files as commands
        shutil.copy(EXE, f"{self.d}/{PROGRAM}"); self.assertIn("was not found", self.run_in(sys.executable, self.WORK, env, path=f"{self.d}/m")); os.remove(f"{self.d}/{PROGRAM}")  # never from the current folder: anybody may have put it there
        self.assertIn(EXE.replace("\\", "/"), self.run_in(sys.executable, self.WORK, {**env, "GLASS": EXE})); os.makedirs(f"{self.d}/b"); shutil.copy(EXE, f"{self.d}/b/{PROGRAM}"); self.assertIn(f"{self.d}/b/{PROGRAM}".replace("\\", "/"), self.run_in(sys.executable, self.WORK, env, path=f"{self.d}/b"))


class Systems(Case):
    """Names that are fine on one system and something else on another; `tests/hostile_names.rs` makes the archive. More of this in tests/only_windows.rs and only_macos.rs."""
    def test_names_from_another_system(self):
        a = f"{self.d}/in/deep/names.glass"; put(a, get(os.path.join(os.path.dirname(HERE), "tests", "names.glass"))); names = [f.path for f in glasspack.open(a).files()]; self.assertEqual(len(names), 26); self.assertEqual(glasspack.open(a).read_text("C:/glass-hostile"), "BAD\n"); there = {}
        for k, f in enumerate((lambda o: glasspack.unpack(a, o), lambda o: glasspack.open(a).unpack(o), lambda o: glasspack.unpack(a, o, partial=True), lambda o: glasspack.unpack(a, o, globs="**"))):
            o = f"{self.d}/in/deep/o{k}"; _, said = self.notes(f, o); there = tree(o); good = {n for n in names if possible(n) and not (WINDOWS and re.match(r"(?i)(con|nul|com[1\u00b9])(\.|$)", n))}; self.assertEqual(set(x.replace(os.sep, "/") for x in there), good)
            self.assertEqual(len([x for x in said if x.startswith("not unpacked: ")]), len(names) - len(good)); shutil.rmtree(o); self.assertEqual(sorted(tree(self.d)), ["in/deep/names.glass"])
        for p in ("C:/glass-hostile", "/glass-hostile"): self.assertFalse(os.path.exists(p))


@unittest.skipIf(WINDOWS, "a terminal of Unix, and permissions are part of the sizes on the page")
class Examples(Limited):
    """Runs examples/README.md from the top, the shell and Python each in a folder of its own, and compares what it prints with the page. GLASS_WRITE=1 writes it into the page instead."""
    PAGE = os.path.join(os.path.dirname(HERE), "examples", "README.md")
    def shell(self, d, code):
        """As in a terminal 100 columns wide, where tables are aligned."""
        a, b = pty.openpty(); fcntl.ioctl(b, termios.TIOCSWINSZ, struct.pack("4H", 50, 100, 0, 0)); env = {**os.environ, "PATH": os.path.join(d, "bin") + ":" + os.environ["PATH"], "NO_COLOR": "1", "TERM": "xterm", "HOME": d}
        p = subprocess.Popen(["bash", "-c" if "broken" in code else "-ec", code], cwd=os.path.join(d, "try"), env=env, stdin=subprocess.DEVNULL, stdout=b, stderr=b); os.close(b); out = b""
        while True:
            try: x = os.read(a, 1 << 16)
            except OSError: break  # the end, as Linux tells it
            if not x: break
            out += x
        os.close(a); p.wait(); return p.returncode, out.decode().replace("\r\n", "\n")
    def test_page(self):
        page = get(self.PAGE).decode(); parts = re.split(r"(?ms)^(```\w+\n.*?^```\n)", page); done = {"bash": 0, "python": 0}; dirs = {}; names = {}; here = os.getcwd()
        for l in done:
            dirs[l] = tempfile.mkdtemp(dir=TMP); shutil.copytree(os.path.dirname(self.PAGE), os.path.join(dirs[l], "try")); os.mkdir(os.path.join(dirs[l], "bin")); os.symlink(EXE, os.path.join(dirs[l], "bin", "glass"))
            for r, v, f in os.walk(os.path.join(dirs[l], "try"), topdown=False):  # times and permissions are part of the size
                for n in f: os.chmod(os.path.join(r, n), 0o644); os.utime(os.path.join(r, n), (1796083200, 1796083200))
                os.chmod(r, 0o755); os.utime(r, (1796083200, 1796083200))
        for i, block in enumerate(parts):
            l, _, code = block[3:].partition("\n"); code = code[:-4]
            if i % 2 == 0 or l not in done: continue
            if ".pandas()" in code:
                try: import pandas  # noqa: F401
                except ImportError: continue
            done[l] += 1; shown = i + 2 < len(parts) and not parts[i + 1].strip() and parts[i + 2].startswith("```text\n")
            if l == "bash": status, out = self.shell(dirs[l], code)
            else:
                status = 0
                with contextlib.redirect_stdout(io.StringIO()) as f, warnings.catch_warnings():
                    warnings.simplefilter("ignore", glasspack.Note)
                    try: os.chdir(os.path.join(dirs[l], "try")); exec(compile(code, "examples/README.md", "exec"), names)
                    finally: os.chdir(here)
                out = f.getvalue()
            out = re.sub(r" in \d+\.\d+ s\b", " in 0.01 s", out).strip("\n")
            with self.subTest(code):
                if "broken" not in code: self.assertEqual(status, 0, out)
                self.assertEqual(bool(out), shown, out)
                if os.environ.get("GLASS_WRITE") and shown: parts[i + 2] = f"```text\n{out}\n```\n"
                elif shown: self.assertEqual(out, parts[i + 2][8:-5])
        if os.environ.get("GLASS_WRITE"): put(self.PAGE, "".join(parts))
        self.assertGreater(min(done.values()), 9); names.clear(); gc.collect()


if __name__ == "__main__": unittest.main()
