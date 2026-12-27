#!/usr/bin/env python3
"""Makes the files of which the saved archives were made, always the same ones: make.py FOLDER. All of it is invented."""
import json, os, random, sys
r = random.Random(45); top = sys.argv[1]; T = 1767225600   # 2026-01-01
def put(p, s, at=0):
    p = os.path.join(top, p); os.makedirs(os.path.dirname(p), exist_ok=True); open(p, 'wb').write(s if isinstance(s, bytes) else s.encode()); os.utime(p, ns=(0, (T + at) * 10**9 + 123456789)); os.chmod(p, 0o644)
import time
def when(i, f='%Y-%m-%d %H:%M:%S'): return time.strftime(f, time.gmtime(T + i))
put('web/app.log', ''.join(f"{when(i * 7)},{r.randrange(1000):03} INFO [worker-{r.randrange(4)}] request {r.getrandbits(64):016x} from 10.0.{r.randrange(9)}.{r.randrange(250)} took {r.randrange(900)} ms\n" for i in range(700)), 5)
put('web/access.log', ''.join(f'10.1.{r.randrange(3)}.{r.randrange(99)} - - [{when(i * 3, "%d/%b/%Y:%H:%M:%S")} +0000] "GET /item/{r.randrange(500)} HTTP/1.1" {r.choice([200, 200, 200, 404, 500])} {r.randrange(20000)}\n' for i in range(500)), 6)
put('data/orders.csv', 'id,time,host,price,ratio,note\n' + ''.join(f"{1000 + i},{when(i * 60, '%Y-%m-%dT%H:%M:%SZ')},om{r.randrange(5)},{r.uniform(1, 500):.2f},{r.gauss(0, 1):.12g},{r.choice(['', 'late', 'a, b', 'said ' + chr(34) * 2 + 'no' + chr(34) * 2])!s}\n".replace('a, b', '"a, b"').replace('said ""no""', '"said ""no"""') for i in range(600)))
put('data/table.tsv', 'key\tvalue\n' + ''.join(f"k{i}\t{r.getrandbits(30)}\n" for i in range(300)))
put('data/events.jsonl', ''.join(json.dumps({'id': i, 'user': {'name': f'user{r.randrange(40)}', 'age': r.randrange(18, 80)}, 'tags': r.sample(['a', 'b', 'c'], r.randrange(3)), 'x': round(r.random(), 4), 'ok': r.random() < .5, 'none': None}) + '\n' for i in range(400)))
put('data/config.json', json.dumps({'name': 'demo', 'list': [1, 2.5, 'three', None, True], 'deep': {'er': {'est': 'yes'}}}, indent=2))
put('text/prose.txt', '\n\n'.join(' '.join(r.choice('the of and to in a is that for it was on are with as his they at be this from have or by one had not but what all were when we there can'.split()) for _ in range(90)) for _ in range(20)))
put('text/windows.txt', ''.join(f'line {i}\r\n' for i in range(40)) + 'no line end'); put('text/copy of app.log', open(os.path.join(top, 'web/app.log'), 'rb').read(), 9)
put('odd/binary.bin', r.randbytes(3000)); put('odd/latin.txt', 'caf\xe9 na\xefve\n'.encode('latin-1') * 30); put('odd/empty', b''); put('odd/one long line', 'x' * 20000 + ' ' + 'ab' * 9000)
put('odd/\u4e2d\u6587 \u00fc.txt', 'a name that is not ASCII\n'); put('odd/zeros', bytes(5000)); put('odd/bom.csv', b'\xef\xbb\xbfa,b\r\n1,2\r\n3,4\r\n')
put('odd/stored.tfs', b'\x89tfs\r\n\x03\n' + bytes(32) + b'tfs-end\n')
os.makedirs(top + '/folder without files', exist_ok=True); os.symlink('web/app.log', top + '/link')
for d, _, _ in os.walk(top, topdown=False): os.chmod(d, 0o755); os.utime(d, ns=(0, T * 10**9))
