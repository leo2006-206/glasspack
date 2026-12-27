# Help

First aid: when a command fails, read the line that begins with `fix:`. If there is a line `run:`, it is your command with the mistake corrected.

| | |
|---|---|
| `glass help` | all commands |
| `glass help grep` | one command with its options |
| `glass grep --examples` | examples to copy |
| `glass help agents` | one page for AI agents |

**On this page:** [recipes](#recipes) · [install problems](#install-problems) · [packing](#packing) · [searching](#searching) · [querying tables](#querying-tables) · [damaged archives](#damaged-archives) · [report a problem](#report-a-problem)

## Recipes

**Put old logs away, and delete them only after a check**
```bash
glass pack logs --delete-originals
```
Every original is compared with the archive before it is deleted.

**Add new files every day**
```bash
glass add logs.glass logs/.
```
Files that are already in the archive are skipped. For files that have changed since, add `--force`. After many adds, `glass compact logs.glass` makes the archive smaller.

**Find an error in old logs**
```bash
glass grep -c ERROR logs.glass
glass grep ERROR logs.glass app.log -C 3 -m 5
```
The first line counts for each file. The second shows five places in one file, with three lines around each.

**Search the transcripts of AI agents**
```bash
glass schema chats.glass
glass query chats.glass '*.jsonl' --where "role = 'user'" --select _file,_line,text -m 20
```
`schema` shows which columns there are. Tell your agent to read `glass help agents` first.

**Load only some rows into pandas**
```python
import glasspack
a = glasspack.open("runs.glass")
df = a.query("*.csv", where="loss < 0.1", select="step, loss").pandas()
```

**Ask questions about plain log lines**
```bash
glass query logs.glass app.log --parse 'took {ms} ms on {host}' --count-by host --avg ms
```

**One archive for the week**
```bash
glass merge mon.glass tue.glass -o week.glass
```

**The smallest archive, for things you rarely open**
```bash
glass pack logs --small
```

## Install problems

**`pip` finds no matching version.** There are ready packages only for Linux on x86-64 with glibc 2.34 or later, and Python 3.10 or later. Elsewhere build it from the source; that needs [Rust](https://rustup.rs) and a C compiler.

**`glass: command not found`.** The command is where `pip` puts programs, often `~/.local/bin` or the `bin` folder of a virtual environment. Activate that environment, or add the folder to your `PATH`.

**Does it run on macOS or Windows?** Not yet.

## Packing

**The archive is hardly smaller.** Pictures, videos, PDF and zip files are compressed already. Source code and plain text gain little; try `--small`. `glass info logs.glass` shows what each kind of file takes.

**It uses too much memory or too many cores.** Set limits: `glass pack logs --memory 1G --threads 4`. To set them for good, write them into `~/.config/glasspack/config.toml`:
```toml
threads = 4
memory = "1G"
```

**`error[exists]`.** glasspack never overwrites unless you ask. Choose another name with `-o`, or use `--force`.

**I removed files, but the archive has the same size.** `glass rm` only takes them off the list. `glass compact logs.glass` gives the space back.

**`error[busy]`.** Another command is changing this archive. Wait until it is done.

**There is a folder `logs.glass-deleting`.** `--delete-originals` was interrupted. Nothing is lost: rename the folder back to `logs`, and run `glass add logs.glass logs/. --delete-originals`.

## Searching

**`grep` finds nothing.** Upper and lower case differ: try `-i`. Characters such as `[`, `(` and `.` have a meaning in regular expressions: use `-F` to search for the exact text.

**A pattern such as `*.log` finds the wrong files.** Put it in quotes, `'*.log'`. Otherwise the shell replaces it with files from the current folder.

**Can other programs read the files inside?** Only through a pipe, for example `glass cat logs.glass app.log | less`. A program that needs a real file needs `glass unpack`.

**Searching the same archive all day is slow.** Unpack it. Plain files are faster to search.

## Querying tables

**The columns are called `c1`, `c2`, ...** glasspack did not take the first line for names. Tell it: `--header yes`.

**A condition fails, or a file called `100` appears.** The shell took `>` for itself. Put the whole condition in quotes: `--where 'ms > 100'`.

**Texts in a condition** need quotes of their own: `--where "host = 'web1'"`.

**A column is missing.** Upper and lower case differ in names. `glass schema logs.glass t.csv` shows them all.

## Damaged archives

**Find out what is lost**
```bash
glass verify logs.glass
```

**Save what is good**
```bash
glass unpack logs.glass -o saved --partial
```
Good files come back whole. Of a damaged file you get the good lines, as `NAME.partial`.

**Only the list of files is damaged.** The archive can still be read, and `glass compact logs.glass` repairs it.

**`error[unfinished]`.** The end is missing: the file was cut, or an `add` was interrupted. The files from before can still be read. If you have no better copy, `glass compact logs.glass --drop-unfinished` gives up that end.

**`error[newer]`.** The archive is fine. A later version made it: update glasspack.

**Can glasspack bring lost bytes back?** No. For that you need a second copy, or a tool that makes repair data, such as [par2](https://github.com/Parchive/par2cmdline). **Pack first, then protect the archive. To get it back: repair the archive first, then unpack.**

**There is a folder `.glass-partial` or `logs.glass-partial`.** An `unpack` was interrupted. Run the same command again; it cleans up.

## Report a problem

Open an [issue](https://github.com/leo2006-206/glasspack/issues) with the command, the whole message, and the output of `glass --version`. **Do not attach private logs.** A few made-up lines that show the problem are best.
