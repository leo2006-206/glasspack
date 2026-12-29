# Changes

## 0.2.0

**macOS and Windows.** `glass` and the Python module run on macOS (Apple silicon and Intel) and on Windows (x86-64). An archive made on one system opens on all others; version 0.1.0 reads these archives too.

New on every system:
- `glass verify` takes several archives, or folders, and then checks all archives in them: `glass verify backup`. Each gets a line, a bad one does not stop the others, and the last line names the first three and says how many more there are. An archive that could not be looked at, for want of memory say, is told apart from a damaged one. In Python: `glasspack.verify("backup")`.
- `glass pack --verify` reads the new archive back from the disk and compares every file with its original, before the archive gets its name; a bad one never replaces a good one. Files, empty ones too, folders and links: what is something else by then, has changed, is longer or cannot be read again is named, and does not count as the same. In Python: `verify=True`.
- **Changed on Linux:** `--delete-originals` keeps a file that another program still has open to write, a log that is being written say, names it, and the exit code is 1; the others are deleted as before. 0.1.0 deleted it, and what the program wrote after that was gone. So on Windows; macOS does not tell. `--verify` names such a file too, and does not count it as the same; the exit code stays 0.
- What a program writes through a memory map, as some databases do, is noticed too if it lets go of the file while others are still compared: such files are compared a second time, and `--delete-originals` keeps them.
- On a disk that counts times in steps of 1 or 2 seconds, as sticks and cards do, `--verify`, `--delete-originals` and `verify` with a folder wait until that step is over before they compare a file that was written to a moment ago. Before, a second write in the same step was not noticed.
- `glass add` compares what comes from the standard input with the version in the archive. Before, it took the same length and time for the same content, and on a stick with steps of 2 seconds a second one within that time was left out without a word.
- `glass verify ARCHIVE FOLDER` looks at every file, folder and link once more at the end. Before, what changed after it was compared, while others still were, counted as the same.
- `--delete-originals` looks at what stands in the place of an empty file or folder too, before it deletes anything. Before, a pipe there was taken for the empty file and deleted.
- Where the new archive cannot be read from the disk itself, `--verify` and `--delete-originals` still compare, and say so. Windows does not compress new archives any more, for then it could not be done.
- A pipe in the place of an archive is an error at once, for every command. Before, they waited for it for good.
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
