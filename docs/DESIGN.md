# How glasspack works

The key ideas, for people who want to change the program or know what is in an archive. Details stand as comments in the code. What must never change is in [PROMISES.md](PROMISES.md).

## The idea

A normal compressor sees a log as one long text. glasspack first separates what repeats from what changes:

    took 31 ms on web2
    took 12 ms on web1    ->    shape:  took _ ms on _    columns:  31 12 55 | web2 web1 web2
    took 55 ms on web2

Each column is stored in a compact form, and then an ordinary compressor (zstd) does the rest. The same columns answer searches and queries without unpacking everything.

## Packing

    folder -> remove repeats -> blocks -> shapes and columns -> compressor -> archive

1. **Remove repeats.** Equal files, and equal stretches of 256 bytes or more, are stored once for the whole archive.
2. **Fill blocks** of 4 to 16 MiB with files of the same kind. The content decides the kind, not the file name.
3. **Split lines** into shapes and columns. There are three ways to split: tables (CSV, TSV), JSON, and free text (logs).
4. **Store each column** in the smallest form: one value, a list of the different values, numbers, or text. Numbers can be kept as differences, or as what is left after another column. Times, ids, UUIDs and 32-bit floats have forms of their own.
5. **Keep the split only if it helps.** Samples are compressed both ways. Prose, for example, mostly goes to the compressor as it is.
6. **Check.** Every block is unpacked again and compared before it is written.

The archive has the same bytes for any number of threads. `--memory` limits what glasspack uses: it takes fewer threads if needed, or stops and names the smallest limit that works.

## Levels

| | Compressor |
|---|---|
| `--fast` | zstd 3 |
| default | zstd 9 |
| `--small` | the best of zstd 9, xz 6 and our own text coder, for each part of a block |

The text coder sorts a block by what follows each letter (Burrows-Wheeler): [TEXT-FORMAT.md](TEXT-FORMAT.md). `--backend` picks another compressor: `zstd:1` to `zstd:19`, `xz:0` to `xz:6`, `lz4`, `store`, or a command. A command runs only if it is in the user's own settings file, never because an archive names it.

## The file (format 4; format 3 can still be read)

    header | blocks | copy of the index | last blocks | index | footer

- **Index:** names, sizes, times, and which piece of which block holds each file. Listing reads only this.
- **Footer:** where the index is, the format number and a checksum.
- **Block:** begins with its recipe, a list of numbered steps. A reader undoes the steps, so new steps can come while old archives stay readable.
- **Column summaries:** each block starts with the range of numbers and the kinds of characters of its larger columns. A search uses them to skip columns.
- **Checksums** cover every block, every file and the index.
- **The copy of the index** has at least 1 MiB of data between it and the index, if the archive is that large. So one bad spot does not hit both. It is used only if the index is damaged; `glass compact` then repairs the archive.

### Rules for new versions
- The number of a released step keeps its meaning for good. A better step gets a new number.
- The seventh byte of the header must rise with every new form of the footer. It tells an old glasspack to say "update glasspack".
- Unknown is not damaged: something newer gives the error `newer`, never `damaged`.
- The index has room for extras of later versions. Each says what an old glasspack does with it: ignore it, copy it, only read the archive, or stop.

## Reading

- **`grep`** takes the fixed parts out of the pattern, looks for them in shapes and columns, and rebuilds only lines that may match.
- **`query`** opens only the columns it needs. It works on CSV, JSON, and any text with `--parse 'took {ms} ms on {host}'`.
- **`cat`, `head`, `slice`** unpack only the blocks that hold the lines.
- Threads work on blocks side by side. Results still come in one fixed order.

## Changing an archive

- **`add` and `rm`** only append: new blocks, a new index, a new footer. If they are interrupted, the state before is still there.
- **`compact`** writes a new archive beside the old one, checks it, and only then puts it in its place.
- One command at a time may change an archive. Readers are never disturbed.
- **`unpack`** works in a folder of its own (`.glass-partial`) and moves files into place at the end. It never overwrites.

## Damage

A bad block costs only the files in it. The index knows the lines of every piece, so `verify` can name the lost lines, and `unpack --partial` saves the others.

## Where to find it in `src/`

| | |
|---|---|
| `main.rs`, `screen.rs`, `out.rs` | commands and what they print |
| `scan.rs`, `chunk.rs`, `pack.rs`, `add.rs` | find files, remove repeats, write |
| `block.rs`, `transform/` | one block: shapes, columns, choice |
| `backend.rs`, `text/` | the compressors; `text/read` has no unsafe code |
| `format.rs`, `read.rs`, `walk.rs` | the file, opening it, going through blocks |
| `grep.rs`, `query/`, `schema.rs` | search and query |
| `held.rs`, `replace.rs` | has the archive the originals, for `pack --verify` and `--delete-originals`; deleting them |
| `change.rs`, `partial.rs`, `holes.rs` | `rm`, `compact`, `merge`; safe unpacking; damage |
| `plan.rs`, `mem.rs`, `crew.rs` | memory and threads |

The Python module (`python/glasspack.py`) runs the program with `--json` and reads its answer.
