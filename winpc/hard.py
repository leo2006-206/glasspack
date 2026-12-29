"""Hard tests of glasspack with a judge of their own: what must come out is remembered here, in Python, and never asked of the program.
Started by HARD.cmd (run.py --hard). Parts: stories kill damage busy many speed fuzz. Every failure names its part and seed: `run.py --hard --part stories --seed 17` tells that story again, alone."""
import concurrent.futures as cf, hashlib, json, os, random, re, shutil, stat, subprocess, sys, threading, time
WINDOWS = sys.platform == "win32"; X = None; TOP = GLASS = None; LOCK = threading.Lock(); KEPT = []
class Wrong(Exception): pass

# ---- the disk
def L(p): p = os.path.abspath(p); return "\\\\?\\" + p if WINDOWS and not p.startswith("\\\\") else p   # any length of path
def patient(f):
    """Right after a program was ended, or while a virus scanner looks, Windows may still hold a file."""
    def g(*a, **k):
        for i in range(12):
            try: return f(*a, **k)
            except PermissionError:
                if i == 11 or not WINDOWS: raise
                time.sleep(.05 * (i + 1))
    return g
@patient
def put(p, b, t=None):
    p = L(p); os.makedirs(os.path.dirname(p), exist_ok=True)
    if WINDOWS and os.path.exists(p): os.chmod(p, stat.S_IWRITE)
    with open(p, "wb") as f: f.write(b)
    if t is not None: os.utime(p, ns=(t, t))
@patient
def get(p):
    with open(L(p), "rb") as f: return f.read()
def look(top):
    """name -> (bytes, time) of every file below"""
    top = L(top); r = {}
    for d, _, fs in os.walk(top):
        for f in fs: p = os.path.join(d, f); r[os.path.relpath(p, top).replace(os.sep, "/")] = (get(p), os.stat(p).st_mtime_ns // 100)
    return r
def wipe(p):
    p = L(p)
    def again(f, q, _): os.chmod(q, stat.S_IWRITE | stat.S_IREAD); f(q)
    for i in range(20):
        if not os.path.lexists(p): return
        try: shutil.rmtree(p, **{"onexc" if sys.version_info >= (3, 12) else "onerror": again}) if os.path.isdir(p) else os.remove(p); return
        except OSError: time.sleep(0.1 * i) # a virus scanner may look at it
    raise Wrong(f"cannot be deleted, somebody holds it: {p}")
def glass(d, *a, codes=(0,), limit=900):
    e = X.env(XDG_CONFIG_HOME=os.path.join(TOP, "hard", "home"))
    try: p = subprocess.run([GLASS, *a], cwd=d, env=e, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=limit)
    except subprocess.TimeoutExpired: raise Wrong(f"glass {' '.join(a)[:300]}: hangs, over {limit} s")
    err = p.stderr.decode("utf-8", "replace")
    if "panicked" in err or p.returncode not in (0, 1, 2): raise Wrong(f"glass {' '.join(a)[:300]}: CRASH, exit {p.returncode}\n{err[:3000]}")
    if codes and p.returncode not in codes: raise Wrong(f"glass {' '.join(a)[:300]}: exit {p.returncode}, expected {codes}\n{err[:3000]}")
    return p.returncode, p.stdout, err
def same(got, want, what, times=True):
    if set(got) != set(want): raise Wrong(f"{what}: missing {sorted(set(want) - set(got))[:5]}, too much {sorted(set(got) - set(want))[:5]}")
    for n in want:
        if got[n][0] != want[n][0]: raise Wrong(f"{what}: {n!r} has other contents: {len(got[n][0])} bytes, not {len(want[n][0])}")
        if times and got[n][1] != want[n][1]: raise Wrong(f"{what}: {n!r} has another time: {got[n][1] - want[n][1]} x 100 ns off")

# ---- things to pack
WORDS = "error warn info user login order timeout retry cache miss hit GET POST /api/v1/items /index.html ok failed 200 404 500 München 東京 Ünïcode naïve".split()
def text(r, n):
    k = r.randrange(7); t = 1_700_000_000 + r.randrange(10**8); out = []; size = 0
    while size < n:
        t += r.randrange(90)
        if k == 0: l = f"{time.strftime('%Y-%m-%d %H:%M:%S', time.gmtime(t))} {r.choice(WORDS)} {r.choice(WORDS)} id={r.randrange(10**6)} took {r.randrange(5000)} ms"
        elif k == 1: l = f"{len(out)},{r.choice(WORDS)},{r.random():.6f},{r.randrange(-50, 10**9)}," + r.choice(["", '"a, b"', '"say ""hi"""', "x"])
        elif k == 2: l = json.dumps({"t": t, "w": r.choice(WORDS), "n": r.randrange(1 << r.randrange(1, 70)), "l": [r.random() for _ in range(r.randrange(3))], "o": {"k": None}}, ensure_ascii=r.random() < .5)
        elif k == 3: l = "\t" * r.randrange(4) + "return " + r.choice(WORDS) + ";"
        elif k == 4: l = f"{r.randrange(256)}.{r.randrange(256)}.1.1 - - [{t}] \"GET /{r.randrange(99)} HTTP/1.1\" {r.choice([200, 404])} {r.randrange(10**5)}"
        elif k == 5: l = " ".join(r.choice(WORDS) for _ in range(r.randrange(1, 400)))
        else: l = f"{r.getrandbits(128):032x}"
        out.append(l); size += len(l) + 1
    end = r.choice(["\n", "\n", "\n", "\r\n"]); b = end.join(out)
    return (b + r.choice([end, end, "", "\n\n"])).encode("utf-16" if r.random() < .05 else "utf-8")
def content(r, pool, most):
    k = r.random()
    if k < .06: b = b""
    elif k < .10: b = r.choice([b"\n", b"x", b"\r\n", b"\0", b"\xff\xfe", b"\xef\xbb\xbf", b"{", b"\n" * 5000])
    elif k < .20: b = r.randbytes(int(most ** r.random()))
    elif k < .24: b = bytes(int(most ** r.random()))
    elif k < .28: b = b"no line end " * (int(most ** r.random()) // 12)
    elif k < .40 and pool: b = r.choice(pool); i = r.randrange(len(b) + 1); b = r.choice([b, b + b"one more line\n", b[:i], b[:i] + b"X" + b[i + 1:], b * 2])
    else: b = text(r, int(most ** (.3 + .7 * r.random())))
    if len(pool) < 30: pool.append(b)
    return b
FOLDERS = ["", "", "logs/", "a folder/", "données/", "東京/駅/", "x[1]/", "-minus/", "deep/" * 5, "d" * 90 + "/" + "e" * 90 + "/" + "f" * 90 + "/", "#hash %PATH% $x/", "emoji 😀/", ".hidden/", "e\u0301/", "\u00e9/"]
def name(r, i): return r.choice(FOLDERS) + r.choice(["app", "a b", "-x", "ü", "日本", "'quote'", "n" * 200, "p.q.r", "&and^", "~tmp", "@at", "!", "(1)", "{b}", "[a-z]"]) + f"{i}" + r.choice([".log", ".csv", ".json", ".jsonl", ".txt", ".py", "", ".LOG", ".tar.gz"])
def moment(r): return r.randrange(631152000, 1900000000) * 10**9 + r.randrange(10**7) * 100

def story(seed, d):
    """Files change, and archives are packed, added to, emptied, compacted and joined at random. After every step an archive holds what is remembered."""
    r = random.Random(f"story {seed}"); disk = {}; pool = []; archives = {}; n = 0; told = []; most = r.choice([3_000, 60_000, 60_000, 1_000_000]); how = lambda: r.choice([[], [], ["--fast"], ["--backend", "lz4"], ["--backend", "xz:1"], ["--backend", "store"], ["--backend", "zstd:19"]] + ([["--small"]] if most < 10**5 else [])) + r.choice([[], ["-j", "1"], ["-j", "3"], ["--memory", "1G"]])
    def change():
        nonlocal n
        for _ in range(r.randrange(1, 25)):
            k = r.random()
            if disk and k < .2: x = r.choice(sorted(disk)); wipe(f"{d}/in/{x}"); del disk[x]
            else:
                x = r.choice(sorted(disk)) if disk and k < .5 else name(r, n); n += 1; t = moment(r); disk[x] = (content(r, pool, most), t // 100); put(f"{d}/in/{x}", disk[x][0], t)
    def check(a):
        want = archives[a]; glass(d, "verify", a); _, o, _ = glass(d, "ls", a, "--json"); names = [json.loads(l)["file"] for l in o.splitlines() if b'"file":' in l]; names = [x for x in names if x in want] if set(names) - set(want) and all(json.loads(l).get("type") != "file" for l in o.splitlines() if json.loads(l).get("file") not in want) else names
        if sorted(names) != sorted(want): raise Wrong(f"ls {a}: missing {sorted(set(want) - set(names))[:5]}, too much {sorted(set(names) - set(want))[:5]}")
        for x in r.sample(sorted(want), min(4, len(want))):
            if glass(d, "cat", a, "--", x)[1] != want[x][0]: raise Wrong(f"cat {a} {x!r}: other contents")
        if r.random() < .5: glass(d, "unpack", a, "-o", "out", *r.choice([[], ["-j", "1"]])); same(look(d + "/out"), want, f"unpack {a}"); glass(d, "verify", a, "out"); wipe(d + "/out")
    os.makedirs(d + "/in"); change()
    try:
        for step in range(r.randrange(8, 30)):
            k = r.random(); a = r.choice(sorted(archives)) if archives else None; new = f"a{step}.glass"
            if not a or k < .15:
                if not disk: change()
                h = how(); told.append(["pack", new, *h]); glass(d, "pack", "in", "-o", new, *h); archives[new] = dict(disk); a = new
            elif k < .35: told.append(["change"]); change(); continue
            elif k < .60:
                if not disk: change()
                at = r.choice(["", "", "more/", "more/of it/"]); h = how(); told.append(["add", a, at, *h]); glass(d, "add", a, "in/.", "--force", *h, *(["--at", at[:-1]] if at else [])); archives[a].update({at + x: v for x, v in disk.items()})
            elif k < .72 and len(archives[a]) > 1:
                x = r.sample(sorted(archives[a]), r.randrange(1, min(12, len(archives[a])))); told.append(["rm", a, *x]); glass(d, "rm", a, "--", *x); [archives[a].pop(y) for y in x]
            elif k < .84: told.append(["compact", a]); glass(d, "compact", a)
            elif len(archives) > 1:
                b = r.choice(sorted(set(archives) - {a})); keep = r.choice(["keep-first", "keep-last"]); told.append(["merge", a, b, keep, new]); glass(d, "merge", a, b, "-o", new, "--on-conflict", keep); archives[new] = {**archives[a], **archives[b]} if keep == "keep-last" else {**archives[b], **archives[a]}; a = new
            check(a)
            while len(archives) > 4: x = r.choice(sorted(archives)); wipe(f"{d}/{x}"); del archives[x]
        for a in sorted(archives): glass(d, "unpack", a, "-o", "out"); same(look(d + "/out"), archives[a], f"at the end, unpack {a}"); wipe(d + "/out")
    except Wrong as e: raise Wrong(f"{e}\nthe story so far: {json.dumps(told, ensure_ascii=False)[-3000:]}")
    return len(told)

def folder(d, r, mb, small=300):
    for i in range(mb): put(f"{d}/big{i}.log", text(r, 10**6), moment(r))
    for i in range(small): put(f"{d}/s{i % 7}/f{i}.txt", text(r, r.randrange(1, 3000)), moment(r))
def ended(d, cmd, after):
    """Ends the program by force after so many seconds. True: it was still at work."""
    p = subprocess.Popen([GLASS, *cmd], cwd=d, env=X.env(XDG_CONFIG_HOME=os.path.join(TOP, "hard", "home")), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try: p.wait(after); return False
    except subprocess.TimeoutExpired: p.kill(); p.wait(); time.sleep(.3 if WINDOWS else .05); return True
def kill(seed, d):
    """Ended by force at any moment, as by the task manager: no original and no older archive is ever lost."""
    r = random.Random(f"kill {seed}"); folder(d + "/one", r, 6); folder(d + "/two", r, 6); one, two = look(d + "/one"), look(d + "/two"); two = {f"new/{x}": v for x, v in two.items()}
    glass(d, "pack", "one", "-o", "one.glass"); old = get(d + "/one.glass"); hits = 0
    def rest(): [wipe(os.path.join(d, x)) for x in os.listdir(d) if x not in ("one", "two", "one.glass", "in", "in.glass")]
    def timed(*cmd): s = time.monotonic(); glass(d, *cmd); return time.monotonic() - s
    s = timed("pack", "one", "-o", "t.glass")
    for _ in range(4): # a new archive is not there or whole; an old one stays until the new one is whole
        rest(); hits += ended(d, ["pack", "one", "-o", "n.glass"], s * 1.1 * r.random())
        if os.path.exists(d + "/n.glass"): glass(d, "verify", "n.glass", "one")
        put(d + "/n.glass", old); hits += ended(d, ["pack", "two", "-o", "n.glass", "--force"], s * 1.1 * r.random())
        if get(d + "/n.glass") != old: glass(d, "verify", "n.glass", "two")
    rest(); put(d + "/x.glass", old); s = timed("add", "x.glass", "two/.", "--at", "new"); whole = get(d + "/x.glass"); c = timed("compact", "x.glass")
    for _ in range(4): # add: what was in it before is there, and add can be done again
        rest(); put(d + "/x.glass", old); hits += ended(d, ["add", "x.glass", "two/.", "--at", "new"], s * 1.1 * r.random())
        code, _, e = glass(d, "verify", "x.glass", codes=(0, 2)); x = r.choice(sorted(one))
        if glass(d, "cat", "x.glass", "--", x, codes=(0, 1))[1] != one[x][0]: raise Wrong(f"after an add that was ended, cat {x!r} has other contents")
        if code: glass(d, "compact", "x.glass", "--drop-unfinished")
        glass(d, "verify", "x.glass"); glass(d, "add", "x.glass", "two/.", "--at", "new", "--force"); glass(d, "unpack", "x.glass", "-o", "o"); same(look(d + "/o"), {**one, **two}, "after an add that was ended, and another")
    for _ in range(3): # compact: the old one or the new one
        rest(); put(d + "/x.glass", whole); glass(d, "rm", "x.glass", "new"); hits += ended(d, ["compact", "x.glass"], c * 1.1 * r.random()); glass(d, "verify", "x.glass", "one")
    s = timed("unpack", "one.glass", "-o", "o")
    for _ in range(4): # unpack: do it again
        rest(); hits += ended(d, ["unpack", "one.glass", "-o", "o"], s * 1.1 * r.random())
        if not os.path.exists(d + "/o"): glass(d, "unpack", "one.glass", "-o", "o")
        same(look(d + "/o"), one, "after an unpack that was ended, and another")
    for _ in range(5): # the originals go: each is on the disk or in a whole archive
        rest(); [wipe(f"{d}/{x}") for x in ("in", "in.glass")]; shutil.copytree(L(d + "/one"), L(d + "/in")); hits += ended(d, ["pack", "in", "--delete-originals"], s * 3 * r.random()); there = {}
        for x in os.listdir(d):
            if x == "in" or x.startswith("in.glass-") and os.path.isdir(f"{d}/{x}"): there.update({y.split("/in/", 1)[-1]: v for y, v in look(f"{d}/{x}").items()})
        gone = [x for x in one if there.get(x, (None,))[0] != one[x][0]]
        if gone:
            if not os.path.exists(d + "/in.glass"): raise Wrong(f"ORIGINALS LOST: {len(gone)} files are gone and there is no archive: {gone[:5]}; there is: {os.listdir(d)}")
            glass(d, "unpack", "in.glass", "-o", "o"); same(look(d + "/o"), one, "the archive that took the originals", times=False)
    return hits

def damage(seed, d):
    """A damaged archive: never a crash, never wrong contents that are called right."""
    r = random.Random(f"damage {seed}"); pool = []; want = {}
    for i in range(r.randrange(1, 40)): x = name(r, i); t = moment(r); want[x] = (content(r, pool, r.choice([3000, 300_000])), t // 100); put(f"{d}/in/{x}", want[x][0], t)
    glass(d, "pack", "in", "-o", "a.glass", *r.choice([[], ["--fast"], ["--backend", "lz4"], ["--backend", "xz:0"], ["--backend", "store"]])); good = get(d + "/a.glass"); lines = [v[0] for v in want.values()]
    for _ in range(12):
        b = bytearray(good); k = r.randrange(6); i = r.randrange(len(b)) if r.random() < .6 else max(0, len(b) - r.randrange(1, 400))
        if k < 2:
            for _ in range(r.choice([1, 1, 3, 20])): b[min(len(b) - 1, i + r.randrange(200))] ^= 1 << r.randrange(8)
        elif k == 2: b[i:i + 4096] = bytes(len(b[i:i + 4096]))
        elif k == 3: del b[i:]
        elif k == 4: j = r.randrange(len(b)); b[i:i + 100], b[j:j + 100] = b[j:j + 100], b[i:i + 100]
        else: b += r.randbytes(r.randrange(1, 5000))
        put(d + "/b.glass", bytes(b)); ok = glass(d, "verify", "b.glass", codes=(0, 1, 2), limit=120)[0] == 0
        for a in (["ls", "b.glass"], ["info", "b.glass"], ["grep", "error", "b.glass"], ["schema", "b.glass"]): glass(d, *a, codes=(0, 1, 2), limit=120)
        for part in ([], ["--partial"]):
            code, _, e = glass(d, "unpack", "b.glass", "-o", "out", *part, codes=(0, 1, 2), limit=120); got = look(d + "/out") if os.path.exists(d + "/out") else {}; whole = {x: v for x, v in got.items() if x in want}
            for x, v in whole.items():
                if v[0] != want[x][0]: raise Wrong(f"WRONG CONTENTS of {x!r} from a damaged archive (damage {k} at {i} of {len(good)}), exit {code}: {e[:1000]}")
            if code == 0 and set(whole) != set(want): raise Wrong(f"unpack said all is well, and {sorted(set(want) - set(whole))[:5]} are missing (damage {k} at {i} of {len(good)})")
            if ok and code: raise Wrong(f"verify said all is well, and unpack: exit {code} {e[:1000]}")
            wipe(d + "/out")
        put(d + "/c.glass", bytes(b)); code, _, _ = glass(d, "compact", "c.glass", codes=(0, 1, 2), limit=120)
    return 12

def held(p):
    """Opens a file so that nobody else may (Windows)."""
    import ctypes; k = ctypes.WinDLL("kernel32", use_last_error=True); k.CreateFileW.restype = ctypes.c_void_p; k.CreateFileW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]; k.CloseHandle.argtypes = [ctypes.c_void_p]
    h = k.CreateFileW(L(p), 0xC0000000, 0, None, 3, 0, None)
    if h in (None, ctypes.c_void_p(-1).value): raise Wrong(f"could not hold {p}: {ctypes.get_last_error()}")
    return lambda: k.CloseHandle(h)
def busy(seed, d):
    """Files that are written, deleted and held by others while they are packed; and many programs on one archive."""
    r = random.Random(f"busy {seed}"); folder(d + "/in", r, 5, 200); calm = look(d + "/in"); stop = threading.Event()
    def write():
        q = random.Random(seed); i = 0
        while not stop.is_set():
            i += 1; p = f"{d}/in/live/{q.randrange(40)}.log"
            try:
                if q.random() < .3: os.remove(L(p))
                else:
                    os.makedirs(L(os.path.dirname(p)), exist_ok=True)
                    with open(L(p), "ab") as f: f.write(b"line %d\n" % i * q.randrange(1, 500))
            except OSError: pass
    w = threading.Thread(target=write); w.start(); time.sleep(.3)
    try:
        for i in range(5):
            a = f"w{i}.glass"; glass(d, "pack", "in", "-o", a, codes=(0, 1)); glass(d, "verify", a); glass(d, "unpack", a, "-o", "o"); got = look(d + "/o"); same({x: v for x, v in got.items() if not x.startswith("live/")}, calm, "packed while others write"); wipe(d + "/o")
            for x, v in got.items(): # whole lines, and at the end perhaps a piece of one that is just being written
                if x.startswith("live/") and not re.fullmatch(rb"(line \d+\n)*(l|li|lin|line|line \d*)?", v[0]): raise Wrong(f"{x}: a line that nobody wrote")
    finally: stop.set(); w.join()
    if WINDOWS:
        x = r.choice(sorted(calm)); free = held(f"{d}/in/{x}")
        try: _, _, e = glass(d, "pack", "in", "-o", "h.glass", codes=(1,))
        finally: free()
        if x.rsplit("/", 1)[-1] not in e: raise Wrong(f"{x} was held by another program, and pack does not name it: {e[:500]}")
        glass(d, "unpack", "h.glass", "-o", "o"); got = look(d + "/o"); same({y: v for y, v in got.items() if not y.startswith("live/")}, {y: v for y, v in calm.items() if y != x}, "one file was held")
    # eight programs add to one archive, others read it and make it smaller
    put(d + "/n/first", b"first\n"); glass(d, "pack", "n", "-o", "m.glass"); done = {}; bad = []; stop.clear()
    def adder(k):
        for i in range(8):
            x = f"{k}-{i}.log"; b = text(random.Random(f"{seed} {x}"), 20_000); put(f"{d}/add{k}/{x}", b)
            for _ in range(60):
                if glass(d, "add", "m.glass", f"add{k}/{x}", codes=(0, 2))[0] == 0: done[x] = b; break
                time.sleep(.02)
    def other(cmd):
        while not stop.is_set():
            c, o, e = glass(d, *cmd, codes=(0, 1, 2))
            if cmd[0] == "cat" and c == 0 and o != b"first\n": raise Wrong(f"cat while others add: {o[:100]}")
    with cf.ThreadPoolExecutor(12) as p:
        others = [p.submit(other, c) for c in (["compact", "m.glass"], ["cat", "m.glass", "first"], ["verify", "m.glass"])]; adders = [p.submit(adder, k) for k in range(8)]
        try: [f.result() for f in adders]
        finally: stop.set()
        [f.result() for f in others]
    glass(d, "verify", "m.glass"); glass(d, "unpack", "m.glass", "-o", "all"); got = {x: v[0] for x, v in look(d + "/all").items()}
    lost = [x for x, b in done.items() if got.get(x) != b]
    if lost: raise Wrong(f"add said that they are in the archive, and they are not: {lost[:5]} ({len(lost)} of {len(done)})")
    if len(done) < 32: raise Wrong(f"only {len(done)} of 64 files could be added while others were at work")
    return len(done)

def many(d, count):
    """So many small files at once, and how long that takes."""
    r = random.Random("many"); print(f"  writing {count} files ...", flush=True)
    for i in range(count):
        p = f"{d}/in/{i % 1000 // 10}/{i % 1000}"
        if i < 1000: os.makedirs(L(p), exist_ok=True)
        with open(L(f"{p}/f{i}.log"), "wb") as f: f.write(b"%d %s\n" % (i, b"x" * (i % 300)))
    out = []
    for w, a in (("pack", ["pack", "in", "-o", "a.glass"]), ("ls", ["ls", "a.glass"]), ("verify with the folder", ["verify", "a.glass", "in"]), ("unpack", ["unpack", "a.glass", "-o", "out"]), ("add nothing new", ["add", "a.glass", "in/."])): s = time.monotonic(); glass(d, *a, limit=3600); out.append(f"{w} {time.monotonic() - s:.1f} s")
    n = 0
    for x, _, fs in os.walk(L(d + "/out")):
        for f in fs:
            i = int(f[1:-4]); n += 1
            with open(os.path.join(x, f), "rb") as h:
                if h.read() != b"%d %s\n" % (i, b"x" * (i % 300)): raise Wrong(f"{f} has other contents")
    if n != count: raise Wrong(f"{n} files came back, not {count}")
    return f"{count} files: " + ", ".join(out)
def speed(d):
    """No judgement, only numbers: beside the tar of Windows."""
    r = random.Random("speed"); folder(d + "/in", r, 60, 2000); size = sum(len(v[0]) for v in look(d + "/in").values()); out = [f"{size / 1e6:.0f} MB in 2060 files"]
    for w, c, f in (("glass", [GLASS, "pack", "in", "-o", "a.glass"], "a.glass"), ("glass --fast", [GLASS, "pack", "in", "-o", "f.glass", "--fast"], "f.glass"), ("tar.gz", ["tar", "-czf", "a.tar.gz", "in"], "a.tar.gz"), ("glass unpack", [GLASS, "unpack", "a.glass", "-o", "o"], None), ("tar unpack", ["tar", "-xzf", "a.tar.gz", "-C", "t"], None), ("glass grep", [GLASS, "grep", "-m", "1", "nothing-like-this", "a.glass"], None)):
        os.makedirs(d + "/t", exist_ok=True); s = time.monotonic()
        try: c = subprocess.run(c, cwd=d, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=900).returncode
        except (OSError, subprocess.TimeoutExpired) as e: out.append(f"{w}: {type(e).__name__}"); continue
        out.append(f"{w} {time.monotonic() - s:.1f} s" + (f", {os.path.getsize(d + '/' + f) / 1e6:.1f} MB" if f and os.path.exists(d + "/" + f) else "") + (f" (exit {c})" if c not in (0, 1) else ""))
    return "; ".join(out)

def turn(part, seed):
    d = os.path.join(TOP, "hard", f"{part}-{seed}"); wipe(d); os.makedirs(d)
    try: n = {"stories": story, "kill": kill, "damage": damage, "busy": busy}[part](seed, d); wipe(d); return n, None
    except Exception as e:
        with LOCK:
            KEPT.append(d); keep = len(KEPT) <= 5
        if not keep: wipe(d)
        import traceback; return 0, f"{part}, seed {seed}: " + (str(e) if isinstance(e, Wrong) else traceback.format_exc()) + (f"\nits folder is kept: {d}" if keep else "")
def main(x, minutes=10, parts=None, seed=None, files=100_000):
    """x: run.py, or something like it with say, detail, env, FAILED, TOP, GLASS. minutes: for each of the parts that go on and on."""
    global X, TOP, GLASS; X, TOP, GLASS = x, x.TOP, x.GLASS; os.makedirs(os.path.join(TOP, "hard", "home", "glasspack"), exist_ok=True); cores = os.cpu_count() or 1; parts = parts or ["stories", "kill", "damage", "busy", "many", "speed", "fuzz"]
    first = seed if seed is not None else int(time.time()) % 10**7 * 100; x.say(f"Hard tests: {minutes} minutes for each long part, seeds from {first}")
    for part in parts:
        if part in ("many", "speed"):
            d = os.path.join(TOP, "hard", part); wipe(d); os.makedirs(d)
            try: x.say(f"{part}: {many(d, files) if part == 'many' else speed(d)}")
            except Exception as e: x.say(f"  FAILED {part}: {str(e)[:600]}"); x.FAILED.append(part)
            wipe(d); continue
        if part == "fuzz": hasattr(x, "fuzz") and x.fuzz(minutes, first); continue
        print(f"  {part} ...", flush=True); end = time.monotonic() + minutes * 60; w = 1 if part in ("kill", "busy") else max(1, min(6, cores // 2)); turns = done = 0; bad = []; it = iter([seed] if seed is not None else range(first, first + 10**6)); lock = threading.Lock()
        def work():
            nonlocal turns, done
            while (time.monotonic() < end or turns == 0) and len(bad) < 20:
                with lock:
                    s = next(it, None)
                if s is None: return
                n, e = turn(part, s)
                with lock:
                    turns += 1; done += n
                    if e: bad.append(e); x.say("  FAILED " + e[:900]); x.detail(f"{part}, seed {s}", e)
        with cf.ThreadPoolExecutor(w) as p: [f.result() for f in [p.submit(work) for _ in range(w)]]
        x.say(f"{part}: {turns} rounds, {done} {dict(stories='steps', kill='times ended at work', damage='damaged archives', busy='files added by eight at once')[part]}, {len(bad)} failed"); x.FAILED.extend(b.split(":")[0] for b in bad)
if __name__ == "__main__": # for a try without run.py: hard.py GLASS FOLDER MINUTES [PART[,PART] [SEED]]
    class Here:
        GLASS = os.path.abspath(sys.argv[1]); TOP = os.path.abspath(sys.argv[2]); FAILED = []; say = staticmethod(lambda s="": print(s, flush=True)); detail = staticmethod(lambda n, t: print(n, t[:3000])); env = staticmethod(lambda **m: {**os.environ, **m})
    main(Here, float(sys.argv[3]), sys.argv[4].split(",") if len(sys.argv) > 4 else None, int(sys.argv[5]) if len(sys.argv) > 5 else None, 20_000); sys.exit(1 if Here.FAILED else 0)
