# glasspack in Python

Small archives of text-like files (logs, CSV, JSON, text) that can be read, searched and queried without unpacking them.

[Benchmarks and more](https://github.com/leo2006-206/glasspack) · [Examples](https://github.com/leo2006-206/glasspack/tree/main/examples) · [Help](https://github.com/leo2006-206/glasspack/blob/main/HELP.md)

    pip install glasspack

That brings both the module, `import glasspack`, and the program, `glass` in the shell. It needs Python 3.10 or later and nothing else, on Linux (x86-64, glibc 2.34 or later: Ubuntu 22.04, Debian 12, RHEL 9), macOS (11 or later, on Intel 10.13) or Windows (x86-64).
From the source, where Rust is installed: `pip install FOLDER`, the folder with `pyproject.toml`.

```python
import glasspack

glasspack.pack("logs")                                   # makes logs.glass; the folder stays
a = glasspack.open("logs.glass")
print(len(a), [f.path for f in a.files("*.csv")])
text = a.read_text("web/app.log")                        # one file
for m in a.grep("time(d )?out", "*.log"):                # every match, one by one
    print(m.file, m.line, m.text)
slow = a.query("*.csv", where="ms > 100", select="host, ms").pandas()
glasspack.add("logs.glass", "today.log")                 # a sees it at once
a.unpack("restored")                                     # also a.add(...) and a.verify()
```

- Everything there is, with examples: `help(glasspack)`, or for one function `help(glasspack.Archive.query)`. The same for the shell: `glass help`.
- `glasspack.pack("logs", small=True)` makes the smallest archive, for what is kept long and read seldom; `fast=True` packs fastest. `exclude=["*.tmp", "web/cache"]` leaves files and folders out, also in `add`.
- Nothing is cut short unless you give `limit=`. Results come one by one; `list(...)` collects them.
- Names and patterns: `"*.log"` fits in every folder, `"web/**"` is all of `web`. A name wins over a pattern: `"t.csv"` is the file at the top if there is one, `"**/t.csv"` every file of that name. `read_bytes`, `read_text`, `open`, `head`, `tail` and `slice` take the name of one file, never a pattern.
- A CSV file whose first line has a number or an empty name in it, as `DataFrame.to_csv()` writes for the index: `a.query("t.csv", header=True)`. Without it the columns are called c1, c2, ..., and a note says so.
- Each call starts the program, which takes some thousandths of a second. For thousands of small files `glasspack.unpack`, or one `grep` or `query` over a pattern, is much faster than a loop over `read_text`.
- `glasspack.Error` has `.code`, `.message` and `.fix`. A damaged archive gives an error that names the damaged files in `.files`; `glasspack.unpack(..., partial=True)` also writes their good parts. If only the list of files is damaged, `glasspack.compact(archive)` repairs it. Files that were skipped, and the like, are told in a warning, `glasspack.Note`.
