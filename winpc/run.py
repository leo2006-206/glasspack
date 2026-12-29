"""Tests glasspack on this Windows computer. Started by START.cmd. Everything happens in C:\\glasstest; the result is C:\\glasstest\\RESULT.txt.
    run.py            all tests
    run.py --big      only: one file over 4 GB (needs 15 GB free on C:)
    run.py --stick E: only: tests on a USB stick or another disk; makes the folders glass-* there and takes them away again
    run.py --hard     only: the hard tests (hard.py). --minutes N for each long part (10), --part stories,kill,damage,busy,many,speed,fuzz, --seed N, --files N (100000)"""
import ctypes, glob, hashlib, json, os, platform, re, shutil, subprocess, sys, tempfile, time, zipfile
HERE = os.path.dirname(os.path.abspath(__file__)); TOP = "C:\\glasstest"; MARK = os.path.join(TOP, "made-by-the-glasspack-test.txt"); SRC = TOP + "\\src"; GLASS = TOP + "\\bin\\glass.exe"
RESULT = "RESULT.txt"; OUT = []; DETAILS = []; FAILED = []; LEFT_OUT = []
# What a computer may not offer. Such a test is counted by itself: it neither passed nor failed
NEED_GIT = {"add::commands_and_config", "add::grows_command", "must_haves::progress_in_lines", "change::add_and_backends", "change::compact_joins_and_cuts", "change::found_by_the_tester", "change::merge_of_backends_and_conflicts", "change::random_0", "change::random_1", "change::random_2", "change::random_3", "change::random_4", "first_group::shortcuts_as_in_gnu", "only_windows::n15_ended_in_the_middle", "only_windows::review_nothing_is_left_on_ntfs", "test_progress"}
NEED_CASE = {"only_windows::n3_originals_that_are_one_elsewhere", "only_windows::review_folders_where_case_counts", "only_windows::review_originals_where_case_counts"}
def split(bad, said=None):
    """The real failures; the others are noted. said: what each of them printed."""
    for b in bad:
        n = b.split(" ")[0]; t = (said or {}).get(b, "")
        why = "Windows blocks the test program, which is not signed (Smart App Control)" if "4551" in t or "Device Guard" in t else "needs the right to make links: the developer mode or an administrator" if not LINKS and ("1314" in t or "does not let you make links" in t or n == "test_folders_and_links") else "needs sh, gzip and wc, which come with Git" if n in NEED_GIT and not GIT else "needs a folder in which File and file are two" if n in NEED_CASE and not CASE else None
        if why: LEFT_OUT.append((b, why))
    return [b for b in bad if b not in [x for x, _ in LEFT_OUT]]
def blocks(o):
    """What each failed test printed."""
    return {m[1]: m[2] for m in re.finditer(r"^---- (\S+) stdout ----\n(.*?)(?=^---- |\Z)", o, re.M | re.S)}

def clean(s):
    """Without the names of this user and this computer."""
    for k, w in (("USERPROFILE", "<home>"), ("USERNAME", "<user>"), ("COMPUTERNAME", "<computer>")):
        v = os.environ.get(k)
        if v and len(v) > 1:
            for x in {v, v.replace("\\", "/"), v.replace("\\", "\\\\")}: s = re.sub(r"(?<!\w)" + re.escape(x) + r"(?!\w)", lambda _: w, s, flags=re.I) # not inside another word
    return s
def say(s=""): s = clean(s); print(s, flush=True); OUT.append(s); save()
def save():
    with open(TOP + "\\" + RESULT, "w", encoding="utf-8", errors="backslashreplace") as f: f.write("\n".join(OUT) + "\n" + ("\n\n======== DETAILS ========\n" + "\n".join(DETAILS) if DETAILS else ""))
def detail(name, text): text = clean(text); DETAILS.append(f"\n-------- {name} --------\n" + (text if len(text) < 60000 else text[:30000] + "\n[...]\n" + text[-30000:])); save()

def env(**more):
    e = dict(os.environ); e.update(TEMP=TOP + "\\t", TMP=TOP + "\\t", PYTHONUTF8="1", RUST_BACKTRACE="0"); e.pop("PSMODULEPATH", None); e.update(more) # that of PowerShell 7 disturbs the older one, which a test starts
    if GIT: e["PATH"] = e["PATH"] + ";" + GIT
    return e
def run(cmd, limit, cwd=SRC, **more):
    t = time.monotonic()
    try: p = subprocess.run(cmd, cwd=cwd, env=env(**more), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=limit); c, o = p.returncode, p.stdout
    except subprocess.TimeoutExpired as x: c, o = "too slow", x.stdout or b""
    except OSError as x: c, o = "not started", str(x).encode()
    return c, o.decode("utf-8", "replace").replace("\r\n", "\n"), time.monotonic() - t

def about():
    global LINKS
    ps = r"""$o=Get-CimInstance Win32_OperatingSystem; "$($o.Caption), build $($o.BuildNumber)"
"processor threads: $env:NUMBER_OF_PROCESSORS, memory: $([math]::Round($o.TotalVisibleMemorySize/1MB)) GB"
try { $d=Get-MpComputerStatus -ErrorAction Stop; "Defender, real-time protection: $($d.RealTimeProtectionEnabled)" } catch { "Defender: not known" }
"Smart App Control (0 off, 1 on, 2 only watching): $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy -ErrorAction SilentlyContinue).VerifiedAndReputablePolicyState)"
"long paths allowed: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem -ErrorAction SilentlyContinue).LongPathsEnabled)"
"developer mode: $((Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock -ErrorAction SilentlyContinue).AllowDevelopmentWithoutDevLicense)"
"free on C: $([math]::Round((Get-PSDrive C).Free/1GB)) GB, disk: $((Get-Volume -DriveLetter C -ErrorAction SilentlyContinue).FileSystem)" """
    say("glasspack on this computer, " + time.strftime("%Y-%m-%d %H:%M"))
    try: say(subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True, timeout=90).stdout.strip())
    except Exception as x: say(f"what computer this is: not known, {x}")
    link = TOP + "\\t\\link"
    try: os.symlink("x", link); os.remove(link); links = "yes"; LINKS = True
    except OSError as x: links = f"no ({x.winerror})"
    say(f"Python {platform.python_version()}, administrator: {'yes' if ctypes.windll.shell32.IsUserAnAdmin() else 'no'}, may make links: {links}, tools of Git: {'yes' if GIT else 'no'}")
    global CASE; d = TOP + "\\t\\case"; shutil.rmtree(d, ignore_errors=True); os.makedirs(d); c, o, _ = run(["fsutil", "file", "setCaseSensitiveInfo", d, "enable"], 60)
    for n in ("File", "file"): open(os.path.join(d, n), "w").close()
    CASE = len(os.listdir(d)) == 2; say(f"a folder in which File and file are two: {'yes' if CASE else 'no'} (fsutil: exit {c}, {' '.join(o.split())[:200]})"); shutil.rmtree(d, ignore_errors=True)
    c, o, _ = run([GLASS, "--version"], 60); say(f"program: {o.strip()} (exit {c})")
    if c != 0: say("THE PROGRAM DOES NOT START. Please send this file as it is; do not switch off any protection."); sys.exit(1)

def rust(only=None, **more):
    ok = 0; tests = [x for x in json.load(open(TOP + "\\tests.json")) if only is None or x["name"] in only]; bad = []; said = {}
    for i, x in enumerate(tests):
        print(f"  {i + 1} of {len(tests)}: {x['name']} ...", flush=True); c, o, s = run([os.path.join(TOP, x["file"]), *(only or {}).get(x["name"], []), "--test-threads", str(min(4, os.cpu_count() or 1))], 5400, **more)
        good, no = re.findall(r"^test (\S+)(?: - should panic)? \.\.\. ok$", o, re.M), sorted(set(re.findall(r"^test (\S+).* \.\.\. FAILED$", o, re.M)) | set(re.findall(r"^    ([\w:]+)$", o.split("\nfailures:\n")[-1], re.M) if "\nfailures:\n" in o else [])); ok += len(good)
        if c != 0: bad += [f"{x['name']}::{n}" for n in no] or [f"{x['name']}: exit {c}"]; b = blocks(o); said.update({f"{x['name']}::{n}": b.get(n, "") for n in no} or {f"{x['name']}: exit {c}": o}); detail(f"{x['name']}, exit {c}, {s:.0f} s", o)
    bad = split(bad, said); say(f"Rust tests: {ok} passed, {len(bad)} failed"); [say("  FAILED " + b) for b in bad]; FAILED.extend(bad)

def python():
    wheel = next(os.path.join(TOP, "dist", n) for n in os.listdir(TOP + "\\dist") if n.endswith(".whl")); os.makedirs(TOP + "\\py", exist_ok=True)
    c, o, s = run([sys.executable, "python\\test_glasspack.py"], 1800, GLASS=GLASS, GLASS_WHEEL=wheel, GLASS_TMP=TOP + "\\py"); n = re.search(r"^Ran (\d+) tests", o, re.M); bad = re.findall(r"^(?:FAIL|ERROR): (.*)$", o, re.M); real = split(bad)
    say(f"Python tests: {n[1] if n else '?'} run, {len(real)} failed, exit {c}, {s:.0f} s" + "".join(f"\n  FAILED {b}" for b in real)); FAILED.extend(real or (["Python tests: exit " + str(c)] if c != 0 and not bad else [])); c != 0 and detail("Python", o)

def exchange():
    c, o, s = run([sys.executable, "scripts\\exchange.py", "check", GLASS, TOP + "\\exchange", "--want", "6"], 3600); wrong = re.findall(r"^WRONG .*$", o, re.M); n = len(re.findall(r"^\S+\.glass on windows: ", o, re.M))
    say(f"Archives from Linux, 0.1.0, macOS and Windows: {n} opened and compared, {len(wrong)} differences, exit {c}, {s:.0f} s"); [say("  " + w[:300]) for w in wrong[:20]]
    if c != 0: FAILED.append("exchange"); detail("exchange", o)

def make():
    """Archives from this computer, to be opened on another one."""
    d = TOP + "\\from-here"; shutil.rmtree(d, ignore_errors=True); c, o, s = run([sys.executable, "scripts\\exchange.py", "make", GLASS, d, "windows-pc"], 1800)
    say(f"Archives made here for other computers: {len(glob.glob(d + chr(92) + '*.glass'))}, exit {c}, {s:.0f} s")
    if c != 0: FAILED.append("make archives"); detail("make archives", o)

def fuzz(minutes, first):
    """The random tests in Rust, each time with other numbers."""
    exe = {x["name"]: os.path.join(TOP, x["file"]) for x in json.load(open(TOP + "\\tests.json"))}; end = time.monotonic() + minutes * 60; k = first % 900_000; n = 0; bad = []; print("  fuzz ...", flush=True)
    while (time.monotonic() < end or n == 0) and len(bad) < 10:
        for name, args, more in [("blocks", [], {"FUZZ": str(k)}), ("columns", [], {"FUZZ": str(k)}), ("letters", [], {"FUZZ": str(k)}), ("search", [], {"FUZZ": str(k)})] + ([("change", ["random_"], {"CHANGE_SEED": str(k), "CHANGE_STEPS": "80"})] if GIT else []) + ([("hostile_small", [], {"FUZZ": "40000"}), ("text_hostile", [], {"FUZZ": "40000"})] if n == 0 else []):
            c, o, s = run([exe[name], *args, "--test-threads", str(min(4, os.cpu_count() or 1))], 3600, **more)
            v = blocks(o); real = [b for b in (v.values() if v else [o]) if not ("4551" in b or "Device Guard" in b or not LINKS and "1314" in b)]
            if c != 0 and not real: LEFT_OUT.append((f"fuzz: {name}", "Windows does not let the test program do its work (Smart App Control, or no right to make links)")) if n == 0 else None
            elif c != 0: bad.append(f"{name} with {more}"); say(f"  FAILED fuzz: {name} with {more}, exit {c}"); detail(f"fuzz: {name} with {more}, exit {c}", o)
        for d in glob.glob(SRC + "\\target\\tmp\\cells-*"): shutil.rmtree(d, ignore_errors=True)
        k += 1; n += 1
    say(f"fuzz: {n} rounds of the random Rust tests{'' if GIT else ' (without change: needs gzip, which comes with Git)'}, {len(bad)} failed"); FAILED.extend("fuzz: " + b for b in bad)

def big():
    d = TOP + "\\big"; free = shutil.disk_usage("C:\\").free
    if free < 15e9: say(f"One file over 4 GB: not tested, only {free / 1e9:.0f} GB free, 15 are needed"); return
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + "\\in"); print("  making a file of 4.6 GB ...", flush=True)
    piece = b"".join(b"2026-12-28 10:%02d:%02d.%03d @@@@@@@@ worker-%d %s request %x took %d ms\n" % (i // 3600 % 60, i // 60 % 60, i % 1000, i % 17, (b"INFO", b"WARN", b"ERROR")[i * 7919 % 97 % 3], i * 2654435761 % 2**32, i * i % 4999) for i in range(60000)); want = hashlib.sha256(); size = 0; i = 0
    with open(d + "\\in\\large.log", "wb") as f:
        while size < 4_600_000_000: b = piece.replace(b"@@@@@@@@", b"%08d" % i); f.write(b); want.update(b); size += len(b); i += 1
        b = b"the very last line, behind 4 GB\n"; f.write(b); want.update(b); size += len(b)
    ok = True
    for name, cmd in (("pack", ["pack", "in", "-o", "a.glass"]), ("verify", ["verify", "a.glass", "in"]), ("grep", ["grep", "-h", "behind 4 GB", "a.glass"]), ("unpack", ["unpack", "a.glass", "-o", "out"])):
        print(f"  {name} ...", flush=True); c, o, s = run([GLASS, *cmd], 3600, cwd=d); good = c == 0 and (name != "grep" or "the very last line, behind 4 GB" in o); ok &= good; say(f"  over 4 GB, {name}: {'ok' if good else 'FAILED'}, {s:.0f} s")
        if not good: detail(f"over 4 GB, {name}, exit {c}", o)
    got = hashlib.sha256()
    try:
        with open(d + "\\out\\large.log", "rb") as f:
            while b := f.read(1 << 24): got.update(b)
        same = got.digest() == want.digest() and os.path.getsize(d + "\\out\\large.log") == size
    except OSError as x: same = False; say(f"  {x}")
    say(f"One file of {size:,} bytes: {'came back the same' if same else 'DID NOT COME BACK THE SAME'}; archive {os.path.getsize(d + chr(92) + 'a.glass'):,} bytes" if os.path.exists(d + "\\a.glass") else "One file over 4 GB: no archive")
    if not (ok and same): FAILED.append("one file over 4 GB")
    shutil.rmtree(d, ignore_errors=True)

def stick(top):
    top = top[:1].upper() + ":\\"
    if not re.match(r"[D-Z]:", top) or not os.path.isdir(top): sys.exit("name the disk with its letter, not C, for example: STICK.cmd E:")
    if found := [n for n in os.listdir(top) if n.lower().startswith("glass")]: sys.exit(f"there is already {found} on {top}; nothing was done")
    say(f"Tests on {top}"); rust({"only_windows": ["n19_other_disks"], "hostile_names": []}, GLASS_DISKS=top)
    if left := [n for n in os.listdir(top) if n.lower().startswith("glass")]: say(f"  left on {top}: {left}")

def main():
    global GIT, RESULT
    if sys.platform != "win32": sys.exit("this is for Windows")
    a = sys.argv[1:]; RESULT = "RESULT" + ("-big" if "--big" in a else "-stick" if "--stick" in a else "-hard" if "--hard" in a else "-last" if "--pack" in a else "") + ".txt"; sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    if os.path.exists(TOP) and not os.path.exists(MARK): sys.exit(f"{TOP} is there already and is not from this test. Nothing was done.")
    print(f"copying to {TOP} ...", flush=True); os.makedirs(TOP, exist_ok=True); shutil.copy2(os.path.join(HERE, "glasstest", os.path.basename(MARK)), MARK); shutil.copytree(os.path.join(HERE, "glasstest"), TOP, dirs_exist_ok=True); os.makedirs(TOP + "\\t", exist_ok=True); os.makedirs(SRC + "\\target\\tmp", exist_ok=True)
    GIT = next((p for p in [os.path.join(os.environ.get(k, "?"), s) for k, s in (("ProgramFiles", "Git\\usr\\bin"), ("LOCALAPPDATA", "Programs\\Git\\usr\\bin"))] if os.path.isdir(p)), None)
    if os.environ.get("GT_NO_GIT"): GIT = None; os.environ["PATH"] = ";".join(p for p in os.environ["PATH"].split(";") if "\\git\\" not in p.lower() + "\\" and "msys" not in p.lower() and "mingw" not in p.lower())
    about(); say(); t = time.monotonic()
    if "--pack" in a: print("only packing what is there")
    elif "--big" in a: big()
    elif "--stick" in a: stick(a[a.index("--stick") + 1] if a[-1] != "--stick" else "")
    elif "--hard" in a:
        import hard, itertools; parts = [p for w in itertools.takewhile(lambda w: not w.startswith("--"), a[a.index("--part") + 1:]) for p in w.split(",") if p] if "--part" in a else None; v = lambda k, d: a[a.index(k) + 1] if k in a[:-1] else d; hard.main(sys.modules["__main__"], float(v("--minutes", 10)), parts or None, int(v("--seed", 0)) if "--seed" in a else None, int(v("--files", 100_000)))
    else: rust(); python(); exchange(); make()
    for why in dict.fromkeys(w for _, w in LEFT_OUT): x = [b for b, w in LEFT_OUT if w == why]; say(f"Not possible on this computer: {len(x)} tests, {why}: {', '.join(x)}")
    say(f"\n{'ALL PASSED' if not FAILED else str(len(FAILED)) + ' FAILED'} in {(time.monotonic() - t) / 60:.0f} minutes")
    with zipfile.ZipFile(TOP + "\\SEND-THIS.zip", "w", zipfile.ZIP_DEFLATED) as z:
        for f in [*glob.glob(TOP + "\\RESULT*.txt"), *glob.glob(TOP + "\\GEMINI-REPORT.md"), *glob.glob(TOP + "\\from-here\\*")]: z.write(f, os.path.relpath(f, TOP))
    print(f"\nPlease send this file: {TOP}\\SEND-THIS.zip   (the result alone: {TOP}\\{RESULT})"); return 1 if FAILED else 0
GIT = None; CASE = LINKS = False
if __name__ == "__main__": sys.exit(main())
