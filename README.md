<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/logo/name-dark.svg">
  <img src="design/logo/name-light.svg" alt="glasspack" width="440">
</picture>
</p>

**Pack folders of logs, CSV, JSON and text into one small file, and still search it.**

AI agents, servers and simulations fill a disk with logs, transcripts and tables. You want to keep them, but you rarely read them. glasspack makes them small, and you can look inside without unpacking.

```console
$ glass pack logs
logs.glass: 3 files, 20.8M -> 552K (38.56x) in 0.06 s

$ glass grep -c "Failed password" logs.glass
SSH.log:28311

$ glass query logs.glass requests.csv --where 'status >= 500' --sort 'ms desc' -m 3
time,host,path,status,ms
2026-01-01T01:28:47Z,web3,/img/logo.png,500,1156
2026-01-01T12:30:08Z,web3,/api/users,503,1101
2026-01-01T09:06:42Z,web2,/index.html,500,1071
```

The same folder as a zip file takes 1.7M. (Two logs from [Loghub](https://zenodo.org/records/8196385), and an invented table.)

## Install

```bash
pip install glasspack
```

This brings the command `glass` and the Python module `glasspack`. It needs Python 3.10 or later and nothing else.

**Linux on x86-64 only, for now**, with glibc 2.34 or later (Ubuntu 22.04, Debian 12, RHEL 9, and newer). macOS and Windows are planned.

From the source, with [Rust](https://rustup.rs) and a C compiler: `pip install .`, or only the command: `cargo install --path .`

## What you can do

| | |
|---|---|
| `glass pack logs` | make `logs.glass`; the folder stays as it is |
| `glass ls -l logs.glass` | list the files |
| `glass cat logs.glass app.log` | print a file; also `head`, `tail`, `slice`, `wc` |
| `glass grep ERROR logs.glass` | search with a regular expression |
| `glass schema logs.glass` | see the columns of tables, and the shapes of log lines |
| `glass query logs.glass t.csv --where 'ms > 500'` | filter, sort, count and average CSV and JSON |
| `glass add logs.glass today.log` | add files; `rm`, `merge` and `compact` change an archive too |
| `glass unpack logs.glass` | get everything back, byte for byte |
| `glass verify logs.glass` | check that everything is still good |

`glass --examples` shows an example of each command. AI agents can read one page made for them: `glass help agents`. Every command has `--json`.

In Python:

```python
import glasspack

glasspack.pack("logs")
a = glasspack.open("logs.glass")
print(a.read_text("app.log"))
for m in a.grep("ERROR", "*.log"):
    print(m.file, m.line, m.text)
slow = a.query("*.csv", where="ms > 100").pandas()    # needs pandas
```

More in [python/README.md](python/README.md).

## How small?

Sizes in MB. The smallest of each row is bold.

| Files | Original | zip | tar + zstd -9 | tar + xz -6 | glass |
|---|---|---|---|---|---|
| system log | 9.3 | 0.62 | 0.44 | 0.37 | **0.11** |
| web and cluster logs | 20.0 | 1.93 | 1.45 | 1.10 | **0.79** |
| CSV tables | 30.0 | 7.46 | 6.58 | 4.91 | **4.43** |
| chats (JSON) | 10.0 | 2.13 | 1.87 | 1.55 | **1.46** |
| other JSON | 13.0 | 2.18 | 1.20 | **0.92** | 1.14 |
| source code | 9.9 | 2.80 | 1.93 | **1.66** | 1.98 |
| all public test files, together | 112.0 | 29.87 | 19.15 | **15.30** | 15.52 |

So it helps most with **logs and tables**. Source code, prose and tiny files gain little over zstd, and xz is smaller there. With `glass pack --small` the last line is **12.58 MB**; packing is then 10 to 15 times slower, and searching about 10 times. Where the files come from: [docs/SOURCES.md](docs/SOURCES.md).

## Good to know

- **Your files come back byte for byte,** with name, time and permissions. Owner, hard links and extended attributes are not kept.
- **Nothing is overwritten or deleted** unless you ask for it.
- **A program that needs its logs in place cannot read them from an archive.** Unpack them first.
- **Plain files are still faster to search.** If you search something all day, leave it unpacked.
- Pictures, videos and other files that are already compressed do not get smaller.

## Protect what matters

glasspack finds damage, tells you which lines are lost, and saves the rest (`glass unpack --partial`). It cannot bring lost bytes back. For that you need a second copy, or a tool that makes repair data.

**Pack first, then protect the archive. To get it back: repair the archive first, then unpack.**

## Promises

Later versions will read every archive that a released version wrote. What else stays the same: [docs/PROMISES.md](docs/PROMISES.md). How it works inside: [docs/DESIGN.md](docs/DESIGN.md).

This is a first version. Keep the originals until you trust it, and please report what goes wrong.

## Licence

MIT, see [LICENSE](LICENSE). The program also contains other libraries: [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).

glasspack was written with AI coding agents (Claude and Gemini). The research and tools it builds on: [docs/SOURCES.md](docs/SOURCES.md).
