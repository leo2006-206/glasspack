# How glasspack works

For people who want to change it, or to know what is in an archive. The text coder has a description of its own: `text/FORMAT.md`.

## The idea
A compressor sees a log or a CSV as one stream of characters. `glass` first splits it into what repeats (the shape of a
line) and what varies (the values), and stores each value column in a compact typed form. An existing compressor then
gets smaller, more regular input. The same columns can answer queries without rebuilding the text.

    folder -> remove repeats -> blocks of 4 to 16 MiB -> shape transform -> backend (zstd, xz, lz4, ...) -> one .glass file

## 1. Packing
1. **Scan and sort files.** Text or not is decided from content, not the extension. Known compressed data and
   other non-text files are not looked into: they go through the backend as they are, in blocks of half the size, for they are mostly read one by one. What does not shrink is stored; xz and commands, which are slow at that, try a sample of 256 KB first. A few NUL bytes, or one long run of them, do not make a log binary; UTF-16 is not text here.
   The working folder of an `unpack` that runs or was interrupted is left out with a warning, if it has the mark (section 4). One that only has such a name, `*.glass-partial`, goes in, and that is said.
   Every stretch of a file is checked against the size and time it had when listed; if they differ, that is said and the exit code is 1.
2. **Remove repeats across the whole archive.** Identical files, and repeated stretches of 256 bytes or more, are kept
   once and referenced (4 KiB or more when the first copy is in the block being filled, where the backend finds it anyway).
   Data is compared in pieces of about 600 bytes that end on a line end when one is near.
3. **Fill blocks** with files of the same shape, in path order. The backend sets the size: 4 MiB; 16 for zstd 17-19, 8 for `--small`, xz 5-6 and commands,
   because those look back further and would otherwise lose to themselves on a tar. The archive records it for each backend.
4. **Shape transform**, per block. Each line becomes a skeleton (fixed text with slots) plus slot values:
   `took 31 ms on om2` -> skeleton `took _ ms on _`, values `31`, `om2`. The line with the names of a CSV's columns is kept apart, so that
   numbers stay numbers; also if names are dates, numbers or empty, which the three lines after it tell (a number where the first line has none, or decimals under a whole number). That is only about packing: what `query` takes for names is decided when it reads. Three splitters find the slots: delimited (CSV/TSV), JSON (keys stay in the skeleton), and free text (logs). Rare lines are kept as they are.
   A column is a constant, numbers, a dictionary or text. As numbers count: integers and decimals, digits of fixed width, digits in a fixed
   text (`05.123456`, `2026-12-23 04:59`), and decimals of varying length (`1.5`, `1.25`) with a short list of rows that do not follow.
   Numbers are stored in the form with the smallest estimated size: as they are, distance from the smallest, differences, differences of
   differences, a common factor taken out, or a list of the different values. The estimate counts how often each byte occurs; nothing is
   compressed on trial. Varying decimals must also beat the dictionary or text.
   A number column may instead be stored as what is left after one to three other columns of the same lines, each times a power of ten
   (`done_us` = `free_us` + 1000 x `net_ms`). They are found on a sample of 128 to 512 rows, a quarter of the column, among the 64 number columns around it, by the covariance of every pair: so a wide
   table costs little more per column than a narrow one, and the limit is on work, never on time. They are used only if the estimate is at least 20% smaller, because
   the estimate does not see repeats. No circles, and opening one column opens at most six. Such columns have a stream of their own from 8 KiB on.
   With zstd and `--small` the streams of a block are ordered by content (block step 2): the first one holds the shapes and the columns that are one value or a list of values, then come one for all small number columns, one for all text
   columns, and one for each large number column. The text is compressed with the first stream as context, and zstd looks for places where the content changes (`splitAfterSequences`) in all streams but the text, where that
   takes long and brings little. Other backends cannot use a context: they keep step 1, where every column under 32 KiB lies in the first stream and each larger one is alone. Both steps can be read.
   JSON and tables are transformed only if the sample says at least 2% smaller: less would read slower for nothing.
   A block that would be plain without the columns of ids, times and 32-bit numbers below is transformed only if they make it at least 5% smaller: the sample says so, and below 6% the whole block has to show it. `--small` is an exception: there a plain block takes longer to read.
   A log can look like a table (`time|part|7|text with numbers in it`). So a table of which a quarter or more is text is also split as a log, on the sample, and stays so if that is at least 10% smaller there: not for less, because a query reads
   columns faster than lines. The block keeps its class, so commands treat the file as the same table as before. If the log way fails on the whole block, it is split as a table.
5. **Choose, then compress.** Four slices of 64 KiB are compressed both ways; near a tie the whole block is, and so is a table with fewer than 512 lines in the slices where these say no: too few values for each
   column to tell. `--fast` and lz4 leave out this and the try as a log, which would cost them 15 to 75% more time on such files. The transform is used only if
   it wins, so unstructured text falls back to the plain backend. With `--small` both forms are
   packed in full, and the smaller one stays; the slices only tell whether a table is a log. Every block is decoded and compared before it is written.
   **Columns of the block** (block steps 3 and 4). Values with a look of their own go from all shapes of lines into one column, in the order of the lines, so that a value is stored as its
   step from the line before, whatever that looks like. The slots only say which column it is (column step 36). Blocks whose lines are not alike enough to be split
   can still be kept as whole lines with such values cut out (steps 5 and 6: these have no columns to look at, and readers put them together at once). In a whole line the byte 1 and a letter stand for a value. A sample decides, as for splitting;
   blocks with fewer than one such value in 128 lines are stored as before, byte for byte. The columns stand behind the whole lines in the first stream: their number, and for each its rows and its head as for any column. Such values are:
   - ids of hexadecimal digits, with or without the dashes of a UUID (33): each different one once, as bytes, in a table that is the block's last stream; the column says which one. Also in ordinary columns, with fixed text around them;
   - 32-bit numbers that a program printed with 64 bits (35): as those bits, or as short decimals if all have one. Only if printing gives the same text again, which is done with whole numbers only; also in ordinary columns.
     The text is the shortest one that names the number among those of 64 bits, in one of two styles: 0, as Python prints it (`1.0`, `1e-05`; an exponent of at least two digits below 0.0001 and from 10^16 on), or 1, as
     JavaScript does (`1`, `0.00001`; an exponent below 0.000001 and from 10^21 on). A column begins with the style and the number of decimals; there 255 means that the bits follow, as a number that rises with the value;
   - times (34), as seconds, with a text that says how they look;
   - the number of a process, `sshd[24200]:`, one column for each name, if it changes there less often than in the columns of its lines.
   Ids and processes may be stored as steps from the largest number so far (number form 7). For the first row that is the first number less one, which stands before the steps.
   **Letters instead of codes** (block step 7). In a JSON block `\u0439` becomes the letter itself before anything else is done, if that makes its text at least 10% shorter; pairs become one letter. It is the
   only step that may stand before another one; its parameters are the length of that text and whether the hex digits are capitals. Other codes (below U+0080, half a pair, digits in the other case) stay as they are, and a raw letter
   or a byte that is no UTF-8 gets the byte 2 in front, so any line can be turned back alone. `grep` looks in the text with letters for what must be there of a literal without what could be the end of a code,
   and turns back only the lines that may match, or the block if it has no columns. Up to 256 KiB a block is packed both ways.

### Core and memory limits
    glass pack DIR --threads 8 --memory 2G
- `--threads N`: most worker threads at once. Default: all cores, but at most 16 for packing with a light backend (zstd to level 12, lz4, store), where more only wait
  for each other, and at most 16 for reading unless the backend is xz, `small` or a command: each thread first fills buffers of its own. Twice as much work as threads is kept in memory if the limit allows.
  The archive is byte-identical for any N.
- A packing thread that finds no task helps with a block that another one is packing (`crew.rs`): with its streams, the longest first (with `--small` the plain form is one more of them), and in tables with more than 64 columns with the groups of
  columns that are searched for links together. The work is cut the same way for any number of threads, so the bytes stay the same. This is what makes folders of one or a few blocks fast. A thread that
  has not packed a block itself gives its buffers back after helping, so a single log takes about 10 MB more, not 50.
- While packing, buffers get large pages (2 MiB), but only where they get filled: lists with room for the worst case, and the last part of a buffer, have small ones. Otherwise 16 threads took 40% more memory.
- `--memory SIZE`: a ceiling on the memory glasspack itself uses. Default: a quarter of RAM. It covers read buffers, the repeat
  table, the file index and every worker's backend memory, which each backend must report for its level.
- To fit, glasspack first uses fewer threads, then a smaller repeat table (which may cost some ratio). It prints what it chose, e.g.
  `using 5 of 8 threads to stay under 2G`. If even one thread cannot fit, it stops at once and names the smallest limit
  that works.
- Files of any size are streamed, and a line longer than a block is stored in plain pieces, so one odd file cannot
  break the limit. Of a block with very many columns and few lines of each kind, only the columns of one kind of line are in memory at a time.
- The same two options work on `add`, `rm`, `compact`, `merge`, `unpack`, `verify`, `grep` and `query`. Both, and the backend, can be set in the config file.
- Limits of the promise: a `cmd:` backend is a separate program, so its memory is not counted; neither is the
  operating system's file cache.

## 2. Levels and backends
**Levels** are what most people need. At most one of `--fast`, `--small` and `--backend` can be typed, for `pack` and `add`:

| | is | size | packing | reading |
|---|---|---|---|---|
| `--fast` | `zstd:3` | 112 | two thirds | the same |
| nothing | `zstd:9` | 100 | 1 | 1 |
| `--small` | `small` | 78 | 10 to 15 times | one small file 0.13 s instead of 0.01, a search 10 times, unpacking 2 to 3 times |

(The public files, 112 MB in 21,504 files.) `zstd:1` is hardly faster than `zstd:3` and larger, zstd above 9 is larger than xz at every step: so there is no fourth level.

**`small`**: blocks of 8 MiB. Every stream, and the block as it is, goes through zstd 9 and our own text coder; through xz 6 only if the text coder is less than 20% smaller than zstd (xz takes ten times as long, and does not win where the
text coder is that far ahead); the smallest stays, or the bytes as they are. A stream of 256 KiB or more that zstd cannot shorten by 1/64 is noise, and the others are not asked. Mostly text goes to the text coder, columns and what repeats
almost everything to xz. xz and the text coder never work at the same time in one thread, so the larger of the two counts for `--memory`: about 110 MB for packing, 64 for reading.

**The text coder** (`text/`) sorts a block by what follows each letter (Burrows-Wheeler) and codes the runs. Format: `text/FORMAT.md`. Its reader, `text/reader`, has no unsafe code and needs no library; the packer, `text/packer`, calls libsais for the
sorting, its only library. In glasspack only `text.rs` knows it: another text coder would take that place with a new number, and the old one could still be read.

A backend is two functions, compress and decompress, plus a name, a level and a block size (`backend.rs`). Built in: `zstd:1` to `zstd:19` (default 9),
`xz:0` to `xz:6` (raw LZMA2; higher levels of both only look back further than a block, and make archives larger than a plain tar would be), `lz4` (its fast mode only), `store`, and `small`, which chooses among several. The index is always packed with zstd, so listing is fast for every backend.
A user can also name any command that compresses stdin to stdout, e.g. `--backend 'cmd:brotli -q 9'`. Its text goes in the archive, but what runs
is what stands in the user's own config (`~/.config/glasspack/config.toml`), looked up by the exact text, never because an archive says so:

    threads = 8
    memory = "2G"
    backend = "small"
    [commands]
    "brotli -q 9" = "brotli -d"

A command is started once for every stream, so it suits large data; it runs without a shell.

## 3. The file
    header | blocks | copy of the index | last blocks | index | footer          (format 4)
- **Which format**: the footer says it, under the checksum of the index; the seventh byte of the header says it too, for `file` and for whoever opens a cut archive. A damaged header harms nothing. This glasspack writes format 4 and reads 3 and 4.
  `add` and `rm` leave an archive of format 3 at 3; `compact` and `merge` write 4. A higher number is the error `newer` ("update glasspack"), a lower one `format`.
  **Rule for later versions:** the seventh byte of the header must rise with every new form of the footer, for an old glasspack that does not recognise the footer has only that byte to say "update glasspack".
- **The footer** (56 bytes): place, length and unpacked length of the index; where its copy ends; the length of the copy if it is a difference; the format; three zeros, which must be zero in format 4; a checksum over the index and these numbers; the mark `tfs-end\n`. The copy ends with the same numbers and `tfs-copy`.
- **The second copy of the index** stands before the last blocks, at least 1 MiB of them, or all if there are fewer: so the data keeps the two apart, and no run of bad bytes shorter than that hits both. `pack`, `compact` and `merge` move the last blocks to make room for it.
  `add` and `rm` write only the difference from the index before (60 to 200 bytes, zstd with that index as its dictionary), then the new blocks, the index and the footer; in archives over 1 MiB zeros fill the gap between the two up to 8 KB. An index over 16 MiB gets a whole copy.
  The place of a block is told as the distance from the end of the one before it in the list, without the copy: else the length of the copy would depend on what is in it.
- **When the copy counts**: only if the index or footer at the end is damaged, its own checksum is right, and the file has exactly the length that it names. So it never shows an older state as the present one. Reading then works, with a note; `verify` ends with 2; what would change the archive refuses,
  until `compact A.glass` has repaired it: it reads everything first, also the blocks that no file uses, and only if all is good does it write a sound archive beside the old one, check it and put it in its place, with a note. The same if only the copy, the header or the last bytes are damaged.
  If a block is damaged or unknown, or the end is not complete, nothing is changed. `compact A.glass -o NEW.glass` leaves the damaged archive as it is, for a disk that fails; it needs only the blocks that files use.
  Before `compact` in place throws blocks away that no file uses, it checks their checksums: a damaged one may be what is left of a removed file, and its good lines would be gone without a word. Then nothing is changed, and `-o` is named. `rm` itself reads no block; its help says so.
- **If neither the present index nor its copy is whole**: the last state before of which the index or the copy is whole, found from the back, counts like the one before an interrupted add: "not complete", later changes are missing, exit 1 or 2, and nothing changes it without `--drop-unfinished`. So one bad sector at the end of a small archive, where the new index, its copy and the end before lie side by side, does not cost everything. After `--drop-unfinished` the next copy is a whole one, for there is no index to take the difference from.
  Only bytes that changed (a wrong checksum) let the search go on. All that is tried reads no more than twice the length of the file, so a file full of false marks is refused at once. Right checksums around nonsense end it.
- **Extras**: the 17th stream of the index holds parts of later versions: number, mark, length, bytes; numbers rise, at most 1 MiB in all. They are looked at before anything else is interpreted. The mark says what a glasspack does that does not know the number:
  0 *help*: reads on, and leaves it out of what it writes; 1 *keep*: copies it (`merge`: if all that have it have the same, else a note); 2 *read only*: does not change the archive; 3 and above *needed*: does not read it. The last two are the error `newer`.
  What speaks of blocks, places or numbers of files must never have mark 1. Numbers 1 to 127 are for releases, from 128 for trials, none is used twice. **None is given out yet.** `verify` and `info` say that there are unknown ones.
- **Unknown is not damaged**: a format, extra, step, kind of file, compressor or block size above those known is `newer`. If it concerns single blocks, only their files are lost to `unpack`. Every stream of the index must be used up, else it is damage.
- The index holds paths, sizes, times, the pieces of each file with the line of the block each starts in, and per block its place, class and backend.
  The backends stand in a list, each with its block size: so one archive can hold blocks of several (`merge`, `add --backend`). Class and backend share one byte per block, so a single backend costs nothing.
  It costs about 15-25 bytes per file, less than tar headers do.
- In a block of `small` every packed stream begins with one byte, its coder: 1 zstd, 2 xz, 3 our text coder. An unknown number is the error "update glasspack", not damage; an early test version says that it does not know the backend `small`.
  Blocks of all other backends have no such byte, so their archives are as before.
- Large number columns are compressed separately inside a block, and all text columns together (with zstd and `small`; otherwise each large one alone), so a query reads only the streams it needs.
- **Adding files** appends a copy, blocks, a new index and a new footer. Nothing is edited in place.
  The blocks and the index are on the disk before the footer is written. A file that does not end in a footer had an add interrupted: readers
  look backwards for the last one that fits its place, and say so. `add` and `rm` refuse such an archive (`unfinished`), for a copy cut short looks the same, and going on would throw away its end; the message names the files that were in it, if the copy tells them.
  With `--drop-unfinished` they cut it off and go on; `compact --drop-unfinished` does only that, in place or with `-o`: in place it reads everything first, as for a repair, and a damaged block stops it. `unpack` gives back the older state and ends with 1. If that footer is there but its index does not fit `--memory`, it is an error:
  an older list is never taken for that. If it is damaged, and its copy too, see section 3.
  A file that is stored as it is may hold bytes that look like a footer made for just that place: `add` looks for them in what it writes and puts a few zeros before the block, so that they fit no more (`apart` in `format.rs`). `verify` calls an unfinished end an error.
- **The backend of an `add`** is the one that most bytes of the archive have, or that of `--backend`; the blocks that are there stay as they are.
- **A file that changed** (size, time or permissions) gets a new entry, unless it could not be read whole or was rewritten meanwhile: then nothing is changed. The old one is dropped and its bytes stay behind (`info` counts them). A new piece that does not follow the
  one before it in its class, as happens after a dropped file, carries its place.
- **Repeats across adds** are found by reading back up to 1 GiB of the archive (or four times what is added): first the files being replaced, then the newest.
- Checksums cover every block, every file and the index.

- **Recipes.** Each block lists the numbered steps that built it, and one decoder runs any list. Once a
  number is released it never changes its meaning, so new transforms can be added while old archives stay readable. Experimental steps have their own number range, which release builds refuse to write.
- **Column summaries.** For every column with a stream of its own, and every text column of 256 bytes or more in a shared one, in the block's first stream: which of 16 kinds of characters
  occur, the longest value, and the number range. A search opens the first stream of every block, which is small, and rules out columns there.

## 4. Reading and querying
| Command | Does |
|---|---|
| `glass pack INPUT...` | a folder gives `DIR.glass` beside it, a file `app.log.glass`; several inputs, or `-` for stdin with `--name`, need `-o`; the originals are not touched without `--delete-originals`; `--exclude PATTERN`, as often as needed, leaves out |
| `glass add A.glass PATH...` (`append`) | appends; a path goes in under its last name, `DIR/.` means what is in DIR, `--at FOLDER` puts it deeper; unchanged files are skipped, changed ones need `--force`; `--exclude` as for `pack` |
| `glass rm A.glass FILE...` (`remove`) | takes files, folders or patterns off the list; the bytes stay until `compact`; `--dry-run` only lists them |
| `glass compact A.glass [-o B.glass]` | writes the archive anew without what no file uses, and joins the small blocks of many adds; `--drop-unfinished` also gives up an end that is not complete |
| `glass merge A.glass B.glass... -o C.glass` | joins archives, also of different backends, by copying blocks; `--on-conflict error`, `keep-first`, `keep-last`; `--prefix DIR` once for each input |
| `glass ls A.glass [GLOB]` | lists from the index only |
| `glass cat A.glass PATH... [--lines 100:200]` | exact bytes, for pipes; decodes only the blocks involved, each once if many files share it; patterns like `'*.log'` too |
| `glass head`, `tail`, `slice A.glass PATH... -L 100:200` | the first, last or any lines, exact bytes; several files under `==> NAME <==` as in GNU head and tail |
| `glass wc A.glass [PATH...]` | lines, words, bytes as GNU wc counts them in a UTF-8 locale; `--fast`: lines and bytes from the index |
| `glass grep PATTERN A.glass [GLOB]` | parallel search; `-h` leaves out the names of the files |
| `glass query A.glass GLOB --where 'status >= 500' --select path,ms` | filters and selects on CSV and JSON; on any text with `--parse 'took {ms} ms on {host}'`, which prints the named parts (`--select _text`: the line), and where a part is one word, or all between quotes or brackets (`[{time}] "{request}"`), never past the closing sign; `--sort 'ms desc'`, `--count-by host` |
| `glass schema A.glass GLOB` | files alike together: columns, types, examples; for text the shapes of its lines, as `--parse` takes them. It looks at the first 256 KB of a file, however it is cut into pieces, so every level gives the same answer; a longer JSON value is looked at once more |
| `glass unpack`, `glass verify`, `glass info` | restore, check, report sizes; `verify A.glass DIR` also compares the folder with the archive |

- **A file in an archive** is `A.glass FILE` or `A.glass:FILE`: first an archive with exactly that whole name, then the longest part up to a `.glass:` that is a file. An archive with one file needs no name in `cat`, `head`, `tail`, `slice`, `wc`.
- **A name wins over a pattern**, in every command: `t.csv` is the file at the top if there is one, or the folder with all that is in it; only what is no name from the top is a pattern, and one without a slash then fits in every folder.
  `**/t.csv` takes every file of that name. A name need not be UTF-8, a pattern must be. An empty one is an error: it comes from a variable of the shell that is not set.
- **`--exclude`** (`names.rs`) means names as they would be in the archive, with the rules above; a slash at the end means folders only, as for `rm`. Whether a pattern is a name is decided before the scan, by looking whether that is there.
  A folder that is left out is walked only to count its files; nothing in it is opened, and nothing about it is a warning. If a name was taken for that of the one at the top and others of that name went in, a note says so.
  A pattern that fits nothing is a note; with `--delete-originals` an error before anything is written, for what it was meant to spare would go. What is left out stays on the disk, also if it came in under another name through another input (`twins` in `replace.rs`).
  The standard input is refused if a pattern fits it, before it is read. `add` leaves alone what the archive has already.
- **Files as archives** (`pack` with anything but one folder) go in with the code of `add`. The archive holds no permissions of a folder then, and gives nobody more than each input does. `unpack app.log.glass` with only `app.log` in it, at the top, gives back
  the file, in the current folder, never over something. A single link to a file is refused: an archive of a link helps nobody. The archive must not be one of its inputs, also with `--force`.
- **Stdin** is copied to a nameless file on the disk of the archive and packed from there: so memory does not depend on its length, and the bytes are those that a file with the same content, time and permissions gives. It needs that much disk meanwhile. It is read before `add` takes the lock. A closed one is an error: Rust opens `/dev/null` in its place, so `main.rs` looks before Rust begins (`EARLY`).
  A read error gives no archive; that the program before the pipe failed cannot be seen. If stdin is a file, its time and permissions are kept, else it is of now.
- **`head`, `tail`, `slice`, `cat --lines`** of many files go through `walk` with only the pieces that hold the lines. Whether the last line has an end is known from the index. One file is read by `Lines`, which remembers where it stopped: context of many matches (`grep -C`) costs no new count from the start of the block.
- **`wc`**: words are counted per piece, with the open ends joined after, also a character that the edge cuts. As in GNU `wc` 9.4 with C.UTF-8, 18 characters beyond ASCII separate words (no-break spaces among them); control characters and bytes that are not UTF-8 neither separate nor count.
  Characters that Unicode has not given out count as seen (GNU: not), but for the empty planes 4 to 13.
- **grep**: from the pattern come literals of which every match has at least one. They are looked for in skeletons and in the columns whose
  summary allows them; skeletons where one could run over an edge between fixed text and value count as possible. Only possible lines are
  rebuilt and given to the expression. Without such a literal, or if most lines are possible, the whole block is rebuilt. Same answers as ripgrep.
  A byte order mark at the start of a file is no part of its first line, for `grep`, `query` and `schema` (as for ripgrep); `cat` gives it back. A second mark is text.
- **query**: filters on typed columns (a number range may decide a column unopened) and rebuilds only matching rows. Lines with quotes or an odd
  shape are read as text; from a record that goes on over several lines, the file is read as a stream. Nulls as in SQL, but `= ''` finds empty and missing values. With `<` and `>` a number in quotes is a number.
  Numbers are compared exactly, however long. Words that JSON does not know but programs write, such as `NaN`, are values inside a record; `--json` prints them as strings, and always one record on one line.
  The separator of a table is the one its first line shows; if several stand there, the one that is as frequent in the lines after it. The names of the columns may go on over several lines.
  Text after a closing quote belongs to the value, as in Python's csv: `"6"" pipe" long` is `6" pipe long`. White space there is left out.
  Columns are not compared with each other: `used < total` is an error if `total` is a column, `=` gives a note. Values such as `9,50`, `1,234.50` or `$5` are text; a note says so where a condition or `--sort` wants numbers.
  A result as JSON repeats all names in every row. When the rows of a job take more than 16 MB, the rest are kept as their lines, and made when they are printed (`Rows::put_off`, `Late`): so a wide table stays within `--memory`.
  `--parse` looks at a line without the CR of Windows files first, and with it only if the expression does not fit then.
- **What `query` prints**: without `--format` whole rows as they stand, each table under its own header; chosen columns, and the named parts of `--parse`, as CSV. `--format csv` is one CSV: always commas (a file that has them keeps its lines, others are written anew, also rows with too many or too few values), one header, `c1,c2,...` if the file has none,
  and an error if the files have different columns, before anything is printed. No row: exit code 1, as `grep`; rows that `--skip` left out count as found.
- **Sorting and counting**: workers send each row's sort value along; one thread keeps the rows that will be printed (at most twice as many), or a table of values with their counts. They may take a
  quarter of `--memory`; more is an error, never a partial answer; without `-m`, `--sort` has to keep every row. Order: numbers by value, then text by bytes, then no value, in both directions; equal rows in archive order.
- **`verify A.glass DIR`** checks every checksum, and that the index is right about the number of lines, and compares every file byte for byte in the same pass. Time and permissions are only counted. What cannot be read is listed as that, not as missing.
- **`unpack` of a damaged archive** restores every file whose blocks and checksum are right; what was written of the others is deleted in the working folder, before anything gets its place. It says how many are lost and names three (`--json`: all of them), exit code 1.
  If no file is good nothing is written, exit code 2. Every other command stops at damage, `--delete-originals` among them.
- **What is lost of a file** (`holes.rs`): the index knows the lines of every piece, so a bad block tells which lines are gone: numbers of lines for text, of bytes for other files. A line that is only partly in a bad block is lost whole. `verify` and `unpack` name them, and a command that reads good ones.
  `unpack --partial` also writes the good parts, as `NAME.partial` (or `.partial-2`, if that is taken): whole lines of text, in order and without marks; of other files everything at its place, with zeros between. It ends with 1. A file whose blocks are right but not its own checksum is lost whole.
- **`unpack -o DIR` where DIR has files**: first every name is looked up, and one that is taken stops it; a link in place of a folder is never followed. Then all is unpacked and checked in `DIR/.glass-partial/files` and
  moved to its place with renames that cannot overwrite; if one fails, the ones before are moved back. Without `-o` a folder that is there and has something in it is refused; an empty one is used as it is and keeps its owner and permissions.
  Every file is made new: names that are one name on this disk (upper and lower case) are an error, and nothing is unpacked.
- **The working folder** (`partial.rs`) is `DIR/.glass-partial`, or `NAME.glass-partial` beside a new folder NAME. Beside `files/` it holds `glass-unpack.txt`, which names the folder's own inode: that, the owner and a free lock prove a left-over of ours, and only then are
  `files/` and that text deleted, and the folder if nothing else is in it. A folder of that name without the proof (the user's, a copy, or left by an older build) stays, and `.glass-partial-2` is used. It is made under another name, locked and marked, and then renamed: so a second
  `unpack` into the same place always sees the first, and stops ("busy"). A kill leaves a folder too many at most; but in the moment when finished files are moved into a folder that is there, some of them stay in their place.
- **Help after a mistake**: `fix:` says it in words, `run:` (JSON: `"run"`) is the command that was typed with the mistake corrected. It is made from the words of the command line, and shown
  only if the parser takes it; never for `rm`, `--force` or `--delete-originals`. Names are suggested within one or two letters, so that no reading word leads to `remove`. This costs time only after a failure.
- **In a terminal** (`screen.rs`): words are wrapped at the width of the window, at most about 100 columns; result, facts, what to do next, and error, `fix:`, `run:` are apart by an empty line; notes wait for the
  result; the output ends with a line end and an empty line. `query` prints a table that fits (`query/table.rs`), `ls -l` and `wc` have names over their columns. Standard output and error are judged each for itself.
  In a pipe or a file, and with `--json`, `--format csv` and `--format jsonl`, `screen.rs` changes no byte. Bold only marks words that are there anyway; `NO_COLOR` and `TERM=dumb` switch it off.
- **Folders and short forms**: `cat`, `head`, `tail`, `slice` and `wc` take a folder as `folder/**`; the name of a file comes first. The Python functions for one file refuse a folder (`--one`, hidden).
  `head -5`, `tail -5`, `wc -l` as in GNU; `-L -100:0` is the last 100. `slice` and `cat --lines` end with 1 if no file has such a line. Examples: `src/examples.txt`, shown by `--examples`; a test runs all of them.
- **No silent gaps**: a name or pattern that matches no file is an error, also beside others that match. Notes on stderr count the lines `--parse` does not fit,
  the files without a column that is used, rows with values behind the last named column, records that could not be read, values for which a table has no name (`--json`), and the shapes `schema` does not show.
- **Order**: results come in archive order, the same for any number of threads: what was packed at once by extension, then path; what a later `add` brought comes after it, until everything is packed again. A block's work is cut into jobs of pieces
  that come close together in the output, so results are kept only briefly. An error keeps its place in that order: what comes before it is printed, and the first one is told. `cat` of several files works
  the same way; if the memory limit is too small for that, one file after another.
- **No limit unless asked for**: `grep` and `query` give every result, and lines whole. `-m N` stops after N of the whole search, not of each file as in GNU grep, and says how to continue; `--skip N` leaves the first ones out; `--width N` shortens lines. `--all` is accepted for old scripts and does nothing.
  A line longer than an eighth of `--memory` is searched and printed only so far, marked with the bytes that are missing; as JSON from `cat`, `head`, `tail`, `slice` it is an error.
  A slow reader makes the workers wait, so results do not pile up.
- **`--avg`, `--std`, `--percentile`** (`query/stats.rs`) are made as `--count-by` is: each row carries its values along, one thread puts them together; without `--count-by` all rows are one group, and there is always one row. Percentiles as NumPy's default, the deviation with n - 1 as pandas, in 64-bit floats.
  Percentiles keep every value, 8 bytes each, within the quarter of `--memory` that `--count-by` has. What is no number (`inf` and `nan` among it, which are text here) is left out and counted in a note.
- **The settings file** may hold names that this glasspack does not know: a note, and it goes on. A wrong value of a known one is an error.
- **`query --format table`**: made from the CSV cells of the workers. The first 1,000 rows (at most 4 MiB) give the widths, up to 60 characters; the others come as they are found, and a longer value only moves the rest of its row. Every value stands there as in the file. Rows of JSON need `--select`, for they have no fixed columns; so also with `--format csv`.
- **`--progress bar|lines|off`** (`progress.rs`) for `pack`, `add` and `unpack`: from the third second on, on stderr, a bar in a terminal, else a line every 5 seconds or more. The threads add bytes to one counter, another thread prints; if nobody reads that, the work goes on. With `--json` only if asked for, as records. `--delete-originals` shows its comparison too.
- **For agents and scripts**: `--json` on every command, one record per line (`wc`: the total has `files` where the others have `file`). Errors have a fixed code (`PROMISES.md` lists those that programs can count on) and a suggested fix. In a message for people the control characters of names are written out (`\n`, `\x1b`), so no name can make a line such as `run:`. `glass help --all` prints one page.
- **Python** (`python/glasspack.py`, one file, only the standard library): every command as a function that runs the program with `--json` (`cat` without) and reads its answer from a pipe, results one by one.
  Many records are turned into Python at a time, as many as are there: three to four times as fast as line by line. A run ends when its loop is left, on an exception or Ctrl-C, with `close()`, and when Python ends; never just fewer results: those of a closed archive or a killed program are an error.
  A name with `*` or `[` that is not in the archive would be a pattern for the program; where one file is meant the module asks for the name first, with a shared lock until the answer begins.
  `a.verify()`, `a.add()` and `a.unpack()` are the functions of these names; `close()` ends a `verify`, but not the other two, which are changing something. Numbers: `int` of any length, `float`, or `Decimal` where a float would lose digits. What the program says on stderr is an exception (`glasspack.Error`) or a warning (`glasspack.Note`).
- **The wheel** (`pyproject.toml`, `python/backend.py`): the module, and the program without debug information as a script, so both land where that installation keeps such things. The module takes the program that the list of installed files (`RECORD`) names, if its size is right; another `glass`
  on the PATH is never used instead. Without a wheel it is `$GLASS`, then an executable `glass` in the folder of `glasspack.py`, then the PATH; never the current folder. The version comes from `Cargo.toml`. The platform is the newest glibc version that `readelf` finds the program to need, those marked `WEAK` left out: they are looked for when it runs, and may be missing.
- **`--delete-originals`** (pack, add): the archive is read back from the disk and every original compared with it byte for byte; only if all are equal are they deleted.
  A folder is first renamed to `DIR.glass-deleting`, so that an interrupted run cannot be mistaken for a folder with few files; not if `--exclude` left something out, for that is to stay where it is all the time, and the folder with it. What changed meanwhile is kept,
  as is everything if the archive's name leads to another file by then. Hard links come back as separate copies, which is said.
  What the archive cannot bring back is kept, with the reason: special permission bits, extended attributes, access lists, and an owner or group that would not come back. The last is tried and not computed:
  a new file is made where `unpack` would work (beside a folder that goes, inside one that stays), and its owner and group are compared. So a group that comes from a setgid folder is no reason to keep a file, and root keeps the files of others.
- **Permissions**: the archive gives nobody more than the packed folder does (700 -> 600), but its owner can always read and write it. The folder's own permissions are
  kept too, and `unpack` gives them to a folder it creates. `add` leaves the archive's permissions as they are.
  After an interrupted run glasspack advises to rename it back and to let `glass add ARCHIVE DIR/. --delete-originals` compare and finish.
- **`pack --force`** replaces an archive, also a damaged one (it begins or ends like one), or an empty file, and nothing else: no other file, no link, no device; it looks before the work and again at the end. A note names the files that only the old one held (also `merge --force`), and says so if the old one could not be read or had an unfinished end.
  It does not replace an archive that has files which cannot be read now, nor one of which nobody can tell.
- **Options that would count for nothing beside others are refused** (exit code 2, before any work; the list `IDLE` in `main.rs`): `-m`, `--skip`, `--width` beside `grep -c`; `--width`, `-h` beside `-l`; `-C` beside both `-A` and `-B`; `-m`, `--skip` beside `query --count`;
  `--header` beside `--parse`. Only what is typed counts, not a setting.
  Also refused: `--name` without `-`, `--delete-originals` with `-`, `--json` or `--count` beside `--format table` or `csv`.

### Changing an archive (`change.rs`)
- **One at a time.** `add`, `rm` and `compact` lock the archive, wait 0.2 s at most, else it is an error ("busy"). After the lock they look whether the name still leads to the file they opened, for a `compact` may have swapped it, and if not they open the new one.
  `merge` holds a shared lock on every input. Readers take no lock: what they opened stays whole, for bytes in it are never changed, and after a swap they go on with the old file.
- **`rm`** appends an index without the entries, as `add` does. A name is taken from the top (`src` is `src`, not `lib/src`); a pattern without `/` looks in every folder, as elsewhere, and one that begins with `/` or `./` only at the top; with `/` at the end both mean folders only. All names are looked up before anything is written.
- **What is unused** is decided by stretches of blocks and not by files: a repeat that another file refers to stays. `rm` and `info` give the unused bytes as an estimate, by the share of each block, and with them the lists of files that no longer count.
- **`compact`** copies a block that is used as a whole. Of others it keeps the used stretches, joined with those of small neighbours (under half a block) of the same class and backend, and packs them again.
  If the result is not smaller than the blocks it comes from, those are copied as they are. The end of a stretch that was kept counts as the end of a line for the transform, as the end of a file does. It does not look for repeats again: so a fresh `pack` can be smaller, or a little larger.
  It writes a file beside the archive, reads that back, compares every entry and every checksum with the old list, and only then renames it over the archive, still under the lock. Permissions, owner, access list and extended attributes go along;
  a link to the archive is followed; that other hard links keep the old one is said. A damaged or unfinished archive is an error; so is one with unsafe or repeated names.
  The new file has no name until it is complete. Then it gets one beside the archive (`A.glass.partial-123`), and is renamed: two system calls, for Linux has no single one that replaces. A child process does both, in a process group of its own, so that killing `compact` does not fall between them.
  A file that is left anyway (that child killed, a power cut) has a mark: an extended attribute with its inode, size, time and name. The next `compact` in place deletes it only if all of that is right and the owner is the same; anything else with such a name stays, and a file is named in a note.
  Checksums of blocks and of the list are looked at, not those of whole files, for that would mean unpacking everything: `verify` does it.
- **`merge`** copies blocks and numbers them anew. Files of the same name are the same if they consist of the same stretches of equal blocks, or byte for byte; both archives are read once, side by side. A file and a folder of one name are always an error, whatever `--on-conflict` says.
  With `keep-first` and `keep-last` nothing is compared. Files with the same content under other names, from 256 bytes on, are kept once: size and checksum find them, a comparison of bytes decides (left out if `--memory` is too small for it). A block that no file needs any more is left out; one that is needed in part is copied whole, until `compact`.
  The new archive gives nobody more than each input does. Commands (`cmd:`) are not run: their text goes along, and files of one name that only they could unpack for a comparison count as different.
- **Threads** pack in any order and write in one, so the bytes do not depend on `-j`.

## 5. Limits
- **Per core, glasspack is slower than zstd alone** at packing and unpacking most data. It makes up for that by using many cores.
- With fast backends (lz4, `--fast`) the transform is the slowest part of packing.
- Source code, prose and small config files gain little over zstd.
- Files that are not packed are faster to search, with a tool such as ripgrep.
