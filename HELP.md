# Help

When something goes wrong. **To see how things are done, look at the [examples](https://github.com/leo2006-206/glasspack/tree/main/examples)**, in the shell and in Python.

First aid: when a command fails, read the line that begins with `fix:`. If there is a line `run:`, it is your command with the mistake corrected.

| | |
|---|---|
| `glass help` | all commands |
| `glass help grep` | one command with its options |
| `glass --examples` | an example of every command |
| `glass grep --examples` | more examples of one command |
| `glass help agents` | one page for AI agents |

**On this page:** [install problems](#install-problems) · [other systems](#other-systems) · [packing](#packing) · [before you delete the originals](#before-you-delete-the-originals) · [searching](#searching) · [querying tables](#querying-tables) · [damaged archives](#damaged-archives) · [report a problem](#report-a-problem)

## Install problems

**`pip` finds no matching version.** It needs Python 3.10 or later. There are ready packages for Linux on x86-64 with glibc 2.34 or later, for macOS, and for Windows on x86-64. Elsewhere build it from the source; that needs [Rust](https://rustup.rs) and a C compiler.

**`glass: command not found`.** The command is where `pip` puts programs, often `~/.local/bin` or the `bin` folder of a virtual environment, on Windows `Scripts`. Activate that environment, or add the folder to your `PATH`.

**macOS does not open the program, because it cannot check it.** That happens to a download made with a browser. Use the `curl` line of the [README](https://github.com/leo2006-206/glasspack#install) or `pip`, or take the mark off: `xattr -d com.apple.quarantine glass`.

**Windows warns of an unknown program.** glasspack is not signed. Use `pip`, or compare the file with `SHA256SUMS` of the release before you allow it: `Get-FileHash glass-windows-x86_64.zip`.

**Windows 11 blocks `glass.exe` and lets you allow nothing: *Smart App Control*.** On some computers Windows runs only programs that are signed or that Microsoft knows, and glasspack is not signed. On the computer with it on which we tested, `glass.exe` ran. If yours blocks it, please [tell us](https://github.com/leo2006-206/glasspack/issues); do not switch the protection off only for glasspack.

## Other systems

An archive opens on Linux, macOS and Windows. What a system cannot hold is said when you unpack.

**`not unpacked: ...`, and exit code 1.** This name cannot be a file here; everything else was unpacked. `glass cat ARCHIVE NAME` reads it all the same.

| | is left out |
|---|---|
| Windows | names with `\ : * ? " < > \|` or a line break, with a dot or a space at the end, and names of devices such as `CON` and `nul.log` |
| Windows, macOS | the second of two names that are one for the disk, such as `File` and `file`, on macOS also `é` written in two ways; names that are not UTF-8 |
| everywhere | names longer than the disk allows: 255 bytes on Linux, 255 letters on Windows and macOS |

**Links are missing on Windows.** Making them needs the developer mode (*Settings, System, For developers*) or an administrator.

**Unpacking to a USB stick is slow on macOS** when thousands of names have accents or other special letters. glasspack asks the stick about each of them, and macOS is slow at that on ExFAT and FAT32. Unpack to the disk of the Mac, and copy from there.

**`glass grep 'ms$'` finds nothing in a file from Windows.** Its lines end in `\r\n`, and `$` is the place before the `\n`, as for `grep` on Linux. Write `'ms\r?$'`: it fits both kinds of lines.

**Permissions on Windows.** There is only "read-only". What an archive from Linux or macOS knows beyond that stays in it when you change it on Windows.

**`--delete-originals` keeps more on macOS and Windows.** It deletes only what `unpack` brings back whole. Files with a quarantine mark, tags, more streams or access lists of their own stay, and it says why.

**Quotes on Windows.** PowerShell knows `'*.log'`; the old command prompt knows only `"*.log"`.

**There is a file `....partial-...` or a folder `.glass-names-...`.** glasspack was ended by force while it worked. If none is running, delete it. It never holds the only copy of anything.

## Packing

**The archive is hardly smaller.** Pictures, videos, PDF and zip files are compressed already. Source code and plain text gain little; try `--small`. `glass info logs.glass` shows what each kind of file takes.

**It uses too much memory or too many cores.** Set limits: `glass pack logs --memory 1G --threads 4`. To set them for good, write them into `~/.config/glasspack/config.toml`, on Windows `%APPDATA%\glasspack\config.toml`:
```toml
threads = 4
memory = "1G"
```

**`error[exists]`.** glasspack never overwrites unless you ask. Choose another name with `-o`, or use `--force`.

**I removed files, but the archive has the same size.** `glass rm` only takes them off the list. `glass compact logs.glass` gives the space back.

**`error[busy]`.** Another command is changing this archive. Wait until it is done.

**`the archive could not be read from the disk itself`.** The files were compared. But Windows, or the system of the disk, gave the archive from its memory, so a disk that wrote something else would not be noticed. On Windows that happens with an archive that is compressed there: `compact /u logs.glass` ends that. To look at the disk itself, start the computer anew, and then run `glass verify logs.glass`.

**There is a folder `logs.glass-deleting`.** `--delete-originals` was interrupted. Nothing is lost: rename the folder back to `logs`, and run `glass add logs.glass logs/. --delete-originals`.

## Before you delete the originals

**End the programs that write to these files before you use `--delete-originals`.** What a program writes after `glass` has compared a file is not in the archive, and is lost when the file is deleted. `glass` keeps a file that is still in use where it can see that, but it cannot always see it:

- **macOS:** it never sees that a program has a file open. On the Mac's own disk (APFS) it notices normal writing while it compares, but not writing through a memory map, as some databases do. On USB sticks and cards (FAT32, exFAT) it can miss both.
- **Containers (Docker, Podman) and Windows:** it misses a program that has closed the file but still writes to it through a memory map.
- **Linux:** it cannot see this for files of another user, and on some network disks.

In these cases `--verify` and `glass verify ARCHIVE FOLDER` may also call a file the same when it has just changed.

**`kept app.log: another program has it open to write`.** On Linux and Windows `--delete-originals` keeps such a file, and also one that a program had open when it was compared. End the program, and run `glass add logs.glass logs/. --delete-originals`. With `--verify` the file is only named.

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
To look for damaged ones among many archives, give the folder they are in: `glass verify backup`. Each archive gets a line, and the last one names the first three that are not good, and says how many more there are.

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
