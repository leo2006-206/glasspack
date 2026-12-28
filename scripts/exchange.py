#!/usr/bin/env python3
"""Archives made on one system, unpacked on another: is everything the same?
    exchange.py make  PROGRAM FOLDER NAME   puts NAME-*.glass and NAME.json (what must come out) into FOLDER
    exchange.py check PROGRAM FOLDER        unpacks every archive in FOLDER and compares; --old: PROGRAM is glasspack 0.1.0; --want N: so many systems must be there
What must come out is read from the disk before packing, or counted here; what a system cannot hold stands in `cannot`, written by hand. None of it is asked of the program, for the program is what is tested."""
import base64, datetime, hashlib, json, os, random, re, shutil, stat, subprocess, sys, tempfile, time, traceback, unicodedata
SYSTEM = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
WINDOWS = SYSTEM == "windows"
KINDS = ["plain", "fast", "lz4", "small", "changed", "adds", "big", "many", "closed", "links", "hard", "piped", "hurt"]

# ---- names are bytes, with / between folders, as in the archive
def on_disk(top, name):
    if not WINDOWS: return os.path.join(os.fsencode(top), name)
    return "\\\\?\\" + os.path.join(os.path.abspath(top), *name.decode("utf-8").split("/"))
def as_word(name): return name.decode("utf-8") if WINDOWS else name
def in_message(name): return name.decode("utf-8", "replace").replace("\n", "\\n")
def show(name): return name.decode("utf-8", "backslashreplace").encode("unicode_escape").decode()[:80]
def sha(b): return hashlib.sha256(b).hexdigest()
def coded(d): return {base64.b64encode(n).decode(): v for n, v in d.items()}
def decoded(d): return {base64.b64decode(n): v for n, v in d.items()}

def may_link():
    """Windows lets not everybody make links. GLASS_NO_LINKS: as if it did not."""
    if os.environ.get("GLASS_NO_LINKS"): return False
    if not WINDOWS: return True
    with tempfile.TemporaryDirectory() as d:
        try: os.symlink("x", os.path.join(d, "link")); return True
        except OSError: return False
LINKS_HERE = may_link(); WITHOUT = "" if LINKS_HERE else "; links were NOT tested: this user may not make them here"
DEVICES = {"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"} | {k + n for k in ("COM", "LPT") for n in "123456789\u00b9\u00b2\u00b3"}
def cannot(name):
    """Words of the reason why this system cannot have the name, whatever else is there; None: it can."""
    for part in name.split(b"/"):
        try: text = part.decode("utf-8")
        except UnicodeDecodeError:
            if SYSTEM != "linux": return "UTF-8"
            text = ""
        if len(part) > 255 if SYSTEM == "linux" else len(text.encode("utf-16-le")) > 510 if WINDOWS else len(text) > 255: return "longer than"
        if WINDOWS and text:
            if any(ord(c) < 32 for c in text): return "control characters"
            bad = next((c for c in text if c in '\\:<>"|?*'), None)
            if bad: return f"no {bad} in a name"
            if text[-1] in ". ": return "a dot or a space at the end"
            if text.split(".")[0].rstrip().upper() in DEVICES: return "is a device on Windows"
    return None
def one_name(name):
    """What the disk takes for one name has the same answer here. True for NTFS and APFS as they come, and for the names below."""
    if SYSTEM == "linux": return name
    text = name.decode("utf-8"); return (unicodedata.normalize("NFC", text) if SYSTEM == "macos" else text).lower()

# ---- what goes in: the same on every system, as far as it can have it
def content():
    r = random.Random(59); w = lambda n: " ".join(r.choice(["disk", "user", "GET", "/index.html", "timeout", "caf\u00e9", "\u65e5\u672c", "ok", "retry"]) for _ in range(n))
    log = lambda n, end="\n": "".join(f"2026-01-{i % 28 + 1:02} {i % 24:02}:{r.randrange(60):02}:00 {r.choice(['INFO', 'WARN', 'ERROR'])} took {r.randrange(999)} ms {w(5)}{end}" for i in range(n)).encode()
    table = lambda n, sep=",", end="\n": ("id" + sep + "host" + sep + "ms" + end + "".join(f"{i}{sep}web{r.randrange(5)}{sep}{r.randrange(9999) / 10}{end}" for i in range(n))).encode()
    lines = lambda n: "".join(json.dumps({"id": i, "user": {"name": w(1)}, "ok": i % 3 == 0}) + "\n" for i in range(n)).encode()
    plain = {
        b"logs/app.log": log(20000), b"logs/crlf.log": log(3000, "\r\n"), b"logs/old/app.log.1": log(500), b"logs/no-end.log": b"one\ntwo\nno line break at the end", b"tables/hosts.csv": table(8000), b"tables/crlf.csv": table(2000, ",", "\r\n"),
        b"tables/semicolon.csv": table(300, ";"), b"tables/tabs.tsv": table(300, "\t"), b"events/a.jsonl": lines(5000), b"events/one.json": b'{"a": [1, 2, {"b": null}]}', b"empty.txt": b"", b"empty-lines.txt": b"\n\r\n\n", b"random.bin": r.randbytes(700_000),
        b"zeros.bin": bytes(300_000), b"utf16.txt": "line one\r\nline two\r\n".encode("utf-16"), b"bom.csv": b"\xef\xbb\xbfa,b\n1,2\n", b"ctrl-z.txt": b"before\x1aafter\r\n\x00end", b"deep/" + b"/".join([b"a folder with a long name %d" % i for i in range(12)]) + b"/file.txt": b"deep\n",
        "gr\u00fc\u00dfe.txt".encode(): b"greetings\n", "sp\u00e4ce and \u00fcml\u00e4ut/\u65e5\u672c\u8a9e.txt".encode(): "\u65e5\u672c\n".encode(), "emoji \U0001f600.txt".encode(): b"smile\n", b"-dash.txt": b"-\n", b"#hash %PATH% $HOME.txt": b"no shell\n", b"it's [1].txt": b"brackets\n", b".hidden": b"h\n"}
    for i in range(400): plain[b"many/%03d/f%d.log" % (i % 20, i)] = log(r.randrange(1, 9))
    # each of these is a trap somewhere
    names = [b"a:b.log", b"CON", b"nul.log", b"com9.log", b"aux/inside.log", b"dot.", b"space ", b"back\\slash.log", b"line\nbreak.log", b"star*.log", b'q"uote.log', b"what?.log", b"pipe|.log", b"File.txt", b"file.txt", b"Folder/one.txt", b"folder/two.txt", b"Folder/same.txt", b"folder/SAME.txt",
        "caf\u00e9.txt".encode(), "cafe\u0301.txt".encode(), b"raw/\xff\xfe.txt", b"tilde~1.txt", b".glass-partial/files/x", b"n" * 255, "\u5b57".encode() * 200, "\U0001f600".encode() * 60, b"fine.txt"]
    return plain, {n: b"the file %d\n" % i + r.randbytes(9).hex().encode() for i, n in enumerate(names)}
# where it leads, and whether that is a folder
LINKS = {b"to-file": (b"logs/app.log", 0), b"logs/up": (b"../empty.txt", 0), b"to-folder": (b"tables", 1), b"to-nothing": (b"not/there", 0), b"to-link": (b"to-file", 0), b"tables/round": (b"../tables", 1)}
MORE_LINKS = {b"abs": (b"/etc/hosts", 0), b"d/up": (b"../g.txt", 0), b"dir": (b"d", 1), b"d/round": (b"../d/up", 0), b"dot": (b".", 1), b"none": (b"not/there", 0), b"twice": (b"dir/f.txt", 0), "\u00fcber".encode(): ("d/\u65e5.txt".encode(), 0)}
if not LINKS_HERE: LINKS, MORE_LINKS = {}, {}   # then the archives from here have none
TIMES = [1_767_225_600_123_456_789, 1_000_000_000_000_000_000, -5_250_000_000, 951_782_400_999_999_900]
MODES = [0o644, 0o600, 0o755, 0o444, 0o640]

def write(top, files, links={}, empty=()):
    for i, (n, b) in enumerate(files.items()):
        p = on_disk(top, n); os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f: f.write(b)
        os.utime(p, ns=(TIMES[i % 4],) * 2); os.chmod(p, MODES[i % 5])
    for n in empty: os.mkdir(on_disk(top, n))
    for i, (n, (t, folder)) in enumerate(links.items()):
        os.symlink(t.decode().replace("/", "\\") if WINDOWS else t, on_disk(top, n), target_is_directory=bool(folder))
        if not WINDOWS: os.utime(on_disk(top, n), ns=(TIMES[(i + 1) % 4],) * 2, follow_symlinks=False)
    for i, n in enumerate(sorted(look(top)[1], key=len, reverse=True)): p = on_disk(top, n); os.chmod(p, [0o755, 0o700, 0o750][i % 3]); os.utime(p, ns=(TIMES[i % 4],) * 2)

def look(top):
    """What is in a folder: the files and links, and the folders, each with all that has to be the same."""
    found, folders = {}, {}
    def go(d, before):
        for e in os.scandir(d):
            n = before + (e.name.encode("utf-8") if WINDOWS else os.fsencode(e.name)); s = os.lstat(e.path); m = stat.S_IMODE(s.st_mode)
            if e.is_symlink():
                t = os.readlink(e.path); t = t.replace("\\", "/") if WINDOWS else os.fsdecode(t); to = "folder" if os.path.isdir(e.path) else "file" if os.path.exists(e.path) else "nothing"
                if WINDOWS and to != "nothing" and (to == "folder") != bool(s.st_file_attributes & stat.FILE_ATTRIBUTE_DIRECTORY): to += ", by a link of the wrong kind"
                found[n] = {"link": t, "time": s.st_mtime_ns, **({} if t.startswith("/") else {"to": to})}
            elif e.is_dir(follow_symlinks=False): go(e.path, n + b"/"); folders[n] = {"time": os.stat(e.path).st_mtime_ns, "mode": 0o755 if WINDOWS else m}
            else:
                with open(e.path, "rb") as f: b = f.read()
                found[n] = {"sha": sha(b), "size": len(b), "time": s.st_mtime_ns, "mode": (0o644 if m & 0o200 else 0o444) if WINDOWS else m}
    go("\\\\?\\" + os.path.abspath(top) if WINDOWS else os.fsencode(top), b""); return found, folders
def here(v):
    """What this system makes of it: Windows has times in steps of 100 ns, and of the permissions only whether one may write."""
    if not WINDOWS: return v
    v = dict(v)
    if "time" in v: v["time"] = v["time"] // 100 * 100
    if "mode" in v: v["mode"] = 0o755 if "sha" not in v else 0o644 if v["mode"] & 0o200 else 0o444
    return v

class Wrong(Exception): pass
def run(program, *a, data=None, codes=(0,)):
    p = subprocess.run([program, *a], input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=600)
    if p.returncode not in codes: raise Wrong(f"{[os.fsdecode(x)[-60:] for x in a]}: exit code {p.returncode}, not {codes}\n{p.stderr.decode('utf-8', 'replace')[:3000]}")
    return p

# The commands that read must say the same everywhere, byte for byte. A stands for the archive.
ASK = ["ls A", "wc A logs/*.log", "grep -n ERROR.*timeout A logs", "grep caf\u00e9 A logs/app.log", "query A tables/hosts.csv --where ms>900", "query A tables/crlf.csv --count-by host", "query A events/a.jsonl --where ok=true", "schema A tables/semicolon.csv", "cat A tables/tabs.tsv events/one.json", "slice -L 100:140 A logs/crlf.log"]
def answers(program, archive):
    return {q: run(program, *[archive if w == "A" else w for w in q.split(" ")]).stdout for q in ASK}
def wrong_answers(got, plain):
    """The same questions, answered here."""
    lines = lambda b: b.split(b"\n")[:-1] if b.endswith(b"\n") else b.split(b"\n"); rows = lambda n: [l.rstrip(b"\r").split(b",") for l in lines(plain[n])[1:]]; out = lambda q: lines(got[q]) if got[q] else []
    logs = [n for n in plain if n.startswith(b"logs/")]; top = [n for n in logs if n.count(b"/") == 1]; hosts = {}
    for r in rows(b"tables/crlf.csv"): hosts[r[1]] = hosts.get(r[1], 0) + 1
    right = {
        ASK[0]: sorted(out(ASK[0])) == sorted([*plain, *LINKS]),
        ASK[1]: all(any(n in l and str(len(plain[n])).encode() in l.split() and str(plain[n].count(b"\n")).encode() in l.split() for l in out(ASK[1])) for n in top),
        ASK[2]: sorted(out(ASK[2])) == sorted(b"%s:%d:%s" % (n, i + 1, l) for n in logs for i, l in enumerate(lines(plain[n])) if re.search(rb"ERROR.*timeout", l)),
        ASK[3]: len(out(ASK[3])) == sum("caf\u00e9".encode() in l for l in lines(plain[b"logs/app.log"])),
        ASK[4]: [l.split(b",") for l in out(ASK[4])[1:]] == [r for r in rows(b"tables/hosts.csv") if float(r[2]) > 900],
        ASK[5]: sorted(l.rstrip(b"\r") for l in out(ASK[5])[1:]) == sorted(b"%s,%d" % h for h in hosts.items()),
        ASK[6]: out(ASK[6]) == [l for l in lines(plain[b"events/a.jsonl"]) if json.loads(l)["ok"]],
        ASK[7]: all(w in got[ASK[7]] for w in (b"id", b"host", b"ms")),
        ASK[8]: got[ASK[8]] == plain[b"tables/tabs.tsv"] + plain[b"events/one.json"],
        ASK[9]: got[ASK[9]] == b"".join(l + b"\n" for l in lines(plain[b"logs/crlf.log"])[99:140])}
    return [q for q in ASK if not right[q]]
def damage(path):
    with open(path, "r+b") as f: f.seek(os.path.getsize(path) // 3); b = f.read(1); f.seek(-1, 1); f.write(bytes([b[0] ^ 255]))
def parts(program, path, to):
    """What `unpack --partial` saves of a damaged archive."""
    p = run(program, "unpack", path, "-o", to, "--partial", "--json", codes=(1,)); found = look(to)[0]
    return {"files": coded({n: v["sha"] for n, v in found.items()}), "said": sorted(l for l in p.stdout.decode().splitlines() if '"folder"' not in l)}

def make(program, folder, name):
    os.makedirs(folder, exist_ok=True); plain, hard = content(); tell = {"system": SYSTEM, "archives": {}}; r = random.Random(7); log = lambda n, k=0: b"".join(b"2026-01-%02d INFO user%d took %d ms\n" % (i % 28 + 1, (i * 7 + k) % 90, i % 997) for i in range(n))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        def at(kind): return os.path.abspath(os.path.join(folder, f"{name}-{kind}.glass"))
        def new(kind, *a, **k): p = os.path.join(t, kind); os.mkdir(p); write(p, *a, **k); return p
        def done(kind, top, **more): files, folders = look(top); tell["archives"][kind] = {"files": coded(files), "folders": coded(folders), **more}
        top = new("plain", plain, LINKS, [b"empty folder"]); files, folders = look(top); assert set(files) == set(plain) | set(LINKS), "this system changed a name"
        for kind, how in ("plain", []), ("fast", ["--fast"]), ("lz4", ["--backend", "lz4"]):
            run(program, "pack", top, "-o", at(kind), *how); a = answers(program, at(kind)); bad = wrong_answers(a, plain); assert not bad, f"WRONG answers, by the count of this script: {bad}"
            done(kind, top, answers={q: [len(b), sha(b)] for q, b in a.items()})
        top = new("small", {b"a.log": log(30000), b"b/c.csv": b"id,v\n" + b"".join(b"%d,%d\n" % (i, i * i % 1000) for i in range(20000)), "\u00fc/\u65e5.txt".encode(): b"x\n"}); run(program, "pack", top, "-o", at("small"), "--small"); done("small", top)
        # with a history: files added, replaced and removed
        few = {n: plain[n] for n in (b"logs/app.log", b"tables/hosts.csv", b"empty.txt", b"events/a.jsonl")}; top = new("changed", few); run(program, "pack", top, "-o", at("changed")); os.chmod(on_disk(top, b"tables/hosts.csv"), 0o644)
        write(top, {b"tables/hosts.csv": b"id,host\n1,new\n", b"new/x.log": b"added\n"}); run(program, "add", at("changed"), top + "/.", "--force"); run(program, "rm", at("changed"), "empty.txt"); os.remove(on_disk(top, b"empty.txt")); os.utime(on_disk(top, b"tables"), ns=(TIMES[0],) * 2); run(program, "add", at("changed"), top + "/.", "--force"); done("changed", top)
        # many small adds, each file of the same name replacing the one before
        top = new("adds", {b"0.log": log(500)}); run(program, "pack", top, "-o", at("adds")); sub = os.path.join(top, "day", "sub")
        for i in range(25):
            part = new(f"part{i}", {b"x%d.log" % (i % 7): log(300 + i, i)}); run(program, "add", at("adds"), part + "/.", "--at", f"day {i % 3}/sub", "--force"); s = os.path.join(top, f"day {i % 3}", "sub"); os.makedirs(s, exist_ok=True); f = f"x{i % 7}.log"
            if os.path.exists(os.path.join(s, f)): os.chmod(os.path.join(s, f), 0o644); os.remove(os.path.join(s, f))
            shutil.copy2(os.path.join(part, f), s)
        done("adds", top); tell["archives"]["adds"]["folders"] = None  # their times are those of no folder that is still there
        top = new("big", {b"big.log": log(1_200_000), b"noise.bin": r.randbytes(1_500_000), b"last.txt": b"end"}); run(program, "pack", top, "-o", at("big")); done("big", top)
        top = new("many", {b"%02d/%03d/f%d.txt" % (i % 50, i % 700, i): b"%d\n" % (i % 100) for i in range(5000)}); run(program, "pack", top, "-o", at("many")); done("many", top)
        # folders that nobody may write to
        top = new("closed", {b"shut/in/file.txt": b"in\n", b"shut/ro.txt": b"ro\n", b"open/run.sh": b"#!/bin/sh\n"})
        for n in (b"shut/in", b"shut"): os.chmod(on_disk(top, n), 0o555)
        run(program, "pack", top, "-o", at("closed")); done("closed", top)
        for n in (b"shut", b"shut/in"): os.chmod(on_disk(top, n), 0o755)
        top = new("links", {b"d/f.txt": b"f\n", b"g.txt": b"g\n", "d/\u65e5.txt".encode(): b"day\n"}, MORE_LINKS); run(program, "pack", top, "-o", at("links")); done("links", top)
        # the traps: from the disk what this system can have, of names that are one here the first
        some = {}
        for n, b in hard.items():
            if not cannot(n) and one_name(n) not in map(one_name, some): some[n] = b
        top = new("hard", some); assert len(look(top)[0]) == len(some), "this system took two names for one"; run(program, "pack", top, "-o", at("hard")); done("hard", top)
        # and one by one through the standard input, where a name need not be one that the disk can have
        some = {n: b for n, b in hard.items() if len(n) <= 255 and not (WINDOWS and cannot(n))} # --name takes no more on any system
        for i, (n, b) in enumerate(some.items()): run(program, *(["add", at("piped"), "-"] if i else ["pack", "-", "-o", at("piped")]), "--name", as_word(n), data=b)
        tell["archives"]["piped"] = {"files": coded({n: {"sha": sha(b), "size": len(b)} for n, b in some.items()}), "folders": None, "ordered": True}
        # damaged: one of several blocks is hit
        top = new("hurt", {b"a.log": log(300_000), b"b.bin": r.randbytes(400_000), b"c.txt": b"whole\n" * 50000}); run(program, "pack", top, "-o", at("hurt")); damage(at("hurt")); tell["archives"]["hurt"] = p = parts(program, at("hurt"), os.path.join(t, "o")); assert 0 < len(p["files"]) and p["said"], "nothing was saved of the damaged archive"
    assert sorted(tell["archives"]) == sorted(KINDS)
    with open(os.path.join(folder, f"{name}.json"), "w", encoding="ascii") as f: json.dump(tell, f, indent=1)
    print(f"{name}: {len(KINDS)} archives, {sum(len(a['files']) for a in tell['archives'].values())} files{WITHOUT}")

def compare(say, got, there, want, folders, twins, order):
    """Is in the folder what has to be? `twins`: names that are one here, by what is one. Gives those of them that are not there."""
    lost = set(); by = {one_name(n): n for n in got}; same = lambda say_, n, u, v: [say(say_, show(n), k, "is", u.get(k), "and was", x) for k, x in here(v).items() if u.get(k) != x]
    for k, g in twins.items():
        n = by.get(k)
        if n is None: say("missing:", [show(x) for x in g]); continue
        m = [x for x in g if x.rsplit(b"/", 1)[-1] == n.rsplit(b"/", 1)[-1]] # the folder may have the name of the other one
        if not m or order and m[0] != g[0]: say("not the first of those that are one here:", show(n), "of", [show(x) for x in g]); continue
        same("", m[0], got[n], want[m[0]]); lost |= set(g) - {m[0]}
        if b"/" in n and not any(x.startswith(n.rsplit(b"/", 1)[0] + b"/") for x in want): say("in a folder of another name:", show(n), "for", show(m[0]))
    for n in set(by) - set(twins): say("nobody asked for", show(by[n]))
    if folders is not None:
        f = {}
        for n, v in folders.items():
            if not cannot(n): f.setdefault(one_name(n), []).append((n, v))
        for n, v in there.items():
            w = f.pop(one_name(n), None)
            if w is None: say("nobody asked for the folder", show(n))
            elif not any(n == m or b"/" in n for m, _ in w): say("another name for the folder", show(n))
            elif not any(here(x) == v for _, x in w): say("folder", show(n), "is", v, "and was", [here(x) for _, x in w])
        for w in f.values(): say("folder missing:", show(w[0][0]))
    return lost

def check(program, folder, old):
    wrong = []; tells = sorted(f[:-5] for f in os.listdir(folder) if f.endswith(".json"))
    if "--want" in sys.argv and len(tells) != int(sys.argv[sys.argv.index("--want") + 1]): wrong.append(f"archives of {len(tells)} systems are here: {tells}")
    extra = {f for f in os.listdir(folder) if f.endswith(".glass")} ^ {f"{s}-{k}.glass" for s in tells for k in KINDS}
    if extra: wrong.append(f"archives missing, or of nobody: {sorted(extra)}")
    for system in tells:
        with open(os.path.join(folder, system + ".json"), encoding="ascii") as h: tell = json.load(h)
        if sorted(tell["archives"]) != sorted(KINDS): wrong.append(f"{system}: other kinds of archives: {sorted(tell['archives'])}")
        for kind, a in tell["archives"].items():
            archive = f"{system}-{kind}.glass"; at = f"{archive} on {SYSTEM}{' with 0.1.0' if old else ''}:"; path = os.path.abspath(os.path.join(folder, archive)); before = sha(open(path, "rb").read()); began = time.time()
            def say(*x): wrong.append(" ".join(map(str, (at, *x)))[:1500])
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
                left = 0
                try:
                    if kind == "hurt":
                        now = parts(program, path, os.path.join(t, "o"))
                        if now != a: say("of the damaged archive other parts came back:", now, a)
                    else: left = one(program, path, a, t, old, say)
                except Wrong as e: say(e)
                except Exception as e: say("this script could not go on:", *traceback.format_exception(e)[-2:])
            if sha(open(path, "rb").read()) != before: say("reading changed the archive")
            print(at, len(a["files"]), "files,", left, f"cannot be here, {time.time() - began:.1f} s", flush=True)
    for w in wrong[:200]: print("WRONG", w)
    print(f"{len(wrong)} differences{WITHOUT}"); return 1 if wrong or not tells else 0

def one(program, path, a, t, old, say):
    want = decoded(a["files"]); folders = None if a["folders"] is None else decoded(a["folders"]); order = a.get("ordered", False); alike = lambda d: set(d) if folders is None else d; run(program, "verify", path)
    listed = {base64.b64decode(x["file_base64"]) if "file_base64" in x else x["file"].encode("utf-8"): x for x in map(json.loads, run(program, "ls", path, "--json").stdout.splitlines())}
    if set(listed) != set(want): say("ls:", [show(n) for n in set(listed) ^ set(want)])
    for n in set(listed) & set(want):
        x, v = listed[n], want[n]
        if x.get("bytes", 0) != v.get("size", 0) or x.get("target", "").rstrip("/") != v.get("link", "").rstrip("/"): say("ls:", x, "and was", v)
        if "time" in v and x["modified"] != (datetime.datetime(1970, 1, 1) + datetime.timedelta(seconds=v["time"] // 10**9)).strftime("%Y-%m-%dT%H:%M:%SZ"): say("ls:", x, "and was", v)
    if "answers" in a:
        for q, b in answers(program, path).items():
            if [len(b), sha(b)] != a["answers"][q]: say("another answer:", q, len(b), a["answers"][q])
    # what has to stay out, and of those that are one name here all but the first
    out = {n: w for n, v in want.items() if (w := cannot(n) or ("Windows does not let you make links" if "link" in v and not LINKS_HERE else None))}; twins = {}
    for n in want:
        if n not in out: twins.setdefault(one_name(n), []).append(n)
    if old and "longer than" in out.values(): print("  0.1.0 stops at a name that is too long"); return len(out)
    o = os.path.join(t, "o"); p = run(program, "unpack", path, "-o", o, codes=(0, 1)); got, there = look(o)
    if os.listdir(t) != ["o"]: say("unpack left something beside the folder:", os.listdir(t))
    lost = compare(say, got, there, want, folders, twins, order); left = len(out) + len(lost)
    if p.returncode != (1 if left else 0): say("unpack: exit code", p.returncode, "and", left, "had to stay out")
    said = [l for l in p.stderr.decode("utf-8", "replace").splitlines() if l]; reasons = [(n, w) for n, w in out.items()] + [(n, "is the same name as") for n in lost] + [(n, cannot(n)) for n in folders or {} if cannot(n)]
    for n, why in reasons:
        l = next((l for l in said if l.startswith(f"not unpacked: {in_message(n)}: ") and why in l), None)
        if l is None: say("not said by unpack:", show(n), why)
        else: said.remove(l)
    names = {n.rsplit(b"/", i)[0] for n in [*want, *(folders or {})] for i in range(n.count(b"/") + 1)} - set(out); meet = SYSTEM != "linux" and len({one_name(n) for n in names if not cannot(n)}) < len([n for n in names if not cannot(n)])
    said = [l for l in said if not (meet and l.startswith("this disk takes the folders "))]
    said = [l for l in said if not re.fullmatch(r"unpacked \d+%, [\d.]+ of [\d.]+ \w+(, finishing|, about [\d.]+ (s|min|h) left)?", l)] # how far it is, on a slow computer
    if said: say("unpack said more than it had to:", said)
    p = run(program, "verify", path, o, "--json", codes=(0, 1)); v = json.loads(p.stdout.splitlines()[-1])
    if p.returncode != (1 if left else 0) or (v["missing"], v["changed"], v["new"], v["unread"], v["touched"]) != (left, 0, 0, 0, 0): say("verify with the folder: exit code", p.returncode, v, "and", left, "stayed out")
    # into a folder that holds something already
    h = os.path.join(t, "h"); os.mkdir(h); write(h, {b"mine.txt": b"mine\n"}); run(program, "unpack", path, "-o", h, codes=(1 if left else 0,)); g, f = look(h); mine = g.pop(b"mine.txt", None)
    if (g, alike(f)) != (got, alike(there)): say("into a folder that is there:", [show(n) for n in {**g, **got} if g.get(n) != got.get(n)][:9], [show(n) for n in {**f, **there} if f.get(n) != there.get(n)][:9])
    if not mine or mine["sha"] != sha(b"mine\n"): say("a file that was there is another")
    # what stayed out can still be read
    for n in [*out, *lost]:
        if "link" in want[n]: continue
        try: word = as_word(n)
        except UnicodeDecodeError: word = "raw/*"
        if sha(run(program, "cat", path, word).stdout) != want[n]["sha"]: say("cat", show(n), "gives other bytes")
    # an archive of another system goes on living here: nothing in it is new, something is added, the space is given back, and it is joined with one from here
    m = os.path.join(t, "m.glass"); shutil.copyfile(path, m); p = run(program, "add", m, o + "/.")
    if b"added 0 files" not in p.stdout: say("add of what was unpacked:", p.stdout.decode("utf-8", "replace"))
    run(program, "add", m, "-", "--name", "added here.txt", data=b"added\r\n"); run(program, "rm", m, "added here.txt"); run(program, "add", m, "-", "--name", "added here.txt", data=b"again\r\n"); run(program, "compact", m); run(program, "verify", m)
    run(program, "unpack", m, "-o", os.path.join(t, "after"), codes=(1 if left else 0,)); g, f = look(os.path.join(t, "after")); new = g.pop(b"added here.txt", None)
    if not new or new["sha"] != sha(b"again\r\n"): say("what was added here does not come back")
    if (g, alike(f)) != (got, alike(there)): say("after add and compact:", [show(n) for n in {**g, **got} if g.get(n) != got.get(n)][:9], [show(n) for n in {**f, **there} if f.get(n) != there.get(n)][:9])
    e = os.path.join(t, "e.glass"); run(program, "pack", "-", "--name", "own.txt", "-o", e, data=b"own\n"); both = os.path.join(t, "both.glass"); run(program, "merge", path, e, "-o", both, "--prefix", "from elsewhere", "--prefix", "own"); run(program, "verify", both)
    x = {base64.b64decode(x["file_base64"]) if "file_base64" in x else x["file"].encode("utf-8") for x in map(json.loads, run(program, "ls", both, "--json").stdout.splitlines())}
    if x != {b"from elsewhere/" + n for n in want} | {b"own/own.txt"}: say("merge:", [show(n) for n in x][:9])
    return left

if __name__ == "__main__":
    if hasattr(sys.stdout, "reconfigure"): sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    if os.environ.get("GITHUB_ACTIONS") and WITHOUT: sys.exit("the machines of GitHub may make links, and this one may not: the links would go untested")
    if len(sys.argv) >= 5 and sys.argv[1] == "make": make(os.path.abspath(sys.argv[2]), sys.argv[3], sys.argv[4])
    elif len(sys.argv) >= 4 and sys.argv[1] == "check": sys.exit(check(os.path.abspath(sys.argv[2]), sys.argv[3], "--old" in sys.argv))
    else: sys.exit(__doc__)
