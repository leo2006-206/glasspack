# Saved archives

`tests/future.rs` opens them. **They are never made again and never removed**: every later version of glasspack must read them and give back the same content. A new format or a new way to pack gets new files beside them.

- `3-*.glass`: format 3, made on 2026-12-27 by the last program that wrote it, before the first release. `4-*.glass`: format 4, what the first release writes.
- The content was made by `make.py`; all of it is invented. `NAME.txt` is what must come out: name, length and CRC-32 of each file.
- `usual`, `fast`, `small`: all files with these levels. `xz` (`xz:6`) and `store`: only `data` and `web`. `file`: one file. `grown`: `web`, then three times `add` with other levels, `rm`, and `add --force`.
- `4-damaged-*`: one bit in the list of files at the end is wrong, so the second copy is used; in `grown` that is a difference from the list before.
