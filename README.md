<p align="center">
<img src="design/logo/name.svg" alt="glasspack" width="440">
</p>

# Glasspack

AI agents, servers and experiments generate tons of logs, transcripts and tables. They fill up the disk, but you may need them again. glasspack packs them into one small archive, and you can still search and query it without unpacking.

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

## Who is it for?

1. **People who run AI agents.** Transcripts and tool logs grow every day. Pack them, and you or the agent can still search them: every command has `--json`, and `glass help agents` is one page written for agents.
2. **People who run servers.** Old logs must be kept, but are rarely read. System logs shrink the most, and `glass grep` finds an old error without unpacking.
3. **Researchers.** Simulations and experiments leave many CSV files. Keep every run, and load only the rows you need into pandas.
4. **Data and machine learning engineers.** Pack CSV and JSON Lines exports, then filter, count and average them inside the archive.
5. **Anyone with old projects to keep.** Thousands of small text files become one file. Every file has a checksum and comes back byte for byte.

## Install

| System | |
|---|---|
| **Linux** | x86-64, with glibc 2.34 or later (Ubuntu 22.04, Debian 12, RHEL 9, and newer) |
| **macOS** | Apple silicon from macOS 11, Intel from 10.13. Tested on macOS 15 |
| **Windows** | x86-64, Windows 10 and later. Tested on Windows 11, Windows Server 2022 and 2025 |

An archive made on one of them opens on all others.

**With Python 3.10 or later:** the command `glass` and the Python module `glasspack`.
```bash
pip install glasspack
```

**Without Python:** only the command, as one file.

Linux:
```bash
curl -L https://github.com/leo2006-206/glasspack/releases/latest/download/glass-linux-x86_64.tar.gz | tar -xz
install -D glass-linux-x86_64/glass ~/.local/bin/glass
```
macOS, with Apple silicon (for Intel write `x86_64` in place of `arm64`):
```bash
curl -L https://github.com/leo2006-206/glasspack/releases/latest/download/glass-macos-arm64.tar.gz | tar -xz
sudo mkdir -p /usr/local/bin && sudo cp glass-macos-arm64/glass /usr/local/bin/
```
Windows, in PowerShell. Then move `glass.exe` to a folder that is in your `Path`:
```powershell
curl.exe -LO https://github.com/leo2006-206/glasspack/releases/latest/download/glass-windows-x86_64.zip
tar -xf glass-windows-x86_64.zip
glass-windows-x86_64\glass.exe --version
```

**With [Rust](https://rustup.rs):** only the command, built on your computer. This also needs a C compiler, because Zstandard and other libraries inside glasspack are written in C. On Ubuntu and Debian: `sudo apt install build-essential`, on macOS: `xcode-select --install`, on Windows: the Build Tools for Visual Studio with C++.
```bash
cargo install glasspack
```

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
| `glass verify logs.glass` | check that everything is still good; `glass verify backup` checks all archives in a folder |

`glass --examples` shows an example of each command. AI agents can read one page made for them: `glass help agents`. Every command has `--json`. **Common tasks, in the shell and in Python: [examples](examples/). Stuck? See [HELP.md](HELP.md).**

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

## Benchmark

239 MB of public files in 22,119 files: logs, CSV, JSON, chats, source code and text. *Ratio* is the original size divided by the packed size, so higher is better.

| Program | Ratio | Size, MB | Pack, MB/s | Unpack, MB/s | Pack, 1 core | Unpack, 1 core |
|---|---|---|---|---|---|---|
| **`glass --fast`** | **8.2** | 29.0 | 740 | 1460 | 130 | 470 |
| **`glass`** (default) | **9.5** | 25.2 | 480 | 1430 | 83 | 480 |
| **`glass --small`** | **11.5** | 20.8 | 36 | 590 | 6 | 110 |
| zip | 5.2 | 46.2 | 61 | 220 | 61 | 220 |
| tar + zstd -3 | 6.4 | 37.4 | 1210 | 700 | 500 | 720 |
| tar + zstd -9 | 7.6 | 31.3 | 480 | 740 | 110 | 730 |
| tar + zstd -19 | 9.0 | 26.5 | 13 | 720 | 3 | 760 |
| tar + xz -6 | 9.2 | 25.9 | 25 | 440 | 5 | 210 |
| 7-Zip | 8.9 | 26.7 | 21 | 310 | 7 | 180 |

**The default packs about 20% smaller than zstd -9 at the same speed. It is also a little smaller than xz, and packs about 19 times as fast.** On a single core zstd is faster than glasspack.

### What it brings for each type of file

The default against zstd at the same level (9). *Single sources* shows how much the gain differs from file to file.

| Files | zstd -9 | glass | Smaller by | Single sources | `--small`, smaller by | Pack, MB/s: zstd / glass | Unpack, MB/s: zstd / glass |
|---|---|---|---|---|---|---|---|
| System logs, 32 MB | 21.2 | 62.6 | **66%** | 48 to 80% | 72% | 270 / 420 | 1460 / 2070 |
| App and web logs, 61 MB | 15.6 | 35.1 | **56%** | 33 to 78% | 62% | 370 / 550 | 1900 / 2710 |
| CSV tables, 43 MB | 4.3 | 5.9 | **27%** | 5 to 70% | 37% | 140 / 210 | 980 / 920 |
| JSON Lines, chats, 44 MB | 6.9 | 7.5 | **8%** | 0 to 22% | 27% | 190 / 320 | 1480 / 2060 |
| JSON, 29 MB | 15.0 | 15.7 | **4%** | 0 to 34% | 29% | 250 / 310 | 920 / 1230 |
| Plain text, 8 MB | 3.0 | 3.0 | **0%** | 0% | 26% | 50 / 86 | 600 / 810 |
| Source code, 13 MB | 5.1 | 5.0 | **-2%** | -2 to -1% | 17% | 71 / 140 | 420 / 560 |
| 20,000 tiny text files, 10 MB | 3.9 | 3.8 | **-2%** | -2% | 19% | 55 / 83 | 54 / 85 |

**Logs and tables gain most.** Source code and plain text gain nothing by default; use `--small` for them, or stay with zstd.

### Search and query

Each column is a command. Times are in milliseconds and include the decompression, so lower is better.

**Search** in 92 MB of logs, with `grep` and [ripgrep](https://github.com/BurntSushi/ripgrep) (`rg`):

| | `glass grep` | `glass cat \| grep` | `glass cat \| rg` | `zstd -dc \| grep` | `zstd -dc \| rg` | `grep` | `rg` |
|---|---|---|---|---|---|---|---|
| Count 28,311 lines | **21** | 50 | 49 | 43 | 42 | 31 | 10 |
| Find 13 lines | **18** | 50 | 51 | 43 | 41 | 29 | 9 |
| A regular expression | **38** | 71 | 63 | 64 | 54 | 43 | 18 |
| *Space on the disk* | *2.2 MB* | *2.2 MB* | *2.2 MB* | *5.4 MB* | *5.4 MB* | *92 MB* | *92 MB* |

**Query** tables, with [DuckDB](https://duckdb.org/):

| | `glass query` | `glass cat \| duckdb` | `zstd -dc \| duckdb` | `duckdb` |
|---|---|---|---|---|
| JSON Lines, 26 MB: rows with two conditions | **19** | 227 | 227 | 210 |
| JSON Lines, 26 MB: count by a field | **17** | 222 | 223 | 208 |
| CSV with 130 columns, 9 MB: rows with two conditions | **44** | 219 | 212 | 202 |
| CSV, 98 MB: average for each day | **105** | 290 | 284 | 112 |
| CSV, 98 MB: rows with a condition | **94** | 313 | 306 | 111 |

- **`glass grep` and `glass query` are faster than unpacking for another tool,** because they read only the parts they need. ripgrep on plain files is still about twice as fast.
- **DuckDB is not slow; these files are small.** It needs time to start and to find out the columns. Told how to read the JSON, it counts in 73 ms instead of 208. For joins, SQL and much larger tables, use DuckDB.
- **On a single core glass loses more:** the regular expression takes 95 ms, `zstd -dc | rg` 58.

`glass cat` writes to any program, so the tools you know still work:

```bash
glass cat logs.glass app.log | grep ERROR | cut -d' ' -f4 | sort | uniq -c    # errors of each host
glass cat logs.glass web/requests.csv | duckdb -c "select host, avg(ms) from read_csv('/dev/stdin') group by host"
```

<sub>Measured on 2026-12-27 on a laptop with an Intel i9-13900HX under Linux, with files in the memory cache. The first speed columns use all cores; zip has only one. Median of 7 runs; 3 for the slow programs, and 1 for them on a single core. Large files were cut to their first 10 MB. Search and query: ripgrep 15.0, DuckDB 2.0.1, zstd -9, GNU grep 3.11, median of 15 runs for the searches and 9 for the queries; the 98 MB table is a public one of 10 MB, ten times with changed values. Many of these files also served to develop glasspack, so your own may gain less. Where they come from: [docs/SOURCES.md](docs/SOURCES.md).</sub>

## Good to know

- **Your files come back byte for byte,** with name, time and permissions. Owner, hard links and extended attributes are not kept.
- **Nothing is overwritten or deleted** unless you ask for it.
- **End programs that still write to your files before you use `--delete-originals`.** glasspack keeps files that are in use where it can see that, but on macOS it cannot. [More](HELP.md#before-you-delete-the-originals)
- **Not every system can hold every name.** Windows has no file `a:b.log` or `CON`, and on Windows and macOS `File` and `file` are usually one. Such a file is left out when you unpack, with a message, and everything else is there; `glass cat` still reads it. [More](HELP.md#other-systems)
- **A program that needs its logs in place cannot read them from an archive.** Unpack them first.
- **Plain files are still faster to search.** If you search something all day, leave it unpacked.
- Pictures, videos and other files that are already compressed do not get smaller.

## Protect what matters

glasspack finds damage, tells you which lines are lost, and saves the rest (`glass unpack --partial`). It cannot bring lost bytes back. For that you need a second copy, or a tool that makes repair data.

**Pack first, then protect the archive. To get it back: repair the archive first, then unpack.**

## Strong alternatives

glasspack is made for text that is kept and sometimes searched. For other jobs these are better:

| Use | When |
|---|---|
| [zstd](https://github.com/facebook/zstd) | any kind of data, very fast, and you do not need to search it |
| [OpenZL](https://github.com/facebook/openzl) | binary or special formats, such as arrays of numbers, whose structure you can describe |
| [xz](https://tukaani.org/xz/), [7-Zip](https://www.7-zip.org/) | a format that nearly every computer can open |
| [Parquet](https://parquet.apache.org/) with [DuckDB](https://duckdb.org/) | tables that you query every day |
| [CLP](https://github.com/y-scope/clp) | logs of many servers, searched as one service |
| [borg](https://www.borgbackup.org/), [restic](https://restic.net/) | backups with a history and encryption |
| [ripgrep](https://github.com/BurntSushi/ripgrep) | files that stay unpacked and are searched all day |

## Built on

glasspack stands on the work of others. The most important:

- **Libraries inside it:** [Zstandard](https://github.com/facebook/zstd) does most of the compression. [XZ Utils](https://tukaani.org/xz/) and [libsais](https://github.com/IlyaGrebnov/libsais) help in `--small`. [regex](https://github.com/rust-lang/regex) and [memchr](https://github.com/BurntSushi/memchr) search. [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) and [xxHash](https://github.com/Cyan4973/xxHash) find repeats and damage.
- **Ideas we use, with our own code:** [OpenZL](https://arxiv.org/abs/2510.03203) (every block carries its own recipe), [BtrBlocks](https://www.cs.cit.tum.de/fileadmin/w00cfj/dis/papers/btrblocks.pdf) (try a sample first), [CLP](https://www.usenix.org/conference/osdi21/presentation/rodrigues) and [LogGrep](https://yangwang83.github.io/papers/eurosys23-final39.pdf) (search without unpacking), [DeLog](https://arxiv.org/abs/2601.15084) (split log lines simply), [Corra](https://arxiv.org/abs/2403.17229) (store a column by its difference from others), [libbsc](https://github.com/IlyaGrebnov/libbsc) (the text coder of `--small`).

The full list, with papers, licences and test data: [docs/SOURCES.md](docs/SOURCES.md).

## The glass and frog

**Why glasspack?** Most archives are closed boxes: to see what is inside, you have to unpack them. This one is made of glass. You *pack* your files, and you can still look inside, search and query them. In the shell the name is even shorter: `glass`.

**Why a frog?** The logo is a hypercube glass frog, and this is how it got its cube:

<p align="center">
<img src="design/comic.svg" alt="A comic in four pictures. A small glass frog finds a big cube: that is far too big to eat! It folds the cube in a new direction. Gulp: it swallows the cube whole. Now it sits on the disk and eats text. Need a line back? Just look through me." width="720">
</p>

Glass frogs are real, and so is the clear belly:

<p align="center">
<a href="https://commons.wikimedia.org/wiki/File:Flickr_-_ggallice_-_Glass_frog_(4)_cropped.jpg"><img src="https://upload.wikimedia.org/wikipedia/commons/f/f1/Flickr_-_ggallice_-_Glass_frog_%284%29_cropped.jpg" alt="A real glass frog seen from below: its organs show through the clear skin of the belly" width="380"></a>
<br>
<sub>A real glass frog, seen from below. Photo: <a href="https://www.flickr.com/photos/11014423@N07/6528762233">Geoff Gallice</a>, <a href="https://creativecommons.org/licenses/by/2.0/">CC BY 2.0</a>, from Wikimedia Commons.</sub>
</p>

## Promises

Later versions will read every archive that a released version wrote. What else stays the same: [docs/PROMISES.md](docs/PROMISES.md). How it works inside: [docs/DESIGN.md](docs/DESIGN.md).

This is a first version. Keep the originals until you trust it, and please report what goes wrong.

## Licence

MIT, see [LICENSE](LICENSE). The program also contains other libraries: [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).

glasspack was written with AI coding agents (Claude and Gemini).
