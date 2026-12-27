# Examples

Common tasks, each one in the shell and in Python. To try them, copy this folder and begin at the top:

```console
$ git clone https://github.com/leo2006-206/glasspack
$ cp -r glasspack/examples try
$ cd try
```

It holds a folder `logs` with a program's log, a table of web requests and the transcript of an AI agent, and the file `today.log`. All of it is made up. Choose one of the two languages and stay with it: both make the same archives. The sizes on your computer may differ by a few bytes.

**Tasks:** [pack](#pack-a-folder) · [look inside](#look-inside) · [search](#find-errors) · [query a table](#query-a-table) · [query plain log lines](#query-plain-log-lines) · [AI transcripts](#search-the-transcript-of-an-ai-agent) · [pandas](#load-rows-into-pandas) · [add new files](#add-new-files) · [merge](#merge-archives) · [check and unpack](#check-and-unpack) · [delete the originals](#pack-and-delete-the-originals) · [damaged archives](#save-what-is-good-in-a-damaged-archive)

**More:** `glass --examples` shows an example of every command, and `glass grep --examples` more of one. In Python, `help(glasspack.Archive.grep)` ends with one. When something goes wrong: [HELP.md](../HELP.md).

## Pack a folder

The folder stays as it is.

```bash
glass pack logs
```
```text
logs.glass: 3 files, 41.0K -> 4.3K (9.58x) in 0.01 s
```
```python
import glasspack

glasspack.pack("logs")
a = glasspack.open("logs.glass")
```

For archives that you rarely open, `glass pack logs --small` or `glasspack.pack("logs", small=True)` makes the smallest one, but slowly.

## Look inside

```bash
glass ls logs.glass
glass head -3 logs.glass app.log
```
```text
agent/chat.jsonl
app.log
web/requests.csv

2026-12-01 09:00:46 INFO web1 request / took 41 ms
2026-12-01 09:01:59 INFO web1 request / took 263 ms
2026-12-01 09:02:31 WARN web1 request /img/logo.png took 1086 ms
```
```python
print([f.path for f in a.files()])
for line in a.head("app.log", 3):
    print(line.text)
```
```text
['agent/chat.jsonl', 'app.log', 'web/requests.csv']
2026-12-01 09:00:46 INFO web1 request / took 41 ms
2026-12-01 09:01:59 INFO web1 request / took 263 ms
2026-12-01 09:02:31 WARN web1 request /img/logo.png took 1086 ms
```

`glass cat` prints a whole file, `a.read_text("app.log")` returns it.

## Find errors

First count, then look at some, with the lines around them.

```bash
glass grep -c ERROR logs.glass
glass grep 'database timeout' logs.glass app.log -C 1 -m 1
```
```text
agent/chat.jsonl:1
app.log:10

11 lines in 2 files

app.log-214-2026-12-01 11:53:02 INFO web1 request / took 241 ms
app.log:215:2026-12-01 11:53:11 ERROR web1 database timeout after 3000 ms
app.log-216-2026-12-01 11:54:13 WARN web2 request /api/orders took 1753 ms

stopped after 1 line; --skip 1 shows the next, without -m come all, -c only counts
```
```python
print(a.count("ERROR"))
for m in a.grep("database timeout", "app.log", limit=2):
    print(m.file, m.line, m.text)
```
```text
{'agent/chat.jsonl': 1, 'app.log': 10}
app.log 215 2026-12-01 11:53:11 ERROR web1 database timeout after 3000 ms
app.log 281 2026-12-01 12:40:26 ERROR web3 database timeout after 3000 ms
```

## Query a table

`schema` shows which columns there are. This works for CSV, JSON and JSON Lines.

```bash
glass schema logs.glass '*.csv'
glass query logs.glass web/requests.csv --where 'status >= 500' --select time,host,path,ms --sort 'ms desc' -m 3
glass query logs.glass web/requests.csv --count-by host --avg ms --percentile 'ms P95'
```
```text
csv: 1 file, 17.0K, e.g. web/requests.csv
  column  type            filled  examples (400 rows read)
  ------  --------------  ------  ------------------------
  time    time              100%  2026-12-01T09:00:49Z | 2026-12-01T09:00:55Z | 2026-12-01T09:01:48Z
  host    text              100%  web1 | web3 | web2
  path    text              100%  /api/orders | / | /img/logo.png
  status  integer           100%  200 | 404 | 304
  ms      integer           100%  183 | 135 | 31

time                  host  path    ms
--------------------  ----  ----  ----
2026-12-01T09:30:08Z  web2  /     2357
2026-12-01T09:38:51Z  web2  /     2281
2026-12-01T09:31:07Z  web1  /     2013

3 of 17 rows shown; --skip 3 shows the next, without -m come all

host  count  avg_ms  P95_ms
----  -----  ------  ------
web1    135   263.0   518.4
web2    133   285.9   396.0
web3    132   233.3   381.4
```
```python
for row in a.query("web/requests.csv", where="status >= 500", select="host, path, ms", sort="ms desc", limit=3):
    print(row)
for row in a.query("web/requests.csv", count_by="host", avg="ms"):
    print(row["host"], row["count"], round(row["avg_ms"]))
```
```text
{'host': 'web2', 'path': '/', 'ms': 2357}
{'host': 'web2', 'path': '/', 'ms': 2281}
{'host': 'web1', 'path': '/', 'ms': 2013}
web1 135 263
web2 133 286
web3 132 233
```

## Query plain log lines

Write one line as a pattern, with names for the parts that change.

```bash
glass query logs.glass app.log --parse '{level} {host} request {path} took {ms} ms' --where 'ms > 2800'
```
```text
level  host  path           ms
-----  ----  -----------  ----
WARN   web1  /api/orders  2827
WARN   web3  /search      2865
WARN   web2  /api/users   2841
WARN   web2  /api/users   2825
WARN   web1  /            2808

10 of 400 lines do not fit --parse and were left out
```
```python
for row in a.query("app.log", parse="{level} {host} request {path} took {ms} ms", where="ms > 2800"):
    print(row["host"], row["path"], row["ms"])
```
```text
web1 /api/orders 2827
web3 /search 2865
web2 /api/users 2841
web2 /api/users 2825
web1 / 2808
```

## Search the transcript of an AI agent

What did the user ask for?

```bash
glass query logs.glass agent/chat.jsonl --where "role = 'user'" --select step,text
```
```text
step  text
----  ---------------------------------------------
   1  Why is the shop slow today?
   5  When did they start?
   8  Please show me the change before you make it.
  10  Good, go on.
```
```python
for row in a.query("agent/*.jsonl", where="role = 'user'"):
    print(row["step"], row["text"])
```
```text
1 Why is the shop slow today?
5 When did they start?
8 Please show me the change before you make it.
10 Good, go on.
```

An agent can do this too: tell it to read `glass help agents` first.

## Load rows into pandas

Only the rows and columns that you need are loaded.

```python
df = a.query("web/requests.csv", where="path = '/search'", select="host, ms").pandas()
print(df.groupby("host")["ms"].max())
```
```text
host
web1    1673
web2     394
web3     380
Name: ms, dtype: int64
```

## Add new files

Files that are already in the archive are skipped, so you can run this every day.

```bash
glass add logs.glass today.log
glass add logs.glass logs/.
```
```text
logs.glass: added 1 file; 2.3K -> 959B in 0.01 s

logs.glass: added 0 files; 3 already there; 0B -> 0B in 0.01 s
```
```python
glasspack.add("logs.glass", "today.log")
print(a.count("ERROR", "today.log"))
```
```text
{'today.log': 7}
```

For files that have changed since, add `--force` or `force=True`. After many adds, `glass compact logs.glass` or `glasspack.compact("logs.glass")` makes the archive smaller.

## Merge archives

```bash
glass pack today.log -o tue.glass
glass pack logs/app.log -o mon.glass
glass merge mon.glass tue.glass -o week.glass
```
```text
tue.glass: 1 file, 2.3K -> 776B (3.05x) in 0.01 s

mon.glass: 1 file, 23.0K -> 2.0K (11.31x) in 0.01 s

week.glass: 2 files, 25.3K; 2.8K -> 2.6K in 0.01 s
```
```python
glasspack.pack("today.log", "tue.glass")
glasspack.pack("logs/app.log", "mon.glass")
glasspack.merge(["mon.glass", "tue.glass"], "week.glass")
```

## Check and unpack

`verify` reads everything and checks it. `unpack` never overwrites a file.

```bash
glass verify logs.glass
glass unpack logs.glass -o copy
glass unpack logs.glass '*.csv' -o tables
```
```text
logs.glass: ok, 4 files, 43.4K checked in 0.01 s

copy: 4 files, 43.4K in 0.01 s

tables: 1 file, 17.0K in 0.01 s
```
```python
print(glasspack.verify("logs.glass")["ok"])
glasspack.unpack("logs.glass", "copy")
glasspack.unpack("logs.glass", "tables", globs="*.csv")
```
```text
True
```

## Pack and delete the originals

Every original is compared with the archive before it is deleted.

```bash
glass pack copy --delete-originals
```
```text
copy.glass: 4 files, 43.4K -> 4.5K (9.71x) in 0.01 s
compared with the archive, then deleted 4 files, 43.4K
```
```python
glasspack.pack("copy", delete_originals=True)
```

## Save what is good in a damaged archive

This damages a copy on purpose. Every good file comes back whole. Of a large damaged file you also get the good lines, as `NAME.partial`; the log here is so small that it is lost as a whole.

```bash
cp logs.glass broken.glass
printf 'oops' | dd of=broken.glass bs=1 seek=2000 conv=notrunc status=none
glass verify broken.glass
glass unpack broken.glass -o saved --partial
```
```text
damaged: app.log  all of it is lost

error[damaged]: 1 of 4 files is damaged, the other 3 are good

  fix: copy the archive again if there is another copy; from this one, glass unpack broken.glass
       restores the good files

saved: 3 files, 20.4K in 0.01 s

not written: app.log  nothing of it is good

error[damaged]: the archive is damaged: 1 of 4 files could not be restored: app.log

  fix: copy the archive again if there is another copy
```
```python
import shutil

shutil.copy("logs.glass", "broken.glass")
with open("broken.glass", "r+b") as f:
    f.seek(2000)
    f.write(b"oops")

try:
    glasspack.unpack("broken.glass", "saved", partial=True)
except glasspack.Error as e:
    print(e.code, e.files)
```
```text
damaged ['app.log']
```

glasspack cannot bring lost bytes back. How to protect an archive: [HELP.md](../HELP.md#damaged-archives).
