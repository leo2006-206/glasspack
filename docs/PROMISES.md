# What stays the same in later versions

This holds from the first public release, 0.1.0. **What it says about archives is a promise for good.** Commands, `--json` and Python are meant to stay as they are too; if one of them must change before version 1.0, the notes of that release say so.

## Archives
- Every later version reads every archive that a released version wrote. `tests/saved` holds some, and a test opens them.
- An older version reads what it can of a newer archive, and otherwise says `newer`: update glasspack. It never calls such an archive damaged.
- `add` and `rm` leave an archive in the format it has.
- You get back: content byte for byte, name, time to the nanosecond, and the permissions rwx. Not: owner, hard links, the special bits, extended attributes.
- One flipped bit in the list of files never costs a file. A bad sector there (4 KB) does not either, in an archive over 1 MB, or in one that was not changed since `pack` or `compact` and holds more than 4 KB of packed data. In others the last changes can be lost: then an older state is read, if one is whole, and a message says that later changes are missing. An older state never passes as the present one.
- If a bad spot hits the data, only the files in that block are touched, and `verify` says which lines or bytes.
- The marks inside an archive stay: `\x89tfs` at its start, `tfs-end` and `tfs-copy`.

**Not promised:** the bytes of an archive. The same input may give other bytes with another version; within one version they do not depend on `-j`.

## Commands
- Nothing is overwritten without `--force`, and `unpack` never overwrites a file.
- `A.glass:FILE` names a file in an archive. A name wins over a pattern: `[1].txt` is the file of that name, if there is one.
- `unpack --partial` writes the good parts of `NAME` to `NAME.partial`, or if that is taken to `NAME.partial-2` and so on.
- Names of commands and options stay. Shortenings such as `--forc` are never accepted.
- Exit code 0: done. 1: nothing found, or done but not all of it. 2: failed. Other numbers come from the system: 141 when the reader of a pipe goes away, 130 after Ctrl-C.
- Regular expressions are those of the Rust crate `regex`, line by line: no look-around, no back references.
- Order: `ls` by name. `cat`, `head`, `tail` and `slice` with names: as given. `grep`, `wc`, `query` and patterns: in the order of the archive. That is the same on every run and for every `-j`, but can differ between two archives of the same files. Sort if you need an order.
- Times are compared as text: that is right if all are written the same way.

Through a pipe, without `--json`:
- `cat`, `head`, `tail` and `slice` of one file give its bytes, `ls` one name on each line, `grep` `FILE:LINE:TEXT`, `query` CSV with a header.
- Names and values come as they are. A name can hold a line break, and then takes two lines: `--json` is safe. In messages such characters are written out (`\n`, `\x1b`, `\u{202e}`).
- In a terminal the output looks different: tables, cut texts, rounded numbers, and `?` for characters that could steer the terminal or turn the direction of the text.

**Not promised:** text for people, such as tables, summaries, notes and help. For programs there is `--json`.

## `--json`
- One object on each line. Fields keep their name and meaning. New fields and new kinds of notes can come: ignore what you do not know. The order of the fields means nothing.
- On stderr a line has `error` or `note`. The words in `message`, `fix` and `note` may change; `error` does not.
- These error codes keep their meaning: `usage`, `no-file`, `no-match`, `no-column`, `where`, `pattern`, `exists`, `not-glass`, `damaged`, `unfinished`, `newer`, `busy`, `changed`, `memory`, `io`. New ones can come: treat an unknown one as a failure. For a name that is not there test for both `no-file` and `no-match`.
- `kind` is binary, text, json, csv or tsv today; csv also stands for `;` and `|`. Other words can come.
- `types` in `schema` is a list: integer, number, boolean, time, text, object, list. It is empty if no row has a value.
- From a CSV file, what JSON can write as a number is a number, everything else a text, an empty value `null`. This goes by value and not by column: `02139` is a text, `10001` a number. For one type per column use `schema`.
- `query --count-by`: the number of rows is `count`; if a column has that name, `_count`.
- Text that is not UTF-8 comes as `text_base64` and `file_base64` in place of `text` and `file`.
- `modified` is UTC, in whole seconds. More digits would be a new field.
- `verify` of a damaged archive: `lost` and `good` are lists of [first, last], both included; lines count from 1, bytes from 0. The field `lines` or `bytes`, how many the file has, tells which of the two they count. `newer` is true if a newer glasspack can read the file. `unpack --partial` adds `partial`, the name of the file with the good parts.

## Python
- The names in `glasspack.__all__` and their arguments; those after `*` by keyword. The dictionaries are the JSON of the program.
- Read `File` and `Count` by field name: fields can be added at the end. `Line` and `Match` are made to be unpacked, and stay so.
- `Error.code` is the error code above; `no-program` means that the program `glass` was not found.
