#!/usr/bin/env python3
"""Archives made on one system, unpacked on another: is everything the same?
    exchange.py make  PROGRAM FOLDER NAME   puts NAME-*.glass and NAME.json (what must come out) into FOLDER
    exchange.py check PROGRAM FOLDER        unpacks every archive in FOLDER and compares; --old: PROGRAM is glasspack 0.1.0; --want N: so many systems must be there
What a system cannot hold stands in `cannot` below. It is written by hand, not asked of the program: the program is what is tested here."""
import base64, hashlib, json, os, random, shutil, stat, subprocess, sys, tempfile, unicodedata
SYSTEM = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
WINDOWS = SYSTEM == "windows"

# ---- names are bytes, with / between folders, as in the archive
def on_disk(top, name):
    if not WINDOWS: return os.path.join(os.fsencode(top), name)
    return "\\\\?\\" + os.path.join(os.path.abspath(top), *name.decode("utf-8").split("/"))
def as_word(name): return name.decode("utf-8") if WINDOWS else name
def show(name): return name.decode("utf-8", "backslashreplace").encode("unicode_escape").decode()
def sha(b): return hashlib.sha256(b).hexdigest()

def cannot(name):
    """Why this system cannot have the name, whatever else is there; None: it can."""
    for part in name.split(b"/"):
        try: text = part.decode("utf-8")
        except UnicodeDecodeError:
            if SYSTEM == "linux": text = None
            else: return "not UTF-8"
        if SYSTEM == "linux" and len(part) > 255: return "too long"
        if text and len(text) > 255: return "too long"
        if WINDOWS:
            if any(ord(c) < 32 or c in '\\:<>"|?*' for c in text): return "a character that Windows does not allow"
            if text[-1] in ". ": return "a dot or a space at the end"
            if text.split(".")[0].strip().upper() in ("CON", "PRN", "AUX", "NUL", "COM1", "LPT1"): return "a device"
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
        "sp\u00e4ce and \u00fcml\u00e4ut/\u65e5\u672c\u8a9e.txt".encode(): "\u65e5\u672c\n".encode(), "emoji \U0001f600.txt".encode(): b"smile\n", b"-dash.txt": b"-\n", b"#hash %PATH% $HOME.txt": b"no shell\n", b"it's [1].txt": b"brackets\n", b".hidden": b"h\n"}
    for i in range(400): plain[b"many/%03d/f%d.log" % (i % 20, i)] = log(r.randrange(1, 9))
    # each of these is a trap somewhere
    names = [b"a:b.log", b"CON", b"nul.log", b"aux/inside.log", b"dot.", b"space ", b"back\\slash.log", b"line\nbreak.log", b"star*.log", b'q"uote.log', b"what?.log", b"pipe|.log", b"File.txt", b"file.txt", b"Folder/one.txt", b"folder/two.txt", b"Folder/same.txt", b"folder/SAME.txt",
        "caf\u00e9.txt".encode(), "cafe\u0301.txt".encode(), b"raw/\xff\xfe.txt", b"tilde~1.txt", b".glass-partial/files/x", b"n" * 255, "\u5b57".encode() * 200, b"fine.txt"]
    return plain, {n: b"the file %d\n" % i + r.randbytes(9).hex().encode() for i, n in enumerate(names)}
LINKS = {b"to-file": b"logs/app.log", b"logs/up": b"../empty.txt", b"to-folder": b"tables", b"to-nothing": b"not/there", b"to-link": b"to-file", b"tables/round": b"../tables"}
TIMES = [1_767_225_600_123_456_789, 1_000_000_000_000_000_000, -5_250_000_000, 951_782_400_999_999_900]
MODES = [0o644, 0o600, 0o755, 0o444, 0o640]

def write(top, files, links={}):
    for i, (n, b) in enumerate(files.items()):
        p = on_disk(top, n); os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f: f.write(b)
        os.utime(p, ns=(TIMES[i % 4],) * 2); os.chmod(p, MODES[i % 5])
    if links: os.mkdir(on_disk(top, b"empty folder"))
    for n, t in links.items(): os.symlink(as_word(t) if not WINDOWS else t.decode().replace("/", "\\"), on_disk(top, n), target_is_directory=n in (b"to-folder", b"tables/round"))
    for i, n in enumerate(sorted(look(top)[1], key=len, reverse=True)): p = on_disk(top, n); os.chmod(p, [0o755, 0o700, 0o750][i % 3]); os.utime(p, ns=(TIMES[i % 4],) * 2)

def look(top):
    """What is in a folder: the files and links, and the folders, each with all that has to be the same."""
    found, folders = {}, {}
    def go(d, before):
        for e in os.scandir(d):
            n = before + os.fsencode(e.name) if not WINDOWS else before + e.name.encode("utf-8"); s = os.lstat(e.path)
            if e.is_symlink(): t = os.readlink(e.path); found[n] = {"link": (t if WINDOWS else os.fsdecode(t)).replace("\\", "/")}; continue
            if e.is_dir(follow_symlinks=False): folders[n] = {"time": os.stat(e.path).st_mtime_ns, "mode": 0o755 if WINDOWS else stat.S_IMODE(s.st_mode)}; go(e.path, n + b"/"); continue
            with open(e.path, "rb") as f: b = f.read()
            m = stat.S_IMODE(s.st_mode); found[n] = {"sha": sha(b), "size": len(b), "time": s.st_mtime_ns, "mode": (0o644 if m & 0o200 else 0o444) if WINDOWS else m}
    go(on_disk(top, b".") if not WINDOWS else "\\\\?\\" + os.path.abspath(top), b""); return found, folders

def run(program, *a, data=None, codes=(0,), cwd=None):
    p = subprocess.run([program, *a], input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=cwd, timeout=300)
    if p.returncode not in codes: raise SystemExit(f"{[os.fsdecode(x)[:80] for x in a]}: exit code {p.returncode}, not {codes}\n{p.stderr.decode('utf-8', 'replace')[:3000]}")
    return p
# The commands that read must say the same everywhere, byte for byte. A stands for the archive.
ASK = ["ls A", "wc A logs/*.log", "grep -n ERROR.*timeout A logs", "grep caf\u00e9 A", "query A tables/hosts.csv --where ms>900", "query A tables/crlf.csv --count-by host", "query A events/a.jsonl --where ok=true -m 50", "schema A tables/semicolon.csv", "cat A tables/tabs.tsv events/one.json", "slice -L 100:140 A logs/crlf.log"]
def answers(program, archive):
    out = {}
    for q in ASK: p = run(program, *[archive if w == "A" else w for w in q.split(" ")]); out[q] = [len(p.stdout), sha(p.stdout)]
    return out

def make(program, folder, name):
    os.makedirs(folder, exist_ok=True); plain, hard = content(); tell = {"system": SYSTEM, "archives": {}}
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        def done(kind, want, folders, **more): coded = lambda d: {base64.b64encode(n).decode(): v for n, v in d.items()}; tell["archives"][f"{name}-{kind}.glass"] = {"files": coded(want), "folders": coded(folders), **more}
        def to(kind): p = os.path.abspath(os.path.join(folder, f"{name}-{kind}.glass")); assert not os.path.exists(p), p; return p
        top = os.path.join(t, "plain"); os.mkdir(top); write(top, plain, LINKS); want, dirs = look(top); assert set(want) == set(plain) | set(LINKS), "this system changed a name"
        for kind, how in ("plain", []), ("fast", ["--fast"]), ("lz4", ["--backend", "lz4"]): p = to(kind); run(program, "pack", top, "-o", p, *how); done(kind, want, dirs, answers=answers(program, p))
        # one with a history: files added, replaced and removed
        p = to("changed"); few = {n: plain[n] for n in (b"logs/app.log", b"tables/hosts.csv", b"empty.txt", b"events/a.jsonl")}; top = os.path.join(t, "changed"); os.mkdir(top); write(top, few); run(program, "pack", top, "-o", p)
        os.chmod(on_disk(top, b"tables/hosts.csv"), 0o644); write(top, {b"tables/hosts.csv": b"id,host\n1,new\n", b"new/x.log": b"added\n"}); run(program, "add", p, os.path.join(top, "tables"), os.path.join(top, "new"), "--force"); run(program, "rm", p, "empty.txt"); want, dirs = look(top); del want[b"empty.txt"]; done("changed", want, dirs)
        # the traps: from the disk what this system can have, of names that are one here the first
        top = os.path.join(t, "hard"); os.mkdir(top); seen, some = set(), {}
        for n, b in hard.items():
            if cannot(n) or one_name(n) in seen: continue
            seen.add(one_name(n)); some[n] = b
        write(top, some); want, dirs = look(top); assert len(want) == len(some), "this system took two names for one"; p = to("hard"); run(program, "pack", top, "-o", p); done("hard", want, dirs)
        # and one by one through the standard input, where a name need not be one that this system can have
        if name != "linux-0.1.0":
            p = to("piped"); want = {}
            for n, b in hard.items():
                if len(n) > 255 or WINDOWS and cannot(n): continue # --name takes no more on any system
                run(program, "add" if want else "pack", *([p, "-"] if want else ["-", "-o", p]), "--name", as_word(n), data=b); want[n] = {"sha": sha(b), "size": len(b)}
            done("piped", want, {})
    with open(os.path.join(folder, f"{name}.json"), "w", encoding="ascii") as f: json.dump(tell, f, indent=1)
    print(f"{name}: {len(tell['archives'])} archives, {sum(len(a['files']) for a in tell['archives'].values())} files")

def check(program, folder, old):
    wrong = []; tells = sorted(f for f in os.listdir(folder) if f.endswith(".json")); say = lambda *a: wrong.append(" ".join(map(str, a)))
    if "--want" in sys.argv and len(tells) != int(sys.argv[sys.argv.index("--want") + 1]): say("archives of", len(tells), "systems are here:", tells)
    for f in tells:
        with open(os.path.join(folder, f), encoding="ascii") as h: tell = json.load(h)
        for archive, a in tell["archives"].items():
            path = os.path.abspath(os.path.join(folder, archive)); want, folders = ({base64.b64decode(n): v for n, v in a[k].items()} for k in ("files", "folders")); before = sha(open(path, "rb").read()); at = f"{archive} on {SYSTEM}{' with 0.1.0' if old else ''}:"
            run(program, "verify", path)
            listed = {base64.b64decode(x["file_base64"]) if "file_base64" in x else x["file"].encode("utf-8") for x in map(json.loads, run(program, "ls", path, "--json").stdout.splitlines()) if x.get("type") != "folder"}
            if listed != set(want): say(at, "ls:", [show(n) for n in listed ^ set(want)])
            now = answers(program, path) if "answers" in a else {}
            for q, x in a.get("answers", {}).items():
                if now[q] != x: say(at, "another answer:", q, x, now[q])
            # what has to stay out, and of those that are one name here all but one
            out = {n for n in want if cannot(n)}; groups = {}
            for n in want:
                if n not in out: groups.setdefault(one_name(n), []).append(n)
            twins = [g for g in groups.values() if len(g) > 1]; left = len(out) + sum(len(g) - 1 for g in twins)
            if old and any(cannot(n) == "too long" for n in out): print(at, "0.1.0 stops at a name that is too long"); continue
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
                to = os.path.join(t, "o"); p = run(program, "unpack", path, "-o", to, codes=(0, 1)); err = p.stderr.decode("utf-8", "replace"); got, there = look(to)
                if p.returncode != (1 if left else 0): say(at, "unpack: exit code", p.returncode, "with", left, "names that cannot be here", err[:500])
                named = sum(l.startswith("not unpacked: ") for l in err.splitlines()); odd = sum(1 for n in folders if cannot(n))
                if named != left + odd: say(at, "unpack names", named, "of", left, "files and", odd, "folders that it left out:", err[:3000])
                for g in twins:
                    if not any(one_name(g[0]) == one_name(x) for x in got): say(at, "none is there of", [show(n) for n in g])
                here = {one_name(n): (n, v) for n, v in got.items()}
                if len(got) != len(want) - left: say(at, len(got), "files, not", len(want) - left, [show(n) for n in set(got) ^ (set(want) - out)][:20])
                for n, v in want.items():
                    if n in out: continue
                    g = groups[one_name(n)]; x = here.get(one_name(n)); x = x and x[1]
                    if x is None: say(at, "missing:", show(n)); continue
                    if len(g) > 1: # one of them, whole
                        if x.get("sha") not in [want[m].get("sha") for m in g]: say(at, "neither of two:", show(n))
                        continue
                    for k in v:
                        w = v[k]
                        if WINDOWS and k == "time": w = w // 100 * 100
                        if WINDOWS and k == "mode": w = 0o644 if w & 0o200 else 0o444
                        if x.get(k) != w: say(at, show(n)[:80], k, "is", x.get(k), "and was", w)
                same = lambda f, v: WINDOWS and (f["time"] == v["time"] // 100 * 100) or f == v; by = {}
                for n, v in there.items(): by.setdefault(one_name(n), []).append(v)
                for n, v in folders.items():
                    if cannot(n): continue
                    x = by.get(one_name(n), []); like = [w for m, w in folders.items() if not cannot(m) and one_name(m) == one_name(n)]
                    if not any(same(f, w) for f in x for w in like): say(at, "folder", show(n)[:80], "is", x, "and was", like)
                if a["folders"] and len(there) != len({one_name(n) for n in folders if not cannot(n)}): say(at, len(there), "folders", [show(n)[:80] for n in there])
                p = run(program, "verify", path, to, codes=(0, 1))
                if p.returncode != (1 if left else 0): say(at, "verify with the folder: exit code", p.returncode, p.stdout.decode("utf-8", "replace")[-500:], p.stderr.decode("utf-8", "replace")[-500:])
                # what stayed out can still be read
                for n in out:
                    try: word = as_word(n)
                    except UnicodeDecodeError: word = "raw/*"
                    b = run(program, "cat", path, word).stdout
                    if sha(b) != want[n]["sha"]: say(at, "cat", show(n)[:80], "gives other bytes")
                # an archive of another system goes on living here
                mine = os.path.join(t, "mine.glass"); shutil.copyfile(path, mine); run(program, "add", mine, "-", "--name", "added here.txt", data=b"added\r\n"); run(program, "compact", mine); run(program, "verify", mine)
                if run(program, "cat", mine, "added here.txt").stdout != b"added\r\n": say(at, "what was added here does not come back")
                n = next(n for n in want if n not in out and "sha" in want[n])
                if sha(run(program, "cat", mine, as_word(n)).stdout) != want[n]["sha"]: say(at, "after add and compact", show(n), "is another")
            if sha(open(path, "rb").read()) != before: say(at, "reading changed the archive")
            print(at, len(want), "files,", left, "cannot be here", flush=True)
    for w in wrong: print("WRONG", w)
    print(len(wrong), "differences"); return 1 if wrong or not tells else 0

if __name__ == "__main__":
    if hasattr(sys.stdout, "reconfigure"): sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    if len(sys.argv) >= 5 and sys.argv[1] == "make": make(os.path.abspath(sys.argv[2]), sys.argv[3], sys.argv[4])
    elif len(sys.argv) >= 4 and sys.argv[1] == "check": sys.exit(check(os.path.abspath(sys.argv[2]), sys.argv[3], "--old" in sys.argv))
    else: sys.exit(__doc__)
