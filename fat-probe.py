#!/usr/bin/env python3
"""fat-probe.py GLASS MINUTES: the steps of n7_own_archive_on_fat again and again on FAT32 disks of macOS, four at once beside a busy processor. What `verify` calls different is printed with how each file stood before and after."""
import os, subprocess, sys, tempfile, threading, time, collections
glass = os.path.abspath(sys.argv[1]); end = time.time() + 60 * float(sys.argv[2]); lock = threading.Lock(); sums = collections.Counter(); shown = [0]
def look(d):
    r = {}
    for base, ds, fs in os.walk(d):
        for n in fs + ds:
            p = os.path.join(base, n)
            try: s = os.lstat(p); r[os.path.relpath(p, d)] = (s.st_ino, s.st_size, s.st_mtime_ns, s.st_ctime_ns, s.st_nlink)
            except OSError as e: r[os.path.relpath(p, d)] = str(e)
    return r
def burn():
    while time.time() < end: subprocess.run(['sh', '-c', 'i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done'])
def work(w):
    k = 0
    while time.time() < end:
        k += 1; t = tempfile.mkdtemp(prefix=f'fat{w}-'); dmg, at = t + '/d.dmg', t + '/disk'; os.mkdir(at); os.makedirs(t + '/home'); env = {**os.environ, 'XDG_CONFIG_HOME': t + '/home'}
        def tool(*a):
            for _ in range(10):
                o = subprocess.run(a, capture_output=True, text=True)
                if o.returncode == 0: return o.stdout
                time.sleep(1)
            raise SystemExit(f'{a} {o.stderr}')
        tool('hdiutil', 'create', '-ov', '-size', '40m', '-fs', 'MS-DOS FAT32', '-volname', 'glass-test', dmg); dev = tool('hdiutil', 'attach', '-nobrowse', '-mountpoint', at, dmg).split()[0]
        d = at + '/d'; os.makedirs(d + '/in')
        for i in range(60): open(f'{d}/empty{i:02}', 'w').close(); open(f'{d}/in/f{i:02}', 'w').write(f'{i}\n')
        run = lambda *a: subprocess.run([glass, *a], cwd=t, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL)
        said = []
        for a in (['pack', 'disk/d', '-o', 'disk/d/own.glass'], ['ls', 'disk/d/own.glass'], ['pack', 'disk/d', '-o', 'disk/d/own.glass', '--force'], ['ls', 'disk/d/own.glass']):
            o = run(*a); said.append((a, o.returncode, o.stderr.strip()[:600])); names = o.stdout
        before = look(d); t0 = time.time(); o = run('verify', 'disk/d/own.glass', 'disk/d'); t1 = time.time(); after = look(d); again = run('verify', 'disk/d/own.glass', 'disk/d')
        dots = sorted(n for n in before if '._' in n)
        with lock:
            sums[f'verify {o.returncode}, again {again.returncode}'] += 1; sums[f'files named ._: {len(dots)}, of them in the archive {sum("._" in l for l in names.splitlines())}'] += 1; sums[f'stat differs before and after: {before != after}'] += 1
            if any(s[1] for s in said): sums['another command failed'] += 1; print('OTHER', said, flush=True)
            if (o.returncode or again.returncode) and shown[0] < 12:
                shown[0] += 1; print(f'=== worker {w} round {k}: verify {o.returncode} in {t1 - t0:.2f} s, began {t0:.3f}\n--- out: {o.stdout[:1500]}\n--- err: {o.stderr[:1500]}\n--- again {again.returncode}: {again.stdout[:600]} {again.stderr[:600]}\n--- said: {said}\n--- ._ : {dots[:10]}; in the archive: {[l for l in names.splitlines() if "._" in l][:10]}')
                diff = [n for n in sorted(set(before) | set(after)) if before.get(n) != after.get(n)]; print(f'--- moved between the two looks: {len(diff)}'); [print('   ', n, before.get(n), '->', after.get(n)) for n in diff[:12]]
                print('--- newest times:', collections.Counter(v[2] / 1e9 for v in before.values() if not isinstance(v, str)).most_common(6), flush=True)
        for _ in range(10):
            if subprocess.run(['hdiutil', 'detach', '-force', dev], capture_output=True).returncode == 0: break
            time.sleep(1)
        subprocess.run(['rm', '-rf', t])
def safe(w):
    try: work(w)
    except BaseException as e: print('worker', w, 'ended:', repr(e)[:500], flush=True)
T = [threading.Thread(target=burn, daemon=True) for _ in range(os.cpu_count())] + [threading.Thread(target=safe, args=(w,)) for w in range(4)]
[x.start() for x in T]; [x.join() for x in T if not x.daemon]; print('SUM', os.uname().machine, *(f'\n  {n} x {s}' for s, n in sums.most_common()))
