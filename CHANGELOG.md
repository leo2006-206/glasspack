# Changes

## 0.2.0

**macOS and Windows.** `glass` and the Python module run on macOS (Apple silicon and Intel) and on Windows (x86-64). An archive made on one system opens on all others; version 0.1.0 reads these archives too.

New on every system:
- `glass verify` takes several archives, or folders, and then checks all archives in them: `glass verify backup`. Each gets a line, a bad one does not stop the others, and the last line names the first three and says how many more there are. An archive that could not be looked at, for want of memory say, is told apart from a damaged one. In Python: `glasspack.verify("backup")`.
- `glass pack --verify` reads the new archive back from the disk and compares every file with its original, before the archive gets its name; a bad one never replaces a good one. What changed or grew meanwhile, or cannot be read again, is named. In Python: `verify=True`.
- A pipe in the place of an archive is an error at once. Before, every command waited for it for good.
- Python: more names than fit in one command of the system give an error that says so. Before, it said that glasspack does not run. `glasspack.verify` takes a list of any length.
- A name that is too long for the disk no longer stops `unpack`. The file is left out and named, everything else is unpacked, and the exit code is 1.
- In patterns, `?` and `[...]` stand for one letter, also if it is more than one byte: `'caf?.txt'` finds `café.txt`. This also holds for `glass rm` and `--exclude`, so there such a pattern can fit more files than before.
- `--delete-originals` keeps a file whose path is too long to be unpacked in the same place, and says so.
- Python: a Ctrl-C while `.pandas()` or `.arrow()` loads pandas or pyarrow for the first time is no longer lost now and then.
- `glass query --avg`, `--std` and `--percentile` are right for very large and very small numbers too. Before, sums and distances beyond about 1.8e308 gave `inf`, `NaN` or a percentile outside of the values, `--std` did so from about 1e154 on, and was 0 below about 1e-162. (A deviation that is itself beyond 1.8e308 stays `inf`.) `--avg` no longer loses small numbers beside large ones that cancel out.

## 0.1.0

The first release.

- `glass` packs folders of logs, CSV, JSON and text into one small archive, and reads, searches and queries it without unpacking.
- The Python module `glasspack` does the same from Python.
- Linux on x86-64, with glibc 2.34 or later.
- From now on every later version reads the archives of this one.
